import { vi } from 'vitest';
import type {
  AiTool,
  BuildStep,
  Command,
  CommandOptions,
  DownloadOptions,
  Easel,
  InstallOptions,
  LinkedPackage,
  OutputConsole,
  PlayStart,
  Program,
  RunOptions,
  RunResult,
  ScriptBundle,
  ScriptBundleOptions,
  StartOptions,
} from '../editor/easel';

/** A program in the background that prints and ends when a test says so. */
export class FakeProgram implements Program {
  isRunning = true;
  exitCode: number | null = null;
  problem: string | null = null;
  readonly output: { text: string; isError: boolean }[] = [];
  private readonly printed: ((text: string, isError: boolean) => void)[] = [];
  private readonly ended: (() => void)[] = [];

  constructor(readonly id = 'server') {}

  print(text: string, isError = false): void {
    this.output.push({ text, isError });
    for (const listener of this.printed) listener(text, isError);
  }
  end(exitCode: number | null): void {
    if (!this.isRunning) return;
    this.isRunning = false;
    this.exitCode = exitCode;
    this.problem = exitCode ? `It ended with the code ${exitCode}.` : null;
    for (const listener of this.ended) listener();
  }
  onOutput(listener: (text: string, isError: boolean) => void) {
    this.printed.push(listener);
    return { remove: () => undefined };
  }
  onEnd(listener: () => void) {
    this.ended.push(listener);
    return { remove: () => undefined };
  }
  write = () => Promise.resolve();
  stop = vi.fn(() => {
    this.end(null);
    return Promise.resolve();
  });
}

/** With everything that it shows, and only what is shown as an error. */
type FakeConsole = OutputConsole & { text: string; errors: string };

/** The parts of Easel that the package uses, with a project in memory. */
export class FakeEasel {
  /** Paths in the project, and what is in the files. */
  readonly project = new Map<string, string>();
  /** Those of the package itself. */
  readonly own = new Map<string, string>();
  /** What `programs.find` knows. */
  readonly found = new Map([['cargo', '/bin/cargo']]);
  /** What the package started, the latest last. */
  readonly started: FakeProgram[] = [];
  readonly commands = new Map<string, Command & CommandOptions>();
  readonly steps: BuildStep[] = [];
  readonly tools: AiTool[] = [];
  readonly notices: string[] = [];
  readonly alerts: [message: string, detail?: string][] = [];
  readonly stored = new Map<string, unknown>();
  readonly confirm = vi.fn(() => Promise.resolve(true));
  readonly run = vi.fn<(options: RunOptions) => Promise<RunResult>>();
  readonly start = vi.fn<(options: StartOptions) => Promise<Program>>(({ id }) => {
    const program = new FakeProgram(id);
    this.started.push(program);
    return Promise.resolve(program);
  });
  /** The names of the scripts with rules that the game has. */
  rules: string[] = [];
  /** What is in them once they are one file. */
  code = 'code';
  readonly bundle = vi.fn((_: ScriptBundleOptions): Promise<ScriptBundle> => {
    const scripts = this.rules.map((name) => ({ name, path: `src/scripts/${name}.ts` }));
    return Promise.resolve({ code: this.code, map: 'map', file: '/bundles/easel-net.js', scripts });
  });
  readonly download = vi.fn((_: DownloadOptions) => Promise.resolve('/downloads/1'));
  /** Makes files of this package, as its developers have them. */
  makeReady(...files: string[]): void {
    for (const file of files) this.own.set(`ready/dist/${file}`, 'program');
  }
  console!: FakeConsole;
  /** What Play does before a game starts. */
  beforePlay!: (start: PlayStart) => void | Promise<void>;
  /** Whether a Play window is open. */
  isPlaying = false;
  /** Closes the last Play window. */
  endPlay!: () => void;
  /** Tells the package that files may have changed. */
  changed!: () => void;
  /** Other packages that the project links, and what is in their files. */
  readonly linked: { about: LinkedPackage; files: Map<string, string> }[] = [];
  /** Tells the package that there are others now. */
  packagesChanged!: () => void;
  readonly installs: string[] = [];

  /** Links a package with server code, unless `about` says something else. */
  link(name: string, files: Record<string, string>, about: Partial<LinkedPackage> = {}) {
    const item = {
      ...{ name, title: name.toUpperCase(), version: '1.0.0', folder: `/packages/${name}` },
      ...{ needs: ['easel-net'], can: ['programs'], wants: [], components: [] },
      ...about,
    } as LinkedPackage;
    this.linked.push({ about: item, files: new Map(Object.entries(files)) });
    return item as { -readonly [K in keyof LinkedPackage]: LinkedPackage[K] };
  }

  private filesOf(name: string): Map<string, string> {
    if (name === 'easel-net') return this.own;
    const files = this.linked.find(({ about }) => about.name === name)?.files;
    if (!files) throw new Error(`The project does not link the package ${name}.`);
    return files;
  }

  private list(folder: string, deep: boolean, files = this.project) {
    return [...files]
      .filter(([path]) => folder === '' || path.startsWith(`${folder}/`))
      .filter(([path]) => deep || !path.slice(folder.length + 1).includes('/'))
      .map(([path, text]) => ({ path, size: text.length }));
  }

  private createPlay() {
    const isPlaying = (): boolean => this.isPlaying;
    return {
      get isPlaying() {
        return isPlaying();
      },
      before: (prepare: (start: PlayStart) => void | Promise<void>) => {
        this.beforePlay = prepare;
      },
      onStop: (listener: () => void) => {
        this.endPlay = () => {
          this.isPlaying = false;
          listener();
        };
      },
    };
  }

  /** Easel has other functions for files of the game. */
  private outside(path: string): string {
    if (path.startsWith('public/')) throw new Error(`${path} is in public/. Use easel.assets.`);
    return path;
  }

  private readText(path: string): Promise<string> {
    const text = this.project.get(path);
    if (text === undefined) return Promise.reject(new Error(`There is no file ${path}.`));
    return Promise.resolve(text);
  }

  readonly easel = {
    play: this.createPlay(),
    package: {
      ...{ name: 'easel-net', title: 'Multiplayer' },
      url: (path: string) => `own:${path}`,
      file: (path: string) => `/packages/easel-net/${path}`,
    },
    files: {
      bundleScripts: this.bundle,
      list: (folder: string, { deep = true } = {}) => Promise.resolve(this.list(folder, deep)),
      read: async (path: string) => this.readText(this.outside(path)),
      readText: async (path: string) => this.readText(this.outside(path)),
      write: async (path: string, text: string) => void this.project.set(this.outside(path), text),
      remove: (path: string) => {
        for (const key of [...this.project.keys()]) {
          if (key === path || key.startsWith(`${path}/`)) this.project.delete(key);
        }
        return Promise.resolve();
      },
      // Files with "mine" in them are those that someone changed.
      install: ({ from, to, replace, package: source = 'easel-net' }: InstallOptions) => {
        this.installs.push(`${source}/${from}`);
        const kept: string[] = [];
        for (const [path, text] of this.filesOf(source)) {
          if (!path.startsWith(`${from}/`)) continue;
          const target = to + path.slice(from.length);
          if (!replace && this.project.get(target)?.includes('mine')) kept.push(target);
          else this.project.set(target, text);
        }
        return Promise.resolve({ added: [], updated: [], kept });
      },
      onChange: (listener: () => void) => {
        this.changed = listener;
        return { remove: () => undefined };
      },
    },
    assets: {
      list: () =>
        this.list('public', true).map(({ path, size }) => ({ path: path.slice(7), size })),
      read: (path: string) => this.readText(`public/${path}`),
      readText: (path: string) => this.readText(`public/${path}`),
      write: (path: string, text: string) =>
        Promise.resolve(void this.project.set(`public/${path}`, text)),
    },
    packages: {
      linked: () => [
        ...[{ name: 'easel-net', folder: '/packages/easel-net', needs: [], components: [] }],
        ...this.linked.map(({ about }) => about),
      ],
      list: (name: string, folder = '') =>
        Promise.resolve(this.list(folder, true, this.filesOf(name))),
      readText: (name: string, path: string) => Promise.resolve(this.filesOf(name).get(path)),
      onChange: (listener: () => void) => {
        this.packagesChanged = listener;
        return { remove: () => undefined };
      },
    },
    programs: {
      find: (name: string) => Promise.resolve(this.found.get(name) ?? null),
      get: () => Promise.resolve(this.started.at(-1) ?? null),
      run: this.run,
      start: this.start,
      download: this.download,
    },
    storage: {
      get: (key: string, fallback: unknown) => this.stored.get(key) ?? fallback,
      set: (key: string, value: unknown) => void this.stored.set(key, value),
    },
    commands: {
      add: (options: CommandOptions) => {
        const command = { isActive: false, isBusy: false, isHidden: false, ...options };
        this.commands.set(options.id, command as Command & CommandOptions);
        return command;
      },
    },
    consoles: {
      add: (options: { empty: string }) => {
        const nothing = { text: '', errors: '', problem: null, status: null, inPlay: false };
        const added = { ...nothing, ...options };
        this.console = Object.assign(added, {
          write: (text: string, isError = false) => {
            this.console.text += text;
            if (isError) this.console.errors += text;
          },
          print: (line: string) => void (this.console.text += `${line}\n`),
          clear: () => void Object.assign(this.console, { text: '', errors: '' }),
          show: vi.fn(),
        }) as unknown as FakeConsole;
        return this.console;
      },
    },
    build: {
      addStep: (step: BuildStep) => {
        this.steps.push(step);
        return { remove: () => void this.steps.splice(this.steps.indexOf(step), 1) };
      },
    },
    ai: { addTool: (tool: AiTool) => void this.tools.push(tool) },
    notify: (message: string) => void this.notices.push(message),
    alert: (message: string, { detail }: { detail?: string } = {}) => {
      this.alerts.push([message, detail]);
      return Promise.resolve();
    },
    confirm: this.confirm,
  } as unknown as Easel;
}
