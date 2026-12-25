// @vitest-environment node
// The same scripts in a game that is played alone, and on a real server. It needs the ready-made server:
// `cargo build` in ready/, or a path in EASEL_NET_SERVER. Without it, only the part alone runs.
import { spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { Application, NullGraphicsDevice, type Entity } from 'playcanvas';
import { build, normalizePath } from 'vite';
import { afterAll, afterEach, beforeAll, expect, it, vi } from 'vitest';
import type { Network } from '../index.js';
import { buildMovement, canBuild } from './build-movement.js';
import { FakeGame, type SceneObject } from './fake-game';
import { Arena, Bag, bagOf, Ball, Chair } from './scripts/arena';
import { Runner, Runners } from './scripts/runner';

const PROGRAM =
  process.env['EASEL_NET_SERVER'] ??
  resolve('ready/target/debug', process.platform === 'win32' ? 'game-server.exe' : 'game-server');
const PORT = 17843;

const place = (...position: number[]): SceneObject['components'][number] => ({
  ...{ type: 'transform', position, rotation: [0, 90, 0], scale: [1, 1, 1] },
});
const floor = { ...place(0, -0.5, 0), scale: [100, 1, 100] };
const network = { type: 'network-object' };
const fields = { goal: { type: 'entity' }, power: { type: 'number', default: 2 } };
const BAG = { type: 'bags:bag', items: [{ name: 'apple' }], picture: 'images/bag.png' };
const SCENE = {
  scripts: { arena: { attributes: fields }, chair: { attributes: {} } },
  objects: [
    {
      id: 'Arena',
      components: [
        place(0, 0, 0),
        network,
        { type: 'script:arena', attributes: { goal: 'Goal', power: 7 } },
      ],
    },
    { id: 'Goal', components: [place(1, 2, 3)] },
    { id: 'Start', tags: ['spawn-point'], components: [place(3, 1, 0)] },
    { id: 'Chair', components: [place(0, 0, 5), network, { type: 'script:chair' }, BAG] },
    { id: 'Runners', components: [place(0, 0, 0), network, { type: 'script:runners' }] },
    { id: 'Floor', components: [floor, { type: 'collider' }] },
  ],
};
const PREFAB = {
  scripts: { ball: { attributes: {} } },
  objects: [{ id: 'Ball', components: [place(0, 0, 0), network, { type: 'script:ball' }] }],
};
const RUNNER = {
  scripts: { runner: { attributes: { speed: { type: 'number', default: 5 } } } },
  objects: [
    {
      id: 'Runner',
      components: [
        place(0, 0, 0),
        ...[{ type: 'rigidbody' }, { type: 'character-controller' }, network],
        { type: 'script:runner', attributes: { speed: 6 } },
      ],
    },
  ],
};

let folder: string;
let server: ChildProcess | null = null;
let printed = '';
const apps: Application[] = [];

const named = (file: { objects: object[] }): string => {
  const objects = file.objects.map((object) => ({
    ...{ name: (object as { id: string }).id, parent: null, ...object },
  }));
  return JSON.stringify({ ...file, objects });
};

/** One file for the server, as Easel makes it of the scripts of a game. */
async function bundle(): Promise<string> {
  const entry = normalizePath(resolve('rules/server.js'));
  const made = await build({
    ...{ configFile: false, logLevel: 'error', publicDir: false },
    resolve: {
      alias: { playcanvas: resolve('node_modules/playcanvas/build/playcanvas/src/index.js') },
    },
    plugins: [
      {
        name: 'scripts',
        enforce: 'pre',
        // What scripts import from this package is another one on the server.
        resolveId: (id) =>
          id === 'scripts' ? '\0scripts' : id === '../../index.js' ? entry : null,
        load: (id) =>
          id === '\0scripts'
            ? `import { start } from ${JSON.stringify(entry)};
               import * as arena from ${JSON.stringify(resolve('test/scripts/arena.ts'))};
               import * as runner from ${JSON.stringify(resolve('test/scripts/runner.ts'))};
               start(Object.values({ ...arena, ...runner }));`
            : null,
      },
    ],
    build: {
      ...{ write: false, minify: false, target: 'esnext' },
      rolldownOptions: {
        input: 'scripts',
        output: { format: 'iife', codeSplitting: false },
        treeshake: { moduleSideEffects: (id) => id === '\0scripts' },
      },
    },
  });
  return (made as unknown as { output: [{ code: string }] }).output[0].code;
}

beforeAll(async () => {
  folder = mkdtempSync(join(tmpdir(), 'easel-net-rules-'));
  const write = (path: string, text: string | Uint8Array): void => {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), text);
  };
  write('public/scenes/Main.scene.json', named(SCENE));
  write('public/prefabs/Ball.prefab.json', named(PREFAB));
  write('public/prefabs/Runner.prefab.json', named(RUNNER));
  if (canBuild) write('public/easel-net/movement.wasm', buildMovement());
  write('server.json', JSON.stringify({ public: 'public', listen: `127.0.0.1:${PORT}` }));
  write('scripts.js', await bundle());
  const read = (path: string): BodyInit =>
    readFileSync(join(folder, 'public', path)) as unknown as BodyInit;
  vi.stubGlobal('fetch', async (path: string) => new Response(read(path)));
}, 600_000);

vi.setConfig({ testTimeout: 30_000 });

afterEach(async () => {
  for (const app of apps.splice(0)) app.destroy();
  if (server?.kill()) await once(server, 'exit');
  server = null;
  vi.restoreAllMocks();
});
afterAll(() => {
  vi.unstubAllGlobals();
  rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
});

/** A game of one player, with the scene of the server. */
function createGame(): { app: Application; network: Network; arena: Arena; chair: Chair } {
  // Without a page, as the connections of one do not work in tests.
  const canvas = { getBoundingClientRect: () => ({ width: 1, height: 1 }) } as HTMLCanvasElement;
  const app = new Application(canvas, { graphicsDevice: new NullGraphicsDevice(canvas) });
  apps.push(app);
  for (const type of [Arena, Ball, Chair, Runner, Runners]) app.scripts.add(type);
  app.scripts.addSchema('arena', { attributes: fields } as never);
  app.scripts.addSchema('runner', RUNNER.scripts.runner as never);
  const game = new FakeGame(app);
  const add = (entity: Entity, data: object): Bag => new Bag({ app, entity, data: data as never });
  game.start(
    (_, own: { addComponent: (type: string, hooks: object) => void }) =>
      own.addComponent('bags:bag', { add }),
    [Bag.component],
  );
  game.addScene(SCENE.objects as SceneObject[], undefined, 'scenes/Main.scene.json');
  const script = <T>(name: string, type: string): T =>
    game.find(name).script!.get(type) as unknown as T;
  return {
    app,
    network: (app as unknown as { network: Network }).network,
    ...{ arena: script<Arena>('Arena', 'arena'), chair: script<Chair>('Chair', 'chair') },
  };
}

/** Goes on with all games until something is true. */
async function play(isDone: () => boolean): Promise<void> {
  for (let i = 0; i < 200; i++) {
    for (const app of apps) app.update(1 / 60);
    if (isDone()) return;
    await new Promise((done) => setTimeout(done, 16));
  }
  throw new Error(`It did not happen. The server said:\n${printed}`);
}

async function joinServer(
  network: Network,
  options?: object,
  address = `ws://127.0.0.1:${PORT}`,
): Promise<void> {
  let result: unknown = null;
  network.connect(address, options).then(
    () => (result = 'joined'),
    (error: unknown) => (result = error),
  );
  await play(() => result !== null);
  expect(result).toBe('joined');
}

async function startServer(...options: string[]): Promise<void> {
  printed = '';
  server = spawn(PROGRAM, options, { cwd: folder, stdio: ['ignore', 'pipe', 'pipe'] });
  for (const output of [server.stdout!, server.stderr!]) {
    output.setEncoding('utf8').on('data', (text: string) => (printed += text));
  }
  await vi.waitUntil(
    () => printed.includes('is open on port') || server!.exitCode !== null,
    10_000,
  );
}

/** What the rules of the arena said, with entities by their names. */
function saidBy({ said }: Arena): unknown[] {
  return said.map((value) => {
    if (typeof value !== 'object' || value === null) return value;
    if ('script' in value) return `entity ${(value as unknown as Entity).name}`;
    return 'x' in value ? String(value) : value;
  });
}

const EXPECTED = [
  ...['start', 7, 'Goal', '[1, 2, 3]', '90.0', 'entity Chair', 'apple', 'key', 'images/bag.png'],
  ...['joined', false, 'Ada', { color: 'red' }],
  ...['timer', true, 'begin', 4, 'Ada', 'Start', 'Ball', '[3, 1, 0]'],
  ...['ball', 4, true, 'land', 1, 'later', true, true, false, 'stop', true],
];
const ADA = { name: 'Ada', data: { color: 'red' } };

/** The same for every way to play. */
async function followTheScript(game: ReturnType<typeof createGame>): Promise<void> {
  const { app, network, arena } = game;
  await play(() => arena.said.includes('timer'));
  arena.begin(4);
  await play(() => network.players.size === 1 && arena.heardHere.length === 1);
  const isThere = (): boolean => app.root.findByName('Ball') !== null;
  await play(isThere);
  await play(() => arena.said.includes('stop') && !isThere());
  expect(saidBy(arena)).toEqual(EXPECTED);
  expect(arena.heardHere).toEqual(['ball']);
  const bag = bagOf(app.root.findByName('Chair') as Entity);
  expect(bag.seen).toEqual([
    [['apple', null], undefined],
    [
      ['apple', 'key'],
      ['apple', null],
    ],
  ]);
}

it('runs the rules in a game that is played alone', async () => {
  const sockets = vi.spyOn(globalThis, 'WebSocket');
  const game = createGame();
  game.network.playAlone(ADA);
  await followTheScript(game);
  expect(game.network.state).toBe('offline');
  expect(sockets).not.toHaveBeenCalled();
});

it.skipIf(!existsSync(PROGRAM))('runs the same rules on a server', async () => {
  await startServer();
  const game = createGame();
  await joinServer(game.network, ADA);
  await followTheScript(game);
  expect(printed).not.toContain('error');
});

it.skipIf(!existsSync(PROGRAM))('decides once for two players at the same moment', async () => {
  await startServer();
  const games = [createGame(), createGame()];
  for (const { network } of games) await joinServer(network);
  const chairs = games.map(({ chair }) => chair);
  for (const chair of chairs) chair.sit();
  await play(() => chairs.every(({ tries }) => tries === 2));
  const [first, second] = chairs.map(({ sitter }) => sitter);
  expect(first).toBe(second);
  const sitter = games.findIndex(({ network }) => network.playerId === first);
  expect(sitter).toBeGreaterThanOrEqual(0);

  // A mistake ends one call, and what a modified game says none.
  chairs[0]!.fail(3);
  games[0]!.chair.entity.network!.call('chair.fail', ['text']);
  games[0]!.chair.entity.network!.call('chair.missing', []);
  games[sitter]!.network.disconnect();
  const other = chairs[1 - sitter]!;
  await play(() => other.sitter === 0);
  expect(printed).toContain('The script “chair” on “Chair” has an error: Error: Failed 3');
  expect(printed).toContain('did nothing: it takes (count?: number)');
  expect(printed).toContain('did nothing: “Chair” has no such rule');
});

it.skipIf(!existsSync(PROGRAM))(
  'lets a player host next to the server, with the same rules',
  async () => {
    await startServer('--with-companion', '--port', String(PORT + 1));
    const [host, guest, other] = [createGame(), createGame(), createGame()];
    for (const { network } of [host, guest]) network.companion = `ws://127.0.0.1:${PORT + 1}`;
    await joinServer(other.network);

    const ask = async (options: object): Promise<unknown> => {
      let answer: unknown = null;
      host.network.host(options).then(
        (hosted) => (answer = hosted.address),
        (error: Error) => (answer = error.message),
      );
      await play(() => answer !== null);
      return answer;
    };
    expect(await ask({ relay: 'steam' })).toContain('Set "steamApp" in server/server.json');
    // The server has the port that others on the network would use.
    const address = await ask({ ...ADA, lan: true });
    expect(address).toMatch(/^ws:/);
    await joinServer(guest.network, {}, address as string);
    await play(() => host.network.players.size === 2);
    expect(host.network.isHost).toBe(true);

    guest.chair.sit();
    await play(() => host.chair.sitter !== 0);
    expect(host.chair.sitter).toBe(guest.network.playerId);
    expect([other.network.players.size, other.chair.sitter]).toEqual([1, 0]);
  },
);

/** The game moves its character at once, with the same steps as the rules. */
async function run({ app, network }: ReturnType<typeof createGame>): Promise<number[]> {
  await play(() => app.root.findByName('Runner') !== null);
  const entity = app.root.findByName('Runner') as Entity;
  const own = entity.network!;
  const runner = entity.script!.get('runner') as unknown as Runner;
  await play(() => own.isPredicted && own.isGrounded);
  const corrections: number[] = [];
  own.on('corrected', (metres: number) => corrections.push(metres));

  let steps = 0;
  await play(() => {
    own.sendInput({ x: Math.sin(steps / 9), z: Math.cos(steps / 14), jump: steps % 40 === 0 });
    return ++steps > 120;
  });
  expect(runner.drift.length()).toBeGreaterThan(1);
  // What rules do to it, its game cannot know before.
  own.sendInput({ x: 1 });
  // The server is behind, so it still speeds up when the game is nearly there.
  await play(() => own.isGrounded && runner.fall <= 0 && Math.abs(runner.drift.x - 6) < 0.0001);
  const before = [...corrections];
  runner.throwUp(20);
  await play(() => entity.getPosition().y > 5);
  expect(runner.heard[1]).toBeCloseTo(6, 1);
  expect(Math.abs(runner.heard[0]! - entity.getPosition().x)).toBeLessThan(6);
  if (network.isOnline) expect(corrections.length).toBeGreaterThan(before.length);
  return before;
}
const RUNS = { data: { runs: true } };

it.runIf(canBuild)('moves a character with a script in a game that is played alone', async () => {
  const errors = vi.spyOn(console, 'error');
  const game = createGame();
  game.network.playAlone(RUNS);
  expect(await run(game)).toEqual([]);
  expect(errors).not.toHaveBeenCalled();
});

it.runIf(canBuild && existsSync(PROGRAM))('moves it like the server does', async () => {
  const errors = vi.spyOn(console, 'error');
  await startServer();
  const game = createGame();
  await joinServer(game.network, RUNS);
  expect(await run(game)).toEqual([]);
  expect(errors).not.toHaveBeenCalled();
  expect(printed).not.toContain('error');
});
