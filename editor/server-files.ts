import type { Easel } from './easel';

/** Folder of a project with its server, a Rust program. */
export const SERVER = 'server';
/** The part that belongs to this package and others. The rest is for the game to change. */
export const CRATES = `${SERVER}/crates`;
/** Says which packages have code in the crates, see `server-packages.ts`. */
export const LIST_FILE = `${CRATES}/easel-packages/packages.json`;
/** What a new server gets once, as the files are called in this package and in the project. */
const OWN_FILES = [
  ['Cargo.toml', 'Cargo.toml'],
  // The versions of all crates that were tested together.
  ['Cargo.lock', 'Cargo.lock'],
  ['README.md', 'README.md'],
  ['server.json', 'server.json'],
  ['src/main.rs', 'src/main.rs'],
  // Without the dot, so that it does not affect the repository of this package.
  ['gitignore', '.gitignore'],
] as const;

type Files = Pick<Easel, 'files' | 'package' | 'packages'>;

/** Whether the project has a server that {@link addServer} made. */
export async function hasServer({ files }: Pick<Easel, 'files'>): Promise<boolean> {
  return files.read(`${CRATES}/easel-net/Cargo.toml`).then(
    () => true,
    () => false,
  );
}

/**
 * Adds a server to the project, or updates the crates of this package in the one it has. Those of other
 * packages come with `ServerPackages.sync`, which has to be called after it.
 */
export async function addServer(easel: Files): Promise<void> {
  const { files } = easel;
  const isUpdate = await hasServer(easel);
  if (!isUpdate) {
    if ((await files.list(SERVER)).length > 0) {
      throw new Error(
        `The folder ${SERVER}/ already has files in it, which are not a server of Easel.`,
      );
    }
    for (const [from, to] of OWN_FILES) {
      await files.write(`${SERVER}/${to}`, await readOwn(easel, `${SERVER}/${from}`));
    }
  }
  // Nobody else may have the packages that it names, so it is not lost.
  const list = await files.readText(LIST_FILE).catch(() => null);
  await files.install({ from: CRATES, to: CRATES, replace: true });
  if (list !== null) await files.write(LIST_FILE, list);
  if (isUpdate) await removeOldFiles(easel);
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

async function readOwn(easel: Files, path: string): Promise<string> {
  const response = await fetch(easel.package.url(path));
  if (!response.ok) throw new Error(`The package ${easel.package.title} has no file ${path}.`);
  return response.text();
}
