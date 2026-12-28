# Scripts with rules

A game with several players needs one place that decides what happens: whether the door opens, who gets the
chair, how much health is left. In Easel, normal scripts of the game decide that. Such a script extends
`NetworkScript` of `easel-net`, and comments mark which parts of it are **rules**:

```ts
// src/scripts/chair.ts, on an object with a Network Object component
import { NetworkScript } from 'easel-net';
import { KEY_E, type Entity } from 'playcanvas';

export class Chair extends NetworkScript {
  static scriptName = 'chair';

  /**
   * An object that shows when somebody sits here.
   * @attribute
   */
  person: Entity | null = null;

  /**
   * The id of the player who sits here, or 0.
   * @synced
   */
  sitter = 0;

  update() {
    if (this.app.keyboard!.wasPressed(KEY_E)) this.sit();
  }

  /** @server */
  sit() {
    if (this.sitter !== 0) return; // someone was faster
    this.sitter = this.caller!.id;
    this.creak(0.5);
  }

  /** @all */
  creak(volume: number) {
    this.entity.sound?.play('creak');
  }

  playerLeft(player: { id: number }) {
    if (this.sitter === player.id) this.sitter = 0;
  }

  sitterChanged(sitter: number) {
    this.person!.enabled = sitter !== 0;
  }
}
```

**New Network Script** in the right-click menus of the Project panel, below **New Script**, makes a file like this to start from.

The same file works in all ways to play. Nothing in it asks which one it is:

- **Alone**, the rules run in the page. There is no server, no other program and no connection.
- **With others**, they run on [the server](multiplayer.md#the-server), whether that is a program of its own or in the
  background of the game of a player who hosts. The games of all players show what it decided.

Rules run only once for everyone, one after the other. So if two players press E at the same moment, the
first one sits, and both see that.

## Where each part runs

| In the script                                          | Runs                                                 | Who starts it                                              |
| ------------------------------------------------------ | ---------------------------------------------------- | ---------------------------------------------------------- |
| A field with `@synced`                                 | Has the same value in all games                      | Only rules change it                                       |
| A function with `@server`                              | As a rule                                            | Any game, or another rule                                  |
| A function with `@all`                                 | In the games of all players                          | Only rules                                                 |
| A function with `@owner`                               | In the game of the player that the object belongs to | Only rules                                                 |
| A field with `@predicted`                              | In the game of its player at once, and as a rule     | `predictedUpdate`, and rules                               |
| `serverStart`, `serverUpdate` and [others](#functions) | As a rule                                            | By themselves                                              |
| `predictedUpdate(mover, input, dt)`                    | In the game of its player at once, and as a rule     | By itself, see [Predicted movement](prediction.md)         |
| `<field>Changed(value, old)`                           | In all games                                         | By itself, when the synced field changed                   |
| `initialize`, `update` and everything else             | In all games, as in every script                     | By itself, or the code of the game. Rules can call helpers |

The marks are tags in a comment that starts with `/**`, directly above a field or function of the class. A
member has one mark at most. They work in `.ts`, `.js` and `.mjs` files of `src/scripts/`, in classes at the
top level of the file. Classes can extend others that have marks too. Easel reads them when it builds the game, so there is
nothing to import for them and no decorator.

A script has two sides: the rules, and what games show. They are two different objects, also when one plays alone. A
field without `@synced` that a rule sets is therefore not seen in `update`, and what `initialize` keeps in a field is not
seen by rules. Use `@synced` for what both need.

### Synced fields

- Rules change them like any field: `this.sitter = 3`, `this.items.push('key')`, `this.scores[id] += 1`. Easel finds out
  by itself what changed and sends only that, about 20 times a second. One item in a list of 100 takes about 60 bytes, however long the list is.
  An item that moves to another place is sent again, and the others are not.
- Numbers, texts and small lists or objects are always sent as a whole, and so are larger ones if nearly everything in them changed. A long
  text is sent again for each letter, so keep one that grows, such as a chat, as a list of lines.
- In games they can only be read. Setting one there prints an error and changes nothing.
- Players who join later get them as they are then, and so do those who come near an object that was [too far away](multiplayer.md#only-what-is-near).
- `<field>Changed(value, old)` runs in every game right after `postInitialize`, with the value of then and `undefined` as `old`.
  After that it runs when the value changed. Put what players see in it, so it is right for those who join late too.
- The value that the class gives a field is the first one. An attribute can be synced as well: `@attribute` and `@synced` in the same comment.

### Calls

- Calls are for what happens once. Players who join later do not get them, and neither do those who are [too far away](multiplayer.md#only-what-is-near).
- A game that calls a function with `@server` goes on at once and gets nothing back: what the rule returns is lost. Let
  the rule change a synced field, or call a function with `@owner`.
- In a function with `@server`, `this.caller` is the player who called it: `{ id, name, data }`. It is null if another rule did.
  After an `await` it can be someone else, so keep it in a variable first.
- An object that belongs to a player only takes calls from that player. One that belongs to nobody takes them from everyone. To
  let everyone call a rule of an object that belongs to a player, write `@server anyone`.
- What was changed before a call arrives before it.

**Anyone can call a function with `@server` at any time and with any arguments**, because players can modify their game. Easel
checks who may call it, how many arguments there are, and their types if the function names simple ones: `number`,
`string`, `boolean`, `Entity`, `Vec2`, `Vec3`, `Vec4`, `Quat`, `Color`, fixed texts such as `'red' | 'blue'`, and lists of those. A number is
never `NaN` or infinite. A call that does not fit does nothing, and the console of the server says so. Everything else is for the rule to
check: whether the player is close enough, whether the item is there, whether enough time has passed.

```ts
/** @server */
open() {
  const players = this.app.network.findScripts('player');
  const player = players.find(({ entity }) => entity.network!.owner === this.caller!.id);
  if (!player || player.entity.getPosition().distance(this.entity.getPosition()) > 3) return;
  this.isOpen = true;
}
```

### Values

Synced fields and arguments can be numbers, texts, `true` and `false`, `null`, lists, plain objects, `Vec2`, `Vec3`, `Vec4`,
`Quat`, `Color`, and entities with a Network Object component. They arrive as copies. An entity that is not there any more,
or that only this game has, arrives as `null`. So write `Entity | null` if someone else can be faster, for example when two
players want the same item: a function that only takes `Entity` does not run then. A `Map`, a `Set` and other classes cannot
be sent.

## Functions

These run as rules, if the script has them. All can be left out:

| Function                         | When                                                                                                                                                                                                     |
| -------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `serverStart()`                  | Once, when the object is there. For the objects of the scene, all of them and their scripts are there by then, and nobody has joined yet                                                                 |
| `serverUpdate(dt)`               | Before each step of physics: 60 times a second, or 30 with that [tick rate](multiplayer.md#tick-rate). `dt` is the seconds of a step, always 1/60 or 1/30                                                |
| `serverStop()`                   | When the object is destroyed, or the game goes to [another scene](#another-scene). `this.entity` still says where it was                                                                                 |
| `serverOwnerChanged(owner, old)` | It belongs to another player now. Both are ids, and 0 is nobody                                                                                                                                          |
| `playerJoined(player)`           | On every script with rules, when the game of a player has the scene: `{ id, name, data }`. That is after they connected, and again in [another scene](#another-scene). Someone who plays alone joins too |
| `playerLeft(player)`             | When a player left. The prefabs that belonged to that player are destroyed right after it                                                                                                                |

## What rules can use

Rules look like other code, but a server has no picture, sound, keyboard or page. They have this much of
PlayCanvas and Easel, with the same names:

| Of `this.entity`                                                                   | Meaning                                                                                                              |
| ---------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `name`, `guid`                                                                     | Its name, and its id in the scene file (null for a prefab)                                                           |
| `getPosition()`, `getRotation()`, `getEulerAngles()`, `forward`, `right`, `up`     | Where it is, in the world                                                                                            |
| `setPosition`, `setRotation`, `setEulerAngles`, `translate`, `rotate`              | Move it, in the world. Games show it moving smoothly                                                                 |
| `getLocalScale`, `setLocalScale`                                                   | Its size. Games only see it with **Sync Scale**, and its collider keeps its size                                     |
| `physics.velocity`                                                                 | Metres per second, to read and to set                                                                                |
| `physics.applyImpulse(impulse, point)`                                             | Pushes it once, in newton seconds. At a `point` of the world, it turns too. Without one, at the center               |
| `physics.character.move(delta)`, `.jump(speed)`, `.grounded`                       | For a Character Controller                                                                                           |
| `network.id`, `network.owner`, `network.setOwner(player)`                          | Its number, and the player that it belongs to. `setOwner(null)` is nobody                                            |
| `network.prefab`                                                                   | The path of the prefab that it was spawned from. Null for an object of the scene. Games have it too                  |
| `network.input`                                                                    | What its owner gave [`sendInput`](multiplayer.md#input-for-the-server), or null. Not checked, so look at every field |
| `network.teleport(position, rotation)`                                             | Puts it somewhere at once. Also for objects with the authority **Owner**, which rules cannot move otherwise          |
| `script.<name>`, `script.get(name)`                                                | Its other scripts with rules                                                                                         |
| `<property>`, such as `container`                                                  | A component of a package, if its code [has rules](#in-a-package)                                                     |
| `on('triggerstart', (other) => …)`, `triggerend`, `collisionstart`, `collisionend` | Another object touches it. `other` is null for something without a Network Object, such as the ground                |
| `destroy()`                                                                        | Removes it in all games. An object of the scene is back when the scene is loaded again                               |

| Of `this.app`                                           | Meaning                                                                                                                                                                                        |
| ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `network.spawn(prefab, options)`                        | [Creates a prefab](#spawning) in all games                                                                                                                                                     |
| `network.loadScene(path)`                               | Moves all players to [another scene](#another-scene)                                                                                                                                           |
| `network.scene`                                         | The path of the scene, such as `scenes/Main.scene.json`                                                                                                                                        |
| `network.players`                                       | A `Map` of the players in the scene by their ids: `{ id, name, data }`                                                                                                                         |
| `network.loading`                                       | The same for those who are connected, and whose games still load the scene                                                                                                                     |
| `network.findScripts(name)`                             | All scripts with rules that have this name, as a list                                                                                                                                          |
| `network.findByName(name)`, `network.find(id)`          | An entity with a Network Object, or null                                                                                                                                                       |
| `network.nextSpawnPoint()`                              | Takes turns between the objects of the scene with the tag `spawn-point`                                                                                                                        |
| `network.tell(player, name, args)`                      | Calls `app.network.on('rpc:<name>', (args) => …)` in the game of one player, for what is not about an object. `args` is one of the [values](#values)                                           |
| `network.broadcast(name, args)`                         | The same in all games                                                                                                                                                                          |
| `network.kick(player, reason)`                          | Removes a player                                                                                                                                                                               |
| `network.setView(player, from)`                         | Where a player looks from, if the game only sends [what is near](multiplayer.md#only-what-is-near): an entity, which it follows, a `Vec3`, or null for the player's own object as at the start |
| `network.time`                                          | Seconds since the scene started                                                                                                                                                                |
| `physics.raycast(origin, direction, distance, exclude)` | As in games, see `physics`: `{ entity, distance, point, normal }` or null. `entity` is null for what has no Network Object                                                                     |
| `on`, `once`, `off`, `fire`                             | Events between rules. Games do not hear them                                                                                                                                                   |

`setTimeout`, `setInterval`, `async` functions, `console.log`, `performance.now()` and other modules of the project work too, as long as
those do not need a browser. `new Vec3()`, `Quat`, `math` and the like of `playcanvas` are there.

Everything else says in the console why it is not there, for example:

```text
The script “chair” on “Chair” has an error: Error: Rules cannot use this.entity.sound, because servers have no
sounds. Use it in a function with @all or @owner, or in <field>Changed of a synced field, which run in games.
```

### Attributes

Rules have the attributes of the script, with the values of the scene or prefab. Those that name something are:

- **Entity** with an object that has a Network Object: that entity, to use as above.
- **Entity** with any other object, such as an empty one that marks a place: its `name` and where it is (`getPosition()`,
  `getRotation()`, `forward`…), but nothing else. It moves with the networked object that it is in.
- **Entity** with a prefab: for `network.spawn`.
- **Asset**: only its `name`, which is its path below `public/` as in games.

### Spawning

```ts
/** @attribute */
bulletPrefab: Entity | null = null; // a prefab from the Assets panel

/** @server */
shoot() {
  const bullet = this.app.network.spawn(this.bulletPrefab!, {
    at: this.entity,
    owner: this.caller,
    scripts: { bullet: { damage: 5, shooter: this.entity } },
  });
  bullet.physics!.velocity = this.entity.forward.mulScalar(40);
}
```

| Option                 | Default    | Meaning                                                                                                                                                        |
| ---------------------- | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `position`, `rotation` | The origin | A `Vec3` and a `Quat`. Without a rotation it has that of the prefab                                                                                            |
| `at`                   | —          | An entity to put it at instead                                                                                                                                 |
| `owner`                | `null`     | The player that it belongs to. It is destroyed when that player leaves                                                                                         |
| `scripts`              | `{}`       | Values for fields of its scripts, by the names of the scripts. They are there before `serverStart`. For components of packages, by their types: `'doors:door'` |

The first parameter can also be a path such as `'prefabs/Bullet.prefab.json'`. The prefab needs a Network Object on its root for games
to see it. If it cannot be spawned, `spawn` throws an error on a server. Alone, its files may still have to load, so the console says it a moment later and
the entity is gone. You can move and push the new entity at once, but its scripts start only when the function that spawned it is done. So give them
values with `scripts`, and not through `bullet.script`.

### Another scene

A rule can move everyone to another scene, such as from a lobby to an arena, or from round to round:

```ts
// src/scripts/match.ts, on an object with a Network Object in each scene of the game
import { NetworkScript, type NetworkPlayer } from 'easel-net';
import type { Entity } from 'playcanvas';

/** How often each player won, by their ids. What is at the top of a file stays when the scene changes. */
const wins = new Map<number, number>();

export class Match extends NetworkScript {
  static scriptName = 'match';

  /**
   * Where the next round is, below public/.
   * @attribute
   */
  next = 'scenes/Arena.scene.json';

  /** @attribute */
  playerPrefab: Entity | null = null;

  /** @synced */
  table: { name: string; wins: number }[] = [];

  // Everyone comes by here in every scene, so they get a new character in each.
  playerJoined(player: NetworkPlayer) {
    const at = this.app.network.nextSpawnPoint();
    this.app.network.spawn(this.playerPrefab!, { at, owner: player });
    this.table = [...this.table, { name: player.name, wins: wins.get(player.id) ?? 0 }];
  }

  /** For the rules of other scripts, such as a goal. */
  end(winner: NetworkPlayer) {
    wins.set(winner.id, (wins.get(winner.id) ?? 0) + 1);
    this.app.network.loadScene(this.next);
  }
}
```

The path is below `public/`. That of the scene itself, `loadScene(this.app.network.scene!)`, starts it from its beginning. Games load the scene by themselves
and show the [loading screen](multiplayer.md#the-scene) meanwhile. This works the same alone, hosted by a player and on a server. In this order:

1. The rule that called `loadScene` runs to its end, and so does the step. If it was called more than once, the last call counts.
2. `serverStop` runs on all scripts. What they `broadcast` there still reaches all games. A `loadScene` in there does nothing. `playerLeft` does not run.
3. The next scene starts: `serverStart` runs, with nobody in `network.players`.
4. `playerJoined` runs for each player as soon as their game has the scene. Nobody waits for the others, and slow ones have as long as they need.
   `network.loading` has those who are not there yet.

| Stays                                                                   | Is new                                                                                              |
| ----------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| The connection of each player, with their `id`, `name` and `data`       | All objects, also spawned ones and the characters of players                                        |
| Variables outside of the class, at the top of a file, like `wins` above | Scripts with all their fields, timers of `setTimeout` and `setInterval`, and what listens with `on` |
|                                                                         | Physics, and `network.time`, which begins at 0                                                      |

- On a server, variables at the top of a file last until the server ends, also for the next players. Alone, they last until the page is loaded anew. So empty
  them where a new match begins, if it should start from nothing.
- To begin only when everyone is there, look at it in each step, as someone can also leave while loading. `playerLeft` runs only for those who had
  joined the scene:

  ```ts
  serverUpdate() {
    const { players, loading } = this.app.network;
    if (!this.isRunning && players.size > 0 && loading.size === 0) this.isRunning = true;
  }
  ```

- To not wait forever, remove who is too slow: `for (const player of loading.values()) this.app.network.kick(player, 'Too slow')`.
- If the scene is missing or has a mistake, `loadScene` throws an error on a server, and the game goes on where it is. Alone, the file is read after the call:
  the game goes on until it is there, and the console says it if that fails.
- Someone who connects later gets to the scene that is played then. The `scene` in `server.json` is only the first one.
- **Build Game** has to [include](multiplayer.md#a-dedicated-server) every scene that rules go to.
- All players are in the same scene. Some of them in another one is not possible.

### Things for one player

A script that runs only in one game can still create things that only this player sees, as in every game: with `loadPrefab` and `addPrefab` of
`src/easel/load-scene.js`.

## Playing alone

A game with rules that does not connect is played alone. Its rules start by themselves right after the scene is there, unless a script
called `connect()` or `host()` in `initialize`. They stop when it connects later, and start anew after `disconnect()`. Objects of the scene are where they were then, so
load the scene again for a game from the beginning.
Rules can do that, and go to [other scenes](#another-scene), as on a server.

- There is one player with the id 1, called `Player`, for whom `playerJoined` runs. `app.network.playAlone({ name: 'Ada', data: { color: 'red' } })`
  starts the rules anew for a player with that name and data, for example from the button of a menu.
- `app.network.state` stays `'offline'`, but `playerId` and `players` are filled.
- `entity.network.isOwner` is true for objects that belong to the player, as online. So a script that takes input works the same way, if a rule spawned
  the character with an `owner`. In a game without any script with rules, everything belongs to the player offline.
- Objects of the scene with the authority **Owner** belong to the player, such as the character of a game that is only for one player. On a server they
  belong to nobody until a rule gives them to someone.
- Scripts of the game hear the events [`spawn` and `despawn`](multiplayer.md#in-scripts) here too, for objects of the scene and for what rules spawn.
- Rules start with the second step of physics, so things can be seen for about two frames before `serverStart` moved them.

### A game without single player

Players of a web build can read all of its code, also the rules that decide who wins. Set `"playAlone": false` in `server/server.json` if nobody
should play without a server. **Build Game** and `npm run build` then leave out what is in functions with `@server`, `serverStart`, `serverUpdate`,
`serverStop`, `serverOwnerChanged`, `playerJoined` and `playerLeft`. The server still has all of it.

- Such a build has no rules before it connects or after `disconnect()`, for example in a menu: a call of a rule prints a warning and does nothing, and
  `playAlone()` throws an error. [`host()`](multiplayer.md#hosting-in-the-game) works, but then the host has the rules on their computer, in a file next to the companion.
- What stays readable: `predictedUpdate`, fields with their first values, functions without a tag that only rules call, constants at the top of the file,
  and all files in `src/scripts/`. Keep what is secret in a file elsewhere in `src/`, such as `src/rules/prizes.ts`, and import it for use in the functions
  above. A build then leaves that file out too.
- Play and `npm run dev` always have the rules.
- It needs the permission of this package to run programs, which you gave with **Allow in Editor**. Without it, the build has the rules, and a warning says that the
  package did not prepare anything.

## In a package

A [package of Easel](https://github.com/IgnasRazanskas/easel-editor/blob/master/docs/packages.md) can bring rules too. It only has to name
`easel-net` in `easel.dependencies` of its `package.json`. It needs no code that extends Easel, no Rust, and nobody has to allow anything. There are two ways:

- **Scripts** in its `scripts/` folder work as in a game. Their names count for the whole game, so put that of the package in front: `doorsLever`.
- **Components** of the package keep their names apart by themselves, as their type has the package in it: `doors:door`. The class that is
  behind one extends `NetworkScript` and says what it belongs to with `static component`.

```json
{
  "type": "doors:door",
  "title": "Door",
  "property": "door",
  "fields": [{ "name": "code", "type": "string", "description": "What opens it" }]
}
```

```ts
// game/door.ts of the package doors. The file above is components/door.json
import { NetworkScript, type ComponentArguments } from 'easel-net';
import about from '../components/door.json';

export class Door extends NetworkScript {
  static component = about;

  /** @synced */
  isOpen = false;

  private readonly code: string;

  constructor(args: ComponentArguments<{ code: string }>) {
    super(args);
    this.code = args.data.code;
  }

  /** @server */
  enter(code: string) {
    if (code === this.code) this.isOpen = true;
  }

  isOpenChanged(isOpen: boolean) {
    this.fire('change', isOpen);
  }
}
```

```ts
// game/index.ts, which Easel runs when the game starts
import type { AppBase, Entity } from 'playcanvas';
import { Door } from './door';

export function setup(app: AppBase, game: any) {
  game.addComponent('doors:door', {
    add: (entity: Entity, data: { code: string }) => new Door({ app, entity, data }),
    // Rules know what the scene file says, so a change in the Inspector counts from the next Play on.
    update: () => undefined,
  });
}
```

Scripts of the game then use `entity.door.enter('1234')`, and rules `door.door.isOpen`. The same class runs in games and as rules, like a script. What is
different:

- The constructor gets the fields of the component as `data`: all of them, with defaults, in games and for the rules. In games an `asset` is an `Asset`. Rules
  only know its `name`, its path. When a rule spawns a prefab, `data` also has the values that it gave: `spawn(prefab, { scripts: { 'doors:door': { code: '7' } } })`.
- `initialize`, `postInitialize`, `update`, `postUpdate`, `fixedUpdate` and `predictedUpdate` do not run. `<field>Changed` runs for the first time before the scripts of
  the scene or prefab start.
- The class is at the top level of a file in `game/` and exported there. In `index.js` or `scripts/`, Easel would offer it as a script as well.
- The object needs a **Network Object**, also in a game that is played alone. If it is missing, the console says so.

[Inventory](https://github.com/IgnasRazanskas/easel-inventory) is a complete example.

## Mistakes and limits

- An error in a rule stops only that function. The console says which script of which object it was, and where. The same error is
  printed once in five seconds, with how often it happened. From the server of Play, it is in the
  [Server Console](multiplayer.md#server-console), and once also in the consoles of Easel and of the Play windows. A click on the place opens the line:

  ```text
  The script “chair” on “Chair” has an error: TypeError: Cannot read properties of undefined (reading 'id')
      at Chair.sit (src/scripts/chair.ts:32:31)
  ```

- If the code outside of functions fails, such as `const title = document.title` at the top of a file, the server does not start, and says why.
- A mark in a script that extends `Script` instead of `NetworkScript` does nothing. The console of the game says so.
- On a server, a rule that runs for longer than a second is stopped, for example one with an endless loop, and so is one that needs more
  memory than the 256 MB that all rules have. Its script does not run again until the next [scene](#another-scene) starts, and the rest of the game goes on. A step has
  only 1/60 of a second, or 1/30 with that [tick rate](multiplayer.md#tick-rate), so everything slower than a few milliseconds makes the game stutter for everyone.
- The component of the script and the Network Object belong on the same object. In a prefab that is its root: on a child, the rules do not run, and the
  console says so. Scripts that code adds with `entity.script.create` have no rules.
- `this.entity` of rules has no `parent`, `children`, `findByName` or `tags`. Name other objects in attributes.
- Rules cannot change what belongs to the authority **Owner**: the game of the owner decides where such an object is. They can `teleport` it.
- Rules have nothing to save a game with yet.
- `Math.random()` is fine in rules, because they decide only once.
- `this.entity.network.vars`, `set` and `call` are for scripts without rules, and for [Rust code](rust-server.md). Rules do not have them.
