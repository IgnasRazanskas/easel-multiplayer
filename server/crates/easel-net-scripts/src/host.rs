//! What scripts can ask of the world. The page of a game that is played alone has the same functions, with the
//! same numbers and texts: `rules/local.js`. What has several numbers is in a buffer that both sides see.

use easel_net_core::{
    json, math, Mover, ObjectId, Place, PlayerInfo, Spawn, Value, View, World,
};
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::time::Instant;

/// How many numbers a function answers with at most.
const ANSWER: usize = 16;
/// How many the buffer has: behind an answer is the state and the input of a predicted step, at most as many
/// as `rules/movement.js` allows.
pub const BUFFER: usize = ANSWER + 96;

thread_local! {
    static WORLD: Cell<*mut World> = const { Cell::new(std::ptr::null_mut()) };
    static MOVER: Cell<*mut Mover<'static>> = const { Cell::new(std::ptr::null_mut()) };
    static NUMBERS: RefCell<[f64; BUFFER]> = const { RefCell::new([0.0; BUFFER]) };
    static ERRORS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Lets the functions below use this world while `action` runs.
pub fn with_world<T>(world: &mut World, action: impl FnOnce() -> T) -> T {
    let before = WORLD.replace(world);
    let result = action();
    WORLD.set(before);
    result
}

/// Lets the functions below move this character while `action` runs. The numbers of its step are in the
/// buffer then, and the state is what the script made of it afterwards.
pub fn with_mover<T>(
    mover: &mut Mover,
    state: &mut [f32],
    input: &[f32],
    action: impl FnOnce() -> T,
) -> T {
    write_from(ANSWER, state.iter().chain(input).copied());
    MOVER.set(std::ptr::from_mut(mover).cast());
    let result = action();
    MOVER.set(std::ptr::null_mut());
    NUMBERS.with_borrow(|numbers| {
        for (value, number) in state.iter_mut().zip(&numbers[ANSWER..]) {
            *value = *number as f32;
        }
    });
    result
}

/// What the scripts reported since the last time.
pub fn take_errors() -> Vec<String> {
    ERRORS.with_borrow_mut(std::mem::take)
}

/// Where the engine finds the buffer. It never moves while its thread runs.
pub fn buffer() -> *mut f64 {
    NUMBERS.with(|numbers| numbers.as_ptr().cast())
}

/// The arguments of a call.
pub trait Args {
    fn number(&mut self, index: usize) -> f64;
    fn text(&mut self, index: usize) -> String;
}

pub enum Answer {
    Nothing,
    Number(f64),
    Text(String),
    /// Thrown in the script.
    Error(String),
}

macro_rules! ops {
    ($($name:literal => $op:ident),* $(,)?) => {
        #[derive(Clone, Copy)]
        pub enum Op { $($op),* }
        pub const OPS: &[(&str, Op)] = &[$(($name, Op::$op)),*];
    };
}

ops! {
    "time" => Time,
    "scene" => Scene,
    "loadScene" => LoadScene,
    "now" => Now,
    "objects" => Objects,
    "describe" => Describe,
    "pose" => PoseOf,
    "setPosition" => SetPosition,
    "setRotation" => SetRotation,
    "setScale" => SetScale,
    "teleport" => Teleport,
    "velocity" => Velocity,
    "setVelocity" => SetVelocity,
    "impulse" => Impulse,
    "impulseAt" => ImpulseAt,
    "moveCharacter" => MoveCharacter,
    "jump" => Jump,
    "isGrounded" => IsGrounded,
    "raycast" => Raycast,
    "spawn" => SpawnPrefab,
    "nextSpawnPoint" => NextSpawnPoint,
    "despawn" => Despawn,
    "setOwner" => SetOwner,
    "setVar" => SetVar,
    "send" => Send,
    "input" => Input,
    "sceneObject" => SceneObject,
    "place" => PlaceOf,
    "loading" => Loading,
    "kick" => Kick,
    "setView" => SetView,
    "movementState" => MovementState,
    "setMovementState" => SetMovementState,
    "walk" => Walk,
    "mover" => About,
    "turn" => Turn,
    "turnTo" => TurnTo,
    "pushForce" => PushForce,
    "log" => Log,
    "error" => Error,
}

fn write(numbers: impl IntoIterator<Item = f32>) {
    write_from(0, numbers);
}

fn write_from(start: usize, numbers: impl IntoIterator<Item = f32>) {
    NUMBERS.with_borrow_mut(|buffer| {
        for (place, number) in buffer[start..].iter_mut().zip(numbers) {
            *place = f64::from(number);
        }
    });
}

fn flag(value: bool) -> Answer {
    Answer::Number(f64::from(u8::from(value)))
}

/// As the scripts get a player.
pub fn describe_player(player: &PlayerInfo) -> Value {
    json!({ "id": player.id, "name": player.name, "data": player.data })
}

fn describe_place(place: &Place) -> Answer {
    let about = json!({
        "name": place.name,
        "inside": place.inside,
        "position": place.position,
        "rotation": place.rotation,
    });
    Answer::Text(about.to_string())
}

pub fn call(op: Op, args: &mut impl Args) -> Answer {
    // These work while the files of the game start, too.
    match op {
        Op::Log => {
            println!("{}", args.text(0));
            return Answer::Nothing;
        }
        Op::Error => {
            let text = args.text(0);
            ERRORS.with_borrow_mut(|errors| errors.push(text));
            return Answer::Nothing;
        }
        Op::Now => {
            static START: OnceLock<Instant> = OnceLock::new();
            let start = START.get_or_init(Instant::now);
            return Answer::Number(start.elapsed().as_secs_f64() * 1000.0);
        }
        Op::Walk | Op::About | Op::Turn | Op::TurnTo | Op::PushForce => return move_with(op, args),
        _ => {}
    }
    let world = WORLD.get();
    if world.is_null() {
        let why =
            "The game does not run yet. Do this in a function of a script, such as serverStart.";
        return Answer::Error(why.into());
    }
    // Only one thing runs at a time, and `with_world` keeps it borrowed for this.
    let world = unsafe { &mut *world };
    let id = args.number(0) as ObjectId;
    let mut vector = |from: usize| [0, 1, 2].map(|axis| args.number(from + axis) as f32);
    match op {
        Op::Time => return Answer::Number(world.time()),
        Op::Scene => return Answer::Text(world.scene().to_string()),
        Op::LoadScene => {
            if let Err(error) = world.load_scene(&args.text(0)) {
                return Answer::Error(error.to_string());
            }
        }
        Op::Loading => {
            let players: Vec<Value> = world.loading().map(describe_player).collect();
            return Answer::Text(Value::Array(players).to_string());
        }
        Op::Objects => return Answer::Text(json!(world.objects()).to_string()),
        Op::Describe => {
            if !world.exists(id) {
                return Answer::Nothing;
            }
            let about = json!({
                "name": world.name(id),
                "owner": world.owner(id),
                "prefab": world.prefab(id),
                "scene": world.scene_id(id),
                "scripts": world.scripts(id),
            });
            return Answer::Text(about.to_string());
        }
        Op::PoseOf => {
            write(world.position(id));
            write_from(3, world.rotation(id));
            write_from(7, world.scale(id));
        }
        Op::SetPosition => world.set_position(id, vector(1)),
        Op::SetRotation => {
            let [x, y, z] = vector(1);
            world.set_rotation(id, [x, y, z, args.number(4) as f32]);
        }
        Op::SetScale => world.set_scale(id, vector(1)),
        Op::Teleport => {
            let (position, [x, y, z]) = (vector(1), vector(4));
            world.teleport(id, position, [x, y, z, args.number(7) as f32]);
        }
        Op::Velocity => write(world.velocity(id)),
        Op::SetVelocity => world.set_velocity(id, vector(1)),
        Op::Impulse => world.apply_impulse(id, vector(1)),
        Op::ImpulseAt => world.apply_impulse_at(id, vector(1), vector(4)),
        Op::MoveCharacter => world.move_character(id, vector(1)),
        Op::Jump => return flag(world.jump(id, args.number(1) as f32)),
        Op::IsGrounded => return flag(world.is_grounded(id)),
        Op::Raycast => {
            let (origin, direction) = (vector(0), vector(3));
            let (distance, exclude) = (args.number(6) as f32, args.number(7) as ObjectId);
            let exclude = (exclude != 0).then_some(exclude);
            let hit = world.raycast(origin, direction, distance, exclude);
            if let Some(hit) = &hit {
                NUMBERS.with_borrow_mut(|buffer| buffer[0] = f64::from(hit.object));
                write_from(1, [hit.distance]);
                write_from(2, hit.point);
                write_from(5, hit.normal);
            }
            return flag(hit.is_some());
        }
        Op::SpawnPrefab => {
            let position = vector(1);
            let turn = [4, 5, 6, 7].map(|index| args.number(index) as f32);
            let owner = args.number(8) as ObjectId;
            let mut spawn = Spawn::new(args.text(0)).at(position).owned_by(owner);
            if turn != [0.0; 4] {
                spawn = spawn.facing(turn);
            }
            return match world.spawn(spawn) {
                Ok(id) => Answer::Number(f64::from(id)),
                Err(error) => Answer::Error(error.to_string()),
            };
        }
        Op::NextSpawnPoint => return describe_place(&world.next_spawn_point()),
        Op::Despawn => world.despawn(id),
        Op::SetOwner => {
            world.set_owner(id, args.number(1) as ObjectId);
            return Answer::Number(f64::from(world.owner(id)));
        }
        Op::SetVar => world.set_var(id, &args.text(1), read(&args.text(2))),
        // The object, 'all', 'owner' or 'player', the player, the name, and the arguments.
        Op::Send => {
            let (name, value) = (args.text(3), read(&args.text(4)));
            match args.text(1).as_str() {
                "owner" => world.call_owner(id, &name, value),
                "player" => world.tell(args.number(2) as ObjectId, &name, value),
                _ if id == 0 => world.broadcast(&name, value),
                _ => world.call(id, &name, value),
            }
        }
        Op::Input => return Answer::Text(world.input(id).to_string()),
        Op::SceneObject => {
            let named = world.named(id, &args.text(1));
            return Answer::Number(f64::from(named.unwrap_or(0)));
        }
        Op::PlaceOf => {
            let place = world.place(id, &args.text(1));
            return place.map_or(Answer::Nothing, |place| describe_place(&place));
        }
        Op::Kick => world.kick(id, args.text(1)),
        // The player, 'own', 'object' or 'place', the object, and the place.
        Op::SetView => {
            let place = vector(3);
            let view = match args.text(1).as_str() {
                "object" => View::Object(args.number(2) as ObjectId),
                "place" => View::Place(place),
                _ => View::Own,
            };
            world.set_view(id, view);
        }
        Op::MovementState => {
            let state = world.script_state(id, &args.text(1));
            return state.map_or(Answer::Nothing, |state| {
                Answer::Text(json!(state).to_string())
            });
        }
        Op::SetMovementState => {
            let state: Vec<f32> = serde_json::from_str(&args.text(1)).unwrap_or_default();
            world.set_script_state(id, &state);
        }
        Op::Walk | Op::About | Op::Turn | Op::TurnTo | Op::PushForce => {}
        Op::Now | Op::Log | Op::Error => {}
    }
    Answer::Nothing
}

/// The functions of what moves a character during its step.
fn move_with(op: Op, args: &mut impl Args) -> Answer {
    let mover = MOVER.get();
    if mover.is_null() {
        let why = "The mover only works while predictedUpdate runs. Do not keep it.";
        return Answer::Error(why.into());
    }
    // `with_mover` keeps it borrowed for this, and only one thing runs at a time.
    let mover = unsafe { &mut *mover };
    let mut number = |index: usize| args.number(index) as f32;
    match op {
        Op::Walk => {
            let delta = [0, 1, 2].map(number);
            write(mover.walk(delta));
        }
        Op::Turn => mover.set_rotation([0, 1, 2, 3].map(number)),
        Op::TurnTo => mover.set_rotation(math::from_yaw(number(0))),
        Op::PushForce => mover.set_push_force(number(0)),
        _ => write(mover.numbers()),
    }
    Answer::Nothing
}

/// What the runtime made with `JSON.stringify`.
fn read(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_default()
}
