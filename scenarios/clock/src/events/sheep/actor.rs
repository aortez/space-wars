use super::{Course, FENCE, FENCE_HALF, FENCE_HEIGHT, HALF};
use crate::arena::ids::canonical::{ARENA_FLOOR, SHEEP};
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId, PhysicsWorld,
};

pub(super) const PACE: f32 = 12.5;
pub(super) const RISE: f32 = 4.65;
const ACCELERATION: f32 = 32.0;
const RETRY_SPEED: f32 = 5.5;
const MAX_ATTEMPTS: u8 = 2;
const SPAN: f32 = HALF.x + FENCE_HALF;
const RUN_UP: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Intent {
    Walk,
    Wait,
    Jump,
    Leave,
}

/// Current physical sample and a small amount of pose history. An identity
/// stays with the same body through a missed jump and its single retry.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sheep {
    pub id: BodyId,
    pub at: Vec2,
    pub velocity: Vec2,
    pub stride: f32,
    pub landing: f32,
    pub grounded: bool,
    pub airborne: bool,
    pub attempts: u8,
    pub cleared: bool,
    pub landed: bool,
    pub blocked: bool,
    pub exited: bool,
    backing: bool,
}

impl Sheep {
    pub(super) fn enter(world: &mut PhysicsWorld, course: Course, number: usize) -> Self {
        let entity = PhysicsId::new(SHEEP.start + number as u64);
        assert!(SHEEP.contains(&entity.value()));
        let id = BodyId::new(entity, BodyRole::PRIMARY);
        // Enter with the leading hoof just on the end of the ordinary slab.
        let at = Vec2::new(
            -course.direction * (course.edge + HALF.x - 0.25),
            course.ground + HALF.y,
        );
        let velocity = Vec2::new(course.direction * PACE, 0.0);
        let mut shape = ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            HALF.x,
            HALF.y,
        );
        shape.density = 0.12 / (4.0 * HALF.x * HALF.y);
        shape.friction = 0.08;
        assert!(world.insert_body(
            id,
            BodySpec {
                position: at,
                linear_velocity: velocity,
                lock_rotation: true,
                can_sleep: false,
                ccd_enabled: true,
                ..BodySpec::default()
            },
            &[shape],
        ));
        Self {
            id,
            at,
            velocity,
            stride: number as f32 * 1.8,
            landing: 0.0,
            grounded: false,
            airborne: false,
            attempts: 0,
            cleared: false,
            landed: false,
            blocked: false,
            exited: false,
            backing: false,
        }
    }

    pub(crate) fn lift(&self) -> f32 {
        let takeoff = (2.0 * engine_rapier::SURFACE_GRAVITY * RISE).sqrt();
        (self.velocity.y / takeoff).clamp(-1.0, 1.0)
    }

    fn collider(&self) -> ColliderId {
        ColliderId::new(self.id.entity, ColliderRole::PRIMARY, 0)
    }

    /// Test the actual shape on the ascent, above the rail and on descent,
    /// including room for a supported landing beyond it.
    fn jump_clear(&self, world: &PhysicsWorld, course: Course, lead: f32) -> bool {
        (1..=10).all(|i| {
            let t = i as f32 / 10.0;
            let p = Vec2::new(
                self.at.x + course.direction * 2.0 * lead * t,
                course.ground + HALF.y + (4.0 * RISE * t * (1.0 - t)).max(0.05),
            );
            world.collider_fits_at(self.collider(), p, 0.0) == Some(true)
        })
    }

    /// Ground traction and a single takeoff impulse. No steering in flight.
    pub(super) fn drive(
        &mut self,
        world: &mut PhysicsWorld,
        course: Course,
        intent: Intent,
        dt: f32,
    ) {
        if !self.grounded || self.exited || self.airborne || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let direction = course.direction;
        let forward = self.velocity.x * direction;
        let mut speed = PACE;
        let mut lift = 0.0;
        self.blocked = false;
        if intent == Intent::Wait {
            speed = 0.0;
        } else if intent == Intent::Jump && !self.cleared {
            let gravity = -world.gravity().y;
            let impulse = (2.0 * gravity * RISE).sqrt();
            let lead = PACE * impulse / gravity;
            let distance = -course.along(self.at.x);
            if self.attempts >= MAX_ATTEMPTS || !lead.is_finite() {
                self.blocked = true;
                speed = 0.0;
            } else if self.backing {
                self.backing = distance < lead + RUN_UP;
                speed = -RETRY_SPEED;
            } else if distance <= lead + PACE * dt * 0.5 {
                if distance < lead - 0.5 || forward < PACE - ACCELERATION * dt {
                    // Regain the run-up on foot if we were stopped at the rail.
                    self.backing = true;
                    speed = -RETRY_SPEED;
                } else if self.jump_clear(world, course, lead) {
                    self.attempts += 1;
                    self.airborne = true;
                    lift = impulse - self.velocity.y;
                } else {
                    self.blocked = true;
                    speed = 0.0;
                }
            }
        }
        let dv = (speed - forward).clamp(-ACCELERATION * dt, ACCELERATION * dt);
        world.apply_velocity_delta(self.id, Vec2::new(direction * dv, lift), true);
    }

    /// Observe only the host's completed step. A crossing needs a full
    /// trailing-edge pass from an unbroken flight, with the feet above the
    /// fence. Stepping off the rail or bouncing back cannot earn a count.
    pub(super) fn observe(&mut self, world: &PhysicsWorld, course: Course, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 || self.exited {
            return;
        }
        let Some(motion) = world.motion(self.id) else {
            self.blocked = true;
            return;
        };
        let before = course.along(self.at.x);
        self.at = motion.position;
        self.velocity = motion.linear_velocity;
        let after = course.along(self.at.x);
        self.grounded = false;
        let mut hit = false;
        for c in world.surface_contacts(self.collider()) {
            if !c.impulses_enabled || c.separation > 0.02 {
                continue;
            }
            if c.normal.y > 0.7 && ARENA_FLOOR.contains(&c.collider.entity.value()) {
                self.grounded = true;
            } else if c.collider.entity == FENCE.entity || c.normal.x * course.direction < -0.7 {
                hit = true;
            }
        }
        self.landing = (self.landing - dt / 0.22).max(0.0);
        if self.grounded {
            self.stride += (after - before) * 1.12;
        }
        if self.airborne {
            let above = self.at.y - HALF.y > course.ground + FENCE_HEIGHT;
            if !self.cleared && (hit || (!above && after.abs() <= SPAN)) {
                self.airborne = false;
                self.backing = true;
                self.blocked = true;
            } else if !self.cleared && above && before < SPAN && after >= SPAN {
                self.cleared = true;
            }
            if self.grounded && self.velocity.y < 0.5 {
                self.airborne = false;
                self.landing = 1.0;
                self.landed = self.cleared;
                self.backing = !self.cleared;
            }
        }
        self.blocked |= hit;
        self.exited = self.at.x * course.direction - HALF.x >= course.edge;
    }
}
