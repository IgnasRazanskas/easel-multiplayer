import { findProblem, NEEDS_RUST, PLAIN_OUTPUT } from './cargo';
import type { Easel, OutputConsole, Program } from './easel';
import { SERVER } from './server-files';
import type { ServerPackages } from './server-packages';

export interface GameServerState {
  /** While it is `starting`, Rust builds it. That takes minutes the first time. */
  status: 'stopped' | 'starting' | 'running';
  /** Where games connect to, while it is running. */
  port: number | null;
  /** Why it ended by itself. Null if it did not. */
  problem: string | null;
}

const PROGRAM = 'server';
/** Remembers the port, as what the server printed first is gone after a while. */
const PORT = 'port';

/** Builds and runs the server of the project, like `cargo run` in its folder. */
export class GameServer {
  state: GameServerState = { status: 'stopped', port: null, problem: null };
  /** The one that runs, or that ended by itself. */
  private program: Program | null = null;
  /** Counts what it was told to do, of which only the last counts. */
  private turn = 0;
  /** One thing after the other, as there is only one server at a time. */
  private work: Promise<unknown> = Promise.resolve();
  /** Called once it is not starting anymore. */
  private waiting: (() => void)[] = [];

  /**
   * @param packages Brings the code of packages into the project before each start.
   * @param onChange Called after every change of the state, with the one before.
   */
  constructor(
    private readonly easel: Pick<Easel, 'programs' | 'storage'>,
    private readonly packages: Pick<ServerPackages, 'sync'>,
    private readonly output: Pick<OutputConsole, 'write' | 'clear'>,
    private readonly onChange: (before: GameServerState) => void,
  ) {}

  /** Finds the one that runs since before the window or this package was loaded again. */
  async find(): Promise<void> {
    const { turn } = this;
    const program = await this.easel.programs.get(PROGRAM);
    if (!program || turn !== this.turn) return;
    const port = this.easel.storage.get<number | null>(PORT, null);
    this.follow(program, port);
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
   * Builds and runs it anew, so it has the code and the saved files of now. Does nothing unless it
   * was started: it runs, or it ended by itself, which a change may have fixed. Resolves once it is not
   * starting anymore: games can connect, or it ended.
   */
  async restart(): Promise<void> {
    if (!this.isStarted) return;
    const turn = ++this.turn;
    this.output.clear();
    this.change({ status: 'starting', port: null, problem: null });
    await this.next(async () => {
      await this.end();
      // It was stopped meanwhile, or is started again by another call.
      if (turn !== this.turn) return;
      try {
        await this.launch(turn);
      } catch (error) {
        const problem = error instanceof Error ? error.message : String(error);
        if (turn === this.turn) this.change({ status: 'stopped', port: null, problem });
      }
    });
    if (this.state.status === 'starting') {
      await new Promise<void>((resolve) => this.waiting.push(resolve));
    }
  }

  /** Ends it, if it runs. Resolves when its port is free again. */
  async stop(): Promise<void> {
    const turn = ++this.turn;
    await this.next(async () => {
      await this.end();
      if (turn === this.turn) this.change({ status: 'stopped', port: null, problem: null });
    });
  }

  /** Whether the user started it and did not stop it since. */
  get isStarted(): boolean {
    return this.state.status !== 'stopped' || this.state.problem !== null;
  }

  private next(step: () => Promise<void>): Promise<void> {
    const done = this.work.then(step);
    this.work = done.catch(() => undefined);
    return done;
  }

  private async launch(turn: number): Promise<void> {
    const { programs, storage } = this.easel;
    const command = await programs.find('cargo');
    if (!command) throw new Error(NEEDS_RUST);
    if (turn !== this.turn) return;
    storage.set(PORT, undefined);
    this.output.clear();
    this.change({ status: 'starting', port: null, problem: null });
    try {
      const { notes, args: more } = await this.packages.sync();
      if (turn !== this.turn) return;
      for (const note of notes) this.output.write(`${note}\n`);
      const args = more.length > 0 ? ['run', '--', ...more] : ['run'];
      const options = { args, folder: SERVER, env: PLAIN_OUTPUT };
      const program = await programs.start({ id: PROGRAM, command, ...options });
      // One that nobody wants anymore is ended by what comes next.
      if (turn === this.turn) this.follow(program, null);
      else this.program = program;
    } catch (error) {
      if (turn === this.turn) this.change({ status: 'stopped', port: null, problem: null });
      throw error;
    }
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
    const print = (text: string): void => {
      // What one that was replaced still prints is not about the one of now.
      if (this.program !== program) return;
      this.output.write(text);
      if (this.state.status !== 'running') this.findPort(program);
    };
    const end = (): void => {
      if (this.program !== program) return;
      const isStopped = program.exitCode === null && program.problem === null;
      const problem = isStopped ? null : findProblem(textOf(program));
      this.change({ status: 'stopped', port: null, problem });
    };
    // Rust says what it does where others say what is wrong, so nothing is shown as an error.
    for (const { text } of program.output) this.output.write(text);
    if (!program.isRunning) return end();
    this.change({ status: port === null ? 'starting' : 'running', port, problem: null });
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
    this.change({ status: 'running', port, problem: null });
  }

  private change(state: GameServerState): void {
    const before = this.state;
    this.state = state;
    this.onChange(before);
    if (state.status === 'starting') return;
    for (const resolve of this.waiting.splice(0)) resolve();
  }
}

function textOf({ output }: Program): string {
  return output.map(({ text }) => text).join('');
}
