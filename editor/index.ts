import { platformOf } from './build-server';
import { addBuildSteps } from './build-step';
import { addServerControls } from './controls';
import type { Added, Easel } from './easel';
import type { System } from './ready-server';
import { addServer, serverKind } from './server-files';
import { ServerPackages } from './server-packages';

const NEXT_STEPS =
  'Play starts the server from now on. Give shared objects a Network Object component, connect with app.network.connect() in a script, and write rules in scripts that extend NetworkScript.';
const RUST_STEPS = `Its code is in server/src/. With Rust installed (rustup.rs), Play compiles and starts it.`;

export async function activate(easel: Easel): Promise<void> {
  let steps: Added | null = null;
  const packages = new ServerPackages(easel);
  const platform = platformOf(navigator.platform);
  const system: System | null = platform === 'macos' ? null : platform;
  const controls = addServerControls(easel, packages, system, (kind) => {
    // Without a server there is nothing to build, so the dialog does not ask about it.
    steps?.remove();
    steps = kind && addBuildSteps(easel, packages, kind, platform);
  });
  const refresh = (): void => {
    controls.refresh().catch((error: unknown) => console.error(error));
  };

  easel.commands.add({
    id: 'add-server',
    title: 'Add Multiplayer Server…',
    menu: 'file',
    run: async () => {
      await addFromMenu(easel, packages, system !== null);
      refresh();
    },
  });
  easel.ai.addTool({
    name: 'add_server',
    title: 'Add a multiplayer server',
    description:
      'Lets several players join the game: writes server/server.json, and Play then starts the server by itself. The rules go in scripts. With `rust` it also writes a server in Rust, which is only for code that scripts cannot do and has to be compiled. Never changes files that are there. Read the docs page "multiplayer" first.',
    input: [
      {
        ...{ name: 'rust', type: 'boolean', optional: true },
        description: 'Whether to write a server in Rust. Only if the user wants that.',
      },
    ],
    run: async ({ rust }) => {
      const kind = await serverKind(easel);
      const wanted = rust === true || system === null ? 'rust' : 'ready';
      if (kind === 'rust' || kind === wanted) {
        return 'The project has a server already, in server/. Nothing was changed.';
      }
      await addServer(easel, wanted);
      await packages.sync();
      refresh();
      return wanted === 'rust'
        ? 'Added a server in Rust. Its code goes in server/src/main.rs, and server.json has its settings.'
        : 'Added server/server.json, the settings of the server. Its rules go in scripts that extend NetworkScript.';
    },
  });
  easel.ai.addTool({
    name: 'read_server',
    title: 'Read the Server Console',
    description:
      'What the multiplayer server printed since Play started it last: who joined, console.log of rules, and errors in rules with their file and line. Also after Play ended. read_console only has the errors.',
    readOnly: true,
    run: () => controls.describe(),
  });
  easel.files.onChange(refresh);
  // So that their code is there to read, and in the next commit, before anyone starts the server.
  easel.packages.onChange(() => {
    packages.sync().catch((error: unknown) => {
      const reason = error instanceof Error ? error.message : String(error);
      easel.notify(`The server cannot be started now. ${reason}`);
    });
  });
  await controls.refresh();
}

/**
 * What **File ▸ Add Multiplayer Server…** does.
 * @param canBeReady Whether there is a finished server for this system.
 */
async function addFromMenu(
  easel: Easel,
  packages: ServerPackages,
  canBeReady: boolean,
): Promise<void> {
  const before = await serverKind(easel);
  const question = {
    ready: {
      text: 'This project has a multiplayer server already. Add Rust code to it?',
      accept: 'Add Rust Code',
      detail:
        'Its rules are in scripts, which is enough for most games. A server in Rust can do more, but it has to be compiled on your computer, and needs Rust for that. Scripts and server.json stay as they are.',
    },
    rust: {
      text: 'This project has a multiplayer server already.',
      accept: 'Update',
      detail:
        'Replace the files of Multiplayer in server/crates/ with those of this version of the package? Your own code in server/src/ and server.json stay as they are.',
    },
  };
  if (before) {
    const { text, ...options } = question[before];
    if (!(await easel.confirm(text, options))) return;
  }
  const kind = before === null && canBeReady ? 'ready' : 'rust';
  try {
    await addServer(easel, kind);
    await packages.sync();
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    await easel.alert('Could not add the server.', { detail });
    return;
  }
  if (before === 'rust') await easel.alert('The server is up to date.', { detail: RUST_STEPS });
  else if (kind === 'rust') {
    await easel.alert('The server is in the folder server/.', { detail: RUST_STEPS });
  } else await easel.alert('Others can join this game now.', { detail: NEXT_STEPS });
}
