import { IN_GAMES, ON_SERVER } from './names.mjs';

/** Where a script keeps which side of the game it is on. A symbol, so no field of a script is in its way. */
export const HALF = Symbol('half');

const known = new WeakMap();
const checked = new WeakSet();
const wrapped = new WeakMap();
const MARKS = ['synced', 'predicted', 'server', 'all', 'owner'];
const OF_FIELDS = ['synced', 'predicted'];
/** What runs by itself, and where. */
const BY_THEMSELVES = new Map([
  ...IN_GAMES.map((name) => [name, 'in games']),
  ...ON_SERVER.map((name) => [name, 'on the server']),
  ['predictedUpdate', 'in the game of the player and on the server'],
]);

/** The name that scenes and other scripts use, as PlayCanvas takes it. Of a component, its type. */
export const nameOf = (type) =>
  type.component?.type ??
  type.scriptName ??
  type.__name ??
  type.name.replace(/^[A-Z]/, (first) => first.toLowerCase());

/** What messages call a class, by its name or that of what it adds: `script` or `component`. */
export const kindOf = (name) => (name.includes(':') ? 'component' : 'script');

/**
 * What the comments of a script say with `@synced`, `@predicted`, `@server`, `@all` and `@owner`, also in the classes
 * that it extends. Easel writes that into the classes, see `easel.scriptTags` in its docs.
 *
 * @returns {{
 *   synced: string[],
 *   predicted: string[],
 *   calls: Map<string, { to: 'server' | 'all' | 'owner', isForAnyone: boolean, parameters: object[] }>,
 *   problems: string[],
 * }}
 */
export function marksOf(type) {
  if (known.has(type)) return known.get(type);
  const marks = { synced: [], predicted: [], calls: new Map(), problems: [] };
  const chain = [];
  for (let one = type; one?.prototype; one = Object.getPrototypeOf(one)) chain.unshift(one);
  for (const one of chain) {
    if (Object.hasOwn(one, 'scriptTags')) for (const member of one.scriptTags) add(marks, member);
  }
  const [first] = marks.predicted;
  if (first !== undefined && typeof type.prototype.predictedUpdate !== 'function') {
    marks.problems.push(
      `“${first}” has @predicted, but the script has no predictedUpdate(mover, input, dt) that changes it.`,
    );
  }
  if (!Object.hasOwn(type, 'scriptTags')) {
    const place = type.component
      ? 'The class has to be in game/ of its package,'
      : 'The script has to be in src/scripts, with its class';
    marks.problems.push(
      `Easel did not read its comments, so nothing in it is synced, predicted or called. ${place} at the top level of the file. In an older game, “Get What It Needs…” in the Package Manager updates easel-packages.mjs.`,
    );
  }
  if (type.component) {
    const isThere = (name) => typeof type.prototype[name] === 'function';
    for (const name of [...IN_GAMES, 'predictedUpdate'].filter(isThere)) {
      marks.problems.push(`“${name}” only runs in scripts, and not in the code of a component.`);
    }
  }
  known.set(type, marks);
  return marks;
}

function add(marks, { name, kind, static: isStatic, tags, parameters }) {
  const { calls, problems } = marks;
  const own = MARKS.filter((mark) => mark in tags);
  if (own.length === 0) return; // tags of other packages
  const [mark] = own;
  const wanted = OF_FIELDS.includes(mark) ? 'field' : 'function';
  if (own.length > 1) {
    problems.push(`“${name}” has @${own.join(' and @')}, but can only have one of them.`);
  } else if (kind !== wanted || isStatic || name.startsWith('#')) {
    problems.push(
      `@${mark} belongs above a ${wanted} that is not static or private, but is above “${name}”.`,
    );
  } else if (BY_THEMSELVES.has(name)) {
    const where = BY_THEMSELVES.get(name);
    const instead = name === 'update' ? ' Rules have serverUpdate(dt) for that.' : '';
    problems.push(`“${name}” runs by itself ${where}, so it cannot be @${mark}.${instead}`);
  } else if (wanted === 'field') {
    if (!marks[mark].includes(name)) marks[mark].push(name);
  } else {
    calls.set(name, { to: mark, isForAnyone: /^anyone\b/.test(tags[mark]), parameters });
  }
}

/** Why the marks of a script do nothing, for a class without rules. Null if it has none, or if that was said before. */
export function newStrayMark(type) {
  if (checked.has(type)) return null;
  checked.add(type);
  for (const { name, tags } of type.scriptTags ?? []) {
    const mark = MARKS.find((one) => one in tags);
    if (mark) {
      return `@${mark} above “${name}” does nothing. Its class has to be written with “extends NetworkScript”, which comes from 'easel-net'.`;
    }
  }
  return null;
}

/** The problems of a class, only the first time that somebody asks. */
export function newProblems(type) {
  if (checked.has(type)) return [];
  checked.add(type);
  return marksOf(type).problems;
}

/** Lets the marked functions of a class ask {@link HALF} what a call of them does. */
export function prepare(type) {
  const { calls } = marksOf(type);
  for (let { prototype } = type; prototype; prototype = Object.getPrototypeOf(prototype)) {
    if (!wrapped.has(prototype)) wrapped.set(prototype, new Set());
    const done = wrapped.get(prototype);
    for (const [name, { to }] of calls) {
      if (!Object.hasOwn(prototype, name) || done.has(name)) continue;
      done.add(name);
      const own = prototype[name];
      prototype[name] = function (...args) {
        const half = this[HALF];
        if (half) return half.call(this, own, to, name, args);
        throw new Error(
          `The script “${nameOf(this.constructor)}” has no rules on this object. Add the script and a Network Object component to it in Easel, not from code.`,
        );
      };
    }
  }
}
