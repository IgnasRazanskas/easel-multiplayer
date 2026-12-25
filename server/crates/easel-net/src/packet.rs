//! Turns messages and transforms into bytes and back. `network-protocol.js` of a project does the
//! same, and `tests/protocol-vectors.json` has packets that both are tested with.
//!
//! The first byte is the kind of the packet. Messages are JSON, which is easy to extend and to look
//! at. Transforms are sent all the time, so they are packed and [rounded](crate::rounding).

use crate::math::{is_finite, Quat, Vec3};
use crate::rounding::{Precision, Turned};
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
/// How a predicted character was at a step, for its player.
pub const ANSWER: u8 = 4;
/// What a player held down in the last steps, for a predicted character.
pub const INPUTS: u8 = 5;
/// Many messages at once, which arrive and in order. See `packed.rs`.
pub const PACKED: u8 = 6;

/// Small enough to not be split up on the way.
const MAX_TRANSFORMS_SIZE: usize = 1150;

const POSITION: u8 = 1;
const ROTATION: u8 = 2;
const SCALE: u8 = 4;
const TELEPORT: u8 = 8;
/// The rotation is only around the Y axis.
const UPRIGHT: u8 = 16;

/// Where an object is. What is `None` is not synchronized. Others get it rounded.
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
    Answer(Answer),
    Inputs(Inputs),
    /// Many messages, still compressed. Only servers send them, and nobody else's are unpacked.
    Packed(Vec<u8>),
}

/// How a predicted character was before a step, with all inputs until then.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub id: ObjectId,
    pub tick: u32,
    /// Steps that the server has gone on since, partly with a guess.
    pub behind: u8,
    /// How many steps before its turn the newest input was there. Negative if it was late.
    pub margin: i16,
    /// The server put it somewhere else at once.
    pub is_jump: bool,
    /// Its place and the state of its movement, as only both sides know them.
    pub words: Vec<u32>,
}

/// What a player held down, in one step after the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    pub id: ObjectId,
    pub first: u32,
    /// Words of each input.
    pub size: usize,
    /// How many steps in a row had the same one.
    pub runs: Vec<(u8, Vec<u32>)>,
}

pub fn encode_answer(answer: &Answer) -> Vec<u8> {
    let mut packet = vec![ANSWER];
    packet.extend(answer.id.to_le_bytes());
    packet.extend(answer.tick.to_le_bytes());
    packet.extend([answer.behind, u8::from(answer.is_jump)]);
    packet.extend(answer.margin.to_le_bytes());
    packet.extend(answer.words.iter().flat_map(|word| word.to_le_bytes()));
    packet
}

pub fn encode_inputs(inputs: &Inputs) -> Vec<u8> {
    let mut packet = vec![INPUTS];
    packet.extend(inputs.id.to_le_bytes());
    packet.extend(inputs.first.to_le_bytes());
    packet.push(inputs.size as u8);
    for (count, input) in &inputs.runs {
        packet.push(*count);
        packet.extend(input.iter().flat_map(|word| word.to_le_bytes()));
    }
    packet
}

fn read_answer(bytes: &[u8]) -> Option<Answer> {
    let mut reader = Reader(bytes);
    let id = u32::from_le_bytes(reader.take()?);
    let tick = u32::from_le_bytes(reader.take()?);
    let [behind, is_jump] = reader.take()?;
    let margin = i16::from_le_bytes(reader.take()?);
    let words = reader.words(reader.0.len() / 4)?;
    let is_jump = is_jump != 0;
    Some(Answer { id, tick, behind, margin, is_jump, words })
}

fn read_inputs(bytes: &[u8]) -> Option<Inputs> {
    let mut reader = Reader(bytes);
    let id = u32::from_le_bytes(reader.take()?);
    let first = u32::from_le_bytes(reader.take()?);
    let [size] = reader.take()?;
    let size = usize::from(size);
    let mut runs = Vec::new();
    while !reader.0.is_empty() {
        let [count] = reader.take()?;
        runs.push((count, reader.words(size)?));
    }
    Some(Inputs { id, first, size, runs })
}

/// How a packet has to travel. Transports only see bytes, so they ask for it here.
pub fn channel_of(packet: &[u8]) -> Channel {
    match packet.first() {
        Some(&MESSAGE | &PACKED) => Channel::Reliable,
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
pub fn encode_transforms(
    time: f64,
    precision: Precision,
    transforms: &[Transform],
) -> Vec<Vec<u8>> {
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut previous = 0;
    for transform in transforms {
        if let Some(packet) = packets.last_mut() {
            let size = packet.len();
            write_transform(packet, precision, previous, transform);
            previous = transform.id;
            if packet.len() <= MAX_TRANSFORMS_SIZE {
                continue;
            }
            packet.truncate(size);
        }
        let mut packet = vec![TRANSFORMS];
        packet.extend(time.to_le_bytes());
        packet.push(precision.byte());
        write_transform(&mut packet, precision, 0, transform);
        previous = transform.id;
        packets.push(packet);
    }
    packets
}

/// * `previous` - The id before it in the same packet. They mostly follow each other, and small numbers
///   take one byte.
fn write_transform(
    packet: &mut Vec<u8>,
    precision: Precision,
    previous: ObjectId,
    transform: &Transform,
) {
    write_number(packet, i64::from(transform.id) - i64::from(previous));
    let position = transform.position.filter(|position| is_finite(position));
    let turned = transform.rotation.map(Turned::of);
    let mut flags = 0;
    let mut flag = |bit: u8, is_set: bool| flags |= if is_set { bit } else { 0 };
    flag(POSITION, position.is_some());
    flag(ROTATION, turned.is_some());
    flag(SCALE, transform.scale.is_some());
    flag(TELEPORT, transform.teleport);
    flag(UPRIGHT, matches!(turned, Some(Turned::Upright(_))));
    packet.push(flags);
    for value in position.iter().flatten() {
        write_number(packet, precision.steps(*value));
    }
    match turned {
        Some(Turned::Upright(steps)) => packet.extend(steps.to_le_bytes()),
        Some(Turned::Any(bits)) => packet.extend(&bits.to_le_bytes()[..6]),
        None => {}
    }
    for value in transform.scale.iter().flatten() {
        packet.extend(value.to_le_bytes());
    }
}

/// Writes a whole number in as few bytes as it needs: seven bits in each, and whether more follow. The
/// lowest bit is the sign.
fn write_number(packet: &mut Vec<u8>, value: i64) {
    let mut rest = (value << 1 ^ value >> 63) as u64;
    while rest >= 0x80 {
        packet.push(rest as u8 | 0x80);
        rest >>= 7;
    }
    packet.push(rest as u8);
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
        Some(&ANSWER) => {
            let answer = read_answer(&packet[1..]).map(Packet::Answer);
            answer.ok_or_else(|| "The packet is cut off".to_string())
        }
        Some(&INPUTS) => {
            let inputs = read_inputs(&packet[1..]).map(Packet::Inputs);
            inputs.ok_or_else(|| "The packet is cut off".to_string())
        }
        Some(&PACKED) => Ok(Packet::Packed(packet[1..].to_vec())),
        Some(kind) => Err(format!("Unknown packet {kind}")),
        None => Err("The packet is empty".to_string()),
    }
}

fn read_transforms<M>(bytes: &[u8]) -> Option<Packet<M>> {
    let mut reader = Reader(bytes);
    let time = f64::from_le_bytes(reader.take()?);
    let [precision] = reader.take()?;
    let precision = Precision::from_byte(precision);
    let mut transforms = Vec::new();
    let mut id = 0;
    while !reader.0.is_empty() {
        id = (i64::from(id) + reader.number()?) as ObjectId;
        let [flags] = reader.take()?;
        let mut transform = Transform {
            id,
            teleport: flags & TELEPORT != 0,
            ..Transform::default()
        };
        if flags & POSITION != 0 {
            let mut next = || Some(precision.value(reader.number()?));
            transform.position = Some([next()?, next()?, next()?]);
        }
        if flags & ROTATION != 0 {
            let turned = if flags & UPRIGHT != 0 {
                Turned::Upright(i16::from_le_bytes(reader.take()?))
            } else {
                let [a, b, c, d, e, f] = reader.take()?;
                Turned::Any(u64::from_le_bytes([a, b, c, d, e, f, 0, 0]))
            };
            transform.rotation = Some(turned.rotation());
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

    fn words(&mut self, count: usize) -> Option<Vec<u32>> {
        (0..count).map(|_| self.take().map(u32::from_le_bytes)).collect()
    }

    /// See [`write_number`].
    fn number(&mut self) -> Option<i64> {
        let mut value = 0_u64;
        for shift in (0..64).step_by(7) {
            let [byte] = self.take()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some((value >> 1) as i64 ^ -((value & 1) as i64));
            }
        }
        None
    }

    fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_le_bytes(self.take()?);
        }
        Some(values)
    }
}
