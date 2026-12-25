import type { Easel } from './easel';

/** Folder of a project with its server, a Rust program. */
export const SERVER = 'server';
/** The part that belongs to this package. The rest is for the game to change. */
const CRATES = `${SERVER}/crates`;
/** What a new server gets once, as the files are called in this package and in the project. */
const OWN_FILES = [
  ['Cargo.toml', 'Cargo.toml'],
  ['README.md', 'README.md'],
  ['server.json', 'server.json'],
  ['src/main.rs', 'src/main.rs'],
  // Without the dot, so that it does not affect the repository of this package.
  ['gitignore', '.gitignore'],
] as const;

type Files = Pick<Easel, 'files' | 'package'>;

/** Whether the project has a server that {@link addServer} made. */
export async function hasServer({ files }: Pick<Easel, 'files'>): Promise<boolean> {
  return files.read(`${CRATES}/easel-net/Cargo.toml`).then(
    () => true,
    () => false,
  );
}

/** Adds a server to the project, or updates the crates in the one it has. */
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
  await files.install({ from: CRATES, to: CRATES, replace: true });
}

async function readOwn(easel: Files, path: string): Promise<string> {
  const response = await fetch(easel.package.url(path));
  if (!response.ok) throw new Error(`The package ${easel.package.title} has no file ${path}.`);
  return response.text();
}
