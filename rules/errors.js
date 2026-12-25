/** What only browsers have, so that a mistake is easy to understand. */
const OF_BROWSERS =
  /^ReferenceError: (window|document|localStorage|sessionStorage|navigator|location|fetch|Image|Audio|requestAnimationFrame|XMLHttpRequest|WebSocket|alert|crypto) is not defined/;
/** Seconds in which the same error is printed once. */
const QUIET = 5;
/** So that what modified games send cannot fill the memory. */
const MAX_ERRORS = 200;

/** Prints errors of scripts. One that comes again and again is only counted for a while. */
export class Errors {
  /** @type {Map<string, { count: number, time: number }>} */
  known = new Map();

  /**
   * @param {(text: string, error?: unknown) => void} show
   * @param {() => number} now - In seconds.
   */
  constructor(show, now) {
    Object.assign(this, { show, now });
  }

  /** @param {string} who - Such as `The script “chair” on “Chair”`. */
  report(who, error) {
    const text = String(error);
    const missing = OF_BROWSERS.exec(text);
    const hint = missing ? ` Only games have “${missing[1]}”, and servers do not.` : '';
    const stack = String(error?.stack ?? '');
    const trace = stack.startsWith(text) ? stack.slice(text.length).trimEnd() : `\n${stack}`;
    this.print(`${who} has an error: ${text}${hint}`, trace.trimEnd(), error);
  }

  print(text, trace = '', error = null) {
    const now = this.now();
    if (this.known.size > MAX_ERRORS) this.known.clear();
    const known = this.known.get(text) ?? { count: 0, time: -Infinity };
    this.known.set(text, known);
    known.count += 1;
    if (now - known.time < QUIET) return;
    const times = known.count > 1 ? ` (${known.count} times)` : '';
    Object.assign(known, { count: 0, time: now });
    this.show(`${text}${times}${trace}`, error);
  }
}

/** For the console of a page, with the error itself, which shows where it was in the script. */
export const showInPage = (text, error) =>
  error ? console.error(text.split('\n', 1)[0], error) : console.error(text);
