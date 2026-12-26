//! Reads scenes and prefabs completely before anything is built of them, so that nothing can go wrong
//! halfway. The world of a server and the map of predicted movement are built from the same plans.

use crate::files::Files;
use crate::mesh::Geometry;
use crate::packages::ComponentTypes;
use crate::scene::{
    Character, Collider, Joint, MeshRenderer, NetworkObject, Pose, Rigidbody, SceneFile, Shape,
};
use easel_net::math::{Quat, Vec3, NO_ROTATION};
use easel_net::{Result, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// An object of a file.
pub struct Planned {
    pub id: String,
    pub name: String,
    pub pose: Pose,
    pub scale: Vec3,
    pub network: Option<NetworkObject>,
    pub components: HashMap<String, Value>,
    /// Its scripts that are switched on, as [`crate::World::scripts`] gives them.
    pub scripts: Value,
    /// The networked object that it is or that it is in, by its id in the file.
    pub inside: Option<String>,
    pub rigidbody: Option<Rigidbody>,
    pub collider: Option<Collider>,
    pub character: Option<Character>,
    pub joint: Option<Joint>,
    pub geometry: Option<Arc<Geometry>>,
}

impl Planned {
    pub fn pose_at(&self, (position, rotation): (Vec3, Quat)) -> Pose {
        Pose {
            position,
            rotation,
            scale: self.pose.scale,
        }
    }
}

/// What a networked object was made of.
#[derive(Clone, Debug)]
pub enum Source {
    /// Its path.
    Prefab(String),
    /// Its id in the scene.
    Scene(String),
}

/// Keeps what it has read.
pub struct Loader {
    files: Files,
    types: ComponentTypes,
    prefabs: HashMap<String, Arc<SceneFile>>,
    meshes: HashMap<String, Arc<Geometry>>,
    /// The networked objects of the scene by their ids, and prefabs by their paths.
    parts: HashMap<String, Arc<Vec<Planned>>>,
}

impl Loader {
    pub fn new(files: Files, types: ComponentTypes) -> Self {
        Self {
            files,
            types,
            prefabs: HashMap::new(),
            meshes: HashMap::new(),
            parts: HashMap::new(),
        }
    }

    /// One for the same files that reads all of them again.
    pub fn afresh(&self) -> Self {
        Self::new(self.files.clone(), self.types.clone())
    }

    pub fn scene(&self, path: &str) -> Result<SceneFile> {
        SceneFile::load(&self.files, path)
    }

    pub fn prefab(&mut self, path: &str) -> Result<Arc<SceneFile>> {
        if let Some(file) = self.prefabs.get(path) {
            return Ok(file.clone());
        }
        let file = Arc::new(SceneFile::load(&self.files, path)?);
        self.prefabs.insert(path.to_string(), file.clone());
        Ok(file)
    }

    /// The files it wanted and was not given yet. See [`Files::add`].
    pub fn missing(&self) -> Vec<String> {
        self.files.missing()
    }

    pub fn add_file(&mut self, path: &str, bytes: Vec<u8>) {
        self.files.add(path, bytes);
    }

    /// The scenery of a scene: what is not of a networked object. Keeps the others for
    /// [`Loader::parts`].
    pub fn scenery(&mut self, file: &SceneFile) -> Result<Vec<Planned>> {
        let mut scenery = Vec::new();
        let mut objects: HashMap<String, Vec<Planned>> = HashMap::new();
        for part in self.plan(file, None)? {
            match part.inside.clone() {
                Some(id) => objects.entry(id).or_default().push(part),
                None => scenery.push(part),
            }
        }
        let objects = objects.into_iter();
        self.parts
            .extend(objects.map(|(id, parts)| (id, Arc::new(parts))));
        Ok(scenery)
    }

    /// A networked object and then what is in it. Where a prefab is spawned does not matter for how its
    /// parts are to each other, so that is the same to the last bit for everyone.
    pub fn parts(&mut self, source: &Source) -> Result<Arc<Vec<Planned>>> {
        let (Source::Prefab(key) | Source::Scene(key)) = source;
        if let Some(parts) = self.parts.get(key) {
            return Ok(parts.clone());
        }
        let Source::Prefab(path) = source else {
            return Err(format!("The scene has no networked object {key}").into());
        };
        let file = self.prefab(path)?;
        let first = file.enabled().first().map(|object| object.pose());
        let mut root = first.ok_or_else(|| format!("{path} is empty or disabled"))??;
        root.position = [0.0; 3];
        root.rotation = NO_ROTATION;
        let parts = Arc::new(self.plan(&file, Some(root))?);
        if self.missing().is_empty() {
            self.parts.insert(path.clone(), parts.clone());
        }
        Ok(parts)
    }

    /// * `root` - Where to put the first object of a prefab. None for a scene.
    pub fn plan(&mut self, file: &SceneFile, root: Option<Pose>) -> Result<Vec<Planned>> {
        let poses = file.poses(root)?;
        let mut plan: Vec<Planned> = Vec::new();
        let mut roots: HashMap<&str, String> = HashMap::new();
        for object in file.enabled() {
            // Only the root of a prefab is an object of the network.
            let network: Option<NetworkObject> = match (root, plan.is_empty()) {
                (None, _) => object.component("network-object")?,
                (Some(_), true) => Some(object.component("network-object")?.unwrap_or_default()),
                (Some(_), false) => None,
            };
            let inside = if network.is_some() {
                Some(object.id.clone())
            } else {
                let parent = object.parent.as_deref();
                parent.and_then(|id| roots.get(id)).cloned()
            };
            if let Some(root) = &inside {
                roots.insert(&object.id, root.clone());
            }
            let components = if network.is_some() {
                self.types.read(&object.name, &object.components)
            } else {
                if let Some(kind) = self.types.needs_network(&object.components) {
                    eprintln!(
                        "\"{}\" has the component \"{kind}\" but is no Network Object, so the server leaves it out",
                        object.name
                    );
                }
                HashMap::new()
            };
            let scripts = match network {
                Some(_) => scripts_of(file, &object.components),
                None => Value::Null,
            };
            let collider = object.collider()?;
            let geometry = match collider {
                Some(Collider {
                    shape: Shape::ConvexHull | Shape::TriangleMesh,
                    ..
                }) => self.geometry(object.component("mesh-renderer")?),
                _ => None,
            };
            plan.push(Planned {
                id: object.id.clone(),
                name: object.name.clone(),
                pose: poses[&object.id],
                scale: object.pose()?.scale,
                network,
                components,
                scripts,
                inside,
                rigidbody: object.component("rigidbody")?,
                collider,
                character: object.component("character-controller")?,
                joint: object.component("joint")?,
                geometry,
            });
        }
        Ok(plan)
    }

    fn geometry(&mut self, renderer: Option<MeshRenderer>) -> Option<Arc<Geometry>> {
        let mesh = renderer?.mesh;
        if let Some(geometry) = self.meshes.get(&mesh) {
            return Some(geometry.clone());
        }
        match Geometry::load(&self.files, &mesh) {
            Ok(geometry) => {
                let geometry = Arc::new(geometry);
                self.meshes.insert(mesh, geometry.clone());
                Some(geometry)
            }
            Err(error) => {
                eprintln!("{error}");
                None
            }
        }
    }
}

/// The scripts of an object, and the components of packages, whose code can have rules too.
fn scripts_of(file: &SceneFile, components: &[Value]) -> Value {
    let scripts = components.iter().filter_map(|component| {
        let kind = component["type"].as_str().filter(|kind| kind.contains(':'))?;
        if component["enabled"] == false {
            return None;
        }
        let Some(name) = kind.strip_prefix("script:") else {
            return Some(easel_net::json!({ "name": kind, "attributes": component }));
        };
        let fields = file.scripts.get(name).map(|script| &script["attributes"]);
        let attributes = &component["attributes"];
        Some(easel_net::json!({ "name": name, "attributes": attributes, "fields": fields }))
    });
    Value::Array(scripts.collect())
}
