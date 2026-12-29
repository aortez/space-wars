//! Physically honest battlefield salvage and plasma torch-cutting for Spacewars
//! Planetary Start (`Settings -> Start: Planetary`).
//!
//! Closes the combat-to-surface-economy loop without violating One World Scale
//! or mass conservation:
//!
//! - **Spent Stage-1 `HeavyBooster` (`135 kg`):** Too heavy to lift whole
//!   (`135 kg × 18 m/s² = 2.43 kN > 2.2 kN` suit grip limit). Holding `J / RB`
//!   grounded and steady beside a spent/crashed booster for [`TORCH_CUT_SECONDS`]
//!   (`1.5 s`, draining suit energy at [`TORCH_CUT_DRAIN_PER_SEC`]) cuts it into
//!   exact conserved mass: one `75.0 kg` grippable alloy ingot plus one `60.0 kg`
//!   charred nozzle scrap remnant.
//! - **Shattered `DefenseTurret` / `FoundryCanopy` (`72 kg`):** Burst into four
//!   `4.5 kg` spall shards (`18 kg`) plus a persistent `54.0 kg` scorched armor
//!   wreck (`TurretHull` / `CanopyHull`). Torch-cutting produces one `45.0 kg`
//!   salvage alloy plate plus a `9.0 kg` charred scrap remnant (`45 + 9 = 54 kg`).
//!   A single `45 kg` plate smelts `+25` base minerals, a `HeavyTank`, or a
//!   `StarshipCore`; two `45 kg` plates staged together (`90 kg >= 72 kg`) smelt
//!   any full `72 kg` defense or gantry part.
//! - **Destroyed Spacewars `Tank` / downed `Ship` near a planet:** Drops a
//!   friction-settled `150.0 kg` structural hull wreck (`TankHull` / `ShipHull`,
//!   subtracted honestly from breakup fragment mass). Two `1.5 s` torch cuts
//!   harvest two `75.0 kg` alloy ingots (`75 + 75 = 150 kg`).

use std::collections::BTreeMap;

use super::foundry::{FOUNDRY_INDUCTION_DRAIN_PER_SEC, FOUNDRY_MIN_SUIT_ENERGY};
use super::heavy_launch::ORE_BOULDER_HALF;
use super::*;
use engine_rapier::{
    thruster::ThrusterSpec,
    tree::{DRAG, LooseWood},
    world::{BodyId, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId, PhysicsWorld},
};

/// Non-colliding `PhysicsId` range reserved for battlefield salvage wrecks,
/// cut alloy ingots, and charred scrap remnants (`46_000+`).
const SALVAGE_ID_BASE: u64 = 46_000;

/// Hold time (`J / RB`) to plasma-cut one salvage alloy ingot out of a wreck
/// or spent `HeavyBooster` (matches `FOUNDRY_SMELT_SECONDS` and Clock).
pub const TORCH_CUT_SECONDS: f32 = 1.5;
/// Real suit energy draw per second while cutting metal with the plasma torch.
pub const TORCH_CUT_DRAIN_PER_SEC: f32 = FOUNDRY_INDUCTION_DRAIN_PER_SEC;
/// Minimum suit energy required to strike and sustain the cutting torch arc.
pub const TORCH_MIN_SUIT_ENERGY: f32 = FOUNDRY_MIN_SUIT_ENERGY;
/// Maximum pilot-to-target center distance for grounded plasma torch-cutting.
pub const TORCH_REACH_RANGE: f32 = 1.75;
/// Maximum speed (m/s) of a wreck relative to the planet surface to be safely
/// torch-cut on foot.
const TORCH_MAX_TARGET_SPEED: f32 = 0.55;

/// Full-size salvaged alloy billet mass in tonnes (`75.0 kg`, matches mined
/// `ORE` boulders and Clock `SALVAGED_INGOT`).
pub const SALVAGE_INGOT_MASS: f32 = 0.075;
/// Half-extents (`0.42 m × 0.42 m`) of a `75.0 kg` salvaged alloy ingot.
pub const SALVAGE_INGOT_HALF: Vec2 = Vec2::splat(ORE_BOULDER_HALF);

/// Salvaged armor plate mass in tonnes (`45.0 kg`, matches `TankSpec::HEAVY.dry_mass`).
pub const SALVAGE_PLATE_MASS: f32 = 0.045;
/// Half-extents (`0.42 m × 0.32 m`) of a `45.0 kg` salvaged armor plate.
pub const SALVAGE_PLATE_HALF: Vec2 = Vec2::new(ORE_BOULDER_HALF, 0.16);

/// Charred `HeavyBooster` nozzle remnant mass (`135 - 75 = 60.0 kg`).
pub const BOOSTER_SCRAP_MASS: f32 = ThrusterSpec::HEAVY.mass - SALVAGE_INGOT_MASS;
pub const BOOSTER_SCRAP_HALF: Vec2 = Vec2::new(0.24, 0.20);

/// Scorched armor wreck mass dropped by a shattered `72 kg` `DefenseTurret` or
/// `FoundryCanopy` (paired with `4 × 4.5 kg = 18 kg` flying spall shards).
pub const DEFENSE_WRECK_MASS: f32 = 0.054;
/// Spall shard mass per fragment (`4 × 4.5 kg + 54 kg wreck = 72 kg` exact).
pub const DEFENSE_SPALL_SHARD_MASS: f32 = 0.0045;
/// Charred armor scrap left after cutting a `45 kg` plate from a `54 kg` wreck.
pub const DEFENSE_SCRAP_MASS: f32 = DEFENSE_WRECK_MASS - SALVAGE_PLATE_MASS;
pub const DEFENSE_SCRAP_HALF: Vec2 = Vec2::new(0.16, 0.10);

/// Heavy hull wreck mass (`150.0 kg`, two `75.0 kg` alloy cuts) dropped by a
/// destroyed Spacewars `Tank` or low-altitude downed `Ship` in Planetary Start.
pub const HEAVY_WRECK_MASS: f32 = 0.150;
/// Maximum altitude above a planet surface within which a downed Spacewars
/// `Ship` drops a salvageable `ShipHull` wreck onto the battlefield below.
pub const SHIP_WRECK_MAX_ALTITUDE: f32 = 55.0;

const MAX_LIVE_WRECKS: usize = 16;
const MAX_LIVE_SALVAGE_INGOTS: usize = 24;
const MAX_LIVE_SALVAGE_SCRAP: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WreckKind {
    /// Shattered `DefenseTurret` hull (`54 kg` -> `45 kg` plate + `9 kg` scrap).
    TurretHull,
    /// Shattered `FoundryCanopy` slab (`54 kg` -> `45 kg` plate + `9 kg` scrap).
    CanopyHull,
    /// Destroyed Spacewars `Tank` hull (`150 kg` -> `2 × 75 kg` alloy ingots).
    TankHull,
    /// Downed Spacewars `Ship` hull (`150 kg` -> `2 × 75 kg` alloy ingots).
    ShipHull,
}

impl WreckKind {
    pub const fn initial_mass(self) -> f32 {
        match self {
            Self::TurretHull | Self::CanopyHull => DEFENSE_WRECK_MASS,
            Self::TankHull | Self::ShipHull => HEAVY_WRECK_MASS,
        }
    }

    pub const fn initial_cuts(self) -> u8 {
        match self {
            Self::TurretHull | Self::CanopyHull => 1,
            Self::TankHull | Self::ShipHull => 2,
        }
    }

    pub const fn cut_yield_mass(self) -> f32 {
        match self {
            Self::TurretHull | Self::CanopyHull => SALVAGE_PLATE_MASS,
            Self::TankHull | Self::ShipHull => SALVAGE_INGOT_MASS,
        }
    }

    pub const fn half_extents(self, cuts_remaining: u8) -> Vec2 {
        match (self, cuts_remaining) {
            (Self::TurretHull, _) => Vec2::new(0.32, 0.22),
            (Self::CanopyHull, _) => Vec2::new(0.46, 0.12),
            (Self::TankHull, 2..) => Vec2::new(0.48, 0.22),
            (Self::ShipHull, 2..) => Vec2::new(0.52, 0.20),
            (Self::TankHull | Self::ShipHull, _) => Vec2::new(0.32, 0.19),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::TurretHull => "turret wreck",
            Self::CanopyHull => "canopy wreck",
            Self::TankHull => "tank wreck",
            Self::ShipHull => "ship wreck",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SalvageTargetKind {
    SpentBooster,
    Wreck(WreckKind),
}

impl SalvageTargetKind {
    pub const fn yield_mass(self) -> f32 {
        match self {
            Self::SpentBooster => SALVAGE_INGOT_MASS,
            Self::Wreck(kind) => kind.cut_yield_mass(),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::SpentBooster => "spent booster",
            Self::Wreck(kind) => kind.label(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BattlefieldWreck {
    pub(crate) piece: LooseWood,
    pub(crate) kind: WreckKind,
    pub(crate) mass: f32,
    pub(crate) cuts_remaining: u8,
    pub(crate) color: Color,
    pub(crate) planet: usize,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SalvageIngot {
    pub(crate) piece: LooseWood,
    pub(crate) mass: f32,
    pub(crate) source: SalvageTargetKind,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SalvageScrap {
    pub(crate) piece: LooseWood,
    pub(crate) mass: f32,
    pub(crate) from_booster: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ActiveTorchCut {
    pub(crate) target: PhysicsId,
    pub(crate) kind: SalvageTargetKind,
    pub(crate) elapsed: f32,
    pub(crate) seam: Vec2,
    pub(crate) hand: Vec2,
}

/// Read-only status of a pilot's plasma cutting torch and nearby salvageable
/// battlefield metal for HUD prompts, world rendering, and autonomous bots.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SalvageObservation {
    pub cutting: bool,
    pub ready_to_cut: bool,
    pub progress: f32,
    pub target_kind: SalvageTargetKind,
    pub target_position: Vec2,
    pub yield_mass: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seam: Option<Vec2>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<Vec2>,
    pub low_energy: bool,
}

/// Read-only world snapshot of one live battlefield wreck.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WreckObservation {
    pub id: u64,
    pub kind: WreckKind,
    pub position: Vec2,
    pub angle: f32,
    pub mass: f32,
    pub cuts_remaining: u8,
    pub planet: usize,
}

/// Read-only world snapshot of one live grippable salvaged alloy ingot/plate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SalvageIngotObservation {
    pub id: u64,
    pub position: Vec2,
    pub angle: f32,
    pub mass: f32,
    pub source: SalvageTargetKind,
}

/// Read-only world snapshot of one live charred scrap remnant.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SalvageScrapObservation {
    pub id: u64,
    pub position: Vec2,
    pub angle: f32,
    pub mass: f32,
    pub from_booster: bool,
}

/// Shared terrain-scoped registry of live battlefield wrecks, salvaged alloy
/// ingots, and charred scrap remnants.
#[derive(Debug, Clone, Default)]
pub(crate) struct SalvageState {
    next_id: u64,
    pub(crate) wrecks: BTreeMap<PhysicsId, BattlefieldWreck>,
    pub(crate) ingots: BTreeMap<PhysicsId, SalvageIngot>,
    pub(crate) scrap: BTreeMap<PhysicsId, SalvageScrap>,
    pub(crate) total_cuts_completed: u32,
}

impl SalvageState {
    pub(crate) fn allocate_id(&mut self) -> PhysicsId {
        let id = PhysicsId::new(SALVAGE_ID_BASE + self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub(crate) fn contains_wreck(&self, entity: PhysicsId) -> bool {
        self.wrecks.contains_key(&entity)
    }

    pub(crate) fn remove_entity(&mut self, entity: PhysicsId) {
        self.wrecks.remove(&entity);
        self.ingots.remove(&entity);
        self.scrap.remove(&entity);
    }
}

/// Insert a dynamic salvage cuboid into `physics.world` and `terrain.wood`
/// (giving automatic planetary gravity, atmosphere drag, and water buoyancy).
#[allow(clippy::too_many_arguments)]
fn insert_salvage_body(
    world: &mut PhysicsWorld,
    wood_map: &mut BTreeMap<PhysicsId, LooseWood>,
    id: PhysicsId,
    half: Vec2,
    mass: f32,
    friction: f32,
    position: Vec2,
    angle: f32,
    linear_velocity: Vec2,
    angular_velocity: f32,
    orbiting: bool,
) -> Option<LooseWood> {
    let body = physics::primary_body(id);
    let mut collider = ColliderSpec::cuboid(
        ColliderId::new(id, ColliderRole::PRIMARY, 0),
        half.x,
        half.y,
    );
    collider.density = mass / (4.0 * half.x * half.y);
    collider.friction = friction;
    collider.restitution = 0.0;
    let spec = BodySpec {
        position,
        angle,
        linear_velocity,
        angular_velocity,
        linear_damping: if orbiting { 0.0 } else { DRAG },
        angular_damping: DRAG,
        can_sleep: !orbiting,
        ccd_enabled: !orbiting,
        additional_solver_iterations: 8,
        ..Default::default()
    };
    if !world.insert_body(body, spec, &[collider]) {
        return None;
    }
    let piece = LooseWood {
        body,
        half,
        rounded: false,
    };
    wood_map.insert(id, piece);
    Some(piece)
}

/// Find the closest planet index and altitude above its material surface.
pub(crate) fn nearest_planet_for_point(
    planets: &[PlanetState],
    position: Vec2,
) -> Option<(usize, f32)> {
    planets
        .iter()
        .enumerate()
        .map(|(idx, planet)| {
            let surface_r = planet.radius * BODY_BOUNDS_RADIUS_SCALE;
            (idx, position.distance_to(planet.position) - surface_r)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Spawn a persistent physical [`BattlefieldWreck`] in `state` (used by
/// defense destruction, tank deaths, and low-altitude ship deaths in Planetary
/// Start). Enforces `MAX_LIVE_WRECKS` cleanly by retiring the oldest wreck.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_battlefield_wreck(
    state: &mut SpacewarsState,
    kind: WreckKind,
    position: Vec2,
    angle: f32,
    linear_velocity: Vec2,
    angular_velocity: f32,
    color: Color,
    planet_hint: Option<usize>,
) -> Option<PhysicsId> {
    let planet = planet_hint
        .filter(|&p| p < state.planets.len())
        .or_else(|| nearest_planet_for_point(&state.planets, position).map(|(idx, _)| idx))?;
    while state.terrain.salvage.wrecks.len() >= MAX_LIVE_WRECKS {
        let Some(&oldest) = state.terrain.salvage.wrecks.keys().next() else {
            break;
        };
        state.terrain.salvage.wrecks.remove(&oldest);
        state.terrain.wood.remove(&oldest);
        state.physics.world.remove_entity(oldest);
    }
    let id = state.terrain.salvage.allocate_id();
    let cuts = kind.initial_cuts();
    let mass = kind.initial_mass();
    let half = kind.half_extents(cuts);
    let orbiting = state.planets.len() > 1
        || state
            .physics
            .world
            .motion(state.physics.planet_body(planet))
            .is_some_and(|m| m.linear_velocity.length_squared() > 1e-4);
    let piece = insert_salvage_body(
        &mut state.physics.world,
        &mut state.terrain.wood,
        id,
        half,
        mass,
        0.85,
        position,
        angle,
        linear_velocity,
        angular_velocity,
        orbiting,
    )?;
    state.terrain.salvage.wrecks.insert(
        id,
        BattlefieldWreck {
            piece,
            kind,
            mass,
            cuts_remaining: cuts,
            color,
            planet,
        },
    );
    state.physics.material_queries_dirty = true;
    Some(id)
}

#[derive(Debug, Clone, Copy)]
struct CutCandidate {
    target: PhysicsId,
    kind: SalvageTargetKind,
    planet: usize,
    position: Vec2,
    distance: f32,
    booster_index: Option<usize>,
}

impl SurfaceSortieState {
    /// Whether `heavy`'s `HeavyBooster` is a spent/crashed booster eligible for
    /// plasma torch-cutting into a `75 kg` alloy ingot + `60 kg` nozzle scrap.
    /// Never allows cutting an active pre-launch seat's own booster.
    pub(crate) fn booster_eligible_for_salvage(&self, heavy_index: usize) -> bool {
        let Some(heavy) = self.world.terrain.heavy_launches.get(heavy_index) else {
            return false;
        };
        if !(heavy.boarded_once || heavy.crash_recovered) {
            return false;
        }
        let world = &self.world.physics.world;
        let body = heavy.booster.body();
        world.contains_body(body)
            && world
                .body_mass(body)
                .is_some_and(|m| m + 1e-5 >= SALVAGE_INGOT_MASS)
    }

    /// Find the closest stable salvageable battlefield wreck or spent
    /// `HeavyBooster` within [`TORCH_REACH_RANGE`] of `player` on foot.
    fn nearby_cut_candidate(&self, player: usize) -> Option<CutCandidate> {
        if !self.is_planetary_start() {
            return None;
        }
        let pilot = self.pilots.get(player)?;
        if pilot.vitals.is_some_and(|v| !v.alive()) {
            return None;
        }
        let suit = self.spaceling_snapshot(player)?;
        let world = &self.world.physics.world;
        let mut best: Option<CutCandidate> = None;

        let mut consider = |target: PhysicsId,
                            body: BodyId,
                            kind: SalvageTargetKind,
                            booster_index: Option<usize>| {
            let Some(pose) = world.motion(body) else {
                return;
            };
            let dist = suit.motion.position.distance_to(pose.position);
            let standing_on = suit.support.is_some_and(|s| s.collider.entity == target);
            if !standing_on && dist > TORCH_REACH_RANGE {
                return;
            }
            let Some((planet, alt)) = nearest_planet_for_point(&self.world.planets, pose.position)
            else {
                return;
            };
            if alt > 18.0 {
                return;
            }
            let frame = self.planet_frame(planet);
            let surf_vel = motion::point_velocity(frame, pose.position);
            if (pose.linear_velocity - surf_vel).length() > TORCH_MAX_TARGET_SPEED {
                return;
            }
            let cand = CutCandidate {
                target,
                kind,
                planet,
                position: pose.position,
                distance: dist,
                booster_index,
            };
            if best.is_none_or(|b| {
                cand.distance < b.distance - 1e-5
                    || ((cand.distance - b.distance).abs() <= 1e-5 && cand.target < b.target)
            }) {
                best = Some(cand);
            }
        };

        for (&id, wreck) in &self.world.terrain.salvage.wrecks {
            if wreck.cuts_remaining == 0 {
                continue;
            }
            consider(
                id,
                wreck.piece.body,
                SalvageTargetKind::Wreck(wreck.kind),
                None,
            );
        }
        for (idx, heavy) in self.world.terrain.heavy_launches.iter().enumerate() {
            if !self.booster_eligible_for_salvage(idx) {
                continue;
            }
            consider(
                heavy.ids.booster,
                heavy.booster.body(),
                SalvageTargetKind::SpentBooster,
                Some(idx),
            );
        }
        best
    }

    /// Read-only observation of `player`'s cutting torch and nearest salvageable
    /// battlefield wreck / spent booster in reach.
    pub fn salvage_observation(&self, player: usize) -> Option<SalvageObservation> {
        let pilot = self.pilots.get(player)?;
        if let Some(active) = pilot.salvage_cut {
            let target_position = self
                .world
                .physics
                .world
                .motion(physics::primary_body(active.target))
                .map_or(active.seam, |m| m.position);
            return Some(SalvageObservation {
                cutting: true,
                ready_to_cut: true,
                progress: (active.elapsed / TORCH_CUT_SECONDS).clamp(0.0, 1.0),
                target_kind: active.kind,
                target_position,
                yield_mass: active.kind.yield_mass(),
                seam: Some(active.seam),
                hand: Some(active.hand),
                low_energy: false,
            });
        }
        let cand = self.nearby_cut_candidate(player)?;
        let body = pilot.body()?;
        let suit = body.snapshot(&self.world.physics.world)?;
        let holding = body.grip(&self.world.physics.world).is_some();
        let low_energy = body.energy() < TORCH_MIN_SUIT_ENERGY;
        let ready = suit.grounded()
            && !suit.needs_get_up()
            && suit.relative_speed.abs() <= 0.25
            && !holding
            && !low_energy;
        Some(SalvageObservation {
            cutting: false,
            ready_to_cut: ready,
            progress: 0.0,
            target_kind: cand.kind,
            target_position: cand.position,
            yield_mass: cand.kind.yield_mass(),
            seam: None,
            hand: None,
            low_energy,
        })
    }

    /// Snapshot of all live battlefield wrecks in the world.
    pub fn salvage_wrecks(&self) -> Vec<WreckObservation> {
        let world = &self.world.physics.world;
        self.world
            .terrain
            .salvage
            .wrecks
            .iter()
            .filter_map(|(&id, wreck)| {
                let pose = world.motion(wreck.piece.body)?;
                Some(WreckObservation {
                    id: id.value(),
                    kind: wreck.kind,
                    position: pose.position,
                    angle: pose.angle,
                    mass: wreck.mass,
                    cuts_remaining: wreck.cuts_remaining,
                    planet: wreck.planet,
                })
            })
            .collect()
    }

    /// Snapshot of all live grippable salvaged alloy ingots/plates in the world.
    pub fn salvage_ingots(&self) -> Vec<SalvageIngotObservation> {
        let world = &self.world.physics.world;
        self.world
            .terrain
            .salvage
            .ingots
            .iter()
            .filter_map(|(&id, ingot)| {
                let pose = world.motion(ingot.piece.body)?;
                Some(SalvageIngotObservation {
                    id: id.value(),
                    position: pose.position,
                    angle: pose.angle,
                    mass: ingot.mass,
                    source: ingot.source,
                })
            })
            .collect()
    }

    /// Snapshot of all live charred scrap remnants in the world.
    pub fn salvage_scrap(&self) -> Vec<SalvageScrapObservation> {
        let world = &self.world.physics.world;
        self.world
            .terrain
            .salvage
            .scrap
            .iter()
            .filter_map(|(&id, scrap)| {
                let pose = world.motion(scrap.piece.body)?;
                Some(SalvageScrapObservation {
                    id: id.value(),
                    position: pose.position,
                    angle: pose.angle,
                    mass: scrap.mass,
                    from_booster: scrap.from_booster,
                })
            })
            .collect()
    }

    /// Total plasma torch cuts completed in this match/session.
    pub fn salvage_cuts_completed(&self) -> u32 {
        self.world.terrain.salvage.total_cuts_completed
    }

    /// Total mass of steady, unjointed salvaged alloy ingots already resting
    /// inside `FOUNDRY_HOPPER_RANGE` of `crucible` (used by bots to know when
    /// one `45 kg` plate is already staged and a second `45 kg` plate completes
    /// a `72 kg` recipe).
    pub(crate) fn staged_hopper_salvage_mass(&self, crucible: Vec2) -> f32 {
        let world = &self.world.physics.world;
        let mut total = 0.0_f32;
        for ingot in self.world.terrain.salvage.ingots.values() {
            if world.joints_on(ingot.piece.body).next().is_some() {
                continue;
            }
            if let Some(pose) = world.motion(ingot.piece.body)
                && pose.position.distance_to(crucible) <= super::foundry::FOUNDRY_HOPPER_RANGE
            {
                total += ingot.mass;
            }
        }
        total
    }

    /// Find the closest live grippable salvaged alloy ingot/plate on `planet`
    /// within `max_range` of `origin` satisfying `min_mass`, optionally
    /// skipping ingots already staged inside `FOUNDRY_HOPPER_RANGE` of
    /// `exclude_crucible`. Note: does NOT exclude a gripped ingot so autonomous
    /// haulers keep tracking the ingot while carrying it to the crucible.
    pub(crate) fn nearest_salvage_ingot_on_planet(
        &self,
        planet: usize,
        origin: Vec2,
        exclude_crucible: Option<Vec2>,
        max_range: f32,
        min_mass: f32,
    ) -> Option<(PhysicsId, Vec2, f32)> {
        let world = &self.world.physics.world;
        let mut best: Option<(f32, PhysicsId, Vec2, f32)> = None;
        for (&id, ingot) in &self.world.terrain.salvage.ingots {
            if ingot.mass + 1e-5 < min_mass {
                continue;
            }
            let Some(pose) = world.motion(ingot.piece.body) else {
                continue;
            };
            if exclude_crucible.is_some_and(|c| {
                pose.position.distance_to(c) <= super::foundry::FOUNDRY_HOPPER_RANGE
            }) {
                continue;
            }
            let Some((near_planet, alt)) =
                nearest_planet_for_point(&self.world.planets, pose.position)
            else {
                continue;
            };
            if near_planet != planet || alt > 16.0 {
                continue;
            }
            let dist = pose.position.distance_to(origin);
            if dist > max_range {
                continue;
            }
            if best.is_none_or(|(bd, bid, _, _)| {
                dist < bd - 1e-5 || ((dist - bd).abs() <= 1e-5 && id < bid)
            }) {
                best = Some((dist, id, pose.position, ingot.mass));
            }
        }
        best.map(|(_, id, pos, mass)| (id, pos, mass))
    }

    /// Find the closest cuttable battlefield wreck or spent `HeavyBooster` on
    /// `planet` within `max_range` of `origin` whose cut output satisfies
    /// `min_yield_mass`.
    pub(crate) fn nearest_cuttable_salvage_on_planet(
        &self,
        planet: usize,
        origin: Vec2,
        max_range: f32,
        min_yield_mass: f32,
    ) -> Option<(PhysicsId, Vec2, SalvageTargetKind)> {
        let world = &self.world.physics.world;
        let mut best: Option<(f32, PhysicsId, Vec2, SalvageTargetKind)> = None;
        let mut check = |id: PhysicsId, body: BodyId, kind: SalvageTargetKind| {
            if kind.yield_mass() + 1e-5 < min_yield_mass {
                return;
            }
            let Some(pose) = world.motion(body) else {
                return;
            };
            let Some((near_planet, alt)) =
                nearest_planet_for_point(&self.world.planets, pose.position)
            else {
                return;
            };
            if near_planet != planet || alt > 16.0 {
                return;
            }
            let frame = self.planet_frame(planet);
            let surf_vel = motion::point_velocity(frame, pose.position);
            if (pose.linear_velocity - surf_vel).length() > TORCH_MAX_TARGET_SPEED {
                return;
            }
            let dist = pose.position.distance_to(origin);
            if dist > max_range {
                return;
            }
            if best.is_none_or(|(bd, bid, _, _)| {
                dist < bd - 1e-5 || ((dist - bd).abs() <= 1e-5 && id < bid)
            }) {
                best = Some((dist, id, pose.position, kind));
            }
        };

        for (&id, wreck) in &self.world.terrain.salvage.wrecks {
            if wreck.cuts_remaining == 0 {
                continue;
            }
            check(id, wreck.piece.body, SalvageTargetKind::Wreck(wreck.kind));
        }
        for (idx, heavy) in self.world.terrain.heavy_launches.iter().enumerate() {
            if !self.booster_eligible_for_salvage(idx) {
                continue;
            }
            check(
                heavy.ids.booster,
                heavy.booster.body(),
                SalvageTargetKind::SpentBooster,
            );
        }
        best.map(|(_, id, pos, kind)| (id, pos, kind))
    }

    /// Advance plasma torch-cutting of battlefield wrecks and spent
    /// `HeavyBooster`s while `player` holds `J / RB` grounded, steady, and
    /// empty-handed. Yields to active homeworld pad / forward outpost jobs.
    pub(super) fn control_salvage(&mut self, player: usize, dt: f32) {
        if !self.is_planetary_start() {
            if let Some(pilot) = self.pilots.get_mut(player) {
                pilot.salvage_cut = None;
            }
            return;
        }
        let fasten_held = self
            .pilots
            .get(player)
            .is_some_and(|p| p.wing_input && p.controls_armed);
        if !fasten_held || self.pilot_has_active_construction_work(player) {
            if let Some(pilot) = self.pilots.get_mut(player) {
                pilot.salvage_cut = None;
            }
            return;
        }
        let Some(cand) = self.nearby_cut_candidate(player) else {
            self.pilots[player].salvage_cut = None;
            return;
        };
        let Some((suit, holding, energy)) = self.pilots[player].body().and_then(|body| {
            let suit = body.snapshot(&self.world.physics.world)?;
            let holding = body.grip(&self.world.physics.world).is_some();
            Some((suit, holding, body.energy()))
        }) else {
            self.pilots[player].salvage_cut = None;
            return;
        };
        if !suit.grounded()
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.22
            || holding
            || energy < TORCH_MIN_SUIT_ENERGY
        {
            self.pilots[player].salvage_cut = None;
            return;
        }

        // Real suit energy drain while holding the plasma cutting arc.
        let next_energy = (energy - TORCH_CUT_DRAIN_PER_SEC * dt).max(0.0);
        if let Some(body) = self.pilots[player].body_mut() {
            let _ = body.equip_jetpack(next_energy);
        }

        let planet_pos = self.world.planets[cand.planet].position;
        let up = (cand.position - planet_pos).normalized();
        let seam = cand.position + up * 0.06;
        let hand = suit.motion.position + (seam - suit.motion.position).normalized() * 0.36;

        let prev = self.pilots[player].salvage_cut;
        let elapsed = if prev.is_some_and(|p| p.target == cand.target) {
            prev.unwrap().elapsed + dt
        } else {
            dt
        };
        self.pilots[player].salvage_cut = Some(ActiveTorchCut {
            target: cand.target,
            kind: cand.kind,
            elapsed,
            seam,
            hand,
        });

        if elapsed >= TORCH_CUT_SECONDS {
            self.complete_salvage_cut(player, cand, suit.motion.position);
            self.pilots[player].salvage_cut = None;
        }
    }

    pub(super) fn pilot_has_active_construction_work(&self, player: usize) -> bool {
        if self
            .pilots
            .get(player)
            .is_some_and(|p| p.outpost_deploy_elapsed > 0.0)
        {
            return true;
        }
        if let Some(heavy) = self.world.terrain.heavy_launch(player)
            && heavy.has_active_work()
        {
            return true;
        }
        let planet = self.pilot_support_planet(player);
        self.world.terrain.forward_outposts.iter().any(|o| {
            self.world.same_side(o.owner, player)
                && planet.is_none_or(|p| p == o.planet)
                && (o.foundry.anchoring_elapsed > 0.0
                    || o.foundry.smelt_elapsed > 0.0
                    || o.turret.as_ref().is_some_and(|t| t.anchoring_elapsed > 0.0))
        })
    }

    fn complete_salvage_cut(&mut self, _player: usize, cand: CutCandidate, suit_pos: Vec2) {
        let frame = self.planet_frame(cand.planet);
        let up = (cand.position - frame.position).normalized();
        let right = Vec2::new(up.y, -up.x);
        let angle = rotation_for_direction(up);
        let pilot_side = if (suit_pos - cand.position).dot(right) >= 0.0 {
            1.0_f32
        } else {
            -1.0_f32
        };
        let orbiting = self.combat_enabled() || frame.linear_velocity.length_squared() > 1e-4;

        // Enforce live ingot/scrap caps cleanly before inserting new bodies.
        while self.world.terrain.salvage.ingots.len() >= MAX_LIVE_SALVAGE_INGOTS {
            let Some(&oldest) = self.world.terrain.salvage.ingots.keys().next() else {
                break;
            };
            self.world.terrain.salvage.ingots.remove(&oldest);
            self.world.terrain.wood.remove(&oldest);
            self.world.physics.world.remove_entity(oldest);
        }
        while self.world.terrain.salvage.scrap.len() >= MAX_LIVE_SALVAGE_SCRAP {
            let Some(&oldest) = self.world.terrain.salvage.scrap.keys().next() else {
                break;
            };
            self.world.terrain.salvage.scrap.remove(&oldest);
            self.world.terrain.wood.remove(&oldest);
            self.world.physics.world.remove_entity(oldest);
        }

        match cand.kind {
            SalvageTargetKind::SpentBooster => {
                let Some(heavy_idx) = cand.booster_index else {
                    return;
                };
                let (clamp, sled_lock, booster_id) = {
                    let heavy = &self.world.terrain.heavy_launches[heavy_idx];
                    (heavy.pad.clamp, heavy.pad.sled_lock, heavy.ids.booster)
                };
                let _ = self.world.physics.world.remove_connection(clamp);
                let _ = self.world.physics.world.remove_connection(sled_lock);
                self.world.physics.world.remove_entity(booster_id);

                let ingot_pos = cand.position + right * (pilot_side * 0.16) + up * 0.08;
                let scrap_pos = cand.position - right * (pilot_side * 0.44) + up * 0.06;
                let ingot_id = self.world.terrain.salvage.allocate_id();
                if let Some(piece) = insert_salvage_body(
                    &mut self.world.physics.world,
                    &mut self.world.terrain.wood,
                    ingot_id,
                    SALVAGE_INGOT_HALF,
                    SALVAGE_INGOT_MASS,
                    0.9,
                    ingot_pos,
                    angle,
                    motion::point_velocity(frame, ingot_pos),
                    frame.angular_velocity,
                    orbiting,
                ) {
                    self.world.terrain.salvage.ingots.insert(
                        ingot_id,
                        SalvageIngot {
                            piece,
                            mass: SALVAGE_INGOT_MASS,
                            source: SalvageTargetKind::SpentBooster,
                        },
                    );
                }
                let scrap_id = self.world.terrain.salvage.allocate_id();
                if let Some(piece) = insert_salvage_body(
                    &mut self.world.physics.world,
                    &mut self.world.terrain.wood,
                    scrap_id,
                    BOOSTER_SCRAP_HALF,
                    BOOSTER_SCRAP_MASS,
                    0.8,
                    scrap_pos,
                    angle,
                    motion::point_velocity(frame, scrap_pos),
                    frame.angular_velocity,
                    orbiting,
                ) {
                    self.world.terrain.salvage.scrap.insert(
                        scrap_id,
                        SalvageScrap {
                            piece,
                            mass: BOOSTER_SCRAP_MASS,
                            from_booster: true,
                        },
                    );
                }
            }
            SalvageTargetKind::Wreck(kind) => {
                let Some(wreck) = self.world.terrain.salvage.wrecks.remove(&cand.target) else {
                    return;
                };
                self.world.terrain.wood.remove(&cand.target);
                self.world.physics.world.remove_entity(cand.target);

                let yield_mass = kind.cut_yield_mass();
                let ingot_half = if (yield_mass - SALVAGE_INGOT_MASS).abs() < 1e-4 {
                    SALVAGE_INGOT_HALF
                } else {
                    SALVAGE_PLATE_HALF
                };
                let ingot_pos = cand.position + right * (pilot_side * 0.16) + up * 0.08;
                let ingot_id = self.world.terrain.salvage.allocate_id();
                if let Some(piece) = insert_salvage_body(
                    &mut self.world.physics.world,
                    &mut self.world.terrain.wood,
                    ingot_id,
                    ingot_half,
                    yield_mass,
                    0.9,
                    ingot_pos,
                    angle,
                    motion::point_velocity(frame, ingot_pos),
                    frame.angular_velocity,
                    orbiting,
                ) {
                    self.world.terrain.salvage.ingots.insert(
                        ingot_id,
                        SalvageIngot {
                            piece,
                            mass: yield_mass,
                            source: SalvageTargetKind::Wreck(kind),
                        },
                    );
                }

                let remaining_mass = (wreck.mass - yield_mass).max(0.0);
                let next_cuts = wreck.cuts_remaining.saturating_sub(1);
                if next_cuts > 0 && remaining_mass + 1e-5 >= yield_mass {
                    // Heavy 150 kg hull split in half: leave remaining 75 kg
                    // cuttable hull section on the far side for a second cut.
                    let rem_pos = cand.position - right * (pilot_side * 0.44) + up * 0.06;
                    let rem_half = kind.half_extents(next_cuts);
                    let rem_id = self.world.terrain.salvage.allocate_id();
                    if let Some(piece) = insert_salvage_body(
                        &mut self.world.physics.world,
                        &mut self.world.terrain.wood,
                        rem_id,
                        rem_half,
                        remaining_mass,
                        0.85,
                        rem_pos,
                        angle,
                        motion::point_velocity(frame, rem_pos),
                        frame.angular_velocity,
                        orbiting,
                    ) {
                        self.world.terrain.salvage.wrecks.insert(
                            rem_id,
                            BattlefieldWreck {
                                piece,
                                kind,
                                mass: remaining_mass,
                                cuts_remaining: next_cuts,
                                color: wreck.color,
                                planet: cand.planet,
                            },
                        );
                    }
                } else if remaining_mass >= 0.005 {
                    // Defense wreck remnant (54 - 45 = 9 kg charred scrap).
                    let scrap_pos = cand.position - right * (pilot_side * 0.40) + up * 0.05;
                    let scrap_id = self.world.terrain.salvage.allocate_id();
                    if let Some(piece) = insert_salvage_body(
                        &mut self.world.physics.world,
                        &mut self.world.terrain.wood,
                        scrap_id,
                        DEFENSE_SCRAP_HALF,
                        remaining_mass,
                        0.8,
                        scrap_pos,
                        angle,
                        motion::point_velocity(frame, scrap_pos),
                        frame.angular_velocity,
                        orbiting,
                    ) {
                        self.world.terrain.salvage.scrap.insert(
                            scrap_id,
                            SalvageScrap {
                                piece,
                                mass: remaining_mass,
                                from_booster: false,
                            },
                        );
                    }
                }
            }
        }

        self.world.terrain.salvage.total_cuts_completed = self
            .world
            .terrain
            .salvage
            .total_cuts_completed
            .saturating_add(1);
        self.world.physics.material_queries_dirty = true;

        // Visual plasma-cut spark burst at the cut seam.
        let spark_seed = 0x5A17_A6E0 ^ cand.target.value() ^ self.world.tick;
        crate::spawn_impact_particles(
            &mut self.world,
            up,
            cand.position,
            cand.position + up * 0.08,
            Color::rgb(1.0, 0.72, 0.25),
            6.5,
            0.85,
            spark_seed,
        );
    }
}

#[cfg(test)]
mod tests;
