//! The triangles of meshes, for Convex Hull and Triangle Mesh colliders.

use easel_net::math::Vec3;
use easel_net::Result;
use serde_json::Value;
use std::f32::consts::{PI, TAU};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub vertices: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

const SIDES: u32 = 20;

impl Geometry {
    /// * `mesh` - A path below the public folder, or a built-in mesh such as `builtin:cube`.
    pub fn load(public: &Path, mesh: &str) -> Result<Self> {
        match mesh {
            "builtin:cube" => Ok(cube()),
            "builtin:plane" => Ok(plane()),
            // The sizes that PlayCanvas makes them in.
            "builtin:sphere" => Ok(revolve(&arc(0.0, PI, 0.0))),
            "builtin:cylinder" => Ok(revolve(&[(0.0, 0.5), (0.5, 0.5), (0.5, -0.5), (0.0, -0.5)])),
            "builtin:cone" => Ok(revolve(&[(0.0, 0.5), (0.5, -0.5), (0.0, -0.5)])),
            "builtin:capsule" => {
                let mut outline = arc(0.0, PI / 2.0, 0.5);
                outline.extend(arc(PI / 2.0, PI, -0.5));
                Ok(revolve(&outline))
            }
            _ if mesh.starts_with("builtin:") => {
                Err(format!("{mesh} cannot be a collider on a server").into())
            }
            _ => {
                if mesh.split(['/', '\\']).any(|part| part == "..") {
                    return Err(format!("{mesh} is not below the public folder").into());
                }
                let bytes = std::fs::read(public.join(mesh))
                    .map_err(|error| format!("Cannot read {mesh}: {error}"))?;
                read_glb(&bytes).map_err(|error| format!("{mesh}: {error}").into())
            }
        }
    }
}

fn cube() -> Geometry {
    let vertices = (0..8)
        .map(|i| [0, 1, 2].map(|axis| if i >> axis & 1 == 1 { 0.5 } else { -0.5 }))
        .collect();
    // Two triangles for each side, seen from outside.
    let sides: [[u32; 4]; 6] = [
        [0, 4, 6, 2],
        [1, 3, 7, 5],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 2, 3, 1],
        [4, 5, 7, 6],
    ];
    Geometry {
        vertices,
        triangles: sides
            .iter()
            .flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]])
            .collect(),
    }
}

fn plane() -> Geometry {
    Geometry {
        vertices: vec![
            [-0.5, 0.0, 0.5],
            [0.5, 0.0, 0.5],
            [0.5, 0.0, -0.5],
            [-0.5, 0.0, -0.5],
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }
}

/// Points of a circle of radius 0.5 from the top to the bottom, as radius and height.
fn arc(from: f32, to: f32, center: f32) -> Vec<(f32, f32)> {
    let steps = 8;
    (0..=steps)
        .map(|step| {
            let angle = from + (to - from) * step as f32 / steps as f32;
            // Not quite 0 at the bottom otherwise.
            let radius = if angle >= PI { 0.0 } else { 0.5 * angle.sin() };
            (radius, center + 0.5 * angle.cos())
        })
        .collect()
}

/// Turns an outline, from the top to the bottom, around the Y axis.
fn revolve(outline: &[(f32, f32)]) -> Geometry {
    let mut geometry = Geometry::default();
    for &(radius, height) in outline {
        for side in 0..SIDES {
            let (sin, cos) = (TAU * side as f32 / SIDES as f32).sin_cos();
            geometry.vertices.push([radius * sin, height, radius * cos]);
        }
    }
    for ring in 1..outline.len() as u32 {
        let (above, below) = ((ring - 1) * SIDES, ring * SIDES);
        for side in 0..SIDES {
            let next = (side + 1) % SIDES;
            // At a tip, the points of a ring are the same, so one of the triangles is a line.
            if outline[ring as usize].0 > 0.0 {
                geometry
                    .triangles
                    .push([above + side, below + side, below + next]);
            }
            if outline[ring as usize - 1].0 > 0.0 {
                geometry
                    .triangles
                    .push([above + side, below + next, above + next]);
            }
        }
    }
    geometry
}

/// Reads the triangles of a binary glTF file, as Easel writes its `.mesh.glb` files.
fn read_glb(bytes: &[u8]) -> Result<Geometry> {
    if bytes.get(..4) != Some(b"glTF".as_slice()) {
        return Err("It is not a binary glTF file".into());
    }
    let mut description = None;
    let mut data: &[u8] = &[];
    let mut at = 12;
    while let Some(size) = read_u32(bytes, at) {
        let kind = read_u32(bytes, at + 4).ok_or("The file is cut off")?;
        let chunk = bytes
            .get(at + 8..at + 8 + size as usize)
            .ok_or("The file is cut off")?;
        match kind {
            0x4E4F_534A => description = Some(serde_json::from_slice::<Value>(chunk)?),
            0x004E_4942 => data = chunk,
            _ => {}
        }
        at += 8 + size as usize;
    }
    let gltf = description.ok_or("It has no description")?;
    let mut geometry = Geometry::default();
    for mesh in list(&gltf["meshes"]) {
        for primitive in list(&mesh["primitives"]) {
            if primitive["mode"].as_u64().unwrap_or(4) != 4 {
                continue; // lines or points
            }
            let first = geometry.vertices.len() as u32;
            let positions = &primitive["attributes"]["POSITION"];
            let vertices = read_vertices(&gltf, data, positions)?;
            let corners = match primitive["indices"].as_u64() {
                Some(_) => read_indices(&gltf, data, &primitive["indices"])?,
                None => (0..vertices.len() as u32).collect(),
            };
            if corners.iter().any(|&corner| corner as usize >= vertices.len()) {
                return Err("A triangle has a corner that does not exist".into());
            }
            geometry.vertices.extend(vertices);
            geometry.triangles.extend(
                corners
                    .chunks_exact(3)
                    .map(|c| [first + c[0], first + c[1], first + c[2]]),
            );
        }
    }
    Ok(geometry)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// The values of a list in the file: the bytes, what they are, where they start, how far apart they
/// are, and how many there are.
struct Accessor<'a> {
    data: &'a [u8],
    component: u64,
    start: usize,
    stride: usize,
    count: usize,
}

fn accessor<'a>(gltf: &Value, data: &'a [u8], index: &Value, parts: usize) -> Result<Accessor<'a>> {
    let index = index.as_u64().ok_or("A mesh has no positions")? as usize;
    let accessor = &gltf["accessors"][index];
    let view = accessor["bufferView"].as_u64().ok_or("A mesh has no data")? as usize;
    let view = &gltf["bufferViews"][view];
    let number = |value: &Value| value.as_u64().unwrap_or(0) as usize;
    let component = accessor["componentType"].as_u64().unwrap_or(0);
    let size = match component {
        5121 => 1,
        5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(format!("Values of type {component} are not supported").into()),
    };
    let stride = match number(&view["byteStride"]) {
        0 => size * parts,
        stride => stride,
    };
    Ok(Accessor {
        data,
        component,
        start: number(&view["byteOffset"]) + number(&accessor["byteOffset"]),
        stride,
        count: number(&accessor["count"]),
    })
}

fn read_vertices(gltf: &Value, data: &[u8], index: &Value) -> Result<Vec<Vec3>> {
    let list = accessor(gltf, data, index, 3)?;
    if list.component != 5126 {
        return Err("Positions have to be 32-bit floats".into());
    }
    let mut vertices = Vec::new();
    for i in 0..list.count {
        let mut vertex = [0.0; 3];
        for (axis, value) in vertex.iter_mut().enumerate() {
            let bits = read_u32(list.data, list.start + i * list.stride + axis * 4)
                .ok_or("The file is cut off")?;
            *value = f32::from_bits(bits);
        }
        vertices.push(vertex);
    }
    Ok(vertices)
}

fn read_indices(gltf: &Value, data: &[u8], index: &Value) -> Result<Vec<u32>> {
    let list = accessor(gltf, data, index, 1)?;
    let mut indices = Vec::new();
    for i in 0..list.count {
        let at = list.start + i * list.stride;
        let value = match list.component {
            5121 => list.data.get(at).map(|&byte| u32::from(byte)),
            5123 => list
                .data
                .get(at..at + 2)
                .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]]))),
            _ => read_u32(list.data, at),
        };
        indices.push(value.ok_or("The file is cut off")?);
    }
    Ok(indices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use easel_net::json;

    #[test]
    fn makes_closed_built_in_meshes() {
        for (name, height) in [("cube", 0.5), ("sphere", 0.5), ("cone", 0.5), ("capsule", 1.0)] {
            let geometry = Geometry::load(Path::new("."), &format!("builtin:{name}")).unwrap();
            let top = geometry.vertices.iter().fold(0.0_f32, |top, v| top.max(v[1]));
            assert!((top - height).abs() < 0.0001, "{name} is {top} high");
            let count = geometry.vertices.len() as u32;
            assert!(geometry.triangles.iter().flatten().all(|&i| i < count));
        }
        assert!(Geometry::load(Path::new("."), "builtin:torus").is_err());
    }

    #[test]
    fn reads_the_triangles_of_a_glb() {
        let mut data = Vec::new();
        for value in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            data.extend(value.to_le_bytes());
        }
        for index in [0_u16, 1, 2, 0] {
            data.extend(index.to_le_bytes());
        }
        let description = json!({
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 6 }
            ],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }]
        });
        let mut text = description.to_string().into_bytes();
        while text.len() % 4 != 0 {
            text.push(b' ');
        }
        let mut file = b"glTF".to_vec();
        file.extend([2, 0, 0, 0, 0, 0, 0, 0]);
        for (kind, chunk) in [(0x4E4F_534A_u32, &text), (0x004E_4942, &data)] {
            file.extend((chunk.len() as u32).to_le_bytes());
            file.extend(kind.to_le_bytes());
            file.extend(chunk);
        }
        let geometry = read_glb(&file).unwrap();
        assert_eq!(geometry.vertices[1], [1.0, 0.0, 0.0]);
        assert_eq!(geometry.triangles, [[0, 1, 2]]);
        assert!(read_glb(&file[..file.len() - 10]).is_err());
    }
}
