import { beforeEach, describe, expect, it, vi } from 'vitest';
import { findProblem } from '../editor/cargo';
import { GameServer } from '../editor/game-server';
import { FakeEasel, FakeProgram } from './fake-easel';

let fake: FakeEasel;
let states: string[];
let output: string;
let server: GameServer;
const sync = vi.fn(() => Promise.resolve({ notes: [] as string[], args: [] as string[] }));

const make = (): GameServer => {
  const text = { write: (more: string) => void (output += more), clear: () => void (output = '') };
  const made: GameServer = new GameServer(fake.easel, { sync }, 'windows', text, () => {
    if (states.at(-1) !== made.state.status) states.push(made.state.status);
  });
  return made;
};
const latest = (): FakeProgram => fake.started.at(-1)!;
const started = (count: number): Promise<void> =>
  vi.waitFor(() => expect(fake.started).toHaveLength(count));

beforeEach(() => {
  fake = new FakeEasel();
  fake.project.set('server/crates/easel-net/Cargo.toml', '');
  states = [];
  output = '';
  server = make();
});

it('runs Cargo until games can connect, and until it is stopped', async () => {
  const starting = server.start();
  await server.start(); // Ignored: it is starting already.
  await starting;
  expect(fake.start).toHaveBeenCalledOnce();
  expect(fake.start.mock.calls[0]![0]).toMatchObject({
    ...{ id: 'server', command: '/bin/cargo', args: ['run'], folder: 'server' },
    env: { CARGO_TERM_COLOR: 'never' },
  });
  expect(server.state.status).toBe('starting');
  latest().print('Compiling\nscenes/Main.scene.json is open ');
  expect(server.state.status).toBe('starting');
  latest().print('on port 7777\n');
  expect(server.state).toEqual({ status: 'running', step: null, port: 7777, problem: null });
  expect(output).toContain('Compiling');

  await server.stop();
  expect(latest().stop).toHaveBeenCalledOnce();
  expect(server.state).toEqual({ status: 'stopped', step: null, port: null, problem: null });
  expect(states).toEqual(['starting', 'running', 'stopped']);
});

it('runs anew on a restart', async () => {
  await server.start();
  latest().print('first is open on port 1');
  const old = latest();
  states = [];
  // As when Play is clicked twice: both wait for the one that runs in the end.
  const restarts = [server.restart(), server.restart()];
  expect([server.state.status, output]).toEqual(['starting', '']);
  await started(2);
  expect(old.isRunning).toBe(false);
  latest().print('second is open on port 2');
  await Promise.all(restarts);
  expect(server.state.port).toBe(2);
  expect(output).toBe('second is open on port 2');
  expect(states).not.toContain('stopped');
});

it('restarts one that ended by itself, and stays stopped if it is stopped meanwhile', async () => {
  await server.start();
  latest().print('     Running `game-server`\nThere is no server.json here.\n');
  latest().end(1);
  expect(server.state).toMatchObject({
    status: 'stopped',
    problem: 'There is no server.json here.',
  });
  const again = server.restart();
  await started(2);
  latest().print('x is open on port 1');
  await again;
  expect(server.state).toMatchObject({ status: 'running', problem: null });

  const restart = server.restart();
  await server.stop();
  await restart;
  expect(server.state).toMatchObject({ status: 'stopped', problem: null });
  expect(latest().isRunning).toBe(false);
});

it('finds the one that runs when the window was loaded again', async () => {
  await server.start();
  latest().print('x is open on port 7777');
  // What it printed first is gone.
  latest().output.splice(0, 1, { text: 'a player joined', isError: false });
  output = '';
  server = make();
  await server.find();
  expect(server.state).toMatchObject({ status: 'running', port: 7777 });
  expect(output).toBe('a player joined');
  await server.stop();
  expect(latest().isRunning).toBe(false);
});

it('gets the code of packages first, and does not start without it', async () => {
  const args = ['--package', 'inventory=/packages/inventory'];
  sync.mockResolvedValueOnce({ notes: ['Someone changed a file.'], args });
  await server.start();
  expect(fake.start.mock.calls[0]![0].args).toEqual(['run', '--', ...args]);
  expect(output).toBe('Someone changed a file.\n');
  await server.stop();
  sync.mockRejectedValueOnce(new Error('It is too old.'));
  await expect(server.start()).rejects.toThrow('It is too old.');
  expect(server.state.status).toBe('stopped');
  expect(fake.started).toHaveLength(1);
});

describe('without Rust code in the project', () => {
  const program = '/packages/easel-net/ready/dist/windows/game-server.exe';
  beforeEach(() => {
    fake.found.clear();
    fake.project.clear();
    fake.project.set('server/server.json', '{}');
    fake.makeReady(
      'windows/game-server.exe',
      'windows-steam/game-server.exe',
      'windows-steam/a.dll',
    );
  });

  it('runs the finished server with the rules of the scripts', async () => {
    fake.rules = ['Chair'];
    const folders = ['--package', 'inventory=/packages/inventory'];
    sync.mockResolvedValueOnce({ notes: ['A note.'], args: folders });
    await server.start();
    expect(server.state).toMatchObject({ status: 'starting', step: 'starting…' });
    const args = ['--with-companion', '--scripts', '/bundles/easel-net.js', ...folders];
    expect(fake.start.mock.calls[0]![0]).toEqual({
      ...{ id: 'server', command: program, folder: 'server', args },
    });
    const { entry, extends: base, without, mode } = fake.bundle.mock.calls[0]![0];
    expect([entry, base, mode]).toEqual(['rules/server.js', 'NetworkScript', 'play']);
    expect(without).toContain('@all');
    latest().print('Cannot read scenes/A.scene.json\nnote: see the docs\n');
    latest().end(1);
    expect(server.state.problem).toBe('Cannot read scenes/A.scene.json');
    await server.start();
    latest().print('It cannot start: Error: x\n    at src/a.ts:3:5\n    at src/b.ts:1:1\n', true);
    latest().end(1);
    expect(server.state.problem).toBe('It cannot start: Error: x (at src/a.ts:3:5)');
  });

  it('takes the one with Steam if the settings have the number of the game', async () => {
    await server.start();
    expect(latest().isRunning).toBe(true);
    expect(fake.start.mock.calls[0]![0]).toMatchObject({
      command: program,
      args: ['--with-companion'],
    });
    await server.stop();
    fake.project.set('server/server.json', '{ "steamApp": 480 }');
    await server.start();
    expect(fake.start.mock.calls[1]![0].command).toBe(program.replace('windows', 'windows-steam'));
    await server.stop();
    fake.project.set('server/server.json', '{');
    await expect(server.start()).rejects.toThrow('Cannot read server/server.json');
  });

  it('downloads it if this computer has none, and tells how far that is', async () => {
    const steps: (string | null)[] = [];
    const released = {
      release: 'https://example.com/v1',
      programs: { windows: { 'game-server.exe': { file: 'a.exe.gz', sha256: 'abc', size: 9 } } },
    };
    fake.own.clear();
    fake.own.set('ready/programs.json', JSON.stringify(released));
    vi.stubGlobal('fetch', (url: string) =>
      Promise.resolve(new Response(fake.own.get(url.replace('own:', '')))),
    );
    fake.download.mockImplementationOnce(({ onProgress }) => {
      onProgress!(0.456);
      steps.push(server.state.step);
      return Promise.resolve('/downloads/1');
    });
    await server.start();
    expect(steps).toEqual(['being downloaded… 46%']);
    expect(fake.download.mock.calls[0]![0].files).toEqual({
      'game-server.exe': { url: 'https://example.com/v1/a.exe.gz', sha256: 'abc', size: 9 },
    });
    expect(fake.start.mock.calls[0]![0].command).toBe('/downloads/1/game-server.exe');
    await server.stop();

    fake.project.set('server/server.json', '{ "steamApp": 480 }');
    await expect(server.start()).rejects.toThrow('has no ready-made server with Steam for Windows');
    vi.unstubAllGlobals();
  });
});

it('has a server in Rust run the rules of scripts too, if it can', async () => {
  fake.rules = ['Chair'];
  await server.start();
  expect(output).toContain('It is older. File ▸ Add Multiplayer Server…');
  expect(fake.start.mock.calls[0]![0].args).toEqual(['run']);
  await server.stop();

  fake.project
    .set('server/crates/easel-net-scripts/Cargo.toml', '')
    .set('server/Cargo.toml', '[features]\nsteam = []\n');
  await server.start();
  expect(output).toContain('“Rules in scripts”');
  expect(fake.start.mock.calls[1]![0].args).toEqual(['run', '--', '--with-companion']);
  await server.stop();

  fake.project.set('server/Cargo.toml', '[features]\nscripts = ["dep:easel-net-scripts"]\n');
  await server.start();
  expect(output).toBe('');
  const args = ['--with-companion', '--scripts', '/bundles/easel-net.js'];
  expect(fake.start.mock.calls[2]![0].args).toEqual([
    'run',
    '--features',
    'scripts',
    '--',
    ...args,
  ]);
});

it('needs Rust', async () => {
  fake.found.clear();
  await expect(server.start()).rejects.toThrow('rustup.rs');
  expect(server.state.status).toBe('stopped');
});

it('finds the line that matters in what Cargo printed', () => {
  const broken = `   Compiling game-server v0.1.0
warning: unused variable
error[E0425]: cannot find value \`x\` in this scope
 --> src/main.rs:12:5
error: could not compile \`game-server\``;
  expect(findProblem(broken)).toBe('error[E0425]: cannot find value `x` in this scope');
  const crashed = `     Running \`target\\debug\\game-server.exe\`
There is no server.json here.
error: process didn't exit successfully: \`target\\debug\\game-server.exe\` (exit code: 1)
`;
  expect(findProblem(crashed)).toBe('There is no server.json here.');
  expect(findProblem('error: linker `link.exe` not found')).toContain('Visual Studio Build Tools');
  const old = `error: failed to select a version for the requirement \`easel-net-core = "^1.1"\``;
  expect(findProblem(old)).toContain('Add Multiplayer Server');
  const link =
    'error: failed to run custom build command for `v8 v158`\npanicked: Failed to create symlink';
  expect(findProblem(link)).toContain('Developer Mode');
  expect(findProblem('')).toBe('It ended by itself.');
});
