# Multiplayer

This page belongs to the package **Multiplayer** of [Easel](https://github.com/IgnasRazanskas/easel-editor),
which code imports as `easel-net`. Everything below needs that package in the project: import it in the
**Package Manager** of Easel. Pages of Easel's own docs are named here without a link, such as `physics`.

A multiplayer game has one server and any number of games that connect to it. The server is a
finished program that comes with this package: it runs no PlayCanvas and needs no graphics card. It keeps the list of players,
runs the rules in the scripts of the game, simulates physics with Rapier and tells every game what changed. The
games show that, and send what their player does. Nothing has to be installed or compiled for it, and nobody has to start it: Easel does.

Four things make a game multiplayer:

1. Objects that all players share get a [Network Object](#network-object) component.
2. What decides something for everyone, such as who gets a chair, is a **rule** in a normal script. The same rules also work in
   games that are played alone: see [Scripts with rules](scripts.md).
3. **File ▸ Add Multiplayer Server…** adds the settings of [the server](#the-server) to the project.
4. A menu or script calls [`app.network.connect()`](#connecting) or [`host()`](#hosting-in-the-game).

A character can react at once and still be decided by the server: see [Predicted movement](prediction.md).

Other packages can build on this one and bring [rules](scripts.md#in-a-package) with them, such as an inventory. Those who want to
write a part of the server in Rust can do that: see [A server in Rust](rust-server.md). Most games do not need it.

A game that is not connected runs as if there was no network, and simulates everything itself. The
same scenes and scripts work in all ways to play together:

| Way              | Where the server runs                                                 | Players use                                                    |
| ---------------- | --------------------------------------------------------------------- | -------------------------------------------------------------- |
| Dedicated server | On any computer, without graphics ([more](#a-dedicated-server))       | `connect('wss://example.com')`                                 |
| Host             | In the background of one player's game ([more](#hosting-in-the-game)) | `host()`, and `connect()` to join                              |
| Host over Steam  | The same, and players reach it over Steam's relays ([more](#steam))   | `host({ relay: 'steam' })`, and `connect('steam://…')` to join |
| Play in Easel    | In the background of the editor ([more](#play-and-the-server))        | `connect('ws://localhost:7777')`                               |

## Quick start

1. Make a prefab `prefabs/Player.prefab.json` whose root has a Collider, a Character Controller, a
   Network Object with authority **Owner**, and a script that moves it as [below](#in-scripts).
2. Give an object of the scene the tag `spawn-point` where players should start.
3. Put a script like this on an empty object of the scene, next to a Network Object component. It gives everyone who joins a character:

   ```ts
   // src/scripts/referee.ts
   import { NetworkScript } from 'easel-net';
   import type { Entity } from 'playcanvas';

   export class Referee extends NetworkScript {
     static scriptName = 'referee';

     /** @attribute */
     playerPrefab: Entity | null = null; // set it to Player.prefab.json

     playerJoined(player: { id: number; name: string }) {
       const at = this.app.network.nextSpawnPoint();
       this.app.network.spawn(this.playerPrefab!, { at, owner: player });
     }
   }
   ```

4. Save the scene and press **Play**. The game is played alone, without a server.
5. For more players, choose **File ▸ Add Multiplayer Server…**, call `this.app.network.connect()` in `initialize` of a script of the scene, save, and
   press **Play** with two players (**2 instances** beside Play). Easel starts the server with it. Save your changes first, as the server reads the saved files.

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
| Behaviour (`behaviour`)         | `""`       | Name of the [Rust code](rust-server.md#the-code) that the server runs for the object. Empty for none, and for [rules in scripts](scripts.md)                                                                                                                                    |
| Predicted Movement (`movement`) | `""`       | Name of the [movement](prediction.md) that the server and the game of its owner both run, such as `easel-net/walk`, or of the path of a lift or door. Needs authority **Server**. Empty for none, and for a script with [`predictedUpdate`](prediction.md#movement-of-your-own) |
| Sync Position (`syncPosition`)  | `true`     | Whether its position is sent                                                                                                                                                                                                                                                    |
| Sync Rotation (`syncRotation`)  | `true`     | Whether its rotation is sent                                                                                                                                                                                                                                                    |
| Sync Scale (`syncScale`)        | `false`    | Whether its scale is sent. Colliders keep the size they had at first                                                                                                                                                                                                            |
| View Distance (`viewDistance`)  | `0`        | Up to how many metres from it players hear of it, if the game only sends [what is near](#only-what-is-near). `0` is the distance of the game, and `-1` everywhere                                                                                                               |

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
| `isFar`                        | Whether it is [too far away](#only-what-is-near) from this player to hear of it                                                                           |
| `isNew`                        | Whether it was created just now. False if it was there before: when this player joined, or came near it. For effects such as a flash                      |
| `isSpawned`                    | Whether the server knows it, and tells this game about it                                                                                                 |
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

| Event        | Arguments        | When                                                                                                               |
| ------------ | ---------------- | ------------------------------------------------------------------------------------------------------------------ |
| `var:<name>` | value, old value | That variable changed                                                                                              |
| `vars`       | list of names    | One or more variables changed                                                                                      |
| `rpc:<name>` | args, from       | Someone called it. `from` is the id of the player, 0 for the server                                                |
| `owner`      | new id, old id   | It belongs to another player now                                                                                   |
| `spawn`      | —                | The server or a [rule](scripts.md) created it, or it came near again. For prefabs before `initialize`, so use that |
| `far`        | —                | It is [too far away](#only-what-is-near) now. It is still in the game                                              |
| `despawn`    | —                | It is about to go away, because it is destroyed, or the game disconnected                                          |
| `corrected`  | metres           | The server put a [predicted](prediction.md) character somewhere else                                               |

### Variables

Variables are the state of an object, such as health, a team or whether a door is open. A player who
joins later gets them too. Values are anything that JSON can hold. `set` takes a whole list or object, also
if only one item in it is another one. They are sent about 20 times a second, and only the newest value of
each arrives. The server only sends what changed inside of a list or object, unless all of it is as short.
The game of an owner always sends all of it. Read `vars` in `initialize`, and listen to `var:<name>` for
changes: it always gives the whole value.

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

| Of `app.network`            | Meaning                                                                                                                                                                                                                                            |
| --------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `connect(address, options)` | Joins a server. Loads [its scene](#the-scene) if needed, and resolves when all its objects are there. If the game is on this server already, nothing changes. Options: `name` (`"Player"`) and `data` (null), which the server and all players get |
| `host(options)`             | Starts a server on this computer and joins it ([Hosting in the game](#hosting-in-the-game))                                                                                                                                                        |
| `disconnect()`              | Leaves. Spawned prefabs go away. For the host, the server ends                                                                                                                                                                                     |
| `playAlone(options)`        | Starts the [rules](scripts.md#playing-alone) anew without a server, for a player with this `name` and `data`                                                                                                                                       |
| `state`                     | `'offline'`, `'connecting'` or `'online'`. `isOnline` is true for the last                                                                                                                                                                         |
| `playerId`, `players`       | This player's id, and a `Map` of all players by id: `{ id, name, data }`, also of those whose games still load the scene                                                                                                                           |
| `call(name, args)`          | Calls the game on the server                                                                                                                                                                                                                       |
| `scope(name)`               | The calls of a package that are not about one object ([Names of packages](#names-of-packages))                                                                                                                                                     |
| `serverPackages`            | The names of the packages that have code on this server. Empty offline                                                                                                                                                                             |
| `find(id)`                  | The entity of a network id, or null                                                                                                                                                                                                                |
| `time`, `latency`           | The clock of the server in seconds since its scene started, and the seconds that a message there and back takes                                                                                                                                    |
| `tickRate`                  | Steps in a second, 60 or 30: those of the server while connected, else those of the Game Settings ([Tick rate](#tick-rate))                                                                                                                        |
| `interpolation`             | Seconds that objects of others are shown late. `null`, the default, is twice the send interval of the server                                                                                                                                       |
| `isLoading`                 | Whether the scene of the server is on its way                                                                                                                                                                                                      |
| `scene`                     | The path of the scene that the server runs, or the rules of a game that is played alone. Null otherwise                                                                                                                                            |

Events of `app.network`: `connected`, `disconnected` (reason), `playerjoin` and `playerleave` (player),
`scenechange` and `sceneready` (path of [the scene](#the-scene)), `spawn`, `far` and `despawn` (entity), and `rpc:<name>` (args, from) for calls of the server to all games.

An address without `ws://` in front gets it. Without an address, `connect()` uses
`VITE_EASEL_SERVER` from a `.env` file of the project, or port 7777 of the computer that served the
page, which is right for Play and for phones that test the game. A page that was opened
with `https` can only connect to `wss://` addresses, as browsers demand.

### The scene

`connect()` and `host()` take the game to the scene of the server. If that is there already, it stays. Otherwise the game loads it, and the
scenes that were there go away, such as that of a menu. So a menu only calls `connect()`, and does not load anything itself. If the game calls
`loadScene(app, path)` of `src/easel/load-scene.js` for the scene of the server, it gets the one that is there or on its way, and not a second one.

When rules go to [another scene](scripts.md#another-scene), all games follow by themselves. The player stays connected, with the same `playerId` and `players`,
and `state` stays `'online'`:

1. `scenechange` fires with the path. The old scene is still there, but the server does not hear what its scripts say anymore.
2. `despawn` fires for the networked objects, the loading screen shows, and `isLoading` is true. Once the file of the new scene is there, the old one is
   destroyed with everything in it. What scripts added directly below `app.root` stays.
3. The objects of the new scene get what the server knows of them, and its scripts start. What the server calls meanwhile comes after that.
4. The loading screen hides, and `sceneready` fires. A game that is played alone has the same events.

```js
initialize() {
  this.app.network.on('scenechange', this.saveSettings, this);
  // A script goes with its scene, but what it listens to at app.network does not go by itself.
  this.on('destroy', () => this.app.network.off('scenechange', this.saveSettings, this));
}
```

- A script of the scene does not need `sceneready`: when its `initialize` runs, all of the scene is there. It is for what stays, such as the
  [`setup`](https://github.com/IgnasRazanskas/easel-editor/blob/master/docs/packages.md) of a package.
- `connect()` or `host()` in `initialize` runs each time that rules come back to that scene. The first gives the same connection if the address is the same, and the
  second the same server if the options other than `name` and `data` are. To join again as somebody else, call `disconnect()` first.
- The loading screen is the one of the game, `src/ui/screens/Loading.vue`, which can look different for a new scene. See **A new scene** on the page `ui` of the docs of Easel.
- If the file cannot be loaded, the game tries it again after half a second and after two more. Then `connect()` fails, or `disconnected` fires, and the
  game stays in the scene where it was, without a server.
- If the connection is lost on the way, the game also stays where it was. If the old scene is gone already, it goes on to the new one and is there without
  a server. To show a menu instead, listen to `disconnected` in something that stays, and load the scene of the menu there. `loadScene` does not remove
  the scene that is there, so destroy its root too.
- If the server goes elsewhere while a game still loads, the game only goes to the last scene.

Objects are matched by their `id` in the scene file, so the game and the server need the same version of it.

## The server

**File ▸ Add Multiplayer Server…** writes one file, `server/server.json`, with the [settings](#settings) of the server. The AI of Easel
does the same with the tool `easel_net_add_server` of this package. A project with this file has a server: Play starts it, and
**Build Game** makes a folder with it. Without the file, the game can only be played alone, or join a server somewhere else.

The program itself comes with this package, for Windows and Linux on x86-64 processors (Intel and AMD). Easel downloads it when it is first
needed, about 18 MB for each system, and keeps it for all projects. After that it works without internet. There is none for macOS yet: there the menu item adds
[a server in Rust](rust-server.md), which is compiled on the computer. Choosing the menu item again offers that on every system.

What the server does in a game is in the [rules of its scripts](scripts.md).

### Play and the server

If no server runs, **Play** starts one before the game, with the saved scenes and prefabs, `server.json` and scripts of now. That takes about a second. It
stops when the last game is closed. If a server runs already, Play leaves it alone, and the new game joins the others on it. The Play window opens at once, and says what it waits for. **Start Without Waiting** starts the game right away. If the server cannot start, a notification and the
[console](#server-output-in-the-play-window) say why, and the game starts without it.

- The server runs the `scene` of `server.json`, not the one that is open, and reads the saved files, unlike Play, which shows unsaved changes
  too. So save before you press Play.
- A game that calls `connect()` without an address finds it. [`host()`](#hosting-in-the-game) works too.
- **Test on Phone** does not start the server. Click **Start Server** or press Play first, and the game on the phone finds it as well.
- **Who started the server decides when it stops.** One that Play or Play in Editor started stops with the last of these games. One that you started with **Start Server** runs until you click
  **Stop Server**, open another project or close Easel, however many games you open and close.
- For more players, press Play again, or choose **2 instances**.
- A server keeps the scenes, prefabs, `server.json` and scripts from when it started. For changed ones, close all games and press Play again. If you started it yourself, click **Stop
  Server** and then **Start Server**, which disconnects everyone. When Play leaves a server alone, a notification reminds of that.
- **Start Server with Play**, in the menu of the arrow (**▾**) beside Play, is on by default. While it is off, Play never starts a server: click **Start Server** yourself, or games
  that call `connect()` find none. Easel remembers it for you and this project. It is only there in projects with a server, and in versions of Easel with `easel.apiVersion` 7 or more; in older
  ones Play always starts the server. Clicking **Stop Server** does not change it, so the next Play starts a server again.
- Phones and finished builds do not count as open games. A server that Play started stops with the last game on the computer, also if they still play. Start it yourself for those.
- Windows can ask once whether the server may use the network. Only games on other computers and phones need that.

A project with a server has two joined buttons in the toolbar, right of Play:

- The **server** button (tooltip **Start Server** or **Stop Server**) is blue while the server runs, and stops also one that Play started. Its tooltip says until when the server
  runs.
- The **output** button (tooltip **Show Server Console**) opens the [**Server Console**](#server-console) panel, or brings it to the front.

### Server Console

A panel of the editor with the last 50,000 characters that the server printed: who joined, `console.log` of rules, and mistakes in them with
the file and line. It stays readable after the server stopped. It is not a
dialog: keep it open while you work. It is closed at first. The output button next to Play opens it
as a tab, and **Add Tab ▸ Server Console** on the right-click menu of a tab opens it on that bar.

It follows new output, unless you scrolled up. Select text and press `Ctrl+C` to copy it. There is
no search or filter. In a project without a server it says how to add one. Errors are red, and the place of a
script in them, such as `src/scripts/chair.ts:32:31`, opens that line. The last error, or the reason why the server ended by
itself, stands above the text and in the **Console** of Easel until the server starts again. Games in Play windows print it too.

### Server output in the Play window

In a project with a server, the console of each game is split in
two when open: the messages of the game on the left, and on the right what the server of the
editor prints. A line above it says
**Server Console · running on port 7777**, **starting…**, **being downloaded… 40%**, **not running** or **stopped:** and why. It
follows new output, unless you scrolled up, and keeps the last 50,000 characters since the server was
started or restarted.

The **Server Console** button in the console's toolbar hides and shows that side; the choice is remembered
for each player. Filters, **Search** and **Clear** only apply to the messages of the game. If the
server ends by itself, the game also prints the reason as an error, so the collapsed console counts it.

Only the server that the editor runs shows there, not one of a terminal or on another
computer. Phones that test the game and finished builds do not show it.

### Settings

`server/server.json`:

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

| Field          | Default                    | Meaning                                                                                                                    |
| -------------- | -------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `public`       | `"../public"`              | Folder with scenes and prefabs, relative to `server.json`. A finished build works too                                      |
| `scripts`      | `"scripts.js"`             | What Easel made of the [scripts with rules](scripts.md), relative to `server.json`. Without that file, nothing runs them   |
| `scene`        | `"scenes/Main.scene.json"` | The scene to start with, below that folder. Rules can go to [others](scripts.md#another-scene)                             |
| `playerPrefab` | `null`                     | What every player gets when they join, below that folder. `null` for nothing                                               |
| `listen`       | `"0.0.0.0:7777"`           | Address and port. `127.0.0.1:7777` only lets this computer in                                                              |
| `maxPlayers`   | `16`                       | Further players are told "The game is full."                                                                               |
| `lateInputs`   | `0.3`                      | Seconds that the server takes [late inputs](prediction.md#late-and-lost-inputs) of predicted characters, from 0 to 1       |
| `playAlone`    | `true`                     | Whether a build of the game can be played [without a server](scripts.md#a-game-without-single-player)                      |
| `packages`     | `{}`                       | Folders of packages by their names, relative to `server.json`, like `--package`: `{ "inventory": "../../inventory" }`      |
| `sendRate`     | `20`                       | How often changes are sent, in times per second, up to the [tick rate](#tick-rate)                                         |
| `precision`    | `0.0005`                   | How exactly positions are sent, in metres. See [tiny and huge worlds](#tiny-and-huge-worlds)                               |
| `viewDistance` | `0`                        | Players only hear of objects up to this many metres from them. `0` is for all. See [only what is near](#only-what-is-near) |
| `steamApp`     | `480`                      | The number of the game on [Steam](#steam). 480 is for tests                                                                |

Other fields are an error. `server.json` is looked for in the current folder, then next to the program.

#### Tick rate

The server takes as many steps in a second as the game: **File ▸ Game Settings… ▸ Physics ▸ Tick rate**, which is `tickRate` in `public/game-settings.json`
(page `game-settings`). It is 60 if nothing says otherwise, or 30. There is no field for it in `server.json`, so that all of a game has one rate. The server
reads it from its `public` folder once, when it starts: start it again after a change.

It is the rate of physics, of `serverUpdate` and `predictedUpdate` in [scripts](scripts.md), and of the code in Rust. **Everyone in a match has that of the server**:
a game takes it over when it connects or hosts, and has its own again after that. `app.network.tickRate` says which one it is. Someone who plays alone has that
of the Game Settings. `update` still runs in every frame, and what moves is drawn between two steps, so it looks as smooth with 30 on every screen. Turn the
camera in `update`.

- **30 needs half as many steps** of physics, rules and characters, so one computer has room for more players or objects. It suits a game without fast
  movement, such as a board game or a farm.
- **A player waits a bit longer** for what others do, by up to 1/60 of a second more. The own character with a [Predicted Movement](prediction.md)
  still reacts at once.
- **Fast things go through thin walls more easily**, because they are only looked at 30 times a second: a ball with 30 m/s goes 1 m in each step. Make walls thicker,
  turn on **Continuous Detection (CCD)** of the Rigidbody, or use `raycast` for shots.

`sendRate` is something else: how often games hear of changes. It can be lower than the tick rate, but not higher, as nothing changes between two steps. The server
then says so and takes the tick rate. With 30 steps, the usual 20 are sent after one step and then after two, in turn. With `"sendRate": 15` or `30` the
time between them is always the same.

#### Tiny and huge worlds

Games hear positions in steps of half a millimetre, and rotations to a hundredth of a degree. That suits worlds in which people are about 2 m tall,
of any size: places further than 500 m from the middle only take a little more data. Set `precision` in `server.json` to other steps, in metres:

- **Tiny things**, such as a game on a table with figures of 2 cm: `"precision": 0.00001`. In steps of half a millimetre, they would move in jerks.
- **Huge things**, such as spaceships of 100 m that nobody sees from close up: `"precision": 0.01`, which takes less data.

The server takes the next smaller power of two, so `0.0005` is 1/2048. Only what is sent is rounded: rules and physics go on with the exact numbers.

### Only what is near

Every player gets every networked object, wherever it is. For a big world with many objects or players, set a distance in `server.json`, in metres:

```json
{
  "scene": "scenes/Main.scene.json",
  "playerPrefab": "prefabs/Player.prefab.json",
  "viewDistance": 150
}
```

Each game then only gets what is near its player: spawns, movement, variables and calls. In the [test below](#how-much-it-can-do), that was 5 kB a
second in place of 67. Rules and physics on the server still have everything, and scripts need no change to run. Alone, nothing is far away.

- **From where**: the first object that belongs to the player, one of the `playerPrefab` before others. If a player has none anymore, it is where the last one
  was. Before the first one, only what is known everywhere is near. Rules can say another place, such as for a spectator or a camera from above:
  [`network.setView(player, entity)`](scripts.md#what-rules-can-use), or [`set_view`](rust-server.md) in Rust.
- **How far**: the straight line to the middle of the object. **View Distance** of its [Network Object](#network-object) can be another one: `400` for a tower, and
  `-1` for what everyone always has to know, such as an object with the score or the time of day. Give big things that players walk on, such as a ship, more
  than half their length on top.
- Players always know **what belongs to them**, however far away it is.
- What came near is only far away again at 1.15 times the distance, so that it does not come and go at the edge. Players look around four times a second, and at
  once if they jump further. So something fast can be up to a quarter of a second late, and something new is there at once.

What is far away is not gone, and scripts can tell the difference:

|                                 | Prefab                                                                                | Object of the scene                                          |
| ------------------------------- | ------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| Too far away                    | Event `far`, and its entity is destroyed. `isFar` is true in `destroy` of its scripts | Event `far`. It stays as it was seen last, and does not move |
| Near again                      | A new entity, with `isNew` false. Event `spawn`                                       | It is as it is now. Event `spawn`                            |
| Destroyed while it was near     | Event `despawn`, and its entity is destroyed                                          | Event `despawn`, and it is hidden                            |
| Destroyed while it was far away | Nothing: the game has nothing of it                                                   | Event `despawn`, and it is hidden                            |

```js
initialize() {
  const { network } = this.entity;
  if (network.isNew) this.flash(); // not for each crate that comes near
  network.on('despawn', () => this.explode()); // and not if it is only far away
}
```

- While something is far away, its variables and [synced fields](scripts.md#synced-fields) do not change. Games get the newest values when it is near again.
- Calls to games about it, such as a function with `@all`, are lost for those who are far away. Calls of a game about something far away do nothing and say so
  in the console.
- An entity in a synced field or argument is null in games that it is far away from. The field has it again once it is near.
- What all have to know for a map or a list, such as where each player is, belongs into a synced field of an object with the view distance `-1`.

It saves data, and does not hide anything from someone who changes their game: rules decide for every call whether the player is close enough.

### On the command line

The program that [**Build Game**](#a-dedicated-server) puts in the folder of the server can be started with options:

| Command                 | What it does                                             |
| ----------------------- | -------------------------------------------------------- |
| `game-server`           | Runs a server until `Ctrl+C`                             |
| `game-server companion` | Lets games on this computer [host](#hosting-in-the-game) |
| `game-server --help`    | Shows all options                                        |

These come before what `server.json` says: `--config <file>`, `--public <folder>`, `--scene <path>`, `--scripts <file>`, `--max-players <count>`,
`--listen <address>` and `--relay <name>` ([Steam](#steam)). `--package <name>=<folder>` says where the files of a package are, which a finished build has itself.
With `--with-companion`, a server also lets games on this computer host.

### What the server simulates

It reads the scene when it starts and each prefab when it first spawns it, all of them anew for [another scene](scripts.md#another-scene), and runs 60
steps a second, or 30 if that is the [tick rate](#tick-rate) of the game:

- Networked objects with authority **Server**, or without an owner, are simulated with their
  Collider, Rigidbody, Joint and Character Controller. One with a [Predicted Movement](prediction.md) goes where that says.
- Objects that a player moves are where the game of that player says, and push others.
- Colliders of all other objects are obstacles that stay where they are. A Dynamic Rigidbody or
  Character Controller without a Network Object is left out, because each game simulates its own.
- Everything else in the files, such as scripts, lights and sounds, is for the games only.

Players start at the objects with the tag `spawn-point` in turn, turned like them, or at the origin.

### A dedicated server

**Build Game** in the editor makes the finished server together with the game, in a folder of its own,
`build/server` by default. If the project has a server, the window has a switch and a **Destination** for
it, **Multiplayer server**. Turn the switch off to build only the game, for example because the server did not
change, or because [players host](#hosting-in-the-game) and you run no server. That folder is all it needs, without a graphics card, Node.js or the PlayCanvas engine:

```text
game-server.exe         The program for Windows
game-server             The program for Linux
server.json             That of server/, with "public": "public"
scripts.js              The rules in the scripts of the game
scripts.js.map          Which line of which script each is, for messages about mistakes
public/                 The scenes, prefabs, collider meshes and settings (tick rate) of the built game
easel-build.json        So that Easel may build into it again. The server does not need it
```

Server and game have the scenes that are checked in the window. So with the switch of the server or of [**Hosting by players**](#hosting-in-the-game) on:

- The build stops if the `scene` of `server/server.json` is unchecked, or a scene that rules, files in `server/` or Rust code name, such as
  `loadScene('scenes/Arena.scene.json')`. Only a complete path in quotes counts, wherever it is in the code.
- It warns if rules [go to a scene](scripts.md#another-scene) by another way, such as `loadScene(this.next)` with an attribute, and other scenes are unchecked.
  It then lists those. Include the ones that rules go to: a server cannot go to a scene that it does not have.
- With both switches off, nothing looks for this. Include the scenes of the rules yourself, also for a game that is only played alone.

Copy the folder to where the server should run and start the program in it. Change `listen` and the
like in `server/server.json` of the project, or with options: each build replaces the folder. Build the
game and the server together, as both need the same version of the scenes and scripts, and give `connect()` the
address of the server, or set `VITE_EASEL_SERVER` in `.env` of the project before building:

```sh
VITE_EASEL_SERVER=wss://play.example.com
```

The same folder runs on Windows and Linux. On Linux,
make the program executable after copying (`chmod +x game-server`), then run `./game-server`. It needs nothing installed and runs on any
distribution, on x86-64 processors (Intel and AMD), not ARM. With [`steamApp`](#steam) in the settings, the folder also has the library of Steam for each system. If
the program for one of the systems cannot be had, the window says so and the folder has only the other.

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
| `scene`        | `server.json`    | The scene to start with                                                                                                          |
| `maxPlayers`   | `server.json`    | How many can join, with the host                                                                                                 |

The server ends when the host disconnects or closes the game. It is the same server as a dedicated
one with the same rules, in a program of its own, so the game keeps its frame rate. `app.network.isHost` is true for the
host.

In **Play**, Easel runs that program for you in a project with a server: call `host()` in one window, and `connect()` with the invite in another.

For players, choose **Windows app** in **Build Game** of the editor. The switch **Hosting by players** in that window,
which is on, puts the server into the app. It starts hidden with the game and ends with it, so `host()` and `connect()` work
there as they do in Play, without any code for it, and players install nothing. Each window of the app has a server
program of its own, on a free port, and `app.network.companion` has its address. Turn the switch off for a game
that only connects to your own server. The rules in scripts are in the app, minified, also if
`playAlone` is `false`, as the one who hosts runs them. Only Windows apps can be built so far. A page in a browser
cannot host.

Another program around the page, for example your own with Electron, brings the folder along that Build Game made for a [dedicated server](#a-dedicated-server), and starts the program in it:

```js
// main process of Electron. The folder is build/server.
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
above, and nothing else in the scenes or scripts changes:

```js
const { invites } = await this.app.network.host({ name: 'Ada', relay: 'steam' });
// invites: ['steam://76561197960287930'], with the Steam ID of the host

await this.app.network.connect('steam://76561197960287930', { name: 'Bob' });
```

`lan` and `relay` can be used at once, and `invites` then has both addresses. `connect` works with
either. For it to work:

1. Set `"steamApp"` in `server/server.json` to the number of the game on Steam. 480 is for tests: every account has it, and
   friends see that you play Spacewar. Easel then uses a program with Steam in it, in Play and in **Build Game**, which also puts the library of
   Steam next to it (`steam_api64.dll`, `libsteam_api.so`). The program for Linux then needs the C library glibc, as Ubuntu 22.04 and newer systems have it.
2. The [companion](#hosting-in-the-game) runs on the computers of **all** players, also of those who only join, because a page
   cannot talk to Steam. `connect` with a `steam://` address goes through it. In Play, Easel runs it, and in a **Windows app** the app does.
3. Steam runs there too, signed in with an account that owns the game.

Two games on one computer cannot test it: Steam does not connect an account to itself. Use two
computers with two accounts.

| `host` or `connect` fails with                                    | What to do                                                                               |
| ----------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| `Set "steamApp" in server/server.json …`                          | Do that, and press Play or build again                                                   |
| `Steam is not available: …`                                       | Start Steam and sign in. Do not run only one of Steam and the companion as administrator |
| `The companion does not run on this computer, which hosts games.` | Start the companion, also on the computer of a player who only joins                     |
| `This is your own game. …`                                        | Both sides use the same Steam account                                                    |
| `The host could not be reached over Steam.`                       | Check the address, and that the host still hosts. Then try again                         |

While someone hosts, their friends can choose **Join Game** in the friends list of Steam. That starts
their game with `--connect steam://…` on the command line. In a **Windows app**, `app.network.invite` is that address
then, and `null` otherwise. The game decides when to join, usually in its menu:

```js
initialize() {
  const { network } = this.app;
  // Null after connect(), so the menu does not join again when the player comes back to it.
  if (network.invite) void network.connect(network.invite, { name: 'Bob' });
}
```

Another program around the page has to give it to `network.connect()` itself. Set the launch options of the game on Steam to
the `.exe`, without arguments of your own after `steam://…`.

`game-server --relay steam` lets players join a server without a host in the game,
under the account that is signed in to Steam there. Dedicated servers of the Steam server list,
which need no account, lobbies and matchmaking are not possible yet, and neither is **Join Game** for
a game that already runs.

### How much it can do

These numbers are from one test on a fast desktop processor, with 50 bots and about 4,000 networked objects on a flat map, most of them at rest:

- With `"viewDistance": 100`, each player gets about **5 kB a second**, and 8 kB when they join. They know about 170 objects at a time.
- Without it, every player gets every object, wherever it is. Each gets about **70 kB a second**, most of it for the 250 characters that never stop. A player who joins gets about 160 kB at once: everything that is there, compressed. The server packs
  that on the side, so nobody else notices, also if all 50 join in the same moment.
- The server needs about a third of its time, and no tick takes longer than it may. Objects at rest take turns to be sent again, in case a
  packet got lost: after about a second, and then twice as long each time, up to 16 seconds.
- **Over Steam**, so many objects were not tried. 8 MB can wait for a player there. If it is more, their connection ends.

What the game costs in a browser with so many objects was not measured. So only give a Network Object to what changes and what all have to see the
same: scenery needs none, and a Collider without one is an obstacle on the server too.

### What is not possible yet

- Calls are not checked against where things were when a player saw them.
- Only characters, lifts and doors can be [predicted](prediction.md#what-is-not-possible-yet).
- Players in different scenes at once. A server has one scene, and [moves everyone](scripts.md#another-scene) to the next one.
- Hiding an object from a certain player. Only the [distance](#only-what-is-near) decides what a game hears of.
- Clients cannot spawn objects. Call a rule, which decides.
- A finished server for macOS or ARM processors.
- Networked objects cannot be children of others in spawned prefabs, and a parent of a networked
  object in a scene does not move it.
- Convex Hull and Triangle Mesh colliders of a built-in Torus: the server cannot make them. Those of a built-in Sphere and Cone have a
  few more sides on the server, 20 instead of 16 and 18. Colliders of children turned inside of unevenly scaled parents differ too.
- Variables that only one player gets. Packages and the game cannot hide anything from the others.
- The server uses exactly version 0.30.1 of the `rapier3d` crate, and games a newer release of the same engine for
  JavaScript. Both obey the same settings, but do not simulate bit by bit alike, which does not matter
  as only one of them simulates each object. Predicted characters use the crate on both sides.
- Transports other than WebSocket and Steam, such as WebTransport or WebRTC. You can [write one](rust-server.md#extending-it) in Rust.

## Older projects

Multiplayer was a part of Easel before it was a package. When Easel opens a project from then, it offers
to import this package and to update the files in `src/easel/`, which give the game its packages. Nothing
else changes:

- Scenes and prefabs keep the component `network-object` with the same fields.
- Scripts keep `app.network` and `entity.network`. Imports from `src/easel/network.js` still work, as
  that file passes on what this package exports. In new code, import from `easel-net`.
- A game with its own startup code does not have to call `initNetwork(app)` anymore. The call does no
  harm: it returns `app.network`.
- The server stays as it is, [a server in Rust](rust-server.md) with `src/`, `server.json` and `crates/`. **File ▸ Add Multiplayer Server…**
  replaces the files in `crates/` by those of the package.

Without the package, **Play** has no `app.network`.
