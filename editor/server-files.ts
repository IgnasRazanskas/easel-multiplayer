import { RUST_SERVER } from '../movement-build.mjs';
import type { Easel } from './easel';

/** Folder of a project with its server: the settings, and the code of one in Rust. */
export const SERVER = 'server';
export const SETTINGS = `${SERVER}/server.json`;
/** The part that belongs to this package and others. The rest is for the game to change. */
export const CRATES = `${SERVER}/crates`;
/** Says which packages have code in the crates, see `server-packages.ts`. */
export const LIST_FILE = `${CRATES}/easel-packages/packages.json`;
/** What a new server in Rust gets once, as the files are called in this package and in the project. */
const OWN_FILES = [
  ['Cargo.toml', 'Cargo.toml'],
  // The versions of all crates that were tested together.
  ['Cargo.lock', 'Cargo.lock'],
  ['README.md', 'README.md'],
  ['src/main.rs', 'src/main.rs'],
  // Without the dot, so that it does not affect the repository of this package.
  ['gitignore', '.gitignore'],
] as const;

/**
 * What runs a game for several players: the finished server of this package, which only has settings in
 * the project, or one that is compiled from Rust code in the project.
 */
export type ServerKind = 'ready' | 'rust';

type Files = Pick<Easel, 'files' | 'package' | 'packages'>;

/** Null if the project has no server that {@link addServer} made. */
export async function serverKind({ files }: Pick<Easel, 'files'>): Promise<ServerKind | null> {
  if (await exists(files, RUST_SERVER)) return 'rust';
  return (await exists(files, SETTINGS)) ? 'ready' : null;
}

async function exists(files: Easel['files'], path: string): Promise<boolean> {
  return files.read(path).then(
    () => true,
    () => false,
  );
}

/**
 * Adds a server to the project. For Rust code it can have one already: it gets what is missing, and the
 * crates of this package. Those of other packages come with `ServerPackages.sync`, which has to be called
 * after it.
 */
export async function addServer(easel: Files, kind: ServerKind): Promise<void> {
  const { files } = easel;
  const before = await serverKind(easel);
  if (!before && (await files.list(SERVER)).length > 0) {
    throw new Error(
      `The folder ${SERVER}/ already has files in it, which are not a server of Easel.`,
    );
  }
  if (!before) await files.write(SETTINGS, await readOwn(easel, SETTINGS));
  if (kind === 'ready') return;
  if (before !== 'rust') {
    for (const [from, to] of OWN_FILES) {
      await files.write(`${SERVER}/${to}`, await readOwn(easel, `${SERVER}/${from}`));
    }
  }
  // Nobody else may have the packages that it names, so it is not lost.
  const list = await files.readText(LIST_FILE).catch(() => null);
  await files.install({ from: CRATES, to: CRATES, replace: true });
  if (list !== null) await files.write(LIST_FILE, list);
  if (before === 'rust') await removeOldFiles(easel);
}

/** Takes away what these crates had in an earlier version. */
async function removeOldFiles({ files, package: own, packages }: Files): Promise<void> {
  const wanted = new Set((await packages.list(own.name, CRATES)).map(({ path }) => path));
  const crateOf = (path: string): string => path.slice(CRATES.length + 1).split('/')[0]!;
  const crates = new Set([...wanted].map(crateOf));
  for (const { path } of await files.list(CRATES)) {
    if (crates.has(crateOf(path)) && !wanted.has(path)) await files.remove(path);
  }
}

/** What `server.json` says. Rejects with a message for the user if it has a mistake. */
export async function readSettings({
  files,
}: Pick<Easel, 'files'>): Promise<Record<string, unknown>> {
  let settings: unknown;
  try {
    settings = JSON.parse(await files.readText(SETTINGS));
  } catch (error) {
    throw new Error(`Cannot read ${SETTINGS}: ${(error as Error).message}`, { cause: error });
  }
  if (typeof settings !== 'object' || settings === null || Array.isArray(settings)) {
    throw new Error(`${SETTINGS} has to hold an object.`);
  }
  return settings as Record<string, unknown>;
}

/** A file of this package. */
export async function readOwn(easel: Pick<Easel, 'package'>, path: string): Promise<string> {
  const response = await fetch(easel.package.url(path));
  if (!response.ok) throw new Error(`The package ${easel.package.title} has no file ${path}.`);
  return response.text();
}
