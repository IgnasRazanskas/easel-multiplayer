import { beforeEach, expect, it, vi } from 'vitest';
import type { RunOptions } from '../editor/easel';
import { prepareMovement } from '../editor/movement';
import {
  BUILT,
  hasMovement,
  isCode,
  MOVEMENT,
  movesItself,
  OWN_READY,
  PAGE_CRATE,
  READY,
  RUST_SERVER,
  withIgnored,
} from '../movement-build.mjs';
import { FakeEasel } from './fake-easel';

const document = (network: object): string =>
  JSON.stringify({ objects: [{ components: [{ type: 'network-object', ...network }] }] });

let fake: FakeEasel;
const sync = vi.fn(() => Promise.resolve({ notes: ['A note.'], args: [] }));
const onBuild = vi.fn();
const build = (): Promise<string[]> => {
  const { signal } = new AbortController();
  return prepareMovement(fake.easel, { sync }, { signal, onBuild });
};

beforeEach(() => {
  vi.clearAllMocks();
  fake = new FakeEasel();
  fake.project.set('public/prefabs/Player.prefab.json', document({ movement: 'easel-net/walk' }));
  fake.project.set(RUST_SERVER, '').set(PAGE_CRATE, '');
  fake.run.mockImplementation(({ command }: RunOptions) => {
    if (command === '/bin/cargo') fake.project.set(BUILT, 'wasm');
    return Promise.resolve({ exitCode: 0, problem: null, output: '', errors: '' });
  });
});

it('knows which objects have a Predicted Movement', () => {
  expect(hasMovement(document({ movement: 'easel-net/walk' }))).toBe(true);
  expect(hasMovement(document({ movement: '' }))).toBe(false);
  expect(hasMovement(document({}))).toBe(false);
  const other = { objects: [{ components: [{ type: 'script:robot', movement: 'walk' }] }] };
  expect(hasMovement(JSON.stringify(other))).toBe(false);
  expect(hasMovement('{ "movement": ')).toBe(false);
});

it('builds the movement for the game, and keeps it out of Git', async () => {
  fake.found.set('rustup', '/bin/rustup');
  fake.project.set('.gitignore', 'node_modules/\n');
  expect(await build()).toEqual(['A note.']);
  expect(sync).toHaveBeenCalledOnce();
  expect(onBuild).toHaveBeenCalledOnce();
  expect(fake.run.mock.calls.map(([{ command, folder }]) => [command, folder])).toEqual([
    ['/bin/rustup', 'server'],
    ['/bin/cargo', 'server'],
  ]);
  expect(fake.project.get(`public/${MOVEMENT}`)).toBe('wasm');
  const ignored = fake.project.get('.gitignore')!;
  expect(ignored).toMatch(/^node_modules\/\n\n# .+\n\/public\/easel-net\/\n$/);
  // Someone may want it in Git.
  fake.project.set('.gitignore', '');
  fake.project.set(`public/${MOVEMENT}`, 'old wasm');
  await build();
  expect(fake.project.get(`public/${MOVEMENT}`)).toBe('wasm');
  expect(fake.project.get('.gitignore')).toBe('');
  expect(withIgnored(ignored)).toBeNull();
});

it('takes the finished one for a game without Rust code', async () => {
  fake.project.delete(RUST_SERVER);
  fake.found.clear();
  fake.own.set(READY, 'ready wasm');
  vi.stubGlobal('fetch', (url: string) =>
    Promise.resolve(new Response(fake.own.get(url.replace('own:', '')))),
  );
  expect(await build()).toEqual([]);
  expect(fake.project.get('.gitignore')).toContain('/public/easel-net/');
  expect(new TextDecoder().decode(fake.project.get(`public/${MOVEMENT}`) as never)).toBe(
    'ready wasm',
  );
  expect(fake.run).not.toHaveBeenCalled();

  // It belongs to the server that was made with it, which wins too.
  fake.own.set(OWN_READY, 'own wasm');
  await build();
  expect(new TextDecoder().decode(fake.project.get(`public/${MOVEMENT}`) as never)).toBe(
    'own wasm',
  );
  vi.unstubAllGlobals();
});

it('finds scripts that move a character, also in packages', async () => {
  fake.project.set('public/prefabs/Player.prefab.json', document({}));
  const code = 'class Runner {\n  predictedUpdate(mover, input, dt) {}\n}';
  expect(movesItself(code)).toBe(true);
  expect(movesItself('// It has no predictedUpdate(\nrun.predictedUpdate(mover);')).toBe(false);
  expect(
    ['a/b.ts', 'b.mjs', 'b.d.ts', 'b.test.ts', 'node_modules/a.js', 'a.json'].filter(isCode),
  ).toEqual(['a/b.ts', 'b.mjs']);
  fake.project.set('src/scripts/other.ts', 'class Other {}');
  await build();
  expect(onBuild).not.toHaveBeenCalled();
  fake.link('robots', { 'src/robot.js': code });
  await build();
  expect(onBuild).toHaveBeenCalledOnce();
});

it('does nothing for a game without one, and does not need Rust for it', async () => {
  fake.project.set('public/prefabs/Player.prefab.json', document({}));
  fake.found.clear();
  expect(await build()).toEqual([]);
  expect(fake.run).not.toHaveBeenCalled();
  expect(onBuild).not.toHaveBeenCalled();
});

it('says what is missing', async () => {
  const run = { exitCode: 101, problem: 'It ended with the code 101.', output: '' };
  fake.run.mockResolvedValue({ ...run, errors: "error[E0463]: can't find crate for `core`" });
  await expect(build()).rejects.toThrow('rustup target add wasm32-unknown-unknown');
  fake.run.mockResolvedValue({ ...run, errors: 'error: a mistake\n --> movement/src/lib.rs:3:1' });
  await expect(build()).rejects.toThrow('error: a mistake\n--> movement/src/lib.rs:3:1');
  fake.found.clear();
  await expect(build()).rejects.toThrow('cannot be built. It needs Rust');
  fake.project.delete(PAGE_CRATE);
  await expect(build()).rejects.toThrow('File ▸ Add Multiplayer Server…');
});
