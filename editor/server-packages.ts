import type { Easel, LinkedPackage } from './easel';
import { CRATES, hasServer, LIST_FILE, SERVER } from './server-files';

/**
 * The code that other packages have for the server. A package brings it as Rust crates in its `server/`
 * folder, and they are copied to the project like the crates of this package, so that the server can be
 * compiled without Easel. `easel-packages`, which is written here, puts them into the server.
 */

/** The crate that names all the others. */
const LIST = `${CRATES}/easel-packages`;
/** A server from before packages could have code for it does not have this crate. */
const CORE = `${CRATES}/easel-net-core/Cargo.toml`;
const CRATE_NAME = /^[a-z][a-z0-9_-]*$/;
const UPDATE = 'Choose File ▸ Add Multiplayer Server… to update it.';

type Parts = Pick<Easel, 'files' | 'package' | 'packages'>;

/** What `packages.json` says about a package with code. */
interface ServerPackage {
  name: string;
  title: string;
  version: string;
  /** The folders of its crates, of which one is `<name>-server`. */
  crates: string[];
}

/** What the server has to know of a field of a component. */
interface ServerField {
  name: string;
  type: string;
  array?: true;
  was?: unknown;
  default: unknown;
  schema?: ServerField[];
}

interface ServerComponent {
  type: string;
  fields: ServerField[];
}

interface PackageList {
  packages: ServerPackage[];
  components: ServerComponent[];
}

export interface SyncedPackages {
  /** What the user should know, in a sentence for each. */
  notes: string[];
  /** What to run the server with, so that it finds files in the folders of packages. */
  args: string[];
}

/** Keeps the crates of packages in the project like those in the packages. */
export class ServerPackages {
  /** One after the other, as each changes the same files. */
  private work: Promise<unknown> = Promise.resolve();

  constructor(private readonly easel: Parts) {}

  /**
   * Copies what is new and takes away what nobody has anymore. Without packages that have code for the
   * server, nothing in the project changes.
   * @returns Rejects with a message for the user if the server cannot have the code of a package.
   */
  sync(): Promise<SyncedPackages> {
    const done = this.work.then(() => syncPackages(this.easel));
    this.work = done.catch(() => undefined);
    return done;
  }

  /** The crates of packages that are in the project now. */
  async crates(): Promise<string[]> {
    return (await readList(this.easel)).packages.flatMap(({ crates }) => crates);
  }
}

async function syncPackages(easel: Parts): Promise<SyncedPackages> {
  if (!(await hasServer(easel))) return { notes: [], args: [] };
  const linked = easel.packages.linked().filter(({ name }) => name !== easel.package.name);
  const found: { item: LinkedPackage; crates: string[] }[] = [];
  for (const item of linked) {
    if (!item.needs.includes(easel.package.name)) continue;
    const crates = item.folder === null ? [] : await cratesOf(easel, item);
    if (item.folder === null || crates.length > 0) found.push({ item, crates });
  }
  if (!(await exists(easel, CORE))) {
    // It goes on working as it is, as long as no package needs more.
    const first = found.find(({ crates }) => crates.length > 0);
    if (!first) return { notes: [], args: [] };
    throw new Error(
      `${first.item.title} has code for the server, which is too old for that. ${UPDATE}`,
    );
  }

  const before = await readList(easel);
  const notes: string[] = [];
  const next: PackageList = { packages: [], components: [] };
  for (const { item, crates } of found) {
    const { name, title, version, folder } = item;
    if (folder !== null && item.can.includes('programs')) {
      checkCrates(item, crates, next.packages);
      for (const crate of crates) notes.push(...(await copyCrate(easel, item, crate)));
      next.packages.push({ name, title, version, crates });
      continue;
    }
    // Someone else who works on the project may have it, so what is there stays.
    const known = before.packages.find((other) => other.name === name);
    if (known) next.packages.push(known);
    const why =
      folder === null
        ? 'is not on this computer'
        : 'may not run code on this computer. Allow in Editor… in the Package Manager changes that';
    if (known) notes.push(`${title} ${why}. The server has its code as it is in ${CRATES}/.`);
    else if (folder !== null)
      notes.push(`The server is without the code of ${title}, which ${why}.`);
  }
  for (const { name, folder, components } of linked) {
    const isOwn = ({ type }: ServerComponent): boolean => type.startsWith(`${name}:`);
    const known = folder === null ? before.components.filter(isOwn) : components.map(describe);
    next.components.push(...known);
  }

  for (const [path, text] of listFiles(next)) {
    if ((await readText(easel, path)) !== text) await easel.files.write(path, text);
  }
  const wanted = new Set(next.packages.flatMap(({ crates }) => crates));
  for (const crate of before.packages.flatMap(({ crates }) => crates)) {
    if (wanted.has(crate)) continue;
    const files = await easel.files.list(`${CRATES}/${crate}`);
    if (files.length > 0) await easel.files.remove(`${CRATES}/${crate}`);
  }
  const args = linked.flatMap(({ name, folder }) =>
    folder === null ? [] : ['--package', `${name}=${folder}`],
  );
  return { notes, args };
}

/** The names of the folders in `server/` of a package that are crates. */
async function cratesOf({ packages }: Parts, { name }: LinkedPackage): Promise<string[]> {
  const files = await packages.list(name, SERVER);
  return files.flatMap(({ path }) => /^server\/([^/]+)\/Cargo\.toml$/.exec(path)?.[1] ?? []);
}

/** @throws What keeps the crates of a package from being compiled with those of the others. */
function checkCrates(
  { name, title }: LinkedPackage,
  crates: readonly string[],
  others: readonly ServerPackage[],
): void {
  const main = `${name}-server`;
  if (!crates.includes(main)) {
    throw new Error(`${title} has crates in its server/ folder, but none called ${main}.`);
  }
  for (const crate of crates) {
    if (!CRATE_NAME.test(crate) || !crate.startsWith(`${name}-`)) {
      throw new Error(`The crate ${crate} of ${title} has to be called ${name}- and something.`);
    }
    // Rust makes `_` of `-` in the names of crates.
    const isSame = (other: string): boolean => toRust(other) === toRust(crate);
    const other = others.find(({ crates }) => crates.some(isSame));
    if (other) {
      throw new Error(
        `${title} and ${other.title} both have a crate ${crate} for the server, so a game can only have one of these packages.`,
      );
    }
  }
}

const toRust = (crate: string): string => crate.replaceAll('-', '_');

/** Copies a crate if it is another one now. What someone changed in the project stays as it is. */
async function copyCrate(
  easel: Parts,
  { name, title }: LinkedPackage,
  crate: string,
): Promise<string[]> {
  const from = `${SERVER}/${crate}`;
  const to = `${CRATES}/${crate}`;
  const wanted = (await easel.packages.list(name, from)).map(({ path }) => path.slice(from.length));
  const present = (await easel.files.list(to)).map(({ path }) => path.slice(to.length));

  const manifest = lines(await easel.packages.readText(name, `${from}/Cargo.toml`));
  const [, called] = /^\[package\]\n(?:(?!\[).*\n)*?name\s*=\s*"([^"]*)"/m.exec(manifest) ?? [];
  if (called !== crate) {
    throw new Error(`${from}/Cargo.toml of ${title} has to have the name "${crate}".`);
  }

  let isSame = true;
  for (const path of wanted) {
    const text = lines(await easel.packages.readText(name, from + path));
    isSame &&= text === (await readText(easel, to + path));
  }
  const notes: string[] = [];
  if (!isSame) {
    const { kept } = await easel.files.install({ package: name, from, to });
    if (kept.length > 0) {
      notes.push(
        `Someone changed files that are from ${title}, so they stay as they are: ${kept.join(', ')}. Delete them to get those of the package.`,
      );
    }
  }
  // Cargo also compiles files that nothing names, such as an old build.rs.
  for (const path of present.filter((path) => !wanted.includes(path))) {
    await easel.files.remove(to + path);
    notes.push(`${title} has no file ${to}${path} anymore, so it is in the trash.`);
  }
  return notes;
}

function describe({ type, fields }: LinkedPackage['components'][number]): ServerComponent {
  return { type, fields: fields.map(describeField) };
}

/** Without titles and all else that only the editor shows, so that those change nothing here. */
function describeField(field: Readonly<Record<string, unknown>>): ServerField {
  const { array, was, default: value = null, schema } = field;
  return {
    ...{ name: String(field['name']), type: String(field['type']) },
    ...(array === true ? { array } : {}),
    ...(Array.isArray(was) && was.length > 0 ? { was } : {}),
    default: value,
    ...(Array.isArray(schema)
      ? { schema: schema.map((inner) => describeField(inner as Record<string, unknown>)) }
      : {}),
  };
}

/** The files of the crate `easel-packages`, by their paths in the project. */
export function listFiles({ packages, components }: PackageList): Map<string, string> {
  const crates = packages.flatMap((item) => item.crates).sort();
  const manifest = `# Written by the package Multiplayer of Easel. Changes are lost.
[package]
name = "easel-packages"
description = "The server code of the packages of this game."
version = "1.0.0"
edition = "2021"
publish = false

[dependencies]
easel-net-core = { path = "../easel-net-core", version = "1.0" }
${crates.map((crate) => `${crate} = { path = "../${crate}" }\n`).join('')}`;
  const list = 'Packages::new(include_str!("../packages.json"))';
  const body =
    packages.length === 0
      ? `    ${list}`
      : [
          `    let mut packages = ${list};`,
          ...packages.map(
            ({ name }) => `    packages.add("${name}", ${toRust(name)}_server::register);`,
          ),
          '    packages',
        ].join('\n');
  const code = `//! The server code of the packages of this game. Written by the package Multiplayer of Easel, so changes
//! are lost.

use easel_net_core::Packages;

/// Each package comes after those that it needs.
pub fn packages() -> Packages {
${body}
}
`;
  return new Map([
    [`${LIST}/Cargo.toml`, manifest],
    [`${LIST}/src/lib.rs`, code],
    [LIST_FILE, `${JSON.stringify({ packages, components }, null, 2)}\n`],
  ]);
}

/** What was written last. Nothing if there is no such file, or it has a mistake. */
async function readList(easel: Pick<Easel, 'files'>): Promise<PackageList> {
  try {
    const data = JSON.parse((await readText(easel, LIST_FILE)) ?? '{}') as Partial<PackageList>;
    const { packages = [], components = [] } = data;
    // Folders are deleted by these names, so they are only those of crates that a package can have.
    const isCrate = (crate: unknown): boolean =>
      typeof crate === 'string' && CRATE_NAME.test(crate) && !crate.startsWith('easel-');
    return {
      packages: packages.filter(({ crates }) => Array.isArray(crates) && crates.every(isCrate)),
      components: components.filter(({ type }) => typeof type === 'string'),
    };
  } catch {
    return { packages: [], components: [] };
  }
}

/** Null if there is no such file. */
async function readText({ files }: Pick<Easel, 'files'>, path: string): Promise<string | null> {
  return files.readText(path).then(lines, () => null);
}

async function exists(easel: Pick<Easel, 'files'>, path: string): Promise<boolean> {
  return (await readText(easel, path)) !== null;
}

/** Git can give files other line endings, which changes nothing. */
function lines(text: string): string {
  return text.replaceAll('\r\n', '\n');
}
