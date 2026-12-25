// Scripts of a game for `server-rules.test.ts`, which run in the page and on a server. Easel writes the
// `scriptTags` of the comments itself.
import { Vec3, type Entity } from 'playcanvas';
import { NetworkScript, type NetworkPlayer } from '../../index.js';

const tag = (name: string, tags: object, parameters?: object[]): object => ({
  ...{ name, tags, kind: parameters ? 'function' : 'field' },
  ...(parameters && { parameters }),
});

/** Writes down what its rules hear, for everyone. */
export class Arena extends NetworkScript {
  static override scriptName = 'arena';
  static scriptTags = [
    tag('said', { synced: '' }),
    tag('begin', { server: '' }, [{ name: 'power', type: 'number' }]),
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
    this.said.push(entity.getEulerAngles().y.toFixed(1), this.app.network.findByName('Chair'));
    entity.on('land', (height: number) => this.said.push('land', height));
    setTimeout(() => this.said.push('timer', this.app.network.time > 0), 60);
  }

  playerJoined({ id, name, data }: NetworkPlayer): void {
    this.said.push('joined', id === 0, name, data);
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

  async later(ball: Entity): Promise<void> {
    await new Promise((resolve) => setTimeout(resolve, 200));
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
