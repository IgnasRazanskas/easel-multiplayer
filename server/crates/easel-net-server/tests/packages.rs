//! Runs a game with the code of two packages that call everything the same.

use easel_net::memory::MemoryNetwork;
use easel_net_client::{Client, Event, RpcTarget};
use easel_net_server::{
    json, App, Behaviour, Component, Config, Game, ObjectId, Package, Packages, PlayerId, Scope,
    Server, Spawn, System, Value, World,
};
use std::path::PathBuf;

const CHEST: &str = "__packages/shop/assets/Chest.prefab.json";

/// Counts calls of `add`. Every kind of code here has such a counter, and all of them the same names.
struct Counter {
    step: i64,
    count: i64,
}

impl Component for Counter {
    fn spawned(&mut self, world: &mut Scope, id: ObjectId) {
        self.count = world.component(id, "shop:counter").unwrap()["start"].as_i64().unwrap();
        world.set_var(id, "count", self.count);
    }

    fn rpc(&mut self, world: &mut Scope, id: ObjectId, from: PlayerId, name: &str, args: &Value) {
        if name == "add" {
            self.count += self.step * args.as_i64().unwrap_or(1);
            world.set_var(id, "count", self.count);
            world.call(id, "added", from);
        }
    }

    fn despawned(&mut self, world: &mut Scope, id: ObjectId) {
        world.broadcast("gone", id);
    }
}

/// Counts for the whole game, and spawns something with a variable.
#[derive(Default)]
struct Total(i64);

impl System for Total {
    fn joined(&mut self, world: &mut Scope, player: PlayerId) {
        world.tell(player, "hello", json!(null));
    }

    fn rpc(&mut self, world: &mut Scope, from: PlayerId, name: &str, _args: &Value) {
        match name {
            "add" => {
                self.0 += 1;
                world.broadcast("total", self.0);
            }
            "spawn" => {
                world.spawn(Spawn::new(CHEST).owned_by(from).var("count", -1)).unwrap();
            }
            _ => {}
        }
    }
}

fn register_shop(package: &mut Package) {
    package.component("shop:counter", || Counter { step: 1, count: 0 });
    package.system(Total::default);
}

/// Also has code for the component of the other package.
fn register_bank(package: &mut Package) {
    package.component("shop:counter", || Counter { step: 100, count: 0 });
}

/// What a package has for the code of others.
fn empty(world: &mut World, id: ObjectId) {
    world.scope("shop").set_var(id, "count", 0);
}

struct TestGame;

impl Game for TestGame {
    fn rpc(&mut self, world: &mut World, _from: PlayerId, name: &str, _args: &Value) {
        if name == "empty" {
            let id = world.scene_object("till").unwrap();
            empty(world, id);
        } else {
            world.broadcast("heard", name);
        }
    }
}

struct GameCounter;

impl Behaviour for GameCounter {
    fn rpc(&mut self, world: &mut World, id: ObjectId, _from: PlayerId, name: &str, _: &Value) {
        if name == "add" {
            let of_package = world.var(id, "shop/count").clone();
            world.set_var(id, "count", json!({ "shop": of_package }));
        }
    }
}

/// A game and a package, deleted afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("easel-{name}-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("public/scenes")).unwrap();
        std::fs::create_dir_all(folder.join("shop/assets")).unwrap();
        let folder = Self(folder);
        let counter = json!({ "type": "shop:counter", "from": 5 });
        let network = json!({ "type": "network-object", "authority": "owner", "behaviour": "till" });
        folder.write(
            "public/scenes/Main.scene.json",
            &[("till", json!([network, counter])), ("sign", json!([counter]))],
        );
        let network = json!({ "type": "network-object", "authority": "owner" });
        let off = json!({ "type": "shop:counter", "enabled": false });
        folder.write("shop/assets/Chest.prefab.json", &[("chest", json!([network, off]))]);
        folder
    }

    fn write(&self, path: &str, objects: &[(&str, Value)]) {
        let objects = objects.iter().map(|(id, components)| {
            json!({ "id": id, "name": id, "parent": null, "components": components })
        });
        let file = json!({ "objects": objects.collect::<Vec<_>>() });
        std::fs::write(self.0.join(path), file.to_string()).unwrap();
    }

    fn server(&self) -> (Server, MemoryNetwork) {
        let description = json!({
            "packages": [{ "name": "shop", "title": "Shop", "version": "1.2.0" }],
            "components": [{ "type": "shop:counter", "fields": [
                { "name": "start", "type": "number", "default": 2, "was": ["from"] }
            ] }]
        });
        let mut packages = Packages::new(&description.to_string());
        packages.add("shop", register_shop);
        packages.add("bank", register_bank);
        assert_eq!(packages.titles(), ["Shop 1.2.0", "bank"]);
        let config = Config {
            public: self.0.join("public"),
            packages: [("shop".to_string(), self.0.join("shop"))].into(),
            ..Config::default()
        };
        let app = App::new(|| TestGame)
            .packages(packages)
            .behaviour("till", || GameCounter);
        let (transport, network) = MemoryNetwork::create();
        (app.server(&config, vec![Box::new(transport)]).unwrap(), network)
    }
}

impl Drop for Folder {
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

fn calls(events: &[Event]) -> Vec<(ObjectId, &str, &Value)> {
    let calls = events.iter().filter_map(|event| match event {
        Event::Rpc { id, name, args, .. } => Some((*id, name.as_str(), args)),
        _ => None,
    });
    calls.collect()
}

#[test]
fn keeps_the_names_of_packages_apart() {
    let folder = Folder::new("scopes");
    let (mut server, network) = folder.server();
    let (mut ada, events) = join(&mut server, &network, "Ada");
    assert_eq!(calls(&events), [(0, "shop/hello", &Value::Null)]);
    let till = server.world().scene_object("till").unwrap();
    assert_eq!(server.world().scene_object("sign"), None, "it is no Network Object");
    let vars = |client: &Client| Value::Object(client.object(till).unwrap().vars.clone());
    // From the field, by the name that it had before.
    assert_eq!(vars(&ada), json!({ "shop/count": 5, "bank/count": 5 }));

    ada.call(till, "shop/add", 2, RpcTarget::Server);
    ada.call(till, "bank/add", 1, RpcTarget::Server);
    ada.call(till, "add", 1, RpcTarget::Server);
    for _ in 0..4 {
        server.tick();
    }
    let events = ada.poll();
    let from = json!(ada.player());
    assert_eq!(calls(&events), [(till, "shop/added", &from), (till, "bank/added", &from)]);
    assert_eq!(
        vars(&ada),
        json!({ "shop/count": 7, "bank/count": 105, "count": { "shop": 7 } })
    );

    // About no object: the package or the game, but never both.
    ada.call(0, "shop/add", Value::Null, RpcTarget::Server);
    ada.call(0, "add", Value::Null, RpcTarget::Server);
    ada.call(0, "other/add", Value::Null, RpcTarget::Server);
    ada.call(0, "empty", Value::Null, RpcTarget::Server);
    for _ in 0..4 {
        server.tick();
    }
    let events = ada.poll();
    let (total, add, other) = (json!(1), json!("add"), json!("other/add"));
    let expected = [(0, "shop/total", &total), (0, "heard", &add), (0, "heard", &other)];
    assert_eq!(calls(&events), expected);
    assert_eq!(vars(&ada)["shop/count"], 0);
}

#[test]
fn takes_nothing_from_players_that_only_a_package_says() {
    let folder = Folder::new("trust");
    let (mut server, network) = folder.server();
    let (mut ada, _) = join(&mut server, &network, "Ada");
    let (mut bob, _) = join(&mut server, &network, "Bob");
    ada.call(0, "shop/spawn", Value::Null, RpcTarget::Server);
    server.tick();
    ada.poll();
    bob.poll();
    let id = ada.owned()[0];
    let chest = ada.object(id).unwrap();
    assert_eq!(chest.prefab.as_deref(), Some(CHEST));
    // Its component is switched off, so what it was spawned with stays.
    assert_eq!(chest.vars["shop/count"], -1);

    // Ada owns it, so her game sets its variables and calls the others, but not in the name of a package.
    ada.set_var(id, "shop/count", 1000);
    ada.set_var(id, "count", 3);
    ada.set_var(id, "other/count", 4);
    ada.call(id, "shop/added", 1, RpcTarget::All);
    ada.call(id, "wave", 1, RpcTarget::Others);
    ada.call(id, "other/wave", 2, RpcTarget::Others);
    for _ in 0..4 {
        server.tick();
    }
    let events = bob.poll();
    assert_eq!(
        Value::Object(bob.object(id).unwrap().vars.clone()),
        json!({ "shop/count": -1, "count": 3, "other/count": 4 })
    );
    let (one, two) = (json!(1), json!(2));
    assert_eq!(calls(&events), [(id, "wave", &one), (id, "other/wave", &two)]);
}
