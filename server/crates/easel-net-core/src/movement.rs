//! Movement that a game predicts. The server runs this code, and the game of a player runs the same code
//! as WebAssembly, so a character reacts at once and the server still decides where it is.
//!
//! It has to give the same result on both sides, so it only depends on what it is given: no clock, no
//! random numbers, no variables outside of the state, and no `sin` of Rust, which is different on every
//! system. [`crate::math`] has one that is not.

pub use crate::walk::{Keys, Moving};

use crate::map::Mover;
use crate::packages::NULL;
use crate::scene::Pose;
use easel_net::math::Vec3;
use easel_net::{Value, Vars};
use std::collections::HashMap;
use std::sync::Arc;

/// How a character moves. `self` has the settings, which never change. What changes is in the state.
pub trait Movement: 'static {
    /// What the next step depends on, beside where the character is. Made with [`crate::data!`].
    type State: Data;
    /// What the player holds down during one step, from `entity.network.sendInput` of a script.
    type Input: Data;

    /// One step, which takes [`Mover::dt`] seconds. It is repeated from an older state whenever the server disagrees or
    /// an input is late, so it must not do anything else than to move the character and change the state.
    fn step(&self, mover: &mut Mover, state: &mut Self::State, input: &Self::Input);

    /// What the server does while an input is late: by default, the player still holds down the same.
    /// Leave out what happens once, such as a jump.
    fn guess(&self, last: &Self::Input) -> Self::Input {
        last.clone()
    }
}

/// Where a lift or a door is at each moment. The server and the games work it out by themselves, so
/// characters that touch it are never corrected.
pub trait Path: 'static {
    /// * `start` - Where the object is in the scene, or was spawned.
    /// * `vars` - Its variables. One can say since when a door is open, such as `openedAt`.
    /// * `time` - Of the server, in seconds. See [`crate::World::time`].
    fn place(&self, start: &Pose, vars: &Vars, time: f64) -> Pose;
}

/// Plain values that can be sent, kept for a while and compared. [`crate::data!`] implements it.
pub trait Data: Clone + Default + PartialEq + 'static {
    /// How many 32-bit words it takes.
    const SIZE: usize;
    fn write(&self, words: &mut Vec<u32>);
    fn read(words: &mut std::slice::Iter<u32>) -> Self;
    /// Takes fields by their names, and the default for what is missing or something else.
    fn from_json(value: &Value) -> Self;
}

/// A type that a field can have.
pub trait FieldValue: Sized {
    const SIZE: usize;
    fn write(&self, words: &mut Vec<u32>);
    fn read(words: &mut std::slice::Iter<u32>) -> Self;
    fn from_json(value: &Value) -> Self;
}

fn word(words: &mut std::slice::Iter<u32>) -> u32 {
    words.next().copied().unwrap_or(0)
}

/// Not for what a broken or modified game can send instead of a number.
pub(crate) fn finite(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

impl FieldValue for f32 {
    const SIZE: usize = 1;
    fn write(&self, words: &mut Vec<u32>) {
        words.push(self.to_bits());
    }
    fn read(words: &mut std::slice::Iter<u32>) -> Self {
        finite(f32::from_bits(word(words)))
    }
    fn from_json(value: &Value) -> Self {
        finite(value.as_f64().unwrap_or(0.0) as f32)
    }
}

/// For an input that the script can leave out.
impl FieldValue for Option<f32> {
    const SIZE: usize = 1;
    fn write(&self, words: &mut Vec<u32>) {
        words.push(self.unwrap_or(f32::NAN).to_bits());
    }
    fn read(words: &mut std::slice::Iter<u32>) -> Self {
        Some(f32::from_bits(word(words))).filter(|value| value.is_finite())
    }
    fn from_json(value: &Value) -> Self {
        let value = value.as_f64().map(|value| value as f32);
        value.filter(|value| value.is_finite())
    }
}

impl FieldValue for bool {
    const SIZE: usize = 1;
    fn write(&self, words: &mut Vec<u32>) {
        words.push(u32::from(*self));
    }
    fn read(words: &mut std::slice::Iter<u32>) -> Self {
        word(words) != 0
    }
    fn from_json(value: &Value) -> Self {
        value.as_bool().unwrap_or(false)
    }
}

impl FieldValue for u32 {
    const SIZE: usize = 1;
    fn write(&self, words: &mut Vec<u32>) {
        words.push(*self);
    }
    fn read(words: &mut std::slice::Iter<u32>) -> Self {
        word(words)
    }
    fn from_json(value: &Value) -> Self {
        value.as_f64().unwrap_or(0.0) as u32
    }
}

impl FieldValue for i32 {
    const SIZE: usize = 1;
    fn write(&self, words: &mut Vec<u32>) {
        words.push(*self as u32);
    }
    fn read(words: &mut std::slice::Iter<u32>) -> Self {
        word(words) as i32
    }
    fn from_json(value: &Value) -> Self {
        value.as_f64().unwrap_or(0.0) as i32
    }
}

impl FieldValue for Vec3 {
    const SIZE: usize = 3;
    fn write(&self, words: &mut Vec<u32>) {
        self.iter().for_each(|value| value.write(words));
    }
    fn read(words: &mut std::slice::Iter<u32>) -> Self {
        [f32::read(words), f32::read(words), f32::read(words)]
    }
    fn from_json(value: &Value) -> Self {
        [0, 1, 2].map(|axis| f32::from_json(&value[axis]))
    }
}

/// Makes a struct that is the state or the input of a [`Movement`]. Its fields can be `f32`, `Option<f32>`,
/// `bool`, `i32`, `u32` and `Vec3`, which is `[f32; 3]`.
///
/// ```
/// easel_net_core::data! {
///     /// What a player holds down.
///     pub struct Input {
///         pub x: f32,
///         pub z: f32,
///         pub jump: bool,
///     }
/// }
/// ```
#[macro_export]
macro_rules! data {
    ($(#[$about:meta])* $see:vis struct $name:ident {
        $($(#[$field_about:meta])* $field_see:vis $field:ident: $type:ty),* $(,)?
    }) => {
        $(#[$about])*
        #[derive(Clone, Debug, Default, PartialEq)]
        $see struct $name { $($(#[$field_about])* $field_see $field: $type),* }

        #[allow(unused_variables)]
        impl $crate::movement::Data for $name {
            const SIZE: usize = 0 $(+ <$type as $crate::movement::FieldValue>::SIZE)*;
            fn write(&self, words: &mut Vec<u32>) {
                $($crate::movement::FieldValue::write(&self.$field, words);)*
            }
            fn read(words: &mut std::slice::Iter<u32>) -> Self {
                Self { $($field: $crate::movement::FieldValue::read(words)),* }
            }
            fn from_json(value: &$crate::Value) -> Self {
                Self { $($field: $crate::movement::FieldValue::from_json(&value[stringify!($field)])),* }
            }
        }
    };
}

/// The settings of an object, for its movement: the components that packages describe, as Easel saved them.
pub struct Settings<'a>(pub(crate) &'a HashMap<String, Value>);

impl Settings<'_> {
    /// All fields of a component, with their defaults. Null if the object does not have it.
    pub fn component(&self, kind: &str) -> &Value {
        self.0.get(kind).unwrap_or(&NULL)
    }
}

/// A [`Movement`] whose state and input are only words, so that all kinds can be kept alike.
pub(crate) trait AnyMovement {
    fn state_size(&self) -> usize;
    /// What it is at first.
    fn first_state(&self) -> Vec<u32> {
        vec![0; self.state_size()]
    }
    fn input_size(&self) -> usize;
    fn read_input(&self, value: &Value) -> Vec<u32>;
    fn guess(&self, last: &[u32]) -> Vec<u32>;
    fn step(&self, mover: &mut Mover, state: &mut Vec<u32>, input: &[u32]);
    /// The name of the script that it is written in.
    fn script(&self) -> Option<&str> {
        None
    }
}

impl<M: Movement> AnyMovement for M {
    fn state_size(&self) -> usize {
        M::State::SIZE
    }

    fn input_size(&self) -> usize {
        M::Input::SIZE
    }

    fn read_input(&self, value: &Value) -> Vec<u32> {
        words_of(&M::Input::from_json(value))
    }

    fn guess(&self, last: &[u32]) -> Vec<u32> {
        words_of(&Movement::guess(self, &M::Input::read(&mut last.iter())))
    }

    fn step(&self, mover: &mut Mover, state: &mut Vec<u32>, input: &[u32]) {
        let mut own = M::State::read(&mut state.iter());
        Movement::step(self, mover, &mut own, &M::Input::read(&mut input.iter()));
        state.clear();
        own.write(state);
    }
}

pub(crate) fn words_of(data: &impl Data) -> Vec<u32> {
    let mut words = Vec::new();
    data.write(&mut words);
    words
}

type Make<T> = Arc<dyn Fn(&Settings) -> Box<T> + Send + Sync>;

#[derive(Clone)]
pub(crate) enum Kind {
    Movement(Make<dyn AnyMovement>),
    Path(Make<dyn Path>),
}

/// The predicted movement of a game and its packages, by the names that a Network Object has as its
/// **Predicted Movement**.
#[derive(Clone)]
pub struct Movements {
    /// The package that adds some now. Empty for the game.
    package: String,
    kinds: HashMap<String, Kind>,
    code: String,
}

impl Default for Movements {
    fn default() -> Self {
        Self::new()
    }
}

impl Movements {
    /// Has what the package Multiplayer brings, such as `easel-net/walk`.
    pub fn new() -> Self {
        let mut movements = Self {
            package: String::new(),
            kinds: HashMap::new(),
            code: String::new(),
        };
        crate::walk::register(&mut movements);
        movements
    }

    /// * `code` - Is another one if anything about how characters move is.
    pub fn of_code(code: &str) -> Self {
        Self {
            code: code.to_string(),
            ..Self::new()
        }
    }

    pub(crate) fn code(&self) -> &str {
        &self.code
    }

    /// Adds how characters move.
    ///
    /// * `name` - What a Network Object has as its Predicted Movement. For a package, its own name comes in
    ///   front, such as `easel-net/walk`.
    /// * `make` - Makes it for one object, with the settings of that.
    pub fn movement<M: Movement>(
        &mut self,
        name: &str,
        make: impl Fn(&Settings) -> M + Send + Sync + 'static,
    ) {
        let make = move |settings: &Settings| -> Box<dyn AnyMovement> { Box::new(make(settings)) };
        self.add(name, Kind::Movement(Arc::new(make)));
    }

    /// Adds where a kind of lift or door is at each moment.
    pub fn path<P: Path>(
        &mut self,
        name: &str,
        make: impl Fn(&Settings) -> P + Send + Sync + 'static,
    ) {
        let make = move |settings: &Settings| -> Box<dyn Path> { Box::new(make(settings)) };
        self.add(name, Kind::Path(Arc::new(make)));
    }

    /// Lets a package add its own, whose names get that of the package in front.
    pub fn package(&mut self, name: &str, register: impl FnOnce(&mut Movements)) {
        let before = std::mem::replace(&mut self.package, format!("{name}/"));
        register(self);
        self.package = before;
    }

    fn add(&mut self, name: &str, kind: Kind) {
        self.kinds.insert(format!("{}{name}", self.package), kind);
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Kind> {
        self.kinds.get(name)
    }
}
