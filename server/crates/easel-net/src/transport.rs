//! How packets travel. A server can listen on several transports at once, and neither the server nor
//! a game can tell them apart: implement [`ServerTransport`] and [`ClientTransport`] to add another.
//!
//! Nothing here blocks. The server asks each transport for news with `poll` many times a second.

/// Names a connection of one transport. Never used again after it is gone.
pub type PeerId = u64;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// Whether a packet has to arrive. [`crate::packet::channel_of`] tells it from the packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// It arrives, and in the order it was sent in.
    Reliable,
    /// It may get lost or be overtaken, and is dropped rather than sent late.
    Unreliable,
}

#[derive(Debug)]
pub enum ServerEvent {
    Connected(PeerId),
    Received(PeerId, Vec<u8>),
    /// The other side left, or got lost. Not sent after [`ServerTransport::disconnect`].
    Disconnected(PeerId),
}

/// The server's end: takes connections of many games.
pub trait ServerTransport {
    /// Adds what happened since the last time.
    fn poll(&mut self, events: &mut Vec<ServerEvent>);

    /// Sends a packet. Does nothing if the peer is gone.
    fn send(&mut self, peer: PeerId, channel: Channel, packet: &[u8]);

    /// The server has sent all that it has for now. A transport may wait for this, to hand over many
    /// packets at once.
    fn flush(&mut self) {}

    /// Closes a connection once everything before it has been sent.
    fn disconnect(&mut self, peer: PeerId, reason: &str);

    /// What players on other computers give `network.connect`. Empty if they cannot reach it.
    fn addresses(&self) -> Vec<String>;
}

#[derive(Debug)]
pub enum ClientEvent {
    Connected,
    Received(Vec<u8>),
    Disconnected(String),
}

/// A game's end: one connection to a server.
pub trait ClientTransport {
    /// Adds what happened since the last time.
    fn poll(&mut self, events: &mut Vec<ClientEvent>);

    /// Sends a packet. Does nothing unless it is connected.
    fn send(&mut self, channel: Channel, packet: &[u8]);

    fn close(&mut self, reason: &str);
}

/// A service that connects players who cannot reach each other directly, such as that of Steam. It
/// makes ordinary transports, so nothing else has to know about it.
pub trait Relay: Send {
    /// Lets players join a server on this computer. Its addresses start with the name of the relay,
    /// such as `steam://…`.
    fn host(&mut self) -> Result<Box<dyn ServerTransport>>;

    /// Joins the server at such an address.
    fn join(&mut self, address: &str) -> Result<Box<dyn ClientTransport>>;
}
