import { addBuildStep } from './build-step';
import { addServerControls } from './controls';
import type { Added, Easel } from './easel';
import { addServer, hasServer } from './server-files';

const NEXT_STEPS =
  'With Rust installed (rustup.rs), start it with the server button next to Play. Give shared objects a Network Object component, and connect with app.network.connect() in a script.';

export async function activate(easel: Easel): Promise<void> {
  let step: Added | null = null;
  const controls = addServerControls(easel, (exists) => {
    // Without a server there is nothing to build, so the dialog does not ask about it.
    step?.remove();
    step = exists ? addBuildStep(easel) : null;
  });
  const refresh = (): void => {
    controls.refresh().catch((error: unknown) => console.error(error));
  };

  easel.commands.add({
    id: 'add-server',
    title: 'Add Multiplayer Server…',
    menu: 'file',
    run: async () => {
      await addFromMenu(easel);
      refresh();
    },
  });
  easel.ai.addTool({
    name: 'add_server',
    title: 'Add a multiplayer server',
    description:
      'Writes a Rust server for multiplayer to server/ of the project. Does nothing if there is one. Read the docs page "multiplayer" first.',
    run: async () => {
      if (await hasServer(easel)) {
        return 'The project has a server already, in server/. Nothing was changed.';
      }
      await addServer(easel);
      refresh();
      return 'Added server/. Its code goes in server/src/main.rs, and server.json has its settings.';
    },
  });
  easel.files.onChange(refresh);
  await controls.refresh();
}

/** What **File ▸ Add Multiplayer Server…** does. */
async function addFromMenu(easel: Easel): Promise<void> {
  const isUpdate = await hasServer(easel);
  if (isUpdate) {
    const isAgreed = await easel.confirm('This project has a multiplayer server already.', {
      accept: 'Update',
      detail:
        'Replace the files in server/crates/ with those of this version of the package? Your own code in server/src/ and server.json stay as they are.',
    });
    if (!isAgreed) return;
  }
  try {
    await addServer(easel);
  } catch (error) {
    const detail = error instanceof Error ? error.message : String(error);
    await easel.alert('Could not add the server.', { detail });
    return;
  }
  const message = isUpdate ? 'The server is up to date.' : 'The server is in the folder server/.';
  await easel.alert(message, { detail: NEXT_STEPS });
}
