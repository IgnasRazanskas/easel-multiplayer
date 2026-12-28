# A server in Rust

Most games need none of this: the [ready-made server](multiplayer.md#the-server) runs the [rules in scripts](scripts.md). A game can have a server
in Rust of its own instead, for code that has to be very fast, that uses crates from crates.io, or that scripts cannot do, such as talking to a database. It
does everything that the other one does, and what you add. Easel compiles it, which takes a few minutes the first time.

It is not needed for a [package with server code](server-code.md) in scripts, but for one that brings Rust.

## Adding it

Choose **File ▸ Add Multiplayer Server…** twice: the first time adds the ready-made server, the second time asks **Add Rust code to it?** The AI of Easel uses the tool
`easel_net_add_server` with `rust: true`. This is written to `server/`, next to `server.json`, which stays as it is:

```text
server/
  Cargo.toml            The program
  Cargo.lock            The versions of the crates that it uses
  server.json           Settings
  src/main.rs           The code of this game
  crates/easel-net/     Packets, and how they travel
  crates/easel-net-server/   The program: players and their connections
  crates/easel-net-core/     The world: scenes, physics, objects, and the code that changes them
  crates/easel-net-scripts/  Runs the rules in scripts
  crates/easel-net-client/   Joins a server from Rust, for bots and tests
  crates/easel-net-steam/    Lets players join over Steam
  crates/easel-packages/     Which other packages have code in the server
  crates/easel-movements/    Which predicted movement the game and its packages have
  crates/easel-net-page/     Predicted movement for the page of the game, as WebAssembly
  crates/<package>-server/   The code of such a package
```

`src/`, `server.json` and `Cargo.toml` are yours. `crates/` belongs to this package and others. Those of others come and go with the
packages of the project, see [In a game](server-code.md#in-a-game). For its own, choosing the menu item
again, for example after an update of the package, replaces the files there by those of its version,
after asking, and leaves the rest alone. It fails if `server/` has files that are something else.
To go back to the ready-made server, delete everything in `server/` except `server.json`.

`Cargo.lock` has the exact versions of all crates that the server uses. A new server comes with those that were tested together, and
an older one got its own from the first build. Commit it, so that everyone builds the same server, and a new version of a crate somewhere
else cannot break yours. `target/` is not for version control.

It needs [Rust](https://rustup.rs), and on Windows also **Desktop development with C++** of the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). If the server
cannot be compiled, a notification and the [Server Console](multiplayer.md#server-console) say why.

## Running it

**Play** and the **server** button work [as they do for the ready-made one](multiplayer.md#play-and-the-server), and compile the server before they start it. The Play window says
"The server is being built…" meanwhile, and **Start Without Waiting** starts the game while Rust goes on. The Server Console also has what Rust prints and
`println!` of your code. In `server/` on the command line:

| Command                  | What it does                                                           |
| ------------------------ | ---------------------------------------------------------------------- |
| `cargo run`              | Runs a server until `Ctrl+C`                                           |
| `cargo run -- companion` | Lets games on this computer [host](multiplayer.md#hosting-in-the-game) |
| `cargo run -- --help`    | Shows all options                                                      |
| `cargo build --release`  | Makes the finished program, `target/release/game-server`               |

Easel gives `--package <name>=<folder>` for each package that the project links and that is on this computer, so that the
server finds the prefabs and meshes in its `assets/`, such as `__packages/inventory/assets/Item.prefab.json`. Do that too if you start the server
yourself and the scene uses such files.

## Rules in scripts

The [rules of scripts](scripts.md) run on this server too, next to the Rust code. Easel turns on the feature `scripts` of `server/Cargo.toml` if the game has any, and gives them to the server with
`--scripts`. The first build with it downloads the JavaScript engine V8. A server from before there were rules in scripts lacks the feature. Update it with **File ▸ Add Multiplayer Server…**, and add this:

```toml
# server/Cargo.toml
[features]
scripts = ["dep:easel-net-scripts"]

[dependencies]
easel-net-scripts = { path = "crates/easel-net-scripts", optional = true }
```

```rust
// server/src/main.rs, before .run()
#[cfg(feature = "scripts")]
let app = app.scripts(easel_net_scripts::loader());
```

- On Windows, a project on another drive than Rust itself (`C:\Users\<name>\.cargo`) only compiles with this feature if **Developer Mode** is on in the settings of Windows.
- Scripts and Rust code can both work on the same object. In each step, the code of packages runs first, then the rules, and then the Rust code of the game. Rules do not see the variables and calls of Rust code, and Rust sees the synced fields as variables with the
  name of the script in front, such as `chair.sitter`. Do not set those.

## The code

`src/main.rs` has the code of the game. A `Game` has the rules, and a `Behaviour` is what one kind of
object does. The server makes one for each object whose Network Object names it in **Behaviour**, so
its fields are the state of that object. All functions are optional:

```rust
use easel_net_server::math::{add, rotate, scale};
use easel_net_server::{App, Behaviour, Game, ObjectId, PlayerId, Spawn, Value, World};

fn main() -> std::process::ExitCode {
    App::new(|| MyGame).behaviour("player", || Player { wait: 0.0 }).run()
}

struct MyGame;

impl Game for MyGame {
    fn accept(&mut self, _world: &World, _name: &str, data: &Value) -> Result<(), String> {
        if data["password"] == "secret" {
            Ok(())
        } else {
            Err("Wrong password.".to_string())
        }
    }
}

/// `"behaviour": "player"` on the root of the player prefab.
struct Player {
    wait: f32,
}

impl Behaviour for Player {
    fn spawned(&mut self, world: &mut World, id: ObjectId) {
        world.set_var(id, "health", 100);
    }

    fn tick(&mut self, _world: &mut World, _id: ObjectId, dt: f32) {
        self.wait -= dt;
    }

    // this.entity.network.call('shoot') in a script
    fn rpc(&mut self, world: &mut World, id: ObjectId, from: PlayerId, name: &str, _args: &Value) {
        if name != "shoot" || from != world.owner(id) || self.wait > 0.0 {
            return;
        }
        self.wait = 0.5;
        let forward = rotate(world.rotation(id), [0.0, 0.0, -1.0]);
        let from = add(world.position(id), scale(forward, 1.0));
        if let Some(hit) = world.raycast(from, forward, 50.0, Some(id)) {
            let health = world.var(hit.object, "health").as_i64().unwrap_or(0) - 25;
            if hit.object != 0 {
                world.set_var(hit.object, "health", health);
            }
        }
        let bullet = Spawn::new("prefabs/Bullet.prefab.json").at(from);
        match world.spawn(bullet) {
            Ok(bullet) => world.set_velocity(bullet, scale(forward, 30.0)),
            Err(error) => eprintln!("{error}"),
        }
    }
}
```

| `Game`                         | When                                                                             |
| ------------------------------ | -------------------------------------------------------------------------------- |
| `start(world)`                 | The scene is there, and nobody has joined                                        |
| `tick(world, dt)`              | In every [step](multiplayer.md#tick-rate), before physics                        |
| `accept(world, name, data)`    | Someone wants to join. An error keeps them out, and is what `connect` fails with |
| `joined(world, player)`        | The game of a player has the scene. By default this spawns their `playerPrefab`  |
| `left(world, player)`          | A player is about to go, along with the prefabs they own                         |
| `rpc(world, from, name, args)` | A script called `app.network.call(name, args)`                                   |

| `Behaviour`                                        | When                                                                     |
| -------------------------------------------------- | ------------------------------------------------------------------------ |
| `spawned(world, id)`                               | The object was spawned, or the server started with it in the scene       |
| `tick(world, id, dt)`                              | In every [step](multiplayer.md#tick-rate), before physics                |
| `rpc(world, id, from, name, args)`                 | A script called `entity.network.call(name, args)`                        |
| `touched(…, id, other, is_trigger)`, `released(…)` | Its collider began or stopped to touch another. `other` is 0 for scenery |
| `owner_changed(world, id, old)`                    | It belongs to someone else                                               |
| `despawned(world, id)`                             | It is gone                                                               |

A second has 60 steps, or 30 if the game says so in its [Tick rate](multiplayer.md#tick-rate). So use `dt`, the seconds of a step, and
never a number of steps for a time.

`released` also runs when `other` was despawned. `world.exists(other)` is false then. What `spawned` sets with
`set_var` is there in games from the start. `raycast` finds what was just spawned too, and otherwise uses where
objects were in the last step.

**Any player can call any object**, with any `args`, so compare `from` with `world.owner(id)` and check
what arrives. The same is true for `rpc` of the game.

**The owner of an object with authority Owner can set its variables**, also those that the server set. If the player above has
that authority, a modified game can give itself `health` again. To prevent that, keep the number in a field of the behaviour,
such as `health: i64` in `Player`, decide with that, and only use `set_var` to show it to the games. Variables that
[server code of a package](server-code.md#names) sets are safe, and so are those of objects with authority **Server**.

| `World`                                                                                           | What it does                                                                                                                                                                           |
| ------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `spawn(Spawn::new(prefab).at(position).facing(rotation).owned_by(player).var(name, value))`       | Creates a prefab in all games. Only the prefab is needed. Gives the `ObjectId` or an error                                                                                             |
| `spawn_player(player)`, `next_spawn_point()`                                                      | Creates the `playerPrefab`; the `name`, `position` and `rotation` of the next object with the tag `spawn-point`                                                                        |
| `despawn(id)`, `exists(id)`                                                                       | Removes an object; whether it is there                                                                                                                                                 |
| `objects()`, `objects_of(player)`, `find(name)`, `name(id)`, `prefab(id)`, `behaviour(id)`        | Finds objects, and says what they are                                                                                                                                                  |
| `scene_object(scene_id)`                                                                          | The object with this `id` in the scene file, or none if it is gone or not networked                                                                                                    |
| `component(id, "inventory:container")`                                                            | The fields of a component that a package adds, as they were saved, or none                                                                                                             |
| `owner(id)`, `set_owner(id, player)`                                                              | Who it belongs to. 0 is nobody                                                                                                                                                         |
| `var(id, name)`, `set_var(id, name, value)`                                                       | [Variables](multiplayer.md#variables). The server can set them whatever the authority is                                                                                               |
| `call(id, name, args)`, `call_owner(…)`                                                           | Calls the scripts of an object in all games, or in that of its owner                                                                                                                   |
| `broadcast(name, args)`, `tell(player, name, args)`                                               | Calls `app.network.on('rpc:<name>')` in all games, or in one                                                                                                                           |
| `input(id)`                                                                                       | What its owner gave [`sendInput`](multiplayer.md#input-for-the-server), or null. Null for a predicted character                                                                        |
| `movement_state::<State>(id)`, `set_movement_state(id, &state)`                                   | The state of a [predicted](prediction.md#on-the-server) character                                                                                                                      |
| `position(id)`, `rotation(id)`, `scale(id)`, `set_position(…)`, `set_rotation(…)`, `set_scale(…)` | Where it is in the world, as `[x, y, z]` and a quaternion `[x, y, z, w]`                                                                                                               |
| `teleport(id, position, rotation)`                                                                | Puts it somewhere at once, also what a player moves                                                                                                                                    |
| `velocity(id)`, `set_velocity(…)`, `apply_impulse(…)`, `apply_impulse_at(id, impulse, point)`     | For a Dynamic Rigidbody. A push at a `point` of the world turns it too                                                                                                                 |
| `move_character(id, delta)`, `jump(id, speed)`, `is_grounded(id)`                                 | For a Character Controller, like in scripts (page `physics`)                                                                                                                           |
| `raycast(origin, direction, max_distance, exclude)`                                               | The nearest thing hit: `object` (0 for scenery), `distance`, `point`, `normal`                                                                                                         |
| `players()`, `player(id)`, `loading()`, `kick(player, reason)`                                    | Players with `id`, `name` and `data`. Those of `loading()` are connected, and their games still load the scene                                                                         |
| `set_view(player, View::Object(id))`                                                              | Where a player looks from, if the game only sends [what is near](multiplayer.md#only-what-is-near). Also `View::Place(position)`, and `View::Own` for their own object as at the start |
| `load_scene(path)`                                                                                | Moves all players to [another scene](#another-scene), or gives an error                                                                                                                |
| `time()`, `scene()`                                                                               | Seconds since the scene started, and the path of the scene                                                                                                                             |
| `tick_rate()`                                                                                     | Steps in a second: 60 or 30                                                                                                                                                            |

An object that is gone is no error: changes do nothing, and questions give zero or null. Values are
those of JSON; `json!({ "x": 1 })` makes one. `easel_net_server::math` has functions for vectors and
rotations.

A character with authority **Server** and no Predicted Movement is moved by its behaviour:

```rust
fn tick(&mut self, world: &mut World, id: ObjectId, dt: f32) {
    let input = world.input(id);
    let axis = |name: &str| (input[name].as_f64().unwrap_or(0.0) as f32).clamp(-1.0, 1.0);
    let step = [axis("x") * 4.0 * dt, 0.0, axis("z") * 4.0 * dt];
    world.move_character(id, step);
}
```

### Another scene

`world.load_scene("scenes/Arena.scene.json")` moves all players to another scene, or to the same one from its start. The path is below
`public/`. It reads the scene at once and gives an error if it cannot, and the game goes on as it was then. The change
itself happens after this step. If it is called twice before, the last scene counts.

Players stay connected and keep their id, `name` and `data`. Everything else is new: physics, all objects, `time()`, and the values of
your `Game` and behaviours, which are made again with the functions in `main.rs`. `start` runs with nobody there, and then
`joined` for each player as soon as their game has loaded the scene. Until then they are in `world.loading()`. `left` and `despawned`
do not run for the change. Keep what has to survive it, such as the score of a match, in a `static`:

```rust
static ROUND: AtomicU32 = AtomicU32::new(1);

fn tick(&mut self, world: &mut World, _dt: f32) {
    if world.time() > 300.0 {
        ROUND.fetch_add(1, Ordering::Relaxed);
        if let Err(error) = world.load_scene("scenes/Arena.scene.json") {
            eprintln!("{error}");
        }
    }
}
```

The scene also changes while nobody is connected. The code of packages is made anew in the same way, and [rules](scripts.md#another-scene) in scripts
start again. **Build Game** has to [include](multiplayer.md#a-dedicated-server) the scenes.

## A finished server

**Build Game** compiles the server, and makes the same folder as for [the ready-made one](multiplayer.md#a-dedicated-server). The game also gets the prefabs that only the server names, in `server/*.json`, `server/src/` or the code of
packages. If the switch of the server is off, a mistake in those files is only a warning. One build makes a program for Windows and one for Linux:

| Built on | Files                                                                   | What the other systems need                                                          |
| -------- | ----------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Windows  | `game-server.exe`, `game-server` (Linux)                                | Nothing to install by hand: Easel runs `rustup target add x86_64-unknown-linux-musl` |
| Linux    | `game-server`, `game-server.exe` (Windows)                              | mingw-w64; Easel runs `rustup target add x86_64-pc-windows-gnu`                      |
| macOS    | `game-server-macos`, `game-server` (Linux), `game-server.exe` (Windows) | mingw-w64 for Windows; the Rust targets are added as above                           |

The Linux program built on Windows or macOS is statically linked, so it runs on any distribution. If
a program for another system cannot be built, the build still finishes with the others and the window
says why. A C library that a crate of your own compiles needs a C cross compiler, which Easel does not
set up.

### Steam

Easel does not compile Steam into a server in Rust. In `server/`, run `cargo run --features steam -- companion` to test it, and
`cargo build --release --features steam` on the system it is for. Then put `target/release/game-server` in place of the program, and the library of Steam next to it: `steam_api64.dll`, `libsteam_api.so` or
`libsteam_api.dylib`. The program does not start without it. Cargo puts it in a folder `out`
somewhere below `target/release/build/`, in what starts with `steamworks-sys`. `cargo run` finds
it by itself. A `main.rs` without Steam needs `.relay("steam", |config| easel_net_steam::Steam::start(config.steam_app))`
on the `App`, and `Cargo.toml` the feature and dependency of a new server.

## Extending it

- **A new kind of object** is a new `Behaviour`, added with `.behaviour("name", …)`.
- **Something for many games** is a package of its own, which [brings its server code](server-code.md) into each game.
- **A new action** needs no new message: use calls and variables.
- **Another way to connect** implements `ServerTransport` and `ClientTransport` of
  `easel_net::transport`: a few functions that send and receive bytes. The server calls `flush` after all packets of a tick, for
  a transport that hands them over together. A `Relay` makes them. Add it
  with `.relay("epic", || …)`, and `host({ relay: 'epic' })` and `connect('epic://…')` work.
  `crates/easel-net-steam` is an example.
- **A new message** is a variant in `crates/easel-net/src/message.rs`, handled in `simulation.rs` of `easel-net-core`
  and in `index.js` of the package. Updates replace these files, so rather avoid it.
- **Bots and tests** use `easel_net_client::Client`. `crates/easel-net-server/tests/server.rs` runs
  whole games with `easel_net::memory`, without a network.
