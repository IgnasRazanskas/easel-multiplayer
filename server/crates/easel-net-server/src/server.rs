use crate::config::Config;
use crate::physics::{Touch, STEP, TICK_RATE};
use crate::world::{Audience, Event, World};
use easel_net::packet::{channel_of, decode, encode, encode_quick, encode_transforms};
use easel_net::{
    ClientMessage, Error, ObjectId, Packet, PeerId, PlayerId, PlayerInfo, RpcTarget, ServerEvent,
    ServerMessage, ServerTransport, Transform, Value, PROTOCOL_VERSION,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long a connection may take to say who it is.
const HELLO_TIME: Duration = Duration::from_secs(10);
/// A server that is further behind than this skips time instead of catching up.
const MAX_BEHIND: Duration = Duration::from_millis(250);
/// How long the last messages get when the server ends.
const CLOSE_TIME: Duration = Duration::from_millis(300);
const MAX_NAME: usize = 32;

/// The rules of a game: what is not about one object. Everything is optional.
#[allow(unused_variables)]
pub trait Game {
    /// The scene is there, and nobody has joined yet.
    fn start(&mut self, world: &mut World) {}

    /// Runs 60 times a second, before physics.
    fn tick(&mut self, world: &mut World, dt: f32) {}

    /// Says whether someone may join. The error is shown to them.
    ///
    /// * `data` - What their game gave `network.connect`, such as a password.
    fn accept(&mut self, world: &World, name: &str, data: &Value) -> Result<(), String> {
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

    /// Runs 60 times a second, before physics.
    fn tick(&mut self, world: &mut World, id: ObjectId, dt: f32) {}

    /// A game called `entity.network.call(name, args)`. Any player can do that for any object, so
    /// compare `from` with [`World::owner`] where that matters.
    fn rpc(&mut self, world: &mut World, id: ObjectId, from: PlayerId, name: &str, args: &Value) {}

    /// Its collider began to touch another, or one of them is a trigger that the other entered.
    ///
    /// * `other` - 0 for scenery.
    fn touched(&mut self, world: &mut World, id: ObjectId, other: ObjectId, is_trigger: bool) {}

    /// They no longer touch. Not called when one of them was despawned.
    fn released(&mut self, world: &mut World, id: ObjectId, other: ObjectId, is_trigger: bool) {}

    /// It belongs to someone else now. [`World::owner`] is the new owner.
    fn owner_changed(&mut self, world: &mut World, id: ObjectId, old: PlayerId) {}

    /// It is gone from the world already.
    fn despawned(&mut self, world: &mut World, id: ObjectId) {}
}

type MakeGame = dyn Fn() -> Box<dyn Game> + Send + Sync;
type MakeBehaviour = dyn Fn() -> Box<dyn Behaviour> + Send + Sync;

/// Makes the code of a game, for each server that runs it.
#[derive(Clone)]
pub(crate) struct Code {
    pub game: Arc<MakeGame>,
    pub behaviours: HashMap<String, Arc<MakeBehaviour>>,
}

/// A connection: which transport it came over, and its name there.
type Link = (usize, PeerId);

struct Connection {
    since: Instant,
    player: Option<PlayerId>,
}

/// One running game. It does nothing between calls of [`Server::tick`].
pub struct Server {
    game: Box<dyn Game>,
    make: HashMap<String, Arc<MakeBehaviour>>,
    behaviours: BTreeMap<ObjectId, Box<dyn Behaviour>>,
    world: World,
    transports: Vec<Box<dyn ServerTransport>>,
    connections: HashMap<Link, Connection>,
    links: BTreeMap<PlayerId, Link>,
    last_player: PlayerId,
    max_players: usize,
    send_rate: u32,
    until_send: f32,
}

impl Server {
    pub(crate) fn new(
        config: &Config,
        code: &Code,
        transports: Vec<Box<dyn ServerTransport>>,
    ) -> Result<Self, Error> {
        let mut server = Self {
            game: (code.game)(),
            make: code.behaviours.clone(),
            behaviours: BTreeMap::new(),
            world: World::new(config)?,
            transports,
            connections: HashMap::new(),
            links: BTreeMap::new(),
            last_player: 0,
            max_players: config.max_players,
            send_rate: config.send_rate.clamp(1, TICK_RATE),
            until_send: 0.0,
        };
        server.game.start(&mut server.world);
        server.dispatch();
        Ok(server)
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// To change something from outside of game code, such as in tests.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// What players on other computers can connect to.
    pub fn addresses(&self) -> Vec<String> {
        self.transports.iter().flat_map(|t| t.addresses()).collect()
    }

    /// Runs at 60 ticks a second for as long as it is told to.
    pub fn run(&mut self, mut is_wanted: impl FnMut() -> bool) {
        let tick = Duration::from_secs_f32(STEP);
        let mut next = Instant::now();
        while is_wanted() {
            self.tick();
            next += tick;
            let now = Instant::now();
            if next > now {
                thread::sleep(next - now);
            } else if now - next > MAX_BEHIND {
                next = now;
            }
        }
    }

    /// Goes on by 1/60 of a second.
    pub fn tick(&mut self) {
        self.receive();
        self.game.tick(&mut self.world, STEP);
        self.dispatch();
        let ids: Vec<ObjectId> = self.behaviours.keys().copied().collect();
        for id in ids {
            // Another behaviour may have despawned it in this tick.
            if self.world.exists(id) {
                self.with_behaviour(id, |behaviour, world| behaviour.tick(world, id, STEP));
            }
        }
        self.dispatch();
        self.world.step();
        self.dispatch();

        self.until_send -= STEP;
        // Half a tick of tolerance, because adding up steps is not exact.
        if self.until_send <= STEP / 2.0 {
            self.until_send += 1.0 / self.send_rate as f32;
            self.world.send_all_changes();
            self.flush();
            self.send_transforms();
        } else {
            self.flush();
        }
        self.kick();
    }

    /// Tells everyone why the game ends.
    pub fn close(&mut self, reason: &str) {
        let links: Vec<Link> = self.connections.keys().copied().collect();
        for link in links {
            self.reject(link, reason);
        }
        let end = Instant::now() + CLOSE_TIME;
        while Instant::now() < end {
            for transport in &mut self.transports {
                transport.poll(&mut Vec::new());
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    // --- Game code -------------------------------------------------------------------------------

    fn with_behaviour(
        &mut self,
        id: ObjectId,
        action: impl FnOnce(&mut dyn Behaviour, &mut World),
    ) {
        if let Some(behaviour) = self.behaviours.get_mut(&id) {
            action(behaviour.as_mut(), &mut self.world);
        }
    }

    /// Tells game code what happened, and what happens because of that, until it is quiet.
    fn dispatch(&mut self) {
        while let Some(event) = self.world.events.pop_front() {
            match event {
                Event::Spawned(id) => self.spawned(id),
                Event::Despawned(id) => {
                    if let Some(mut behaviour) = self.behaviours.remove(&id) {
                        behaviour.despawned(&mut self.world, id);
                    }
                }
                Event::OwnerChanged(id, old) => {
                    self.with_behaviour(id, |b, world| b.owner_changed(world, id, old));
                }
                Event::Touched(Touch {
                    a,
                    b,
                    started,
                    trigger,
                }) => {
                    for (id, other) in [(a, b), (b, a)] {
                        self.with_behaviour(id, |behaviour, world| {
                            if !world.exists(id) {
                                return;
                            }
                            if started {
                                behaviour.touched(world, id, other, trigger);
                            } else {
                                behaviour.released(world, id, other, trigger);
                            }
                        });
                    }
                }
                Event::Rpc {
                    id: 0,
                    name,
                    args,
                    from,
                } => self.game.rpc(&mut self.world, from, &name, &args),
                Event::Rpc {
                    id,
                    name,
                    args,
                    from,
                } => {
                    self.with_behaviour(id, |b, world| {
                        if world.exists(id) {
                            b.rpc(world, id, from, &name, &args);
                        }
                    });
                }
            }
        }
    }

    fn spawned(&mut self, id: ObjectId) {
        let name = self.world.behaviour(id);
        if name.is_empty() {
            return;
        }
        let Some(make) = self.make.get(name) else {
            eprintln!(
                "\"{}\" has the behaviour \"{name}\", which main.rs does not add",
                self.world.name(id)
            );
            return;
        };
        self.behaviours.insert(id, make());
        self.with_behaviour(id, |behaviour, world| behaviour.spawned(world, id));
    }

    // --- Players ---------------------------------------------------------------------------------

    fn receive(&mut self) {
        for index in 0..self.transports.len() {
            let mut events = Vec::new();
            self.transports[index].poll(&mut events);
            for event in events {
                match event {
                    ServerEvent::Connected(peer) => {
                        let connection = Connection {
                            since: Instant::now(),
                            player: None,
                        };
                        self.connections.insert((index, peer), connection);
                    }
                    ServerEvent::Received(peer, packet) => self.read((index, peer), &packet),
                    ServerEvent::Disconnected(peer) => self.leave((index, peer)),
                }
            }
        }
        let is_late = |c: &Connection| c.player.is_none() && c.since.elapsed() > HELLO_TIME;
        let late = self.connections.iter().filter(|(_, c)| is_late(c));
        let late: Vec<Link> = late.map(|(&link, _)| link).collect();
        for link in late {
            self.reject(link, "The game did not say who it is.");
        }
    }

    fn read(&mut self, link: Link, packet: &[u8]) {
        let Some(connection) = self.connections.get(&link) else {
            return; // it was rejected already
        };
        // Broken packets are ignored: only a broken or modified game sends them.
        let message = match (decode::<ClientMessage>(packet), connection.player) {
            (Ok(Packet::Message(message)), _) => message,
            (Ok(Packet::Transforms { transforms, .. }), Some(player)) => {
                return self.world.receive_transforms(player, &transforms);
            }
            _ => return,
        };
        match (message, connection.player) {
            (
                ClientMessage::Hello {
                    version,
                    name,
                    data,
                },
                None,
            ) => {
                if let Err(reason) = self.join(link, version, &name, data) {
                    self.reject(link, &reason);
                }
            }
            (ClientMessage::Vars { id, vars }, Some(player)) => {
                self.world.receive_vars(player, id, vars);
            }
            (ClientMessage::Input { id, seq, data }, Some(player)) => {
                self.world.receive_input(player, id, seq, data);
            }
            (ClientMessage::Ping { time }, Some(_)) => {
                let server = self.world.time();
                self.send(link, &encode_quick(&ServerMessage::Pong { time, server }));
            }
            (ClientMessage::Rpc { id, name, args, to }, Some(player)) => {
                self.call(player, id, name, args, to);
            }
            _ => {}
        }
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
        if self.world.has_authority(from, id) {
            self.world.send_call(audience, id, &name, args, from);
        }
    }

    fn join(&mut self, link: Link, version: u32, name: &str, data: Value) -> Result<(), String> {
        if version != PROTOCOL_VERSION {
            return Err(format!(
                "The game speaks version {version} of the network protocol, and the server version {PROTOCOL_VERSION}."
            ));
        }
        if self.links.len() >= self.max_players {
            return Err("The game is full.".to_string());
        }
        let name: String = name.chars().filter(|c| !c.is_control()).collect();
        let name: String = name.trim().chars().take(MAX_NAME).collect();
        let name = if name.is_empty() {
            "Player".to_string()
        } else {
            name
        };
        self.game.accept(&self.world, &name, &data)?;

        // The others first hear what was before, which the new player gets as it is now.
        self.flush();
        self.last_player += 1;
        let player = self.last_player;
        println!("{name} joined as player {player}");
        self.world.add_player(PlayerInfo {
            id: player,
            name,
            data,
        });
        let welcome = ServerMessage::Welcome {
            version: PROTOCOL_VERSION,
            player,
            tick_rate: TICK_RATE,
            send_rate: self.send_rate,
            scene: self.world.scene().to_string(),
            time: self.world.time(),
            players: self.world.players().cloned().collect(),
        };
        self.send(link, &encode(&welcome));
        for message in self.world.spawn_messages() {
            self.send(link, &encode(&message));
        }
        if let Some(connection) = self.connections.get_mut(&link) {
            connection.player = Some(player);
        }
        self.links.insert(player, link);
        self.game.joined(&mut self.world, player);
        self.dispatch();
        self.world.send_all_changes();
        self.flush();
        self.send(link, &encode(&ServerMessage::Ready));
        Ok(())
    }

    fn leave(&mut self, link: Link) {
        let connection = self.connections.remove(&link);
        let Some(player) = connection.and_then(|connection| connection.player) else {
            return;
        };
        println!("Player {player} left");
        self.links.remove(&player);
        self.game.left(&mut self.world, player);
        self.dispatch();
        self.world.remove_player(player);
        self.dispatch();
    }

    /// Ends a connection, whose game shows the reason.
    fn reject(&mut self, link: Link, reason: &str) {
        let reason = reason.to_string();
        let message = ServerMessage::Reject {
            reason: reason.clone(),
        };
        self.send(link, &encode(&message));
        self.transports[link.0].disconnect(link.1, &reason);
        self.leave(link);
    }

    fn kick(&mut self) {
        for (player, reason) in std::mem::take(&mut self.world.kicks) {
            if let Some(&link) = self.links.get(&player) {
                self.reject(link, &reason);
            }
        }
    }

    // --- Sending ---------------------------------------------------------------------------------

    fn send(&mut self, (transport, peer): Link, packet: &[u8]) {
        self.transports[transport].send(peer, channel_of(packet), packet);
    }

    fn flush(&mut self) {
        for (audience, message) in self.world.take_outbox() {
            let packet = encode(&message);
            for (&player, &(transport, peer)) in &self.links {
                let is_for_them = match audience {
                    Audience::All => true,
                    Audience::Except(other) => player != other,
                    Audience::One(other) => player == other,
                };
                if is_for_them {
                    self.transports[transport].send(peer, channel_of(&packet), &packet);
                }
            }
        }
    }

    fn send_transforms(&mut self) {
        let time = self.world.time();
        let (own, by_players): (Vec<_>, Vec<_>) = self
            .world
            .take_transforms()
            .into_iter()
            .partition(|&(from, _)| from == 0);
        let own: Vec<Transform> = own.into_iter().map(|(_, transform)| transform).collect();
        let own = encode_transforms(time, &own);
        for (&player, &(transport, peer)) in &self.links {
            // Who moves an object knows best where it is.
            let others = by_players.iter().filter(|&&(from, _)| from != player);
            let others: Vec<Transform> = others.map(|&(_, transform)| transform).collect();
            for packet in own.iter().chain(&encode_transforms(time, &others)) {
                self.transports[transport].send(peer, channel_of(packet), packet);
            }
        }
    }
}
