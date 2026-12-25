// The editor and the game read the same defaults. The Rust server has them in `scene.rs`.
const boolean = (v) => typeof v === 'boolean';

const FIELDS = {
  authority: ['server', (v) => v === 'server' || v === 'owner'],
  behaviour: ['', (v) => typeof v === 'string'],
  movement: ['', (v) => typeof v === 'string'],
  syncPosition: [true, boolean],
  syncRotation: [true, boolean],
  syncScale: [false, boolean],
  viewDistance: [0, Number.isFinite],
};

/** The settings of a Network Object component, with defaults for what is left out. */
export function networkSettings(data = {}) {
  const values = {};
  for (const [key, [fallback, valid]] of Object.entries(FIELDS)) {
    const value = data[key] === undefined ? fallback : data[key];
    if (!valid(value)) throw new TypeError(`Invalid network-object.${key}`);
    values[key] = value;
  }
  return values;
}
