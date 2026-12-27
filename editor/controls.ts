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
  'The server goes on with the scenes and scripts from when it started. Stop and start it for newer ones.';
const WITH_PLAY = 'Start Server with Play';
/** Remembers whether Play starts the server. */
const IS_WITH_PLAY = 'server-with-play';
/** Remembers who started the server that runs, for when the window is loaded again. */
const STARTED_BY = 'server-started-by';
/** The version of Easel's API with settings in the menu beside Play. */
const PLAY_MENU = 7;

/** Null if no server runs, or the one that does is about to end. */
type StartedBy = 'user' | 'play' | null;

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
 * it prints. They are hidden while the project has no server.
 *
 * Play starts the server too if none runs, unless the user turned that off in the menu beside Play. Such a
 * server ends with the last game. One that the user started is theirs: only they end it or start it anew.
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
  /** Who started the server that runs. After the window was loaded again, that is remembered. */
  let startedBy = easel.storage.get<StartedBy>(STARTED_BY, 'user');
  /** What tells the Play window that waits what is going on. */
  let tellPlay: ((step: string) => void) | null = null;
  /** Whether a click is being handled. Others are ignored meanwhile. */
  let isBusy = false;
  const isWithPlay = (): boolean => easel.storage.get(IS_WITH_PLAY, true);
  const setStartedBy = (who: StartedBy): void => {
    startedBy = who;
    easel.storage.set(STARTED_BY, who ?? undefined);
  };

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
      setStartedBy(isStart ? 'user' : null);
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
  // An older Easel has no such menu. Play always starts the server there.
  const withPlay =
    easel.apiVersion < PLAY_MENU
      ? null
      : easel.commands.add({
          ...{ id: 'server-with-play', title: WITH_PLAY, menu: 'play' },
          tip: 'If no server runs, Play starts one. It stops with the last game. A server that you start yourself runs until you stop it.',
          run: () => {
            easel.storage.set(IS_WITH_PLAY, !isWithPlay());
            update();
          },
        });

  const tell = (before: GameServerState): void => {
    const { status, step, port, problem } = server.state;
    if (step !== null) tellPlay?.(step);
    // What Play waits for is in its window.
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
      stopped: isWithPlay()
        ? 'Play starts it by itself, with the scene that server/server.json names.'
        : 'Play does not start it. The menu of the arrow beside Play can change that.',
      starting:
        kind === 'rust'
          ? 'It is being built, which takes a few minutes the first time.'
          : `It is ${step}`,
      running: `It is running on port ${port}, ${startedBy === 'play' ? 'until the last game is closed' : 'until you stop it'}.`,
    }[status];
    toggle.isActive = isOn;
    toggle.isBusy = isBusy || status === 'starting';
    toggle.isHidden = show.isHidden = !kind && !isOn;
    if (withPlay) Object.assign(withPlay, { isActive: isWithPlay(), isHidden: !kind });
    output.inPlay = kind !== null;
    output.empty = kind || isOn ? NO_OUTPUT : NO_SERVER;
    output.problem = problem ?? server.error;
    output.status = {
      stopped: problem !== null ? `stopped: ${problem}` : 'not running',
      starting: step,
      running: `running on port ${port}`,
    }[status];
  };
  update();

  // Before the game connects. A server that runs is left alone: a new one would end the match of others,
  // also of those on phones, and is not what the user started.
  easel.play.before(async ({ message, signal }) => {
    const { status, step } = server.state;
    const isThere = status !== 'stopped' && startedBy !== null;
    const isWanted = !isThere && kind !== null && isWithPlay();
    const isAwaited = isWanted || (isThere && status === 'starting');
    // It goes on if the user does not want to wait.
    const skipped = new Promise<void>((resolve) => {
      signal.addEventListener('abort', () => resolve(), { once: true });
    });
    const parts = [prepareWalking(isAwaited ? () => undefined : message)];
    if (isAwaited) {
      tellPlay = (step) =>
        message(`The server is ${step}\nThe console below shows what it prints.`);
      if (step !== null) tellPlay(step);
      if (isWanted) setStartedBy('play');
      // Not only started, as the one before can be about to end.
      parts.push(isWanted ? server.restart() : server.settled());
    } else if (isThere) easel.notify(GOES_ON);
    await Promise.race([Promise.all(parts), skipped]);
    tellPlay = null;
  });
  easel.play.onStop(() => {
    if (startedBy !== 'play') return;
    setStartedBy(null);
    server.stop().catch((error: unknown) => console.error(error));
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
  // It can run already when the window was loaded again.
  server.find().catch((error: unknown) => console.error(error));
  /** For the AI: how the server gets files that were changed. */
  const howToRenew = (): string => {
    if (server.state.status === 'stopped') {
      return isWithPlay()
        ? ''
        : ` Play does not start it: “${WITH_PLAY}” is off in the menu beside Play.`;
    }
    return startedBy === 'play'
      ? ' For changed scenes and scripts, close all games and play again.'
      : ' The user started it, and has to stop and start it for changed scenes and scripts.';
  };
  return {
    describe() {
      const { printed } = server;
      const status = kind === null ? 'none in this project.' : `${output.status}.${howToRenew()}`;
      return `Server: ${status}\n${printed || NO_OUTPUT}`;
    },
    get kind() {
      return kind;
    },
    refresh,
  };
}
