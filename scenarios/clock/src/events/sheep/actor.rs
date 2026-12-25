use super::{Approach, Course, FENCE, FENCE_HALF, FENCE_HEIGHT, HALF, Style, personality::Jump};
use crate::arena::ids::canonical::{ARENA_FLOOR, SHEEP};
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId, PhysicsWorld,
};
use std::f32::consts::TAU;

const ACCELERATION: f32 = 32.0;
const RETRY_SPEED: f32 = 5.5;
const MAX_ATTEMPTS: u8 = 2;
const SPAN: f32 = HALF.x + FENCE_HALF;
pub(super) const RUN_UP: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Intent {
    Walk,
    Wait,
    Jump,
    Leave,
}

/// A single, short-lived mark on the ground, independent of the sheep's
/// subsequent position. The drawing uses the same impact for fleece recoil.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Landing {
    pub x: f32,
    pub age: f32,
    pub impact: f32,
}

/// A damped swing in the picture, driven by changes in body velocity.
/// Sample it once per physics step, even when nobody draws that step.
#[derive(Default, Debug, Clone, Copy)]
struct Bell {
    offset: f32,
    rate: f32,
}

impl Bell {
    fn advance(&mut self, forward_change: f32, kick: f32, stride: f32, dt: f32) {
        self.rate -= forward_change * 0.95 + kick * 0.36;
        self.rate += ((stride * 0.25 - self.offset) * 196.0 - self.rate * 7.0) * dt;
        self.offset += dt * self.rate;
        if self.offset.abs() >= 1.0 {
            self.offset = self.offset.signum();
            self.rate = 0.0;
        }
    }
}

/// Current physical sample and a small amount of pose history. An identity
/// stays with the same body through a missed jump and its single retry.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sheep {
    pub id: BodyId,
    pub at: Vec2,
    pub velocity: Vec2,
    pub style: Style,
    pub approach: Approach,
    pub(super) jump: Jump,
    pub(super) on_rail: bool,
    /// One turn per stride. Walking backwards retraces the same footprints.
    pub stride: f32,
    pub landing: Option<Landing>,
    bell: Bell,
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
    pub(super) fn enter(
        world: &mut PhysicsWorld,
        course: Course,
        number: usize,
        style: Style,
    ) -> Self {
        let entity = PhysicsId::new(SHEEP.start + number as u64);
        assert!(SHEEP.contains(&entity.value()));
        let id = BodyId::new(entity, BodyRole::PRIMARY);
        // Enter with the leading hoof just on the end of the ordinary slab.
        let at = Vec2::new(
            -course.direction * (course.edge + HALF.x - 0.25),
            course.ground + HALF.y,
        );
        let velocity = Vec2::new(course.direction * style.entrance_speed(), 0.0);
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
            style,
            approach: Approach::Enter,
            jump: style.jump(course),
            on_rail: false,
            stride: number as f32 * 1.8,
            landing: None,
            bell: Bell::default(),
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
        let (takeoff, _) = self.jump.launch(engine_rapier::SURFACE_GRAVITY);
        (self.velocity.y / takeoff).clamp(-1.0, 1.0)
    }

    pub(crate) fn bell(&self) -> f32 {
        self.bell.offset
    }

    pub(crate) fn stride_amount(&self) -> f32 {
        (self.velocity.x.abs() / 2.0).min(1.0)
    }

    pub(crate) fn gather(&self, course: Course) -> f32 {
        if !self.grounded || self.cleared || self.approach != Approach::Run || self.backing {
            return 0.0;
        }
        let (_, lead) = self.jump.launch(engine_rapier::SURFACE_GRAVITY);
        (1.0 - (course.along(self.at.x) + lead).abs() / 3.4).max(0.0)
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
                course.ground + HALF.y + (4.0 * self.jump.rise * t * (1.0 - t)).max(0.05),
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
        let pace = self.jump.pace;
        let mut speed = self.style.exit_speed();
        let mut lift = 0.0;
        self.blocked = false;
        if intent == Intent::Wait {
            speed = 0.0;
        } else if !self.cleared {
            let (impulse, lead) = self.jump.launch(-world.gravity().y);
            let distance = -course.along(self.at.x);
            speed = self.approach_speed(course, lead, dt);
            if self.attempts >= MAX_ATTEMPTS || !lead.is_finite() {
                self.blocked = true;
                speed = 0.0;
            } else if self.backing {
                // A full sprint needs more runway than the ordinary trot.
                let run_up = RUN_UP.max(pace * pace / (2.0 * ACCELERATION) + 1.0);
                self.backing = distance < lead + run_up;
                speed = -RETRY_SPEED;
            } else if intent == Intent::Jump
                && self.approach == Approach::Run
                && distance <= lead + pace * dt * 0.5
            {
                if distance < lead - 0.5 || forward < pace - ACCELERATION * dt {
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
        let previous_velocity = self.velocity;
        self.at = motion.position;
        self.velocity = motion.linear_velocity;
        let after = course.along(self.at.x);
        self.grounded = false;
        self.on_rail = false;
        let mut hit = false;
        for c in world.surface_contacts(self.collider()) {
            if !c.impulses_enabled || c.separation > 0.02 {
                continue;
            }
            self.on_rail |= c.collider.entity == FENCE.entity;
            if c.normal.y > 0.7 && ARENA_FLOOR.contains(&c.collider.entity.value()) {
                self.grounded = true;
            } else if c.collider.entity == FENCE.entity || c.normal.x * course.direction < -0.7 {
                hit = true;
            }
        }
        if let Some(hit) = &mut self.landing {
            hit.age += dt;
            if hit.age >= 0.6 {
                self.landing = None;
            }
        }
        if self.grounded {
            self.stride += TAU * (after - before) / self.style.stride_length();
        }
        // The last floor contact can still be reported on the launch step.
        // It counts toward distance, but the feet are already lifting.
        let supported = self.grounded && self.velocity.y < 0.5;
        let change = self.velocity - previous_velocity;
        let step = if supported {
            libm::sinf(self.stride) * self.stride_amount()
        } else {
            0.0
        };
        // The collar tips back on launch and forward when the feet land.
        // In free fall the sheep and bell accelerate together.
        let kick = if supported {
            previous_velocity.y.min(0.0)
        } else {
            change.y - world.gravity().y * dt
        };
        self.bell
            .advance(change.x * course.direction, kick, step, dt);
        if self.airborne {
            let above = self.at.y - HALF.y > course.ground + FENCE_HEIGHT;
            if !self.cleared && (hit || (!above && after.abs() <= SPAN)) {
                self.airborne = false;
                self.backing = true;
                self.blocked = true;
            } else if !self.cleared && above && before < SPAN && after >= SPAN {
                self.cleared = true;
            }
            if supported {
                self.airborne = false;
                self.landing = Some(Landing {
                    x: self.at.x,
                    age: 0.0,
                    impact: (-previous_velocity.y / 13.0).clamp(0.0, 1.35),
                });
                self.landed = self.cleared;
                self.backing = !self.cleared;
            }
        }
        self.blocked |= hit;
        self.exited = self.at.x * course.direction - HALF.x >= course.edge;
    }
}
