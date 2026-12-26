import { describeProblem, findPrograms, NEEDS_RUST, PLAIN_OUTPUT } from './cargo';
import type { Easel } from './easel';
import { nameOf } from './ready-server';
import { SERVER } from './server-files';

/** The program of a server that Easel made. Projects can rename it, or add others. */
const PROGRAM = 'game-server';

export interface ServerBuild {
  programs: {
    /** Where Cargo made it. */
    path: string;
    /** Its name in the folder of the server, which differs between the systems. */
    name: string;
  }[];
  /** The systems that have a program. */
  systems: string[];
  /** Why other systems have none, in messages for the user. */
  missing: string[];
}

export type Platform = 'windows' | 'macos' | 'linux';

/** A system to build for. Without a triple, the one of this computer. */
interface Target {
  system: string;
  triple?: string;
  env?: Record<string, string>;
}

// With the C library of Microsoft in it, which not every Windows has.
const THIS_WINDOWS: Target = {
  system: 'Windows',
  env: { CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS: '-C target-feature=+crt-static' },
};
// Linked statically with the linker of Rust, so it needs nothing installed and runs on any Linux.
const LINUX: Target = {
  system: 'Linux',
  triple: 'x86_64-unknown-linux-musl',
  env: { CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER: 'rust-lld' },
};
// Links with mingw-w64, which has to be installed.
const WINDOWS: Target = { system: 'Windows', triple: 'x86_64-pc-windows-gnu' };

/** The first is that of this computer, where mistakes in the code show up. */
const TARGETS: Record<Platform, Target[]> = {
  windows: [THIS_WINDOWS, LINUX],
  macos: [{ system: 'macOS' }, LINUX, WINDOWS],
  linux: [{ system: 'Linux' }, WINDOWS],
};

/** Easel only reads files of the project, so Cargo must not put the programs anywhere else. */
const IN_PROJECT = { CARGO_TARGET_DIR: 'target' };

/**
 * Changes the release profile of Cargo: without names of functions, and optimized as one piece. It
 * still optimizes for speed, not for size.
 */
const SMALL_PROGRAM = {
  CARGO_PROFILE_RELEASE_STRIP: 'symbols',
  CARGO_PROFILE_RELEASE_LTO: 'fat',
  CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '1',
};

/** The system that Easel runs on, as the page knows it. */
export function platformOf(platform: string): Platform {
  if (/^win/i.test(platform)) return 'windows';
  return /^mac/i.test(platform) ? 'macos' : 'linux';
}

/** The systems that a server is built for. */
export function systemsOf(platform: Platform): string[] {
  return TARGETS[platform].map(({ system }) => system);
}

/**
 * Makes the finished programs of the server, like `cargo build --release`: one for Windows and one for
 * Linux, and on a Mac one for macOS too. Takes minutes the first time.
 * @param options.features Those of the `Cargo.toml` that the game needs.
 * @param options.minify Makes the programs as small as they get without being slower. Compiles longer.
 * @param options.onSystem Called with each system before it is compiled for.
 * @returns The programs. Rejects with a message for the user if there is none for this computer.
 */
export async function buildServer(
  programs: Pick<Easel['programs'], 'find' | 'run'>,
  platform: Platform,
  options: {
    signal: AbortSignal;
    features: readonly string[];
    minify: boolean;
    /** Whether to build only for this computer. */
    onlyHere?: boolean;
    onSystem: (system: string) => void;
  },
): Promise<ServerBuild> {
  const { signal, features, minify, onlyHere = false, onSystem } = options;
  const [cargo, rustup] = await Promise.all([programs.find('cargo'), programs.find('rustup')]);
  if (!cargo) throw new Error(`The server cannot be built. ${NEEDS_RUST}`);
  const build: ServerBuild = { programs: [], systems: [], missing: [] };

  for (const { system, triple, env } of TARGETS[platform].slice(0, onlyHere ? 1 : undefined)) {
    signal.throwIfAborted();
    onSystem(system);
    // Does nothing if it is installed. If it fails, Cargo says what is missing.
    if (triple && rustup) {
      const args = ['target', 'add', triple];
      await programs.run({ command: rustup, args, folder: SERVER, signal }).catch(() => null);
    }
    // The messages say where the program is, which the settings of Cargo can change.
    const args = ['build', '--release', '--message-format=json-render-diagnostics'];
    if (features.length > 0) args.push('--features', features.join(','));
    const { problem, output, errors } = await programs.run({
      ...{ command: cargo, folder: SERVER, signal },
      args: triple ? [...args, '--target', triple] : args,
      env: { ...PLAIN_OUTPUT, ...IN_PROJECT, ...env, ...(minify ? SMALL_PROGRAM : {}) },
    });
    if (problem !== null) {
      if (!triple) throw new Error(`The server could not be built. ${describeProblem(errors)}`);
      build.missing.push(`No server program for ${system}. ${whyNot(errors, triple)}`);
      continue;
    }
    const found = findPrograms(output);
    const path = found.find((each) => nameOf(each).replace(/\.exe$/i, '') === PROGRAM) ?? found[0];
    if (path === undefined) throw new Error('The server could not be built: it has no program.');
    // Those of macOS and Linux would have the same name.
    const name = system === 'macOS' ? `${nameOf(path)}-macos` : nameOf(path);
    build.programs.push({ path, name });
    build.systems.push(system);
  }
  return build;
}

/** What to do about a system that the server could not be built for. */
function whyNot(errors: string, triple: string): string {
  if (errors.includes('target may not be installed')) {
    return `Install what Rust needs for it with: rustup target add ${triple}`;
  }
  if (errors.includes('x86_64-w64-mingw32-gcc')) {
    return 'It needs mingw-w64. Install it, then build again.';
  }
  return describeProblem(errors);
}
