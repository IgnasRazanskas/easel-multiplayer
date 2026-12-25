//! The server code of the packages of this game. Written by the package Multiplayer of Easel, so changes
//! are lost.

use easel_net_core::Packages;

/// Each package comes after those that it needs.
pub fn packages() -> Packages {
    Packages::new(include_str!("../packages.json"))
}
