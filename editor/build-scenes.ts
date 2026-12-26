import type { BuildStart, Easel } from './easel';

/** The path of a scene in quotes, and nothing else in them. */
const NAMED = /(["'`])([^"'`\r\n]+\.scene\.json)\1/g;
/** Those that stay in the scripts for the server, and lines of them in Rust. A scene in one is only an example. */
const COMMENTS = /\/\*\*.*?\*\/|^\s*\/\/.*?$/gms;
/** A path that is written right there, or that of the scene itself, to start it again. */
const KNOWN = String.raw`(?:&?\s*(["'\x60])[^"'\x60$]*\1|[^()]*\.scene)\s*[,)]`;
/**
 * Calls whose path is only known when the server runs. `rules/runtime.js`, which is in the scripts for the server
 * too, says `this.loadScene` and `this.host.loadScene`.
 */
const OPEN_CALLS = [
  new RegExp(String.raw`(?<!\b(?:this|host))\.loadScene\((?!\s*${KNOWN})`),
  new RegExp(String.raw`\.load_scene\((?!\s*${KNOWN})`),
];

/**
 * Makes sure that a build has the scenes that its server can go to. Throws if the server names one that is
 * unchecked, and warns if it could go to one that it does not name.
 * @param code All that names scenes: the rules in scripts, the code in Rust and the settings.
 */
export function checkScenes(
  { assets }: Pick<Easel, 'assets'>,
  { scenes, warn }: Pick<BuildStart, 'scenes' | 'warn'>,
  code: string,
): void {
  const missing = assets
    .list()
    .map(({ path }) => path)
    .filter((path) => path.endsWith('.scene.json') && !scenes.includes(path));
  if (missing.length === 0) return;
  const source = code.replaceAll(COMMENTS, '');
  const named = new Set([...source.matchAll(NAMED)].map(([, , path]) => path));
  const wanted = missing.filter((path) => named.has(path));
  if (wanted.length > 0) {
    throw new Error(
      `The server can go to ${wanted.join(' and ')}, which ${wanted.length > 1 ? 'are' : 'is'} not in the build. Include ${wanted.length > 1 ? 'those scenes' : 'that scene'}.`,
    );
  }
  if (!OPEN_CALLS.some((call) => call.test(source))) return;
  warn(
    `The server can go to scenes that its code does not name, and these are not in the build: ${missing.join(', ')}. Include those that it goes to.`,
  );
}
