//! Turns messages and transforms into bytes and back. `network-protocol.js` of a project does the
//! same, and `tests/protocol-vectors.json` has packets that both are tested with.
//!
//! The first byte is the kind of the packet. Messages are JSON, which is easy to extend and to look
//! at. Transforms are sent all the time, so they are packed: little endian, 32-bit floats.

use crate::math::{Quat, Vec3};
use crate::transport::Channel;
use crate::ObjectId;
use serde::de::DeserializeOwned;
use serde::Serialize;

/// A message that arrives, and in order.
pub const MESSAGE: u8 = 1;
/// Where objects are.
pub const TRANSFORMS: u8 = 2;
/// A message that may get lost, because a newer one follows soon.
pub const QUICK: u8 = 3;

/// Small enough to not be split up on the way.
const MAX_TRANSFORMS_SIZE: usize = 1150;
const HEADER: usize = 1 + 8 + 2;

const POSITION: u8 = 1;
const ROTATION: u8 = 2;
const SCALE: u8 = 4;
const TELEPORT: u8 = 8;

/// Where an object is. What is `None` is not synchronized.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transform {
    pub id: ObjectId,
    pub position: Option<Vec3>,
    pub rotation: Option<Quat>,
    pub scale: Option<Vec3>,
    /// It jumped there, so it is not moved smoothly.
    pub teleport: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Packet<M> {
    Message(M),
    /// The time is that of the sender, in seconds.
    Transforms { time: f64, transforms: Vec<Transform> },
}

/// How a packet has to travel. Transports only see bytes, so they ask for it here.
pub fn channel_of(packet: &[u8]) -> Channel {
    match packet.first() {
        Some(&MESSAGE) => Channel::Reliable,
        _ => Channel::Unreliable,
    }
}

pub fn encode<M: Serialize>(message: &M) -> Vec<u8> {
    encode_as(MESSAGE, message)
}

/// For messages that may get lost.
pub fn encode_quick<M: Serialize>(message: &M) -> Vec<u8> {
    encode_as(QUICK, message)
}

fn encode_as<M: Serialize>(kind: u8, message: &M) -> Vec<u8> {
    let mut packet = vec![kind];
    serde_json::to_writer(&mut packet, message).expect("messages can always be JSON");
    packet
}

/// Packs transforms into as many packets as that takes.
pub fn encode_transforms(time: f64, transforms: &[Transform]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    let mut start = 0;
    while start < transforms.len() {
        let mut size = HEADER;
        let mut end = start;
        while end < transforms.len() {
            let next = size + size_of(&transforms[end]);
            if end > start && next > MAX_TRANSFORMS_SIZE {
                break;
            }
            size = next;
            end += 1;
        }
        packets.push(write_transforms(time, &transforms[start..end], size));
        start = end;
    }
    packets
}

fn size_of(transform: &Transform) -> usize {
    let part = |is_there: bool, size: usize| if is_there { size } else { 0 };
    5 + part(transform.position.is_some(), 12)
        + part(transform.rotation.is_some(), 16)
        + part(transform.scale.is_some(), 12)
}

fn write_transforms(time: f64, transforms: &[Transform], size: usize) -> Vec<u8> {
    let mut packet = Vec::with_capacity(size);
    packet.push(TRANSFORMS);
    packet.extend_from_slice(&time.to_le_bytes());
    packet.extend_from_slice(&(transforms.len() as u16).to_le_bytes());
    for transform in transforms {
        packet.extend_from_slice(&transform.id.to_le_bytes());
        let mut flags = 0;
        if transform.position.is_some() {
            flags |= POSITION;
        }
        if transform.rotation.is_some() {
            flags |= ROTATION;
        }
        if transform.scale.is_some() {
            flags |= SCALE;
        }
        if transform.teleport {
            flags |= TELEPORT;
        }
        packet.push(flags);
        let mut write = |values: &[f32]| {
            for value in values {
                packet.extend_from_slice(&value.to_le_bytes());
            }
        };
        if let Some(position) = &transform.position {
            write(position);
        }
        if let Some(rotation) = &transform.rotation {
            write(rotation);
        }
        if let Some(scale) = &transform.scale {
            write(scale);
        }
    }
    packet
}

/// Reads a packet. The error says what is wrong with it, for the log.
pub fn decode<M: DeserializeOwned>(packet: &[u8]) -> Result<Packet<M>, String> {
    match packet.first() {
        Some(&MESSAGE) | Some(&QUICK) => serde_json::from_slice(&packet[1..])
            .map(Packet::Message)
            .map_err(|error| error.to_string()),
        Some(&TRANSFORMS) => {
            read_transforms(&packet[1..]).ok_or_else(|| "The packet is cut off".to_string())
        }
        Some(kind) => Err(format!("Unknown packet {kind}")),
        None => Err("The packet is empty".to_string()),
    }
}

fn read_transforms<M>(bytes: &[u8]) -> Option<Packet<M>> {
    let mut reader = Reader(bytes);
    let time = f64::from_le_bytes(reader.take()?);
    let count = u16::from_le_bytes(reader.take()?);
    let mut transforms = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let id = u32::from_le_bytes(reader.take()?);
        let [flags] = reader.take::<1>()?;
        let mut transform = Transform {
            id,
            teleport: flags & TELEPORT != 0,
            ..Transform::default()
        };
        if flags & POSITION != 0 {
            transform.position = Some(reader.floats()?);
        }
        if flags & ROTATION != 0 {
            transform.rotation = Some(reader.floats()?);
        }
        if flags & SCALE != 0 {
            transform.scale = Some(reader.floats()?);
        }
        transforms.push(transform);
    }
    Some(Packet::Transforms { time, transforms })
}

/// Takes bytes from the front, or nothing if there are too few.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes: [u8; N] = self.0.get(..N)?.try_into().ok()?;
        self.0 = &self.0[N..];
        Some(bytes)
    }

    fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_le_bytes(self.take()?);
        }
        Some(values)
    }
}
