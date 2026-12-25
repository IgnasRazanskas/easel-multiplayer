//! The little vector math that a server needs, on plain arrays, as they are in scene files.

/// x, y, z.
pub type Vec3 = [f32; 3];
/// A rotation: x, y, z, w.
pub type Quat = [f32; 4];

pub const NO_ROTATION: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Multiplies the components with each other.
pub fn mul(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

pub fn scale(a: Vec3, factor: f32) -> Vec3 {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

pub fn distance(a: Vec3, b: Vec3) -> f32 {
    length(sub(a, b))
}

/// The same direction with length 1, or zero for a zero vector.
pub fn normalize(a: Vec3) -> Vec3 {
    let size = length(a);
    if size > 0.0 {
        scale(a, 1.0 / size)
    } else {
        [0.0; 3]
    }
}

/// The rotation `b`, followed by `a`.
pub fn turn(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by + ay * bw + az * bx - ax * bz,
        aw * bz + az * bw + ax * by - ay * bx,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// The rotation back.
pub fn inverse(a: Quat) -> Quat {
    [-a[0], -a[1], -a[2], a[3]]
}

/// Turns a vector.
pub fn rotate(rotation: Quat, v: Vec3) -> Vec3 {
    let axis = [rotation[0], rotation[1], rotation[2]];
    let t = scale(cross(axis, v), 2.0);
    add(add(v, scale(t, rotation[3])), cross(axis, t))
}

/// Of an angle in radians. Unlike `f32::sin_cos`, which asks the system, it gives the same bits on every
/// computer and in the page.
pub fn sin_cos(radians: f32) -> (f32, f32) {
    libm::sincosf(radians)
}

/// Euler angles in degrees, as scene files and PlayCanvas have them.
pub fn from_euler(degrees: Vec3) -> Quat {
    let half = |angle: f32| sin_cos(angle.to_radians() * 0.5);
    let (sx, cx) = half(degrees[0]);
    let (sy, cy) = half(degrees[1]);
    let (sz, cz) = half(degrees[2]);
    [
        sx * cy * cz - cx * sy * sz,
        cx * sy * cz + sx * cy * sz,
        cx * cy * sz - sx * sy * cz,
        cx * cy * cz + sx * sy * sz,
    ]
}

/// A rotation around the Y axis, for characters.
pub fn from_yaw(radians: f32) -> Quat {
    let (sin, cos) = sin_cos(radians * 0.5);
    [0.0, sin, 0.0, cos]
}

/// A rotation of length 1. None for one that has no direction, such as what a broken game sends.
pub fn normalize_rotation(a: Quat) -> Option<Quat> {
    let size = a.iter().map(|v| v * v).sum::<f32>().sqrt();
    (size.is_finite() && size > 0.0001).then(|| a.map(|v| v / size))
}

pub fn is_finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}
