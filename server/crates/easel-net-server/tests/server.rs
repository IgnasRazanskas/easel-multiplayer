//! Runs whole games in memory: a server, and clients that join it.

use easel_net::memory::{MemoryNetwork, MemoryServer};
use easel_net::packet::{channel_of, decode, encode};
use easel_net::{
    Channel, ClientEvent, ClientTransport, Packet, PeerId, ServerEvent, ServerMessage,
    ServerTransport, PROTOCOL_VERSION,
};
use easel_net_client::math::Vec3;
use easel_net_client::{Client, Event, RpcTarget};
use easel_net_server::{
    json, App, Behaviour, Config, Game, ObjectId, PlayerId, Server, Value, View, World,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const PLAYER: &str = "prefabs/Player.prefab.json";

struct TestGame;

impl Game for TestGame {
    fn accept(&mut self, _world: &World, name: &str, _data: &Value) -> Result<(), String> {
        if name == "Mallory" {
            return Err("Not you.".to_string());
        }
        Ok(())
    }

    fn rpc(&mut self, world: &mut World, from: PlayerId, name: &str, args: &Value) {
        if name == "chat" {
            world.broadcast("chat", json!({ "from": from, "text": args }));
        }
    }
}

/// Can be damaged by calls, and goes away then.
struct Crate {
    health: i64,
}

impl Behaviour for Crate {
    fn spawned(&mut self, world: &mut World, id: ObjectId) {
        world.set_var(id, "health", self.health);
    }

    fn rpc(&mut self, world: &mut World, id: ObjectId, _from: PlayerId, name: &str, args: &Value) {
        if name == "damage" {
            self.health -= args.as_i64().unwrap_or(0);
            world.set_var(id, "health", self.health);
            if self.health <= 0 {
                world.call(id, "break", Value::Null);
                world.despawn(id);
            }
        }
    }
}

/// Moves how its owner tells it to.
struct Driven;

impl Behaviour for Driven {
    fn tick(&mut self, world: &mut World, id: ObjectId, dt: f32) {
        let x = world.input(id)["x"].as_f64().unwrap_or(0.0) as f32;
        world.set_velocity(id, [x * 60.0 * dt, 0.0, 0.0]);
    }
}

/// A folder with a scene and prefabs, deleted afterwards.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("easel-{name}-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("scenes")).unwrap();
        std::fs::create_dir_all(folder.join("prefabs")).unwrap();
        let project = Self(folder);
        project.write(
            "scenes/Main.scene.json",
            json!({ "name": "Main", "objects": [
                { "id": "floor", "name": "Floor", "parent": null, "components": [
                    { "type": "transform", "scale": [20, 1, 20] }, { "type": "collider" }
                ] },
                { "id": "start", "name": "Start", "parent": null, "tags": ["spawn-point"],
                  "components": [{ "type": "transform", "position": [3, 2, 0] }] },
                { "id": "crate", "name": "Crate", "parent": null, "components": [
                    { "type": "transform", "position": [0, 4, 0] },
                    { "type": "collider" },
                    { "type": "rigidbody" },
                    { "type": "network-object", "behaviour": "crate" }
                ] }
            ] }),
        );
        project.write(
            "scenes/Arena.scene.json",
            json!({ "name": "Arena", "objects": [
                { "id": "start", "name": "Start", "parent": null, "tags": ["spawn-point"],
                  "components": [{ "type": "transform", "position": [0, 9, 0] }] },
                { "id": "crate", "name": "Crate", "parent": null, "components": [
                    { "type": "transform", "position": [0, 4, 0] },
                    { "type": "network-object", "behaviour": "crate" }
                ] }
            ] }),
        );
        project.prefab(PLAYER, json!({ "authority": "owner" }));
        project.prefab("prefabs/Driven.prefab.json", json!({ "behaviour": "driven" }));
        project
    }

    fn write(&self, path: &str, content: Value) {
        std::fs::write(self.0.join(path), content.to_string()).unwrap();
    }

    fn prefab(&self, path: &str, mut network: Value) {
        network["type"] = json!("network-object");
        self.write(
            path,
            json!({ "objects": [{ "id": "root", "name": "Root", "parent": null, "components": [
                { "type": "collider" },
                { "type": "rigidbody", "gravityScale": 0 },
                network
            ] }] }),
        );
    }

    /// A scene with nothing but objects that stay where they are.
    fn fill_with_rocks(&self, count: usize) {
        let rocks = (0..count).map(|i| {
            json!({ "id": format!("rock-{i}"), "name": "Rock", "parent": null, "components": [
                { "type": "transform", "position": [i, 0, 0] }, { "type": "network-object" }
            ] })
        });
        let rocks: Vec<Value> = rocks.collect();
        self.write("scenes/Main.scene.json", json!({ "name": "Main", "objects": rocks }));
    }

    fn server(&self) -> (Server, MemoryNetwork) {
        let (transport, network) = MemoryNetwork::create();
        (self.server_with(transport), network)
    }

    fn config(&self) -> Config {
        Config {
            public: self.0.clone(),
            player_prefab: Some(PLAYER.to_string()),
            max_players: 2,
            ..Config::default()
        }
    }

    fn server_with(&self, transport: impl ServerTransport + 'static) -> Server {
        self.server_as(&self.config(), transport)
    }

    fn server_as(&self, config: &Config, transport: impl ServerTransport + 'static) -> Server {
        let app = App::new(|| TestGame)
            .behaviour("crate", || Crate { health: 10 })
            .behaviour("driven", || Driven);
        app.server(config, vec![Box::new(transport)]).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn join(server: &mut Server, network: &MemoryNetwork, name: &str) -> (Client, Vec<Event>) {
    let mut client = Client::new(Box::new(network.connect()), name, Value::Null);
    client.poll();
    server.tick();
    let mut events = client.poll();
    server.tick(); // it has the scene now
    events.extend(client.poll());
    (client, events)
}

/// The first packet of a game that joins without a [`Client`].
fn hello(name: &str) -> Vec<u8> {
    encode(&json!({ "t": "hello", "version": PROTOCOL_VERSION, "name": name }))
}

/// The next one, when it has the scene.
fn entered(turn: u32) -> Vec<u8> {
    encode(&json!({ "t": "entered", "turn": turn }))
}

fn is_ready(event: &ClientEvent) -> bool {
    matches!(event, ClientEvent::Received(packet)
        if matches!(decode(packet), Ok(Packet::Message(ServerMessage::Ready { .. }))))
}

fn ticks(server: &mut Server, count: usize) {
    for _ in 0..count {
        server.tick();
    }
}

#[test]
fn tells_a_new_player_everything() {
    let project = Project::new("join");
    let (mut server, network) = project.server();
    let (mut ada, events) = join(&mut server, &network, "Ada");
    assert_eq!(events.last(), Some(&Event::Ready));
    let own = ada.owned();
    assert_eq!(own.len(), 1);
    let own = ada.object(own[0]).unwrap();
    assert_eq!(own.prefab.as_deref(), Some(PLAYER));
    assert_eq!(own.position, [3.0, 2.0, 0.0], "at the spawn point");
    let scenery = ada.objects().find(|o| o.scene.as_deref() == Some("crate"));
    assert_eq!(scenery.unwrap().vars["health"], 10);

    let (bob, _) = join(&mut server, &network, "Bob");
    assert_eq!(bob.objects().count(), 3);
    let events = ada.poll();
    assert!(events.contains(&Event::PlayerJoined(bob.player())));
    assert!(events.contains(&Event::Spawned(bob.owned()[0])));
}

#[test]
fn says_why_someone_cannot_join() {
    let project = Project::new("reject");
    let (mut server, network) = project.server();
    let reason = |events: Vec<Event>| match events.last() {
        Some(Event::Disconnected(reason)) => reason.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(reason(join(&mut server, &network, "Mallory").1), "Not you.");
    let _ada = join(&mut server, &network, "Ada");
    let _bob = join(&mut server, &network, "Bob");
    assert_eq!(reason(join(&mut server, &network, "Eve").1), "The game is full.");
}

#[test]
fn simulates_objects_of_the_scene() {
    let project = Project::new("physics");
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let id = server.world().find("Crate").unwrap();
    ticks(&mut server, 120);
    ada.poll();
    let height = ada.object(id).unwrap().position[1];
    assert!((height - 1.0).abs() < 0.05, "It fell to {height}");
}

#[test]
fn runs_behaviours() {
    let project = Project::new("behaviours");
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let id = server.world().find("Crate").unwrap();
    ada.call(id, "damage", 4, RpcTarget::Server);
    ticks(&mut server, 4);
    ada.poll();
    assert_eq!(ada.object(id).unwrap().vars["health"], 6);
    ada.call(id, "damage", 6, RpcTarget::Server);
    server.tick();
    let events = ada.poll();
    let health = Event::VarsChanged(id, vec!["health".to_string()]);
    let broken = Event::Rpc {
        id,
        name: "break".to_string(),
        args: Value::Null,
        from: 0,
    };
    let at = |event: &Event| events.iter().position(|e| e == event).unwrap();
    assert!(at(&health) < at(&broken) && at(&broken) < at(&Event::Despawned(id)));

    ada.call(0, "chat", "Hi", RpcTarget::Server);
    server.tick();
    let said = json!({ "from": ada.player(), "text": "Hi" });
    assert!(ada
        .poll()
        .iter()
        .any(|e| matches!(e, Event::Rpc { id: 0, args, .. } if *args == said)));
}

#[test]
fn only_takes_from_owners_what_is_theirs() {
    let project = Project::new("authority");
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let (mut bob, _) = join(&mut server, &network, "Bob");
    let id = ada.owned()[0];
    let turned = easel_net_server::math::NO_ROTATION;
    ada.move_to(id, [8.0, 2.0, 1.0], turned);
    ada.set_var(id, "color", "red");
    ada.call(id, "wave", Value::Null, RpcTarget::Others);
    // Bob's client lets him do this, as a modified game would. The server does not.
    bob.call(id, "wave", Value::Null, RpcTarget::All);
    ticks(&mut server, 4);
    let events = bob.poll();
    assert_eq!(bob.object(id).unwrap().position, [8.0, 2.0, 1.0]);
    assert_eq!(bob.object(id).unwrap().vars["color"], "red");
    let waves = events
        .iter()
        .filter(|e| matches!(e, Event::Rpc { name, .. } if name == "wave"));
    assert_eq!(waves.count(), 1);

    server.world_mut().teleport(id, [0.0, 9.0, 0.0], turned);
    ada.move_to(id, [8.0, 2.0, 1.0], turned); // it does not know yet
    ticks(&mut server, 4);
    assert!(ada.poll().contains(&Event::Teleported(id)));
    ticks(&mut server, 4);
    bob.poll();
    assert_eq!(ada.object(id).unwrap().position, [0.0, 9.0, 0.0]);
    assert_eq!(bob.object(id).unwrap().position, [0.0, 9.0, 0.0]);

    ada.leave();
    server.tick();
    let events = bob.poll();
    assert!(events.contains(&Event::Despawned(id)));
    assert!(events.contains(&Event::PlayerLeft(ada.player())));
}

#[test]
fn says_where_things_are_as_exactly_as_the_settings_want() {
    let project = Project::new("precision");
    let (transport, network) = MemoryNetwork::create();
    let config = Config {
        precision: 0.25,
        ..project.config()
    };
    let mut server = project.server_as(&config, transport);
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let (mut bob, _) = join(&mut server, &network, "Bob");
    let id = ada.owned()[0];
    let turned = easel_net_server::math::NO_ROTATION;
    let mut see = |ada: &mut Client, position: Vec3| {
        ada.move_to(id, position, turned);
        ticks(&mut server, 4);
        bob.poll();
        bob.object(id).unwrap().position
    };
    assert_eq!(see(&mut ada, [8.1, 2.0, -1.3]), [8.0, 2.0, -1.25]);
    assert_eq!(see(&mut ada, [8.3, 2.0, -1.3]), [8.25, 2.0, -1.25]);
}

#[test]
fn moves_objects_by_the_input_of_their_owner() {
    let project = Project::new("input");
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let spawn = easel_net_server::Spawn::new("prefabs/Driven.prefab.json")
        .at([0.0, 9.0, 0.0])
        .owned_by(ada.player())
        .var("team", 2);
    let id = server.world_mut().spawn(spawn).unwrap();
    server.tick();
    ada.poll();
    assert_eq!(ada.object(id).unwrap().vars["team"], 2);
    ada.send_input(id, json!({ "x": 2 }));
    ticks(&mut server, 60);
    ada.poll();
    let x = ada.object(id).unwrap().position[0];
    assert!((x - 2.0).abs() < 0.2, "It is at {x}");
}

#[test]
fn takes_the_tick_rate_of_the_game() {
    let project = Project::new("tick-rate");
    // Without settings, with others, and with one that no game can choose.
    let settings = [
        (None, 60, 1.0 / 60.0),
        (Some(json!({ "tickRate": 30 })), 30, 1.0 / 30.0),
        (Some(json!({ "tickRate": 45 })), 60, 1.0 / 60.0),
    ];
    for (settings, rate, dt) in settings {
        if let Some(settings) = settings {
            project.write("game-settings.json", settings);
        }
        for (wanted, send_rate) in [(20, 20), (60, rate), (0, 1)] {
            let (transport, network) = MemoryNetwork::create();
            let config = Config {
                send_rate: wanted,
                ..project.config()
            };
            let mut server = project.server_as(&config, transport);
            let mut ada = network.connect();
            ada.send(Channel::Reliable, &hello("Ada"));
            ada.send(Channel::Reliable, &entered(0));
            server.tick();
            let mut events = Vec::new();
            ada.poll(&mut events);
            let welcome = events.iter().find_map(|event| match event {
                ClientEvent::Received(packet) => match decode(packet) {
                    Ok(Packet::Message(ServerMessage::Welcome { tick_rate, send_rate, .. })) => {
                        Some((tick_rate, send_rate))
                    }
                    _ => None,
                },
                _ => None,
            });
            assert_eq!(welcome, Some((rate, send_rate)));
            let before = server.world().time();
            assert!((before - dt).abs() < 1e-6, "{before} s after a step");
            ticks(&mut server, rate as usize);
            assert!((server.world().time() - before - 1.0).abs() < 1e-6);
        }
    }
}

#[test]
fn sends_as_often_with_longer_steps() {
    let project = Project::new("send-rate");
    project.write("game-settings.json", json!({ "tickRate": 30 }));
    let (inner, network) = MemoryNetwork::create();
    let done = Arc::default();
    let transport = Watched {
        inner,
        done: Arc::clone(&done),
    };
    let mut server = project.server_with(transport);
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let spawn = easel_net_server::Spawn::new("prefabs/Driven.prefab.json")
        .at([0.0, 9.0, 0.0])
        .owned_by(ada.player());
    let id = server.world_mut().spawn(spawn).unwrap();
    server.tick();
    ada.poll();
    ada.send_input(id, json!({ "x": 2 }));
    server.tick();
    done.lock().unwrap().clear();
    let before = server.world().position(id)[0];
    ticks(&mut server, 30);
    // 20 times in a second, which is in two of three steps.
    let sent = done.lock().unwrap().iter().filter(|&&what| what == "send").count();
    assert_eq!(sent, 20);
    // The behaviour goes 2 metres a second at 60 steps, so 4 in those that take twice as long.
    let way = server.world().position(id)[0] - before;
    assert!((way - 4.0).abs() < 0.2, "{way} m");
}

/// Writes down what a server does with its transport.
struct Watched {
    inner: MemoryServer,
    done: Arc<Mutex<Vec<&'static str>>>,
}

impl ServerTransport for Watched {
    fn poll(&mut self, events: &mut Vec<ServerEvent>) {
        self.inner.poll(events);
    }

    fn send(&mut self, peer: PeerId, channel: Channel, packet: &[u8]) {
        self.done.lock().unwrap().push("send");
        self.inner.send(peer, channel, packet);
    }

    fn flush(&mut self) {
        self.done.lock().unwrap().push("flush");
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) {
        self.inner.disconnect(peer, reason);
    }

    fn addresses(&self) -> Vec<String> {
        Vec::new()
    }
}

#[test]
fn hands_over_all_packets_of_a_tick_at_once() {
    let project = Project::new("flush");
    let (inner, network) = MemoryNetwork::create();
    let done = Arc::default();
    let transport = Watched {
        inner,
        done: Arc::clone(&done),
    };
    let mut server = project.server_with(transport);
    let _players = [join(&mut server, &network, "Ada"), join(&mut server, &network, "Bob")];
    done.lock().unwrap().clear();
    // The crate falls, so there is something to send in some of them.
    ticks(&mut server, 30);
    let done = done.lock().unwrap();
    assert!(done.iter().filter(|&&what| what == "send").count() > 10);
    assert_eq!(done.iter().filter(|&&what| what == "flush").count(), 30);
    assert_eq!(done.last(), Some(&"flush"));
}

#[test]
fn packs_what_is_there_while_the_game_goes_on() {
    let project = Project::new("packed");
    project.fill_with_rocks(3000);
    let (mut server, network) = project.server();
    let mut game = network.connect();
    game.send(Channel::Reliable, &hello("Ada"));
    game.send(Channel::Reliable, &entered(0));
    let mut client = Client::new(Box::new(network.connect()), "Bob", Value::Null);
    client.poll();
    server.tick();
    client.poll();
    server.tick(); // each of them has their turn
    // While that is packed, or after it.
    let (first, second) = (server.world().objects()[0], server.world().objects()[1]);
    server.world_mut().set_var(first, "health", 5);
    server.world_mut().despawn(second);

    let (mut packets, mut events) = (Vec::new(), Vec::new());
    for _ in 0..1000 {
        server.tick();
        game.poll(&mut packets);
        events.extend(client.poll());
        if events.contains(&Event::Ready) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(events.contains(&Event::Ready));
    ticks(&mut server, 4);
    client.poll();
    assert_eq!(client.objects().count(), 3000 - 1 + 2, "with two players");
    assert_eq!(client.object(first).unwrap().vars["health"], 5);
    assert!(client.object(second).is_none());

    // Without what moves, which is sent to everybody.
    let sizes = packets.iter().filter_map(|event| match event {
        ClientEvent::Received(packet) => {
            (channel_of(packet) == Channel::Reliable).then_some(packet.len())
        }
        _ => None,
    });
    let sizes: Vec<usize> = sizes.collect();
    let (count, bytes) = (sizes.len(), sizes.iter().sum::<usize>());
    assert!(count < 20 && bytes < 100_000, "{count} packets, {bytes} bytes");
}

#[test]
fn lets_objects_at_rest_take_turns() {
    let project = Project::new("rest");
    project.fill_with_rocks(200);
    let (mut server, network) = project.server();
    let mut game = network.connect();
    game.send(Channel::Reliable, &hello("Ada"));
    game.send(Channel::Reliable, &entered(0));
    ticks(&mut server, 60);
    // Those that are there are packed on another thread.
    let mut events = Vec::new();
    while !events.iter().any(is_ready) {
        server.tick();
        game.poll(&mut events);
    }

    let mut times: HashMap<ObjectId, usize> = HashMap::new();
    for _ in 0..40 * 60 {
        server.tick();
        let mut events = Vec::new();
        game.poll(&mut events);
        let mut at_once = 0;
        for event in events {
            let ClientEvent::Received(packet) = event else {
                panic!("{event:?}");
            };
            if let Ok(Packet::Transforms { transforms, .. }) = decode::<ServerMessage>(&packet) {
                at_once += transforms.len();
                for transform in transforms {
                    *times.entry(transform.id).or_default() += 1;
                }
            }
        }
        assert!(at_once <= 40, "{at_once} of 200 in one tick");
    }
    // Any packet can get lost, so each is sent now and then for as long as the game goes on.
    assert_eq!(times.len(), 200);
    let (least, most) = (times.values().min(), times.values().max());
    assert!(least >= Some(&4) && most <= Some(&8), "{least:?} to {most:?} times");
}

/// The numbers in the names of the rocks that a game hears of: those of `fill_with_rocks`, by where they are.
fn rocks(client: &Client) -> Vec<usize> {
    let rocks = client.objects().filter(|object| object.scene.is_some());
    let mut rocks: Vec<usize> = rocks.map(|rock| rock.position[0] as usize).collect();
    rocks.sort_unstable();
    rocks
}

#[test]
fn only_tells_what_is_near_with_a_view_distance() {
    let project = Project::new("near");
    project.fill_with_rocks(40);
    let (transport, network) = MemoryNetwork::create();
    let config = Config {
        view_distance: 10.0,
        ..project.config()
    };
    let mut server = project.server_as(&config, transport);
    let turned = easel_net_server::math::NO_ROTATION;
    let (mut ada, events) = join(&mut server, &network, "Ada");
    assert_eq!(events.last(), Some(&Event::Ready));
    let own = ada.owned()[0];
    assert!(ada.object(own).unwrap().is_new, "it was made for her");
    assert_eq!(rocks(&ada), Vec::from_iter(0..=10));
    let near = ada.objects().find(|object| object.scene.is_some()).unwrap();
    assert!(!near.is_new, "it was there before");
    let (first, last) = (server.world().objects()[0], server.world().objects()[39]);

    // What she cannot hear, she hears once she is there.
    server.world_mut().set_var(last, "color", "red");
    server.world_mut().call(last, "roll", Value::Null);
    ticks(&mut server, 4);
    assert_eq!(ada.poll(), []);
    ada.move_to(own, [39.0, 0.0, 0.0], turned);
    ticks(&mut server, 4);
    let events = ada.poll();
    assert!(events.contains(&Event::Far(first)) && events.contains(&Event::Spawned(last)));
    assert!(!events.contains(&Event::Despawned(first)), "it is not gone");
    assert_eq!(rocks(&ada), Vec::from_iter(29..40));
    assert_eq!(ada.object(last).unwrap().vars["color"], "red");
    server.world_mut().call(last, "roll", Value::Null);
    server.world_mut().teleport(last, [39.0, 3.0, 0.0], turned);
    ticks(&mut server, 4);
    assert!(matches!(&ada.poll()[..], [Event::Rpc { id, .. }] if *id == last));
    assert_eq!(ada.object(last).unwrap().position[1], 3.0);

    // The game has the scene, so it hears which of it are gone, wherever they are.
    server.world_mut().despawn(first);
    let second = server.world().objects()[0];
    server.world_mut().spawn(easel_net_server::Spawn::new(PLAYER)).unwrap(); // far away
    server.tick();
    assert_eq!(ada.poll(), [Event::Despawned(first)]);

    // What is hers comes along, with what is said to it in the same tick.
    server.world_mut().set_owner(second, ada.player());
    server.world_mut().call_owner(second, "taken", Value::Null);
    ticks(&mut server, 1);
    let events = ada.poll();
    assert!(matches!(&events[..], [Event::Spawned(a), Event::Rpc { id: b, .. }] if (*a, *b) == (second, second)));
    assert_eq!(ada.object(second).unwrap().owner, ada.player());

    // Code can let her look from somewhere else.
    server.world_mut().set_owner(second, 0);
    server.world_mut().set_view(ada.player(), View::Place([20.0, 0.0, 0.0]));
    ticks(&mut server, 4);
    ada.poll();
    assert_eq!(rocks(&ada), Vec::from_iter(10..=31), "31 is only just further than 10 metres");
    assert_eq!(ada.owned(), [own]);
}

#[test]
fn says_which_objects_of_the_scene_are_gone() {
    let project = Project::new("gone");
    project.fill_with_rocks(40);
    let welcome = |view_distance: f32| {
        let (transport, network) = MemoryNetwork::create();
        let config = Config {
            view_distance,
            ..project.config()
        };
        let mut server = project.server_as(&config, transport);
        let gone = server.world().scene_object("rock-30").unwrap();
        server.world_mut().despawn(gone);
        let mut bob = network.connect();
        bob.send(Channel::Reliable, &hello("Bob"));
        bob.send(Channel::Reliable, &entered(0));
        server.tick();
        let mut events = Vec::new();
        bob.poll(&mut events);
        let gone = events.iter().find_map(|event| match event {
            ClientEvent::Received(packet) => match decode(packet) {
                Ok(Packet::Message(ServerMessage::Ready { gone })) => Some(gone),
                _ => None,
            },
            _ => None,
        });
        gone.unwrap()
    };
    assert_eq!(welcome(10.0), Some(vec!["rock-30".to_string()]));
    assert_eq!(welcome(0.0), None, "everything that it does not hear of is gone");
}

// --- What changed inside of variables ----------------------------------------------------------------

/// A hundred items, as a big bag or a list of units has them.
fn items() -> Value {
    let item = |i: usize| json!({ "count": i % 9, "id": 1000 + i, "name": format!("Item {i}") });
    (0..100).map(item).collect()
}

fn changed(value: &Value, change: impl FnOnce(&mut Vec<Value>)) -> Value {
    let mut value = value.clone();
    change(value.as_array_mut().unwrap());
    value
}

/// The sizes of the messages about variables that arrived.
fn sizes_of_vars(game: &mut impl ClientTransport) -> Vec<usize> {
    let mut events = Vec::new();
    game.poll(&mut events);
    let sizes = events.iter().filter_map(|event| match event {
        ClientEvent::Received(packet) => match decode(packet) {
            Ok(Packet::Message(ServerMessage::Vars { .. })) => Some(packet.len()),
            _ => None,
        },
        _ => None,
    });
    sizes.collect()
}

#[test]
fn sends_only_what_changed_in_a_variable() {
    let project = Project::new("changes");
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let mut game = network.connect();
    game.send(Channel::Reliable, &hello("Bob"));
    game.send(Channel::Reliable, &entered(0));
    ticks(&mut server, 4);
    let id = server.world().find("Crate").unwrap();
    let mut value = items();
    server.world_mut().set_var(id, "items", value.clone());
    ticks(&mut server, 4);
    let whole = sizes_of_vars(&mut game)[0];
    assert!(whole > 3000);

    type Change = fn(&mut Vec<Value>);
    let some: [(&str, usize, Change); 7] = [
        ("one count", 70, |items| items[40]["count"] = json!(77)),
        ("one more", 100, |items| items.push(json!({ "count": 1, "id": 5, "name": "New" }))),
        ("without the first", 70, |items| drop(items.remove(0))),
        ("one moved", 130, |items| {
            let item = items.remove(10);
            items.insert(60, item);
        }),
        ("two swapped", 180, |items| items.swap(20, 70)),
        ("ten counts", 250, |items| {
            items.iter_mut().step_by(10).for_each(|item| item["count"] = json!(50));
        }),
        ("another list", 60, |items| *items = vec![json!(1), json!(2)]),
    ];
    for (what, most, change) in some {
        value = changed(&value, change);
        server.world_mut().set_var(id, "items", value.clone());
        ticks(&mut server, 4);
        let sizes = sizes_of_vars(&mut game);
        println!("{what}: {sizes:?} bytes, and {whole} for all of it");
        assert!(sizes.len() == 1 && sizes[0] <= most, "{what}: {sizes:?}");
        ada.poll();
        assert_eq!(ada.object(id).unwrap().vars["items"], value, "{what}");
    }
    // Small values are sent as before, and what is as it was again is not sent.
    server.world_mut().set_var(id, "health", 5);
    server.world_mut().set_var(id, "items", items());
    server.world_mut().set_var(id, "items", value.clone());
    ticks(&mut server, 4);
    let small = encode(&json!({ "t": "vars", "id": id, "vars": { "health": 5 } }));
    assert_eq!(sizes_of_vars(&mut game), [small.len()]);
}

/// Adding to a list shows if a change arrives twice, or not at all.
fn add(server: &mut Server, id: ObjectId, item: &str) -> Value {
    let value = changed(server.world().var(id, "items"), |items| items.push(json!(item)));
    server.world_mut().set_var(id, "items", value.clone());
    value
}

#[test]
fn gives_all_of_a_variable_to_who_comes_later() {
    for view_distance in [0.0, 10.0] {
        let project = Project::new(&format!("later-{view_distance}"));
        project.fill_with_rocks(2);
        let (transport, network) = MemoryNetwork::create();
        let config = Config { view_distance, ..project.config() };
        let mut server = project.server_as(&config, transport);
        let id = server.world().objects()[0];
        let (mut ada, _) = join(&mut server, &network, "Ada");
        server.world_mut().set_var(id, "items", items());
        ticks(&mut server, 4);
        // Set, but not sent yet, when he comes. And once more before anything is sent.
        let mut bob = Client::new(Box::new(network.connect()), "Bob", Value::Null);
        bob.poll();
        server.tick();
        bob.poll();
        add(&mut server, id, "before he came");
        server.tick();
        let value = add(&mut server, id, "after he came");
        ticks(&mut server, 4);
        for client in [&mut ada, &mut bob] {
            client.poll();
            assert_eq!(client.object(id).unwrap().vars["items"], value, "{view_distance}");
        }
        let value = add(&mut server, id, "later");
        ticks(&mut server, 4);
        bob.poll();
        assert_eq!(bob.object(id).unwrap().vars["items"], value);
    }
}

#[test]
fn gives_all_of_a_variable_to_who_comes_near() {
    let project = Project::new("near-again");
    project.fill_with_rocks(40);
    let (transport, network) = MemoryNetwork::create();
    let config = Config { view_distance: 10.0, ..project.config() };
    let mut server = project.server_as(&config, transport);
    let turned = easel_net_server::math::NO_ROTATION;
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let own = ada.owned()[0];
    let (first, last) = (server.world().objects()[0], server.world().objects()[39]);
    for id in [first, last] {
        server.world_mut().set_var(id, "items", items());
    }
    ticks(&mut server, 4);
    ada.poll();
    // She misses changes while it is far away, and is back while there are more.
    for x in [39.0, 0.0, 39.0] {
        ada.move_to(own, [x, 0.0, 0.0], turned);
        for i in 0..30 {
            for id in [first, last] {
                add(&mut server, id, &format!("at {x}, {i}"));
            }
            server.tick();
        }
        ticks(&mut server, 4);
        ada.poll();
        let (near, far) = if x == 0.0 { (first, last) } else { (last, first) };
        assert_eq!(&ada.object(near).unwrap().vars["items"], server.world().var(near, "items"));
        assert!(ada.object(far).is_none());
    }

    // It is hers now, so she hears of it at once, with a change before and one after that.
    add(&mut server, first, "before");
    server.world_mut().set_owner(first, ada.player());
    add(&mut server, first, "after");
    server.world_mut().call_owner(first, "taken", Value::Null);
    let value = add(&mut server, first, "at the end");
    ticks(&mut server, 4);
    let events = ada.poll();
    let is_told = |event: &&Event| matches!(event, Event::Spawned(id) | Event::Rpc { id, .. } if *id == first);
    assert_eq!(events.iter().filter(is_told).count(), 2, "{events:?}");
    assert_eq!(ada.object(first).unwrap().vars["items"], value);
}

#[test]
fn sends_all_of_what_an_owner_set() {
    let project = Project::new("owners");
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let (mut bob, _) = join(&mut server, &network, "Bob");
    let own = ada.owned()[0];
    server.world_mut().set_var(own, "items", items());
    ticks(&mut server, 4);
    ada.poll();
    // She does not hear of what she set, so the next change of the server cannot be about that.
    ada.set_var(own, "items", changed(&items(), |items| items.truncate(50)));
    server.tick();
    let value = add(&mut server, own, "from the server");
    ticks(&mut server, 4);
    for client in [&mut ada, &mut bob] {
        client.poll();
        assert_eq!(client.object(own).unwrap().vars["items"], value);
    }
    // After that, she has what all others have. What does not arrive in time changes nothing of it.
    ada.set_var(own, "items", "mine");
    server.world_mut().set_owner(own, 0);
    let value = add(&mut server, own, "once more");
    ticks(&mut server, 4);
    for client in [&mut ada, &mut bob] {
        client.poll();
        assert_eq!(client.object(own).unwrap().vars["items"], value);
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
        (self.0 >> 33) as usize % end
    }

    /// Adds, removes, moves or changes an item, or makes something else of it.
    fn change(&mut self, value: &Value) -> Value {
        if value.as_array().map_or(true, |items| items.len() < 5) || self.below(30) == 0 {
            return if self.below(4) == 0 { json!(self.below(9)) } else { items() };
        }
        let new = self.below(1000);
        changed(value, |items| {
            let (at, to) = (self.below(items.len()), self.below(items.len()));
            match self.below(5) {
                0 => items.insert(at, json!({ "id": new, "list": [new] })),
                1 => drop(items.remove(at)),
                2 => {
                    let item = items.remove(at);
                    items.insert(to, item);
                }
                3 => items[at] = json!(new),
                _ if items[at].is_object() => items[at]["count"] = json!(new),
                _ => items[at] = Value::Null,
            }
        })
    }
}

/// Lets anything happen in any order: what is wrong once stays wrong, and is found.
fn plays(view_distance: f32, seed: u64) {
    const NAME: &str = "items";
    let project = Project::new(&format!("random-{view_distance}-{seed}"));
    project.fill_with_rocks(40);
    let (transport, network) = MemoryNetwork::create();
    let config = Config { view_distance, max_players: 4, ..project.config() };
    let mut server = project.server_as(&config, transport);
    let turned = easel_net_server::math::NO_ROTATION;
    let mut random = Random(seed);
    let mut clients: Vec<Client> = Vec::new();
    let mut compared = 0;
    for step in 0..500 {
        if clients.len() < 2 || (clients.len() < 4 && random.below(20) == 0) {
            clients.push(join(&mut server, &network, "Someone").0);
        }
        let which = random.below(clients.len());
        // So few of them that much happens to the same one before anything is sent.
        let rock = server.world().scene_object(&format!("rock-{}", random.below(3) * 18));
        let objects = server.world().objects();
        let any = objects[objects.len() - 1 - random.below(objects.len().min(6))];
        let id = rock.filter(|_| random.below(3) > 0).unwrap_or(any);
        match random.below(16) {
            0..=6 => {
                let value = random.change(server.world().var(id, NAME));
                server.world_mut().set_var(id, NAME, value);
            }
            7 | 8 => {
                let own = clients[which].owned();
                let place = [random.below(40) as f32, 0.0, 0.0];
                own.iter().for_each(|&own| clients[which].move_to(own, place, turned));
            }
            9 | 10 => {
                let owner = if random.below(3) == 0 { 0 } else { clients[which].player() };
                if let Some(rock) = rock {
                    server.world_mut().set_owner(rock, owner);
                }
            }
            11 => server.world_mut().call(id, "look", step),
            12 => {
                let place = [random.below(40) as f32, 0.0, 0.0];
                let spawn = easel_net_server::Spawn::new("prefabs/Driven.prefab.json");
                let new = server.world_mut().spawn(spawn.at(place).var(NAME, items())).unwrap();
                for _ in 0..random.below(3) {
                    let value = random.change(server.world().var(new, NAME));
                    server.world_mut().set_var(new, NAME, value);
                    server.world_mut().call(new, "look", step);
                }
            }
            13 if server.world().prefab(id) == Some("prefabs/Driven.prefab.json") => {
                server.world_mut().despawn(id);
            }
            14 => {
                // If both set it at once, the owner keeps what the server set, as always.
                ticks(&mut server, 4);
                let client = &mut clients[which];
                client.poll();
                for own in client.owned() {
                    if client.has_authority(own) {
                        let value = random.change(server.world().var(own, NAME));
                        client.set_var(own, NAME, value);
                    }
                }
                server.tick();
            }
            15 if clients.len() > 2 && random.below(4) == 0 => {
                clients.swap_remove(which).leave();
            }
            _ => {}
        }
        ticks(&mut server, random.below(8).saturating_sub(5));
        if random.below(6) > 0 {
            continue;
        }
        ticks(&mut server, 4);
        for client in &mut clients {
            let events = client.poll();
            let is_over = events.iter().any(|event| matches!(event, Event::Disconnected(_)));
            assert!(!is_over, "{seed}, {step}: {events:?}");
            for object in client.objects() {
                let theirs = object.vars.get(NAME).unwrap_or(&Value::Null);
                assert_eq!(theirs, server.world().var(object.id, NAME), "{seed}, {step}: {}", object.id);
                compared += usize::from(theirs.is_array());
            }
        }
    }
    assert!(compared > 300, "only {compared}");
}

#[test]
fn lets_all_players_know_the_same_whatever_happens() {
    let games = [(0.0, 1), (0.0, 2), (10.0, 3), (10.0, 4), (10.0, 5), (10.0, 6)];
    std::thread::scope(|scope| {
        for (view_distance, seed) in games {
            scope.spawn(move || plays(view_distance, seed));
        }
    });
}

const MAIN: &str = "scenes/Main.scene.json";
const ARENA: &str = "scenes/Arena.scene.json";

#[test]
fn moves_everyone_to_another_scene() {
    let project = Project::new("scenes");
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let (mut bob, _) = join(&mut server, &network, "Bob");
    ada.poll();
    let old = ada.owned()[0];
    ada.call(server.world().find("Crate").unwrap(), "damage", 3, RpcTarget::Server);
    ticks(&mut server, 10);

    server.world_mut().load_scene(ARENA).unwrap();
    assert_eq!(server.world().scene(), MAIN, "not before the step is done");
    server.tick();
    let world = server.world();
    assert_eq!((world.scene(), world.time()), (ARENA, 0.0));
    assert_eq!((world.players().count(), world.loading().count()), (0, 2));
    let events = ada.poll();
    assert_eq!(events.last(), Some(&Event::SceneChanged(ARENA.to_string())));
    assert!(!events.contains(&Event::PlayerLeft(bob.player())));
    assert_eq!((ada.scene(), ada.is_ready(), ada.objects().count()), (ARENA, false, 0));

    // What they still say about the old one does nothing, although Bob is not there yet.
    ada.send_input(old, json!({ "x": 1 }));
    ada.call(0, "chat", "hi", RpcTarget::Server);
    server.tick();
    let events = ada.poll();
    assert_eq!(events.last(), Some(&Event::Ready), "{events:?}");
    let own = ada.object(ada.owned()[0]).unwrap();
    assert!(own.id > old);
    assert_eq!((ada.player(), own.position), (1, [0.0, 9.0, 0.0]));
    let of_scene = ada.objects().find(|o| o.scene.as_deref() == Some("crate"));
    assert_eq!(of_scene.unwrap().vars["health"], 10, "a new one");

    bob.poll();
    server.tick();
    bob.poll();
    assert_eq!((bob.is_ready(), bob.objects().count()), (true, 3));
    assert_eq!(server.world().player(2).unwrap().name, "Bob");
    // The same one from its start.
    server.world_mut().load_scene(ARENA).unwrap();
    server.tick();
    assert!(ada.poll().contains(&Event::SceneChanged(ARENA.to_string())));
}

#[test]
fn stays_in_the_scene_if_the_next_cannot_be_read() {
    let project = Project::new("no-scene");
    project.write("scenes/Empty.scene.json", json!({ "objects": 5 }));
    let (mut server, network) = project.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    for path in ["scenes/None.scene.json", "scenes/Empty.scene.json"] {
        let error = server.world_mut().load_scene(path).unwrap_err().to_string();
        assert!(error.contains(path), "{error}");
    }
    server.tick();
    assert_eq!(server.world().scene(), MAIN);
    assert!(ada.poll().iter().all(|event| !matches!(event, Event::SceneChanged(_))));
}

#[test]
fn waits_for_each_game_in_the_scene_that_counts() {
    let project = Project::new("slow");
    let (transport, network) = MemoryNetwork::create();
    let config = Config {
        max_players: 3,
        ..project.config()
    };
    let mut server = project.server_as(&config, transport);
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let mut slow = network.connect();
    let heard = |slow: &mut dyn ClientTransport| {
        let mut events = Vec::new();
        slow.poll(&mut events);
        let messages = events.iter().filter_map(|event| match event {
            ClientEvent::Received(packet) => match decode(packet) {
                Ok(Packet::Message(ServerMessage::Scene { scene, turn, .. })) => {
                    Some(format!("{turn} {scene}"))
                }
                Ok(Packet::Message(ServerMessage::Ready { .. })) => Some("ready".to_string()),
                Ok(Packet::Message(ServerMessage::Welcome { scene, turn, players, .. })) => {
                    Some(format!("welcome {turn} {scene} with {}", players.len()))
                }
                _ => None,
            },
            _ => None,
        });
        messages.collect::<Vec<String>>()
    };
    slow.send(Channel::Reliable, &hello("Slow"));
    server.tick();
    assert_eq!(heard(&mut slow), [format!("welcome 0 {MAIN} with 2")]);

    // The last one of a step counts.
    server.world_mut().load_scene(MAIN).unwrap();
    server.world_mut().load_scene(ARENA).unwrap();
    server.tick();
    assert_eq!(heard(&mut slow), [format!("1 {ARENA}")]);
    // Again, before it has that one.
    server.world_mut().load_scene(MAIN).unwrap();
    server.tick();
    slow.send(Channel::Reliable, &entered(0));
    slow.send(Channel::Reliable, &entered(1));
    ticks(&mut server, 3);
    assert_eq!(heard(&mut slow), [format!("2 {MAIN}")]);
    assert_eq!(server.world().loading().count(), 2);

    let mut late = network.connect();
    late.send(Channel::Reliable, &hello("Late"));
    server.tick();
    assert_eq!(heard(&mut late), [format!("welcome 2 {MAIN} with 3")]);
    slow.send(Channel::Reliable, &entered(2));
    slow.send(Channel::Reliable, &entered(2));
    ada.poll();
    ticks(&mut server, 4);
    assert_eq!(heard(&mut slow), ["ready"]);

    // Somebody who leaves before they have the scene was never in it.
    late.close("");
    server.tick();
    let world = server.world();
    assert_eq!((world.players().count(), world.loading().count()), (2, 0));
    assert!(ada.poll().contains(&Event::PlayerLeft(3)));
}

#[test]
fn plays_over_a_real_connection() {
    let project = Project::new("websocket");
    let transport = easel_net::websocket::WebSocketServer::bind("127.0.0.1:0").unwrap();
    let address = format!("ws://127.0.0.1:{}", transport.port());
    let config = Config {
        public: project.0.clone(),
        ..Config::default()
    };
    let app = App::new(|| TestGame);
    let mut server = app.server(&config, vec![Box::new(transport)]).unwrap();
    let client = std::thread::spawn(move || {
        let mut client = Client::connect(&address, "Ada").unwrap();
        for _ in 0..500 {
            if client.poll().contains(&Event::Ready) {
                return client.objects().count();
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        0
    });
    server.run(|| !client.is_finished());
    assert_eq!(client.join().unwrap(), 1);
}
