//! What the engine gives scripts of the world. The runtime that the scripts of a game get is JavaScript, in
//! `rules/` of the package, and tested there.

use easel_net::{ClientMessage, PlayerInfo, RpcTarget, ServerMessage};
use easel_net_core::{
    json, Audience, Code, Config, Game, ObjectId, Packages, Simulation, Spawn, Value,
};
use easel_net_scripts::GameScripts;

struct Nothing;
impl Game for Nothing {}

/// Says with variables of the chair what it hears. The chair is the first object.
const RULES: &str = "
    const said = [];
    const say = (...values) => said.push(values);
    const read = (count, start = 0) => [...host.numbers].slice(start, start + count);
    let given = null;
    let chair = 1;
    globalThis.rules = {
        names: () => '[\"chair\"]',
        stop() { say('stop', host.scene()); },
        start() {
            [chair] = JSON.parse(host.objects());
            if (chair !== 1) return say('start', host.scene(), host.time(), JSON.parse(host.loading()));
            const about = JSON.parse(host.describe(1));
            say(JSON.parse(host.objects()), about.name, about.scene, about.scripts[0].name);
            say(host.sceneObject(1, 'chair'), JSON.parse(host.place(1, 'exit')).position);
            say(host.raycast(0, 5, 0, 0, -1, 0, 10, 0), read(8), host.raycast(0, 5, 0, 0, -1, 0, 10, 1));
        },
        spawned(id) {
            say('spawned', id);
            if (id !== 1 || given) return;
            const { position } = JSON.parse(host.nextSpawnPoint());
            given = host.spawn('prefabs/Bag.prefab.json', ...position, 0, 0, 0, 0, 0);
            host.setScale(given, 2, 2, 2);
            host.setVelocity(given, 0, 6, 0);
        },
        tick() {
            if (!given) return;
            host.pose(given);
            say('is', read(10));
            host.despawn(given);
            given = null;
            try { host.spawn('prefabs/None.prefab.json', 0, 0, 0, 0, 0, 0, 0, 0); }
            catch (error) { say(error.message.includes('None.prefab.json')); }
        },
        despawned: (...last) => say('despawned', last),
        ownerChanged: (...change) => say('owner', change),
        touched() {},
        joined(about) { say(JSON.parse(about)); say(host.setOwner(1, 9), host.setOwner(1, 1)); },
        left: (id) => say('left', id),
        called(id, name, args, from) {
            if (name === 'chair.go') {
                try { host.loadScene(JSON.parse(args)); }
                catch (error) { say(error.message); }
                return;
            }
            if (name === 'chair.push') return host.impulseAt(...JSON.parse(args));
            if (name === 'chair.look') return host.setView(from, ...JSON.parse(args));
            say(id, name, JSON.parse(args), from, JSON.parse(host.input(1)));
            host.send(0, 'player', from, 'heard', '[1]');
        },
        flush() { host.setVar(chair, 'chair.said', JSON.stringify(said)); },
    };
";

fn object(id: &str, name: &str, position: [f32; 3], more: Value) -> Value {
    let place = json!({ "type": "transform", "position": position, "rotation": [0, 0, 0], "scale": [1, 1, 1] });
    let mut components = vec![place];
    components.extend(more.as_array().unwrap().iter().cloned());
    let tags = if name == "Start" {
        vec!["spawn-point"]
    } else {
        vec![]
    };
    json!({ "id": id, "name": name, "parent": null, "tags": tags, "components": components })
}

fn game() -> Simulation {
    game_with(&Config::default())
}

fn game_with(config: &Config) -> Simulation {
    let body = json!({ "type": "rigidbody", "gravityScale": 0 });
    let collider = json!({ "type": "collider" });
    let network = json!({ "type": "network-object" });
    let script = json!({ "type": "script:chair", "attributes": { "exit": "exit" } });
    let scene = json!({ "objects": [
        object("chair", "Chair", [0.0; 3], json!([collider, network, script])),
        object("exit", "Exit", [1.0, 2.0, 3.0], json!([])),
        object("start", "Start", [4.0, 0.0, 0.0], json!([])),
    ] });
    let prefab =
        json!({ "objects": [object("bag", "Bag", [0.0; 3], json!([collider, body, network]))] });
    let files = [
        ("scenes/Other.scene.json", scene.clone()),
        ("scenes/Main.scene.json", scene),
        ("prefabs/Bag.prefab.json", prefab),
    ];
    let files = files.map(|(path, json)| (path.to_string(), json.to_string().into_bytes()));
    let mut code = Code::new(|| Nothing, Packages::new("{}"));
    code.set_scripts(|_| Ok(Some(Box::new(GameScripts::new(RULES, None)?))));
    Simulation::with_files(config, &code, files).unwrap()
}

/// What the scripts said since the last time.
fn take(game: &mut Simulation, chair: ObjectId, seen: &mut usize) -> Vec<Value> {
    game.send_vars();
    let said = game.world().var(chair, "chair.said").as_array().unwrap();
    let new = said[*seen..].to_vec();
    *seen = said.len();
    new
}

#[test]
fn says_what_only_games_have_before_anything_runs() {
    let error = GameScripts::new("const title = document.title;", None);
    let error = error.err().unwrap().to_string();
    let wanted = "ReferenceError: document is not defined. Only games have “document”";
    assert!(error.contains(wanted), "{error}");
}

#[test]
fn gives_scripts_the_world() {
    let mut game = game();
    let (chair, mut seen) = (game.world().scene_object("chair").unwrap(), 0);
    let told = take(&mut game, chair, &mut seen);
    assert_eq!(told[0], json!([[1], "Chair", "chair", "chair"]));
    assert_eq!(told[1], json!([1, [1, 2, 3]]));
    let hit = json!([1, 4.5, 0, 0.5, 0, 0, 1, 0]);
    assert_eq!(told[2], json!([1, hit, 0]));
    assert_eq!(told[3..], [json!(["spawned", 1]), json!(["spawned", 2])]);

    game.tick();
    game.tick();
    let told = take(&mut game, chair, &mut seen);
    let place = json!([4, 0, 0, 0, 0, 0, 1, 2, 2, 2]);
    assert_eq!(told[0], json!(["is", place]));
    assert_eq!(told[1], json!([true]));
    assert_eq!(
        told[2],
        json!(["despawned", [2, 4, 0, 0, 0, 0, 0, 1, 2, 2, 2]])
    );
    let bag = game
        .world_mut()
        .spawn(Spawn::new("prefabs/Bag.prefab.json"));
    assert_eq!(bag.unwrap(), 3);
}

#[test]
fn lets_scripts_push_at_a_point() {
    let mut game = game();
    game.tick();
    let (id, name) = (1, "Ada".to_string());
    game.add_player(PlayerInfo { id, name, data: Value::Null });
    game.enter(1);
    game.joined(1);
    let bag = Spawn::new("prefabs/Bag.prefab.json").at([9.0, 0.0, 0.0]);
    let bag = game.world_mut().spawn(bag).unwrap();
    let push = ClientMessage::Rpc {
        id: 1,
        name: "chair.push".into(),
        // Up, at its right side.
        args: json!([bag, 0, 1, 0, 9.5, 0, 0]),
        to: RpcTarget::Server,
    };
    game.receive(1, push);
    game.tick();
    let world = game.world();
    assert!(world.velocity(bag)[1] > 0.9, "{:?}", world.velocity(bag));
    assert!(world.rotation(bag)[2] > 0.01, "{:?}", world.rotation(bag));
}

#[test]
fn tells_scripts_of_players_and_their_calls() {
    let mut game = game();
    let (chair, mut seen) = (game.world().scene_object("chair").unwrap(), 0);
    take(&mut game, chair, &mut seen);
    let (id, name, data) = (1, "Ada".to_string(), json!({ "color": "red" }));
    game.add_player(PlayerInfo { id, name, data });
    game.enter(1);
    game.joined(1);
    let told = take(&mut game, chair, &mut seen);
    let ada = json!([{ "id": 1, "name": "Ada", "data": { "color": "red" } }]);
    // Nobody is player 9, so it keeps its owner.
    assert_eq!(told, [ada, json!([0, 1]), json!(["owner", [1, 1, 0]])]);

    let input = json!({ "x": 1 });
    game.receive(
        1,
        ClientMessage::Input {
            id: chair,
            seq: 1,
            data: input,
        },
    );
    game.take_messages();
    let rpc = |name: &str| ClientMessage::Rpc {
        id: chair,
        name: name.into(),
        args: json!([{ "$e": 1 }, "text"]),
        to: RpcTarget::Server,
    };
    game.receive(1, rpc("chair.sit"));
    game.receive(1, rpc("table.sit")); // no script of this game
    let told = take(&mut game, chair, &mut seen);
    let args = json!([{ "$e": 1 }, "text"]);
    assert_eq!(told, [json!([1, "chair.sit", args, 1, { "x": 1 }])]);
    let heard = |(to, message): &(Audience, ServerMessage)| {
        matches!(message, ServerMessage::Rpc { name, .. } if name == "heard")
            && *to == Audience::One(1)
    };
    assert_eq!(
        game.take_messages().iter().filter(|one| heard(one)).count(),
        1
    );
    game.leave(1);
    let told = take(&mut game, chair, &mut seen);
    assert_eq!(told, [json!(["left", 1]), json!(["owner", [1, 0, 1]])]);
}

#[test]
fn lets_scripts_say_where_a_player_looks_from() {
    let mut game = game_with(&Config {
        view_distance: 10.0,
        ..Config::default()
    });
    game.add_player(PlayerInfo {
        id: 1,
        name: "Ada".to_string(),
        data: Value::Null,
    });
    game.enter(1);
    game.joined(1); // which gives them the chair
    let bag = Spawn::new("prefabs/Bag.prefab.json").at([100.0, 0.0, 0.0]);
    let bag = game.world_mut().spawn(bag).unwrap();
    let chair = game.world().scene_object("chair").unwrap();
    let mut look = |view: Value| {
        let call = ClientMessage::Rpc {
            id: chair,
            name: "chair.look".to_string(),
            args: view,
            to: RpcTarget::Server,
        };
        game.receive(1, call);
        game.look_for(1);
        game.knows(1, bag)
    };
    assert!(!look(json!(["own", 0, 0, 0, 0])));
    assert!(look(json!(["object", bag, 0, 0, 0])));
    assert!(!look(json!(["place", 0, 0, 0, 0])));
    assert!(look(json!(["place", 0, 95, 0, 0])));
    assert!(!look(json!(["own", 0, 0, 0, 0])));
}

#[test]
fn takes_scripts_to_another_scene() {
    let mut game = game();
    let (chair, mut seen) = (game.world().scene_object("chair").unwrap(), 0);
    let (id, name, data) = (1, "Ada".to_string(), json!(5));
    game.add_player(PlayerInfo { id, name, data });
    game.enter(1);
    game.joined(1);
    take(&mut game, chair, &mut seen);
    let go = |game: &mut Simulation, scene: &str| {
        let call = ClientMessage::Rpc {
            id: chair,
            name: "chair.go".to_string(),
            args: json!(scene),
            to: RpcTarget::Server,
        };
        game.receive(1, call);
    };
    go(&mut game, "scenes/None.scene.json");
    assert!(!game.is_over());
    let told = take(&mut game, chair, &mut seen);
    assert_eq!(told, [json!(["scenes/None.scene.json is not loaded yet"])]);

    go(&mut game, "scenes/Other.scene.json");
    assert!(game.is_over());
    game.stop();
    let told = take(&mut game, chair, &mut seen);
    assert_eq!(told, [json!(["stop", "scenes/Main.scene.json"])]);
    game.start_next();
    assert!(!game.is_over());
    // The second one of the first scene was the bag. What is at the top of a file stays.
    let chair = game.world().scene_object("chair").unwrap();
    assert_eq!(chair, 3);
    let told = take(&mut game, chair, &mut seen);
    let ada = json!({ "id": 1, "name": "Ada", "data": 5 });
    let start = json!(["start", "scenes/Other.scene.json", 0, [ada]]);
    assert_eq!(told, [start, json!(["spawned", 3])]);
}

#[test]
fn says_where_a_mistake_is_in_the_files_of_the_game() {
    // The first line is of chair.ts, and the second of the runtime.
    let map = r#"{ "sources": ["src/scripts/chair.ts", "easel-net/rules/runtime.js"],
        "mappings": "AAIE;ACAA", "ignoreList": [1] }"#;
    let error = |code: &str| match GameScripts::new(code, Some(map)) {
        Ok(_) => panic!("It works"),
        Err(error) => error.to_string(),
    };
    let text = error("function sit() { missing(); }; const run = () => sit();\nrun();");
    assert!(
        text.contains("ReferenceError: missing is not defined"),
        "{text}"
    );
    assert!(text.contains("at sit (src/scripts/chair.ts:5:3)"), "{text}");
    assert!(!text.contains("runtime.js"), "{text}");
    let text = error("function (");
    assert!(
        text.contains("SyntaxError") && text.contains("src/scripts/chair.ts:5:3"),
        "{text}"
    );
}
