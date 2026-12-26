//! What a game in a page needs of the map and the movement, to predict its own character. The page calls
//! it through the crate `easel-net-page`, which is WebAssembly, and tests call it as it is.

use crate::files::Files;
use crate::kinds::{Kinds, Made, ScriptedSteps};
use crate::loader::{Loader, Source};
use crate::map::{Map, Place, Push, Tick, Track};
use crate::movement::Movements;
use crate::packages::Packages;
use crate::predictor::{Correction, Predictor};
use crate::rate::TickRate;
use easel_net::packet::{decode, encode_inputs};
use easel_net::{ObjectId, Packet, Result, ServerMessage, SpawnData, Value, Vars};
use std::collections::BTreeMap;
use std::rc::Rc;

pub struct Page {
    loader: Loader,
    kinds: Kinds,
    map: Option<Map>,
    predictors: BTreeMap<ObjectId, Predictor>,
}

impl Page {
    /// * `packages` - Only their descriptions of components matter here.
    pub fn new(movements: Movements, packages: &Packages) -> Self {
        Self {
            loader: Loader::new(Files::given(), packages.types()),
            kinds: Kinds::new(movements),
            map: None,
            predictors: BTreeMap::new(),
        }
    }

    /// Adds the scripts of the game that say how something moves, as `rules/movement.js` describes them.
    pub fn add_scripts(&mut self, described: &str, steps: Rc<dyn ScriptedSteps>) -> Result<()> {
        self.kinds.add_scripts(described, steps)
    }

    /// Gives the contents of a file, or nothing if it does not exist.
    pub fn add_file(&mut self, path: &str, bytes: Vec<u8>) {
        self.loader.add_file(path, bytes);
    }

    /// Reads a scene. Gives the files that it needs first, and is only done if there are none.
    ///
    /// * `rate` - That of the server, or of the game itself without one.
    pub fn start(&mut self, scene: &str, rate: TickRate) -> Result<Vec<String>> {
        let map = Map::new(&mut self.loader, scene, rate);
        let missing = self.loader.missing();
        if missing.is_empty() {
            self.map = Some(map?);
            self.predictors.clear();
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
        let track = match self.kinds.make(first) {
            Some(Made::Path(path)) => Track::Path {
                path,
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
    /// * `time` - Of the server when something that is sent now arrives, in seconds.
    pub fn predict(&mut self, data: &SpawnData, time: f64) -> Result<bool> {
        let source = match (&data.prefab, &data.scene) {
            (Some(path), _) => Source::Prefab(path.clone()),
            (None, id) => Source::Scene(id.clone().unwrap_or_default()),
        };
        let parts = self.loader.parts(&source)?;
        let Some((map, first)) = self.map.as_ref().zip(parts.first()) else {
            return Ok(false);
        };
        let Some(Made::Movement(movement)) = self.kinds.make(first) else {
            return Ok(false);
        };
        if !map.is_character(data.id) {
            return Ok(false);
        }
        let place = map
            .last_seen(data.id)
            .unwrap_or((data.position, data.rotation));
        let rate = map.rate();
        let tick = (time / rate.seconds(1)).max(0.0) as Tick;
        let is_alone = data.predicted.is_none();
        self.predictors.insert(
            data.id,
            Predictor::new(data.id, movement, tick, place, is_alone, rate),
        );
        Ok(true)
    }

    /// Is another one if the code, the scenery or the tick rate is, so that nothing could be predicted right. The server
    /// says its own in [`SpawnData::predicted`].
    pub fn code(&self) -> String {
        code_of(&self.kinds, self.map.as_ref())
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

    /// Takes a step with what the player holds down.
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

    /// See [`Predictor::set_script_state`].
    pub fn set_script_state(&mut self, id: ObjectId, numbers: &[f32]) {
        if let Some(predictor) = self.predictors.get_mut(&id) {
            predictor.set_script_state(numbers);
        }
    }

    /// Where to show a character. See [`Predictor::show`].
    ///
    /// * `other` - The time at which the game shows the objects of others.
    pub fn show(&mut self, id: ObjectId, alpha: f32, dt: f32, other: f64) -> Option<Place> {
        let own = self.predictors.get_mut(&id)?;
        let lag = self.map.as_ref()?.lag(own.ground(), own.time(alpha), other);
        Some(own.show(alpha, dt, lag))
    }

    /// Where an object with a path is at a time in seconds. None for others.
    pub fn path(&self, id: ObjectId, time: f64) -> Option<Place> {
        self.map.as_ref()?.path(id, time)
    }

    /// See [`Map::carry`].
    pub fn carry(
        &mut self,
        id: ObjectId,
        place: Place,
        time: f64,
        shown: f64,
        dt: f32,
    ) -> Option<Place> {
        self.map.as_mut()?.carry(id, place, time, shown, dt)
    }

    /// Says where an object is, in a game without a server.
    pub fn see(&mut self, id: ObjectId, time: f64, place: Place) {
        if let Some(map) = &mut self.map {
            map.set_seen(id, time, place, false);
        }
    }

    /// What characters pushed since the last time, in a game without a server.
    pub fn take_pushes(&mut self) -> Vec<Push> {
        let own = self.predictors.values_mut();
        own.flat_map(Predictor::take_pushes).collect()
    }

    /// Where something is at the step that the game shows of its own character.
    pub fn place(&self, id: ObjectId, tick: Tick) -> Option<Place> {
        self.map.as_ref()?.place(id, tick)
    }
}

/// See [`Page::code`].
pub(crate) fn code_of(kinds: &Kinds, map: Option<&Map>) -> String {
    let (number, rate) = map.map_or((0, 0), |map| (map.number(), map.rate().per_second()));
    format!("{}-{number:016x}-{rate}", kinds.code())
}
