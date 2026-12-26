// A script for `server-rules.test.ts` that goes from scene to scene. Easel writes the `scriptTags` itself.
import { NetworkScript, type NetworkPlayer } from '../../index.js';

/** What is at the top of a file stays when the scene changes. */
const score = new Map<number, number>();

export class Match extends NetworkScript {
  static override scriptName = 'match';
  static scriptTags = [
    { name: 'about', kind: 'field', tags: { synced: '' } },
    ...['go', 'win'].map((name) => ({
      ...{ name, kind: 'function', tags: { server: '' } },
      parameters: [{ name: 'next', type: 'string' }],
    })),
  ];
  /** What its rules know of the scene, for everyone. */
  about: unknown[] = [];

  serverStart(): void {
    const { scene, players, loading } = this.app.network;
    this.about = [scene, players.size, loading.size];
  }

  playerJoined({ id, name }: NetworkPlayer): void {
    this.about.push(name, score.get(id) ?? 0);
  }

  playerLeft({ name }: NetworkPlayer): void {
    this.about.push(`${name} left`);
  }

  serverStop(): void {
    this.about.push('stop');
    this.app.network.broadcast('over', this.app.network.scene);
  }

  /** @server */
  go(next: string): void {
    this.app.network.loadScene(next);
  }

  /** @server */
  win(next: string): void {
    const { id } = this.caller!;
    this.go(next);
    score.set(id, (score.get(id) ?? 0) + 1);
  }
}
