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
    Config, Contact, Mover, ObjectId, PlayerId, Pose, Result, ScriptedSteps, Scripts, Value,
    World,
};
use engine::{Arg, Engine, Failure};
use source_map::SourceMap;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// How long scripts may run without a break. A step of the server is 1/60 or 1/30 of a second.
const LIMIT: Duration = Duration::from_secs(1);
/// Bytes that all scripts together may use.
const MEMORY: usize = 256 * 1024 * 1024;
/// The name of the file in stacks, whatever it really has.
const FILE: &str = "scripts.js";

const OF_BROWSERS: [&str; 8] = [
    "window",
    "document",
    "localStorage",
    "sessionStorage",
    "navigator",
    "location",
    "Image",
    "Audio",
];

/// The scripts of one running game.
pub struct GameScripts {
    /// Movements use it too, while the world takes a step. Both never happen at once.
    engine: Rc<RefCell<Engine>>,
    map: Rc<Option<SourceMap>>,
    /// As scenes have them.
    names: Vec<String>,
    steps: Option<Rc<Steps>>,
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
            engine: Rc::new(RefCell::new(Engine::new(LIMIT, MEMORY))),
            map: Rc::new(map.and_then(SourceMap::parse)),
            names: Vec::new(),
            steps: None,
        };
        let started = scripts.engine.borrow_mut().run(FILE, code);
        let named = started.and_then(|()| scripts.engine.borrow_mut().call("names", &[]));
        match named {
            Ok(names) => scripts.names = serde_json::from_str(&names.unwrap_or_default())?,
            Err(failure) => {
                let (why, stack) = explain(&failure);
                let stack = with_hint(&located(&scripts.map, stack));
                return Err(
                    format!("The rules of the game cannot start. A script {why}: {stack}").into(),
                );
            }
        }
        print_errors(&scripts.engine, &scripts.map);
        Ok(scripts)
    }

    /// Bytes that scripts use now.
    pub fn memory(&mut self) -> usize {
        self.engine.borrow_mut().memory()
    }

    fn call(&mut self, world: &mut World, name: &'static str, args: &[Arg]) {
        let result = host::with_world(world, || self.engine.borrow_mut().call(name, args));
        print_errors(&self.engine, &self.map);
        let Err(failure) = result else {
            return;
        };
        // The runtime knows which script it was, and goes on without it.
        let who = host::with_world(world, || self.engine.borrow_mut().call("interrupted", &[]));
        let who = who.ok().flatten().unwrap_or_else(|| "A script".into());
        let (why, stack) = explain(&failure);
        let end = "It does not run again until the scene starts again.";
        eprintln!("{who} {why}. {end}\n{}", located(&self.map, stack));
        // What was left of this step, or of the end of the scene.
        match name {
            "tick" | "goOn" => self.call(world, "goOn", args),
            "stop" => self.call(world, "stop", args),
            _ => {}
        }
    }
}

/// Names the files of the game instead of places in the one that was made of them.
fn located(map: &Option<SourceMap>, stack: &str) -> String {
    match map {
        Some(map) => map.locate(stack, FILE),
        None => stack.to_string(),
    }
}

/// Says more about names that only browsers have, for scripts that use one before they start. The runtime does
/// that for errors in rules, see `rules/errors.js`.
fn with_hint(stack: &str) -> String {
    let (error, places) = stack.split_once('\n').unwrap_or((stack, ""));
    let missing = error
        .strip_prefix("ReferenceError: ")
        .and_then(|rest| rest.strip_suffix(" is not defined"));
    match missing {
        Some(name) if OF_BROWSERS.contains(&name) => format!(
            "{error}. Only games have “{name}”, so use it in a function that runs there, such as initialize.\n{places}"
        ),
        _ => stack.to_string(),
    }
}

fn print_errors(engine: &RefCell<Engine>, map: &Option<SourceMap>) {
    for text in host::take_errors() {
        eprintln!("{}", located(map, &text));
    }
    for text in engine.borrow_mut().take_rejected() {
        let text = located(map, &text);
        eprintln!("A script has an error in a promise that nothing waited for: {text}");
    }
}

/// Runs `predictedUpdate` of scripts, whenever a character takes a step.
struct Steps {
    engine: Rc<RefCell<Engine>>,
    map: Rc<Option<SourceMap>>,
    /// Those that had to be stopped do not run again.
    stopped: RefCell<HashSet<u32>>,
    /// The number of the last script that was asked for, if none answers.
    none: Cell<u32>,
}

impl Steps {
    /// What the last call reported, and why it did not finish.
    fn print(&self, failure: Option<&Failure>) {
        print_errors(&self.engine, &self.map);
        if let Some(failure) = failure {
            let (why, stack) = explain(failure);
            let end = "It does not move again until the scene starts again.";
            eprintln!(
                "A predictedUpdate {why}. {end}\n{}",
                located(&self.map, stack)
            );
        }
    }
}

impl ScriptedSteps for Steps {
    fn ready(&self, name: &str, about: &str) -> u32 {
        let args = [Arg::Text(name), Arg::Text(about)];
        let result = self.engine.borrow_mut().call("ready", &args);
        self.print(result.as_ref().err());
        let number = result.ok().flatten().and_then(|text| text.parse().ok());
        number.unwrap_or_else(|| {
            let none = self.none.get() - 1;
            self.none.set(none);
            self.stopped.borrow_mut().insert(none);
            none
        })
    }

    fn step(&self, number: u32, mover: &mut Mover, state: &mut [f32], input: &[f32]) {
        if self.stopped.borrow().contains(&number) {
            return;
        }
        // As a whole number, so that scripts get exactly the same `dt` here and in the page.
        let rate = f64::from(mover.tick_rate());
        let args = [f64::from(number), state.len() as f64, input.len() as f64, rate].map(Arg::Number);
        let mut engine = self.engine.borrow_mut();
        let result = host::with_mover(mover, state, input, || engine.call("step", &args));
        drop(engine);
        if result.is_err() {
            self.stopped.borrow_mut().insert(number);
        }
        self.print(result.as_ref().err());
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

    fn movements(&mut self) -> Option<(String, Rc<dyn ScriptedSteps>)> {
        let described = self.engine.borrow_mut().call("movements", &[]).ok()??;
        let steps = Rc::new(Steps {
            engine: self.engine.clone(),
            map: self.map.clone(),
            stopped: RefCell::default(),
            none: Cell::new(u32::MAX),
        });
        self.steps = Some(steps.clone());
        Some((described, steps))
    }

    fn start(&mut self, world: &mut World) {
        self.call(world, "start", &[]);
    }

    fn stop(&mut self, world: &mut World) {
        self.call(world, "stop", &[]);
        // A script that had to be stopped gets another chance in the next scene.
        if let Some(steps) = &self.steps {
            steps.stopped.borrow_mut().clear();
        }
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
        let about = host::describe_player(player);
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
