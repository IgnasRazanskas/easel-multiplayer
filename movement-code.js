const encoder = new TextEncoder();
const decoder = new TextDecoder();
const OLD = 'The server is of an older version. File ▸ Add Multiplayer Server… updates it.';

/** Calls the crate `easel-net-page`, which says what each of these does. */
export class MovementCode {
  /** @param {import("./rules/movement.js").Movements} [movements] - Those that are written in scripts. */
  static async compile(bytes, movements) {
    const code = new MovementCode();
    const easel = {
      script_ready: (...text) => movements.ready(...code.texts(...text)),
      script_step: (number, state, states, input, inputs, rate) => {
        // Memory that grows during the step is another one afterwards.
        const next = code.floats(state, states).slice();
        movements.step(number, next, code.floats(input, inputs).slice(), rate);
        code.floats(state, states).set(next);
      },
    };
    const { instance } = await WebAssembly.instantiate(bytes, { easel });
    code.exports = instance.exports;
    if (movements?.kinds.size > 0) code.connect(movements);
    return code;
  }

  /** @type {WebAssembly.Exports} */
  exports = {};

  connect(movements) {
    const { exports } = this;
    if (!exports.add_scripts) {
      throw new Error(OLD);
    }
    this.call('add_scripts', ...this.give(encoder.encode(movements.description)));
    movements.connect({
      walk: (x, y, z) => this.floats(exports.mover_walk(x, y, z), 3),
      mover: () => this.floats(exports.mover_about(), 12),
      turn: exports.mover_turn,
      turnTo: exports.mover_turn_to,
      pushForce: exports.mover_push_force,
    });
  }

  /**
   * Reads a scene, and forgets everything before it. Gives the files that it still needs for that.
   * @param {number} tickRate - Steps per second.
   */
  start(scene, tickRate) {
    const answer = this.ask({ t: 'start', scene, tickRate });
    // Those that were made before games could choose do not say it. A game never predicts with other steps.
    if ((answer.tickRate ?? 60) !== tickRate) {
      throw new Error(`It cannot take ${tickRate} steps per second. ${OLD}`);
    }
    return answer;
  }

  ask(request) {
    const size = this.call('ask', ...this.give(encoder.encode(JSON.stringify(request))));
    const answer = JSON.parse(decoder.decode(this.answer(size)));
    if (answer?.error !== undefined) throw new Error(answer.error);
    return answer ?? {};
  }

  addFile(path, bytes) {
    this.call('add_file', ...this.give(encoder.encode(path)), ...this.give(bytes));
  }

  receive(packet) {
    const moved = this.call('receive', ...this.give(packet));
    return moved < 0 ? null : moved;
  }

  advance(id, input) {
    this.call('advance', id, ...this.give(encoder.encode(JSON.stringify(input ?? null))));
  }

  inputs(id) {
    const size = this.call('inputs', id);
    return size === 0 ? null : this.answer(size);
  }

  show(id, alpha, dt, other) {
    if (!this.call('show', id, alpha, dt, other)) return null;
    const numbers = this.numbers(8);
    return { ...placeOf(numbers), isGrounded: numbers[7] === 1 };
  }

  /** What a movement in a script keeps between its steps. */
  state(id) {
    return this.numbers(this.call('state', id));
  }

  setState(id, state) {
    this.call('set_state', id, ...this.give(new Uint8Array(new Float32Array(state).buffer)));
  }

  shownTime(id, alpha) {
    return this.call('shown_time', id, alpha);
  }

  path(id, time) {
    return this.call('path', id, time) ? placeOf(this.numbers(7)) : null;
  }

  see(id, time, position, rotation) {
    this.call('see', id, time, ...position, ...rotation);
  }

  carry(id, position, rotation, time, shown, dt) {
    const isMoved = this.call('carry', id, ...position, ...rotation, time, shown, dt);
    return isMoved ? placeOf(this.numbers(7)) : null;
  }

  pushes() {
    const count = this.call('pushes');
    const numbers = this.numbers(count * 5);
    return Array.from({ length: count }, (_, i) => {
      const [id, x, y, z, force] = numbers.slice(i * 5);
      return { id, velocity: [x, y, z], force };
    });
  }

  // --- Memory ----------------------------------------------------------------------------------

  call(name, ...values) {
    try {
      return this.exports[name](...values);
    } catch (error) {
      // Rust says why before it stops.
      const size = this.exports.problem();
      const text = decoder.decode(this.bytes(this.exports.problem_at(), size));
      throw new Error(text || String(error), { cause: error });
    }
  }

  floats(at, count) {
    return new Float32Array(this.exports.memory.buffer, at >>> 0, count);
  }

  /** For pairs of a place and a size. */
  texts(...places) {
    const [at, size, other, otherSize] = places;
    return [this.bytes(at, size), this.bytes(other, otherSize)].map((bytes) =>
      decoder.decode(bytes),
    );
  }

  /** Never kept, as memory that grows is another one. */
  bytes(at, size) {
    return new Uint8Array(this.exports.memory.buffer, at >>> 0, size);
  }

  give(bytes) {
    const at = this.exports.take(bytes.length);
    this.bytes(at, bytes.length).set(bytes);
    return [at, bytes.length];
  }

  /** A copy, because the next call has another answer there. */
  answer(size) {
    return this.bytes(this.exports.answer(), size).slice();
  }

  numbers(count) {
    return [...new Float32Array(this.answer(count * 4).buffer)];
  }
}

const placeOf = (numbers) => ({ position: numbers.slice(0, 3), rotation: numbers.slice(3, 7) });
