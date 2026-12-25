//! What the server does in this game. The multiplayer page of the Easel docs explains it.

use easel_net_server::math::Vec3;
use easel_net_server::{json, App, Behaviour, Game, ObjectId, PlayerId, Value, World};
use std::process::ExitCode;

/// The number of the game on Steam. 480 is for tests, and works with every account.
#[cfg(feature = "steam")]
const STEAM_APP: u32 = 480;

fn main() -> ExitCode {
    let app = App::new(|| MyGame)
        // The name is what a Network Object has as its Behaviour.
        .behaviour("lift", Lift::default);
    #[cfg(feature = "steam")]
    let app = app.relay("steam", || easel_net_steam::Steam::start(STEAM_APP));
    app.run()
}

/// The rules of the game. `playerPrefab` in server.json is what each player gets.
struct MyGame;

impl Game for MyGame {
    /// Scripts send `this.app.network.call('chat', 'Hello')`, and get what others say with
    /// `this.app.network.on('rpc:chat', ({ name, text }) => …)`.
    fn rpc(&mut self, world: &mut World, from: PlayerId, name: &str, args: &Value) {
        let (Some(player), Some(text)) = (world.player(from), args.as_str()) else {
            return;
        };
        if name == "chat" && !text.is_empty() {
            let text: String = text.chars().take(200).collect();
            let said = json!({ "name": player.name, "text": text });
            world.broadcast("chat", said);
        }
    }
}

/// Moves an object up and down. Give it a Kinematic Rigidbody, and it carries what stands on it.
#[derive(Default)]
struct Lift {
    bottom: Vec3,
}

impl Behaviour for Lift {
    fn spawned(&mut self, world: &mut World, id: ObjectId) {
        self.bottom = world.position(id);
    }

    fn tick(&mut self, world: &mut World, id: ObjectId, _dt: f32) {
        let height = 1.0 - (world.time() as f32).cos();
        let [x, y, z] = self.bottom;
        world.set_position(id, [x, y + height, z]);
    }
}
