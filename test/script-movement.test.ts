// What scripts can and cannot do in `predictedUpdate`. That it is the same as on a server is in
// `server-rules.test.ts`.
import { Vec3 } from 'playcanvas';
import { beforeEach, expect, it } from 'vitest';
import { NetworkScript, type Mover } from '../index.js';
import { Errors } from '../rules/errors.js';
import { Movements } from '../rules/movement.js';

const tags = (...names: string[]): object[] =>
  names.map((name) => ({ name, tags: { predicted: '' }, kind: 'field' }));

class Glide extends NetworkScript {
  static override scriptName = 'glide';
  static scriptTags = [
    ...tags('height', 'speed', 'isUp'),
    { name: 'open', tags: { server: '' }, kind: 'function', parameters: [] },
    { name: 'color', tags: { synced: '' }, kind: 'field' },
  ];
  static input = { up: false, to: new Vec3() };
  static once = ['up'];
  strength = 1;
  height = 2;
  speed = new Vec3(0, 1, 0);
  isUp = false;
  other = 0;
  color = 'red';

  predictedUpdate(mover: Mover, input: typeof Glide.input, dt: number): void {
    return action(this, mover, input, dt) as void;
  }

  open(): void {}
}
let action: (own: Glide, mover: Mover, input: typeof Glide.input, dt: number) => unknown;

let errors: string[];
let movements: Movements;
const state = (): Float32Array => new Float32Array([2, 0, 1, 0, 0]);
/** Takes one step, and gives the state after it. */
const step = (does: typeof action, input = [0, 0, 0, 0], rate?: number): number[] => {
  action = does;
  const fields = { strength: { type: 'number', default: 1 }, goal: { type: 'entity' } };
  const about = { name: 'glide', attributes: { strength: 3, goal: 'a' }, fields };
  const number = movements.ready('glide', JSON.stringify(about));
  const after = state();
  movements.step(number, after, new Float32Array(input), rate);
  return [...after];
};

beforeEach(() => {
  errors = [];
  const types = new Map([['glide', Glide]]);
  movements = new Movements(
    types,
    new Errors(
      (text) => errors.push(text),
      () => 0,
    ),
  );
  movements.connect({
    walk: (x: number, y: number, z: number) => [x, y / 2, z],
    mover: () => [1, 9.81, 0, 1, 0, 5, 6, 7, 0, 0, 0, 1],
  });
});

it('describes the numbers of a script, and changes them step by step', () => {
  expect(JSON.parse(movements.description)).toEqual([
    {
      name: 'glide',
      state: [
        { name: 'height', value: [2] },
        { name: 'speed', value: [0, 1, 0] },
        { name: 'isUp', value: [0] },
      ],
      input: [
        { name: 'up', value: [0], once: true },
        { name: 'to', value: [0, 0, 0], once: false },
      ],
    },
  ]);
  const after = step(
    (own, mover, input, dt) => {
      expect([input.up, input.to.y, dt, own.strength]).toEqual([true, 4, 1 / 60, 3]);
      expect([mover.isGrounded, mover.position.z]).toEqual([true, 7]);
      own.height += mover.walk(0, 8, 0).y;
      own.speed = new Vec3(1, 2, 3);
      own.isUp = true;
    },
    [1, 0, 4, 0],
  );
  expect(after).toEqual([6, 1, 2, 3, 1]);
  expect(errors).toEqual([]);
});

it.each([
  [undefined, 1 / 60],
  [60, 1 / 60],
  [30, 1 / 30],
])('tells scripts how long a step is, with %s in a second', (rate, seconds) => {
  const [height] = step((own, _mover, _input, dt) => void (own.height = dt), undefined, rate);
  expect(height).toBe(Math.fround(seconds));
  expect(errors).toEqual([]);
});

it.each<[string, typeof action]>([
  ['cannot use this.entity. The mover says where', (own) => own.entity],
  ['cannot use this.app.', (own) => own.app],
  ['cannot use this.other. It could be something else', (own) => (own.other += 1)],
  ['cannot use this.color. A synced field arrives later', (own) => own.color],
  ['cannot use this.goal. It names an object', (own) => (own as unknown as { goal: 0 }).goal],
  ['cannot change this.strength, an attribute', (own) => (own.strength = 2)],
  ['cannot call “open”, because the same step runs several times', (own) => own.open()],
  ['cannot use Math.random', () => Math.random()],
  ['cannot use Math.pow', () => Math.pow(2, 3)],
  ['cannot use setTimeout', () => setTimeout(() => undefined)],
  ['“height” has to be a number, but it became NaN', (own) => (own.height = NaN)],
  ['The walk of a mover needs numbers', (_, mover) => mover.walk(0, NaN, 0)],
  ['cannot be asynchronous', async () => undefined],
])('says what is wrong: %s', (message, does) => {
  const after = step((own, ...args) => {
    own.isUp = true;
    return does(own, ...args);
  });
  expect(after).toEqual([...state()]); // as if the step had not been
  expect(errors).toHaveLength(1);
  expect(errors[0]).toContain('predictedUpdate of the script “glide” has an error: Error: ');
  expect(errors[0]).toContain(message);
  // Only during the step.
  expect(Math.random()).toBeLessThan(1);
});

it('refuses powers, which are not the same everywhere', () => {
  class Bad extends NetworkScript {
    static scriptTags = [];
    predictedUpdate(mover: Mover): void {
      mover.walk(0, this.double(3), 0); // not a ** in a comment
    }
    double(value: number): number {
      return value ** 2;
    }
  }
  const all = new Movements(
    new Map([['bad', Bad]]),
    new Errors(
      (text) => errors.push(text),
      () => 0,
    ),
  );
  expect(all.description).toBe('[]');
  expect(errors[0]).toContain('It cannot use **');
});
