//! The player's side of a predicted character. It takes its steps at once, some ahead of the server, so
//! that each input is there when the server gets to its step. When the server says where the character
//! was, it takes that and repeats the steps since then. What that changes is shown smoothly.

use crate::kinds::{script_state, state_of_script};
use crate::map::{Map, Place, Push, Stand, Tick};
use crate::movement::AnyMovement;
use crate::rate::TickRate;
use easel_net::math::{add, distance, length, scale, sub, Quat, Vec3};
use easel_net::packet::{Answer, Inputs};
use easel_net::{ObjectId, Value};
use std::collections::VecDeque;

/// Seconds after which a third of a correction can still be seen.
const SMOOTHING: f32 = 0.1;
/// Corrections further than this are shown at once, in metres.
const SNAP: f32 = 3.0;
/// Answers to look at before it changes how far it is ahead, two seconds.
const ANSWERS: usize = 40;
/// How early three of four inputs should be there: at least one step, and at most as many as these seconds have.
const EARLY: f32 = 4.0 / 60.0;
/// It never gets further ahead of what the server answered, in seconds.
const MAX_OPEN: f32 = 2.0;
/// Seconds that it goes on at once when its inputs come too late.
const MAX_LEAP: f32 = 1.0 / 3.0;

struct Step {
    tick: Tick,
    input: Vec<u32>,
    stand: Stand,
    state: Vec<u32>,
    /// It may end somewhere else now that more is known about where things are.
    is_near_object: bool,
}

/// What an answer changed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Correction {
    /// Metres between the server and the prediction, at the same step.
    pub error: f32,
    /// Metres that the character moved now because of that.
    pub moved: f32,
}

pub struct Predictor {
    id: ObjectId,
    rate: TickRate,
    movement: Box<dyn AnyMovement>,
    /// The step to take next.
    tick: Tick,
    stand: Stand,
    state: Vec<u32>,
    /// Before the last step, to show it in between.
    previous: Place,
    open: VecDeque<Step>,
    answered: Tick,
    /// What is left to see of the last corrections.
    offset: Vec3,
    margins: Vec<i32>,
    /// Steps to take more or less than usual.
    extra: i32,
    /// There is no server, so nothing is ever corrected.
    is_alone: bool,
    /// What it pushed since somebody asked, without a server.
    pushes: Vec<Push>,
    /// How far it is shown from where it is, because what it stands on is.
    lag: Vec3,
}

impl Predictor {
    /// * `tick` - The step that the server will be at when an input that is sent now arrives.
    /// * `is_alone` - Whether there is no server.
    pub(crate) fn new(
        id: ObjectId,
        movement: Box<dyn AnyMovement>,
        tick: Tick,
        place: Place,
        is_alone: bool,
        rate: TickRate,
    ) -> Self {
        let state = movement.first_state();
        Self {
            id,
            rate,
            movement,
            tick: if is_alone { tick } else { tick + 2 },
            stand: Stand {
                position: place.0,
                rotation: place.1,
                is_grounded: false,
                ground: 0,
            },
            state,
            previous: place,
            open: VecDeque::new(),
            answered: 0,
            offset: [0.0; 3],
            margins: Vec::new(),
            extra: 0,
            is_alone,
            pushes: Vec::new(),
            lag: [0.0; 3],
        }
    }

    /// What a script keeps between its steps. Empty for a movement in Rust.
    pub fn script_state(&self) -> Vec<f32> {
        script_state(&*self.movement, &self.state).unwrap_or_default()
    }

    /// Changes that, without a server.
    pub fn set_script_state(&mut self, numbers: &[f32]) {
        if self.movement.script().is_some() && numbers.len() == self.state.len() {
            self.state = state_of_script(numbers);
        }
    }

    pub fn tick(&self) -> Tick {
        self.tick
    }

    pub fn place(&self) -> Place {
        (self.stand.position, self.stand.rotation)
    }

    /// What it stands on, or 0.
    pub fn ground(&self) -> ObjectId {
        self.stand.ground
    }

    /// The time of what [`Predictor::show`] shows, in seconds of the server.
    pub fn time(&self, alpha: f32) -> f64 {
        self.rate.seconds(self.tick) + f64::from((alpha - 1.0) * self.rate.dt())
    }

    pub(crate) fn take_pushes(&mut self) -> Vec<Push> {
        std::mem::take(&mut self.pushes)
    }

    pub fn is_grounded(&self) -> bool {
        self.stand.is_grounded
    }

    /// Takes one step, or now and then none or two, to stay in time with the server.
    pub(crate) fn advance(&mut self, map: &mut Map, input: &Value) {
        let input = self.movement.read_input(input);
        let steps = (1 + self.extra).max(0);
        self.extra = (self.extra + 1 - steps).min(0);
        let start = self.stand.position;
        self.previous = self.place();
        for _ in 0..steps {
            if self.open.len() >= self.rate.steps(MAX_OPEN) as usize {
                return; // the server does not answer
            }
            self.previous = self.place();
            let step = self.take(map, self.tick, input.clone());
            if !self.is_alone {
                self.open.push_back(step);
            }
            self.tick += 1;
        }
        // More steps than one are no reason to jump ahead.
        self.offset = sub(self.offset, sub(self.previous.0, start));
    }

    fn take(&mut self, map: &mut Map, tick: Tick, input: Vec<u32>) -> Step {
        let (stand, state) = (&mut self.stand, &mut self.state);
        let outcome = map.step(self.id, tick, &*self.movement, stand, state, &input);
        if self.is_alone {
            self.pushes.extend(outcome.pushes);
        }
        Step {
            tick,
            input,
            stand: self.stand.clone(),
            state: self.state.clone(),
            is_near_object: outcome.is_near_object,
        }
    }

    /// All inputs without an answer, as any packet can get lost.
    pub fn inputs(&self) -> Option<Inputs> {
        let first = self.open.front()?.tick;
        let mut runs: Vec<(u8, Vec<u32>)> = Vec::new();
        for step in &self.open {
            match runs.last_mut() {
                Some((count, input)) if *input == step.input && *count < u8::MAX => *count += 1,
                _ => runs.push((1, step.input.clone())),
            }
        }
        Some(Inputs {
            id: self.id,
            first,
            size: self.movement.input_size(),
            runs,
        })
    }

    /// The server says how the character was before a step. None if that is no news.
    pub(crate) fn receive(&mut self, map: &mut Map, answer: &Answer) -> Option<Correction> {
        if answer.tick <= self.answered || answer.words.len() != 9 + self.state.len() {
            return None;
        }
        self.answered = answer.tick;
        let number = |i: usize| f32::from_bits(answer.words[i]);
        let truth = Stand {
            position: [number(0), number(1), number(2)],
            rotation: [number(3), number(4), number(5), number(6)],
            is_grounded: answer.words[7] != 0,
            ground: answer.words[8],
        };
        let state = &answer.words[9..];
        let before = self.place();

        self.keep_time(answer.margin.into());
        let last = self.open.back().map(|step| step.input.clone());
        while self
            .open
            .front()
            .is_some_and(|step| step.tick + 1 < answer.tick)
        {
            self.open.pop_front();
        }
        let own = self
            .open
            .front()
            .filter(|step| step.tick + 1 == answer.tick);
        let error = own.map(|own| distance(own.stand.position, truth.position));
        let is_same = own.is_some_and(|own| own.stand == truth && own.state == state);
        if own.is_some() {
            self.open.pop_front();
        }
        if is_same && !self.open.iter().any(|step| step.is_near_object) {
            return Some(Correction::default());
        }

        self.stand = truth;
        self.state = state.to_vec();
        let now = answer.tick + Tick::from(answer.behind);
        let (is_late, in_time) = (now >= self.tick, now + self.rate.steps(EARLY));
        if is_late && self.tick < answer.tick {
            // This game stood still for a while, and the server went on without it.
            self.tick = in_time;
        }
        // Before its first step, the server went on without an input.
        let first = self.open.front().map_or(self.tick, |step| step.tick);
        let nothing = self.movement.read_input(&Value::Null);
        for tick in answer.tick..first {
            self.previous = self.place();
            self.take(map, tick, nothing.clone());
        }
        for i in 0..self.open.len() {
            let (tick, input) = (self.open[i].tick, self.open[i].input.clone());
            self.previous = self.place();
            self.open[i] = self.take(map, tick, input);
        }
        let change = sub(self.stand.position, before.0);
        let moved = length(change);
        self.offset = if answer.is_jump || moved > SNAP {
            [0.0; 3]
        } else {
            sub(self.offset, change)
        };
        if is_late {
            // The server still takes the inputs of all open steps, and guesses those that it does not have.
            let input = last.map_or(nothing, |input| self.movement.guess(&input));
            let start = self.previous.0;
            while self.tick < in_time {
                self.previous = self.place();
                let step = self.take(map, self.tick, input.clone());
                self.open.push_back(step);
                self.tick += 1;
            }
            self.offset = sub(self.offset, sub(self.previous.0, start));
            self.extra = 0;
            self.margins.clear();
        }
        Some(Correction {
            error: error.unwrap_or(moved),
            moved,
        })
    }

    /// Runs a step more or less when inputs reach the server too late or too early. A clock that is a bit
    /// too fast needs that every few seconds.
    fn keep_time(&mut self, margin: i32) {
        self.margins.push(margin);
        if self.margins.len() < ANSWERS {
            return;
        }
        self.margins.sort_unstable();
        // A lost packet makes some late whatever this does, and the server repairs that.
        let usual = self.margins[ANSWERS / 4];
        self.margins.clear();
        // Two steps, so that it stays in time if it gets a bit slower or faster than the server.
        if usual < 1 {
            self.extra = (2 - usual).min(self.rate.steps(MAX_LEAP) as i32);
        } else if usual > self.rate.steps(EARLY) as i32 {
            self.extra = 2 - usual;
        }
    }

    /// Where to show it.
    ///
    /// * `alpha` - How far it is from the last step to the next, from 0 to 1.
    /// * `dt` - Seconds since it was shown last.
    /// * `lag` - How far what it stands on is shown from where it is.
    pub fn show(&mut self, alpha: f32, dt: f32, lag: Vec3) -> Place {
        let rest = libm::expf(-dt / SMOOTHING);
        self.offset = scale(self.offset, rest);
        self.lag = add(lag, scale(sub(self.lag, lag), rest));
        let (from, _) = self.previous;
        let position = add(from, scale(sub(self.stand.position, from), alpha));
        (
            add(position, add(self.offset, self.lag)),
            self.rotation(alpha),
        )
    }

    fn rotation(&self, alpha: f32) -> Quat {
        crate::map::between(self.previous, self.place(), alpha).1
    }
}
