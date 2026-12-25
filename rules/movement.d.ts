import type { Errors } from './errors.js';

/** Runs `predictedUpdate` of scripts, on the server and in the game of the player. */
export class Movements {
  constructor(types: Map<string, unknown>, errors: Errors);
  /** For Rust, as JSON. */
  readonly description: string;
  connect(host: object): void;
  ready(name: string, text: string): number;
  step(number: number, state: Float32Array, input: Float32Array): void;
}
