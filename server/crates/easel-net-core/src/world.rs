use crate::config::Config;
use crate::kinds::{state_of_script, Kinds, Made};
use crate::level::Level;
use crate::loader::{Loader, Planned, Source};
use crate::map::{Map, Tick, Track};
use crate::movement::{words_of, Data, Path};
use crate::page::code_of;
use crate::physics::{Body, BodyParts, Physics, Touch};
use crate::predicted::Predicted;
use crate::rate::TickRate;
use crate::scene::{BodyType, NetworkObject, Pose};
use crate::views::{Thing, View, Views};
use easel_net::changes;
use easel_net::math::{
    add, inverse, is_finite, normalize_rotation, rotate, sub, turn, Quat, Vec3, NO_ROTATION,
};
use easel_net::packet::{Answer, Inputs};
use easel_net::rounding;
use easel_net::{
    Authority, ObjectId, PlayerId, PlayerInfo, Precision, Result, ServerMessage, SpawnData, Transform, Value,
    Vars,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// How often an object that stopped is sent again right after that, in case a packet got lost.
const REPEATS: u32 = 3;
/// Seconds until it is sent once more, for the same reason. It takes twice as long each time.
const REFRESH: f64 = 1.0;
/// It does not take longer than this.
const MAX_REFRESH: f64 = 16.0;
/// Seconds that the game of an owner gets to answer a teleport.
const TELEPORT_TIME: f64 = 1.0;
static NULL: Value = Value::Null;
/// More variables than this are not taken from a player.
const MAX_VARS: usize = 256;

/// What a ray hit. `object` is 0 for scenery.
pub use crate::physics::RayHit;

/// What to spawn, and where:
/// `Spawn::new("prefabs/Crate.prefab.json").at([0.0, 3.0, 0.0]).var("health", 50)`.
#[derive(Clone, Debug)]
pub struct Spawn {
    prefab: String,
    position: Vec3,
    rotation: Option<Quat>,
    owner: PlayerId,
    vars: Vars,
}

impl Spawn {
    /// * `prefab` - Its path below the `public` folder.
    pub fn new(prefab: impl Into<String>) -> Self {
        Self {
            prefab: prefab.into(),
            position: [0.0; 3],
            rotation: None,
            owner: 0,
            vars: Vars::new(),
        }
    }

    pub fn at(mut self, position: Vec3) -> Self {
        self.position = position;
        self
    }

    /// Without it, the prefab is turned as it was saved.
    pub fn facing(mut self, rotation: Quat) -> Self {
        self.rotation = Some(rotation);
        self
    }

    /// It goes away when this player leaves.
    pub fn owned_by(mut self, player: PlayerId) -> Self {
        self.owner = player;
        self
    }

    pub fn var(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.vars.insert(name.into(), value.into());
        self
    }

    /// Makes its variables those of a package.
    pub(crate) fn in_scope(mut self, package: &str) -> Self {
        let vars = std::mem::take(&mut self.vars).into_iter();
        self.vars = vars.map(|(name, value)| (format!("{package}/{name}"), value)).collect();
        self
    }
}

/// Who gets a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    All,
    Except(PlayerId),
    One(PlayerId),
}

impl Audience {
    pub fn has(self, player: PlayerId) -> bool {
        match self {
            Self::All => true,
            Self::Except(other) => player != other,
            Self::One(other) => player == other,
        }
    }
}

/// What a player gets of a message for them.
#[derive(Debug)]
pub enum Hears {
    Everything,
    /// It is about something that is too far away for them.
    Nothing,
    /// In its place, what it is about, which they did not know.
    Of(ServerMessage),
}

/// What game code hears about once the code that caused it is done.
#[derive(Debug)]
pub(crate) enum Event {
    Spawned(ObjectId),
    /// With where it was, and its scale relative to its parent.
    Despawned(ObjectId, Pose),
    OwnerChanged(ObjectId, PlayerId),
    Touched(Touch),
    Rpc {
        id: ObjectId,
        name: String,
        args: Value,
        from: PlayerId,
    },
}

/// What moves an object that games predict.
enum Drive {
    Character(Predicted),
    /// With where it starts.
    Path(Box<dyn Path>, Pose),
}

/// An object of a file that is not networked, such as an empty one that marks where something appears.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// The networked object that it is in and moves with. The rest is relative to that then.
    pub inside: Option<ObjectId>,
    pub position: Vec3,
    pub rotation: Quat,
}

struct Object {
    source: Source,
    /// In the scene or prefab.
    file_id: String,
    name: String,
    /// What the scripts of the same file name in their attributes, by the ids there.
    places: Arc<HashMap<String, Named>>,
    settings: NetworkObject,
    /// Those that packages add, by their types, with all of their fields.
    components: HashMap<String, Value>,
    scripts: Value,
    owner: PlayerId,
    /// In the world. The scale of it is only what the colliders were made with.
    pose: Pose,
    /// Relative to its parent.
    scale: Vec3,
    drive: Option<Drive>,
    body: Option<Body>,
    parts: Vec<Part>,
    vars: Vars,
    /// Variables that were set and not sent yet, each with the value that games have. None if the new one has to
    /// be sent as a whole.
    changes: BTreeMap<String, Option<Value>>,
    /// Variables that the game of the owner set. All others were told, but not that one, so it does not know what
    /// the server has.
    set_by_owner: HashSet<String>,
    /// How many messages there were about what changed.
    change_count: u64,
    input: Value,
    input_seq: u32,
    sent: Option<Sent>,
    /// Where games are told that it is, with the pose that this is about.
    told: Option<((Vec3, Quat), (Vec3, Quat))>,
    /// Whether it was put somewhere at once, which games do not know yet.
    jumped: bool,
    /// The same, for the map of the next step.
    jumps: bool,
    /// Until this time, what its owner says about where it is may be older than a teleport.
    deaf_until: f64,
}

/// A [`Place`] with the id of the networked object in the file.
struct Named {
    name: String,
    inside: Option<String>,
    position: Vec3,
    rotation: Quat,
}

/// The body of a child of a networked object.
struct Part {
    body: Body,
    /// Where it is, relative to the object, if it moves with it.
    follows: Option<(Vec3, Quat)>,
}

struct Sent {
    position: Vec3,
    rotation: Quat,
    scale: Vec3,
    /// How often it was sent since it stopped.
    repeats: u32,
    /// When it is sent again if it does not move.
    next: f64,
}

/// Everything in the game, and what game code changes it with. Players see each change.
///
/// Objects have numbers that are never used again. It is no error to use one that is gone: changes
/// do nothing, and what is asked about it is zero or [`Value::Null`].
pub struct World {
    rate: TickRate,
    loader: Loader,
    scene: String,
    /// What takes its place at the end of this step.
    next: Option<Box<Level>>,
    player_prefab: Option<String>,
    physics: Physics,
    kinds: Kinds,
    /// Only there if something is predicted.
    map: Option<Map>,
    /// Steps that an input can be late.
    late_steps: Tick,
    precision: Precision,
    objects: BTreeMap<ObjectId, Object>,
    players: BTreeMap<PlayerId, PlayerInfo>,
    /// Those whose games still load the scene. They only hear of other players.
    loading: BTreeMap<PlayerId, PlayerInfo>,
    /// Only there with a view distance.
    views: Option<Views>,
    /// The ids of the objects of the scene that are not in the game anymore.
    gone: Vec<String>,
    spawn_points: Vec<Place>,
    next_spawn_point: usize,
    last_id: ObjectId,
    tick: u64,
    outbox: Vec<(Audience, ServerMessage)>,
    /// What was spawned since the messages were taken.
    unannounced: HashSet<ObjectId>,
    pub(crate) events: VecDeque<Event>,
    pub(crate) kicks: Vec<(PlayerId, String)>,
}

impl World {
    pub(crate) fn new(config: &Config, level: Level, kinds: Kinds, rate: TickRate) -> Self {
        Self::after(config, level, kinds, rate, 0)
    }

    /// * `last_id` - The highest number that an object had before.
    fn after(
        config: &Config,
        level: Level,
        kinds: Kinds,
        rate: TickRate,
        last_id: ObjectId,
    ) -> Self {
        let mut world = Self {
            rate,
            loader: level.loader,
            scene: level.path,
            next: None,
            player_prefab: config.player_prefab.clone(),
            physics: Physics::new(level.gravity, rate),
            kinds,
            map: None,
            late_steps: rate.steps(config.late_inputs.clamp(0.0, 1.0)),
            precision: Precision::of(config.precision),
            objects: BTreeMap::new(),
            players: BTreeMap::new(),
            loading: BTreeMap::new(),
            views: Views::new(config.view_distance),
            gone: Vec::new(),
            spawn_points: level.spawn_points,
            next_spawn_point: 0,
            last_id,
            tick: 0,
            outbox: Vec::new(),
            unannounced: HashSet::new(),
            events: VecDeque::new(),
            kicks: Vec::new(),
        };
        world.build(level.plan, 0, &Vars::new(), |id| Source::Scene(id.to_string()));
        world
    }

    // --- The scene -------------------------------------------------------------------------------

    /// Moves all players to another scene, or to the same one from its start, at the end of this step. If it was
    /// called more than once until then, the last scene counts. They stay connected and keep their id, name and
    /// data; everything else is new, also the [`crate::Game`] and the behaviours.
    ///
    /// The scene is read now. If that fails, the game goes on as if nothing had been asked.
    ///
    /// * `path` - Below the `public` folder, such as `scenes/Arena.scene.json`.
    pub fn load_scene(&mut self, path: &str) -> Result<()> {
        self.next = Some(Box::new(Level::read(self.loader.afresh(), path)?));
        Ok(())
    }

    /// Whether another scene is about to take the place of this one.
    pub(crate) fn is_over(&self) -> bool {
        self.next.is_some()
    }

    /// Puts the scene of [`World::load_scene`] in the place of this one, if there is any. Objects get other
    /// numbers than all before, so what is still on its way about those cannot be about new ones. Everyone has
    /// to load it.
    pub(crate) fn start_next(&mut self, config: &Config) {
        let Some(level) = self.next.take() else {
            return;
        };
        let mut world = Self::after(config, *level, self.kinds.clone(), self.rate, self.last_id);
        world.loading = std::mem::take(&mut self.loading);
        world.loading.append(&mut self.players);
        *self = world;
    }

    // --- Time and players ------------------------------------------------------------------------

    /// Seconds since the scene started.
    pub fn time(&self) -> f64 {
        self.tick as f64 * f64::from(self.rate.dt())
    }

    /// Steps per second: `tickRate` in `public/game-settings.json`, for as long as the server runs. Each step
    /// takes the `dt` that functions such as [`crate::Game::tick`] get.
    pub fn tick_rate(&self) -> u32 {
        self.rate.per_second()
    }

    pub(crate) fn rate(&self) -> TickRate {
        self.rate
    }

    /// How exactly games hear where things are.
    pub fn precision(&self) -> Precision {
        self.precision
    }

    /// Path of the scene below the `public` folder.
    pub fn scene(&self) -> &str {
        &self.scene
    }

    /// Those who are in the scene. After a change of the scene, they arrive again one after the other.
    pub fn players(&self) -> impl Iterator<Item = &PlayerInfo> {
        self.players.values()
    }

    /// Those who are connected, but whose games still load the scene.
    pub fn loading(&self) -> impl Iterator<Item = &PlayerInfo> {
        self.loading.values()
    }

    /// Somebody who is in the scene.
    pub fn player(&self, player: PlayerId) -> Option<&PlayerInfo> {
        self.players.get(&player)
    }

    /// Ends the connection of a player, whose game shows the reason.
    pub fn kick(&mut self, player: PlayerId, reason: impl Into<String>) {
        self.kicks.push((player, reason.into()));
    }

    /// Says where a player looks from, which decides what is near them. It only matters with a
    /// `viewDistance` in `server.json`.
    pub fn set_view(&mut self, player: PlayerId, view: View) {
        if let Some(views) = &mut self.views {
            views.set(player, view);
        }
    }

    // --- Objects ---------------------------------------------------------------------------------

    /// Creates a prefab in all games.
    pub fn spawn(&mut self, spawn: Spawn) -> Result<ObjectId> {
        let path = &spawn.prefab;
        if spawn.owner != 0 && !self.players.contains_key(&spawn.owner) {
            return Err(format!("Player {}, who should own {path}, is not here", spawn.owner).into());
        }
        let file = self.loader.prefab(path)?;
        let first = file.objects.first().filter(|object| object.enabled);
        let first = first.ok_or_else(|| format!("{path} is empty or disabled"))?;
        let mut root = first.pose()?;
        root.position = spawn.position;
        if let Some(rotation) = spawn.rotation {
            root.rotation = rotation;
        }
        let plan = self.loader.plan(&file, Some(root))?;
        let source = |_: &str| Source::Prefab(spawn.prefab.clone());
        Ok(self.build(plan, spawn.owner, &spawn.vars, source))
    }

    /// Creates the `playerPrefab` of `server.json` at the next spawn point, which is an object of the
    /// scene with the tag `spawn-point`. Without any, at the middle of the scene.
    pub fn spawn_player(&mut self, player: PlayerId) -> Result<ObjectId> {
        let prefab = self
            .player_prefab
            .clone()
            .ok_or("server.json has no playerPrefab")?;
        let point = self.next_spawn_point();
        self.spawn(
            Spawn::new(prefab)
                .at(point.position)
                .facing(point.rotation)
                .owned_by(player),
        )
    }

    pub(crate) fn has_player_prefab(&self) -> bool {
        self.player_prefab.is_some()
    }

    /// Takes turns between the spawn points of the scene.
    pub fn next_spawn_point(&mut self) -> Place {
        if self.spawn_points.is_empty() {
            return Place {
                name: String::new(),
                inside: None,
                position: [0.0; 3],
                rotation: NO_ROTATION,
            };
        }
        let index = self.next_spawn_point % self.spawn_points.len();
        self.next_spawn_point += 1;
        self.spawn_points[index].clone()
    }

    /// Removes an object from all games. One of the scene is hidden there.
    pub fn despawn(&mut self, id: ObjectId) {
        let Some(object) = self.objects.remove(&id) else {
            return;
        };
        for part in object.parts {
            self.physics.remove(part.body);
        }
        if let Some(body) = object.body {
            self.physics.remove(body);
        }
        if let Some(map) = &mut self.map {
            map.remove(id);
        }
        let scene = match object.source {
            Source::Scene(id) => Some(id),
            Source::Prefab(_) => None,
        };
        self.gone.extend(scene.clone());
        self.outbox
            .push((Audience::All, ServerMessage::Despawn { id, scene }));
        let last = Pose {
            scale: object.scale,
            ..object.pose
        };
        self.events.push_back(Event::Despawned(id, last));
    }

    pub fn exists(&self, id: ObjectId) -> bool {
        self.objects.contains_key(&id)
    }

    /// The numbers of all networked objects.
    pub fn objects(&self) -> Vec<ObjectId> {
        self.objects.keys().copied().collect()
    }

    pub fn objects_of(&self, player: PlayerId) -> Vec<ObjectId> {
        let owned = self.objects.iter().filter(|(_, o)| o.owner == player);
        owned.map(|(&id, _)| id).collect()
    }

    /// The first object with a name. For spawned prefabs, that is the name of their root.
    pub fn find(&self, name: &str) -> Option<ObjectId> {
        let mut objects = self.objects.iter();
        objects.find(|(_, o)| o.name == name).map(|(&id, _)| id)
    }

    pub fn name(&self, id: ObjectId) -> &str {
        let object = self.objects.get(&id);
        object.map_or("", |object| object.name.as_str())
    }

    /// The path of the prefab it was spawned from. None for objects of the scene.
    pub fn prefab(&self, id: ObjectId) -> Option<&str> {
        match &self.objects.get(&id)?.source {
            Source::Prefab(path) => Some(path),
            Source::Scene(_) => None,
        }
    }

    /// The object with this id in the scene file, which is what a field of the type `entity` has. None if
    /// it is not networked, or gone.
    pub fn scene_object(&self, scene_id: &str) -> Option<ObjectId> {
        let is_it = |object: &Object| matches!(&object.source, Source::Scene(id) if id == scene_id);
        let mut objects = self.objects.iter();
        objects.find(|(_, o)| is_it(o)).map(|(&id, _)| id)
    }

    /// What a component of a package has in its fields in Easel, with the defaults of those that were
    /// left alone: `world.component(id, "inventory:container")`. None if the object does not have it, or
    /// it is switched off there. It stays as it was in the file, whatever happens in the game.
    pub fn component(&self, id: ObjectId, kind: &str) -> Option<&Value> {
        self.objects.get(&id)?.components.get(kind)
    }

    /// The scripts of an object that are switched on, as a list of `{ name, attributes, fields }`. `fields`
    /// is what Easel read about the attributes, such as their types and defaults. Components of packages are
    /// in it too, by their types and without `fields`.
    pub fn scripts(&self, id: ObjectId) -> &Value {
        let object = self.objects.get(&id);
        object.map_or(&NULL, |object| &object.scripts)
    }

    /// The networked object that an attribute of a script on this object names, by its id in the same scene or
    /// prefab. None if it is not networked, or gone.
    pub fn named(&self, id: ObjectId, file_id: &str) -> Option<ObjectId> {
        let object = self.objects.get(&id)?;
        match &object.source {
            Source::Scene(_) => self.scene_object(file_id),
            Source::Prefab(_) => (object.file_id == file_id).then_some(id),
        }
    }

    /// The same for what is not networked. None if there is no such object, or what it was in is gone.
    ///
    /// * `file_id` - What the attribute has, the id of an object in the same scene or prefab.
    pub fn place(&self, id: ObjectId, file_id: &str) -> Option<Place> {
        let object = self.objects.get(&id)?;
        let place = object.places.get(file_id)?;
        let inside = match (&place.inside, &object.source) {
            (None, _) => None,
            (Some(_), Source::Prefab(_)) => Some(id),
            (Some(other), Source::Scene(_)) => Some(self.scene_object(other)?),
        };
        Some(Place {
            name: place.name.clone(),
            inside,
            position: place.position,
            rotation: place.rotation,
        })
    }

    /// The id that it has in the scene. None for what was spawned from a prefab.
    pub fn scene_id(&self, id: ObjectId) -> Option<&str> {
        match &self.objects.get(&id)?.source {
            Source::Scene(id) => Some(id),
            Source::Prefab(_) => None,
        }
    }

    pub fn behaviour(&self, id: ObjectId) -> &str {
        let object = self.objects.get(&id);
        object.map_or("", |object| object.settings.behaviour.as_str())
    }

    /// The player it belongs to, or 0.
    pub fn owner(&self, id: ObjectId) -> PlayerId {
        self.objects.get(&id).map_or(0, |object| object.owner)
    }

    /// Gives an object to another player, or to nobody with 0.
    pub fn set_owner(&mut self, id: ObjectId, owner: PlayerId) {
        if owner != 0 && !self.players.contains_key(&owner) {
            return;
        }
        self.send_changes(id); // while it is clear whose they are
        let Some(object) = self.objects.get_mut(&id) else {
            return;
        };
        if object.owner == owner {
            return;
        }
        let old = std::mem::replace(&mut object.owner, owner);
        object.input = Value::Null;
        object.input_seq = 0;
        object.sent = None;
        if let Some(Drive::Character(predicted)) = &mut object.drive {
            predicted.forget_inputs();
        }
        if let Some(body) = object.body {
            self.physics.set_remote(body, object.is_follower());
        }
        self.outbox
            .push((Audience::All, ServerMessage::Owner { id, owner }));
        self.events.push_back(Event::OwnerChanged(id, old));
    }

    // --- Variables and calls ---------------------------------------------------------------------

    /// A variable of an object, or null.
    pub fn var(&self, id: ObjectId, name: &str) -> &Value {
        let object = self.objects.get(&id);
        object
            .and_then(|object| object.vars.get(name))
            .unwrap_or(&NULL)
    }

    /// Sets a variable in all games. The server can do that whatever the authority is.
    pub fn set_var(&mut self, id: ObjectId, name: &str, value: impl Into<Value>) {
        let value = value.into();
        let Some(object) = self.objects.get_mut(&id) else {
            return;
        };
        if object.vars.get(name) == Some(&value) {
            return;
        }
        let old = object.vars.insert(name.to_string(), value);
        let old = old.filter(|_| !object.set_by_owner.remove(name));
        // Only the first one is what games have.
        object.changes.entry(name.to_string()).or_insert(old);
    }

    /// Calls the scripts of an object in all games: `network.on('rpc:<name>', …)`.
    pub fn call(&mut self, id: ObjectId, name: &str, args: impl Into<Value>) {
        self.send_call(Audience::All, id, name, args.into(), 0);
    }

    /// Calls them only in the game of its owner.
    pub fn call_owner(&mut self, id: ObjectId, name: &str, args: impl Into<Value>) {
        let owner = self.owner(id);
        if owner != 0 {
            self.send_call(Audience::One(owner), id, name, args.into(), 0);
        }
    }

    /// Calls all games, about no object: `app.network.on('rpc:<name>', …)`.
    pub fn broadcast(&mut self, name: &str, args: impl Into<Value>) {
        self.send_call(Audience::All, 0, name, args.into(), 0);
    }

    /// Calls the game of one player, about no object.
    pub fn tell(&mut self, player: PlayerId, name: &str, args: impl Into<Value>) {
        self.send_call(Audience::One(player), 0, name, args.into(), 0);
    }

    /// What the owner holds down, as it gave `network.sendInput`. Null until it did, and for a character
    /// that its game predicts: only its movement gets that, step by step.
    pub fn input(&self, id: ObjectId) -> &Value {
        self.objects.get(&id).map_or(&NULL, |object| &object.input)
    }

    // --- Movement and physics --------------------------------------------------------------------

    pub fn position(&self, id: ObjectId) -> Vec3 {
        self.objects
            .get(&id)
            .map_or([0.0; 3], |object| object.pose.position)
    }

    pub fn rotation(&self, id: ObjectId) -> Quat {
        self.objects
            .get(&id)
            .map_or(NO_ROTATION, |object| object.pose.rotation)
    }

    /// Moves an object, for what moves a bit every tick. A Kinematic one pushes others on its way. A
    /// Dynamic one or a character is put there at rest; use velocities and
    /// [`World::move_character`] for those.
    pub fn set_position(&mut self, id: ObjectId, position: Vec3) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.pose.position = position;
            object.put(false);
            object.place(&mut self.physics);
        }
    }

    pub fn set_rotation(&mut self, id: ObjectId, rotation: Quat) {
        let Some(rotation) = normalize_rotation(rotation) else {
            return;
        };
        if let Some(object) = self.objects.get_mut(&id) {
            object.pose.rotation = rotation;
            object.put(false);
            // A character is turned with the next step.
            if !object.body.is_some_and(|body| self.physics.is_character(body)) {
                object.place(&mut self.physics);
            }
        }
    }

    /// Puts an object somewhere else at once, so that games do not show it slide there. Also moves
    /// what its owner has authority over.
    pub fn teleport(&mut self, id: ObjectId, position: Vec3, rotation: Quat) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.pose.position = position;
            object.pose.rotation = normalize_rotation(rotation).unwrap_or(NO_ROTATION);
            object.jumped = true;
            object.jumps = true;
            object.put(true);
            let rotation = object.pose.rotation;
            if let Some(body) = object.body {
                self.physics.teleport(body, position, rotation);
            }
            if object.is_moved_by_owner() {
                object.deaf_until = self.tick as f64 * f64::from(self.rate.dt()) + TELEPORT_TIME;
                let message = ServerMessage::Teleport {
                    id,
                    position,
                    rotation,
                };
                self.outbox.push((Audience::One(object.owner), message));
            }
        }
    }

    /// Its scale relative to its parent.
    pub fn scale(&self, id: ObjectId) -> Vec3 {
        let object = self.objects.get(&id);
        object.map_or([1.0; 3], |object| object.scale)
    }

    /// Sets the scale relative to its parent. Colliders keep their size.
    pub fn set_scale(&mut self, id: ObjectId, scale: Vec3) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.scale = scale;
        }
    }

    fn body(&self, id: ObjectId) -> Option<Body> {
        self.objects.get(&id)?.body
    }

    /// Metres per second.
    pub fn velocity(&self, id: ObjectId) -> Vec3 {
        self.body(id)
            .map_or([0.0; 3], |body| self.physics.velocity(body))
    }

    /// For Dynamic bodies.
    pub fn set_velocity(&mut self, id: ObjectId, velocity: Vec3) {
        if let Some(body) = self.body(id) {
            self.physics.set_velocity(body, velocity);
        }
    }

    /// Pushes a Dynamic body once, in newton seconds.
    pub fn apply_impulse(&mut self, id: ObjectId, impulse: Vec3) {
        if let Some(body) = self.body(id) {
            self.physics.apply_impulse(body, impulse);
        }
    }

    /// Pushes a Dynamic body once at a point of the world, in newton seconds. Beside its center of mass,
    /// this turns it too.
    pub fn apply_impulse_at(&mut self, id: ObjectId, impulse: Vec3, point: Vec3) {
        if let Some(body) = self.body(id) {
            self.physics.apply_impulse_at(body, impulse, point);
        }
    }

    /// Moves an object with a Character Controller by some metres in this tick, around obstacles.
    pub fn move_character(&mut self, id: ObjectId, delta: Vec3) {
        if let Some(body) = self.body(id) {
            self.physics.move_character(body, delta);
        }
    }

    /// Lets a character jump with a speed in metres per second. False if it is in the air.
    pub fn jump(&mut self, id: ObjectId, speed: f32) -> bool {
        match self.body(id) {
            Some(body) => self.physics.jump(body, speed),
            None => false,
        }
    }

    /// The state of a predicted character, such as its speeds. The type is that of its [`crate::Movement`],
    /// for example [`crate::movement::Moving`] for `easel-net/walk`. Its default if it is not predicted.
    pub fn movement_state<S: Data>(&self, id: ObjectId) -> S {
        match self.objects.get(&id).map(|object| &object.drive) {
            Some(Some(Drive::Character(own))) if own.state().len() == S::SIZE => {
                S::read(&mut own.state().iter())
            }
            _ => S::default(),
        }
    }

    /// Changes that, for example to throw a character into the air. The game of its player hears of it
    /// after the time that a message takes, and goes there smoothly.
    pub fn set_movement_state<S: Data>(&mut self, id: ObjectId, state: &S) {
        if let Some(Drive::Character(own)) =
            self.objects.get_mut(&id).and_then(|object| object.drive.as_mut())
        {
            own.set_state(words_of(state));
        }
    }

    /// The fields with `@predicted` of a script, as `rules/movement.js` has them. None if that script does not
    /// move the object.
    pub fn script_state(&self, id: ObjectId, script: &str) -> Option<Vec<f32>> {
        match &self.objects.get(&id)?.drive {
            Some(Drive::Character(own)) => own.script_state(script),
            _ => None,
        }
    }

    /// Changes them, as in [`World::set_movement_state`].
    pub fn set_script_state(&mut self, id: ObjectId, numbers: &[f32]) {
        let drive = self.objects.get_mut(&id).and_then(|o| o.drive.as_mut());
        if let Some(Drive::Character(own)) = drive {
            own.set_state(state_of_script(numbers));
        }
    }

    pub fn is_grounded(&self, id: ObjectId) -> bool {
        let object = self.objects.get(&id);
        match object.map(|object| (&object.drive, object.body)) {
            Some((Some(Drive::Character(predicted)), _)) => predicted.is_grounded(),
            Some((_, Some(body))) => self.physics.is_grounded(body),
            _ => false,
        }
    }

    /// The nearest thing on a line.
    ///
    /// * `exclude` - An object to look through, such as the one that shoots.
    pub fn raycast(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        exclude: Option<ObjectId>,
    ) -> Option<RayHit> {
        let exclude = exclude.and_then(|id| self.body(id));
        self.physics
            .raycast(origin, direction, max_distance, exclude)
    }

    // --- For the server --------------------------------------------------------------------------

    /// Creates what was planned. Gives the number of the first networked object, or 0.
    fn build(
        &mut self,
        plan: Vec<Planned>,
        owner: PlayerId,
        vars: &Vars,
        source: impl Fn(&str) -> Source,
    ) -> ObjectId {
        let mut ids: HashMap<String, ObjectId> = HashMap::new();
        let mut spawned = Vec::new();
        let mut bodies: HashMap<String, (Body, Pose)> = HashMap::new();
        let mut joints = Vec::new();
        let places = Arc::new(places(&plan));
        for part in plan {
            let is_networked = part.network.is_some();
            if let Some(settings) = part.network.clone() {
                self.last_id += 1;
                ids.insert(part.id.clone(), self.last_id);
                spawned.push(self.last_id);
                let drive = self.drive(&part, &settings);
                let object = Object {
                    source: source(&part.id),
                    file_id: part.id.clone(),
                    name: part.name.clone(),
                    places: places.clone(),
                    settings,
                    components: part.components,
                    scripts: part.scripts,
                    owner,
                    pose: part.pose,
                    scale: part.scale,
                    drive,
                    body: None,
                    parts: Vec::new(),
                    vars: vars.clone(),
                    changes: BTreeMap::new(),
                    set_by_owner: HashSet::new(),
                    change_count: 0,
                    input: Value::Null,
                    input_seq: 0,
                    sent: None,
                    told: None,
                    jumped: false,
                    jumps: false,
                    deaf_until: 0.0,
                };
                self.objects.insert(self.last_id, object);
            }
            if part.rigidbody.is_none() && part.collider.is_none() {
                continue;
            }
            let body_type = part.rigidbody.map(|rigidbody| rigidbody.body_type);
            if !is_networked && (part.character.is_some() || body_type == Some(BodyType::Dynamic)) {
                eprintln!(
                    "\"{}\" moves by physics but is no Network Object, so each game simulates its own",
                    part.name
                );
                continue;
            }
            let id = part.inside.as_ref().and_then(|id| ids.get(id)).copied();
            let (body, problem) = self.physics.add(BodyParts {
                pose: &part.pose,
                rigidbody: part.rigidbody,
                collider: part.collider,
                character: part.character,
                geometry: part.geometry.as_deref(),
                object: id.unwrap_or(0),
            });
            if let Some(problem) = problem {
                eprintln!("\"{}\": {problem}", part.name);
            }
            if let Some(object) = id.and_then(|id| self.objects.get_mut(&id)) {
                if is_networked {
                    object.body = Some(body);
                    self.physics.set_remote(body, object.is_follower());
                } else {
                    let back = inverse(object.pose.rotation);
                    let offset = sub(part.pose.position, object.pose.position);
                    let place = (rotate(back, offset), turn(back, part.pose.rotation));
                    object.parts.push(Part {
                        body,
                        follows: (body_type == Some(BodyType::Kinematic)).then_some(place),
                    });
                }
            }
            if let Some(joint) = part.joint {
                joints.push((part.id.clone(), part.name, joint));
            }
            bodies.insert(part.id, (body, part.pose));
        }
        for (id, name, joint) in joints {
            let Some(other) = joint.connected_body.as_ref() else {
                continue;
            };
            match (bodies.get(&id), bodies.get(other)) {
                (Some((a, at)), Some((b, bt))) if a != b => {
                    self.physics.join((*a, at), (*b, bt), &joint);
                }
                _ => eprintln!("The joint of \"{name}\" needs two different physics bodies"),
            }
        }
        self.add_to_map(&spawned);
        self.unannounced.extend(&spawned);
        for &id in &spawned {
            if let Some(object) = self.spawn_data(id) {
                self.outbox
                    .push((Audience::All, ServerMessage::Spawn { object }));
            }
            self.events.push_back(Event::Spawned(id));
        }
        spawned.first().copied().unwrap_or(0)
    }

    /// What the Predicted Movement of an object says.
    fn drive(&self, part: &Planned, settings: &NetworkObject) -> Option<Drive> {
        let movement = self.kinds.name_of(part);
        if movement.is_empty() {
            return None;
        }
        let problem = match self.kinds.make(part) {
            _ if settings.authority == Authority::Owner => "only works with the authority Server",
            None => "is not there. A script needs none: leave the Predicted Movement empty then",
            Some(Made::Movement(_)) if part.character.is_none() => "needs a Character Controller",
            Some(Made::Movement(movement)) => {
                let place = (part.pose.position, part.pose.rotation);
                let predicted = Predicted::new(movement, self.tick as Tick, place, self.rate);
                return Some(Drive::Character(predicted));
            }
            Some(Made::Path(path)) => return Some(Drive::Path(path, part.pose)),
        };
        let name = &part.name;
        eprintln!("The predicted movement \"{movement}\" of \"{name}\" {problem}");
        None
    }

    /// Keeps the map of predicted movement up to date, if there is any in this game.
    fn add_to_map(&mut self, new: &[ObjectId]) {
        let is_new = self.map.is_none();
        if is_new {
            let is_driven = |id| self.objects.get(id).is_some_and(|o| o.drive.is_some());
            if !new.iter().any(is_driven) {
                return;
            }
            match Map::new(&mut self.loader, &self.scene, self.rate) {
                Ok(map) => self.map = Some(map),
                Err(error) => return eprintln!("Nothing is predicted: {error}"),
            }
        }
        let Some(map) = &mut self.map else {
            return;
        };
        for (&id, object) in &mut self.objects {
            if is_new || new.contains(&id) {
                let place = object.told(self.precision);
                let track = Track::known(self.tick as Tick, place);
                if let Err(error) = map.add(&mut self.loader, &object.source, id, place, track) {
                    eprintln!("Predicted characters go through \"{}\": {error}", object.name);
                }
            }
        }
    }

    /// An object as games know it that heard everything until now. What was set since is sent to everybody.
    fn spawn_data(&self, id: ObjectId) -> Option<SpawnData> {
        let object = self.objects.get(&id)?;
        let mut vars = object.vars.clone();
        for (name, old) in &object.changes {
            // The change will be about the old one. Without that, all of the new one follows.
            if let Some(old) = old {
                vars.insert(name.clone(), old.clone());
            }
        }
        let Pose {
            position, rotation, ..
        } = object.pose;
        let (prefab, scene) = match &object.source {
            Source::Prefab(path) => (Some(path.clone()), None),
            Source::Scene(id) => (None, Some(id.clone())),
        };
        let (position, rotation) = match &object.drive {
            // Where a path is now follows from where it starts.
            Some(Drive::Path(_, start)) => (start.position, start.rotation),
            // As it is sent later, because games predict among what they know.
            _ => (self.precision.position(position), rounding::rotation(rotation)),
        };
        Some(SpawnData {
            id,
            prefab,
            scene,
            owner: object.owner,
            authority: object.settings.authority,
            position,
            rotation,
            scale: object.scale,
            vars,
            is_new: self.unannounced.contains(&id),
            predicted: matches!(object.drive, Some(Drive::Character(_)))
                .then(|| code_of(&self.kinds, self.map.as_ref())),
        })
    }

    /// All that a new player has to know.
    pub(crate) fn spawn_messages(&self) -> Vec<ServerMessage> {
        let data = self.objects.keys().filter_map(|&id| self.spawn_data(id));
        data.map(|object| ServerMessage::Spawn { object }).collect()
    }

    /// Adds a player who does not have the scene yet.
    pub(crate) fn add_player(&mut self, player: PlayerInfo) {
        self.outbox.push((
            Audience::Except(player.id),
            ServerMessage::Join {
                player: player.clone(),
            },
        ));
        self.loading.insert(player.id, player);
    }

    /// The player has the scene now.
    pub(crate) fn enter(&mut self, player: PlayerId) {
        let Some(info) = self.loading.remove(&player) else {
            return;
        };
        if let Some(views) = &mut self.views {
            views.add(player);
        }
        self.players.insert(player, info);
    }

    /// Prefabs of the player go away, and objects of the scene are nobody's again.
    pub(crate) fn remove_player(&mut self, player: PlayerId) {
        for id in self.objects_of(player) {
            if self.prefab(id).is_some() {
                self.despawn(id);
            } else {
                self.set_owner(id, 0);
            }
        }
        self.players.remove(&player);
        self.loading.remove(&player);
        if let Some(views) = &mut self.views {
            views.remove(player);
        }
        self.outbox
            .push((Audience::All, ServerMessage::Leave { player }));
    }

    pub(crate) fn send_call(
        &mut self,
        audience: Audience,
        id: ObjectId,
        name: &str,
        args: Value,
        from: PlayerId,
    ) {
        if id != 0 && !self.exists(id) {
            return;
        }
        self.send_changes(id); // so what was set before arrives before
        let name = name.to_string();
        let message = ServerMessage::Rpc {
            id,
            name,
            args,
            from,
        };
        self.outbox.push((audience, message));
    }

    fn send_changes(&mut self, id: ObjectId) {
        let Some(object) = self.objects.get_mut(&id) else {
            return;
        };
        if object.changes.is_empty() {
            return;
        }
        if self.unannounced.contains(&id) && self.announce_with_changes(id) {
            return;
        }
        let Some(object) = self.objects.get_mut(&id) else {
            return;
        };
        let (mut vars, mut changes) = (Vars::new(), Vars::new());
        for (name, old) in std::mem::take(&mut object.changes) {
            let Some(new) = object.vars.get(&name) else {
                continue;
            };
            if old.as_ref() == Some(new) {
                continue; // it is as it was again
            }
            match old.and_then(|old| changes::between(&old, new)) {
                Some(edits) => changes.insert(name, edits),
                None => vars.insert(name, new.clone()),
            };
        }
        if vars.is_empty() && changes.is_empty() {
            return;
        }
        object.change_count += 1;
        let number = object.change_count;
        let message = ServerMessage::Vars { id, vars, changes, number };
        self.outbox.push((Audience::All, message));
    }

    pub(crate) fn send_all_changes(&mut self) {
        for id in self.objects() {
            self.send_changes(id);
        }
    }

    pub(crate) fn take_outbox(&mut self) -> Vec<(Audience, ServerMessage)> {
        for id in std::mem::take(&mut self.unannounced) {
            self.announce_with_changes(id);
        }
        std::mem::take(&mut self.outbox)
    }

    /// Adds what the code of a new object set to the message that spawns it, so that games do not see it
    /// without that for a moment. Not if something else was said about it since, as that has to arrive in
    /// order.
    fn announce_with_changes(&mut self, id: ObjectId) -> bool {
        let mut messages = self.outbox.iter_mut().rev().map(|(_, message)| message);
        let last = messages.find(|message| said_about(message) == Some(id));
        match (last, self.objects.get_mut(&id)) {
            (Some(ServerMessage::Spawn { object: data }), Some(object)) => {
                data.vars.clone_from(&object.vars);
                object.changes.clear();
                true
            }
            _ => false,
        }
    }

    // --- What players hear of ----------------------------------------------------------------------

    pub(crate) fn has_views(&self) -> bool {
        self.views.is_some()
    }

    /// Which objects of the scene are gone, if a game could also think that they are only far away.
    pub(crate) fn gone(&self) -> Option<Vec<String>> {
        self.has_views().then(|| self.gone.clone())
    }

    fn thing(&self, id: ObjectId) -> Option<Thing> {
        self.objects.get(&id).map(|object| self.thing_of(id, object))
    }

    fn thing_of(&self, id: ObjectId, object: &Object) -> Thing {
        Thing {
            id,
            position: object.pose.position,
            owner: object.owner,
            is_player: matches!(&object.source, Source::Prefab(path) if Some(path) == self.player_prefab.as_ref()),
            distance: object.settings.view_distance,
            changes: object.change_count,
        }
    }

    /// Whether a player hears of an object now.
    pub(crate) fn knows(&self, player: PlayerId, id: ObjectId) -> bool {
        let views = self.views.as_ref();
        views.map_or(true, |views| views.knows(player, id))
    }

    /// What a player gets of a message. Ask once for each message, in the order in which they are sent, as it
    /// remembers what the player knows from it.
    pub(crate) fn hears(&mut self, player: PlayerId, message: &ServerMessage) -> Hears {
        let Some(id) = said_about(message).filter(|&id| id != 0 && self.has_views()) else {
            return Hears::Everything;
        };
        let thing = self.thing(id);
        let Some(views) = &mut self.views else {
            return Hears::Everything;
        };
        let is_for_them = match message {
            // At once, or calls that follow would be lost.
            ServerMessage::Spawn { .. } => {
                thing.is_some_and(|thing| views.sees(player, &thing)) && views.learn(player, id, 0)
            }
            // Their games have what is in the scene, also far away.
            ServerMessage::Despawn { scene, .. } => views.forget(player, id) || scene.is_some(),
            ServerMessage::Owner { owner, .. }
                if *owner == player
                    && thing.is_some_and(|thing| views.learn(player, id, thing.changes)) =>
            {
                let data = self.spawn_data(id);
                return data.map_or(Hears::Nothing, |object| Hears::Of(ServerMessage::Spawn { object }));
            }
            ServerMessage::Vars { number, .. } => views.needs(player, id, *number),
            _ => views.knows(player, id),
        };
        if is_for_them {
            Hears::Everything
        } else {
            Hears::Nothing
        }
    }

    /// Tells players what came near them and what is far away now.
    ///
    /// * `only` - Just this one, and not those whose turn it is.
    pub(crate) fn look(&mut self, only: Option<PlayerId>) -> Vec<(PlayerId, Vec<ServerMessage>)> {
        // Or what was set since would be in what spawns them, for those who do not know them otherwise.
        for id in Vec::from_iter(self.unannounced.iter().copied()) {
            self.send_changes(id);
        }
        let Some(mut views) = self.views.take() else {
            return Vec::new();
        };
        let things = self.objects.iter().map(|(&id, object)| self.thing_of(id, object));
        let things: Vec<Thing> = things.collect();
        let changes = views.look(self.time(), &things, only);
        self.views = Some(views);
        let messages = changes.into_iter().map(|(player, changes)| {
            let far = changes.far.into_iter().map(|id| ServerMessage::Far { id });
            let near = changes.near.into_iter().filter_map(|id| self.spawn_data(id));
            let near = near.map(|object| ServerMessage::Spawn { object });
            (player, far.chain(near).collect())
        });
        let messages: Vec<(PlayerId, Vec<ServerMessage>)> = messages.collect();
        // They do not need what spawns these for everybody, so nothing can be added to that anymore.
        for message in messages.iter().flat_map(|(_, messages)| messages) {
            if let ServerMessage::Spawn { object } = message {
                self.unannounced.remove(&object.id);
            }
        }
        messages
    }

    /// Whether a player moves an object and sets its variables.
    pub(crate) fn has_authority(&self, player: PlayerId, id: ObjectId) -> bool {
        let object = self.objects.get(&id);
        object.is_some_and(|object| object.owner == player && object.is_moved_by_owner())
    }

    /// Takes what a game says about its own objects. A broken or modified one can say anything.
    pub(crate) fn receive_transforms(&mut self, player: PlayerId, transforms: &[Transform]) {
        let now = self.time();
        for transform in transforms {
            if !self.has_authority(player, transform.id) {
                continue; // it may have changed hands just now
            }
            let Some(object) = self.objects.get_mut(&transform.id) else {
                continue;
            };
            if now < object.deaf_until && !transform.teleport {
                continue; // it was sent before the game heard of the teleport
            }
            object.deaf_until = 0.0;
            if let Some(position) = transform.position.filter(|p| is_finite(p)) {
                object.pose.position = position;
            }
            if let Some(rotation) = transform.rotation.and_then(normalize_rotation) {
                object.pose.rotation = rotation;
            }
            if let Some(scale) = transform.scale.filter(|s| is_finite(s)) {
                object.scale = scale;
            }
            if transform.teleport {
                object.jumped = true;
                object.jumps = true;
                if let Some(body) = object.body {
                    let Pose {
                        position, rotation, ..
                    } = object.pose;
                    self.physics.teleport(body, position, rotation);
                }
            }
        }
    }

    pub(crate) fn receive_vars(&mut self, player: PlayerId, id: ObjectId, vars: Vars) {
        if !self.has_authority(player, id) {
            return;
        }
        self.send_changes(id);
        let Some(object) = self.objects.get_mut(&id) else {
            return;
        };
        let new = vars.keys().filter(|name| !object.vars.contains_key(*name));
        if object.vars.len() + new.count() > MAX_VARS {
            return;
        }
        object.vars.extend(vars.clone());
        object.set_by_owner.extend(vars.keys().cloned());
        object.change_count += 1;
        let number = object.change_count;
        let changes = Vars::new();
        let message = ServerMessage::Vars { id, vars, changes, number };
        self.outbox.push((Audience::Except(player), message));
    }

    pub(crate) fn receive_input(&mut self, player: PlayerId, id: ObjectId, seq: u32, data: Value) {
        if let Some(object) = self.objects.get_mut(&id) {
            if object.owner == player && seq > object.input_seq {
                object.input_seq = seq;
                object.input = data;
                if let Some(Drive::Character(predicted)) = &mut object.drive {
                    predicted.stop_if_silent();
                }
            }
        }
    }

    pub(crate) fn receive_inputs(&mut self, player: PlayerId, inputs: Inputs) {
        if let Some(object) = self.objects.get_mut(&inputs.id) {
            if let (true, Some(Drive::Character(predicted))) =
                (object.owner == player, &mut object.drive)
            {
                if predicted.receive(inputs) {
                    object.input = Value::Null; // only how it was before its game predicted
                }
            }
        }
    }

    /// Where predicted characters were, for the players who predict them.
    pub(crate) fn take_answers(&mut self) -> Vec<(PlayerId, Answer)> {
        let objects = self.objects.iter_mut();
        let answers = objects.filter_map(|(&id, object)| match &mut object.drive {
            Some(Drive::Character(predicted)) => Some((object.owner, predicted.answer(id)?)),
            _ => None,
        });
        answers.collect()
    }

    /// How many steps of each predicted character went on without its input, and ran again.
    pub fn prediction_stats(&self) -> Vec<(ObjectId, (u64, u64))> {
        let objects = self.objects.iter();
        let stats = objects.filter_map(|(&id, object)| match &object.drive {
            Some(Drive::Character(own)) => Some((id, (own.lost, own.repeated))),
            _ => None,
        });
        stats.collect()
    }

    /// Lets predicted characters take the step that physics just took.
    fn step_predicted(&mut self) {
        let Some(map) = &mut self.map else {
            return;
        };
        let now = self.tick as Tick;
        let mut characters = Vec::new();
        for (&id, object) in &mut self.objects {
            if matches!(object.drive, Some(Drive::Character(_))) {
                characters.push(id);
            } else {
                let is_jump = std::mem::take(&mut object.jumps);
                map.set_known(id, now, object.told(self.precision), is_jump);
            }
        }
        let mut pushes = Vec::new();
        for id in characters {
            let Some(object) = self.objects.get_mut(&id) else {
                continue;
            };
            if let Some(Drive::Character(predicted)) = &mut object.drive {
                let outcome = predicted.step(map, id, self.late_steps, &object.input);
                pushes.extend(outcome.pushes);
                let (position, rotation) = predicted.place();
                object.pose.position = position;
                object.pose.rotation = rotation;
                map.set_known(id, now, object.told(self.precision), false); // nobody stands on it
            }
        }
        map.forget_before(now.saturating_sub(self.late_steps + 1));
        for push in pushes {
            if let Some(body) = self.body(push.object) {
                self.physics.push(body, push.velocity, push.force);
            }
        }
    }

    /// Lets physics go on by one tick.
    pub(crate) fn step(&mut self) {
        let next = self.rate.seconds(self.tick as Tick + 1);
        for object in self.objects.values_mut() {
            if let Some(Drive::Path(path, start)) = &object.drive {
                object.pose = path.place(start, &object.vars, next);
            }
        }
        for object in self.objects.values() {
            let Pose {
                position, rotation, ..
            } = object.pose;
            if let Some(body) = object.body {
                if matches!(object.drive, Some(Drive::Character(_))) {
                    // It pushes with the force that its movement says. A body that moves pushes with any
                    // force, and one that rides on a crate would make that go faster and faster.
                    self.physics.teleport(body, position, rotation);
                } else if self.physics.is_follower(body) || self.physics.is_character(body) {
                    self.physics.follow(body, position, rotation);
                }
            }
            for part in &object.parts {
                if let Some((offset, turned)) = part.follows {
                    let place = add(position, rotate(rotation, offset));
                    self.physics
                        .follow(part.body, place, turn(rotation, turned));
                }
            }
        }
        let touches = self.physics.step();
        for object in self.objects.values_mut() {
            let Some(body) = object.body.filter(|&body| self.physics.is_simulated(body)) else {
                continue;
            };
            if let Some((position, rotation)) = self.physics.pose(body) {
                object.pose.position = position;
                if !self.physics.is_character(body) {
                    object.pose.rotation = rotation;
                }
            }
        }
        self.tick += 1;
        self.step_predicted();
        self.events.extend(touches.into_iter().map(Event::Touched));
    }

    /// Where objects are now, if games do not know that yet, each with the player who said so, or 0.
    pub(crate) fn take_transforms(&mut self) -> Vec<(PlayerId, Transform)> {
        let now = self.time();
        let mut transforms = Vec::new();
        for (&id, object) in &mut self.objects {
            if let Some(transform) = object.outgoing(id, now, self.precision) {
                let is_from_owner = object.is_moved_by_owner();
                transforms.push((if is_from_owner { object.owner } else { 0 }, transform));
            }
        }
        transforms
    }
}

impl Object {
    /// Whether the game of a player says where it is, and not this server.
    fn is_moved_by_owner(&self) -> bool {
        self.settings.authority == Authority::Owner && self.owner != 0
    }

    /// Whether its body goes where the object is, and not the other way around.
    fn is_follower(&self) -> bool {
        self.is_moved_by_owner() || self.drive.is_some()
    }

    /// Tells the predicted movement where it is now.
    ///
    /// * `is_jump` - It is there at once, at rest.
    fn put(&mut self, is_jump: bool) {
        let place = (self.pose.position, self.pose.rotation);
        if let Some(Drive::Character(predicted)) = &mut self.drive {
            predicted.put(place, is_jump);
        }
    }

    /// Puts its body where it is now, unless that follows by itself.
    fn place(&self, physics: &mut Physics) {
        if let Some(body) = self.body.filter(|&body| !physics.is_follower(body)) {
            physics.teleport(body, self.pose.position, self.pose.rotation);
        }
    }

    /// Where games are told that it is. The server predicts among these places too, as anything else would
    /// have to be corrected.
    fn told(&mut self, precision: Precision) -> (Vec3, Quat) {
        let place = (self.pose.position, self.pose.rotation);
        if let Some((_, told)) = self.told.filter(|(of, _)| *of == place) {
            return told;
        }
        let told = match self.drive {
            Some(Drive::Path(..)) => place, // everybody works it out
            _ => (precision.position(place.0), rounding::rotation(place.1)),
        };
        self.told = Some((place, told));
        told
    }

    fn outgoing(&mut self, id: ObjectId, now: f64, precision: Precision) -> Option<Transform> {
        let settings = &self.settings;
        if !settings.sync_position && !settings.sync_rotation && !settings.sync_scale {
            return None;
        }
        let Pose {
            position, rotation, ..
        } = self.pose;
        let is_moved = self.jumped
            || self.sent.as_ref().map_or(true, |sent| {
                let half = precision.metres() / 2.0;
                (settings.sync_position && differs(&position, &sent.position, half))
                    || (settings.sync_rotation && differs(&rotation, &sent.rotation, 0.0001))
                    || (settings.sync_scale && differs(&self.scale, &sent.scale, 0.0001))
            });
        let repeats = match &self.sent {
            _ if is_moved => 0,
            Some(sent) if now >= sent.next => sent.repeats + 1,
            _ => return None,
        };
        self.sent = Some(Sent {
            position,
            rotation,
            scale: self.scale,
            repeats,
            next: now + rest_time(id, repeats),
        });
        Some(Transform {
            id,
            position: settings.sync_position.then_some(position),
            rotation: settings.sync_rotation.then_some(rotation),
            scale: settings.sync_scale.then_some(self.scale),
            teleport: std::mem::take(&mut self.jumped),
        })
    }
}

/// Seconds until an object at rest is sent again. It is not the same for all, because many that stopped
/// at once, or were there from the start, would keep one tick busy and leave the others empty.
///
/// * `repeats` - How often it was sent since it stopped.
fn rest_time(id: ObjectId, repeats: u32) -> f64 {
    let Some(rested) = repeats.checked_sub(REPEATS) else {
        return 0.0;
    };
    let longest = (REFRESH * f64::from(1 << rested.min(16))).min(MAX_REFRESH);
    // The golden ratio spreads numbers that follow each other evenly.
    let turn = f64::from(id.wrapping_mul(0x9e37_79b9)) / f64::from(u32::MAX);
    longest * (1.0 + turn) / 2.0
}

/// The object that a message is about.
fn said_about(message: &ServerMessage) -> Option<ObjectId> {
    match message {
        ServerMessage::Spawn { object } => Some(object.id),
        ServerMessage::Despawn { id, .. }
        | ServerMessage::Far { id }
        | ServerMessage::Owner { id, .. }
        | ServerMessage::Teleport { id, .. }
        | ServerMessage::Vars { id, .. }
        | ServerMessage::Rpc { id, .. } => Some(*id),
        _ => None,
    }
}

/// What the scripts of a scene or prefab name in their attributes, apart from what is networked.
fn places(plan: &[Planned]) -> HashMap<String, Named> {
    let mut named = HashSet::new();
    for part in plan {
        collect_texts(&part.scripts, &mut named);
    }
    let parts: HashMap<&str, &Planned> = plan.iter().map(|part| (&*part.id, part)).collect();
    let wanted = plan
        .iter()
        .filter(|part| part.network.is_none() && named.contains(&*part.id));
    let places = wanted.map(|part| {
        let Pose {
            mut position,
            mut rotation,
            ..
        } = part.pose;
        let inside = part.inside.as_deref().and_then(|id| parts.get(id));
        if let Some(object) = inside {
            let back = inverse(object.pose.rotation);
            position = rotate(back, sub(position, object.pose.position));
            rotation = turn(back, rotation);
        }
        let place = Named {
            name: part.name.clone(),
            inside: part.inside.clone(),
            position,
            rotation,
        };
        (part.id.clone(), place)
    });
    places.collect()
}

fn collect_texts<'a>(value: &'a Value, texts: &mut HashSet<&'a str>) {
    match value {
        Value::String(text) => {
            texts.insert(text);
        }
        Value::Array(values) => values.iter().for_each(|value| collect_texts(value, texts)),
        Value::Object(fields) => fields
            .values()
            .for_each(|value| collect_texts(value, texts)),
        _ => {}
    }
}

/// Whether a position, rotation or scale differs enough to send it.
fn differs(a: &[f32], b: &[f32], enough: f32) -> bool {
    a.iter().zip(b).any(|(a, b)| (a - b).abs() > enough)
}
