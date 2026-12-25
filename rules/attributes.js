import { Color, Curve, CurveSet, Vec2, Vec3, Vec4 } from 'playcanvas';

/** What fields of these types have if nobody says anything, as in Easel. */
const EMPTY = {
  ...{ boolean: false, number: 0, string: '', rgb: [1, 1, 1], rgba: [1, 1, 1, 1], json: {} },
  ...{ vec2: [0, 0], vec3: [0, 0, 0], vec4: [0, 0, 0, 0], curve: { type: 1, keys: [0, 0, 1, 1] } },
};

/**
 * What the fields of a component have, as Easel gives it to the code of the component in games.
 *
 * @param {object[]} fields - As in the file in `components/`, where most things can be left out.
 * @param {object} data - The component in a scene or prefab file.
 */
export function fieldsOf(fields, data, named) {
  const values = fields.map((field) => {
    const name = [field.name, ...(field.was ?? [])].find((one) => data[one] !== undefined);
    const empty = field.array ? [] : (field.options?.[0]?.value ?? field.options?.[0]);
    const value = data[name] ?? field.default ?? empty ?? EMPTY[field.type] ?? null;
    if (field.type !== 'json') return [field.name, attributeOf(field, value, named)];
    const read = (item) => fieldsOf(field.schema ?? [], item, named);
    return [field.name, field.array ? value.map(read) : read(value)];
  });
  return Object.fromEntries(values);
}

/**
 * Makes what a script gets of what a scene file has.
 *
 * @param {object} field - What Easel read about the attribute.
 * @param {{ entity(id: string): unknown, asset(file: string): unknown }} named - Makes what a value names.
 */
export function attributeOf(field, value, named) {
  if (field.array) {
    const one = { ...field, array: false };
    return Array.isArray(value) ? value.map((item) => attributeOf(one, item, named)) : value;
  }
  if (value === null) return null;
  switch (field.type) {
    case 'entity':
      return named.entity(value);
    case 'asset':
      return value ? named.asset(value) : null;
    case 'vec2':
      return new Vec2(...value);
    case 'vec3':
      return new Vec3(...value);
    case 'vec4':
      return new Vec4(...value);
    case 'rgb':
    case 'rgba':
      return new Color(...value);
    case 'curve': {
      const curve = Array.isArray(value.keys?.[0])
        ? new CurveSet(value.keys)
        : new Curve(value.keys);
      curve.type = value.type;
      return curve;
    }
    case 'json':
      return Object.fromEntries(
        field.schema.map((child) => {
          const item = value[child.name] ?? child.default ?? null;
          return [child.name, attributeOf(child, item, named)];
        }),
      );
    default:
      return value;
  }
}
