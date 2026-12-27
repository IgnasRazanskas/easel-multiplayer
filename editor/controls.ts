import type { Easel } from './easel';
import { GameServer, type GameServerState } from './game-server';
import { prepareMovement } from './movement';
import type { System } from './ready-server';
import { serverKind, type ServerKind } from './server-files';
import type { ServerPackages } from './server-packages';

const NO_SERVER =
  'This project has no multiplayer server. File ▸ Add Multiplayer Server… adds one.';
const NO_OUTPUT = 'The server has not printed anything yet.';
/** What Play says if it leaves the server alone, as the new game may have newer files than that. */
const GOES_ON =
  'The server goes on, as other games are open. If you changed scenes or scripts, stop and start it.';
/** Remembers that the user does not want Play to start the server. */
const IS_OFF = 'server-off';

export interface ServerControls {
  /** What the server does now, and what it printed last. For the AI. */
  describe(): string;
  /** What server the project has, as far as it is known. */
  readonly kind: ServerKind | null;
  /** Call when a server may have been added to the project, or removed from it. */
  refresh(): Promise<void>;
}

/**
 * The two buttons next to Play: one starts and stops the server, the other opens the console with what
 * it prints. They are hidden while the project has no server. Play starts it too.
 * @param system Which of the finished servers this computer can run. Null for none.
 * @param onKind Called when the project has another server now, or none anymore.
 */
export function addServerControls(
  easel: Easel,
  packages: ServerPackages,
  system: System | null,
  onKind: (kind: ServerKind | null) => void,
): ServerControls {
  let kind: ServerKind | null = null;
  /** Whether it goes on when nobody plays anymore, because the user started it. */
  let isKept = true;
  /**
   * Whether games that are open can be connected to the server that runs. `easel.play.isPlaying` alone
   * does not tell: when the server gets ready for a game, the window of that can be open already.
   */
  let hasGames = false;
  /** What tells the Play window that waits what is going on. */
  let tellPlay: ((step: string) => void) | null = null;
  /** Whether a click is being handled. Others are ignored meanwhile. */
  let isBusy = false;
  const isOff = (): boolean => easel.storage.get(IS_OFF, false);

  const output = easel.consoles.add({ id: 'server', title: 'Server Console', empty: NO_SERVER });
  const server = new GameServer(easel, packages, system, output, (before) => {
    tell(before);
    update();
  });
  const toggle = easel.commands.add({
    ...{ id: 'server', title: 'Start Server', menu: 'none', toolbar: true, icon: 'server' },
    run: async () => {
      if (isBusy) return;
      const isStart = server.state.status === 'stopped';
      isBusy = true;
      isKept = true;
      hasGames = easel.play.isPlaying;
      easel.storage.set(IS_OFF, isStart ? undefined : true);
      update();
      try {
        await (isStart ? server.start() : server.stop());
      } catch (error) {
        const reason = error instanceof Error ? error.message : String(error);
        easel.notify(`Could not ${isStart ? 'start' : 'stop'} the server. ${reason}`);
      } finally {
        isBusy = false;
        update();
      }
    },
  });
  const show = easel.commands.add({
    ...{ id: 'server-console', title: 'Show Server Console', menu: 'none', toolbar: true },
    ...{ icon: 'output', tip: 'It has what the server prints.' },
    run: () => output.show(),
  });

  const tell = (before: GameServerState): void => {
    const { status, step, port, problem } = server.state;
    if (step !== null) tellPlay?.(step);
    // Play starts it each time, and what it waits for is in its window.
    if (tellPlay === null && before.status === 'starting' && status === 'running') {
      easel.notify(`The server is running on port ${port}.`);
    }
    if (before.status !== 'stopped' && problem !== null) {
      easel.notify(`The server stopped. ${problem}`);
    }
  };
  const update = (): void => {
    const { status, step, port, problem } = server.state;
    const isOn = status !== 'stopped';
    toggle.title = isOn ? 'Stop Server' : 'Start Server';
    toggle.tip = {
      stopped: isOff()
        ? 'Play does not start it, because you stopped it.'
        : 'Play starts it by itself, with the scene that server/server.json names.',
      starting:
        kind === 'rust'
          ? 'It is being built, which takes a few minutes the first time.'
          : `It is ${step}`,
      running: `It is running on port ${port}.`,
    }[status];
    toggle.isActive = isOn;
    toggle.isBusy = isBusy || status === 'starting';
    toggle.isHidden = show.isHidden = !kind && !isOn;
    output.inPlay = kind !== null;
    output.empty = kind || isOn ? NO_OUTPUT : NO_SERVER;
    output.problem = problem ?? server.error;
    output.status = {
      stopped: problem !== null ? `stopped: ${problem}` : isOff() ? 'turned off' : 'not running',
      starting: step,
      running: `running on port ${port}`,
    }[status];
  };
  update();

  // Before the game connects, so that the server has the scenes and the code of now. Not while others
  // play, as that would end their match, and the new game would be alone on the new server.
  easel.play.before(async ({ message, signal }) => {
    const isWanted = kind !== null && !isOff();
    // It goes on if the user does not want to wait.
    const skipped = new Promise<void>((resolve) => {
      signal.addEventListener('abort', () => resolve(), { once: true });
    });
    const parts = [prepareWalking(isWanted ? () => undefined : message)];
    if (isWanted && hasGames && easel.play.isPlaying && server.state.status === 'running') {
      easel.notify(GOES_ON);
    } else if (isWanted) {
      if (server.state.status === 'stopped') isKept = false;
      hasGames = true;
      tellPlay = (step) =>
        message(`The server is ${step}\nThe console below shows what it prints.`);
      parts.push(server.restart());
    }
    await Promise.race([Promise.all(parts), skipped]);
    tellPlay = null;
  });
  easel.play.onStop(() => {
    hasGames = false;
    if (!isKept) server.stop().catch((error: unknown) => console.error(error));
  });

  /** Predicted characters need a file, also in games that are played alone. */
  const prepareWalking = async (message: (text: string) => void): Promise<void> => {
    try {
      const { signal } = new AbortController();
      const notes = await prepareMovement(easel, packages, {
        signal,
        onBuild: () => message('Building the Predicted Movement…\nThe first time takes a minute.'),
      });
      // The server prints them too.
      if (server.state.status === 'stopped') for (const note of notes) output.print(note);
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      easel.notify(`${reason} Characters are not predicted.`);
    }
  };

  let isKnown = false;
  const refresh = async (): Promise<void> => {
    const found = await serverKind(easel);
    if (isKnown && found === kind) return;
    isKnown = true;
    kind = found;
    update();
    onKind(kind);
  };
  // It can run already when the window was loaded again, and the games are still open then.
  server
    .find()
    .then(() => {
      if (server.state.status !== 'stopped') hasGames ||= easel.play.isPlaying;
    })
    .catch((error: unknown) => console.error(error));
  return {
    describe() {
      const { printed } = server;
      return `Server: ${kind === null ? 'none in this project' : output.status}.\n${printed || NO_OUTPUT}`;
    },
    get kind() {
      return kind;
    },
    refresh,
  };
}
