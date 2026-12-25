//! Where things are is sent in whole numbers of small steps. Those take few bytes near the middle of a
//! world and more further out, so that tiny and huge ones work the same way.

use crate::math::{from_yaw, normalize_rotation, Quat, Vec3, NO_ROTATION};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

/// Steps from half a micrometre to a kilometre.
const FINEST: f32 = 21.0;
const COARSEST: f32 = -10.0;
/// JavaScript counts exactly up to twice this.
const MOST_STEPS: f64 = (1_u64 << 52) as f64;
/// Steps of a part of a rotation, on each side of zero.
const TURN_STEPS: f32 = 16383.0;
/// What leans less than this stands upright. It is less than half a step.
const LEAN: f32 = 0.00002;

/// How exactly positions are sent, as a power of two: with 11, in steps of 1/2048 of a metre. Those can
/// be written without another error, in Rust and in JavaScript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Precision(i8);

impl Precision {
    /// Steps of at most so many metres.
    pub fn of(metres: f32) -> Self {
        if metres > 0.0 {
            Self((-libm::log2f(metres)).ceil().clamp(COARSEST, FINEST) as i8)
        } else {
            Self::default()
        }
    }

    /// How large a step is, in metres.
    pub fn metres(self) -> f32 {
        self.step() as f32
    }

    pub(crate) fn from_byte(byte: u8) -> Self {
        Self(byte as i8)
    }

    pub(crate) fn byte(self) -> u8 {
        self.0 as u8
    }

    fn step(self) -> f64 {
        libm::ldexp(1.0, -i32::from(self.0))
    }

    pub(crate) fn steps(self, value: f32) -> i64 {
        let steps = (f64::from(value) / self.step()).round();
        steps.clamp(-MOST_STEPS, MOST_STEPS) as i64
    }

    pub(crate) fn value(self, steps: i64) -> f32 {
        (steps as f64 * self.step()) as f32
    }

    /// A position as others get it.
    pub fn position(self, position: Vec3) -> Vec3 {
        position.map(|value| self.value(self.steps(value)))
    }
}

impl Default for Precision {
    /// About half a millimetre.
    fn default() -> Self {
        Self(11)
    }
}

/// A rotation as others get it, whatever the precision of positions is.
pub fn rotation(rotation: Quat) -> Quat {
    Turned::of(rotation).rotation()
}

/// A rotation, exact to a hundredth of a degree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turned {
    /// Only around the Y axis, as people, trees and doors are: 65536 steps for all around.
    Upright(i16),
    /// The three smaller parts of the quaternion in 15 bits each, and before them which one is missing.
    /// That follows from the others.
    Any(u64),
}

impl Turned {
    pub fn of(rotation: Quat) -> Self {
        let parts = normalize_rotation(rotation).unwrap_or(NO_ROTATION);
        let [x, y, z, w] = parts;
        if x.abs() < LEAN && z.abs() < LEAN {
            let steps = 2.0 * libm::atan2f(y, w) / TAU * 65536.0;
            return Self::Upright(steps.round() as i32 as i16);
        }
        let mut largest = 0;
        for (i, part) in parts.iter().enumerate() {
            if part.abs() > parts[largest].abs() {
                largest = i;
            }
        }
        // The opposite quaternion is the same rotation, so the missing part can always be positive.
        let sign = 1.0_f32.copysign(parts[largest]);
        let mut bits = largest as u64;
        for (_, part) in parts.iter().enumerate().filter(|(i, _)| *i != largest) {
            let steps = (part * sign / FRAC_1_SQRT_2 * TURN_STEPS).round();
            bits = bits << 15 | (steps.clamp(-TURN_STEPS, TURN_STEPS) + TURN_STEPS) as u64;
        }
        Self::Any(bits)
    }

    pub fn rotation(self) -> Quat {
        let mut bits = match self {
            Self::Upright(steps) => return from_yaw(f32::from(steps) * TAU / 65536.0),
            Self::Any(bits) => bits,
        };
        let largest = (bits >> 45 & 3) as usize;
        let mut parts = [0.0; 4];
        let mut rest = 1.0;
        for i in (0..4).rev().filter(|i| *i != largest) {
            parts[i] = ((bits & 0x7fff) as f32 - TURN_STEPS) / TURN_STEPS * FRAC_1_SQRT_2;
            rest -= parts[i] * parts[i];
            bits >>= 15;
        }
        parts[largest] = rest.max(0.0).sqrt();
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{from_euler, inverse, turn};

    fn degrees_between(a: Quat, b: Quat) -> f32 {
        let [x, y, z, _] = turn(a, inverse(b));
        2.0 * (x * x + y * y + z * z).sqrt().asin().to_degrees()
    }

    #[test]
    fn suits_tiny_and_huge_worlds() {
        assert_eq!(Precision::of(0.0005), Precision::default());
        for (metres, place) in [(0.0005, 1234.567), (0.00001, 0.012345), (10.0, -4.2e7)] {
            let precision = Precision::of(metres);
            assert!(precision.metres() <= metres && precision.metres() > metres / 2.0);
            let sent = precision.position([place, 0.0, -place]);
            assert!((sent[0] - place).abs() <= metres / 2.0, "{place} became {sent:?}");
            assert_eq!([sent[1], sent[2]], [0.0, -sent[0]]);
            assert_eq!(precision.position(sent), sent, "a second time changes nothing");
        }
        // Nothing that a setting or a broken game says is a problem.
        assert_eq!(Precision::of(0.0), Precision::default());
        assert_eq!(Precision::of(f32::NAN), Precision::default());
        assert!(Precision::of(f32::MIN_POSITIVE).metres() > 0.0);
        let far = Precision::of(0.0).position([f32::MAX, f32::MIN, f32::INFINITY]);
        assert!(far.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn keeps_rotations_to_a_hundredth_of_a_degree() {
        for i in 0..5000 {
            let angle = i as f32;
            for euler in [[0.0, angle * 0.73, 0.0], [angle * 1.7, angle * 0.9, angle * 2.3]] {
                let exact = from_euler(euler);
                let sent = rotation(exact);
                let off = degrees_between(sent, exact);
                assert!(off < 0.01, "{euler:?} is {off} degrees off");
            }
        }
        assert_eq!(rotation(NO_ROTATION), NO_ROTATION);
        assert_eq!(rotation([0.0; 4]), NO_ROTATION);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(Turned::of([half, 0.0, 0.0, half]).rotation()[1], 0.0);
        assert!(matches!(Turned::of([0.0, half, 0.0, -half]), Turned::Upright(_)));
    }
}
