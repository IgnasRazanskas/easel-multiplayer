import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { delimiter, dirname, join } from 'node:path';
import {
  ADD_TARGET,
  BUILD,
  BUILD_ENV,
  BUILT,
  hasMovement,
  IGNORE_FILE,
  MOVEMENT,
  OLD_SERVER,
  PAGE_CRATE,
  whatIsMissing,
  withIgnored,
} from './movement-build.mjs';

const DOCUMENT = /\.(?:scene|prefab)\.json$/;

/**
 * Makes the WebAssembly of Predicted Movement for `npm run dev` and `npm run build`, as Play does in
 * Easel. Games without any are left alone.
 */
export async function prepare({ root, packages, log, warn }) {
  const folders = [join(root, 'public'), ...packages.map(({ folder }) => join(folder, 'assets'))];
  if (!(await isNeeded(folders))) return;
  if (!existsSync(join(root, PAGE_CRATE))) throw new Error(OLD_SERVER);
  const server = join(root, 'server');
  const file = join(root, 'public', MOVEMENT);
  await run('rustup', ADD_TARGET, server);
  // It takes a moment if nothing changed, and then there is nothing to say.
  const timer = setTimeout(() => log('Building the Predicted Movement…'), 2000);
  const { problem, errors } = await run('cargo', BUILD, server);
  clearTimeout(timer);
  if (problem === 'ENOENT') {
    const message =
      'The Predicted Movement cannot be built without Rust. Install it from rustup.rs.';
    if (!existsSync(file)) throw new Error(message);
    warn(`${message} The game has the one that was built last.`);
    return;
  }
  if (problem !== null) {
    const reason = whatIsMissing(errors) ?? errors.trim();
    throw new Error(`The Predicted Movement could not be built. ${reason}`);
  }
  const built = await readFile(join(root, BUILT));
  const before = await readFile(file).catch(() => null);
  if (before?.equals(built)) return;
  if (!before) await ignoreIt(join(root, IGNORE_FILE));
  await mkdir(dirname(file), { recursive: true });
  await writeFile(file, built);
}

/** Only the first time, so that a project can have it in Git if it wants to. */
async function ignoreIt(file) {
  const text = withIgnored(await readFile(file, 'utf8').catch(() => ''));
  if (text !== null) await writeFile(file, text);
}

async function isNeeded(folders) {
  for (const folder of folders) {
    const entries = await readdir(folder, { recursive: true, withFileTypes: true }).catch(() => []);
    for (const entry of entries) {
      if (!entry.isFile() || !DOCUMENT.test(entry.name)) continue;
      if (hasMovement(await readFile(join(entry.parentPath, entry.name), 'utf8'))) return true;
    }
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
