/** Tells the user what to do without Rust. */
export const NEEDS_RUST = 'It needs Rust. Install it from rustup.rs, then try again.';

/** What is said on systems that have no finished server. */
export const NOT_READY =
  'There is no ready-made server for this system. File ▸ Add Multiplayer Server… adds one in Rust, which is compiled on this computer.';

/** So that what Cargo prints is plain text. */
export const PLAIN_OUTPUT = {
  CARGO_TERM_COLOR: 'never',
  CARGO_TERM_PROGRESS_WHEN: 'never',
};

/** The line that most likely says why the server ended by itself. */
export function findProblem(output: string): string {
  // Without them Rust says this, or gets another program of this name, such as the one of Git.
  if (/linker `link\.exe` not found|link: extra operand/.test(output)) {
    return 'Rust needs the C++ tools of Microsoft on Windows. Install "Desktop development with C++" of the Visual Studio Build Tools.';
  }
  // Each crate says which versions of the others it works with.
  if (/failed to select a version for the requirement `easel-/.test(output)) {
    return 'A package needs newer crates of Multiplayer. File ▸ Add Multiplayer Server… updates them.';
  }
  // The library of V8 looks for its files with paths that stay on one drive.
  if (/custom build command for `v8[\s\S]*Failed to create symlink/.test(output)) {
    return 'This server runs scripts, and Rust can only build that for a project on another drive than Rust itself if Windows lets it make links. Turn on Developer Mode in the settings of Windows, then try again.';
  }
  const lines = output.split(/\r?\n/).map((line) => line.trimEnd());
  // Cargo says this last before the server itself starts to print.
  const started = lines.findIndex((line) => /^\s+Running `/.test(line));
  const problem =
    started < 0
      ? lines.find((line) => /^error(\[\w+\])?:/.test(line))
      : lines
          .slice(started + 1)
          .findLast((line) => line && !/^(note:|error: process didn't exit)/.test(line));
  return problem ?? 'It ended by itself.';
}

/** The last thing that a finished server said before it ended by itself. */
export function lastWords(output: string): string {
  const lines = output.split(/\r?\n/).map((line) => line.trim());
  const isPlace = (line: string): boolean => /^at .*:\d+:\d+\)?$/.test(line);
  const last = lines.findLastIndex((line) => line && !line.startsWith('note:') && !isPlace(line));
  if (last < 0) return 'It ended by itself.';
  // Where in the scripts an error was.
  const [place] = lines.slice(last + 1).filter(isPlace);
  return place === undefined ? lines[last]! : `${lines[last]} (${place})`;
}

/** What is wrong, and where in the code if Rust says so. */
export function describeProblem(errors: string): string {
  const problem = findProblem(errors);
  const lines = errors.split(/\r?\n/).map((line) => line.trim());
  const place = lines[lines.indexOf(problem) + 1];
  return place?.startsWith('--> ') ? `${problem}\n${place}` : problem;
}

/** The programs that Cargo made, from its messages: one JSON object in each line. */
export function findPrograms(output: string): string[] {
  const programs: string[] = [];
  for (const line of output.split('\n')) {
    if (!line.startsWith('{')) continue;
    let message: { reason?: unknown; target?: { kind?: unknown }; executable?: unknown };
    try {
      message = JSON.parse(line) as typeof message;
    } catch {
      continue; // printed by something else
    }
    const { reason, target, executable } = message;
    if (reason !== 'compiler-artifact' || !Array.isArray(target?.kind)) continue;
    if (target.kind.includes('bin') && typeof executable === 'string') programs.push(executable);
  }
  return programs;
}
