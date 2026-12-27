# Predicted movement

This page belongs to the package **Multiplayer** (`easel-net`), and continues [Multiplayer](multiplayer.md).

A character with authority **Server** cannot be cheated with, but its player sees it react only after a message went to the server and
back. With a **Predicted Movement**, the game of that player moves it at once, with the same code as the server. The server still decides:
if it comes to something else, the game takes that, repeats what the player did since then, and shows the difference smoothly.

The movement is written **once**, in the script of the character or in Rust, and both sides run the same code. There is a
[ready-made one](#a-character-that-walks-and-jumps) that walks and jumps, and [your own](#movement-of-your-own) is a function of a script.

| A character with                           | Reacts for its player | Its player can cheat | Good for                            |
| ------------------------------------------ | --------------------- | -------------------- | ----------------------------------- |
| Authority **Owner**                        | At once               | Yes                  | Games among friends, the least work |
| Authority **Server**                       | After the latency     | No                   | What a behaviour moves              |
| Authority **Server**, a Predicted Movement | At once               | No                   | Games against others                |

It is off by default, and a game without it is as it was: nothing is built or loaded for it.

## A character that walks and jumps

1. Make the player prefab and a script that spawns it as in [Multiplayer](multiplayer.md#quick-start), with a Collider and a Character
   Controller at the root of the prefab. It needs no Rigidbody.
2. In its Network Object, choose authority **Server** and write `easel-net/walk` into **Predicted Movement**.
3. **Add Component ▸ Network ▸ Walk** changes how fast it is. Without the component, the defaults count.
4. A script says what the player holds down. It does not move the character:

```json
{ "type": "network-object", "authority": "server", "movement": "easel-net/walk" },
{ "type": "easel-net:walk", "speed": 5, "jumpSpeed": 5, "push": 200 }
```

```js
import { Script, KEY_A, KEY_D, KEY_S, KEY_SPACE, KEY_W } from 'playcanvas';

export class Player extends Script {
  static scriptName = 'player';

  update() {
    const { network } = this.entity;
    if (!network.isOwner) return;
    const held = (key) => (this.app.keyboard.isPressed(key) ? 1 : 0);
    network.sendInput({
      x: held(KEY_D) - held(KEY_A),
      z: held(KEY_S) - held(KEY_W),
      jump: held(KEY_SPACE) === 1,
    });
  }
}
```

| Field of Walk            | Default | Meaning                                                                      |
| ------------------------ | ------- | ---------------------------------------------------------------------------- |
| Speed (`speed`)          | `5`     | Metres per second                                                            |
| Jump Speed (`jumpSpeed`) | `5`     | Metres per second. 5 is about 1.3 metres high                                |
| Push (`push`)            | `200`   | Newton, for networked objects with a Dynamic Rigidbody that it walks against |

| `sendInput` for `easel-net/walk` | Meaning                                                                                       |
| -------------------------------- | --------------------------------------------------------------------------------------------- |
| `x`, `z`                         | Where to, along the axes of the world, from -1 to 1. Turn them by the yaw of the camera first |
| `jump`                           | `true` to jump, as soon as it stands on something                                             |
| `yaw`                            | Where it looks, in degrees around the Y axis. Without it, the character keeps its rotation    |

Slopes, steps, gravity scale and skin width are those of the Character Controller (page `physics`).

Save the scene and the prefab, start the server and press Play. Nothing else has to be built by hand.

## Movement of your own

A script that extends `NetworkScript` ([Scripts with rules](scripts.md)) says how its character moves in `predictedUpdate`. This one walks, jumps, and dashes
once a second:

```ts
// src/scripts/player.ts, on the root of the player prefab
import { NetworkScript, type Mover } from 'easel-net';
import { KEY_A, KEY_D, KEY_S, KEY_SHIFT, KEY_SPACE, KEY_W, Vec3 } from 'playcanvas';

export class Player extends NetworkScript {
  static scriptName = 'player';

  /** What `sendInput` can say, with what it is while the player holds down nothing. */
  static input = { x: 0, z: 0, jump: false, dash: false };
  /** Of those, what should happen once. */
  static once = ['jump', 'dash'];

  /** @attribute */
  speed = 5;

  /** @predicted */
  fallSpeed = 0;

  /**
   * Seconds until the next dash.
   * @predicted
   */
  wait = 0;

  update() {
    if (!this.entity.network!.isOwner) return;
    const held = (key: number) => (this.app.keyboard!.isPressed(key) ? 1 : 0);
    this.entity.network!.sendInput({
      x: held(KEY_D) - held(KEY_A),
      z: held(KEY_S) - held(KEY_W),
      jump: held(KEY_SPACE) === 1,
      dash: held(KEY_SHIFT) === 1,
    });
  }

  predictedUpdate(mover: Mover, input: typeof Player.input, dt: number) {
    if (mover.isGrounded) this.fallSpeed = input.jump ? 5 : 0;
    this.fallSpeed -= mover.gravity * dt;

    this.wait = Math.max(0, this.wait - dt);
    if (input.dash && this.wait === 0) this.wait = 1;
    const speed = this.wait > 0.8 ? 20 : this.speed;

    // Whatever arrives here, nobody gets faster than this.
    const way = new Vec3(input.x, 0, input.z);
    if (way.length() > 1) way.normalize();
    if (way.length() > 0) mover.turnTo((Math.atan2(way.x, way.z) * 180) / Math.PI);
    mover.walk(way.x * speed * dt, this.fallSpeed * dt, way.z * speed * dt);
  }

  /**
   * Throws the character into the air.
   * @server anyone
   */
  hit() {
    this.fallSpeed = 8;
  }
}
```

The object needs a Collider and a Character Controller, and a Network Object with authority **Server**. **Predicted Movement** stays empty: the script on it is
found by itself. An object can have one such script. A rule spawns the character for each player, with that player as `owner` ([Spawning](scripts.md#spawning)).

| `Mover`                             | What it does                                                                                                                                         |
| ----------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `walk(delta)`, `walk(x, y, z)`      | Moves by some metres, around obstacles, over steps and along with what it stands on. Gives how far it got. Call it once in each step, also with zero |
| `isGrounded`                        | Whether it stood on something after the last `walk`, also that of the step before                                                                    |
| `gravity`, `up`                     | Metres per second squared, with the Gravity Scale of the Character Controller, and the direction against it                                          |
| `position`, `rotation`              | Where it is in the world, as copies                                                                                                                  |
| `turnTo(degrees)`, `setRotation(q)` | Turns it: to an angle around the Y axis, or to a `Quat`                                                                                              |
| `pushForce = 200`                   | How hard it pushes networked objects with a Dynamic Rigidbody, in newton. 0 at the start of each step                                                |

`predictedUpdate` often runs again for the same moment, whenever the server and the game disagree. Both have to come to the same result then. Easel sees to it that it only gets
what is the same on both sides, and says in the console why something is not there:

- **`dt` never changes while a game runs.** It is 1/60, or 1/30 with a [tick rate](multiplayer.md#tick-rate) of 30, on both sides. Multiply every speed with it,
  and count seconds and not steps, as `wait` does above. A part of the way in each step, such as `lerp(from, to, 0.1)`, is slower with 30 steps: use
  `1 - Math.exp(-6 * dt)` in place of the `0.1`. What a step needs of the last one goes into fields with `@predicted`: numbers, `true` or `false`, or a `Vec3`. Changes of
  other fields are an error.
- **Attributes** with numbers, texts and the like can be read. The values are those of the scene or prefab, and not what `spawn` gave in `scripts`.
- **`input`** has exactly the fields of `static input`, with these types, and numbers are never infinite. Their size is for you to check: a modified game can send anything.
- What is in `static once` counts for one step. If the next input is late, the server goes on with what was held down last, but without these.
- `this.entity`, `this.app`, synced fields and functions with `@server`, `@all` or `@owner` are not there. Do sounds and effects in `update`,
  from `this.entity.network.isGrounded` and the fields with `@predicted`.
- `Math.random`, `Date.now` and timers are not there. `Math.sin`, `atan2`, `exp`, `log` and `hypot` are, and give the same digits in every browser during the step. **`Math.pow` and `**` are
  not**: write `x * x`, or `Math.exp(y * Math.log(x))`. In functions outside of the class nothing warns of a `**`.
- `new Vec3()`, `Quat`, `math.lerp` and functions of your own that only calculate work as everywhere.

Fields with `@predicted` elsewhere:

- **Rules** read and change them: `this.fallSpeed = 8`. The game of the player hears of it after the latency and goes there smoothly. Give a `Vec3` as a whole, as changing its
  `x` changes a copy.
- **The game of the player** reads them as they are now, for animations. In the games of others they keep their first value: use a synced field for what others see.
- `teleport` gives them their first values again.

## In scripts

- Call `sendInput` in every frame with what is held down, and never `move`, `jump`, `setPosition` or `teleport` on the character while connected.
- What is `true` for only a moment still counts for one step of the movement, so a short press is not lost.
- Use [`call`](multiplayer.md#calls) for what happens once and is no movement, such as a shot.
- A camera that follows the character should be moved on the event `physics:frame` of the app (page `physics`), when everything is in place.

| Of `entity.network` | Meaning                                                                                                      |
| ------------------- | ------------------------------------------------------------------------------------------------------------ |
| `isPredicted`       | Whether this game moves it at once now. False for the characters of others                                   |
| `isGrounded`        | Whether it stands on something, for animations. Only known while it is predicted                             |
| Event `corrected`   | The server came to something else. Its argument is by how many metres. Small ones are normal and not visible |

`corrected` does not fire for less than 1 mm. The first time after `isPredicted` became true, it also does not fire for less than 2 cm: the
game begins where it last heard that the character is, which is a rounded place.

The server knows nothing of what is only in the game of one player. So everything that a character can bump into has to be in the scene that
the server runs, or be spawned by it. Objects without a Network Object that move, are added by scripts or have a Dynamic Rigidbody do not stop it.

## Things that move

| It touches                                                 | What happens                                                                                                                                         |
| ---------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| Colliders without a Network Object                         | The same on both sides, so there are no corrections                                                                                                  |
| Lifts and doors with a [path](#lifts-and-doors)            | The same on both sides too                                                                                                                           |
| Networked objects with a Dynamic Rigidbody, such as crates | It pushes them with **Push**. The game guesses from their last speed where they are, so there are small corrections now and then                     |
| Objects that code of the server moves                      | Guessed as well. Something that turns back or stops suddenly gives visible corrections: use a path if players ride on it                             |
| Other characters, predicted or not                         | They are soft: they go through each other slowly, and are pushed apart. As walls, they would stop a player at a place where the other is not anymore |

Only the server moves crates, so the crate itself starts to move after the latency. A crate goes no faster than who pushes it, and
who stands on one rides along, but not when `teleport` puts it elsewhere. A character that server code moves with `move_character`
stops at a predicted one, and goes through if it is already in that.

A lift or platform moves with any force. A crate that it squeezes against something jumps away, over a wall as well. Leave
no narrow gaps where crates can get between the two, and let the server put crates back that fell out of the map.

### Lifts and doors

If the place of an object only depends on the time and its variables, write that as a **path**. The server and every game then know where it is at each
moment without messages, and characters stand on it as on the ground. Paths can only be written in Rust yet. Without one, a rule can move a lift
in `serverUpdate`, with small corrections for those who stand on it. This is `server/movement/`, a crate of the game, which you make once:

```toml
# server/movement/Cargo.toml
[package]
name = "game-movement"
version = "1.0.0"
edition = "2021"
publish = false

[dependencies]
easel-net-core = { path = "../crates/easel-net-core" }
```

```rust
// server/movement/src/lib.rs
use easel_net_core::{math, Movements, Path, Pose, Settings, Vars};

pub fn register(movements: &mut Movements) {
    movements.path("lift", |_: &Settings| Lift { height: 4.0, speed: 1.5 });
    movements.path("door", |_: &Settings| Door);
}

/// Goes up and down, and waits a second at both ends.
struct Lift {
    height: f32,
    speed: f32,
}

impl Path for Lift {
    fn place(&self, start: &Pose, _vars: &Vars, time: f64) -> Pose {
        let way = f64::from(self.height / self.speed);
        let time = (time % (2.0 * way + 2.0)) as f32;
        let way = way as f32;
        let up = if time < way + 1.0 { time.min(way) } else { (2.0 * way + 1.0 - time).min(way) };
        let mut pose = *start;
        pose.position[1] += up.max(0.0) * self.speed;
        pose
    }
}

/// Slides two metres aside in half a second, from when the server set `openedAt`.
struct Door;

impl Path for Door {
    fn place(&self, start: &Pose, vars: &Vars, time: f64) -> Pose {
        let Some(since) = vars.get("openedAt").and_then(|value| value.as_f64()) else {
            return *start;
        };
        let part = ((time - since) as f32 / 0.5).clamp(0.0, 1.0);
        let mut pose = *start;
        let aside = math::rotate(start.rotation, [2.0 * part, 0.0, 0.0]);
        pose.position = math::add(pose.position, aside);
        pose
    }
}
```

The lift gets a Collider, a **Kinematic** Rigidbody, and a Network Object with authority **Server** and the Predicted Movement `lift`. Nothing else
moves it: no script, and no behaviour. The server opens the door with `world.set_var(door, "openedAt", world.time())`. A variable that starts
something a moment later, such as `world.time() + 0.2`, reaches everyone in time and so corrects nobody who stands in the way.

`time` is that of the server in seconds, `app.network.time` in scripts. Without a server it is that of the game.

## Movement in Rust

Most games need none of this. It is for paths, and for those who want to write a movement in Rust. A `Movement` has settings that never change, a **state**, such as the speed or a wait, and the **input** of one step. This is a character that
flies, as more code in the same file:

```rust
use easel_net_core::{Mover, Movement};

easel_net_core::data! {
    /// What the next step depends on, beside where it is.
    pub struct Flight {
        pub velocity: [f32; 3],
        pub fuel_used: f32,
    }
}

easel_net_core::data! {
    /// `sendInput({ x, z, up })`.
    pub struct Held {
        pub x: f32,
        pub z: f32,
        pub up: bool,
    }
}

struct Fly {
    speed: f32,
}

impl Movement for Fly {
    type State = Flight;
    type Input = Held;

    fn step(&self, mover: &mut Mover, state: &mut Flight, input: &Held) {
        // Whatever arrives here, nobody gets faster than this.
        let (x, z) = (input.x.clamp(-1.0, 1.0), input.z.clamp(-1.0, 1.0));
        let has_fuel = state.fuel_used < 5.0;
        let dt = mover.dt();
        let y = if input.up && has_fuel { 1.0 } else { -0.5 };
        if input.up && has_fuel {
            state.fuel_used += dt;
        } else if mover.is_grounded() {
            state.fuel_used = 0.0;
        }
        let wanted = math::scale([x, y, z], self.speed);
        // Faster by a part of what is missing: a tenth in a step of 1/60 of a second, and a fifth in one of 1/30.
        state.velocity = math::add(state.velocity, math::scale(math::sub(wanted, state.velocity), 6.0 * dt));
        mover.set_push_force(100.0);
        mover.walk(math::scale(state.velocity, dt));
    }
}
```

With `movements.movement("fly", |_: &Settings| Fly { speed: 6.0 });` in `register`, the character has the Predicted Movement `fly`. Its object needs a Character
Controller and a Collider. `crates/easel-net-core/src/walk.rs` is the ready-made one, as another example.

| `Mover`                    | What it does                                                                                                                                         |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `walk(delta)`              | Moves by some metres, around obstacles, over steps and along with what it stands on. Gives how far it got. Call it once in each step, also with zero |
| `position()`, `rotation()` | Where it is in the world                                                                                                                             |
| `set_rotation(rotation)`   | Turns it. `math::from_yaw(radians)` makes a rotation                                                                                                 |
| `is_grounded()`            | Whether it stood on something after the last `walk`, also that of the step before                                                                    |
| `gravity()`, `up()`        | Metres per second squared, with the Gravity Scale of the Character Controller, and the direction against it                                          |
| `set_push_force(newton)`   | How hard it pushes. 0 at the start of each step                                                                                                      |
| `dt()`                     | Seconds that a step takes: 1/60, or 1/30 with a [Tick rate](multiplayer.md#tick-rate) of 30                                                          |

The rules, which keep both sides together:

- `step` goes on by `mover.dt()` seconds, which never changes while a game runs. It often runs again for the same moment, so it only moves the character
  and changes the state: no messages, no files, no counters somewhere else. Older code uses the constant `STEP`, 1/60, which is wrong in a game with 30 steps
  a second. The compiler warns of it.
- **No randomness, no clock, no `HashMap` that you go through, no `static`.** All that a step depends on is the place, the state, the input and what
  `mover` says.
- **No `sin`, `cos`, `tan`, `powf` or `exp` of Rust**: these give other digits on other computers. `easel_net_core::math` has `sin_cos` and rotations that do not, and
  the crate `libm` has the rest. `+`, `-`, `*`, `/` and `sqrt` are the same everywhere.
- Fields of `data!` can be `f32`, `Option<f32>`, `bool`, `i32`, `u32` and `[f32; 3]`. A field of the input that a game left out, or that is something else, gets
  its default, and numbers are never infinite. Check their size: a modified game can send anything.
- `guess(&self, last)` says what the server goes on with while an input is late. By default the player still holds down the same. Leave out what should
  happen once, as the ready-made one does with `jump`.
- The settings are fields of components: `settings.component("doors:lift")["speed"].as_f64()` for a component that a [package](rust-server.md#extending-it) adds.
  A game has no components of its own, so give each kind a name and its numbers in `register`.

### On the server

A behaviour can still be on the object and look at it, but does not move it: `move_character` and `jump` do nothing for it, and `world.input(id)` is null, as only the movement gets the
input.

| `World`                            | What it does                                                                                                            |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `teleport(id, position, rotation)` | Puts it somewhere, with a new state. Its game shows it there at once                                                    |
| `movement_state::<State>(id)`      | The state of now. `easel_net_server::movement::Moving` with `vertical_speed` is that of `easel-net/walk`                |
| `set_movement_state(id, &state)`   | Changes it, for example to throw the character into the air. Its game hears of it after the latency and corrects itself |

For the types of `server/movement/` in `server/src/main.rs`, add `game-movement = { path = "movement" }` to `[dependencies]` of `server/Cargo.toml`.

### In a package

A package brings its movement as the crate `<package>-movement` in its `server/` folder, beside or without `<package>-server`, with a function
`register(movements: &mut Movements)` as above. The rest is as for [server code](server-code.md#files), with `"uses": ["programs"]`. Its names get
that of the package in front: `movements.path("lift", …)` of `doors` is `doors/lift`. The server code of the package can use the crate by
`path = "../doors-movement"`.

## What builds it

Predicted movement runs as WebAssembly, in games that are played alone too. **Play**, **Build Game**, `npm run dev` and `npm run build` put it in `public/easel-net/movement.wasm`, if a scene or prefab in `public/` or of
a package has a Predicted Movement, or a script has a function `predictedUpdate`. A finished file comes with this package, so that needs no Rust. The file is about 1.2 MB, 0.4 MB
compressed, and only games that need it load it. Do not commit it: making it adds `/public/easel-net/` to the `.gitignore` of the
project.

A game with [a server in Rust](rust-server.md) gets one that is compiled from `server/`, with its own movements and those of its packages. That takes a minute or two the first time, and a moment if nothing changed:

- It needs [Rust](https://rustup.rs), like the server. What it needs beside that, `rustup target add wasm32-unknown-unknown`, is installed by itself if Rust came from rustup.
- **Play** waits for it as for the server. If it cannot be built, a notification says why, and the game starts without prediction.
- `npm run build` and **Build Game** stop with the reason. `npm run dev` prints it and goes on. For these two commands, the game needs an `easel-packages.mjs` of a recent Easel:
  **Get What It Needs…** in the Package Manager updates it. Without that, use the file that the last Play made.
- After a change in `server/movement/`, close all games, stop the server if you started it yourself, and press Play again. With `npm run dev`, restart both.

The game and the server each know which code and which scene they were made of. If those differ, the game says so in the console, **does not predict**, and
shows its character where the server says. The reason is mostly a scene that was not saved, or a server that was not started again.
In [another scene](scripts.md#another-scene), prediction begins anew by itself, shortly after the character is there. That is another object, so its fields with
`@predicted` have their first values.

`server/crates/` has two more crates for this. `easel-movements` lists what the game and its packages add, and is written by Easel. `easel-net-page` is what becomes WebAssembly.

## Late and lost inputs

Each input belongs to one step of the server. The game sends the inputs of all steps that have no answer yet, about 30 times a second, so a lost packet costs nothing. It stays a few
steps ahead, so that they are there in time.

If one is late, the server goes on with a guess, and takes the character back once the input arrives. After `lateInputs` seconds in `server.json`, `0.3` by default and 1 at most, it does not
wait anymore, and that step stays as it was guessed. Higher is kinder to bad connections; lower means that others see less of what is corrected later.

A player cannot save up inputs: there is one for each step of the server, whatever they send, and what came first counts. A modified game can hold its inputs back to move up to `lateInputs` seconds
later than it says, which others see as a small jump.

## Without a server

A game that is not connected runs the same movement alone, so the same scripts and prefabs work for a single player. Lifts and doors move by the time of the game, and the character pushes networked
objects with a Dynamic Rigidbody. `entity.network.set('openedAt', app.network.time)` opens a door there. After `entity.setPosition(…)`, call `entity.network.teleport()`.

## What is not possible yet

- Predicting anything other than characters and paths, such as crates, vehicles with a Rigidbody or projectiles.
- Objects that turn their Collider on or off, or change its size.
- Undoing the latency for shots: calls are not checked against where things were when a player saw them.
- Other shapes than one convex Collider for the character, as for every Character Controller.
- Choosing another state for the game than for the server. What only is for looks, such as dust, goes into a script.
- If a lift comes down on a character that cannot get away, it is pushed out sideways, by up to about a metre.
