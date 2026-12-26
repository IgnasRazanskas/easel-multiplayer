/**
 * The packets between a game and its server. The Rust side is `packet.rs` of the crate `easel-net`,
 * and `protocol-vectors.json` next to it has packets that both must read and write the same.
 *
 * The first byte is the kind of the packet, which also says how it travels: `MESSAGE` and `PACKED`
 * arrive, and in order. The others may get lost, because a newer one follows soon.
 */
export const PROTOCOL_VERSION = 3;
export const MESSAGE = 1;
export const TRANSFORMS = 2;
export const QUICK = 3;
/** How a predicted character was at a step, and what a player held down. Only the crates read them. */
export const ANSWER = 4;
export const INPUTS = 5;
/** Many messages at once, compressed. Only servers send them. */
export const PACKED = 6;

/** Small enough to not be split up on the way. */
const MAX_PACKET = 1150;
/** Bytes that a `PACKED` can become. A small one could say that it has gigabytes in it. */
const MAX_UNPACKED = 16 * 1024 * 1024;

const POSITION = 1;
const ROTATION = 2;
const SCALE = 4;
const TELEPORT = 8;
/** The rotation is only around the Y axis. */
const UPRIGHT = 16;
/** Metres, about half a millimetre. */
export const PRECISION = 1 / 2048;
/** Numbers count exactly up to twice this. */
const MOST_STEPS = 2 ** 52;
/** Steps of a part of a rotation, on each side of zero. What leans less than half of one stands upright. */
const TURN_STEPS = 16383;
const LEAN = 0.00002;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** @param {object} message - Anything that can be JSON. */
export function encodeMessage(message, kind = MESSAGE) {
  const text = encoder.encode(JSON.stringify(message));
  const packet = new Uint8Array(text.length + 1);
  packet[0] = kind;
  packet.set(text, 1);
  return packet;
}

/**
 * Packs where objects are, into as many packets as that takes. `rounding.rs` says why it is rounded.
 * @param {number} [precision] - How exactly, in metres.
 */
export function encodeTransforms(time, transforms, precision = PRECISION) {
  const digits = Math.min(21, Math.max(-10, Math.ceil(-Math.log2(precision))));
  const packets = [];
  let previous = 0;
  for (const transform of transforms) {
    const packet = packets.at(-1);
    const bytes = writeTransform(transform, packet ? previous : 0, digits);
    previous = transform.id;
    if (packet && packet.length + bytes.length <= MAX_PACKET) packet.push(...bytes);
    else packets.push([...headerOf(time, digits), ...writeTransform(transform, 0, digits)]);
  }
  return packets.map((packet) => Uint8Array.from(packet));
}

function headerOf(time, digits) {
  const view = new DataView(new ArrayBuffer(10));
  view.setUint8(0, TRANSFORMS);
  view.setFloat64(1, time, true);
  view.setInt8(9, digits);
  return new Uint8Array(view.buffer);
}

function writeTransform({ id, position, rotation, scale, teleport }, previous, digits) {
  const bytes = [];
  writeNumber(bytes, id - previous);
  const isPlace = position?.every(Number.isFinite) ?? false;
  const turned = rotation && writeRotation(rotation);
  bytes.push(
    (isPlace ? POSITION : 0) |
      (rotation ? ROTATION : 0) |
      (scale ? SCALE : 0) |
      (teleport ? TELEPORT : 0) |
      (turned?.length === 2 ? UPRIGHT : 0),
  );
  for (const value of isPlace ? position : []) {
    const steps = round(value * 2 ** digits);
    writeNumber(bytes, Math.min(MOST_STEPS, Math.max(-MOST_STEPS, steps)));
  }
  if (turned) bytes.push(...turned);
  if (scale) bytes.push(...new Uint8Array(Float32Array.from(scale).buffer));
  return bytes;
}

/** Like in Rust: half a step goes away from zero. */
const round = (value) => Math.sign(value) * Math.round(Math.abs(value));

/** A whole number, seven bits in each byte. The lowest bit is the sign. */
function writeNumber(bytes, value) {
  let rest = value < 0 ? -value * 2 - 1 : value * 2;
  while (rest >= 0x80) {
    bytes.push((rest % 0x80) + 0x80);
    rest = Math.floor(rest / 0x80);
  }
  bytes.push(rest);
}

/** Two bytes if it is only around the Y axis, and six otherwise. See `Turned` in `rounding.rs`. */
function writeRotation(rotation) {
  const size = Math.hypot(...rotation);
  const parts = size > 0.0001 ? rotation.map((part) => part / size) : [0, 0, 0, 1];
  const [x, y, z, w] = parts;
  if (Math.abs(x) < LEAN && Math.abs(z) < LEAN) {
    const steps = round((Math.atan2(y, w) / Math.PI) * 65536);
    return [steps & 0xff, (steps >> 8) & 0xff];
  }
  const sizes = parts.map(Math.abs);
  const largest = sizes.indexOf(Math.max(...sizes));
  const sign = Math.sign(parts[largest]);
  let bits = largest;
  for (const [i, part] of parts.entries()) {
    if (i === largest) continue;
    const steps = round(part * sign * Math.SQRT2 * TURN_STEPS);
    bits = bits * 0x8000 + Math.min(TURN_STEPS, Math.max(-TURN_STEPS, steps)) + TURN_STEPS;
  }
  return Array.from({ length: 6 }, (_, i) => Math.floor(bits / 0x100 ** i) % 0x100);
}

function readRotation(view, at, isUpright) {
  if (isUpright) {
    const half = (view.getInt16(at, true) * Math.PI) / 65536;
    return [0, Math.sin(half), 0, Math.cos(half)];
  }
  let bits = view.getUint32(at, true) + view.getUint16(at + 4, true) * 0x100000000;
  const largest = Math.floor(bits / 0x8000 ** 3) & 3;
  const parts = [0, 0, 0, 0];
  let rest = 1;
  for (const i of [3, 2, 1, 0]) {
    if (i === largest) continue;
    parts[i] = ((bits % 0x8000) - TURN_STEPS) / TURN_STEPS / Math.SQRT2;
    rest -= parts[i] ** 2;
    bits = Math.floor(bits / 0x8000);
  }
  parts[largest] = Math.sqrt(Math.max(0, rest));
  return parts;
}

/**
 * Reads a packet: `{ message }`, `{ packed }` for {@link unpackMessages}, `{ time, transforms }`, or the
 * number of the object that an `answer` or `inputs` are about. Throws if it is damaged.
 * @param {ArrayBuffer | Uint8Array} data
 */
export function decodePacket(data) {
  const packet = data instanceof Uint8Array ? data : new Uint8Array(data);
  if (packet[0] === MESSAGE || packet[0] === QUICK)
    return { message: JSON.parse(decoder.decode(packet.subarray(1))) };
  if (packet[0] === PACKED) return { packed: packet.subarray(1) };
  const view = new DataView(packet.buffer, packet.byteOffset, packet.byteLength);
  if (packet[0] === ANSWER) return { answer: view.getUint32(1, true) };
  if (packet[0] === INPUTS) return { inputs: view.getUint32(1, true) };
  if (packet[0] !== TRANSFORMS) throw new Error(`Unknown packet ${packet[0]}`);
  const time = view.getFloat64(1, true);
  const step = 2 ** -view.getInt8(9);
  let at = 10;
  const readNumber = () => {
    let value = 0;
    for (let place = 1; ; place *= 0x80) {
      const byte = view.getUint8(at++);
      value += (byte % 0x80) * place;
      if (byte < 0x80) return value % 2 ? -(value + 1) / 2 : value / 2;
    }
  };
  const readThree = (read) => [read(), read(), read()];
  const transforms = [];
  let id = 0;
  while (at < view.byteLength) {
    id += readNumber();
    const flags = view.getUint8(at++);
    const transform = { id };
    if (flags & POSITION) transform.position = readThree(() => readNumber() * step);
    if (flags & ROTATION) {
      const isUpright = (flags & UPRIGHT) !== 0;
      transform.rotation = readRotation(view, at, isUpright);
      at += isUpright ? 2 : 6;
    }
    if (flags & SCALE) transform.scale = readThree(() => view.getFloat32((at += 4) - 4, true));
    if (flags & TELEPORT) transform.teleport = true;
    transforms.push(transform);
  }
  return { time, transforms };
}

// --- What changed inside of a value ----------------------------------------------------------------

const isList = Array.isArray;
const has = (inside, step) =>
  isList(inside)
    ? Number.isInteger(step) && step >= 0 && step < inside.length
    : typeof inside === 'object' && inside !== null && Object.hasOwn(inside, step);

/** Not an assignment, because that means something else for `__proto__`. */
const put = (inside, key, value) =>
  Object.defineProperty(inside, key, {
    ...{ value, writable: true, enumerable: true, configurable: true },
  });

/** Keys are in the order in which servers write them, so that all games have the same one. */
function add(fields, key, value) {
  const later = Object.keys(fields).filter((other) => other > key);
  put(fields, key, value);
  for (const other of later) {
    const kept = fields[other];
    delete fields[other];
    put(fields, other, kept);
  }
}

/**
 * Does the edits of a server to the list or object that they were made for. `changes.rs` makes them, and says
 * what they are. Throws if they were made for another one, and then it is of no use anymore.
 */
export function applyChanges(value, edits) {
  const check = (fits) => {
    if (!fits) throw new Error('The changes do not fit to the value.');
  };
  const find = (path) =>
    path.reduce((inside, step) => (check(has(inside, step)), inside[step]), value);
  for (const [path, ...rest] of edits) {
    if (rest.length > 1) {
      const [at, count, ...items] = rest;
      const list = find(path);
      check(isList(list) && at + count <= list.length);
      // Not as arguments of one `splice`, which takes only so many.
      const others = list.splice(at).slice(count);
      for (const item of [...items, ...others]) list.push(item);
      continue;
    }
    const key = path.at(-1);
    const inside = find(path.slice(0, -1));
    const isThere = has(inside, key);
    check(isThere || (rest.length === 1 && typeof key === 'string' && !isList(inside)));
    if (rest.length === 0) delete inside[key];
    else if (isThere) put(inside, key, rest[0]);
    else add(inside, key, rest[0]);
  }
}

/**
 * The messages in a `PACKED`. The browser unpacks them next to the game, which goes on meanwhile.
 * @param {Uint8Array} packed
 */
export async function unpackMessages(packed) {
  const stream = new Response(packed).body.pipeThrough(new DecompressionStream('deflate'));
  const reader = stream.getReader();
  const parts = new TextDecoder();
  let text = '';
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return JSON.parse(text + parts.decode());
    size += value.length;
    if (size > MAX_UNPACKED) {
      await reader.cancel();
      throw new Error('There is too much in the packet');
    }
    text += parts.decode(value, { stream: true });
  }
}
