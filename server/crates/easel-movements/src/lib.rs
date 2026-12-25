//! The predicted movement of this game and its packages. Written by the package Multiplayer of Easel, so
//! changes are lost.

use easel_net_core::Movements;

/// Both the server and the page of a game use this, so they move characters alike.
pub fn movements() -> Movements {
    Movements::of_code(env!("EASEL_MOVEMENTS_CODE"))
}
