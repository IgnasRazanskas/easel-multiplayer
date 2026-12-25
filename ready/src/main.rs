//! The server of every game that has its rules in scripts. It reads which ones from `server.json`.

use easel_net_server::{App, Game};
use std::process::ExitCode;

#[cfg(feature = "steam")]
use with_steam::start;
#[cfg(not(feature = "steam"))]
use without_steam::start;

/// What is special about a game is in its scripts.
struct AnyGame;

impl Game for AnyGame {}

fn main() -> ExitCode {
    App::new(|| AnyGame)
        .scripts(easel_net_scripts::loader())
        .relay("steam", start)
        .run()
}

#[cfg(feature = "steam")]
mod with_steam {
    use easel_net_server::{Config, Result};
    use easel_net_steam::Steam;

    pub fn start(config: &Config) -> Result<Steam> {
        Steam::start(config.steam_app)
    }
}

/// Easel takes the program with Steam in it for games that say their number.
#[cfg(not(feature = "steam"))]
mod without_steam {
    use easel_net_server::transport::ClientTransport;
    use easel_net_server::{Config, Relay, Result, ServerTransport};

    const NO_NUMBER: &str = "Set \"steamApp\" in server/server.json to the number of the game on \
                             Steam, or to 480 for tests.";

    pub enum Never {}

    impl Relay for Never {
        fn host(&mut self) -> Result<Box<dyn ServerTransport>> {
            match *self {}
        }

        fn join(&mut self, _: &str) -> Result<Box<dyn ClientTransport>> {
            match *self {}
        }
    }

    pub fn start(_: &Config) -> Result<Never> {
        Err(NO_NUMBER.into())
    }
}
