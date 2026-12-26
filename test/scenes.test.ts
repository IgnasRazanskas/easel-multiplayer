// @vitest-environment jsdom
// How a game gets to the scene of its server, when it joins and whenever the rules change it.
import { Application, Entity, NullGraphicsDevice, Script } from 'playcanvas';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Network } from '../index.js';
import vectors from '../server/crates/easel-net/tests/protocol-vectors.json';
import { encodeTransforms } from '../network-protocol.js';
import { bodyOf, FakeGame, type SceneObject } from './fake-game';
import { FakeSocket, type Message } from './fake-socket';

const [MENU, MAIN, ARENA] = ['Menu', 'Main', 'Arena'].map(
  (name) => `scenes/${name}.scene.json`,
) as [string, string, string];
const PLAYER = 'prefabs/Player.prefab.json';

let app: Application;
let game: FakeGame;
let network: Network;
let sockets: FakeSocket[];
let clock: number;
let files: Record<string, SceneObject[] | Promise<SceneObject[]>>;
/** What scripts saw when they started, and events. */
let said: unknown[];

const object = (id: string, ...components: SceneObject['components']): SceneObject => ({
  id,
  components: [{ type: 'transform', position: [0, 0, 0] }, ...components],
});
const networked = { type: 'network-object' };
const probe = { type: 'script:probe' };
const welcome = { ...vectors.server[0]!, scene: MAIN, turn: 0, time: 100 };
const ready = { t: 'ready' };

const spawned = (id: number, more: Message): Message => ({
  t: 'spawn',
  object: {
    ...{ id, owner: 0, authority: 'server', vars: {} },
    ...{ position: [0, 0, 0], rotation: [0, 0, 0, 1], scale: [1, 1, 1] },
    ...more,
  },
});
const playerOf = (id: number): Message =>
  spawned(id, { prefab: PLAYER, owner: 1, authority: 'owner' });

const tick = (count = 1): void => {
  for (let i = 0; i < count; i++) {
    clock += 1 / 60;
    app.fire('update', 1 / 60);
  }
};
const settle = async (): Promise<void> => {
  for (let i = 0; i < 40; i++) await Promise.resolve();
};
const count = (name: string): number => app.root.find('name', name).length;
const idOf = (name: string): number => game.find(name).network!.id;
const socketOf = (): FakeSocket => sockets.at(-1)!;

beforeEach(() => {
  const canvas = document.createElement('canvas');
  app = new Application(canvas, { graphicsDevice: new NullGraphicsDevice(canvas) });
  app.start();
  clock = 1000;
  sockets = [];
  said = [];
  game = new FakeGame(app);
  network = app.network;
  network.now = () => clock;
  network.openSocket = (url) => {
    const socket = new FakeSocket(url);
    sockets.push(socket);
    return socket as unknown as WebSocket;
  };
  files = {
    [MENU]: [object('Button')],
    [MAIN]: [object('Crate', networked, { type: 'rigidbody' }, probe), object('Rock', networked)],
    // The same ids, as in a copy of a scene.
    [ARENA]: [object('Crate', networked, probe), object('Pillar')],
    [PLAYER]: [object('Player', networked, probe)],
  };
  vi.stubGlobal('fetch', async (path: string) => {
    const objects = await files[path];
    return new Response(JSON.stringify({ objects }), { status: objects ? 200 : 404 });
  });
  app.scripts.add(
    class Probe extends Script {
      static override scriptName = 'probe';
      initialize() {
        const { name } = this.entity;
        said.push([name, this.entity.network!.id, network.scene, count('Crate')]);
        network.on('rpc:hello', (text) => said.push([name, 'hears', text]), this);
        this.on('destroy', () => network.off('rpc:hello', undefined, this));
      }
    },
  );
  for (const event of ['connected', 'disconnected', 'scenechange', 'sceneready']) {
    network.on(event, (about) => said.push(event === 'connected' ? event : `${event} ${about}`));
  }
});
afterEach(() => {
  app.destroy();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const connect = (...messages: Message[]): Promise<Network> => {
  const joined = network.connect('ws://test');
  socketOf().open();
  socketOf().say(welcome, ...messages);
  return joined;
};
const sceneOf = (scene: string, turn: number): Message => ({ t: 'scene', scene, turn, time: 0 });

it('loads the scene of the server when it joins, instead of what was there', async () => {
  await game.loadScene(MENU);
  const own = new Entity('Own', app);
  app.root.addChild(own);
  const joined = connect(
    spawned(3, { scene: 'Crate' }),
    playerOf(7),
    { t: 'rpc', id: 0, name: 'hello', args: 'Mind the doors', from: 0 },
    ready,
  );
  expect(network.isLoading).toBe(true);
  await settle();
  await joined;
  expect(network.isLoading).toBe(false);
  expect(game.shown).toEqual([`show ${MAIN}`, `hide ${MAIN}`]);
  expect([count('Button'), count('Crate'), count('Own')]).toEqual([0, 1, 1]);
  // The scripts of the scene start first, and all know what they are for the server by then.
  expect(said).toEqual([['Crate', 3, MAIN, 1], ['Player', 7, MAIN, 1], 'connected']);
  expect(game.find('Rock').enabled).toBe(false); // the server did not name it
  tick();
  expect(said.slice(3)).toEqual([
    ['Crate', 'hears', 'Mind the doors'],
    ['Player', 'hears', 'Mind the doors'],
  ]);
});

it('never loads a scene twice', async () => {
  const joinWith = async (): Promise<void> => {
    await connect(spawned(3, { scene: 'Crate' }), ready);
    // As games did it before the network could, and still can.
    const root = await game.loadScene(network.scene!);
    expect([count('Crate'), idOf('Crate')]).toEqual([1, 3]);
    expect(await game.loadScene(MAIN)).toBe(root);
    expect(count('Crate')).toBe(1);
    network.disconnect();
    root.destroy();
  };
  await joinWith();
  expect(game.shown.splice(0)).toHaveLength(2);
  await game.loadScene(MAIN); // it is there already
  await joinWith();
  void game.loadScene(MAIN); // it is on its way
  await joinWith();
  expect(game.shown).toEqual([]);
  // The game wants it while the network loads it.
  const joined = connect(ready);
  await Promise.resolve();
  const root = game.loadScene(MAIN);
  await joined;
  expect(await root).toBe(await game.findScene(MAIN));
  expect(count('Crate')).toBe(1);
  // Alone, the game does what it wants.
  network.disconnect();
  expect(await game.loadScene(MAIN)).not.toBe(await root);
});

it('goes to another scene with its server, and plays on there', async () => {
  await connect(spawned(3, { scene: 'Crate' }), playerOf(7), ready);
  const gone: string[] = [];
  network.on('despawn', ({ name }: Entity) => gone.push(name));
  network.on('scenechange', () => said.push(['still there', count('Crate'), idOf('Player')]));
  const { players, playerId } = network;
  tick();
  said.length = 0;
  const socket = socketOf();
  socket.say({ t: 'pong', time: clock, server: 500 });
  const pinged = clock;
  clock += 5;

  socket.say(sceneOf(ARENA, 1));
  expect(said.splice(0)).toEqual([`scenechange ${ARENA}`, ['still there', 1, 7]]);
  expect(gone).toEqual(['Crate', 'Player']);
  expect([network.isOnline, network.isLoading, count('Player')]).toEqual([true, true, 0]);
  // This was on its way since before, and is about the old one.
  const [late] = encodeTransforms(101, [{ id: 3, position: [9, 9, 9] }]);
  socket.onmessage!({ data: late! });
  socket.sent = [];
  await settle();
  socket.say(spawned(12, { scene: 'Crate', position: [0, 2, 0] }), playerOf(13), ready);
  socket.say({ t: 'pong', time: pinged, server: 505 });
  await settle();
  expect(socket.sent[0]).toEqual({ t: 'entered', turn: 1 });
  expect(said).toEqual([['Crate', 12, ARENA, 1], ['Player', 13, ARENA, 1], `sceneready ${ARENA}`]);
  expect([count('Pillar'), count('Rock'), count('Crate')]).toEqual([1, 0, 1]);
  expect([network.players, network.playerId, network.scene]).toEqual([players, playerId, ARENA]);
  // The clock began anew, and an answer to a ping of before says nothing about it.
  expect(network.time).toBeCloseTo(0, 5);

  game.find('Player').setPosition(4, 0, 0);
  socket.transforms = [];
  tick(10);
  expect(socket.transforms.at(-1)).toMatchObject({ id: 13, position: [4, 0, 0] });
  // The same scene from its start is new as well.
  const old = game.find('Pillar');
  socket.say(sceneOf(ARENA, 2), spawned(21, { scene: 'Crate' }), ready);
  await settle();
  expect(game.find('Pillar')).not.toBe(old);
  expect([count('Pillar'), idOf('Crate'), count('Player')]).toEqual([1, 21, 0]);
});

it('stays with its server when a scene connects each time that it starts', async () => {
  const results: unknown[] = [];
  app.scripts.add(
    class Joins extends Script {
      static override scriptName = 'joins';
      initialize() {
        void network.connect('test', { name: 'Ada' }).then((result) => results.push(result));
      }
    },
  );
  files[MAIN] = [object('Crate', networked, probe, { type: 'script:joins' })];
  await game.loadScene(MAIN);
  socketOf().open();
  socketOf().say(welcome, spawned(3, { scene: 'Crate' }), ready);
  await settle();
  expect(results).toEqual([network]);
  socketOf().say(sceneOf(MAIN, 1), spawned(5, { scene: 'Crate' }), ready);
  await settle();
  expect(results).toEqual([network, network]);
  expect(sockets).toHaveLength(1);
  expect([network.playerId, idOf('Crate'), count('Crate')]).toEqual([1, 5, 1]);
  // Somewhere else, or after it left, it does connect.
  network.connect('ws://other').catch(() => undefined);
  network.disconnect();
  network.connect('ws://other').catch(() => undefined);
  expect(sockets.map(({ url }) => url)).toEqual(['ws://test', 'ws://other', 'ws://other']);
});

it('only gets to the last of several scenes', async () => {
  let load: (objects: SceneObject[]) => void = () => undefined;
  const objects = files[MAIN] as SceneObject[];
  files[MAIN] = new Promise((resolve) => (load = resolve));
  const joined = connect();
  await settle();
  const socket = socketOf();
  // The first one still loads, and the second waits for the server.
  socket.say(sceneOf(ARENA, 1));
  await settle();
  expect(socket.sent.filter(({ t }) => t === 'entered')).toEqual([{ t: 'entered', turn: 1 }]);
  files[MAIN] = objects;
  load(objects);
  socket.say(sceneOf(MAIN, 2), spawned(9, { scene: 'Crate' }), ready);
  await joined;
  expect([count('Crate'), idOf('Crate'), count('Pillar')]).toEqual([1, 9, 0]);
  expect(said).toEqual([['Crate', 9, MAIN, 1], 'connected']);
  expect(game.shown).toEqual([
    ...[`show ${MAIN}`, `hide ${MAIN}`, `show ${ARENA}`, `hide ${ARENA}`],
    ...[`show ${MAIN}`, `hide ${MAIN}`],
  ]);
});

it('stays in its scene without a server if the next cannot be loaded', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  vi.spyOn(console, 'error').mockReturnValue();
  await connect(spawned(3, { scene: 'Crate', position: [0, 5, 0] }), playerOf(7), ready);
  expect(game.find('Rock').enabled).toBe(false);
  said.length = 0;
  delete files[ARENA];
  socketOf().say(sceneOf(ARENA, 1));
  await vi.advanceTimersByTimeAsync(400);
  expect(network.isOnline).toBe(true);
  await vi.advanceTimersByTimeAsync(4000);
  expect(network.state).toBe('offline');
  expect(said[1]).toMatch(/^disconnected The scene of the server cannot be loaded: .*Arena/);
  // Everything of it is there again, and moves here.
  expect([count('Crate'), game.find('Crate').enabled]).toEqual([1, true]);
  expect(game.find('Rock').enabled).toBe(true);
  expect(bodyOf(game.find('Crate')).remote).toBe(false);
  expect(game.shown.at(-1)).toBe(`hide ${ARENA}`);
});

it('is in one whole scene if the server ends on the way', async () => {
  await game.loadScene(MENU);
  // Before anything is read, the menu is still the best place.
  const first = connect();
  socketOf().close('The server ends.');
  await expect(first).rejects.toThrow('The server ends.');
  await settle();
  expect([count('Button'), count('Crate'), network.isLoading]).toEqual([1, 0, false]);

  // Afterwards the new scene is all that there is.
  const second = connect();
  second.catch(() => undefined);
  await settle();
  expect(count('Button')).toBe(0);
  socketOf().close();
  await settle();
  expect([count('Crate'), game.find('Crate').enabled, network.isLoading]).toEqual([1, true, false]);
  expect(said).toEqual([['Crate', 0, null, 1]]);

  // Unless the game has something better to show.
  (await game.findScene(MAIN))!.destroy();
  const third = connect().catch(() => game.loadScene(MENU));
  await settle();
  network.disconnect();
  await third;
  await settle();
  expect([count('Button'), count('Crate'), network.isLoading]).toEqual([1, 0, false]);
});
