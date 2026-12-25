/** Prints errors of scripts. One that comes again and again is only counted for a while. */
export class Errors {
  constructor(show: (text: string, error?: unknown) => void, now: () => number);
}
