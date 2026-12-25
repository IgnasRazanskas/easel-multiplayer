/** Where games load it from, relative to `public/`. */
export const MOVEMENT: string;
/** Keeps it out of Git, relative to the project. */
export const IGNORE_FILE: string;
/** The crate that is built. Servers from before there was predicted movement do not have it. */
export const PAGE_CRATE: string;
/** For `rustup`, in the folder of the server. */
export const ADD_TARGET: readonly string[];
/** For `cargo`, in the folder of the server. */
export const BUILD: readonly string[];
/** What that makes, relative to the project. */
export const BUILT: string;
export const BUILD_ENV: Readonly<Record<string, string>>;
export const OLD_SERVER: string;

/** The {@link IGNORE_FILE} with {@link MOVEMENT} in it. Null if it has that already. */
export function withIgnored(text: string): string | null;
/** Whether a scene or prefab has an object with a Predicted Movement. */
export function hasMovement(json: string): boolean;
/** What is missing, if that is why Cargo failed. */
export function whatIsMissing(errors: string): string | null;
