//! Walks through a course with recorded inputs. `test/movement.test.ts` of the package does the same with the
//! WebAssembly that games run, and both have to get to the same places, to the last bit.
//!
//! After a change that is meant to move characters in another way, this writes new places:
//! `UPDATE_PLACES=1 cargo test --test movement`. Then run the other test too.

use easel_net_server::page::{movements, Page, SpawnData, TickRate};
use easel_net_server::{Authority, Packages, Value};
use std::fs;
use std::path::PathBuf;

const PLAYER: u32 = 1;
const CRATE: u32 = 2;

fn read(name: &str) -> Vec<u8> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test/course");
    fs::read(folder.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn gets_to_the_same_places_as_in_a_page() {
    walk(60, "places.json");
}

#[test]
fn gets_to_the_same_places_with_30_steps_per_second() {
    walk(30, "places-30.json");
}

fn walk(rate: u32, file: &str) {
    let steps = TickRate::new(rate.into());
    let mut page = Page::new(movements(), &Packages::default());
    page.add_file("Main.scene.json", read("Main.scene.json"));
    page.add_file("Player.prefab.json", read("Player.prefab.json"));
    assert_eq!(
        page.start("Main.scene.json", steps).unwrap(),
        ["assets/Terrain.mesh.glb"]
    );
    page.add_file("assets/Terrain.mesh.glb", read("Terrain.mesh.glb"));
    assert!(page.start("Main.scene.json", steps).unwrap().is_empty());
    let object = |id: u32, position: [f32; 3]| SpawnData {
        id,
        owner: 0,
        authority: Authority::Server,
        prefab: None,
        scene: None,
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
        vars: Default::default(),
        is_new: false,
        predicted: None,
    };
    let player = SpawnData {
        prefab: Some("Player.prefab.json".to_string()),
        ..object(PLAYER, [0.0, 1.2, 6.0])
    };
    let crate_ = SpawnData {
        scene: Some("crate".to_string()),
        ..object(CRATE, [0.0, 0.5, 4.0])
    };
    assert!(page.spawn(&player).unwrap().is_empty());
    assert!(page.spawn(&crate_).unwrap().is_empty());
    assert!(page.predict(&player, 0.0).unwrap());

    let inputs = String::from_utf8(read("inputs.json")).unwrap();
    let inputs: Value = inputs.parse().unwrap();
    let mut places = Vec::new();
    let mut step: u32 = 0;
    for item in inputs.as_array().unwrap() {
        let input = &item[1];
        for _ in 0..item[0].as_u64().unwrap() {
            if step % 3 == 0 {
                // Here and there, as if the server said so 20 times a second.
                let x = ((step / 3) % 200) as f32 * 0.05 - 5.0;
                let time = f64::from(step) / f64::from(rate);
                page.see(CRATE, time, ([x.abs(), 0.5, 4.0], [0.0, 0.0, 0.0, 1.0]));
            }
            page.advance(PLAYER, input);
            step += 1;
            if step % rate == 0 {
                let (position, rotation) = page.show(PLAYER, 1.0, 1.0, 0.0).unwrap();
                let numbers = position.iter().chain(&rotation);
                places.push(
                    numbers
                        .map(|n| format!("{:08x}", n.to_bits()))
                        .collect::<String>(),
                );
            }
        }
    }
    let places = format!("{:#}\n", Value::from(places));
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test/course").join(file);
    if std::env::var_os("UPDATE_PLACES").is_some() {
        fs::write(&file, &places).unwrap();
    }
    let expected = fs::read_to_string(&file).unwrap().replace('\r', "");
    let first = expected
        .lines()
        .zip(places.lines())
        .position(|(a, b)| a != b);
    assert_eq!(
        first, None,
        "characters move in another way since that second"
    );
    assert_eq!(expected.len(), places.len());
}
