//! All that objects of one game can move by: code in Rust, and `predictedUpdate` of scripts. The state and
//! the input of a script are only numbers here, which `rules/movement.js` turns into fields.

use crate::loader::Planned;
use crate::map::Mover;
use crate::movement::{finite, AnyMovement, Kind, Movements, Path, Settings};
use easel_net::{Result, Value};
use serde::Deserialize;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// Takes the steps of movements that are written in scripts. A server has an engine for that, and a game
/// the page around it.
pub trait ScriptedSteps {
    /// Gives a number for a script with some attributes, which [`ScriptedSteps::step`] takes.
    ///
    /// * `about` - What the scene has of the script, as in [`crate::World::scripts`].
    fn ready(&self, name: &str, about: &str) -> u32;

    /// Afterwards, the state has the numbers for the next step.
    fn step(&self, number: u32, mover: &mut Mover, state: &mut [f32], input: &[f32]);
}

/// What `rules/movement.js` says about a script.
#[derive(Deserialize)]
struct Described {
    name: String,
    state: Vec<Field>,
    input: Vec<Input>,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    /// What it is at first. Its length is that of the field.
    value: Vec<f32>,
}

#[derive(Deserialize)]
struct Input {
    #[serde(flatten)]
    field: Field,
    /// Whether it is not repeated while the next input is late.
    once: bool,
}

impl Field {
    /// Takes a number, `true` or `false`, or a vector as `[x, y, z]` or `{ x, y, z }`.
    fn read(&self, value: &Value) -> Option<Vec<f32>> {
        let number = |value: &Value| match value {
            Value::Bool(is_true) => Some(f32::from(u8::from(*is_true))),
            value => value
                .as_f64()
                .map(|number| number as f32)
                .filter(|n| n.is_finite()),
        };
        if self.value.len() == 1 {
            return Some(vec![number(value)?]);
        }
        let axes = ["x", "y", "z"].iter().enumerate();
        let axes = axes.map(|(index, axis)| number(value.get(index).or(value.get(axis))?));
        axes.collect()
    }

    fn read_or(&self, value: &Value) -> Vec<f32> {
        self.read(value).unwrap_or_else(|| self.value.clone())
    }
}

fn words(numbers: impl IntoIterator<Item = f32>) -> Vec<u32> {
    numbers.into_iter().map(|n| finite(n).to_bits()).collect()
}

fn numbers(words: &[u32]) -> Vec<f32> {
    words.iter().map(|&w| finite(f32::from_bits(w))).collect()
}

struct ScriptedMovement {
    about: Rc<Described>,
    steps: Rc<dyn ScriptedSteps>,
    /// What the scene has of the script.
    script: Value,
    /// Not before the first step, as a script can be what spawns the object.
    number: Cell<Option<u32>>,
}

impl AnyMovement for ScriptedMovement {
    fn state_size(&self) -> usize {
        self.about.state.iter().map(|field| field.value.len()).sum()
    }

    fn first_state(&self) -> Vec<u32> {
        let own = |field: &Field| {
            let in_scene = field.read(&self.script["attributes"][&field.name]);
            let default = &self.script["fields"][&field.name]["default"];
            in_scene.unwrap_or_else(|| field.read_or(default))
        };
        words(self.about.state.iter().flat_map(own))
    }

    fn input_size(&self) -> usize {
        let inputs = self.about.input.iter();
        inputs.map(|input| input.field.value.len()).sum()
    }

    fn read_input(&self, value: &Value) -> Vec<u32> {
        let inputs = self.about.input.iter().map(|input| &input.field);
        words(inputs.flat_map(|field| field.read_or(&value[&field.name])))
    }

    fn guess(&self, last: &[u32]) -> Vec<u32> {
        let mut last = last.iter().copied();
        let inputs = self.about.input.iter();
        let guessed = inputs.flat_map(|Input { field, once }| {
            let held: Vec<u32> = last.by_ref().take(field.value.len()).collect();
            match once {
                true => words(field.value.iter().copied()),
                false => held,
            }
        });
        guessed.collect()
    }

    fn step(&self, mover: &mut Mover, state: &mut Vec<u32>, input: &[u32]) {
        let number = self.number.get().unwrap_or_else(|| {
            let about = self.script.to_string();
            self.steps.ready(&self.about.name, &about)
        });
        self.number.set(Some(number));
        let mut next = numbers(state);
        self.steps.step(number, mover, &mut next, &numbers(input));
        *state = words(next);
    }

    fn script(&self) -> Option<&str> {
        Some(&self.about.name)
    }
}

/// The numbers of a state that a script has.
pub(crate) fn script_state(movement: &dyn AnyMovement, state: &[u32]) -> Option<Vec<f32>> {
    movement.script().map(|_| numbers(state))
}

pub(crate) fn state_of_script(numbers: &[f32]) -> Vec<u32> {
    words(numbers.iter().copied())
}

pub(crate) enum Made {
    Movement(Box<dyn AnyMovement>),
    Path(Box<dyn Path>),
}

#[derive(Clone)]
pub(crate) struct Kinds {
    movements: Movements,
    scripted: HashMap<String, Rc<Described>>,
    steps: Option<Rc<dyn ScriptedSteps>>,
    /// Is another one if anything about how things move is, as far as one can see it.
    code: String,
}

impl Kinds {
    pub fn new(movements: Movements) -> Self {
        Self {
            code: movements.code().to_string(),
            movements,
            scripted: HashMap::new(),
            steps: None,
        }
    }

    /// Adds the scripts that say how something moves.
    ///
    /// * `described` - As `Movements` in `rules/movement.js` describes them.
    pub fn add_scripts(&mut self, described: &str, steps: Rc<dyn ScriptedSteps>) -> Result<()> {
        let all: Vec<Described> = serde_json::from_str(described)?;
        if all.is_empty() {
            return Ok(());
        }
        let hash = described
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            });
        self.code = format!("{}-{hash:x}", self.movements.code());
        let named = all.into_iter().map(|one| (one.name.clone(), Rc::new(one)));
        self.scripted = named.collect();
        self.steps = Some(steps);
        Ok(())
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// What moves an object: what its Network Object says, or else a script on it. Empty for nothing.
    pub fn name_of<'a>(&self, part: &'a Planned) -> &'a str {
        let own = part.network.as_ref().map_or("", |own| &own.movement);
        if !own.is_empty() {
            return own;
        }
        let scripts = part.scripts.as_array().into_iter().flatten();
        let mut names = scripts.filter_map(|script| script["name"].as_str());
        let found = names.find(|name| self.scripted.contains_key(*name));
        found.unwrap_or_default()
    }

    /// Makes that for one object, or nothing if there is none.
    pub fn make(&self, part: &Planned) -> Option<Made> {
        let name = self.name_of(part);
        if let Some((about, steps)) = self.scripted.get(name).zip(self.steps.as_ref()) {
            let mut scripts = part.scripts.as_array().into_iter().flatten();
            let script = scripts.find(|script| script["name"] == name);
            return Some(Made::Movement(Box::new(ScriptedMovement {
                about: about.clone(),
                steps: steps.clone(),
                script: script.cloned().unwrap_or_default(),
                number: Cell::new(None),
            })));
        }
        let settings = Settings(&part.components);
        Some(match self.movements.get(name)? {
            Kind::Movement(make) => Made::Movement(make(&settings)),
            Kind::Path(make) => Made::Path(make(&settings)),
        })
    }
}
