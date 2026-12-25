//! Runs the scripts of a game that have rules, with a JavaScript engine inside of the server. The world
//! stays in Rust: scripts only decide, through the functions in `host.rs`. The other half is JavaScript, in
//! `rules/` of the package, and is in the file that this loads.
//!
//! ```no_run
//! # struct MyGame;
//! # impl easel_net_core::Game for MyGame {}
//! # let mut code = easel_net_core::Code::new(|| MyGame, easel_net_core::Packages::new("{}"));
//! code.set_scripts(easel_net_scripts::loader());
//! ```

mod engine;
mod host;
mod source_map;

use easel_net_core::{
    json, Config, Contact, ObjectId, PlayerId, Pose, Result, Scripts, Value, World,
};
use engine::{Arg, Engine, Failure};
use source_map::SourceMap;
use std::path::Path;
use std::time::Duration;

/// How long scripts may run without a break. A step of the server is 1/60 of a second.
const LIMIT: Duration = Duration::from_secs(1);
/// Bytes that all scripts together may use.
const MEMORY: usize = 256 * 1024 * 1024;
/// The name of the file in stacks, whatever it really has.
const FILE: &str = "scripts.js";

/// The scripts of one running game.
pub struct GameScripts {
    engine: Engine,
    map: Option<SourceMap>,
    /// As scenes have them.
    names: Vec<String>,
}

/// Loads the scripts that the settings of a server name, for each game anew. Call it in `main`, before other
/// threads start.
pub fn loader() -> impl Fn(&Config) -> Result<Option<Box<dyn Scripts>>> + Send + Sync + 'static {
    engine::start_v8();
    |config| {
        let file = &config.scripts;
        if !file.is_file() {
            println!(
                "There are no scripts with rules: {} is not there",
                file.display()
            );
            return Ok(None);
        }
        Ok(Some(Box::new(GameScripts::load(file)?)))
    }
}

impl GameScripts {
    /// * `file` - What Easel made of the scripts of the game. Its source map can be next to it.
    pub fn load(file: &Path) -> Result<Self> {
        let code = std::fs::read_to_string(file)
            .map_err(|error| format!("Cannot read {}: {error}", file.display()))?;
        let mut map = file.as_os_str().to_owned();
        map.push(".map");
        Self::new(&code, std::fs::read_to_string(map).ok().as_deref())
    }

    pub fn new(code: &str, map: Option<&str>) -> Result<Self> {
        let mut scripts = Self {
            engine: Engine::new(LIMIT, MEMORY),
            map: map.and_then(SourceMap::parse),
            names: Vec::new(),
        };
        let started = scripts.engine.run(FILE, code);
        let named = started.and_then(|()| scripts.engine.call("names", &[]));
        match named {
            Ok(names) => scripts.names = serde_json::from_str(&names.unwrap_or_default())?,
            Err(failure) => {
                let (why, stack) = explain(&failure);
                let stack = scripts.located(stack);
                return Err(
                    format!("The rules of the game cannot start. A script {why}: {stack}").into(),
                );
            }
        }
        scripts.print_errors();
        Ok(scripts)
    }

    /// Bytes that scripts use now.
    pub fn memory(&mut self) -> usize {
        self.engine.memory()
    }

    /// Names the files of the game instead of places in the one that was made of them.
    fn located(&self, stack: &str) -> String {
        match &self.map {
            Some(map) => map.locate(stack, FILE),
            None => stack.to_string(),
        }
    }

    fn call(&mut self, world: &mut World, name: &'static str, args: &[Arg]) {
        let result = host::with_world(world, || self.engine.call(name, args));
        self.print_errors();
        let Err(failure) = result else {
            return;
        };
        // The runtime knows which script it was, and goes on without it.
        let who = host::with_world(world, || self.engine.call("interrupted", &[]));
        let who = who.ok().flatten().unwrap_or_else(|| "A script".into());
        let (why, stack) = explain(&failure);
        let end = "It does not run again until the server starts anew.";
        eprintln!("{who} {why}. {end}\n{}", self.located(stack));
        // What was left of this step.
        if name == "tick" || name == "goOn" {
            self.call(world, "goOn", args);
        }
    }

    fn print_errors(&mut self) {
        for text in host::take_errors() {
            eprintln!("{}", self.located(&text));
        }
        for text in self.engine.take_rejected() {
            let text = self.located(&text);
            eprintln!("A script has an error in a promise that nothing waited for: {text}");
        }
    }
}

fn explain(failure: &Failure) -> (&'static str, &str) {
    match failure {
        Failure::Error(stack) => ("has an error", stack),
        Failure::TooLong(stack) => ("ran for longer than a second, so it was stopped", stack),
        Failure::TooMuch(stack) => ("used too much memory, so it was stopped", stack),
    }
}

fn id_of(id: ObjectId) -> Arg<'static> {
    Arg::Number(f64::from(id))
}

fn flag(value: bool) -> Arg<'static> {
    Arg::Number(f64::from(u8::from(value)))
}

impl Scripts for GameScripts {
    fn owns(&self, name: &str) -> bool {
        let script = name.split_once('.').map(|(script, _)| script);
        script.is_some_and(|script| self.names.iter().any(|own| own == script))
    }

    fn start(&mut self, world: &mut World) {
        self.call(world, "start", &[]);
    }

    fn tick(&mut self, world: &mut World, dt: f32) {
        self.call(world, "tick", &[Arg::Number(f64::from(dt))]);
    }

    fn flush(&mut self, world: &mut World) {
        self.call(world, "flush", &[]);
    }

    fn spawned(&mut self, world: &mut World, id: ObjectId) {
        self.call(world, "spawned", &[id_of(id)]);
    }

    fn despawned(&mut self, world: &mut World, id: ObjectId, last: Pose) {
        let numbers = last.position.into_iter();
        let numbers = numbers.chain(last.rotation).chain(last.scale);
        let mut args = vec![id_of(id)];
        args.extend(numbers.map(|number| Arg::Number(f64::from(number))));
        self.call(world, "despawned", &args);
    }

    fn owner_changed(&mut self, world: &mut World, id: ObjectId, old: PlayerId) {
        let owner = id_of(world.owner(id));
        self.call(world, "ownerChanged", &[id_of(id), owner, id_of(old)]);
    }

    fn touched(&mut self, world: &mut World, id: ObjectId, other: ObjectId, touch: Contact) {
        let (started, is_trigger) = (flag(touch.started), flag(touch.is_trigger));
        self.call(
            world,
            "touched",
            &[id_of(id), id_of(other), started, is_trigger],
        );
    }

    fn joined(&mut self, world: &mut World, player: PlayerId) {
        let Some(player) = world.player(player) else {
            return;
        };
        let about = json!({ "id": player.id, "name": player.name, "data": player.data });
        self.call(world, "joined", &[Arg::Text(&about.to_string())]);
    }

    fn left(&mut self, world: &mut World, player: PlayerId) {
        self.call(world, "left", &[id_of(player)]);
    }

    fn called(
        &mut self,
        world: &mut World,
        id: ObjectId,
        from: PlayerId,
        name: &str,
        args: &Value,
    ) {
        let args = args.to_string();
        let given = [id_of(id), Arg::Text(name), Arg::Text(&args), id_of(from)];
        self.call(world, "called", &given);
    }
}
