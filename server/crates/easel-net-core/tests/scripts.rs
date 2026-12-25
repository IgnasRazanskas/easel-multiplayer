//! What the server tells whatever runs the scripts of a game, and what it takes from players for them.

use easel_net::{ClientMessage, PlayerInfo, RpcTarget, ServerMessage, Vars};
use easel_net_core::{
    json, Code, Config, Contact, Game, ObjectId, Packages, PlayerId, Scripts, Simulation, Spawn,
    Value, World,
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
    }

    fn despawned(&mut self, _: &mut World, id: ObjectId) {
        self.write(format!("despawned {id}"));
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
    code.set_scripts(move || Box::new(Heard(given.clone())));
    let files = [(SCENE, scene), (PREFAB, prefab)];
    let files = files.map(|(path, json)| (path.to_string(), json.to_string().into_bytes()));
    let mut game = Simulation::with_files(&Config::default(), &code, files).unwrap();
    game.add_player(PlayerInfo {
        id: 1,
        name: "Ada".into(),
        data: Value::Null,
    });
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
    let told = [format!("spawned Chair {scripts}"), "joined 1".into()];
    assert_eq!(take(&heard), told);

    let chair = game.world().scene_object("chair").unwrap();
    assert_eq!(game.world().scene_id(chair), Some("chair"));
    let bag = game.world_mut().spawn(Spawn::new(PREFAB)).unwrap();
    assert_eq!(game.world().scene_id(bag), None);
    game.tick();
    let told = take(&heard);
    assert!(told.contains(&"spawned Bag []".to_string()), "{told:?}");
    assert!(told.contains(&format!("{chair} touches {bag}")), "{told:?}");

    game.world_mut().despawn(bag);
    game.tick();
    let told = take(&heard);
    assert!(told.contains(&format!("despawned {bag}")), "{told:?}");
    assert!(told.contains(&format!("{chair} leaves {bag}")), "{told:?}");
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
