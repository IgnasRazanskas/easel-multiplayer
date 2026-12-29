// Scripts of a game for `server-rules.test.ts`, which run in the page and on a server. Easel writes the
// `scriptTags` of the comments itself.
import { Vec3, type Entity } from 'playcanvas';
import { NetworkScript, type ComponentArguments, type NetworkPlayer } from '../../index.js';

const tag = (name: string, tags: object, parameters?: object[]): object => ({
  ...{ name, tags, kind: parameters ? 'function' : 'field' },
  ...(parameters && { parameters }),
});

/** The code of a component, as a package has it. */
export class Bag extends NetworkScript {
  static override component = {
    type: 'bags:bag',
    property: 'bag',
    fields: [
      { name: 'slots', type: 'number', default: 2 },
      { name: 'items', type: 'json', array: true, schema: [{ name: 'name', type: 'string' }] },
      { name: 'picture', type: 'asset' },
    ],
  };
  static scriptTags = [
    tag('items', { synced: '' }),
    tag('put', { server: '' }, [{ name: 'item', type: 'string' }]),
  ];
  items: (string | null)[];
  picture: string | null;
  /** Only in games. */
  seen: unknown[] = [];

  constructor(
    args: ComponentArguments<{ slots: number; items: { name: string }[]; picture: any }>,
  ) {
    super(args);
    const { slots, items, picture } = args.data;
    this.items = Array.from({ length: slots }, (_, i) => items[i]?.name ?? null);
    this.picture = picture?.name ?? null;
  }

  /** @server */
  put(item: string): void {
    this.items[this.items.indexOf(null)] = item;
  }

  itemsChanged(items: unknown[], old?: unknown[]): void {
    this.seen.push([items, old]);
  }
}
export const bagOf = (entity: Entity): Bag => (entity as unknown as { bag: Bag }).bag;

/** Writes down what its rules hear, for everyone. */
export class Arena extends NetworkScript {
  static override scriptName = 'arena';
  static scriptTags = [
    tag('said', { synced: '' }),
    tag('begin', { server: '' }, [{ name: 'power', type: 'number' }]),
    tag('show', { server: '' }, [
      { name: 'player', type: 'number' },
      { name: 'what', type: 'Entity | Vec3 | null' },
    ]),
    tag('smash', { server: '' }, [{ name: 'what', type: 'Entity | null' }]),
    tag('heard', { all: '' }, [{ name: 'text' }]),
  ];
  goal: Entity | null = null;
  power = 2;
  said: unknown[] = [];
  /** Only in games. */
  heardHere: unknown[] = [];

  serverStart(): void {
    const { entity, goal, power } = this;
    this.said.push('start', power, goal!.name, goal!.getPosition());
    const chair = this.app.network.findByName('Chair')!;
    this.said.push(entity.getEulerAngles().y.toFixed(1), chair);
    // Whichever of them starts first.
    bagOf(chair).put('key');
    this.said.push(...bagOf(chair).items, bagOf(chair).picture);
    entity.on('land', (height: number) => this.said.push('land', height));
  }

  playerJoined(player: NetworkPlayer): void {
    const { id, name, data } = player;
    const { from } = (data ?? {}) as { from?: number[] };
    if (from) this.app.network.setView(player, new Vec3(from));
    this.said.push('joined', id === 0, name, data);
    setTimeout(() => this.said.push('timer', this.app.network.time > 0), 60);
  }

  /** @server */
  begin(power: number): void {
    const { network } = this.app;
    this.said.push('begin', power, this.caller!.name);
    const point = network.nextSpawnPoint();
    const ball = network.spawn('prefabs/Ball.prefab.json', {
      ...{ at: point, owner: this.caller },
      scripts: { ball: { arena: this.entity, speed: power } },
    });
    this.said.push(point.name, ball.name, ball.getPosition());
    this.heard('ball');
    this.later(ball).catch(() => undefined);
  }

  /** @server */
  show(player: number, what: Entity | Vec3 | null): void {
    this.app.network.setView(player, what);
  }

  /** @server */
  smash(what: Entity | null): void {
    this.said.push(what?.name ?? 'gone');
    what?.destroy();
  }

  async later(ball: Entity): Promise<void> {
    // It lands after some steps of the game, which can take longer than the timer.
    const landed = new Promise((resolve) => this.entity.once('land', resolve));
    await Promise.all([landed, new Promise((resolve) => setTimeout(resolve, 200))]);
    const isMoved = ball.getPosition().distance(new Vec3(3, 1, 0)) > 0.1;
    this.said.push('later', isMoved, ball.script!.has('ball'));
    ball.destroy();
    this.said.push(ball.enabled);
  }

  /** @all */
  heard(text: unknown): void {
    this.heardHere.push(text);
  }
}

export class Ball extends NetworkScript {
  static override scriptName = 'ball';
  static scriptTags = [];
  arena: Entity | null = null;
  speed = 1;
  private age = 0;

  serverStart(): void {
    const { said } = this.arena!.script!.get('arena') as unknown as Arena;
    said.push('ball', this.speed, this.entity.network!.owner > 0);
  }

  serverUpdate(dt: number): void {
    this.age += 1;
    this.entity.translate(this.speed * dt, 0, 0);
    if (this.age === 6) this.arena!.fire('land', Number(this.entity.getPosition().y.toFixed(3)));
  }

  serverStop(): void {
    const { said } = this.arena!.script!.get('arena') as unknown as Arena;
    said.push('stop', this.entity.getPosition().x > 3);
  }
}

export class Chair extends NetworkScript {
  static override scriptName = 'chair';
  static scriptTags = [
    tag('sitter', { synced: '' }),
    tag('tries', { synced: '' }),
    tag('sit', { server: '' }, []),
    tag('fail', { server: '' }, [{ name: 'count', type: 'number', optional: true }]),
  ];
  sitter = 0;
  tries = 0;

  /** @server */
  sit(): void {
    this.tries += 1;
    if (this.sitter === 0) this.sitter = this.caller!.id;
  }

  /** @server */
  fail(count = 1): void {
    throw new Error(`Failed ${count}`);
  }

  playerLeft({ id }: NetworkPlayer): void {
    if (this.sitter === id) this.sitter = 0;
  }
}
