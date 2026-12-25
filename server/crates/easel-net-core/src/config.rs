use easel_net::Result;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What `server.json` holds. The command line can change most of it.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// The folder with scenes and prefabs, relative to `server.json`: the `public` folder of the
    /// project, or a finished build of the game.
    pub public: PathBuf,
    /// The folders of packages that the project links, by their names, also relative to `server.json`.
    /// Scenes can use prefabs and meshes in them. A finished build has those files itself.
    pub packages: BTreeMap<String, PathBuf>,
    /// What Easel made of the scripts that have rules, also relative to `server.json`.
    pub scripts: PathBuf,
    /// The scene to run, below that folder.
    pub scene: String,
    /// The prefab that every player gets, below that folder.
    pub player_prefab: Option<String>,
    /// Address and port. `0.0.0.0` lets everyone in who can reach this computer.
    pub listen: String,
    pub max_players: usize,
    /// How often games hear what changed, in times per second.
    pub send_rate: u32,
    /// How exactly games hear where things are, in metres. A world of tiny things needs smaller steps, and
    /// larger ones take less data.
    pub precision: f32,
    /// Players only hear of objects up to this many metres from them. 0 for all, however far away they are. A
    /// Network Object can have its own distance.
    pub view_distance: f32,
    /// Seconds that what a player of a predicted character does can be late and still count. More help
    /// players with bad connections, and let others see them corrected further back.
    pub late_inputs: f32,
    /// Whether players can also play without a server. Only builds of the game read this: without it, they do
    /// not have the rules.
    pub play_alone: bool,
    /// The number of the game on Steam. 480 is for tests, and works with every account.
    pub steam_app: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            public: PathBuf::from("../public"),
            packages: BTreeMap::new(),
            scripts: PathBuf::from("scripts.js"),
            scene: "scenes/Main.scene.json".to_string(),
            player_prefab: None,
            listen: "0.0.0.0:7777".to_string(),
            max_players: 16,
            send_rate: 20,
            precision: 0.0005,
            view_distance: 0.0,
            late_inputs: 0.3,
            play_alone: true,
            steam_app: 480,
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
            config.scripts = folder.join(&config.scripts);
            for package in config.packages.values_mut() {
                *package = folder.join(&*package);
            }
        }
        Ok(config)
    }
}
