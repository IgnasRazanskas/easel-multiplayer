import { buildServer, platformOf, systemsOf, type Platform } from './build-server';
import type { Added, BuildStart, Easel, ScriptBundle } from './easel';
import { prepareMovement } from './movement';
import { findReadyServer, nameOf, titleOf, type System } from './ready-server';
import { bundleRules, rulesProblem } from './rules';
import {
  CRATES,
  readSettings,
  SERVER,
  serverKind,
  SETTINGS,
  type ServerKind,
} from './server-files';
import type { ServerPackages } from './server-packages';

/** What the server reads of the game: scenes, prefabs and the meshes of colliders. */
const SERVER_ASSET = /\.(?:scene\.json|prefab\.json|mesh\.glb)$/;
/** The same folder runs on both. */
const READY_FOR: readonly System[] = ['windows', 'linux'];
/** Stands for a part of a text that is only known when the server runs. */
const UNKNOWN = '\uffff';

type Parts = Pick<Easel, 'assets' | 'build' | 'files' | 'package' | 'packages' | 'programs'>;

/** What goes into the folder of the server besides its settings and the files of the game. */
interface MadeServer {
  programs: { path: string; name: string }[];
  systems: string[];
  rules: ScriptBundle | null;
}

/**
 * Has **Build Game** put a folder together that the server runs in, next to the game: its programs, its
 * settings, and what it reads of the built game.
 * @param kind Which server the project has.
 */
export function addBuildStep(
  easel: Parts,
  packages: ServerPackages,
  kind: ServerKind,
  platform: Platform = platformOf(navigator.platform),
): Added {
  let settings: Record<string, unknown> = {};
  let made: MadeServer | null = null;
  const systems = kind === 'rust' ? systemsOf(platform) : READY_FOR.map(titleOf);
  const time = kind === 'rust' ? ' The first build takes a few minutes.' : '';
  return easel.build.addStep({
    id: 'server',
    title: 'Multiplayer server',
    description: `Programs for ${listed(systems)}, with the files they need.${time}`,
    icon: 'server',
    folder: 'build/server',
    // Before the game, so that a mistake in the code of the server shows up first.
    prepare: async (start) => {
      settings = await readSettings(easel);
      checkScene(settings, start);
      const { signal, progress, warn } = start;
      // The files of packages are in the game that is built, so it needs no folders of them.
      (await packages.sync()).notes.forEach(warn);
      const onBuild = (): void => progress('Predicted Movement');
      await prepareMovement(easel, packages, { signal, onBuild });
      const rules = await bundleRules(easel, 'build');
      made = await (kind === 'rust'
        ? compile(easel, platform, start, rules)
        : collect(easel, start, rules, 'steamApp' in settings));
    },
    // Also in a build without the server, as players of the one that runs already load the same prefabs.
    needs: async ({ warn }) => {
      if (!(await serverKind(easel))) return [];
      const tell = (error: Error): void => warn(`The game may lack prefabs. ${error.message}`);
      // Names are found in settings with a mistake too.
      await readSettings(easel).catch(tell);
      const crates = await packages.crates().catch((error: Error) => (tell(error), []));
      return textsOfServer(easel, crates);
    },
    run: async ({ game, output }) => {
      if (!made) throw new Error('The server was not made.');
      const { programs, rules } = made;
      for (const { path, name } of programs) await output.copy(path, name);
      if (rules) {
        await output.write('scripts.js', rules.code);
        // So that the server can say where in the scripts a mistake is.
        await output.write('scripts.js.map', rules.map);
      }
      const own = {
        ...{ ...settings, public: 'public' },
        // The first two are next to it, and the last is only about the game.
        ...{ packages: undefined, scripts: undefined, playAlone: undefined },
      };
      await output.write('server.json', `${JSON.stringify(own, null, 2)}\n`);
      for (const { path } of await game.list()) {
        if (SERVER_ASSET.test(path)) await output.copy(`${game.path}/${path}`, `public/${path}`);
      }
      return `For ${listed(made.systems)}`;
    },
  });
}

/** Gets the finished programs. */
async function collect(
  easel: Parts,
  { signal, progress }: BuildStart,
  rules: ScriptBundle | null,
  withSteam: boolean,
): Promise<MadeServer> {
  const programs: MadeServer['programs'] = [];
  for (const system of READY_FOR) {
    const { files } = await findReadyServer(easel, system, {
      ...{ withSteam, signal },
      onProgress: (part) => progress(`Downloading the one for ${titleOf(system)}`, part),
    });
    programs.push(...files.map((path) => ({ path, name: nameOf(path) })));
  }
  return { programs, systems: READY_FOR.map(titleOf), rules };
}

/** Compiles the Rust code of the project. */
async function compile(
  easel: Parts,
  platform: Platform,
  { signal, minify, progress, warn }: BuildStart,
  rules: ScriptBundle | null,
): Promise<MadeServer> {
  const problem = rules && (await rulesProblem(easel));
  if (problem !== null) warn(problem);
  const used = problem === null ? rules : null;
  const { programs, systems, missing } = await buildServer(easel.programs, platform, {
    ...{ signal, minify, features: used ? ['scripts'] : [] },
    onSystem: (system) => progress(`For ${system}`),
  });
  missing.forEach(warn);
  return { programs, systems, rules: used };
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
