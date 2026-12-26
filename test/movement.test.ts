import { expect, it } from 'vitest';
import { MovementCode } from '../movement-code.js';
import {
  buildMovement,
  canBuild,
  readCourse as read,
  readCourseText as readText,
} from './build-movement.js';

const PLAYER = 1;
const CRATE = 2;
const object = (id: number, position: number[], more: object): object => ({
  ...{ id, owner: 0, authority: 'server', position, rotation: [0, 0, 0, 1], scale: [1, 1, 1] },
  ...{ vars: {}, ...more },
});

/** `server/tests/movement.rs` does the same on this system, and writes the places. */
it.runIf(canBuild).each([
  [60, 'places.json'],
  [30, 'places-30.json'],
])(
  'moves characters like the server does, to the last bit, with %i steps a second',
  async (rate, file) => {
    const code = await MovementCode.compile(buildMovement());
    code.addFile('Main.scene.json', read('Main.scene.json'));
    code.addFile('Player.prefab.json', read('Player.prefab.json'));
    const start = (): object => code.start('Main.scene.json', rate);
    expect(start()).toMatchObject({ missing: ['assets/Terrain.mesh.glb'] });
    code.addFile('assets/Terrain.mesh.glb', read('Terrain.mesh.glb'));
    expect(start()).toMatchObject({ missing: [] });
    const player = object(PLAYER, [0, 1.2, 6], { prefab: 'Player.prefab.json' });
    code.ask({ t: 'spawn', object: player });
    code.ask({ t: 'spawn', object: object(CRATE, [0, 0.5, 4], { scene: 'crate' }) });
    const predict = { t: 'predict', object: player, time: 0 };
    expect(code.ask(predict)).toEqual({ differs: false, predicts: true });

    const inputs = JSON.parse(readText('inputs.json')) as [number, object][];
    const places: string[] = [];
    let step = 0;
    for (const [count, input] of inputs) {
      for (let i = 0; i < count; i++) {
        if (step % 3 === 0) {
          const { fround } = Math;
          const x = fround(fround(((step / 3) % 200) * fround(0.05)) - 5);
          code.see(CRATE, step / rate, [Math.abs(x), 0.5, 4], [0, 0, 0, 1]);
        }
        code.advance(PLAYER, input);
        step += 1;
        if (step % rate === 0) {
          const { position, rotation } = code.show(PLAYER, 1, 1, 0)!;
          const view = new DataView(new Float32Array([...position, ...rotation]).buffer);
          const words = Array.from({ length: 7 }, (_, i) => view.getUint32(i * 4, true));
          places.push(words.map((word) => word.toString(16).padStart(8, '0')).join(''));
        }
      }
    }
    const expected = JSON.parse(readText(file)) as string[];
    // The first second that differs says more than a list of all.
    expect(places.findIndex((place, i) => place !== expected[i])).toBe(-1);
    expect(places).toHaveLength(expected.length);
  },
  600_000,
);
