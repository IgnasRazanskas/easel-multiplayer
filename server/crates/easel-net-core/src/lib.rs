//! The world of a game on a server, and the code that changes it. It reads the scenes and prefabs of
//! the project and simulates them with Rapier. How players are connected is not in here, but in
//! `easel-net-server`.
//!
//! Games use all of this through `easel-net-server`. The server code of a package uses this crate, and
//! starts with a function that says what it adds:
//!
//! ```
//! use easel_net_core::{Component, ObjectId, Package, PlayerId, Scope, Value};
//!
//! pub fn register(package: &mut Package) {
//!     package.component("doors:door", || Door { is_open: false });
//! }
//!
//! struct Door {
//!     is_open: bool,
//! }
//!
//! impl Component for Door {
//!     /// A script called `entity.network.scope('doors').call('push')`.
//!     fn rpc(&mut self, world: &mut Scope, id: ObjectId, _from: PlayerId, name: &str, _: &Value) {
//!         if name == "push" {
//!             self.is_open = !self.is_open;
//!             world.set_var(id, "isOpen", self.is_open); // doors/isOpen, whatever others call theirs
//!         }
//!     }
//! }
//! ```

mod code;
mod config;
mod files;
mod kinds;
mod level;
mod loader;
mod map;
mod mesh;
pub mod movement;
mod packages;
pub mod page;
mod predicted;
mod predictor;
mod physics;
mod rate;
mod scene;
mod scope;
mod simulation;
mod views;
mod walk;
mod world;

pub use easel_net::packet;
pub use code::{Behaviour, Code, Component, Contact, Game, Scripts, System};
pub use config::Config;
pub use easel_net::{
    json, math, Authority, ClientMessage, Error, ObjectId, PlayerId, PlayerInfo, Result,
    ServerMessage, SpawnData, Value, Vars,
};
pub use kinds::ScriptedSteps;
pub use map::{Mover, Push};
pub use movement::{Movement, Movements, Path, Settings};
pub use predictor::Correction;
pub use packages::{Package, Packages};
#[allow(deprecated)]
pub use physics::{RayHit, STEP, TICK_RATE};
pub use rate::TickRate;
pub use scene::Pose;
pub use scope::Scope;
pub use simulation::Simulation;
pub use views::View;
pub use world::{Audience, Hears, Place, Spawn, World};
