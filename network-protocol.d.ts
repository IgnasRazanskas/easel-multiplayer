export const PROTOCOL_VERSION: number;
export const MESSAGE: 1;
export const TRANSFORMS: 2;
export const QUICK: 3;

export interface NetworkTransform {
  id: number;
  position?: number[];
  /** A quaternion: x, y, z, w. */
  rotation?: number[];
  scale?: number[];
  /** The object jumped there, so it is not moved smoothly. */
  teleport?: boolean;
}

export type Packet =
  | { message: Record<string, unknown> & { t: string }; time?: undefined; transforms?: undefined }
  | { message?: undefined; time: number; transforms: NetworkTransform[] };

export function encodeMessage(message: object, kind?: number): Uint8Array<ArrayBuffer>;
export function encodeTransforms(
  time: number,
  transforms: readonly NetworkTransform[],
): Uint8Array<ArrayBuffer>[];
export function decodePacket(data: ArrayBuffer | Uint8Array): Packet;
