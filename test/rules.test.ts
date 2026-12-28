// @vitest-environment jsdom
import { Application, Entity, NullGraphicsDevice, Script, Vec3 } from 'playcanvas';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { NetworkScript, type Network, type NetworkPlayer } from '../index.js';
import { NewScript } from '../templates/network-script';
import { bodyOf, FakeGame, type SceneObject } from './fake-game';
import { Bag, bagOf } from './scripts/arena';

/** As Easel writes it into the classes of scripts. */
const tag =
  (kind: string, tags: object, ...parameters: object[]) =>
  (name: string) => ({
    ...{ name, kind, tags },
    ...(kind === 'function' && { parameters }),
  });
const synced = tag('field', { synced: '' });
const server = (...parameters: object[]) => tag('function', { server: '' }, ...parameters);
const number = (name: string): object => ({ name, type: 'number' });

let app: Application;
let game: FakeGame;
let network: Network;
/** What scripts did, in order. */
let said: unknown[];
let errors: string[];
let prefabs: Record<string, SceneObject[]>;

const rulesOf = (entity: Entity | string): Record<string, NetworkScript> => {
  const { rules } = network as unknown as { rules: { rules: { entities: Map<number, unknown> } } };
  const id = typeof entity === 'string' ? game.find(entity).network!.id : entity.network!.id;
  return (rules.rules.entities.get(id) as { script: Record<string, NetworkScript> }).script;
};
const scriptOf = <T>(entity: Entity, name: string): T =>
  (entity.script as unknown as Record<string, T>)[name]!;

const object = (id: string, ...components: SceneObject['components']): SceneObject => ({
  id,
  components: [{ type: 'transform', position: [0, 0, 0] }, ...components],
});
const networked = { type: 'network-object' };

function register(type: typeof NetworkScript, name: string, attributes?: object): void {
  Object.assign(type, { scriptName: name });
  app.scripts.add(type);
  if (attributes) app.scripts.addSchema(name, { attributes } as never);
}

const frame = (count = 1): void => {
  for (let i = 0; i < count; i++) app.fire('update', 1 / 60);
};
const settle = async (): Promise<void> => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};

beforeEach(() => {
  const canvas = document.createElement('canvas');
  app = new Application(canvas, { graphicsDevice: new NullGraphicsDevice(canvas) });
  app.start();
  prefabs = {};
  vi.stubGlobal('fetch', async (path: string) => {
    const objects = prefabs[path];
    return { ok: !!objects, status: objects ? 200 : 404, json: async () => ({ objects }) };
  });
  game = new FakeGame(app);
  ({ network } = app);
  said = [];
  errors = [];
  const keep = (...values: unknown[]) => void errors.push(values.map(String).join(' '));
  vi.spyOn(console, 'error').mockImplementation(keep);
  vi.spyOn(console, 'warn').mockImplementation(keep);
});
afterEach(() => {
  app.destroy();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

class Chair extends NetworkScript {
  static scriptTags = [
    synced('sitter'),
    synced('spot'),
    server(number('seat'), { name: 'name', type: 'string', optional: true })('sit'),
    tag('function', { all: '' }, { name: 'name', type: 'string' })('sat'),
    tag('function', { owner: '' })('told'),
  ];
  height = 1;
  sitter = 0;
  spot = new Vec3();

  sit(seat: number, name = 'Somebody'): void {
    if (this.sitter !== 0) return;
    this.sitter = this.caller!.id;
    this.spot = new Vec3(seat, this.height, 0);
    this.sat(name);
    this.told();
  }
  sat(name: string): void {
    said.push(['sat', name, this.sitter]);
  }
  told(): void {
    said.push('told');
  }
  sitterChanged(sitter: number, old?: number): void {
    said.push(['sitter', sitter, old]);
  }
}

const chairs = (): void => {
  register(Chair, 'chair', { height: { type: 'number', default: 2 } });
  game.addScene([object('Chair', networked, { type: 'script:chair', attributes: { height: 3 } })]);
};

it('runs the rules in the game if nothing connects', async () => {
  chairs();
  const chair = scriptOf<Chair>(game.find('Chair'), 'chair');
  expect(network.playerId).toBe(1);
  expect([...network.players.values()]).toEqual([{ id: 1, name: 'Player', data: null }]);
  expect(said).toEqual([['sitter', 0, undefined]]); // once at the start, and not again for the rules
  frame(3);
  expect(said).toHaveLength(1);

  chair.sit(5);
  expect(chair.sitter).toBe(0); // as with a server, the answer takes a moment
  chair.sit(6, 'Bob');
  await settle();
  // What was set before a call arrives before it. Nobody owns the chair, so nobody is told.
  expect(said.slice(1)).toEqual([
    ['sitter', 1, 0],
    ['sat', 'Somebody', 1],
  ]);
  expect(chair.spot).toEqual(new Vec3(5, 3, 0));
  expect(rulesOf('Chair')['chair']).not.toBe(chair);
  expect(errors).toEqual([]);
});

it('has a template that works as it is', async () => {
  Object.assign(NewScript, { scriptTags: [synced('isOn'), server()('toggle')] });
  const log = vi.spyOn(console, 'log').mockImplementation(() => undefined);
  register(NewScript, 'newScript');
  game.addScene([object('Lamp', networked, { type: 'script:newScript' })]);
  frame(3);
  scriptOf<NewScript>(game.find('Lamp'), 'newScript').toggle();
  await settle();
  frame(3);
  expect(log.mock.calls).toEqual([['Lamp is off'], ['Lamp is on']]);
  expect(errors).toEqual([]);
});

it('says that marks need the right class, but not to scripts of other packages', () => {
  class Door extends Script {
    static scriptTags = [synced('isOpen'), server()('open')];
  }
  class Bot extends Script {}
  class Guard extends Bot {
    static scriptTags = [tag('function', { all: '' })('shout')];
  }
  register(Door as unknown as typeof NetworkScript, 'door');
  register(Guard as unknown as typeof NetworkScript, 'guard');
  const door = { type: 'script:door' };
  game.addScene([object('A', networked, door), object('B', door, { type: 'script:guard' })]);
  expect(errors).toEqual([
    expect.stringMatching(
      /^The script “door”: @synced above “isOpen” does nothing.*extends NetworkScript/,
    ),
  ]);
});

it('only lets rules change what is synced', () => {
  chairs();
  const chair = scriptOf<Chair>(game.find('Chair'), 'chair');
  chair.sitter = 7;
  expect(chair.sitter).toBe(0);
  expect(errors).toEqual([expect.stringContaining('Only rules can change “sitter”')]);
});

it('takes nothing on trust that a game calls', async () => {
  chairs();
  frame(3);
  const chair = game.find('Chair').network!;
  chair.call('chair.sit', ['five']);
  chair.call('chair.sit', [1, 'Bob', 'more']);
  chair.call('chair.sit', { length: 1 });
  chair.call('chair.sat', ['Bob']); // only rules call it
  chair.call('chair.constructor', []);
  chair.call('lamp.sit', [1]);
  await settle();
  frame();
  expect(said).toHaveLength(1);
  expect(errors[0]).toBe(
    'A call of chair.sit by “Player” did nothing: it takes (seat: number, name?: string).',
  );
  expect(errors.slice(1)).toEqual(
    ['sat', 'constructor']
      .map((name) => expect.stringContaining(`chair.${name}`))
      .concat(expect.stringContaining('“Chair” has no such rule')),
  );
});

it('pushes an object at its center or at a point', async () => {
  class Crate extends NetworkScript {
    static scriptTags = [];
    serverStart(): void {
      type Push = (impulse: Vec3, point?: Vec3) => void;
      const { physics } = this.entity as unknown as { physics: { applyImpulse: Push } };
      physics.applyImpulse(new Vec3(0, 60, 0));
      physics.applyImpulse(new Vec3(1, 2, 3), new Vec3(4, 5, 6));
      try {
        physics.applyImpulse(new Vec3(1, 2, 3), new Vec3(4, NaN, 6));
      } catch (error) {
        said.push((error as Error).message);
      }
    }
  }
  register(Crate, 'crate');
  const crate = object(
    'Crate',
    ...[{ type: 'rigidbody', gravityScale: 0 }, networked, { type: 'script:crate' }],
  );
  const body = bodyOf(game.addScene([crate]).findByName('Crate') as Entity);
  network.playAlone({ name: 'Ada' });
  frame(2);
  await settle();
  expect(body.speed).toBe(60);
  expect(body.pushes).toEqual([[1, 2, 3, 4, 5, 6]]);
  expect(said).toEqual(['The point of applyImpulse needs numbers, but got 4, NaN, 6.']);
});

it('spawns prefabs with an owner and values, and says when things begin and end', async () => {
  class Ball extends NetworkScript {
    static scriptTags = [synced('power'), synced('target'), server()('use')];
    power = 1;
    target: Entity | null = null;
    initialize(): void {
      said.push(['initialize', this.power, this.entity.network!.isOwner, this.target?.name]);
    }
    serverStart(): void {
      said.push(['start', this.power, this.entity.getPosition().x]);
      this.power += 1;
    }
    serverStop(): void {
      said.push(['stop', this.entity.getPosition().x]);
    }
    use(): void {
      said.push(['use', this.caller!.name]);
      this.entity.destroy();
    }
  }
  class Master extends NetworkScript {
    static scriptTags = [];
    playerJoined(player: NetworkPlayer): void {
      said.push(['joined', player.name]);
      const ball = this.app.network.spawn('prefabs/Ball.prefab.json', {
        ...{ position: new Vec3(4, 0, 0), owner: player },
        scripts: { ball: { power: 5, target: this.entity } },
      });
      ball.setPosition(8, 0, 0);
      const { physics } = ball as unknown as { physics: { velocity: Vec3 } };
      physics.velocity = new Vec3(0, 60, 0);
      try {
        said.push(ball.script);
      } catch (error) {
        said.push((error as Error).message);
      }
    }
    serverOwnerChanged(owner: number, old: number): void {
      said.push(['owner', owner, old]);
    }
  }
  register(Ball, 'ball');
  register(Master, 'master');
  // As with a server: before the scripts of a prefab start, and with what its rules set.
  for (const event of ['spawn', 'despawn']) {
    network.on(event, ({ name, network }: Entity) =>
      said.push([event, name, network!.isNew, network!.vars['ball.power']]),
    );
  }
  prefabs['prefabs/Ball.prefab.json'] = [
    object('Ball', { type: 'rigidbody', gravityScale: 0 }, networked, { type: 'script:ball' }),
  ];
  game.addScene([object('Master', networked, { type: 'script:master' })]);
  network.playAlone({ name: 'Ada' });
  frame(2);
  await settle();
  expect(said).toEqual([
    ['spawn', 'Master', false, undefined],
    ['joined', 'Ada'],
    expect.stringContaining('The scripts of “Ball” start after'),
    ['start', 5, 8],
    ['spawn', 'Ball', true, 6],
    ['initialize', 6, true, 'Master'],
  ]);
  const ball = network.find(2)!;
  frame();
  expect(ball.getPosition().y).toBeCloseTo(1); // what its spawner did with it before it was there

  said = [];
  rulesOf('Master')['master']!.entity.network!.setOwner(1);
  scriptOf<Ball>(ball, 'ball').use();
  await settle();
  expect(said).toEqual([
    ['use', 'Ada'],
    ['owner', 1, 0],
    ['despawn', 'Ball', true, 6],
    ['stop', 8],
  ]);
  expect(network.find(2)).toBeNull();
  network.playAlone();
  expect(said.slice(4)).toEqual([['despawn', 'Master', false, undefined]]);
  expect(errors).toEqual([]);
});

it('lets the code of components have rules, and gives them values', async () => {
  class Broken extends Bag {
    static override component = { type: 'bags:broken', property: 'broken', fields: [] };
    static override scriptTags = [];
    update(): void {}
  }
  const add =
    (Type: typeof Bag) =>
    (entity: Entity, data: object): Bag =>
      new Type({ app, entity, data: data as never });
  const packageOf = (_: Application, own: { addComponent(type: string, hooks: object): void }) => {
    own.addComponent('bags:bag', { add: add(Bag) });
    own.addComponent('bags:broken', {
      add: (entity: Entity) => new Broken({ app, entity, data: {} as never }),
    });
  };
  game.start(packageOf, [Bag.component, Broken.component]);

  class Giver extends NetworkScript {
    static scriptTags = [];
    playerJoined(player: NetworkPlayer): void {
      const { network } = this.app;
      const options = { owner: player, scripts: { 'bags:bag': { items: [{ name: 'torch' }] } } };
      const bag = network.spawn('prefabs/Bag.prefab.json', options);
      try {
        said.push(bagOf(bag));
      } catch (error) {
        said.push((error as Error).message);
      }
      network.spawn('prefabs/Bag.prefab.json', { scripts: { 'bags:bag': { size: 1 } } });
      network.tell(player, 'hello', { who: this.entity, at: new Vec3(1, 2, 3) });
      said.push(network.findScripts('bags:bag').length);
    }
  }
  register(Giver, 'giver');
  prefabs['prefabs/Bag.prefab.json'] = [object('Bag', networked, { type: 'bags:bag', slots: 1 })];
  network.on('rpc:hello', ({ who, at }: { who: Entity; at: Vec3 }) => said.push(who, at));
  game.addScene([
    object('Giver', networked, { type: 'script:giver' }, { type: 'bags:bag' }),
    object('Off', networked, { type: 'bags:bag', enabled: false }),
    object('Alone', { type: 'bags:bag' }),
  ]);
  frame(2);
  await settle();
  const giver = game.find('Giver');
  expect(said).toEqual([
    expect.stringMatching(/The components of “Bag” start after.*scripts: { 'bags:bag': {/),
    ...[giver, new Vec3(1, 2, 3), 1],
  ]);
  const spawned = network.find(3)!; // after the two of the scene
  expect([spawned.network!.prefab, giver.network!.prefab]).toEqual([
    'prefabs/Bag.prefab.json',
    null,
  ]);
  expect(bagOf(spawned).items).toEqual(['torch']);

  bagOf(giver).put('key');
  await settle();
  expect([bagOf(giver).items, bagOf(giver).enabled]).toEqual([['key', null], true]);
  expect(errors).toEqual([
    expect.stringMatching(/^The component “bags:bag” on “Alone” has rules, .* Network Object/),
    expect.stringMatching(/The component “bags:bag” on “Bag” has .* spawned with “size”/),
  ]);
  errors = [];
  game.addScene([object('Broken', networked, { type: 'bags:broken' })]);
  expect(errors[0]).toMatch(/^The component “bags:broken”: “update” only runs in scripts/);
});

it('lets rules use other objects, whichever is first', () => {
  class Door extends NetworkScript {
    static scriptTags = [synced('isOpen')];
    isOpen = false;
    serverUpdate(): void {
      if (this.isOpen) this.entity.translate(0, 1, 0);
    }
  }
  class Button extends NetworkScript {
    static scriptTags = [];
    door!: Entity;
    exit!: Entity;
    wall!: Entity;
    serverStart(): void {
      (this.door.script as unknown as { door: Door }).door.isOpen = true;
      said.push([this.exit.name, this.exit.getPosition().x]);
      try {
        this.exit.destroy();
      } catch (error) {
        said.push((error as Error).message);
      }
      this.entity.on('triggerstart', (other: Entity) => said.push(['in', other.name]));
    }
  }
  const entity = { type: 'entity', default: null };
  register(Door, 'door');
  register(Button, 'button', { door: entity, exit: entity, wall: entity });
  const attributes = { door: 'Door', exit: 'Exit', wall: 'none' };
  game.addScene([
    object('Button', networked, { type: 'script:button', attributes }),
    object('Door', networked, { type: 'script:door' }),
    { id: 'Exit', components: [{ type: 'transform', position: [7, 0, 0] }] },
  ]);
  frame(2);
  expect(said).toEqual([
    ['Exit', 7],
    expect.stringContaining('without a Network Object component'),
  ]);
  frame(3);
  const door = game.find('Door');
  expect(door.getPosition().y).toBeCloseTo(2); // it is shown between the last two steps
  expect(scriptOf<Door>(door, 'door').isOpen).toBe(true);
  expect(network.isOnline).toBe(false);
  expect(door.network!.hasAuthority).toBe(false); // as with a server

  game.find('Button').fire('triggerstart', door);
  expect(said.at(-1)).toEqual(['in', 'Door']);
});

it('gives the player what players move in the scene, until there is a server', () => {
  chairs();
  const character = { ...networked, authority: 'owner' };
  game.addScene([object('Hero', character), object('Crate', networked)]);
  const [hero, crate] = ['Hero', 'Crate'].map((name) => game.find(name).network!);
  expect([hero!.isOwner, hero!.hasAuthority, crate!.isOwner]).toEqual([true, true, false]);
  frame(3);
  expect(rulesOf('Chair')['chair']!.app.network.findByName('Hero')!.network!.owner).toBe(1);
  network.openSocket = () => ({ close: () => undefined }) as unknown as WebSocket;
  network.connect('ws://localhost').catch(() => undefined);
  expect(hero!.owner).toBe(0);
});

it('goes on after a mistake in a rule, and says where it was', async () => {
  class Broken extends NetworkScript {
    static scriptTags = [
      server()('use'),
      synced('cars'),
      tag('function', { server: '' })('update'),
    ];
    cars = new Map();
    serverUpdate(): void {
      this.app.keyboard!.isPressed(1);
    }
    async use(): Promise<void> {
      await Promise.resolve();
      throw new Error('Too late.');
    }
  }
  chairs();
  register(Broken, 'broken');
  game.addScene([object('Broken', networked, { type: 'script:broken' })]);
  frame(9);
  scriptOf<Broken>(game.find('Broken'), 'broken').use();
  await settle();
  expect(errors).toEqual([
    expect.stringContaining('“update” runs by itself in games, so it cannot be @server.'),
    expect.stringContaining('“cars” cannot be synced. A Map or Set cannot be sent.'),
    expect.stringMatching(
      /The script “broken” on “Broken” has an error: .*servers have no keyboard/,
    ),
    expect.stringContaining('Too late.'),
  ]);
  scriptOf<Chair>(game.find('Chair'), 'chair').sit(1);
  await settle();
  expect(said).toHaveLength(3);
});

it('says why a script has no rules', () => {
  class Lonely extends NetworkScript {}
  register(Lonely, 'lonely');
  register(Chair, 'chair');
  game.addScene([
    object('Lamp', networked, { type: 'script:lonely' }),
    object('Chair', { type: 'script:chair' }),
  ]);
  expect(errors).toEqual([
    expect.stringContaining('The script “lonely”: Easel did not read its comments'),
    expect.stringContaining('The object needs a Network Object component'),
  ]);
});

it('cannot be played alone in a build without the rules', () => {
  // As Easel leaves them out.
  class Bench extends Chair {
    static override scriptTags = [];
    static leftOut = ['@server'];
    override sit(): void {}
  }
  register(Bench as never, 'bench');
  game.addScene([object('Bench', networked, { type: 'script:bench' })]);
  frame(3);
  expect(network.players.size).toBe(0);
  expect(errors).toEqual([]);
  scriptOf<Bench>(game.find('Bench'), 'bench').sit();
  expect(errors).toEqual([expect.stringMatching(/did nothing, because "playAlone" in/)]);
  expect(() => network.playAlone()).toThrow('cannot be played alone');
});

it('leaves the rules to a server that the game connects to', async () => {
  chairs();
  frame(3);
  const chair = game.find('Chair');
  rulesOf(chair)['chair']!.entity.destroy();
  expect(network.players.size).toBe(1);
  network.openSocket = () => ({ close: () => undefined }) as unknown as WebSocket;
  network.connect('ws://localhost').catch(() => undefined);
  expect(network.players.size).toBe(0);
  expect(network.playerId).toBe(0);
  expect(chair.network!.id).toBe(0);
  frame(3);
  scriptOf<Chair>(chair, 'chair').sit(1);
  await settle();
  expect(said).toHaveLength(1);
  expect(errors.at(-1)).toContain('the game is not connected yet');

  network.disconnect();
  frame(3);
  expect(network.playerId).toBe(1);
  scriptOf<Chair>(chair, 'chair').sit(1);
  await settle();
  expect(said).toContainEqual(['sitter', 1, 0]);
});
