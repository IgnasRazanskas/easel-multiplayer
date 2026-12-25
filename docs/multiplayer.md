# Multiplayer

This page belongs to the package **Multiplayer** of [Easel](https://github.com/IgnasRazanskas/easel-editor),
which code imports as `easel-net`. Everything below needs that package in the project: import it in the
**Package Manager** of Easel. Pages of Easel's own docs are named here without a link, such as `physics`.

A multiplayer game has one server and any number of games that connect to it. The server is a
program of its own: it runs no PlayCanvas and needs no graphics card. It keeps the list of players,
spawns objects, simulates physics with Rapier and tells every game what changed. The
games show that, and send what their player does.

Four things make a game multiplayer:

1. **File ▸ Add Multiplayer Server…** adds [the server](#the-server) to the project.
2. Objects that all players share get a [Network Object](#network-object) component.
3. Scripts use [`entity.network`](#in-scripts) for who owns an object, its variables and calls.
4. A menu or script calls [`app.network.connect()`](#connecting) or [`host()`](#hosting-in-the-game).

What decides something for everyone, such as who gets a chair, is written once in a normal script and also works in games
that are played alone: see [Scripts with rules](scripts.md).

A character can react at once and still be decided by the server: see [Predicted movement](prediction.md).

Other packages can build on this one and bring [code for the server](server-code.md) with them, such as an inventory.

A game that is not connected runs as if there was no network, and simulates everything itself. The
same scenes, scripts and server code work in all ways to play together:

| Way              | Where the server runs                                                 | Players use                                                    |
| ---------------- | --------------------------------------------------------------------- | -------------------------------------------------------------- |
| Dedicated server | On any computer, without graphics ([more](#a-dedicated-server))       | `connect('wss://example.com')`                                 |
| Host             | In the background of one player's game ([more](#hosting-in-the-game)) | `host()`, and `connect()` to join                              |
| Host over Steam  | The same, and players reach it over Steam's relays ([more](#steam))   | `host({ relay: 'steam' })`, and `connect('steam://…')` to join |
| Local tests      | In the background of the editor ([more](#start-server))               | `connect('ws://localhost:7777')`                               |

## Quick start

1. Install [Rust](https://rustup.rs). Choose **File ▸ Add Multiplayer Server…** in the editor.
2. Make a prefab `prefabs/Player.prefab.json` whose root has a Collider, a Character Controller, a
   Network Object with authority **Owner**, and a script that moves it as [below](#in-scripts).
3. Set `"playerPrefab": "prefabs/Player.prefab.json"` in `server/server.json`. Give an object of the
   scene the tag `spawn-point` where players should start.
4. Call `this.app.network.connect()` in a script of the scene.
5. Save the scene, click [**Start Server**](#start-server) next to Play, and press **Play** with
   two players (**2 instances** beside Play). Each **Play** restarts the server, so save your changes first.

## Network Object

Select an object and choose **Add Component ▸ Network ▸ Network Object**. It works on objects of a
scene, which all players then see in the same state, and on the root of a prefab that the server
spawns, such as a player. A Network Object on a child of a spawned prefab is ignored.

```json
{ "type": "network-object", "authority": "owner", "behaviour": "player" }
```

Its type has no name of a package in front, unlike the components of other packages.

| Control and field               | Default    | Meaning                                                                                                                                                                                                                                                                         |
| ------------------------------- | ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Authority (`authority`)         | `"server"` | Who moves the object and sets its variables: **Server** (`"server"`), or **Owner** (`"owner"`), the player that owns it                                                                                                                                                         |
| Behaviour (`behaviour`)         | `""`       | Name of the Rust code that the server runs for the object. Empty for none                                                                                                                                                                                                       |
| Predicted Movement (`movement`) | `""`       | Name of the [movement](prediction.md) that the server and the game of its owner both run, such as `easel-net/walk`, or of the path of a lift or door. Needs authority **Server**. Empty for none, and for a script with [`predictedUpdate`](prediction.md#movement-of-your-own) |
| Sync Position (`syncPosition`)  | `true`     | Whether its position is sent                                                                                                                                                                                                                                                    |
| Sync Rotation (`syncRotation`)  | `true`     | Whether its rotation is sent                                                                                                                                                                                                                                                    |
| Sync Scale (`syncScale`)        | `false`    | Whether its scale is sent. Colliders keep the size they had at first                                                                                                                                                                                                            |

`"enabled": false` leaves the component out of the game.

Choose the authority by who may be trusted:

- **Server** for what all players share or what must not be cheated with: crates, doors, projectiles,
  enemies, health. The server simulates its Rigidbody or moves it in code.
- **Owner** for what must react at once to its player, usually the character. The game of the owner
  simulates it as in a single-player game and sends where it is. A modified game can send anything: where the
  object is, and also any of its [variables](#variables). So nothing on the server should believe those.
- **Server** with a [**Predicted Movement**](prediction.md) for a character that must do both: react at once, and not be
  cheated with.

In all other games the object follows what the network says, about 0.1 seconds late so that it moves
smoothly. Its physics body is kinematic there: it pushes other bodies and is not pushed. Do not move
such an object in a script, and do not call `applyForce`, `move` or `jump` on it.

So a character with authority **Owner** cannot push a crate of the server by walking into it: it stops in front of the
crate, and the server never sees them touch. Let a script `call` the server instead, which checks the distance and
uses `apply_impulse`. The server does not push things for characters with authority **Server** either, unless they have a
[Predicted Movement](prediction.md#things-that-move).

The server can teleport an object with authority **Owner** too, for example to respawn a player. The
game of the owner puts it there at rest, and goes on from there.

An object of the scene has its state from the server while connected, and is hidden if the server
despawned it. After disconnecting it stays where it is and is simulated by the game again.

## In scripts

`this.entity.network` is there when `initialize` runs, on every entity with an enabled Network Object.

```js
// src/scripts/player.mjs, on the root of the player prefab with "authority": "owner"
import { Script, KEY_W } from 'playcanvas';

export class Player extends Script {
  static scriptName = 'player';

  initialize() {
    const { network } = this.entity;
    this.showHealth(network.vars.health ?? 100);
    network.on('var:health', (value) => this.showHealth(value));
    network.on('rpc:wave', () => this.entity.anim?.setTrigger('wave'));
  }

  update(dt) {
    const { network } = this.entity;
    if (!network.isOwner) return; // another player's character moves by itself
    if (this.app.keyboard.isPressed(KEY_W)) {
      this.entity.physics.character.move({ x: 0, y: 0, z: -4 * dt });
    }
  }

  showHealth(health) {
    console.log(this.entity.name, health);
  }
}
```

| Of `entity.network`            | Meaning                                                                                                                                                   |
| ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `isOwner`                      | Whether the object belongs to this player. Also true offline, unless [rules](scripts.md#playing-alone) decide who owns what. Use it for input and cameras |
| `hasAuthority`                 | Whether this game moves it and sets its variables: offline, or its owner with authority **Owner**                                                         |
| `isSpawned`                    | Whether the server knows it                                                                                                                               |
| `id`, `owner`                  | The number of the object, and the id of the player it belongs to. 0 for none                                                                              |
| `vars`                         | Its variables, by name. Only read them                                                                                                                    |
| `set(name, value)`             | Sets a variable, or several with `set({ health: 90, armor: 5 })`. Needs `hasAuthority`                                                                    |
| `call(name, args, to)`         | Calls code elsewhere ([Calls](#calls))                                                                                                                    |
| `scope(name)`                  | The variables and calls of a package ([Names of packages](#names-of-packages))                                                                            |
| `sendInput(data)`              | Tells the server what the owner holds down ([Input](#input-for-the-server))                                                                               |
| `teleport(position, rotation)` | Puts it somewhere else at once, so that others do not see it slide there. Without a position, after you moved it                                          |
| `input`                        | What was given to `sendInput`, or null                                                                                                                    |
| `isPredicted`, `isGrounded`    | Whether this game [predicts](prediction.md#in-scripts) it, and whether it stands on something then                                                        |

Its events are listened to with `entity.network.on(name, callback)`:

| Event        | Arguments        | When                                                                 |
| ------------ | ---------------- | -------------------------------------------------------------------- |
| `var:<name>` | value, old value | That variable changed                                                |
| `vars`       | list of names    | One or more variables changed                                        |
| `rpc:<name>` | args, from       | Someone called it. `from` is the id of the player, 0 for the server  |
| `owner`      | new id, old id   | It belongs to another player now                                     |
| `spawn`      | —                | The server spawned it. For prefabs before `initialize`, so use that  |
| `despawn`    | —                | It is about to go away, or the game disconnected                     |
| `corrected`  | metres           | The server put a [predicted](prediction.md) character somewhere else |

### Variables

Variables are the state of an object, such as health, a team or whether a door is open. A player who
joins later gets them too. Values are anything that JSON can hold; a list or object is replaced as a
whole. They are sent about 20 times a second, and only the newest value of each arrives. Read `vars`
in `initialize`, and listen to `var:<name>` for changes.

### Calls

Calls are for what happens once, such as a shot or a wave. Players who join later do not get them.
They arrive in order, also with respect to variables. `args` is anything that JSON can hold.

| `to`                 | Who gets it                                           |
| -------------------- | ----------------------------------------------------- |
| `'server'` (default) | The behaviour of the object on the server             |
| `'all'`              | The scripts of the object in all games, also this one |
| `'others'`           | Those in all other games                              |
| `'owner'`            | Those in the game of its owner                        |

Only the owner of an object with authority **Owner** can call `'all'`, `'others'` and `'owner'`; the
server drops those of others. `app.network.call(name, args)` calls the game itself on the server, for
what is not about one object, such as a chat message.

Offline, `'all'` and `'owner'` call the scripts of this game, and `call` returns `false` for the rest. The rules of a
[script](scripts.md) are called offline too.

### Names of packages

The variables and calls of a package have its name in front: `inventory/slots`. So start none of your own with the name of a
package and a `/`. If the server has code of that package, only that code can set such variables and call games with such names,
whoever owns the object, and calls to the server only go there.

`entity.network.scope('inventory')` leaves the name out: `get('slots')`, `on('var:slots', …)`, `call('drop', args)`. The same is there
for the whole game with `app.network.scope('inventory')`. Packages do that in their own code, and the docs of the package say what
scripts use instead. See [Server code in a package](server-code.md#in-scripts).

### Input for the server

For a character with authority **Server**, the owner sends what it holds down, and the behaviour on
the server moves it. The player then sees the character react after the time a message takes to the
server and back. With a [Predicted Movement](prediction.md), it reacts at once, and that moves it instead of the behaviour.

```js
if (network.isOwner) network.sendInput({ x: right - left, z: back - forward });
```

Call it every frame. Only the newest input counts and older ones can get lost, so use `call` for what
happens once, such as a jump.

## Connecting

`this.app.network` in a script (`pc.app.network` in a classic script) is the connection of the game.
It is there before the first script starts, and does not connect by itself. The `setup` of a package can
use it too, if the package names `easel-net` in its `easel.dependencies`.

```js
try {
  await this.app.network.connect('ws://localhost:7777', { name: 'Ada', data: { color: 'red' } });
} catch (error) {
  console.warn(error.message); // such as "The game is full."
}
```

| Of `app.network`            | Meaning                                                                                                                                       |
| --------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `connect(address, options)` | Joins a server. Resolves when all its objects are there. Options: `name` (`"Player"`) and `data` (null), which the server and all players get |
| `host(options)`             | Starts a server on this computer and joins it ([Hosting in the game](#hosting-in-the-game))                                                   |
| `disconnect()`              | Leaves. Spawned prefabs go away. For the host, the server ends                                                                                |
| `playAlone(options)`        | Starts the [rules](scripts.md#playing-alone) anew without a server, for a player with this `name` and `data`                                  |
| `state`                     | `'offline'`, `'connecting'` or `'online'`. `isOnline` is true for the last                                                                    |
| `playerId`, `players`       | This player's id, and a `Map` of all players by id: `{ id, name, data }`                                                                      |
| `call(name, args)`          | Calls the game on the server                                                                                                                  |
| `scope(name)`               | The calls of a package that are not about one object ([Names of packages](#names-of-packages))                                                |
| `serverPackages`            | The names of the packages that have code on this server. Empty offline                                                                        |
| `find(id)`                  | The entity of a network id, or null                                                                                                           |
| `time`, `latency`           | The clock of the server in seconds, and the seconds that a message there and back takes                                                       |
| `interpolation`             | Seconds that objects of others are shown late. `null`, the default, is twice the send interval of the server                                  |
| `scene`                     | The scene that the server runs                                                                                                                |

Events of `app.network`: `connected`, `disconnected` (reason), `playerjoin` and `playerleave` (player),
`spawn` and `despawn` (entity), and `rpc:<name>` (args, from) for calls of the server to all games.

An address without `ws://` in front gets it. Without an address, `connect()` uses
`VITE_EASEL_SERVER` from a `.env` file of the project, or port 7777 of the computer that served the
page, which is right for Play and for phones that test the game. A page that was opened
with `https` can only connect to `wss://` addresses, as browsers demand.

The game loads its scene itself, as in single player. Load the scene that the server runs; objects
are matched by their `id` in the scene file, so both need the same version of it.

## The server

**File ▸ Add Multiplayer Server…** writes a Rust program to `server/` of the project. The AI of Easel
does the same with the tool `easel_net_add_server` of this package:

```text
server/
  Cargo.toml            The program
  Cargo.lock            The versions of the crates that it uses
  server.json           Settings
  src/main.rs           The code of this game
  crates/easel-net/     Packets, and how they travel
  crates/easel-net-server/   The program: players and their connections
  crates/easel-net-core/     The world: scenes, physics, objects, and the code that changes them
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

### Start Server

A project with a server has two joined buttons in the toolbar, right of Play. They are hidden in other
projects, and appear when the server is added.

- The **server** button (tooltip **Start Server**) builds and runs the server, like `cargo run` in
  `server/`. It is dimmed blue while Rust builds, which takes a few minutes the first time, and blue
  while the server runs. A notification says when games can connect, and on which port. Click it again
  (**Stop Server**) to stop the server, or the build.
- The **output** button (tooltip **Show Server Console**) opens the
  [**Server Console**](#server-console) panel, or brings it to the front.

### Server Console

A panel of the editor with the last 50,000 characters that Rust and the server printed, such as
errors in `src/main.rs` and its `println!`. It stays readable after the server stopped. It is not a
dialog: keep it open while you work. It is closed at first. The output button next to Play opens it
as a tab, and **Add Tab ▸ Server Console** on the right-click menu of a tab opens it on that bar.

It follows new output, unless you scrolled up. Select text and press `Ctrl+C` to copy it. There is
no search or filter. In a project without a server it says how to add one. If the server ended by itself,
the reason stands above the text, and in the **Console** of Easel.

It needs [Rust](https://rustup.rs), and on Windows also **Desktop development with C++** of the
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). If the server
cannot start or ends by itself, a notification says why.

The server runs the `scene` of `server.json`, not the one that is open, and reads the saved files,
unlike Play, which shows unsaved changes too. So save before you press Play.

**Play** restarts a server that you started, so it has the saved scenes and prefabs, `server.json`
and Rust code of now; you do not have to stop and start it yourself. That also goes for one that
ended by itself, for example because the code did not compile: fix it and press Play again. The Play
window opens at once, but its game starts only when the server is ready or has failed; meanwhile it
says "Waiting for the server to be built…", the **Play** button is busy, and the
[console](#server-output-in-the-play-window) shows what the server prints. **Start Without Waiting**
starts the game right away, while the server is still being built.
Because every Play restarts the server, games in windows that were open before are disconnected. For
two players in one match choose **2 instances**, or connect the earlier window
again. A server that you did not start, or stopped with **Stop Server**, stays off: Play never starts
one by itself.

It keeps running when Play windows close or the editor is reloaded, and stops when you open another
project, close Easel, or remove this package or turn it off. There is no menu item or shortcut. Command line options, `companion` and the
feature `steam` need a terminal.

### Server output in the Play window

In a project with a server, the console of each game is split in
two when open: the messages of the game on the left, and on the right what Rust and the server of the
editor print, such as `println!` in `src/main.rs`, compile errors and panics. A line above it says
**Server Console · running on port 7777**, **being built…**, **not running** or **stopped:** and why. It
follows new output, unless you scrolled up, and keeps the last 50,000 characters since the server was
started or restarted.

The **Server Console** button in the console's toolbar hides and shows that side; the choice is remembered
for each player. Filters, **Search** and **Clear** only apply to the messages of the game. If the
server ends by itself, the game also prints the reason as an error, so the collapsed console counts it.

Only the server that the editor runs shows there, not one of a terminal, of `host()` or on another
computer. Phones that test the game and finished builds do not show it.

### On the command line

In `server/`:

| Command                  | What it does                                             |
| ------------------------ | -------------------------------------------------------- |
| `cargo run`              | Runs a server until `Ctrl+C`                             |
| `cargo run -- companion` | Lets games on this computer [host](#hosting-in-the-game) |
| `cargo run -- --help`    | Shows all options                                        |
| `cargo build --release`  | Makes the finished program, `target/release/game-server` |

**Start Server** also gives `--package <name>=<folder>` for each package that the project links and that is on this computer, so that the
server finds the prefabs and meshes in its `assets/`, such as `__packages/inventory/assets/Item.prefab.json`. Do that too if you start the server
yourself and the scene uses such files. A finished build has them itself.

Other options are `--config <file>`, `--public <folder>`, `--scene <path>`, `--scripts <file>`, `--max-players <count>`,
`--listen <address>`, `--relay <name>` ([Steam](#steam)) and `--with-companion`, which also lets games on this computer
[host](#hosting-in-the-game). They come before what `server.json` says:

```json
{
  "public": "../public",
  "scene": "scenes/Main.scene.json",
  "playerPrefab": "prefabs/Player.prefab.json",
  "listen": "0.0.0.0:7777",
  "maxPlayers": 16,
  "sendRate": 20
}
```

| Field          | Default                    | Meaning                                                                                                                  |
| -------------- | -------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `public`       | `"../public"`              | Folder with scenes and prefabs, relative to `server.json`. A finished build works too                                    |
| `scripts`      | `"scripts.js"`             | What Easel made of the [scripts with rules](scripts.md), relative to `server.json`. Without that file, nothing runs them |
| `scene`        | `"scenes/Main.scene.json"` | The scene to run, below that folder                                                                                      |
| `playerPrefab` | `null`                     | What every player gets when they join, below that folder. `null` for nothing                                             |
| `listen`       | `"0.0.0.0:7777"`           | Address and port. `127.0.0.1:7777` only lets this computer in                                                            |
| `maxPlayers`   | `16`                       | Further players are told "The game is full."                                                                             |
| `lateInputs`   | `0.3`                      | Seconds that the server takes [late inputs](prediction.md#late-and-lost-inputs) of predicted characters, from 0 to 1     |
| `packages`     | `{}`                       | Folders of packages by their names, relative to `server.json`, like `--package`: `{ "inventory": "../../inventory" }`    |
| `sendRate`     | `20`                       | How often changes are sent, in times per second, up to 60                                                                |
| `steamApp`     | `480`                      | The number of the game on [Steam](#steam). 480 is for tests                                                              |

Other fields are an error. `server.json` is looked for in the current folder, then next to the program.

`Cargo.lock` has the exact versions of all crates that the server uses. A new server comes with those that were tested together, and
an older one got its own from the first build. Commit it, so that everyone builds the same server, and a new version of a crate somewhere
else cannot break yours. `target/` is not for version control.

### What the server simulates

It reads the scene and prefabs once, when it starts or first spawns them, and runs 60 ticks a second:

- Networked objects with authority **Server**, or without an owner, are simulated with their
  Collider, Rigidbody, Joint and Character Controller. One with a [Predicted Movement](prediction.md) goes where that says.
- Objects that a player moves are where the game of that player says, and push others.
- Colliders of all other objects are obstacles that stay where they are. A Dynamic Rigidbody or
  Character Controller without a Network Object is left out, because each game simulates its own.
- Everything else in the files, such as scripts, lights and sounds, is for the games only.

Players start at the objects with the tag `spawn-point` in turn, turned like them, or at the origin.

### Server code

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
| `tick(world, dt)`              | 60 times a second, before physics                                                |
| `accept(world, name, data)`    | Someone wants to join. An error keeps them out, and is what `connect` fails with |
| `joined(world, player)`        | A player is in. By default this spawns their `playerPrefab`                      |
| `left(world, player)`          | A player is about to go, along with the prefabs they own                         |
| `rpc(world, from, name, args)` | A script called `app.network.call(name, args)`                                   |

| `Behaviour`                                        | When                                                                     |
| -------------------------------------------------- | ------------------------------------------------------------------------ |
| `spawned(world, id)`                               | The object was spawned, or the server started with it in the scene       |
| `tick(world, id, dt)`                              | 60 times a second, before physics                                        |
| `rpc(world, id, from, name, args)`                 | A script called `entity.network.call(name, args)`                        |
| `touched(…, id, other, is_trigger)`, `released(…)` | Its collider began or stopped to touch another. `other` is 0 for scenery |
| `owner_changed(world, id, old)`                    | It belongs to someone else                                               |
| `despawned(world, id)`                             | It is gone                                                               |

`released` also runs when `other` was despawned. `world.exists(other)` is false then. What `spawned` sets with
`set_var` is there in games from the start. `raycast` finds what was just spawned too, and otherwise uses where
objects were in the last step.

**Any player can call any object**, with any `args`, so compare `from` with `world.owner(id)` and check
what arrives. The same is true for `rpc` of the game.

**The owner of an object with authority Owner can set its variables**, also those that the server set. If the player above has
that authority, a modified game can give itself `health` again. To prevent that, keep the number in a field of the behaviour,
such as `health: i64` in `Player`, decide with that, and only use `set_var` to show it to the games. Variables that
[server code of a package](server-code.md#names) sets are safe, and so are those of objects with authority **Server**.

| `World`                                                                                           | What it does                                                                                                    |
| ------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `spawn(Spawn::new(prefab).at(position).facing(rotation).owned_by(player).var(name, value))`       | Creates a prefab in all games. Only the prefab is needed. Gives the `ObjectId` or an error                      |
| `spawn_player(player)`, `next_spawn_point()`                                                      | Creates the `playerPrefab`; the `name`, `position` and `rotation` of the next object with the tag `spawn-point` |
| `despawn(id)`, `exists(id)`                                                                       | Removes an object; whether it is there                                                                          |
| `objects()`, `objects_of(player)`, `find(name)`, `name(id)`, `prefab(id)`, `behaviour(id)`        | Finds objects, and says what they are                                                                           |
| `scene_object(scene_id)`                                                                          | The object with this `id` in the scene file, or none if it is gone or not networked                             |
| `component(id, "inventory:container")`                                                            | The fields of a component that a package adds, as they were saved, or none                                      |
| `owner(id)`, `set_owner(id, player)`                                                              | Who it belongs to. 0 is nobody                                                                                  |
| `var(id, name)`, `set_var(id, name, value)`                                                       | [Variables](#variables). The server can set them whatever the authority is                                      |
| `call(id, name, args)`, `call_owner(…)`                                                           | Calls the scripts of an object in all games, or in that of its owner                                            |
| `broadcast(name, args)`, `tell(player, name, args)`                                               | Calls `app.network.on('rpc:<name>')` in all games, or in one                                                    |
| `input(id)`                                                                                       | What its owner gave [`sendInput`](#input-for-the-server), or null. Null for a predicted character               |
| `movement_state::<State>(id)`, `set_movement_state(id, &state)`                                   | The state of a [predicted](prediction.md#on-the-server) character                                               |
| `position(id)`, `rotation(id)`, `scale(id)`, `set_position(…)`, `set_rotation(…)`, `set_scale(…)` | Where it is in the world, as `[x, y, z]` and a quaternion `[x, y, z, w]`                                        |
| `teleport(id, position, rotation)`                                                                | Puts it somewhere at once, also what a player moves                                                             |
| `velocity(id)`, `set_velocity(…)`, `apply_impulse(…)`                                             | For a Dynamic Rigidbody                                                                                         |
| `move_character(id, delta)`, `jump(id, speed)`, `is_grounded(id)`                                 | For a Character Controller, like in scripts (page `physics`)                                                    |
| `raycast(origin, direction, max_distance, exclude)`                                               | The nearest thing hit: `object` (0 for scenery), `distance`, `point`, `normal`                                  |
| `players()`, `player(id)`, `kick(player, reason)`                                                 | Players with `id`, `name` and `data`                                                                            |
| `time()`, `scene()`                                                                               | Seconds since the server started, and the path of the scene                                                     |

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

### A dedicated server

**Build Game** in the editor makes the finished server together with the game, in a folder of its own,
`build/server` by default. If the project has a server, the window has a switch and a **Destination** for
it, **Multiplayer server**. Turn the switch off to build only the game, for example because the server did not
change. The game still has the prefabs that only the server names, in `server/*.json`, `server/src/` or the code of
packages. A mistake in those files is only a warning then. With the switch on, the `scene` of `server/server.json` has to be one of the checked scenes. That folder is all it needs, without a graphics
card, Rust, Node.js or the PlayCanvas engine:

```text
game-server.exe         The program for Windows
game-server             The program for Linux
server.json             That of server/, with "public": "public"
public/                 The scenes, prefabs and collider meshes of the built game
easel-build.json        So that Easel may build into it again. The server does not need it
```

Copy the folder to where the server should run and start the program in it. Change `listen` and the
like in `server/server.json` of the project, or with options: each build replaces the folder. Build the
game and the server together, as both need the same version of the scenes, and give `connect()` the
address of the server, or set `VITE_EASEL_SERVER` in `.env` of the project before building:

```sh
VITE_EASEL_SERVER=wss://play.example.com
```

One build makes a program for Windows and one for Linux, so the same folder runs on both. On Linux,
make it executable after copying (`chmod +x game-server`), then run `./game-server`. The programs for
other systems than that of the building computer are for x86-64 (Intel and AMD), not ARM.

| Built on | Files                                                                   | What the other systems need                                                          |
| -------- | ----------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Windows  | `game-server.exe`, `game-server` (Linux)                                | Nothing to install by hand: Easel runs `rustup target add x86_64-unknown-linux-musl` |
| Linux    | `game-server`, `game-server.exe` (Windows)                              | mingw-w64; Easel runs `rustup target add x86_64-pc-windows-gnu`                      |
| macOS    | `game-server-macos`, `game-server` (Linux), `game-server.exe` (Windows) | mingw-w64 for Windows; the Rust targets are added as above                           |

The Linux program built on Windows or macOS is statically linked, so it runs on any distribution. If
a program for another system cannot be built, the build still finishes with the others and the window
says why. A C library that a crate of your own compiles needs a C cross compiler, which Easel does not
set up. For a server with the feature [`steam`](#steam), run `cargo build --release --features steam`
in `server/` on the system it is for, and put `target/release/game-server` in place of the program.

Only `*.scene.json`, `*.prefab.json` and the `*.mesh.glb` files of Convex Hull and Triangle Mesh
colliders are read. Start one program with its own `--listen` port for each match.

The server speaks `ws://`. A page that was opened with `https` needs `wss://`, so put a proxy with a
certificate in front, for example Caddy with `play.example.com { reverse_proxy 127.0.0.1:7777 }`,
and connect to `wss://play.example.com`.

### Hosting in the game

A browser cannot take connections, so a small program next to the game does it: the server with the
argument `companion`. It waits on this computer, port 7770, and `host()` asks it to run a server:

```js
const { invites } = await this.app.network.host({ name: 'Ada', lan: true });
// invites: ['ws://192.168.1.5:7777'], which others give network.connect()
```

| Option         | Default          | Meaning                                                                                                                          |
| -------------- | ---------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `name`, `data` | As for `connect` | Who the host is                                                                                                                  |
| `lan`          | `false`          | Whether others can join over the network, at the `listen` address of `server.json`, or on another port if something has that one |
| `relay`        | `null`           | A relay over which others can join, such as `'steam'` ([Steam](#steam))                                                          |
| `scene`        | `server.json`    | The scene to run                                                                                                                 |
| `maxPlayers`   | `server.json`    | How many can join, with the host                                                                                                 |

The server ends when the host disconnects or closes the game. It is the same server as a dedicated
one, in a program of its own, so the game keeps its frame rate. `app.network.isHost` is true for the
host. To test it, run `cargo run -- companion` in `server/`.

A game that people download, for example with Electron, brings the program along and starts it:

```js
// main process of Electron. The folder has game-server, server.json and public/.
const { spawn } = require('node:child_process');
spawn(path.join(folder, 'game-server'), ['companion', '--exit-with-parent'], {
  cwd: folder,
  stdio: ['pipe', 'ignore', 'ignore'], // it ends when the pipe closes, so with the game
});
```

Only pages of this computer can ask it to host: `http://localhost`, `http://127.0.0.1` and `file://`.
Add `--allow-origin https://example.com` for others. `--port` changes the port, and then
`app.network.companion = 'ws://127.0.0.1:<port>'` has to say so in the game.

### Steam

Most players cannot be reached from the internet, because of their router. The relay servers of Steam
pass packets on between them, and hide their IP addresses. The host's computer runs the server, as
above, and nothing else in the scenes, scripts or server code changes:

```js
const { invites } = await this.app.network.host({ name: 'Ada', relay: 'steam' });
// invites: ['steam://76561197960287930'], with the Steam ID of the host

await this.app.network.connect('steam://76561197960287930', { name: 'Bob' });
```

`lan` and `relay` can be used at once, and `invites` then has both addresses. `connect` works with
either. For it to work:

1. Build the server with the feature `steam`: `cargo run --features steam -- companion`, or
   `cargo build --release --features steam`.
2. Set `"steamApp"` in `server/server.json` to the number of the game on Steam. 480 is for tests: every account has it, and
   friends see that you play Spacewar. A `main.rs` without Steam needs `.relay("steam", |config| easel_net_steam::Steam::start(config.steam_app))`
   on the `App`, and `Cargo.toml` the feature and dependency of a new server.
3. The companion runs on the computers of **all** players, also of those who only join, because a page
   cannot talk to Steam. `connect` with a `steam://` address goes through it.
4. Steam runs there too, signed in with an account that owns the game.
5. Next to the finished program goes the library of Steam, `steam_api64.dll`, `libsteam_api.so` or
   `libsteam_api.dylib`. The program does not start without it. Cargo puts it in a folder `out`
   somewhere below `target/release/build/`, in what starts with `steamworks-sys`. `cargo run` finds
   it by itself.

Two games on one computer cannot test it: Steam does not connect an account to itself. Use two
computers with two accounts.

| `host` or `connect` fails with                                    | What to do                                                                               |
| ----------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| `Steam is not available: …`                                       | Start Steam and sign in. Do not run only one of Steam and the companion as administrator |
| `The companion does not run on this computer, which hosts games.` | Start the companion, also on the computer of a player who only joins                     |
| `This is your own game. …`                                        | Both sides use the same Steam account                                                    |
| `The host could not be reached over Steam.`                       | Check the address, and that the host still hosts. Then try again                         |

While someone hosts, their friends can choose **Join Game** in the friends list of Steam. That starts
their game with `--connect steam://…` on the command line, which the program around the page has to
give to `network.connect()`.

`cargo run --features steam -- --relay steam` lets players join a server without a host in the game,
under the account that is signed in to Steam there. Dedicated servers of the Steam server list,
which need no account, lobbies and matchmaking are not possible yet, and neither is **Join Game** for
a game that already runs.

### How much it can do

Every player gets every networked object, wherever it is. These numbers are from one test on a fast desktop processor, with 50 bots
and about 4,000 networked objects on a flat map, most of them at rest:

- Each player gets about **300 kB a second**. A player who joins gets about 1 MB at once.
- The server needs less than half of its time. But all objects at rest are sent again once a second in the same tick, which then takes about
  70 ms instead of 17, and each player who joins stops the game for about 100 ms. Players can see both as a short stutter.
- **Over Steam**, a player who joins a game with more than about **2,000** networked objects can miss some of them: Steam refuses more than 512 kB that
  wait to be sent, and the server does not send them again.

What the game costs in a browser with so many objects was not measured. So only give a Network Object to what changes and what all have to see the
same: scenery needs none, and a Collider without one is an obstacle on the server too.

### Extending it

- **A new kind of object** is a new `Behaviour`, added with `.behaviour("name", …)`.
- **Something for many games** is a package of its own, which [brings its server code](server-code.md) into each game.
- **A new action** needs no new message: use calls and variables.
- **Another way to connect** implements `ServerTransport` and `ClientTransport` of
  `easel_net::transport`: a few functions that send and receive bytes. A `Relay` makes them. Add it
  with `.relay("epic", || …)`, and `host({ relay: 'epic' })` and `connect('epic://…')` work.
  `crates/easel-net-steam` is an example.
- **A new message** is a variant in `crates/easel-net/src/message.rs`, handled in `simulation.rs` of `easel-net-core`
  and in `index.js` of the package. Updates replace these files, so rather avoid it.
- **Bots and tests** use `easel_net_client::Client`. `crates/easel-net-server/tests/server.rs` runs
  whole games with `easel_net::memory`, without a network.

### What is not possible yet

- Calls are not checked against where things were when a player saw them.
- Only characters, lifts and doors can be [predicted](prediction.md#what-is-not-possible-yet).
- A server runs one scene. It cannot change scenes, except by starting another server.
- Every player gets everything, also what is far away or hidden from them.
- Clients cannot spawn objects. Call the server, which decides.
- Networked objects cannot be children of others in spawned prefabs, and a parent of a networked
  object in a scene does not move it.
- Convex Hull and Triangle Mesh colliders of a built-in Torus: the server cannot make them. Those of a built-in Sphere and Cone have a
  few more sides on the server, 20 instead of 16 and 18. Colliders of children turned inside of unevenly scaled parents differ too.
- Variables that only one player gets. Packages and the game cannot hide anything from the others.
- The server uses exactly version 0.30.1 of the `rapier3d` crate, and games a newer release of the same engine for
  JavaScript. Both obey the same settings, but do not simulate bit by bit alike, which does not matter
  as only one of them simulates each object. Predicted characters use the crate on both sides.
- Transports other than WebSocket and Steam, such as WebTransport or WebRTC. You can [write one](#extending-it).

## Older projects

Multiplayer was a part of Easel before it was a package. When Easel opens a project from then, it offers
to import this package and to update the files in `src/easel/`, which give the game its packages. Nothing
else changes:

- Scenes and prefabs keep the component `network-object` with the same fields.
- Scripts keep `app.network` and `entity.network`. Imports from `src/easel/network.js` still work, as
  that file passes on what this package exports. In new code, import from `easel-net`.
- A game with its own startup code does not have to call `initNetwork(app)` anymore. The call does no
  harm: it returns `app.network`.
- The server stays as it is, with `src/`, `server.json` and `crates/`. **File ▸ Add Multiplayer Server…**
  replaces the files in `crates/` by those of the package.

Without the package, **Play** has no `app.network`.
