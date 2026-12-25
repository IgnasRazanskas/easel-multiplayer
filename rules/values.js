import { Color, Quat, Vec2, Vec3, Vec4 } from 'playcanvas';

/**
 * What scripts can sync and give their calls, as JSON and back. Beside what JSON has, that is vectors,
 * colors, and entities, which travel as their numbers: `{ $v3: [1, 2, 3] }` and `{ $e: 12 }`.
 */
const KINDS = [
  ['$v2', Vec2, ({ x, y }) => [x, y]],
  ['$v3', Vec3, ({ x, y, z }) => [x, y, z]],
  ['$v4', Vec4, ({ x, y, z, w }) => [x, y, z, w]],
  ['$q', Quat, ({ x, y, z, w }) => [x, y, z, w]],
  ['$c', Color, ({ r, g, b, a }) => [r, g, b, a]],
];
const BY_KEY = new Map(KINDS.map((kind) => [kind[0], kind]));
/** Deeper than anyone nests on purpose. */
const DEPTH = 32;

/**
 * @param {(value: object) => number | undefined} idOf - Gives the number of an entity, and undefined for
 *   anything else.
 */
export function pack(value, idOf, depth = 0) {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null;
  if (typeof value === 'string' || typeof value === 'boolean') return value;
  if (typeof value !== 'object' || value === null) return null;
  if (depth > DEPTH)
    throw new Error('It holds itself, or too much inside of each other, to be sent.');
  if (Array.isArray(value)) return value.map((item) => pack(item, idOf, depth + 1));
  const id = idOf(value);
  if (id !== undefined) return { $e: id };
  for (const [key, type, numbers] of KINDS) {
    if (value instanceof type) return { [key]: numbers(value) };
  }
  if (value instanceof Map || value instanceof Set) {
    throw new Error('A Map or Set cannot be sent. Use an object or a list.');
  }
  const result = {};
  for (const [key, item] of Object.entries(value)) {
    if (item !== undefined && typeof item !== 'function') result[key] = pack(item, idOf, depth + 1);
  }
  return result;
}

/**
 * A copy of what {@link pack} made. Someone else can have made it, so anything can be in it.
 * @param {(id: number) => object | null} entityOf
 */
export function unpack(value, entityOf) {
  if (typeof value !== 'object' || value === null) return value;
  if (Array.isArray(value)) return value.map((item) => unpack(item, entityOf));
  const entries = Object.entries(value);
  if (entries.length === 1 && entries[0][0].startsWith('$')) {
    const [[key, content]] = entries;
    if (key === '$e') return typeof content === 'number' ? entityOf(content) : null;
    const kind = BY_KEY.get(key);
    if (kind) return build(kind, content);
  }
  // Without `__proto__`, which would be more than a field.
  const own = entries.filter(([key]) => key !== '__proto__');
  return Object.fromEntries(own.map(([key, item]) => [key, unpack(item, entityOf)]));
}

function build([, Type, numbers], content) {
  const length = numbers(new Type()).length;
  const isRight =
    Array.isArray(content) && content.length === length && content.every(Number.isFinite);
  return isRight ? new Type(...content) : null;
}

/** Whether a packed value has entities in it, which can appear and go while the value stays. */
export const hasEntities = (packed) => JSON.stringify(packed ?? null).includes('{"$e":');

// --- What functions say that they take -----------------------------------------------------------

const VECTORS = new Map(Object.entries({ Vec2, Vec3, Vec4, Quat, Color }));

/**
 * Whether a value is what a type in a script says. Only what can be told from the text is checked: basic
 * types, their lists, fixed texts such as `'red' | 'blue'`, vectors, colors and entities.
 * @param {(value: unknown) => boolean} isEntity
 */
export function fits(value, type, isEntity) {
  if (type === undefined || /[{(<&]/.test(type)) return true;
  if (type.includes('|')) return type.split('|').some((one) => fits(value, one.trim(), isEntity));
  if (type.endsWith('[]')) {
    return Array.isArray(value) && value.every((item) => fits(item, type.slice(0, -2), isEntity));
  }
  const name = type.replace(/^pc\./, '');
  if (name === 'number') return typeof value === 'number';
  if (name === 'string' || name === 'boolean') return typeof value === name;
  if (name === 'null' || name === 'undefined') return value == null;
  if (name === 'true' || name === 'false') return String(value) === name;
  if (/^['"].*['"]$/.test(name)) return value === name.slice(1, -1);
  if (/^-?[\d.]+$/.test(name)) return value === Number(name);
  if (name === 'Entity') return isEntity(value);
  return !VECTORS.has(name) || value instanceof VECTORS.get(name);
}

/** The arguments of a call as the function wants them, or null if they are not. */
export function readArguments(args, parameters, isEntity) {
  if (!Array.isArray(args)) return null;
  const last = parameters.at(-1);
  const fixed = last?.rest ? parameters.slice(0, -1) : parameters;
  if (args.length > fixed.length && !last?.rest) return null;
  const read = [];
  for (const [index, { type, optional }] of fixed.entries()) {
    const value = args[index] ?? null;
    // JSON has no `undefined`, and only that gives a parameter its default.
    if (value === null && optional) read.push(undefined);
    else if (fits(value, type, isEntity)) read.push(value);
    else return null;
  }
  const more = last?.rest ? args.slice(fixed.length) : [];
  const type = last?.type?.replace(/\[\]$/, '');
  return more.every((value) => fits(value, type, isEntity)) ? [...read, ...more] : null;
}

/** `seat: number, name?: string` */
export const describeParameters = (parameters) =>
  parameters
    .map(({ name, type, optional, rest }) =>
      [rest ? '...' : '', name || 'value', optional ? '?' : '', type ? `: ${type}` : ''].join(''),
    )
    .join(', ');
