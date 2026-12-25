//! Lets a game on this computer host. A browser cannot take connections, so `app.network.host()`
//! asks this program to run the server for it. It listens on the computer itself only.
//!
//! It also joins servers over relays, which browsers do not know: the game connects to `/join` here,
//! and its packets are passed on.

use crate::app::App;
use crate::server::Server;
use easel_net::packet::{channel_of, decode, encode};
use easel_net::websocket::{Accepted, Listener, Socket, WebSocketServer};
use easel_net::{Channel, ClientEvent, Packet, Result, ServerTransport};
use easel_net_core::Config;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long a game may take to say what it wants.
const REQUEST_TIME: Duration = Duration::from_secs(10);
const POLL_TIME: Duration = Duration::from_millis(5);
/// Shorter, because every packet of the game waits for it.
const BRIDGE_TIME: Duration = Duration::from_millis(1);
/// What a game asks for to join over a relay, followed by the address of the server.
const JOIN: &str = "/join?address=";

#[derive(Debug, PartialEq)]
pub(crate) struct CompanionOptions {
    pub port: u16,
    /// Pages that may host, besides those of this computer.
    pub origins: Vec<String>,
    /// Whether to end with the program that started this one.
    pub is_child: bool,
}

impl Default for CompanionOptions {
    fn default() -> Self {
        Self {
            port: 7770,
            origins: Vec::new(),
            is_child: false,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case", rename_all_fields = "camelCase")]
enum Request {
    Host {
        /// Whether others on the network can join, at the `listen` address of `server.json`.
        #[serde(default)]
        lan: bool,
        #[serde(default)]
        /// The name of a relay over which others can join.
        relay: Option<String>,
        #[serde(default)]
        scene: Option<String>,
        #[serde(default)]
        max_players: Option<usize>,
    },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
enum Answer {
    /// The server runs for as long as the game stays connected here.
    Hosted {
        address: String,
        invites: Vec<String>,
    },
    Failed {
        reason: String,
    },
}

/// Lets games host until the program ends.
pub(crate) fn run(app: App, config: Config, options: CompanionOptions) -> Result<()> {
    let listener = open(options)?;
    accept_all(&listener, &app, &config)
}

/// Lets games host while the program does something else.
pub(crate) fn start(app: App, config: Config, options: CompanionOptions) -> Result<()> {
    let listener = open(options)?;
    thread::spawn(move || accept_all(&listener, &app, &config));
    Ok(())
}

fn open(options: CompanionOptions) -> Result<Listener> {
    if options.is_child {
        thread::spawn(|| {
            // The other end closes when the parent ends, however that happens.
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            std::process::exit(0);
        });
    }
    let origins = options.origins;
    let check = Arc::new(move |origin: Option<&str>| may_connect(origin, &origins));
    let listener = Listener::bind(&format!("127.0.0.1:{}", options.port), check)?;
    println!(
        "Games on this computer can host now, over port {}",
        listener.port()
    );
    Ok(listener)
}

fn accept_all(listener: &Listener, app: &App, config: &Config) -> ! {
    loop {
        while let Some(accepted) = listener.accept() {
            let (app, config) = (app.clone(), config.clone());
            thread::spawn(move || serve(accepted, &app, config));
        }
        thread::sleep(POLL_TIME);
    }
}

/// Keeps other web pages that are open in a browser from starting servers.
fn may_connect(origin: Option<&str>, allowed: &[String]) -> bool {
    let Some(origin) = origin else {
        return true; // a program, not a page
    };
    if origin == "file://" || allowed.iter().any(|a| a.trim_end_matches('/') == origin) {
        return true;
    }
    let host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    let Some(host) = host else {
        return false;
    };
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

fn serve(accepted: Accepted, app: &App, config: Config) {
    let mut socket = accepted.socket;
    if let Some(address) = accepted.path.strip_prefix(JOIN) {
        return join(socket, app, &config, &decode_percent(address));
    }
    let Some(request) = wait_for_request(&mut socket) else {
        return socket.close_and_wait("The game did not say what it wants.");
    };
    match host(app, config, request) {
        Ok((mut server, address)) => {
            let invites = server.addresses();
            println!("Hosting at {address}");
            answer(&mut socket, &Answer::Hosted { address, invites });
            server.run(|| socket.receive(&mut Vec::new()));
            server.close("The host left.");
            println!("The host left");
        }
        Err(error) => {
            let reason = error.to_string();
            eprintln!("Cannot host: {reason}");
            answer(&mut socket, &Answer::Failed { reason });
            socket.close_and_wait("");
        }
    }
}

/// Passes packets on between a game and a server that it can only reach over a relay.
fn join(mut socket: Socket, app: &App, config: &Config, address: &str) {
    let mut relay = match app.join_over(address, config) {
        Ok(relay) => relay,
        Err(error) => {
            eprintln!("Cannot join {address}: {error}");
            return socket.close_and_wait(&error.to_string());
        }
    };
    let mut is_connected = false;
    let mut packets = Vec::new(); // of the game, which wait until the relay is connected
    let mut events = Vec::new();
    loop {
        let is_open = socket.receive(&mut packets);
        relay.poll(&mut events);
        for event in events.drain(..) {
            match event {
                ClientEvent::Connected => is_connected = true,
                ClientEvent::Received(packet) => socket.send(channel_of(&packet), &packet),
                ClientEvent::Disconnected(reason) => return socket.close_and_wait(&reason),
            }
        }
        if is_connected {
            for packet in packets.drain(..) {
                relay.send(channel_of(&packet), &packet);
            }
        }
        if !is_open {
            return relay.close("The player left.");
        }
        thread::sleep(BRIDGE_TIME);
    }
}

/// Turns `%3A` back into `:`. What makes no sense stays as it is.
fn decode_percent(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, others @ ..] = rest {
        let code = others
            .get(..2)
            .and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) if *first == b'%' => {
                bytes.push(byte);
                rest = &others[2..];
            }
            _ => {
                bytes.push(*first);
                rest = others;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn wait_for_request(socket: &mut Socket) -> Option<Request> {
    let end = Instant::now() + REQUEST_TIME;
    let mut packets = Vec::new();
    while packets.is_empty() {
        if Instant::now() > end || !socket.receive(&mut packets) {
            return None;
        }
        thread::sleep(POLL_TIME);
    }
    match decode(&packets[0]) {
        Ok(Packet::Message(request)) => Some(request),
        _ => None,
    }
}

fn answer(socket: &mut Socket, answer: &Answer) {
    socket.send(Channel::Reliable, &encode(answer));
}

/// Starts what was asked for. Gives the server, and its address for the game of the host.
fn host(app: &App, mut config: Config, request: Request) -> Result<(Server, String)> {
    let Request::Host {
        lan,
        relay,
        scene,
        max_players,
    } = request;
    if let Some(scene) = scene {
        config.scene = scene;
    }
    if let Some(count) = max_players {
        config.max_players = count;
    }
    // The game of the host always goes this way, so it is there without any network.
    let local = WebSocketServer::bind("127.0.0.1:0")?;
    let address = format!("ws://127.0.0.1:{}", local.port());
    let mut transports: Vec<Box<dyn ServerTransport>> = vec![Box::new(local)];
    if lan {
        transports.push(Box::new(open_to_network(&config.listen)?));
    }
    if let Some(relay) = relay {
        transports.push(app.host_over(&relay, &config)?);
    }
    Ok((app.server(&config, transports)?, address))
}

/// Another server on this computer can have the port, such as that of the editor. Players get the address
/// with the port in it, so any will do.
fn open_to_network(address: &str) -> Result<WebSocketServer> {
    let own = WebSocketServer::bind(address);
    match (own, address.rsplit_once(':')) {
        (Err(_), Some((host, _))) => WebSocketServer::bind(&format!("{host}:0")),
        (own, _) => own,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easel_net::memory::{MemoryNetwork, MemoryServer};
    use easel_net::websocket::WebSocketClient;
    use easel_net::{json, ClientTransport, Relay, Value};
    use easel_net_client::{Client, Event};
    use easel_net_core::Game;

    struct NoRules;
    impl Game for NoRules {}

    /// Connects games in this program, as a relay would connect computers.
    struct MemoryRelay {
        server: Option<MemoryServer>,
        network: MemoryNetwork,
    }

    impl Relay for MemoryRelay {
        fn host(&mut self) -> Result<Box<dyn ServerTransport>> {
            Ok(Box::new(self.server.take().ok_or("It is used already")?))
        }

        fn join(&mut self, address: &str) -> Result<Box<dyn ClientTransport>> {
            if address != "memory://1" {
                return Err("Nobody is there.".into());
            }
            Ok(Box::new(self.network.connect()))
        }
    }

    /// Waits until a function has an answer.
    fn wait<T>(mut check: impl FnMut() -> Option<T>) -> T {
        for _ in 0..1000 {
            if let Some(value) = check() {
                return value;
            }
            thread::sleep(POLL_TIME);
        }
        panic!("Nothing happened");
    }

    fn wait_for(client: &mut Client, check: impl Fn(&Event) -> bool) -> Event {
        wait(|| client.poll().into_iter().find(|event| check(event)))
    }

    #[test]
    fn hosts_and_joins_over_a_relay() {
        let folder = std::env::temp_dir().join(format!("easel-companion-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("scenes")).unwrap();
        std::fs::write(
            folder.join("scenes/Main.scene.json"),
            r#"{ "objects": [] }"#,
        )
        .unwrap();
        let config = Config {
            public: folder.clone(),
            ..Config::default()
        };
        let app = App::new(|| NoRules).relay("memory", |_| {
            let (server, network) = MemoryNetwork::create();
            Ok(MemoryRelay {
                server: Some(server),
                network,
            })
        });
        let listener = Listener::bind("127.0.0.1:0", Arc::new(|_| true)).unwrap();
        let companion = format!("ws://127.0.0.1:{}", listener.port());
        thread::spawn(move || {
            accept_all(&listener, &app, &config);
        });

        // What network.host({ name: 'Ada', relay: 'memory' }) does.
        let mut control = WebSocketClient::connect(&companion).unwrap();
        let request = json!({ "t": "host", "lan": false, "relay": "memory", "maxPlayers": 2 });
        control.send(Channel::Reliable, &encode(&request));
        let answer = wait(|| {
            let mut events = Vec::new();
            control.poll(&mut events);
            events.into_iter().find_map(|event| match event {
                ClientEvent::Received(packet) => match decode::<Value>(&packet) {
                    Ok(Packet::Message(answer)) => Some(answer),
                    _ => None,
                },
                _ => None,
            })
        });
        assert_eq!(answer["t"], "hosted");
        let mut ada = Client::connect(answer["address"].as_str().unwrap(), "Ada").unwrap();
        wait_for(&mut ada, |event| *event == Event::Ready);

        // What network.connect('memory://1') does.
        let address = format!("{companion}{JOIN}memory%3A%2F%2F1");
        let mut bob = Client::connect(&address, "Bob").unwrap();
        wait_for(&mut bob, |event| *event == Event::Ready);
        assert_eq!(bob.players().count(), 2);

        control.close("");
        let end = wait_for(&mut bob, |event| matches!(event, Event::Disconnected(_)));
        assert_eq!(end, Event::Disconnected("The host left.".to_string()));

        let address = format!("{companion}{JOIN}memory%3A%2F%2F2");
        let mut eve = Client::connect(&address, "Eve").unwrap();
        let end = wait_for(&mut eve, |event| matches!(event, Event::Disconnected(_)));
        assert_eq!(end, Event::Disconnected("Nobody is there.".to_string()));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn reads_addresses_in_urls() {
        assert_eq!(decode_percent("steam%3A%2F%2F765"), "steam://765");
        assert_eq!(decode_percent("50%"), "50%");
        assert_eq!(decode_percent("%zz%C3%A9"), "%zzé");
    }

    #[test]
    fn only_lets_pages_of_this_computer_host() {
        let allowed = ["https://example.com/".to_string()];
        for origin in [
            None,
            Some("http://localhost:5173"),
            Some("https://127.0.0.1"),
            Some("http://[::1]:8080"),
            Some("file://"),
            Some("https://example.com"),
        ] {
            assert!(may_connect(origin, &allowed), "{origin:?}");
        }
        for origin in [
            "https://evil.example",
            "http://localhost.evil.example",
            "https://example.com.evil.example",
            "null",
        ] {
            assert!(!may_connect(Some(origin), &allowed), "{origin}");
        }
    }
}
