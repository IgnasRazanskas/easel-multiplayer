import { checkScenes } from './build-scenes';
import { buildServer, platformOf, systemsOf, type Platform } from './build-server';
import type { Added, BuildStart, BuiltGame, Easel, ScriptBundle } from './easel';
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

/** What the server reads of the game: its tick rate, scenes, prefabs and the meshes of colliders. */
const SERVER_ASSET = /^game-settings\.json$|\.(?:scene\.json|prefab\.json|mesh\.glb)$/;
/** The same folder runs on both. */
const READY_FOR: readonly System[] = ['windows', 'linux'];
/** The program in a desktop app, and what it is started with. `index.js` finds its port by the name. */
const HOSTING = 'hosting';
const PROGRAM = 'game-server';
const HOSTING_ARGS = [
  ...['companion', '--exit-with-parent', '--port', '{port}'],
  ...['--allow-origin', '{origin}'],
];
/** Stands for a part of a text that is only known when the server runs. */
const UNKNOWN = '\uffff';

type Parts = Pick<Easel, 'assets' | 'build' | 'files' | 'package' | 'packages' | 'programs'>;

/** What goes into the folder of a server besides the files of the game. */
interface MadeServer {
  programs: { path: string; name: string }[];
  systems: string[];
  rules: ScriptBundle | null;
  settings: Record<string, unknown>;
}

/**
 * Adds to **Build Game**, next to the game: a folder with a server to run somewhere, and the server in
 * desktop apps, with which players host.
 * @param kind Which server the project has.
 */
export function addBuildSteps(
  easel: Parts,
  packages: ServerPackages,
  kind: ServerKind,
  platform: Platform = platformOf(navigator.platform),
): Added {
  const systems = kind === 'rust' ? systemsOf(platform) : READY_FOR.map(titleOf);
  const time = kind === 'rust' ? ' The first build takes a few minutes.' : '';
  const prepare = (start: BuildStart, wanted?: System) =>
    makeServer(easel, packages, kind, platform, start, wanted);
  let server: MadeServer | null = null;
  let hosting: MadeServer | null = null;
  const steps = [
    easel.build.addStep({
      id: HOSTING,
      title: 'Hosting by players',
      description: `Puts the server into the app, so that players can host and join games.${time}`,
      icon: 'server',
      app: { program: PROGRAM, args: HOSTING_ARGS },
      prepare: async (start) => {
        hosting = await prepare(start, start.system ?? undefined);
        if (hosting.rules && hosting.settings.playAlone === false) {
          start.warn(
            `The app has the rules of the game in it, which players can read. Turn this off if they do not host, as "playAlone" is false in ${SETTINGS}.`,
          );
        }
      },
      run: async (built) => {
        // Without the source map, which has the code as it was written.
        await writeServer(hosting, built, false);
        return 'The server';
      },
    }),
    easel.build.addStep({
      id: 'server',
      title: 'Multiplayer server',
      description: `A server to run yourself, with programs for ${listed(systems)}. Players who host do not need it.${time}`,
      icon: 'server',
      folder: 'build/server',
      // Before the game, so that a mistake in the code of the server shows up first.
      prepare: async (start) => {
        server = await prepare(start);
      },
      // Also in a build without the server, as players of the one that runs already load the same prefabs.
      needs: async ({ warn }) => {
        if (!(await serverKind(easel))) return [];
        const tell = (error: Error): void => warn(`The game may lack prefabs. ${error.message}`);
        // Names are found in settings with a mistake too.
        await readSettings(easel).catch(tell);
        const crates = await packages.crates().catch((error: Error) => (tell(error), []));
        const { json, rust } = await readServer(easel, crates);
        return [...new Set([...json.flatMap(textsInJson), ...rust.flatMap(textsInRust)])];
      },
      run: async (built) => `For ${listed((await writeServer(server, built, true)).systems)}`,
    }),
  ];
  return { remove: () => steps.forEach((step) => step.remove()) };
}

/**
 * Gets everything ready before the game is built.
 * @param wanted The only system to make it for. All by default.
 */
async function makeServer(
  easel: Parts,
  packages: ServerPackages,
  kind: ServerKind,
  platform: Platform,
  start: BuildStart,
  wanted?: System,
): Promise<MadeServer> {
  const settings = await readSettings(easel);
  checkScene(settings, start);
  const { signal, progress, warn } = start;
  // The files of packages are in the game that is built, so it needs no folders of them.
  (await packages.sync()).notes.forEach(warn);
  const onBuild = (): void => progress('Predicted Movement');
  await prepareMovement(easel, packages, { signal, onBuild });
  const rules = await bundleRules(easel, 'build');
  const { json, rust } = await readServer(easel, kind === 'rust' ? await packages.crates() : []);
  checkScenes(easel, start, [rules?.code ?? '', ...json, ...rust].join('\n'));
  const made = await (kind === 'rust'
    ? compile(easel, platform, start, rules, wanted !== undefined)
    : collect(easel, start, rules, 'steamApp' in settings, wanted ? [wanted] : READY_FOR));
  return { ...made, settings };
}

/** Puts a server together, in the folder that it runs in. */
async function writeServer(
  made: MadeServer | null,
  { game, output }: BuiltGame,
  withSourceMap: boolean,
): Promise<MadeServer> {
  if (!made) throw new Error('The server was not made.');
  const { programs, rules, settings } = made;
  for (const { path, name } of programs) await output.copy(path, name);
  if (rules) {
    await output.write('scripts.js', rules.code);
    // So that the server can say where in the scripts a mistake is.
    if (withSourceMap) await output.write('scripts.js.map', rules.map);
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
  return made;
}

/** Gets the finished programs. One that is missing for a system is no reason to have none for another. */
async function collect(
  easel: Parts,
  { signal, progress, warn }: BuildStart,
  rules: ScriptBundle | null,
  withSteam: boolean,
  wanted: readonly System[],
): Promise<Omit<MadeServer, 'settings'>> {
  const programs: MadeServer['programs'] = [];
  const systems: string[] = [];
  const problems: string[] = [];
  for (const system of wanted) {
    try {
      const { files } = await findReadyServer(easel, system, {
        ...{ withSteam, signal },
        onProgress: (part) => progress(`Downloading the one for ${titleOf(system)}`, part),
      });
      programs.push(...files.map((path) => ({ path, name: nameOf(path) })));
      systems.push(titleOf(system));
    } catch (error) {
      signal.throwIfAborted();
      problems.push(`No server program for ${titleOf(system)}. ${(error as Error).message}`);
    }
  }
  if (programs.length === 0) throw new Error(problems[0]);
  problems.forEach(warn);
  return { programs, systems, rules };
}

/** Compiles the Rust code of the project. */
async function compile(
  easel: Parts,
  platform: Platform,
  { signal, minify, progress, warn }: BuildStart,
  rules: ScriptBundle | null,
  isForApp: boolean,
): Promise<Omit<MadeServer, 'settings'>> {
  const problem = rules && (await rulesProblem(easel));
  if (problem !== null) warn(problem);
  const used = problem === null ? rules : null;
  const { programs, systems, missing } = await buildServer(easel.programs, platform, {
    ...{ signal, minify, features: used ? ['scripts'] : [], onlyHere: isForApp },
    onSystem: (system) => progress(`For ${system}`),
  });
  missing.forEach(warn);
  // The app starts it by this name, which a project can have changed.
  const named = isForApp
    ? programs.map(({ path, name }) => ({ path, name: name.replace(/^[^.]+/, PROGRAM) }))
    : programs;
  return { programs: named, systems, rules: used };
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

/**
 * The settings of the server and its code in Rust. What it spawns, the games of the players load too, so the
 * texts in there can name files.
 */
async function readServer({ files }: Parts, crates: readonly string[]) {
  const [json, rust]: [string[], string[]] = [[], []];
  for (const { path } of await files.list(SERVER, { deep: false })) {
    if (path.endsWith('.json')) json.push(await files.readText(path));
  }
  for (const folder of [SERVER, ...crates.map((crate) => `${CRATES}/${crate}`)]) {
    for (const { path } of await files.list(`${folder}/src`)) {
      if (path.endsWith('.rs')) rust.push(await files.readText(path));
    }
  }
  return { json, rust };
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
