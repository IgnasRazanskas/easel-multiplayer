use crate::config::Config;
use easel_net::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What the assets of linked packages start with, as in `__packages/tween/assets/Slide.prefab.json`.
const PACKAGES: &str = "__packages";

/// Finds the files that scenes name, which are below the public folder or in a linked package.
#[derive(Clone, Debug)]
pub struct Files {
    public: PathBuf,
    /// The folders of packages by their names. A finished build has their assets in its own folder.
    packages: BTreeMap<String, PathBuf>,
    /// Instead of those on a disk, for a game in a page.
    given: Option<Arc<Mutex<Given>>>,
}

#[derive(Debug, Default)]
struct Given {
    files: BTreeMap<String, Vec<u8>>,
    missing: BTreeSet<String>,
}

impl Files {
    /// Only has the files that it is given with [`Files::add`].
    pub fn given() -> Self {
        Self {
            public: PathBuf::new(),
            packages: BTreeMap::new(),
            given: Some(Arc::default()),
        }
    }

    /// Without any contents if there is no such file.
    pub fn add(&mut self, path: &str, bytes: Vec<u8>) {
        if let Some(mut given) = self.given.as_ref().and_then(|given| given.lock().ok()) {
            given.missing.remove(path);
            given.files.insert(path.to_string(), bytes);
        }
    }

    /// Those that were read, but not given yet.
    pub fn missing(&self) -> Vec<String> {
        let given = self.given.as_ref().and_then(|given| given.lock().ok());
        given.map_or_else(Vec::new, |given| given.missing.iter().cloned().collect())
    }

    pub fn new(config: &Config) -> Self {
        Self {
            public: config.public.clone(),
            packages: config.packages.clone(),
            given: None,
        }
    }

    /// None if there is no such file.
    pub fn find(&self, path: &str) -> Result<Option<Vec<u8>>> {
        if let Some(given) = self.given.as_ref().and_then(|given| given.lock().ok()) {
            return Ok(given.files.get(path).cloned());
        }
        match std::fs::read(self.locate(path)?) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("Cannot read {path}: {error}").into()),
        }
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        if let Some(mut given) = self.given.as_ref().and_then(|given| given.lock().ok()) {
            if let Some(bytes) = given.files.get(path) {
                return Ok(bytes.clone());
            }
            given.missing.insert(path.to_string());
            return Err(format!("{path} is not loaded yet").into());
        }
        let file = self.locate(path)?;
        std::fs::read(&file).map_err(|error| {
            let missing = missing_package(path, &file);
            format!("Cannot read {path}, which should be {}: {error}{missing}", file.display()).into()
        })
    }

    fn locate(&self, path: &str) -> Result<PathBuf> {
        let parts: Vec<&str> = path.split(['/', '\\']).collect();
        if parts.contains(&"..") || Path::new(path).is_absolute() {
            return Err(format!("{path} is not below the public folder").into());
        }
        if let [PACKAGES, name, "assets", rest @ ..] = &parts[..] {
            if let Some(folder) = self.packages.get(*name) {
                return Ok(folder.join("assets").join(rest.join("/")));
            }
        }
        Ok(self.public.join(path))
    }
}

/// Says how to find the files of a package where nothing says it.
fn missing_package(path: &str, file: &Path) -> String {
    let is_known = !file.ends_with(path);
    match path.strip_prefix(PACKAGES).and_then(|rest| rest.split('/').nth(1)) {
        Some(name) if !is_known => {
            format!(". Say where the package is with --package {name}=<folder>")
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_of_the_game_and_of_packages() {
        let files = Files::new(&Config {
            public: "game/public".into(),
            packages: [("tween".to_string(), "packages/tween".into())].into(),
            ..Config::default()
        });
        let at = |path: &str| files.locate(path).unwrap();
        assert_eq!(at("prefabs/A.prefab.json"), Path::new("game/public/prefabs/A.prefab.json"));
        let slide = "__packages/tween/assets/a/Slide.prefab.json";
        assert_eq!(at(slide), Path::new("packages/tween/assets/a/Slide.prefab.json"));
        // As in a finished build, where it says nothing about the package.
        let other = "__packages/other/assets/B.prefab.json";
        assert_eq!(at(other), Path::new("game/public").join(other));
        let error = files.read(other).unwrap_err().to_string();
        assert!(error.contains("--package other=<folder>"), "{error}");
        assert!(!files.read(slide).unwrap_err().to_string().contains("--package"));

        assert!(files.locate("../secret.json").is_err());
        assert!(files.locate("__packages/tween/assets/../../secret.json").is_err());
    }
}
