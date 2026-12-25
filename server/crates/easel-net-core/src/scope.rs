use crate::world::{Spawn, World};
use easel_net::{ObjectId, PlayerId, Result, Value};
use std::ops::{Deref, DerefMut};

/// The [`World`] as a package sees it. It can do all that the world can, but its variables and calls
/// have the name of the package in front: `items` of the package `inventory` is `inventory/items` for
/// everyone else. So two packages, or a package and the game, can use the same names.
///
/// Scripts find them with `entity.network.scope('inventory')`. Others on the server can read them with
/// `world.var(id, "inventory/items")`.
pub struct Scope<'a> {
    world: &'a mut World,
    package: &'a str,
}

impl World {
    /// The world as a package sees it. A function that a package has for others starts with it, as it
    /// can be called with the world of the game or of another package:
    ///
    /// ```
    /// # use easel_net_core::{ObjectId, World};
    /// pub fn open(world: &mut World, door: ObjectId) {
    ///     let mut world = world.scope("doors");
    ///     world.set_var(door, "isOpen", true);
    /// }
    /// ```
    pub fn scope<'a>(&'a mut self, package: &'a str) -> Scope<'a> {
        Scope {
            world: self,
            package,
        }
    }
}

impl Scope<'_> {
    /// The name of the package.
    pub fn package(&self) -> &str {
        self.package
    }

    fn full(&self, name: &str) -> String {
        format!("{}/{name}", self.package)
    }

    /// A variable of the package on an object, or null.
    pub fn var(&self, id: ObjectId, name: &str) -> &Value {
        self.world.var(id, &self.full(name))
    }

    /// Sets a variable of the package in all games. No game can set it.
    pub fn set_var(&mut self, id: ObjectId, name: &str, value: impl Into<Value>) {
        self.world.set_var(id, &self.full(name), value);
    }

    /// Calls the scripts of an object in all games: `entity.network.scope(…).on('rpc:<name>', …)`.
    pub fn call(&mut self, id: ObjectId, name: &str, args: impl Into<Value>) {
        self.world.call(id, &self.full(name), args);
    }

    /// Calls them only in the game of its owner.
    pub fn call_owner(&mut self, id: ObjectId, name: &str, args: impl Into<Value>) {
        self.world.call_owner(id, &self.full(name), args);
    }

    /// Calls all games, about no object: `app.network.scope(…).on('rpc:<name>', …)`.
    pub fn broadcast(&mut self, name: &str, args: impl Into<Value>) {
        self.world.broadcast(&self.full(name), args);
    }

    /// Calls the game of one player, about no object.
    pub fn tell(&mut self, player: PlayerId, name: &str, args: impl Into<Value>) {
        self.world.tell(player, &self.full(name), args);
    }

    /// Creates a prefab in all games. The variables that it starts with are those of the package.
    pub fn spawn(&mut self, spawn: Spawn) -> Result<ObjectId> {
        self.world.spawn(spawn.in_scope(self.package))
    }
}

impl Deref for Scope<'_> {
    type Target = World;

    fn deref(&self) -> &World {
        self.world
    }
}

impl DerefMut for Scope<'_> {
    fn deref_mut(&mut self) -> &mut World {
        self.world
    }
}
