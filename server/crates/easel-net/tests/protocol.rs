//! `src/main/play/runtime/network.test.ts` of Easel reads the same file.

use easel_net::math::from_euler;
use easel_net::packed::{encode_packed, unpack};
use easel_net::packet::{channel_of, decode, encode, encode_transforms, Packet};
use easel_net::{json, Channel, ClientMessage, ServerMessage, Transform, Value, PROTOCOL_VERSION};
use serde::de::DeserializeOwned;
use serde::Serialize;

fn vectors() -> Value {
    serde_json::from_str(include_str!("protocol-vectors.json")).unwrap()
}

/// Reads each message, and writes it again without a difference.
fn check<M: Serialize + DeserializeOwned>(messages: &Value) {
    for message in messages.as_array().unwrap() {
        let mut packet = vec![1];
        packet.extend(message.to_string().into_bytes());
        let Packet::Message(read) = decode::<M>(&packet).unwrap() else {
            panic!("{message} is not a message");
        };
        let written: Value = serde_json::from_slice(&encode(&read)[1..]).unwrap();
        assert_eq!(&written, message);
    }
}

#[test]
fn reads_and_writes_the_messages_of_games() {
    let vectors = vectors();
    assert_eq!(vectors["version"], PROTOCOL_VERSION);
    check::<ClientMessage>(&vectors["client"]);
    check::<ServerMessage>(&vectors["server"]);
}

fn bytes_of(hex: &Value) -> Vec<u8> {
    let hex = hex.as_str().unwrap();
    let bytes = (0..hex.len()).step_by(2);
    let bytes = bytes.map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap());
    bytes.collect()
}

/// What is still compressed in a packet.
fn packed_in(packet: &[u8]) -> Vec<u8> {
    match decode::<ServerMessage>(packet).unwrap() {
        Packet::Packed(packed) => packed,
        other => panic!("{other:?}"),
    }
}

#[test]
fn unpacks_many_messages() {
    let vectors = vectors();
    let packed = packed_in(&bytes_of(&vectors["packed"]["hex"]));
    let messages: Vec<Value> = unpack(&packed).unwrap();
    assert_eq!(Value::from(messages), vectors["packed"]["messages"]);
    for length in 0..packed.len() {
        assert!(unpack::<Value>(&packed[..length]).is_err());
    }
}

#[test]
fn packs_as_much_as_any_transport_takes() {
    // Numbers without any order, which hardly get smaller.
    let mut random = 1_u64;
    let mut next = || {
        random = random.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
        random >> 8
    };
    let messages: Vec<Value> = (0..4000)
        .map(|id| json!({ "id": id, "numbers": [next(), next(), next(), next(), next()] }))
        .collect();
    let packets = encode_packed(&messages);
    assert!(packets.len() > 1);
    let mut read: Vec<Value> = Vec::new();
    for packet in &packets {
        assert!(packet.len() <= 256 * 1024, "{} bytes", packet.len());
        assert_eq!(channel_of(packet), Channel::Reliable);
        read.extend(unpack(&packed_in(packet)).unwrap());
    }
    assert_eq!(read, messages);
    assert!(encode_packed::<Value>(&[]).is_empty());
}

#[test]
fn does_not_unpack_without_end() {
    let small = encode_packed(&["a".repeat(15 << 20)]);
    assert!(unpack::<String>(&packed_in(&small[0])).is_ok());
    let bomb = encode_packed(&["a".repeat(17 << 20)]);
    assert!(bomb[0].len() < 100_000, "It looks harmless");
    let problem = unpack::<String>(&packed_in(&bomb[0])).unwrap_err();
    assert!(problem.contains("too much"), "{problem}");
}

#[test]
fn packs_transforms_like_games_do() {
    let vectors = vectors();
    let bytes = bytes_of(&vectors["transforms"]["hex"]);
    let transforms = [
        Transform {
            id: 7,
            position: Some([1.0, -2.0, 0.5]),
            rotation: Some([0.0, 0.0, 0.0, 1.0]),
            ..Transform::default()
        },
        Transform {
            id: 258,
            position: Some([0.0; 3]),
            scale: Some([2.0; 3]),
            teleport: true,
            ..Transform::default()
        },
    ];
    assert_eq!(encode_transforms(1.5, &transforms), vec![bytes.clone()]);
    let expected = Packet::Transforms {
        time: 1.5,
        transforms: transforms.to_vec(),
    };
    assert_eq!(decode::<ClientMessage>(&bytes).unwrap(), expected);
    // Whatever a broken game sends is an error, not a crash.
    for length in 0..bytes.len() {
        assert!(decode::<ClientMessage>(&bytes[..length]).is_err());
    }
}

#[test]
fn splits_many_transforms() {
    let transforms: Vec<Transform> = (0..100)
        .map(|id| Transform {
            id,
            position: Some([0.0; 3]),
            ..Transform::default()
        })
        .collect();
    let packets = encode_transforms(0.0, &transforms);
    assert!(packets.len() > 1);
    assert!(packets.iter().all(|packet| packet.len() <= 1150));
}

#[test]
fn turns_like_the_engine() {
    for euler in vectors()["euler"].as_array().unwrap() {
        let numbers = |name: &str| -> Vec<f32> {
            let list = euler[name].as_array().unwrap();
            list.iter().map(|v| v.as_f64().unwrap() as f32).collect()
        };
        let degrees = numbers("degrees");
        let rotation = from_euler([degrees[0], degrees[1], degrees[2]]);
        for (value, expected) in rotation.iter().zip(numbers("quaternion")) {
            assert!((value - expected).abs() < 0.00001, "{rotation:?}");
        }
    }
}
