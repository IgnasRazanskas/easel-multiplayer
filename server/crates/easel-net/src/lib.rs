//! What a server and its games agree on: the [`packet`] format, the messages in it, and how packets
//! travel. Everything above [`transport`] is the same whether they go over WebSockets or a relay.

pub mod changes;
pub mod math;
pub mod memory;
pub mod message;
#[cfg(feature = "compression")]
pub mod packed;
pub mod packet;
pub mod rounding;
pub mod transport;
#[cfg(feature = "websocket")]
pub mod websocket;

pub use message::{
    Authority, ClientMessage, PlayerInfo, RpcTarget, ServerMessage, SpawnData, Vars,
};
pub use packet::{Packet, Transform};
pub use rounding::Precision;
pub use serde_json::{json, Value};
pub use transport::{
    Channel, ClientEvent, ClientTransport, Error, PeerId, Relay, Result, ServerEvent,
    ServerTransport,
};

/// Both sides have to speak the same version.
pub const PROTOCOL_VERSION: u32 = 3;

/// Names a player. 0 is the server.
pub type PlayerId = u32;
/// Names a networked object. 0 is none, or the game itself for calls.
pub type ObjectId = u32;
