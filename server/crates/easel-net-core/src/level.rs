use crate::loader::{Loader, Planned};
use crate::world::Place;
use easel_net::math::Vec3;
use easel_net::Result;

/// Scene objects with this tag say where players start.
const SPAWN_POINT: &str = "spawn-point";

/// A scene that was read completely, so that nothing can go wrong once the game is in it.
pub(crate) struct Level {
    pub path: String,
    /// Already has the prefabs and meshes that were read for it.
    pub loader: Loader,
    pub gravity: Vec3,
    pub spawn_points: Vec<Place>,
    pub plan: Vec<Planned>,
}

impl Level {
    pub fn read(mut loader: Loader, path: &str) -> Result<Self> {
        let file = loader.scene(path)?;
        let poses = file.poses(None)?;
        let enabled = file.enabled();
        let starts = enabled.iter().filter(|object| object.tags.iter().any(|tag| tag == SPAWN_POINT));
        let spawn_points = starts.map(|object| {
            let pose = poses[&object.id];
            Place {
                name: object.name.clone(),
                inside: None,
                position: pose.position,
                rotation: pose.rotation,
            }
        });
        let spawn_points = spawn_points.collect();
        let plan = loader.plan(&file, None)?;
        Ok(Self {
            path: path.to_string(),
            loader,
            gravity: file.settings.gravity,
            spawn_points,
            plan,
        })
    }
}
