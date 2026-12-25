use easel_net::websocket::{WebSocketClient, WebSocketServer};
use easel_net::{Channel, ClientEvent, ClientTransport, ServerEvent, ServerTransport};
use std::thread::sleep;
use std::time::Duration;

/// What arrives within some milliseconds, or as soon as something does.
fn wait(client: &mut WebSocketClient, milliseconds: u64) -> Vec<Vec<u8>> {
    let mut events = Vec::new();
    for _ in 0..milliseconds {
        client.poll(&mut events);
        events.retain(|event| matches!(event, ClientEvent::Received(_)));
        if !events.is_empty() {
            break;
        }
        sleep(Duration::from_millis(1));
    }
    let packets = events.into_iter().map(|event| match event {
        ClientEvent::Received(packet) => packet,
        _ => unreachable!(),
    });
    packets.collect()
}

#[test]
fn keeps_packets_until_the_server_has_sent_all() {
    let mut server = WebSocketServer::bind("127.0.0.1:0").unwrap();
    let address = format!("ws://127.0.0.1:{}", server.port());
    let mut client = WebSocketClient::connect(&address).unwrap();
    let mut events = Vec::new();
    while events.is_empty() {
        server.poll(&mut events);
    }
    let [ServerEvent::Connected(peer)] = events[..] else {
        panic!("{events:?}");
    };
    for number in 0..3 {
        server.send(peer, Channel::Unreliable, &[number]);
    }
    assert!(wait(&mut client, 50).is_empty());
    server.flush();
    let mut packets = wait(&mut client, 1000);
    while packets.len() < 3 {
        packets.extend(wait(&mut client, 1000));
    }
    assert_eq!(packets, [[0], [1], [2]]);
}
