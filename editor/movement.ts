import {
  ADD_TARGET,
  BUILD,
  BUILD_ENV,
  BUILT,
  hasMovement,
  IGNORE_FILE,
  isCode,
  MOVEMENT,
  movesItself,
  OLD_SERVER,
  OWN_READY,
  PAGE_CRATE,
  READY,
  whatIsMissing,
  withIgnored,
} from '../movement-build.mjs';
import { describeProblem, NEEDS_RUST } from './cargo';
import type { Easel } from './easel';
import { SERVER, serverKind } from './server-files';
import type { ServerPackages } from './server-packages';

const DOCUMENT = /\.(?:scene|prefab)\.json$/;

type Parts = Pick<Easel, 'assets' | 'files' | 'package' | 'packages' | 'programs'>;

export interface MovementOptions {
  signal: AbortSignal;
  /** Called before Rust builds it, which takes a minute or two the first time. */
  onBuild: () => void;
}

/**
 * Gives the game the WebAssembly that predicted movement runs in, if it has any. A game with a server in Rust
 * gets one that is built with it, and Cargo only compiles what changed.
 * @returns What the user should know. Rejects with a message for the user if it cannot be made.
 */
export async function prepareMovement(
  easel: Parts,
  packages: Pick<ServerPackages, 'sync'>,
  options: MovementOptions,
): Promise<string[]> {
  if (!(await isNeeded(easel))) return [];
  const isRust = (await serverKind(easel)) === 'rust';
  const { notes, code } = isRust
    ? await buildMovement(easel, packages, options)
    : { notes: [], code: await readReady(easel) };
  const { assets } = easel;
  const before = await assets.read(MOVEMENT).catch(() => null);
  if (before && isSame(before, code)) return notes;
  if (!before) await ignoreIt(easel);
  await assets.write(MOVEMENT, code);
  return notes;
}

async function readReady({ package: own, packages }: Parts): Promise<Uint8Array> {
  const files = await packages.list(own.name, 'ready');
  const path = files.some((file) => file.path === OWN_READY) ? OWN_READY : READY;
  const response = await fetch(own.url(path));
  if (!response.ok) throw new Error(`The package ${own.title} has no file ${path}.`);
  return new Uint8Array(await response.arrayBuffer());
}

async function buildMovement(
  easel: Parts,
  packages: Pick<ServerPackages, 'sync'>,
  { signal, onBuild }: MovementOptions,
): Promise<{ notes: string[]; code: Uint8Array }> {
  const { files, programs } = easel;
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
  return { notes, code: await files.read(BUILT) };
}

/** Only the first time, so that a project can have it in Git if it wants to. */
async function ignoreIt({ files }: Parts): Promise<void> {
  const text = withIgnored(await files.readText(IGNORE_FILE).catch(() => ''));
  if (text !== null) await files.write(IGNORE_FILE, text);
}

/** Whether an object of the game or its packages names a movement, or a script has one. */
async function isNeeded({ assets, files, package: own, packages }: Parts): Promise<boolean> {
  const { name } = own;
  // One that is gone by now does not matter.
  const isIn = async (
    paths: readonly string[],
    read: (path: string) => Promise<string>,
    has: (text: string) => boolean,
  ): Promise<boolean> =>
    (await Promise.all(paths.map((path) => read(path).catch(() => '')))).some(has);
  const documents = assets.list().flatMap(({ path }) => (DOCUMENT.test(path) ? path : []));
  if (await isIn(documents, (path) => assets.readText(path), hasMovement)) return true;

  const codeIn = (found: readonly { path: string }[]): string[] =>
    found.flatMap(({ path }) => (isCode(path) ? path : []));
  const scripts = codeIn(await files.list('src'));
  if (await isIn(scripts, (path) => files.readText(path), movesItself)) return true;
  for (const item of packages.linked()) {
    if (item.name === name || item.folder === null || !item.needs.includes(name)) continue;
    const paths = codeIn(await packages.list(item.name));
    if (await isIn(paths, (path) => packages.readText(item.name, path), movesItself)) return true;
  }
  return false;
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
