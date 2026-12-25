/**
 * Predicted movement is Rust code that games run as WebAssembly. This is how to build it, for the editor
 * (`editor/movement.ts`) and for `npm run dev` and `npm run build` (`prepare.js`).
 */

const TRIPLE = 'wasm32-unknown-unknown';
const FOLDER = 'public/easel-net';

export const MOVEMENT = `${FOLDER}/movement.wasm`;
export const MOVEMENT_IGNORE = [
  `${FOLDER}/.gitignore`,
  '# Built from server/ by Play, npm run dev and builds.\n*\n',
];
export const PAGE_CRATE = 'server/crates/easel-net-page/Cargo.toml';
export const ADD_TARGET = ['target', 'add', TRIPLE];
export const BUILD = [
  ...['build', '--release', '-p', 'easel-net-page', '--target', TRIPLE],
  '--message-format=json-render-diagnostics',
];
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

export function findMovement(output) {
  for (const line of output.split('\n')) {
    if (!line.startsWith('{') || !line.includes('easel_net_page')) continue;
    const { reason, filenames = [] } = JSON.parse(line);
    const file = filenames.find((name) => name.endsWith('easel_net_page.wasm'));
    if (reason === 'compiler-artifact' && file) return file;
  }
  return undefined;
}

export function whatIsMissing(errors) {
  return /target may not be installed|can't find crate for `(?:core|std)`/.test(errors)
    ? `Rust cannot make WebAssembly yet. Install what it needs with: rustup target add ${TRIPLE}`
    : null;
}
