//! The server's side of predicted characters. Each input belongs to one step of the server, and so does
//! each step to one input. While one is late, the server goes on with a guess. If it still comes in time,
//! the character is taken back to that step and goes on from there with what the player really did. So a
//! player never gets more steps than time has passed, and a late packet corrects nobody.

use crate::kinds::script_state;
use crate::map::{Map, Outcome, Place, Stand, Tick};
use crate::movement::AnyMovement;
use crate::rate::TickRate;
use easel_net::math::{Quat, Vec3};
use easel_net::packet::{Answer, Inputs};
use easel_net::{ObjectId, Value};
use std::collections::{BTreeMap, VecDeque};

/// Inputs for steps further away than this are not taken, in seconds.
const MAX_AHEAD: f32 = 1.0;
/// Seconds without a packet after which a game may have stopped to predict.
const SILENCE: f32 = 0.5;

/// A character before a step.
#[derive(Clone)]
struct Moment {
    tick: Tick,
    stand: Stand,
    state: Vec<u32>,
}

pub struct Predicted {
    rate: TickRate,
    movement: Box<dyn AnyMovement>,
    /// The first is final: all inputs before it are there, or came too late. The last is now.
    moments: VecDeque<Moment>,
    /// Those of steps that are not final, and of steps to come.
    inputs: BTreeMap<Tick, Vec<u32>>,
    /// The last input before those, with its step.
    before: Option<(Tick, Vec<u32>)>,
    /// The newest step that an input came for. None if its player does not predict.
    newest: Option<Tick>,
    /// The step in which the last of them came.
    heard: Tick,
    /// The first step that ran with a guess, and has its input now.
    changed: Option<Tick>,
    is_jumped: bool,
    /// Steps whose input came too late or never.
    pub lost: u64,
    /// Steps that ran again.
    pub repeated: u64,
}

impl Predicted {
    pub fn new(
        movement: Box<dyn AnyMovement>,
        tick: Tick,
        (position, rotation): Place,
        rate: TickRate,
    ) -> Self {
        let state = movement.first_state();
        let stand = Stand {
            position,
            rotation,
            is_grounded: false,
            ground: 0,
        };
        Self {
            rate,
            movement,
            moments: [Moment { tick, stand, state }].into(),
            inputs: BTreeMap::new(),
            before: None,
            newest: None,
            heard: tick,
            changed: None,
            is_jumped: false,
            lost: 0,
            repeated: 0,
        }
    }

    fn now(&self) -> &Moment {
        self.moments.back().expect("there is always one")
    }

    pub fn place(&self) -> (Vec3, Quat) {
        let Stand {
            position, rotation, ..
        } = self.now().stand;
        (position, rotation)
    }

    pub fn is_grounded(&self) -> bool {
        self.now().stand.is_grounded
    }

    /// It belongs to someone else now.
    pub fn forget_inputs(&mut self) {
        self.settle();
        self.inputs.clear();
        self.before = None;
        self.newest = None;
    }

    /// Makes what is now final, so that no late input changes it.
    fn settle(&mut self) {
        self.moments.drain(..self.moments.len() - 1);
        self.changed = None;
        let now = self.now().tick;
        self.inputs = self.inputs.split_off(&now);
    }

    /// Code of the server puts it somewhere.
    pub fn put(&mut self, (position, rotation): Place, is_jump: bool) {
        self.settle();
        let now = self.moments.back_mut().expect("there is always one");
        now.stand.position = position;
        now.stand.rotation = rotation;
        if is_jump {
            now.stand.is_grounded = false;
            now.stand.ground = 0;
            now.state = self.movement.first_state();
            self.is_jumped = true;
        }
    }

    pub fn state(&self) -> &[u32] {
        &self.now().state
    }

    /// The state as the numbers of a script, if that is what moves it.
    pub fn script_state(&self, name: &str) -> Option<Vec<f32>> {
        let is_same = self.movement.script() == Some(name);
        script_state(&*self.movement, self.state()).filter(|_| is_same)
    }

    /// Code of the server changes the state of its movement.
    pub fn set_state(&mut self, state: Vec<u32>) {
        if state.len() == self.movement.state_size() {
            self.settle();
            self.moments.back_mut().expect("there is always one").state = state;
        }
    }

    /// The game sent what its player holds down in the way of those that do not predict. If it predicted
    /// until now, that failed.
    pub fn stop_if_silent(&mut self) {
        if self.newest.is_some() && self.now().tick > self.heard + self.rate.steps(SILENCE) {
            self.forget_inputs();
        }
    }

    /// Gives whether these are the first, so that its game predicts from now on.
    pub fn receive(&mut self, inputs: Inputs) -> bool {
        if inputs.size != self.movement.input_size() {
            return false; // of a game with other movement
        }
        let now = self.now().tick;
        let last = now + self.rate.steps(MAX_AHEAD);
        self.heard = now;
        let is_first = self.newest.is_none();
        let first_open = self.moments[0].tick;
        if self.newest.is_none() {
            self.newest = Some(first_open);
            for tick in first_open..inputs.first.min(last) {
                self.inputs
                    .insert(tick, self.movement.read_input(&Value::Null));
            }
        }
        let mut tick = inputs.first;
        for (count, input) in inputs.runs {
            for _ in 0..count {
                if tick > last {
                    return is_first;
                }
                // What came first counts, so nobody can change their mind.
                if tick >= first_open && !self.inputs.contains_key(&tick) {
                    self.inputs.insert(tick, input.clone());
                    self.newest = self.newest.max(Some(tick));
                    if tick < now {
                        self.changed = Some(self.changed.map_or(tick, |other| other.min(tick)));
                    }
                }
                tick = tick.saturating_add(1);
            }
        }
        is_first
    }

    /// * `window` - Steps that an input can be late.
    fn input(&self, tick: Tick, window: Tick) -> Vec<u32> {
        if let Some(input) = self.inputs.get(&tick) {
            return input.clone();
        }
        let earlier = self.inputs.range(..tick).next_back();
        let last = earlier
            .map(|(&at, input)| (at, input))
            .or(self.before.as_ref().map(|(at, input)| (*at, input)));
        match last {
            Some((at, input)) if tick - at <= window => self.movement.guess(input),
            // Nobody is there anymore.
            _ => self.movement.read_input(&Value::Null),
        }
    }

    /// Runs the step of now, after those that late inputs changed.
    ///
    /// * `held` - What the player holds down, for one whose game does not predict.
    pub fn step(&mut self, map: &mut Map, id: ObjectId, window: Tick, held: &Value) -> Outcome {
        let now = self.now().tick;
        if self.newest.is_none() {
            self.inputs.insert(now, self.movement.read_input(held));
        }
        if let Some(changed) = self.changed.take() {
            let keep = (changed - self.moments[0].tick) as usize + 1;
            self.moments.truncate(keep);
            for _ in changed..now {
                self.repeated += 1;
                self.go_on(map, id, window);
            }
        }
        let outcome = self.go_on(map, id, window);
        while self.moments.len() > 1 {
            let tick = self.moments[0].tick;
            match self.inputs.remove(&tick) {
                Some(input) => self.before = Some((tick, input)),
                None if now + 1 - tick > window => self.lost += 1,
                None => break,
            }
            self.moments.pop_front();
        }
        outcome
    }

    fn go_on(&mut self, map: &mut Map, id: ObjectId, window: Tick) -> Outcome {
        let mut next = self.now().clone();
        let input = self.input(next.tick, window);
        let Moment { tick, stand, state } = &mut next;
        let outcome = map.step(id, *tick, &*self.movement, stand, state, &input);
        next.tick += 1;
        self.moments.push_back(next);
        outcome
    }

    /// What its player has to know: where it was before the first step that is not final.
    pub fn answer(&mut self, id: ObjectId) -> Option<Answer> {
        let newest = self.newest?;
        let now = self.now().tick;
        let Moment { tick, stand, state } = &self.moments[0];
        let margin = i64::from(newest) - i64::from(now);
        let mut words: Vec<u32> = Vec::with_capacity(9 + state.len());
        words.extend(
            stand
                .position
                .iter()
                .chain(&stand.rotation)
                .map(|value| value.to_bits()),
        );
        words.extend([u32::from(stand.is_grounded), stand.ground]);
        words.extend(state);
        Some(Answer {
            id,
            tick: *tick,
            behind: (now - tick).min(255) as u8,
            margin: margin.clamp(-1000, 1000) as i16,
            is_jump: std::mem::take(&mut self.is_jumped),
            words,
        })
    }
}
