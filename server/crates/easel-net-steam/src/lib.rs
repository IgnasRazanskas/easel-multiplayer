//! Lets players join each other over the relay servers of Steam, which work behind any router and do
//! not show anyone's IP address. It is one more transport: games and server code do not notice.
//!
//! The address of a host is `steam://` and their Steam ID. Steam has to run on the computers of all
//! players, with an account that owns the game.

use easel_net::{
    Channel, ClientEvent, ClientTransport, PeerId, Relay, Result, ServerEvent, ServerTransport,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use steamworks::networking_sockets::{ListenSocket, NetConnection};
use steamworks::networking_types::{
    AppNetConnectionEnd, ListenSocketEvent, NetConnectionEnd, NetworkingConfigEntry,
    NetworkingConfigValue, NetworkingConnectionState, NetworkingIdentity, SendFlags,
};
use steamworks::{Client, SteamId};

const SCHEME: &str = "steam://";
/// Tells several listening sockets of one player apart. There is only this one.
const PORT: i32 = 0;
const CALLBACK_TIME: Duration = Duration::from_millis(5);
/// Packets taken from one connection at once, so that no connection keeps the others waiting.
const MAX_AT_ONCE: usize = 256;
/// Bytes that can wait for the other side. Steam does not take what is more, and has only 512 kB if nobody asks,
/// which a player who joins a large game can fill at once.
const MAX_BEHIND: i32 = 8 * 1024 * 1024;

/// The connection of this program to Steam.
pub struct Steam {
    client: Client,
    is_done: Arc<AtomicBool>,
}

impl Steam {
    /// Fails if Steam does not run on this computer.
    ///
    /// * `app_id` - The number of the game on Steam. 480 is Spacewar, which every account can use for
    ///   tests.
    pub fn start(app_id: u32) -> Result<Self> {
        let client = Client::init_app(app_id)
            .map_err(|error| format!("Steam is not available: {error}"))?;
        // Finding the way to the relays takes a while, so it starts before anyone needs them.
        client.networking_utils().init_relay_network_access();
        let is_done = Arc::new(AtomicBool::new(false));
        let (callbacks, is_stopped) = (client.clone(), is_done.clone());
        // On one thread for all transports, because Steam wants only one to do this.
        thread::spawn(move || {
            while !is_stopped.load(Ordering::Relaxed) {
                callbacks.run_callbacks();
                thread::sleep(CALLBACK_TIME);
            }
        });
        Ok(Self { client, is_done })
    }
}

impl Drop for Steam {
    fn drop(&mut self) {
        self.is_done.store(true, Ordering::Relaxed);
    }
}

impl Relay for Steam {
    fn host(&mut self) -> Result<Box<dyn ServerTransport>> {
        let listener = self
            .client
            .networking_sockets()
            .create_listen_socket_p2p(PORT, [room()])
            .map_err(|_| "Steam cannot host. Another game of this player may do so already.")?;
        let address = format!("{SCHEME}{}", self.client.user().steam_id().raw());
        // "Join Game" in the friends list of Steam starts the game of a friend with this.
        let start = format!("--connect {address}");
        self.client
            .friends()
            .set_rich_presence("connect", Some(&start));
        Ok(Box::new(SteamServer {
            client: self.client.clone(),
            listener,
            address,
            connections: HashMap::new(),
            peers: HashMap::new(),
            lost: Vec::new(),
            last_peer: 0,
        }))
    }

    fn join(&mut self, address: &str) -> Result<Box<dyn ClientTransport>> {
        let host = parse_address(address)
            .ok_or_else(|| format!("{address} is not the address of a game on Steam"))?;
        if host == self.client.user().steam_id() {
            return Err("This is your own game. Steam cannot connect an account to itself.".into());
        }
        let connection = self
            .client
            .networking_sockets()
            .connect_p2p(NetworkingIdentity::new_steam_id(host), PORT, [room()])
            .map_err(|_| "Steam cannot connect")?;
        Ok(Box::new(SteamClient {
            client: self.client.clone(),
            connection: Some(connection),
            is_connected: false,
            is_lost: false,
        }))
    }
}

fn parse_address(address: &str) -> Option<SteamId> {
    let id: u64 = address.strip_prefix(SCHEME)?.parse().ok()?;
    Some(SteamId::from_raw(id))
}

fn room() -> NetworkingConfigEntry {
    NetworkingConfigEntry::new_int32(NetworkingConfigValue::SendBufferSize, MAX_BEHIND)
}

/// False if a packet that has to arrive does not, because the other side is too far behind, the packet is larger
/// than Steam takes, or the connection just ended. What follows would not fit to what is there without it, so
/// the connection has to end then.
#[must_use]
fn send(connection: &NetConnection, channel: Channel, packet: &[u8]) -> bool {
    let flags = match channel {
        Channel::Reliable => SendFlags::RELIABLE_NO_NAGLE,
        Channel::Unreliable => SendFlags::UNRELIABLE_NO_NAGLE,
    };
    connection.send_message(packet, flags).is_ok() || channel == Channel::Unreliable
}

fn receive(connection: &mut NetConnection) -> Vec<Vec<u8>> {
    let messages = connection.receive_messages(MAX_AT_ONCE).unwrap_or_default();
    messages.iter().map(|m| m.data().to_vec()).collect()
}

/// Closes a connection once everything before it has been sent. The server says why in its last
/// message. Steam could take a text too, but steamworks 0.12 frees that before Steam reads it.
fn close(connection: NetConnection) {
    let end = NetConnectionEnd::App(AppNetConnectionEnd::generic_normal());
    connection.close(end, None, true);
}

struct SteamServer {
    client: Client,
    listener: ListenSocket,
    address: String,
    connections: HashMap<PeerId, NetConnection>,
    /// Who is connected. An account can be there once.
    peers: HashMap<SteamId, PeerId>,
    /// Those that did not get something, which nobody was told yet.
    lost: Vec<PeerId>,
    last_peer: PeerId,
}

impl SteamServer {
    /// Forgets a player, if they are there.
    fn remove(&mut self, id: SteamId, events: &mut Vec<ServerEvent>) {
        if let Some(peer) = self.peers.remove(&id) {
            if let Some(connection) = self.connections.remove(&peer) {
                close(connection);
                events.push(ServerEvent::Disconnected(peer));
            }
        }
    }
}

impl ServerTransport for SteamServer {
    fn poll(&mut self, events: &mut Vec<ServerEvent>) {
        events.extend(self.lost.drain(..).map(ServerEvent::Disconnected));
        while let Some(event) = self.listener.try_receive_event() {
            match event {
                // The server itself says who may join.
                ListenSocketEvent::Connecting(request) => {
                    let _ = request.accept();
                }
                ListenSocketEvent::Connected(event) => {
                    let Some(id) = event.remote().steam_id() else {
                        continue;
                    };
                    self.remove(id, events); // they come back before the old connection timed out
                    self.last_peer += 1;
                    self.peers.insert(id, self.last_peer);
                    self.connections
                        .insert(self.last_peer, event.take_connection());
                    events.push(ServerEvent::Connected(self.last_peer));
                }
                ListenSocketEvent::Disconnected(event) => {
                    if let Some(id) = event.remote().steam_id() {
                        self.remove(id, events);
                    }
                }
            }
        }
        for (&peer, connection) in &mut self.connections {
            let packets = receive(connection).into_iter();
            events.extend(packets.map(|packet| ServerEvent::Received(peer, packet)));
        }
    }

    fn send(&mut self, peer: PeerId, channel: Channel, packet: &[u8]) {
        let connection = self.connections.get(&peer);
        if connection.is_some_and(|connection| !send(connection, channel, packet)) {
            eprintln!("Steam does not take more for a player, so their connection ends");
            self.disconnect(peer, "");
            self.lost.push(peer);
        }
    }

    fn disconnect(&mut self, peer: PeerId, _reason: &str) {
        self.lost.retain(|other| *other != peer);
        self.peers.retain(|_, other| *other != peer);
        if let Some(connection) = self.connections.remove(&peer) {
            close(connection);
        }
    }

    fn addresses(&self) -> Vec<String> {
        vec![self.address.clone()]
    }
}

impl Drop for SteamServer {
    fn drop(&mut self) {
        self.client.friends().set_rich_presence("connect", None);
    }
}

struct SteamClient {
    client: Client,
    connection: Option<NetConnection>,
    is_connected: bool,
    /// The host did not get something.
    is_lost: bool,
}

impl ClientTransport for SteamClient {
    fn poll(&mut self, events: &mut Vec<ClientEvent>) {
        let Some(connection) = &mut self.connection else {
            return;
        };
        let info = self
            .client
            .networking_sockets()
            .get_connection_info(connection);
        let state = info.ok().and_then(|info| info.state().ok());
        let is_there = matches!(state, Some(NetworkingConnectionState::Connected));
        if is_there && !self.is_connected {
            self.is_connected = true;
            events.push(ClientEvent::Connected);
        }
        // Also after the end, because the last messages say why it ended.
        let packets = receive(connection).into_iter();
        events.extend(packets.map(ClientEvent::Received));
        let is_open = matches!(
            state,
            Some(
                NetworkingConnectionState::Connecting
                    | NetworkingConnectionState::FindingRoute
                    | NetworkingConnectionState::Connected
            )
        );
        if !is_open || self.is_lost {
            let reason = if self.is_connected {
                "The connection to the host was lost."
            } else {
                "The host could not be reached over Steam."
            };
            self.close("");
            events.push(ClientEvent::Disconnected(reason.to_string()));
        }
    }

    fn send(&mut self, channel: Channel, packet: &[u8]) {
        if let Some(connection) = self.connection.as_ref().filter(|_| self.is_connected) {
            self.is_lost |= !send(connection, channel, packet);
        }
    }

    fn close(&mut self, _reason: &str) {
        if let Some(connection) = self.connection.take() {
            close(connection);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_address_of_a_host() {
        let id = parse_address("steam://76561197960287930");
        assert_eq!(id.map(|id| id.raw()), Some(76561197960287930));
        for address in ["steam://", "steam://ada", "ws://76561197960287930"] {
            assert!(parse_address(address).is_none(), "{address}");
        }
    }
}
