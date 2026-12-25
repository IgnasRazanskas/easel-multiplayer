//! What a game in a page needs of the map and the movement, to predict its own character. The page calls
//! it through the crate `easel-net-page`, which is WebAssembly, and tests call it as it is.

use crate::files::Files;
use crate::loader::{Loader, Source};
use crate::map::{Map, Place, Tick, Track};
use crate::movement::{Kind, Movements, Settings};
use crate::packages::Packages;
use crate::predictor::{Correction, Predictor};
use easel_net::packet::{decode, encode_inputs};
use easel_net::{ObjectId, Packet, Result, ServerMessage, SpawnData, Value, Vars};
use std::collections::BTreeMap;

pub struct Page {
    loader: Loader,
    movements: Movements,
    map: Option<Map>,
    predictors: BTreeMap<ObjectId, Predictor>,
}

impl Page {
    /// * `packages` - Only their descriptions of components matter here.
    pub fn new(movements: Movements, packages: &Packages) -> Self {
        Self {
            loader: Loader::new(Files::given(), packages.types()),
            movements,
            map: None,
            predictors: BTreeMap::new(),
        }
    }

    /// Gives the contents of a file, or nothing if it does not exist.
    pub fn add_file(&mut self, path: &str, bytes: Vec<u8>) {
        self.loader.add_file(path, bytes);
    }

    /// Reads a scene. Gives the files that it needs first, and is only done if there are none.
    pub fn start(&mut self, scene: &str) -> Result<Vec<String>> {
        let map = Map::new(&mut self.loader, scene);
        let missing = self.loader.missing();
        if missing.is_empty() {
            self.map = Some(map?);
        }
        Ok(missing)
    }

    /// Adds an object as the server described it. Gives the files that it needs first, as above.
    pub fn spawn(&mut self, data: &SpawnData) -> Result<Vec<String>> {
        let map = self.map.as_mut().ok_or("There is no scene yet")?;
        let source = match (&data.prefab, &data.scene) {
            (Some(path), _) => Source::Prefab(path.clone()),
            (None, Some(id)) => Source::Scene(id.clone()),
            (None, None) => return Err("It has neither a prefab nor an id".into()),
        };
        let parts = self.loader.parts(&source);
        let missing = self.loader.missing();
        if !missing.is_empty() {
            return Ok(missing);
        }
        let parts = parts?;
        let first = parts.first().ok_or("It has no parts")?;
        let place = (data.position, data.rotation);
        let movement = first.network.as_ref().map_or("", |own| &own.movement);
        let track = match self.movements.get(movement) {
            Some(Kind::Path(make)) => Track::Path {
                path: make(&Settings(&first.components)),
                start: first.pose_at(place),
                vars: data.vars.clone(),
            },
            _ => Track::seen(place),
        };
        map.add(&mut self.loader, &source, data.id, place, track)?;
        Ok(missing)
    }

    pub fn despawn(&mut self, id: ObjectId) {
        self.stop(id);
        if let Some(map) = &mut self.map {
            map.remove(id);
        }
    }

    /// Begins to predict a character. False if it is none, or nothing says how it moves.
    ///
    /// * `source` - As the server described it.
    /// * `tick` - The step that the server will be at when something that is sent now arrives.
    pub fn predict(&mut self, data: &SpawnData, tick: Tick) -> Result<bool> {
        let source = match (&data.prefab, &data.scene) {
            (Some(path), _) => Source::Prefab(path.clone()),
            (None, id) => Source::Scene(id.clone().unwrap_or_default()),
        };
        let parts = self.loader.parts(&source)?;
        let Some((map, first)) = self.map.as_ref().zip(parts.first()) else {
            return Ok(false);
        };
        let movement = first.network.as_ref().map_or("", |own| &own.movement);
        let Some(Kind::Movement(make)) = self.movements.get(movement) else {
            return Ok(false);
        };
        if !map.is_character(data.id) {
            return Ok(false);
        }
        let place = map
            .last_seen(data.id)
            .unwrap_or((data.position, data.rotation));
        let movement = make(&Settings(&first.components));
        self.predictors
            .insert(data.id, Predictor::new(data.id, movement, tick, place));
        Ok(true)
    }

    /// Ends that, such as when it gets another owner.
    pub fn stop(&mut self, id: ObjectId) {
        self.predictors.remove(&id);
    }

    pub fn set_vars(&mut self, id: ObjectId, vars: Vars) {
        if let Some(map) = &mut self.map {
            map.set_vars(id, vars);
        }
    }

    /// Takes a packet of the server, if it is about where something is. Gives what it corrected.
    pub fn receive(&mut self, packet: &[u8]) -> Option<(ObjectId, Correction)> {
        let map = self.map.as_mut()?;
        match decode::<ServerMessage>(packet).ok()? {
            Packet::Transforms { time, transforms } => {
                for new in transforms {
                    let Some((position, rotation)) = map.last_seen(new.id) else {
                        continue;
                    };
                    let place: Place = (
                        new.position.unwrap_or(position),
                        new.rotation.unwrap_or(rotation),
                    );
                    map.set_seen(new.id, time, place, new.teleport);
                }
                None
            }
            Packet::Answer(answer) => {
                let predictor = self.predictors.get_mut(&answer.id)?;
                Some((answer.id, predictor.receive(map, &answer)?))
            }
            _ => None,
        }
    }

    /// Takes a step of 1/60 of a second with what the player holds down.
    pub fn advance(&mut self, id: ObjectId, input: &Value) {
        if let (Some(map), Some(predictor)) = (&mut self.map, self.predictors.get_mut(&id)) {
            predictor.advance(map, input);
        }
    }

    /// What the server has to get, about twice in three steps or more often.
    pub fn inputs(&self, id: ObjectId) -> Option<Vec<u8>> {
        Some(encode_inputs(&self.predictors.get(&id)?.inputs()?))
    }

    pub fn predictor(&self, id: ObjectId) -> Option<&Predictor> {
        self.predictors.get(&id)
    }

    /// Where to show a character. See [`Predictor::show`].
    pub fn show(&mut self, id: ObjectId, alpha: f32, dt: f32) -> Option<Place> {
        Some(self.predictors.get_mut(&id)?.show(alpha, dt))
    }

    /// Where something is at the step that the game shows of its own character.
    pub fn place(&self, id: ObjectId, tick: Tick) -> Option<Place> {
        self.map.as_ref()?.place(id, tick)
    }
}
