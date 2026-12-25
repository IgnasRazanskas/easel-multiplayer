//! Makes a number of all code that decides how characters move. A server and a page with the same number
//! were made of the same code, and only then can the page predict what the server does.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let own = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("Cargo sets it"));
    let crates = own.parent().expect("it is in crates/");
    let mut places = vec![
        own.join("src"),
        crates.join("easel-net/src"),
        crates.join("easel-packages/packages.json"),
        // The versions of the physics engine and all that it needs.
        crates.join("../Cargo.lock"),
    ];
    let manifest = fs::read_to_string(own.join("Cargo.toml")).unwrap_or_default();
    for line in manifest.lines() {
        if let Some((_, rest)) = line.split_once("path = \"") {
            let path = rest.split('"').next().unwrap_or_default();
            places.push(own.join(path).join("src"));
            places.push(own.join(path).join("Cargo.toml"));
        }
    }
    let mut code: u64 = 0xcbf2_9ce4_8422_2325;
    for place in &places {
        println!("cargo:rerun-if-changed={}", place.display());
        add(place, &mut code);
    }
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rustc-env=EASEL_MOVEMENTS_CODE={code:016x}");
}

fn add(place: &Path, code: &mut u64) {
    if let Ok(entries) = fs::read_dir(place) {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        paths.iter().for_each(|path| add(path, code));
        return;
    }
    // Git can give files other line endings.
    let bytes = fs::read(place).unwrap_or_default();
    for byte in bytes.into_iter().filter(|&byte| byte != b'\r') {
        *code = (*code ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
}
