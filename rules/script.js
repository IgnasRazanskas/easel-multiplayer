import { Entity, Script } from 'playcanvas';
import { HALF, kindOf, marksOf, nameOf, newProblems, prepare } from './marks.js';
import { hasEntities, pack, unpack } from './values.js';

/** Why a game that is not connected has no rules. */
export const LEFT_OUT = '"playAlone" in server/server.json left the rules out of this build';

/**
 * A script with rules. In games it is a normal script, which shows what the rules decide. The rules run in
 * the server, or in the game of someone who plays alone: see `docs/multiplayer.md`.
 */
export class NetworkScript extends Script {
  /** The player whose call runs now. Null in games, and if another rule called it. */
  caller = null;

  /** The code of a component can be on an entity without scripts, which the engine would ask. */
  get enabled() {
    return this.constructor.component ? this._enabled && this.entity.enabled : super.enabled;
  }

  set enabled(isEnabled) {
    if (this.constructor.component) this._enabled = Boolean(isEnabled);
    else super.enabled = isEnabled;
  }
}

/** What a script is while it runs in a game. */
class GameHalf {
  constructor(network, object, name) {
    Object.assign(this, { network, object, name });
  }

  call(script, own, to, name, args) {
    if (to !== 'server') return own.apply(script, args);
    const packed = args.map((value) => pack(value, idOf));
    if (!this.object.call(`${this.name}.${name}`, packed)) {
      console.warn(`“${name}” of ${this.where} did nothing, because ${this.whyNot}.`);
    }
    return undefined;
  }

  /** Why the rules cannot be called. */
  get whyNot() {
    if (this.object.isFar) return 'it is too far away from this player';
    if (this.network.state !== 'offline') return 'the game is not connected yet';
    if (this.network.rules.isLeftOut) return `${LEFT_OUT}. Connect to a server first`;
    return 'the rules do not know this object. Only a rule can spawn it for everyone';
  }

  get where() {
    return `the ${kindOf(this.name)} “${this.name}” on “${this.object.entity.name}”`;
  }

  /** What the game shows can go wrong without anything else going wrong. */
  try(what, action) {
    try {
      const result = action();
      if (typeof result?.catch === 'function') result.catch((error) => this.report(what, error));
    } catch (error) {
      this.report(what, error);
    }
  }

  report(what, error) {
    console.error(`“${what}” of ${this.where} has an error:`, error);
  }
}

/** The number of an entity. Rules get null for 0: it is gone, too far away, or was never theirs. */
function idOf(value) {
  if (!(value instanceof Entity)) return undefined;
  // One that was destroyed has neither. One of the scene that a rule destroyed is only hidden.
  if (value.network || !value.parent) return value.network?.id ?? 0;
  throw new Error(`“${value.name}” has no Network Object component, so rules do not know it.`);
}

/**
 * Lets a script of a game, or the code of a component, hear of its rules. Before it starts.
 * @returns What tells it the first values of its synced fields. Scripts do that themselves after they started.
 */
export function connectScript(script, object) {
  const type = script.constructor;
  const name = nameOf(type);
  const { synced, predicted, calls } = marksOf(type);
  for (const problem of newProblems(type)) {
    console.error(`The ${kindOf(name)} “${name}”: ${problem}`);
  }
  prepare(type);
  const { network } = object;
  const half = new GameHalf(network, object, name);
  script[HALF] = half;
  const entityOf = (id) => network.find(id);

  for (const key of predicted) showState(half, script, key);
  const fields = new Map();
  for (const key of synced) fields.set(key, syncField(half, script, key, entityOf));
  for (const [key, { to }] of calls) {
    if (to === 'server') continue;
    object.on(`rpc:${name}.${key}`, (args, from) => {
      if (from !== 0) return; // of a modified game, and not of the rules
      half.try(key, () => script[key](...(unpack(args, entityOf) ?? [])));
    });
  }

  const takeAll = () => {
    for (const [key, field] of fields) field.take(object.vars[`${name}.${key}`]);
  };
  object.on('spawn', takeAll);
  takeAll();
  const start = () => {
    for (const field of fields.values()) field.start();
  };
  // Each script has its own `postInitialize`, and forgets to call that of the class it extends.
  const own = script.postInitialize;
  script.postInitialize = () => {
    own?.call(script);
    start();
  };
  return start;
}

/** Lets a game see what it predicts of its own character. */
function showState({ network, object, name, where }, script, key) {
  const first = script[key];
  Object.defineProperty(script, key, {
    ...{ configurable: true, enumerable: true },
    get() {
      const state = network.prediction.stateOf(object, name);
      return (state && network.movements.stateOf(name, key, state)) ?? first;
    },
    set() {
      console.error(
        `Only predictedUpdate and rules can change “${key}” of ${where}. What the player does goes into sendInput.`,
      );
    },
  });
}

/** Makes a field of a script one that only its rules can change. */
function syncField(half, script, key, entityOf) {
  const first = pack(script[key], () => null);
  let value = script[key];
  let packed = first;
  let text = JSON.stringify(first);
  /** Its entities can be there later than the value. */
  let isLoose = false;
  let isStarted = false;
  const read = () => (isLoose ? unpack(packed, entityOf) : value);
  Object.defineProperty(script, key, {
    ...{ configurable: true, enumerable: true, get: read },
    set() {
      console.error(
        `Only rules can change “${key}” of ${half.where}. Do it in a function with @server, or leave out its @synced if every game has its own.`,
      );
    },
  });
  const tell = (old) => {
    const handler = script[`${key}Changed`];
    if (typeof handler === 'function') {
      half.try(`${key}Changed`, () => handler.call(script, read(), old));
    }
  };
  const take = (next = first) => {
    const nextText = JSON.stringify(next);
    if (nextText === text) return;
    const old = read();
    [packed, text, isLoose] = [next, nextText, hasEntities(next)];
    value = unpack(next, entityOf);
    if (isStarted) tell(old);
  };
  half.object.on(`var:${half.name}.${key}`, take);
  const start = () => {
    isStarted = true;
    tell(undefined);
  };
  return { take, start };
}
