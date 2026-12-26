// @vitest-environment node
// The same scripts in a game that is played alone, and on a real server.
import { resolve } from 'node:path';
import { Vec3, type Entity } from 'playcanvas';
import { afterAll, afterEach, beforeAll, expect, it, vi } from 'vitest';
import { buildMovement, canBuild } from './build-movement.js';
import { type SceneObject } from './fake-game';
import { hasServer, Playground, type Playing } from './playground';
import { Arena, Bag, bagOf, Ball, Chair } from './scripts/arena';
import { Match } from './scripts/match';
import { Runner, Runners } from './scripts/runner';

const PORT = 17843;
/** Steps per second that a game can choose. */
const RATES = [60, 30];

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
        { ...network, viewDistance: -1 },
        { type: 'script:arena', attributes: { goal: 'Goal', power: 7 } },
      ],
    },
    { id: 'Goal', components: [place(1, 2, 3)] },
    { id: 'Start', tags: ['spawn-point'], components: [place(3, 1, 0)] },
    { id: 'Chair', components: [place(0, 0, 5), network, { type: 'script:chair' }, BAG] },
    { id: 'Runners', components: [place(0, 0, 0), network, { type: 'script:runners' }] },
    { id: 'Match', components: [place(0, 0, 0), network, { type: 'script:match' }] },
    { id: 'Vase', components: [place(0, 0, 9), network] },
    { id: 'Floor', components: [floor, { type: 'collider' }] },
  ],
};
/** Where some of the objects are too, with the same ids, and the floor is higher. */
const NEXT = 'scenes/Next.scene.json';
const NEXT_SCENE = {
  scripts: { match: { attributes: {} } },
  objects: [
    { id: 'Match', components: [place(0, 0, 0), network, { type: 'script:match' }] },
    { id: 'Runners', components: [place(0, 0, 0), network, { type: 'script:runners' }] },
    { id: 'Floor', components: [{ ...floor, position: [0, 1.5, 0] }, { type: 'collider' }] },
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

let ground: Playground;

beforeAll(async () => {
  ground = new Playground({
    port: PORT,
    scene: SCENE,
    prefabs: {
      ...{ 'prefabs/Ball.prefab.json': PREFAB, 'prefabs/Runner.prefab.json': RUNNER },
      [NEXT]: NEXT_SCENE,
    },
    prepare(app, game) {
      for (const type of [Arena, Ball, Chair, Match, Runner, Runners]) app.scripts.add(type);
      app.scripts.addSchema('arena', { attributes: fields } as never);
      app.scripts.addSchema('runner', RUNNER.scripts.runner as never);
      const add = (entity: Entity, data: object): Bag =>
        new Bag({ app, entity, data: data as never });
      game.start(
        (_, own: { addComponent: (type: string, hooks: object) => void }) =>
          own.addComponent('bags:bag', { add }),
        [Bag.component],
      );
    },
  });
  if (canBuild) ground.write('public/easel-net/movement.wasm', buildMovement());
  await ground.bundle(
    ['arena', 'match', 'runner'].map((name) => resolve(`test/scripts/${name}.ts`)),
  );
}, 600_000);

vi.setConfig({ testTimeout: 30_000 });

afterEach(async () => {
  await ground.stop();
  vi.restoreAllMocks();
});
afterAll(() => ground.remove());

const play = (isDone: () => boolean): Promise<void> => ground.play(isDone);

function createGame(tickRate?: number): Playing & { arena: Arena; chair: Chair } {
  const playing = ground.createGame(tickRate);
  const script = <T>(name: string, type: string): T =>
    playing.game.find(name).script!.get(type) as unknown as T;
  return {
    ...playing,
    ...{ arena: script<Arena>('Arena', 'arena'), chair: script<Chair>('Chair', 'chair') },
  };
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
  ...['Vase', 'gone', 'gone'],
];
const ADA = { name: 'Ada', data: { color: 'red' } };

/** The same for every way to play. */
async function followTheScript(game: ReturnType<typeof createGame>): Promise<void> {
  const { app, network, arena } = game;
  await play(() => arena.said.includes('timer'));
  arena.begin(4);
  await play(() => network.players.size === 1 && arena.heardHere.length === 1);
  const isThere = (name: string): boolean => !!app.root.findByName(name)?.enabled;
  await play(() => isThere('Ball'));
  const [ball, vase] = ['Ball', 'Vase'].map((name) => app.root.findByName(name) as Entity);
  await play(() => arena.said.includes('stop') && !isThere('Ball'));
  // Games can ask for what is not there anymore. With a server, one of the scene is only hidden.
  arena.smash(vase!);
  await play(() => arena.said.includes('Vase') && !isThere('Vase'));
  for (const entity of [vase!, ball!]) arena.smash(entity);
  await play(() => arena.said.length === EXPECTED.length);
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

it.each(RATES)('runs the rules in a game that is played alone, at %i', async (rate) => {
  ground.tickRate = rate;
  const sockets = vi.spyOn(globalThis, 'WebSocket');
  const game = createGame();
  game.network.playAlone(ADA);
  await followTheScript(game);
  expect(game.network.state).toBe('offline');
  expect(sockets).not.toHaveBeenCalled();
});

it.runIf(hasServer).each(RATES)('runs the same rules on a server, at %i', async (rate) => {
  ground.tickRate = rate;
  await ground.startServer();
  const game = createGame();
  await ground.join(game, ADA);
  await followTheScript(game);
  expect(ground.printed).not.toContain('error');
});

it.runIf(hasServer)('decides once for two players at the same moment', async () => {
  await ground.startServer();
  const games = [createGame(), createGame()];
  for (const game of games) await ground.join(game);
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
  expect(ground.printed).toContain('The script “chair” on “Chair” has an error: Error: Failed 3');
  expect(ground.printed).toContain('did nothing: it takes (count?: number)');
  expect(ground.printed).toContain('did nothing: “Chair” has no such rule');
});

it.runIf(hasServer)('lets a player host next to the server, with the same rules', async () => {
  await ground.startServer('--with-companion', '--port', String(PORT + 1));
  const [host, guest, other] = [createGame(), createGame(), createGame()];
  for (const { network } of [host, guest]) network.companion = `ws://127.0.0.1:${PORT + 1}`;
  await ground.join(other);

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
  await ground.join(guest, {}, address as string);
  await play(() => host.network.players.size === 2);
  expect(host.network.isHost).toBe(true);

  guest.chair.sit();
  await play(() => host.chair.sitter !== 0);
  expect(host.chair.sitter).toBe(guest.network.playerId);
  expect([other.network.players.size, other.chair.sitter]).toEqual([1, 0]);
});

it.runIf(hasServer)('lets rules say from where a player hears of things', async () => {
  const warnings = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  const settings = { public: 'public', listen: `127.0.0.1:${PORT}`, viewDistance: 50 };
  ground.write('near.json', JSON.stringify(settings));
  await ground.startServer('--config', 'near.json');
  const [ada, bob] = [createGame(), createGame()];
  await ground.join(ada, { data: { from: [0, 0, 0] } });
  await ground.join(bob, { data: { from: [900, 0, 0] } });
  const isFar = ({ chair }: typeof ada): boolean => chair.entity.network!.isFar;
  expect([isFar(ada), isFar(bob)]).toEqual([false, true]);
  // The stage is the whole game, so everybody hears of it.
  expect(bob.arena.entity.network!.isFar).toBe(false);
  bob.chair.sit();
  expect(warnings.mock.lastCall![0]).toContain('because it is too far away from this player');

  ada.chair.sit();
  await play(() => ada.chair.sitter === ada.network.playerId);
  await play(() => bob.arena.said.length === ada.arena.said.length);
  expect(bob.chair.sitter).toBe(0);
  // What is far away is nothing for rules, and an entity that they know is followed.
  bob.arena.show(bob.network.playerId, bob.chair.entity);
  bob.arena.show(bob.network.playerId, new Vec3(0, 0, 49));
  await play(() => !isFar(bob));
  expect(bob.chair.sitter).toBe(ada.network.playerId);
  ada.arena.show(bob.network.playerId, new Vec3(0, 0, 900));
  await play(() => isFar(bob));
  ada.arena.show(bob.network.playerId, ada.chair.entity);
  await play(() => !isFar(bob));
  expect(ground.printed).not.toContain('error');
});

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
  let fastest = 0;
  await play(() => {
    fastest = Math.max(fastest, runner.drift.length());
    own.sendInput({ x: Math.sin(steps / 9), z: Math.cos(steps / 14), jump: steps % 40 === 0 });
    return ++steps > 120;
  });
  expect(fastest).toBeGreaterThan(5);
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

it.runIf(canBuild).each(RATES)(
  'moves a character with a script in a game that is played alone, at %i',
  async (rate) => {
    ground.tickRate = rate;
    const errors = vi.spyOn(console, 'error');
    const game = createGame();
    game.network.playAlone(RUNS);
    expect(await run(game)).toEqual([]);
    expect(errors).not.toHaveBeenCalled();
  },
);

it.runIf(canBuild && hasServer).each(RATES)(
  'moves it like the server does, at %i',
  async (rate) => {
    ground.tickRate = rate;
    const errors = vi.spyOn(console, 'error');
    await ground.startServer();
    const game = createGame();
    await ground.join(game, RUNS);
    expect(await run(game)).toEqual([]);
    expect(errors).not.toHaveBeenCalled();
    expect(ground.printed).not.toContain('error');
  },
);

it.runIf(canBuild && hasServer).each(RATES)(
  'takes the %i steps of its server, whatever its own settings say',
  async (rate) => {
    const errors = vi.spyOn(console, 'error');
    const warnings = vi.spyOn(console, 'warn');
    const own = 90 - rate;
    ground.tickRate = rate;
    await ground.startServer();
    const game = createGame(own);
    game.network.playAlone(RUNS);
    await play(() => game.app.root.findByName('Runner') !== null);
    expect([game.network.tickRate, game.game.tickRate]).toEqual([own, own]);

    await ground.join(game, RUNS);
    expect([game.network.tickRate, game.game.tickRate]).toEqual([rate, rate]);
    expect(await run(game)).toEqual([]);

    game.network.disconnect();
    expect([game.network.tickRate, game.game.tickRate]).toEqual([own, own]);
    // It goes on alone, with its own steps.
    game.network.playAlone(RUNS);
    expect(await run(game)).toEqual([]);
    expect(errors).not.toHaveBeenCalled();
    expect(warnings).not.toHaveBeenCalled();
  },
);

const matchOf = ({ app }: Playing): Match =>
  (app.root.findByName('Match') as Entity).script!.get('match') as unknown as Match;

/** Everyone goes to the next scene and back, and plays on there. The last one arrives like the others. */
async function changeScenes(...games: ReturnType<typeof createGame>[]): Promise<void> {
  const said = games.map(() => [] as string[]);
  for (const [i, { network }] of games.entries()) {
    for (const event of ['scenechange', 'sceneready', 'playerjoin', 'playerleave', 'disconnected'])
      network.on(event, (about) => said[i]!.push(`${event} ${about}`));
    network.on('rpc:over', (scene) => said[i]!.push(`over ${scene}`));
  }
  const [first] = games as [(typeof games)[0]];
  const ids = games.map(({ network }) => network.playerId);
  const isThere = (scene: string) => () =>
    games.every(({ network }) => network.scene === scene && !network.isLoading) &&
    games.every((game) => matchOf(game).about.length === 3 + 2 * games.length);
  await run(first);

  matchOf(first).go('scenes/None.scene.json');
  matchOf(first).win(NEXT);
  await play(isThere(NEXT));
  const events = [`over ${MAIN}`, `scenechange ${NEXT}`, `sceneready ${NEXT}`];
  expect(said.map((all) => all.splice(0))).toEqual(games.map(() => events));
  for (const game of games) {
    const [scene, there, loading, ...arrived] = matchOf(game).about;
    // Nobody is there at its start.
    expect([scene, there, loading]).toEqual([NEXT, 0, games.length]);
    const points = games.map((_, i) => (i === 0 ? 1 : 0));
    const names = games.map(({ network }) => network.players.get(network.playerId)!.name);
    const pairs = names.map((name, i) => [name, points[i]]);
    expect(arrived).toEqual(expect.arrayContaining(pairs.flat()));
    expect(game.app.root.findByName('Chair')).toBeNull();
    expect(game.app.root.find('name', 'Floor')).toHaveLength(1);
    expect(game.network.players.size).toBe(games.length);
  }
  expect(games.map(({ network }) => network.playerId)).toEqual(ids);
  // The character stands on the floor of this scene, for its player and the server.
  expect(await run(first)).toEqual([]);
  expect(first.app.root.findByName('Runner')!.getPosition().y).toBeGreaterThan(1.9);

  matchOf(first).win(MAIN);
  await play(isThere(MAIN));
  expect(await run(first)).toEqual([]);
}
const MAIN = 'scenes/Main.scene.json';

it.runIf(canBuild)('goes to other scenes in a game that is played alone', async () => {
  const errors = vi.spyOn(console, 'error').mockReturnValue();
  const game = createGame();
  game.network.playAlone({ name: 'Ada', ...RUNS });
  await changeScenes(game);
  expect(errors.mock.calls.map(([text]) => text)).toEqual([
    'The game stays in its scene, as scenes/None.scene.json cannot be loaded:',
  ]);
});

it.runIf(canBuild && hasServer)('goes to other scenes with everyone on a server', async () => {
  const errors = vi.spyOn(console, 'error');
  await ground.startServer();
  const [ada, bob] = [createGame(), createGame()];
  await ground.join(ada, { name: 'Ada', ...RUNS });
  await ground.join(bob, { name: 'Bob' });
  await changeScenes(ada, bob);
  expect(errors).not.toHaveBeenCalled();
  expect(ground.printed).toContain('Cannot read scenes/None.scene.json');
  expect(ground.printed).toContain(`The scene is ${NEXT} now`);

  // Who joins later comes to the scene that is played now, whatever they had before.
  matchOf(ada).win(NEXT);
  await play(() => ada.network.scene === NEXT && !ada.network.isLoading);
  const eve = createGame();
  await ground.join(eve, { name: 'Eve' });
  expect(eve.network.scene).toBe(NEXT);
  expect(eve.app.root.findByName('Chair')).toBeNull();
  await play(() => matchOf(bob).about.includes('Eve'));
});

it.runIf(canBuild && hasServer).each(RATES)(
  'goes to other scenes with those a player hosts, at %i',
  async (rate) => {
    ground.tickRate = rate;
    await ground.startServer('--with-companion', '--port', String(PORT + 1));
    const [host, guest] = [createGame(), createGame()];
    for (const { network } of [host, guest]) network.companion = `ws://127.0.0.1:${PORT + 1}`;
    let address = '';
    void host.network.host({ name: 'Ada', ...RUNS }).then((hosted) => (address = hosted.address));
    await play(() => address !== '');
    await ground.join(guest, { name: 'Bob' }, address);
    await changeScenes(host, guest);
    expect(host.network.isHost).toBe(true);
    expect([host, guest].map(({ game }) => game.tickRate)).toEqual([rate, rate]);
  },
);
