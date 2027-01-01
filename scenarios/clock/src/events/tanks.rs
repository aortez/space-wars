//! A bounded Scorched duel in Clock's canonical arena. Only Clock steps physics.
use super::{EventContext, EventPhase};
use crate::{
    arena::{ClockArena, Owner, Population, Unavailable, ids::canonical},
    digit_surfaces::{SurfaceId, SurfaceLedger, SurfacePose},
    layout::Layout,
};
use engine_common::{ClockEventKind, ClockTanksRebuildStage as Stage, ClockTanksState};
use engine_core::Vec2;
use engine_rapier::{
    terrain::{GrainSeed, GrainShape, RadialImpulse, TerrainGrain, TerrainSpec},
    world::{BodyId, BodyKind, BodyMotion, BodyRole, CollisionGroups, PhysicsId, PhysicsWorld},
};
use engine_terrain::{Cell, CellCoord, MaterialId};
use scenario_scorched_earth::{
    BankStrength, CpuPolicy, FIXED_HZ, FiringRange, SHELL_LIFETIME_TICKS, ScorchedConfig,
    host::{Bounds, Budget, ContactTimes, HostedDuel, Placement, TankState, capture_contacts},
};

pub const RAISE_TICKS: u64 = 2 * FIXED_HZ as u64;
pub const BEAM_DOWN_TICKS: u64 = 2 * FIXED_HZ as u64;
pub const SETTLE_TICKS: u64 = 2 * FIXED_HZ as u64;
pub const COMBAT_TICKS: u64 = 60 * FIXED_HZ as u64;
pub const BEAM_UP_TICKS: u64 = 2 * FIXED_HZ as u64;
/// How far the winner's beam lifts it, in the duel's units.
pub const BEAM_UP_RISE: f32 = 12.0;
pub const WITHDRAW_TICKS: u64 = 3 * FIXED_HZ as u64;
/// The longest the fight's end lasts once the loser has blown up: the
/// aftermath of a parting shot, or a rebuild's aftermath, its sudden death,
/// the last shells and the second blow-up.
const ENDING_TICKS: u64 = {
    let rebuild =
        REBUILD_BY_TICKS + SUDDEN_DEATH_TICKS + SHELL_LIFETIME_TICKS as u64 + BLOW_UP_TICKS;
    if rebuild > PARTING_TICKS {
        rebuild
    } else {
        PARTING_TICKS
    }
};
pub const MAX_TICKS: u64 = RAISE_TICKS
    + BEAM_DOWN_TICKS
    + SETTLE_TICKS
    + COMBAT_TICKS
    + SHELL_LIFETIME_TICKS as u64
    + BLOW_UP_TICKS
    + ENDING_TICKS
    + BEAM_UP_TICKS
    + WITHDRAW_TICKS;
pub const REUSE_TICKS: u64 = 120 * FIXED_HZ as u64;
pub const MAX_GRAINS: usize = 192;
/// Authored conversion: 24 half-unit square cells (six native area units).
pub const DIRT_PER_TANK: usize = 24;
const OWNER: Owner = Owner::Event(ClockEventKind::Tanks);
const BUDGET: Budget =
    Budget::for_terrain(MAX_GRAINS, scenario_scorched_earth::host::MAX_TERRAIN_WIDTH);
/// The duel's budget, the face's fixed body of boxes, the cells the shells
/// knock loose, the pieces the losers blow apart into, and the spacelings
/// that get out and their pods.
pub const POPULATION: Population = Population {
    bodies: BUDGET.bodies + 1 + MAX_BLOCKS + MAX_PIECES + MAX_SURVIVOR_BODIES,
    colliders: BUDGET.colliders
        + digits::MAX_CELLS
        + MAX_BLOCKS
        + MAX_PIECE_COLLIDERS
        + MAX_SURVIVOR_BODIES,
    joints: BUDGET.joints,
};

/// How far apart the CPUs fight, in the duel's units. A learning CPU's 50°
/// arc rises about 0.3 of the range, and on the cabinet the face starts about
/// 16 units over the hills, so at Scorched Earth's own 18 to 32 units every
/// shell passes below it there. On the HyperPixel it starts about 7 units
/// over them, and at 16:9 about 5. From about 72 units apart, the arcs meet
/// the digits beside the colon.
const RANGE: FiringRange = FiringRange {
    near: 72.0,
    far: 88.0,
};
/// Where each tank lands when the reading leaves a gap there, in the duel's
/// units from the middle: half the middle of the range.
const LANDING_X: f32 = (RANGE.near + RANGE.far) / 4.0;
/// The longest the tanks drive to their range before fire opens anyway.
const OPENING_TICKS: u64 = 12 * FIXED_HZ as u64;
/// How long the cells a parting shell knocks loose lie before they go home.
const LIE_TICKS: u64 = FIXED_HZ as u64;
/// Minimum single-step physical contact impulse (t·m/s at scale 1) required to
/// knock a standing digit cell loose on a hard impact (ramming tank, flying
/// wreck piece, or high-falling digit block). A ~32 t tank driving at normal
/// 2.5 m/s (~65-80 t·m/s) is solidly blocked, and a 25.6 t loose cell dropping
/// one row gap (0.8 m, ~137 t·m/s) tumbles off without collapsing the column.
const RAM_IMPULSE: f32 = 180.0;
/// Preferred vertical descent distance during below-face `BeamDown`, capped
/// strictly below the standing digits.
const BEAM_DOWN_DROP: f32 = 8.0;
/// Minimum vertical margin kept between kinematic beaming bodies and the
/// underside of row-0 standing digit cells.
const BEAM_FACE_MARGIN: f32 = 0.25;

/// The top of Tanks' field, 4 of the room's units under the face's underside,
/// `Layout::room_unit`. The
/// hills stand under it, and the winner's beam carries a spaceling that
/// surrendered with its head under it. The battlefield is drawn above it
/// too, behind the face.
pub fn field_top(layout: Layout) -> f32 {
    layout.face_origin.y - 0.85
}

pub fn config(shape: GrainShape, seed: u64) -> ScorchedConfig {
    ScorchedConfig {
        shape,
        max_grains: MAX_GRAINS,
        demo: true,
        cpu_dodging: dodging(seed),
        cpu_driving: true,
        cpu_policy: policies(seed),
        cpu_range: RANGE,
        // Every three seeds the other side fires first, so each pairing opens
        // from both sides.
        first_to_fire: (seed / 3 % 2) as usize,
        slumping: true,
        cohesion: BankStrength::Weak,
        ..Default::default()
    }
}

/// The CPUs a fight's seed sends in: two that plot each shot, or one that
/// plots against one that learns from its shots, on either side.
pub fn policies(seed: u64) -> [CpuPolicy; 2] {
    match seed % 3 {
        0 => [CpuPolicy::Plotted; 2],
        1 => [CpuPolicy::Plotted, CpuPolicy::Reactive],
        _ => [CpuPolicy::Reactive, CpuPolicy::Plotted],
    }
}

/// Which of the CPUs a fight's seed sends in dodge after a hit. Each side
/// dodges in half the fights, so every 24 seeds each pairing opens from either
/// side with each mix of dodgers.
pub fn dodging(seed: u64) -> [bool; 2] {
    [seed / 6 % 2 == 1, seed / 12 % 2 == 1]
}

mod damage;
mod digits;
mod entry;
pub mod episode;
pub mod pod;
pub mod rebuild;
pub mod survivor;
pub mod wreck;
pub use damage::MAX_BLOCKS;
#[cfg(test)]
use damage::MAX_LOOSE;
pub use entry::{placement, placement_excluding, placement_on_duck_terrain};
pub use rebuild::SUDDEN_DEATH_TICKS;
pub use survivor::{MAX_SURVIVOR_BODIES, PARTING_TICKS, REBUILD_BY_TICKS};
pub use wreck::{BLOW_UP_TICKS, MAX_PIECE_COLLIDERS, MAX_PIECES};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultKind {
    Left,
    Right,
    Draw,
    Neither,
}
impl ResultKind {
    fn label(self) -> &'static str {
        match self {
            Self::Left => "left wins",
            Self::Right => "right wins",
            Self::Draw => "draw",
            Self::Neither => "no survivors",
        }
    }
    fn winners(self) -> [bool; 2] {
        match self {
            Self::Left => [true, false],
            Self::Right => [false, true],
            Self::Draw => [true, true],
            Self::Neither => [false, false],
        }
    }
    pub fn from_health(health: [f32; 2]) -> Self {
        match (health[0] > 0.0, health[1] > 0.0) {
            (false, false) => Self::Neither,
            (true, false) => Self::Left,
            (false, true) => Self::Right,
            (true, true) if health[0] == health[1] => Self::Draw,
            (true, true) if health[0] > health[1] => Self::Left,
            _ => Self::Right,
        }
    }
}

pub struct TanksEvent {
    pub seed: u64,
    pub tick: u64,
    pub phase: EventPhase,
    pub phase_tick: u64,
    pub duel: HostedDuel,
    /// The dirt the losers' pieces have turned into.
    pub converted: Vec<TerrainGrain>,
    /// The losers, blown apart.
    pub wreck: wreck::Wreck,
    /// The losers' spacelings that get out.
    pub survivors: survivor::Survivors,
    /// A loser's tank its spaceling rebuilds from its dirt, from when the
    /// dirt sets off home.
    pub rebuild: Option<rebuild::Rebuild>,
    /// The spaceling the hills leave behind as they withdraw, until the
    /// clock takes it.
    pub strand: Option<crate::stranded::Strand>,
    pub result: Option<ResultKind>,
    combat_ticks: u64,
    /// The combat tick fire opened on.
    fire_opened: Option<u64>,
    /// Shells the face has stopped.
    face_hits: u32,
    layout: Layout,
    with_digits: bool,
    digits: digits::Solids,
    damage: damage::Damage,
    /// The CPUs' names, as Scorched Earth's CPU button shows them.
    cpu: [&'static str; 2],
    /// Tanks' own chunked dirt hills, or `None` when fighting directly on a
    /// visiting Duck's course platforms.
    ground: Option<BodyId>,
    spawn: [(BodyId, BodyMotion); 2],
    /// Each tank's bodies with their offsets from its hull, which the beam
    /// carries together: the hull and its two sprung wheels.
    parts: [Vec<(BodyId, Vec2)>; 2],
    departure: Vec<(BodyId, BodyMotion)>,
    beam_up_rise: f32,
    withdrawal: f32,
    final_health: Option<[f32; 2]>,
    retired_tank_mass: f32,
    entry_failure: Option<&'static str>,
    /// What the duel's contact charges took this tick: nothing on a tick
    /// the duel does not step.
    contact_times: ContactTimes,
    /// Number of shell hits or radial blasts that knocked the live Duck this tick.
    duck_knocked: u32,
}

impl TanksEvent {
    pub fn new(
        arena: &mut ClockArena,
        layout: Layout,
        display: crate::digits::DisplaySnapshot,
        seed: u64,
    ) -> Result<Self, Unavailable> {
        let mut owners = arena.owners().to_vec();
        owners.push(OWNER);
        arena.admit(&owners)?;
        // Recheck immediately before insertion, including residents admitted
        // between selection and this boundary.
        let place = placement(layout, arena.world(), Some(seed)).ok_or(Unavailable::Placement)?;
        let shape = if seed & 1 == 0 {
            GrainShape::Round
        } else {
            GrainShape::Hexagon
        };
        let world = arena.claim_resident(OWNER, layout);
        // The tanks' contacts charge their armor, as a standalone duel's do.
        capture_contacts(world);
        let config = config(shape, seed);
        let cpu = [config.cpu_label(0), config.cpu_label(1)];
        let mut duel = match HostedDuel::attach(world, config, seed, place) {
            Ok(duel) => duel,
            Err(_) => {
                arena.release(OWNER);
                return Err(Unavailable::Capacity);
            }
        };
        duel.set_firing(false);
        duel.set_driving(false);
        duel.set_ground_strikers(canonical::TANKS_CELLS);
        let scale = duel.placement().scale;
        let ground = duel.terrain()[0].assembly.body();
        let spawn = duel.tanks(world).map(|tank| (tank.body, tank.motion));
        let parts: [Vec<(BodyId, Vec2)>; 2] = std::array::from_fn(|slot| {
            let hull = spawn[slot].1.position;
            duel.tank_bodies(slot)
                .map(|body| {
                    let motion = world.motion(body).expect("a tank's body");
                    (body, motion.position - hull)
                })
                .collect()
        });
        world.set_body_kind(ground, BodyKind::KinematicPosition, false);
        world.set_pose(
            ground,
            duel.placement().origin - Vec2::Y * 18.0 * scale,
            0.0,
            false,
        );
        // The tanks wait above the view, still enabled. The next step joins
        // each wheel's new spring to its hull's island, and Rapier asserts
        // that neither body is disabled when it does.
        for (slot, (_, motion)) in spawn.into_iter().enumerate() {
            let hull = Vec2::new(motion.position.x, layout.bounds_max.y + 3.0 * scale);
            for &(body, offset) in &parts[slot] {
                world.set_body_kind(body, BodyKind::KinematicPosition, false);
                world.set_pose(body, hull + offset, motion.angle, false);
            }
        }
        let damage = damage::Damage::new(seed, layout.pitch);
        let mut digits = digits::Solids::default();
        digits.synchronize(world, layout, display, damage.standing());
        Ok(Self {
            seed,
            tick: 0,
            phase: EventPhase::Raising,
            phase_tick: 0,
            duel,
            converted: Vec::new(),
            wreck: wreck::Wreck::new(seed, scale, shape),
            survivors: survivor::Survivors::new(seed, scale),
            rebuild: None,
            strand: None,
            result: None,
            combat_ticks: 0,
            fire_opened: None,
            face_hits: 0,
            layout,
            with_digits: true,
            digits,
            damage,
            cpu,
            ground: Some(ground),
            spawn,
            parts,
            departure: Vec::new(),
            beam_up_rise: 0.0,
            withdrawal: 0.0,
            final_health: None,
            retired_tank_mass: 0.0,
            entry_failure: None,
            contact_times: ContactTimes::default(),
            duck_knocked: 0,
        })
    }

    /// Starts a Tanks duel directly on an active Duck visit's course platforms:
    /// skips raising dirt hills, leases the Duck's arena terrain so the
    /// platforms outlive the Duck if it leaves mid-fight, and beams both tanks
    /// straight down onto clear flat shelves below the standing digits.
    pub(crate) fn new_on_duck_terrain(
        arena: &mut ClockArena,
        duck: &mut crate::events::duck::DuckEvent,
        layout: Layout,
        display: crate::digits::DisplaySnapshot,
        seed: u64,
    ) -> Result<Self, Unavailable> {
        let mut owners = arena.owners().to_vec();
        if !owners.contains(&Owner::Visit) {
            owners.push(Owner::Visit);
        }
        owners.push(OWNER);
        arena.admit(&owners)?;
        let place =
            placement_on_duck_terrain(layout, arena.world(), &duck.terrain, Some(seed), &[])
                .ok_or(Unavailable::Placement)?;
        let shape = if seed & 1 == 0 {
            GrainShape::Round
        } else {
            GrainShape::Hexagon
        };
        duck.claim_arena(arena, ClockEventKind::Tanks);
        let world = arena
            .held_mut(OWNER)
            .expect("Tanks holds the leased duck arena");
        capture_contacts(world);
        let config = config(shape, seed);
        let cpu = [config.cpu_label(0), config.cpu_label(1)];
        let mut duel = match HostedDuel::attach(world, config, seed, place) {
            Ok(duel) => duel,
            Err(_) => {
                crate::events::duck::end_lease(Some(duck), arena, ClockEventKind::Tanks);
                return Err(Unavailable::Capacity);
            }
        };
        duel.set_firing(false);
        duel.set_driving(false);
        duel.set_ground_strikers(canonical::TANKS_CELLS);
        let scale = duel.placement().scale;
        let spawn = duel.tanks(world).map(|tank| (tank.body, tank.motion));
        let parts: [Vec<(BodyId, Vec2)>; 2] = std::array::from_fn(|slot| {
            let hull = spawn[slot].1.position;
            duel.tank_bodies(slot)
                .map(|body| {
                    let motion = world.motion(body).expect("a tank's body");
                    (body, motion.position - hull)
                })
                .collect()
        });
        let damage = damage::Damage::new(seed, layout.pitch);
        let mut digits = digits::Solids::default();
        digits.synchronize(world, layout, display, damage.standing());
        let event = Self {
            seed,
            tick: 0,
            phase: EventPhase::BeamDown,
            phase_tick: 0,
            duel,
            converted: Vec::new(),
            wreck: wreck::Wreck::new(seed, scale, shape),
            survivors: survivor::Survivors::new(seed, scale),
            rebuild: None,
            strand: None,
            result: None,
            combat_ticks: 0,
            fire_opened: None,
            face_hits: 0,
            layout,
            with_digits: true,
            digits,
            damage,
            cpu,
            ground: None,
            spawn,
            parts,
            departure: Vec::new(),
            beam_up_rise: 0.0,
            withdrawal: 0.0,
            final_health: None,
            retired_tank_mass: 0.0,
            entry_failure: None,
            contact_times: ContactTimes::default(),
            duck_knocked: 0,
        };
        for (slot, (_, motion)) in event.spawn.into_iter().enumerate() {
            let hull = Vec2::new(motion.position.x, event.beam_down_start(slot));
            for &(body, offset) in &event.parts[slot] {
                world.set_body_kind(body, BodyKind::KinematicPosition, false);
                world.set_pose(body, hull + offset, motion.angle, false);
                world.set_velocity(body, Vec2::ZERO, 0.0, false);
            }
        }
        Ok(event)
    }

    /// True when this duel brought its own chunked dirt hills; false when it
    /// is fighting on an existing Duck visit's course platforms.
    pub fn has_own_terrain(&self) -> bool {
        self.ground.is_some()
    }

    pub(crate) fn take_duck_knocked(&mut self) -> u32 {
        std::mem::take(&mut self.duck_knocked)
    }

    /// Constructs a combat-ready `TanksEvent` directly on Clock's seeded hills,
    /// skipping the theatrical `Raising` / `BeamDown` / `Settling` intro so
    /// training episodes spend their full budget on artillery combat.
    pub(crate) fn new_training(
        arena: &mut ClockArena,
        layout: Layout,
        display: crate::digits::DisplaySnapshot,
        case: episode::TankCase,
        config: ScorchedConfig,
    ) -> Result<Self, Unavailable> {
        let mut owners = arena.owners().to_vec();
        owners.push(OWNER);
        arena.admit(&owners)?;
        let seed = case.seed;
        let with_digits = case.with_digits();
        // Only a standing clock needs clearance above the landing pads.
        // The open ranges select their actual terrain after picking lanes.
        let mut place = placement(layout, arena.world(), with_digits.then_some(seed))
            .ok_or(Unavailable::Placement)?;
        if let Some(width) = case.range_width() {
            place.level_range = true;
            place.range_wall = case.range_wall();
            place.spawn_x = [-width * 0.5, width * 0.5];
        }
        let seed = case.terrain_seed(&place);
        let shape = config.shape;
        let world = arena.claim_resident(OWNER, layout);
        capture_contacts(world);
        let cpu = [config.cpu_label(0), config.cpu_label(1)];
        let mut duel = match HostedDuel::attach(world, config, seed, place) {
            Ok(duel) => duel,
            Err(_) => {
                arena.release(OWNER);
                return Err(Unavailable::Capacity);
            }
        };
        duel.set_firing(false);
        duel.set_driving(false);
        duel.set_ground_strikers(canonical::TANKS_CELLS);
        let scale = duel.placement().scale;
        let ground = duel.terrain()[0].assembly.body();
        let spawn = duel.tanks(world).map(|tank| (tank.body, tank.motion));
        let parts: [Vec<(BodyId, Vec2)>; 2] = std::array::from_fn(|slot| {
            let hull = spawn[slot].1.position;
            duel.tank_bodies(slot)
                .map(|body| {
                    let motion = world.motion(body).expect("a tank's body");
                    (body, motion.position - hull)
                })
                .collect()
        });
        let damage = damage::Damage::new(seed, layout.pitch);
        let mut digits = digits::Solids::default();
        if with_digits {
            digits.synchronize(world, layout, display, damage.standing());
        }
        Ok(Self {
            seed,
            tick: 0,
            phase: EventPhase::Fighting,
            phase_tick: 0,
            duel,
            converted: Vec::new(),
            wreck: wreck::Wreck::new(seed, scale, shape),
            survivors: survivor::Survivors::new(seed, scale),
            rebuild: None,
            strand: None,
            result: None,
            combat_ticks: 0,
            fire_opened: Some(0),
            face_hits: 0,
            layout,
            with_digits,
            digits,
            damage,
            cpu,
            ground: Some(ground),
            spawn,
            parts,
            departure: Vec::new(),
            beam_up_rise: 0.0,
            withdrawal: 0.0,
            final_health: None,
            retired_tank_mass: 0.0,
            entry_failure: None,
            contact_times: ContactTimes::default(),
            duck_knocked: 0,
        })
    }

    pub(crate) fn with_digits(&self) -> bool {
        self.with_digits
    }

    fn enter(&mut self, phase: EventPhase) {
        self.phase = phase;
        self.phase_tick = 0;
    }

    /// Starting hull height for below-face `BeamDown`: up to `BEAM_DOWN_DROP`
    /// above the landing point, capped strictly below the standing digits.
    fn beam_down_start(&self, slot: usize) -> f32 {
        let scale = self.duel.placement().scale;
        let landing_y = self.spawn[slot].1.position.y;
        let ceiling =
            digits::bottom(self.layout) - (rebuild::ABOVE_HULL + BEAM_FACE_MARGIN) * scale;
        debug_assert!(
            landing_y <= ceiling + 1e-4,
            "landing height {landing_y} exceeds below-face ceiling {ceiling}"
        );
        (landing_y + BEAM_DOWN_DROP * scale).min(ceiling)
    }

    pub fn landing(&self, slot: usize) -> Vec2 {
        self.spawn[slot].1.position
    }

    /// Keeps the event to the reading: the damaged digits and the face's
    /// boxes throughout. Any newly-lit standing digit cell that overlaps a
    /// live dynamic actor immediately breaks loose into a dynamic block.
    pub fn synchronize(
        &mut self,
        arena: &mut ClockArena,
        display: crate::digits::DisplaySnapshot,
        segments: &mut [crate::SegmentState],
        surfaces: &mut SurfaceLedger,
    ) {
        let world = arena.held_mut(OWNER).expect("Tanks holds the arena");
        self.damage
            .synchronize(world, self.layout, display, surfaces);
        if self.with_digits
            && self.phase != EventPhase::Withdrawing
            && !self
                .digits
                .is_current(self.layout, display, self.damage.standing())
        {
            self.break_overlapping_cells(world, display, segments, surfaces);
            self.digits
                .synchronize(world, self.layout, display, self.damage.standing());
        }
    }

    fn allows_face_breakup(&self) -> bool {
        self.with_digits
            && matches!(
                self.phase,
                EventPhase::Settling
                    | EventPhase::Fighting
                    | EventPhase::FinishingShots
                    | EventPhase::BlowingUp
                    | EventPhase::Aftermath
            )
    }

    /// Detects newly-appearing standing digit cells that overlap a live dynamic
    /// body (tank, wreck piece, loose block, pod, or spaceling) and immediately
    /// detaches them as dynamic blocks before `digits::Solids` rebuilds.
    fn break_overlapping_cells(
        &mut self,
        world: &mut PhysicsWorld,
        display: crate::digits::DisplaySnapshot,
        segments: &mut [crate::SegmentState],
        surfaces: &mut SurfaceLedger,
    ) {
        let upcoming: Vec<digits::Cell> =
            digits::cells(self.layout, display, self.damage.standing())
                .into_iter()
                .filter(|cell| {
                    cell.home.is_some_and(|(slot, grid)| {
                        !self.digits.contains_home(usize::from(slot), grid)
                    })
                })
                .collect();
        if upcoming.is_empty() {
            return;
        }
        let polygons: Vec<Vec<Vec2>> = upcoming
            .iter()
            .map(|cell| {
                let c = cell.center;
                let h = cell.half;
                vec![
                    Vec2::new(c.x - h, c.y - h),
                    Vec2::new(c.x + h, c.y - h),
                    Vec2::new(c.x + h, c.y + h),
                    Vec2::new(c.x - h, c.y + h),
                ]
            })
            .collect();
        let mut excluded = Vec::with_capacity(2);
        excluded.push(digits::BODY);
        if let Some(ground) = self.ground {
            excluded.push(ground.entity);
        }
        let obstacles = world.current_polygon_obstacles(
            Vec2::ZERO,
            0.0,
            &polygons,
            CollisionGroups::new(
                u32::MAX,
                !(crate::arena::BIRDS
                    | crate::arena::SPIDER_BODY
                    | crate::arena::SPIDER_SURFACE
                    | crate::arena::DUCK_BODY),
            ),
            &excluded,
        );
        for (cell, (clear, blockers)) in upcoming.into_iter().zip(obstacles) {
            if clear {
                continue;
            }
            let Some((slot, grid)) = cell.home else {
                continue;
            };
            let mut actors: Vec<(PhysicsId, BodyMotion, f32)> = Vec::new();
            for collider in blockers {
                let Some(body) = world.collider_body(collider) else {
                    continue;
                };
                if world.body_kind(body) != Some(BodyKind::Dynamic) {
                    continue;
                }
                if actors.iter().any(|(entity, _, _)| *entity == body.entity) {
                    continue;
                }
                if let Some(motion) = world.motion(body) {
                    let mass = world.body_mass(body).unwrap_or(0.0);
                    actors.push((body.entity, motion, mass));
                }
            }
            if !actors.is_empty() {
                self.damage.break_overlap(
                    world,
                    self.layout,
                    segments,
                    surfaces,
                    usize::from(slot),
                    grid,
                    &actors,
                );
            }
        }
    }

    pub fn step(
        &mut self,
        arena: &mut ClockArena,
        display: crate::digits::DisplaySnapshot,
        segments: &mut [crate::SegmentState],
        surfaces: &mut SurfaceLedger,
    ) -> bool {
        self.contact_times = ContactTimes::default();
        self.synchronize(arena, display, segments, surfaces);
        let world = arena.held_mut(OWNER).expect("Tanks holds the arena");
        let scale = self.duel.placement().scale;
        match self.phase {
            EventPhase::Raising => {
                if let Some(ground) = self.ground {
                    let t = (self.phase_tick + 1) as f32 / RAISE_TICKS as f32;
                    world.set_next_kinematic_pose(
                        ground,
                        self.duel.placement().origin - Vec2::Y * (18.0 * scale * (1.0 - t)),
                        0.0,
                    );
                }
            }
            EventPhase::BeamDown => {
                let t = (self.phase_tick + 1) as f32 / BEAM_DOWN_TICKS as f32;
                for (slot, (_, motion)) in self.spawn.into_iter().enumerate() {
                    let start_y = self.beam_down_start(slot);
                    let hull = Vec2::new(
                        motion.position.x,
                        start_y * (1.0 - t) + motion.position.y * t,
                    );
                    for &(body, offset) in &self.parts[slot] {
                        world.set_next_kinematic_pose(body, hull + offset, motion.angle);
                    }
                }
            }
            EventPhase::BeamUp | EventPhase::Withdrawing => {
                let (duration, direction, distance) = if self.phase == EventPhase::BeamUp {
                    (BEAM_UP_TICKS, 1.0, self.beam_up_rise)
                } else {
                    (WITHDRAW_TICKS, -1.0, self.withdrawal)
                };
                let t = (self.phase_tick + 1) as f32 / duration as f32;
                for &(body, motion) in &self.departure {
                    world.set_next_kinematic_pose(
                        body,
                        motion.position + Vec2::Y * (direction * distance * t),
                        motion.angle,
                    );
                }
            }
            _ => (),
        }
        match self.phase {
            EventPhase::BlowingUp | EventPhase::Aftermath => {
                let gravity = world.gravity();
                let winner = self.winner(world);
                self.survivors.control(world, gravity, self.tick, winner);
                // The winner's turret turns onto a spaceling that
                // surrenders, and keeps it covered as its beam draws it in,
                // onto one it takes its parting shot at, and onto a tank's
                // dirt as it crawls home.
                if let Some(winner) = winner
                    && let Some(target) = self.survivors.target(winner.barrel[0])
                {
                    self.duel
                        .point_barrel(winner.slot, survivor::turn_barrel(winner.barrel, target));
                }
                if let Some(rebuild) = &mut self.rebuild {
                    rebuild.crawl(world, self.tick);
                }
            }
            EventPhase::BeamUp => {
                self.survivors
                    .lift(world, self.layout, &self.digits, self.phase_tick);
                let gravity = world.gravity();
                self.survivors.stand(world, gravity);
            }
            _ => (),
        }
        let drives = self.simulates_duel().then(|| {
            self.duel
                .prepare_step(world)
                .expect("one preparation per Clock tick")
        });
        if let Some(drives) = drives {
            arena.queue_drives(drives);
        }
        false
    }

    pub fn observe(&mut self, context: EventContext<'_>, arena: &mut ClockArena) -> bool {
        let EventContext {
            segments,
            surfaces,
            display,
            ..
        } = context;
        let world = arena.held_mut(OWNER).expect("Tanks holds the arena");
        let scale = self.duel.placement().scale;
        if self.simulates_duel() {
            self.damage
                .finish_step(world, &mut self.duel, surfaces)
                .expect("one completion per Clock tick");
            self.contact_times = self.duel.contact_times();
            for impact in self.duel.impacts() {
                // A parting shell's burst throws what the duel does not own.
                // One that bursts by where a tank's dirt is crawling home
                // first lets the dirt fall, to throw it with the rest.
                if self.result.is_some() {
                    if let Some(rebuild) = &mut self.rebuild
                        && rebuild.scatters(impact.point)
                    {
                        rebuild.drop_cells(world, Stage::Scattered);
                    }
                    self.survivors.shove(world, impact.point);
                    RadialImpulse {
                        center: impact.point,
                        radius: survivor::PUSH_REACH * scale,
                        speed: survivor::PUSH_SPEED * scale,
                    }
                    .apply(world, self.converted.iter().map(|grain| grain.body()));
                }
                if impact.collider.entity == digits::BODY {
                    self.face_hits += 1;
                    self.damage.knock_loose(
                        world,
                        self.layout,
                        segments,
                        surfaces,
                        impact.point,
                        impact.velocity,
                    );
                }
                knock_crows_from_impact(
                    world,
                    impact.point,
                    impact.velocity,
                    impact.collider.entity,
                    scale,
                );
                if knock_duck_from_impact(
                    world,
                    impact.point,
                    impact.velocity,
                    impact.collider.entity,
                    scale,
                ) {
                    self.duck_knocked = self.duck_knocked.saturating_add(1);
                }
                knock_spider_from_impact(
                    world,
                    impact.point,
                    impact.velocity,
                    impact.collider.entity,
                    scale,
                );
            }
        }
        if self.allows_face_breakup() {
            let threshold = RAM_IMPULSE * scale.powi(3);
            let mut rammed: std::collections::BTreeMap<(usize, i8, i8), (f32, Vec2)> =
                std::collections::BTreeMap::new();
            for contact in world.contact_events() {
                if contact.impulse_magnitude < threshold {
                    continue;
                }
                let (digit_part, other_collider, push_dir) =
                    if contact.collider_a.entity == digits::BODY {
                        (contact.collider_a.part, contact.collider_b, -contact.normal)
                    } else if contact.collider_b.entity == digits::BODY {
                        (contact.collider_b.part, contact.collider_a, contact.normal)
                    } else {
                        continue;
                    };
                let Some(other_body) = world.collider_body(other_collider) else {
                    continue;
                };
                if world.body_kind(other_body) != Some(BodyKind::Dynamic) {
                    continue;
                }
                let Some(cell) = self.digits.cell_at_part(digit_part) else {
                    continue;
                };
                let Some((slot, grid)) = cell.home else {
                    continue;
                };
                let key = (usize::from(slot), grid.y, grid.x);
                rammed
                    .entry(key)
                    .and_modify(|entry| {
                        if contact.impulse_magnitude > entry.0 {
                            *entry = (contact.impulse_magnitude, push_dir);
                        }
                    })
                    .or_insert((contact.impulse_magnitude, push_dir));
            }
            for ((slot, y, x), (_, push_dir)) in rammed {
                self.damage.knock_rammed(
                    world,
                    self.layout,
                    segments,
                    surfaces,
                    slot,
                    crate::GridCell { x, y },
                    push_dir,
                );
            }
        }
        self.damage.observe(world, self.layout);
        self.damage.advance(segments, surfaces);
        self.tick += 1;
        self.phase_tick += 1;
        match self.phase {
            EventPhase::Raising if self.phase_tick == RAISE_TICKS => {
                if let Some(ground) = self.ground {
                    world.set_body_kind(ground, BodyKind::Fixed, false);
                    world.set_velocity(ground, Vec2::ZERO, 0.0, false);
                }
                for (slot, (_, motion)) in self.spawn.into_iter().enumerate() {
                    let hull = Vec2::new(motion.position.x, self.beam_down_start(slot));
                    for &(body, offset) in &self.parts[slot] {
                        world.set_pose(body, hull + offset, motion.angle, false);
                        world.set_velocity(body, Vec2::ZERO, 0.0, false);
                    }
                }
                self.enter(EventPhase::BeamDown);
            }
            EventPhase::BeamDown if self.phase_tick == BEAM_DOWN_TICKS => {
                for &(body, _) in self.parts.iter().flatten() {
                    world.set_body_kind(body, BodyKind::Dynamic, true);
                    world.set_velocity(body, Vec2::ZERO, 0.0, true);
                }
                self.enter(EventPhase::Settling);
            }
            EventPhase::Settling => {
                let ready = self.duel.tanks(world).iter().all(|tank| {
                    tank.supported
                        && tank.health > 0.0
                        && libm::cosf(tank.motion.angle) > 0.7
                        && tank.motion.linear_velocity.length() < 0.6 * self.duel.placement().scale
                });
                if ready {
                    // Fire opens once the tanks hold range.
                    self.duel.set_driving(true);
                    self.enter(EventPhase::Fighting);
                } else if self.phase_tick == SETTLE_TICKS {
                    self.entry_failure = Some("Tanks could not settle on supported positions");
                    self.begin_withdrawal(world);
                }
            }
            EventPhase::Fighting => {
                // On Duck platform courses, a tank knocked off a ledge into a
                // pit retires once it falls below the room so the duel resolves.
                self.retire_fallen_tanks(world);
                // A sudden death runs on its own clock.
                let over = match &mut self.rebuild {
                    Some(rebuild) if rebuild.reopened => {
                        rebuild.sudden_death_ticks += 1;
                        rebuild.sudden_death_ticks == SUDDEN_DEATH_TICKS
                    }
                    _ => {
                        self.combat_ticks += 1;
                        self.open_fire(world);
                        self.combat_ticks == COMBAT_TICKS
                    }
                };
                if over
                    || self
                        .duel
                        .tanks(world)
                        .iter()
                        .filter(|tank| tank.health > 0.0)
                        .count()
                        <= 1
                {
                    self.duel.set_firing(false);
                    self.duel.set_driving(false);
                    self.enter(EventPhase::FinishingShots);
                    if self.duel.active_shells() == 0 {
                        self.resolve(world);
                    }
                }
            }
            EventPhase::FinishingShots => {
                self.retire_fallen_tanks(world);
                if self.duel.active_shells() == 0 {
                    self.resolve(world);
                }
            }
            EventPhase::BlowingUp => {
                let ending = self.phase_tick == BLOW_UP_TICKS;
                let winner = self.winner(world);
                // Were the wreck done now, the aftermath would end this long
                // from now at the latest.
                let deadline = self.tick + self.survivors.aftermath_ticks();
                self.survivors.observe(
                    world,
                    &mut self.duel,
                    self.layout,
                    self.tick,
                    winner,
                    deadline,
                );
                let whole =
                    self.wreck
                        .observe(world, self.layout, self.tick, ending, &mut self.converted);
                self.tend_rebuild(world, deadline);
                if !whole {
                    // A survivor still getting up, looking around, waving,
                    // running or surrendering has the aftermath to finish in,
                    // as does a parting shell still in the air.
                    if self.survivors.ready(self.tick) {
                        self.begin_beam_up(world);
                    } else {
                        self.enter(EventPhase::Aftermath);
                    }
                }
            }
            EventPhase::Aftermath => {
                let winner = self.winner(world);
                let longest = self.survivors.aftermath_ticks();
                let deadline = self.tick - self.phase_tick + longest;
                self.survivors.observe(
                    world,
                    &mut self.duel,
                    self.layout,
                    self.tick,
                    winner,
                    deadline,
                );
                self.tend_rebuild(world, deadline);
                // The beam comes down once the survivors are ready or out of
                // time, unless the fight has just reopened.
                if self.phase == EventPhase::Aftermath
                    && (self.survivors.ready(self.tick) || self.phase_tick >= longest)
                {
                    self.begin_beam_up(world);
                }
            }
            EventPhase::BeamUp if self.phase_tick == BEAM_UP_TICKS => self.begin_withdrawal(world),
            EventPhase::Withdrawing if self.phase_tick == WITHDRAW_TICKS => {
                debug_assert!(self.damage.whole(), "every cell is home");
                return true;
            }
            _ => (),
        }
        // A crumpled frame gives way now even if the last shell is still
        // flying. Its owner's shot still counts and can change the result.
        if self.phase == EventPhase::FinishingShots {
            let world = arena.held_mut(OWNER).expect("Tanks holds the arena");
            for (slot, tank) in self.duel.tanks(world).into_iter().enumerate() {
                if tank.present && tank.frame_integrity == 0.0 {
                    self.break_tank(world, slot, tank);
                }
            }
        }
        // Let a falling block bear down on the loose panels before it
        // flies home, as a cell a parting shell knocks loose lies a moment.
        // Always bring loose cells home during withdrawal, including after
        // failed settling where no fight result was recorded.
        if (self.result.is_some()
            && !self.wreck.fresh_crush(self.tick)
            && !self.survivors.shelling(self.tick, LIE_TICKS))
            || self.phase == EventPhase::Withdrawing
        {
            let world = arena.held_mut(OWNER).expect("Tanks holds the arena");
            self.damage
                .bring_home(world, self.layout, display, surfaces);
        }
        debug_assert!(self.tick <= MAX_TICKS);
        false
    }

    /// Opens fire once the tanks stand in range, or when the opening runs out
    /// with them still driving to it.
    fn open_fire(&mut self, world: &PhysicsWorld) {
        if self.fire_opened.is_some() {
            return;
        }
        let place = self.duel.placement();
        let [left, right] = self
            .duel
            .tanks(world)
            .map(|tank| place.point_from_world(tank.motion.position).x);
        if RANGE.holds((right - left).abs()) || self.combat_ticks >= OPENING_TICKS {
            self.duel.set_firing(true);
            self.fire_opened = Some(self.combat_ticks);
        }
    }

    fn retire_fallen_tanks(&mut self, world: &mut PhysicsWorld) {
        if self.ground.is_some() {
            return;
        }
        let fallen: Vec<(usize, TankState)> = self
            .duel
            .tanks(world)
            .into_iter()
            .enumerate()
            .filter(|(_, tank)| {
                tank.present
                    && tank.health > 0.0
                    && tank.motion.position.y < self.layout.bounds_min.y - 4.0
            })
            .collect();
        for (slot, tank) in fallen {
            self.break_tank(world, slot, tank);
        }
    }

    fn break_tank(&mut self, world: &mut PhysicsWorld, slot: usize, tank: TankState) {
        self.retired_tank_mass += world.body_mass(tank.body).unwrap_or(0.0);
        let gear = self
            .duel
            .running_gear(world, slot)
            .expect("a loser's running gear");
        self.duel
            .retire_tank(world, slot)
            .expect("post-step retirement");
        if tank.motion.position.y < self.layout.bounds_min.y
            || tank.motion.position.x.abs() > self.layout.bounds_max.x
        {
            return;
        }
        // An earlier crush may already own half the conversion IDs.
        // A rebuild takes those cells back before a second fight starts.
        let mut ids = self.duel.conversion_ids();
        ids.start += self
            .wreck
            .pieces
            .iter()
            .map(|p| p.cells() as u64)
            .sum::<u64>();
        let loser = wreck::Loser { slot, tank, gear };
        self.wreck.break_apart(world, loser, self.tick, &mut ids);
    }

    fn resolve(&mut self, world: &mut PhysicsWorld) {
        assert!(self.result.is_none() && self.duel.active_shells() == 0);
        let tanks = self.duel.tanks(world);
        let health = tanks.map(|tank| tank.health);
        let result = ResultKind::from_health(health);
        self.result = Some(result);
        self.final_health = Some(health);
        let winners = result.winners();
        let winner_in_view = self.winner(world).is_some();
        // A sudden death's loser blows up as any does, but no spaceling gets
        // out of it: a fight gives its loser one chance.
        let second = self
            .rebuild
            .as_ref()
            .is_some_and(|rebuild| rebuild.reopened);
        for (slot, tank) in tanks
            .into_iter()
            .enumerate()
            .filter(|(slot, _)| !winners[*slot])
        {
            if tank.present {
                self.break_tank(world, slot, tank);
            }
            if !second && self.wreck.pieces.iter().any(|p| p.slot == slot) {
                self.survivors
                    .eject(world, slot, &tank, winner_in_view, self.tick);
            }
        }
        if self.wreck.pieces.is_empty() {
            self.begin_beam_up(world);
        } else {
            self.enter(EventPhase::BlowingUp);
        }
    }

    // Once the last shell resolves, Rapier continues the physical aftermath,
    // and the duel steps again only while the winner's parting shell flies.
    // Its CPUs neither aim nor drive by then, so nothing changes the latched
    // result, and nothing makes bodies once the withdrawal has captured them.
    pub(crate) fn simulates_duel(&self) -> bool {
        self.phase != EventPhase::Withdrawing
            && (self.result.is_none() || self.duel.active_shells() > 0)
    }

    /// The winner, once the fight is over, while it stands in view: none
    /// after a draw or a fight without one.
    fn winner(&self, world: &PhysicsWorld) -> Option<survivor::Winner> {
        let slot = match self.result? {
            ResultKind::Left => 0,
            ResultKind::Right => 1,
            ResultKind::Draw | ResultKind::Neither => return None,
        };
        let tank = self.duel.tanks(world)[slot];
        let position = tank.motion.position;
        if !tank.present
            || position.y < self.layout.bounds_min.y
            || position.x.abs() > self.layout.bounds_max.x
        {
            return None;
        }
        let bounds = tank.bounds?;
        let gear = self.duel.running_gear(world, slot)?;
        Some(survivor::Winner {
            slot,
            hull: tank.motion,
            half: gear.hull_half_extents,
            bounds: [bounds.min, bounds.max],
            barrel: tank.barrel,
        })
    }

    /// Rebuilds a loser's tank from its dirt, once the survivors have moved
    /// at the event's tick, with the aftermath over by `deadline` at the
    /// latest. A spaceling that drew the rebuild goes to its tank's dirt once
    /// all of it lies there, if the tank has a place to stand. Once it
    /// stands beside the dirt, the dirt sets off home, if there is the time
    /// for it to get there and for the spaceling to climb in. Once the last
    /// cell is home, with the spaceling there to climb in, the tank is whole
    /// again, and once the spaceling is aboard, the fight reopens for its
    /// sudden death. A spaceling that gives up leaves the dirt where it
    /// lies, and one whose dirt the winner scatters waves for the rescue
    /// beam.
    fn tend_rebuild(&mut self, world: &mut PhysicsWorld, deadline: u64) {
        let tick = self.tick;
        let Some(index) = self.survivors.rebuilding() else {
            if let Some(rebuild) = &mut self.rebuild
                && rebuild.stage == Stage::Crawling
            {
                rebuild.drop_cells(world, Stage::Abandoned);
            }
            return;
        };
        let scale = self.duel.placement().scale;
        let survivor = &self.survivors.out[index];
        let (slot, phase, pile) = (survivor.slot, survivor.phase, survivor.pile);
        let spaceling = survivor
            .spaceling
            .as_ref()
            .map(|spaceling| spaceling.body().entity);
        let fired = survivor
            .shot
            .as_ref()
            .is_some_and(|shot| shot.fired.is_some());
        let Some(rebuild) = &mut self.rebuild else {
            match (phase, pile, spaceling) {
                // It waits until every piece of its tank has turned to dirt.
                (survivor::Phase::LookingAround, None, Some(spaceling))
                    if !self.wreck.pieces.iter().any(|piece| piece.slot == slot) =>
                {
                    let from = self.survivors.out[index].position.x;
                    let radius = survivor::spec(scale).radius;
                    let cells = self
                        .wreck
                        .all_dirt(slot)
                        .then(|| rebuild::pile(world, &self.wreck.shares, &self.converted, slot))
                        .flatten();
                    let plan = cells.as_ref().and_then(|cells| {
                        let hull = rebuild::place(world, self.layout, scale, cells, spaceling)?;
                        Some((
                            hull,
                            rebuild::stand(world, scale, hull, from, cells, radius),
                        ))
                    });
                    match (cells, plan) {
                        (_, Some(plan)) => self
                            .survivors
                            .send_to_pile(world, index, plan, tick, deadline),
                        (None, _) => {
                            self.survivors
                                .give_up(index, survivor::Fallback::DirtLost, tick)
                        }
                        (Some(_), None) => {
                            self.survivors
                                .give_up(index, survivor::Fallback::NoWay, tick)
                        }
                    }
                }
                (survivor::Phase::Rebuilding, Some(pile), _) => {
                    match rebuild::pile(world, &self.wreck.shares, &self.converted, slot) {
                        Some(cells)
                            if tick + rebuild::REBUILD_TICKS + survivor::BOARD_TICKS
                                <= deadline =>
                        {
                            let first = self.result.expect("the fight's first result");
                            let rebuild =
                                rebuild::Rebuild::begin(slot, pile.hull, cells, first, scale, tick);
                            self.survivors.crawling(index, rebuild.done());
                            self.rebuild = Some(rebuild);
                        }
                        Some(_) => {
                            self.survivors
                                .give_up(index, survivor::Fallback::OutOfTime, tick);
                        }
                        None => self
                            .survivors
                            .give_up(index, survivor::Fallback::DirtLost, tick),
                    }
                }
                _ => (),
            }
            return;
        };
        rebuild.fired |= fired;
        match rebuild.stage {
            Stage::Crawling
                if tick >= rebuild.done()
                    && phase == survivor::Phase::Rebuilding
                    && tick + survivor::BOARD_TICKS <= deadline =>
            {
                rebuild.build(
                    world,
                    &mut self.duel,
                    &mut self.converted,
                    &mut self.wreck,
                    tick,
                );
                let tank = self.duel.tanks(world)[slot].body;
                let half = self
                    .duel
                    .running_gear(world, slot)
                    .expect("a rebuilt tank's running gear")
                    .hull_half_extents;
                self.survivors.board(world, index, tank, half, tick);
            }
            Stage::Scattered => {
                self.survivors
                    .give_up(index, survivor::Fallback::Scattered, tick);
            }
            Stage::Rebuilt if phase == survivor::Phase::Aboard && !rebuild.reopened => {
                rebuild.reopened = true;
                self.result = None;
                self.final_health = None;
                self.duel.set_driving(true);
                self.duel.set_firing(true);
                self.enter(EventPhase::Fighting);
            }
            _ => (),
        }
    }

    fn begin_beam_up(&mut self, world: &mut PhysicsWorld) {
        debug_assert!(self.wreck.pieces.is_empty(), "every piece is dirt");
        // Dirt still crawling home falls where it is.
        if let Some(rebuild) = &mut self.rebuild
            && rebuild.stage == Stage::Crawling
        {
            rebuild.drop_cells(world, Stage::Abandoned);
        }
        self.departure.clear();
        let winners = self.result.expect("result settled").winners();
        for (slot, tank) in self.duel.tanks(world).into_iter().enumerate() {
            if winners[slot] && tank.present {
                for body in self.duel.tank_bodies(slot) {
                    if let Some(motion) = world.motion(body) {
                        world.set_body_kind(body, BodyKind::KinematicPosition, true);
                        self.departure.push((body, motion));
                    }
                }
            }
        }
        // A stowaway on the winner's roof, or a spaceling its beam has taken,
        // goes up with the winner, and the other survivors' beams come down
        // as the winner's lifts it.
        let riders = self.survivors.riders(world, self.tick);
        self.departure.extend(riders);
        let scale = self.duel.placement().scale;
        let margin = BEAM_FACE_MARGIN * scale;
        let default_bottom = digits::bottom(self.layout);
        self.beam_up_rise = self
            .departure
            .iter()
            .filter_map(|(body, _)| world.body_solid_bounds(*body))
            .map(|(min, max)| {
                let ceiling =
                    self.digits
                        .ceiling_over(min.x - margin, max.x + margin, default_bottom)
                        - margin;
                (ceiling - max.y).max(0.0)
            })
            .fold(BEAM_UP_RISE * scale, f32::min);
        let winner = self.winner(world);
        let rescued = self.survivors.begin_rescue(world, self.tick, winner);
        if self.departure.is_empty() && !rescued {
            self.begin_withdrawal(world);
        } else {
            self.enter(EventPhase::BeamUp);
        }
    }

    fn begin_withdrawal(&mut self, world: &mut PhysicsWorld) {
        self.duel.set_driving(false);
        self.duel.set_firing(false);
        for slot in 0..2 {
            self.duel
                .retire_tank(world, slot)
                .expect("post-step retirement");
        }
        // The fight, wreck and beams are over; release the solid face before
        // the stranded spaceling launches up to claim a digit perch.
        self.digits.release(world);
        // The survivors have gone up their beams, but for one no beam came
        // for, which the hills leave behind. Their empty pods go with the
        // hills.
        let fall = -world.gravity().y;
        self.strand = self.survivors.strand(world, fall, self.seed);
        let pods = self.survivors.withdraw(world);
        self.departure = self
            .duel
            .body_ids()
            .chain(self.converted.iter().map(|g| g.body()))
            .chain(pods)
            .filter_map(|body| world.motion(body).map(|motion| (body, motion)))
            .collect();
        let highest = self
            .departure
            .iter()
            .filter_map(|(body, _)| world.body_solid_bounds(*body).map(|(_, max)| max.y))
            .fold(self.layout.floor_y, f32::max);
        self.withdrawal = highest - self.layout.bounds_min.y + 4.0 * self.duel.placement().scale;
        for &(body, _) in &self.departure {
            world.set_body_kind(body, BodyKind::KinematicPosition, true);
        }
        self.enter(EventPhase::Withdrawing);
    }

    pub fn release(
        &mut self,
        player: Option<&mut crate::events::duck::DuckEvent>,
        arena: &mut ClockArena,
    ) {
        if let Some(world) = arena.held_mut(OWNER) {
            self.digits.release(world);
            self.damage.release(world);
            self.wreck.release(world);
            self.survivors.release(world);
            self.duel.retire(world);
        }
        self.converted.clear();
        if self.ground.is_none() {
            crate::events::duck::end_lease(player, arena, ClockEventKind::Tanks);
        } else {
            arena.release(OWNER);
            if let Some(duck) = player
                && duck.terrain.uses_tanks_terrain()
            {
                duck.leave_tanks_terrain(arena);
            }
        }
    }

    /// Joins a player Duck directly onto Tanks' live raised hills (when Tanks
    /// owns its own terrain). When Tanks leased a Duck course, `rejoin_arena`
    /// handles the vacant course instead.
    pub(crate) fn join_player(
        &self,
        arena: &ClockArena,
        layout: Layout,
        seed: u64,
        session: u64,
        seat: u8,
    ) -> Option<Box<crate::events::duck::DuckEvent>> {
        if self.ground.is_none() {
            return None;
        }
        let world = arena.world()?;
        let door_y = self.door_heights(world);
        Some(Box::new(crate::events::duck::DuckEvent::new_tanks_player(
            layout, seed, session, seat, door_y,
        )))
    }

    /// Exact live hill surface height at world `x` from Tanks' terrain grid
    /// (immune to tanks, ducks, debris, or flaps passing over `x`).
    pub(crate) fn hill_surface_y(&self, world: &PhysicsWorld, x: f32) -> f32 {
        let floor_y = self.layout.floor_y;
        let Some(ground) = self.ground else {
            return floor_y;
        };
        let Some(field) = self.duel.terrain().first() else {
            return floor_y;
        };
        let Some(pose) = world.motion(ground) else {
            return floor_y;
        };
        let cell_size = field.terrain.cell_size();
        let width = field.terrain.width() as i32;
        let height = field.terrain.height() as i32;
        let local_x = x - pose.position.x;
        let cx = ((local_x / cell_size) + width as f32 * 0.5).floor() as i32;
        if !(0..width).contains(&cx) {
            return floor_y;
        }
        let top_y = (0..height).rev().find_map(|cy| {
            let coord = CellCoord::new(cx, cy);
            field.terrain.cell(coord).and_then(|c| {
                (c.material != MaterialId::VOID)
                    .then(|| pose.position.y + field.terrain.cell_center(coord).y + 0.5 * cell_size)
            })
        });
        top_y.unwrap_or(floor_y).max(floor_y)
    }

    /// Live `[left_door_y, right_door_y]` doorway floor heights anchored to
    /// the hill tops at the room's inner frame edges, clamped below the digits.
    pub(crate) fn door_heights(&self, world: &PhysicsWorld) -> [f32; 2] {
        let max_door_y = (digits::bottom(self.layout) - 6.5).max(self.layout.floor_y);
        let left_x = self.layout.bounds_min.x + self.layout.frame_width + 1.0;
        let right_x = self.layout.bounds_max.x - self.layout.frame_width - 1.0;
        [
            self.hill_surface_y(world, left_x)
                .clamp(self.layout.floor_y, max_door_y),
            self.hill_surface_y(world, right_x)
                .clamp(self.layout.floor_y, max_door_y),
        ]
    }

    /// The surfaces of the digits the shells have damaged, and of the cells
    /// they knocked loose.
    pub fn surfaces(&self, layout: Layout, out: &mut Vec<(SurfaceId, SurfacePose)>) {
        // A resize ends the event, so the face never moves under it.
        debug_assert_eq!(layout.pitch, self.layout.pitch);
        self.damage.surfaces(self.layout, out);
    }

    /// Gives the face back the digits the event still holds.
    pub fn release_surfaces(&mut self, surfaces: &mut SurfaceLedger) {
        self.damage.release_surfaces(surfaces);
    }

    /// The digit cells the event draws for the face, as (middle, side,
    /// angle).
    pub fn face_cells(&self) -> Vec<(Vec2, f32, f32)> {
        self.damage.cells(self.layout)
    }

    /// Live terrain entity IDs that the Spider may hold as `Hold::Floor`.
    /// Empty while withdrawing so the Spider releases the sinking hills and
    /// lands cleanly on `ARENA_FLOOR` instead of being dragged downward.
    pub(crate) fn terrain_ids(&self) -> Vec<PhysicsId> {
        if self.phase == EventPhase::Withdrawing {
            return Vec::new();
        }
        self.duel.terrain().iter().map(|f| f.id).collect()
    }

    /// Live world-space hull centers of both tanks, if present in view.
    pub(crate) fn tank_positions(&self, world: &PhysicsWorld) -> [Option<Vec2>; 2] {
        self.duel
            .tanks(world)
            .map(|tank| tank.present.then_some(tank.motion.position))
    }

    pub(crate) fn standing_cells(
        &self,
    ) -> [Option<crate::fonts::CellMask>; crate::DIGIT_SLOT_COUNT] {
        self.damage.standing()
    }

    pub(crate) fn damaged_digit_counts(&self) -> [u32; crate::DIGIT_SLOT_COUNT] {
        std::array::from_fn(|slot| self.damage.loose_cells(slot).0.count_ones())
    }

    pub(crate) fn sync_crow_perches(
        &mut self,
        arena: &mut ClockArena,
        perches: &[Option<crate::crow::Perch>; crate::crow::PERCH_COLUMNS],
        crows: &[Option<Vec2>; crate::crow::MAX_CROWS],
    ) {
        if let Some(world) = arena.held_mut(OWNER) {
            self.digits
                .apply_crow_perches(world, self.layout, perches, crows);
        }
    }

    pub(crate) fn clear_crow_perches(&mut self, arena: &mut ClockArena) {
        if let Some(world) = arena.held_mut(OWNER) {
            self.digits.clear_crow_perches(world);
        }
    }

    /// Walkable ground/hill height at world `x` for ground-actor navigation
    /// targets (`clock.duck` and `clock.tank:*`), immune to actors standing
    /// over `x` so director `floor(x)` leases never lose their target on
    /// arrival or sustained dwell.
    pub(crate) fn navigation_ground_y_at(&self, world: &PhysicsWorld, x: f32) -> Option<f32> {
        let min_x = self.layout.bounds_min.x + self.layout.frame_width;
        let max_x = self.layout.bounds_max.x - self.layout.frame_width;
        if !(min_x..=max_x).contains(&x) {
            return None;
        }
        if self.ground.is_some() {
            Some(self.hill_surface_y(world, x))
        } else {
            None
        }
    }

    /// Live terrain/floor surface height at world `x` during a Tanks duel, or
    /// `None` if `x` is outside the room, blocked by a tank, or leaves too
    /// little headroom under the digits for a crow to stand.
    pub(crate) fn surface_y_at(&self, world: &PhysicsWorld, x: f32) -> Option<f32> {
        self.surface_y_at_excluding(world, x, 0)
    }

    /// Live terrain/floor surface height at world `x` for Spider `perch
    /// floor(x)` queries: applies the same tank/headroom checks as
    /// [`Self::surface_y_at`] while filtering out `SPIDER_BODY` so the Spider
    /// never obstructs its own downward raycast.
    pub(crate) fn spider_surface_y_at(&self, world: &PhysicsWorld, x: f32) -> Option<f32> {
        self.surface_y_at_excluding(world, x, crate::arena::SPIDER_BODY)
    }

    fn surface_y_at_excluding(
        &self,
        world: &PhysicsWorld,
        x: f32,
        extra_exclude: u32,
    ) -> Option<f32> {
        let min_x = self.layout.bounds_min.x + self.layout.frame_width + self.layout.pitch * 0.5;
        let max_x = self.layout.bounds_max.x - self.layout.frame_width - self.layout.pitch * 0.5;
        if !(min_x..=max_x).contains(&x) {
            return None;
        }
        let top = digits::bottom(self.layout) - 0.1;
        let bottom = self.layout.floor_y - 0.5;
        if top <= bottom {
            return None;
        }
        let hit = world.cast_ray(
            Vec2::new(x, top),
            -Vec2::Y,
            engine_rapier::world::RayCastOptions {
                max_distance: top - bottom,
                collision_groups: CollisionGroups::new(
                    u32::MAX,
                    !(crate::arena::BIRDS
                        | 1
                        | extra_exclude
                        | scenario_scorched_earth::host::SHELL
                        | scenario_scorched_earth::host::SCENERY),
                ),
                exclude_entity: Some(digits::BODY),
                ..Default::default()
            },
        )?;
        let on_ground = self
            .ground
            .is_some_and(|ground| hit.collider.entity == ground.entity)
            || canonical::ARENA_FLOOR.contains(&hit.collider.entity.value())
            || canonical::COURSE.contains(&hit.collider.entity.value())
            || canonical::HURDLES.contains(&hit.collider.entity.value());
        let headroom = self.layout.pitch * 0.9;
        (on_ground && hit.distance >= headroom).then_some(hit.point.y)
    }

    pub fn cracks(&self) -> impl Iterator<Item = (Vec2, Vec2, f32)> + '_ {
        self.damage.cracks()
    }

    /// What the duel's contact charges took this tick.
    pub fn contact_times(&self) -> ContactTimes {
        self.contact_times
    }

    pub fn diagnostics(&self, arena: &ClockArena) -> ClockTanksState {
        let world = arena.held(OWNER).expect("Tanks holds the arena");
        let tanks = self.duel.tanks(world);

        ClockTanksState {
            seed: self.seed,
            tick: self.tick,
            combat_ticks: self.combat_ticks,
            scale_milli: (self.duel.placement().scale * 1000.0).round() as u32,
            health_milli: self
                .final_health
                .unwrap_or(tanks.map(|t| t.health))
                .map(|v| (v * 1000.0).round() as u32),
            present: tanks.map(|t| t.present),
            supported: tanks.map(|t| t.supported),
            positions_milli: tanks.map(|t| {
                [t.motion.position.x, t.motion.position.y].map(|v| (v * 1000.0).round() as i32)
            }),
            tank_ids: tanks.map(|t| t.body.entity.value()),
            terrain_ids: self.duel.terrain().iter().map(|f| f.id.value()).collect(),
            bodies: (self.duel.body_ids().count()
                + self.converted.len()
                + self.wreck.pieces.len()
                + self.survivors.bodies()) as u32,
            terrain_cells: self
                .duel
                .terrain()
                .iter()
                .map(|field| {
                    field
                        .terrain
                        .cells()
                        .iter()
                        .filter(|cell| cell.material != MaterialId::VOID)
                        .count() as u64
                })
                .sum(),
            loose_cells: self.duel.grains().count() as u32,
            shells: self.duel.active_shells() as u32,
            shots: self.duel.shots(),
            tank_shots: tanks.map(|t| t.shots),
            result: self.result.map(|r| r.label().into()),
            converted_cells: self.converted.len() as u32,
            pieces: self.wreck.pieces.len() as u32,
            retired_tank_mass_milli: (self.retired_tank_mass * 1000.0).round() as u32,
            conversion_area_milli: (1000.0
                * self.converted.len() as f32
                * (0.5 * self.duel.placement().scale).powi(2))
            .round() as u32,
            entry_failure: self.entry_failure.map(str::to_owned),
            cpu: self.cpu.map(str::to_owned),
            dodging: self.duel.dodging(),
            face_hits: self.face_hits,
            knocked_loose: self.damage.knocked_loose(),
            ejections: self.survivors.rolls,
            survivors: [0, 1].map(|slot| self.survivors.state(slot)),
            rebuild: self.rebuild.as_ref().map(rebuild::Rebuild::state),
        }
    }
}

/// How fast a direct cannon shell hit knocks a tough crow tumbling across the
/// Clock, in the duel's units.
const CROW_DIRECT_KNOCK_SPEED: f32 = 24.0;
/// How far a shell burst's gust reaches to shove and startle nearby crows,
/// matching the spaceling shove radius.
const CROW_BLAST_REACH: f32 = 10.0;
/// Peak gust speed at the center of a shell burst on nearby crows.
const CROW_BLAST_SPEED: f32 = 22.0;

/// Knocks live crows (scripted, C3, or player Joust) when a tank shell strikes
/// one directly or bursts nearby. Crows are tough and invulnerable, so a hit
/// sends them tumbling across the stage before their wings catch air again.
fn knock_crows_from_impact(
    world: &mut PhysicsWorld,
    point: Vec2,
    shell_velocity: Vec2,
    hit_entity: PhysicsId,
    scale: f32,
) {
    let direct_hit = canonical::CROW.contains(&hit_entity.value());
    let mut nearby = Vec::new();
    for entity in canonical::CROW.clone() {
        let body = BodyId::new(PhysicsId::new(entity), BodyRole::PRIMARY);
        if world.motion(body).is_none() {
            continue;
        }
        if direct_hit && body.entity == hit_entity {
            let along = if shell_velocity.length_squared() > 1e-6 {
                shell_velocity.normalized()
            } else {
                Vec2::X
            };
            // Carry most of the shell's momentum with an upward pop so perched
            // crows lift cleanly off their digit instead of grinding into it.
            let dir = Vec2::new(along.x * 0.85, along.y.max(0.0) * 0.45 + 0.55).normalized();
            world.apply_velocity_delta(body, dir * (CROW_DIRECT_KNOCK_SPEED * scale), true);
        } else {
            nearby.push(body);
        }
    }
    if !nearby.is_empty() {
        RadialImpulse {
            center: point,
            radius: CROW_BLAST_REACH * scale,
            speed: CROW_BLAST_SPEED * scale,
        }
        .apply(world, nearby);
    }
}

/// Direct cannon shell knockback on a tough Clock Duck, in the duel's units.
const DUCK_DIRECT_KNOCK_SPEED: f32 = 22.0;
/// Reach and peak gust speed of a nearby shell blast on a Clock Duck.
const DUCK_BLAST_REACH: f32 = 10.0;
const DUCK_BLAST_SPEED: f32 = 18.0;

/// Knocks a live Duck (scripted, C3, or player) when a tank shell hits it
/// directly or bursts nearby. Ducks are tough and invulnerable, so a shell
/// sends them tumbling across the hills or platforms before they land again.
/// Returns true if the Duck received an impulse this tick.
fn knock_duck_from_impact(
    world: &mut PhysicsWorld,
    point: Vec2,
    shell_velocity: Vec2,
    hit_entity: PhysicsId,
    scale: f32,
) -> bool {
    let duck_entity = PhysicsId::new(canonical::DUCK.start);
    let body = BodyId::new(duck_entity, BodyRole::PRIMARY);
    let Some(motion) = world.motion(body) else {
        return false;
    };
    if hit_entity == duck_entity {
        let along = if shell_velocity.length_squared() > 1e-6 {
            shell_velocity.normalized()
        } else {
            Vec2::X
        };
        let dir = Vec2::new(along.x * 0.80, along.y.max(0.0) * 0.40 + 0.60).normalized();
        world.apply_velocity_delta(body, dir * (DUCK_DIRECT_KNOCK_SPEED * scale), true);
        return true;
    }
    let reach = DUCK_BLAST_REACH * scale;
    let delta = motion.position - point;
    let dist = delta.length();
    if dist < reach {
        let falloff = 1.0 - dist / reach;
        let away = if dist > 1e-4 { delta / dist } else { Vec2::Y };
        let dir = Vec2::new(away.x * 0.75, away.y.max(0.0) * 0.45 + 0.55).normalized();
        world.apply_velocity_delta(body, dir * (DUCK_BLAST_SPEED * scale * falloff), true);
        return true;
    }
    false
}

/// Direct cannon shell knockback on a tough Clock Spider, in the duel's units.
const SPIDER_DIRECT_KNOCK_SPEED: f32 = 24.0;
/// Reach and peak gust speed of a nearby shell blast on a Clock Spider.
const SPIDER_BLAST_REACH: f32 = 10.0;
const SPIDER_BLAST_SPEED: f32 = 20.0;

/// Knocks a live Clock Spider when a tank shell hits it directly or bursts
/// nearby. The Spider is tough and invulnerable, so a shell pops it off its
/// leg grip or whips it on its silk before it recovers.
fn knock_spider_from_impact(
    world: &mut PhysicsWorld,
    point: Vec2,
    shell_velocity: Vec2,
    hit_entity: PhysicsId,
    scale: f32,
) -> bool {
    let Some(body) = world
        .body_ids()
        .find(|body| canonical::SPIDER.contains(&body.entity.value()))
    else {
        return false;
    };
    let Some(motion) = world.motion(body) else {
        return false;
    };
    if hit_entity == body.entity {
        let along = if shell_velocity.length_squared() > 1e-6 {
            shell_velocity.normalized()
        } else {
            Vec2::X
        };
        let dir = Vec2::new(along.x * 0.80, along.y.max(0.0) * 0.40 + 0.60).normalized();
        world.apply_velocity_delta(body, dir * (SPIDER_DIRECT_KNOCK_SPEED * scale), true);
        return true;
    }
    let reach = SPIDER_BLAST_REACH * scale;
    let delta = motion.position - point;
    let dist = delta.length();
    if dist < reach {
        let falloff = 1.0 - dist / reach;
        let away = if dist > 1e-4 { delta / dist } else { Vec2::Y };
        // Preserve downward blast vectors (e.g. a burst above an underside-
        // gripping Spider) while still giving floor/side blasts a modest lift.
        let dir = if away.y < -0.15 {
            away
        } else {
            Vec2::new(away.x * 0.75, away.y.max(0.0) * 0.45 + 0.55).normalized()
        };
        world.apply_velocity_delta(body, dir * (SPIDER_BLAST_SPEED * scale * falloff), true);
        return true;
    }
    false
}

#[cfg(test)]
mod tests;
