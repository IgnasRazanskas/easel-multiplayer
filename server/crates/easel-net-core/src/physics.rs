//! The physics of a scene, built like `physics.js` of the game does it. Only this file and `map.rs` know
//! Rapier, so another version of it can only break things there.

use crate::mesh::Geometry;
use crate::rate::TickRate;
use crate::scene::{BodyType, Character, Collider, Joint, JointType, Pose, Rigidbody, Shape};
use easel_net::math::{add, dot, inverse, length, mul, normalize, scale, turn, Quat, Vec3};
use easel_net::ObjectId;
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::geometry;
use rapier3d::na::{Quaternion, Translation3, Unit, UnitQuaternion};
use rapier3d::parry::bounding_volume::BoundingVolume;
use rapier3d::parry::query::{self, DefaultQueryDispatcher, PersistentQueryDispatcher};
use rapier3d::prelude::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// Steps per second of a game that chose nothing else.
#[deprecated(note = "a game can have another tick rate: ask `World::tick_rate`")]
pub const TICK_RATE: u32 = 60;
/// Seconds of a step in a game that chose no other tick rate.
#[deprecated(note = "a game can have another tick rate: use `Mover::dt`, or the `dt` that your function gets")]
pub const STEP: f32 = 1.0 / 60.0;

/// Names a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Body(RigidBodyHandle);

/// What to make a body of.
pub struct BodyParts<'a> {
    pub pose: &'a Pose,
    pub rigidbody: Option<Rigidbody>,
    pub collider: Option<Collider>,
    pub character: Option<Character>,
    /// The mesh of the object, for the shapes that need one.
    pub geometry: Option<&'a Geometry>,
    /// The networked object it is a part of, or 0.
    pub object: ObjectId,
}

/// Two bodies began or stopped to touch. The objects are 0 for scenery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    pub a: ObjectId,
    pub b: ObjectId,
    pub started: bool,
    /// Whether one of them is a trigger.
    pub trigger: bool,
}

/// What a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// 0 for scenery.
    pub object: ObjectId,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

pub struct Physics {
    /// The objects of colliders that were removed since the last step, which says that their touches ended.
    removed: HashMap<ColliderHandle, ObjectId>,
    gravity: Vec3,
    rate: TickRate,
    pipeline: PhysicsPipeline,
    parameters: IntegrationParameters,
    islands: IslandManager,
    broad_phase: DefaultBroadPhase,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    ccd_solver: CCDSolver,
    contacts: Contacts,
    entries: HashMap<RigidBodyHandle, Entry>,
}

struct Entry {
    collider: Option<ColliderHandle>,
    character: Option<Walker>,
    own_type: RigidBodyType,
    /// It follows where a game says it is.
    is_remote: bool,
}

/// Moves a character like the class `Character` of the game.
struct Walker {
    controller: KinematicCharacterController,
    gravity_scale: f32,
    delta: Vec3,
    vertical_speed: f32,
    is_grounded: bool,
}

pub(crate) fn vector(v: Vec3) -> Vector<Real> {
    Vector::new(v[0], v[1], v[2])
}

pub(crate) fn point(v: Vec3) -> Point<Real> {
    Point::new(v[0], v[1], v[2])
}

pub(crate) fn array(v: &Vector<Real>) -> Vec3 {
    [v.x, v.y, v.z]
}

pub(crate) fn rotation(q: Quat) -> UnitQuaternion<Real> {
    UnitQuaternion::from_quaternion(Quaternion::new(q[3], q[0], q[1], q[2]))
}

pub(crate) fn quat(rotation: &UnitQuaternion<Real>) -> Quat {
    [rotation.i, rotation.j, rotation.k, rotation.w]
}

/// A direction of length 1. Up for a zero vector.
pub(crate) fn direction(v: Vec3) -> Unit<Vector<Real>> {
    let v = if length(v) > 0.0 { v } else { [0.0, 1.0, 0.0] };
    Unit::new_normalize(vector(v))
}

impl Physics {
    pub fn new(gravity: Vec3, rate: TickRate) -> Self {
        let mut parameters = IntegrationParameters::default();
        parameters.dt = rate.dt();
        Self {
            removed: HashMap::new(),
            gravity,
            rate,
            pipeline: PhysicsPipeline::new(),
            parameters,
            islands: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            ccd_solver: CCDSolver::new(),
            contacts: Contacts::default(),
            entries: HashMap::new(),
        }
    }

    /// Makes a body. The text says what of it was left out, if anything was.
    pub fn add(&mut self, parts: BodyParts) -> (Body, Option<&'static str>) {
        let mut problem = None;
        let shape = parts.collider.as_ref().and_then(|collider| {
            let shape = build_collider(collider, parts.pose.scale, parts.geometry);
            if shape.is_none() {
                problem = Some("its collider cannot be built. Check its scale and mesh");
            }
            shape
        });
        // A collider alone is an obstacle that stays where it is.
        let settings = parts.rigidbody.unwrap_or(Rigidbody {
            body_type: BodyType::Static,
            ..Rigidbody::default()
        });
        let is_solid = shape.is_some()
            && parts
                .collider
                .is_some_and(|c| !c.trigger && c.shape != Shape::TriangleMesh);
        let character = parts.character.filter(|_| is_solid);
        if parts.character.is_some() && character.is_none() {
            problem = Some("its Character Controller needs a solid convex collider");
        }

        let own_type = match settings.body_type {
            _ if character.is_some() => RigidBodyType::KinematicPositionBased,
            BodyType::Dynamic => RigidBodyType::Dynamic,
            BodyType::Kinematic => RigidBodyType::KinematicPositionBased,
            BodyType::Static => RigidBodyType::Fixed,
        };
        let [lock_x, lock_y, lock_z] = settings.lock_position;
        let [turn_x, turn_y, turn_z] = settings.lock_rotation;
        let mut body = RigidBodyBuilder::new(own_type)
            .translation(vector(parts.pose.position))
            .rotation(rotation(parts.pose.rotation).scaled_axis())
            .linear_damping(settings.linear_damping)
            .angular_damping(settings.angular_damping)
            .gravity_scale(settings.gravity_scale)
            .enabled_translations(!lock_x, !lock_y, !lock_z)
            .enabled_rotations(!turn_x, !turn_y, !turn_z)
            .ccd_enabled(settings.ccd)
            .user_data(u128::from(parts.object));
        if shape.is_none() {
            let mass = if settings.mass > 0.0 { settings.mass } else { 1.0 };
            body = body.additional_mass(mass);
        }
        let handle = self.bodies.insert(body);
        let collider = shape.map(|shape| {
            // Explicit mass gets the inertia of the shape, without counting its density as well.
            let shape = if settings.mass > 0.0 {
                shape.mass(settings.mass)
            } else {
                shape
            };
            let collider = self
                .colliders
                .insert_with_parent(shape, handle, &mut self.bodies);
            // So that rays hit it before the next step.
            let around = self.colliders[collider].compute_aabb();
            self.broad_phase
                .set_aabb(&self.parameters, collider, around);
            collider
        });
        let entry = Entry {
            collider,
            character: character.map(|character| Walker::new(&character)),
            own_type,
            is_remote: false,
        };
        self.entries.insert(handle, entry);
        (Body(handle), problem)
    }

    pub fn remove(&mut self, body: Body) {
        if let Some(rigid) = self.bodies.get(body.0) {
            let object = rigid.user_data as ObjectId;
            let colliders = rigid.colliders().iter();
            self.removed
                .extend(colliders.map(|&collider| (collider, object)));
        }
        self.entries.remove(&body.0);
        self.bodies.remove(
            body.0,
            &mut self.islands,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            true,
        );
    }

    /// Attaches two bodies, given with their poses.
    pub fn join(&mut self, (a, at): (Body, &Pose), (b, bt): (Body, &Pose), joint: &Joint) {
        let first = mul(joint.anchor, at.scale);
        let second = mul(joint.connected_anchor, bt.scale);
        let collide = joint.collide;
        let data: GenericJoint = match joint.joint_type {
            JointType::Fixed => {
                // Make the two frames agree at the current relative orientation.
                let relative = turn(inverse(bt.rotation), at.rotation);
                let frame = |at: Vec3, turned: UnitQuaternion<Real>| {
                    Isometry::from_parts(Translation3::new(at[0], at[1], at[2]), turned)
                };
                FixedJointBuilder::new()
                    .local_frame1(frame(first, UnitQuaternion::identity()))
                    .local_frame2(frame(second, rotation(relative)))
                    .contacts_enabled(collide)
                    .into()
            }
            JointType::Hinge => RevoluteJointBuilder::new(direction(joint.axis))
                .local_anchor1(point(first))
                .local_anchor2(point(second))
                .contacts_enabled(collide)
                .into(),
            JointType::Slider => PrismaticJointBuilder::new(direction(joint.axis))
                .local_anchor1(point(first))
                .local_anchor2(point(second))
                .contacts_enabled(collide)
                .into(),
            JointType::Ball => SphericalJointBuilder::new()
                .local_anchor1(point(first))
                .local_anchor2(point(second))
                .contacts_enabled(collide)
                .into(),
            JointType::Spring => {
                SpringJointBuilder::new(joint.rest_length, joint.stiffness, joint.damping)
                    .local_anchor1(point(first))
                    .local_anchor2(point(second))
                    .contacts_enabled(collide)
                    .into()
            }
        };
        self.impulse_joints.insert(a.0, b.0, data, true);
    }

    /// Whether the body follows its object, instead of the other way around.
    pub fn is_follower(&self, body: Body) -> bool {
        let Some(entry) = self.entries.get(&body.0) else {
            return true;
        };
        entry.is_remote
            || (entry.character.is_none() && entry.own_type == RigidBodyType::KinematicPositionBased)
    }

    /// Whether physics decides where the body is.
    pub fn is_simulated(&self, body: Body) -> bool {
        self.entries.get(&body.0).is_some_and(|entry| {
            !entry.is_remote
                && (entry.character.is_some() || entry.own_type == RigidBodyType::Dynamic)
        })
    }

    pub fn is_character(&self, body: Body) -> bool {
        self.entries
            .get(&body.0)
            .is_some_and(|entry| entry.character.is_some())
    }

    /// While it is remote, a body follows its object and pushes others without being pushed.
    pub fn set_remote(&mut self, body: Body, is_remote: bool) {
        let Some(entry) = self.entries.get_mut(&body.0) else {
            return;
        };
        if entry.is_remote == is_remote {
            return;
        }
        entry.is_remote = is_remote;
        if let Some(walker) = &mut entry.character {
            walker.stop();
        }
        let kind = if is_remote {
            RigidBodyType::KinematicPositionBased
        } else {
            entry.own_type
        };
        if let Some(rigid) = self.bodies.get_mut(body.0) {
            rigid.set_body_type(kind, true);
        }
    }

    pub fn pose(&self, body: Body) -> Option<(Vec3, Quat)> {
        let rigid = self.bodies.get(body.0)?;
        Some((array(rigid.translation()), quat(rigid.rotation())))
    }

    /// Moves a kinematic body there in the next step, pushing what is in the way.
    pub fn follow(&mut self, body: Body, position: Vec3, turned: Quat) {
        if let Some(rigid) = self.bodies.get_mut(body.0) {
            rigid.set_next_kinematic_translation(vector(position));
            rigid.set_next_kinematic_rotation(rotation(turned));
        }
    }

    /// Puts a body somewhere at once, at rest.
    pub fn teleport(&mut self, body: Body, position: Vec3, turned: Quat) {
        if let Some(rigid) = self.bodies.get_mut(body.0) {
            rigid.set_translation(vector(position), true);
            rigid.set_rotation(rotation(turned), true);
            if rigid.is_dynamic() {
                rigid.set_linvel(vector([0.0; 3]), true);
                rigid.set_angvel(vector([0.0; 3]), true);
            }
        }
        if let Some(walker) = self.walker(body) {
            walker.stop();
        }
    }

    /// Metres per second.
    pub fn velocity(&self, body: Body) -> Vec3 {
        self.bodies
            .get(body.0)
            .map_or([0.0; 3], |rigid| array(rigid.linvel()))
    }

    pub fn set_velocity(&mut self, body: Body, velocity: Vec3) {
        if let Some(rigid) = self.bodies.get_mut(body.0) {
            rigid.set_linvel(vector(velocity), true);
        }
    }

    /// Newton seconds, at the center of mass.
    pub fn apply_impulse(&mut self, body: Body, impulse: Vec3) {
        if let Some(rigid) = self.bodies.get_mut(body.0) {
            rigid.apply_impulse(vector(impulse), true);
        }
    }

    /// Newton seconds, at a point of the world. Away from the center of mass, this turns the body too.
    pub fn apply_impulse_at(&mut self, body: Body, impulse: Vec3, at: Vec3) {
        if let Some(rigid) = self.bodies.get_mut(body.0) {
            rigid.apply_impulse_at_point(vector(impulse), point(at), true);
        }
    }

    /// Pushes a Dynamic body until it goes on with a velocity, with a force in newton for one step.
    pub fn push(&mut self, body: Body, velocity: Vec3, force: f32) {
        let dt = self.parameters.dt;
        let Some(rigid) = self.bodies.get_mut(body.0).filter(|rigid| rigid.is_dynamic()) else {
            return;
        };
        let towards = normalize(velocity);
        let lacking = length(velocity) - dot(array(rigid.linvel()), towards);
        let impulse = (rigid.mass() * lacking).min(force * dt);
        if impulse > 0.0 {
            rigid.apply_impulse(vector(scale(towards, impulse)), true);
        }
    }

    fn walker(&mut self, body: Body) -> Option<&mut Walker> {
        self.entries.get_mut(&body.0)?.character.as_mut()
    }

    /// Adds metres that a character moves in the next step.
    pub fn move_character(&mut self, body: Body, delta: Vec3) {
        if let Some(walker) = self.walker(body) {
            walker.delta = add(walker.delta, delta);
        }
    }

    /// Lets a character jump, if it stands on something. Metres per second.
    pub fn jump(&mut self, body: Body, speed: f32) -> bool {
        match self.walker(body) {
            Some(walker) if walker.is_grounded => {
                walker.vertical_speed = speed;
                walker.is_grounded = false;
                true
            }
            _ => false,
        }
    }

    pub fn is_grounded(&self, body: Body) -> bool {
        let entry = self.entries.get(&body.0);
        entry
            .and_then(|entry| entry.character.as_ref())
            .is_some_and(|walker| walker.is_grounded)
    }

    /// Goes on by one step of the tick rate.
    pub fn step(&mut self) -> Vec<Touch> {
        self.move_characters();
        self.pipeline.step(
            &vector(self.gravity),
            &self.parameters,
            &mut self.islands,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.ccd_solver,
            &(),
            &self.contacts,
        );
        let touches = self
            .contacts
            .take()
            .into_iter()
            .filter_map(|event| {
                Some(Touch {
                    a: self.object_of(event.collider1())?,
                    b: self.object_of(event.collider2())?,
                    started: event.started(),
                    trigger: event.sensor(),
                })
            })
            .collect();
        self.removed.clear();
        touches
    }

    /// The object of a collider, also of one that was removed since the last step.
    fn object_of(&self, collider: ColliderHandle) -> Option<ObjectId> {
        if let Some(&object) = self.removed.get(&collider) {
            return Some(object);
        }
        let body = self.colliders.get(collider)?.parent()?;
        Some(self.bodies.get(body)?.user_data as ObjectId)
    }

    fn move_characters(&mut self) {
        let (rate, dt) = (self.rate, self.parameters.dt);
        let strength = length(self.gravity);
        let up = if strength > 0.0 {
            scale(self.gravity, -1.0 / strength)
        } else {
            [0.0, 1.0, 0.0]
        };
        // Players move these, so they can be put into the ones that move here.
        let others = self.entries.iter();
        let others: Vec<_> = others
            .filter(|(_, entry)| entry.is_remote && entry.character.is_some())
            .filter_map(|(_, entry)| self.colliders.get(entry.collider?))
            .map(|collider| (collider, collider.compute_aabb()))
            .collect();
        for (&handle, entry) in &mut self.entries {
            let (Some(walker), Some(collider)) = (&mut entry.character, entry.collider) else {
                continue;
            };
            if entry.is_remote {
                continue;
            }
            let Some(collider) = self.colliders.get(collider) else {
                continue;
            };
            walker.vertical_speed -= strength * walker.gravity_scale * dt;
            let delta = add(walker.delta, scale(up, walker.vertical_speed * dt));
            walker.delta = [0.0; 3];
            walker.controller.up = direction(up);
            // In another one it could not move at all, so it goes through until it is out again.
            let margin = match walker.controller.offset {
                CharacterLength::Absolute(margin) => margin * 0.9,
                CharacterLength::Relative(_) => 0.0,
            };
            let region = collider.compute_aabb().loosened(margin);
            let around = others.iter().filter(|(other, aabb)| {
                let (at, shape) = (collider.position(), collider.shape());
                region.intersects(aabb)
                    && query::distance(at, shape, other.position(), other.shape())
                        .is_ok_and(|metres| metres < margin)
            });
            let around: Vec<_> = around.map(|(other, _)| other.parent()).collect();
            let is_solid =
                |_: ColliderHandle, other: &geometry::Collider| !around.contains(&other.parent());
            let filter = QueryFilter::new()
                .exclude_rigid_body(handle)
                .exclude_sensors()
                .groups(collider.collision_groups())
                .predicate(&is_solid);
            let queries = self.broad_phase.as_query_pipeline(
                self.narrow_phase.query_dispatcher(),
                &self.bodies,
                &self.colliders,
                filter,
            );
            let (shape, at) = (collider.shape(), collider.position());
            let raised = lift(rate, &walker.controller, &queries, shape, at, delta);
            let at = Translation::from(vector(raised)) * at;
            let movement =
                walker.controller.move_shape(dt, &queries, shape, &at, vector(delta), |_| {});
            let moved = add(raised, array(&movement.translation));
            walker.is_grounded = movement.grounded;
            let hit_ceiling =
                walker.vertical_speed > 0.0 && dot(moved, up) < dot(delta, up) - 0.0001;
            if hit_ceiling || (walker.is_grounded && walker.vertical_speed < 0.0) {
                walker.vertical_speed = 0.0;
            }
            if let Some(rigid) = self.bodies.get_mut(handle) {
                let next = add(array(rigid.translation()), moved);
                rigid.set_next_kinematic_translation(vector(next));
            }
        }
    }

    /// The nearest thing that a ray hits, as it was in the last step. What is new since then is there too.
    ///
    /// * `max_distance` - Metres.
    /// * `exclude` - A body to look through, such as that of who is looking.
    pub fn raycast(
        &self,
        origin: Vec3,
        towards: Vec3,
        max_distance: f32,
        exclude: Option<Body>,
    ) -> Option<RayHit> {
        let towards = normalize(towards);
        if length(towards) == 0.0 {
            return None;
        }
        let mut filter = QueryFilter::new();
        if let Some(body) = exclude {
            filter = filter.exclude_rigid_body(body.0);
        }
        let queries = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            filter,
        );
        let ray = Ray::new(point(origin), vector(towards));
        let (collider, hit) = queries.cast_ray_and_get_normal(&ray, max_distance, true)?;
        Some(RayHit {
            object: self.object_of(collider).unwrap_or(0),
            distance: hit.time_of_impact,
            point: add(origin, scale(towards, hit.time_of_impact)),
            normal: array(&hit.normal),
        })
    }
}

/// How a character gets around obstacles.
pub(crate) fn controller_of(settings: &Character) -> KinematicCharacterController {
    KinematicCharacterController {
        offset: CharacterLength::Absolute(settings.skin_width),
        slide: settings.slide,
        autostep: (settings.step_height > 0.0).then_some(CharacterAutostep {
            max_height: CharacterLength::Absolute(settings.step_height),
            min_width: CharacterLength::Absolute(settings.step_width),
            include_dynamic_bodies: false,
        }),
        max_slope_climb_angle: settings.max_slope.to_radians(),
        min_slope_slide_angle: settings.slide_slope.to_radians(),
        snap_to_ground: (settings.snap_to_ground > 0.0)
            .then_some(CharacterLength::Absolute(settings.snap_to_ground)),
        // Keep floor and wall contacts far enough apart for the next slide cast.
        normal_nudge_factor: (settings.skin_width * 0.1).min(0.001),
        ..KinematicCharacterController::default()
    }
}

/// A character that is deeper in the floor than this many skins stays there.
const MAX_LIFT: f32 = 10.0;

/// How far a character has to go up before it moves, so that the floor stops it.
///
/// It keeps a distance to everything, its skin. The casts of Rapier are wrong from a place that is closer to the
/// floor, and then it sinks and falls through. That happens to one that falls further in a step than its skin is
/// thick, which is each that stands somewhere with 30 steps per second. With 60 it hardly ever does, and those
/// move as they always did.
pub(crate) fn lift(
    rate: TickRate,
    controller: &KinematicCharacterController,
    queries: &QueryPipeline,
    shape: &dyn geometry::Shape,
    at: &Isometry<Real>,
    delta: Vec3,
) -> Vec3 {
    let up = array(&controller.up);
    let CharacterLength::Absolute(skin) = controller.offset else {
        return [0.0; 3];
    };
    if rate >= TickRate::default() || dot(delta, up) >= 0.0 {
        return [0.0; 3];
    }
    let region = shape.compute_aabb(at).loosened(skin);
    // Where one that stands still is.
    let wanted = skin + controller.normal_nudge_factor;
    let mut raised: f32 = 0.0;
    let mut touches: Vec<ContactManifold> = Vec::new();
    for (_, other) in queries.intersect_aabb_conservative(region) {
        touches.clear();
        let place = at.inv_mul(other.position());
        // Unlike those for a single point, these are exact on a floor that is kilometres wide.
        let _ = DefaultQueryDispatcher.contact_manifolds(
            &place,
            shape,
            other.shape(),
            skin,
            &mut touches,
            &mut None,
        );
        for touch in &touches {
            // Towards the other. What is steeper is a wall.
            let below = -dot(array(&(at.rotation * touch.local_n1)), up);
            let nearest = touch.points.iter().map(|point| point.dist);
            let nearest = nearest.fold(skin, f32::min);
            if below > 0.5 && nearest < skin {
                raised = raised.max((wanted - nearest) / below);
            }
        }
    }
    // One that is deep in something, such as a hill that it began under, stays there.
    if raised > skin * MAX_LIFT {
        return [0.0; 3];
    }
    scale(up, raised)
}

impl Walker {
    fn new(settings: &Character) -> Self {
        Self {
            controller: controller_of(settings),
            gravity_scale: settings.gravity_scale,
            delta: [0.0; 3],
            vertical_speed: 0.0,
            is_grounded: false,
        }
    }

    fn stop(&mut self) {
        self.delta = [0.0; 3];
        self.vertical_speed = 0.0;
    }
}

/// Collects what touched during a step.
#[derive(Default)]
struct Contacts(Mutex<Vec<CollisionEvent>>);

impl Contacts {
    fn take(&self) -> Vec<CollisionEvent> {
        std::mem::take(&mut *self.0.lock().expect("no step panicked"))
    }
}

impl EventHandler for Contacts {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        event: CollisionEvent,
        _contact_pair: Option<&ContactPair>,
    ) {
        self.0.lock().expect("no step panicked").push(event);
    }

    fn handle_contact_force_event(
        &self,
        _dt: Real,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        _contact_pair: &ContactPair,
        _total_force_magnitude: Real,
    ) {
    }
}

pub(crate) fn build_collider(
    collider: &Collider,
    size: Vec3,
    geometry: Option<&Geometry>,
) -> Option<ColliderBuilder> {
    let [x, y, z] = size;
    if x == 0.0 || y == 0.0 || z == 0.0 {
        return None;
    }
    let radius = collider.radius * x.max(z);
    let half = collider.height * y / 2.0;
    let points = |geometry: &Geometry| -> Vec<Point<Real>> {
        let vertices = geometry.vertices.iter();
        vertices.map(|&vertex| point(mul(vertex, size))).collect()
    };
    let shape = match collider.shape {
        Shape::Box => {
            let [width, height, depth] = mul(collider.size, size);
            ColliderBuilder::cuboid(width / 2.0, height / 2.0, depth / 2.0)
        }
        Shape::Sphere => ColliderBuilder::ball(collider.radius * x.max(y).max(z)),
        Shape::Capsule => ColliderBuilder::capsule_y((half - radius).max(0.0), radius),
        Shape::Cylinder => ColliderBuilder::cylinder(half, radius),
        Shape::Cone => ColliderBuilder::cone(half, radius),
        Shape::ConvexHull => ColliderBuilder::convex_hull(&points(geometry?))?,
        Shape::TriangleMesh => {
            let geometry = geometry.filter(|geometry| !geometry.triangles.is_empty())?;
            ColliderBuilder::trimesh(points(geometry), geometry.triangles.clone()).ok()?
        }
    };
    let groups = InteractionGroups::all()
        .with_memberships(Group::from_bits_truncate(collider.groups))
        .with_filter(Group::from_bits_truncate(collider.mask));
    let builder = shape
        .translation(vector(mul(collider.offset, size)))
        .sensor(collider.trigger)
        .friction(collider.friction)
        .restitution(collider.bounciness)
        .density(collider.density)
        .collision_groups(groups)
        .active_collision_types(ActiveCollisionTypes::all())
        .active_events(ActiveEvents::COLLISION_EVENTS);
    Some(builder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(physics: &mut Physics) {
        let pose = Pose {
            scale: [10.0, 1.0, 10.0],
            ..Pose::default()
        };
        physics.add(BodyParts {
            pose: &pose,
            rigidbody: None,
            collider: Some(Collider::default()),
            character: None,
            geometry: None,
            object: 0,
        });
    }

    fn above(height: f32) -> Pose {
        Pose {
            position: [0.0, height, 0.0],
            ..Pose::default()
        }
    }

    #[test]
    fn drops_a_box_on_the_floor() {
        let mut physics = Physics::new([0.0, -9.81, 0.0], TickRate::default());
        floor(&mut physics);
        let (body, problem) = physics.add(BodyParts {
            pose: &above(4.0),
            rigidbody: Some(Rigidbody::default()),
            collider: Some(Collider::default()),
            character: None,
            geometry: None,
            object: 5,
        });
        assert_eq!(problem, None);
        let touches: Vec<Touch> = (0..120).flat_map(|_| physics.step()).collect();
        let (position, _) = physics.pose(body).unwrap();
        assert!((position[1] - 1.0).abs() < 0.05, "{position:?}");
        assert!(touches.iter().any(|t| t.started && t.a.max(t.b) == 5));
        let hit = physics.raycast([0.0, 5.0, 0.0], [0.0, -2.0, 0.0], 10.0, None);
        assert_eq!(hit.unwrap().object, 5);
        let hit = physics.raycast([0.0, 5.0, 0.0], [0.0, -2.0, 0.0], 10.0, Some(body));
        assert_eq!(hit.unwrap().object, 0);
    }

    #[test]
    fn turns_a_box_that_is_pushed_beside_its_center() {
        let mut physics = Physics::new([0.0; 3], TickRate::default());
        let (body, _) = physics.add(BodyParts {
            pose: &Pose::default(),
            rigidbody: Some(Rigidbody::default()),
            collider: Some(Collider::default()),
            character: None,
            geometry: None,
            object: 5,
        });
        physics.apply_impulse_at(body, [0.0, 1.0, 0.0], [0.0; 3]);
        physics.step();
        let (_, turned) = physics.pose(body).unwrap();
        assert!(turned[2].abs() < 1e-6, "{turned:?}");
        // Up at its right side, so it turns to the left around Z.
        physics.apply_impulse_at(body, [0.0, 1.0, 0.0], [0.5, 0.0, 0.0]);
        physics.step();
        let (_, turned) = physics.pose(body).unwrap();
        assert!(turned[2] > 0.01, "{turned:?}");
        assert!((physics.velocity(body)[1] - 2.0).abs() < 0.01);
    }

    #[test]
    fn says_that_a_touch_ended_when_a_body_is_removed() {
        let mut physics = Physics::new([0.0, -9.81, 0.0], TickRate::default());
        floor(&mut physics);
        let (body, _) = physics.add(BodyParts {
            pose: &above(1.0),
            rigidbody: Some(Rigidbody::default()),
            collider: Some(Collider::default()),
            character: None,
            geometry: None,
            object: 5,
        });
        let touches: Vec<Touch> = (0..30).flat_map(|_| physics.step()).collect();
        assert!(touches.last().is_some_and(|touch| touch.started));
        physics.remove(body);
        let touches = physics.step();
        assert_eq!(touches.len(), 1, "{touches:?}");
        assert!(!touches[0].started && touches[0].a.max(touches[0].b) == 5);
        assert_eq!(physics.step(), []);
    }

    #[test]
    fn walks_and_jumps() {
        let mut physics = Physics::new([0.0, -9.81, 0.0], TickRate::default());
        floor(&mut physics);
        let (body, problem) = physics.add(BodyParts {
            pose: &above(1.6),
            rigidbody: None,
            collider: Some(Collider {
                shape: Shape::Capsule,
                ..Collider::default()
            }),
            character: Some(Character::default()),
            geometry: None,
            object: 1,
        });
        assert_eq!(problem, None);
        for _ in 0..60 {
            physics.move_character(body, [0.02, 0.0, 0.0]);
            physics.step();
        }
        let (position, _) = physics.pose(body).unwrap();
        assert!(position[0] > 1.0 && physics.is_grounded(body), "{position:?}");
        assert!(physics.jump(body, 5.0));
        for _ in 0..10 {
            physics.step();
        }
        assert!(physics.pose(body).unwrap().0[1] > position[1] + 0.3);
        assert!(!physics.jump(body, 5.0));
    }

    #[test]
    fn follows_an_object_while_it_is_remote() {
        let mut physics = Physics::new([0.0, -9.81, 0.0], TickRate::default());
        let (body, _) = physics.add(BodyParts {
            pose: &above(4.0),
            rigidbody: Some(Rigidbody::default()),
            collider: Some(Collider::default()),
            character: None,
            geometry: None,
            object: 1,
        });
        physics.set_remote(body, true);
        assert!(physics.is_follower(body) && !physics.is_simulated(body));
        physics.follow(body, [1.0, 4.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
        physics.step();
        assert!((physics.pose(body).unwrap().0[0] - 1.0).abs() < 0.0001);
        physics.set_remote(body, false);
        physics.step();
        physics.step();
        assert!(physics.pose(body).unwrap().0[1] < 4.0);
    }
}
