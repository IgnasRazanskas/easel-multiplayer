//! The ready-made predicted movement: a character that walks and jumps. It is also the example for others.

use crate::map::Mover;
use crate::movement::{Movement, Movements, Settings};
use crate::physics::STEP;
use easel_net::math::{add, dot, from_yaw, scale};

/// What Easel calls the package, and so what its movement starts with.
const PACKAGE: &str = "easel-net";
const COMPONENT: &str = "easel-net:walk";

/// Adds what the package Multiplayer brings.
pub fn register(movements: &mut Movements) {
    movements.package(PACKAGE, |own| own.movement("walk", Walk::new));
}

/// What the component **Walk** says.
pub struct Walk {
    /// Metres per second.
    speed: f32,
    jump_speed: f32,
    /// Newton.
    push: f32,
}

crate::data! {
    /// What a character has beside its place.
    pub struct Moving {
        /// Metres per second, against gravity.
        pub vertical_speed: f32,
    }
}

crate::data! {
    /// `sendInput({ x, z, jump, yaw })`.
    pub struct Keys {
        /// Along the axes of the world, from -1 to 1.
        pub x: f32,
        pub z: f32,
        pub jump: bool,
        /// Where it looks, in degrees around the Y axis. It keeps its rotation without it.
        pub yaw: Option<f32>,
    }
}

impl Walk {
    fn new(settings: &Settings) -> Self {
        let own = settings.component(COMPONENT);
        let number =
            |name: &str, default: f32| own[name].as_f64().map_or(default, |value| value as f32);
        Self {
            speed: number("speed", 5.0),
            jump_speed: number("jumpSpeed", 5.0),
            push: number("push", 200.0),
        }
    }
}

impl Movement for Walk {
    type State = Moving;
    type Input = Keys;

    fn step(&self, mover: &mut Mover, state: &mut Moving, input: &Keys) {
        if let Some(yaw) = input.yaw {
            mover.set_rotation(from_yaw(yaw.to_radians()));
        }
        if input.jump && mover.is_grounded() {
            state.vertical_speed = self.jump_speed;
        }
        state.vertical_speed -= mover.gravity() * STEP;

        // Never faster than its speed, also diagonally and for a changed game.
        let size = (input.x * input.x + input.z * input.z).sqrt();
        let speed = if size > 1.0 {
            self.speed / size
        } else {
            self.speed
        };
        let sideways = [input.x * speed * STEP, 0.0, input.z * speed * STEP];
        let up = mover.up();
        let delta = add(sideways, scale(up, state.vertical_speed * STEP));
        mover.set_push_force(self.push);
        let moved = mover.walk(delta);

        let hit_ceiling = state.vertical_speed > 0.0 && dot(moved, up) < dot(delta, up) - 0.0001;
        if hit_ceiling || (mover.is_grounded() && state.vertical_speed < 0.0) {
            state.vertical_speed = 0.0;
        }
    }

    fn guess(&self, last: &Keys) -> Keys {
        Keys {
            jump: false,
            ..last.clone()
        }
    }
}
