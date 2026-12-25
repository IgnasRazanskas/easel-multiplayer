import { beforeEach, expect, it } from 'vitest';
import { listFiles, listMovements, ServerPackages } from '../editor/server-packages';
import movementsManifest from '../server/crates/easel-movements/Cargo.toml?raw';
import movementsCode from '../server/crates/easel-movements/src/lib.rs?raw';
import ownManifest from '../server/crates/easel-packages/Cargo.toml?raw';
import ownList from '../server/crates/easel-packages/packages.json?raw';
import ownCode from '../server/crates/easel-packages/src/lib.rs?raw';
import { FakeEasel } from './fake-easel';

let fake: FakeEasel;
let packages: ServerPackages;

const LIST = 'server/crates/easel-packages';
const manifest = (name: string): string => `[package]\nversion = "1.0.0"\nname = "${name}"\n`;
const crate = (name: string, code = 'fn'): Record<string, string> => ({
  [`server/${name}/Cargo.toml`]: manifest(name),
  [`server/${name}/src/lib.rs`]: code,
});
const slots = {
  ...{ name: 'slots', type: 'number', title: 'Slots', min: 1, default: 12 },
  was: ['size'],
};
const container = {
  ...{ type: 'inventory:container', title: 'Container', property: 'container' },
  fields: [slots],
};
const list = (): { packages: object[]; components: object[] } =>
  JSON.parse(fake.project.get(`${LIST}/packages.json`)!) as never;

beforeEach(() => {
  fake = new FakeEasel();
  fake.project.set('server/crates/easel-net/Cargo.toml', '');
  fake.project.set('server/crates/easel-net-core/Cargo.toml', '');
  packages = new ServerPackages(fake.easel);
});

it('ships what it writes for a game without packages', () => {
  const nothing = { packages: [], components: [] };
  const files = new Map([...listFiles(nothing), ...listMovements(nothing, false)]);
  const own = [ownManifest, ownCode, ownList, movementsManifest, movementsCode];
  const shipped = own.map((text) => text.replaceAll('\r\n', '\n'));
  expect([...files.values()]).toEqual(shipped);
});

it('puts the crates of packages into the server, and keeps them up to date', async () => {
  fake.link('sounds', { 'assets/a.mp3': '' }, { needs: [] });
  const about = fake.link(
    'inventory',
    { ...crate('inventory-server'), ...crate('inventory-rules'), 'server/notes.md': '' },
    { title: 'Inventory', components: [container] },
  );
  fake.link('my_doors', crate('my_doors-server'));
  expect(await packages.sync()).toEqual({
    notes: [],
    args: [
      ...['--package', 'sounds=/packages/sounds', '--package', 'inventory=/packages/inventory'],
      ...['--package', 'my_doors=/packages/my_doors'],
    ],
  });
  expect(fake.project.get('server/crates/inventory-rules/src/lib.rs')).toBe('fn');
  expect(fake.project.get(`${LIST}/Cargo.toml`)).toContain(
    '\ninventory-server = { path = "../inventory-server" }\n',
  );
  const code = fake.project.get(`${LIST}/src/lib.rs`)!;
  const inventory = code.indexOf('packages.add("inventory", inventory_server::register);');
  expect(inventory).toBeGreaterThan(0);
  expect(code.indexOf('packages.add("my_doors", my_doors_server::register);')).toBeGreaterThan(
    inventory,
  );
  const crates = ['inventory-server', 'inventory-rules'];
  expect(list().packages[0]).toEqual({
    ...{ name: 'inventory', title: 'Inventory', version: '1.0.0', crates },
  });
  // Only what the server needs, so that a new title is no change of the game.
  expect(list().components).toEqual([
    {
      type: 'inventory:container',
      fields: [{ name: 'slots', type: 'number', was: ['size'], default: 12 }],
    },
  ]);
  expect(await packages.crates()).toEqual([...crates, 'my_doors-server']);

  // Nothing is written without a change, which would have Easel read the project again.
  const before = new Map(fake.project);
  fake.installs.length = 0;
  fake.project.set('server/crates/inventory-server/src/lib.rs', 'fn');
  await packages.sync();
  expect([fake.installs, fake.project]).toEqual([[], before]);

  // A new version has fewer files, and one that someone changed stays.
  const files = fake.linked[1]!.files;
  files
    .set('server/inventory-server/src/lib.rs', 'fn new')
    .delete('server/inventory-rules/Cargo.toml');
  files.delete('server/inventory-rules/src/lib.rs');
  fake.project.set('server/crates/inventory-server/build.rs', 'old');
  about.version = '1.1.0';
  expect((await packages.sync()).notes).toEqual([expect.stringContaining('in the trash')]);
  expect(fake.project.get('server/crates/inventory-server/src/lib.rs')).toBe('fn new');
  expect([...fake.project.keys()].filter((path) => /rules|build\.rs/.test(path))).toEqual([]);
  fake.project.set('server/crates/inventory-server/src/lib.rs', 'mine');
  expect((await packages.sync()).notes[0]).toContain('server/crates/inventory-server/src/lib.rs');
  expect(fake.project.get('server/crates/inventory-server/src/lib.rs')).toBe('mine');

  // The game does not have them anymore.
  fake.linked.length = 0;
  expect(await packages.sync()).toEqual({ notes: [], args: [] });
  expect([...fake.project.keys()].filter((path) => /inventory|doors/.test(path))).toEqual([]);
  for (const [path, text] of listFiles({ packages: [], components: [] })) {
    expect(fake.project.get(path)).toBe(text);
  }
});

it('leaves out code that the user did not allow, unless the project has it', async () => {
  const about = fake.link('inventory', crate('inventory-server'), {
    ...{ can: [], wants: ['programs'], title: 'Inventory' },
  });
  expect((await packages.sync()).notes).toEqual([
    expect.stringContaining('The server is without the code of Inventory'),
  ]);
  expect(fake.project.has('server/crates/inventory-server/Cargo.toml')).toBe(false);
  about.can = ['programs'];
  about.components = [container];
  await packages.sync();
  const before = new Map(fake.project);

  about.can = [];
  fake.linked[0]!.files.set('server/inventory-server/src/lib.rs', 'fn new');
  expect((await packages.sync()).notes[0]).toContain('has its code as it is in server/crates/');
  expect(fake.project).toEqual(before);
  // On the computer of someone who did not download the package yet.
  Object.assign(about, { folder: null, components: [] });
  const { notes, args } = await packages.sync();
  expect(notes[0]).toContain('Inventory is not on this computer');
  expect(args).toEqual([]);
  expect(fake.project).toEqual(before);
});

it('says why the server cannot have the code of a package', async () => {
  const about = fake.link('my-bag', crate('my-bag-server'), { title: 'Bag' });
  fake.link('my_bag', crate('my_bag-server'), { title: 'Other Bag' });
  await expect(packages.sync()).rejects.toThrow('Other Bag and Bag both have a crate');
  fake.linked.pop();
  await packages.sync(); // an error does not keep the next one from being tried
  const { files } = fake.linked[0]!;
  files.set('server/helper/Cargo.toml', manifest('helper'));
  await expect(packages.sync()).rejects.toThrow('helper of Bag has to be called my-bag- and');
  files.delete('server/helper/Cargo.toml');
  files.set('server/my-bag-server/Cargo.toml', '[dependencies]\nname = "my-bag-server"\n');
  await expect(packages.sync()).rejects.toThrow('has to have the name "my-bag-server"');
  about.name = 'bag';
  await expect(packages.sync()).rejects.toThrow('none called bag-server');
});

it('needs newer crates only for a package with code', async () => {
  fake.project.delete('server/crates/easel-net-core/Cargo.toml');
  const before = new Map(fake.project);
  fake.link('sounds', {}, { components: [container] });
  expect(await packages.sync()).toEqual({ notes: [], args: [] });
  fake.link('inventory', crate('inventory-server'), { title: 'Inventory' });
  await expect(packages.sync()).rejects.toThrow(/^Inventory has code .* Add Multiplayer Server/);
  expect(fake.project).toEqual(before);
  // Without a server there is nothing to do.
  fake.project.clear();
  expect(await packages.sync()).toEqual({ notes: [], args: [] });
  expect(fake.project.size).toBe(0);
});

it('lists how the game and its packages move characters', async () => {
  const MOVEMENTS = 'server/crates/easel-movements';
  fake.link('inventory', crate('inventory-server'));
  fake.link('my_cars', { ...crate('my_cars-server'), ...crate('my_cars-movement') });
  fake.link('lifts', crate('lifts-movement'));
  // A server from before there was predicted movement does not have the crate.
  await expect(packages.sync()).rejects.toThrow('The server is too old for Predicted Movement');

  fake.project.set(`${MOVEMENTS}/Cargo.toml`, '');
  fake.project.set('server/movement/Cargo.toml', manifest('game-movement'));
  await packages.sync();
  expect(fake.project.get(`${MOVEMENTS}/src/lib.rs`)).toContain(`
    movements.package("my_cars", my_cars_movement::register);
    movements.package("lifts", lifts_movement::register);
    game_movement::register(&mut movements);
`);
  const written = fake.project.get(`${MOVEMENTS}/Cargo.toml`)!;
  expect(written).toContain('\nlifts-movement = { path = "../lifts-movement" }\n');
  expect(written).toContain('\ngame-movement = { path = "../../movement" }\n');
  // They are not code that only the server runs.
  const server = fake.project.get(`${LIST}/src/lib.rs`)! + fake.project.get(`${LIST}/Cargo.toml`)!;
  expect(server).toContain('my_cars_server::register');
  expect(server).not.toMatch(/movement|lifts_server/);

  fake.project.set('server/movement/Cargo.toml', manifest('mine'));
  await expect(packages.sync()).rejects.toThrow('has to have the name "game-movement"');
});
