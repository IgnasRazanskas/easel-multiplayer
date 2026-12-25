//! Runs an Easel game for many players. It reads the scenes and prefabs of the project, simulates
//! them with Rapier, and tells the games what changed. There is no PlayCanvas and no graphics card
//! involved, so it runs on any computer, and in the background of the game of a host.
//!
//! What is special about a game goes into a [`Game`] and into a [`Behaviour`] for each kind of
//! object:
//!
//! ```no_run
//! use easel_net_server::{App, Behaviour, Game, ObjectId, World};
//!
//! struct MyGame;
//! impl Game for MyGame {}
//!
//! struct Spinner;
//! impl Behaviour for Spinner {
//!     fn tick(&mut self, world: &mut World, id: ObjectId, _dt: f32) {
//!         let turned = easel_net_server::math::from_yaw(world.time() as f32);
//!         world.set_rotation(id, turned);
//!     }
//! }
//!
//! fn main() -> std::process::ExitCode {
//!     App::new(|| MyGame).behaviour("spinner", || Spinner).run()
//! }
//! ```

mod app;
mod companion;
mod config;
mod mesh;
mod physics;
mod scene;
mod server;
mod world;

pub use app::App;
pub use config::Config;
pub use easel_net::{
    json, math, transport, Authority, ObjectId, PlayerId, PlayerInfo, Relay, Result,
    ServerTransport, Value,
};
pub use physics::TICK_RATE;
pub use scene::Pose;
pub use server::{Behaviour, Game, Server};
pub use world::{RayHit, Spawn, World};
