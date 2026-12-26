import { readFileSync } from 'node:fs';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Platform } from '../editor/build-server';
import { addBuildSteps, textsInJson, textsInRust } from '../editor/build-step';
import type { BuildStart, BuiltGame, RunOptions, RunResult } from '../editor/easel';
import { serverKind } from '../editor/server-files';
import { ServerPackages } from '../editor/server-packages';
import { FakeEasel } from './fake-easel';

let fake: FakeEasel;
let warnings: string[];
let progress: string[];
let written: Map<string, string>;

const artifact = (kind: string, executable: string | null): string =>
  JSON.stringify({ reason: 'compiler-artifact', target: { kind: [kind] }, executable });
const printed = (...lines: string[]): RunResult => ({
  ...{ exitCode: 0, problem: null, errors: '' },
  output: lines.join('\n'),
});
const failed = (errors: string): RunResult => ({
  ...{ exitCode: 101, problem: 'It ended with the code 101.', errors },
  output: '',
});
/** A Cargo that makes `.exe` programs unless it builds for another system. */
const compile = ({ args = [] }: RunOptions): Promise<RunResult> => {
  const triple = args[args.indexOf('--target') + 1];
  const path = args.includes('--target') ? `/out/${triple}/game-server` : '/out/game-server.exe';
  return Promise.resolve(printed(artifact('bin', path)));
};

const start = (changes: Partial<BuildStart> = {}): BuildStart => ({
  ...{ version: '1.0.0', minify: true, scenes: ['scenes/Main.scene.json'] },
  ...{ startScene: null, options: {}, system: null, signal: new AbortController().signal },
  progress: (message) => void progress.push(message),
  warn: (message) => void warnings.push(message),
  ...changes,
});
/** Builds for a game with these files. For a desktop app, it is the step that lets players host. */
async function build(changes: Partial<BuildStart> = {}, platform: Platform = 'windows') {
  const kind = (await serverKind(fake.easel))!;
  addBuildSteps(fake.easel, new ServerPackages(fake.easel), kind, platform);
  const id = changes.system ? 'hosting' : 'server';
  const step = fake.steps.findLast((each) => each.id === id)!;
  await step.prepare!(start(changes));
  const needed = await step.needs?.(start(changes));
  const files = [
    ...['game-settings.json', 'scenes/Main.scene.json', 'a.prefab.json'],
    ...['wall.mesh.glb', 'wall.glb', 'a.js', 'data/game-settings.json'],
  ];
  const built = {
    ...start(changes),
    game: { path: '/game', list: () => Promise.resolve(files.map((path) => ({ path, size: 1 }))) },
    output: {
      write: (path: string, text: string) => void written.set(path, text),
      copy: (from: string, to: string) => void written.set(to, from),
    },
  } as unknown as BuiltGame;
  return { needed, details: await step.run!(built) };
}

beforeEach(() => {
  fake = new FakeEasel();
  fake.project.set(
    'server/server.json',
    '{ "scene": "scenes/Main.scene.json", "public": "../public" }',
  );
  fake.project.set('server/crates/easel-net/Cargo.toml', '');
  fake.run.mockImplementation(compile);
  warnings = [];
  progress = [];
  written = new Map();
});

afterEach(() => void vi.unstubAllGlobals());

it('puts together what the server needs, for Windows and Linux', async () => {
  const { details } = await build();
  expect(details).toBe('For Windows and Linux');
  expect(progress).toEqual(['For Windows', 'For Linux']);
  expect(Object.fromEntries(written)).toEqual({
    'game-server.exe': '/out/game-server.exe',
    'game-server': '/out/x86_64-unknown-linux-musl/game-server',
    'server.json': '{\n  "scene": "scenes/Main.scene.json",\n  "public": "public"\n}\n',
    'public/game-settings.json': '/game/game-settings.json',
    'public/scenes/Main.scene.json': '/game/scenes/Main.scene.json',
    'public/a.prefab.json': '/game/a.prefab.json',
    'public/wall.mesh.glb': '/game/wall.mesh.glb',
  });
  expect(fake.steps[1]).toMatchObject({ id: 'server', folder: 'build/server', icon: 'server' });
  expect(fake.steps[1]!.description).toContain('programs for Windows and Linux.');
});

it('takes the finished programs for a game without Rust code, with the rules of its scripts', async () => {
  fake.project.delete('server/crates/easel-net/Cargo.toml');
  fake.found.clear();
  const names = ['windows/game-server.exe', 'linux/game-server'];
  const withSteam = [
    'windows-steam/game-server.exe',
    'windows-steam/steam_api64.dll',
    'linux-steam/game-server',
  ];
  fake.makeReady(...names, ...withSteam);
  fake.rules = ['Chair'];
  expect((await build({}, 'macos')).details).toBe('For Windows and Linux');
  const dist = '/packages/easel-net/ready/dist';
  expect(Object.fromEntries(written)).toEqual({
    'game-server.exe': `${dist}/windows/game-server.exe`,
    'game-server': `${dist}/linux/game-server`,
    'scripts.js': 'code',
    'scripts.js.map': 'map',
    'server.json': '{\n  "scene": "scenes/Main.scene.json",\n  "public": "public"\n}\n',
    'public/game-settings.json': '/game/game-settings.json',
    'public/scenes/Main.scene.json': '/game/scenes/Main.scene.json',
    'public/a.prefab.json': '/game/a.prefab.json',
    'public/wall.mesh.glb': '/game/wall.mesh.glb',
  });
  expect(fake.bundle.mock.calls[0]![0].mode).toBe('build');
  expect(fake.run).not.toHaveBeenCalled();
  expect(fake.steps[1]!.description).not.toContain('minutes');

  written.clear();
  fake.rules = [];
  fake.project.set('server/server.json', '{ "steamApp": 1234 }');
  await build();
  expect(written.get('game-server.exe')).toBe(`${dist}/windows-steam/game-server.exe`);
  expect(written.get('steam_api64.dll')).toBe(`${dist}/windows-steam/steam_api64.dll`);
  expect(written.has('scripts.js')).toBe(false);
  expect(JSON.parse(written.get('server.json')!)).toEqual({ steamApp: 1234, public: 'public' });
});

it('makes a server for the systems that have a finished program, and says which has none', async () => {
  fake.project.delete('server/crates/easel-net/Cargo.toml');
  fake.project.set('server/server.json', '{ "steamApp": 480 }');
  fake.makeReady('windows-steam/game-server.exe', 'windows-steam/steam_api64.dll');
  vi.stubGlobal('fetch', () => Promise.resolve(new Response('{ "release": "", "programs": {} }')));
  expect((await build()).details).toBe('For Windows');
  expect([...written.keys()]).not.toContain('game-server');
  expect(warnings).toEqual([
    expect.stringMatching(/^No server program for Linux\. .* has no ready-made server with Steam/),
  ]);

  fake.project.set('server/server.json', '{}');
  await expect(build()).rejects.toThrow('for Windows');
  const cancelled = AbortSignal.abort(new Error('cancelled'));
  await expect(build({ signal: cancelled })).rejects.toThrow('cancelled');
});

it('puts the server into desktop apps, without the scripts as they were written', async () => {
  fake.project.delete('server/crates/easel-net/Cargo.toml');
  fake.project.set('server/server.json', '{ "steamApp": 480 }');
  fake.makeReady('windows-steam/game-server.exe', 'windows-steam/steam_api64.dll');
  fake.rules = ['Chair'];
  await build({ system: 'windows' });
  const { app, folder } = fake.steps[0]!;
  expect(folder).toBeUndefined();
  expect(app).toEqual({
    program: 'game-server',
    args: [
      ...['companion', '--exit-with-parent', '--port', '{port}'],
      ...['--allow-origin', '{origin}'],
    ],
  });
  expect([...written.keys()].sort()).toEqual([
    ...['game-server.exe', 'public/a.prefab.json', 'public/game-settings.json'],
    'public/scenes/Main.scene.json',
    ...['public/wall.mesh.glb', 'scripts.js', 'server.json', 'steam_api64.dll'],
  ]);
  expect(warnings).toEqual([]);

  fake.project.set('server/server.json', '{ "steamApp": 480, "playAlone": false }');
  await build({ system: 'windows' });
  expect(warnings).toEqual([expect.stringContaining('which players can read')]);
});

it('compiles only the server of this system for a desktop app, under the name that it starts', async () => {
  fake.run.mockResolvedValue(printed(artifact('bin', 'C:\\out\\arena.exe')));
  await build({ system: 'windows' });
  expect(fake.run).toHaveBeenCalledOnce();
  expect(written.get('game-server.exe')).toBe('C:\\out\\arena.exe');
});

it('compiles a server in Rust with what runs the rules of scripts, if it can', async () => {
  fake.rules = ['Chair'];
  await build();
  expect(warnings).toEqual([expect.stringContaining('The rules in scripts do not run')]);
  expect(fake.run.mock.calls[0]![0].args).not.toContain('--features');
  expect(written.has('scripts.js')).toBe(false);

  fake.run.mockClear();
  fake.project
    .set('server/crates/easel-net-scripts/Cargo.toml', '')
    .set('server/Cargo.toml', 'scripts = []');
  await build();
  for (const [{ args }] of fake.run.mock.calls)
    expect(args!.join(' ')).toContain('--features scripts');
  expect(written.get('scripts.js')).toBe('code');
});

it('builds small programs only if asked to, with the C library in that for Windows', async () => {
  await build();
  const [windows, linux] = fake.run.mock.calls.map(([{ env }]) => env!);
  expect(windows).toMatchObject({
    ...{ CARGO_PROFILE_RELEASE_LTO: 'fat', CARGO_TARGET_DIR: 'target' },
    CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS: '-C target-feature=+crt-static',
  });
  expect(linux).toMatchObject({ CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER: 'rust-lld' });
  fake.run.mockClear();
  await build({ minify: false });
  expect(fake.run.mock.calls[0]![0].env).not.toHaveProperty('CARGO_PROFILE_RELEASE_LTO');
});

it('keeps those of macOS and Linux apart', async () => {
  const { details } = await build({}, 'macos');
  expect(details).toBe('For macOS, Linux and Windows');
  expect(written.has('game-server.exe-macos')).toBe(true);
});

it('gets what Rust needs for the other system, and says what is missing', async () => {
  fake.found.set('rustup', '/bin/rustup');
  fake.run.mockImplementation((options) => {
    if (options.command === '/bin/rustup') return Promise.reject(new Error('offline'));
    if (!options.args!.includes('--target')) return compile(options);
    return Promise.resolve(failed('error[E0463]: …\nnote: the target may not be installed'));
  });
  expect((await build()).details).toBe('For Windows');
  expect(fake.run.mock.calls[1]![0].args).toEqual(['target', 'add', 'x86_64-unknown-linux-musl']);
  expect(warnings).toEqual([
    'No server program for Linux. Install what Rust needs for it with: ' +
      'rustup target add x86_64-unknown-linux-musl',
  ]);
});

it('finds the program that Cargo made', async () => {
  fake.run.mockResolvedValue(
    printed(
      'not a message',
      artifact('lib', null),
      artifact('bin', '/out/tool'),
      artifact('bin', '/out/game-server.exe'),
    ),
  );
  await build();
  expect(written.get('game-server.exe')).toBe('/out/game-server.exe');
  // One that the project gave another name.
  fake.run.mockResolvedValue(printed(artifact('bin', 'C:\\out\\arena.exe')));
  await build();
  expect(written.get('arena.exe')).toBe('C:\\out\\arena.exe');
  fake.run.mockResolvedValue(printed(artifact('lib', null)));
  await expect(build()).rejects.toThrow('no program');
});

it('says what is wrong in the code, and where, and needs Rust', async () => {
  const errors = 'error[E0425]: cannot find value `x`\n  --> src/main.rs:12:5\nerror: could not';
  fake.run.mockResolvedValue(failed(errors));
  await expect(build()).rejects.toThrow(
    'The server could not be built. error[E0425]: cannot find value `x`\n--> src/main.rs:12:5',
  );
  fake.found.clear();
  await expect(build()).rejects.toThrow('rustup.rs');
});

it('checks the settings before it builds anything', async () => {
  await expect(build({ scenes: ['scenes/B.scene.json'] })).rejects.toThrow(
    'The server runs scenes/Main.scene.json, which is not in the build.',
  );
  fake.project.set('server/server.json', '[]');
  await expect(build()).rejects.toThrow('has to hold an object');
  fake.project.set('server/server.json', '{');
  await expect(build()).rejects.toThrow('Cannot read server/server.json');
  expect(fake.run).not.toHaveBeenCalled();
  fake.project.set('server/server.json', '{}');
  expect((await build()).details).toBe('For Windows and Linux');
});

it('stops without a scene that the server names, and warns if it may go to others', async () => {
  const [arena, secret] = ['scenes/Arena.scene.json', 'scenes/Secret.scene.json'];
  for (const path of ['scenes/Main.scene.json', arena, secret]) {
    fake.project.set(`public/${path}`, '{}');
  }
  fake.rules = ['Match'];
  // What the package itself brings is no reason for anything.
  const own = readFileSync('rules/runtime.js', 'utf8');
  const says = async (code: string, changes: Partial<BuildStart> = {}): Promise<string[]> => {
    warnings = [];
    fake.code = own + code;
    await build(changes);
    return warnings.filter((text) => text.includes('scene'));
  };
  expect(await says('')).toEqual([]);
  expect(await says(`/** Like "${arena}". */ network.loadScene(this.app.network.scene);`)).toEqual(
    [],
  );
  const all = { scenes: ['scenes/Main.scene.json', arena] };
  expect(await says(`network.loadScene('${arena}');`, all)).toEqual([]);
  expect(await says('network.loadScene(this.next);', all)).toEqual([
    expect.stringContaining(`are not in the build: ${secret}. Include those`),
  ]);

  fake.run.mockClear();
  const message = `The server can go to ${arena}, which is not in the build.`;
  await expect(says(`const ROUNDS = ["${arena}"];`)).rejects.toThrow(message);
  expect(fake.run).not.toHaveBeenCalled();

  const main = (code: string) => fake.project.set('server/src/main.rs', code);
  main(`// world.load_scene("${arena}")`);
  expect(await says('')).toEqual([]);
  main('world.load_scene(&next)?;');
  expect(await says('')).toEqual([expect.stringContaining(`${arena}, ${secret}`)]);
  main(`world.load_scene("${arena}")?;`);
  await expect(says('')).rejects.toThrow(message);
});

/** What the step says about the files of the game while the user has it off. */
function needsWhileOff() {
  addBuildSteps(fake.easel, new ServerPackages(fake.easel), 'rust', 'windows');
  return fake.steps.at(-1)!.needs!(start());
}

it('names the files that only the server uses, also in a build without the server', async () => {
  fake.project
    .set('server/extra.json', '{ "bot": "prefabs/Bot.prefab.json" }')
    .set('server/crates/easel-net/src/lib.rs', '"crate"')
    .set('server/src/main.rs', '// "comment"\nspawn("prefabs/Player.prefab.json");');
  for (const crate of ['easel-net', 'easel-net-core']) {
    fake.project.set(`server/crates/${crate}/Cargo.toml`, '');
  }
  const item = '__packages/inventory/assets/Item.prefab.json';
  fake.link('inventory', {
    'server/inventory-server/Cargo.toml': '[package]\nname = "inventory-server"\n',
    'server/inventory-server/src/lib.rs': `Spawn::new("${item}")`,
  });
  const { needed } = await build();
  expect(needed).toEqual(
    expect.arrayContaining(['prefabs/Bot.prefab.json', 'prefabs/Player.prefab.json', item]),
  );
  expect(needed).not.toContain('comment');
  expect(needed).not.toContain('crate');

  fake.run.mockClear();
  const before = new Map(fake.project);
  expect(await needsWhileOff()).toEqual(needed);
  expect(fake.run).not.toHaveBeenCalled();
  expect(fake.project).toEqual(before);
  expect(warnings).toEqual([]);

  expect(textsInRust('format!("levels/{}.json", n)')).toEqual(['levels/\uffff.json']);
  expect(textsInJson('{ "a": "b c.json" // d')).toEqual(['a', 'a', 'b c.json', 'b', 'c.json']);
});

it('only warns about mistakes in a server that is not built', async () => {
  fake.project.clear();
  expect(await needsWhileOff()).toEqual([]);
  expect(warnings).toEqual([]);

  fake.project
    .set('server/crates/easel-net/Cargo.toml', '')
    .set('server/crates/easel-packages/packages.json', '<<<<<<< HEAD')
    .set('server/server.json', '{ "playerPrefab": "prefabs/Player.prefab.json", }');
  expect(await needsWhileOff()).toContain('prefabs/Player.prefab.json');
  expect(warnings).toEqual([
    expect.stringContaining('Cannot read server/server.json'),
    expect.stringContaining('Cannot read server/crates/easel-packages/packages.json'),
  ]);
});
