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
mod packer;
mod server;

pub use app::App;
pub use easel_net::{transport, Relay, ServerTransport};
#[allow(deprecated)]
pub use easel_net_core::{
    json, math, movement, Authority, Behaviour, Component, Config, Game, Movement, Movements,
    Mover, ObjectId, Package, Packages, Path, PlayerId, PlayerInfo, Pose, RayHit, Result, Scope,
    Scripts, Settings, Spawn, System, Value, View, World, TICK_RATE,
};
pub use server::Server;

/// What the page of a game runs, for tests that compare it with the server.
#[doc(hidden)]
pub mod page {
    pub use easel_movements::movements;
    pub use easel_net::SpawnData;
    pub use easel_net_core::page::Page;
    pub use easel_net_core::TickRate;
}
