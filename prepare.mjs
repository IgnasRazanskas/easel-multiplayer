import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { delimiter, dirname, join, relative } from 'node:path';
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
  RUST_SERVER,
  whatIsMissing,
  withIgnored,
} from './movement-build.mjs';
import { ON_SERVER } from './rules/names.mjs';

const DOCUMENT = /\.(?:scene|prefab)\.json$/;
const SETTINGS = 'server/server.json';

/**
 * What `npm run dev` and builds need of this package.
 * @returns What stays out of the scripts of the game, if anything does.
 */
export async function prepare({ root, command, packages, log, warn }) {
  await prepareMovement({ root, packages, log, warn });
  if (command !== 'build' || (await canPlayAlone(root))) return undefined;
  return { extends: 'NetworkScript', without: ['@server', ...ON_SERVER] };
}

/** Whether players have the rules too, which only the server needs otherwise. */
async function canPlayAlone(root) {
  const file = join(root, SETTINGS);
  if (!existsSync(file)) return true;
  try {
    return JSON.parse(await readFile(file, 'utf8')).playAlone !== false;
  } catch (error) {
    throw new Error(`Cannot read ${SETTINGS}: ${error.message}`, { cause: error });
  }
}

/**
 * Gives the game the WebAssembly of Predicted Movement for `npm run dev` and `npm run build`, as Play does in
 * Easel. Games without any are left alone.
 */
async function prepareMovement({ root, packages, log, warn }) {
  if (!(await isNeeded(root, packages))) return;
  const file = join(root, 'public', MOVEMENT);
  const before = await readFile(file).catch(() => null);
  const code = existsSync(join(root, RUST_SERVER))
    ? await build(root, before !== null, log, warn)
    : await readReady();
  if (!code || before?.equals(code)) return;
  if (!before) await ignoreIt(join(root, IGNORE_FILE));
  await mkdir(dirname(file), { recursive: true });
  await writeFile(file, code);
}

async function readReady() {
  const [own, ready] = [OWN_READY, READY].map((path) => join(import.meta.dirname, path));
  return readFile(existsSync(own) ? own : ready);
}

/** @returns Null if it cannot be built, and the game goes on with the one that it has. */
async function build(root, hasOne, log, warn) {
  if (!existsSync(join(root, PAGE_CRATE))) throw new Error(OLD_SERVER);
  const server = join(root, 'server');
  await run('rustup', ADD_TARGET, server);
  // It takes a moment if nothing changed, and then there is nothing to say.
  const timer = setTimeout(() => log('Building the Predicted Movement…'), 2000);
  const { problem, errors } = await run('cargo', BUILD, server);
  clearTimeout(timer);
  if (problem === 'ENOENT') {
    const message =
      'The Predicted Movement cannot be built without Rust. Install it from rustup.rs.';
    if (!hasOne) throw new Error(message);
    warn(`${message} The game has the one that was built last.`);
    return null;
  }
  if (problem !== null) {
    const reason = whatIsMissing(errors) ?? errors.trim();
    throw new Error(`The Predicted Movement could not be built. ${reason}`);
  }
  return readFile(join(root, BUILT));
}

/** Only the first time, so that a project can have it in Git if it wants to. */
async function ignoreIt(file) {
  const text = withIgnored(await readFile(file, 'utf8').catch(() => ''));
  if (text !== null) await writeFile(file, text);
}

/** Whether an object names a movement, or a script has one. */
async function isNeeded(root, packages) {
  const folders = packages.map(({ folder }) => folder);
  const hasDocument = [
    join(root, 'public'),
    ...folders.map((folder) => join(folder, 'assets')),
  ].map((folder) => isAnywhere(folder, (path) => DOCUMENT.test(path), hasMovement));
  if ((await Promise.all(hasDocument)).includes(true)) return true;
  const own = import.meta.dirname;
  const others = folders.filter((folder) => relative(own, folder) !== '');
  const hasCode = [join(root, 'src'), ...others].map((folder) =>
    isAnywhere(folder, isCode, movesItself),
  );
  return (await Promise.all(hasCode)).includes(true);
}

async function isAnywhere(folder, isWanted, has) {
  const entries = await readdir(folder, { recursive: true, withFileTypes: true }).catch(() => []);
  for (const entry of entries) {
    const path = join(entry.parentPath, entry.name);
    if (!entry.isFile() || !isWanted(path.replaceAll('\\', '/'))) continue;
    if (has(await readFile(path, 'utf8'))) return true;
  }
  return false;
}

/** @returns {Promise<{ problem: string | null, errors: string }>} */
function run(command, args, cwd) {
  return new Promise((resolve) => {
    // Where rustup puts its programs, as a terminal that was open before does not know them.
    const own = join(homedir(), '.cargo', 'bin');
    const name = Object.keys(process.env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
    const env = { ...process.env, ...BUILD_ENV };
    env[name] = [process.env[name], own].filter(Boolean).join(delimiter);
    const program = spawn(command, args, { cwd, env, stdio: ['ignore', 'ignore', 'pipe'] });
    let errors = '';
    program.stderr.setEncoding('utf8').on('data', (text) => (errors += text));
    program.on('error', (error) => resolve({ problem: error.code ?? error.message, errors }));
    program.on('close', (code) =>
      resolve({ problem: code === 0 ? null : `It ended with the code ${code}.`, errors }),
    );
  });
}
