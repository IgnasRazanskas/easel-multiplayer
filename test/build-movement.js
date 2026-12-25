// Not TypeScript, as this repository has no types of Node.
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { delimiter, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ADD_TARGET, BUILD, BUILD_ENV, findMovement } from '../movement-build.js';

const server = fileURLToPath(new URL('../server', import.meta.url));
// Where rustup puts Cargo, as not every terminal knows it.
const PATH = [process.env.PATH, join(homedir(), '.cargo/bin')].join(delimiter);

function run(command, args) {
  const env = { ...process.env, PATH, Path: PATH, ...BUILD_ENV };
  return spawnSync(command, args, { cwd: server, env, encoding: 'utf8', maxBuffer: 1e8 });
}

export const canBuild = !!process.env.CI || run('cargo', ['--version']).status === 0;

export function buildMovement() {
  run('rustup', ADD_TARGET);
  const { stdout, stderr } = run('cargo', BUILD);
  const file = findMovement(stdout);
  if (!file) throw new Error(stderr);
  return new Uint8Array(readFileSync(file));
}

export const readCourse = (name) => readFileSync(new URL(`./course/${name}`, import.meta.url));
export const readCourseText = (name) => readCourse(name).toString();
