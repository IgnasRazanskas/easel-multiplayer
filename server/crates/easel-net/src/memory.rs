//! Connects clients to a server in the same program, for tests of game code without a network.

use crate::transport::{
    Channel, ClientEvent, ClientTransport, PeerId, ServerEvent, ServerTransport,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

enum FromClient {
    Connected(PeerId, Sender<ClientEvent>),
    Received(PeerId, Vec<u8>),
    Closed(PeerId),
}

pub struct MemoryServer {
    events: Receiver<FromClient>,
    clients: HashMap<PeerId, Sender<ClientEvent>>,
}

/// Makes clients for a [`MemoryServer`].
#[derive(Clone)]
pub struct MemoryNetwork {
    server: Sender<FromClient>,
    last_peer: Arc<AtomicU64>,
}

impl MemoryNetwork {
    /// The transport for the server, and what makes clients for it.
    pub fn create() -> (MemoryServer, MemoryNetwork) {
        let (server, events) = channel();
        let transport = MemoryServer {
            events,
            clients: HashMap::new(),
        };
        let network = MemoryNetwork {
            server,
            last_peer: Arc::new(AtomicU64::new(0)),
        };
        (transport, network)
    }

    pub fn connect(&self) -> MemoryClient {
        let peer = self.last_peer.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, events) = channel();
        let _ = sender.send(ClientEvent::Connected);
        let _ = self.server.send(FromClient::Connected(peer, sender));
        MemoryClient {
            peer,
            server: self.server.clone(),
            events,
        }
    }
}

impl ServerTransport for MemoryServer {
    fn poll(&mut self, events: &mut Vec<ServerEvent>) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                FromClient::Connected(peer, sender) => {
                    self.clients.insert(peer, sender);
                    events.push(ServerEvent::Connected(peer));
                }
                FromClient::Received(peer, packet) => {
                    if self.clients.contains_key(&peer) {
                        events.push(ServerEvent::Received(peer, packet));
                    }
                }
                FromClient::Closed(peer) => {
                    if self.clients.remove(&peer).is_some() {
                        events.push(ServerEvent::Disconnected(peer));
                    }
                }
            }
        }
    }

    fn send(&mut self, peer: PeerId, _channel: Channel, packet: &[u8]) {
        if let Some(client) = self.clients.get(&peer) {
            let _ = client.send(ClientEvent::Received(packet.to_vec()));
        }
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) {
        if let Some(client) = self.clients.remove(&peer) {
            let _ = client.send(ClientEvent::Disconnected(reason.to_string()));
        }
    }

    fn addresses(&self) -> Vec<String> {
        Vec::new()
    }
}

pub struct MemoryClient {
    peer: PeerId,
    server: Sender<FromClient>,
    events: Receiver<ClientEvent>,
}

impl ClientTransport for MemoryClient {
    fn poll(&mut self, events: &mut Vec<ClientEvent>) {
        events.extend(self.events.try_iter());
    }

    fn send(&mut self, _channel: Channel, packet: &[u8]) {
        let _ = self
            .server
            .send(FromClient::Received(self.peer, packet.to_vec()));
    }

    fn close(&mut self, _reason: &str) {
        let _ = self.server.send(FromClient::Closed(self.peer));
    }
}
