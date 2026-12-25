//! The server of every game that has its rules in scripts. It reads which ones from `server.json`.

use easel_net_server::{App, Game};
use std::process::ExitCode;

/// What is special about a game is in its scripts.
struct AnyGame;

impl Game for AnyGame {}

fn main() -> ExitCode {
    let app = App::new(|| AnyGame).scripts(easel_net_scripts::loader());
    #[cfg(feature = "steam")]
    let app = app.relay("steam", |config| {
        easel_net_steam::Steam::start(config.steam_app)
    });
    app.run()
}
