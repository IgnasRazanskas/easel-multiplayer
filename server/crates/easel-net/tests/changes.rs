//! `test/network.test.ts` of the package reads `changes.json` too.

use easel_net::changes::{apply, between};
use easel_net::{json, Value};
use serde_json::Map;

fn cases(name: &str) -> Vec<Value> {
    let cases: Value = serde_json::from_str(include_str!("changes.json")).unwrap();
    cases[name].as_array().unwrap().clone()
}

#[test]
fn sends_what_changed() {
    for case in cases("changes") {
        let (old, new) = (&case["old"], &case["new"]);
        assert_eq!(between(old, new), Some(case["edits"].clone()), "{}", case["what"]);
        let mut value = old.clone();
        apply(&mut value, &case["edits"]).unwrap();
        assert_eq!(&value, new, "{}", case["what"]);
    }
}

#[test]
fn sends_all_if_that_is_as_short() {
    for case in cases("whole") {
        assert_eq!(between(&case["old"], &case["new"]), None, "{}", case["what"]);
    }
}

#[test]
fn refuses_what_was_made_for_another_value() {
    for case in cases("unfit") {
        let mut value = case["value"].clone();
        assert_eq!(apply(&mut value, &case["edits"]), None, "{}", case["what"]);
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
        (self.0 >> 33) as usize % end
    }

    fn key(&mut self) -> String {
        ["a", "b", "c", "1", "2", "10"][self.below(6)].to_string()
    }

    fn value(&mut self, depth: usize) -> Value {
        match self.below(if depth > 0 { 8 } else { 4 }) {
            0 => json!(self.below(50)),
            1 => json!(format!("text {}", self.below(9))),
            2 => json!(self.below(2) == 0),
            3 => Value::Null,
            4 | 5 => (0..self.below(9)).map(|_| self.value(depth - 1)).collect(),
            _ => {
                let fields = (0..self.below(6)).map(|_| (self.key(), self.value(depth - 1)));
                Value::Object(fields.collect::<Map<_, _>>())
            }
        }
    }

    /// Adds, removes, moves or changes something in it.
    fn change(&mut self, value: &mut Value) {
        let is_new = self.below(6) == 0;
        match value {
            Value::Array(list) if !is_new => {
                let at = self.below(list.len() + 1);
                match self.below(4) {
                    0 => list.insert(at, self.value(2)),
                    _ if at == list.len() => {}
                    1 => drop(list.remove(at)),
                    2 => {
                        let item = list.remove(at);
                        list.insert(self.below(list.len() + 1), item);
                    }
                    _ => self.change(&mut list[at]),
                }
            }
            Value::Object(fields) if !is_new => {
                let key = self.key();
                match fields.get_mut(&key) {
                    Some(field) if self.below(3) > 0 => self.change(field),
                    Some(_) => drop(fields.remove(&key)),
                    None => drop(fields.insert(key, self.value(2))),
                }
            }
            _ => *value = self.value(2),
        }
    }
}

#[test]
fn comes_to_the_same_whatever_changes() {
    let mut random = Random(1);
    let mut changed = 0;
    for _ in 0..20_000 {
        let old: Value = (0..4 + random.below(12)).map(|_| random.value(3)).collect();
        let mut new = old.clone();
        for _ in 0..1 + random.below(4) {
            random.change(&mut new);
        }
        let Some(edits) = between(&old, &new) else {
            continue;
        };
        changed += 1;
        assert!(edits.to_string().len() < new.to_string().len());
        let mut value = old.clone();
        apply(&mut value, &edits).unwrap();
        assert_eq!(value, new, "{old} with {edits}");
    }
    assert!(changed > 10_000, "only {changed}");
}

#[test]
fn does_not_search_long_in_lists_that_have_little_in_common() {
    // Everyone moved, and one came: too much to find out what stayed, but the rest of each item is known.
    let unit = |id: usize, x: f64| json!({ "id": id, "name": format!("Soldier {id}"), "x": x });
    let old: Value = (0..1000).map(|id| unit(id, id as f64 * 1.5)).collect();
    let new: Value = (0..1001).map(|id| unit(id, id as f64 * 2.5 + 1.0)).collect();
    let edits = between(&old, &new).unwrap();
    assert!(edits.to_string().len() * 3 < new.to_string().len() * 2);
    let mut value = old.clone();
    apply(&mut value, &edits).unwrap();
    assert_eq!(value, new);
}
