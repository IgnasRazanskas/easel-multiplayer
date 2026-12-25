import { beforeEach, expect, it, vi } from 'vitest';
import { findProblem } from '../editor/cargo';
import { GameServer } from '../editor/game-server';
import { FakeEasel, FakeProgram } from './fake-easel';

let fake: FakeEasel;
let states: string[];
let output: string;
let server: GameServer;

const make = (): GameServer => {
  const text = { write: (more: string) => void (output += more), clear: () => void (output = '') };
  const made: GameServer = new GameServer(fake.easel, text, () => {
    if (states.at(-1) !== made.state.status) states.push(made.state.status);
  });
  return made;
};
const latest = (): FakeProgram => fake.started.at(-1)!;
const started = (count: number): Promise<void> =>
  vi.waitFor(() => expect(fake.started).toHaveLength(count));

beforeEach(() => {
  fake = new FakeEasel();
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
  expect(server.state).toEqual({ status: 'running', port: 7777, problem: null });
  expect(output).toContain('Compiling');

  await server.stop();
  expect(latest().stop).toHaveBeenCalledOnce();
  expect(server.state).toEqual({ status: 'stopped', port: null, problem: null });
  expect(states).toEqual(['starting', 'running', 'stopped']);
});

it('runs anew on a restart, but only if it was started', async () => {
  await server.restart();
  expect(fake.start).not.toHaveBeenCalled();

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
  expect(findProblem('')).toBe('It ended by itself.');
});
