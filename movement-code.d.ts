export interface Shown {
  position: [number, number, number];
  rotation: [number, number, number, number];
}

/** The WebAssembly of predicted movement. Everything can throw, and nothing works after that. */
export class MovementCode {
  /** @param bytes What Cargo made of the crate `easel-net-page`. */
  static compile(bytes: BufferSource): Promise<MovementCode>;
  /**
   * Reads a scene, and forgets everything before it.
   * @param tickRate Steps per second, as many as its server takes. Throws if the code cannot do that.
   * @returns The files that it needs before it can.
   */
  start(scene: string, tickRate: number): { missing: string[] };
  /** Asks for something in JSON: `Request` of the crate says what there is. */
  ask(request: { t: string } & Record<string, unknown>): Record<string, unknown>;
  /** @param bytes Empty if there is no such file. */
  addFile(path: string, bytes: Uint8Array): void;
  /** @returns Metres that it moved a predicted character. Null if the packet says nothing about one. */
  receive(packet: Uint8Array): number | null;
  advance(id: number, input: unknown): void;
  /** The packet with what the player held down. Null if there is nothing to send. */
  inputs(id: number): Uint8Array<ArrayBuffer> | null;
  show(
    id: number,
    alpha: number,
    dt: number,
    other: number,
  ): (Shown & { isGrounded: boolean }) | null;
  shownTime(id: number, alpha: number): number;
  path(id: number, time: number): Shown | null;
  see(id: number, time: number, position: readonly number[], rotation: readonly number[]): void;
  carry(
    id: number,
    position: readonly number[],
    rotation: readonly number[],
    time: number,
    shown: number,
    dt: number,
  ): Shown | null;
  pushes(): { id: number; velocity: [number, number, number]; force: number }[];
}
