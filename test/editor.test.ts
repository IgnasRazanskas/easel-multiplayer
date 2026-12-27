import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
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

afterEach(() => void vi.unstubAllGlobals());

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
  expect(fake.steps.map(({ id }) => id)).toEqual(['hosting', 'server']);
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
  expect(toggle()).toMatchObject({
    isBusy: false,
    tip: 'It is running on port 7777, until you stop it.',
  });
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

it('tells everywhere what is wrong in a rule, and the AI all that the server printed', async () => {
  fake.project.set('server/server.json', '{}');
  fake.makeReady('windows/game-server.exe', 'linux/game-server');
  await activate(fake.easel);
  const tool = fake.tools.find(({ name }) => name === 'read_server')!;
  const read = () => tool.run({}, { signal: new AbortController().signal });
  expect(read()).toBe('Server: not running.\nThe server has not printed anything yet.');
  await click('server');
  const error = 'The script “chair” on “Chair” has an error: Error: x';
  const place = '\n    at Chair.sit (src/scripts/chair.ts:3:5)';
  // Its library says that each time it starts.
  const steam = 'SteamInternal_SetMinidumpSteamID:  Caching Steam ID:  1 [API loaded no]\n';
  latest().print(steam, true);
  latest().print('x is open on port 1\n');
  // Rust writes a line in pieces.
  latest().print(error, true);
  latest().print(`${place}\n`, true);
  await vi.waitFor(() => expect(fake.console.problem).toBe(error + place));
  expect(fake.console.errors).toBe(`${error}${place}\n`);
  expect(fake.console.status).toBe('running on port 1');
  expect(read()).toContain('running on port 1. The user started it, and has to stop and start it');
  expect(read()).toContain(`\n${steam}x is open on port 1\n${error}`);

  // It goes on, so the same error again is no news.
  fake.console.problem = null;
  latest().print(`${error} (12 times)${place}\nCannot host: no\n`, true);
  await vi.waitFor(() => expect(fake.console.problem).toBe('Cannot host: no'));
  latest().print(`${error}${place}\n`, true);
  await new Promise((done) => setTimeout(done, 80));
  expect(fake.console.problem).toBe('Cannot host: no');
  await click('server');
  await click('server');
  expect(fake.console.problem).toBeNull();
});

describe('Play', () => {
  const start = { message: vi.fn(), signal: new AbortController().signal };
  const OPEN = 'x is open on port 1';
  /** Presses Play, which starts a server. */
  const playAndStart = async (): Promise<void> => {
    const count = fake.started.length;
    const waiting = fake.beforePlay(start);
    await vi.waitFor(() => expect(fake.started).toHaveLength(count + 1));
    latest().print(OPEN);
    await waiting;
  };
  /** Presses Play, which leaves everything as it is. */
  const playOnly = async (): Promise<void> => {
    const count = fake.started.length;
    await fake.beforePlay(start);
    expect(fake.started).toHaveLength(count);
  };
  const startByHand = async (): Promise<void> => {
    await click('server');
    latest().print(OPEN);
  };
  /** Enough for a server to end, if it was told to. */
  const settle = () => new Promise((done) => setTimeout(done, 10));

  beforeEach(() => {
    start.message.mockClear();
    fake.project.set(CRATE, '');
  });

  it('starts a server with the first game if none runs, which ends with the last one', async () => {
    await activate(fake.easel);
    await playAndStart();
    expect(start.message.mock.calls.flat().join()).toContain('The server is being built…');
    expect(fake.notices).toEqual([]);
    expect(toggle().tip).toBe('It is running on port 1, until the last game is closed.');
    // More players join the first one.
    await playOnly();
    await playOnly();
    expect(latest().isRunning).toBe(true);
    expect(fake.notices.at(-1)).toContain('The server goes on');
    fake.endPlay();
    await vi.waitFor(() => expect(latest().isRunning).toBe(false));

    await playAndStart();
    latest().end(1); // by itself, so the next game needs another one
    await playAndStart();
    // Stopping it by hand is about this one only.
    await click('server');
    expect(latest().isRunning).toBe(false);
    await playAndStart();
    // The next game comes while the server of the last one ends.
    fake.endPlay();
    await playAndStart();
    expect(latest().isRunning).toBe(true);
  });

  it('leaves a server alone that the user started, whatever is opened and closed', async () => {
    await activate(fake.easel);
    await startByHand();
    for (let i = 0; i < 2; i++) {
      await playOnly();
      await playOnly();
      fake.endPlay();
      await settle();
    }
    expect(fake.started).toHaveLength(1);
    expect(latest().isRunning).toBe(true);
    await click('server');
    expect(latest().isRunning).toBe(false);
  });

  it('waits for a server that is about to run, unless nobody wants to wait', async () => {
    await activate(fake.easel);
    await click('server');
    let isReady = false;
    const waiting = Promise.resolve(fake.beforePlay(start)).then(() => (isReady = true));
    await settle();
    expect(start.message.mock.calls.at(-1)![0]).toContain('The server is being built…');
    expect(isReady).toBe(false);
    latest().print(OPEN);
    await waiting;
    expect(fake.started).toHaveLength(1);

    await click('server');
    const skipping = new AbortController();
    const skipped = fake.beforePlay({ ...start, signal: skipping.signal });
    skipping.abort();
    await skipped;
    await vi.waitFor(() => expect(fake.started).toHaveLength(2));
    expect(latest().isRunning).toBe(true);
  });

  it('starts none if the user turned that off in the menu beside Play', async () => {
    await activate(fake.easel);
    const option = fake.commands.get('server-with-play')!;
    await vi.waitFor(() => expect(option.isHidden).toBe(false));
    expect(option).toMatchObject({ title: 'Start Server with Play', menu: 'play', isActive: true });
    void click('server-with-play');
    expect(option.isActive).toBe(false);
    await playOnly();
    expect(start.message).not.toHaveBeenCalled();
    const { run } = fake.tools.find(({ name }) => name === 'read_server')!;
    expect(run({}, start)).toContain('“Start Server with Play” is off');
    // One that runs is there for games all the same, and still off after a reload.
    await startByHand();
    await playOnly();
    await click('server');
    await activate(fake.easel);
    expect(fake.commands.get('server-with-play')!.isActive).toBe(false);
    void click('server-with-play');
    await playAndStart();
  });

  it('starts a server in projects that have one, also in an Easel without that setting', async () => {
    fake.project.clear();
    await activate(fake.easel);
    await playOnly();
    expect(start.message).not.toHaveBeenCalled();
    expect(fake.commands.get('server-with-play')!.isHidden).toBe(true);

    fake.commands.clear();
    fake.project.set(CRATE, '');
    await activate({ ...fake.easel, apiVersion: 6 });
    expect(fake.commands.has('server-with-play')).toBe(false);
    await playAndStart();
  });

  it('knows who started the server after the window was loaded again', async () => {
    await activate(fake.easel);
    await playAndStart();
    await activate(fake.easel);
    await vi.waitFor(() => expect(fake.console.status).toBe('running on port 1'));
    await playOnly();
    fake.endPlay();
    await vi.waitFor(() => expect(latest().isRunning).toBe(false));

    await startByHand();
    await activate(fake.easel);
    await vi.waitFor(() => expect(fake.console.status).toBe('running on port 1'));
    await playOnly();
    fake.endPlay();
    await settle();
    expect(latest().isRunning).toBe(true);
  });
});

it('adds the settings of a server, and Rust code only for those who want it', async () => {
  await activate(fake.easel);
  await click('add-server');
  expect(Object.fromEntries(fake.project)).toEqual({ 'server/server.json': 'new server.json' });
  expect(fake.alerts.at(-1)![0]).toBe('Others can join this game now.');
  expect(fake.confirm).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(toggle().isHidden).toBe(false));
  expect(fake.steps).toHaveLength(2);

  fake.project.set('server/server.json', 'mine');
  fake.confirm.mockResolvedValueOnce(false);
  await click('add-server');
  expect(fake.project.size).toBe(1);
  await click('add-server');
  expect(fake.confirm).toHaveBeenLastCalledWith(
    expect.stringContaining('Add Rust code'),
    expect.objectContaining({ accept: 'Add Rust Code' }),
  );
  expect(fake.project.get('server/server.json')).toBe('mine');
  expect(fake.project.get('server/src/main.rs')).toBe('new src/main.rs');
  await vi.waitFor(() => expect(fake.steps[0]!.description).toContain('minutes'));
  expect(fake.steps).toHaveLength(2);
});

it('writes a server in Rust where there is no finished one, and later replaces only the crates', async () => {
  vi.stubGlobal('navigator', { platform: 'MacIntel' });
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
  await vi.waitFor(() => expect(toggle().isHidden).toBe(false));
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
  const run = (input = {}) => tool!.run(input, { signal: new AbortController().signal });
  expect(await run()).toContain('Added server/server.json');
  expect(await run()).toContain('already');
  expect(fake.project.has(CRATE)).toBe(false);
  expect(await run({ rust: true })).toContain('Added a server in Rust');
  fake.project.set(CRATE, 'old');
  expect(await run()).toContain('already');
  expect(fake.project.get(CRATE)).toBe('old');
});

it('has instructions that are short enough for Easel to give them to the AI', () => {
  expect(instructions.length).toBeLessThanOrEqual(2000);
});
