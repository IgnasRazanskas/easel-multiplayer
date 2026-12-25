import type { DownloadFile, Easel } from './easel';
import { readOwn } from './server-files';

/** The systems that the finished server is made for. */
export type System = 'windows' | 'linux';

/** Which files there are for each system, and where they were published. See `ready/README.md`. */
const LIST = 'ready/programs.json';
/** Those that were made on this computer, which only people who work on this package have. */
const OWN = 'ready/dist';
const PROGRAM = /^game-server(?:\.exe)?$/;

interface Released {
  /** The address of all files, without a slash at its end. */
  release: string;
  programs: Record<string, Record<string, Omit<DownloadFile, 'url'> & { file: string }>>;
}

export interface ReadyOptions {
  /** Whether players can join over Steam. The program needs the library of Steam then. */
  withSteam: boolean;
  signal?: AbortSignal;
  /** Called with how much of it is there while it is downloaded, from 0 to 1. */
  onProgress?: (part: number) => void;
}

export interface ReadyServer {
  /** The full path of the program. */
  program: string;
  /** The full paths of all files that it needs, also of the program. */
  files: string[];
}

/**
 * The finished server, which runs any game that has its rules in scripts. It is downloaded once.
 * Rejects with a message for the user if there is none.
 */
export async function findReadyServer(
  easel: Pick<Easel, 'package' | 'packages' | 'programs'>,
  system: System,
  { withSteam, signal, onProgress }: ReadyOptions,
): Promise<ReadyServer> {
  const { package: own, packages, programs } = easel;
  const key = withSteam ? `${system}-steam` : system;
  const made = await packages.list(own.name, `${OWN}/${key}`).catch(() => []);
  if (made.length > 0) return serverOf(made.map(({ path }) => own.file(path)));

  const { release, programs: released } = JSON.parse(await readOwn(easel, LIST)) as Released;
  const wanted = released[key];
  if (!wanted) {
    const what = `${withSteam ? 'server with Steam' : 'server'} for ${titleOf(system)}`;
    throw new Error(`This version of ${own.title} has no ready-made ${what}.`);
  }
  const files = Object.entries(wanted).map(([name, { file, sha256, size }]) => {
    const download: DownloadFile = { url: `${release}/${file}`, sha256, size };
    return [name, download] as const;
  });
  const folder = await programs.download({
    files: Object.fromEntries(files),
    ...(signal && { signal }),
    ...(onProgress && { onProgress }),
  });
  return serverOf(files.map(([name]) => `${folder}/${name}`));
}

export function titleOf(system: System): string {
  return system === 'windows' ? 'Windows' : 'Linux';
}

/** The last part of a path. */
export function nameOf(path: string): string {
  return path.split(/[\\/]/).at(-1)!;
}

function serverOf(files: string[]): ReadyServer {
  const program = files.find((path) => PROGRAM.test(nameOf(path)));
  if (program === undefined) throw new Error('The ready-made server has no program.');
  return { program, files };
}
