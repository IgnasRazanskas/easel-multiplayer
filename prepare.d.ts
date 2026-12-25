/** What Easel gives a package before `npm run dev` and `npm run build`, see docs/packages.md of Easel. */
export interface Preparation {
  /** The folder of the project. */
  root: string;
  command: 'serve' | 'build';
  /** The packages of the project, also this one. */
  packages: readonly { name: string; folder: string }[];
  log(message: string): void;
  warn(message: string): void;
}
export function prepare(preparation: Preparation): Promise<void>;
