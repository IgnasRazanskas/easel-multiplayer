//! What the packages of a game add to its server: code, and types of components.

use crate::code::{Component, Make, System};
use easel_net::Value;
use serde::Deserialize;
use serde_json::Map;
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) static NULL: Value = Value::Null;

/// Gets what a package adds to the server. Its crate has `pub fn register(package: &mut Package)`.
#[derive(Clone)]
pub struct Package {
    name: Arc<str>,
    components: Vec<(String, Make<dyn Component>)>,
    systems: Vec<Make<dyn System>>,
}

impl Package {
    /// The name that its calls and variables have in front.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Adds the code of networked objects that have a component. Each gets its own.
    ///
    /// * `kind` - The type of the component as scenes have it, such as `inventory:container`.
    pub fn component<C: Component + 'static>(
        &mut self,
        kind: &str,
        make: impl Fn() -> C + Send + Sync + 'static,
    ) {
        self.components
            .push((kind.to_string(), Arc::new(move || Box::new(make()))));
    }

    /// Adds code that is not about one object. Each server gets a new one.
    pub fn system<S: System + 'static>(&mut self, make: impl Fn() -> S + Send + Sync + 'static) {
        self.systems.push(Arc::new(move || Box::new(make())));
    }
}

/// The packages of a game. Easel writes the crate `easel-packages`, which makes them.
#[derive(Clone, Default)]
pub struct Packages {
    /// Those with code, each after those that it needs.
    list: Vec<Package>,
    about: Vec<About>,
    types: Arc<HashMap<String, Vec<Field>>>,
}

/// What `packages.json` says.
#[derive(Deserialize)]
struct Description {
    #[serde(default)]
    packages: Vec<About>,
    /// The types of components of all packages, also of those without code here.
    #[serde(default)]
    components: Vec<ComponentType>,
}

#[derive(Clone, Deserialize)]
struct About {
    name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    version: String,
}

#[derive(Deserialize)]
struct ComponentType {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    fields: Vec<Field>,
}

/// A field of a component, as a file in `components/` of a package describes it.
#[derive(Clone, Debug, Deserialize)]
struct Field {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    array: bool,
    /// Names that it had before.
    #[serde(default)]
    was: Vec<String>,
    #[serde(default)]
    default: Value,
    /// The fields of a group.
    #[serde(default)]
    schema: Vec<Field>,
}

impl Packages {
    /// * `description` - The contents of `packages.json`, which Easel writes.
    ///
    /// # Panics
    ///
    /// If that is not valid, as nothing of the packages would work.
    pub fn new(description: &str) -> Self {
        let Description {
            packages,
            components,
        } = serde_json::from_str(description)
            .unwrap_or_else(|error| panic!("packages.json is not valid: {error}"));
        let types = components.into_iter().map(|item| (item.kind, item.fields));
        Self {
            list: Vec::new(),
            about: packages,
            types: Arc::new(types.collect()),
        }
    }

    /// Adds the code of a package.
    ///
    /// * `register` - The function of its crate that says what there is.
    pub fn add(&mut self, name: &str, register: impl FnOnce(&mut Package)) {
        let mut package = Package {
            name: name.into(),
            components: Vec::new(),
            systems: Vec::new(),
        };
        register(&mut package);
        for (kind, _) in &package.components {
            if !self.types.contains_key(kind) {
                eprintln!("{name} has code for the component \"{kind}\", which no package describes");
            }
        }
        self.list.push(package);
    }

    /// The names of those that have code.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|package| &*package.name)
    }

    /// Those that have code, with their versions, such as `Inventory 1.0.0`.
    pub fn titles(&self) -> Vec<String> {
        let title = |name: &str| match self.about.iter().find(|about| about.name == name) {
            Some(About { title, version, .. }) if !title.is_empty() => {
                format!("{title} {version}").trim_end().to_string()
            }
            _ => name.to_string(),
        };
        self.names().map(title).collect()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Package> {
        self.list.iter()
    }

    pub(crate) fn types(&self) -> ComponentTypes {
        let with_code = self.list.iter().flat_map(|package| &package.components);
        ComponentTypes {
            types: self.types.clone(),
            with_code: Arc::new(with_code.map(|(kind, _)| kind.clone()).collect()),
        }
    }

    /// The package that a call or variable belongs to, and its name there. None for those of the game,
    /// also if there is no code of the package here that could look after them.
    pub(crate) fn owner_of<'a>(&self, name: &'a str) -> Option<(Arc<str>, &'a str)> {
        let (package, own_name) = name.split_once('/')?;
        let package = self.list.iter().find(|other| &*other.name == package)?;
        Some((package.name.clone(), own_name))
    }
}

impl Package {
    /// Makes the code for an object with these components.
    pub(crate) fn attach<'a>(
        &'a self,
        has: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = (Arc<str>, Box<dyn Component>)> + 'a {
        let fitting = self.components.iter().filter(move |(kind, _)| has(kind));
        fitting.map(|(_, make)| (self.name.clone(), make()))
    }

    pub(crate) fn start(&self) -> (Arc<str>, Vec<Box<dyn System>>) {
        let systems = self.systems.iter().map(|make| make()).collect();
        (self.name.clone(), systems)
    }
}

/// Reads the components that packages add to objects.
#[derive(Clone, Default)]
pub(crate) struct ComponentTypes {
    types: Arc<HashMap<String, Vec<Field>>>,
    with_code: Arc<Vec<String>>,
}

impl ComponentTypes {
    /// The components of an object that packages describe and that are switched on, by their types, each
    /// with all of its fields. One that is not valid is left out, as in games.
    ///
    /// * `name` - Of the object, for messages.
    pub fn read(&self, name: &str, components: &[Value]) -> HashMap<String, Value> {
        let known = components.iter().filter_map(|component| {
            let kind = component["type"].as_str()?;
            let fields = self.types.get(kind)?;
            let data = component.as_object().filter(|_| component["enabled"] != false)?;
            match read_fields(fields, data, "") {
                Ok(values) => Some((kind.to_string(), Value::Object(values))),
                Err(error) => {
                    eprintln!("\"{name}\" is without its component \"{kind}\": {error}");
                    None
                }
            }
        });
        known.collect()
    }

    /// A component with code here, which only runs for networked objects.
    pub fn needs_network(&self, components: &[Value]) -> Option<&str> {
        let is_on = |kind: &&String| {
            let mut all = components.iter();
            all.any(|component| component["type"] == **kind && component["enabled"] != false)
        };
        self.with_code.iter().find(is_on).map(String::as_str)
    }
}

/// Fills in what a file leaves out because it has its default. The rules are those of
/// `package-runtime.js` in games.
fn read_fields(
    fields: &[Field],
    data: &Map<String, Value>,
    parent: &str,
) -> Result<Map<String, Value>, String> {
    let mut values = Map::new();
    for field in fields {
        let mut names = std::iter::once(&field.name).chain(&field.was);
        let found = names.find_map(|name| data.get(name).map(|value| (name, value)));
        let (name, value) = found.unwrap_or((&field.name, &field.default));
        let place = format!("{parent}{name}");
        let value = match (field.array, value) {
            (false, _) => field.read(value, &place)?,
            (true, Value::Array(items)) => {
                let items = items.iter().enumerate();
                let items = items.map(|(i, item)| field.read(item, &format!("{place}[{i}]")));
                Value::Array(items.collect::<Result<_, _>>()?)
            }
            (true, _) => return Err(format!("\"{place}\" has to be a list.")),
        };
        values.insert(field.name.clone(), value);
    }
    Ok(values)
}

impl Field {
    fn read(&self, value: &Value, place: &str) -> Result<Value, String> {
        let numbers = |counts: &[usize]| {
            let list = value.as_array();
            list.is_some_and(|l| counts.contains(&l.len()) && l.iter().all(Value::is_number))
        };
        let (is_right, kind) = match self.kind.as_str() {
            "boolean" => (value.is_boolean(), "true or false"),
            "number" => (value.is_number(), "a number"),
            "string" => (value.is_string(), "a text"),
            "vec2" => (numbers(&[2]), "a list of 2 numbers"),
            "vec3" => (numbers(&[3]), "a list of 3 numbers"),
            "vec4" => (numbers(&[4]), "a list of 4 numbers"),
            "rgb" | "rgba" => (numbers(&[3, 4]), "a list of 3 or 4 numbers"),
            "entity" => (value.is_null() || value.is_string(), "the id of an object, or null"),
            "asset" => (value.is_null() || value.is_string(), "the path of a file, or null"),
            "json" => match value.as_object() {
                Some(data) => {
                    return read_fields(&self.schema, data, &format!("{place}.")).map(Value::Object);
                }
                None => (false, "an object"),
            },
            _ => (true, ""), // a curve, or something newer
        };
        if is_right {
            Ok(value.clone())
        } else {
            Err(format!("\"{place}\" has to be {kind}."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easel_net::json;

    #[test]
    fn reads_components_like_games_do() {
        let description = json!({ "components": [{ "type": "inventory:container", "fields": [
            { "name": "slots", "type": "number", "default": 12 },
            { "name": "items", "type": "string", "array": true, "was": ["loot"], "default": [] },
            { "name": "lock", "type": "json", "default": { "key": null, "level": 1 }, "schema": [
                { "name": "key", "type": "asset", "default": null },
                { "name": "level", "type": "number", "default": 1 }
            ] }
        ] }] });
        let types = Packages::new(&description.to_string()).types();
        let read = |data: Value| types.read("Chest", &[data]).remove("inventory:container");
        assert_eq!(
            read(json!({ "type": "inventory:container" })),
            Some(json!({ "slots": 12, "items": [], "lock": { "key": null, "level": 1 } }))
        );
        assert_eq!(
            read(json!({
                "type": "inventory:container", "loot": ["apple"], "lock": { "key": "a.json" }, "new": 1
            })),
            Some(json!({ "slots": 12, "items": ["apple"], "lock": { "key": "a.json", "level": 1 } }))
        );
        assert_eq!(read(json!({ "type": "inventory:container", "enabled": false })), None);
        assert_eq!(read(json!({ "type": "inventory:container", "slots": "many" })), None);
        assert_eq!(read(json!({ "type": "doors:door" })), None);
    }
}
