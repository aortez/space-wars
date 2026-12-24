//! Persistent physical Christmas presents left in `ClockArena` by Santa Duck.
//!
//! Each wrapped box is a real dynamic cuboid in the shared Rapier world
//! (`Owner::Presents`) so passing ducks, snow, falling digits and corner lamps
//! interact with them naturally. Presents placed on Christmas Eve or Christmas
//! Day stay through December 25 and clear automatically once December 26
//! arrives; presents placed during a manual preview on another day stay until
//! the calendar date moves on, a new Santa visit replaces them, or the Clock
//! resets.

use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
    PhysicsId, PhysicsWorld,
};

use crate::{
    arena::{ClockArena, Owner, Population, ids::canonical::PRESENTS},
    calendar::ClockDate,
    layout::Layout,
};

/// Maximum wrapped gift boxes held in `ClockArena` at once.
pub const MAX_PRESENTS: usize = 5;

pub(crate) const BUDGET: Population = Population::new(MAX_PRESENTS, MAX_PRESENTS);

/// Festive wrapping paper and ribbon color themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresentStyle {
    CrimsonGold,
    PineCream,
    MidnightSilver,
    GoldHolly,
    PlumChampagne,
}

impl PresentStyle {
    pub(crate) const ALL: [Self; 5] = [
        Self::CrimsonGold,
        Self::PineCream,
        Self::MidnightSilver,
        Self::GoldHolly,
        Self::PlumChampagne,
    ];
}

/// One wrapped physical gift box residing in `ClockArena`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Present {
    pub slot: usize,
    pub half: Vec2,
    pub style: PresentStyle,
    /// Brief golden shimmer right after Santa sets this present down.
    pub sparkle_ticks: u16,
}

impl Present {
    pub(crate) fn entity_id(self) -> PhysicsId {
        PhysicsId::new(PRESENTS.start + self.slot as u64)
    }

    pub(crate) fn body_id(self) -> BodyId {
        BodyId::new(self.entity_id(), BodyRole::PRIMARY)
    }
}

/// Collection of persistent wrapped presents in the Clock room.
#[derive(Default)]
pub(crate) struct Presents {
    items: Vec<Present>,
    placed_on: Option<ClockDate>,
}

impl Presents {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// Spawn one physical gift box into `Owner::Presents`. Returns its body id
    /// if a free slot was available and insertion succeeded.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn(
        &mut self,
        arena: &mut ClockArena,
        layout: Layout,
        half: Vec2,
        position: Vec2,
        angle: f32,
        velocity: Vec2,
        angular_velocity: f32,
        style: PresentStyle,
        placed_on: Option<ClockDate>,
    ) -> Option<BodyId> {
        let slot = (0..MAX_PRESENTS).find(|&s| self.items.iter().all(|p| p.slot != s))?;
        let present = Present {
            slot,
            half,
            style,
            sparkle_ticks: 90,
        };
        let entity = present.entity_id();
        let body = present.body_id();
        let collider = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let world = if arena.holds(Owner::Presents) {
            arena.held_mut(Owner::Presents)?
        } else {
            arena.claim_resident(Owner::Presents, layout)
        };
        let mut spec = ColliderSpec::cuboid(collider, half.x, half.y);
        spec.density = 0.08;
        spec.friction = 0.72;
        spec.restitution = 0.14;
        spec.collision_groups = CollisionGroups::ALL;
        let inserted = world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position,
                angle,
                linear_velocity: velocity,
                angular_velocity,
                linear_damping: 0.25,
                angular_damping: 0.45,
                ccd_enabled: true,
                ..BodySpec::default()
            },
            &[spec],
        );
        if !inserted {
            if self.items.is_empty() {
                arena.release(Owner::Presents);
            }
            return None;
        }
        if self.placed_on.is_none() {
            self.placed_on = placed_on;
        }
        self.items.push(present);
        Some(body)
    }

    /// Advance sparkle timers and retire any box that fell out of the room
    /// (for example, through an open floor drain).
    pub(crate) fn step(&mut self, arena: &mut ClockArena, layout: Layout) {
        if self.items.is_empty() {
            return;
        }
        let Some(world) = arena.held_mut(Owner::Presents) else {
            self.items.clear();
            self.placed_on = None;
            return;
        };
        let floor_cutoff = layout.bounds_min.y - 6.0;
        let mut i = 0;
        while i < self.items.len() {
            self.items[i].sparkle_ticks = self.items[i].sparkle_ticks.saturating_sub(1);
            let body = self.items[i].body_id();
            let keep = world
                .motion(body)
                .is_some_and(|motion| motion.position.y >= floor_cutoff);
            if keep {
                i += 1;
            } else {
                let entity = self.items[i].entity_id();
                world.remove_entity(entity);
                self.items.swap_remove(i);
            }
        }
        if self.items.is_empty() {
            self.placed_on = None;
            arena.release(Owner::Presents);
        }
    }

    /// Whether the current calendar date is past the retention window for
    /// these presents. Christmas Eve / Christmas Day presents stay through
    /// December 25 and clear on December 26 (or later). Manual previews on
    /// other dates stay for that day and clear when the date advances.
    pub(crate) fn should_expire(&self, date: ClockDate) -> bool {
        let Some(placed) = self.placed_on else {
            return false;
        };
        let keep_until = if placed.month() == 12 && matches!(placed.day(), 24 | 25) {
            ClockDate::new(placed.year(), 12, 25).unwrap_or(placed)
        } else {
            placed
        };
        date.ordinal() > keep_until.ordinal()
    }

    /// Remove every wrapped present body and release `Owner::Presents`.
    pub(crate) fn clear(&mut self, arena: &mut ClockArena) {
        if let Some(world) = arena.held_mut(Owner::Presents) {
            for present in &self.items {
                world.remove_entity(present.entity_id());
            }
        }
        self.items.clear();
        self.placed_on = None;
        if arena.holds(Owner::Presents) {
            arena.release(Owner::Presents);
        }
    }

    /// Live rigid-body poses for rendering and inspection.
    pub(crate) fn poses<'a>(
        &'a self,
        world: &'a PhysicsWorld,
    ) -> impl Iterator<Item = (Present, Vec2, f32)> + 'a {
        self.items.iter().filter_map(|&present| {
            let motion = world.motion(present.body_id())?;
            Some((present, motion.position, motion.angle))
        })
    }
}
