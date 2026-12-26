//! What changed inside of a list or an object, so that not all of it has to be sent again.
//!
//! The changes are a list of edits in JSON. Each is done to what the one before it left:
//!
//! * `[path, value]` sets a key of an object, or an item that a list has.
//! * `[path]` removes a key of an object.
//! * `[path, at, count, ...items]` takes `count` items out of a list, and puts `items` in their place.
//!
//! A path has the keys and places that lead there from the outside: `["teams", 1, "score"]`. They only make sense
//! for exactly the value that they were made for. `applyChanges` in `network-protocol.js` is the same as [`apply`].

use serde::Serialize;
use serde_json::{Map, Value};
use std::io;
use std::ops::Range;

/// What a message has more for changes than for a whole value, at most.
const EXTRA: usize = 13;
/// Lists with more items that came or went than this are not searched for what stayed, as that takes long. Their
/// items are only compared one by one then.
const MOST: isize = 48;

/// How to get from one value to another. None if it is as short to send that as a whole, as for all numbers and
/// texts.
pub fn between(old: &Value, new: &Value) -> Option<Value> {
    let edits = inside(old, new, &mut Vec::new())?;
    (edits.size + EXTRA < size(new)).then_some(Value::Array(edits.list))
}

/// Does all edits to a value. None if they were made for another one, and then it is of no use anymore.
pub fn apply(value: &mut Value, edits: &Value) -> Option<()> {
    for edit in edits.as_array()? {
        let (path, rest) = edit.as_array()?.split_first()?;
        let path = path.as_array()?;
        if let [at, count, items @ ..] = rest {
            let list = find(value, path)?.as_array_mut()?;
            let at = index(at)?;
            let end = at.checked_add(index(count)?).filter(|&end| end <= list.len())?;
            list.splice(at..end, items.iter().cloned());
            continue;
        }
        let (last, path) = path.split_last()?;
        match (find(value, path)?, last, rest) {
            (Value::Object(fields), Value::String(key), [new]) => {
                fields.insert(key.clone(), new.clone());
            }
            (Value::Object(fields), Value::String(key), []) => {
                fields.remove(key)?;
            }
            (Value::Array(list), at, [new]) => *list.get_mut(index(at)?)? = new.clone(),
            _ => return None,
        }
    }
    Some(())
}

fn index(value: &Value) -> Option<usize> {
    value.as_u64()?.try_into().ok()
}

fn find<'a>(value: &'a mut Value, path: &[Value]) -> Option<&'a mut Value> {
    path.iter().try_fold(value, |value, step| match value {
        Value::Object(fields) => fields.get_mut(step.as_str()?),
        Value::Array(list) => list.get_mut(index(step)?),
        _ => None,
    })
}

#[derive(Default)]
struct Edits {
    list: Vec<Value>,
    /// Bytes that they take, each with a comma.
    size: usize,
}

impl Edits {
    fn push(&mut self, path: &[Value], rest: impl IntoIterator<Item = Value>) {
        let edit = [Value::Array(path.to_vec())].into_iter().chain(rest);
        let edit = Value::Array(edit.collect());
        self.size += size(&edit) + 1;
        self.list.push(edit);
    }

    fn append(&mut self, other: Self) {
        self.size += other.size;
        self.list.extend(other.list);
    }
}

/// The shorter one of setting something, and of what changed inside of it.
fn at(old: &Value, new: &Value, path: &mut Vec<Value>) -> Edits {
    if old == new {
        return Edits::default();
    }
    let whole = size(&(&*path, new)) + 1;
    if let Some(edits) = inside(old, new, path).filter(|edits| edits.size < whole) {
        return edits;
    }
    let mut edits = Edits::default();
    edits.push(path, [new.clone()]);
    edits
}

/// None unless both are lists, or both are objects.
fn inside(old: &Value, new: &Value, path: &mut Vec<Value>) -> Option<Edits> {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => Some(in_object(old, new, path)),
        (Value::Array(old), Value::Array(new)) => Some(in_list(old, new, path)),
        _ => None,
    }
}

fn in_object(old: &Map<String, Value>, new: &Map<String, Value>, path: &mut Vec<Value>) -> Edits {
    let mut edits = Edits::default();
    for key in old.keys().filter(|key| !new.contains_key(*key)) {
        path.push(key.as_str().into());
        edits.push(path, []);
        path.pop();
    }
    for (key, value) in new {
        path.push(key.as_str().into());
        match old.get(key) {
            Some(old) => edits.append(at(old, value, path)),
            None => edits.push(path, [value.clone()]),
        }
        path.pop();
    }
    edits
}

fn in_list(old: &[Value], new: &[Value], path: &mut Vec<Value>) -> Edits {
    let mut edits = Edits::default();
    // From the back, so that the places of what is before stay the same.
    for (from, to) in gaps(old, new).into_iter().rev() {
        let (gone, items) = (&old[from.clone()], &new[to]);
        let splice = |edits: &mut Edits, path: &[Value], kept: usize| {
            let numbers = [from.start + kept, gone.len() - kept].map(Value::from);
            edits.push(path, numbers.into_iter().chain(items[kept..].iter().cloned()));
        };
        // One by one, and then those that one list has more.
        let both = gone.len().min(items.len());
        let mut single = Edits::default();
        if gone.len() != items.len() {
            splice(&mut single, path, both);
        }
        for (i, (old, new)) in gone.iter().zip(items).enumerate() {
            path.push((from.start + i).into());
            single.append(at(old, new, path));
            path.pop();
        }
        let together = size(&(&*path, from.start, gone.len())) + 1;
        let together = together + items.iter().map(|item| size(item) + 1).sum::<usize>();
        if single.size < together {
            edits.append(single);
        } else {
            splice(&mut edits, path, 0);
        }
    }
    edits
}

/// Which parts of two lists are not the same, as places in the old and in the new one.
fn gaps(old: &[Value], new: &[Value]) -> Vec<(Range<usize>, Range<usize>)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[start..], &new[start..]);
    let same = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b);
    let end = same.count();
    let (old, new) = (&old[..old.len() - end], &new[..new.len() - end]);
    let mut gaps = Vec::new();
    let mut from = (0, 0);
    for (a, b) in kept(old, new).into_iter().chain([(old.len(), new.len())]) {
        if (a, b) != from {
            gaps.push((start + from.0..start + a, start + from.1..start + b));
        }
        from = (a + 1, b + 1);
    }
    gaps
}

/// Which items of a list are still in the other one and in the same order, as their places in both. This is the
/// algorithm of Myers, which finds the fewest that came and went. Empty if there are more than [`MOST`].
fn kept(old: &[Value], new: &[Value]) -> Vec<(usize, usize)> {
    if old.is_empty() || new.is_empty() {
        return Vec::new();
    }
    let (ends, wanted) = (old.len() as isize, old.len() as isize - new.len() as isize);
    let slot = |line: isize| (line + MOST + 1) as usize;
    // Where a step begins on a line, which has the places that are as far apart in both lists: after an item that
    // came, or after one that went.
    let begin = |far: &[isize], step: isize, line: isize| {
        let (before, after) = (far[slot(line - 1)], far[slot(line + 1)]);
        let is_new = line == -step || (line != step && before < after);
        (if is_new { after } else { before + 1 }, is_new)
    };
    // How far each line got in the old list.
    let mut far = vec![0; slot(MOST + 1) + 1];
    let mut steps = Vec::new();
    for step in 0..=MOST {
        steps.push(far.clone());
        for line in (-step..=step).step_by(2) {
            let (mut a, _) = begin(&far, step, line);
            while let (Some(x), Some(y)) = (old.get(a as usize), new.get((a - line) as usize)) {
                if x != y {
                    break;
                }
                a += 1;
            }
            far[slot(line)] = a;
            if line == wanted && a >= ends {
                return walk_back(&steps, begin, (ends, wanted));
            }
        }
    }
    Vec::new()
}

/// Goes from the end to the start, over the lines that led there.
fn walk_back(
    steps: &[Vec<isize>],
    begin: impl Fn(&[isize], isize, isize) -> (isize, bool),
    (mut a, mut line): (isize, isize),
) -> Vec<(usize, usize)> {
    let mut kept = Vec::new();
    for (step, far) in steps.iter().enumerate().rev() {
        let (start, is_new) = begin(far, step as isize, line);
        while a > start {
            a -= 1;
            kept.push((a as usize, (a - line) as usize));
        }
        if is_new {
            line += 1;
        } else {
            line -= 1;
            a -= 1;
        }
    }
    kept.reverse();
    kept
}

/// Bytes that something takes as JSON.
fn size(value: &impl Serialize) -> usize {
    struct Counter(usize);
    impl io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, value).expect("values can always be JSON");
    counter.0
}
