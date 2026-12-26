//! A server and the game of one player, who predicts their character, without a network between them.

use easel_net_core::math::{distance, length};
use easel_net_core::movement::Moving;
use easel_net_core::packet::{decode, encode_answer, encode_transforms, Inputs, Packet};
use easel_net_core::page::Page;
use easel_net_core::{
    json, Behaviour, ClientMessage, Code, Config, Correction, Game, Movements, ObjectId, Packages,
    Path, PlayerInfo, Pose, ServerMessage, Simulation, SpawnData, TickRate, Value, Vars, World,
};
use std::collections::VecDeque;

const SCENE: &str = "scenes/Main.scene.json";
const PLAYER: &str = "prefabs/Player.prefab.json";
/// Steps per second that a game can choose.
const RATES: [usize; 2] = [60, 30];

struct Nothing;
impl Game for Nothing {}

/// A character that is not predicted.
struct Walker;
impl Behaviour for Walker {
    fn tick(&mut self, world: &mut World, id: ObjectId, dt: f32) {
        world.move_character(id, [5.0 * dt, 0.0, 0.0]);
    }
}

/// Goes up by a metre in a second, and stays there.
struct Lift;
impl Path for Lift {
    fn place(&self, start: &Pose, _: &Vars, time: f64) -> Pose {
        let mut pose = *start;
        pose.position[1] += (time as f32 - 1.0).clamp(0.0, 1.0);
        pose
    }
}

fn movements() -> Movements {
    let mut movements = Movements::new();
    movements.path("lift", |_| Lift);
    movements
}

fn thing(id: &str, position: [f32; 3], scale: [f32; 3], mut more: Vec<Value>) -> Value {
    more.push(json!({ "type": "transform", "position": position, "scale": scale }));
    more.push(json!({ "type": "collider" }));
    json!({ "id": id, "name": id, "components": more })
}

fn files(rate: usize) -> [(String, Vec<u8>); 3] {
    let mut scene = json!({ "objects": [
        thing("Floor", [0.0, -0.5, 0.0], [40.0, 1.0, 40.0], vec![]),
        thing("Roof", [0.0, 99.5, 0.0], [100.0, 1.0, 100.0], vec![]),
        thing("Lift", [0.0, 0.1, 8.0], [3.0, 0.2, 3.0], vec![
            json!({ "type": "rigidbody", "bodyType": "kinematic" }),
            json!({ "type": "network-object", "movement": "lift" }),
        ]),
        thing("Crate", [3.0, 0.5, 0.0], [1.0; 3], vec![
            json!({ "type": "rigidbody", "mass": 10 }),
            json!({ "type": "network-object" }),
        ]),
        thing("Walker", [-15.0, 1.0, -15.0], [1.0; 3], vec![
            json!({ "type": "character-controller" }),
            json!({ "type": "network-object", "behaviour": "walker" }),
        ]),
    ] });
    let guard = json!({ "id": "Guard", "name": "Guard", "components": [
        { "type": "transform", "position": [-15, 1.5, 15] },
        { "type": "character-controller" },
        { "type": "network-object" },
    ] });
    scene["objects"].as_array_mut().unwrap().push(guard);
    let player = json!({ "objects": [{ "id": "player", "name": "Player", "components": [
        { "type": "character-controller" },
        { "type": "network-object", "movement": "easel-net/walk" },
    ] }] });
    let settings = json!({ "tickRate": rate });
    [(SCENE, scene), (PLAYER, player), ("game-settings.json", settings)]
        .map(|(path, data)| (path.to_string(), data.to_string().into_bytes()))
}

struct Test {
    server: Simulation,
    page: Page,
    own: ObjectId,
    corrections: Vec<Correction>,
}

impl Test {
    fn new(at: [f32; 3]) -> Self {
        Self::with_rate(at, RATES[0])
    }

    fn with_rate(at: [f32; 3], rate: usize) -> Self {
        Self::with(at, rate, Config::default().precision)
    }

    fn with(at: [f32; 3], rate: usize, precision: f32) -> Self {
        let config = Config {
            player_prefab: Some(PLAYER.to_string()),
            precision,
            ..Config::default()
        };
        let mut code = Code::new(|| Nothing, Packages::default());
        code.set_movements(movements());
        code.add_behaviour("walker", || Walker);
        let mut server = Simulation::with_files(&config, &code, files(rate)).unwrap();
        assert_eq!(server.world().tick_rate(), rate as u32);
        server.add_player(PlayerInfo {
            id: 1,
            name: "Ada".to_string(),
            data: Value::Null,
        });
        server.enter(1);
        server.joined(1);
        let own = server.world().objects_of(1)[0];
        server.world_mut().teleport(own, at, [0.0, 0.0, 0.0, 1.0]);

        let mut page = Page::new(movements(), &Packages::default());
        // It asks for what it needs.
        let same = TickRate::new(rate as f64);
        assert_eq!(page.start(SCENE, same).unwrap(), [SCENE]);
        for (path, bytes) in files(rate) {
            page.add_file(&path, bytes);
        }
        assert!(page.start(SCENE, same).unwrap().is_empty());
        let mut spawns: Vec<SpawnData> = Vec::new();
        for message in server.spawn_messages() {
            if let ServerMessage::Spawn { object } = message {
                assert!(page.spawn(&object).unwrap().is_empty());
                spawns.push(object);
            }
        }
        let data = spawns.iter().find(|data| data.id == own).unwrap();
        assert_eq!(data.predicted, Some(page.code()));
        assert!(page.predict(data, 0.0).unwrap());
        Self {
            server,
            page,
            own,
            corrections: Vec::new(),
        }
    }

    /// Lets time go on, with packets that take some steps each way.
    ///
    /// * `is_lost` - Whether the packets of a step never arrive.
    fn run(&mut self, steps: usize, delay: usize, input: &Value, is_lost: impl Fn(usize) -> bool) {
        let mut up = VecDeque::from(vec![None; delay]);
        let mut down: VecDeque<Vec<Vec<u8>>> = vec![Vec::new(); delay].into();
        for step in 0..steps {
            for packet in down.pop_front().unwrap_or_default() {
                let correction = self.page.receive(&packet);
                self.corrections
                    .extend(correction.map(|(_, correction)| correction));
            }
            self.page.advance(self.own, input);
            up.push_back(self.page.inputs(self.own).filter(|_| !is_lost(step)));
            if let Some(packet) = up.pop_front().flatten() {
                match decode::<ClientMessage>(&packet) {
                    Ok(Packet::Inputs(inputs)) => self.server.receive_inputs(1, inputs),
                    other => panic!("{other:?}"),
                }
            }
            self.server.tick();
            let time = self.server.world().time();
            let transforms: Vec<_> = self.server.take_transforms();
            let transforms: Vec<_> = transforms.into_iter().map(|(_, own)| own).collect();
            let mut packets = encode_transforms(time, self.server.world().precision(), &transforms);
            let answers = self.server.take_answers();
            packets.extend(answers.iter().map(|(_, answer)| encode_answer(answer)));
            down.push_back(if is_lost(step + 1) {
                Vec::new()
            } else {
                packets
            });
        }
    }

    fn send(&mut self, first: u32, count: usize, x: f32) {
        let input = [x, 0.0, 0.0, f32::NAN].map(f32::to_bits);
        let mut words = input.to_vec();
        words[2] = 0; // does not jump
        self.server.receive_inputs(
            1,
            Inputs {
                id: self.own,
                first,
                size: 4,
                runs: vec![(1, words); count],
            },
        );
    }

    fn place(&self) -> [f32; 3] {
        self.server.world().position(self.own)
    }

    fn stats(&self) -> (u64, u64) {
        self.server.world().prediction_stats()[0].1
    }
}

#[test]
fn is_never_corrected_where_both_sides_know_everything() {
    for rate in RATES {
        let mut test = Test::with_rate([0.0, 1.2, 5.0], rate);
        // The packets take a tenth of a second each way.
        let late = rate / 10;
        let onto_lift = json!({ "z": 1, "yaw": 90 });
        test.run(rate * 2 / 3, late, &onto_lift, |step| step % 5 == 1);
        test.run(rate * 2, late, &Value::Null, |step| step % 7 == 2);
        test.run(rate, late, &json!({ "x": -1, "jump": true }), |_| false);
        assert!(test.corrections.len() > rate * 3 / 2);
        // The first tells where the character was put before the game predicted anything.
        let wrong = test.corrections[1..]
            .iter()
            .filter(|own| own.moved > 0.0 || own.error > 0.0);
        assert_eq!(wrong.count(), 0, "with {rate} steps per second");
        let (lost, repeated) = test.stats();
        assert_eq!(lost, 0);
        assert!(repeated > 0, "nothing was late in this test");
    }
}

#[test]
fn goes_as_far_in_a_second_whatever_its_steps_are() {
    let [fast, slow] = RATES.map(|rate| {
        let mut test = Test::with_rate([-10.0, 1.0, 0.0], rate);
        let before = test.server.world().time();
        // The first inputs are for some steps later.
        test.run(rate / 6, 0, &json!({ "x": 1 }), |_| false);
        let from = test.place();
        test.run(rate, 0, &json!({ "x": 1 }), |_| false);
        let way = test.place()[0] - from[0];
        assert!((way - 5.0).abs() < 0.01, "{way} m with {rate} steps");
        let time = test.server.world().time() - before;
        assert!((time - 7.0 / 6.0).abs() < 0.0001, "{time} s");
        test.run(1, 0, &json!({ "jump": true }), |_| false);
        let mut highest = 0.0_f32;
        for _ in 0..rate {
            test.run(1, 0, &Value::Null, |_| false);
            highest = highest.max(test.place()[1]);
        }
        (highest, test.page.code())
    });
    // Longer steps are a bit less exact.
    assert!((fast.0 - slow.0).abs() < 0.08, "{} m and {} m", fast.0, slow.0);
    // So a game with other steps than its server never predicts.
    assert_ne!(fast.1, slow.1);
}

#[test]
fn stays_on_the_floor_that_it_begins_on_with_long_steps() {
    // From right on it to two centimetres above. A fall of one step is longer than its skin of one.
    for above in 0..40 {
        let height = 101.0 + above as f32 * 0.0005;
        let mut test = Test::with_rate([0.0, height, 0.0], 30);
        let world = test.server.world_mut();
        let guard = world.find("Guard").unwrap();
        world.teleport(guard, [-15.0, height, 15.0], [0.0, 0.0, 0.0, 1.0]);
        test.run(60, 3, &Value::Null, |_| false);
        let place = test.place();
        assert!((place[1] - 101.01).abs() < 0.005, "{place:?} from {above}");
        assert!(test.server.world().is_grounded(test.own));
        assert!(test.corrections[1..].iter().all(|own| own.moved == 0.0));
        let other = test.server.world().position(guard);
        assert!((other[1] - 101.01).abs() < 0.005, "{other:?} from {above}");
    }
}

#[test]
fn rides_a_lift() {
    for rate in RATES {
        let mut test = Test::with_rate([0.0, 1.3, 8.0], rate);
        test.run(rate * 5 / 6, 3, &Value::Null, |_| false);
        let before = test.place();
        test.run(rate * 5 / 3, 3, &Value::Null, |_| false);
        assert!(
            (test.place()[1] - before[1] - 1.0).abs() < 0.01,
            "{:?} with {rate} steps",
            test.place()
        );
        assert!(test.server.world().is_grounded(test.own));
        // The game is some steps ahead, and a character at rest moves by about a millimetre.
        let own = test.page.predictor(test.own).unwrap();
        assert!(distance(own.place().0, test.place()) < 0.005);
    }
}

#[test]
fn pushes_a_crate_and_stays_together() {
    for rate in RATES {
        let mut test = Test::with_rate([1.0, 1.2, 0.0], rate);
        let box_ = test.server.world().find("Crate").unwrap();
        test.run(rate * 3 / 2, rate / 10, &json!({ "x": 1 }), |_| false);
        assert!(test.server.world().position(box_)[0] > 3.5);
        test.run(rate, rate / 10, &Value::Null, |_| false);
        let own = test.page.predictor(test.own).unwrap();
        assert!(distance(own.place().0, test.place()) < 0.01);
    }
}

#[test]
fn a_crate_never_gets_faster_than_who_pushes_it() {
    // Climbs around on it and walks against its edges, each time in another way.
    for seed in 135..155u32 {
        let mut test = Test::new([1.5, 1.2, 0.0]);
        let box_ = test.server.world().find("Crate").unwrap();
        let mut number = seed.wrapping_mul(2_654_435_769);
        let mut random = || {
            number ^= number << 13;
            number ^= number >> 17;
            number ^= number << 5;
            number as f32 / u32::MAX as f32
        };
        let mut input = Value::Null;
        for step in 0..1200 {
            if step % 20 == 0 {
                let (own, to) = (test.place(), test.server.world().position(box_));
                let side = random() * 1.2 - 0.6;
                let (x, z) = (to[0] - own[0], to[2] - own[2]);
                input = json!({ "x": x - z * side, "z": z + x * side, "jump": random() < 0.5 });
                if (x * x + z * z).sqrt() < 0.7 {
                    input = json!({ "x": random() * 2.0 - 1.0, "z": random() * 2.0 - 1.0 });
                }
            }
            test.run(1, 0, &input, |_| false);
            let speed = length(test.server.world().velocity(box_));
            assert!(speed < 5.0, "{speed} m/s in step {step} of {seed}"); // nobody walks faster
        }
    }
}

#[test]
fn stays_where_it_is_when_what_it_stands_on_is_put_elsewhere() {
    let mut test = Test::new([3.0, 2.1, 0.0]);
    let box_ = test.server.world().find("Crate").unwrap();
    test.run(30, 6, &Value::Null, |_| false);
    let there = [-10.0, 0.5, 10.0];
    test.server
        .world_mut()
        .teleport(box_, there, [0.0, 0.0, 0.0, 1.0]);
    test.run(60, 6, &Value::Null, |_| false);
    assert!(distance(test.place(), [3.0, 1.0, 0.0]) < 0.1);
}

#[test]
fn is_not_thrown_by_a_character_that_walks_by() {
    let mut test = Test::new([-8.0, 1.2, -15.0]);
    test.run(150, 6, &Value::Null, |_| false);
    let walker = test.server.world().find("Walker").unwrap();
    assert!(
        test.server.world().position(walker)[0] > -9.5,
        "it did not come by"
    );
    let largest = test.corrections.iter().map(|one| one.moved);
    let largest = largest.fold(0.0, f32::max);
    // The other one moves on while the news of it is on its way.
    assert!(largest < 0.35, "{largest} m");
}

#[test]
fn stands_on_what_games_are_told() {
    let mut test = Test::with([3.0, 2.1, 0.0], RATES[0], 0.1);
    let box_ = test.server.world().find("Crate").unwrap();
    // Between two places that can be told.
    let there = [3.03, 0.53, 0.02];
    test.server
        .world_mut()
        .teleport(box_, there, [0.0, 0.0, 0.0, 1.0]);
    test.run(90, 6, &Value::Null, |_| false);
    test.corrections.clear();
    test.run(60, 6, &Value::Null, |_| false);
    assert!(test.place()[1] > 1.5, "it is not on the crate");
    let moved = test.corrections.iter().map(|one| one.moved);
    let largest = moved.fold(0.0, f32::max);
    assert!(largest < 0.0001, "{largest} m");
}

#[test]
fn keeps_the_keys_of_a_game_that_is_late() {
    let all = [(1, 0), (3, 0), (5, 0), (1, 1), (3, 1), (3, 2), (5, 3)];
    for (rate, (late, delay)) in RATES.into_iter().flat_map(|rate| all.map(|one| (rate, one))) {
        // It trembles a bit there, so its game never begins right where the server goes on.
        let mut test = Test::with_rate([1.2345, 1.2, 5.4321], rate);
        for _ in 0..rate * 3 / 2 {
            test.server.tick();
        }
        let messages = test.server.spawn_messages().into_iter();
        let mut spawns = messages.filter_map(|message| match message {
            ServerMessage::Spawn { object } if object.id == test.own => Some(object),
            _ => None,
        });
        let data = spawns.next().unwrap();
        let time = test.server.world().time() - f64::from(late) / rate as f64;
        test.page.spawn(&data).unwrap();
        assert!(test.page.predict(&data, time).unwrap());

        test.run(late as usize + 1, delay, &Value::Null, |_| false);
        test.run(rate, delay, &json!({ "x": 1 }), |_| false);
        let moved = test.corrections.iter().map(|one| one.moved);
        let largest = moved.fold(0.0, f32::max);
        assert!(test.corrections.len() > rate * 2 / 3);
        assert!(largest < 0.005, "{largest} m when {late} late with {delay} at {rate}");
    }
}

#[test]
fn a_character_without_prediction_is_not_stuck_in_one_with() {
    for x in [-15.0, -14.5, -14.0] {
        let mut test = Test::new([x, 1.0, -15.0]);
        let walker = test.server.world().find("Walker").unwrap();
        test.run(60, 0, &Value::Null, |_| false);
        let at = test.server.world().position(walker);
        assert!(at[0] > -11.0, "{at:?} beside {x}");
    }
}

#[test]
fn predicted_players_push_each_other_apart_and_are_no_walls() {
    let mut test = Test::new([0.0, 1.2, 0.0]);
    test.server.add_player(PlayerInfo {
        id: 2,
        name: "Bob".to_string(),
        data: Value::Null,
    });
    test.server.enter(2);
    test.server.joined(2);
    let other = test.server.world().objects_of(2)[0];
    let at = [0.0, 1.2, 0.0];
    test.server
        .world_mut()
        .teleport(other, at, [0.0, 0.0, 0.0, 1.0]);
    for _ in 0..90 {
        test.server.tick();
    }
    let between = |test: &Test| distance(test.place(), test.server.world().position(other));
    assert!(between(&test) > 0.9, "{} m", between(&test));

    let from = test.place()[0] - test.server.world().position(other)[0];
    let tick = 90;
    for step in 0..60 {
        test.send(tick + step, 1, -from.signum());
        test.server.tick();
    }
    let to = test.place()[0] - test.server.world().position(other)[0];
    assert!(to * from < 0.0, "it did not get past: from {from} to {to}");
}

#[test]
fn goes_where_server_code_puts_it() {
    let mut test = Test::new([0.0, 1.2, 0.0]);
    test.run(30, 6, &json!({ "z": -1 }), |_| false);
    let there = [-10.0, 1.2, -10.0];
    test.server
        .world_mut()
        .teleport(test.own, there, [0.0, 0.0, 0.0, 1.0]);
    test.run(60, 6, &Value::Null, |_| false);
    assert!(distance(test.place(), there) < 1.0);
    let own = test.page.predictor(test.own).unwrap();
    assert!(distance(own.place().0, test.place()) < 0.001);
}

#[test]
fn takes_late_inputs_only_for_a_while() {
    let walk = |rate: u32, late: f32| {
        let mut test = Test::with_rate([-10.0, 1.2, 0.0], rate as usize);
        let delay = (late * rate as f32) as u32;
        let packet = rate / 10; // steps in each
        for tick in 0..rate * 2 {
            // From the first moment on, so that it is one who predicts.
            if tick == 0 {
                test.send(0, 1, 0.0);
            } else if tick % packet == 0 && tick >= delay {
                test.send(tick - delay + 1, packet as usize, 1.0);
            }
            test.server.tick();
        }
        (test.place()[0] + 10.0, test.stats().0)
    };
    for rate in [60, 30] {
        let (in_time, lost) = walk(rate, 0.2);
        assert!(in_time > 7.0 && lost == 0, "{in_time} m, {lost} lost at {rate}");
        let (too_late, lost) = walk(rate, 0.5);
        assert!(too_late < 0.5 && lost > u64::from(rate), "{too_late} m, {lost} lost at {rate}");
    }
}

#[test]
fn nobody_gets_more_steps_than_time_has_passed() {
    for rate in RATES {
        let mut test = Test::with_rate([-15.0, 1.2, 0.0], rate);
        for tick in 0..rate as u32 {
            // All at once, repeated, and far ahead.
            test.send(tick, 1000, 1.0);
            test.send(tick, 30, 1.0);
            test.server.tick();
        }
        let way = test.place()[0] + 15.0;
        assert!(way <= 5.0 + 0.01, "{way} m in a second with {rate} steps");
    }
}

#[test]
fn is_thrown_by_server_code() {
    let mut test = Test::new([0.0, 1.2, 0.0]);
    test.run(30, 6, &Value::Null, |_| false);
    let up = Moving {
        vertical_speed: 10.0,
    };
    test.server.world_mut().set_movement_state(test.own, &up);
    test.run(30, 6, &Value::Null, |_| false);
    let now: Moving = test.server.world().movement_state(test.own);
    assert!((now.vertical_speed - 5.1).abs() < 0.01, "{now:?}");
    assert!(test.place()[1] > 4.0);
    let own = test.page.predictor(test.own).unwrap();
    // It is some steps ahead on the way up.
    assert!(own.place().0[1] > 4.0);
}

#[test]
fn walks_and_pushes_without_a_server() {
    let mut page = Page::new(movements(), &Packages::default());
    for (path, bytes) in files(RATES[0]) {
        page.add_file(&path, bytes);
    }
    page.start(SCENE, TickRate::default()).unwrap();
    let spawn = |id: u32, more: Value| -> SpawnData {
        let mut data = json!({
            "id": id, "owner": 0, "authority": "server", "position": [0, 1.2, 0],
            "rotation": [0, 0, 0, 1], "scale": [1, 1, 1], "vars": {}
        });
        for (name, value) in more.as_object().unwrap() {
            data[name] = value.clone();
        }
        serde_json::from_value(data).unwrap()
    };
    let own = spawn(1, json!({ "prefab": PLAYER }));
    let box_ = spawn(2, json!({ "scene": "Crate", "position": [3, 0.5, 0] }));
    let lift = spawn(3, json!({ "scene": "Lift", "position": [0, 0.1, 8] }));
    for data in [&own, &box_, &lift] {
        page.spawn(data).unwrap();
    }
    assert!(page.predict(&own, 0.0).unwrap());
    for _ in 0..60 {
        page.advance(1, &json!({ "x": 1 }));
    }
    let shown = page.show(1, 1.0, 1.0, 0.0).unwrap().0;
    assert!(shown[0] > 1.5 && shown[0] < 2.3, "{shown:?}");
    let pushes = page.take_pushes();
    assert!(pushes.iter().any(|push| push.object == 2));
    assert!(page.take_pushes().is_empty());
}

#[test]
fn shows_what_stands_on_a_lift_where_the_lift_is() {
    let mut test = Test::new([0.0, 1.2, 0.0]);
    let box_ = test.server.world().find("Crate").unwrap();
    let rest = [0.0, 0.0, 0.0, 1.0];
    // The lift is at 0.1 after a second, and half a metre higher after another half.
    let on_it = test
        .page
        .carry(box_, ([0.0, 0.7, 8.0], rest), 1.0, 1.5, 10.0);
    let (position, _) = on_it.unwrap();
    assert!((position[1] - 1.2).abs() < 0.001, "{position:?}");
    let beside = ([5.0, 0.5, 8.0], rest);
    assert!(test.page.carry(box_, beside, 1.0, 1.5, 10.0).is_none());
}

#[test]
fn goes_on_when_its_game_stops_to_predict() {
    let mut test = Test::new([-10.0, 1.2, 0.0]);
    let tell = |test: &mut Test, seq: u32| {
        let data = json!({ "x": 1 });
        let input = ClientMessage::Input {
            id: test.own,
            seq,
            data,
        };
        test.server.receive(1, input);
    };
    tell(&mut test, 1);
    test.run(60, 0, &json!({ "x": -1 }), |_| false);
    assert!(test.place()[0] < -14.0, "it follows the predicted inputs");
    assert_eq!(test.server.world().input(test.own), &Value::Null);
    let from = test.place()[0];
    for step in 0..90 {
        // The first of these can be from before it predicted, and overtaken.
        tell(&mut test, 2 + step);
        test.server.tick();
    }
    assert!(test.place()[0] > from + 3.0);
}
