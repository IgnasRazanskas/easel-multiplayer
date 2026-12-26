// Plays the scripts of a test in games that are played alone, and with a real server. Other packages with
// rules can use it for their tests too.
import { spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { Application, NullGraphicsDevice } from 'playcanvas';
import { build, normalizePath, type Plugin } from 'vite';
import { vi } from 'vitest';
import type { Network } from '../index.js';
import { FakeGame, type SceneObject } from './fake-game';

/** This package. */
const ROOT = resolve(import.meta.dirname, '..');
/**
 * The ready-made server: `cargo build` in ready/, or a path in EASEL_NET_SERVER. Without it, tests can only play
 * alone.
 */
export const PROGRAM =
  process.env['EASEL_NET_SERVER'] ??
  join(
    ROOT,
    'ready/target/debug',
    process.platform === 'win32' ? 'game-server.exe' : 'game-server',
  );
export const hasServer = existsSync(PROGRAM);

/** A scene or prefab file, with only what tests need. */
export interface SceneFile {
  scripts?: Record<string, { attributes: object }>;
  objects: SceneObject[];
}
export interface Playing {
  app: Application;
  game: FakeGame;
  network: Network;
}
interface Options {
  /** Each file with tests has its own, as they can run at the same time. */
  port: number;
  scene: SceneFile;
  /** By their paths below `public/`, also other scenes. */
  prefabs: Record<string, SceneFile>;
  /** Adds the scripts and packages that a game has. */
  prepare(app: Application, game: FakeGame): void;
}

const textOf = ({ objects, ...file }: SceneFile): string => {
  const named = objects.map((object) => ({ name: object.id, parent: null, ...object }));
  return JSON.stringify({ ...file, objects: named });
};

export class Playground {
  /** What the server said since it started. */
  printed = '';
  /** Of the game, for the next {@link startServer} and {@link createGame}. */
  tickRate = 60;
  private readonly folder = mkdtempSync(join(tmpdir(), 'easel-net-play-'));
  private readonly apps: Application[] = [];
  private server: ChildProcess | null = null;

  constructor(private readonly options: Options) {
    const { port, scene, prefabs } = options;
    this.write('public/scenes/Main.scene.json', textOf(scene));
    for (const [path, file] of Object.entries(prefabs)) this.write(`public/${path}`, textOf(file));
    this.write('server.json', JSON.stringify({ public: 'public', listen: `127.0.0.1:${port}` }));
    const read = (path: string): BodyInit =>
      readFileSync(join(this.folder, 'public', path)) as unknown as BodyInit;
    vi.stubGlobal('fetch', async (path: string) => new Response(read(path)));
  }

  write(path: string, contents: string | Uint8Array): void {
    mkdirSync(dirname(join(this.folder, path)), { recursive: true });
    writeFileSync(join(this.folder, path), contents);
  }

  /**
   * One file with the rules for the server, as Easel makes it of the scripts of a game.
   * @param files Every class that they export is a script.
   */
  async bundle(files: string[], plugins: Plugin[] = []): Promise<void> {
    const entry = normalizePath(join(ROOT, 'rules/server.js'));
    const own = normalizePath(join(ROOT, 'index.js'));
    const engine = join(ROOT, 'node_modules/playcanvas/build/playcanvas/src/index.js');
    const made = await build({
      ...{ configFile: false, logLevel: 'error', publicDir: false },
      resolve: { alias: [{ find: /^playcanvas$/, replacement: engine }] },
      plugins: [
        {
          name: 'scripts',
          enforce: 'pre',
          // What scripts import from this package is another one on the server.
          resolveId(id, from) {
            if (id === 'scripts') return '\0scripts';
            const isOwn = from && normalizePath(resolve(dirname(from), id)) === own;
            return id === 'easel-net' || isOwn ? entry : null;
          },
          load: (id) =>
            id === '\0scripts'
              ? [
                  `import { start } from ${JSON.stringify(entry)};`,
                  ...files.map((file, i) => `import * as file${i} from ${JSON.stringify(file)};`),
                  `start([${files.map((_, i) => `...Object.values(file${i})`).join(', ')}]);`,
                ].join('\n')
              : null,
        },
        ...plugins,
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
    this.write('scripts.js', (made as unknown as { output: [{ code: string }] }).output[0].code);
  }

  /**
   * A game of one player, with the scene of the server.
   * @param tickRate What its own settings say, if that is not the same as on the server.
   */
  createGame(tickRate = this.tickRate): Playing {
    // Without a page, as the connections of one do not work in tests.
    const canvas = { getBoundingClientRect: () => ({ width: 1, height: 1 }) } as HTMLCanvasElement;
    const app = new Application(canvas, { graphicsDevice: new NullGraphicsDevice(canvas) });
    this.apps.push(app);
    const game = new FakeGame(app, { tickRate });
    this.options.prepare(app, game);
    game.addScene(this.options.scene.objects, undefined, 'scenes/Main.scene.json');
    return { app, game, network: app.network };
  }

  /** Goes on with all games until something is true. */
  async play(isDone: () => boolean): Promise<void> {
    for (let i = 0; i < 200; i++) {
      for (const app of this.apps) app.update(1 / 60);
      if (isDone()) return;
      await new Promise((done) => setTimeout(done, 16));
    }
    throw new Error(`It did not happen. The server said:\n${this.printed}`);
  }

  async join(
    { network }: Pick<Playing, 'network'>,
    options?: object,
    address = `ws://127.0.0.1:${this.options.port}`,
  ): Promise<void> {
    let result: unknown = null;
    network.connect(address, options).then(
      () => (result = 'joined'),
      (error: unknown) => (result = error),
    );
    await this.play(() => result !== null);
    if (result !== 'joined') throw result;
  }

  async startServer(...options: string[]): Promise<void> {
    this.printed = '';
    this.write('public/game-settings.json', JSON.stringify({ tickRate: this.tickRate }));
    const server = spawn(PROGRAM, options, { cwd: this.folder, stdio: ['ignore', 'pipe', 'pipe'] });
    this.server = server;
    for (const output of [server.stdout, server.stderr]) {
      output.setEncoding('utf8').on('data', (text: string) => (this.printed += text));
    }
    await vi.waitUntil(
      () => this.printed.includes('is open on port') || server.exitCode !== null,
      10_000,
    );
  }

  /** After each test. */
  async stop(): Promise<void> {
    for (const app of this.apps.splice(0)) app.destroy();
    if (this.server?.kill()) await once(this.server, 'exit');
    this.server = null;
    this.tickRate = 60;
  }

  /** After all tests. */
  remove(): void {
    vi.unstubAllGlobals();
    rmSync(this.folder, { recursive: true, force: true, maxRetries: 5 });
  }
}
