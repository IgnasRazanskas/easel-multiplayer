/**
 * Predicted movement is Rust code that games run as WebAssembly. A finished one comes with this package,
 * and a game with a server in Rust builds its own, because the two have to be of the same code. This is how
 * to do that, for the editor (`editor/movement.ts`) and for `npm run dev` and `npm run build`
 * (`prepare.mjs`).
 */

const TRIPLE = 'wasm32-unknown-unknown';
const IGNORED = '/public/easel-net/';

export const MOVEMENT = 'easel-net/movement.wasm';
/** The one for games without Rust code, in this package. */
export const READY = 'ready/movement.wasm';
/** One that was made on this computer, with the server next to it. */
export const OWN_READY = 'ready/dist/movement.wasm';
/** A project with this file has a server in Rust. */
export const RUST_SERVER = 'server/crates/easel-net/Cargo.toml';
export const IGNORE_FILE = '.gitignore';
export const PAGE_CRATE = 'server/crates/easel-net-page/Cargo.toml';
export const ADD_TARGET = ['target', 'add', TRIPLE];
export const BUILD = ['build', '--release', '-p', 'easel-net-page', '--target', TRIPLE];
export const BUILT = `server/target/${TRIPLE}/release/easel_net_page.wasm`;
export const BUILD_ENV = {
  CARGO_TERM_COLOR: 'never',
  CARGO_TERM_PROGRESS_WHEN: 'never',
  CARGO_TARGET_DIR: 'target',
  // Players download it.
  CARGO_PROFILE_RELEASE_STRIP: 'symbols',
  CARGO_PROFILE_RELEASE_LTO: 'fat',
  CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '1',
  CARGO_PROFILE_RELEASE_PANIC: 'abort',
};
export const OLD_SERVER =
  'Predicted Movement needs the server of this version of Multiplayer. File ▸ Add Multiplayer Server… in Easel adds or updates it.';

export function withIgnored(text) {
  if (text.split(/\r?\n/).includes(IGNORED)) return null;
  const gap = text === '' ? '' : text.endsWith('\n') ? '\n' : '\n\n';
  return `${text}${gap}# Made by the package Multiplayer.\n${IGNORED}\n`;
}

const CODE = /\.[cm]?[jt]s$/;

/** Whether a file can have a script that moves a character itself. */
export function isCode(path) {
  return CODE.test(path) && !path.includes('node_modules/') && !/\.(?:d|test)\.[cm]?ts$/.test(path);
}

/** Whether a script has a function `predictedUpdate`. */
export function movesItself(code) {
  return /^\s*predictedUpdate\s*\(/m.test(code);
}

/** Whether an object of a scene or prefab names a movement. */
export function hasMovement(json) {
  if (!json.includes('"movement"')) return false;
  let data;
  try {
    data = JSON.parse(json);
  } catch {
    return false; // Easel tells about it
  }
  const objects = Array.isArray(data?.objects) ? data.objects : [];
  return objects.some((object) =>
    (Array.isArray(object?.components) ? object.components : []).some(
      ({ type, movement } = {}) =>
        type === 'network-object' && typeof movement === 'string' && movement !== '',
    ),
  );
}

export function whatIsMissing(errors) {
  return /target may not be installed|can't find crate for `(?:core|std)`/.test(errors)
    ? `Rust cannot make WebAssembly yet. Install what it needs with: rustup target add ${TRIPLE}`
    : null;
}
