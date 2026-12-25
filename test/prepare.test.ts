import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { prepare } from '../prepare.mjs';

let root: string;
const start = (command: 'serve' | 'build') => {
  const log = (): void => undefined;
  return prepare({ root, command, packages: [], log, warn: log });
};
const settings = (text: string): void => writeFileSync(join(root, 'server/server.json'), text);

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'easel-net-'));
  mkdirSync(join(root, 'server'));
});
afterEach(() => rmSync(root, { recursive: true }));

it('leaves the rules out of the build of a game that nobody can play alone', async () => {
  expect(await start('build')).toBeUndefined();
  settings('{}');
  expect(await start('build')).toBeUndefined();
  settings('{ "playAlone": false }');
  expect(await start('serve')).toBeUndefined();
  const { extends: base, without } = (await start('build'))!;
  expect(base).toBe('NetworkScript');
  expect(without).toEqual(expect.arrayContaining(['@server', 'serverUpdate', 'playerJoined']));
  // Players need these.
  for (const name of ['update', '@all', 'predictedUpdate']) expect(without).not.toContain(name);

  settings('{ "playAlone": false');
  await expect(start('build')).rejects.toThrow('Cannot read server/server.json');
});
