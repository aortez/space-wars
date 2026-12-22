//! Movable planetary bases. The home planet reserves the slot even in free fall.
//! Only the two bottom pads can establish usable ground.

mod damage;
mod doors;
pub mod stores;
pub use damage::{BaseDamage, BaseLoss, DamageSource};
use engine_core::Vec2;
use engine_material::Region;
use engine_rapier::world::{
    BodyId, BodyKind, BodyMotion, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsWorld,
};
use std::{cell::Cell, collections::BTreeMap, time::Duration};

use super::{
    RenderColor, RenderFrame, RenderPolygon, RenderPrimitive, TANK_LAYER, physics, render_point,
    spaceling_geometry as pilot,
};

const PILOT: f32 = 2.0 * pilot::HALF_HEIGHT;
pub const WIDTH: f32 = 3.0 * PILOT;
pub const HEIGHT: f32 = 2.0 * PILOT;
pub(crate) const RAMP_RUN: f32 = 0.65;
pub(crate) const PAD_X: f32 = WIDTH / 3.0;
pub(crate) const PAD_HEIGHT: f32 = 0.12;
pub(super) const BEAM: f32 = 0.12;
const LINTEL: f32 = 0.28;
const BOTTOM: f32 = -HEIGHT / 2.0;
const FLOOR: f32 = BOTTOM + PAD_HEIGHT + BEAM;
const CEILING: f32 = HEIGHT / 2.0 - BEAM;

pub const MAX_TILT_DEGREES: f32 = 20.0;
pub const MAX_SPEED: f32 = 0.5 * PILOT;
pub const MAX_SPIN: f32 = 10.0_f32.to_radians();
pub const SETTLE_SECONDS: f32 = 0.5;
pub const CONTACT_BUDGET: usize = 64;
pub(super) const ENTITY_BASE: u64 = 1 << 59;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, serde::Serialize)]
pub struct BaseId(u64);

impl BaseId {
    /// Monotonic within one match, including across retirements.
    pub fn serial(self) -> u64 {
        self.0
    }

    pub(crate) fn of_entity(key: u64) -> Option<Self> {
        (ENTITY_BASE + 1..super::tanks::ENTITY_BASE)
            .contains(&key)
            .then(|| Self(key - ENTITY_BASE))
    }

    pub(crate) fn entity(self) -> PhysicsId {
        PhysicsId::new(ENTITY_BASE + self.0)
    }

    pub(crate) fn body(self) -> BodyId {
        physics::primary_body(self.entity())
    }

    fn collider(self, index: usize) -> ColliderId {
        ColliderId::new(self.entity(), ColliderRole::PRIMARY, index as u16)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Unsupported,
    Tilted,
    Moving,
    Settling,
    Usable,
}

#[derive(Clone, Copy, Debug)]
pub struct BaseObservation {
    pub id: BaseId,
    pub home: usize,
    pub motion: BodyMotion,
    pub scaffold: bool,
    pub support: Support,
    pub settled_seconds: f32,
    pub elapsed: Duration,
    pub contact_work: usize,
    /// Percent of the original structure still intact.
    pub integrity: f32,
    pub remaining_work: f64,
    pub last_damage: Option<BaseDamage>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Part {
    pub center: Vec2,
    pub half: Vec2,
}

impl Part {
    const fn beam(x: f32, bottom: f32, width: f32, height: f32) -> Self {
        Self {
            center: Vec2::new(x, bottom + height * 0.5),
            half: Vec2::new(width * 0.5, height * 0.5),
        }
    }

    fn corners(self) -> [Vec2; 4] {
        let h = self.half;
        [
            self.center - h,
            self.center + Vec2::new(h.x, -h.y),
            self.center + h,
            self.center + Vec2::new(-h.x, h.y),
        ]
    }
}

const JAMB_X: f32 = (WIDTH - BEAM) * 0.5;
pub(crate) const PARTS: [Part; 6] = [
    Part::beam(-PAD_X, BOTTOM, 0.30, PAD_HEIGHT),
    Part::beam(PAD_X, BOTTOM, 0.30, PAD_HEIGHT),
    Part::beam(0.0, FLOOR - BEAM, WIDTH, BEAM),
    Part::beam(0.0, CEILING, WIDTH, BEAM),
    Part::beam(-JAMB_X, CEILING - LINTEL, BEAM, LINTEL),
    Part::beam(JAMB_X, CEILING - LINTEL, BEAM, LINTEL),
];

impl BaseObservation {
    /// Both end discs inside the rectangular room imply the entire capsule fits.
    pub fn contains_pilot(&self, position: Vec2, angle: f32) -> bool {
        let center = (position - self.motion.position).rotate_radians(-self.motion.angle);
        let arm = Vec2::new(0.0, pilot::HALF_SEGMENT).rotate_radians(angle - self.motion.angle);
        [center - arm, center + arm].into_iter().all(|p| {
            p.x.abs() + pilot::RADIUS <= WIDTH / 2.0 - BEAM
                // Use the same contact tolerance as retained ground support.
                && p.y - pilot::RADIUS >= FLOOR - 0.025
                && p.y + pilot::RADIUS <= CEILING
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Base {
    pub id: BaseId,
    pub gravity: Vec2,
    pub scaffold: bool,
    pub elapsed: Duration,
    pub stores: stores::Ledger,
    door_filter: Option<u32>,
    region: Region,
    last_damage: Option<BaseDamage>,
    support: Support,
    settled: f32,
    work: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Bases {
    pub live: BTreeMap<usize, Base>,
    next: u64,
    pub(super) damage: Vec<BaseDamage>,
    pub(super) losses: Vec<BaseLoss>,
    wrecks: BTreeMap<u64, u64>,
}

pub(crate) fn retained(collider: ColliderId, home: usize) -> bool {
    physics::planet_index(collider.entity) == Some(home)
        && collider.role.value() >= physics::terrain_spec().first_chunk_role
}

impl Bases {
    pub fn insert(
        &mut self,
        world: &mut PhysicsWorld,
        home: usize,
        ground: BodyId,
        position: Vec2,
        angle: f32,
    ) -> bool {
        if self.live.contains_key(&home) || self.next >= ENTITY_BASE - 1 {
            return false;
        }
        let id = BaseId(self.next + 1);
        let colliders: [_; PARTS.len()] = std::array::from_fn(|i| {
            let part = PARTS[i];
            let mut c = ColliderSpec::cuboid(id.collider(i), part.half.x, part.half.y);
            c.local_position = part.center;
            c.density = super::integrity::BASE_FRAME.density;
            c.friction = 1.0;
            c.restitution = 0.0;
            c.collision_groups = physics::base_groups();
            c.solver_groups = c.collision_groups;
            c
        });
        let body = BodySpec {
            kind: BodyKind::Dynamic,
            position,
            angle,
            can_sleep: false,
            ccd_enabled: true,
            ..Default::default()
        };
        if !world.insert_body(id.body(), body, &colliders) {
            return false;
        }
        // Rapier stores velocity at the center of mass, slightly above
        // the drawing origin. Inherit the surface motion there exactly once.
        let center = world.center_of_mass(id.body()).unwrap();
        let velocity = world.velocity_at_point(ground, center).unwrap();
        let spin = world.motion(ground).unwrap().angular_velocity;
        assert!(world.set_velocity(id.body(), velocity, spin, true));
        self.next = id.0;
        self.live.insert(
            home,
            Base {
                id,
                gravity: Vec2::ZERO,
                scaffold: true,
                elapsed: Duration::ZERO,
                stores: stores::Ledger::default(),
                door_filter: None,
                region: super::integrity::HealthMap::base_frame()
                    .region(100.0)
                    .unwrap(),
                last_damage: None,
                support: Support::Unsupported,
                settled: 0.0,
                work: 0,
            },
        );
        true
    }

    pub fn retire(&mut self, world: &mut PhysicsWorld, id: BaseId) -> bool {
        let Some((&home, _)) = self.live.iter().find(|(_, b)| b.id == id) else {
            return false;
        };
        self.live.remove(&home);
        world.remove_entity(id.entity())
    }

    pub fn observe(&self, world: &PhysicsWorld, home: usize) -> Option<BaseObservation> {
        let b = self.live.get(&home)?;
        Some(BaseObservation {
            id: b.id,
            home,
            motion: world.motion(b.id.body())?,
            scaffold: b.scaffold,
            support: b.support,
            settled_seconds: b.settled,
            elapsed: b.elapsed,
            contact_work: b.work,
            integrity: b.region.normalized_health(),
            remaining_work: b.region.remaining_precise(),
            last_damage: b.last_damage,
        })
    }

    pub fn update(&mut self, world: &PhysicsWorld, dt: f32) {
        for (&home, b) in &mut self.live {
            let remaining = Cell::new(CONTACT_BUDGET);
            b.support = b.check_support(world, home, &remaining);
            b.work = CONTACT_BUDGET - remaining.get();
            if b.support == Support::Settling {
                b.settled = (b.settled + dt).min(SETTLE_SECONDS);
                if b.settled >= SETTLE_SECONDS {
                    b.support = Support::Usable;
                }
            } else {
                b.settled = 0.0;
            }
        }
    }

    pub fn draw(&self, world: &PhysicsWorld, frame: &mut RenderFrame) {
        for b in self.live.values() {
            let m = world.motion(b.id.body()).expect("live base");
            let mut label = super::RenderText::new(
                render_point(m.position + Vec2::Y * (HEIGHT * 0.5 + 0.7)),
                format!("{:.0}%", b.region.normalized_health().ceil()),
            );
            label.size = 12.0;
            label.anchor = super::TextAnchor::Center;
            frame.push_primitive(super::LABEL_LAYER, RenderPrimitive::Text(label));
            let draw = |frame: &mut RenderFrame, points: [Vec2; 4], color| {
                let points = points
                    .into_iter()
                    .map(|p| render_point(m.position + p.rotate_radians(m.angle)))
                    .collect();
                frame.push_primitive(
                    TANK_LAYER,
                    RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
                );
            };
            // Cutaway view. The dim rear truss sits behind the room.
            let steel = RenderColor::rgb(0.33, 0.46, 0.56);
            let back = RenderColor::rgb(0.17, 0.27, 0.36);
            if b.door_filter.is_some() {
                for side in [-1., 1.] {
                    draw(frame, doors::ramp(side), steel);
                }
            }
            let post = PAD_X - BEAM;
            let room = CEILING - FLOOR;
            if !b.scaffold {
                draw(
                    frame,
                    Part::beam(0.0, FLOOR, post * 2.0, room).corners(),
                    back,
                );
                draw(
                    frame,
                    Part::beam(0.0, CEILING - 0.43, post * 1.6, 0.29).corners(),
                    RenderColor::rgb(0.07, 0.13, 0.2),
                );
                for x in [-0.4, 0.0, 0.4] {
                    draw(
                        frame,
                        Part::beam(x, CEILING - 0.38, 0.33, 0.19).corners(),
                        RenderColor::rgb(0.28, 0.71, 0.78),
                    );
                }
            }
            for x in [-post, post] {
                if b.scaffold {
                    draw(
                        frame,
                        [
                            Vec2::new(-x - 0.04, FLOOR),
                            Vec2::new(-x + 0.04, FLOOR),
                            Vec2::new(x + 0.04, CEILING),
                            Vec2::new(x - 0.04, CEILING),
                        ],
                        back,
                    );
                }
                draw(frame, Part::beam(x, FLOOR, BEAM, room).corners(), steel);
            }
            for (i, part) in PARTS.into_iter().enumerate() {
                let color = if i < 2 {
                    steel
                } else if b.scaffold {
                    RenderColor::rgba(1.0, 0.69, 0.14, 1.0)
                } else {
                    RenderColor::rgba(0.72, 0.88, 0.95, 1.0)
                };
                draw(frame, part.corners(), color);
            }
            if b.scaffold {
                for beam in &PARTS[2..4] {
                    for i in -5..=5 {
                        let x = i as f32 * WIDTH / 12.0;
                        let y = beam.half.y;
                        draw(
                            frame,
                            [
                                Vec2::new(x - 0.08, -y),
                                Vec2::new(x, -y),
                                Vec2::new(x + 0.08, y),
                                Vec2::new(x, y),
                            ]
                            .map(|p| p + beam.center),
                            steel,
                        );
                    }
                }
            }
        }
    }
}

impl Base {
    pub(crate) fn touches_planet(&self, world: &PhysicsWorld, home: usize) -> bool {
        if matches!(
            self.support,
            Support::Usable | Support::Settling | Support::Moving
        ) {
            return true;
        }
        // One pad or a tipped frame can still rest on the planet.
        let remaining = Cell::new(CONTACT_BUDGET);
        (0..PARTS.len()).any(|i| {
            world
                .surface_contacts_bounded(self.id.collider(i), &remaining)
                .any(|c| retained(c.collider, home) && c.separation <= 0.025)
        })
    }

    fn check_support(&self, world: &PhysicsWorld, home: usize, remaining: &Cell<usize>) -> Support {
        let body = self.id.body();
        let m = world.motion(body).expect("live base");
        let com = world.center_of_mass(body).unwrap();
        let up = -self.gravity.normalized();
        if up == Vec2::ZERO {
            return Support::Unsupported;
        }
        let vertical = Vec2::Y.rotate_radians(m.angle);
        if up.dot(vertical) < libm::cosf(MAX_TILT_DEGREES.to_radians()) {
            return Support::Tilted;
        }
        let right = Vec2::new(up.y, -up.x);
        let mut span = [false; 2];
        let mut moving = false;
        for (i, supported) in span.iter_mut().enumerate() {
            for c in world.surface_contacts_bounded(self.id.collider(i), remaining) {
                if !retained(c.collider, home) || c.separation > 0.025 {
                    continue;
                }
                // Reconstruct the point at the integrated pose. A fast planet
                // can move a substantial fraction of a pad in a single tick.
                let ground = world.collider_body(c.collider).unwrap();
                let g = world.motion(ground).unwrap();
                let point = g.position + c.local_surface.position.rotate_radians(g.angle);
                let normal = c.local_surface.normal.rotate_radians(g.angle);
                let local = (point - m.position).rotate_radians(-m.angle);
                if normal.dot(up) < 0.7
                    || (local.y - BOTTOM).abs() > 0.04
                    || (local.x - PARTS[i].center.x).abs() > PARTS[i].half.x + 0.025
                    || ((point - com).dot(right) > 0.0) != (i == 1)
                {
                    continue;
                }
                *supported = true;
                let slip = world.velocity_at_point(body, point).unwrap()
                    - world.velocity_at_point(ground, point).unwrap();
                moving |= slip.length() > MAX_SPEED
                    || (m.angular_velocity - g.angular_velocity).abs() > MAX_SPIN;
            }
        }
        if !span.into_iter().all(|s| s) || remaining.get() == 0 {
            Support::Unsupported
        } else if moving {
            Support::Moving
        } else {
            Support::Settling
        }
    }
}
