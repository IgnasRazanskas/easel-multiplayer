import { findProblem, lastWords, NEEDS_RUST, NOT_READY, PLAIN_OUTPUT } from './cargo';
import type { Easel, OutputConsole, Program, StartOptions } from './easel';
import { findReadyServer, type System } from './ready-server';
import { bundleRules, hasEngine, rulesProblem } from './rules';
import { ServerErrors } from './server-errors';
import { readSettings, SERVER, serverKind, type ServerKind } from './server-files';
import type { ServerPackages } from './server-packages';

export interface GameServerState {
  status: 'stopped' | 'starting' | 'running';
  /** What takes time while it is `starting`, such as `being built…`. */
  step: string | null;
  /** Where games connect to, while it is running. */
  port: number | null;
  /** Why it ended by itself. Null if it did not. */
  problem: string | null;
}

/** How much of what it printed the AI gets, in characters. */
const MAX_TOLD = 8000;

const PROGRAM = 'server';
/** Remembers the port, as what the server printed first is gone after a while. */
const PORT = 'port';

const STOPPED: GameServerState = { status: 'stopped', step: null, port: null, problem: null };
const STEPS: Record<ServerKind, string> = { ready: 'starting…', rust: 'being built…' };
/** Lets games in Play host too. */
const HOSTING = '--with-companion';
/** What the library of Steam prints where errors go, each time that it starts. */
const STEAM_STARTS = /^(?:SteamInternal_SetMinidumpSteamID:|Setting breakpad minidump AppID).*$/gm;

type Parts = Pick<Easel, 'files' | 'package' | 'packages' | 'programs' | 'storage'>;

/** Runs the server of the project: the finished one with its scripts, or like `cargo run` its Rust code. */
export class GameServer {
  state: GameServerState = STOPPED;
  /** The last error since it started, such as that of a rule. It runs on after those. */
  error: string | null = null;
  /** The one that runs, or that ended by itself. */
  private program: Program | null = null;
  private kind: ServerKind = 'ready';
  /** Counts what it was told to do, of which only the last counts. */
  private turn = 0;
  /** One thing after the other, as there is only one server at a time. */
  private work: Promise<unknown> = Promise.resolve();
  /** Called once it is not starting anymore. */
  private waiting: (() => void)[] = [];
  private readonly errors = new ServerErrors((error) => {
    this.error = error;
    this.onChange(this.state);
  });

  /**
   * @param packages Brings the code of packages into the project before each start.
   * @param system Which of the finished servers this computer can run.
   * @param onChange Called after every change of the state, with the one before.
   */
  constructor(
    private readonly easel: Parts,
    private readonly packages: Pick<ServerPackages, 'sync'>,
    private readonly system: System | null,
    private readonly output: Pick<OutputConsole, 'write' | 'clear'>,
    private readonly onChange: (before: GameServerState) => void,
  ) {}

  /** Finds the one that runs since before the window or this package was loaded again. */
  async find(): Promise<void> {
    const { turn } = this;
    const program = await this.easel.programs.get(PROGRAM);
    const kind = await serverKind(this.easel);
    if (!program || turn !== this.turn) return;
    this.kind = kind ?? 'ready';
    const port = this.easel.storage.get<number | null>(PORT, null);
    this.follow(program, port);
  }

  /** The last of what it printed. */
  get printed(): string {
    return this.program ? textOf(this.program).slice(-MAX_TOLD) : '';
  }

  /** Starts it, unless it runs. Rejects with a message for the user if it cannot. */
  async start(): Promise<void> {
    if (this.state.status !== 'stopped') return;
    const turn = ++this.turn;
    await this.next(async () => {
      if (turn === this.turn) await this.launch(turn);
    });
  }

  /**
   * Runs it anew, so it has the code and the saved files of now. Resolves once it is not starting
   * anymore: games can connect, or it ended.
   */
  async restart(): Promise<void> {
    const turn = ++this.turn;
    this.empty();
    this.change({ ...STOPPED, status: 'starting', step: 'starting…' });
    await this.next(async () => {
      await this.end();
      // It was stopped meanwhile, or is started again by another call.
      if (turn !== this.turn) return;
      try {
        await this.launch(turn);
      } catch (error) {
        const problem = error instanceof Error ? error.message : String(error);
        if (turn === this.turn) this.change({ ...STOPPED, problem });
      }
    });
    await this.settled();
  }

  /** Resolves once it is not starting anymore: games can connect, or it ended. */
  async settled(): Promise<void> {
    if (this.state.status !== 'starting') return;
    await new Promise<void>((resolve) => this.waiting.push(resolve));
  }

  /** Ends it, if it runs. Resolves when its port is free again. */
  async stop(): Promise<void> {
    const turn = ++this.turn;
    await this.next(async () => {
      await this.end();
      if (turn === this.turn) this.change(STOPPED);
    });
  }

  private next(step: () => Promise<void>): Promise<void> {
    const done = this.work.then(step);
    this.work = done.catch(() => undefined);
    return done;
  }

  private async launch(turn: number): Promise<void> {
    const { programs, storage } = this.easel;
    const kind = (await serverKind(this.easel)) ?? 'ready';
    if (turn !== this.turn) return;
    this.kind = kind;
    storage.set(PORT, undefined);
    this.empty();
    this.change({ ...STOPPED, status: 'starting', step: STEPS[kind] });
    try {
      const { notes, args } = await this.packages.sync();
      if (turn !== this.turn) return;
      for (const note of notes) this.note(note);
      const command = await (kind === 'rust' ? this.compiled(args) : this.ready(args, turn));
      if (turn !== this.turn) return;
      const program = await programs.start({ id: PROGRAM, folder: SERVER, ...command });
      // One that nobody wants anymore is ended by what comes next.
      if (turn === this.turn) this.follow(program, null);
      else this.program = program;
    } catch (error) {
      if (turn === this.turn) this.change(STOPPED);
      throw error;
    }
  }

  /** How to run the finished server of this package. */
  private async ready(args: readonly string[], turn: number): Promise<Omit<StartOptions, 'id'>> {
    if (!this.system) throw new Error(NOT_READY);
    const rules = await bundleRules(this.easel, 'play');
    const { program } = await findReadyServer(this.easel, this.system, {
      withSteam: 'steamApp' in (await readSettings(this.easel)),
      onProgress: (part) => {
        if (turn !== this.turn) return;
        const step = `being downloaded… ${Math.round(part * 100)}%`;
        this.change({ ...STOPPED, status: 'starting', step });
      },
    });
    return { command: program, args: [HOSTING, ...scriptsOf(rules), ...args] };
  }

  /** How to compile and run the Rust code of the project. */
  private async compiled(args: readonly string[]): Promise<Omit<StartOptions, 'id'>> {
    const command = await this.easel.programs.find('cargo');
    if (!command) throw new Error(NEEDS_RUST);
    const rules = await bundleRules(this.easel, 'play');
    const problem = rules && (await rulesProblem(this.easel));
    if (problem !== null) this.note(problem);
    const canRun = rules !== null && problem === null;
    const features = canRun ? ['--features', 'scripts'] : [];
    const hosting = (await hasEngine(this.easel)) ? [HOSTING] : [];
    const more = [...hosting, ...(canRun ? scriptsOf(rules) : []), ...args];
    return {
      command,
      args: ['run', ...features, ...(more.length > 0 ? ['--', ...more] : [])],
      env: PLAIN_OUTPUT,
    };
  }

  private empty(): void {
    this.output.clear();
    this.errors.clear();
    this.error = null;
  }

  private note(text: string): void {
    this.output.write(`${text}\n`);
  }

  /** Ends the program without a word about it, as whoever calls this knows what comes next. */
  private async end(): Promise<void> {
    const { program } = this;
    this.program = null;
    if (program?.isRunning) await program.stop();
  }

  /** @param port Where it is open, if that is known already. */
  private follow(program: Program, port: number | null): void {
    this.program = program;
    const show = (text: string, isError: boolean, isRunning: boolean): void => {
      // Until it runs, Rust says what it does where others say what is wrong.
      const rest = text.replace(STEAM_STARTS, '');
      const isFine = !isError || (rest !== text && rest.trim() === '');
      const isWrong = !isFine && (isRunning || this.kind === 'ready');
      this.output.write(text, isWrong);
      if (isWrong) this.errors.add(text);
    };
    const print = (text: string, isError: boolean): void => {
      // What one that was replaced still prints is not about the one of now.
      if (this.program !== program) return;
      show(text, isError, this.state.status === 'running');
      if (this.state.status !== 'running') this.findPort(program);
    };
    const end = (): void => {
      if (this.program !== program) return;
      const isStopped = program.exitCode === null && program.problem === null;
      const reason = this.kind === 'rust' ? findProblem : lastWords;
      const problem = isStopped ? null : reason(textOf(program));
      this.change({ ...STOPPED, problem });
    };
    for (const { text, isError } of program.output) show(text, isError, port !== null);
    if (!program.isRunning) return end();
    const step = port === null ? (this.state.step ?? 'starting…') : null;
    this.change({ status: port === null ? 'starting' : 'running', step, port, problem: null });
    if (port === null) this.findPort(program);
    program.onOutput(print);
    program.onEnd(end);
  }

  private findPort(program: Program): void {
    // What `App::run` of the server prints when games can connect.
    const [, found] = / is open on port (\d+)/.exec(textOf(program)) ?? [];
    if (found === undefined) return;
    const port = Number(found);
    this.easel.storage.set(PORT, port);
    this.change({ status: 'running', step: null, port, problem: null });
  }

  private change(state: GameServerState): void {
    const before = this.state;
    this.state = state;
    this.onChange(before);
    if (state.status === 'starting') return;
    for (const resolve of this.waiting.splice(0)) resolve();
  }
}

function scriptsOf(rules: { file: string } | null): string[] {
  return rules ? ['--scripts', rules.file] : [];
}

function textOf({ output }: Program): string {
  return output.map(({ text }) => text).join('');
}
