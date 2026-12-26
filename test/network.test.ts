// @vitest-environment jsdom
import { readFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';
import { Application, NullGraphicsDevice, Quat, Script, Vec3, type Entity } from 'playcanvas';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import {
  NetworkScript,
  type Network,
  type NetworkGame,
  type NetworkObject,
  type NetworkObjectScope,
} from '../index.js';
import {
  applyChanges,
  decodePacket,
  encodeTransforms,
  PACKED,
  unpackMessages,
} from '../network-protocol.js';
import vectors from '../server/crates/easel-net/tests/protocol-vectors.json';
import { bodyOf, FakeGame, type SceneObject } from './fake-game';
import { FakeSocket, type Message } from './fake-socket';

let app: Application;
let game: FakeGame;
let network: Network;
let sockets: FakeSocket[];
let clock: number;

const object = (id: string, ...components: SceneObject['components']): SceneObject => ({
  id,
  components,
});
const crate = object(
  'Crate',
  { type: 'transform', position: [0, 5, 0] },
  { type: 'rigidbody' },
  { type: 'network-object' },
);
const player = object(
  'Player',
  { type: 'rigidbody', gravityScale: 0 },
  { type: 'network-object', authority: 'owner' },
  { type: 'script:probe' },
);

const spawned = (id: number, more: Message): Message => ({
  t: 'spawn',
  object: {
    id,
    owner: 0,
    authority: 'server',
    position: [0, 0, 0],
    rotation: [0, 0, 0, 1],
    scale: [1, 1, 1],
    vars: {},
    ...more,
  },
});
const playerOf = (id: number, owner: number): Message =>
  spawned(id, { prefab: 'prefabs/Player.prefab.json', owner, authority: 'owner' });
const welcome = { ...vectors.server[0]!, time: 100 };

const tick = (seconds = 0.05): void => {
  for (let left = seconds; left > 0.0001; left -= 1 / 60) {
    clock += 1 / 60;
    app.fire('update', 1 / 60);
  }
};
const networkOf = (name: string): NetworkObject => (app.root.findByName(name) as Entity).network!;

beforeEach(() => {
  const canvas = document.createElement('canvas');
  app = new Application(canvas, { graphicsDevice: new NullGraphicsDevice(canvas) });
  clock = 1000;
  sockets = [];
  game = new FakeGame(app);
  network = app.network;
  network.now = () => clock;
  network.openSocket = (url) => {
    const socket = new FakeSocket(url);
    sockets.push(socket);
    return socket as unknown as WebSocket;
  };
  const prefab = { format: 'easel-prefab', version: 1, objects: [player] };
  const files: Record<string, object> = {
    'prefabs/Player.prefab.json': prefab,
    'scenes/Main.scene.json': { objects: [] },
  };
  vi.stubGlobal('fetch', async (path: string) => {
    const file = files[path];
    return new Response(JSON.stringify(file), { status: file ? 200 : 404 });
  });
  // Says what a script knows about the network when it starts.
  app.scripts.add(
    class Probe extends Script {
      static override scriptName = 'probe';
      started = '';
      initialize() {
        const { id, isOwner, vars } = this.entity.network!;
        this.started = JSON.stringify({ id, isOwner, vars });
      }
    },
  );
});
afterEach(() => {
  app.destroy();
  vi.unstubAllGlobals();
});

async function join(...messages: Message[]): Promise<FakeSocket> {
  const joined = network.connect('ws://test');
  const socket = sockets.at(-1)!;
  socket.open();
  socket.say(welcome, ...messages, { t: 'ready' });
  await joined;
  return socket;
}

it('reads and writes the same packets as the Rust crates', () => {
  const { time, transforms, hex } = vectors.transforms;
  const [packet, ...others] = encodeTransforms(time, transforms);
  expect(others).toEqual([]);
  const bytes = hex.match(/../g)!.map((byte) => parseInt(byte, 16));
  expect([...packet!]).toEqual(bytes);
  const read = decodePacket(Uint8Array.from(bytes));
  expect(read.time).toBe(time);
  for (const [i, { rotation, ...others }] of transforms.entries()) {
    const { rotation: turned, ...exact } = read.transforms![i]!;
    expect(exact).toEqual(others);
    expect(turned?.length).toBe(rotation?.length);
    // It is the same rotation if all parts have the other sign.
    const sign = Math.sign((turned?.[3] ?? 1) * (rotation?.[3] ?? 1));
    turned?.forEach((value, part) => expect(value * sign).toBeCloseTo(rotation![part]!, 4));
  }
  // The server reads the rotations of scenes like the engine does.
  for (const { degrees, quaternion } of vectors.euler) {
    const [x, y, z] = degrees as [number, number, number];
    const turned = new Quat().setFromEulerAngles(x, y, z);
    [turned.x, turned.y, turned.z, turned.w].forEach((value, i) =>
      expect(value).toBeCloseTo(quaternion[i]!, 5),
    );
  }
  const many = Array.from({ length: 300 }, (_, i) => ({ id: i * 100, position: [i, i, 1 - i] }));
  const packets = encodeTransforms(1, many);
  expect(packets.length).toBeGreaterThan(1);
  expect(Math.max(...packets.map((p) => p.length))).toBeLessThanOrEqual(1150);
  expect(packets.flatMap((p) => decodePacket(p).transforms)).toEqual(many);
});

it('comes to the same values as the Rust crates from what changed', () => {
  // Not imported, because `__proto__` is something else in a module.
  const file = readFileSync('server/crates/easel-net/tests/changes.json', 'utf8');
  type Case = { what: string; old: unknown; new: unknown; value: unknown; edits: unknown };
  const { changes, unfit } = JSON.parse(file) as Record<'changes' | 'unfit', Case[]>;
  for (const { what, old, new: wanted, edits } of changes) {
    applyChanges(old, edits);
    // As texts, because the keys have to be in the same order too.
    expect(JSON.stringify(old), what).toBe(JSON.stringify(wanted));
  }
  for (const { what, value, edits } of unfit) {
    expect(() => applyChanges(value, edits), what).toThrow('do not fit');
  }
  expect(({} as { name?: string }).name).toBeUndefined();
  const many = Array.from({ length: 300_000 }, (_, i) => i);
  const list = ['first', 'last'];
  applyChanges(list, [[[], 1, 0, ...many]]);
  expect([list.length, list[1], list.at(-1)]).toEqual([300_002, 0, 'last']);
});

/** Many messages in one packet, as a server sends them to someone who joins. */
const pack = (messages: unknown): Uint8Array =>
  Buffer.concat([Buffer.from([PACKED]), deflateSync(JSON.stringify(messages))]);

it('sends where things are as exactly as the server wants, in tiny and huge worlds', () => {
  const sizeOf = (place: number, precision?: number): number => {
    const position = [place, 0, -place];
    const [packet] = encodeTransforms(1, [{ id: 1, position, rotation: [0, 1, 0, 0] }], precision);
    const [read] = decodePacket(packet!).transforms!;
    for (const [i, value] of read!.position!.entries()) {
      expect(Math.abs(value - position[i]!)).toBeLessThanOrEqual((precision ?? 0.0005) / 2);
    }
    return packet!.length;
  };
  expect(sizeOf(300.123)).toBe(10 + 1 + 1 + 3 + 1 + 3 + 2);
  expect(sizeOf(0.012345, 0.00001)).toBeLessThan(20);
  expect(sizeOf(4.2e7, 10)).toBeLessThan(26);
  // What is no place is left out, and does not become the middle of the world.
  const [broken] = encodeTransforms(1, [{ id: 1, position: [NaN, 0, 0], rotation: [0, 0, 0, 0] }]);
  expect(decodePacket(broken!).transforms).toEqual([{ id: 1, rotation: [0, 0, 0, 1] }]);
});

it('unpacks what was there, and lets what comes after it wait', async () => {
  const bytes = (hex: string): Uint8Array =>
    Uint8Array.from(hex.match(/../g)!.map((byte) => parseInt(byte, 16)));
  const { packed } = decodePacket(bytes(vectors.packed.hex));
  expect(await unpackMessages(packed!)).toEqual(vectors.packed.messages);

  const joined = network.connect('ws://test');
  const socket = sockets.at(-1)!;
  socket.open();
  socket.say(welcome);
  socket.deliver(pack([playerOf(7, 1), playerOf(8, 2)]));
  socket.deliver(pack([playerOf(9, 0)]));
  // At once, before anything is unpacked.
  socket.say({ t: 'vars', id: 7, vars: { health: 5 } }, { t: 'despawn', id: 8 });
  socket.move(101, { id: 9, position: [4, 0, 0], rotation: [0, 0, 0, 1] });
  socket.say({ t: 'ready' });
  const known = (): number[] => [7, 8, 9].filter((id) => network.find(id));
  expect(known()).toEqual([]);
  await joined;
  expect(known()).toEqual([7, 9]);
  expect(network.find(7)!.network!.vars).toEqual({ health: 5 });
  clock += 10;
  tick();
  expect(network.find(9)!.getPosition().x).toBe(4);
});

it('leaves a server whose packets are broken, or have no end', async () => {
  const problem = async (data: Uint8Array): Promise<string> => {
    const joined = network.connect('ws://test');
    const socket = sockets.at(-1)!;
    socket.open();
    socket.say(welcome);
    socket.deliver(data);
    const { message } = await joined.then(
      () => new Error('It joined'),
      (error: Error) => error,
    );
    expect(network.state).toBe('offline');
    return message;
  };
  expect(await problem(pack([]).subarray(0, 5))).toContain('cannot be read');
  expect(await problem(pack('a'.repeat(17 << 20)))).toContain('too much');

  // Leaving while something is unpacked leaves nothing behind.
  const joined = network.connect('ws://test');
  const socket = sockets.at(-1)!;
  socket.open();
  socket.say(welcome);
  socket.deliver(pack([playerOf(7, 1)]));
  network.disconnect();
  await expect(joined).rejects.toThrow('Disconnected');
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(network.find(7)).toBeFalsy();
});

it('joins, and tells scripts who owns a spawned prefab before they start', async () => {
  const onConnected = vi.fn();
  network.on('connected', onConnected);
  const own = playerOf(7, 1);
  (own.object as Message).vars = { health: 100 };
  const socket = await join(own, playerOf(8, 2), {
    t: 'join',
    player: { id: 2, name: 'Bob', data: null },
  });
  expect(socket.sent[0]).toEqual({ t: 'hello', version: 4, name: 'Player', data: null });
  expect(onConnected).toHaveBeenCalledOnce();
  expect(network.playerId).toBe(1);
  expect([...network.players.keys()]).toEqual([1, 2]);

  const started = (id: number): unknown =>
    JSON.parse(
      (network.find(id)!.script as unknown as { probe: { started: string } }).probe.started,
    );
  app.start();
  tick();
  expect(started(7)).toEqual({ id: 7, isOwner: true, vars: { health: 100 } });
  expect(started(8)).toEqual({ id: 8, isOwner: false, vars: {} });
  // Only this player's own body is simulated here.
  expect(bodyOf(network.find(7)!).remote).toBe(false);
  expect(bodyOf(network.find(8)!).remote).toBe(true);
});

it('calls the rules of a server, and shows what they decide', async () => {
  const said: unknown[] = [];
  class Chair extends NetworkScript {
    static override scriptName = 'chair';
    static scriptTags = [
      { name: 'sitter', kind: 'field', tags: { synced: '' } },
      { name: 'guest', kind: 'field', tags: { synced: '' } },
      { name: 'sit', kind: 'function', tags: { server: '' }, parameters: [{ name: 'at' }] },
      { name: 'sat', kind: 'function', tags: { all: '' }, parameters: [{ name: 'who' }] },
    ];
    sitter = 0;
    guest: Entity | null = null;
    sit(_at: Vec3): void {
      said.push('the rule');
    }
    sat(who: Entity): void {
      said.push(`${who?.name} sat`);
    }
    serverUpdate(): void {
      said.push('the rule');
    }
    sitterChanged(sitter: number, old?: number): void {
      said.push([sitter, old]);
    }
  }
  app.scripts.add(Chair);
  app.start();
  game.addScene([object('Chair', { type: 'network-object' }, { type: 'script:chair' })]);
  const socket = await join(
    spawned(3, { scene: 'Chair', vars: { 'chair.sitter': 2 } }),
    playerOf(7, 1),
  );
  tick(1);
  const { chair } = network.find(3)!.script as unknown as { chair: Chair };
  expect(said).toEqual([
    [0, undefined],
    [2, 0],
  ]);

  chair.sit(new Vec3(1, 2, 3));
  expect(socket.last('rpc')).toMatchObject({
    ...{ id: 3, name: 'chair.sit', to: 'server', args: [{ $v3: [1, 2, 3] }] },
  });
  socket.say({ t: 'vars', id: 3, vars: { 'chair.guest': { $e: 7 }, 'chair.sitter': 2 } });
  expect(chair.guest).toBe(network.find(7));
  const sat = { t: 'rpc', id: 3, name: 'chair.sat', args: [{ $e: 7 }] };
  socket.say({ ...sat, from: 0 }, { ...sat, from: 2 }); // the second is of a modified game
  expect(said.slice(2)).toEqual(['Player sat']);
});

it('gives scripts whole values of their own if only a part changed', async () => {
  type Item = { name: string; count: number; owner?: Entity | null };
  const said: unknown[] = [];
  class Bag extends NetworkScript {
    static override scriptName = 'bag';
    static scriptTags = [{ name: 'items', kind: 'field', tags: { synced: '' } }];
    items: Item[] = [];
    itemsChanged(items: Item[], old?: Item[]): void {
      said.push(
        structuredClone([items, old].map((list) => list?.map(({ name, count }) => name + count))),
      );
      // Whatever a script does with them, the next change is right.
      for (const list of [items, old ?? []]) list.splice(0, 1, { name: 'Broken', count: 0 });
    }
  }
  app.scripts.add(Bag);
  app.start();
  game.addScene([object('Bag', { type: 'network-object' }, { type: 'script:bag' })]);
  const items = [
    { name: 'Potion', count: 1 },
    { name: 'Arrow', count: 2 },
  ];
  const vars = { 'bag.items': items, plain: { list: [1, 2] } };
  const socket = await join(spawned(3, { scene: 'Bag', vars }));
  tick(1);
  said.length = 0;
  const { network: own } = network.find(3)!;
  const change = (edits: unknown): Message => ({
    t: 'vars',
    id: 3,
    changes: { 'bag.items': edits },
  });
  socket.say(change([[[1, 'count'], 3]]));
  expect(said.splice(0)).toEqual([
    [
      ['Potion1', 'Arrow3'],
      ['Broken0', 'Arrow2'],
    ],
  ]);
  // Two at once, and an entity that this game hears of later.
  const sword = { name: 'Sword', count: 1, owner: { $e: 7 } };
  socket.say(
    change([
      [[], 2, 0, sword],
      [[], 0, 1],
    ]),
    playerOf(7, 2),
  );
  expect(said.splice(0)).toEqual([
    [
      ['Arrow3', 'Sword1'],
      ['Broken0', 'Arrow3'],
    ],
  ]);
  await vi.waitFor(() => expect(network.find(7)).not.toBeNull());
  const { bag } = network.find(3)!.script as unknown as { bag: Bag };
  expect(bag.items[1]!.owner).toBe(network.find(7));

  // The same for variables without a script, together with one that comes whole.
  const heard = vi.fn();
  own!.on('var:plain', (value, old) => void heard(structuredClone(value), structuredClone(old)));
  (own!.vars['plain'] as { list: number[] }).list.push(9);
  socket.say({ t: 'vars', id: 3, vars: { life: 5 }, changes: { plain: [[['list'], 2, 0, 3]] } });
  expect(heard.mock.calls).toEqual([[{ list: [1, 2, 3] }, { list: [1, 2, 9] }]]);
  expect(own!.vars['life']).toBe(5);

  // Far away it hears nothing, and gets all of it when it is near again.
  socket.say({ t: 'far', id: 3 });
  socket.say(change([[[0, 'count'], 100]]));
  const now = [{ name: 'Arrow', count: 50 }];
  socket.say(spawned(3, { scene: 'Bag', vars: { 'bag.items': now } }));
  // What has an entity in it is always read anew, so that one is as the server said.
  expect(said.splice(0)).toEqual([[['Arrow50'], ['Arrow3', 'Sword1']]]);
  socket.say(change([[[0, 'count'], 51]]));
  expect(said.splice(0)).toEqual([[['Arrow51'], ['Broken0']]]);

  // It would be wrong from then on, so it does not go on.
  const onDisconnected = vi.fn();
  network.on('disconnected', (reason) => void onDisconnected(reason));
  socket.say(change([[[5, 'count'], 1]]));
  expect(onDisconnected).toHaveBeenCalledWith(expect.stringContaining('do not fit'));
  expect(said).toEqual([]);
});

it('changes what it owns without a mistake in what the server changes', async () => {
  const list = Array.from({ length: 20 }, (_, i) => i);
  const { object: own } = playerOf(7, 1) as { object: Message };
  const socket = await join({ t: 'spawn', object: { ...own, vars: { list } } });
  const mine = network.find(7)!.network!;
  const change = (at: number, value: number): Message => ({
    ...{ t: 'vars', id: 7, changes: { list: [[[at], value]] } },
  });
  mine.set('list', [1, 2, 3]);
  socket.say(change(4, 40));
  expect(mine.vars['list']).toEqual([1, 2, 3]); // what was set here is on its way
  tick(0.1);
  socket.say(change(5, 50));
  expect(mine.vars['list']).toEqual(list.with(4, 40).with(5, 50));
});

it('sends what it owns, with a few repeats once it stops', async () => {
  const socket = await join(playerOf(7, 1), playerOf(8, 2));
  tick(2);
  expect(new Set(socket.transforms.map(({ id }) => id))).toEqual(new Set([7]));
  socket.transforms.length = 0;
  const own = network.find(7)!;
  own.setPosition(3, 0, 0);
  own.network!.teleport();
  tick(0.5);
  expect(socket.transforms[0]).toMatchObject({ position: [3, 0, 0], teleport: true });
  expect(socket.transforms.length).toBeLessThan(6);
  expect(socket.transforms.slice(1).some(({ teleport }) => teleport)).toBe(false);
});

it('lets the server teleport what it owns, and answers that it did', async () => {
  const socket = await join(playerOf(7, 1), playerOf(8, 2));
  tick(2);
  socket.transforms.length = 0;
  const teleport = { t: 'teleport', position: [0, 9, 0], rotation: [0, 0, 0, 1] };
  socket.say({ ...teleport, id: 7 }, { ...teleport, id: 8 });
  tick(0.1);
  expect(network.find(7)!.getPosition().y).toBeCloseTo(9);
  expect(network.find(8)!.getPosition().y).toBeCloseTo(0);
  expect(socket.transforms[0]).toMatchObject({ id: 7, position: [0, 9, 0], teleport: true });
});

it('moves objects of others smoothly, late by the interpolation', async () => {
  const socket = await join(playerOf(8, 2));
  const { network: other } = network.find(8)!;
  network.interpolation = 0.1;
  const x = () => network.find(8)!.getPosition().x;
  const start = network.time;
  for (let i = 0; i <= 4; i++) socket.move(start + i * 0.05, { id: 8, position: [i, 0, 0] });
  tick(0.2); // shows start + 0.1
  expect(x()).toBeCloseTo(2, 0);
  const before = x();
  tick(1 / 60);
  expect(x() - before).toBeCloseTo(1 / 3, 1);
  tick(1);
  expect(x()).toBeCloseTo(4);
  // It rested, so it does not start to move before it did.
  socket.move(network.time, { id: 8, position: [10, 0, 0] });
  tick(1 / 60);
  expect(x()).toBeCloseTo(4);
  // A packet that was overtaken changes nothing.
  socket.move(start, { id: 8, position: [-50, 0, 0] });
  tick(0.5);
  expect(x()).toBeCloseTo(10);
  expect(other!.hasAuthority).toBe(false);
});

it('exchanges variables, calls and input', async () => {
  const socket = await join(playerOf(7, 1), playerOf(8, 2));
  const own = network.find(7)!.network!;
  const other = network.find(8)!.network!;
  const onHealth = vi.fn();
  const onHit = vi.fn();
  // The engine calls listeners with eight arguments, whatever was fired.
  other.on('var:health', (value, old) => void onHealth(value, old));
  other.on('rpc:hit', (args, from) => void onHit(args, from));

  own.set('health', 90);
  own.set({ health: 80, name: 'Ada' });
  own.call('fire', { power: 2 });
  const sent = socket.sent.filter(({ t }) => t === 'vars' || t === 'rpc');
  expect(sent).toEqual([
    { t: 'vars', id: 7, vars: { health: 80, name: 'Ada' } },
    { t: 'rpc', id: 7, name: 'fire', args: { power: 2 }, to: 'server' },
  ]);

  const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  expect(other.set('health', 0)).toBe(false);
  expect(warn).toHaveBeenCalledOnce();
  warn.mockRestore();
  socket.say(
    { t: 'vars', id: 8, vars: { health: 50 } },
    { t: 'vars', id: 8, vars: { health: 50 } },
    { t: 'rpc', id: 8, name: 'hit', args: [3], from: 2 },
  );
  expect(onHealth.mock.calls).toEqual([[50, undefined]]);
  expect(onHit.mock.calls).toEqual([[[3], 2]]);

  own.sendInput({ x: 1 });
  tick(0.2);
  own.sendInput({ x: 0 });
  tick(3);
  expect(socket.last('input')).toEqual({ t: 'input', id: 7, seq: 2, data: { x: 0 } });
  const count = socket.sent.length;
  tick(0.5);
  expect(socket.sent.slice(count).some(({ t }) => t === 'input')).toBe(false);
});

it('keeps what is said about an object until its prefab has loaded', async () => {
  const socket = await join();
  socket.say(
    playerOf(9, 2),
    { t: 'vars', id: 9, vars: { health: 1, seats: ['Ada', null] } },
    { t: 'vars', id: 9, changes: { seats: [[[1], 'Bob']] } },
    { t: 'owner', id: 9, owner: 1 },
    playerOf(10, 2),
    { t: 'despawn', id: 10 },
  );
  expect(network.find(9)).toBeNull();
  await vi.waitFor(() => expect(network.find(9)).not.toBeNull());
  expect(network.find(9)!.network!.vars).toEqual({ health: 1, seats: ['Ada', 'Bob'] });
  expect(network.find(9)!.network!.isOwner).toBe(true);
  await vi.waitFor(() => expect(app.root.find('name', 'Player')).toHaveLength(1));
});

it('lets the server simulate objects of the scene, and gives them back afterwards', async () => {
  const gone = object('Gone', { type: 'network-object' });
  const scene = game.addScene([crate, gone]);
  const entity = app.root.findByName('Crate') as Entity;
  tick(0.5);
  expect(entity.getPosition().y).toBeLessThan(4.5); // offline, it falls by itself
  expect(networkOf('Crate').hasAuthority).toBe(true);

  const socket = await join(spawned(3, { scene: 'Crate', position: [0, 2, 0] }));
  expect(entity.getPosition().y).toBeCloseTo(2);
  expect(app.root.findByName('Gone')!.enabled).toBe(false);
  tick(0.5);
  expect(entity.getPosition().y).toBeCloseTo(2);
  expect(bodyOf(entity).remote).toBe(true);
  // What is added in Easel during Play is not known to the server, and stays there.
  game.addScene([object('New', { type: 'network-object' })], scene);
  expect(app.root.findByName('New')!.enabled).toBe(true);
  socket.move(network.time - 0.2, { id: 3, position: [0, 1, 0] });
  tick(0.5);
  expect(entity.getPosition().y).toBeCloseTo(1);

  const onDisconnected = vi.fn();
  network.on('disconnected', (reason) => void onDisconnected(reason));
  socket.close('Kicked');
  expect(onDisconnected).toHaveBeenCalledWith('Kicked');
  expect(app.root.findByName('Gone')!.enabled).toBe(true);
  expect(bodyOf(entity).remote).toBe(false);
  tick(0.5);
  expect(entity.getPosition().y).toBeLessThan(0.5);
});

it('tells what is far away from what is gone', async () => {
  const at = (id: string, x: number): SceneObject =>
    object(id, ...[{ type: 'transform', position: [x, 0, 0] }, { type: 'rigidbody' }], {
      type: 'network-object',
    });
  app.start();
  game.addScene([at('Near', 1), at('Tree', 200), at('Rock', 300)]);
  const heard: string[] = [];
  for (const event of ['spawn', 'far', 'despawn'])
    network.on(event, ({ name }: Entity) => heard.push(`${event} ${name}`));
  const joined = network.connect('ws://test');
  const socket = sockets.at(-1)!;
  socket.open();
  const { object: own } = playerOf(7, 2) as { object: Message };
  socket.say(
    welcome,
    spawned(1, { scene: 'Near', vars: { color: 'red' } }),
    { t: 'spawn', object: { ...own, isNew: true } },
    { t: 'ready', gone: ['Rock'] },
  );
  await joined;
  expect(heard.splice(0)).toEqual(['spawn Near', 'spawn Player', 'far Tree']);
  const [near, tree, rock] = ['Near', 'Tree', 'Rock'].map((name) => game.find(name));
  expect([near, tree, rock].map((entity) => entity!.enabled)).toEqual([true, true, false]);
  expect([near!.network!.isNew, network.find(7)!.network!.isNew]).toEqual([false, true]);

  // It is still the server's, although that says nothing about it.
  const { isFar, isSpawned, isRemote, isOwner, hasAuthority } = tree!.network!;
  expect([isFar, isSpawned, isRemote, isOwner, hasAuthority]).toEqual([
    ...[true, false, true, false, false],
  ]);
  tick(1);
  expect(tree!.getPosition().y).toBe(0);
  const sent = socket.sent.length;
  expect(tree!.network!.call('push', null, 'all')).toBe(false);
  expect(tree!.network!.call('push')).toBe(false);
  expect(socket.sent.length).toBe(sent);

  // What was near stays as it was, unless it is a prefab.
  const player = network.find(7)!;
  socket.say({ t: 'far', id: 1 }, { t: 'far', id: 7 });
  expect(heard.splice(0)).toEqual(['far Near', 'far Player']);
  expect(player.network!.isFar).toBe(true);
  expect([network.find(1), network.find(7), app.root.findByName('Player')]).toEqual([
    ...[null, null, null],
  ]);
  expect([near!.enabled, near!.network!.vars]).toEqual([true, { color: 'red' }]);
  expect(near!.getPosition().x).toBe(0);
  socket.say(spawned(1, { scene: 'Near', position: [9, 0, 0], vars: { color: 'blue' } }));
  expect(heard.splice(0)).toEqual(['spawn Near']);
  expect([near!.network!.isFar, near!.getPosition().x]).toEqual([false, 9]);
  expect(near!.network!.vars).toEqual({ color: 'blue' });

  // It is destroyed while it is far away. This game never knew its number.
  socket.say({ t: 'despawn', id: 2, scene: 'Tree' });
  expect(heard.splice(0)).toEqual(['despawn Tree']);
  expect([tree!.enabled, tree!.network!.isFar]).toEqual([false, false]);

  // Without the server, all of it is there again, and simulated here.
  socket.say({ t: 'far', id: 1 });
  network.disconnect();
  for (const entity of [near, tree, rock]) {
    expect([entity!.enabled, entity!.network!.isFar]).toEqual([true, false]);
    expect(entity!.network!.hasAuthority).toBe(true);
    expect(bodyOf(entity!).remote).toBe(false);
  }
});

it('spawns objects of another scene that the game loads after joining', async () => {
  await join(spawned(3, { scene: 'Crate', position: [0, 2, 0] }));
  const gone = object('Gone', { type: 'network-object' });
  game.addScene([crate, gone]);
  expect(networkOf('Crate').id).toBe(3);
  expect(app.root.findByName('Gone')!.enabled).toBe(false);
});

it('stays as it is when its component changes in Easel during Play', async () => {
  game.addScene([crate]);
  await join(spawned(3, { scene: 'Crate' }));
  const entity = app.root.findByName('Crate') as Entity;
  const { network: component } = entity;
  const { hooks } = game.componentOf();
  hooks.update!(component, { type: 'network-object', authority: 'owner' });
  game.removeComponent(entity);
  expect(entity.network).toBe(component);
  expect(hooks.add(entity, {})).toBe(component);
  expect(component!.authority).toBe('server');
  entity.destroy();
  expect(entity.network).toBe(component); // scripts can still ask who owned it
  expect(component!.isSpawned).toBe(false);
});

it('takes everything away when it leaves, and can join again', async () => {
  await join(playerOf(7, 1));
  const old = sockets[0]!;
  network.disconnect();
  expect(old.readyState).toBe(3);
  expect(app.root.findByName('Player')).toBeNull();
  expect(network.isOnline).toBe(false);
  await join(playerOf(7, 1));
  expect(app.root.find('name', 'Player')).toHaveLength(1);
});

it('says why it could not join', async () => {
  const joined = network.connect('localhost:7777');
  expect(sockets[0]!.url).toBe('ws://localhost:7777');
  sockets[0]!.open();
  sockets[0]!.say({ t: 'reject', reason: 'The game is full.' });
  await expect(joined).rejects.toThrow('The game is full.');
  expect(network.state).toBe('offline');
});

it('hosts through the companion, which it keeps until it leaves', async () => {
  const hosted = network.host({ name: 'Ada', lan: true });
  const [control] = sockets;
  expect(control!.url).toBe('ws://127.0.0.1:7770');
  control!.open();
  expect(control!.sent[0]).toMatchObject({ t: 'host', lan: true, relay: null });
  const invites = ['ws://192.168.1.5:7777'];
  control!.say({ t: 'hosted', address: 'ws://127.0.0.1:7777', invites });
  await vi.waitFor(() => expect(sockets).toHaveLength(2));
  sockets[1]!.open();
  sockets[1]!.say(welcome, { t: 'ready' });
  expect(await hosted).toEqual({ address: 'ws://127.0.0.1:7777', invites });
  expect(network.isHost).toBe(true);
  expect(control!.readyState).toBe(1);
  // A script of a scene can ask each time that the scene starts.
  expect(await network.host({ name: 'Ada', lan: true })).toEqual(await hosted);
  expect(sockets).toHaveLength(2);
  network.disconnect();
  expect(control!.readyState).toBe(3);

  const failed = network.host();
  sockets.at(-1)!.close();
  await expect(failed).rejects.toThrow('companion does not run');
  expect(network.isHost).toBe(false);
});

it('joins over a relay without other code, through the companion', () => {
  network.connect('steam://76561197960287930').catch(() => undefined);
  expect(sockets[0]!.url).toBe('ws://127.0.0.1:7770/join?address=steam%3A%2F%2F76561197960287930');
});

it('finds its companion and the friend to join in a desktop app', async () => {
  expect(network.invite).toBeNull();
  vi.stubGlobal('easelApp', {
    arguments: ['--windowed', '--connect', 'steam://76561197960287930'],
    programs: { 'easel-net/hosting': { port: 50123 } },
  });
  vi.resetModules();
  const { Network: InApp } = await import('../index.js');
  let given: NetworkGame | undefined;
  game.start((_, own) => (given = own), []);
  const inApp = new InApp(app, given!);
  inApp.openSocket = network.openSocket;
  const { invite } = inApp;
  inApp.connect(invite!).catch(() => undefined);
  const steam = 'steam%3A%2F%2F76561197960287930';
  expect(sockets.at(-1)!.url).toBe(`ws://127.0.0.1:50123/join?address=${steam}`);
  expect(inApp.invite).toBeNull();
});

it('keeps the calls and variables of packages apart from others', async () => {
  const bag = (): NetworkObjectScope => networkOf('Player').scope('inventory');
  const heard: unknown[] = [];
  // Offline and with a server that does not know the package, it works like those of the game.
  await join(playerOf(7, 1));
  expect(bag().hasServerCode).toBe(false);
  networkOf('Player').on('var:items', (value) => heard.push(['game', value]));
  bag().on('var:items', (value) => heard.push(['inventory', value]));
  bag().on('despawn', () => heard.push('despawn'));
  bag().set('items', ['apple']);
  networkOf('Player').set('items', 3);
  expect(heard.splice(0)).toEqual([
    ['inventory', ['apple']],
    ['game', 3],
  ]);
  expect(networkOf('Player').vars).toEqual({ 'inventory/items': ['apple'], items: 3 });
  expect(bag().get('items')).toEqual(['apple']);
  expect(bag()).toBe(bag());
  expect(bag().call('wave', 1, 'all')).toBe(true);
  expect(sockets.at(-1)!.last('rpc')).toMatchObject({ name: 'inventory/wave', to: 'all' });
  network.disconnect();
  expect(heard.splice(0)).toEqual(['despawn']);

  // Nobody but the server decides what its code looks after.
  const connected = network.connect('ws://server');
  sockets.at(-1)!.open();
  const { object } = playerOf(7, 1) as { object: Message };
  const vars = { 'inventory/items': ['pear'] };
  const packages = ['inventory'];
  sockets.at(-1)!.say({ ...welcome, packages }, { t: 'spawn', object: { ...object, vars } });
  sockets.at(-1)!.say({ t: 'ready' });
  await connected;
  expect(network.serverPackages).toEqual(packages);
  expect(network.scope('inventory').hasServerCode).toBe(true);
  expect(network.scope('doors').hasServerCode).toBe(false);
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  expect(bag().set('items', [])).toBe(false);
  expect(networkOf('Player').set({ ok: 1, 'inventory/items': [] })).toBe(false);
  expect(bag().call('wave', 1, 'all')).toBe(false);
  expect(warn).toHaveBeenCalledTimes(3);
  warn.mockRestore();
  expect(networkOf('Player').vars).toEqual(vars);
  expect(bag().call('drop', 0)).toBe(true);
  expect(sockets.at(-1)!.last('rpc')).toMatchObject({
    id: 7,
    name: 'inventory/drop',
    to: 'server',
  });
  network.scope('inventory').once('rpc:refused', (why) => heard.push(why));
  expect(network.scope('inventory').call('hello')).toBe(true);
  expect(sockets.at(-1)!.last('rpc')).toMatchObject({ id: 0, name: 'inventory/hello', args: null });
  const refused = { t: 'rpc', id: 0, name: 'inventory/refused', args: 'full', from: 0 };
  sockets.at(-1)!.say(refused, refused);
  expect(heard).toEqual(['full']);
  network.disconnect();
  expect(network.scope('inventory').hasServerCode).toBe(false);
  expect(() => network.scope('a/b')).toThrow('is not the name of a package');
});
