//! WebSockets, which every browser has. They run over TCP, so a lost packet holds up the ones after
//! it. Unreliable packets are dropped while a connection is behind, instead of piling up.

use crate::transport::{
    Channel, ClientEvent, ClientTransport, PeerId, Result, ServerEvent, ServerTransport,
};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tungstenite::{Message, WebSocket};

/// Nothing that a game sends comes near it.
const MAX_PACKET: usize = 256 * 1024;
/// A connection that is this far behind is given up.
const MAX_BEHIND: usize = 8 * 1024 * 1024;
const HANDSHAKE_TIME: Duration = Duration::from_secs(5);
/// Connections that are being opened at once. More have to wait, so nobody can use up all threads.
const MAX_HANDSHAKES: usize = 64;
/// How long a closed connection gets to send the rest and hear the other side agree.
const CLOSE_TIME: Duration = Duration::from_secs(2);
/// Packets taken from one connection at once, so that no connection keeps the others waiting.
const MAX_AT_ONCE: usize = 256;

fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_PACKET))
        .max_frame_size(Some(MAX_PACKET))
        .max_write_buffer_size(MAX_BEHIND)
}

/// Decides from the `Origin` of a page whether it may connect. Programs send none.
pub type OriginCheck = Arc<dyn Fn(Option<&str>) -> bool + Send + Sync>;

/// A connection that does not block.
pub struct Socket {
    inner: WebSocket<TcpStream>,
    /// Some of what was sent is still here, because the network is slower.
    is_behind: bool,
    is_broken: bool,
    reason: Option<String>,
}

impl Socket {
    fn new(inner: WebSocket<TcpStream>) -> Result<Self> {
        inner.get_ref().set_nonblocking(true)?;
        Ok(Self {
            inner,
            is_behind: false,
            is_broken: false,
            reason: None,
        })
    }

    /// Adds the packets that arrived. False once the connection is gone.
    pub fn receive(&mut self, packets: &mut Vec<Vec<u8>>) -> bool {
        self.flush();
        for _ in 0..MAX_AT_ONCE {
            if self.is_broken {
                break;
            }
            match self.inner.read() {
                Ok(Message::Binary(data)) => packets.push(data.to_vec()),
                Ok(Message::Close(frame)) => {
                    self.reason = frame.map(|frame| frame.reason.to_string());
                }
                Ok(_) => {}
                Err(error) if is_waiting(&error) => break,
                Err(_) => self.is_broken = true,
            }
        }
        !self.is_broken
    }

    pub fn send(&mut self, channel: Channel, packet: &[u8]) {
        self.write(channel, packet);
        self.flush();
    }

    /// Keeps a packet for the next [`Socket::flush`]. Handing over each alone takes the system longer
    /// than all else.
    fn write(&mut self, channel: Channel, packet: &[u8]) {
        if self.is_broken || (self.is_behind && channel == Channel::Unreliable) {
            return;
        }
        match self.inner.write(Message::binary(packet.to_vec())) {
            Ok(()) => {}
            Err(error) if is_waiting(&error) => self.is_behind = true,
            Err(_) => self.is_broken = true,
        }
    }

    fn flush(&mut self) {
        if self.is_broken {
            return;
        }
        match self.inner.flush() {
            Ok(()) => self.is_behind = false,
            Err(error) if is_waiting(&error) => self.is_behind = true,
            Err(_) => self.is_broken = true,
        }
    }

    /// Starts to close it. Keep calling [`Socket::receive`] until that is false.
    pub fn close(&mut self, reason: &str) {
        // The reason of a close has at most 123 bytes.
        let mut short = String::new();
        for letter in reason.chars() {
            if short.len() + letter.len_utf8() > 120 {
                break;
            }
            short.push(letter);
        }
        let frame = CloseFrame {
            code: CloseCode::Normal,
            reason: short.into(),
        };
        if let Err(error) = self.inner.close(Some(frame)) {
            if !is_waiting(&error) {
                self.is_broken = true;
            }
        }
    }

    /// Closes it, and waits until the other side knows why.
    pub fn close_and_wait(mut self, reason: &str) {
        self.close(reason);
        let end = Instant::now() + CLOSE_TIME;
        while Instant::now() < end && self.receive(&mut Vec::new()) {
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Why the other side closed it, if it said so.
    pub fn close_reason(&self) -> Option<&str> {
        self.reason.as_deref().filter(|reason| !reason.is_empty())
    }
}

/// Not an error: there is nothing to read, or no room to write right now.
fn is_waiting(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(error)
        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted))
}

/// A connection that was opened, with the path that was asked for.
pub struct Accepted {
    pub socket: Socket,
    pub path: String,
}

/// Takes connections on a port. They are opened in the background, so a slow one holds up nobody.
pub struct Listener {
    address: SocketAddr,
    accepted: Receiver<Accepted>,
    stop: Arc<AtomicBool>,
}

impl Listener {
    /// * `address` - Such as `0.0.0.0:7777`. Port 0 takes any that is free.
    pub fn bind(address: &str, check: OriginCheck) -> Result<Self> {
        let listener = TcpListener::bind(address)
            .map_err(|error| format!("Cannot listen on {address}: {error}"))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, accepted) = channel();
        let is_stopped = stop.clone();
        thread::spawn(move || accept_all(&listener, &sender, &is_stopped, &check));
        Ok(Self {
            address,
            accepted,
            stop,
        })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// The next connection, if there is one.
    pub fn accept(&self) -> Option<Accepted> {
        self.accepted.try_recv().ok()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn accept_all(
    listener: &TcpListener,
    sender: &Sender<Accepted>,
    is_stopped: &AtomicBool,
    check: &OriginCheck,
) {
    let opening = Arc::new(AtomicUsize::new(0));
    while !is_stopped.load(Ordering::Relaxed) {
        if opening.load(Ordering::Relaxed) >= MAX_HANDSHAKES {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                opening.fetch_add(1, Ordering::Relaxed);
                let (sender, check, opening) = (sender.clone(), check.clone(), opening.clone());
                thread::spawn(move || {
                    if let Ok(accepted) = open(stream, &check) {
                        let _ = sender.send(accepted);
                    }
                    opening.fetch_sub(1, Ordering::Relaxed);
                });
            }
            // Nobody is there, or somebody left before it was their turn.
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn prepare(stream: &TcpStream) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIME))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIME))?;
    Ok(())
}

fn open(stream: TcpStream, check: &OriginCheck) -> Result<Accepted> {
    prepare(&stream)?;
    let mut path = String::new();
    let on_request = |request: &Request,
                      response: Response|
     -> std::result::Result<Response, ErrorResponse> {
        let origin = request.headers().get("origin");
        if !check(origin.and_then(|value| value.to_str().ok())) {
            let mut refusal = ErrorResponse::new(Some("This page may not connect.".to_string()));
            *refusal.status_mut() = StatusCode::FORBIDDEN;
            return Err(refusal);
        }
        path = request.uri().to_string();
        Ok(response)
    };
    let socket = tungstenite::accept_hdr_with_config(stream, on_request, Some(config()))
        .map_err(|error| error.to_string())?;
    Ok(Accepted {
        socket: Socket::new(socket)?,
        path,
    })
}

/// Lets games connect with `ws://` addresses.
pub struct WebSocketServer {
    listener: Listener,
    is_public: bool,
    sockets: HashMap<PeerId, Socket>,
    closing: Vec<(Socket, Instant)>,
    last_peer: PeerId,
}

impl WebSocketServer {
    /// * `address` - `0.0.0.0:7777` for everyone who can reach this computer, `127.0.0.1:7777` for
    ///   games on it.
    pub fn bind(address: &str) -> Result<Self> {
        // Any page may be the game: it can be hosted anywhere.
        let listener = Listener::bind(address, Arc::new(|_| true))?;
        Ok(Self {
            is_public: !listener.address.ip().is_loopback(),
            listener,
            sockets: HashMap::new(),
            closing: Vec::new(),
            last_peer: 0,
        })
    }

    pub fn port(&self) -> u16 {
        self.listener.port()
    }
}

impl ServerTransport for WebSocketServer {
    fn poll(&mut self, events: &mut Vec<ServerEvent>) {
        while let Some(accepted) = self.listener.accept() {
            self.last_peer += 1;
            self.sockets.insert(self.last_peer, accepted.socket);
            events.push(ServerEvent::Connected(self.last_peer));
        }
        let mut gone = Vec::new();
        for (&peer, socket) in &mut self.sockets {
            let mut packets = Vec::new();
            let is_open = socket.receive(&mut packets);
            events.extend(packets.into_iter().map(|p| ServerEvent::Received(peer, p)));
            if !is_open {
                gone.push(peer);
            }
        }
        for peer in gone {
            self.sockets.remove(&peer);
            events.push(ServerEvent::Disconnected(peer));
        }
        self.closing.retain_mut(|(socket, since)| {
            since.elapsed() < CLOSE_TIME && socket.receive(&mut Vec::new())
        });
    }

    fn send(&mut self, peer: PeerId, channel: Channel, packet: &[u8]) {
        if let Some(socket) = self.sockets.get_mut(&peer) {
            socket.write(channel, packet);
        }
    }

    fn flush(&mut self) {
        for socket in self.sockets.values_mut() {
            socket.flush();
        }
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) {
        if let Some(mut socket) = self.sockets.remove(&peer) {
            socket.close(reason);
            self.closing.push((socket, Instant::now()));
        }
    }

    fn addresses(&self) -> Vec<String> {
        if !self.is_public {
            return Vec::new();
        }
        let ip = if self.listener.address.ip().is_unspecified() {
            local_ip()
        } else {
            Some(self.listener.address.ip().to_string())
        };
        ip.map(|ip| format!("ws://{ip}:{}", self.port()))
            .into_iter()
            .collect()
    }
}

/// The address of this computer on its network.
fn local_ip() -> Option<String> {
    // Nothing is sent: this only asks the system which way it would go.
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// Connects a Rust program, such as a bot, to a `ws://` address.
pub struct WebSocketClient {
    socket: Socket,
    is_new: bool,
    is_closed: bool,
}

impl WebSocketClient {
    pub fn connect(address: &str) -> Result<Self> {
        let rest = address
            .strip_prefix("ws://")
            .ok_or("Only ws:// addresses work here. Put a proxy in front for wss://.")?;
        let host = rest.split(['/', '?']).next().unwrap_or(rest);
        let host = if host.contains(':') {
            host.to_string()
        } else {
            format!("{host}:80")
        };
        let stream = TcpStream::connect(&host)?;
        prepare(&stream)?;
        let (socket, _) =
            tungstenite::client::client_with_config(address, stream, Some(config()))
                .map_err(|error| error.to_string())?;
        Ok(Self {
            socket: Socket::new(socket)?,
            is_new: true,
            is_closed: false,
        })
    }
}

impl ClientTransport for WebSocketClient {
    fn poll(&mut self, events: &mut Vec<ClientEvent>) {
        if self.is_closed {
            return;
        }
        if std::mem::take(&mut self.is_new) {
            events.push(ClientEvent::Connected);
        }
        let mut packets = Vec::new();
        let is_open = self.socket.receive(&mut packets);
        events.extend(packets.into_iter().map(ClientEvent::Received));
        if !is_open {
            self.is_closed = true;
            let reason = self.socket.close_reason();
            let reason = reason.unwrap_or("The connection was closed.");
            events.push(ClientEvent::Disconnected(reason.to_string()));
        }
    }

    fn send(&mut self, channel: Channel, packet: &[u8]) {
        if !self.is_closed {
            self.socket.send(channel, packet);
        }
    }

    fn close(&mut self, reason: &str) {
        self.socket.close(reason);
    }
}
