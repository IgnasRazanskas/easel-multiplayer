/** Where games load it from, relative to the project. */
export const MOVEMENT: string;
/** Keeps it out of Git: its path and contents. */
export const MOVEMENT_IGNORE: readonly [path: string, contents: string];
/** The crate that is built. Servers from before there was predicted movement do not have it. */
export const PAGE_CRATE: string;
/** For `rustup`, in the folder of the server. */
export const ADD_TARGET: readonly string[];
/** For `cargo`, in the folder of the server. */
export const BUILD: readonly string[];
export const BUILD_ENV: Readonly<Record<string, string>>;
export const OLD_SERVER: string;

/** Whether a scene or prefab has an object with a Predicted Movement. */
export function hasMovement(json: string): boolean;
/** The file that Cargo made, from its messages: one JSON object in each line. */
export function findMovement(output: string): string | undefined;
/** What is missing, if that is why Cargo failed. */
export function whatIsMissing(errors: string): string | null;
