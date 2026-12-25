//! `src/main/play/runtime/network.test.ts` of Easel reads the same file.

use easel_net::math::from_euler;
use easel_net::packet::{decode, encode, encode_transforms, Packet};
use easel_net::{ClientMessage, ServerMessage, Transform, Value, PROTOCOL_VERSION};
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

#[test]
fn packs_transforms_like_games_do() {
    let vectors = vectors();
    let hex = vectors["transforms"]["hex"].as_str().unwrap();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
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
