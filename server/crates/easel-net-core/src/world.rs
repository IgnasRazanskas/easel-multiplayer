use crate::config::Config;
use crate::files::Files;
use crate::mesh::Geometry;
use crate::packages::ComponentTypes;
use crate::physics::{Body, BodyParts, Physics, Touch, STEP};
use crate::scene::{
    BodyType, Character, Collider, Joint, MeshRenderer, NetworkObject, Pose, Rigidbody, SceneFile,
    Shape,
};
use easel_net::math::{
    add, inverse, is_finite, normalize_rotation, rotate, sub, turn, Quat, Vec3, NO_ROTATION,
};
use easel_net::{
    Authority, ObjectId, PlayerId, PlayerInfo, Result, ServerMessage, SpawnData, Transform, Value,
    Vars,
};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

/// Objects at rest are sent this often too, in seconds, in case the last packet got lost.
const REFRESH: f64 = 1.0;
/// How often an object that stopped is sent again, for the same reason.
const REPEATS: i32 = 3;
/// Seconds that the game of an owner gets to answer a teleport.
const TELEPORT_TIME: f64 = 1.0;
static NULL: Value = Value::Null;
/// More variables than this are not taken from a player.
const MAX_VARS: usize = 256;
/// Scene objects with this tag say where players start.
const SPAWN_POINT: &str = "spawn-point";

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

/// What game code hears about once the code that caused it is done.
#[derive(Debug)]
pub(crate) enum Event {
    Spawned(ObjectId),
    Despawned(ObjectId),
    OwnerChanged(ObjectId, PlayerId),
    Touched(Touch),
    Rpc {
        id: ObjectId,
        name: String,
        args: Value,
        from: PlayerId,
    },
}

#[derive(Clone, Debug)]
enum Source {
    Prefab(String),
    Scene(String),
}

struct Object {
    source: Source,
    name: String,
    settings: NetworkObject,
    /// Those that packages add, by their types, with all of their fields.
    components: HashMap<String, Value>,
    owner: PlayerId,
    /// In the world. The scale of it is only what the colliders were made with.
    pose: Pose,
    /// Relative to its parent.
    scale: Vec3,
    body: Option<Body>,
    parts: Vec<Part>,
    vars: Vars,
    /// Variables that were set and not sent yet.
    changes: Vars,
    input: Value,
    input_seq: u32,
    sent: Option<Sent>,
    jumped: bool,
    /// Until this time, what its owner says about where it is may be older than a teleport.
    deaf_until: f64,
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
    time: f64,
    repeats: i32,
}

/// An object of a file that was read completely, so that nothing can go wrong when it is built.
struct Planned {
    id: String,
    name: String,
    pose: Pose,
    scale: Vec3,
    network: Option<NetworkObject>,
    components: HashMap<String, Value>,
    /// The networked object that it is or that it is in, by its id in the file.
    inside: Option<String>,
    rigidbody: Option<Rigidbody>,
    collider: Option<Collider>,
    character: Option<Character>,
    joint: Option<Joint>,
    geometry: Option<Arc<Geometry>>,
}

/// Everything in the game, and what game code changes it with. Players see each change.
///
/// Objects have numbers that are never used again. It is no error to use one that is gone: changes
/// do nothing, and what is asked about it is zero or [`Value::Null`].
pub struct World {
    files: Files,
    types: ComponentTypes,
    scene: String,
    player_prefab: Option<String>,
    physics: Physics,
    objects: BTreeMap<ObjectId, Object>,
    players: BTreeMap<PlayerId, PlayerInfo>,
    prefabs: HashMap<String, Arc<SceneFile>>,
    meshes: HashMap<String, Arc<Geometry>>,
    spawn_points: Vec<Pose>,
    next_spawn_point: usize,
    last_id: ObjectId,
    tick: u64,
    outbox: Vec<(Audience, ServerMessage)>,
    pub(crate) events: VecDeque<Event>,
    pub(crate) kicks: Vec<(PlayerId, String)>,
}

impl World {
    pub(crate) fn new(config: &Config, types: ComponentTypes) -> Result<Self> {
        let files = Files::new(config);
        let file = SceneFile::load(&files, &config.scene)?;
        let mut world = Self {
            files,
            types,
            scene: config.scene.clone(),
            player_prefab: config.player_prefab.clone(),
            physics: Physics::new(file.settings.gravity),
            objects: BTreeMap::new(),
            players: BTreeMap::new(),
            prefabs: HashMap::new(),
            meshes: HashMap::new(),
            spawn_points: Vec::new(),
            next_spawn_point: 0,
            last_id: 0,
            tick: 0,
            outbox: Vec::new(),
            events: VecDeque::new(),
            kicks: Vec::new(),
        };
        let poses = file.poses(None)?;
        for object in file.enabled() {
            if object.tags.iter().any(|tag| tag == SPAWN_POINT) {
                world.spawn_points.push(poses[&object.id]);
            }
        }
        let plan = world.plan(&file, None)?;
        world.build(plan, 0, &Vars::new(), |id| Source::Scene(id.to_string()));
        Ok(world)
    }

    // --- Time and players ------------------------------------------------------------------------

    /// Seconds since the server started.
    pub fn time(&self) -> f64 {
        self.tick as f64 * f64::from(STEP)
    }

    /// Path of the scene below the `public` folder.
    pub fn scene(&self) -> &str {
        &self.scene
    }

    pub fn players(&self) -> impl Iterator<Item = &PlayerInfo> {
        self.players.values()
    }

    pub fn player(&self, player: PlayerId) -> Option<&PlayerInfo> {
        self.players.get(&player)
    }

    /// Ends the connection of a player, whose game shows the reason.
    pub fn kick(&mut self, player: PlayerId, reason: impl Into<String>) {
        self.kicks.push((player, reason.into()));
    }

    // --- Objects ---------------------------------------------------------------------------------

    /// Creates a prefab in all games.
    pub fn spawn(&mut self, spawn: Spawn) -> Result<ObjectId> {
        let path = &spawn.prefab;
        if spawn.owner != 0 && !self.players.contains_key(&spawn.owner) {
            return Err(format!("Player {}, who should own {path}, is not here", spawn.owner).into());
        }
        let file = match self.prefabs.get(path) {
            Some(file) => file.clone(),
            None => {
                let file = Arc::new(SceneFile::load(&self.files, path)?);
                self.prefabs.insert(path.clone(), file.clone());
                file
            }
        };
        let first = file.objects.first().filter(|object| object.enabled);
        let first = first.ok_or_else(|| format!("{path} is empty or disabled"))?;
        let mut root = first.pose()?;
        root.position = spawn.position;
        if let Some(rotation) = spawn.rotation {
            root.rotation = rotation;
        }
        let plan = self.plan(&file, Some(root))?;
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
    pub fn next_spawn_point(&mut self) -> Pose {
        if self.spawn_points.is_empty() {
            return Pose::default();
        }
        let point = self.spawn_points[self.next_spawn_point % self.spawn_points.len()];
        self.next_spawn_point += 1;
        point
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
        self.outbox
            .push((Audience::All, ServerMessage::Despawn { id }));
        self.events.push_back(Event::Despawned(id));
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
        if let Some(body) = object.body {
            self.physics.set_remote(body, object.is_moved_by_owner());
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
        if let Some(object) = self.objects.get_mut(&id) {
            if object.vars.get(name) != Some(&value) {
                object.vars.insert(name.to_string(), value.clone());
                object.changes.insert(name.to_string(), value);
            }
        }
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

    /// What the owner holds down, as it gave `network.sendInput`. Null until it did.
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
            object.place(&mut self.physics);
        }
    }

    pub fn set_rotation(&mut self, id: ObjectId, rotation: Quat) {
        let Some(rotation) = normalize_rotation(rotation) else {
            return;
        };
        if let Some(object) = self.objects.get_mut(&id) {
            object.pose.rotation = rotation;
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
            let rotation = object.pose.rotation;
            if let Some(body) = object.body {
                self.physics.teleport(body, position, rotation);
            }
            if object.is_moved_by_owner() {
                object.deaf_until = self.tick as f64 * f64::from(STEP) + TELEPORT_TIME;
                let message = ServerMessage::Teleport {
                    id,
                    position,
                    rotation,
                };
                self.outbox.push((Audience::One(object.owner), message));
            }
        }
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

    pub fn is_grounded(&self, id: ObjectId) -> bool {
        self.body(id)
            .is_some_and(|body| self.physics.is_grounded(body))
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

    fn plan(&mut self, file: &SceneFile, root: Option<Pose>) -> Result<Vec<Planned>> {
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
        for part in plan {
            let is_networked = part.network.is_some();
            if let Some(settings) = part.network {
                self.last_id += 1;
                ids.insert(part.id.clone(), self.last_id);
                spawned.push(self.last_id);
                let object = Object {
                    source: source(&part.id),
                    name: part.name.clone(),
                    settings,
                    components: part.components,
                    owner,
                    pose: part.pose,
                    scale: part.scale,
                    body: None,
                    parts: Vec::new(),
                    vars: vars.clone(),
                    changes: Vars::new(),
                    input: Value::Null,
                    input_seq: 0,
                    sent: None,
                    jumped: false,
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
                    self.physics.set_remote(body, object.is_moved_by_owner());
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
        for &id in &spawned {
            if let Some(object) = self.spawn_data(id) {
                self.outbox
                    .push((Audience::All, ServerMessage::Spawn { object }));
            }
            self.events.push_back(Event::Spawned(id));
        }
        spawned.first().copied().unwrap_or(0)
    }

    fn spawn_data(&self, id: ObjectId) -> Option<SpawnData> {
        let object = self.objects.get(&id)?;
        let (prefab, scene) = match &object.source {
            Source::Prefab(path) => (Some(path.clone()), None),
            Source::Scene(id) => (None, Some(id.clone())),
        };
        Some(SpawnData {
            id,
            prefab,
            scene,
            owner: object.owner,
            authority: object.settings.authority,
            position: object.pose.position,
            rotation: object.pose.rotation,
            scale: object.scale,
            vars: object.vars.clone(),
        })
    }

    /// All that a new player has to know.
    pub(crate) fn spawn_messages(&self) -> Vec<ServerMessage> {
        let data = self.objects.keys().filter_map(|&id| self.spawn_data(id));
        data.map(|object| ServerMessage::Spawn { object }).collect()
    }

    pub(crate) fn add_player(&mut self, player: PlayerInfo) {
        self.outbox.push((
            Audience::Except(player.id),
            ServerMessage::Join {
                player: player.clone(),
            },
        ));
        self.players.insert(player.id, player);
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
        if let Some(object) = self.objects.get_mut(&id) {
            if !object.changes.is_empty() {
                let vars = std::mem::take(&mut object.changes);
                self.outbox
                    .push((Audience::All, ServerMessage::Vars { id, vars }));
            }
        }
    }

    pub(crate) fn send_all_changes(&mut self) {
        for id in self.objects() {
            self.send_changes(id);
        }
    }

    pub(crate) fn take_outbox(&mut self) -> Vec<(Audience, ServerMessage)> {
        std::mem::take(&mut self.outbox)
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
        self.outbox
            .push((Audience::Except(player), ServerMessage::Vars { id, vars }));
    }

    pub(crate) fn receive_input(&mut self, player: PlayerId, id: ObjectId, seq: u32, data: Value) {
        if let Some(object) = self.objects.get_mut(&id) {
            if object.owner == player && seq > object.input_seq {
                object.input_seq = seq;
                object.input = data;
            }
        }
    }

    /// Lets physics go on by one tick.
    pub(crate) fn step(&mut self) {
        for object in self.objects.values() {
            let Pose {
                position, rotation, ..
            } = object.pose;
            if let Some(body) = object.body {
                if self.physics.is_follower(body) || self.physics.is_character(body) {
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
        self.events.extend(touches.into_iter().map(Event::Touched));
    }

    /// Where objects are now, if games do not know that yet, each with the player who said so, or 0.
    pub(crate) fn take_transforms(&mut self) -> Vec<(PlayerId, Transform)> {
        let now = self.time();
        let mut transforms = Vec::new();
        for (&id, object) in &mut self.objects {
            if let Some(transform) = object.outgoing(id, now) {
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

    /// Puts its body where it is now, unless that follows by itself.
    fn place(&self, physics: &mut Physics) {
        if let Some(body) = self.body.filter(|&body| !physics.is_follower(body)) {
            physics.teleport(body, self.pose.position, self.pose.rotation);
        }
    }

    fn outgoing(&mut self, id: ObjectId, now: f64) -> Option<Transform> {
        let settings = &self.settings;
        if !settings.sync_position && !settings.sync_rotation && !settings.sync_scale {
            return None;
        }
        let Pose {
            position, rotation, ..
        } = self.pose;
        let is_moved = self.jumped
            || self.sent.as_ref().map_or(true, |sent| {
                (settings.sync_position && differs(&position, &sent.position))
                    || (settings.sync_rotation && differs(&rotation, &sent.rotation))
                    || (settings.sync_scale && differs(&self.scale, &sent.scale))
            });
        let repeats = match &self.sent {
            _ if is_moved => REPEATS,
            Some(sent) if sent.repeats > 0 || now - sent.time >= REFRESH => sent.repeats - 1,
            _ => return None,
        };
        self.sent = Some(Sent {
            position,
            rotation,
            scale: self.scale,
            time: now,
            repeats,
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

/// Whether a position, rotation or scale differs enough to send it.
fn differs(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).any(|(a, b)| (a - b).abs() > 0.0001)
}
