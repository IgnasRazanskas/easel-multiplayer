/**
 * `Math.sin` and others may give another last digit in each browser and version, and one is enough for a
 * predicted step to end elsewhere than on the server. These only add, multiply, divide and take square
 * roots, which are the same everywhere. They are exact to about 15 digits.
 */
const { PI, abs, round, sqrt } = Math;
const HALF = PI / 2;
/** Pi / 2 in two parts, so that taking away many of them stays exact. */
const HALF_A = 1.5707963267341256;
const HALF_B = 6.077100506506192e-11;
/** The same for the logarithm of 2. */
const LN2 = 0.6931471805599453;
const LN2_A = 0.6931471803691238;
const LN2_B = 1.9082149292705877e-10;

/** The sum of a series, whose numbers begin with the last. */
const series = (x, numbers) => numbers.reduce((sum, number) => sum * x + number, 0);
const SIN = [
  ...[-1 / 1307674368000, 1 / 6227020800, -1 / 39916800, 1 / 362880, -1 / 5040, 1 / 120, -1 / 6],
];
const COS = [
  ...[1 / 20922789888000, -1 / 87178291200, 1 / 479001600, -1 / 3628800, 1 / 40320, -1 / 720],
  ...[1 / 24, -1 / 2, 1],
];

/** The sine of an angle and some quarters of a turn. */
function turned(x, quarters) {
  if (!Number.isFinite(x)) return NaN;
  const count = round(x / HALF);
  const rest = x - count * HALF_A - count * HALF_B;
  const quarter = (((count + quarters) % 4) + 4) % 4;
  const square = rest * rest;
  const value =
    quarter % 2 === 0 ? rest + rest * square * series(square, SIN) : series(square, COS);
  return quarter < 2 ? value : -value;
}
const sin = (x) => turned(x, 0);
const cos = (x) => turned(x, 1);

/** Halves the angle until the series is short. */
function atan(x) {
  if (Number.isNaN(x)) return NaN;
  if (abs(x) > 1) return (x > 0 ? HALF : -HALF) - atan(1 / x);
  let y = x / (1 + sqrt(1 + x * x));
  y /= 1 + sqrt(1 + y * y);
  const square = y * y;
  let sum = 0;
  for (let k = 23; k > 0; k -= 2) sum = 1 / k - square * sum;
  return 4 * y * sum;
}

function atan2(y, x) {
  if (x === 0 && y === 0) return 0;
  if (abs(x) < abs(y)) return (y > 0 ? HALF : -HALF) - atan(x / y);
  if (x > 0) return atan(y / x);
  return y >= 0 ? atan(y / x) + PI : atan(y / x) - PI;
}
const asin = (x) => atan2(x, sqrt((1 - x) * (1 + x)));

function exp(x) {
  if (x > 709.7) return Infinity;
  if (x < -745) return 0;
  const count = round(x / LN2);
  const rest = x - count * LN2_A - count * LN2_B;
  let sum = 1;
  for (let k = 16; k > 0; k--) sum = 1 + (sum * rest) / k;
  for (let k = abs(count); k > 0; k--) sum *= count < 0 ? 0.5 : 2;
  return sum;
}

function log(x) {
  if (!(x > 0)) return x === 0 ? -Infinity : NaN;
  if (x === Infinity) return x;
  let count = 0;
  for (; x > 1.4142135623730951; count++) x /= 2;
  for (; x < 0.7071067811865476; count--) x *= 2;
  const s = (x - 1) / (x + 1);
  const square = s * s;
  let sum = 0;
  for (let k = 27; k > 0; k -= 2) sum = 1 / k + square * sum;
  return 2 * s * sum + count * LN2_B + count * LN2_A;
}

export const SAME = {
  ...{ sin, cos, tan: (x) => sin(x) / cos(x), atan, atan2, asin, acos: (x) => HALF - asin(x) },
  ...{ exp, log, log2: (x) => log(x) / log(2), log10: (x) => log(x) / log(10) },
  hypot: (...values) => sqrt(values.reduce((sum, value) => sum + value * value, 0)),
};

const never =
  (what, instead = '') =>
  () => {
    throw new Error(
      `predictedUpdate cannot use ${what}, which is not the same in the game and on the server.${instead}`,
    );
  };
/** What to write for `Math.pow` and `**`, which turn into each other when a game is built. */
export const NO_POWER = ' Multiply instead, or use Math.exp(y * Math.log(x)).';

const NEVER = [
  ...['sinh', 'cosh', 'tanh', 'asinh', 'acosh', 'atanh', 'expm1', 'log1p', 'cbrt'].map((name) => [
    ...[Math, name, never(`Math.${name}`)],
  ]),
  [Math, 'pow', never('Math.pow', NO_POWER)],
  [Math, 'random', never('Math.random', ' Keep a number that changes in a field with @predicted.')],
  [Date, 'now', never('Date.now', ' Count the time in a field with @predicted.')],
  ...['setTimeout', 'setInterval'].map((name) => [globalThis, name, never(name)]),
];
const swaps = [...Object.entries(SAME).map(([name, value]) => [Math, name, value]), ...NEVER];

/** Runs a predicted step, during which math is the same as on every other computer. */
export function same(action) {
  const own = swaps.map(([target, name]) => target[name]);
  for (const [target, name, value] of swaps) target[name] = value;
  try {
    return action();
  } finally {
    swaps.forEach(([target, name], index) => {
      target[name] = own[index];
    });
  }
}
