const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** Calls the crate `easel-net-page`, which says what each of these does. */
export class MovementCode {
  static async compile(bytes) {
    const { instance } = await WebAssembly.instantiate(bytes);
    return new MovementCode(instance.exports);
  }

  constructor(exports) {
    this.exports = exports;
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
