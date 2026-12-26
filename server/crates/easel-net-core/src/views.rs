//! What each player hears of when the game has a view distance: only what is near them. All that is said about
//! objects goes through here, so other reasons why somebody does not hear of one belong here too.

use easel_net::math::{length, sub, Vec3};
use easel_net::{ObjectId, PlayerId};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

/// What came near is only far away again at this many times the distance, or something at the edge would come
/// and go all the time.
const MARGIN: f32 = 1.15;
/// Seconds until a player looks around again.
const LOOK: f64 = 0.25;
/// Who moved by more than this part of the distance since then looks around at once.
const LEAP: f32 = 0.1;

/// Where a player looks from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    /// Where the first of their objects is, one of the `playerPrefab` before others.
    Own,
    /// Where an object is. If that goes away, it is [`View::Own`] again.
    Object(ObjectId),
    Place(Vec3),
}

/// What matters of an object here.
pub(crate) struct Thing {
    pub id: ObjectId,
    pub position: Vec3,
    pub owner: PlayerId,
    /// Whether it is what each player gets.
    pub is_player: bool,
    /// Its own view distance. 0 for that of the game, and negative for everywhere.
    pub distance: f32,
    /// How many messages there were about what changed of its variables.
    pub changes: u64,
}

struct Viewer {
    view: View,
    /// Where they look from. None until they have something, and then the last place.
    at: Option<Vec3>,
    /// Where that was when they looked around last, and when they do it again.
    looked_from: Option<Vec3>,
    next_look: f64,
    /// What they know, each with how many messages about changes were in what they were told of it at first.
    known: HashMap<ObjectId, u64>,
}

impl Viewer {
    /// False if it is known already.
    fn learn(&mut self, id: ObjectId, changes: u64) -> bool {
        match self.known.entry(id) {
            Entry::Vacant(new) => {
                new.insert(changes);
                true
            }
            Entry::Occupied(_) => false,
        }
    }
}

/// What came near a player, and what is far away now.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Changes {
    pub near: Vec<ObjectId>,
    pub far: Vec<ObjectId>,
}

pub(crate) struct Views {
    distance: f32,
    viewers: BTreeMap<PlayerId, Viewer>,
}

impl Views {
    /// None if everybody hears of everything.
    pub fn new(distance: f32) -> Option<Self> {
        (distance > 0.0).then(|| Self {
            distance,
            viewers: BTreeMap::new(),
        })
    }

    pub fn add(&mut self, player: PlayerId) {
        let viewer = Viewer {
            view: View::Own,
            at: None,
            looked_from: None,
            next_look: 0.0,
            known: HashMap::new(),
        };
        self.viewers.insert(player, viewer);
    }

    pub fn remove(&mut self, player: PlayerId) {
        self.viewers.remove(&player);
    }

    pub fn set(&mut self, player: PlayerId, view: View) {
        if let Some(viewer) = self.viewers.get_mut(&player) {
            viewer.view = view;
        }
    }

    pub fn knows(&self, player: PlayerId, id: ObjectId) -> bool {
        let viewer = self.viewers.get(&player);
        viewer.is_some_and(|viewer| viewer.known.contains_key(&id))
    }

    /// Whether they need a message about changes. Not if they heard of the object after it was made, because the
    /// changes are in that already.
    ///
    /// * `number` - Of the message.
    pub fn needs(&self, player: PlayerId, id: ObjectId, number: u64) -> bool {
        let known = self.viewers.get(&player).and_then(|viewer| viewer.known.get(&id));
        known.is_some_and(|&changes| number > changes)
    }

    /// False if they knew it already.
    ///
    /// * `changes` - How many messages about changes are in what they are told of it now.
    pub fn learn(&mut self, player: PlayerId, id: ObjectId, changes: u64) -> bool {
        let Some(viewer) = self.viewers.get_mut(&player) else {
            return false;
        };
        viewer.learn(id, changes)
    }

    /// False if they did not know it.
    pub fn forget(&mut self, player: PlayerId, id: ObjectId) -> bool {
        let viewer = self.viewers.get_mut(&player);
        viewer.is_some_and(|viewer| viewer.known.remove(&id).is_some())
    }

    /// Whether a player sees something that is new.
    pub fn sees(&self, player: PlayerId, thing: &Thing) -> bool {
        let at = self.viewers.get(&player).and_then(|viewer| viewer.at);
        thing.owner == player || away(at, thing) <= self.reach(thing)
    }

    /// Up to which distance something is near.
    fn reach(&self, thing: &Thing) -> f32 {
        match thing.distance {
            own if own < 0.0 => f32::INFINITY,
            own if own > 0.0 => own,
            _ => self.distance,
        }
    }

    /// Finds out what changed for the players whose turn it is, or only for one of them.
    ///
    /// * `things` - All of them, by their numbers.
    pub fn look(
        &mut self,
        now: f64,
        things: &[Thing],
        only: Option<PlayerId>,
    ) -> Vec<(PlayerId, Changes)> {
        let mut first: BTreeMap<PlayerId, &Thing> = BTreeMap::new();
        for thing in things.iter().filter(|thing| thing.owner != 0) {
            let own = first.entry(thing.owner).or_insert(thing);
            if thing.is_player && !own.is_player {
                *own = thing;
            }
        }
        for (player, viewer) in &mut self.viewers {
            if let View::Object(id) = viewer.view {
                if let Ok(index) = things.binary_search_by_key(&id, |thing| thing.id) {
                    viewer.at = Some(things[index].position);
                    continue;
                }
                viewer.view = View::Own;
            }
            let own = first.get(player).map(|thing| thing.position);
            viewer.at = match viewer.view {
                View::Place(place) => Some(place),
                _ => own.or(viewer.at),
            };
        }
        let leap = self.distance * LEAP;
        let is_due = |player: PlayerId, viewer: &Viewer| match (viewer.looked_from, viewer.at) {
            _ if only.is_some() => only == Some(player),
            _ if now >= viewer.next_look => true,
            (Some(from), Some(at)) => length(sub(at, from)) > leap,
            (from, at) => from != at,
        };
        let viewers = self.viewers.iter();
        let due = viewers.filter(|&(&player, viewer)| is_due(player, viewer));
        let due: Vec<PlayerId> = due.map(|(&player, _)| player).collect();
        if due.is_empty() {
            return Vec::new();
        }
        let reaches: Vec<f32> = things.iter().map(|thing| self.reach(thing)).collect();
        let mut result = Vec::new();
        for player in due {
            let Some(viewer) = self.viewers.get_mut(&player) else {
                continue;
            };
            viewer.next_look = now + LOOK;
            viewer.looked_from = viewer.at;
            let mut changes = Changes::default();
            for (thing, &reach) in things.iter().zip(&reaches) {
                let away = away(viewer.at, thing);
                // Players always know what is theirs, so that they can use it.
                if thing.owner == player || away <= reach {
                    if viewer.learn(thing.id, thing.changes) {
                        changes.near.push(thing.id);
                    }
                } else if away > reach * MARGIN && viewer.known.remove(&thing.id).is_some() {
                    changes.far.push(thing.id);
                }
            }
            result.push((player, changes));
        }
        result
    }
}

/// How far something is from a place. Without a place, nothing is near.
fn away(from: Option<Vec3>, thing: &Thing) -> f32 {
    from.map_or(f32::INFINITY, |from| length(sub(thing.position, from)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(id: ObjectId, x: f32, owner: PlayerId, distance: f32) -> Thing {
        Thing {
            id,
            position: [x, 0.0, 0.0],
            owner,
            is_player: owner != 0,
            distance,
            changes: 0,
        }
    }

    fn look(views: &mut Views, now: f64, things: &[Thing]) -> (Vec<ObjectId>, Vec<ObjectId>) {
        let mut all = views.look(now, things, None);
        let changes = all.pop().map(|(_, changes)| changes).unwrap_or_default();
        (changes.near, changes.far)
    }

    #[test]
    fn knows_what_is_near_and_what_is_theirs() {
        assert!(Views::new(0.0).is_none(), "off by default");
        let mut views = Views::new(100.0).unwrap();
        views.add(1);
        // Everywhere, near, too far, further with a distance of its own, and their own.
        let mut things = vec![
            thing(1, 9000.0, 0, -1.0),
            thing(2, 99.0, 0, 0.0),
            thing(3, 101.0, 0, 0.0),
            thing(4, 399.0, 0, 400.0),
            thing(5, 0.0, 1, 0.0),
        ];
        assert_eq!(look(&mut views, 0.0, &things), (vec![1, 2, 4, 5], vec![]));
        // It does not come and go at the edge.
        things[1].position[0] = 114.0;
        assert_eq!(look(&mut views, 1.0, &things), (vec![], vec![]));
        things[1].position[0] = 116.0;
        assert_eq!(look(&mut views, 2.0, &things), (vec![], vec![2]));
        assert!(!views.knows(1, 2) && views.knows(1, 4));
    }

    #[test]
    fn leaves_out_changes_that_a_player_knows_already() {
        let mut views = Views::new(100.0).unwrap();
        views.add(1);
        let mut things = vec![thing(1, 0.0, 0, 0.0)];
        views.set(1, View::Place([0.0; 3]));
        things[0].changes = 5;
        assert_eq!(look(&mut views, 0.0, &things).0, [1]);
        things[0].changes = 6;
        assert_eq!(look(&mut views, 1.0, &things).0, [0; 0]);
        assert_eq!([4, 5, 6].map(|number| views.needs(1, 1, number)), [false, false, true]);
        assert!(!views.learn(1, 1, 9) && views.needs(1, 1, 6), "it knows it already");
        assert!(views.forget(1, 1) && !views.needs(1, 1, 7));
        assert!(views.learn(1, 1, 7) && !views.needs(1, 1, 7));
    }

    #[test]
    fn looks_at_once_after_a_leap_and_otherwise_in_turns() {
        let mut views = Views::new(100.0).unwrap();
        views.add(1);
        let mut things = vec![thing(1, 0.0, 1, 0.0), thing(2, 105.0, 0, 0.0)];
        assert_eq!(look(&mut views, 0.0, &things).0, [1]);
        things[0].position[0] = 9.0;
        assert_eq!(look(&mut views, 0.1, &things).0, [0; 0], "it is not their turn");
        assert_eq!(look(&mut views, 0.3, &things).0, [2]);
        things[0].position[0] = 900.0;
        assert_eq!(look(&mut views, 0.31, &things), (vec![], vec![2]));
    }

    #[test]
    fn looks_from_where_code_says() {
        let mut views = Views::new(10.0).unwrap();
        views.add(1);
        // Something that they own is there before their character.
        let mut things = vec![thing(1, 500.0, 1, 0.0), thing(2, 0.0, 1, 0.0), thing(3, 1.0, 0, 0.0)];
        things[0].is_player = false;
        things.push(thing(4, 200.0, 0, 0.0));
        things.push(thing(5, 201.0, 0, 0.0));
        assert_eq!(look(&mut views, 0.0, &things).0, [1, 2, 3]);
        views.set(1, View::Object(4));
        assert_eq!(look(&mut views, 0.1, &things), (vec![4, 5], vec![3]));
        views.set(1, View::Place([0.0; 3]));
        assert_eq!(look(&mut views, 0.2, &things), (vec![3], vec![4, 5]));
        // Without the object, from their own again. Without their own, from where that was.
        views.set(1, View::Object(4));
        things.remove(3);
        assert_eq!(look(&mut views, 0.3, &things), (vec![], vec![]));
        things.remove(1);
        things.remove(0);
        assert_eq!(look(&mut views, 1.0, &things), (vec![], vec![]));
        assert!(views.knows(1, 3));
    }
}
