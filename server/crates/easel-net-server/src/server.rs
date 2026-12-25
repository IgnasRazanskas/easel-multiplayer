use easel_net::packet::{channel_of, decode, encode, encode_answer, encode_quick, encode_transforms};
use easel_net::{
    ClientMessage, Error, Packet, PeerId, PlayerId, PlayerInfo, ServerEvent, ServerMessage,
    ServerTransport, Transform, Value, PROTOCOL_VERSION,
};
use easel_net_core::{Audience, Code, Config, Simulation, World, STEP, TICK_RATE};
use std::collections::{BTreeMap, HashMap};
use std::thread;
use std::time::{Duration, Instant};

/// How long a connection may take to say who it is.
const HELLO_TIME: Duration = Duration::from_secs(10);
/// A server that is further behind than this skips time instead of catching up.
const MAX_BEHIND: Duration = Duration::from_millis(250);
/// How long the last messages get when the server ends.
const CLOSE_TIME: Duration = Duration::from_millis(300);
const MAX_NAME: usize = 32;

/// A connection: which transport it came over, and its name there.
type Link = (usize, PeerId);

struct Connection {
    since: Instant,
    player: Option<PlayerId>,
}

/// One running game. It does nothing between calls of [`Server::tick`].
pub struct Server {
    simulation: Simulation,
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
        Ok(Self {
            simulation: Simulation::new(config, code)?,
            transports,
            connections: HashMap::new(),
            links: BTreeMap::new(),
            last_player: 0,
            max_players: config.max_players,
            send_rate: config.send_rate.clamp(1, TICK_RATE),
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
        self.simulation.tick();

        self.until_send -= STEP;
        // Half a tick of tolerance, because adding up steps is not exact.
        if self.until_send <= STEP / 2.0 {
            self.until_send += 1.0 / self.send_rate as f32;
            self.simulation.send_vars();
            self.flush();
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
        for transport in &mut self.transports {
            transport.flush();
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
                return self.simulation.receive_transforms(player, &transforms);
            }
            (Ok(Packet::Inputs(inputs)), Some(player)) => {
                return self.simulation.receive_inputs(player, inputs);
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
            (ClientMessage::Ping { time }, Some(_)) => {
                let server = self.world().time();
                self.send(link, &encode_quick(&ServerMessage::Pong { time, server }));
            }
            (message, Some(player)) => self.simulation.receive(player, message),
            _ => {}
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
        self.simulation.accept(&name, &data)?;

        // The others first hear what was before, which the new player gets as it is now.
        self.flush();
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
            tick_rate: TICK_RATE,
            send_rate: self.send_rate,
            scene: self.world().scene().to_string(),
            time: self.world().time(),
            players: self.world().players().cloned().collect(),
            packages: self.simulation.packages(),
        };
        self.send(link, &encode(&welcome));
        for message in self.simulation.spawn_messages() {
            self.send(link, &encode(&message));
        }
        if let Some(connection) = self.connections.get_mut(&link) {
            connection.player = Some(player);
        }
        self.links.insert(player, link);
        self.simulation.joined(player);
        self.simulation.send_vars();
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
        self.simulation.leave(player);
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
        for (player, reason) in self.simulation.take_kicks() {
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
        for (audience, message) in self.simulation.take_messages() {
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
        let time = self.world().time();
        let (own, by_players): (Vec<_>, Vec<_>) = self
            .simulation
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
