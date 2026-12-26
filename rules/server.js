import { Script } from 'playcanvas';
import { nameOf } from './marks.js';
import { Rules } from './runtime.js';

/** As in `host.rs`: how many numbers its functions answer with at most. */
const ANSWER = 16;

/** What `easel-net` is for the scripts of a game while they run on a server. */
export class NetworkScript extends Script {
  caller = null;
}

/**
 * Starts the scripts of a game. `host.rs` gives the functions of the world as `host`, and calls those of
 * `rules`.
 * @param {(typeof NetworkScript)[]} scripts - What the files of the game have. Others are ignored.
 */
export function start(scripts) {
  const { host } = globalThis;
  addGlobals(host);
  const types = new Map();
  for (const type of scripts) {
    if (type?.prototype instanceof NetworkScript) types.set(nameOf(type), type);
  }
  let rules = new Rules(host, types);
  addTimers(() => rules);
  const { movements } = rules;
  const answered = (action) => (action(), host.numbers);
  movements.connect({
    walk: (x, y, z) => answered(() => host.walk(x, y, z)),
    mover: () => answered(host.mover),
    ...{ turn: host.turn, turnTo: host.turnTo, pushForce: host.pushForce },
  });
  const functions = Object.getOwnPropertyNames(Rules.prototype);
  globalThis.rules = Object.fromEntries(
    functions
      .filter((name) => name !== 'constructor')
      .map((name) => [name, (...args) => rules[name](...args)]),
  );
  globalThis.rules.start = () => {
    // Each scene has its own, but how things move is the same everywhere.
    if (rules.isOver) rules = new Rules(host, types, movements);
    rules.start();
  };
  globalThis.rules.names = () => JSON.stringify([...types.keys()]);
  // The numbers of a step are behind those that the functions of the host answer with.
  const numbersAt = (start, count) => host.numbers.subarray(ANSWER + start, ANSWER + start + count);
  Object.assign(globalThis.rules, {
    movements: () => movements.description,
    ready: (name, text) => String(movements.ready(name, text)),
    step: (number, states, inputs, rate) =>
      movements.step(number, numbersAt(0, states), numbersAt(states, inputs), rate),
  });
}

/** The engine only has the language itself. This is what scripts expect everywhere. */
function addGlobals(host) {
  const print = (...values) => host.log(values.map(show).join(' '));
  const consoleOf = { log: print, info: print, debug: print, warn: print, error: print };
  globalThis.console = consoleOf;
  consoleOf.assert = (isTrue, ...values) => isTrue || print('Assertion failed:', ...values);
  for (const name of ['group', 'groupEnd', 'time', 'timeEnd', 'table', 'trace', 'count']) {
    consoleOf[name] = name === 'table' || name === 'trace' ? print : () => undefined;
  }
  globalThis.performance = { now: () => host.now() };
  globalThis.queueMicrotask = (action) => void Promise.resolve().then(action);
  globalThis.structuredClone = (value) => clone(value, new Map());
}

/** @param rules - Gives those of the scene that runs now. */
function addTimers(rules) {
  globalThis.setTimeout = (action, ms, ...args) => rules().setTimer(action, ms, args);
  globalThis.setInterval = (action, ms, ...args) => rules().setTimer(action, ms, args, ms ?? 0);
  globalThis.clearTimeout = globalThis.clearInterval = (id) => rules().clearTimer(id);
}

/** A value as a console shows it, in one line. */
function show(value) {
  if (typeof value === 'string') return value;
  if (typeof value === 'function') return `function ${value.name}`;
  if (value instanceof Error) return value.stack ?? String(value);
  const inside = new Set();
  const plain = (key, item) => {
    if (typeof item === 'bigint' || typeof item === 'function') return String(item);
    if (typeof item !== 'object' || item === null) return item;
    if (inside.has(item) || key === 'app' || key === 'entity' || key === 'host') return undefined;
    inside.add(item);
    if (item instanceof Map) return Object.fromEntries(item);
    return item instanceof Set ? [...item] : item;
  };
  try {
    return JSON.stringify(value, plain) ?? String(value);
  } catch {
    return String(value);
  }
}

function clone(value, known) {
  if (typeof value === 'function') throw new Error('A function cannot be cloned.');
  if (typeof value !== 'object' || value === null) return value;
  if (known.has(value)) return known.get(value);
  const keep = (copy) => (known.set(value, copy), copy);
  if (Array.isArray(value)) {
    const copy = keep([]);
    for (const item of value) copy.push(clone(item, known));
    return copy;
  }
  if (value instanceof Date) return keep(new Date(value));
  if (value instanceof Map) {
    const copy = keep(new Map());
    for (const [key, item] of value) copy.set(clone(key, known), clone(item, known));
    return copy;
  }
  if (value instanceof Set) {
    const copy = keep(new Set());
    for (const item of value) copy.add(clone(item, known));
    return copy;
  }
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer) return keep(value.slice());
  const copy = keep({});
  for (const [key, item] of Object.entries(value)) copy[key] = clone(item, known);
  return copy;
}
