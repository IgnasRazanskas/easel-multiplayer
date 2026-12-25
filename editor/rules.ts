import type { Easel, ScriptBundle } from './easel';
import { CRATES, SERVER } from './server-files';

/** What only games do, so the server gets it without its contents. */
const FOR_GAMES = [
  ...['initialize', 'postInitialize', 'update', 'postUpdate', 'fixedUpdate', 'swap'],
  ...['*Changed', '@all', '@owner'],
];

/**
 * Puts the scripts of the game and its packages that have rules together for the server.
 * @returns Null if there are none. Rejects with a message for the user if one has a mistake.
 */
export async function bundleRules(
  { files }: Pick<Easel, 'files'>,
  mode: 'play' | 'build',
): Promise<ScriptBundle | null> {
  const bundle = await files.bundleScripts({
    ...{ entry: 'rules/server.js', extends: 'NetworkScript', without: FOR_GAMES, mode },
  });
  return bundle.scripts.length > 0 ? bundle : null;
}

/** Whether the server in Rust of the project has the crates that can run scripts. */
export async function hasEngine({ files }: Pick<Easel, 'files'>): Promise<boolean> {
  return files.read(`${CRATES}/easel-net-scripts/Cargo.toml`).then(
    () => true,
    () => false,
  );
}

/** What keeps the server in Rust of the project from running them. Null if nothing does. */
export async function rulesProblem(easel: Pick<Easel, 'files'>): Promise<string | null> {
  const why = 'The rules in scripts do not run on this server, so games that connect have none.';
  if (!(await hasEngine(easel))) {
    return `${why} It is older. File ▸ Add Multiplayer Server… updates it.`;
  }
  const manifest = await easel.files.readText(`${SERVER}/Cargo.toml`);
  if (/^scripts\s*=/m.test(manifest)) return null;
  return `${why} The part “Rules in scripts” of the page rust-server in the docs says what to add to ${SERVER}/Cargo.toml and src/main.rs.`;
}
