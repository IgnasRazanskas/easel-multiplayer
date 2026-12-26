//! What predicted characters walk in: the colliders of a scene, without a simulation. It uses the same
//! engine as [`crate::physics`].
//!
//! A world that steps sorts its search tree again in each step, and what the engine finds first decides
//! where a character slides in a corner. So the world of a server and that of a game never agree to the
//! last bit. This one has no past: each step makes a small tree of what is near, always in the same order.

use crate::loader::{Loader, Planned, Source};
use crate::movement::{AnyMovement, Path};
use crate::physics::{
    array, build_collider, controller_of, direction, lift, point, quat, rotation, vector,
};
use crate::rate::TickRate;
use crate::scene::{BodyType, Pose};
use easel_net::math::{
    add, dot, inverse, length, normalize, rotate, scale, sub, turn, Quat, Vec3, NO_ROTATION,
};
use easel_net::{ObjectId, Result, Vars};
use rapier3d::control::{CharacterLength, KinematicCharacterController};
use rapier3d::parry::bounding_volume::{Aabb, BoundingVolume};
use rapier3d::parry::partitioning::{Bvh, BvhBuildStrategy};
use rapier3d::parry::query::{DefaultQueryDispatcher, ShapeCastOptions};
use rapier3d::prelude::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Steps since the server started. [`TickRate`] says how long they are.
pub type Tick = u32;
/// Where something is, in the world.
pub type Place = (Vec3, Quat);

/// Seconds that a moving thing is thought to go on as it was seen last.
const MAX_GUESS: f64 = 0.5;
/// More seconds between two places say nothing about how fast it is now: it was at rest.
const MAX_GAP: f64 = 0.15;
/// How many places are kept of what is seen.
const MAX_SEEN: usize = 16;
/// Seconds after which a third of a change of [`Map::carry`] can still be seen.
const EASE: f32 = 0.1;
/// Something this many metres above another still stands on it.
const STAND_GAP: f32 = 0.15;
/// Things that push a character out of the way in one step, at most.
const MAX_PUSHES: usize = 4;
/// Predicted characters go through each other, and are pushed apart with this speed in metres per second.
/// If they were walls, a small mistake about where another one is would decide between standing still and
/// walking past, and the game would be corrected by metres.
const PART_SPEED: f32 = 2.0;
/// How many metres they have to be in each other for that speed. It is less before.
const PART_DEPTH: f32 = 0.3;

/// Where a networked object was, is and will be.
pub enum Track {
    /// Where it was since which step, as the server knows it.
    Known(VecDeque<Known>),
    /// Where the server said it was, at which time in seconds. What comes after that is a guess.
    Seen(VecDeque<(f64, Place)>),
    /// Everyone can work out where it is.
    Path {
        path: Box<dyn Path>,
        start: Pose,
        vars: Vars,
    },
}

#[derive(Clone, Copy)]
pub struct Known {
    since: Tick,
    place: Place,
    /// It was put there at once, and did not move there.
    is_jump: bool,
}

impl Track {
    pub fn known(since: Tick, place: Place) -> Self {
        let known = Known {
            since,
            place,
            is_jump: false,
        };
        Self::Known([known].into())
    }

    /// Whether it was put somewhere else in the step that begins at a tick.
    fn jumps(&self, tick: Tick) -> bool {
        let Self::Known(places) = self else {
            return false; // of what it saw jump, it forgot where that was before
        };
        let mut newest = places.iter().rev();
        newest.any(|known| known.since == tick + 1 && known.is_jump)
    }

    /// Something that was there when the game first heard of it.
    pub fn seen(place: Place) -> Self {
        Self::Seen([(f64::NEG_INFINITY, place)].into())
    }

    /// In seconds of the server.
    fn at_time(&self, time: f64, rate: TickRate) -> Place {
        match self {
            Self::Known(_) => self.at((time / f64::from(rate.dt())) as Tick, rate),
            Self::Seen(places) => guess(places, time),
            Self::Path { path, start, vars } => {
                let pose = path.place(start, vars, time);
                (pose.position, pose.rotation)
            }
        }
    }

    fn at(&self, tick: Tick, rate: TickRate) -> Place {
        match self {
            Self::Known(places) => {
                let before = places.iter().rev().find(|known| known.since <= tick);
                before
                    .or(places.front())
                    .map_or(([0.0; 3], NO_ROTATION), |known| known.place)
            }
            _ => self.at_time(rate.seconds(tick), rate),
        }
    }

    fn is_resting(&self) -> bool {
        match self {
            Self::Known(places) => places.len() <= 1,
            Self::Seen(places) => {
                let last = places.back().map(|(_, place)| place);
                places.iter().all(|(_, place)| Some(place) == last)
            }
            Self::Path { .. } => false,
        }
    }
}

/// Between two places that were seen, or on from the last two with the same speed.
fn guess(places: &VecDeque<(f64, Place)>, time: f64) -> Place {
    let Some(&(last_time, last)) = places.back() else {
        return ([0.0; 3], NO_ROTATION);
    };
    let Some(next) = places.iter().position(|(at, _)| *at > time) else {
        let Some(&(before_time, before)) = places.len().checked_sub(2).and_then(|i| places.get(i))
        else {
            return last;
        };
        let gap = last_time - before_time;
        if gap > MAX_GAP {
            return last;
        }
        let on = (time - last_time).min(MAX_GUESS) / gap;
        return between(before, last, 1.0 + on as f32);
    };
    if next == 0 {
        return places[0].1;
    }
    let ((from_time, from), (to_time, to)) = (places[next - 1], places[next]);
    let part = if to_time - from_time > MAX_GAP {
        0.0 // objects at rest are rarely sent, so it was still there
    } else {
        ((time - from_time) / (to_time - from_time)) as f32
    };
    between(from, to, part)
}

/// * `part` - 0 for the first and 1 for the second. More goes on in the same way.
pub(crate) fn between(a: Place, b: Place, part: f32) -> Place {
    if a == b {
        return b;
    }
    let position = add(a.0, scale(sub(b.0, a.0), part));
    let change = rotation(turn(b.1, inverse(a.1))).scaled_axis();
    let turned = UnitQuaternion::from_scaled_axis(change * part) * rotation(a.1);
    (position, quat(&turned))
}

type UnitQuaternion = rapier3d::na::UnitQuaternion<Real>;

struct Part {
    collider: ColliderHandle,
    /// Where the collider is, relative to the object. None if it stays where it is.
    offset: Option<Isometry<Real>>,
}

struct Object {
    parts: Vec<Part>,
    track: Track,
    is_resting: bool,
    character: Option<Character>,
}

#[derive(Clone)]
struct Character {
    shape: SharedShape,
    offset: Isometry<Real>,
    groups: InteractionGroups,
    controller: KinematicCharacterController,
    gravity_scale: f32,
}

/// What the next step of any character depends on, beside its own state.
#[derive(Clone, Debug, PartialEq)]
pub struct Stand {
    pub position: Vec3,
    pub rotation: Quat,
    pub is_grounded: bool,
    /// The networked object that it stands on, or 0. It moves along with that.
    pub ground: ObjectId,
}

/// A character that walks against something that can move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub object: ObjectId,
    /// Metres per second that the character would go on with, without it.
    pub velocity: Vec3,
    /// Newton.
    pub force: f32,
}

/// What a step did beside moving the character.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub pushes: Vec<Push>,
    /// Whether a networked object was near, so the result depends on where that is.
    pub is_near_object: bool,
}

pub struct Map {
    rate: TickRate,
    gravity: Vec3,
    colliders: ColliderSet,
    /// The engine wants it. Nothing here needs bodies.
    bodies: RigidBodySet,
    /// By the numbers of the colliders.
    scenery: Bvh,
    objects: BTreeMap<ObjectId, Object>,
    /// The colliders of objects that do not move now.
    resting: Bvh,
    moving: BTreeSet<ObjectId>,
    /// Is another one if the scenery is.
    number: u64,
    /// How far things are shown from where they were, because what carries them is. See [`Map::carry`].
    carried: BTreeMap<ObjectId, Vec3>,
}

impl Map {
    /// Reads the scenery of a scene: all colliders that are not of a networked object.
    pub fn new(loader: &mut Loader, scene: &str, rate: TickRate) -> Result<Self> {
        let file = loader.scene(scene)?;
        let mut map = Self {
            rate,
            gravity: file.settings.gravity,
            colliders: ColliderSet::new(),
            bodies: RigidBodySet::new(),
            scenery: Bvh::new(),
            objects: BTreeMap::new(),
            resting: Bvh::new(),
            moving: BTreeSet::new(),
            number: 0xcbf2_9ce4_8422_2325,
            carried: BTreeMap::new(),
        };
        map.note(&file.settings.gravity);
        let mut leaves = Vec::new();
        for part in loader.scenery(&file)? {
            let kind = part.rigidbody.map(|rigidbody| rigidbody.body_type);
            if part.character.is_some() || kind == Some(BodyType::Dynamic) {
                continue; // each game has its own
            }
            let Some(collider) = solid(&part) else {
                continue;
            };
            let aabb = collider.compute_aabb();
            map.note(aabb.mins.coords.as_slice());
            map.note(aabb.maxs.coords.as_slice());
            leaves.push((index(map.colliders.insert(collider)) as usize, aabb));
        }
        map.scenery = Bvh::from_iter(BvhBuildStrategy::Binned, leaves);
        Ok(map)
    }

    fn note(&mut self, values: &[f32]) {
        for value in values {
            let mixed = self.number ^ u64::from(value.to_bits());
            self.number = mixed.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn rate(&self) -> TickRate {
        self.rate
    }

    /// Adds a networked object with its colliders, replacing one with the same number.
    ///
    /// * `place` - Where it was spawned. What is in it and does not move with it stays there.
    pub fn add(
        &mut self,
        loader: &mut Loader,
        source: &Source,
        id: ObjectId,
        place: Place,
        track: Track,
    ) -> Result<()> {
        let parts = loader.parts(source)?;
        self.remove(id);
        let mut root: Option<Isometry<Real>> = None;
        let mut object = Object {
            parts: Vec::new(),
            track,
            is_resting: false,
            character: None,
        };
        for part in parts.iter() {
            let at = isometry(&part.pose);
            let is_root = root.is_none();
            let root = *root.get_or_insert(at);
            let Some(mut collider) = solid(part) else {
                continue;
            };
            let kind = part.rigidbody.map(|rigidbody| rigidbody.body_type);
            if !is_root && (part.character.is_some() || kind == Some(BodyType::Dynamic)) {
                continue; // each game has its own
            }
            let offset = root.inverse() * collider.position();
            if let (true, Some(settings)) = (is_root, &part.character) {
                object.character = Some(Character {
                    shape: collider.shared_shape().clone(),
                    offset,
                    groups: collider.collision_groups(),
                    controller: controller_of(settings),
                    gravity_scale: settings.gravity_scale,
                });
            }
            // As in the world of the server: a child without a Kinematic body stays where it was.
            let follows = is_root || kind == Some(BodyType::Kinematic);
            collider.set_position(at_place(place) * offset);
            object.parts.push(Part {
                collider: self.colliders.insert(collider),
                offset: follows.then_some(offset),
            });
        }
        self.objects.insert(id, object);
        self.moving.insert(id);
        self.sort(id);
        Ok(())
    }

    pub fn remove(&mut self, id: ObjectId) {
        let Some(object) = self.objects.remove(&id) else {
            return;
        };
        self.moving.remove(&id);
        self.carried.remove(&id);
        for part in object.parts {
            if object.is_resting {
                self.resting.remove(index(part.collider));
            }
            let mut islands = IslandManager::new();
            self.colliders
                .remove(part.collider, &mut islands, &mut self.bodies, false);
        }
    }

    pub fn is_character(&self, id: ObjectId) -> bool {
        self.objects
            .get(&id)
            .is_some_and(|object| object.character.is_some())
    }

    /// The server says where an object is from a step on.
    ///
    /// * `is_jump` - It did not move there, so it does not take along what stood on it.
    pub fn set_known(&mut self, id: ObjectId, tick: Tick, place: Place, is_jump: bool) {
        let Some(Object {
            track: Track::Known(places),
            ..
        }) = self.objects.get_mut(&id)
        else {
            return;
        };
        while places.back().is_some_and(|known| known.since >= tick) {
            places.pop_back();
        }
        if places.back().is_some_and(|known| known.place == place) {
            return;
        }
        places.push_back(Known {
            since: tick,
            place,
            is_jump,
        });
        self.sort(id);
    }

    /// Nobody will ask anymore where things were before a step.
    pub fn forget_before(&mut self, tick: Tick) {
        for id in self.moving.iter().copied().collect::<Vec<_>>() {
            if let Some(Object {
                track: Track::Known(places),
                ..
            }) = self.objects.get_mut(&id)
            {
                while places.get(1).is_some_and(|known| known.since <= tick) {
                    places.pop_front();
                }
            }
            self.sort(id);
        }
    }

    /// Something was seen at a time, in seconds of the server.
    ///
    /// * `is_jump` - It did not move there, so nothing follows from where it was before.
    pub fn set_seen(&mut self, id: ObjectId, time: f64, place: Place, is_jump: bool) {
        let Some(Object {
            track: Track::Seen(places),
            ..
        }) = self.objects.get_mut(&id)
        else {
            return;
        };
        if places.back().is_some_and(|(last, _)| *last >= time) {
            return; // it was overtaken on the way
        }
        if is_jump {
            places.clear();
        }
        places.push_back((time, place));
        if places.len() > MAX_SEEN {
            places.pop_front();
        }
        self.sort(id);
    }

    /// Its variables changed, which can say where it goes.
    pub fn set_vars(&mut self, id: ObjectId, new: Vars) {
        if let Some(Object {
            track: Track::Path { vars, .. },
            ..
        }) = self.objects.get_mut(&id)
        {
            vars.extend(new);
        }
    }

    /// Where it was seen last.
    pub fn last_seen(&self, id: ObjectId) -> Option<Place> {
        match &self.objects.get(&id)?.track {
            Track::Seen(places) => places.back().map(|(_, place)| *place),
            _ => None,
        }
    }

    pub fn place(&self, id: ObjectId, tick: Tick) -> Option<Place> {
        Some(self.objects.get(&id)?.track.at(tick, self.rate))
    }

    /// Where something with a path is at a time in seconds.
    pub fn path(&self, id: ObjectId, time: f64) -> Option<Place> {
        let track = &self.objects.get(&id)?.track;
        matches!(track, Track::Path { .. }).then(|| track.at_time(time, self.rate))
    }

    /// How far something without a path is from one time to another. Games show it where it was, and what
    /// stands on it has to be shown there too.
    pub fn lag(&self, id: ObjectId, from: f64, to: f64) -> Vec3 {
        let rate = self.rate;
        match self.objects.get(&id).map(|object| &object.track) {
            Some(track @ Track::Seen(_)) => {
                sub(track.at_time(to, rate).0, track.at_time(from, rate).0)
            }
            _ => [0.0; 3],
        }
    }

    /// Something with a path is shown where it is now, and everything else where it was. So what stands on
    /// it has to be shown further on too.
    ///
    /// * `place` - Where it was at `time`.
    /// * `shown` - The time at which things with a path are shown.
    pub fn carry(
        &mut self,
        id: ObjectId,
        place: Place,
        time: f64,
        shown: f64,
        dt: f32,
    ) -> Option<Place> {
        let mut to = place;
        if let Some(carrier) = self.carrier(id, place, time) {
            let (then, now) = (
                at_place(carrier.at_time(time, self.rate)),
                at_place(carrier.at_time(shown, self.rate)),
            );
            let moved = now * then.inverse() * at_place(place);
            to = (array(&moved.translation.vector), quat(&moved.rotation));
        }
        let wanted = sub(to.0, place.0);
        let before = self.carried.get(&id).copied().unwrap_or([0.0; 3]);
        // Not at once, for when it steps on or off.
        let offset = add(wanted, scale(sub(before, wanted), libm::expf(-dt / EASE)));
        if length(offset) < 0.001 && to == place {
            self.carried.remove(&id);
            return None;
        }
        self.carried.insert(id, offset);
        Some((add(place.0, offset), to.1))
    }

    /// The thing with a path that an object stands on.
    fn carrier(&self, id: ObjectId, place: Place, time: f64) -> Option<&Track> {
        let own = self.region(self.objects.get(&id)?, place)?;
        let up = array(&direction(scale(self.gravity, -1.0)));
        let middle = array(&own.center().coords);
        for object in self.moving.iter().filter_map(|id| self.objects.get(id)) {
            if !matches!(object.track, Track::Path { .. }) {
                continue;
            }
            let Some(other) = self.region(object, object.track.at_time(time, self.rate)) else {
                continue;
            };
            // From its middle down to a bit below it.
            let half = dot(array(&own.half_extents()), up.map(f32::abs));
            let foot = sub(middle, scale(up, half + STAND_GAP));
            let line = Aabb::from_points([point(middle), point(foot)]);
            if other.intersects(&line) {
                return Some(&object.track);
            }
        }
        None
    }

    /// What an object takes up at a place.
    fn region(&self, object: &Object, place: Place) -> Option<Aabb> {
        let parts = object.parts.iter().filter_map(|part| {
            let shape = self.colliders.get(part.collider)?.shape();
            Some(shape.compute_aabb(&(at_place(place) * part.offset?)))
        });
        parts.reduce(|all, one| all.merged(&one))
    }

    /// Puts an object among those that move, or that do not.
    fn sort(&mut self, id: ObjectId) {
        let Some(object) = self.objects.get_mut(&id) else {
            return;
        };
        let is_resting = object.track.is_resting();
        if is_resting == object.is_resting {
            return;
        }
        object.is_resting = is_resting;
        if is_resting {
            self.moving.remove(&id);
            let place = object.track.at(Tick::MAX, self.rate);
            for part in &object.parts {
                let Some(collider) = self.colliders.get_mut(part.collider) else {
                    continue;
                };
                collider.user_data = id.into();
                if let Some(offset) = part.offset {
                    collider.set_position(at_place(place) * offset);
                }
                self.resting
                    .insert(collider.compute_aabb(), index(part.collider));
            }
        } else {
            self.moving.insert(id);
            for part in &object.parts {
                self.resting.remove(index(part.collider));
            }
        }
    }

    /// Lets a character take the step that begins at a tick.
    pub(crate) fn step(
        &mut self,
        id: ObjectId,
        tick: Tick,
        movement: &dyn AnyMovement,
        stand: &mut Stand,
        state: &mut Vec<u32>,
        input: &[u32],
    ) -> Outcome {
        let Some(character) = self
            .objects
            .get(&id)
            .and_then(|object| object.character.clone())
        else {
            return Outcome::default();
        };
        let mut mover = Mover {
            map: self,
            id,
            tick,
            character,
            stand: stand.clone(),
            outcome: Outcome::default(),
            push_force: 0.0,
        };
        mover.ride();
        mover.make_way();
        mover.part();
        movement.step(&mut mover, state, input);
        mover.find_ground();
        *stand = mover.stand;
        mover.outcome
    }

    /// Everything solid in a region, as it is at the end of a step, in the same order on all computers.
    ///
    /// * `without` - The character itself, and what it should not touch now.
    fn near(&mut self, region: &Aabb, tick: Tick, without: [ObjectId; 2]) -> Near {
        let mut scenery: Vec<u32> = self.scenery.intersect_aabb(region).collect();
        scenery.sort_unstable();
        let mut near = Near {
            tree: Bvh::new(),
            objects: Vec::new(),
            soft: Vec::new(),
        };
        for leaf in scenery {
            if let Some((collider, _)) = self.colliders.get_unknown_gen(leaf) {
                near.tree.insert(collider.compute_aabb(), leaf);
            }
        }
        let mut ids: BTreeSet<ObjectId> = self.moving.clone();
        for leaf in self.resting.intersect_aabb(region) {
            if let Some((collider, _)) = self.colliders.get_unknown_gen(leaf) {
                ids.insert(collider.user_data as ObjectId);
            }
        }
        for id in ids.into_iter().filter(|id| !without.contains(id)) {
            let Some(object) = self.objects.get(&id) else {
                continue;
            };
            let place = at_place(object.track.at(tick + 1, self.rate));
            let is_soft = object.character.is_some();
            let mut is_near = false;
            for part in &object.parts {
                let Some(collider) = self.colliders.get_mut(part.collider) else {
                    continue;
                };
                if let (Some(offset), false) = (part.offset, object.is_resting) {
                    collider.set_position(place * offset);
                }
                let aabb = collider.compute_aabb();
                if aabb.intersects(region) {
                    collider.user_data = id.into();
                    if !is_soft {
                        near.tree.insert(aabb, index(part.collider));
                    }
                    is_near = true;
                }
            }
            if is_near && is_soft {
                near.soft.push(id);
            } else if is_near {
                near.objects.push(id);
            }
        }
        near
    }
}

struct Near {
    /// Without other characters. A game only guesses where those are, and as walls they would throw its own
    /// one around.
    tree: Bvh,
    objects: Vec<ObjectId>,
    /// Other characters.
    soft: Vec<ObjectId>,
}

fn index(collider: ColliderHandle) -> u32 {
    collider.into_raw_parts().0
}

fn at_place((position, turned): Place) -> Isometry<Real> {
    Isometry::from_parts(vector(position).into(), rotation(turned))
}

fn isometry(pose: &Pose) -> Isometry<Real> {
    at_place((pose.position, pose.rotation))
}

/// The collider of a part where it is in the world, if others cannot go through it.
fn solid(part: &Planned) -> Option<Collider> {
    let settings = part
        .collider
        .as_ref()
        .filter(|collider| !collider.trigger)?;
    let builder = build_collider(settings, part.pose.scale, part.geometry.as_deref())?;
    let mut collider = builder.build();
    let offset = *collider.position();
    collider.set_position(isometry(&part.pose) * offset);
    Some(collider)
}

/// A character during one step of its [`crate::Movement`].
pub struct Mover<'a> {
    map: &'a mut Map,
    id: ObjectId,
    tick: Tick,
    character: Character,
    stand: Stand,
    outcome: Outcome,
    push_force: f32,
}

impl Mover<'_> {
    /// Seconds that this step takes, by the tick rate of the game.
    pub fn dt(&self) -> f32 {
        self.map.rate.dt()
    }

    /// Steps per second.
    pub fn tick_rate(&self) -> u32 {
        self.map.rate.per_second()
    }

    /// Where the character is in the world.
    pub fn position(&self) -> Vec3 {
        self.stand.position
    }

    pub fn rotation(&self) -> Quat {
        self.stand.rotation
    }

    /// Turns the character. `math::from_yaw` makes a rotation of an angle.
    pub fn set_rotation(&mut self, rotation: Quat) {
        self.stand.rotation = rotation;
    }

    /// Whether it stood on something after the last [`Mover::walk`], also that of the step before.
    pub fn is_grounded(&self) -> bool {
        self.stand.is_grounded
    }

    /// Metres per second squared, with the Gravity Scale of the Character Controller.
    pub fn gravity(&self) -> f32 {
        length(self.map.gravity) * self.character.gravity_scale
    }

    /// The direction against gravity.
    pub fn up(&self) -> Vec3 {
        array(&direction(scale(self.map.gravity, -1.0)))
    }

    /// How hard the character pushes things that it walks against, in newton. 0 for not at all, which it is
    /// at the start of each step.
    pub fn set_push_force(&mut self, force: f32) {
        self.push_force = force;
    }

    /// Moves by some metres, around obstacles, over steps and down slopes, as the Character Controller says.
    /// Gives how far it got.
    pub fn walk(&mut self, delta: Vec3) -> Vec3 {
        let controller = self.character.controller;
        let (moved, is_grounded) = self.glide(&controller, delta, 0, self.push_force);
        self.stand.is_grounded = is_grounded;
        moved
    }

    /// For `rules/movement.js`: 1 if it stands on something, the gravity, the direction against that, the
    /// position and the rotation.
    pub fn numbers(&self) -> [f32; 12] {
        let is_grounded = f32::from(u8::from(self.is_grounded()));
        let ([a, b, c], [x, y, z], [i, j, k, w]) = (self.up(), self.position(), self.rotation());
        [is_grounded, self.gravity(), a, b, c, x, y, z, i, j, k, w]
    }

    fn pose(&self) -> Isometry<Real> {
        at_place((self.stand.position, self.stand.rotation)) * self.character.offset
    }

    fn margin(&self) -> f32 {
        let CharacterLength::Absolute(margin) = self.character.controller.offset else {
            return 0.0;
        };
        margin
    }

    fn glide(
        &mut self,
        controller: &KinematicCharacterController,
        delta: Vec3,
        without: ObjectId,
        force: f32,
    ) -> (Vec3, bool) {
        let mut controller = *controller;
        controller.up = direction(scale(self.map.gravity, -1.0));
        let at = self.pose();
        let absolute = |length: CharacterLength| match length {
            CharacterLength::Absolute(length) | CharacterLength::Relative(length) => length,
        };
        let reach = absolute(controller.offset) * 2.0
            + controller.snap_to_ground.map_or(0.0, absolute)
            + controller.autostep.map_or(0.0, |step| {
                absolute(step.max_height) + absolute(step.min_width)
            })
            + 0.1;
        let shape = self.character.shape.clone();
        let start = shape.compute_aabb(&at);
        let end = shape.compute_aabb(&(Translation::from(vector(delta)) * at));
        let region = start.merged(&end).loosened(reach);
        let near = self.map.near(&region, self.tick, [self.id, without]);
        self.outcome.is_near_object |= !near.objects.is_empty() || !near.soft.is_empty();
        let queries = QueryPipeline {
            dispatcher: &DefaultQueryDispatcher,
            bvh: &near.tree,
            bodies: &self.map.bodies,
            colliders: &self.map.colliders,
            filter: QueryFilter::new()
                .exclude_sensors()
                .groups(self.character.groups),
        };
        let raised = lift(self.map.rate, &controller, &queries, &*shape, &at, delta);
        let at = Translation::from(vector(raised)) * at;
        let mut hits = Vec::new();
        let dt = self.map.rate.dt();
        let result = controller.move_shape(dt, &queries, &*shape, &at, vector(delta), |hit| {
            hits.push((hit.handle, array(&hit.translation_remaining)));
        });
        let up = array(&controller.up);
        for (handle, rest) in hits {
            let object = self
                .map
                .colliders
                .get(handle)
                .map_or(0, |collider| collider.user_data) as ObjectId;
            let sideways = sub(rest, scale(up, dot(rest, up)));
            if force > 0.0 && object != 0 && length(sideways) > 0.0 {
                self.outcome.pushes.push(Push {
                    object,
                    velocity: scale(sideways, 1.0 / dt),
                    force,
                });
            }
        }
        let moved = add(raised, array(&result.translation));
        self.stand.position = add(self.stand.position, moved);
        (moved, result.grounded)
    }

    /// Only slides along what is in the way.
    fn plain_controller(&self) -> KinematicCharacterController {
        KinematicCharacterController {
            autostep: None,
            snap_to_ground: None,
            ..self.character.controller
        }
    }

    /// Goes along with what it stands on.
    fn ride(&mut self) {
        let ground = self.stand.ground;
        let Some(object) = self.map.objects.get(&ground) else {
            return;
        };
        let rate = self.map.rate;
        let (from, to) = (object.track.at(self.tick, rate), object.track.at(self.tick + 1, rate));
        if from == to || object.track.jumps(self.tick) {
            return;
        }
        let offset = rotate(inverse(from.1), sub(self.stand.position, from.0));
        let delta = sub(add(to.0, rotate(to.1, offset)), self.stand.position);
        self.glide(&self.plain_controller(), delta, ground, 0.0);
    }

    /// Steps out of what moved into it, such as a door.
    fn make_way(&mut self) {
        let margin = self.margin();
        for _ in 0..MAX_PUSHES {
            let at = self.pose();
            let shape = self.character.shape.clone();
            let region = shape.compute_aabb(&at).loosened(margin);
            let near = self.map.near(&region, self.tick, [self.id, 0]);
            let mut push = None;
            'search: for id in near.objects {
                for part in &self.map.objects[&id].parts {
                    let Some(other) = self.map.colliders.get(part.collider) else {
                        continue;
                    };
                    if !other.collision_groups().test(self.character.groups) {
                        continue;
                    }
                    let contact = rapier3d::parry::query::contact(
                        &at,
                        &*shape,
                        other.position(),
                        other.shape(),
                        margin,
                    );
                    let Ok(Some(contact)) = contact else {
                        continue;
                    };
                    if contact.dist < margin * 0.5 {
                        push = Some((id, scale(array(&contact.normal1), contact.dist - margin)));
                        break 'search;
                    }
                }
            }
            let Some((id, delta)) = push else {
                return;
            };
            let (moved, _) = self.glide(&self.plain_controller(), delta, id, 0.0);
            if length(moved) < 0.0001 {
                return; // something else is in the way
            }
        }
    }

    /// Goes a bit away from another character that it is in.
    fn part(&mut self) {
        let at = self.pose();
        let shape = self.character.shape.clone();
        let near = self
            .map
            .near(&shape.compute_aabb(&at), self.tick, [self.id, 0]);
        let up = self.up();
        for id in near.soft {
            for part in &self.map.objects[&id].parts {
                let Some(other) = self.map.colliders.get(part.collider) else {
                    continue;
                };
                if !other.collision_groups().test(self.character.groups) {
                    continue;
                }
                let contact = rapier3d::parry::query::contact(
                    &at,
                    &*shape,
                    other.position(),
                    other.shape(),
                    0.0,
                );
                let Ok(Some(contact)) = contact else {
                    continue;
                };
                let away = scale(array(&contact.normal1), -1.0);
                let mut away = normalize(sub(away, scale(up, dot(away, up))));
                if away == [0.0; 3] {
                    // Exactly above each other, so one goes this way and the other that way.
                    away = [if self.id < id { 1.0 } else { -1.0 }, 0.0, 0.0];
                }
                let speed = PART_SPEED * (-contact.dist / PART_DEPTH).min(1.0);
                self.glide(&self.plain_controller(), scale(away, speed * self.dt()), 0, 0.0);
                return;
            }
        }
    }

    fn find_ground(&mut self) {
        self.stand.ground = 0;
        if !self.stand.is_grounded || !self.outcome.is_near_object {
            return;
        }
        let at = self.pose();
        let shape = self.character.shape.clone();
        let distance = self.margin() * 2.0 + 0.05;
        let down = direction(self.map.gravity);
        let region = shape.compute_aabb(&at).loosened(distance);
        let near = self.map.near(&region, self.tick, [self.id, 0]);
        let queries = QueryPipeline {
            dispatcher: &DefaultQueryDispatcher,
            bvh: &near.tree,
            bodies: &self.map.bodies,
            colliders: &self.map.colliders,
            filter: QueryFilter::new()
                .exclude_sensors()
                .groups(self.character.groups),
        };
        let options = ShapeCastOptions::with_max_time_of_impact(distance);
        if let Some((hit, _)) = queries.cast_shape(&at, &down, &*shape, options) {
            let ground = self
                .map
                .colliders
                .get(hit)
                .map_or(0, |collider| collider.user_data);
            // Nobody is carried by another character. Where that is, is mostly a guess.
            if !self.map.is_character(ground as ObjectId) {
                self.stand.ground = ground as ObjectId;
            }
        }
    }
}
