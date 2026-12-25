import { Color, Curve, CurveSet, Vec2, Vec3, Vec4 } from 'playcanvas';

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
