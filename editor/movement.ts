import {
  ADD_TARGET,
  BUILD,
  BUILD_ENV,
  BUILT,
  hasMovement,
  MOVEMENT,
  MOVEMENT_IGNORE,
  OLD_SERVER,
  PAGE_CRATE,
  whatIsMissing,
} from '../movement-build.mjs';
import { describeProblem, NEEDS_RUST } from './cargo';
import type { Easel } from './easel';
import { SERVER } from './server-files';
import type { ServerPackages } from './server-packages';

const DOCUMENT = /\.(?:scene|prefab)\.json$/;

type Parts = Pick<Easel, 'assets' | 'files' | 'programs'>;

export interface MovementOptions {
  signal: AbortSignal;
  /** Called before it is built, which takes a minute or two the first time. */
  onBuild: () => void;
}

/**
 * Makes the WebAssembly that games run predicted movement with, if an object of the game has any. Cargo
 * only compiles what changed.
 * @returns What the user should know. Rejects with a message for the user if it cannot be built.
 */
export async function buildMovement(
  easel: Parts,
  packages: Pick<ServerPackages, 'sync'>,
  { signal, onBuild }: MovementOptions,
): Promise<string[]> {
  const { files, programs } = easel;
  if (!(await isNeeded(easel))) return [];
  if (!(await exists(easel, PAGE_CRATE))) throw new Error(OLD_SERVER);
  signal.throwIfAborted();
  const cargo = await programs.find('cargo');
  if (!cargo) throw new Error(`The Predicted Movement cannot be built. ${NEEDS_RUST}`);
  onBuild();
  const { notes } = await packages.sync();
  const rustup = await programs.find('rustup');
  // Does nothing if it is installed. If it fails, Cargo says what is missing.
  if (rustup) {
    const options = { command: rustup, args: ADD_TARGET, folder: SERVER, signal };
    await programs.run(options).catch(() => null);
  }
  const options = { command: cargo, args: BUILD, folder: SERVER, env: BUILD_ENV, signal };
  const { problem, errors } = await programs.run(options);
  if (problem !== null) {
    const reason = whatIsMissing(errors) ?? describeProblem(errors);
    throw new Error(`The Predicted Movement could not be built. ${reason}`);
  }
  const [ignore, text] = MOVEMENT_IGNORE;
  if (!(await exists(easel, ignore))) await files.write(ignore, text);
  const built = await files.read(BUILT);
  const before = await files.read(MOVEMENT).catch(() => null);
  if (!before || !isSame(before, built)) await files.write(MOVEMENT, built);
  return notes;
}

/** Whether a scene or prefab of the game or its packages has an object with a Predicted Movement. */
async function isNeeded({ assets }: Parts): Promise<boolean> {
  const paths = assets.list().flatMap(({ path }) => (DOCUMENT.test(path) ? path : []));
  // One that is gone by now does not matter.
  const read = (path: string): Promise<string> => assets.readText(path).catch(() => '');
  return (await Promise.all(paths.map(read))).some(hasMovement);
}

async function exists({ files }: Parts, path: string): Promise<boolean> {
  return files.read(path).then(
    () => true,
    () => false,
  );
}

function isSame(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((byte, i) => byte === b[i]);
}
