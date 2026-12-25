/** Called by Easel before `npm run dev` and builds, see “Files that are made before a build” in its docs. */
export function prepare(start: {
  root: string;
  command: 'serve' | 'build';
  packages: readonly { name: string; folder: string }[];
  log(message: string): void;
  warn(message: string): void;
}): Promise<{ extends: string; without: string[] } | undefined>;
