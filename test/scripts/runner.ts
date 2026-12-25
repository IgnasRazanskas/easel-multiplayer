// A character that a script moves, for `server-rules.test.ts`.
import { Vec3 } from 'playcanvas';
import { NetworkScript, type Mover, type NetworkPlayer } from '../../index.js';

export class Runners extends NetworkScript {
  static override scriptName = 'runners';
  static scriptTags = [];

  playerJoined(player: NetworkPlayer): void {
    if (!(player.data as { runs?: boolean } | null)?.runs) return;
    this.app.network.spawn('prefabs/Runner.prefab.json', {
      ...{ position: new Vec3(0, 1, 0), owner: player },
    });
  }
}

/** Runs, jumps and slides, with math that is different in every engine. */
export class Runner extends NetworkScript {
  static override scriptName = 'runner';
  static scriptTags = [
    { name: 'fall', tags: { predicted: '' }, kind: 'field' },
    { name: 'drift', tags: { predicted: '' }, kind: 'field' },
    { name: 'heard', tags: { synced: '' }, kind: 'field' },
    { name: 'throwUp', tags: { server: '' }, kind: 'function', parameters: [{ name: 'speed' }] },
  ];
  static input = { x: 0, z: 0, jump: false };
  static once = ['jump'];
  speed = 5;
  fall = 0;
  drift = new Vec3();
  /** What the rules saw. */
  heard: number[] = [];

  predictedUpdate(mover: Mover, input: typeof Runner.input, dt: number): void {
    if (mover.isGrounded) this.fall = input.jump ? 5 : Math.max(this.fall, 0);
    this.fall -= mover.gravity * dt;
    const angle = Math.atan2(input.x, input.z);
    const strength = Math.min(1, Math.hypot(input.x, input.z)) * this.speed;
    const wanted = new Vec3(Math.sin(angle) * strength, 0, Math.cos(angle) * strength);
    this.drift = new Vec3().lerp(this.drift, wanted, 1 - Math.exp(-8 * dt));
    if (strength > 0) mover.turnTo((angle * 180) / Math.PI);
    mover.pushForce = 100;
    const { x, z } = this.drift;
    mover.walk(x * dt, this.fall * dt, z * dt);
  }

  /** @server */
  throwUp(speed: number): void {
    this.heard = [this.entity.getPosition().x, this.drift.x];
    this.fall = speed;
  }
}
