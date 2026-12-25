import type { Easel } from './easel';
import { GameServer, type GameServerState } from './game-server';
import { buildMovement } from './movement';
import { hasServer } from './server-files';
import type { ServerPackages } from './server-packages';

const NO_SERVER =
  'This project has no multiplayer server. File ▸ Add Multiplayer Server… adds one.';
const NO_OUTPUT = 'The server has not printed anything yet.';

export interface ServerControls {
  /** Whether the project has a server, as far as it is known. */
  readonly exists: boolean;
  /** Call when a server may have been added to the project, or removed from it. */
  refresh(): Promise<void>;
}

/**
 * The two buttons next to Play: one starts and stops the server, the other opens the console with what
 * it prints. They are hidden while the project has no server.
 * @param onExists Called when the project has a server now, or none anymore.
 */
export function addServerControls(
  easel: Easel,
  packages: ServerPackages,
  onExists: (exists: boolean) => void,
): ServerControls {
  let exists = false;
  /** Whether a click is being handled. Others are ignored meanwhile. */
  let isBusy = false;

  const output = easel.consoles.add({ id: 'server', title: 'Server Console', empty: NO_SERVER });
  const server = new GameServer(easel, packages, output, (before) => {
    tell(before);
    update();
  });
  const toggle = easel.commands.add({
    ...{ id: 'server', title: 'Start Server', menu: 'none', toolbar: true, icon: 'server' },
    run: async () => {
      if (isBusy) return;
      const isStart = server.state.status === 'stopped';
      isBusy = true;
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
    const { status, port, problem } = server.state;
    if (before.status === 'starting' && status === 'running') {
      easel.notify(`The server is running on port ${port}.`);
    }
    if (before.status !== 'stopped' && problem !== null) {
      easel.notify(`The server stopped. ${problem}`);
    }
  };
  const update = (): void => {
    const { status, port, problem } = server.state;
    const isOn = status !== 'stopped';
    toggle.title = isOn ? 'Stop Server' : 'Start Server';
    toggle.tip = {
      stopped: 'It runs the scene that server/server.json names, as it was saved.',
      starting: 'It is being built, which takes a few minutes the first time.',
      running: `It is running on port ${port}.`,
    }[status];
    toggle.isActive = isOn;
    toggle.isBusy = isBusy || status === 'starting';
    toggle.isHidden = show.isHidden = !exists && !isOn;
    output.inPlay = exists;
    output.empty = exists || isOn ? NO_OUTPUT : NO_SERVER;
    output.problem = problem;
    output.status = {
      stopped: problem === null ? 'not running' : `stopped: ${problem}`,
      starting: 'being built…',
      running: `running on port ${port}`,
    }[status];
  };
  update();

  // Before the game connects, so that the server has the scenes and the code of now.
  easel.play.before(async ({ message, signal }) => {
    const { isStarted } = server;
    if (isStarted) {
      message('Waiting for the server to be built…\nThe console below shows what it prints.');
    }
    // It goes on being built if the user does not want to wait.
    const skipped = new Promise<void>((resolve) => {
      signal.addEventListener('abort', () => resolve(), { once: true });
    });
    const onBuild = (): void => {
      if (!isStarted) message('Building the Predicted Movement…\nThe first time takes a minute.');
    };
    const { signal: always } = new AbortController();
    const movement = buildMovement(easel, packages, { signal: always, onBuild }).then(
      (notes) => {
        // The server prints them too.
        if (!isStarted) for (const note of notes) output.write(`${note}\n`);
      },
      (error: unknown) => {
        const reason = error instanceof Error ? error.message : String(error);
        easel.notify(`${reason} Characters are not predicted.`);
      },
    );
    await Promise.race([Promise.all([server.restart(), movement]), skipped]);
  });

  let isKnown = false;
  const refresh = async (): Promise<void> => {
    const found = await hasServer(easel);
    if (isKnown && found === exists) return;
    isKnown = true;
    exists = found;
    update();
    onExists(exists);
  };
  // It can run already when the window was loaded again.
  server.find().catch((error: unknown) => console.error(error));
  return {
    get exists() {
      return exists;
    },
    refresh,
  };
}
