//! The parts of `*.scene.json` and `*.prefab.json` files that matter to a server. Fields and
//! defaults are those of `physics-settings.js` and `network-settings.js` of the game.

use crate::files::Files;
use easel_net::math::{add, from_euler, mul, rotate, turn, Quat, Vec3, NO_ROTATION};
use easel_net::{Authority, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// A scene or prefab. Parents come before their children, and the first object of a prefab is its
/// root.
#[derive(Clone, Debug, Deserialize)]
pub struct SceneFile {
    #[serde(default)]
    pub settings: SceneSettings,
    /// What Easel read about the attributes of each script, by its name.
    #[serde(default)]
    pub scripts: HashMap<String, Value>,
    pub objects: Vec<SceneObject>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct SceneSettings {
    pub gravity: Vec3,
}

impl Default for SceneSettings {
    fn default() -> Self {
        Self {
            gravity: [0.0, -9.81, 0.0],
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct SceneObject {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    /// As they are in the file, also those that only the game knows, such as scripts.
    #[serde(default)]
    pub components: Vec<Value>,
}

fn yes() -> bool {
    true
}

impl SceneFile {
    pub fn load(files: &Files, path: &str) -> Result<Self> {
        serde_json::from_slice(&files.read(path)?)
            .map_err(|error| format!("{path} is not valid: {error}").into())
    }

    /// Where every object is in the world, by id.
    ///
    /// * `root` - Where to put the first object, instead of where the file has it.
    pub fn poses(&self, root: Option<Pose>) -> Result<HashMap<String, Pose>> {
        let mut poses: HashMap<String, Pose> = HashMap::with_capacity(self.objects.len());
        for (index, object) in self.objects.iter().enumerate() {
            let own = object.pose()?;
            let parent = object.parent.as_ref().and_then(|id| poses.get(id)).copied();
            let pose = match (index, root, parent) {
                (0, Some(root), _) => root,
                (_, _, Some(parent)) => parent.of_child(own),
                _ => own,
            };
            poses.insert(object.id.clone(), pose);
        }
        Ok(poses)
    }

    /// The objects that are switched on, as well as everything they are in.
    pub fn enabled(&self) -> Vec<&SceneObject> {
        let mut off: HashSet<&str> = HashSet::new();
        let mut enabled = Vec::with_capacity(self.objects.len());
        for object in &self.objects {
            let is_inside_off = object.parent.as_deref().is_some_and(|id| off.contains(id));
            if object.enabled && !is_inside_off {
                enabled.push(object);
            } else {
                off.insert(&object.id);
            }
        }
        enabled
    }
}

impl SceneObject {
    fn raw(&self, kind: &str) -> Option<&Value> {
        self.components
            .iter()
            .find(|component| component["type"] == kind)
    }

    /// A component of the object, if it has one that is not disabled.
    pub fn component<T: DeserializeOwned>(&self, kind: &str) -> Result<Option<T>> {
        let Some(component) = self.raw(kind).filter(|c| c["enabled"] != false) else {
            return Ok(None);
        };
        serde_json::from_value(component.clone())
            .map(Some)
            .map_err(|error| format!("The {kind} of \"{}\" is not valid: {error}", self.name).into())
    }

    /// Its collider. A Character Controller has a capsule if there is none.
    pub fn collider(&self) -> Result<Option<Collider>> {
        if self.raw("collider").is_some() {
            return self.component("collider");
        }
        let character = self.component::<Character>("character-controller")?;
        Ok(character.map(|_| Collider {
            shape: Shape::Capsule,
            ..Collider::default()
        }))
    }

    /// The transform relative to its parent.
    pub fn pose(&self) -> Result<Pose> {
        let transform = self.component::<Transform>("transform")?.unwrap_or_default();
        Ok(Pose {
            position: transform.position,
            rotation: from_euler(transform.rotation),
            scale: transform.scale,
        })
    }
}

/// A place in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: NO_ROTATION,
            scale: [1.0; 3],
        }
    }
}

impl Pose {
    /// Where a child is, from what it is relative to this. A parent that is scaled unevenly shears
    /// children that are turned; that is left out.
    fn of_child(self, child: Pose) -> Pose {
        Pose {
            position: add(
                self.position,
                rotate(self.rotation, mul(self.scale, child.position)),
            ),
            rotation: turn(self.rotation, child.rotation),
            scale: mul(self.scale, child.scale),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default)]
struct Transform {
    position: Vec3,
    /// Euler angles in degrees.
    rotation: Vec3,
    scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NetworkObject {
    pub authority: Authority,
    pub behaviour: String,
    /// How its game predicts it: the name of a [`crate::Movement`] or [`crate::Path`]. Empty if not.
    pub movement: String,
    pub sync_position: bool,
    pub sync_rotation: bool,
    pub sync_scale: bool,
    /// Up to how many metres players hear of it. 0 for the `viewDistance` of the game, and less for everywhere.
    pub view_distance: f32,
}

impl Default for NetworkObject {
    fn default() -> Self {
        Self {
            authority: Authority::Server,
            behaviour: String::new(),
            movement: String::new(),
            sync_position: true,
            sync_rotation: true,
            sync_scale: false,
            view_distance: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    Box,
    Sphere,
    Capsule,
    Cylinder,
    Cone,
    ConvexHull,
    TriangleMesh,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default)]
pub struct Collider {
    pub shape: Shape,
    pub size: Vec3,
    pub radius: f32,
    pub height: f32,
    pub offset: Vec3,
    pub friction: f32,
    pub bounciness: f32,
    pub density: f32,
    pub groups: u32,
    pub mask: u32,
    pub trigger: bool,
}

impl Default for Collider {
    fn default() -> Self {
        Self {
            shape: Shape::Box,
            size: [1.0; 3],
            radius: 0.5,
            height: 2.0,
            offset: [0.0; 3],
            friction: 0.5,
            bounciness: 0.0,
            density: 1.0,
            groups: 1,
            mask: 65535,
            trigger: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyType {
    Static,
    Dynamic,
    Kinematic,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rigidbody {
    pub body_type: BodyType,
    pub mass: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    pub lock_position: [bool; 3],
    pub lock_rotation: [bool; 3],
    pub ccd: bool,
}

impl Default for Rigidbody {
    fn default() -> Self {
        Self {
            body_type: BodyType::Dynamic,
            mass: 0.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            lock_position: [false; 3],
            lock_rotation: [false; 3],
            ccd: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JointType {
    Fixed,
    Hinge,
    Slider,
    Ball,
    Spring,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Joint {
    pub joint_type: JointType,
    pub connected_body: Option<String>,
    pub anchor: Vec3,
    pub connected_anchor: Vec3,
    pub axis: Vec3,
    pub rest_length: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub collide: bool,
}

impl Default for Joint {
    fn default() -> Self {
        Self {
            joint_type: JointType::Fixed,
            connected_body: None,
            anchor: [0.0; 3],
            connected_anchor: [0.0; 3],
            axis: [0.0, 1.0, 0.0],
            rest_length: 1.0,
            stiffness: 100.0,
            damping: 5.0,
            collide: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Character {
    pub skin_width: f32,
    pub slide: bool,
    pub max_slope: f32,
    pub slide_slope: f32,
    pub step_height: f32,
    pub step_width: f32,
    pub snap_to_ground: f32,
    pub gravity_scale: f32,
}

impl Default for Character {
    fn default() -> Self {
        Self {
            skin_width: 0.01,
            slide: true,
            max_slope: 45.0,
            slide_slope: 45.0,
            step_height: 0.3,
            step_width: 0.2,
            snap_to_ground: 0.2,
            gravity_scale: 1.0,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct MeshRenderer {
    pub mesh: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use easel_net::json;

    fn scene() -> SceneFile {
        serde_json::from_value(json!({
            "name": "Test",
            "objects": [
                { "id": "a", "name": "A", "parent": null, "components": [
                    { "type": "transform", "position": [1, 0, 0], "rotation": [0, 90, 0], "scale": [2, 2, 2] },
                    { "type": "collider", "enabled": false }
                ] },
                { "id": "b", "name": "B", "parent": "a", "enabled": false, "components": [
                    { "type": "transform", "position": [0, 0, 1] },
                    { "type": "character-controller" },
                    { "type": "network-object", "authority": "owner", "syncScale": true }
                ] },
                { "id": "c", "name": "C", "parent": "b" }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn places_children_in_the_world() {
        let poses = scene().poses(None).unwrap();
        let b = poses["b"];
        assert!((b.position[0] - 3.0).abs() < 0.0001, "{b:?}");
        assert!(b.position[2].abs() < 0.0001, "{b:?}");
        assert_eq!(poses["c"].scale, [2.0; 3]);
        let moved = scene().poses(Some(Pose::default())).unwrap();
        assert_eq!(moved["b"].position, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn reads_components_with_their_defaults() {
        let scene = scene();
        let [a, b, _] = &scene.objects[..] else {
            panic!()
        };
        assert!(a.collider().unwrap().is_none());
        assert_eq!(b.collider().unwrap().unwrap().shape, Shape::Capsule);
        let network = b.component::<NetworkObject>("network-object").unwrap().unwrap();
        assert_eq!(network.authority, Authority::Owner);
        assert!(network.sync_position && network.sync_scale);
        assert_eq!(scene.settings.gravity, [0.0, -9.81, 0.0]);
        let enabled = scene.enabled();
        assert_eq!(enabled.len(), 1, "B is off, and C is in it");
        assert_eq!(enabled[0].id, "a");
    }
}
