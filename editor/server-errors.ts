/** How long the rest of an error can take to arrive, in milliseconds. */
const WAIT_MS = 50;
/** So that a server that runs for days does not fill the memory. */
const MAX_KNOWN = 200;

/** Finds the errors in what a server prints, which comes in pieces: one line each, and then its stack. */
export class ServerErrors {
  private text = '';
  private known = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | undefined;

  /** @param onError Called once for each error, also if it is printed again and again. */
  constructor(private readonly onError: (error: string) => void) {}

  /** @param text What it printed as an error. */
  add(text: string): void {
    this.text += text;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.read(), WAIT_MS);
  }

  /** Forgets everything, for a server that starts. */
  clear(): void {
    clearTimeout(this.timer);
    this.text = '';
    this.known.clear();
  }

  private read(): void {
    const errors = this.text.split(/\r?\n(?!\s)/).map((error) => error.trimEnd());
    this.text = '';
    for (const error of errors.filter(Boolean)) {
      // How often it happened is no news.
      const text = error.replace(/ \(\d+ times\)$/m, '');
      if (this.known.has(text)) continue;
      if (this.known.size >= MAX_KNOWN) this.known.clear();
      this.known.add(text);
      this.onError(text);
    }
  }
}
