/** Without Rust, tests of movement are left out, but not where all tests have to run. */
export const canBuild: boolean;
/** Builds the WebAssembly as games get it. Takes a minute the first time. */
export function buildMovement(): Uint8Array<ArrayBuffer>;
/** A file of `course/`. */
export function readCourse(name: string): Uint8Array;
export function readCourseText(name: string): string;
