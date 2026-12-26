// @vitest-environment jsdom
import { Application, NullGraphicsDevice, Vec3, type Entity } from 'playcanvas';
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from 'vitest';
import { MovementCode } from '../movement-code.js';
import { ANSWER, decodePacket, encodeMessage, encodeTransforms } from '../network-protocol.js';
import type { Network, NetworkObject } from '../index.js';
import { buildMovement, canBuild } from './build-movement.js';
import { bodyOf, FakeGame, type SceneObject } from './fake-game';

type Message = Record<string, unknown> & { t: string };

const SCENE = 'scenes/Main.scene.json';
const PLAYER = 'prefabs/Player.prefab.json';
const objects: SceneObject[] = [
  {
    id: 'floor',
    components: [
      { type: 'transform', position: [0, -0.5, 0], rotation: [0, 0, 0], scale: [40, 1, 40] },
      { type: 'collider' },
    ],
  },
];
const character: SceneObject = {
  id: 'player',
  components: [
    { type: 'transform', position: [0, 1, 0], rotation: [0, 0, 0], scale: [1, 1, 1] },
    { type: 'rigidbody' },
    { type: 'character-controller' },
    { type: 'network-object', authority: 'server', movement: 'easel-net/walk' },
  ],
};
const documentOf = (format: string, list: SceneObject[]): string =>
  JSON.stringify({
    ...{ format, version: 1, name: format },
    objects: list.map((object) => ({ name: object.id, ...object })),
  });

const wasm = canBuild ? buildMovement() : new Uint8Array();
let files: Map<string, string | Uint8Array<ArrayBuffer>>;
let app: Application;
let game: FakeGame;
let network: Network;
let clock: number;
let errors: MockInstance;
let warnings: MockInstance;
let socket: {
  readyState: number;
  onopen(): void;
  onmessage(event: { data: Uint8Array }): void;
  onclose(event: object): void;
};
let sent: Message[];
let inputs: number;

beforeEach(() => {
  files = new Map<string, string | Uint8Array<ArrayBuffer>>([
    ['easel-net/movement.wasm', wasm],
    [SCENE, documentOf('easel-scene', objects)],
    [PLAYER, documentOf('easel-prefab', [character])],
  ]);
  vi.stubGlobal('fetch', (url: string) => {
    const file = files.get(url.replace(/^\//, ''));
    return Promise.resolve(new Response(file ?? '', { status: file ? 200 : 404 }));
  });
  errors = vi.spyOn(console, 'error').mockReturnValue();
  warnings = vi.spyOn(console, 'warn').mockReturnValue();
  const canvas = document.createElement('canvas');
  app = new Application(canvas, { graphicsDevice: new NullGraphicsDevice(canvas) });
  clock = 1000;
  game = new FakeGame(app);
  network = app.network;
  network.now = () => clock;
  sent = [];
  inputs = 0;
  network.openSocket = () => {
    const made = {
      readyState: 1,
      send: (packet: Uint8Array) => {
        const { message, inputs: id } = decodePacket(packet);
        if (message) sent.push(message);
        if (id !== undefined) inputs += 1;
      },
      close: () => undefined,
    };
    socket = made as unknown as typeof socket;
    return made as unknown as WebSocket;
  };
});
afterEach(() => {
  app.destroy();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const frame = (): void => {
  clock += 1 / 60;
  app.fire('update', 1 / 60);
};
const run = (seconds: number, each: () => void = () => undefined): void => {
  for (let i = 0; i < seconds * 60; i++) {
    each();
    frame();
  }
};
/** Until the files are loaded, which takes no time of the game. */
const until = (check: () => boolean): Promise<void> =>
  vi.waitFor(() => {
    frame();
    if (!check()) throw new Error('It did not happen.');
  });
const say = (message: Message): void => socket.onmessage({ data: encodeMessage(message) });
const answerPing = (): void => {
  const ping = sent.findLast(({ t }) => t === 'ping')!;
  clock += 0.2;
  say({ t: 'pong', time: ping['time'], server: clock - 900 });
};

/** What the server says about its code and map. */
async function codeOfServer(tickRate = 60): Promise<string> {
  const code = await MovementCode.compile(wasm);
  code.addFile(SCENE, new TextEncoder().encode(files.get(SCENE) as string));
  code.start(SCENE, tickRate);
  return code.ask({ t: 'code' })['code'] as string;
}

async function join(predicted: string | undefined, tickRate = 60): Promise<NetworkObject> {
  game.addScene(objects, undefined, SCENE);
  const joined = network.connect('ws://test');
  socket.onopen();
  const about = {
    player: 1,
    tickRate,
    sendRate: 20,
    precision: 0.0005,
    scene: SCENE,
    turn: 1,
    time: 100,
  };
  say({ t: 'welcome', ...about, players: [] });
  await until(() => sent.some(({ t }) => t === 'entered'));
  const place = { position: [0, 1, 0], rotation: [0, 0, 0, 1], scale: [1, 1, 1] };
  const object = { id: 7, prefab: PLAYER, owner: 1, authority: 'server', ...place, vars: {} };
  say({ t: 'spawn', object: { ...object, predicted } });
  say({ t: 'ready' });
  await joined;
  frame();
  return network.find(7)!.network!;
}

it.runIf(canBuild).each([60, 30])(
  'moves an own character at once, and tells the server how, at %i',
  async (rate) => {
    const own = await join(await codeOfServer(rate), rate);
    run(0.5);
    await vi.waitFor(() => expect(own.isPredicted).toBe(false));
    answerPing(); // it has to know when an input arrives
    await until(() => own.isPredicted);
    run(0.5);
    expect(own.isGrounded).toBe(true);
    expect(bodyOf(own.entity).remote).toBe(true);

    inputs = 0;
    own.sendInput({ x: 1 });
    run(1);
    expect(own.entity.getPosition().x).toBeCloseTo(5, 0);
    expect(inputs).toBeGreaterThan(25);
    expect(sent.some(({ t }) => t === 'input')).toBe(false);
    // Where the server says that it was does not hold it back.
    for (const data of encodeTransforms(clock - 900, [{ id: 7, position: [0, 1, 0] }]))
      socket.onmessage({ data });
    frame();
    expect(own.entity.getPosition().x).toBeGreaterThan(4);

    // It belongs to someone else now, and is where the server says.
    say({ t: 'owner', id: 7, owner: 2 });
    frame();
    expect(own.isPredicted).toBe(false);
    expect(errors).not.toHaveBeenCalled();
  },
);

it.runIf(canBuild)(
  'tells what was corrected, but not that it began at a rounded place',
  async () => {
    const moved = vi.spyOn(MovementCode.prototype, 'receive');
    const answer = (metres: number): void => {
      moved.mockReturnValueOnce(metres);
      socket.onmessage({ data: new Uint8Array([ANSWER, 7, ...new Array<number>(51).fill(0)]) });
    };
    const own = await join(await codeOfServer());
    const told: number[] = [];
    own.on('corrected', (metres: number) => told.push(metres));
    answerPing();
    await until(() => own.isPredicted);
    for (const metres of [0.004, 0.0005, 0.003]) answer(metres);
    expect(told).toEqual([0.003]);

    // It begins again, and lost a step.
    say({ t: 'owner', id: 7, owner: 2 });
    frame();
    say({ t: 'owner', id: 7, owner: 1 });
    await until(() => own.isPredicted);
    for (const metres of [0.08, 0.004]) answer(metres);
    expect(told).toEqual([0.003, 0.08, 0.004]);
    expect(errors).not.toHaveBeenCalled();
  },
);

it.runIf(canBuild)('counts a key that was pressed for less than a step', async () => {
  const own = await join(await codeOfServer());
  answerPing();
  await until(() => own.isPredicted);
  run(0.5);
  const jump = (value: boolean): void => {
    own.sendInput({ jump: value });
    clock += 1 / 1000;
    app.fire('update', 1 / 1000);
  };
  jump(true);
  jump(false);
  let highest = 0;
  run(0.5, () => (highest = Math.max(highest, own.entity.getPosition().y)));
  expect(highest).toBeGreaterThan(2);
});

it.runIf(canBuild)('draws a character between its steps, in every frame', async () => {
  const own = await join(await codeOfServer(30), 30);
  answerPing();
  await until(() => own.isPredicted);
  own.sendInput({ x: 1 });
  run(0.5);
  // Of a screen with 144 pictures a second, which is almost five for each step.
  const ways: number[] = [];
  for (let i = 0; i < 100; i++) {
    const before = own.entity.getPosition().x;
    clock += 1 / 144;
    app.fire('update', 1 / 144);
    ways.push(own.entity.getPosition().x - before);
  }
  // One that only moves with its steps would stand still, and then jump by 167 mm.
  expect(Math.min(...ways)).toBeCloseTo(5 / 144, 2);
  expect(Math.max(...ways)).toBeCloseTo(5 / 144, 2);
});

it.runIf(canBuild)('never predicts with other steps than the server', async () => {
  // The code for 60 steps, in a server that takes 30.
  const own = await join(await codeOfServer(60), 30);
  answerPing();
  await until(() => warnings.mock.calls.length > 0);
  expect(own.isPredicted).toBe(false);
  expect(warnings.mock.calls[0]![0]).toMatch(/built from different code or scenes/);
});

it.runIf(canBuild)('says so if its WebAssembly only knows 60 steps', async () => {
  const code = await codeOfServer(30);
  // As before games could choose.
  const { ask } = MovementCode.prototype;
  vi.spyOn(MovementCode.prototype, 'ask').mockImplementation(function (this: MovementCode, about) {
    const { tickRate: _, ...answer } = ask.call(this, about);
    return answer;
  });
  const own = await join(code, 30);
  await until(() => errors.mock.calls.length > 0);
  expect(String(errors.mock.calls[0]![1])).toMatch(
    /cannot take 30 steps per second.*older version/,
  );
  expect(own.isPredicted).toBe(false);
});

it.runIf(canBuild)('goes on without prediction if the server has other code', async () => {
  const own = await join('0-0');
  answerPing();
  await until(() => warnings.mock.calls.length > 0);
  expect(warnings.mock.calls[0]![0]).toMatch(/built from different code or scenes/);
  own.sendInput({ x: 1 });
  run(1);
  expect(own.isPredicted).toBe(false);
  expect(sent.findLast(({ t }) => t === 'input')).toMatchObject({ data: { x: 1 } });
  expect(warnings).toHaveBeenCalledTimes(1);
});

it('goes on without prediction if there is no WebAssembly', async () => {
  files.delete('easel-net/movement.wasm');
  const own = await join('0-0');
  await until(() => errors.mock.calls.length > 0);
  expect(String(errors.mock.calls[0]![1])).toMatch(/movement\.wasm is missing/);
  run(0.2);
  own.sendInput({ x: 1 });
  run(0.2);
  expect(sent.findLast(({ t }) => t === 'input')).toMatchObject({ data: { x: 1 } });
  expect(errors).toHaveBeenCalledTimes(1);
});

it('loads nothing for a game without prediction', async () => {
  const fetched = vi.fn(fetch);
  vi.stubGlobal('fetch', fetched);
  await join(undefined);
  run(0.5);
  expect(fetched.mock.calls.map(([path]) => path)).toEqual([PLAYER]);
});

it.runIf(canBuild)('moves characters without a server, until the game joins one', async () => {
  game.addScene(objects, undefined, SCENE);
  const spawn = async (): Promise<Entity> =>
    game.addPrefab(await game.loadPrefab(PLAYER), {
      position: new Vec3(0, 1, 0),
      prepare: () => undefined,
    });
  const entity = await spawn();
  const own = entity.network!;
  await until(() => own.isPredicted);
  own.sendInput({ z: -1 });
  run(1);
  expect(entity.getPosition().z).toBeCloseTo(-5, 0);
  expect(own.isGrounded).toBe(true);

  entity.setPosition(3, 1, 3);
  own.teleport();
  own.sendInput({});
  run(0.5);
  expect(entity.getPosition().x).toBeCloseTo(3, 1);
  expect(entity.getPosition().z).toBeCloseTo(3, 1);

  entity.destroy();
  const second = await spawn();
  const ask = vi.spyOn(MovementCode.prototype, 'ask');
  second.setPosition(5, 1, 5);
  await until(() => second.network!.isPredicted);
  // Lifts go by where they began, and characters by where they are.
  const spawned = ask.mock.calls.find(([{ t }]) => t === 'spawn')![0];
  expect(spawned).toMatchObject({ object: { position: [0, 1, 0] } });
  expect(second.getPosition().x).toBeCloseTo(5, 1);
  void network.connect('ws://test').catch(() => undefined);
  expect(second.network!.isPredicted).toBe(false);
  expect(errors).not.toHaveBeenCalled();
});
