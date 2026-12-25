import {
  buildServer,
  platformOf,
  systemsOf,
  type Platform,
  type ServerBuild,
} from './build-server';
import type { Added, BuildStart, Easel } from './easel';
import { buildMovement } from './movement';
import { CRATES, hasServer, SERVER } from './server-files';
import type { ServerPackages } from './server-packages';

/** What the server reads of the game: scenes, prefabs and the meshes of colliders. */
const SERVER_ASSET = /\.(?:scene\.json|prefab\.json|mesh\.glb)$/;
const SETTINGS = `${SERVER}/server.json`;
/** Stands for a part of a text that is only known when the server runs. */
const UNKNOWN = '\uffff';

type Parts = Pick<Easel, 'assets' | 'build' | 'files' | 'programs'>;

/**
 * Has **Build Game** put a folder together that the server runs in, next to the game: its programs, its
 * settings, and what it reads of the built game.
 */
export function addBuildStep(
  easel: Parts,
  packages: ServerPackages,
  platform: Platform = platformOf(navigator.platform),
): Added {
  let settings: Record<string, unknown> = {};
  let build: ServerBuild | null = null;
  return easel.build.addStep({
    id: 'server',
    title: 'Multiplayer server',
    description: `Programs for ${listed(systemsOf(platform))}, with the files they need. The first build takes a few minutes.`,
    icon: 'server',
    folder: 'build/server',
    // Before the game, so that a mistake in the code of the server shows up first.
    prepare: async (start) => {
      settings = await readSettings(easel);
      checkScene(settings, start);
      const { signal, minify, progress, warn } = start;
      // The files of packages are in the game that is built, so it needs no folders of them.
      (await packages.sync()).notes.forEach(warn);
      const onBuild = (): void => progress('Predicted Movement');
      await buildMovement(easel, packages, { signal, onBuild });
      const onSystem = (system: string): void => progress(`For ${system}`);
      build = await buildServer(easel.programs, platform, { signal, minify, onSystem });
      build.missing.forEach(warn);
    },
    // Also in a build without the server, as players of the one that runs already load the same prefabs.
    needs: async ({ warn }) => {
      if (!(await hasServer(easel))) return [];
      const tell = (error: Error): void => warn(`The game may lack prefabs. ${error.message}`);
      // Names are found in settings with a mistake too.
      await readSettings(easel).catch(tell);
      const crates = await packages.crates().catch((error: Error) => (tell(error), []));
      return textsOfServer(easel, crates);
    },
    run: async ({ game, output }) => {
      if (!build) throw new Error('The server was not compiled.');
      for (const { path, name } of build.programs) await output.copy(path, name);
      await output.write(
        'server.json',
        JSON.stringify({ ...settings, public: 'public', packages: undefined }, null, 2) + '\n',
      );
      for (const { path } of await game.list()) {
        if (SERVER_ASSET.test(path)) await output.copy(`${game.path}/${path}`, `public/${path}`);
      }
      return `For ${listed(build.systems)}`;
    },
  });
}

async function readSettings({ files }: Parts): Promise<Record<string, unknown>> {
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

function checkScene(
  { scene = 'scenes/Main.scene.json' }: Record<string, unknown>,
  start: BuildStart,
) {
  const path = String(scene);
  // As `./scenes/A.scene.json` or `scenes//A.scene.json` name the same file.
  const parts = path.split('/').filter((part) => part !== '' && part !== '.');
  if (start.scenes.includes(parts.join('/'))) return;
  throw new Error(
    `The server runs ${path}, which is not in the build. Include that scene, or change "scene" in ${SETTINGS}.`,
  );
}

/** The server spawns prefabs that the games of the players load, so these texts can name files. */
async function textsOfServer({ files }: Parts, crates: readonly string[]): Promise<string[]> {
  const texts: string[] = [];
  for (const { path } of await files.list(SERVER, { deep: false })) {
    if (path.endsWith('.json')) texts.push(...textsInJson(await files.readText(path)));
  }
  for (const folder of [SERVER, ...crates.map((crate) => `${CRATES}/${crate}`)]) {
    for (const { path } of await files.list(`${folder}/src`)) {
      if (path.endsWith('.rs')) texts.push(...textsInRust(await files.readText(path)));
    }
  }
  return [...new Set(texts)];
}

/** Those in quotes and the words in them, also of a file with comments or a mistake. */
export function textsInJson(json: string): string[] {
  const texts = json.matchAll(/"((?:[^"\\\r\n]|\\.)*)"/g);
  return [...texts].flatMap(([, text = '']) => [text, ...text.split(/[\s'(){}[\],;=]+/)]);
}

/** The texts in Rust code, without lines of comments. `{}` in them is {@link UNKNOWN}. */
export function textsInRust(code: string): string[] {
  const source = code.replaceAll(/^\s*\/\/.*$/gm, '');
  const texts = source.matchAll(/"((?:[^"\\]|\\.)*)"/gs);
  return [...texts].map(([, text = '']) => text.replaceAll(/\{[^{}]*\}/g, UNKNOWN));
}

/** `Windows and Linux`, or `macOS, Linux and Windows`. */
function listed(names: readonly string[]): string {
  const last = names.at(-1) ?? '';
  return names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${last}` : last;
}
