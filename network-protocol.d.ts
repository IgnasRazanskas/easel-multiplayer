export const PROTOCOL_VERSION: number;
export const MESSAGE: 1;
export const TRANSFORMS: 2;
export const QUICK: 3;
export const ANSWER: 4;
export const INPUTS: 5;
export const PACKED: 6;

export interface NetworkTransform {
  id: number;
  position?: number[];
  /** A quaternion: x, y, z, w. */
  rotation?: number[];
  scale?: number[];
  /** The object jumped there, so it is not moved smoothly. */
  teleport?: boolean;
}

export interface Packet {
  message?: Record<string, unknown> & { t: string };
  time?: number;
  transforms?: NetworkTransform[];
  /** The number of the predicted character that it is about. */
  answer?: number;
  inputs?: number;
  /** Many messages, for {@link unpackMessages}. */
  packed?: Uint8Array;
}

export function encodeMessage(message: object, kind?: number): Uint8Array<ArrayBuffer>;
/** Metres. */
export const PRECISION: number;
export function encodeTransforms(
  time: number,
  transforms: readonly NetworkTransform[],
  precision?: number,
): Uint8Array<ArrayBuffer>[];
/** Does the edits of a server to the list or object that they were made for. Throws if they do not fit. */
export function applyChanges(value: unknown, edits: unknown): void;
export function decodePacket(data: ArrayBuffer | Uint8Array): Packet;
export function unpackMessages(packed: Uint8Array): Promise<Record<string, unknown>[]>;
