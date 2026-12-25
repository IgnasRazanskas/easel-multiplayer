use crate::companion::{self, CompanionOptions};
use crate::server::Server;
use easel_net::websocket::WebSocketServer;
use easel_net::{ClientTransport, Relay, Result, ServerTransport};
use easel_net_core::{Behaviour, Code, Config, Game, Packages, Scripts};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;

const HELP: &str = "\
Runs the game for many players.

  (nothing)              Run a server until it is stopped
  companion              Wait in the background for games on this computer that want to host

Options:
  --config <file>        The settings. Default: server.json here or next to this program
  --public <folder>      The folder with scenes and prefabs
  --scene <path>         The scene, below that folder
  --scripts <file>       What Easel made of the scripts that have rules
  --package <name>=<folder>
                         Where a package that scenes use prefabs or meshes of is
  --max-players <count>
  --listen <address>     Such as 0.0.0.0:7777
  --relay <name>         Also let players join over a relay, such as steam
  --with-companion       Let games on this computer host too, like companion

Options of companion, and of a server with it:
  --port <port>          Default: 7770
  --allow-origin <url>   Let the page at this address host too, such as https://example.com
  --exit-with-parent     End when the program that started this one ends";

/// Bytes for what the functions of a server keep while they call each other.
const STACK: usize = 8 * 1024 * 1024;

/// The program of a server: the code of the game, and the command line.
#[derive(Clone)]
pub struct App {
    code: Code,
    relays: HashMap<String, Arc<LazyRelay>>,
}

type MakeRelay = dyn Fn(&Config) -> Result<Box<dyn Relay>> + Send + Sync;

/// A relay that starts when it is first needed, because the player may not have its service.
struct LazyRelay {
    make: Box<MakeRelay>,
    relay: Mutex<Option<Box<dyn Relay>>>,
}

impl LazyRelay {
    fn with<T>(
        &self,
        config: &Config,
        action: impl FnOnce(&mut dyn Relay) -> Result<T>,
    ) -> Result<T> {
        let mut relay = self.relay.lock().map_err(|_| "The relay crashed")?;
        if relay.is_none() {
            *relay = Some((self.make)(config)?);
        }
        match relay.as_mut() {
            Some(relay) => action(relay.as_mut()),
            None => Err("The relay did not start".into()),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
struct Arguments {
    is_companion: bool,
    /// Whether to be a server and a companion at once.
    has_companion: bool,
    is_help: bool,
    config: Option<PathBuf>,
    public: Option<PathBuf>,
    scene: Option<String>,
    scripts: Option<PathBuf>,
    packages: Vec<(String, PathBuf)>,
    max_players: Option<usize>,
    listen: Option<String>,
    relay: Option<String>,
    companion: CompanionOptions,
}

impl App {
    /// Has the code of the packages of the game, which is in the crate `easel-packages`.
    ///
    /// * `make` - Makes the [`Game`]. Every server gets a new one.
    pub fn new<G: Game + 'static>(make: impl Fn() -> G + Send + Sync + 'static) -> Self {
        let mut code = Code::new(make, easel_packages::packages());
        code.set_movements(easel_movements::movements());
        Self {
            code,
            relays: HashMap::new(),
        }
    }

    /// Uses these packages instead of those of the game, for tests.
    pub fn packages(mut self, packages: Packages) -> Self {
        self.code.set_packages(packages);
        self
    }

    /// Adds the code of objects whose Network Object has this behaviour. Each gets its own.
    pub fn behaviour<B: Behaviour + 'static>(
        mut self,
        name: &str,
        make: impl Fn() -> B + Send + Sync + 'static,
    ) -> Self {
        self.code.add_behaviour(name, make);
        self
    }

    /// Runs the scripts of the game that have rules: `.scripts(easel_net_scripts::loader())`.
    ///
    /// * `make` - Makes what runs them. Every server gets a new one.
    pub fn scripts(
        mut self,
        make: impl Fn(&Config) -> Result<Option<Box<dyn Scripts>>> + Send + Sync + 'static,
    ) -> Self {
        self.code.set_scripts(make);
        self
    }

    /// Adds a service that players can join over. It starts when somebody uses it.
    ///
    /// * `name` - What games give `network.host({ relay })`, and what its addresses start with.
    /// * `make` - Gets what `server.json` says.
    pub fn relay<R: Relay + 'static>(
        mut self,
        name: &str,
        make: impl Fn(&Config) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        let make = move |config: &Config| -> Result<Box<dyn Relay>> { Ok(Box::new(make(config)?)) };
        let relay = LazyRelay {
            make: Box::new(make),
            relay: Mutex::new(None),
        };
        self.relays.insert(name.to_string(), Arc::new(relay));
        self
    }

    fn find_relay(&self, name: &str) -> Result<&LazyRelay> {
        match self.relays.get(name) {
            Some(relay) => Ok(relay),
            None => Err(format!("This server was built without the relay \"{name}\"").into()),
        }
    }

    /// Opens a server on this computer to players of a relay.
    pub(crate) fn host_over(
        &self,
        name: &str,
        config: &Config,
    ) -> Result<Box<dyn ServerTransport>> {
        self.find_relay(name)?.with(config, |relay| relay.host())
    }

    /// Connects to an address of a relay, such as `steam://76561197960287930`.
    pub(crate) fn join_over(
        &self,
        address: &str,
        config: &Config,
    ) -> Result<Box<dyn ClientTransport>> {
        let (name, _) = address
            .split_once("://")
            .ok_or_else(|| format!("{address} is not the address of a game"))?;
        self.find_relay(name)?
            .with(config, |relay| relay.join(address))
    }

    /// Makes a server without the command line, for tests or another program.
    pub fn server(
        &self,
        config: &Config,
        transports: Vec<Box<dyn ServerTransport>>,
    ) -> Result<Server> {
        Server::new(config, &self.code, transports)
    }

    /// Does what the command line says. Return it from `main`.
    pub fn run(self) -> ExitCode {
        // The first thread has a small stack on some systems, and scripts need more.
        let server = thread::Builder::new().stack_size(STACK);
        let server = server.spawn(move || {
            let result = self.start(std::env::args().skip(1));
            result.map_err(|error| error.to_string())
        });
        let result = server.map(|server| server.join());
        match result.map_err(|error| error.to_string()) {
            Ok(Ok(Ok(()))) => ExitCode::SUCCESS,
            // It said why itself.
            Ok(Err(_)) => ExitCode::FAILURE,
            Ok(Ok(Err(error))) | Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        }
    }

    fn start(self, arguments: impl Iterator<Item = String>) -> Result<()> {
        let arguments = parse(arguments)?;
        if arguments.is_help {
            println!("{HELP}");
            return Ok(());
        }
        let config = load_config(&arguments)?;
        let packages = self.code.packages().titles();
        if !packages.is_empty() {
            println!("With the code of {}", packages.join(", "));
        }
        if arguments.is_companion {
            return companion::run(self, config, arguments.companion);
        }
        if arguments.has_companion {
            let started = companion::start(self.clone(), config.clone(), arguments.companion);
            // Another one may run, and the server is useful without it.
            if let Err(error) = started {
                println!("Games on this computer cannot host now. {error}");
            }
        }
        let transport = WebSocketServer::bind(&config.listen)?;
        let port = transport.port();
        let mut transports: Vec<Box<dyn ServerTransport>> = vec![Box::new(transport)];
        if let Some(relay) = &arguments.relay {
            transports.push(self.host_over(relay, &config)?);
        }
        let mut server = self.server(&config, transports)?;
        println!("{} is open on port {port}", config.scene);
        for address in server.addresses() {
            println!("Players can connect to {address}");
        }
        server.run(|| true);
        Ok(())
    }
}

fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Arguments> {
    let mut parsed = Arguments::default();
    while let Some(argument) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .ok_or_else(|| format!("{argument} needs a value"))
        };
        match argument.as_str() {
            "companion" => parsed.is_companion = true,
            "--with-companion" => parsed.has_companion = true,
            "--help" | "-h" => parsed.is_help = true,
            "--config" => parsed.config = Some(value()?.into()),
            "--public" => parsed.public = Some(value()?.into()),
            "--scene" => parsed.scene = Some(value()?),
            "--scripts" => parsed.scripts = Some(value()?.into()),
            "--package" => {
                let text = value()?;
                let (name, folder) = text
                    .split_once('=')
                    .ok_or_else(|| format!("--package cannot be {text}: write <name>=<folder>"))?;
                parsed.packages.push((name.to_string(), folder.into()));
            }
            "--max-players" => parsed.max_players = Some(number(&argument, &value()?)?),
            "--listen" => parsed.listen = Some(value()?),
            "--relay" => parsed.relay = Some(value()?),
            "--port" => parsed.companion.port = number(&argument, &value()?)?,
            "--allow-origin" => parsed.companion.origins.push(value()?),
            "--exit-with-parent" => parsed.companion.is_child = true,
            _ => return Err(format!("Unknown option {argument}. Try --help.").into()),
        }
    }
    Ok(parsed)
}

fn number<T: std::str::FromStr>(name: &str, value: &str) -> Result<T> {
    value
        .parse()
        .map_err(|_| format!("{name} cannot be {value}").into())
}

fn load_config(arguments: &Arguments) -> Result<Config> {
    let mut config = match arguments.config.clone().or_else(find_config) {
        Some(path) => Config::load(&path)?,
        None if arguments.public.is_some() => Config::default(),
        None => return Err("There is no server.json here. Say where with --config.".into()),
    };
    if let Some(public) = &arguments.public {
        config.public = public.clone();
    }
    if let Some(scene) = &arguments.scene {
        config.scene = scene.clone();
    }
    if let Some(scripts) = &arguments.scripts {
        config.scripts = scripts.clone();
    }
    config.packages.extend(arguments.packages.iter().cloned());
    if let Some(count) = arguments.max_players {
        config.max_players = count;
    }
    if let Some(listen) = &arguments.listen {
        config.listen = listen.clone();
    }
    Ok(config)
}

fn find_config() -> Option<PathBuf> {
    let here = PathBuf::from("server.json");
    let program = std::env::current_exe().ok()?;
    let next_to_it = program.parent().map(|folder| folder.join("server.json"));
    [Some(here), next_to_it]
        .into_iter()
        .flatten()
        .find(|path: &PathBuf| Path::is_file(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_all(arguments: &[&str]) -> Result<Arguments> {
        parse(arguments.iter().map(|a| a.to_string()))
    }

    #[test]
    fn reads_the_command_line() {
        let parsed = parse_all(&["--scene", "scenes/Arena.scene.json", "--max-players", "4"]);
        let parsed = parsed.unwrap();
        assert_eq!(parsed.scene.as_deref(), Some("scenes/Arena.scene.json"));
        assert_eq!(parsed.max_players, Some(4));
        assert!(!parsed.is_companion && !parsed.has_companion);
        assert!(parse_all(&["--with-companion"]).unwrap().has_companion);

        let parsed = parse_all(&["--package", "tween=C:/My Packages/a=b"]).unwrap();
        let folder = PathBuf::from("C:/My Packages/a=b");
        assert_eq!(parsed.packages, [("tween".to_string(), folder)]);
        assert!(parse_all(&["--package", "tween"]).is_err());

        let parsed = parse_all(&["companion", "--port", "7000", "--exit-with-parent"]).unwrap();
        assert!(parsed.is_companion && parsed.companion.is_child);
        assert_eq!(parsed.companion.port, 7000);

        assert!(parse_all(&["--port"]).is_err());
        assert!(parse_all(&["--max-players", "many"]).is_err());
        assert!(parse_all(&["--what"]).is_err());
    }
}
