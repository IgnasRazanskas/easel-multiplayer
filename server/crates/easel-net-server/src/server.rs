use crate::packer::Packer;
use easel_net::packed::encode_packed;
use easel_net::packet::{channel_of, decode, encode, encode_answer, encode_quick, encode_transforms};
use easel_net::{
    ClientMessage, Error, Packet, PeerId, PlayerId, PlayerInfo, ServerEvent, ServerMessage,
    ServerTransport, Transform, Value, PROTOCOL_VERSION,
};
use easel_net_core::{Code, Config, Hears, Simulation, World};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::thread;
use std::time::{Duration, Instant};

/// How long a connection may take to say who it is.
const HELLO_TIME: Duration = Duration::from_secs(10);
/// A server that is further behind than this skips time instead of catching up.
const MAX_BEHIND: Duration = Duration::from_millis(250);
/// How long the last messages get when the server ends.
const CLOSE_TIME: Duration = Duration::from_millis(300);
const MAX_NAME: usize = 32;
/// Up to this many messages are packed at once for a player. That takes less than a millisecond.
const FEW: usize = 100;
/// So few hardly get smaller together, and the game can read them at once.
const SINGLE: usize = 3;

/// A connection: which transport it came over, and its name there.
type Link = (usize, PeerId);

struct Connection {
    since: Instant,
    player: Option<PlayerId>,
    /// Packets for a player, while many messages that were before them are packed.
    waiting: Option<Vec<Vec<u8>>>,
}

/// One running game. It does nothing between calls of [`Server::tick`].
pub struct Server {
    simulation: Simulation,
    transports: Vec<Box<dyn ServerTransport>>,
    connections: HashMap<Link, Connection>,
    links: BTreeMap<PlayerId, Link>,
    /// Those whose games have the scene and wait to hear what is in it, the first at the front.
    arriving: VecDeque<PlayerId>,
    /// How often the scene changed. Games say which one they have with it.
    turn: u32,
    packer: Packer<Link>,
    last_player: PlayerId,
    max_players: usize,
    /// Seconds that a step takes.
    dt: f32,
    send_rate: u32,
    until_send: f32,
}

impl Server {
    pub(crate) fn new(
        config: &Config,
        code: &Code,
        transports: Vec<Box<dyn ServerTransport>>,
    ) -> Result<Self, Error> {
        let simulation = Simulation::new(config, code)?;
        let tick_rate = simulation.world().tick_rate();
        if config.send_rate > tick_rate {
            println!(
                "The game takes {tick_rate} steps in a second, so changes are sent {tick_rate} times and not {}. \
                 Lower \"sendRate\" in server.json",
                config.send_rate
            );
        }
        Ok(Self {
            simulation,
            transports,
            connections: HashMap::new(),
            links: BTreeMap::new(),
            arriving: VecDeque::new(),
            turn: 0,
            packer: Packer::new(),
            last_player: 0,
            max_players: config.max_players,
            dt: 1.0 / tick_rate as f32,
            send_rate: config.send_rate.clamp(1, tick_rate),
            until_send: 0.0,
        })
    }

    pub fn world(&self) -> &World {
        self.simulation.world()
    }

    /// To change something from outside of game code, such as in tests.
    pub fn world_mut(&mut self) -> &mut World {
        self.simulation.world_mut()
    }

    /// What players on other computers can connect to.
    pub fn addresses(&self) -> Vec<String> {
        self.transports.iter().flat_map(|t| t.addresses()).collect()
    }

    /// Runs in time with the clock, with as many ticks in a second as [`World::tick_rate`] says, for as long as it
    /// is told to.
    pub fn run(&mut self, mut is_wanted: impl FnMut() -> bool) {
        let tick = Duration::from_secs_f32(self.dt);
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

    /// Goes on by one step.
    pub fn tick(&mut self) {
        self.send_packed();
        self.receive();
        self.simulation.tick();

        self.until_send -= self.dt;
        // Half a tick of tolerance, because adding up steps is not exact.
        if self.until_send <= self.dt / 2.0 {
            self.until_send += 1.0 / self.send_rate as f32;
            self.simulation.send_vars();
            self.flush();
            self.look();
            self.send_transforms();
            // After them, because a game repeats its steps among the things where they are now.
            for (player, answer) in self.simulation.take_answers() {
                if let Some(&link) = self.links.get(&player) {
                    self.send(link, &encode_answer(&answer));
                }
            }
        } else {
            self.flush();
        }
        self.kick();
        self.change_scene();
        for transport in &mut self.transports {
            transport.flush();
        }
    }

    /// Moves everyone to the scene that game code asked for, if it did.
    fn change_scene(&mut self) {
        if !self.simulation.is_over() {
            return;
        }
        // Games hear what scripts set or say at their end, while the old scene is still there.
        self.simulation.stop();
        self.simulation.send_vars();
        self.flush();
        self.kick();

        self.simulation.start_next();
        self.arriving.clear(); // they were about to enter the old one
        self.turn += 1;
        let scene = self.world().scene().to_string();
        println!("The scene is {scene} now");
        let message = encode(&ServerMessage::Scene {
            scene,
            turn: self.turn,
            time: self.world().time(),
        });
        let links: Vec<Link> = self.links.values().copied().collect();
        for link in links {
            self.send(link, &message);
        }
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
                            waiting: None,
                        };
                        self.connections.insert((index, peer), connection);
                    }
                    ServerEvent::Received(peer, packet) => self.read((index, peer), &packet),
                    ServerEvent::Disconnected(peer) => self.leave((index, peer)),
                }
            }
        }
        // Only one in each tick, because a copy of thousands of objects takes a while too.
        if let Some(player) = self.arriving.pop_front() {
            self.enter(player);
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
        let (packet, player) = match (decode::<ClientMessage>(packet), connection.player) {
            (Ok(packet), Some(player)) => (packet, player),
            (Ok(Packet::Message(message)), None) => {
                if let ClientMessage::Hello {
                    version,
                    name,
                    data,
                } = message
                {
                    if let Err(reason) = self.join(link, version, &name, data) {
                        self.reject(link, &reason);
                    }
                }
                return;
            }
            _ => return,
        };
        match packet {
            Packet::Message(ClientMessage::Ping { time }) => {
                let server = self.world().time();
                self.send(link, &encode_quick(&ServerMessage::Pong { time, server }));
            }
            Packet::Message(ClientMessage::Entered { turn }) => {
                if turn == self.turn && !self.arriving.contains(&player) {
                    self.arriving.push_back(player);
                }
            }
            // What it says before it has the scene can be about another one.
            _ if self.world().player(player).is_none() => {}
            Packet::Message(message) => self.simulation.receive(player, message),
            Packet::Transforms { transforms, .. } => {
                self.simulation.receive_transforms(player, &transforms);
            }
            Packet::Inputs(inputs) => self.simulation.receive_inputs(player, inputs),
            _ => {}
        }
    }

    /// Lets somebody in, whose game loads the scene then.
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
        self.simulation.accept(&name, &data)?;

        self.last_player += 1;
        let player = self.last_player;
        println!("{name} joined as player {player}");
        self.simulation.add_player(PlayerInfo {
            id: player,
            name,
            data,
        });
        let welcome = ServerMessage::Welcome {
            version: PROTOCOL_VERSION,
            player,
            tick_rate: self.world().tick_rate(),
            send_rate: self.send_rate,
            precision: self.world().precision().metres(),
            scene: self.world().scene().to_string(),
            turn: self.turn,
            time: self.world().time(),
            players: self.everyone(),
            packages: self.simulation.packages(),
        };
        self.send(link, &encode(&welcome));
        if let Some(connection) = self.connections.get_mut(&link) {
            connection.player = Some(player);
        }
        self.links.insert(player, link);
        Ok(())
    }

    /// Those in the scene, and those who load it.
    fn everyone(&self) -> Vec<PlayerInfo> {
        let world = self.world();
        world.players().chain(world.loading()).cloned().collect()
    }

    /// Tells a player what is in the scene, and the scene of the player.
    fn enter(&mut self, player: PlayerId) {
        let Some(&link) = self.links.get(&player) else {
            return; // they left since
        };
        if self.world().player(player).is_some() {
            return; // it said so twice
        }
        // The others first hear what was before, which the new player gets as it is now.
        self.flush();
        self.simulation.enter(player);
        let has_views = self.simulation.has_views();
        let messages = if has_views {
            // What is near follows from where code puts them.
            self.simulation.joined(player);
            self.simulation.send_vars();
            self.simulation.look_for(player)
        } else {
            self.simulation.spawn_messages()
        };
        self.send_all(link, messages);
        if !has_views {
            self.simulation.joined(player);
            self.simulation.send_vars();
        }
        self.flush();
        let gone = self.simulation.gone();
        self.send(link, &encode(&ServerMessage::Ready { gone }));
    }

    /// Sends what was packed on the side, and what had to wait for it since.
    fn send_packed(&mut self) {
        while let Some((link, packets)) = self.packer.take() {
            let connection = self.connections.get_mut(&link); // they may have left
            let waiting = connection.and_then(|connection| connection.waiting.take());
            if let Some(waiting) = waiting {
                for packet in packets.iter().chain(&waiting) {
                    self.send(link, packet);
                }
            }
        }
    }

    fn leave(&mut self, link: Link) {
        let connection = self.connections.remove(&link);
        let Some(player) = connection.and_then(|connection| connection.player) else {
            return;
        };
        println!("Player {player} left");
        self.links.remove(&player);
        self.simulation.leave(player);
    }

    /// Ends a connection, whose game shows the reason.
    fn reject(&mut self, link: Link, reason: &str) {
        if let Some(connection) = self.connections.get_mut(&link) {
            connection.waiting = None; // nothing else matters now
        }
        let reason = reason.to_string();
        let message = ServerMessage::Reject {
            reason: reason.clone(),
        };
        self.send(link, &encode(&message));
        self.transports[link.0].disconnect(link.1, &reason);
        self.leave(link);
    }

    fn kick(&mut self) {
        for (player, reason) in self.simulation.take_kicks() {
            if let Some(&link) = self.links.get(&player) {
                self.reject(link, &reason);
            }
        }
    }

    // --- Sending ---------------------------------------------------------------------------------

    fn send(&mut self, link: Link, packet: &[u8]) {
        send(&mut self.transports, &mut self.connections, link, packet);
    }

    /// Sends messages in few packets. Many are packed on the side, and what follows them waits for that.
    fn send_all(&mut self, link: Link, messages: Vec<ServerMessage>) {
        let Some(connection) = self.connections.get_mut(&link) else {
            return;
        };
        if messages.len() > FEW && connection.waiting.is_none() {
            connection.waiting = Some(Vec::new());
            return self.packer.pack(link, messages);
        }
        let packets = if messages.len() > SINGLE {
            encode_packed(&messages)
        } else {
            messages.iter().map(encode).collect()
        };
        for packet in packets {
            self.send(link, &packet);
        }
    }

    fn flush(&mut self) {
        for (audience, message) in self.simulation.take_messages() {
            let packet = encode(&message);
            for (&player, &link) in self.links.iter().filter(|(&player, _)| audience.has(player)) {
                if !self.simulation.is_heard_by(player, &message) {
                    continue;
                }
                let own;
                let packet = match self.simulation.hears(player, &message) {
                    Hears::Everything => &packet,
                    Hears::Nothing => continue,
                    Hears::Of(message) => {
                        own = encode(&message);
                        &own
                    }
                };
                send(&mut self.transports, &mut self.connections, link, packet);
            }
        }
    }

    /// Tells players what came near them, and what is far away now.
    fn look(&mut self) {
        for (player, messages) in self.simulation.look() {
            if let Some(&link) = self.links.get(&player) {
                self.send_all(link, messages);
            }
        }
    }

    fn send_transforms(&mut self) {
        let time = self.world().time();
        let precision = self.world().precision();
        let is_here = |player: &PlayerId| self.world().player(*player).is_some();
        let links = self.links.iter().filter(|(player, _)| is_here(player));
        let links: Vec<(PlayerId, Link)> = links.map(|(&player, &link)| (player, link)).collect();
        if self.simulation.has_views() {
            let moved = self.simulation.take_transforms();
            for (player, link) in links {
                let near = moved.iter().filter(|(from, transform)| {
                    *from != player && self.simulation.knows(player, transform.id)
                });
                let near: Vec<Transform> = near.map(|&(_, transform)| transform).collect();
                for packet in encode_transforms(time, precision, &near) {
                    send(&mut self.transports, &mut self.connections, link, &packet);
                }
            }
            return;
        }
        let (own, by_players): (Vec<_>, Vec<_>) = self
            .simulation
            .take_transforms()
            .into_iter()
            .partition(|&(from, _)| from == 0);
        let own: Vec<Transform> = own.into_iter().map(|(_, transform)| transform).collect();
        let own = encode_transforms(time, precision, &own);
        for (player, link) in links {
            // Who moves an object knows best where it is.
            let others = by_players.iter().filter(|&&(from, _)| from != player);
            let others: Vec<Transform> = others.map(|&(_, transform)| transform).collect();
            for packet in own.iter().chain(&encode_transforms(time, precision, &others)) {
                send(&mut self.transports, &mut self.connections, link, packet);
            }
        }
    }
}

/// Sends a packet, or keeps it for a game that has to get others before.
fn send(
    transports: &mut [Box<dyn ServerTransport>],
    connections: &mut HashMap<Link, Connection>,
    link: Link,
    packet: &[u8],
) {
    let connection = connections.get_mut(&link);
    if let Some(waiting) = connection.and_then(|connection| connection.waiting.as_mut()) {
        waiting.push(packet.to_vec());
    } else {
        let (transport, peer) = link;
        transports[transport].send(peer, channel_of(packet), packet);
    }
}
