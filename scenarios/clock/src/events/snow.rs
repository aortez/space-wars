//! One snowfall in the run's arena. A parcel is either one moving body, a
//! single injection into WaterWorld, an exit, or an explicit recovery.
use super::{
    EventPhase, aquarium,
    duck::{self, ArenaTerrain, DuckEvent, arena::CourseGeometry},
};
use crate::{
    DisplaySnapshot, SegmentState,
    arena::{ClockArena, Owner, Population, ids::canonical::*},
    digits,
    evergreen::GrowIn,
    floor::responsive::{FloorShape, ResponsiveFloor, water_config},
    layout::Layout,
};
use engine_common::{ClockEventKind, ClockSnowState};
use engine_core::Vec2;
use engine_rapier::world::*;
use engine_water::{Parcel, WaterError, WaterWorld};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::cell::Cell;

pub(crate) const LIMIT: usize = 256;
const CONTACT_WORK: usize = LIMIT * 40;
const WATER_LIMIT: usize = 384;
pub(crate) const BUDGET: Population =
    Population::new(LIMIT + 1, LIMIT + aquarium::MAX_DIGIT_SOLIDS);
const FALL: u64 = 15 * 60;
const MELT: u64 = FALL + 3 * 60;
const DRAIN: u64 = MELT + 10 * 60;
const CLEAR: u64 = DRAIN + 10 * 60;
pub const TICKS: u64 = CLEAR + 2 * 60;
const DT: f64 = 1.0 / 60.0;

// Keep the visible pile size and give each clump the density of loose
// snow. With one meter of depth the water-equivalent area determines both
// the mass that loads a branch and the volume that reaches the floor.
pub(crate) const HALF: Vec2 = Vec2::new(0.8, 0.4);
const UNIT: u64 = 160_000;
const VOLUME: f64 = UNIT as f64 / 1e6;
const DENSITY: f32 = VOLUME as f32 / (4.0 * HALF.x * HALF.y);
const DIGITS: PhysicsId = PhysicsId::new(SNOW_DIGITS.start);
const FACE: BodyId = BodyId::new(DIGITS, BodyRole::PRIMARY);

// Contact-only ledges on the face and foliage must not suddenly push a
// branch or a visiting duck out of the dial. Only parcels meet the ledges.
const ORDINARY: CollisionGroups = CollisionGroups::new(1, 1 | 2);
const FLAKE: CollisionGroups = CollisionGroups::new(2, 1 | 2 | 4);
pub(crate) const CATCH: CollisionGroups = CollisionGroups::new(4, 2);
pub(crate) fn prepare_contacts(world: &mut PhysicsWorld) {
    world.replace_solver_groups(CollisionGroups::ALL, ORDINARY);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Support {
    Air,
    Digit,
    Floor,
    Tree,
    Actor,
}

enum TreeContact {
    Never,
    SupportedAt(f32),
    Shed,
}

pub(crate) struct Flake {
    body: BodyId,
    pub position: Vec2,
    pub angle: f32,
    pub support: Support,
    pub drifting: bool,
    pub variant: usize,
    thaw: u64,
    tree_contact: TreeContact,
}

pub(crate) enum Start {
    Snow,
    Seed(GrowIn),
    Resident,
}

pub(crate) struct Snow {
    pub kind: ClockEventKind,
    pub growth: Option<GrowIn>,
    layout: Layout,
    tick: u64,
    rng: StdRng,
    pub flakes: Vec<Flake>,
    cells: Vec<aquarium::Obstacle>,
    pub water: WaterWorld,
    stats: ClockSnowState,
}

impl Snow {
    pub fn new(
        start: Start,
        arena: &mut ClockArena,
        mut duck: Option<&mut DuckEvent>,
        layout: Layout,
        seed: u64,
        display: DisplaySnapshot,
        segments: &mut [SegmentState],
    ) -> Self {
        let kind = match start {
            Start::Snow => ClockEventKind::Snow,
            Start::Seed(_) | Start::Resident => ClockEventKind::Evergreen,
        };
        if let Some(actor) = duck.as_deref_mut() {
            actor.claim_arena(arena, kind);
        } else {
            ArenaTerrain::lease_panels(
                arena,
                layout,
                seed,
                ResponsiveFloor::new(
                    FloorShape {
                        max_gap: 1.8,
                        max_drop: 8.,
                        ..FloorShape::clock(layout)
                    },
                    0.0,
                ),
            );
            arena.claim(Owner::Event(kind));
        }
        let terrain = duck::leased_terrain(duck, &mut arena.vacant);
        let panels = terrain.responsive_floor();
        let pools = if let Some(floor) = panels {
            floor.shape.pools_at(floor.opening).to_vec()
        } else {
            CourseGeometry::from_terrain(terrain).water_pools()
        };
        let mut config = water_config(layout);
        config.max_parcels = WATER_LIMIT;
        if let Some(floor) = panels {
            config.exit_y -= floor.shape.max_drop;
        }
        config.retain_spill_shapes = true;
        let mut water = WaterWorld::new(config, pools).expect("snow on the visit's terrain");
        if let Some(floor) = panels {
            floor.shape.configure_at(&mut water, floor.opening);
        }
        let mut snow = Self {
            kind,
            growth: match start {
                Start::Seed(growth) => Some(growth),
                _ => None,
            },
            layout,
            tick: 0,
            rng: StdRng::seed_from_u64(seed),
            flakes: Vec::with_capacity(LIMIT),
            cells: Vec::new(),
            water,
            stats: ClockSnowState::default(),
        };
        snow.synchronize(display, segments, arena);
        snow
    }

    pub fn synchronize(
        &mut self,
        display: DisplaySnapshot,
        segments: &mut [SegmentState],
        arena: &mut ClockArena,
    ) {
        digits::apply_snapshot(segments, display);
        let mut cells = Vec::new();
        aquarium::append_face_cells(&mut cells, self.layout, display, segments);
        if cells == self.cells {
            return;
        }
        let specs: Vec<_> = cells
            .iter()
            .enumerate()
            .map(|(i, cell)| {
                let half = (cell.max - cell.min) * 0.5;
                ColliderSpec {
                    local_position: (cell.min + cell.max) * 0.5,
                    solver_groups: CATCH,
                    friction: 0.95,
                    restitution: 0.,
                    ..ColliderSpec::cuboid(
                        ColliderId::new(DIGITS, ColliderRole::PRIMARY, i as u16),
                        half.x,
                        half.y,
                    )
                }
            })
            .collect();
        let world = arena.world_mut().unwrap();
        if self.cells.is_empty() {
            assert!(world.insert_body(
                FACE,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..Default::default()
                },
                &specs
            ));
        } else {
            assert!(world.replace_colliders(FACE, ColliderRole::PRIMARY, &specs));
        }
        self.cells = cells;
    }

    pub fn phase(&self) -> (EventPhase, u64) {
        if let Some(growth) = &self.growth {
            return (EventPhase::Growing, growth.elapsed);
        }
        match self.tick {
            t if t < FALL => (EventPhase::Snowing, t),
            t if t < MELT => (EventPhase::Settling, t - FALL),
            t if t < DRAIN => (EventPhase::Melting, t - MELT),
            t if t < CLEAR => (EventPhase::Draining, t - DRAIN),
            t => (EventPhase::Clearing, t - CLEAR),
        }
    }

    fn emit(&mut self, world: &mut PhysicsWorld) {
        // Stratify the showers over time. A missed slot is never owed.
        if self.tick * LIMIT as u64 / FALL == (self.tick + 1) * LIMIT as u64 / FALL {
            return;
        }
        if self.stats.emitted >= LIMIT {
            self.stats.throttled += 1;
            return;
        }
        let edge = self.layout.bounds_max.x - self.layout.frame_width - HALF.x;
        for _ in 0..6 {
            let x = self.rng.random_range(-edge..edge);
            let position = Vec2::new(x, self.layout.canopy_y - HALF.y);
            // Don't aim at already deep stacks. Incoming and displaced
            // parcels still collide normally and are never clipped to a cap.
            let mut layers = 0;
            let mut digit = self.cells.iter().any(|c| x >= c.min.x && x <= c.max.x);
            for f in &self.flakes {
                if (f.position.x - x).abs() >= HALF.x {
                    continue;
                }
                if f.support != Support::Air || f.drifting {
                    layers += 1;
                    digit |= f.support == Support::Digit;
                }
            }
            let target = if digit { 0.5 } else { 1.5 } * self.layout.pitch;
            if (layers + 1) as f32 * HALF.y * 2.0 > target
                || !world.current_cuboid_is_clear(position, 0., HALF, CollisionGroups::ALL, &[])
            {
                continue;
            }
            self.insert(world, position);
            return;
        }
        self.stats.throttled += 1;
    }

    fn insert(&mut self, world: &mut PhysicsWorld, position: Vec2) {
        let entity = PhysicsId::new(SNOW.start + self.stats.emitted as u64);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let collider = ColliderSpec {
            density: DENSITY,
            friction: 1.0,
            restitution: 0.0,
            solver_groups: FLAKE,
            ..ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                HALF.x,
                HALF.y,
            )
        };
        let spec = BodySpec {
            position,
            linear_velocity: Vec2::new(self.rng.random_range(-4.0..4.0), -1.5),
            angular_velocity: self.rng.random_range(-0.8..0.8),
            linear_damping: 0.86,
            angular_damping: 2.5,
            soft_ccd_prediction: 0.35,
            ..Default::default()
        };
        assert!(world.insert_body(body, spec, &[collider]));
        let thaw = self.rng.random_range(MELT..DRAIN);
        self.flakes.push(Flake {
            body,
            position,
            angle: 0.,
            support: Support::Air,
            drifting: true,
            variant: self.stats.emitted,
            tree_contact: TreeContact::Never,
            thaw,
        });
        self.stats.emitted += 1;
        self.stats.peak_live = self.stats.peak_live.max(self.flakes.len());
    }

    fn melt(&mut self, world: &mut PhysicsWorld) {
        self.flakes.retain(|f| {
            if f.thaw > self.tick {
                return true;
            }
            let motion = world.motion(f.body).unwrap();
            // A newly lit cell may have kicked a parcel above the water
            // solver's speed limit. Keep its mass in the arena until safe.
            if f64::from(motion.linear_velocity.length()) > water_config(self.layout).max_speed {
                self.stats.deferred += 1;
                return true;
            }
            match self.water.add_falling(Parcel {
                position: motion.position,
                velocity: motion.linear_velocity,
                volume: VOLUME,
                duration: 0.09,
                horizontal_bounds: None,
            }) {
                Ok(()) => {
                    assert!(world.remove_entity(f.body.entity));
                    false
                }
                Err(WaterError::Capacity) => {
                    self.stats.deferred += 1;
                    true
                }
                Err(e) => panic!("snow melt: {e}"),
            }
        });
    }

    pub fn step(&mut self, player: Option<&mut DuckEvent>, arena: &mut ClockArena) -> bool {
        if self.growth.is_some() {
            return false;
        }
        let world = arena.world_mut().unwrap();
        if self.tick < FALL {
            self.emit(world);
        }
        if self.tick >= MELT {
            self.melt(world);
        }
        // A light crosswind works against air drag on moving flakes. A
        // pile never gets a sideways kick just for losing one manifold.
        let seconds = self.tick as f32 / 60.0;
        for f in self.flakes.iter().filter(|f| f.drifting) {
            let gust = libm::sinf(seconds * 1.8 + f.position.y * 0.055)
                + 0.5 * libm::sinf(seconds * 3. + f.variant as f32);
            world.apply_velocity_delta(f.body, Vec2::X * (gust * 0.065), false);
        }
        let hull = player
            .as_deref()
            .and_then(|duck| duck.clearance_hull(world));
        if self.tick >= CLEAR {
            // Ease the load to zero before moving the panels. With n steps
            // left, retain (n - 1)²/n² of the remaining water. The last
            // drops then move the floor very little before lease release.
            let n = (TICKS - self.tick) as f64;
            self.water
                .reclaim_fraction((2.0 * n - 1.0) / (n * n))
                .unwrap();
        }
        if self.tick >= DRAIN {
            let terrain = duck::leased_terrain(player, &mut arena.vacant);
            if let Some(floor) = terrain.panels_mut() {
                floor.step_retained(&mut self.water, DT, 0.45, 0.025, hull, 1.0);
            }
        }
        if self.tick >= MELT {
            self.water.step(DT).expect("fixed meltwater step");
            self.stats.peak_water_parcels = self
                .stats
                .peak_water_parcels
                .max(self.water.parcels().len());
        }
        self.tick += 1;
        self.tick == TICKS
    }

    pub fn observe(&mut self, arena: &mut ClockArena) -> bool {
        let world = arena.world_mut().unwrap();
        let work = Cell::new(CONTACT_WORK);
        let mut below = [None; LIMIT];
        let mut supports = [Support::Air; LIMIT];
        self.flakes.retain_mut(|f| {
            let motion = world.motion(f.body).unwrap();
            f.position = motion.position;
            f.angle = motion.angle;
            f.drifting = motion.linear_velocity.y < -2.0;
            if f.position.y < self.layout.bounds_min.y - 1.0
                || f.position.x.abs() > self.layout.bounds_max.x + 1.0
            {
                assert!(world.remove_entity(f.body.entity));
                self.stats.exited += UNIT;
                return false;
            }
            let id = ColliderId::new(f.body.entity, ColliderRole::PRIMARY, 0);
            let slot = (id.entity.value() - SNOW.start) as usize;
            let mut best = 0.2;
            for c in world.surface_contacts_bounded(id, &work) {
                if c.normal.y <= best || c.separation > 0.055 {
                    continue;
                }
                let other = c.collider.entity.value();
                best = c.normal.y;
                below[slot] = None;
                supports[slot] = if SNOW.contains(&other) {
                    below[slot] = Some((other - SNOW.start) as usize);
                    Support::Air
                } else if EVERGREEN.contains(&other) {
                    Support::Tree
                } else if SNOW_DIGITS.contains(&other)
                    || WOOD_LEDGES.contains(&other)
                    || STRANDED_PERCHES.contains(&other)
                {
                    Support::Digit
                } else if DUCK.contains(&other) || CROW.contains(&other) {
                    Support::Actor
                } else {
                    Support::Floor
                };
            }
            true
        });
        // Resolve each stack to its supporting material, counting a parcel
        // only once even when the solver has several points under it.
        let live = self.flakes.len();
        for f in &mut self.flakes {
            let mut i = (f.body.entity.value() - SNOW.start) as usize;
            for _ in 0..live {
                let Some(next) = below[i] else { break };
                i = next;
            }
            // Count distinct clumps that have dropped clear of a branch.
            // Ignore flickering contacts and later bounces through the tree.
            match f.tree_contact {
                TreeContact::Shed => {}
                _ if supports[i] == Support::Tree => {
                    f.tree_contact = TreeContact::SupportedAt(f.position.y);
                }
                TreeContact::SupportedAt(y) if y - f.position.y > 2.0 * HALF.y => {
                    self.stats.shed += 1;
                    f.tree_contact = TreeContact::Shed;
                }
                _ => {}
            }
            f.support = supports[i];
        }
        self.stats.peak_contacts = self.stats.peak_contacts.max(CONTACT_WORK - work.get());
        self.stats.peak_tree_load_kg = self
            .stats
            .peak_tree_load_kg
            .max(self.diagnostics().tree_load_kg);
        self.tick >= TICKS
    }

    pub fn diagnostics(&self) -> ClockSnowState {
        let mut s = self.stats;
        s.ticks = self.tick;
        s.admitted = s.emitted as u64 * UNIT;
        s.frozen = self.flakes.len() as u64 * UNIT;
        for f in &self.flakes {
            match f.support {
                Support::Digit => s.on_digits += 1,
                Support::Tree => s.on_tree += 1,
                Support::Floor => s.on_floor += 1,
                Support::Actor => s.on_actor += 1,
                Support::Air => s.airborne += 1,
            }
        }
        s.tree_load_kg = s.on_tree as u64 * (UNIT / 1000);
        let water = self.water.stats();
        let units = |v: f64| (v * 1e6).round() as u64;
        s.melted = units(water.injected);
        s.pooled = units(water.pooled);
        s.in_flight = units(water.in_flight);
        s.drained = units(water.drained);
        s.reclaimed_water = units(water.reclaimed);
        s
    }

    pub fn release(&mut self, player: Option<&mut DuckEvent>, arena: &mut ClockArena) {
        self.stats.finished = true;
        self.stats.interrupted = self.tick < TICKS;
        self.stats.reclaimed_snow = self.flakes.len() as u64 * UNIT;
        self.flakes.clear();
        self.water.reclaim();
        arena
            .world_mut()
            .unwrap()
            .replace_solver_groups(ORDINARY, CollisionGroups::ALL);
        duck::end_lease(player, arena, self.kind);
    }
}

#[cfg(test)]
mod tests;
