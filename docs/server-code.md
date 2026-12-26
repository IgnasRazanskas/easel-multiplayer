# Server code in a package

**Most packages do not need this.** [Rules in scripts](scripts.md#in-a-package), in TypeScript or JavaScript, also run in single player and on the ready-made server,
and nobody has to install Rust. This page is for a package that needs more, such as heavy calculations or its own kind of movement.

A package of Easel can bring code of its own for [the server](multiplayer.md#the-server) of a game: an inventory that
decides who gets an item, doors that only open with a key, or bots. The code is in Rust and is compiled into the server of
every game that links the package. So those games need [a server in Rust](rust-server.md), and the ready-made one leaves the code out and says so. This page is for those who write such a package. What a game itself does on the server
goes into its `server/src/main.rs`, see [A server in Rust](rust-server.md).

The package needs Multiplayer, but no code that extends the editor, and nothing in Multiplayer has to know about it.

## Files

```text
doors/
  package.json
  components/door.json            What a door has in the Inspector
  game/index.js                   What a door does in games
  assets/Key.prefab.json          What the server or the game spawns
  server/doors-server/Cargo.toml  The code for the server
  server/doors-server/src/lib.rs
```

`package.json` names Multiplayer as a dependency, and asks to add code to programs:

```json
{
  "name": "doors",
  "displayName": "Doors",
  "version": "1.0.0",
  "easel": {
    "api": 2,
    "dependencies": {
      "easel-net": {
        "url": "https://github.com/IgnasRazanskas/easel-multiplayer",
        "version": "1.0.0"
      }
    },
    "uses": ["programs"]
  }
}
```

- Each folder in `server/` with a `Cargo.toml` is a crate. One has to be called `<package>-server`, here `doors-server`, or
  `<package>-movement` for [predicted movement](prediction.md#in-a-package). The names of all others start with `<package>-`, such as `doors-rules`.
- The folder and the `name` in `Cargo.toml` are the same, in lower case, with digits, `-` and `_`.
- If two packages of a game have a crate with the same name, the server is not built, and the message names both. `-` and
  `_` count as the same there, as in Rust.

```toml
[package]
name = "doors-server"
version = "1.0.0"
edition = "2021"
publish = false

[dependencies]
easel-net-core = { path = "../easel-net-core", version = "1.0" }
```

The path is that in a game, where all crates are next to each other in `server/crates/`. In the folder of the package it leads nowhere;
see [Testing](#testing). `version` makes Rust say so if a game has crates that are too old for the package. The crate can use others of
its own package by `path = "../doors-rules"`, and any from crates.io. For another package that it needs, such as `locks`, it is
`locks-server = { path = "../locks-server", version = "1.0" }`; that package has to be in `easel.dependencies` too.

## The code

The crate has a function `register`, which says what it adds. This is `src/lib.rs` of the package `doors`, for the component in
`components/door.json`:

```json
{
  "type": "doors:door",
  "title": "Door",
  "property": "door",
  "fields": [
    { "name": "open", "type": "boolean" },
    { "name": "locked", "type": "boolean" }
  ]
}
```

```rust
use easel_net_core::{Component, ObjectId, Package, PlayerId, Scope, System, Value, World};

pub fn register(package: &mut Package) {
    package.component("doors:door", || Door);
    package.system(|| Greeter);
}

/// One for each networked object with the component Door.
struct Door;

impl Component for Door {
    fn spawned(&mut self, world: &mut Scope, id: ObjectId) {
        let is_open = is_open(world, id);
        world.set_var(id, "isOpen", is_open);
    }

    /// A script called entity.network.scope('doors').call('push')
    fn rpc(&mut self, world: &mut Scope, id: ObjectId, from: PlayerId, name: &str, _args: &Value) {
        if name != "push" {
            return;
        }
        if world.component(id, "doors:door").is_some_and(|door| door["locked"] == true) {
            world.tell(from, "locked", id);
            return;
        }
        let was_open = is_open(world, id);
        set_open(world, id, !was_open);
    }
}

/// One for the whole scene.
struct Greeter;

impl System for Greeter {
    fn joined(&mut self, world: &mut Scope, player: PlayerId) {
        world.tell(player, "welcome", "Mind the doors");
    }
}

/// For the code of games and of other packages.
pub fn is_open(world: &World, door: ObjectId) -> bool {
    match world.var(door, "doors/isOpen").as_bool() {
        Some(is_open) => is_open,
        // Its `spawned` has not run yet.
        None => world.component(door, "doors:door").is_some_and(|door| door["open"] == true),
    }
}

pub fn set_open(world: &mut World, door: ObjectId, is_open: bool) {
    let mut world = world.scope("doors");
    world.set_var(door, "isOpen", is_open);
    world.call(door, "moved", is_open);
}
```

| `Package`               | What it adds                                                                                                                      |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `component(type, make)` | Code for every networked object that has a component, by the complete type in the scene. `make` gives a new value for each object |
| `system(make)`          | Code that is not about one object. Each scene that a server goes to gets a new one                                                |

A `Component` has the same functions as a [`Behaviour`](rust-server.md#the-code): `spawned`, `tick`, `rpc`, `touched`, `released`,
`owner_changed` and `despawned`. A `System` has `start`, `tick`, `joined`, `left` and `rpc` of a `Game`. All are optional. The field **Behaviour**
of a Network Object stays free for the game.

Good to know:

- Code for a component only runs on **networked objects**: those of a scene with a Network Object, and the root of a spawned prefab. If another
  one has the component, the server prints that it leaves it out.
- A component whose `enabled` is `false` has no code.
- The code can also be for a component of another package that it needs. Then both run.
- Packages run in the order in which they need each other, and before the code of the game: in every tick, in `spawned` and all
  the others.
- `spawned` runs when the code that spawned the object is done. So a function for others, like `is_open` above, should also give the right answer
  before.
- In `System::joined`, the player does not have their character yet, as the game spawns it afterwards. In `System::left`, what they own is still there.
- `despawned` runs after the object is gone, so remember what you need of it.
- When the game goes to [another scene](rust-server.md#another-scene), all of this is made anew: `start` runs, and `joined` for each player as soon as their game
  has the scene. `despawned` and `left` do not run for the old one. Keep what has to last in a `static`, by the ids of players, which stay the same.
- Only one thing runs at a time, so nothing has to be locked. Do not wait for files or the network in there: that holds up the whole server.
- A panic ends the server for everyone. Do not `unwrap` what comes from a player.

### The world of a package

`Scope` is the [`World`](rust-server.md#the-code) as the package sees it. It has all functions of the world, and these use names that
belong to the package:

| Of `Scope`                                                                    | What the others have it as                |
| ----------------------------------------------------------------------------- | ----------------------------------------- |
| `var(id, "isOpen")`, `set_var(id, "isOpen", value)`                           | The variable `doors/isOpen` of the object |
| `call(id, "moved", args)`, `call_owner(…)`, `broadcast(…)`, `tell(player, …)` | The call `doors/moved`                    |
| `spawn(Spawn::new(path).var("name", value))`                                  | A prefab with the variable `doors/name`   |
| `package()`                                                                   | `doors`                                   |

A function that others call gets their `World`, and starts with `let mut world = world.scope("doors");`. Always give it the name of your own package.

Two functions of the world are of most use to packages:

- `world.component(id, "doors:door")` gives the fields of a component as an `Option<&Value>`, with the defaults and the earlier names (`was`)
  of the file in `components/`. That also works for components of other packages and those without code. An `asset` is its path below `public/`,
  and an `entity` its id in the scene file. The fields stay as they were saved: state that changes goes into variables.
- `world.scene_object(id)` gives the networked object for such an id.

Name prefabs of the package by their complete path, `__packages/doors/assets/Key.prefab.json`. **Build Game** finds such paths in the code of
the crate, so the prefab is in the finished game. `{}` in a path stands for anything: `format!("__packages/doors/assets/{color}.prefab.json")`
includes all that fit.

## Names

Calls and variables of a package have its name in front, so packages and the game can use the same ones. `isOpen` of `doors` is `doors/isOpen`,
and has nothing to do with `isOpen` of the game or `windows/isOpen`.

If the server has code of a package, everything that starts with the name of that package belongs to that code alone:

- What players call in its name only goes to its code, never to the game or its behaviours.
- No player can set its variables, not even those of an object that they own with the authority **Owner**.
- No player can call other games in its name. What arrives there is from the server.

So the code can trust its own variables. It cannot trust `args`, nor that `from` owns the object or is near it. Check every call, as
[any player can call any object](rust-server.md#the-code). Names of a package without code on the server are ordinary names, for which the
rules of the authority count.

## In scripts

The `game/` folder of the package gets its calls and variables from `scope(name)`, which puts the name in front:

```js
// game/index.js of the package doors
export function setup(app, game) {
  game.addComponent('doors:door', {
    add(entity, data) {
      const door = { isOpen: data.open, push: () => entity.network?.scope('doors').call('push') };
      return door;
    },
  });
  // Every networked entity comes by here before its scripts start, also those without a Network Object.
  app.network.on('spawn', (entity) => {
    const { door } = entity;
    if (!door || door.isHeard) return;
    door.isHeard = true;
    const doors = entity.network.scope('doors');
    door.isOpen = doors.get('isOpen') ?? door.isOpen;
    doors.on('var:isOpen', (isOpen) => (door.isOpen = isOpen));
    doors.on('rpc:moved', () => entity.sound?.play('creak'));
  });
  app.network.scope('doors').on('rpc:locked', (id) => {
    console.log(`${app.network.find(id)?.name} is locked.`);
  });
}
```

| Of `entity.network.scope('doors')`   | Meaning                                                                                                                    |
| ------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `get(name)`                          | A variable of the package, or `undefined`                                                                                  |
| `call(name, args)`                   | Calls the code of the package for this object. `false` if it cannot be sent, such as offline                               |
| `on(event, callback)`, `once`, `off` | `var:<name>` and `rpc:<name>` are about names of the package. Other events, such as `owner`, are those of `entity.network` |
| `set(name, value)`, `call(…, to)`    | As on `entity.network`, for packages without code on the server. With it, both print a warning and give `false`            |
| `hasServerCode`                      | Whether this server has code of the package. `false` offline, and on a server that was built without it                    |

`app.network.scope('doors')` has `call`, `on`, `once`, `off` and `hasServerCode`, for what is not about one object. `app.network.serverPackages` lists the
packages with code on the server.

- `entity.network` is there in `add` of a component if the object has a Network Object itself. The root of a spawned prefab without one
  gets it afterwards, so rather use the event `spawn` as above.
- The variables of a new object are there on `spawn`, without a `var:` event for each.
- Offline there is no server, so nothing answers calls. A package that is of use to a single player does the same there by itself.

## In a game

Someone who uses the package does this:

1. Import it. Easel asks whether it may **add code to programs that run on this computer**, together with Multiplayer.
2. **File ▸ Add Multiplayer Server…**, until there is [a server in Rust](rust-server.md#adding-it). A server from before packages could have code for it is too old; the same item updates it.
3. **Play**. The Server Console says `With the code of Doors 1.0.0`.

Easel copies the crates of all such packages to `server/crates/` of the game, and names them in the crate `server/crates/easel-packages/`, when packages of
the project change, before each start of the server, and before **Build Game**. So the project has everything to build its server without Easel. Commit these files.

- Do not change them. If someone did, they stay as they are, and the Server Console names them. Delete them to get those of the package.
- If a package is removed from the project, its crates go to the trash.
- If a package is not on this computer, or may not run code, its crates stay as they are in the project. If they are not there yet, the
  server is built without them. The Server Console says so in both cases. Allowing a package is about copying its code: crates that are in the
  project already, such as those that came with it from someone else, are compiled like the project's own.
- `server/Cargo.toml` and `server/src/` belong to the game. To call the functions of a package there, add its crate to `[dependencies]`:
  `doors-server = { path = "crates/doors-server" }`, and then `doors_server::set_open(world, door, true)`.

A server that is started by hand finds the files of packages with `--package`, see [Running it](rust-server.md#running-it).

## Testing

The crate only compiles in a game. Link the folder of the package to one, press **Play** once, and then run in `server/` of the game:

```sh
cargo test -p doors-server
```

Files in `tests/` of the crate are copied with it. They can use a server and players without a network:

```toml
[dev-dependencies]
easel-net = { path = "../easel-net" }
easel-net-client = { path = "../easel-net-client" }
easel-net-server = { path = "../easel-net-server" }
```

```rust
// tests/doors.rs
use easel_net::memory::MemoryNetwork;
use easel_net_client::{Client, RpcTarget};
use easel_net_server::{App, Config, Game, Packages, Value};

struct Empty;
impl Game for Empty {}

#[test]
fn opens() {
    // What Easel knows about the packages of this game, and only the code of this one.
    let mut packages = Packages::new(include_str!("../../easel-packages/packages.json"));
    packages.add("doors", doors_server::register);
    let config = Config { public: "tests/public".into(), ..Config::default() };
    let (transport, network) = MemoryNetwork::create();
    let app = App::new(|| Empty).packages(packages);
    let mut server = app.server(&config, vec![Box::new(transport)]).unwrap();

    let mut ada = Client::new(Box::new(network.connect()), "Ada", Value::Null);
    ada.poll();
    server.tick();
    ada.poll();
    let door = server.world().scene_object("door").unwrap(); // its id in tests/public/scenes/Main.scene.json
    ada.call(door, "doors/push", Value::Null, RpcTarget::Server);
    for _ in 0..4 {
        server.tick(); // with 60 ticks and 20 packets a second, changes are sent every third tick
    }
    ada.poll();
    assert_eq!(ada.object(door).unwrap().vars["doors/isOpen"], true);
}
```

To test without a game, such as on GitHub, copy `server/` of Multiplayer to a temporary folder, put the crate into its `crates/`, and write the components
of the package to `crates/easel-packages/packages.json`.

## What is not possible yet

- `sendInput` in the name of a package. The input of an object is that of the game, and `world.input(id)` reads it.
- Variables that only the owner of an object gets. Every player who [hears of the object](multiplayer.md#only-what-is-near) gets all of them.
- Telling the code of the game on the server that something happened. A package can have functions that the game calls, and the game can look at its variables.
- Code for components on objects that are not networked, such as children in a spawned prefab.
- Another package with the same crate names, or two versions of a package, in one game.
