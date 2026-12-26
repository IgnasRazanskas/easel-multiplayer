//! Joins the server of an Easel game from Rust, like `network.js` does in the game itself. It is for
//! bots, tests and tools: it knows where objects are and what their variables are, and shows nothing.
//!
//! ```no_run
//! use easel_net_client::{Client, Event, RpcTarget};
//!
//! let mut bot = Client::connect("ws://localhost:7777", "Bot").unwrap();
//! loop {
//!     for event in bot.poll() {
//!         match event {
//!             Event::Ready => println!("{} objects", bot.objects().count()),
//!             Event::Disconnected(reason) => return println!("{reason}"),
//!             _ => {}
//!         }
//!     }
//!     if let Some(&id) = bot.owned().first() {
//!         bot.send_input(id, [1, 0]);
//!     }
//!     std::thread::sleep(std::time::Duration::from_millis(16));
//! }
//! ```

use easel_net::changes;
use easel_net::math::{Quat, Vec3};
use easel_net::packed::unpack;
use easel_net::packet::{channel_of, decode, encode, encode_quick, encode_transforms};
use easel_net::websocket::WebSocketClient;
use easel_net::{
    ClientEvent, ClientMessage, ClientTransport, Packet, Precision, ServerMessage, Transform, Vars,
    PROTOCOL_VERSION,
};
use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

pub use easel_net::{
    json, math, Authority, ObjectId, PlayerId, PlayerInfo, Result, RpcTarget, SpawnData, Value,
};

/// What happened since the last [`Client::poll`].
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Everything that is in the scene is known. Again after each [`Event::SceneChanged`].
    Ready,
    /// The server goes to another scene, with its path. The objects of the old one are gone, without an
    /// [`Event::Despawned`] for each.
    SceneChanged(String),
    /// The game is over for this client, with the reason.
    Disconnected(String),
    PlayerJoined(PlayerId),
    PlayerLeft(PlayerId),
    /// It is in the game, or came near again after [`Event::Far`].
    Spawned(ObjectId),
    /// It is not in the game anymore.
    Despawned(ObjectId),
    /// It is still there, but too far away to hear of it.
    Far(ObjectId),
    OwnerChanged(ObjectId),
    /// The names of what changed.
    VarsChanged(ObjectId, Vec<String>),
    /// The server moved an object that this client moves otherwise.
    Teleported(ObjectId),
    /// The server or a player called. The object is 0 for calls to the game.
    Rpc {
        id: ObjectId,
        name: String,
        args: Value,
        from: PlayerId,
    },
}

pub struct Client {
    transport: Box<dyn ClientTransport>,
    hello: ClientMessage,
    player: PlayerId,
    /// How exactly the server wants to know where things are.
    precision: Precision,
    is_ready: bool,
    scene: String,
    players: BTreeMap<PlayerId, PlayerInfo>,
    objects: BTreeMap<ObjectId, SpawnData>,
    /// Their variables as the server said them. What this client sets is not in it, or the next changes would not
    /// fit.
    said: HashMap<ObjectId, Vars>,
    input_seqs: HashMap<ObjectId, u32>,
    start: Instant,
}

impl Client {
    /// Connects to a `ws://` address. Poll it until [`Event::Ready`].
    pub fn connect(address: &str, name: &str) -> Result<Self> {
        let transport = WebSocketClient::connect(address)?;
        Ok(Self::new(Box::new(transport), name, Value::Null))
    }

    /// Joins over any transport.
    ///
    /// * `data` - What the server and all players get to know about this one.
    pub fn new(transport: Box<dyn ClientTransport>, name: &str, data: Value) -> Self {
        Self {
            transport,
            hello: ClientMessage::Hello {
                version: PROTOCOL_VERSION,
                name: name.to_string(),
                data,
            },
            player: 0,
            precision: Precision::default(),
            is_ready: false,
            scene: String::new(),
            players: BTreeMap::new(),
            objects: BTreeMap::new(),
            said: HashMap::new(),
            input_seqs: HashMap::new(),
            start: Instant::now(),
        }
    }

    /// The id of this player. 0 until the server gave it one.
    pub fn player(&self) -> PlayerId {
        self.player
    }

    /// Whether everything that is in the scene is known.
    pub fn is_ready(&self) -> bool {
        self.is_ready
    }

    /// The path of the scene that the server runs. Empty until it said so.
    pub fn scene(&self) -> &str {
        &self.scene
    }

    pub fn players(&self) -> impl Iterator<Item = &PlayerInfo> {
        self.players.values()
    }

    /// All objects that are near enough to hear of them, with their newest position and variables.
    pub fn objects(&self) -> impl Iterator<Item = &SpawnData> {
        self.objects.values()
    }

    pub fn object(&self, id: ObjectId) -> Option<&SpawnData> {
        self.objects.get(&id)
    }

    /// The objects that belong to this player.
    pub fn owned(&self) -> Vec<ObjectId> {
        let mine = self.objects().filter(|object| object.owner == self.player);
        mine.map(|object| object.id).collect()
    }

    /// Takes what arrived. Call it many times a second.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut arrived = Vec::new();
        self.transport.poll(&mut arrived);
        let mut events = Vec::new();
        for event in arrived {
            match event {
                ClientEvent::Connected => {
                    let hello = encode(&self.hello);
                    self.send(&hello);
                }
                ClientEvent::Received(packet) => match decode::<ServerMessage>(&packet) {
                    Ok(Packet::Message(message)) => self.read(message, &mut events),
                    Ok(Packet::Transforms { transforms, .. }) => self.follow(&transforms),
                    Ok(Packet::Packed(packed)) => match unpack(&packed) {
                        Ok(messages) => {
                            for message in messages {
                                self.read(message, &mut events);
                            }
                        }
                        Err(error) => {
                            let reason = format!("What the server sent cannot be read: {error}");
                            self.transport.close(&reason);
                            events.push(Event::Disconnected(reason));
                        }
                    },
                    // Bots do not predict, and may hear of what a newer server has.
                    Ok(Packet::Answer(_) | Packet::Inputs(_)) | Err(_) => {}
                },
                ClientEvent::Disconnected(reason) => {
                    self.is_ready = false;
                    // After a rejection, the server closes the connection as well.
                    if !matches!(events.last(), Some(Event::Disconnected(_))) {
                        events.push(Event::Disconnected(reason));
                    }
                }
            }
        }
        events
    }

    fn follow(&mut self, transforms: &[Transform]) {
        for transform in transforms {
            if self.has_authority(transform.id) {
                continue;
            }
            if let Some(object) = self.objects.get_mut(&transform.id) {
                object.position = transform.position.unwrap_or(object.position);
                object.rotation = transform.rotation.unwrap_or(object.rotation);
                object.scale = transform.scale.unwrap_or(object.scale);
            }
        }
    }

    fn read(&mut self, message: ServerMessage, events: &mut Vec<Event>) {
        match message {
            ServerMessage::Welcome {
                player,
                players,
                precision,
                scene,
                turn,
                ..
            } => {
                self.player = player;
                self.precision = Precision::of(precision);
                self.players = players.into_iter().map(|p| (p.id, p)).collect();
                self.enter(scene, turn);
            }
            ServerMessage::Scene { scene, turn, .. } => {
                self.is_ready = false;
                self.objects.clear();
                self.said.clear();
                self.input_seqs.clear();
                events.push(Event::SceneChanged(scene.clone()));
                self.enter(scene, turn);
            }
            ServerMessage::Reject { reason } => {
                self.is_ready = false;
                events.push(Event::Disconnected(reason));
            }
            ServerMessage::Ready { .. } => {
                self.is_ready = true;
                events.push(Event::Ready);
            }
            ServerMessage::Join { player } => {
                events.push(Event::PlayerJoined(player.id));
                self.players.insert(player.id, player);
            }
            ServerMessage::Leave { player } => {
                self.players.remove(&player);
                events.push(Event::PlayerLeft(player));
            }
            ServerMessage::Spawn { object } => {
                events.push(Event::Spawned(object.id));
                self.said.insert(object.id, object.vars.clone());
                self.objects.insert(object.id, object);
            }
            ServerMessage::Despawn { id, .. } => {
                self.objects.remove(&id);
                self.said.remove(&id);
                self.input_seqs.remove(&id);
                events.push(Event::Despawned(id));
            }
            ServerMessage::Far { id } => {
                self.objects.remove(&id);
                self.said.remove(&id);
                self.input_seqs.remove(&id);
                events.push(Event::Far(id));
            }
            ServerMessage::Owner { id, owner } => {
                if let Some(object) = self.objects.get_mut(&id) {
                    object.owner = owner;
                    self.input_seqs.remove(&id);
                    events.push(Event::OwnerChanged(id));
                }
            }
            ServerMessage::Teleport {
                id,
                position,
                rotation,
            } => {
                if self.has_authority(id) {
                    self.put(id, position, rotation, true);
                    events.push(Event::Teleported(id));
                }
            }
            ServerMessage::Vars { id, mut vars, changes, .. } => {
                let (Some(object), Some(said)) = (self.objects.get_mut(&id), self.said.get_mut(&id)) else {
                    return;
                };
                for (name, edits) in changes {
                    let new = said.get(&name).cloned();
                    let new = new.and_then(|mut value| changes::apply(&mut value, &edits).map(|()| value));
                    let Some(new) = new else {
                        // Better none than a wrong one, which would stay wrong.
                        let reason = format!("What the server changed in \"{name}\" does not fit");
                        self.transport.close(&reason);
                        self.is_ready = false;
                        return events.push(Event::Disconnected(reason));
                    };
                    vars.insert(name, new);
                }
                events.push(Event::VarsChanged(id, vars.keys().cloned().collect()));
                said.extend(vars.clone());
                object.vars.extend(vars);
            }
            ServerMessage::Rpc {
                id,
                name,
                args,
                from,
            } => events.push(Event::Rpc {
                id,
                name,
                args,
                from,
            }),
            ServerMessage::Pong { .. } => {}
        }
    }

    /// Asks what is in a scene. There is nothing to load for a client that shows nothing.
    fn enter(&mut self, scene: String, turn: u32) {
        self.scene = scene;
        self.send(&encode(&ClientMessage::Entered { turn }));
    }

    /// Whether this client says where an object is and what its variables are.
    pub fn has_authority(&self, id: ObjectId) -> bool {
        let object = self.objects.get(&id);
        object.is_some_and(|o| o.owner == self.player && o.authority == Authority::Owner)
    }

    /// Moves an object that this client has authority over.
    pub fn move_to(&mut self, id: ObjectId, position: Vec3, rotation: Quat) {
        if self.has_authority(id) {
            self.put(id, position, rotation, false);
        }
    }

    fn put(&mut self, id: ObjectId, position: Vec3, rotation: Quat, teleport: bool) {
        if let Some(object) = self.objects.get_mut(&id) {
            object.position = position;
            object.rotation = rotation;
        }
        let transform = Transform {
            id,
            position: Some(position),
            rotation: Some(rotation),
            scale: None,
            teleport,
        };
        let time = self.start.elapsed().as_secs_f64();
        for packet in encode_transforms(time, self.precision, &[transform]) {
            self.send(&packet);
        }
    }

    /// Sets a variable of an object that this client has authority over.
    pub fn set_var(&mut self, id: ObjectId, name: &str, value: impl Into<Value>) {
        if !self.has_authority(id) {
            return;
        }
        let mut vars = Vars::new();
        vars.insert(name.to_string(), value.into());
        if let Some(object) = self.objects.get_mut(&id) {
            object.vars.extend(vars.clone());
        }
        self.send(&encode(&ClientMessage::Vars { id, vars }));
    }

    /// Calls the code of an object elsewhere. With id 0, that of the game on the server.
    pub fn call(&mut self, id: ObjectId, name: &str, args: impl Into<Value>, to: RpcTarget) {
        self.send(&encode(&ClientMessage::Rpc {
            id,
            name: name.to_string(),
            args: args.into(),
            to,
        }));
    }

    /// Tells the server what this player holds down. Send it often: one can get lost.
    pub fn send_input(&mut self, id: ObjectId, data: impl Into<Value>) {
        let seq = self.input_seqs.entry(id).or_insert(0);
        *seq += 1;
        let message = ClientMessage::Input {
            id,
            seq: *seq,
            data: data.into(),
        };
        self.send(&encode_quick(&message));
    }

    pub fn leave(&mut self) {
        self.transport.close("The player left.");
    }

    fn send(&mut self, packet: &[u8]) {
        self.transport.send(channel_of(packet), packet);
    }
}
