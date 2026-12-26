//! Predicted movement for the page of a game, which `prediction.js` calls. Only plain numbers and memory go
//! in and out, so nothing else is needed to build it than Cargo:
//! `cargo build --release -p easel-net-page --target wasm32-unknown-unknown`.
//!
//! The page asks for memory with [`take`], writes a text or bytes there, and gives it away with the call.
//! What does not fit into the result of a call is then at [`answer`].
//!
//! It needs two functions of the page, in the module `easel`, which run the scripts that say how a character
//! moves. During their steps, the page calls those here that begin with `mover_`.

use easel_net_core::page::Page;
use easel_net_core::{
    json, math, Mover, ObjectId, Packages, ScriptedSteps, SpawnData, TickRate, Value, Vars,
};
use serde::Deserialize;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The components of packages, with the defaults of their fields.
const PACKAGES: &str = include_str!("../../easel-packages/packages.json");

struct State {
    page: Page,
    answer: Vec<u8>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static PROBLEM: RefCell<String> = const { RefCell::new(String::new()) };
    /// What takes a step in a script now.
    static MOVER: Cell<*mut Mover<'static>> = const { Cell::new(std::ptr::null_mut()) };
    static MOVED: Cell<[f32; 12]> = const { Cell::new([0.0; 12]) };
}

#[link(wasm_import_module = "easel")]
extern "C" {
    /// See [`ScriptedSteps::ready`]. Both are texts.
    fn script_ready(name: *const u8, name_size: usize, about: *const u8, size: usize) -> u32;
    /// See [`ScriptedSteps::step`]. It changes the state in its place.
    ///
    /// * `rate` - Steps per second. As a whole number, so that scripts get exactly the same `dt` as on a server.
    fn script_step(
        number: u32,
        state: *mut f32,
        states: usize,
        input: *const f32,
        inputs: usize,
        rate: u32,
    );
}

/// The page around this.
struct PageSteps;

impl ScriptedSteps for PageSteps {
    fn ready(&self, name: &str, about: &str) -> u32 {
        unsafe { script_ready(name.as_ptr(), name.len(), about.as_ptr(), about.len()) }
    }

    fn step(&self, number: u32, mover: &mut Mover, state: &mut [f32], input: &[f32]) {
        MOVER.set(std::ptr::from_mut(mover).cast());
        let (states, inputs, rate) = (state.len(), input.len(), mover.tick_rate());
        unsafe { script_step(number, state.as_mut_ptr(), states, input.as_ptr(), inputs, rate) };
        MOVER.set(std::ptr::null_mut());
    }
}

fn mover() -> &'static mut Mover<'static> {
    let mover = MOVER.get();
    assert!(
        !mover.is_null(),
        "The mover only works while predictedUpdate runs."
    );
    // `step` keeps it borrowed for this, and only one thing runs at a time.
    unsafe { &mut *mover }
}

fn moved(numbers: [f32; 12]) -> *const f32 {
    MOVED.set(numbers);
    MOVED.with(|moved| moved.as_ptr().cast())
}

/// Gives where 3 numbers are: how far it got.
#[no_mangle]
pub extern "C" fn mover_walk(x: f32, y: f32, z: f32) -> *const f32 {
    let mut numbers = [0.0; 12];
    numbers[..3].copy_from_slice(&mover().walk([x, y, z]));
    moved(numbers)
}

/// Gives where the 12 numbers of [`Mover::numbers`] are.
#[no_mangle]
pub extern "C" fn mover_about() -> *const f32 {
    moved(mover().numbers())
}

#[no_mangle]
pub extern "C" fn mover_turn(x: f32, y: f32, z: f32, w: f32) {
    mover().set_rotation([x, y, z, w]);
}

#[no_mangle]
pub extern "C" fn mover_turn_to(yaw: f32) {
    mover().set_rotation(math::from_yaw(yaw));
}

#[no_mangle]
pub extern "C" fn mover_push_force(newton: f32) {
    mover().set_push_force(newton);
}

/// What is asked rarely, as JSON.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
enum Request {
    /// Reads a scene, and forgets everything before it.
    ///
    /// * `tick_rate` - Steps per second. The answer says which one it takes, as only some work.
    Start {
        scene: String,
        #[serde(rename = "tickRate", default = "usual_tick_rate")]
        tick_rate: f64,
    },
    Spawn {
        object: SpawnData,
    },
    Despawn {
        id: ObjectId,
    },
    Vars {
        id: ObjectId,
        vars: Vars,
    },
    /// * `time` - Of the server when something that is sent now arrives.
    Predict {
        object: SpawnData,
        time: f64,
    },
    Stop {
        id: ObjectId,
    },
    /// Which code and scene these are, as a server says it of a predicted character.
    Code,
}

fn usual_tick_rate() -> f64 {
    TickRate::default().per_second().into()
}

fn with<T>(action: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|state| {
        action(state.get_or_insert_with(|| {
            std::panic::set_hook(Box::new(|info| PROBLEM.set(info.to_string())));
            State {
                page: Page::new(easel_movements::movements(), &Packages::new(PACKAGES)),
                answer: Vec::new(),
            }
        }))
    })
}

impl State {
    fn give(&mut self, bytes: Vec<u8>) -> usize {
        self.answer = bytes;
        self.answer.len()
    }

    fn give_numbers(&mut self, numbers: impl IntoIterator<Item = f32>) {
        let bytes = numbers.into_iter().flat_map(f32::to_le_bytes);
        self.answer = bytes.collect();
    }

    fn ask(&mut self, request: Request) -> easel_net_core::Result<Value> {
        let page = &mut self.page;
        Ok(match request {
            Request::Start { scene, tick_rate } => {
                let rate = TickRate::new(tick_rate);
                let missing = page.start(&scene, rate)?;
                json!({ "missing": missing, "tickRate": rate.per_second() })
            }
            Request::Spawn { object } => json!({ "missing": page.spawn(&object)? }),
            Request::Despawn { id } => {
                page.despawn(id);
                Value::Null
            }
            Request::Vars { id, vars } => {
                page.set_vars(id, vars);
                Value::Null
            }
            Request::Predict { object, time } => {
                // Without a server, nobody says anything else.
                let own = object.predicted.as_ref().map(|_| page.code());
                let differs = own != object.predicted;
                let is_done = !differs && page.predict(&object, time)?;
                json!({ "differs": differs, "predicts": is_done })
            }
            Request::Stop { id } => {
                page.stop(id);
                Value::Null
            }
            Request::Code => json!({ "code": page.code() }),
        })
    }
}

/// Memory for a text or bytes.
#[no_mangle]
pub extern "C" fn take(size: usize) -> *mut u8 {
    Box::leak(vec![0; size].into_boxed_slice()).as_mut_ptr()
}

/// # Safety
/// It has to be memory of [`take`], with the same size, that was not given back yet.
unsafe fn given(at: *mut u8, size: usize) -> Vec<u8> {
    Vec::from_raw_parts(at, size, size)
}

/// Where the answer of the last call is.
#[no_mangle]
pub extern "C" fn answer() -> *const u8 {
    with(|state| state.answer.as_ptr())
}

/// After a call that did not come back: what went wrong, as a text. Gives its size, and [`problem_at`]
/// where it is.
#[no_mangle]
pub extern "C" fn problem() -> usize {
    PROBLEM.with_borrow(String::len)
}

#[no_mangle]
pub extern "C" fn problem_at() -> *const u8 {
    PROBLEM.with_borrow(|text| text.as_ptr())
}

/// Takes a [`Request`] and gives the size of the answer, which is JSON.
///
/// # Safety
/// See [`given`].
#[no_mangle]
pub unsafe extern "C" fn ask(at: *mut u8, size: usize) -> usize {
    let request = given(at, size);
    with(|state| {
        let result = serde_json::from_slice(&request)
            .map_err(Into::into)
            .and_then(|request| state.ask(request));
        let answer = result.unwrap_or_else(|error| json!({ "error": error.to_string() }));
        state.give(answer.to_string().into_bytes())
    })
}

/// Says which scripts of the game move characters, before a scene is there.
///
/// # Safety
/// See [`given`].
#[no_mangle]
pub unsafe extern "C" fn add_scripts(at: *mut u8, size: usize) {
    let described = String::from_utf8_lossy(&given(at, size)).into_owned();
    with(|state| {
        let result = state.page.add_scripts(&described, Rc::new(PageSteps));
        result.expect("The page describes its scripts as this expects it");
    });
}

/// What a script keeps between its steps. Gives how many numbers.
#[no_mangle]
pub extern "C" fn state(id: ObjectId) -> usize {
    with(|state| {
        let own = state.page.predictor(id);
        let numbers = own.map_or(Vec::new(), |own| own.script_state());
        let count = numbers.len();
        state.give_numbers(numbers);
        count
    })
}

/// Changes that, in a game without a server.
///
/// # Safety
/// See [`given`].
#[no_mangle]
pub unsafe extern "C" fn set_state(id: ObjectId, at: *mut u8, size: usize) {
    let bytes = given(at, size);
    let numbers = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let numbers: Vec<f32> = numbers.collect();
    with(|state| state.page.set_script_state(id, &numbers));
}

/// Gives the contents of a file that was missing, or nothing if there is no such file.
///
/// # Safety
/// See [`given`].
#[no_mangle]
pub unsafe extern "C" fn add_file(path: *mut u8, path_size: usize, at: *mut u8, size: usize) {
    let path = String::from_utf8_lossy(&given(path, path_size)).into_owned();
    let bytes = given(at, size);
    with(|state| state.page.add_file(&path, bytes));
}

/// Takes a packet of the server. Gives how many metres it moved a predicted character, or -1 if it said
/// nothing about one.
///
/// # Safety
/// See [`given`].
#[no_mangle]
pub unsafe extern "C" fn receive(at: *mut u8, size: usize) -> f32 {
    let packet = given(at, size);
    with(|state| {
        let correction = state.page.receive(&packet);
        correction.map_or(-1.0, |(_, correction)| correction.moved)
    })
}

/// Takes a step of a character with what its player holds down, as JSON.
///
/// # Safety
/// See [`given`].
#[no_mangle]
pub unsafe extern "C" fn advance(id: ObjectId, at: *mut u8, size: usize) {
    let input = serde_json::from_slice(&given(at, size)).unwrap_or_default();
    with(|state| state.page.advance(id, &input));
}

/// Makes the packet with what the player held down. Gives its size, or 0 if there is nothing to send.
#[no_mangle]
pub extern "C" fn inputs(id: ObjectId) -> usize {
    with(|state| {
        let packet = state.page.inputs(id).unwrap_or_default();
        state.give(packet)
    })
}

/// Where to show a character: 3 numbers for the position, 4 for the rotation, and 1 if it stands. False
/// if it is not predicted.
///
/// * `alpha` - How far it is from the last step to the next, from 0 to 1.
/// * `dt` - Seconds since it was shown last.
/// * `other` - The time at which the game shows the objects of others.
#[no_mangle]
pub extern "C" fn show(id: ObjectId, alpha: f32, dt: f32, other: f64) -> bool {
    with(|state| {
        let shown = state.page.show(id, alpha, dt, other);
        let is_grounded = state
            .page
            .predictor(id)
            .is_some_and(|own| own.is_grounded());
        let Some((position, rotation)) = shown else {
            return false;
        };
        let numbers = position.into_iter().chain(rotation);
        state.give_numbers(numbers.chain([f32::from(u8::from(is_grounded))]));
        true
    })
}

/// The time at which a predicted character is shown, or -1.
#[no_mangle]
pub extern "C" fn shown_time(id: ObjectId, alpha: f32) -> f64 {
    with(|state| state.page.predictor(id).map_or(-1.0, |own| own.time(alpha)))
}

/// Where an object with a path is at a time, as 7 numbers. False if it has none.
#[no_mangle]
pub extern "C" fn path(id: ObjectId, time: f64) -> bool {
    with(|state| match state.page.path(id, time) {
        Some((position, rotation)) => {
            state.give_numbers(position.into_iter().chain(rotation));
            true
        }
        None => false,
    })
}

/// Says where an object is now, in a game without a server. It is told by packets otherwise.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn see(
    id: ObjectId,
    time: f64,
    x: f32,
    y: f32,
    z: f32,
    a: f32,
    b: f32,
    c: f32,
    w: f32,
) {
    with(|state| state.page.see(id, time, ([x, y, z], [a, b, c, w])));
}

/// Moves what stands on something with a path, as that is shown ahead of others. Takes where it was, and
/// gives where to show it, as 7 numbers. False if that is the same.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn carry(
    id: ObjectId,
    x: f32,
    y: f32,
    z: f32,
    a: f32,
    b: f32,
    c: f32,
    w: f32,
    time: f64,
    shown: f64,
    dt: f32,
) -> bool {
    with(|state| {
        match state
            .page
            .carry(id, ([x, y, z], [a, b, c, w]), time, shown, dt)
        {
            Some((position, rotation)) => {
                state.give_numbers(position.into_iter().chain(rotation));
                true
            }
            None => false,
        }
    })
}

/// What characters pushed since the last call, in a game without a server: for each the number of the
/// object, 3 numbers for the velocity, and the force. Gives how many.
#[no_mangle]
pub extern "C" fn pushes() -> usize {
    with(|state| {
        let pushes = state.page.take_pushes();
        let numbers = pushes.iter().flat_map(|push| {
            let [x, y, z] = push.velocity;
            [push.object as f32, x, y, z, push.force]
        });
        state.give_numbers(numbers);
        pushes.len()
    })
}
