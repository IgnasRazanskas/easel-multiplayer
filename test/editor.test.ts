import { beforeEach, expect, it, vi } from 'vitest';
import instructions from '../ai/instructions.md?raw';
import { activate } from '../editor/index';
import { FakeEasel, type FakeProgram } from './fake-easel';

let fake: FakeEasel;
const toggle = () => fake.commands.get('server')!;
const latest = (): FakeProgram => fake.started.at(-1)!;
const click = (id: string): unknown => fake.commands.get(id)!.run({ parent: null });
const CRATE = 'server/crates/easel-net/Cargo.toml';

beforeEach(() => {
  fake = new FakeEasel();
  for (const path of [
    'Cargo.toml',
    'Cargo.lock',
    'README.md',
    'server.json',
    'src/main.rs',
    'gitignore',
  ]) {
    fake.own.set(`server/${path}`, `new ${path}`);
  }
  fake.own.set(CRATE, 'new crate');
  vi.stubGlobal('fetch', (url: string) =>
    Promise.resolve(new Response(fake.own.get(url.replace('own:', '')))),
  );
});

it('shows the buttons, the console and the build step only for a project with a server', async () => {
  await activate(fake.easel);
  expect([toggle().isHidden, fake.commands.get('server-console')!.isHidden]).toEqual([true, true]);
  expect(fake.console).toMatchObject({ title: 'Server Console', inPlay: false });
  expect(fake.console.empty).toContain('no multiplayer server');
  expect(fake.steps).toEqual([]);

  fake.project.set(CRATE, '');
  fake.changed();
  await vi.waitFor(() => expect(toggle().isHidden).toBe(false));
  expect(fake.console).toMatchObject({ inPlay: true, status: 'not running' });
  expect(fake.console.empty).toContain('not printed anything');
  expect(fake.steps).toHaveLength(1);
  fake.changed();
  fake.project.clear();
  fake.changed();
  await vi.waitFor(() => expect(fake.steps).toEqual([]));
  expect(toggle().isHidden).toBe(true);
});

it('starts the server, says when games can join, and stops it', async () => {
  fake.project.set(CRATE, '');
  await activate(fake.easel);
  expect(toggle().title).toBe('Start Server');
  const clicked = click('server');
  void click('server'); // Ignored: the first click is being handled.
  await clicked;
  expect(fake.start).toHaveBeenCalledOnce();
  expect(toggle()).toMatchObject({ title: 'Stop Server', isBusy: true, isActive: true });
  expect(fake.console.status).toBe('being built…');
  expect(fake.notices).toEqual([]);

  latest().print('x is open on port 7777');
  expect(fake.notices).toEqual(['The server is running on port 7777.']);
  expect(toggle()).toMatchObject({ isBusy: false, tip: 'It is running on port 7777.' });
  expect(fake.console).toMatchObject({ status: 'running on port 7777', problem: null });
  await click('server');
  expect(latest().isRunning).toBe(false);
  expect(toggle()).toMatchObject({ title: 'Start Server', isActive: false });
  expect(fake.notices).toHaveLength(1);
});

it('says why the server could not start or ended, and shows what it printed', async () => {
  fake.project.set(CRATE, '');
  fake.start.mockRejectedValueOnce(new Error('It is gone.'));
  await activate(fake.easel);
  await click('server');
  expect(fake.notices).toEqual(['Could not start the server. It is gone.']);
  expect(toggle().isBusy).toBe(false);

  await click('server');
  latest().print('error: broken');
  latest().end(1);
  expect(fake.notices.at(-1)).toBe('The server stopped. error: broken');
  expect(fake.console).toMatchObject({
    text: 'error: broken',
    problem: 'error: broken',
    status: 'stopped: error: broken',
  });
  void click('server-console');
  expect(fake.console.show).toHaveBeenCalledOnce();

  // It is no news after the window was loaded again.
  fake.notices.length = 0;
  await activate(fake.easel);
  await vi.waitFor(() => expect(fake.console.problem).toBe('error: broken'));
  expect(fake.notices).toEqual([]);
});

it('restarts a server that was started before each game, unless nobody waits', async () => {
  fake.project.set(CRATE, '');
  await activate(fake.easel);
  const message = vi.fn();
  const stopping = new AbortController();
  const start = { message, signal: stopping.signal };
  await fake.beforePlay(start);
  expect(message).not.toHaveBeenCalled();

  await click('server');
  latest().print('x is open on port 1');
  let isReady = false;
  const waiting = Promise.resolve(fake.beforePlay(start)).then(() => (isReady = true));
  await vi.waitFor(() => expect(fake.started).toHaveLength(2));
  expect(message.mock.calls[0]![0]).toContain('Waiting for the server');
  expect(isReady).toBe(false);
  latest().print('x is open on port 1');
  await waiting;

  const skipped = fake.beforePlay(start);
  stopping.abort();
  await skipped;
  await vi.waitFor(() => expect(fake.started).toHaveLength(3));
  expect(latest().isRunning).toBe(true);
});

it('adds a server, and later replaces only the crates', async () => {
  await activate(fake.easel);
  await click('add-server');
  expect(Object.fromEntries(fake.project)).toEqual({
    'server/Cargo.toml': 'new Cargo.toml',
    'server/Cargo.lock': 'new Cargo.lock',
    'server/README.md': 'new README.md',
    'server/server.json': 'new server.json',
    'server/src/main.rs': 'new src/main.rs',
    'server/.gitignore': 'new gitignore',
    [CRATE]: 'new crate',
  });
  expect(fake.alerts.at(-1)![0]).toBe('The server is in the folder server/.');
  expect(fake.confirm).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(toggle().isHidden).toBe(false));

  fake.project.set('server/src/main.rs', 'my game').set(CRATE, 'old');
  fake.project
    .set('server/crates/easel-net/src/old.rs', '')
    .set('server/crates/bots/Cargo.toml', '');
  fake.confirm.mockResolvedValueOnce(false);
  await click('add-server');
  expect(fake.project.get(CRATE)).toBe('old');
  await click('add-server');
  expect(fake.project.get(CRATE)).toBe('new crate');
  expect(fake.project.get('server/src/main.rs')).toBe('my game');
  // Files that the crates do not have anymore go, and other crates stay.
  expect(fake.project.has('server/crates/easel-net/src/old.rs')).toBe(false);
  expect(fake.project.has('server/crates/bots/Cargo.toml')).toBe(true);
  expect(fake.alerts.at(-1)![0]).toBe('The server is up to date.');
});

it('brings the server code of packages as soon as there is some', async () => {
  const files = {
    'server/inventory-server/Cargo.toml': '[package]\nname = "inventory-server"\n',
    'server/inventory-server/src/lib.rs': 'fn',
  };
  const code = 'server/crates/inventory-server/src/lib.rs';
  fake.own.set('server/crates/easel-net-core/Cargo.toml', 'core');
  fake.own.set('server/crates/easel-packages/packages.json', '{}');
  fake.project.set(CRATE, 'too old');
  await activate(fake.easel);
  const about = fake.link('inventory', files, { title: 'Inventory' });
  fake.packagesChanged();
  await vi.waitFor(() => expect(fake.notices.at(-1)).toContain('Inventory has code'));
  await click('add-server');
  expect(fake.project.get(code)).toBe('fn');

  fake.linked[0]!.files.set('server/inventory-server/src/lib.rs', 'fn new');
  fake.packagesChanged();
  await vi.waitFor(() => expect(fake.project.get(code)).toBe('fn new'));
  // Someone without the package updates the server, which keeps its code.
  about.folder = null;
  await click('add-server');
  expect(fake.project.get(code)).toBe('fn new');
  expect(fake.project.get('server/crates/easel-packages/Cargo.toml')).toContain('inventory-server');
  await click('server');
  expect(fake.console.text).toContain('Inventory is not on this computer');
  expect(fake.start.mock.calls[0]![0].args).toEqual(['run']);
});

it('leaves a folder alone that is something else', async () => {
  fake.project.set('server/index.js', '');
  await activate(fake.easel);
  await click('add-server');
  expect(fake.alerts.at(-1)).toEqual([
    'Could not add the server.',
    expect.stringContaining('not a server of Easel'),
  ]);
  expect([...fake.project.keys()]).toEqual(['server/index.js']);
});

it('lets the AI add a server, but never replace one', async () => {
  await activate(fake.easel);
  const [tool] = fake.tools;
  const run = () => tool!.run({}, { signal: new AbortController().signal });
  expect(await run()).toContain('Added server/');
  fake.project.set(CRATE, 'old');
  expect(await run()).toContain('already');
  expect(fake.project.get(CRATE)).toBe('old');
});

it('has instructions that are short enough for Easel to give them to the AI', () => {
  expect(instructions.length).toBeLessThanOrEqual(2000);
});
