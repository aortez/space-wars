use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsWorld,
};
use rand::{Rng, rngs::StdRng};

use crate::{
    SegmentId, SegmentKind, SegmentRepresentation, SegmentState,
    arena::ids::canonical,
    floor::DrainGeometry,
    layout::Layout,
    meridiem::{LetterState, PIXEL_SIZE},
};

/// How Falling's bars and AM/PM letters leave the face to fall at the room's
/// pull: up to this fast sideways and between these speeds upward, in the
/// room's own units a second, `Layout::room_unit`, up to this fast spinning, in radians a second, and damped
/// at these rates a second. They are those of the room's old pull, 85 m/s²
/// on the cabinet, slowed by sqrt(85 / 18), 2.17, so the bars' paths keep
/// their shapes there at the world's 18 m/s². Another display's room slows
/// them by its own factor: they go as `Layout::room_pace`.
const LAUNCH_SIDEWAYS: f32 = 20.7;
const LAUNCH_UP: std::ops::Range<f32> = 6.9..32.3;
const LAUNCH_SPIN: f32 = 1.29;
const LINEAR_DAMPING: f32 = 0.046;
const ANGULAR_DAMPING: f32 = 0.115;

pub(crate) struct FallingWorld {
    world: PhysicsWorld,
    bodies: FallingBodies,
}

/// One bounded batch, reusable in the standalone arena or a player's world.
/// Its identities come from `arena::ids::canonical`, which is what keeps them
/// clear of the duck, the course, the panels and the walls.
pub(crate) struct FallingBodies {
    entities: Vec<PhysicsId>,
}

pub(crate) fn body_id(id: SegmentId) -> BodyId {
    let stride = SegmentKind::ALL.len() as u64;
    BodyId::new(
        PhysicsId::new(
            canonical::FALLING_SEGMENTS.start + u64::from(id.digit_slot) * stride + id.kind as u64,
        ),
        BodyRole::PRIMARY,
    )
}

pub(crate) fn letter_body_id(slot: usize) -> BodyId {
    BodyId::new(
        PhysicsId::new(canonical::FALLING_LETTERS.start + slot as u64),
        BodyRole::PRIMARY,
    )
}

impl FallingWorld {
    pub fn new(
        drain: DrainGeometry,
        segments: &mut [SegmentState],
        letters: &[LetterState],
        rng: &mut StdRng,
    ) -> Self {
        let layout = drain.layout();
        let mut world = Self::arena(drain);
        let bodies = FallingBodies::insert(&mut world, layout, segments, letters, rng);
        Self { world, bodies }
    }

    pub fn world(&self) -> &PhysicsWorld {
        &self.world
    }

    pub fn into_parts(self) -> (PhysicsWorld, FallingBodies) {
        (self.world, self.bodies)
    }

    pub fn arena(drain: DrainGeometry) -> PhysicsWorld {
        let layout = drain.layout();
        let mut world = PhysicsWorld::new(crate::arena::mechanics_config(layout));
        world.reserve(4, 4, 0);
        // The two banks are addressed as course surfaces by a drain-joined
        // player, and the walls are the boundary such a player inherits.
        for (index, (min, max)) in drain.slabs().enumerate() {
            let entity = PhysicsId::new(canonical::DRAIN_BANKS.start + index as u64);
            insert_slab(&mut world, entity, min, max, None);
        }
        insert_walls(&mut world, layout, canonical::FALLING_WALLS.start);
        world
    }

    pub fn step(&mut self, segments: &mut [SegmentState], letters: &mut [LetterState]) {
        self.world.step(1.0 / 60.0);
        self.bodies.synchronize(&self.world, segments, letters);
    }

    pub fn body_count(&self) -> usize {
        self.world.body_count()
    }
    pub fn collider_count(&self) -> usize {
        self.world.collider_count()
    }
}

/// A fixed box from `min` to `max`, in `groups` if given.
fn insert_slab(
    world: &mut PhysicsWorld,
    entity: PhysicsId,
    min: Vec2,
    max: Vec2,
    groups: Option<engine_rapier::world::CollisionGroups>,
) {
    let mut collider = ColliderSpec::cuboid(
        ColliderId::new(entity, ColliderRole::PRIMARY, 0),
        (max.x - min.x) * 0.5,
        (max.y - min.y) * 0.5,
    );
    if let Some(groups) = groups {
        collider.collision_groups = groups;
    }
    assert!(world.insert_body(
        BodyId::new(entity, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: (min + max) * 0.5,
            ..BodySpec::default()
        },
        &[collider],
    ));
}

/// Falling's two walls, just beyond the sides of the view, from entity
/// `first`. They hold its bars in view, and let the birds through.
pub(crate) fn insert_walls(world: &mut PhysicsWorld, layout: Layout, first: u64) {
    let unit = layout.room_unit();
    let walls = [
        (
            Vec2::new(layout.bounds_min.x - 20.0 * unit, layout.bounds_min.y),
            Vec2::new(layout.bounds_min.x, layout.bounds_max.y + 100.0 * unit),
        ),
        (
            Vec2::new(layout.bounds_max.x, layout.bounds_min.y),
            Vec2::new(
                layout.bounds_max.x + 20.0 * unit,
                layout.bounds_max.y + 100.0 * unit,
            ),
        ),
    ];
    for (index, (min, max)) in walls.into_iter().enumerate() {
        let entity = PhysicsId::new(first + index as u64);
        insert_slab(world, entity, min, max, Some(crate::arena::FRAME));
    }
}

impl FallingBodies {
    pub fn insert(
        world: &mut PhysicsWorld,
        layout: Layout,
        segments: &mut [SegmentState],
        letters: &[LetterState],
        rng: &mut StdRng,
    ) -> Self {
        let mut entities = Vec::with_capacity(30);
        let lit = segments.iter().filter(|s| s.lit);
        let collider_count = lit.clone().map(|s| s.cells().count()).sum::<usize>()
            + letters
                .iter()
                .map(|l| l.glyph.cells().count())
                .sum::<usize>();
        world.reserve(lit.count() + letters.len(), collider_count, 0);
        let pace = layout.room_pace();
        let unit = layout.room_unit();
        for segment in segments.iter_mut().filter(|segment| segment.lit) {
            let id = body_id(segment.id);
            let position = layout.segment_center(segment.id);
            let colliders = segment
                .cells()
                .enumerate()
                .map(|(part, cell)| {
                    let mut collider = ColliderSpec::cuboid(
                        ColliderId::new(id.entity, ColliderRole::PRIMARY, part as u16),
                        layout.pitch * 0.4,
                        layout.pitch * 0.4,
                    );
                    collider.local_position = layout.cell_center(segment.id, cell) - position;
                    collider.friction = 0.65;
                    collider.restitution = 0.35;
                    collider
                })
                .collect::<Vec<_>>();
            assert!(world.insert_body(
                id,
                BodySpec {
                    position,
                    linear_velocity: Vec2::new(
                        rng.random_range(-LAUNCH_SIDEWAYS..LAUNCH_SIDEWAYS),
                        rng.random_range(LAUNCH_UP)
                    ) * pace
                        * unit,
                    angular_velocity: rng.random_range(-LAUNCH_SPIN..LAUNCH_SPIN) * pace,
                    linear_damping: LINEAR_DAMPING * pace,
                    angular_damping: ANGULAR_DAMPING * pace,
                    ccd_enabled: true,
                    ..BodySpec::default()
                },
                &colliders
            ));
            entities.push(id.entity);
            segment.representation = SegmentRepresentation::Rigid {
                position,
                angle: 0.0,
            };
        }
        for (slot, letter) in letters.iter().enumerate() {
            let id = letter_body_id(slot);
            let half = layout.pitch * PIXEL_SIZE * 0.5;
            let colliders = letter
                .glyph
                .cells()
                .enumerate()
                .map(|(part, cell)| {
                    let mut collider = ColliderSpec::cuboid(
                        ColliderId::new(id.entity, ColliderRole::PRIMARY, part as u16),
                        half,
                        half,
                    );
                    collider.local_position =
                        letter.glyph.cell_center(layout, cell) - letter.position;
                    collider.friction = 0.65;
                    collider.restitution = 0.35;
                    collider
                })
                .collect::<Vec<_>>();
            assert!(world.insert_body(
                id,
                BodySpec {
                    position: letter.position,
                    linear_velocity: Vec2::new(
                        rng.random_range(-LAUNCH_SIDEWAYS..LAUNCH_SIDEWAYS),
                        rng.random_range(LAUNCH_UP)
                    ) * pace
                        * unit,
                    angular_velocity: rng.random_range(-LAUNCH_SPIN..LAUNCH_SPIN) * pace,
                    linear_damping: LINEAR_DAMPING * pace,
                    angular_damping: ANGULAR_DAMPING * pace,
                    ccd_enabled: true,
                    ..BodySpec::default()
                },
                &colliders
            ));
            entities.push(id.entity);
        }
        Self { entities }
    }

    pub fn synchronize(
        &self,
        world: &PhysicsWorld,
        segments: &mut [SegmentState],
        letters: &mut [LetterState],
    ) {
        for segment in segments {
            if let Some(motion) = world.motion(body_id(segment.id)) {
                segment.representation = SegmentRepresentation::Rigid {
                    position: motion.position,
                    angle: motion.angle,
                };
            }
        }
        for (slot, letter) in letters.iter_mut().enumerate() {
            let motion = world
                .motion(letter_body_id(slot))
                .expect("live falling letter");
            letter.position = motion.position;
            letter.angle = motion.angle;
        }
    }

    pub fn remove(self, world: &mut PhysicsWorld) {
        for entity in self.entities {
            assert!(world.remove_entity(entity), "live Falling batch");
        }
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::*;
    use crate::events::duck::DuckEvent;
    use rand::SeedableRng;

    #[test]
    fn moving_the_falling_world_preserves_every_body_motion_mass_and_fall() {
        for aspect in [4.0 / 3.0, 0.6] {
            let layout = Layout::new(aspect);
            let drain = crate::floor::test_drain(layout);
            let mut segments = crate::digits::create_segments();
            for segment in &mut segments {
                segment.lit = true;
            }
            let mut falling =
                FallingWorld::new(drain, &mut segments, &[], &mut StdRng::seed_from_u64(42));
            for _ in 0..100 {
                falling.step(&mut segments, &mut []);
            }
            let motions = falling.world.motions().collect::<Vec<_>>();
            let masses = motions
                .iter()
                .map(|r| falling.world.body_mass(r.id))
                .collect::<Vec<_>>();
            let pull = falling.world.gravity();
            let falls = motions
                .iter()
                .map(|r| falling.world.gravity_scale(r.id))
                .collect::<Vec<_>>();
            let collider_count = falling.world.collider_count();
            let (world, _) = falling.into_parts();
            let mut arena = crate::arena::ClockArena::default();
            DuckEvent::new_drain_player(drain, 42, 1, 1, &mut arena, world);
            let world = arena.world().unwrap();
            assert_eq!(world.motions().collect::<Vec<_>>(), motions);
            assert_eq!(world.collider_count(), collider_count);
            assert_eq!(
                motions
                    .iter()
                    .map(|r| world.body_mass(r.id))
                    .collect::<Vec<_>>(),
                masses
            );
            // The bars fall as they did, in a world that pulls as it did.
            assert_eq!(world.gravity(), pull);
            assert_eq!(
                motions
                    .iter()
                    .map(|r| world.gravity_scale(r.id))
                    .collect::<Vec<_>>(),
                falls
            );
        }
    }
}
