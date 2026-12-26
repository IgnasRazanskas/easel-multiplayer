use crate::code::{Behaviour, Code, Component, Contact, Game, Scripts, System};
use crate::config::Config;
use crate::files::Files;
use crate::kinds::Kinds;
use crate::level::Level;
use crate::loader::Loader;
use crate::physics::Touch;
use crate::rate::TickRate;
use crate::scene::Pose;
use crate::scope::Scope;
use crate::world::{Audience, Event, Hears, World};
use easel_net::packet::{Answer, Inputs};
use easel_net::{
    ClientMessage, ObjectId, PlayerId, PlayerInfo, Result, RpcTarget, ServerMessage, Transform,
    Value,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The code of a component on one object.
struct Attached {
    package: Arc<str>,
    code: Box<dyn Component>,
}

/// A package with what it does for the whole game.
struct Running {
    package: Arc<str>,
    systems: Vec<Box<dyn System>>,
}

/// A running game with its code. It neither knows how players are connected nor what time it is: who
/// uses it gives it what games say, and sends them what it has for them.
///
/// The code of packages runs before that of the game, and that of a package after those it needs.
pub struct Simulation {
    config: Config,
    code: Code,
    game: Box<dyn Game>,
    packages: Vec<Running>,
    components: BTreeMap<ObjectId, Vec<Attached>>,
    behaviours: BTreeMap<ObjectId, Box<dyn Behaviour>>,
    scripts: Option<Box<dyn Scripts>>,
    world: World,
}

fn running(code: &Code) -> Vec<Running> {
    let packages = code.packages.iter().map(|package| {
        let (package, systems) = package.start();
        Running { package, systems }
    });
    packages.collect()
}

impl Simulation {
    pub fn new(config: &Config, code: &Code) -> Result<Self> {
        Self::start(config, code, Files::new(config))
    }

    /// Only has these files, and does not read any itself.
    pub fn with_files(
        config: &Config,
        code: &Code,
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Result<Self> {
        let mut given = Files::given();
        for (path, bytes) in files {
            given.add(&path, bytes);
        }
        Self::start(config, code, given)
    }

    fn start(config: &Config, code: &Code, files: Files) -> Result<Self> {
        let scripts = code.scripts.as_ref().map(|make| make(config));
        let mut scripts = scripts.transpose()?.flatten();
        let mut kinds = Kinds::new(code.movements.clone());
        if let Some((described, steps)) = scripts.as_mut().and_then(|own| own.movements()) {
            kinds.add_scripts(&described, steps)?;
        }
        let rate = TickRate::of(&files)?;
        let level = Level::read(Loader::new(files, code.packages.types()), &config.scene)?;
        let mut simulation = Self {
            config: config.clone(),
            code: code.clone(),
            game: (code.game)(),
            packages: running(code),
            components: BTreeMap::new(),
            behaviours: BTreeMap::new(),
            scripts,
            world: World::new(config, level, kinds, rate),
        };
        simulation.begin();
        Ok(simulation)
    }

    /// Lets the code begin in a scene that is new to it.
    fn begin(&mut self) {
        self.with_systems(None, |system, world| system.start(world));
        self.with_scripts(|scripts, world| scripts.start(world));
        self.game.start(&mut self.world);
        self.dispatch();
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// The names of the packages that have code here.
    pub fn packages(&self) -> Vec<String> {
        self.code.packages.names().map(str::to_string).collect()
    }

    /// Goes on by one step, as long as [`World::tick_rate`] says.
    pub fn tick(&mut self) {
        let dt = self.world.rate().dt();
        self.with_systems(None, |system, world| system.tick(world, dt));
        self.with_scripts(|scripts, world| scripts.tick(world, dt));
        self.game.tick(&mut self.world, dt);
        self.dispatch();
        let ids: Vec<ObjectId> = self.components.keys().copied().collect();
        for id in ids {
            self.with_components(id, None, |component, world| component.tick(world, id, dt));
        }
        let ids: Vec<ObjectId> = self.behaviours.keys().copied().collect();
        for id in ids {
            self.with_behaviour(id, |behaviour, world| behaviour.tick(world, id, dt));
        }
        self.dispatch();
        self.world.step();
        self.dispatch();
    }

    // --- Another scene ---------------------------------------------------------------------------

    /// Whether game code asked for another scene with [`World::load_scene`]. After the messages of this step, call
    /// [`Simulation::stop`], send what that made too, and call [`Simulation::start_next`].
    pub fn is_over(&self) -> bool {
        self.world.is_over()
    }

    /// Lets the scripts of this scene end. They can still say something.
    pub fn stop(&mut self) {
        self.with_scripts(|scripts, world| scripts.stop(world));
        self.world.events.clear(); // for objects that nobody plays with anymore
    }

    /// Starts the scene that was asked for, with everything new but the players. They load it, and are told of
    /// it like those who join: see [`Simulation::enter`].
    pub fn start_next(&mut self) {
        self.world.start_next(&self.config);
        self.game = (self.code.game)();
        self.packages = running(&self.code);
        self.components.clear();
        self.behaviours.clear();
        self.begin();
    }

    // --- Players ---------------------------------------------------------------------------------

    /// Whether the game lets someone in, or what to tell them.
    pub fn accept(&mut self, name: &str, data: &Value) -> std::result::Result<(), String> {
        self.game.accept(&self.world, name, data)
    }

    /// Adds a player, whom the others hear about. Until their game has the scene, that is all.
    pub fn add_player(&mut self, player: PlayerInfo) {
        self.world.add_player(player);
    }

    /// The game of a player has the scene. Send it [`Simulation::spawn_messages`], and then call
    /// [`Simulation::joined`].
    pub fn enter(&mut self, player: PlayerId) {
        self.world.enter(player);
    }

    /// Whether a player gets a message for its audience. While they load the scene, they only hear of other players.
    pub fn is_heard_by(&self, player: PlayerId, message: &ServerMessage) -> bool {
        let is_about_players =
            matches!(message, ServerMessage::Join { .. } | ServerMessage::Leave { .. });
        is_about_players || self.world.player(player).is_some()
    }

    /// All that a new player has to know.
    pub fn spawn_messages(&self) -> Vec<ServerMessage> {
        self.world.spawn_messages()
    }

    /// Lets game code welcome a player.
    pub fn joined(&mut self, player: PlayerId) {
        self.with_systems(None, |system, world| system.joined(world, player));
        self.with_scripts(|scripts, world| scripts.joined(world, player));
        self.game.joined(&mut self.world, player);
        self.dispatch();
    }

    /// Takes away a player with what is theirs.
    pub fn leave(&mut self, player: PlayerId) {
        // Game code never heard of one who was not in the scene yet.
        if self.world.player(player).is_some() {
            self.with_systems(None, |system, world| system.left(world, player));
            self.with_scripts(|scripts, world| scripts.left(world, player));
            self.game.left(&mut self.world, player);
            self.dispatch();
        }
        self.world.remove_player(player);
        self.dispatch();
    }

    /// Takes what the game of a player says. A broken or modified one can say anything.
    pub fn receive(&mut self, player: PlayerId, message: ClientMessage) {
        match message {
            ClientMessage::Rpc { id, name, args, to } => self.call(player, id, name, args, to),
            ClientMessage::Vars { id, mut vars } => {
                // Those of packages and scripts are for their code here, which may trust them.
                vars.retain(|name, _| !self.is_of_code(name));
                if !vars.is_empty() {
                    self.world.receive_vars(player, id, vars);
                }
            }
            ClientMessage::Input { id, seq, data } => {
                self.world.receive_input(player, id, seq, data);
            }
            ClientMessage::Hello { .. }
            | ClientMessage::Ping { .. }
            | ClientMessage::Entered { .. } => {}
        }
    }

    pub fn receive_transforms(&mut self, player: PlayerId, transforms: &[Transform]) {
        self.world.receive_transforms(player, transforms);
    }

    /// What the game of a player says that they held down, for a predicted character.
    pub fn receive_inputs(&mut self, player: PlayerId, inputs: Inputs) {
        self.world.receive_inputs(player, inputs);
    }

    fn call(&mut self, from: PlayerId, id: ObjectId, name: String, args: Value, to: RpcTarget) {
        let audience = match to {
            RpcTarget::Server => {
                self.world.events.push_back(Event::Rpc {
                    id,
                    name,
                    args,
                    from,
                });
                return self.dispatch();
            }
            RpcTarget::All => Audience::All,
            RpcTarget::Others => Audience::Except(from),
            RpcTarget::Owner => Audience::One(from),
        };
        // What games hear from a package or script with code here is what that code says.
        if !self.is_of_code(&name) && self.world.has_authority(from, id) {
            self.world.send_call(audience, id, &name, args, from);
        }
    }

    /// Whether only the code of a package or script here may use a name.
    fn is_of_code(&self, name: &str) -> bool {
        let scripts = self.scripts.as_ref();
        self.code.packages.owner_of(name).is_some() || scripts.is_some_and(|s| s.owns(name))
    }

    // --- For players -----------------------------------------------------------------------------

    /// Makes messages of the variables that were set since the last time.
    pub fn send_vars(&mut self) {
        self.with_scripts(|scripts, world| scripts.flush(world));
        self.world.send_all_changes();
    }

    /// Whether players only hear of what is near them.
    pub fn has_views(&self) -> bool {
        self.world.has_views()
    }

    /// Which objects of the scene are gone, for a game that is told so little that it could not know.
    pub fn gone(&self) -> Option<Vec<String>> {
        self.world.gone()
    }

    /// Messages about what came near players and what is far away now, for each whose turn it is. Those of
    /// [`Simulation::take_messages`] come before.
    pub fn look(&mut self) -> Vec<(PlayerId, Vec<ServerMessage>)> {
        self.world.look(None)
    }

    /// The same for one player at once.
    pub fn look_for(&mut self, player: PlayerId) -> Vec<ServerMessage> {
        let messages = self.world.look(Some(player)).into_iter();
        messages.flat_map(|(_, messages)| messages).collect()
    }

    /// What a player gets of a message for them. Ask once for each message, in the order in which they are
    /// sent.
    pub fn hears(&mut self, player: PlayerId, message: &ServerMessage) -> Hears {
        self.world.hears(player, message)
    }

    /// Whether a player hears where an object is.
    pub fn knows(&self, player: PlayerId, id: ObjectId) -> bool {
        self.world.knows(player, id)
    }

    /// What to send, and to whom.
    pub fn take_messages(&mut self) -> Vec<(Audience, ServerMessage)> {
        self.world.take_outbox()
    }

    /// Where objects are now, if games do not know that yet, each with the player who said so, or 0.
    pub fn take_transforms(&mut self) -> Vec<(PlayerId, Transform)> {
        self.world.take_transforms()
    }

    /// Where predicted characters were, for the players who predict them.
    pub fn take_answers(&mut self) -> Vec<(PlayerId, Answer)> {
        self.world.take_answers()
    }

    /// Whose connection has to end, and why.
    pub fn take_kicks(&mut self) -> Vec<(PlayerId, String)> {
        std::mem::take(&mut self.world.kicks)
    }

    // --- Game code -------------------------------------------------------------------------------

    fn with_scripts(&mut self, action: impl FnOnce(&mut dyn Scripts, &mut World)) {
        if let Some(scripts) = &mut self.scripts {
            action(scripts.as_mut(), &mut self.world);
        }
    }

    /// * `package` - None for those of all packages.
    fn with_systems(
        &mut self,
        package: Option<&str>,
        mut action: impl FnMut(&mut dyn System, &mut Scope),
    ) {
        for running in &mut self.packages {
            if package.is_some_and(|name| name != &*running.package) {
                continue;
            }
            for system in &mut running.systems {
                action(system.as_mut(), &mut self.world.scope(&running.package));
            }
        }
    }

    /// Runs code of components as long as their object is there.
    ///
    /// * `package` - None for those of all packages.
    fn with_components(
        &mut self,
        id: ObjectId,
        package: Option<&str>,
        mut action: impl FnMut(&mut dyn Component, &mut Scope),
    ) {
        for Attached { package: own, code } in self.components.get_mut(&id).into_iter().flatten() {
            if !self.world.exists(id) {
                return;
            }
            if package.map_or(true, |name| name == &**own) {
                action(code.as_mut(), &mut self.world.scope(own));
            }
        }
    }

    fn with_behaviour(
        &mut self,
        id: ObjectId,
        action: impl FnOnce(&mut dyn Behaviour, &mut World),
    ) {
        // Other code may have despawned it in this tick.
        if let Some(behaviour) = self.behaviours.get_mut(&id) {
            if self.world.exists(id) {
                action(behaviour.as_mut(), &mut self.world);
            }
        }
    }

    /// Tells game code what happened, and what happens because of that, until it is quiet.
    fn dispatch(&mut self) {
        while let Some(event) = self.world.events.pop_front() {
            match event {
                Event::Spawned(id) => self.spawned(id),
                Event::Despawned(id, last) => self.despawned(id, last),
                Event::OwnerChanged(id, old) => {
                    self.with_components(id, None, |c, world| c.owner_changed(world, id, old));
                    self.with_scripts(|s, world| s.owner_changed(world, id, old));
                    self.with_behaviour(id, |b, world| b.owner_changed(world, id, old));
                }
                Event::Touched(touch) => {
                    self.touched(&touch, touch.a, touch.b);
                    self.touched(&touch, touch.b, touch.a);
                }
                Event::Rpc {
                    id,
                    name,
                    args,
                    from,
                } => self.called(id, from, &name, &args),
            }
        }
    }

    fn spawned(&mut self, id: ObjectId) {
        if !self.world.exists(id) {
            return; // it is gone again already
        }
        let packages = self.code.packages.iter();
        let has = |kind: &str| self.world.component(id, kind).is_some();
        let attached = packages.flat_map(|package| package.attach(has));
        let attached = attached.map(|(package, code)| Attached { package, code });
        let attached: Vec<Attached> = attached.collect();
        if !attached.is_empty() {
            self.components.insert(id, attached);
            self.with_components(id, None, |component, world| component.spawned(world, id));
        }

        self.with_scripts(|scripts, world| scripts.spawned(world, id));
        let name = self.world.behaviour(id);
        if name.is_empty() {
            return;
        }
        let Some(make) = self.code.behaviours.get(name) else {
            eprintln!(
                "\"{}\" has the behaviour \"{name}\", which main.rs does not add",
                self.world.name(id)
            );
            return;
        };
        self.behaviours.insert(id, make());
        self.with_behaviour(id, |behaviour, world| behaviour.spawned(world, id));
    }

    fn despawned(&mut self, id: ObjectId, last: Pose) {
        for Attached { package, mut code } in self.components.remove(&id).into_iter().flatten() {
            code.despawned(&mut self.world.scope(&package), id);
        }
        self.with_scripts(|scripts, world| scripts.despawned(world, id, last));
        if let Some(mut behaviour) = self.behaviours.remove(&id) {
            behaviour.despawned(&mut self.world, id);
        }
    }

    fn touched(&mut self, touch: &Touch, id: ObjectId, other: ObjectId) {
        let &Touch {
            started, trigger, ..
        } = touch;
        self.with_components(id, None, |component, world| {
            if started {
                component.touched(world, id, other, trigger);
            } else {
                component.released(world, id, other, trigger);
            }
        });
        let contact = Contact {
            started,
            is_trigger: trigger,
        };
        self.with_scripts(|scripts, world| scripts.touched(world, id, other, contact));
        self.with_behaviour(id, |behaviour, world| {
            if started {
                behaviour.touched(world, id, other, trigger);
            } else {
                behaviour.released(world, id, other, trigger);
            }
        });
    }

    /// Only the script or package that a name belongs to hears a call, or otherwise only the game.
    fn called(&mut self, id: ObjectId, from: PlayerId, name: &str, args: &Value) {
        if let Some(scripts) = self.scripts.as_mut().filter(|s| s.owns(name)) {
            return scripts.called(&mut self.world, id, from, name, args);
        }
        match (self.code.packages.owner_of(name), id) {
            (Some((package, name)), 0) => {
                self.with_systems(Some(&package), |s, world| s.rpc(world, from, name, args));
            }
            (Some((package, name)), _) => {
                self.with_components(id, Some(&package), |component, world| {
                    component.rpc(world, id, from, name, args);
                });
            }
            (None, 0) => self.game.rpc(&mut self.world, from, name, args),
            (None, _) => self.with_behaviour(id, |b, world| b.rpc(world, id, from, name, args)),
        }
    }
}
