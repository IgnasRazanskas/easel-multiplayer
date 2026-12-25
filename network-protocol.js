/**
 * The packets between a game and its server. The Rust side is `packet.rs` of the crate `easel-net`,
 * and `protocol-vectors.json` next to it has packets that both must read and write the same.
 *
 * The first byte is the kind of the packet, which also says how it travels: `MESSAGE` arrives, and in
 * order. The others may get lost, because a newer one follows soon.
 */
export const PROTOCOL_VERSION = 1;
export const MESSAGE = 1;
export const TRANSFORMS = 2;
export const QUICK = 3;
/** How a predicted character was at a step, and what a player held down. Only the crates read them. */
export const ANSWER = 4;
export const INPUTS = 5;

/** Small enough to not be split up on the way. */
const MAX_PACKET = 1150;
const HEADER = 1 + 8 + 2;

const POSITION = 1;
const ROTATION = 2;
const SCALE = 4;
const TELEPORT = 8;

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

const sizeOf = ({ position, rotation, scale }) =>
  5 + (position ? 12 : 0) + (rotation ? 16 : 0) + (scale ? 12 : 0);

/** Packs where objects are, into as many packets as that takes. */
export function encodeTransforms(time, transforms) {
  const packets = [];
  for (let start = 0; start < transforms.length;) {
    let size = HEADER;
    let end = start;
    while (
      end < transforms.length &&
      (end === start || size + sizeOf(transforms[end]) <= MAX_PACKET)
    )
      size += sizeOf(transforms[end++]);
    packets.push(writeTransforms(time, transforms.slice(start, end), size));
    start = end;
  }
  return packets;
}

function writeTransforms(time, transforms, size) {
  const view = new DataView(new ArrayBuffer(size));
  view.setUint8(0, TRANSFORMS);
  view.setFloat64(1, time, true);
  view.setUint16(9, transforms.length, true);
  let at = HEADER;
  for (const { id, position, rotation, scale, teleport } of transforms) {
    view.setUint32(at, id, true);
    view.setUint8(
      at + 4,
      (position ? POSITION : 0) |
        (rotation ? ROTATION : 0) |
        (scale ? SCALE : 0) |
        (teleport ? TELEPORT : 0),
    );
    at += 5;
    for (const values of [position, rotation, scale]) {
      for (const value of values ?? []) {
        view.setFloat32(at, value, true);
        at += 4;
      }
    }
  }
  return new Uint8Array(view.buffer);
}

/**
 * Reads a packet: `{ message }`, `{ time, transforms }`, or the number of the object that an `answer` or
 * `inputs` are about. Throws if it is damaged.
 * @param {ArrayBuffer | Uint8Array} data
 */
export function decodePacket(data) {
  const packet = data instanceof Uint8Array ? data : new Uint8Array(data);
  if (packet[0] === MESSAGE || packet[0] === QUICK)
    return { message: JSON.parse(decoder.decode(packet.subarray(1))) };
  const view = new DataView(packet.buffer, packet.byteOffset, packet.byteLength);
  if (packet[0] === ANSWER) return { answer: view.getUint32(1, true) };
  if (packet[0] === INPUTS) return { inputs: view.getUint32(1, true) };
  if (packet[0] !== TRANSFORMS) throw new Error(`Unknown packet ${packet[0]}`);
  const time = view.getFloat64(1, true);
  const count = view.getUint16(9, true);
  let at = HEADER;
  const read = (length) =>
    Array.from({ length }, () => {
      const value = view.getFloat32(at, true);
      at += 4;
      return value;
    });
  const transforms = [];
  for (let i = 0; i < count; i++) {
    const id = view.getUint32(at, true);
    const flags = view.getUint8(at + 4);
    at += 5;
    const transform = { id };
    if (flags & POSITION) transform.position = read(3);
    if (flags & ROTATION) transform.rotation = read(4);
    if (flags & SCALE) transform.scale = read(3);
    if (flags & TELEPORT) transform.teleport = true;
    transforms.push(transform);
  }
  return { time, transforms };
}
