use crate::config::Config;
use crate::kinds::ScriptedSteps;
use crate::movement::Movements;
use crate::packages::Packages;
use crate::scene::Pose;
use crate::scope::Scope;
use crate::world::World;
use easel_net::{ObjectId, PlayerId, Result, Value};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The rules of a game: what is not about one object. Everything is optional.
#[allow(unused_variables)]
pub trait Game {
    /// The scene is there, and nobody has joined yet.
    fn start(&mut self, world: &mut World) {}

    /// Runs in each step, 60 times a second or as often as [`World::tick_rate`] says, before physics.
    fn tick(&mut self, world: &mut World, dt: f32) {}

    /// Says whether someone may join. The error is shown to them.
    ///
    /// * `data` - What their game gave `network.connect`, such as a password.
    fn accept(
        &mut self,
        world: &World,
        name: &str,
        data: &Value,
    ) -> std::result::Result<(), String> {
        Ok(())
    }

    /// A player is in the game. By default they get the `playerPrefab` of `server.json`.
    fn joined(&mut self, world: &mut World, player: PlayerId) {
        if world.has_player_prefab() {
            if let Err(error) = world.spawn_player(player) {
                eprintln!("Player {player} has no character: {error}");
            }
        }
    }

    /// A player is about to go, along with the prefabs they own.
    fn left(&mut self, world: &mut World, player: PlayerId) {}

    /// A game called `app.network.call(name, args)`. Do not trust what is in it.
    fn rpc(&mut self, world: &mut World, from: PlayerId, name: &str, args: &Value) {}
}

/// What one networked object does. The server makes one for every object whose Network Object names
/// it as its behaviour, so its fields are the state of that object. Everything is optional.
#[allow(unused_variables)]
pub trait Behaviour {
    /// It was spawned, or the server started with it in the scene.
    fn spawned(&mut self, world: &mut World, id: ObjectId) {}

    /// Runs in each step, 60 times a second or as often as [`World::tick_rate`] says, before physics.
    fn tick(&mut self, world: &mut World, id: ObjectId, dt: f32) {}

    /// A game called `entity.network.call(name, args)`. Any player can do that for any object, so
    /// compare `from` with [`World::owner`] where that matters.
    fn rpc(&mut self, world: &mut World, id: ObjectId, from: PlayerId, name: &str, args: &Value) {}

    /// Its collider began to touch another, or one of them is a trigger that the other entered.
    ///
    /// * `other` - 0 for scenery.
    fn touched(&mut self, world: &mut World, id: ObjectId, other: ObjectId, is_trigger: bool) {}

    /// They no longer touch, or the other was despawned.
    fn released(&mut self, world: &mut World, id: ObjectId, other: ObjectId, is_trigger: bool) {}

    /// It belongs to someone else now. [`World::owner`] is the new owner.
    fn owner_changed(&mut self, world: &mut World, id: ObjectId, old: PlayerId) {}

    /// It is gone from the world already.
    fn despawned(&mut self, world: &mut World, id: ObjectId) {}
}

/// What a component of a package does on the server. The server makes one for every networked object
/// that has the component, so its fields are the state of it. It is like a [`Behaviour`], which stays
/// free for the game, but its variables and calls are those of the package: see [`Scope`].
///
/// Everything is optional. [`World::component`] tells what the component has in its fields in Easel.
#[allow(unused_variables)]
pub trait Component {
    /// Its object was spawned, or the server started with it in the scene.
    fn spawned(&mut self, world: &mut Scope, id: ObjectId) {}

    /// Runs in each step, 60 times a second or as often as [`World::tick_rate`] says, before the code of the
    /// game and physics.
    fn tick(&mut self, world: &mut Scope, id: ObjectId, dt: f32) {}

    /// A game called `entity.network.scope(<package>).call(name, args)`. Any player can do that for any
    /// object, so compare `from` with [`World::owner`] where that matters, and do not trust `args`.
    fn rpc(&mut self, world: &mut Scope, id: ObjectId, from: PlayerId, name: &str, args: &Value) {}

    /// The collider of its object began to touch another, or one of them is a trigger that the other
    /// entered.
    ///
    /// * `other` - 0 for scenery.
    fn touched(&mut self, world: &mut Scope, id: ObjectId, other: ObjectId, is_trigger: bool) {}

    /// They no longer touch, or the other was despawned.
    fn released(&mut self, world: &mut Scope, id: ObjectId, other: ObjectId, is_trigger: bool) {}

    /// Its object belongs to someone else now. [`World::owner`] is the new owner.
    fn owner_changed(&mut self, world: &mut Scope, id: ObjectId, old: PlayerId) {}

    /// Its object is gone from the world already.
    fn despawned(&mut self, world: &mut Scope, id: ObjectId) {}
}

/// What a package does on the server that is not about one object. The server has one of it. Everything
/// is optional, and runs before the same function of the [`Game`].
#[allow(unused_variables)]
pub trait System {
    /// The scene is there, and nobody has joined yet.
    fn start(&mut self, world: &mut Scope) {}

    /// Runs in each step, 60 times a second or as often as [`World::tick_rate`] says, before physics.
    fn tick(&mut self, world: &mut Scope, dt: f32) {}

    /// A player is in the game, but does not have their character yet.
    fn joined(&mut self, world: &mut Scope, player: PlayerId) {}

    /// A player is about to go, along with the prefabs they own.
    fn left(&mut self, world: &mut Scope, player: PlayerId) {}

    /// A game called `app.network.scope(<package>).call(name, args)`. Do not trust what is in it.
    fn rpc(&mut self, world: &mut Scope, from: PlayerId, name: &str, args: &Value) {}
}

/// Runs the scripts of a game that have rules. There is one for each running game, and it hears of all
/// objects and players. The code of packages runs before it, and that of the game after it.
#[allow(unused_variables)]
pub trait Scripts {
    /// Whether a call or variable belongs to a script. Players can only call those, and never set them or
    /// let other games believe that the server said them.
    fn owns(&self, name: &str) -> bool;

    /// The scripts that say how characters move, as `rules/movement.js` describes them, and what takes
    /// their steps. Asked before the world is there.
    fn movements(&mut self) -> Option<(String, Rc<dyn ScriptedSteps>)> {
        None
    }

    /// A scene is there, and nobody is in it. After [`Scripts::stop`], this is another one.
    fn start(&mut self, world: &mut World) {}

    /// The scene is about to go, and all that scripts know of it. They hear nothing else about it.
    fn stop(&mut self, world: &mut World) {}

    /// In each step, before physics.
    fn tick(&mut self, world: &mut World, dt: f32) {}

    /// Sets the variables that changed. Right before they are sent.
    fn flush(&mut self, world: &mut World) {}

    fn spawned(&mut self, world: &mut World, id: ObjectId) {}
    /// * `last` - Where it was, with the scale that [`World::scale`] gave.
    fn despawned(&mut self, world: &mut World, id: ObjectId, last: Pose) {}
    fn owner_changed(&mut self, world: &mut World, id: ObjectId, old: PlayerId) {}

    /// * `other` - 0 for scenery. It can be despawned already when a touch ends.
    fn touched(&mut self, world: &mut World, id: ObjectId, other: ObjectId, touch: Contact) {}

    fn joined(&mut self, world: &mut World, player: PlayerId) {}
    fn left(&mut self, world: &mut World, player: PlayerId) {}

    /// A player calls something that [`Scripts::owns`]. Nothing about it is checked yet.
    fn called(
        &mut self,
        world: &mut World,
        id: ObjectId,
        from: PlayerId,
        name: &str,
        args: &Value,
    ) {
    }
}

/// How two objects touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    /// False when it ends.
    pub started: bool,
    /// Whether one of them is a trigger.
    pub is_trigger: bool,
}

pub(crate) type Make<T> = Arc<dyn Fn() -> Box<T> + Send + Sync>;
type MakeScripts = dyn Fn(&Config) -> Result<Option<Box<dyn Scripts>>> + Send + Sync;

/// Makes the code of a game and its packages, for each server that runs them.
#[derive(Clone)]
pub struct Code {
    pub(crate) game: Make<dyn Game>,
    pub(crate) behaviours: HashMap<String, Make<dyn Behaviour>>,
    pub(crate) packages: Packages,
    pub(crate) movements: Movements,
    pub(crate) scripts: Option<Arc<MakeScripts>>,
}

impl Code {
    pub fn new<G: Game + 'static>(
        make: impl Fn() -> G + Send + Sync + 'static,
        packages: Packages,
    ) -> Self {
        Self {
            game: Arc::new(move || Box::new(make())),
            behaviours: HashMap::new(),
            packages,
            movements: Movements::default(),
            scripts: None,
        }
    }

    /// Adds the code of objects whose Network Object has this behaviour.
    pub fn add_behaviour<B: Behaviour + 'static>(
        &mut self,
        name: &str,
        make: impl Fn() -> B + Send + Sync + 'static,
    ) {
        self.behaviours
            .insert(name.to_string(), Arc::new(move || Box::new(make())));
    }

    pub fn set_packages(&mut self, packages: Packages) {
        self.packages = packages;
    }

    /// Says how predicted objects move.
    pub fn set_movements(&mut self, movements: Movements) {
        self.movements = movements;
    }

    /// Runs scripts with what this gives. Every game gets a new one, or none if it has no scripts with rules.
    pub fn set_scripts(
        &mut self,
        make: impl Fn(&Config) -> Result<Option<Box<dyn Scripts>>> + Send + Sync + 'static,
    ) {
        self.scripts = Some(Arc::new(make));
    }

    pub fn packages(&self) -> &Packages {
        &self.packages
    }
}
