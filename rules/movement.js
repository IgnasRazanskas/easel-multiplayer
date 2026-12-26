import { Quat, Script, Vec3 } from 'playcanvas';
import { attributeOf } from './attributes.js';
import { HALF, marksOf, prepare } from './marks.js';
import { NO_POWER, same } from './same-math.js';

/** Steps per second where nobody says how many. */
const TICK_RATE = 60;
/** Numbers that the fields with `@predicted` and the input of one script can have together. */
export const MAX_NUMBERS = 96;

const NOT_THERE = {
  entity: 'The mover says where the character is, and moves it.',
  app: 'What it needs to know goes into the input, or into fields with @predicted.',
  caller: 'Nobody called it.',
  enabled: 'It only runs while the script is switched on.',
};

/** Whether a class says how a character moves. Only scripts can. */
export const isMovement = (type) =>
  typeof type?.prototype?.predictedUpdate === 'function' && !type.component;

/** How many numbers a value is, or 0 for one that cannot be predicted. */
function sizeOf(value) {
  if (value instanceof Vec3) return 3;
  return typeof value === 'number' || typeof value === 'boolean' ? 1 : 0;
}

const numbersOf = (value) =>
  value instanceof Vec3 ? [value.x, value.y, value.z] : [Number(value)];

/** @param like - A value of the same type. */
function valueOf(like, numbers, at) {
  if (like instanceof Vec3) return new Vec3(numbers[at], numbers[at + 1], numbers[at + 2]);
  return typeof like === 'boolean' ? numbers[at] !== 0 : numbers[at];
}

/** What moves the character, during a step of `predictedUpdate`. */
class Mover {
  #host;

  constructor(host) {
    this.#host = host;
  }

  walk(x, y, z) {
    if (typeof x === 'object') ({ x, y, z } = x);
    check('walk', x, y, z);
    const numbers = this.#host.walk(x, y, z);
    return new Vec3(numbers[0], numbers[1], numbers[2]);
  }

  get isGrounded() {
    return this.#host.mover()[0] !== 0;
  }

  get gravity() {
    return this.#host.mover()[1];
  }

  get up() {
    return valueOf(Vec3.UP, this.#host.mover(), 2);
  }

  get position() {
    return valueOf(Vec3.ZERO, this.#host.mover(), 5);
  }

  get rotation() {
    const numbers = this.#host.mover();
    return new Quat(numbers[8], numbers[9], numbers[10], numbers[11]);
  }

  setRotation(x, y, z, w) {
    if (typeof x === 'object') ({ x, y, z, w } = x);
    check('setRotation', x, y, z, w);
    this.#host.turn(x, y, z, w);
  }

  turnTo(degrees) {
    check('turnTo', degrees);
    this.#host.turnTo((degrees * Math.PI) / 180);
  }

  set pushForce(newton) {
    check('pushForce', newton);
    this.#host.pushForce(newton);
  }
}

function check(what, ...numbers) {
  if (numbers.every(Number.isFinite)) return;
  throw new Error(
    `The ${what} of a mover needs numbers, but got ${numbers.map(String).join(', ')}.`,
  );
}

/**
 * Runs `predictedUpdate` of scripts, on the server and in the game of the player. Rust keeps the numbers, and
 * runs a step again whenever the two disagree, so a step gets all that it can depend on.
 */
export class Movements {
  /** @type {Map<string, object>} What is known of the classes, by the names of their scripts. */
  kinds = new Map();
  /** One for each script with other attributes, as they keep nothing between two steps. */
  made = [];
  numbers = new Map();
  /** @type {Mover | null} */
  mover = null;

  /**
   * @param {Map<string, Function>} types - The classes of scripts with rules, by their names.
   * @param {import('./errors.js').Errors} errors
   */
  constructor(types, errors) {
    Object.assign(this, { types, errors, description: this.describe(types, errors) });
  }

  /** @param host - What moves a character: `walk`, `mover`, `turn`, `turnTo` and `pushForce`. */
  connect(host) {
    this.mover = new Mover(host);
  }

  /** For Rust: the names, and what the numbers are at first. The same text on both sides. */
  describe(types, errors) {
    const names = [...types.keys()].filter((name) => isMovement(types.get(name)));
    const described = names.sort().flatMap((name) => {
      try {
        const { state, input, once } = this.read(name, types.get(name));
        const at = ([key, value]) => ({ name: key, value: numbersOf(value) });
        return {
          name,
          state: state.map(at),
          input: input.map((one) => ({ ...at(one), once: once.includes(one[0]) })),
        };
      } catch (error) {
        errors.report(`predictedUpdate of the script “${name}”`, error);
        return [];
      }
    });
    return JSON.stringify(described);
  }

  read(name, type) {
    prepare(type);
    const args = { app: {}, entity: { script: {} } };
    const sample = new type(args);
    const usual = new Set(Object.keys(new Script(args)));
    const state = marksOf(type).predicted.map((key) => [key, sample[key]]);
    const input = Object.entries(type.input ?? {});
    const once = type.once ?? [];
    for (const [key, value] of [...state, ...input]) {
      if (sizeOf(value) > 0 && numbersOf(value).every(Number.isFinite)) continue;
      const where = state.some(([other]) => other === key)
        ? 'a field with @predicted'
        : 'the input';
      throw new Error(`“${key}” is in ${where}, which can be a number, true or false, or a Vec3.`);
    }
    const count = [...state, ...input].reduce((sum, [, value]) => sum + sizeOf(value), 0);
    if (count > MAX_NUMBERS) {
      throw new Error(`Its input and fields with @predicted are more than ${MAX_NUMBERS} numbers.`);
    }
    const wrong = once.find((key) => !input.some(([other]) => other === key));
    if (wrong !== undefined) throw new Error(`“${wrong}” is in \`once\`, but not in \`input\`.`);
    if (hasPower(type)) {
      throw new Error(
        `It cannot use **, which is not the same in the game and on the server.${NO_POWER}`,
      );
    }
    const others = Object.keys(sample).filter((key) => !usual.has(key));
    const kind = { type, state, input, once, others };
    this.kinds.set(name, kind);
    return kind;
  }

  /** What a value of the state is, for the rules and the rest of the game. */
  stateOf(name, key, numbers) {
    let at = 0;
    for (const [other, like] of this.kinds.get(name)?.state ?? []) {
      if (other === key) return valueOf(like, numbers, at);
      at += sizeOf(like);
    }
    return undefined;
  }

  /** @param {object} values - The state, by its names. */
  numbersOf(name, values) {
    const { state = [] } = this.kinds.get(name) ?? {};
    return state.flatMap(([key]) => numbersOf(values[key]));
  }

  /** Changes a value of the state in its numbers. */
  putState(name, key, value, numbers) {
    let at = 0;
    for (const [other, like] of this.kinds.get(name)?.state ?? []) {
      if (other === key) {
        write(key, like, value, numbers, at);
        return;
      }
      at += sizeOf(like);
    }
  }

  /**
   * Gives the number of a script with these attributes, for {@link step}.
   * @param {string} text - What the scene has of the script, as JSON.
   */
  ready(name, text) {
    const key = `${name} ${text}`;
    if (!this.numbers.has(key)) {
      const { attributes, fields } = JSON.parse(text);
      this.numbers.set(key, this.made.length);
      this.made.push(this.make(name, attributes ?? {}, fields ?? {}));
    }
    return this.numbers.get(key);
  }

  make(name, attributes, fields) {
    const kind = this.kinds.get(name);
    const { type, state, others } = kind;
    // It has the functions of the script, and only those fields that are the same on both sides.
    const own = Object.create(type.prototype);
    const cannot = (key, why) => {
      const refuse = () => {
        throw new Error(`predictedUpdate cannot use this.${key}. ${why}`);
      };
      Object.defineProperty(own, key, { configurable: true, get: refuse, set: refuse });
    };
    for (const key of others) {
      const isSynced = marksOf(type).synced.includes(key);
      cannot(
        key,
        isSynced
          ? 'A synced field arrives later in games. Mark it with @predicted instead, and rules can still change it.'
          : 'It could be something else in the game than on the server. Mark it with @predicted if it changes, or @attribute if not.',
      );
    }
    for (const [key, why] of Object.entries(NOT_THERE)) cannot(key, why);
    for (const [key, field] of Object.entries(fields)) {
      if (state.some(([other]) => other === key)) continue;
      const value = attributes[key] ?? field.default;
      const refuse = () => {
        throw new Error('Rules and predicted steps only see numbers, texts and the like in it.');
      };
      try {
        const named = { entity: refuse, asset: refuse };
        const got = value === undefined ? undefined : attributeOf(field, value, named);
        Object.defineProperty(own, key, {
          configurable: true,
          get: () => got,
          set: () => {
            throw new Error(
              `predictedUpdate cannot change this.${key}, an attribute. Mark it with @predicted.`,
            );
          },
        });
      } catch {
        cannot(key, 'It names an object or a file, and only the numbers of a script are the same.');
      }
    }
    for (const [key, value] of state) {
      Object.defineProperty(own, key, { configurable: true, writable: true, value });
    }
    own[HALF] = {
      call: (_script, _own, _to, called) => {
        throw new Error(
          `predictedUpdate cannot call “${called}”, because the same step runs several times. Change a field with @predicted, and look at that in update or serverUpdate.`,
        );
      },
    };
    Object.preventExtensions(own);
    return { name, kind, own };
  }

  /**
   * Takes a step. Afterwards, `state` has the numbers for the next one.
   * @param {Float32Array | Float64Array} input
   * @param {number} [rate] - Steps per second. Programs that were made before games could choose do not say it.
   */
  step(number, state, input, rate = TICK_RATE) {
    const { name, kind, own } = this.made[number];
    let at = 0;
    for (const [key, like] of kind.state) {
      own[key] = valueOf(like, state, at);
      at += sizeOf(like);
    }
    const held = {};
    at = 0;
    for (const [key, like] of kind.input) {
      held[key] = valueOf(like, input, at);
      at += sizeOf(like);
    }
    try {
      const result = same(() => own.predictedUpdate(this.mover, held, 1 / rate));
      if (typeof result?.then === 'function') {
        result.then(null, () => undefined);
        throw new Error('It cannot be asynchronous.');
      }
      const next = [...state];
      at = 0;
      for (const [key, like] of kind.state) {
        write(key, like, own[key], next, at);
        at += sizeOf(like);
      }
      state.set(next);
    } catch (error) {
      this.errors.report(`predictedUpdate of the script “${name}”`, error);
    }
  }
}

function write(key, like, value, numbers, at) {
  const isRight = sizeOf(value) === sizeOf(like) && typeof value === typeof like;
  if (!isRight || !numbersOf(value).every(Number.isFinite)) {
    const wanted =
      like instanceof Vec3 ? 'a Vec3' : typeof like === 'boolean' ? 'true or false' : 'a number';
    throw new Error(`“${key}” has to be ${wanted}, but it became ${String(value)}.`);
  }
  numbersOf(value).forEach((one, index) => {
    numbers[at + index] = one;
  });
}

/** Whether the step has a `**`, or a function of the class that it calls. Others are not looked at. */
function hasPower({ prototype }) {
  const names = ['predictedUpdate'];
  for (const name of names) {
    const own = prototype[name];
    if (typeof own !== 'function') continue;
    const code = own.toString().replace(/\/\*[\s\S]*?\*\/|\/\/.*|(['"`]).*?\1/g, '');
    if (code.includes('**')) return true;
    for (const [, called] of code.matchAll(/\bthis\.(\w+)\(/g)) {
      if (!names.includes(called)) names.push(called);
    }
  }
  return false;
}
