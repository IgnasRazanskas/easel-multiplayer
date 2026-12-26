//! What the server tells whatever runs the scripts of a game, and what it takes from players for them.

use easel_net::{ClientMessage, PlayerInfo, RpcTarget, ServerMessage, Vars};
use easel_net_core::{
    json, Code, Config, Contact, Game, Hears, ObjectId, Packages, PlayerId, Pose, Scripts,
    Simulation, Spawn, Value, View, World,
};
use std::sync::{Arc, Mutex};

const SCENE: &str = "scenes/Main.scene.json";
const PREFAB: &str = "prefabs/Bag.prefab.json";

struct Nothing;
impl Game for Nothing {}

/// Writes down what it hears. Its script is `chair`.
struct Heard(Arc<Mutex<Vec<String>>>);

impl Heard {
    fn write(&self, text: String) {
        self.0.lock().unwrap().push(text);
    }
}

impl Scripts for Heard {
    fn owns(&self, name: &str) -> bool {
        name.starts_with("chair.")
    }

    fn spawned(&mut self, world: &mut World, id: ObjectId) {
        self.write(format!("spawned {} {}", world.name(id), world.scripts(id)));
        world.set_var(id, "chair.sitter", 0);
        // Nothing has moved yet, and rays see all of it already.
        let hit = world.raycast([0.0, 5.0, 0.0], [0.0, -1.0, 0.0], 10.0, None);
        self.write(format!("sees {:?}", hit.map(|hit| hit.object)));
    }

    fn despawned(&mut self, _: &mut World, id: ObjectId, last: Pose) {
        let [x, y, z] = last.position;
        self.write(format!(
            "despawned {id} at {x} {y} {z} in size {}",
            last.scale[0]
        ));
    }

    fn touched(&mut self, _: &mut World, id: ObjectId, other: ObjectId, touch: Contact) {
        let what = if touch.started { "touches" } else { "leaves" };
        self.write(format!("{id} {what} {other}"));
    }

    fn joined(&mut self, _: &mut World, player: PlayerId) {
        self.write(format!("joined {player}"));
    }

    fn called(
        &mut self,
        world: &mut World,
        id: ObjectId,
        from: PlayerId,
        name: &str,
        args: &Value,
    ) {
        self.write(format!("{from} calls {name} {args}"));
        world.set_var(id, "chair.sitter", from);
    }
}

fn transform(height: f32) -> Value {
    json!({ "type": "transform", "position": [0, height, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1] })
}

fn game() -> (Simulation, Arc<Mutex<Vec<String>>>) {
    game_with(&Config::default())
}

fn game_with(config: &Config) -> (Simulation, Arc<Mutex<Vec<String>>>) {
    let network = json!({ "type": "network-object", "authority": "owner" });
    let scene = json!({
        "scripts": { "chair": { "attributes": { "height": { "type": "number", "default": 1 } } } },
        "objects": [{ "id": "chair", "name": "Chair", "parent": null, "components": [
            transform(0.0), { "type": "collider" }, { "type": "rigidbody", "gravityScale": 0 }, network,
            { "type": "script:chair", "enabled": true, "attributes": { "height": 2 } },
            { "type": "script:lamp", "enabled": false, "attributes": {} },
        ] }],
    });
    let prefab = json!({ "objects": [{ "id": "bag", "name": "Bag", "parent": null, "components": [
        transform(0.0), { "type": "collider" }, { "type": "rigidbody", "gravityScale": 0 }, network,
    ] }] });
    let heard = Arc::new(Mutex::new(Vec::new()));
    let mut code = Code::new(|| Nothing, Packages::new("{}"));
    let given = heard.clone();
    code.set_scripts(move |_| Ok(Some(Box::new(Heard(given.clone())))));
    let files = [(SCENE, scene), (PREFAB, prefab)];
    let files = files.map(|(path, json)| (path.to_string(), json.to_string().into_bytes()));
    let mut game = Simulation::with_files(config, &code, files).unwrap();
    game.add_player(PlayerInfo {
        id: 1,
        name: "Ada".into(),
        data: Value::Null,
    });
    game.enter(1);
    game.joined(1);
    (game, heard)
}

fn take(heard: &Mutex<Vec<String>>) -> Vec<String> {
    std::mem::take(&mut heard.lock().unwrap())
}

#[test]
fn tells_scripts_about_objects_and_players() {
    let (mut game, heard) = game();
    let scripts = r#"[{"attributes":{"height":2},"fields":{"height":{"default":1,"type":"number"}},"name":"chair"}]"#;
    let chair = game.world().scene_object("chair").unwrap();
    let sees = format!("sees Some({chair})");
    let told = [format!("spawned Chair {scripts}"), sees, "joined 1".into()];
    assert_eq!(take(&heard), told);
    assert_eq!(game.world().scene_id(chair), Some("chair"));
    let bag = game.world_mut().spawn(Spawn::new(PREFAB)).unwrap();
    assert_eq!(game.world().scene_id(bag), None);
    game.tick();
    let told = take(&heard);
    assert!(told.contains(&"spawned Bag []".to_string()), "{told:?}");
    assert!(told.contains(&format!("{chair} touches {bag}")), "{told:?}");

    game.world_mut()
        .teleport(bag, [9.0, 1.0, 2.0], [0.0, 0.0, 0.0, 1.0]);
    game.world_mut().set_scale(bag, [3.0; 3]);
    game.world_mut().despawn(bag);
    game.tick();
    let told = take(&heard);
    let last = format!("despawned {bag} at 9 1 2 in size 3");
    assert!(told.contains(&last), "{told:?}");
    assert!(told.contains(&format!("{chair} leaves {bag}")), "{told:?}");
}

#[test]
fn announces_a_spawn_with_what_its_scripts_set() {
    let (mut game, _) = game();
    game.send_vars();
    game.take_messages();
    let bag = game.world_mut().spawn(Spawn::new(PREFAB)).unwrap();
    game.world_mut().call(bag, "opened", Value::Null);
    let other = game.world_mut().spawn(Spawn::new(PREFAB)).unwrap();
    game.tick();
    game.send_vars();
    let said = game.take_messages().into_iter().map(|(_, message)| message);
    let vars = |wanted: ObjectId| {
        let of_it = |message| match message {
            ServerMessage::Spawn { object } if object.id == wanted => Some(object.vars),
            ServerMessage::Vars { id, vars, .. } if id == wanted => Some(vars),
            _ => None,
        };
        said.clone().filter_map(of_it).collect::<Vec<_>>()
    };
    let set = Vars::from_iter([("chair.sitter".into(), json!(0))]);
    assert_eq!(vars(other), [set.clone()]);
    // The call came first, so games have to hear of the variable after it.
    assert_eq!(vars(bag), [Vars::new(), set]);
}

#[test]
fn tells_a_player_each_change_of_something_new_once() {
    let config = Config { view_distance: 10.0, ..Config::default() };
    let (mut game, _) = game_with(&config);
    game.world_mut().set_view(1, View::Place([0.0; 3]));
    game.send_vars();
    game.take_messages();
    let bag = game.world_mut().spawn(Spawn::new(PREFAB).var("items", json!([1]))).unwrap();
    // She hears of it before the message that spawns it for everybody, which is made complete later.
    game.world_mut().set_var(bag, "items", json!([1, 2]));
    let spawned = game.look_for(1);
    game.world_mut().set_var(bag, "items", json!([1, 2, 3]));
    let mut heard = spawned;
    for _ in 0..2 {
        for (_, message) in game.take_messages() {
            if matches!(game.hears(1, &message), Hears::Everything) {
                heard.push(message);
            }
        }
        game.send_vars();
    }
    let items = heard.into_iter().filter_map(|message| match message {
        ServerMessage::Spawn { object } if object.id == bag => Some(object.vars["items"].clone()),
        ServerMessage::Vars { id, vars, .. } if id == bag => Some(vars["items"].clone()),
        _ => None,
    });
    assert_eq!(items.collect::<Vec<_>>(), [json!([1, 2]), json!([1, 2, 3])]);
}

#[test]
fn knows_the_places_that_scripts_name() {
    let object = |id: &str, parent: Value, position: [f32; 3], more: Value| {
        let turned = json!({ "type": "transform", "position": position, "rotation": [0, 90, 0], "scale": [2, 2, 2] });
        let mut components = vec![turned];
        components.extend(more.as_array().unwrap().iter().cloned());
        json!({ "id": id, "name": id.to_uppercase(), "parent": parent, "components": components })
    };
    let network = json!({ "type": "network-object" });
    let attributes = json!({ "exit": "exit", "seats": [{ "place": "seat" }], "other": "gun" });
    let script = json!({ "type": "script:chair", "attributes": attributes });
    let of_prefab =
        json!([network, { "type": "script:chair", "attributes": { "muzzle": "muzzle" } }]);
    let scene = json!({ "objects": [
        object("chair", Value::Null, [5.0, 0.0, 0.0], json!([network, script])),
        object("seat", json!("chair"), [0.0, 1.0, -1.0], json!([])),
        object("exit", Value::Null, [1.0, 2.0, 3.0], json!([])),
        object("gun", Value::Null, [0.0; 3], json!([network])),
        object("tree", Value::Null, [0.0; 3], json!([])),
    ] });
    let prefab = json!({ "objects": [
        object("gun", Value::Null, [0.0; 3], of_prefab),
        object("muzzle", json!("gun"), [0.0, 0.0, -1.0], json!([])),
    ] });
    let files = [(SCENE, scene), (PREFAB, prefab)];
    let files = files.map(|(path, json)| (path.to_string(), json.to_string().into_bytes()));
    let code = Code::new(|| Nothing, Packages::new("{}"));
    let mut game = Simulation::with_files(&Config::default(), &code, files).unwrap();
    let world = game.world_mut();

    let chair = world.scene_object("chair").unwrap();
    let seat = world.place(chair, "seat").unwrap();
    assert_eq!((seat.name.as_str(), seat.inside), ("SEAT", Some(chair)));
    assert!((seat.position[1] - 2.0).abs() < 0.001, "{seat:?}");
    assert!((seat.position[2] + 2.0).abs() < 0.001, "{seat:?}");
    let exit = world.place(chair, "exit").unwrap();
    assert_eq!((exit.inside, exit.position), (None, [1.0, 2.0, 3.0]));
    assert_eq!(world.place(chair, "gun"), None); // an object of the network
    assert_eq!(world.place(chair, "tree"), None); // nothing names it
    assert_eq!(world.named(chair, "gun"), world.scene_object("gun"));
    assert_eq!(world.named(chair, "exit"), None);

    let gun = world.spawn(Spawn::new(PREFAB).at([9.0; 3])).unwrap();
    let muzzle = world.place(gun, "muzzle").unwrap();
    assert_eq!(muzzle.inside, Some(gun));
    // Not the one of the scene, which has the same id in its file.
    assert_eq!(world.named(gun, "gun"), Some(gun));
    assert_eq!(world.named(gun, "chair"), None);
    assert!((muzzle.position[2] + 2.0).abs() < 0.001, "{muzzle:?}");
}

#[test]
fn takes_from_players_only_calls_of_scripts() {
    let (mut game, heard) = game();
    let id = game.world().scene_object("chair").unwrap();
    // Its owner may set its variables, with the authority Owner.
    game.world_mut().set_owner(id, 1);
    game.tick();
    game.send_vars();
    game.take_messages();
    take(&heard);

    // A modified game says who sits there, and what the server said.
    let vars = Vars::from_iter([
        ("chair.sitter".into(), json!(9)),
        ("color".into(), json!("red")),
    ]);
    game.receive(1, ClientMessage::Vars { id, vars });
    let rpc = |to| ClientMessage::Rpc {
        id,
        name: "chair.sat".into(),
        args: json!([]),
        to,
    };
    game.receive(1, rpc(RpcTarget::All));
    assert_eq!(*game.world().var(id, "chair.sitter"), json!(0));
    assert_eq!(*game.world().var(id, "color"), json!("red"));
    let messages = game.take_messages();
    let is_call = |message: &ServerMessage| matches!(message, ServerMessage::Rpc { .. });
    assert!(!messages.iter().any(|(_, message)| is_call(message)));

    game.receive(1, rpc(RpcTarget::Server));
    assert_eq!(take(&heard), ["1 calls chair.sat []"]);
    assert_eq!(*game.world().var(id, "chair.sitter"), json!(1));
}
