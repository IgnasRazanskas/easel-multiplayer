// Makes the finished files that this package brings, for games without Rust code:
//   node ready/build.mjs                       what this computer can make
//   node ready/build.mjs windows movement      only some of them
//   node ready/build.mjs --pack <folder> <name>  packs what is there, for a release with this name
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { basename, delimiter, join, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';
import { ADD_TARGET, BUILD, BUILD_ENV, BUILT, OWN_READY, READY } from '../movement-build.mjs';

const ready = import.meta.dirname;
const root = resolve(ready, '..');
const dist = join(ready, 'dist');
const list = join(ready, 'programs.json');
const target = resolve(process.env.CARGO_TARGET_DIR ?? join(ready, 'target'));

const MUSL = 'x86_64-unknown-linux-musl';
/** What each needs to be made, and the library that goes next to it. */
const PROGRAMS = {
  windows: { on: 'win32', name: 'game-server.exe' },
  'windows-steam': { on: 'win32', name: 'game-server.exe', library: 'steam_api64.dll' },
  // Linked statically with the linker of Rust, so it runs on any Linux and can be made anywhere.
  linux: { name: 'game-server', triple: MUSL },
  // The library of Steam only works with the C library that most systems have.
  'linux-steam': { on: 'linux', name: 'game-server', library: 'libsteam_api.so' },
};

function run(command, args, cwd, env = {}) {
  const path = [process.env.PATH, join(homedir(), '.cargo/bin')].join(delimiter);
  const all = { ...process.env, PATH: path, Path: path, ...env };
  const { status, error } = spawnSync(command, args, { cwd, env: all, stdio: 'inherit' });
  if (status !== 0) throw new Error(`${command} ${args.join(' ')} failed. ${error?.message ?? ''}`);
}

function buildProgram(key) {
  const { name, triple, library } = PROGRAMS[key];
  const args = ['build', '--release', '--locked'];
  if (library) args.push('--features', 'steam');
  if (triple) {
    run('rustup', ['target', 'add', triple], ready);
    args.push('--target', triple);
  }
  run('cargo', args, ready, { CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER: 'rust-lld' });
  const made = join(target, triple ?? '', 'release');
  const folder = join(dist, key);
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  copyFileSync(join(made, name), join(folder, name));
  if (library) copyFileSync(findLibrary(join(made, 'build'), library), join(folder, library));
}

/** Cargo leaves it with what the crate of Steam made, in a folder that depends on its version. */
function findLibrary(folder, library) {
  const place = readdirSync(folder, { recursive: true }).find((path) => basename(path) === library);
  if (place === undefined) throw new Error(`Cargo did not leave ${library} anywhere.`);
  return join(folder, place);
}

function buildMovement() {
  const server = join(root, 'server');
  // Not where CARGO_TARGET_DIR says, as the tests have theirs in the same place.
  run('rustup', ADD_TARGET, server);
  run('cargo', BUILD, server, BUILD_ENV);
  mkdirSync(dist, { recursive: true });
  copyFileSync(join(root, BUILT), join(root, OWN_READY));
}

/**
 * Packs each program for a release, and writes down how to check it. The movement goes with this package
 * instead, and from now on it is the one that belongs to them.
 */
function pack(folder, name) {
  mkdirSync(folder, { recursive: true });
  const { release: before } = JSON.parse(readFileSync(list, 'utf8'));
  const released = { release: before.replace(/[^/]*$/, name), programs: {} };
  for (const key of Object.keys(PROGRAMS)) {
    const files = existsSync(join(dist, key)) ? readdirSync(join(dist, key)) : [];
    if (files.length === 0) continue;
    released.programs[key] = {};
    for (const name of files) {
      const contents = readFileSync(join(dist, key, name));
      const file = `${key}-${name}.gz`;
      writeFileSync(join(folder, file), gzipSync(contents, { level: 9 }));
      const sha256 = createHash('sha256').update(contents).digest('hex');
      released.programs[key][name] = { file, sha256, size: contents.length };
    }
  }
  writeFileSync(list, `${JSON.stringify(released, null, 2)}\n`);
  copyFileSync(join(root, OWN_READY), join(root, READY));
  for (const path of [list, join(root, READY)]) copyFileSync(path, join(folder, basename(path)));
}

const wanted = process.argv.slice(2);
if (wanted[0] === '--pack') {
  const [, folder, name] = wanted;
  if (!folder || !name)
    throw new Error('Say in which folder to put them, and the name of the release.');
  pack(resolve(folder), name);
} else {
  const here = Object.keys(PROGRAMS).filter(
    (key) => (PROGRAMS[key].on ?? process.platform) === process.platform,
  );
  for (const key of wanted.length > 0 ? wanted : [...here, 'movement']) {
    if (key === 'movement') buildMovement();
    else if (PROGRAMS[key]) buildProgram(key);
    else throw new Error(`There is no ${key}. Choose from ${Object.keys(PROGRAMS)}, movement.`);
  }
}
