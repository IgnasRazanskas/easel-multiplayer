//! Many messages in few packets, for a game that joins. Most of the text is the same for each object, so
//! together they are compressed to about a fifth. One alone would hardly get smaller.

use crate::packet::PACKED;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::io::{Read, Write};

/// Bytes of text in one packet. No transport has to take more than this at once, even if nothing in it
/// can be compressed. Only a single message that is longer goes over it.
const MAX_TEXT: usize = 240 * 1024;
/// Bytes that a packet can become. A small one could say that it has gigabytes in it.
const MAX_UNPACKED: u64 = 16 * 1024 * 1024;
/// More takes much longer, and saves little.
const LEVEL: u32 = 6;

/// Packs messages, which arrive in this order, into as many packets as that takes.
pub fn encode_packed<M: Serialize>(messages: &[M]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    // A list in JSON, without its end.
    let mut text = Vec::new();
    for message in messages {
        let start = text.len();
        text.push(if start == 0 { b'[' } else { b',' });
        serde_json::to_writer(&mut text, message).expect("messages can always be JSON");
        if start > 0 && text.len() >= MAX_TEXT {
            let mut last = text.split_off(start);
            last[0] = b'[';
            packets.push(pack(text));
            text = last;
        }
    }
    if !text.is_empty() {
        packets.push(pack(text));
    }
    packets
}

fn pack(mut text: Vec<u8>) -> Vec<u8> {
    text.push(b']');
    let mut encoder = ZlibEncoder::new(vec![PACKED], Compression::new(LEVEL));
    let written = encoder.write_all(&text).and_then(|()| encoder.finish());
    written.expect("a list of bytes takes everything")
}

/// Reads what is in a [`crate::Packet::Packed`]. The error says what is wrong with it, for the log.
pub fn unpack<M: DeserializeOwned>(packed: &[u8]) -> Result<Vec<M>, String> {
    let mut text = Vec::new();
    let mut reader = ZlibDecoder::new(packed).take(MAX_UNPACKED + 1);
    let size = reader.read_to_end(&mut text);
    if size.map_err(|error| error.to_string())? as u64 > MAX_UNPACKED {
        return Err("There is too much in the packet".to_string());
    }
    serde_json::from_slice(&text).map_err(|error| error.to_string())
}
