use easel_net::Result;
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// What `server.json` holds. The command line can change most of it.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// The folder with scenes and prefabs, relative to `server.json`: the `public` folder of the
    /// project, or a finished build of the game.
    pub public: PathBuf,
    /// The scene to run, below that folder.
    pub scene: String,
    /// The prefab that every player gets, below that folder.
    pub player_prefab: Option<String>,
    /// Address and port. `0.0.0.0` lets everyone in who can reach this computer.
    pub listen: String,
    pub max_players: usize,
    /// How often games hear what changed, in times per second.
    pub send_rate: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            public: PathBuf::from("../public"),
            scene: "scenes/Main.scene.json".to_string(),
            player_prefab: None,
            listen: "0.0.0.0:7777".to_string(),
            max_players: 16,
            send_rate: 20,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        let mut config: Config = serde_json::from_str(&text)
            .map_err(|error| format!("{} is not valid: {error}", path.display()))?;
        if let Some(folder) = path.parent() {
            config.public = folder.join(&config.public);
        }
        Ok(config)
    }
}
