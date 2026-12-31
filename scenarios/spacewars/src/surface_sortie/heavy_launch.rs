//! A rotating, destructible Tier-2 crewed heavy launch complex: an excavated
//! exhaust trench bridged by pegged timber rails, a cantilevered gantry service
//! deck, a 130 kg steel `CrawlerSled` carrying an unliftable 135 kg heavy
//! booster, a 45 kg refillable heavy propellant tank, two 75 kg workshop timber
//! blocks, and a real structural crew harness so the 250.7 kg armored spaceling
//! itself rides off Spacewars' rotating 60 m planet into space.
use super::*;
use engine_material::{Beam, Connection, HULL};
use engine_rapier::{
    spaceling::{
        joinery::{
            CrawlerSled, CrewedFlight, HeavyLaunchPad, PayloadStage, TimberPeg,
            heavy_launch::{
                GANTRY_DECK_EDGE_X, SLED_DECK_HEIGHT, SLED_OUTER_HALF, SLED_SKID_HALF_Y,
            },
        },
        shelter::{
            build::Fastening,
            crew_launch::{CrewLaunchView, CrewLauncher},
        },
    },
    thruster::{PropellantTank, TankSpec, Thruster, ThrusterSpec},
    tree::{DRAG, LooseWood},
    world::{
        BodyMotion, BodySpec, ColliderId, ColliderRole, ConnectionSpec, JointId, JointRole,
        PhysicsWorld,
    },
};
use engine_terrain::{Brush, EditMode, TerrainEdit};

pub(crate) mod defense;
mod field_rescue;
mod foundry_launch;
mod isru_rescue;
pub(crate) mod outpost;
mod rendezvous;
mod scratch_pad;
pub use defense::{CanopyObservation, TurretObservation};
pub use field_rescue::{FieldRescueLauncher, FieldRescueStage};
pub use foundry_launch::{FoundryLauncher, FoundryStage, PlanetaryDoctrine};
pub use isru_rescue::{IsruRescueLauncher, IsruRescueStage};
pub use outpost::{
    BASE_REPAIR_ENERGY_PER_HP, FOUNDRY_BASE_REPAIR_RATE, FOUNDRY_REPAIR_RANGE, FOUNDRY_REPAIR_RATE,
    FieldRepairObservation, ForwardOutpostBuilder, ForwardOutpostDeployObservation,
    ForwardOutpostObservation, ForwardOutpostStage, MAX_FORWARD_OUTPOSTS, OUTPOST_DEPLOY_SECONDS,
    OUTPOST_SHIP_RANGE,
};
pub use rendezvous::{RendezvousLauncher, RendezvousStage};
pub use scratch_pad::{ScratchPadLauncher, ScratchPadStage};

pub(crate) const LEFT_SILL: PhysicsId = PhysicsId::new(44_000);
pub(crate) const RIGHT_SILL: PhysicsId = PhysicsId::new(44_001);
pub(crate) const GANTRY_PIER: PhysicsId = PhysicsId::new(44_002);
pub(crate) const GANTRY_DECK: PhysicsId = PhysicsId::new(44_003);
pub(crate) const SLED: PhysicsId = PhysicsId::new(44_004);
pub(crate) const BOOSTER: PhysicsId = PhysicsId::new(44_005);
pub(crate) const HEAVY_TANK: PhysicsId = PhysicsId::new(44_006);
pub(crate) const FEEDSTOCK: [PhysicsId; 2] = [PhysicsId::new(44_007), PhysicsId::new(44_008)];
pub(crate) const GANTRY_PIER_REAR: PhysicsId = PhysicsId::new(44_009);
pub(crate) const STARSHIP_CORE: PhysicsId = PhysicsId::new(44_011);
const ORE_BOULDER_BASE: u64 = 44_020;

/// Non-colliding per-seat physics entity ID block for multi-site heavy launch
/// complexes in live multi-planet Spacewars matches. Seat 0 preserves the
/// exact legacy `44_000..44_099` IDs for standalone trials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LaunchSiteIds {
    pub(crate) left_sill: PhysicsId,
    pub(crate) right_sill: PhysicsId,
    pub(crate) gantry_pier: PhysicsId,
    pub(crate) gantry_deck: PhysicsId,
    pub(crate) sled: PhysicsId,
    pub(crate) booster: PhysicsId,
    pub(crate) heavy_tank: PhysicsId,
    pub(crate) feedstock: [PhysicsId; 2],
    pub(crate) gantry_pier_rear: PhysicsId,
    pub(crate) foundry: PhysicsId,
    pub(crate) starship_core: PhysicsId,
    pub(crate) foundry_canopy: PhysicsId,
    pub(crate) defense_turret: PhysicsId,
    pub(crate) ore_boulder_base: u64,
}

impl LaunchSiteIds {
    pub(crate) const fn for_seat(seat: usize) -> Self {
        let offset = (seat as u64) * 100;
        Self {
            left_sill: PhysicsId::new(LEFT_SILL.value() + offset),
            right_sill: PhysicsId::new(RIGHT_SILL.value() + offset),
            gantry_pier: PhysicsId::new(GANTRY_PIER.value() + offset),
            gantry_deck: PhysicsId::new(GANTRY_DECK.value() + offset),
            sled: PhysicsId::new(SLED.value() + offset),
            booster: PhysicsId::new(BOOSTER.value() + offset),
            heavy_tank: PhysicsId::new(HEAVY_TANK.value() + offset),
            feedstock: [
                PhysicsId::new(FEEDSTOCK[0].value() + offset),
                PhysicsId::new(FEEDSTOCK[1].value() + offset),
            ],
            gantry_pier_rear: PhysicsId::new(GANTRY_PIER_REAR.value() + offset),
            foundry: PhysicsId::new(super::foundry::FOUNDRY.value() + offset),
            starship_core: PhysicsId::new(STARSHIP_CORE.value() + offset),
            foundry_canopy: PhysicsId::new(defense::FOUNDRY_CANOPY.value() + offset),
            defense_turret: PhysicsId::new(defense::DEFENSE_TURRET.value() + offset),
            ore_boulder_base: ORE_BOULDER_BASE + offset,
        }
    }
}

const SILL_HALF_Y: f32 = 0.10;
pub(crate) const SILL_TOP: f32 = 2.0 * SILL_HALF_Y;
const VENT_HALF: f32 = 0.21;
const GANTRY_PIER_HEIGHT: f32 = 0.56;
/// Modular square gantry crib pier half-extents (`0.57 m × 0.57 m`, 72.0 kg).
/// Square symmetry prevents sideways tipping during field erection, and the
/// extra 10 mm height compensates real Rapier contact compression across the
/// sill-to-pier and pier-to-deck seams so the bolted deck sits flush with the
/// heavy booster nose (`0.94 m`).
pub(crate) const SCRATCH_PIER_HALF: Vec2 = Vec2::splat(0.285);
/// Exact mass (tonnes = 72.0 kg) of each carriable gantry crib pier and the
/// 3.10 m hollow steel truss loading deck.
const SCRATCH_GANTRY_PART_MASS: f32 = 0.072;
/// Seated front gantry pier center X on `LEFT_SILL`: right face sits at
/// `-0.684 m` (`-(SLED_OUTER_HALF + 0.004)`) to form the physical sled stop.
pub(crate) const SCRATCH_FRONT_PIER_X: f32 = -(SLED_OUTER_HALF + 0.004) - SCRATCH_PIER_HALF.x;
/// Seated rear gantry pier center X on `LEFT_SILL`, giving a 1.35 m clear bay
/// between the two hand-placed piers.
pub(crate) const SCRATCH_REAR_PIER_X: f32 = -2.88;
const SCRATCH_FRONT_PIER_START_X: f32 = -5.00;
const SCRATCH_REAR_PIER_START_X: f32 = -6.40;
const SCRATCH_DECK_START_X: f32 = -9.00;
const SCRATCH_TANK_START_X: f32 = -11.20;
const SCRATCH_PILOT_START_X: f32 = -4.55;
pub(crate) const ORE_BOULDER_HALF: f32 = 0.21;
pub(crate) const ORE_CELLS_PER_BOULDER: u32 = 2;
const MAX_LIVE_ISRU_ORE: usize = 4;
const MAX_TOTAL_ISRU_ORE: u32 = 6;
const MAX_TOTAL_FOUNDRY_ORE: u32 = 12;
const MAX_TOTAL_COMBAT_FOUNDRY_ORE: u32 = 48;
/// Distance beyond which an unbolted cast hardware piece in live combat is
/// considered blasted off the pad and eligible to be re-forged at the foundry.
const PART_LOST_DISTANCE: f32 = 18.0;
const ISRU_TANK_START_X: f32 = -5.15;
const ISRU_PILOT_START_X: f32 = -5.95;
const STEP: Duration = Duration::from_nanos(16_666_667);
/// Circular prograde (clockwise) starship orbit radius (`88 m` above the 60 m
/// planet surface, where `v_circ ≈ 20.92 m/s` and `g ≈ 2.96 m/s²`).
pub(crate) const RENDEZVOUS_ORBIT_RADIUS: f32 = 148.0;
/// Starting phase offset (radians CCW of `pad_up` after pad settle) so the
/// orbiting starship sweeps around the planet during assembly and enters the
/// overhead prograde launch window on the very first pass after harness latch.
const INITIAL_ORBIT_PHASE: f32 = -1.35;

const SILL_ANCHOR_SECONDS: f32 = 1.0;
const FIELD_SLED_START_X: f32 = 1.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PadBuildTarget {
    FrontPier,
    RearPier,
    Deck,
}

#[derive(Debug, Clone)]
pub(crate) struct HeavyLaunch {
    pub(crate) owner: usize,
    pub(crate) planet: usize,
    pub(crate) ids: LaunchSiteIds,
    pub(crate) surface_radius: f32,
    pub(crate) orbit_radius: f32,
    pub(crate) deploy_altitude: f32,
    pub(crate) boarded_once: bool,
    pub(crate) scratch_ship: bool,
    pub(crate) crash_settle_ticks: u16,
    pub(crate) crash_recovered: bool,
    pub(crate) sills: [TimberPeg; 2],
    pub(crate) pier: TimberPeg,
    pub(crate) rear_pier: Option<TimberPeg>,
    pub(crate) deck_joint: JointId,
    pub(crate) rear_deck_joint: Option<JointId>,
    pub(crate) pad: HeavyLaunchPad,
    pub(crate) sled_chock: Option<JointId>,
    pub(crate) sill_chocks: [Option<JointId>; 2],
    pub(crate) booster: Thruster,
    pub(crate) tank: Option<PropellantTank>,
    pub(crate) starship_core: Option<LooseWood>,
    pub(crate) foundry: Option<super::foundry::FieldFoundry>,
    pub(crate) canopy: Option<defense::FoundryCanopy>,
    pub(crate) turret: Option<defense::DefenseTurret>,
    pub(crate) canopy_casts: u8,
    pub(crate) turret_casts: u8,
    pub(crate) feedstock: Vec<LooseWood>,
    pub(crate) flight: Option<CrewedFlight>,
    pub(crate) orbital_target: bool,
    pub(crate) field_prep: bool,
    pub(crate) isru_mode: bool,
    pub(crate) scratch_pad: bool,
    pub(crate) ore_quarry_x: f32,
    pub(crate) mined_ore_cells: u32,
    pub(crate) total_ore_cells_mined: u32,
    pub(crate) ore_spawned_total: u32,
    pub(crate) ore_boulders: std::collections::BTreeSet<PhysicsId>,
    pub(crate) pad_local_origin: Vec2,
    pub(crate) pad_local_up: Vec2,
    pub(crate) sill_anchor_xs: [f32; 2],
    sill_anchor_target: Option<usize>,
    sill_anchor_elapsed: f32,
    sill_anchor_hand: Option<Vec2>,
    pad_build_target: Option<PadBuildTarget>,
    pad_build_elapsed: f32,
    pad_build_hand: Option<Vec2>,
    tool: Fastening,
    trigger: bool,
    steer: f32,
    burning: bool,
    origin_radius: f32,
    apogee: f32,
    speed: f32,
    escape_speed: f32,
    specific_energy: f32,
    escaped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct HeavyLaunchObservation {
    pub sled: Vec2,
    pub sled_angle: f32,
    pub booster_present: bool,
    pub booster: Vec2,
    pub booster_angle: f32,
    pub gimbal: f32,
    pub tank: TankObservation,
    pub tank_cast: bool,
    pub scratch_ship: bool,
    pub core_cast: bool,
    pub core_mounted: bool,
    pub core_on_gantry: bool,
    pub core_position: Option<(Vec2, f32)>,
    pub core_clamp: Option<(Vec2, f32)>,
    pub clamping_core: bool,
    pub deploy_altitude: f32,
    pub scratch_deploy_ready: bool,
    pub crash_recovered: bool,
    pub foundry: Option<super::foundry::FoundryObservation>,
    pub canopy: Option<CanopyObservation>,
    pub turret: Option<TurretObservation>,
    pub remaining: f32,
    pub burning: bool,
    pub airborne: bool,
    pub sled_locked: bool,
    pub mounted: bool,
    pub harnessed: bool,
    pub ready: bool,
    pub exhaust_clear: bool,
    pub broken: bool,
    pub field_prep: bool,
    pub isru_mode: bool,
    pub scratch_pad: bool,
    pub bolting_gantry: bool,
    pub pad_origin: Option<Vec2>,
    pub pad_up: Option<Vec2>,
    pub piers: [Option<Vec2>; 2],
    pub pier_targets: [Option<Vec2>; 2],
    pub pier_aligned: [bool; 2],
    pub deck_bolted: bool,
    pub deck_target: Option<Vec2>,
    pub deck_aligned: bool,
    pub tank_aligned: bool,
    pub core_aligned: bool,
    pub ore_cells_mined: u32,
    pub ore_spawned: u32,
    pub tank_on_gantry: bool,
    pub ore_on_gantry: usize,
    pub ore_target: Option<Vec2>,
    pub trench_clear: bool,
    pub trench_depth: f32,
    pub anchoring_sill: bool,
    pub sills: [Option<Vec2>; 2],
    pub sill_targets: [Option<Vec2>; 2],
    pub lock_pin: Option<Vec2>,
    pub clamp: Option<(Vec2, f32)>,
    pub harness_pin: Option<(Vec2, f32)>,
    pub hand: Option<Vec2>,
    pub progress: f32,
    pub locking_sled: bool,
    pub pressing_fuel: bool,
    pub harnessing: bool,
    pub feedstock_count: usize,
    pub height: f32,
    pub apogee: f32,
    pub speed: f32,
    pub escape_speed: f32,
    pub specific_energy: f32,
    pub escaped: bool,
    pub orbital_target: bool,
    pub target_ship: Option<Vec2>,
    pub target_hatch: Option<Vec2>,
    pub target_distance: f32,
    pub target_rel_speed: f32,
    pub orbital_ready: bool,
    pub boarded: bool,
    pub boarded_once: bool,
    pub launch_window_open: bool,
    pub launch_window_eta: f32,
    pub rival_in_orbit: bool,
}

impl HeavyLaunchObservation {
    /// Whether the opening surface-to-orbit launch phase is finished in a live
    /// combat match (either the pilot launched and commissioned/boarded its
    /// starship, a failed first launch crashed back to rest, or a legacy
    /// waiting orbiting starship was destroyed before launch).
    pub const fn launch_phase_complete(self) -> bool {
        self.boarded_once
            || self.crash_recovered
            || (self.orbital_target && !self.boarded && self.target_ship.is_none())
    }
}

fn solid(wood: LooseWood) -> ColliderId {
    ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0)
}

fn insert_wood_at(
    state: &mut SurfaceSortieState,
    id: PhysicsId,
    half: Vec2,
    position: Vec2,
    angle: f32,
    frame: motion::SurfaceFrame,
) -> Option<LooseWood> {
    let wood = LooseWood {
        body: physics::primary_body(id),
        half,
        rounded: false,
    };
    let body = BodySpec {
        position,
        angle,
        linear_velocity: motion::point_velocity(frame, position),
        angular_velocity: frame.angular_velocity,
        ccd_enabled: true,
        ..Default::default()
    };
    if !wood.insert(&mut state.world.physics.world, body) {
        return None;
    }
    state.world.terrain.wood.insert(id, wood);
    Some(wood)
}

/// Insert a real 75.0 kg mineral ore boulder calved from planetary `ORE`.
/// Uses dense rock proportions (`0.42 m × 0.42 m`, exact 75 kg mass) wrapped
/// in `LooseWood` so canonical `FuelPress` and `CrewLauncher` handle it cleanly.
fn insert_ore_boulder(
    state: &mut SurfaceSortieState,
    id: PhysicsId,
    position: Vec2,
    angle: f32,
    velocity: Vec2,
    angular_velocity: f32,
) -> Option<LooseWood> {
    use engine_rapier::world::ColliderSpec;
    let body = physics::primary_body(id);
    let half = Vec2::splat(ORE_BOULDER_HALF);
    let mut collider = ColliderSpec::cuboid(
        ColliderId::new(id, ColliderRole::PRIMARY, 0),
        half.x,
        half.y,
    );
    collider.density = 0.075 / (4.0 * half.x * half.y);
    collider.friction = 0.9;
    collider.restitution = 0.0;
    let orbiting = state.combat_enabled();
    let spec = BodySpec {
        position,
        angle,
        linear_velocity: velocity,
        angular_velocity,
        linear_damping: if orbiting { 0.0 } else { DRAG },
        angular_damping: DRAG,
        can_sleep: !orbiting,
        ccd_enabled: !orbiting,
        ..Default::default()
    };
    if !state
        .world
        .physics
        .world
        .insert_body(body, spec, &[collider])
    {
        return None;
    }
    let piece = LooseWood {
        body,
        half,
        rounded: false,
    };
    state.world.terrain.wood.insert(id, piece);
    Some(piece)
}

fn insert_gantry_part_into(
    world: &mut PhysicsWorld,
    wood_map: &mut std::collections::BTreeMap<PhysicsId, LooseWood>,
    id: PhysicsId,
    half: Vec2,
    mass: f32,
    friction: f32,
    position: Vec2,
    angle: f32,
    frame: motion::SurfaceFrame,
) -> Option<LooseWood> {
    use engine_rapier::world::ColliderSpec;
    let body = physics::primary_body(id);
    let mut collider = ColliderSpec::cuboid(
        ColliderId::new(id, ColliderRole::PRIMARY, 0),
        half.x,
        half.y,
    );
    collider.density = mass / (4.0 * half.x * half.y);
    collider.friction = friction;
    collider.restitution = 0.0;
    let orbiting = frame.linear_velocity.length_squared() > 1e-4;
    let spec = BodySpec {
        position,
        angle,
        linear_velocity: motion::point_velocity(frame, position),
        angular_velocity: frame.angular_velocity,
        linear_damping: if orbiting { 0.0 } else { DRAG },
        angular_damping: DRAG,
        can_sleep: !orbiting,
        ccd_enabled: !orbiting,
        additional_solver_iterations: 12,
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

/// Insert a prefabricated modular gantry part (square crib pier or hollow
/// alloy truss loading deck) with exact carriable mass and specified friction.
fn insert_gantry_part(
    state: &mut SurfaceSortieState,
    id: PhysicsId,
    half: Vec2,
    mass: f32,
    friction: f32,
    position: Vec2,
    angle: f32,
    frame: motion::SurfaceFrame,
) -> Option<LooseWood> {
    insert_gantry_part_into(
        &mut state.world.physics.world,
        &mut state.world.terrain.wood,
        id,
        half,
        mass,
        friction,
        position,
        angle,
        frame,
    )
}

/// Scout a planet's real generated terrain for a solid launch shelf adjacent to
/// a natural exposed golden `ORE` (`MaterialId(2)`) deposit on the left quarry
/// bank. Tries `(0.8, 0.6)` first on planet 0 so seed 42 keeps the canonical
/// pad orientation.
fn find_isru_site(
    s: &SurfaceSortieState,
    extended_bank: bool,
    foundry_mode: bool,
) -> Option<(Vec2, f32)> {
    find_isru_site_on_planet(s, 0, extended_bank, foundry_mode, false)
}

fn find_isru_site_on_planet(
    s: &SurfaceSortieState,
    planet_index: usize,
    extended_bank: bool,
    foundry_mode: bool,
    avoid_water: bool,
) -> Option<(Vec2, f32)> {
    let terrain = s.world.terrain.planets.get(&planet_index)?;
    let surface_radius = s.world.planets.get(planet_index)?.radius * BODY_BOUNDS_RADIUS_SCALE;
    let frame = s.planet_frame(planet_index);
    let default_up = Vec2::new(0.8, 0.6).normalized();
    let mut best_fallback: Option<(Vec2, f32, usize)> = None;

    for step in 0..73 {
        let pad_up = if step == 0 {
            default_up
        } else {
            let theta = (step - 1) as f32 * std::f32::consts::TAU / 72.0;
            Vec2::new(libm::cosf(theta), libm::sinf(theta))
        };
        let right = Vec2::new(pad_up.y, -pad_up.x);
        if avoid_water && site_overlaps_water(s, planet_index, frame, pad_up, right, surface_radius)
        {
            continue;
        }
        let ray_at = |x: f32| {
            s.world.physics.material_ground_ray(
                planet_index,
                frame.position + pad_up * (surface_radius + 3.0) + right * x,
                -pad_up,
                14.0,
            )
        };
        let check_xs = [-7.5_f32, -5.95, -5.15, -3.95, -0.55, 0.0, 0.55, 2.85];
        if check_xs.iter().any(|&x| ray_at(x).is_none()) {
            continue;
        }
        if foundry_mode
            && [
                -6.27_f32, -5.83, -5.17, -4.73, -4.20, -3.73, -2.75, -1.85, -0.77, -0.33, 0.33,
                0.77, 1.45, 2.63, 3.10,
            ]
            .iter()
            .any(|&x| ray_at(x).is_none())
        {
            continue;
        }
        let quarry_check_min = if foundry_mode && surface_radius < 45.0 {
            -(surface_radius * 0.30).clamp(9.2, 12.0)
        } else {
            -12.0
        };
        if (extended_bank || foundry_mode)
            && [-9.2_f32, (quarry_check_min - 7.5) * 0.5, quarry_check_min]
                .iter()
                .any(|&x| ray_at(x).is_none())
        {
            continue;
        }
        let Some(center_hit) = ray_at(0.0) else {
            continue;
        };
        let base_r = (center_hit.point - frame.position).dot(pad_up);
        let local_up = pad_up.rotate_radians(-frame.angle);
        let local_right = right.rotate_radians(-frame.angle);

        // Require a genuine wide exposed surface golden ORE outcrop in the
        // quarry bank so mining strip-mines shallow surface ore cleanly on
        // every seed. In foundry mode leave a 1.15 m solid rock apron left of
        // the foundry hearth (`[-7.50, -6.35]`) and quarry in `[-12.0, -7.50]`
        // with enough shallow ore for 4 hardware casts + 2 propellant loads.
        let (x_start, x_steps, min_surface, min_total, clamp_min, clamp_max) = if foundry_mode {
            if surface_radius < 45.0 {
                let left = -(surface_radius * 0.30).clamp(9.2, 12.0);
                let steps = (((-7.2 - left) / 0.25).round() as usize).max(8);
                (left, steps, 4usize, 12usize, left + 0.6, -7.6_f32)
            } else {
                (-12.0_f32, 18usize, 5usize, 16usize, -11.0_f32, -8.2_f32)
            }
        } else {
            (-8.5_f32, 11usize, 4usize, 8usize, -8.0_f32, -6.0_f32)
        };
        let mut ore_count = 0usize;
        let mut surface_ore_count = 0usize;
        let mut seen_ore = std::collections::BTreeSet::new();
        let mut ore_x_sum = 0.0f32;
        let mut ore_weight_sum = 0.0f32;
        let mut quarry_flat = true;
        for xi in 0..=x_steps {
            let x = x_start + xi as f32 * 0.25;
            let Some(hit) = ray_at(x) else {
                quarry_flat = false;
                continue;
            };
            let hit_r = (hit.point - frame.position).dot(pad_up);
            if foundry_mode {
                let drop = if surface_radius >= 55.0 {
                    (x * x) / (2.0 * surface_radius)
                } else {
                    surface_radius - libm::sqrtf((surface_radius * surface_radius - x * x).max(0.0))
                };
                let expected_r = base_r - drop;
                if (hit_r - expected_r).abs() > 0.65 {
                    quarry_flat = false;
                }
            }
            let mut saw_surface_rock = false;
            let d_max = if foundry_mode { 4 } else { 3 };
            for d in 0..=d_max {
                let sample = local_up * (hit_r - 0.35 - d as f32 * 0.65) + local_right * x;
                let Some(coord) = terrain.field.local_to_cell(sample) else {
                    continue;
                };
                let Some(cell) = terrain.field.cell(coord) else {
                    continue;
                };
                if cell.material == crate::terrain::ORE {
                    let is_new = !foundry_mode || seen_ore.insert((coord.x, coord.y));
                    if is_new {
                        ore_count += 1;
                    }
                    if d == 0 && !saw_surface_rock && is_new {
                        surface_ore_count += 1;
                    }
                    let w = 1.0 / (1.0 + d as f32);
                    ore_x_sum += x * w;
                    ore_weight_sum += w;
                } else if cell.material != engine_terrain::MaterialId::VOID && d == 0 {
                    saw_surface_rock = true;
                }
            }
        }
        if (foundry_mode && !quarry_flat)
            || surface_ore_count < min_surface
            || ore_count < min_total
            || ore_weight_sum <= 0.0
        {
            continue;
        }
        let quarry_x = (ore_x_sum / ore_weight_sum).clamp(clamp_min, clamp_max);

        // Prefer sites whose blast trench directly below x = 0 is plain ROCK so
        // trench excavation stays cleanly distinct from golden ORE quarrying.
        let trench_has_ore = (0..=4).any(|d| {
            let sample = local_up * (base_r - 0.45 - d as f32 * 0.55);
            terrain
                .field
                .local_to_cell(sample)
                .and_then(|c| terrain.field.cell(c))
                .is_some_and(|cell| cell.material == crate::terrain::ORE)
        });
        if !trench_has_ore {
            return Some((pad_up, quarry_x));
        }
        if best_fallback.is_none_or(|(_, _, best)| ore_count > best) {
            best_fallback = Some((pad_up, quarry_x, ore_count));
        }
    }
    best_fallback.map(|(up, x, _)| (up, x))
}

fn site_overlaps_water(
    s: &SurfaceSortieState,
    planet_index: usize,
    frame: motion::SurfaceFrame,
    pad_up: Vec2,
    right: Vec2,
    surface_radius: f32,
) -> bool {
    if s.world.planetary_water().is_none() {
        return false;
    }
    let min_xi = if surface_radius < 45.0 {
        -(surface_radius * 0.30).clamp(9.2, 12.0).ceil() as i32 - 1
    } else {
        -13
    };
    for xi in min_xi..=4 {
        let x = xi as f32;
        let radial = (pad_up * surface_radius + right * x).normalized();
        let pt = frame.position + radial * (surface_radius - 0.5);
        if s.world.is_world_point_wet(planet_index, pt, 1.5) {
            return true;
        }
    }
    false
}

fn place_ship_in_prograde_orbit(
    s: &mut SurfaceSortieState,
    player: usize,
    planet_index: usize,
    pad_up: Vec2,
    phase_ccw: f32,
    radius: f32,
) {
    let dt = STEP.as_secs_f32();
    let planet = s.world.planets[planet_index];
    let planet_frame = s.planet_frame(planet_index);
    let mu = crate::GRAVITY * planet.mass / dt;
    let radial = pad_up.rotate_radians(phase_ccw).normalized();
    let (ship_pos, grav_up, grav_r) = if s.combat_enabled() {
        // Spacewars gravity samples `ship.position` (shifted by `SHIP_PIVOT`
        // from the visual center), so placing `ship.position` directly on the
        // circle of radius `radius` yields an exact zero-eccentricity orbit
        // that never dips into a planet's atmosphere.
        let pos = planet_frame.position + radial * radius;
        (pos, radial, radius.max(1.0))
    } else {
        let center = planet_frame.position + radial * radius;
        let grav_pos = center - crate::SHIP_PIVOT;
        let r = (grav_pos - planet_frame.position).length().max(1.0);
        (grav_pos, (grav_pos - planet_frame.position) / r, r)
    };
    // Clockwise prograde tangent matching exact orbital gravity radius,
    // inheriting the planet's live orbital velocity around the sun.
    let prograde = Vec2::new(grav_up.y, -grav_up.x);
    let speed = libm::sqrtf(mu / grav_r);
    let vehicle = s.pilots[player].vehicle.0;
    let ship = &mut s.world.ships[vehicle];
    ship.dead = false;
    ship.life = ship.life_max;
    ship.form = ShipForm::Ship;
    ship.position = ship_pos;
    ship.velocity = planet_frame.linear_velocity + prograde * speed;
    ship.rotation_radians = rotation_for_direction(prograde);
    ship.direction = prograde;
    ship.omega = 0.0;
    ship.set_thrust(0.0);
    ship.set_turn(0.0);
    ship.set_brake(0.0);
    s.pilots[player].landing.phase = LandingPhase::Flying;
    s.world
        .physics
        .reconcile_surface_vehicle(vehicle, &s.world.ships[vehicle]);
}

/// Sample surviving solid bedrock across a narrow `±4 cm` band inside the
/// `45 cm` structural anchor footprint so a zero-width ray landing on a
/// marching-squares chunk seam or shared vertex cannot reject flat rock with a
/// spurious interior edge normal while cratered or over-mined rock still fails.
#[allow(clippy::too_many_arguments)]
pub(super) fn bedrock_support_ray(
    physics: &physics::SpacewarsPhysics,
    planet_index: usize,
    probe: Vec2,
    pad_up: Vec2,
    pad_right: Vec2,
    max_distance: f32,
    max_depth: f32,
    exclude_entity: Option<PhysicsId>,
) -> Option<engine_rapier::world::RayHit> {
    [0.0_f32, -0.04, 0.04].into_iter().find_map(|dx| {
        physics
            .material_ground_ray_excluding(
                planet_index,
                probe + pad_right * dx,
                -pad_up,
                max_distance,
                exclude_entity,
            )
            .filter(|h| h.distance <= max_depth && h.normal.dot(pad_up) >= 0.65)
    })
}

fn insert_cribbed_sill(
    state: &mut SurfaceSortieState,
    id: PhysicsId,
    half: Vec2,
    position: Vec2,
    angle: f32,
    frame: motion::SurfaceFrame,
    shoes: &[(f32, f32)],
) -> Option<LooseWood> {
    use engine_rapier::world::ColliderSpec;
    let body = physics::primary_body(id);
    let mut colliders = Vec::with_capacity(1 + shoes.len());
    let mut top = ColliderSpec::cuboid(
        ColliderId::new(id, ColliderRole::PRIMARY, 0),
        half.x,
        half.y,
    );
    top.density = 0.30;
    top.friction = 0.7;
    top.restitution = 0.0;
    colliders.push(top);
    for (i, &(shoe_x, drop)) in shoes.iter().enumerate() {
        let drop = drop.clamp(0.01, 2.20);
        let mut shoe = ColliderSpec::cuboid(
            ColliderId::new(id, ColliderRole::PRIMARY, (i + 1) as u16),
            0.22,
            drop * 0.5,
        );
        shoe.local_position = Vec2::new(shoe_x, -half.y - drop * 0.5);
        shoe.density = 0.30;
        shoe.friction = 1.5;
        shoe.restitution = 0.0;
        colliders.push(shoe);
    }
    let orbiting = frame.linear_velocity.length_squared() > 1e-4;
    let spec = BodySpec {
        position,
        angle,
        linear_velocity: motion::point_velocity(frame, position),
        angular_velocity: frame.angular_velocity,
        linear_damping: if orbiting { 0.0 } else { DRAG },
        angular_damping: DRAG,
        can_sleep: !orbiting,
        ccd_enabled: !orbiting,
        additional_solver_iterations: 12,
        ..Default::default()
    };
    if !state
        .world
        .physics
        .world
        .insert_body(body, spec, &colliders)
    {
        return None;
    }
    let wood = LooseWood {
        body,
        half,
        rounded: false,
    };
    state.world.terrain.wood.insert(id, wood);
    Some(wood)
}

impl SurfaceSortieScenario {
    /// Start the opt-in Tier-2 crewed planetary escape trial on the rotating,
    /// destructible 60 m planet with an excavated exhaust trench, pegged timber
    /// rails, a cantilevered gantry loading deck, a 130 kg steel `CrawlerSled`
    /// carrying a 135 kg heavy booster (too heavy to lift by hand), a dry
    /// 45 kg heavy tank, two 75 kg workshop blocks, and a real structural crew
    /// harness so the 250.7 kg armored spaceling rides off the planet itself.
    pub fn init_crewed_escape_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_heavy_launch_base(seed, false)
    }

    /// Start the opt-in orbital rendezvous and zero-g EVA starship boarding
    /// trial: the exact same rotating heavy launch complex as
    /// `init_crewed_escape_trial`, plus a live Spacewars starship orbiting in
    /// a real circular prograde Keplerian orbit at `r = 148 m` (`88 m` above
    /// the surface), phased upstream to pass overhead right as assembly ends.
    pub fn init_crewed_rendezvous_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_heavy_launch_base(seed, true)
    }

    /// Start the opt-in field-engineered orbital rescue trial on an **intact,
    /// unexcavated** rotating 60 m planet: zero rock cells have been removed
    /// and neither rail sill is anchored yet. The pilot must excavate its own
    /// `2.0 m+` exhaust trench with the real surface mining beam, bolt both
    /// cribbed rail sills into surviving solid rock, assemble and fuel the
    /// Tier-2 heavy booster, launch into a gravity turn, stage separate, EVA
    /// to its live orbiting Spacewars starship, board, and fly away.
    pub fn init_field_rescue_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_field_rescue_inner(seed, false, false, false)
    }

    /// Start the opt-in In-Situ Resource Utilization (ISRU) planetary rescue
    /// trial on an intact, unexcavated rotating 60 m planet with **zero**
    /// pre-staged propellant blocks and a bare gantry: the salvaged dry 45 kg
    /// heavy tank rests out on bare planetary rock beside a natural golden
    /// `ORE` deposit. The pilot must anchor both rail sills, mine the 2.2 m
    /// blast trench, jetpack-airlift the salvaged tank onto the gantry, quarry
    /// real golden `ORE` cells to calve two 75 kg mineral ore boulders, airlift
    /// both ore boulders onto the gantry, assemble and press 150 kg of ore
    /// propellant, launch into orbit, EVA, and board the orbiting starship.
    pub fn init_isru_rescue_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_field_rescue_inner(seed, true, false, false)
    }

    /// Start the opt-in from-scratch launch pad construction trial on an
    /// intact rotating 60 m planet with **zero pre-built gantry**, zero
    /// pre-staged fuel blocks, and zero terrain edits: both rail sills rest
    /// unbolted on bare rock, while two 72 kg square gantry piers, a 72 kg
    /// 3.10 m hollow alloy truss deck, and the dry 45 kg heavy propellant tank
    /// sit loose on bare rock beside a natural golden `ORE` outcrop.
    pub fn init_scratch_pad_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_field_rescue_inner(seed, true, true, false)
    }

    /// Start the opt-in Field Foundry / In-Situ Hardware Fabrication trial on
    /// an intact rotating 60 m planet (`removed_cells == 0`) with **zero**
    /// pre-built gantry parts, **zero** dry propellant tank, and **zero**
    /// pre-staged propellant blocks: only the unbolted rail sills, the stranded
    /// unliftable 265 kg crawler sled + heavy booster, and an unbolted Field
    /// Foundry hearth sit beside a natural golden `ORE` vein. The pilot must
    /// anchor the foundry and rail sills into bedrock, quarry 6 real 75 kg
    /// golden `ORE` boulders (`450 kg` of planet), smelt 4 into the front crib
    /// pier, rear crib pier, 3.10 m alloy truss deck, and dry 45 kg heavy tank,
    /// erect and bolt the gantry, mine the 2.2 m blast trench, press 150 kg of
    /// ore propellant, launch into orbit, EVA, and board the orbiting starship.
    pub fn init_foundry_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_field_rescue_inner(seed, true, true, true)
    }

    fn init_field_rescue_inner(
        seed: u64,
        isru_mode: bool,
        scratch_pad: bool,
        foundry_mode: bool,
    ) -> Option<SurfaceSortieState> {
        let mut s =
            Self::init_material_surface(seed, 1, engine_terrain::TerrainSurface::Interpolated);
        s.world.physics.world.set_length_unit(1.0);
        s.claims.clear();
        s.enable_loose_terrain();
        s.pilots[0].recovery = None;
        place_ship_in_prograde_orbit(
            &mut s,
            0,
            0,
            Vec2::new(0.8, 0.6),
            INITIAL_ORBIT_PHASE,
            RENDEZVOUS_ORBIT_RADIUS,
        );
        Self::step(&mut s, &[], STEP);

        // Zero pre-excavated terrain edits: sample intact surface rock to crib
        // both unbolted rail sills dead-level on the curved 60 m planet.
        let frame = s.planet_motion(0);
        let (pad_up, ore_quarry_x) = if isru_mode {
            find_isru_site(&s, scratch_pad, foundry_mode)?
        } else {
            (Vec2::new(0.8, 0.6).normalized(), -6.5)
        };
        let right = Vec2::new(pad_up.y, -pad_up.x);
        let left_sill_half = Vec2::new(2.05, SILL_HALF_Y);
        let right_sill_half = Vec2::new(1.50, SILL_HALF_Y);
        let sill_xs = [-VENT_HALF - left_sill_half.x, VENT_HALF + right_sill_half.x];
        let ray_at = |s: &SurfaceSortieState, x: f32| {
            s.world.physics.material_ground_ray(
                0,
                frame.position + pad_up * (SURFACE_RADIUS + 3.0) + right * x,
                -pad_up,
                6.0,
            )
        };
        let left_shoes_x = [-3.95_f32, -0.55];
        let right_shoes_x = [0.55_f32, 2.85];
        let left_hits = [ray_at(&s, left_shoes_x[0])?, ray_at(&s, left_shoes_x[1])?];
        let right_hits = [ray_at(&s, right_shoes_x[0])?, ray_at(&s, right_shoes_x[1])?];
        let crest_xs = [
            -4.20_f32, -3.75, -2.75, -1.85, -0.75, -0.55, 0.0, 0.55, 0.75, 1.45, 2.75, 3.10,
        ];
        let mut base_r = f32::NEG_INFINITY;
        for x in crest_xs {
            let hit = ray_at(&s, x)?;
            base_r = base_r.max((hit.point - frame.position).dot(pad_up));
        }
        base_r += 0.04;
        let pad_origin = frame.position + pad_up * base_r;
        let pad_angle = rotation_for_direction(pad_up);
        let upright_angle = libm::atan2f(pad_up.y, pad_up.x);
        let pad_local_origin = (pad_origin - frame.position).rotate_radians(-frame.angle);
        let pad_local_up = pad_up.rotate_radians(-frame.angle);

        let shoe_drop = |s: &SurfaceSortieState, shoe_x: f32, base_r: f32| -> Option<f32> {
            let mut max_rock_r = f32::NEG_INFINITY;
            for dx in [-0.22_f32, -0.11, 0.0, 0.11, 0.22] {
                let hit = ray_at(s, shoe_x + dx)?;
                max_rock_r = max_rock_r.max((hit.point - frame.position).dot(pad_up));
            }
            Some((base_r - max_rock_r).max(0.015))
        };
        let left_drops = [
            shoe_drop(&s, left_shoes_x[0], base_r)?,
            shoe_drop(&s, left_shoes_x[1], base_r)?,
        ];
        let right_drops = [
            shoe_drop(&s, right_shoes_x[0], base_r)?,
            shoe_drop(&s, right_shoes_x[1], base_r)?,
        ];
        let left_sill = insert_cribbed_sill(
            &mut s,
            LEFT_SILL,
            left_sill_half,
            pad_origin + right * sill_xs[0] + pad_up * SILL_HALF_Y,
            pad_angle,
            frame,
            &[
                (left_shoes_x[0] - sill_xs[0], left_drops[0]),
                (left_shoes_x[1] - sill_xs[0], left_drops[1]),
            ],
        )?;
        let right_sill = insert_cribbed_sill(
            &mut s,
            RIGHT_SILL,
            right_sill_half,
            pad_origin + right * sill_xs[1] + pad_up * SILL_HALF_Y,
            pad_angle,
            frame,
            &[
                (right_shoes_x[0] - sill_xs[1], right_drops[0]),
                (right_shoes_x[1] - sill_xs[1], right_drops[1]),
            ],
        )?;

        // Neither sill is bolted to the planet yet: TimberPeg records the
        // target JointId that the pilot must drive into intact rock via J / RB.
        let left_peg = TimberPeg {
            timber: left_sill,
            support: left_hits[0].collider,
            foot: JointId::new(LEFT_SILL, JointRole::PRIMARY),
        };
        let right_peg = TimberPeg {
            timber: right_sill,
            support: right_hits[1].collider,
            foot: JointId::new(RIGHT_SILL, JointRole::PRIMARY),
        };

        let foundry = if foundry_mode {
            use super::foundry::{FOUNDRY, FOUNDRY_HALF, FOUNDRY_X, FieldFoundry};
            let shoes_x = [FOUNDRY_X - 0.55, FOUNDRY_X + 0.55];
            let f_hits = [ray_at(&s, shoes_x[0])?, ray_at(&s, shoes_x[1])?];
            let f_drops = [
                shoe_drop(&s, shoes_x[0], base_r)?,
                shoe_drop(&s, shoes_x[1], base_r)?,
            ];
            let hearth = insert_cribbed_sill(
                &mut s,
                FOUNDRY,
                FOUNDRY_HALF,
                pad_origin + right * FOUNDRY_X + pad_up * SILL_HALF_Y,
                pad_angle,
                frame,
                &[
                    (shoes_x[0] - FOUNDRY_X, f_drops[0]),
                    (shoes_x[1] - FOUNDRY_X, f_drops[1]),
                ],
            )?;
            Some(FieldFoundry::new(
                TimberPeg {
                    timber: hearth,
                    support: f_hits[0].collider,
                    foot: JointId::new(FOUNDRY, JointRole::PRIMARY),
                },
                shoes_x,
            ))
        } else {
            None
        };

        let gantry_top = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
        let deck_half = Vec2::new(1.55, deck_h);
        let pier_foot = JointId::new(GANTRY_PIER, JointRole::PRIMARY);
        let deck_joint = JointId::new(GANTRY_DECK, JointRole::PRIMARY);

        let (pier_peg, rear_pier, rear_deck_joint, gantry_deck) = if foundry_mode {
            // Zero pre-existing gantry parts in Rapier: front pier, rear pier,
            // and 3.10 m truss deck will each be smelted & cast from real mined
            // 75 kg golden ORE boulders inside the Field Foundry.
            let front_placeholder = LooseWood {
                body: physics::primary_body(GANTRY_PIER),
                half: SCRATCH_PIER_HALF,
                rounded: false,
            };
            let rear_placeholder = LooseWood {
                body: physics::primary_body(GANTRY_PIER_REAR),
                half: SCRATCH_PIER_HALF,
                rounded: false,
            };
            let deck_placeholder = LooseWood {
                body: physics::primary_body(GANTRY_DECK),
                half: deck_half,
                rounded: false,
            };
            (
                TimberPeg {
                    timber: front_placeholder,
                    support: solid(left_sill),
                    foot: pier_foot,
                },
                Some(TimberPeg {
                    timber: rear_placeholder,
                    support: solid(left_sill),
                    foot: JointId::new(GANTRY_PIER_REAR, JointRole::PRIMARY),
                }),
                Some(JointId::new(GANTRY_DECK, JointRole::new(1))),
                deck_placeholder,
            )
        } else if scratch_pad {
            // Zero pre-built gantry: place both 72 kg modular square crib
            // piers and the 72 kg 3.10 m hollow alloy truss deck loose on bare
            // planetary rock to the left of the unbolted rail sill.
            let front_hit = ray_at(&s, SCRATCH_FRONT_PIER_START_X)?;
            let front_up = (front_hit.point - frame.position).normalized();
            let front_pier = insert_gantry_part(
                &mut s,
                GANTRY_PIER,
                SCRATCH_PIER_HALF,
                SCRATCH_GANTRY_PART_MASS,
                0.45,
                front_hit.point + front_up * (SCRATCH_PIER_HALF.y + 0.02),
                rotation_for_direction(front_up),
                frame,
            )?;
            let rear_hit = ray_at(&s, SCRATCH_REAR_PIER_START_X)?;
            let rear_up = (rear_hit.point - frame.position).normalized();
            let rear_pier_piece = insert_gantry_part(
                &mut s,
                GANTRY_PIER_REAR,
                SCRATCH_PIER_HALF,
                SCRATCH_GANTRY_PART_MASS,
                0.45,
                rear_hit.point + rear_up * (SCRATCH_PIER_HALF.y + 0.02),
                rotation_for_direction(rear_up),
                frame,
            )?;
            let deck_left_hit = ray_at(&s, SCRATCH_DECK_START_X - 1.30)?;
            let deck_right_hit = ray_at(&s, SCRATCH_DECK_START_X + 1.30)?;
            let deck_mid_hit = ray_at(&s, SCRATCH_DECK_START_X)?;
            let chord = (deck_right_hit.point - deck_left_hit.point).normalized();
            let deck_up = Vec2::new(-chord.y, chord.x);
            let chord_mid = (deck_left_hit.point + deck_right_hit.point) * 0.5;
            let clear_r = (deck_mid_hit.point - frame.position)
                .dot(deck_up)
                .max((chord_mid - frame.position).dot(deck_up));
            let deck_pos = frame.position
                + deck_up * (clear_r + deck_half.y + 0.025)
                + chord * (deck_mid_hit.point - frame.position).dot(chord);
            let deck_piece = insert_gantry_part(
                &mut s,
                GANTRY_DECK,
                deck_half,
                SCRATCH_GANTRY_PART_MASS,
                0.65,
                deck_pos,
                rotation_for_direction(deck_up),
                frame,
            )?;
            (
                TimberPeg {
                    timber: front_pier,
                    support: solid(left_sill),
                    foot: pier_foot,
                },
                Some(TimberPeg {
                    timber: rear_pier_piece,
                    support: solid(left_sill),
                    foot: JointId::new(GANTRY_PIER_REAR, JointRole::PRIMARY),
                }),
                Some(JointId::new(GANTRY_DECK, JointRole::new(1))),
                deck_piece,
            )
        } else {
            // Gantry service platform bolted onto the unanchored left rail sill.
            let pier_half = Vec2::new(1.25, GANTRY_PIER_HEIGHT * 0.5);
            let pier_x = -(SLED_OUTER_HALF + 0.004) - pier_half.x;
            let pier = insert_wood_at(
                &mut s,
                GANTRY_PIER,
                pier_half,
                pad_origin + right * pier_x + pad_up * (SILL_TOP + pier_half.y),
                pad_angle,
                frame,
            )?;
            let deck_x = -GANTRY_DECK_EDGE_X - deck_half.x;
            let gantry_deck = insert_wood_at(
                &mut s,
                GANTRY_DECK,
                deck_half,
                pad_origin + right * deck_x + pad_up * (gantry_top - deck_h),
                pad_angle,
                frame,
            )?;
            for part in [pier, gantry_deck] {
                s.world.physics.world.set_damping(part.body, DRAG, DRAG);
            }
            s.world
                .physics
                .world
                .insert_connection(
                    pier_foot,
                    ConnectionSpec {
                        root_body: left_sill.body,
                        body: pier.body,
                        root: pad_origin + right * pier_x + pad_up * SILL_TOP,
                        axis: pad_up,
                        connection: Connection::new(
                            HULL,
                            Beam::new(0.45, 0.45, GANTRY_PIER_HEIGHT),
                        )
                        .expect("valid pier beam"),
                        bends: false,
                    },
                )
                .ok()?;
            s.world
                .physics
                .world
                .insert_connection(
                    deck_joint,
                    ConnectionSpec {
                        root_body: pier.body,
                        body: gantry_deck.body,
                        root: pad_origin
                            + right * pier_x
                            + pad_up * (SILL_TOP + GANTRY_PIER_HEIGHT),
                        axis: pad_up,
                        connection: Connection::new(HULL, Beam::new(0.45, 0.45, deck_h * 2.0))
                            .expect("valid gantry deck beam"),
                        bends: false,
                    },
                )
                .ok()?;
            (
                TimberPeg {
                    timber: pier,
                    support: solid(left_sill),
                    foot: pier_foot,
                },
                None,
                None,
                gantry_deck,
            )
        };

        // Park the 130 kg crawler sled + dry 135 kg booster further right
        // (`+1.35 m`) so `[+0.21, +0.67]` on `RIGHT_SILL` is wide open for the
        // pilot to stand right beside the intact rock throat while mining.
        let sled_pos =
            pad_origin + right * FIELD_SLED_START_X + pad_up * (SILL_TOP + SLED_SKID_HALF_Y);
        let sled = CrawlerSled::insert(
            &mut s.world.physics.world,
            SLED,
            BodyMotion {
                position: sled_pos,
                angle: pad_angle,
                linear_velocity: motion::point_velocity(frame, sled_pos),
                angular_velocity: frame.angular_velocity,
            },
        )?;
        let booster_pos = pad_origin
            + right * FIELD_SLED_START_X
            + pad_up * (SILL_TOP + SLED_DECK_HEIGHT + ThrusterSpec::HEAVY.half.x);
        let booster = Thruster::insert_with_spec(
            &mut s.world.physics.world,
            BOOSTER,
            BodyMotion {
                position: booster_pos,
                angle: upright_angle,
                linear_velocity: motion::point_velocity(frame, booster_pos),
                angular_velocity: frame.angular_velocity,
            },
            ThrusterSpec::HEAVY,
            0.0,
        )?;
        let (tank, feedstock, pilot_pos, pilot_angle) = if foundry_mode {
            // Zero pre-existing propellant tank and zero pre-staged fuel:
            // the pilot spawns directly on the unbolted Field Foundry hearth.
            let spec = SurfaceSortieState::spec();
            (
                None,
                Vec::new(),
                pad_origin
                    + right * super::foundry::FOUNDRY_X
                    + pad_up * (SILL_TOP + spec.half_height() + 0.02),
                pad_angle,
            )
        } else if isru_mode {
            let tank_x = if scratch_pad {
                SCRATCH_TANK_START_X
            } else {
                ISRU_TANK_START_X
            };
            let pilot_x = if scratch_pad {
                SCRATCH_PILOT_START_X
            } else {
                ISRU_PILOT_START_X
            };
            let tank_hit = ray_at(&s, tank_x)?;
            let tank_up = (tank_hit.point - frame.position).normalized();
            let pilot_hit = ray_at(&s, pilot_x)?;
            let pilot_up = (pilot_hit.point - frame.position).normalized();
            let spec = SurfaceSortieState::spec();
            let tank_pos = tank_hit.point + tank_up * (TankSpec::HEAVY.half.x + 0.015);
            let tank_angle = libm::atan2f(tank_up.y, tank_up.x);
            let tank = PropellantTank::insert_with_spec(
                &mut s.world.physics.world,
                HEAVY_TANK,
                BodyMotion {
                    position: tank_pos,
                    angle: tank_angle,
                    linear_velocity: motion::point_velocity(frame, tank_pos),
                    angular_velocity: frame.angular_velocity,
                },
                TankSpec::HEAVY,
                0.0,
            )?;
            let p_pos = pilot_hit.point + pilot_up * (spec.half_height() + 0.03);
            let p_angle = rotation_for_direction((p_pos - frame.position).normalized());
            (Some(tank), Vec::new(), p_pos, p_angle)
        } else {
            let mut blocks = Vec::with_capacity(FEEDSTOCK.len());
            for (id, x) in FEEDSTOCK.into_iter().zip([-2.05_f32, -2.75]) {
                let block = insert_wood_at(
                    &mut s,
                    id,
                    Vec2::splat(0.25),
                    pad_origin + right * x + pad_up * (gantry_top + 0.25),
                    pad_angle,
                    frame,
                )?;
                blocks.push(block);
            }
            let spec = SurfaceSortieState::spec();
            let tank_pos =
                pad_origin + right * -0.86 + pad_up * (gantry_top + TankSpec::HEAVY.half.x);
            let tank = PropellantTank::insert_with_spec(
                &mut s.world.physics.world,
                HEAVY_TANK,
                BodyMotion {
                    position: tank_pos,
                    angle: upright_angle,
                    linear_velocity: motion::point_velocity(frame, tank_pos),
                    angular_velocity: frame.angular_velocity,
                },
                TankSpec::HEAVY,
                0.0,
            )?;
            (
                Some(tank),
                blocks,
                pad_origin + right * -3.68 + pad_up * (SILL_TOP + spec.half_height() + 0.02),
                pad_angle,
            )
        };

        let spec = SurfaceSortieState::spec();
        let pilot_id = pilot_physics_id(PlayerId::PLAYER_1);
        let body = SpacelingAssembly::insert(
            &mut s.world.physics.world,
            pilot_id,
            pilot_pos,
            pilot_angle,
            spec,
        )?;
        s.world.physics.world.set_velocity(
            body.body(),
            motion::point_velocity(frame, pilot_pos),
            frame.angular_velocity,
            true,
        );
        s.pilots[0].set_on_foot(body);
        s.pilots[0].facing = 1.0;
        s.enable_jetpacks();

        let pad = HeavyLaunchPad {
            sled,
            sled_support: solid(right_sill),
            sled_lock: JointId::new(SLED, JointRole::PRIMARY),
            gantry_deck,
            clamp: JointId::new(BOOSTER, JointRole::PRIMARY),
            harness: JointId::new(pilot_id, JointRole::new(31)),
            payload: None,
        };
        let origin_radius = booster_pos.distance_to(frame.position);
        s.world.terrain.heavy_launches.push(HeavyLaunch {
            owner: 0,
            planet: 0,
            ids: LaunchSiteIds::for_seat(0),
            surface_radius: SURFACE_RADIUS,
            orbit_radius: RENDEZVOUS_ORBIT_RADIUS,
            deploy_altitude: 40.0,
            boarded_once: false,
            scratch_ship: false,
            crash_settle_ticks: 0,
            crash_recovered: false,
            sills: [left_peg, right_peg],
            pier: pier_peg,
            rear_pier,
            deck_joint,
            rear_deck_joint,
            pad,
            sled_chock: None,
            sill_chocks: [None, None],
            booster,
            tank,
            starship_core: None,
            foundry,
            canopy: None,
            turret: None,
            canopy_casts: 0,
            turret_casts: 0,
            feedstock,
            flight: None,
            orbital_target: true,
            field_prep: true,
            isru_mode,
            scratch_pad,
            ore_quarry_x,
            mined_ore_cells: 0,
            total_ore_cells_mined: 0,
            ore_spawned_total: 0,
            ore_boulders: std::collections::BTreeSet::new(),
            pad_local_origin,
            pad_local_up,
            sill_anchor_xs: if foundry_mode {
                [-2.45, 1.35]
            } else {
                [-1.85, 1.35]
            },
            sill_anchor_target: None,
            sill_anchor_elapsed: 0.0,
            sill_anchor_hand: None,
            pad_build_target: None,
            pad_build_elapsed: 0.0,
            pad_build_hand: None,
            tool: Fastening::default(),
            trigger: false,
            steer: 0.0,
            burning: false,
            origin_radius,
            apogee: 0.0,
            speed: 0.0,
            escape_speed: 0.0,
            specific_energy: 0.0,
            escaped: false,
        });

        s.world.physics.material_queries_dirty = true;
        for _ in 0..45 {
            Self::step(&mut s, &[], STEP);
        }
        let settled_frame = s.planet_motion(0);
        let settled_pad_up = pad_local_up.rotate_radians(settled_frame.angle);
        place_ship_in_prograde_orbit(
            &mut s,
            0,
            0,
            settled_pad_up,
            INITIAL_ORBIT_PHASE,
            RENDEZVOUS_ORBIT_RADIUS,
        );
        Some(s)
    }

    fn init_heavy_launch_base(seed: u64, orbital_target: bool) -> Option<SurfaceSortieState> {
        let mut s =
            Self::init_material_surface(seed, 1, engine_terrain::TerrainSurface::Interpolated);
        s.world.physics.world.set_length_unit(1.0);
        s.claims.clear();
        s.enable_loose_terrain();
        s.pilots[0].recovery = None;
        if orbital_target {
            place_ship_in_prograde_orbit(
                &mut s,
                0,
                0,
                Vec2::new(0.8, 0.6),
                INITIAL_ORBIT_PHASE,
                RENDEZVOUS_ORBIT_RADIUS,
            );
        } else {
            s.world.ships[0].dead = true;
            s.world.ships[0].life = 0.;
        }
        Self::step(&mut s, &[], STEP);

        // Excavate a real rock exhaust trench + deep blast chamber so the
        // 2.0 m heavy exhaust plume is clear once the crawler sled rolls over it.
        let frame = s.planet_motion(0);
        let up = Vec2::new(0.8, 0.6);
        let center_hit = s.world.physics.material_ground_ray(
            0,
            frame.position + up * (SURFACE_RADIUS + 2.),
            -up,
            5.,
        )?;
        let local_surface = (center_hit.point - frame.position).rotate_radians(-frame.angle);
        let local_up = up.rotate_radians(-frame.angle);
        let edits: Vec<_> = {
            let field = &s.world.terrain.planets.get(&0)?.field;
            [(0.45, 0), (1.35, 0), (2.05, 1), (2.75, 1)]
                .into_iter()
                .filter_map(|(depth, radius)| {
                    Some((
                        field.local_to_cell(local_surface - local_up * depth)?,
                        radius,
                    ))
                })
                .collect()
        };
        for (cell, radius) in edits {
            s.world
                .queue_planet_edit(
                    0,
                    TerrainEdit {
                        brush: Brush::Circle {
                            center: cell,
                            radius,
                        },
                        mode: EditMode::Remove,
                    },
                )
                .ok()?;
        }
        for _ in 0..3 {
            Self::step(&mut s, &[], STEP);
        }

        let frame = s.planet_motion(0);
        let pad_up = local_up.rotate_radians(frame.angle);
        let right = Vec2::new(pad_up.y, -pad_up.x);
        let left_sill_half = Vec2::new(1.90, SILL_HALF_Y);
        let right_sill_half = Vec2::new(1.25, SILL_HALF_Y);
        let sill_xs = [-VENT_HALF - left_sill_half.x, VENT_HALF + right_sill_half.x];
        // Sample surviving rock banks outside the excavated trench: left anchor
        // sits directly beneath the gantry center of mass so 0/1/2 blocks keep
        // the cantilevered deck level; right anchor sits beneath the rail sill.
        let sample_xs = [-1.85_f32, -1.05, 1.05, 1.50];
        let hits: Vec<_> = sample_xs
            .into_iter()
            .filter_map(|x| {
                s.world.physics.material_ground_ray(
                    0,
                    frame.position + pad_up * (SURFACE_RADIUS + 3.) + right * x,
                    -pad_up,
                    6.,
                )
            })
            .collect();
        if hits.len() != sample_xs.len() {
            return None;
        }
        let left_hit = hits[0];
        let right_hit = hits[2];
        let base_r = hits
            .iter()
            .map(|h| (h.point - frame.position).dot(pad_up))
            .fold(f32::NEG_INFINITY, f32::max);
        let pad_origin = frame.position + pad_up * base_r;
        let pad_angle = rotation_for_direction(pad_up);
        let upright_angle = libm::atan2f(pad_up.y, pad_up.x);
        let ground = s.world.terrain.planets.get(&0)?.assembly.body();

        let left_sill = insert_wood_at(
            &mut s,
            LEFT_SILL,
            left_sill_half,
            pad_origin + right * sill_xs[0] + pad_up * SILL_HALF_Y,
            pad_angle,
            frame,
        )?;
        let right_sill = insert_wood_at(
            &mut s,
            RIGHT_SILL,
            right_sill_half,
            pad_origin + right * sill_xs[1] + pad_up * SILL_HALF_Y,
            pad_angle,
            frame,
        )?;
        for sill in [left_sill, right_sill] {
            s.world.physics.world.set_damping(sill.body, DRAG, DRAG);
        }
        let sill_pegs = [(left_sill, left_hit), (right_sill, right_hit)].map(|(piece, hit)| {
            let foot = JointId::new(piece.body.entity, JointRole::PRIMARY);
            s.world
                .physics
                .world
                .insert_connection(
                    foot,
                    ConnectionSpec {
                        root_body: ground,
                        body: piece.body,
                        root: hit.point,
                        axis: pad_up,
                        connection: Connection::new(HULL, Beam::new(0.45, 0.45, SILL_TOP))
                            .expect("valid heavy sill beam"),
                        bends: false,
                    },
                )
                .ok()?;
            Some(TimberPeg {
                timber: piece,
                support: hit.collider,
                foot,
            })
        });
        let [Some(left_peg), Some(right_peg)] = sill_pegs else {
            return None;
        };

        // Gantry service platform: lower pier stops the ±0.62 m crawler sled
        // cleanly at x = 0.0; cantilevered upper deck sits flush with the heavy
        // booster nose with symmetric ±0.284 m tank clearance.
        let gantry_top = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let pier_half = Vec2::new(1.25, GANTRY_PIER_HEIGHT * 0.5);
        let pier_x = -(SLED_OUTER_HALF + 0.004) - pier_half.x;
        let pier = insert_wood_at(
            &mut s,
            GANTRY_PIER,
            pier_half,
            pad_origin + right * pier_x + pad_up * (SILL_TOP + pier_half.y),
            pad_angle,
            frame,
        )?;
        let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
        let deck_half = Vec2::new(1.55, deck_h);
        let deck_x = -GANTRY_DECK_EDGE_X - deck_half.x;
        let gantry_deck = insert_wood_at(
            &mut s,
            GANTRY_DECK,
            deck_half,
            pad_origin + right * deck_x + pad_up * (gantry_top - deck_h),
            pad_angle,
            frame,
        )?;
        for part in [pier, gantry_deck] {
            s.world.physics.world.set_damping(part.body, DRAG, DRAG);
        }
        let pier_foot = JointId::new(GANTRY_PIER, JointRole::PRIMARY);
        s.world
            .physics
            .world
            .insert_connection(
                pier_foot,
                ConnectionSpec {
                    root_body: left_sill.body,
                    body: pier.body,
                    root: pad_origin + right * pier_x + pad_up * SILL_TOP,
                    axis: pad_up,
                    connection: Connection::new(HULL, Beam::new(0.45, 0.45, GANTRY_PIER_HEIGHT))
                        .expect("valid pier beam"),
                    bends: false,
                },
            )
            .ok()?;
        let pier_peg = TimberPeg {
            timber: pier,
            support: solid(left_sill),
            foot: pier_foot,
        };
        let deck_joint = JointId::new(GANTRY_DECK, JointRole::PRIMARY);
        s.world
            .physics
            .world
            .insert_connection(
                deck_joint,
                ConnectionSpec {
                    root_body: pier.body,
                    body: gantry_deck.body,
                    root: pad_origin + right * pier_x + pad_up * (SILL_TOP + GANTRY_PIER_HEIGHT),
                    axis: pad_up,
                    connection: Connection::new(HULL, Beam::new(0.45, 0.45, deck_h * 2.0))
                        .expect("valid gantry deck beam"),
                    bends: false,
                },
            )
            .ok()?;

        // Stage the 130 kg steel crawler sled + 135 kg heavy booster on the
        // right rail (off the pit -> exhaust blocked until rolled to x = 0.0).
        let sled_start_x = 0.95_f32;
        let sled_pos = pad_origin + right * sled_start_x + pad_up * (SILL_TOP + SLED_SKID_HALF_Y);
        let sled = CrawlerSled::insert(
            &mut s.world.physics.world,
            SLED,
            BodyMotion {
                position: sled_pos,
                angle: pad_angle,
                linear_velocity: motion::point_velocity(frame, sled_pos),
                angular_velocity: frame.angular_velocity,
            },
        )?;
        let booster_pos = pad_origin
            + right * sled_start_x
            + pad_up * (SILL_TOP + SLED_DECK_HEIGHT + ThrusterSpec::HEAVY.half.x);
        let booster = Thruster::insert_with_spec(
            &mut s.world.physics.world,
            BOOSTER,
            BodyMotion {
                position: booster_pos,
                angle: upright_angle,
                linear_velocity: motion::point_velocity(frame, booster_pos),
                angular_velocity: frame.angular_velocity,
            },
            ThrusterSpec::HEAVY,
            0.0,
        )?;

        // Stage the dry 45 kg heavy propellant tank and two 75 kg workshop
        // timber blocks on the cantilevered gantry loading deck.
        let tank_pos = pad_origin + right * -0.86 + pad_up * (gantry_top + TankSpec::HEAVY.half.x);
        let tank = PropellantTank::insert_with_spec(
            &mut s.world.physics.world,
            HEAVY_TANK,
            BodyMotion {
                position: tank_pos,
                angle: upright_angle,
                linear_velocity: motion::point_velocity(frame, tank_pos),
                angular_velocity: frame.angular_velocity,
            },
            TankSpec::HEAVY,
            0.0,
        )?;
        let mut feedstock = Vec::with_capacity(FEEDSTOCK.len());
        for (id, x) in FEEDSTOCK.into_iter().zip([-2.05_f32, -2.75]) {
            let block = insert_wood_at(
                &mut s,
                id,
                Vec2::splat(0.25),
                pad_origin + right * x + pad_up * (gantry_top + 0.25),
                pad_angle,
                frame,
            )?;
            feedstock.push(block);
        }

        let spec = SurfaceSortieState::spec();
        let pilot_id = pilot_physics_id(PlayerId::PLAYER_1);
        let pilot_pos = pad_origin + right * 1.88 + pad_up * (SILL_TOP + spec.half_height() + 0.02);
        let body = SpacelingAssembly::insert(
            &mut s.world.physics.world,
            pilot_id,
            pilot_pos,
            pad_angle,
            spec,
        )?;
        s.world.physics.world.set_velocity(
            body.body(),
            motion::point_velocity(frame, pilot_pos),
            frame.angular_velocity,
            true,
        );
        s.pilots[0].set_on_foot(body);
        s.pilots[0].facing = -1.0;
        s.enable_jetpacks();

        let pad = HeavyLaunchPad {
            sled,
            sled_support: solid(right_sill),
            sled_lock: JointId::new(SLED, JointRole::PRIMARY),
            gantry_deck,
            clamp: JointId::new(BOOSTER, JointRole::PRIMARY),
            harness: JointId::new(pilot_id, JointRole::new(31)),
            payload: None,
        };
        let pad_local_origin = (pad_origin - frame.position).rotate_radians(-frame.angle);
        let pad_local_up = pad_up.rotate_radians(-frame.angle);
        let origin_radius = booster_pos.distance_to(frame.position);
        s.world.terrain.heavy_launches.push(HeavyLaunch {
            owner: 0,
            planet: 0,
            ids: LaunchSiteIds::for_seat(0),
            surface_radius: SURFACE_RADIUS,
            orbit_radius: RENDEZVOUS_ORBIT_RADIUS,
            deploy_altitude: 40.0,
            boarded_once: false,
            scratch_ship: false,
            crash_settle_ticks: 0,
            crash_recovered: false,
            sills: [left_peg, right_peg],
            pier: pier_peg,
            rear_pier: None,
            deck_joint,
            rear_deck_joint: None,
            pad,
            sled_chock: None,
            sill_chocks: [None, None],
            booster,
            tank: Some(tank),
            starship_core: None,
            foundry: None,
            canopy: None,
            turret: None,
            canopy_casts: 0,
            turret_casts: 0,
            feedstock,
            flight: None,
            orbital_target,
            field_prep: false,
            isru_mode: false,
            scratch_pad: false,
            ore_quarry_x: -6.5,
            mined_ore_cells: 0,
            total_ore_cells_mined: 0,
            ore_spawned_total: 0,
            ore_boulders: std::collections::BTreeSet::new(),
            pad_local_origin,
            pad_local_up,
            sill_anchor_xs: [-1.85, 1.05],
            sill_anchor_target: None,
            sill_anchor_elapsed: 0.0,
            sill_anchor_hand: None,
            pad_build_target: None,
            pad_build_elapsed: 0.0,
            pad_build_hand: None,
            tool: Fastening::default(),
            trigger: false,
            steer: 0.0,
            burning: false,
            origin_radius,
            apogee: 0.0,
            speed: 0.0,
            escape_speed: 0.0,
            specific_energy: 0.0,
            escaped: false,
        });

        s.world.physics.material_queries_dirty = true;
        for _ in 0..45 {
            Self::step(&mut s, &[], STEP);
        }
        if orbital_target {
            let settled_frame = s.planet_motion(0);
            let settled_pad_up = local_up.rotate_radians(settled_frame.angle);
            place_ship_in_prograde_orbit(
                &mut s,
                0,
                0,
                settled_pad_up,
                INITIAL_ORBIT_PHASE,
                RENDEZVOUS_ORBIT_RADIUS,
            );
        }
        Some(s)
    }
}

impl HeavyLaunch {
    pub(crate) fn has_active_work(&self) -> bool {
        self.sill_anchor_target.is_some()
            || self.pad_build_target.is_some()
            || self
                .foundry
                .as_ref()
                .is_some_and(|f| f.anchoring_elapsed > 0.0 || f.smelt_elapsed > 0.0)
            || self
                .turret
                .as_ref()
                .is_some_and(|t| t.anchoring_elapsed > 0.0)
            || self.tool.progress() > 0.0
    }

    pub(crate) fn height(&self, world: &PhysicsWorld, planet_center: Vec2) -> f32 {
        world.motion(self.booster.body()).map_or(0.0, |pose| {
            pose.position.distance_to(planet_center) - self.origin_radius
        })
    }

    pub(crate) fn active_foundry_recipe(
        &self,
        world: &PhysicsWorld,
        pad_origin: Option<Vec2>,
        allow_repair: bool,
        base_needs_minerals: bool,
        rival_in_orbit: bool,
    ) -> Option<super::foundry::FoundryRecipe> {
        let foundry = self.foundry.as_ref()?;
        if let Some(selected) = foundry.selected_recipe {
            return Some(selected);
        }
        if !self.boarded_once {
            // Under orbital raid threat in Planetary Start, automatically queue
            // surface fortification (anti-air turret first to shoot back right
            // away, then overhead blast canopy) up to MAX_AUTO_DEFENSE_CASTS so
            // the slower builder isn't defenseless.
            if allow_repair && rival_in_orbit && foundry.anchored(world) {
                if self.turret.is_none() && self.turret_casts < defense::MAX_AUTO_DEFENSE_CASTS {
                    return Some(super::foundry::FoundryRecipe::DefenseTurret);
                }
                if self.canopy.is_none() && self.canopy_casts < defense::MAX_AUTO_DEFENSE_CASTS {
                    return Some(super::foundry::FoundryRecipe::FoundryCanopy);
                }
            }
            for recipe in [
                super::foundry::FoundryRecipe::FrontPier,
                super::foundry::FoundryRecipe::RearPier,
                super::foundry::FoundryRecipe::TrussDeck,
                super::foundry::FoundryRecipe::HeavyTank,
            ] {
                if !self.recipe_part_exists(world, pad_origin, recipe, allow_repair) {
                    return Some(recipe);
                }
            }
            if self.scratch_ship {
                let tank_ready = self.tank.as_ref().is_some_and(|t| {
                    self.pad.mounted(world, &self.booster, t) && t.fuel() >= t.capacity() - 1e-4
                });
                if tank_ready
                    && !self.recipe_part_exists(
                        world,
                        pad_origin,
                        super::foundry::FoundryRecipe::StarshipCore,
                        allow_repair,
                    )
                {
                    return Some(super::foundry::FoundryRecipe::StarshipCore);
                }
            }
        }
        if base_needs_minerals {
            Some(super::foundry::FoundryRecipe::MineralIngot)
        } else {
            None
        }
    }

    pub(crate) fn recipe_part_exists(
        &self,
        world: &PhysicsWorld,
        pad_origin: Option<Vec2>,
        recipe: super::foundry::FoundryRecipe,
        allow_repair: bool,
    ) -> bool {
        let within_pad = |body, secured: bool| -> bool {
            let Some(pose) = world.motion(body) else {
                return false;
            };
            if !allow_repair || secured {
                return true;
            }
            pad_origin.is_none_or(|o| pose.position.distance_to(o) <= PART_LOST_DISTANCE)
        };
        match recipe {
            super::foundry::FoundryRecipe::FrontPier => {
                within_pad(self.pier.timber.body, self.pier.anchored(world))
            }
            super::foundry::FoundryRecipe::RearPier => self
                .rear_pier
                .is_some_and(|rear| within_pad(rear.timber.body, rear.anchored(world))),
            super::foundry::FoundryRecipe::TrussDeck => within_pad(
                self.pad.gantry_deck.body,
                world.connection_pose(self.deck_joint).is_some(),
            ),
            super::foundry::FoundryRecipe::HeavyTank => self.tank.as_ref().is_some_and(|t| {
                within_pad(t.body(), world.connection_pose(self.pad.clamp).is_some())
            }),
            super::foundry::FoundryRecipe::StarshipCore => self.starship_core.is_some_and(|core| {
                let secured = self
                    .tank
                    .as_ref()
                    .is_some_and(|t| self.pad.payload_mounted(world, t));
                within_pad(core.body, secured)
            }),
            super::foundry::FoundryRecipe::FoundryCanopy => self
                .canopy
                .as_ref()
                .is_some_and(|c| world.motion(c.body.body).is_some()),
            super::foundry::FoundryRecipe::DefenseTurret => self
                .turret
                .as_ref()
                .is_some_and(|t| within_pad(t.body.body, t.anchored(world))),
            super::foundry::FoundryRecipe::MineralIngot => false,
        }
    }

    pub(crate) fn burn(
        &mut self,
        pilot: Option<&SurfacePilot>,
        world: &mut PhysicsWorld,
        planet_center: Vec2,
        dt: f32,
    ) {
        if let Some(foundry) = &mut self.foundry {
            foundry.tick_flash();
        }
        if let Some(canopy) = &mut self.canopy {
            canopy.tick_flash();
        }
        if let Some(turret) = &mut self.turret {
            turret.tick_flash();
        }
        let held = std::mem::take(&mut self.trigger);
        let steer = std::mem::take(&mut self.steer);
        let Some(tank) = self.tank.as_mut() else {
            self.burning = false;
            return;
        };
        self.burning = if !held {
            false
        } else if let Some(flight) = &self.flight {
            // Releasing the valve or unlatching the harness in flight closes
            // the engine valve immediately without spending remaining fuel.
            self.burning && flight.fire(world, &mut self.booster, tank, steer, dt) > 0.0
        } else if let Some(body) = pilot.and_then(SurfacePilot::body) {
            self.flight = self
                .pad
                .ignite(body, world, &mut self.booster, tank, steer, dt);
            if self.flight.is_some()
                && let Some(pose) = world.motion(self.booster.body())
            {
                self.origin_radius = pose.position.distance_to(planet_center);
                self.apogee = 0.0;
                self.escaped = false;
            }
            self.flight.is_some()
        } else {
            false
        };
    }

    pub(crate) fn record_flight(
        &mut self,
        world: &PhysicsWorld,
        planet: &PlanetState,
        planet_vel: Vec2,
        dt: f32,
    ) {
        let Some(pose) = world.motion(self.booster.body()) else {
            return;
        };
        let rel_pos = pose.position - planet.position;
        let radius = rel_pos.length();
        if radius > 1e-4 && dt > 0.0 {
            let mu = crate::GRAVITY * planet.mass / dt;
            let rel_vel = pose.linear_velocity - planet_vel;
            self.speed = rel_vel.length();
            self.escape_speed = libm::sqrtf(2.0 * mu / radius);
            self.specific_energy = 0.5 * self.speed * self.speed - mu / radius;
            let outward = rel_vel.dot(rel_pos / radius);
            self.escaped = self.flight.is_some() && self.specific_energy > 0.0 && outward > 0.0;
        }
        if self.flight.is_some() {
            let h = radius - self.origin_radius;
            if h > self.apogee {
                self.apogee = h;
            }
            if self.scratch_ship && !self.boarded_once && !self.crash_recovered {
                let remaining = self.booster.remaining()
                    + self.tank.as_ref().map_or(0.0, PropellantTank::burn_seconds);
                let unharnessed = world.connection_pose(self.pad.harness).is_none();
                if !self.burning
                    && (remaining <= 1e-4 || unharnessed)
                    && h < 8.0
                    && self.speed < 1.5
                {
                    self.crash_settle_ticks = self.crash_settle_ticks.saturating_add(1);
                    if self.crash_settle_ticks >= 120 {
                        self.crash_recovered = true;
                    }
                } else {
                    self.crash_settle_ticks = 0;
                }
            }
        }
    }
}

impl SurfaceSortieState {
    /// Convert a freshly initialized multi-planet Spacewars match (at tick 0,
    /// after seeded atmospheres and planet water have been configured) into
    /// **Planetary Start**: every seat starts on foot atop an unbolted Field
    /// Foundry + rail sills + stranded crawler sled & heavy booster on its own
    /// orbiting homeworld beside a real exposed golden `ORE` outcrop, while its
    /// live Spacewars starship orbits cleanly overhead above the atmosphere.
    pub fn enable_planetary_start(&mut self) -> bool {
        assert_eq!(self.world.tick, 0, "enable planetary start before stepping");
        // Use the 1 m world-scale solver tolerance so 20 cm sills, 57 cm piers,
        // 3.10 m truss deck, and heavy booster contacts settle cleanly, and cap
        // rigid-weld Baumgarte softness so sub-millimeter `f32` quantization at
        // 1000–3500 m orbital coordinates never explodes during CCD substeps.
        self.world.physics.world.set_length_unit(1.0);
        self.world.physics.world.set_weld_softness(2000.0, 100.0);
        self.world.terrain.heavy_launches.clear();
        self.world.terrain.forward_outposts.clear();
        // Ensure every Planetary Start world has a clean orbital launch and
        // rendezvous Hill corridor clear of the Sun's corona and adjacent
        // planets (normal Ships-start Spacewars allows 10 m surface-to-surface
        // conjunctions where a passing R = 145 m giant pulls ~15.5 m/s² straight
        // off a smaller planet). Preserves every planet's radius, terrain,
        // lakes, atmospheres, spin, and orbital phase while keeping exact
        // Keplerian `orbit_omega`.
        if let Some(sun) = self.world.sun.as_mut() {
            const MIN_SUN_SURFACE_GAP: f32 = 180.0;
            const MIN_PLANET_SURFACE_GAP: f32 = 220.0;
            let mut min_inner_edge = sun.radius + super::solar::CORONA_WIDTH + MIN_SUN_SURFACE_GAP;
            let mut widened = false;
            for planet in &mut self.world.planets {
                let min_orbit = min_inner_edge + planet.radius;
                if planet.orbit_radius < min_orbit {
                    planet.orbit_radius = min_orbit;
                    widened = true;
                }
                min_inner_edge = planet.orbit_radius + planet.radius + MIN_PLANET_SURFACE_GAP;
            }
            if widened {
                let outer = self
                    .world
                    .planets
                    .iter()
                    .map(|p| p.orbit_radius + p.radius)
                    .fold(0.0_f32, f32::max)
                    .ceil() as u32;
                let new_universe = outer + super::profiles::FLIGHT_MARGIN;
                self.world.config.universe_radius = new_universe;
                self.world
                    .physics
                    .resize_world_boundary(new_universe as f32);
                let center = Vec2::splat(new_universe as f32);
                sun.position = center;
                let sun_mass = sun.mass;
                let _ = self.world.physics.world.set_pose(
                    physics::primary_body(physics::sun_entity()),
                    sun.position,
                    0.0,
                    false,
                );
                for (index, planet) in self.world.planets.iter_mut().enumerate() {
                    let dir = if planet.orbit_omega < 0.0 { -1.0 } else { 1.0 };
                    planet.orbit_omega = dir
                        * libm::sqrtf(
                            60.0 * crate::GRAVITY * sun_mass / planet.orbit_radius.powi(3),
                        );
                    planet.position =
                        center + Vec2::from_radians(planet.orbit_angle) * planet.orbit_radius;
                    let body = self.world.physics.planet_body(index);
                    let _ = self.world.physics.world.set_pose(
                        body,
                        planet.position,
                        planet.wrapper_angle,
                        true,
                    );
                }
                self.world.snap_planet_water_poses();
                self.world.physics.material_queries_dirty = true;
            }
        }
        // Ensure every neutral / non-homeworld planet in a Planetary Start
        // match also carries a natural dry golden `ORE` deposit so orbital
        // expansion to a second planet can mine and smelt locally. Runs via
        // pure terrain-grid scan before the single tick-0 query-pipeline
        // refresh and before any dynamic homeworld hardware is inserted so no
        // micro-step ever slams orbiting hardware against a stationary planet.
        let seat_count = self.player_count();
        let home_planets: Vec<usize> = (0..seat_count).map(|s| self.pilots[s].planet).collect();
        for planet_index in 0..self.world.planets.len() {
            if !home_planets.contains(&planet_index) {
                self.ensure_planetary_ore_deposit(planet_index);
            }
        }
        // Refresh Rapier's broad-phase query pipeline at tick 0 so
        // `material_ground_ray` sees the final terrain colliders (including
        // any lake basins or neutral ORE seams updated right before this call)
        // without advancing tick.
        if self.world.physics.material_queries_dirty {
            let _ = self.world.physics.world.step(1e-6);
            self.world.physics.material_queries_dirty = false;
        }

        // Scout/enrich all homeworld sites BEFORE inserting any dynamic
        // homeworld hardware so any fallback vein refresh micro-step cannot
        // disturb another seat's already-spawned foundry or sills.
        let mut seat_sites = Vec::with_capacity(seat_count);
        for seat in 0..seat_count {
            let planet_index = self.pilots[seat].planet;
            if planet_index >= self.world.planets.len() {
                return false;
            }
            let Some((pad_up, ore_quarry_x)) = self.scout_or_seed_planetary_site(planet_index)
            else {
                return false;
            };
            seat_sites.push((seat, planet_index, pad_up, ore_quarry_x));
        }
        for (seat, planet_index, pad_up, ore_quarry_x) in seat_sites {
            if !self.install_planetary_foundry_site(seat, planet_index, pad_up, ore_quarry_x) {
                return false;
            }
        }
        self.world.physics.material_queries_dirty = true;
        true
    }

    fn scout_or_seed_planetary_site(&mut self, planet_index: usize) -> Option<(Vec2, f32)> {
        let surface_radius =
            self.world.planets.get(planet_index)?.radius * BODY_BOUNDS_RADIUS_SCALE;
        let quarry_left = if surface_radius < 45.0 {
            -(surface_radius * 0.30).clamp(9.2, 11.8)
        } else {
            -11.8
        };
        if let Some((pad_up, quarry_x)) =
            find_isru_site_on_planet(self, planet_index, true, true, true)
        {
            // A fortified homeworld (`DefenseTurret` + `FoundryCanopy` + full
            // scratch gantry + tank + core + 2 fuel boulders) consumes 16–20
            // natural `ORE` cells plus 4–6 cells shielded under an anchored
            // turret's keepout zone. If a natural outcrop is a thin <24-cell
            // flake, deepen its existing bedrock seam cleanly (without altering
            // pad orientation, geometry, water basins, or `removed_cells`) so
            // fortified builders never run dry of golden ORE mid-construction.
            let frame = self.planet_frame(planet_index);
            let right = Vec2::new(pad_up.y, -pad_up.x);
            let local_up = pad_up.rotate_radians(-frame.angle);
            let local_right = right.rotate_radians(-frame.angle);
            let natural_ore_count = self
                .world
                .terrain
                .planets
                .get(&planet_index)
                .map(|terrain| {
                    let mut seen = std::collections::BTreeSet::new();
                    let base_r = self
                        .world
                        .physics
                        .material_ground_ray(
                            planet_index,
                            frame.position + pad_up * (surface_radius + 3.0),
                            -pad_up,
                            14.0,
                        )
                        .map_or(surface_radius, |h| (h.point - frame.position).dot(pad_up));
                    let lo = local_up * (base_r + 0.04);
                    for xi in 0..=36 {
                        let x = -16.0 + xi as f32 * 0.25;
                        for yi in 0..=38 {
                            let y = 0.2 - yi as f32 * 0.25;
                            let sample = lo + local_right * x + local_up * y;
                            if let Some(coord) = terrain.field.local_to_cell(sample)
                                && terrain
                                    .field
                                    .cell(coord)
                                    .is_some_and(|cell| cell.material == crate::terrain::ORE)
                            {
                                seen.insert((coord.x, coord.y));
                            }
                        }
                    }
                    seen.len()
                })
                .unwrap_or(0);
            if surface_radius >= 45.0 && natural_ore_count < 22 {
                let mut deepen_coords = Vec::new();
                if let Some(terrain) = self.world.terrain.planets.get(&planet_index) {
                    let ext_left = (quarry_left - 3.5).max(-15.5);
                    for xi in 0..=20 {
                        let x = ext_left + xi as f32 * ((-8.5 - ext_left) / 20.0);
                        let Some(hit) = self.world.physics.material_ground_ray(
                            planet_index,
                            frame.position + pad_up * (surface_radius + 3.0) + right * x,
                            -pad_up,
                            14.0,
                        ) else {
                            continue;
                        };
                        let hit_r = (hit.point - frame.position).dot(pad_up);
                        for d in 1..=6 {
                            let sample =
                                local_up * (hit_r - 0.35 - d as f32 * 0.65) + local_right * x;
                            if let Some(coord) = terrain.field.local_to_cell(sample)
                                && terrain.field.cell(coord).is_some_and(|cell| {
                                    cell.material != engine_terrain::MaterialId::VOID
                                        && cell.material != crate::terrain::ORE
                                })
                            {
                                deepen_coords.push(coord);
                            }
                        }
                    }
                }
                if !deepen_coords.is_empty()
                    && let Some(planet_terrain) = self.world.terrain.planets.get_mut(&planet_index)
                {
                    let _ = planet_terrain
                        .field
                        .replace_material(&deepen_coords, crate::terrain::ORE);
                    crate::terrain::refresh_planet_terrain(&mut self.world, planet_index);
                    if self.world.physics.material_queries_dirty {
                        let _ = self.world.physics.world.step(1e-6);
                        self.world.physics.material_queries_dirty = false;
                    }
                }
            }
            return Some((pad_up, quarry_x));
        }
        // Fallback when a generated planet lacks a dry 5-cell natural surface
        // ORE outcrop (e.g. a small or lake-heavy planet): pick the best dry
        // solid shelf and enrich existing bedrock cells in the quarry bank
        // (`[-11.5, -7.8]`) to natural golden `ORE` without altering terrain
        // geometry, water basins, or `removed_cells`.
        let frame = self.planet_frame(planet_index);
        let default_up = Vec2::new(0.8, 0.6).normalized();
        let mut chosen_up = None;
        for allow_water in [false, true] {
            for step in 0..73 {
                let pad_up = if step == 0 {
                    default_up
                } else {
                    let theta = (step - 1) as f32 * std::f32::consts::TAU / 72.0;
                    Vec2::new(libm::cosf(theta), libm::sinf(theta))
                };
                let right = Vec2::new(pad_up.y, -pad_up.x);
                if !allow_water
                    && site_overlaps_water(self, planet_index, frame, pad_up, right, surface_radius)
                {
                    continue;
                }
                let ray_at = |x: f32| {
                    self.world.physics.material_ground_ray(
                        planet_index,
                        frame.position + pad_up * (surface_radius + 3.0) + right * x,
                        -pad_up,
                        14.0,
                    )
                };
                let required_xs = [
                    quarry_left,
                    (quarry_left - 7.5) * 0.5,
                    -7.5,
                    -6.27,
                    -5.95,
                    -5.83,
                    -5.17,
                    -4.73,
                    -4.20,
                    -3.95,
                    -3.73,
                    -2.75,
                    -1.85,
                    -0.77,
                    -0.55,
                    -0.33,
                    0.0,
                    0.33,
                    0.55,
                    0.77,
                    1.45,
                    2.63,
                    2.85,
                    3.10,
                ];
                if required_xs.iter().all(|&x| ray_at(x).is_some()) {
                    chosen_up = Some(pad_up);
                    break;
                }
            }
            if chosen_up.is_some() {
                break;
            }
        }
        let pad_up = chosen_up?;
        let right = Vec2::new(pad_up.y, -pad_up.x);
        let local_up = pad_up.rotate_radians(-frame.angle);
        let local_right = right.rotate_radians(-frame.angle);
        let mut vein_coords = Vec::new();
        {
            let terrain = self.world.terrain.planets.get(&planet_index)?;
            let vein_left = if surface_radius < 24.0 {
                -(surface_radius * 0.68).clamp(10.6, 13.0)
            } else {
                quarry_left
            };
            let steps = if surface_radius < 24.0 {
                22usize
            } else {
                18usize
            };
            for xi in 0..=steps {
                let x = vein_left + xi as f32 * ((-7.2 - vein_left) / steps as f32);
                let Some(hit) = self.world.physics.material_ground_ray(
                    planet_index,
                    frame.position + pad_up * (surface_radius + 3.0) + right * x,
                    -pad_up,
                    14.0,
                ) else {
                    continue;
                };
                let hit_r = (hit.point - frame.position).dot(pad_up);
                let max_d = if x < -7.55 {
                    if surface_radius < 24.0 { 9 } else { 7 }
                } else {
                    4
                };
                for d in 0..=max_d {
                    let sample = local_up * (hit_r - 0.35 - d as f32 * 0.65) + local_right * x;
                    if let Some(coord) = terrain.field.local_to_cell(sample) {
                        vein_coords.push(coord);
                    }
                }
            }
        }
        if let Some(planet_terrain) = self.world.terrain.planets.get_mut(&planet_index) {
            let _ = planet_terrain
                .field
                .replace_material(&vein_coords, crate::terrain::ORE);
            crate::terrain::refresh_planet_terrain(&mut self.world, planet_index);
            if self.world.physics.material_queries_dirty {
                let _ = self.world.physics.world.step(1e-6);
                self.world.physics.material_queries_dirty = false;
            }
        }
        Some((pad_up, (quarry_left - 7.2) * 0.5))
    }

    fn install_planetary_foundry_site(
        &mut self,
        seat: usize,
        planet_index: usize,
        pad_up: Vec2,
        ore_quarry_x: f32,
    ) -> bool {
        let ids = LaunchSiteIds::for_seat(seat);
        let planet_radius = self.world.planets[planet_index].radius;
        let surface_radius = planet_radius * BODY_BOUNDS_RADIUS_SCALE;
        let atmo_height = self
            .world
            .atmospheres
            .get(planet_index)
            .map_or(0.0, |p| p.v1().height);
        // Keep the waiting starship above the atmosphere when orbital corridor
        // spacing permits, while clamping inside the clear corridor between
        // the Sun's heat corona and neighboring planets' orbital tracks.
        let mut max_safe_r = planet_radius + 88.0;
        let my_orbit_r = self.world.planets[planet_index].orbit_radius;
        if let Some(sun) = self.world.sun {
            let sun_clear = my_orbit_r - (sun.radius + super::solar::CORONA_WIDTH + 14.0);
            if sun_clear > planet_radius + 26.0 {
                max_safe_r = max_safe_r.min(sun_clear);
            }
        }
        for (other_idx, other) in self.world.planets.iter().enumerate() {
            if other_idx == planet_index {
                continue;
            }
            let gap = (other.orbit_radius - my_orbit_r).abs() - other.radius - 16.0;
            if gap > planet_radius + 26.0 {
                max_safe_r = max_safe_r.min(gap);
            }
        }
        let min_alt = (atmo_height + 28.0).max(52.0);
        let desired_alt = (surface_radius * 1.45).min(88.0 * 60.0 / surface_radius.max(30.0));
        let orbit_radius = (planet_radius + desired_alt.clamp(min_alt, 88.0))
            .min(max_safe_r)
            .max(planet_radius + 28.0);

        let frame = self.planet_frame(planet_index);
        let right = Vec2::new(pad_up.y, -pad_up.x);
        let left_sill_half = Vec2::new(2.05, SILL_HALF_Y);
        let right_sill_half = Vec2::new(1.50, SILL_HALF_Y);
        let sill_xs = [-VENT_HALF - left_sill_half.x, VENT_HALF + right_sill_half.x];
        let ray_at = |s: &SurfaceSortieState, x: f32| {
            s.world.physics.material_ground_ray(
                planet_index,
                frame.position + pad_up * (surface_radius + 3.0) + right * x,
                -pad_up,
                14.0,
            )
        };
        let left_shoes_x = [-3.95_f32, -0.55];
        let right_shoes_x = [0.55_f32, 2.85];
        let (Some(left_hit0), Some(_left_hit1)) =
            (ray_at(self, left_shoes_x[0]), ray_at(self, left_shoes_x[1]))
        else {
            return false;
        };
        let (Some(_right_hit0), Some(right_hit1)) = (
            ray_at(self, right_shoes_x[0]),
            ray_at(self, right_shoes_x[1]),
        ) else {
            return false;
        };
        let crest_xs = [
            -4.20_f32, -3.75, -2.75, -1.85, -0.75, -0.55, 0.0, 0.55, 0.75, 1.45, 2.75, 3.10,
        ];
        let mut base_r = f32::NEG_INFINITY;
        for x in crest_xs {
            let Some(hit) = ray_at(self, x) else {
                return false;
            };
            base_r = base_r.max((hit.point - frame.position).dot(pad_up));
        }
        base_r += 0.04;
        let pad_origin = frame.position + pad_up * base_r;
        let pad_angle = rotation_for_direction(pad_up);
        let upright_angle = libm::atan2f(pad_up.y, pad_up.x);
        let pad_local_origin = (pad_origin - frame.position).rotate_radians(-frame.angle);
        let pad_local_up = pad_up.rotate_radians(-frame.angle);

        let shoe_drop = |s: &SurfaceSortieState, shoe_x: f32, base_r: f32| -> Option<f32> {
            let mut max_rock_r = f32::NEG_INFINITY;
            for dx in [-0.22_f32, -0.11, 0.0, 0.11, 0.22] {
                let hit = ray_at(s, shoe_x + dx)?;
                max_rock_r = max_rock_r.max((hit.point - frame.position).dot(pad_up));
            }
            Some((base_r - max_rock_r).max(0.015))
        };
        let (Some(ld0), Some(ld1)) = (
            shoe_drop(self, left_shoes_x[0], base_r),
            shoe_drop(self, left_shoes_x[1], base_r),
        ) else {
            return false;
        };
        let (Some(rd0), Some(rd1)) = (
            shoe_drop(self, right_shoes_x[0], base_r),
            shoe_drop(self, right_shoes_x[1], base_r),
        ) else {
            return false;
        };
        let Some(left_sill) = insert_cribbed_sill(
            self,
            ids.left_sill,
            left_sill_half,
            pad_origin + right * sill_xs[0] + pad_up * SILL_HALF_Y,
            pad_angle,
            frame,
            &[
                (left_shoes_x[0] - sill_xs[0], ld0),
                (left_shoes_x[1] - sill_xs[0], ld1),
            ],
        ) else {
            return false;
        };
        let Some(right_sill) = insert_cribbed_sill(
            self,
            ids.right_sill,
            right_sill_half,
            pad_origin + right * sill_xs[1] + pad_up * SILL_HALF_Y,
            pad_angle,
            frame,
            &[
                (right_shoes_x[0] - sill_xs[1], rd0),
                (right_shoes_x[1] - sill_xs[1], rd1),
            ],
        ) else {
            return false;
        };
        let left_peg = TimberPeg {
            timber: left_sill,
            support: left_hit0.collider,
            foot: JointId::new(ids.left_sill, JointRole::PRIMARY),
        };
        let right_peg = TimberPeg {
            timber: right_sill,
            support: right_hit1.collider,
            foot: JointId::new(ids.right_sill, JointRole::PRIMARY),
        };
        let sill_chocks = [None, None];

        use super::foundry::{FOUNDRY_HALF, FOUNDRY_X, FieldFoundry};
        let f_shoes_x = [FOUNDRY_X - 0.55, FOUNDRY_X + 0.55];
        let (Some(f_hit0), Some(_f_hit1)) =
            (ray_at(self, f_shoes_x[0]), ray_at(self, f_shoes_x[1]))
        else {
            return false;
        };
        let (Some(fd0), Some(fd1)) = (
            shoe_drop(self, f_shoes_x[0], base_r),
            shoe_drop(self, f_shoes_x[1], base_r),
        ) else {
            return false;
        };
        let Some(hearth) = insert_cribbed_sill(
            self,
            ids.foundry,
            FOUNDRY_HALF,
            pad_origin + right * FOUNDRY_X + pad_up * SILL_HALF_Y,
            pad_angle,
            frame,
            &[
                (f_shoes_x[0] - FOUNDRY_X, fd0),
                (f_shoes_x[1] - FOUNDRY_X, fd1),
            ],
        ) else {
            return false;
        };
        let foundry = FieldFoundry::new(
            TimberPeg {
                timber: hearth,
                support: f_hit0.collider,
                foot: JointId::new(ids.foundry, JointRole::PRIMARY),
            },
            f_shoes_x,
        );

        let gantry_top = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
        let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
        let deck_half = Vec2::new(1.55, deck_h);
        let front_placeholder = LooseWood {
            body: physics::primary_body(ids.gantry_pier),
            half: SCRATCH_PIER_HALF,
            rounded: false,
        };
        let rear_placeholder = LooseWood {
            body: physics::primary_body(ids.gantry_pier_rear),
            half: SCRATCH_PIER_HALF,
            rounded: false,
        };
        let deck_placeholder = LooseWood {
            body: physics::primary_body(ids.gantry_deck),
            half: deck_half,
            rounded: false,
        };
        let pier_peg = TimberPeg {
            timber: front_placeholder,
            support: solid(left_sill),
            foot: JointId::new(ids.gantry_pier, JointRole::PRIMARY),
        };
        let rear_pier = Some(TimberPeg {
            timber: rear_placeholder,
            support: solid(left_sill),
            foot: JointId::new(ids.gantry_pier_rear, JointRole::PRIMARY),
        });
        let deck_joint = JointId::new(ids.gantry_deck, JointRole::PRIMARY);
        let rear_deck_joint = Some(JointId::new(ids.gantry_deck, JointRole::new(1)));

        let sled_pos =
            pad_origin + right * FIELD_SLED_START_X + pad_up * (SILL_TOP + SLED_SKID_HALF_Y);
        let Some(sled) = CrawlerSled::insert(
            &mut self.world.physics.world,
            ids.sled,
            BodyMotion {
                position: sled_pos,
                angle: pad_angle,
                linear_velocity: motion::point_velocity(frame, sled_pos),
                angular_velocity: frame.angular_velocity,
            },
        ) else {
            return false;
        };
        let booster_pos = pad_origin
            + right * FIELD_SLED_START_X
            + pad_up * (SILL_TOP + SLED_DECK_HEIGHT + ThrusterSpec::HEAVY.half.x);
        let Some(booster) = Thruster::insert_with_spec(
            &mut self.world.physics.world,
            ids.booster,
            BodyMotion {
                position: booster_pos,
                angle: upright_angle,
                linear_velocity: motion::point_velocity(frame, booster_pos),
                angular_velocity: frame.angular_velocity,
            },
            ThrusterSpec::HEAVY,
            0.0,
        ) else {
            return false;
        };
        // On orbiting match planets, world-space velocity (~10-25 m/s) exceeds
        // the 3 cm sled skid thickness and triggers false Rapier CCD clamps.
        let _ = self.world.physics.world.set_ccd_enabled(sled.body(), false);
        let _ = self
            .world
            .physics
            .world
            .set_ccd_enabled(booster.body(), false);
        // Pin the low-friction (0.10) crawler sled to `right_sill` with a real
        // removable transit chock so rival-planet tidal gravity cannot drift
        // the unguarded 265 kg sled down the rails during multi-minute foundry
        // construction; gripping the sled handle releases the chock.
        let chock_id = JointId::new(ids.sled, JointRole::new(2));
        let sled_chock = self
            .world
            .physics
            .world
            .insert_connection(
                chock_id,
                ConnectionSpec {
                    root_body: right_sill.body,
                    body: sled.body(),
                    root: sled_pos,
                    axis: pad_up,
                    connection: Connection::new(HULL, Beam::new(0.25, 0.25, 0.10))
                        .expect("valid sled transit chock"),
                    bends: false,
                },
            )
            .is_ok()
            .then_some(chock_id);

        let spec = SurfaceSortieState::spec();
        let owner = self.pilots[seat].owner;
        let pilot_id = pilot_physics_id(owner);
        let pilot_pos =
            pad_origin + right * FOUNDRY_X + pad_up * (SILL_TOP + spec.half_height() + 0.02);
        let Some(mut body) = SpacelingAssembly::insert(
            &mut self.world.physics.world,
            pilot_id,
            pilot_pos,
            pad_angle,
            spec,
        ) else {
            return false;
        };
        assert!(body.equip_jetpack(1.0));
        let _ = self.world.physics.world.set_ccd_enabled(body.body(), false);
        self.world.physics.world.set_velocity(
            body.body(),
            motion::point_velocity(frame, pilot_pos),
            frame.angular_velocity,
            true,
        );
        self.pilots[seat].jetpack_charge = Some(1.0);
        self.pilots[seat].set_on_foot(body);
        self.pilots[seat].facing = 1.0;
        self.pilots[seat].controls_armed = true;

        // Zero pre-placed starship in orbit: the seat begins with no live ship
        // and must forge, mount, and launch its 45 kg StarshipCore through the
        // atmosphere before commissioning a live Spacewars starship in space.
        let vehicle = self.pilots[seat].vehicle.0;
        {
            let ship = &mut self.world.ships[vehicle];
            ship.dead = true;
            ship.fragmented = true;
            ship.life = 0.0;
            ship.form = ShipForm::Ship;
            ship.set_thrust(0.0);
            ship.set_turn(0.0);
            ship.set_brake(0.0);
            ship.set_laser(false);
            ship.set_cannon(false);
            ship.exhaust_trails.clear();
            ship.thrusters = None;
        }
        self.world
            .physics
            .reconcile_surface_vehicle(vehicle, &self.world.ships[vehicle]);
        self.pilots[seat].landing = LandingTelemetry::default();

        let deploy_altitude = (atmo_height + 16.0)
            .max(40.0)
            .min((orbit_radius - planet_radius - 6.0).max(36.0));
        let core_placeholder = LooseWood {
            body: physics::primary_body(ids.starship_core),
            half: super::foundry::STARSHIP_CORE_HALF,
            rounded: false,
        };
        let core_clamp = JointId::new(ids.starship_core, JointRole::PRIMARY);
        let pad = HeavyLaunchPad {
            sled,
            sled_support: solid(right_sill),
            sled_lock: JointId::new(ids.sled, JointRole::PRIMARY),
            gantry_deck: deck_placeholder,
            clamp: JointId::new(ids.booster, JointRole::PRIMARY),
            harness: JointId::new(pilot_id, JointRole::new(31)),
            payload: Some(PayloadStage {
                body: core_placeholder,
                clamp: core_clamp,
            }),
        };
        let origin_radius = booster_pos.distance_to(frame.position);
        self.world.terrain.heavy_launches.push(HeavyLaunch {
            owner: seat,
            planet: planet_index,
            ids,
            surface_radius,
            orbit_radius,
            deploy_altitude,
            boarded_once: false,
            scratch_ship: true,
            crash_settle_ticks: 0,
            crash_recovered: false,
            sills: [left_peg, right_peg],
            pier: pier_peg,
            rear_pier,
            deck_joint,
            rear_deck_joint,
            pad,
            sled_chock,
            sill_chocks,
            booster,
            tank: None,
            starship_core: None,
            foundry: Some(foundry),
            canopy: None,
            turret: None,
            canopy_casts: 0,
            turret_casts: 0,
            feedstock: Vec::new(),
            flight: None,
            orbital_target: false,
            field_prep: true,
            isru_mode: true,
            scratch_pad: true,
            ore_quarry_x,
            mined_ore_cells: 0,
            total_ore_cells_mined: 0,
            ore_spawned_total: 0,
            ore_boulders: std::collections::BTreeSet::new(),
            pad_local_origin,
            pad_local_up,
            sill_anchor_xs: [-2.45, 2.35],
            sill_anchor_target: None,
            sill_anchor_elapsed: 0.0,
            sill_anchor_hand: None,
            pad_build_target: None,
            pad_build_elapsed: 0.0,
            pad_build_hand: None,
            tool: Fastening::default(),
            trigger: false,
            steer: 0.0,
            burning: false,
            origin_radius,
            apogee: 0.0,
            speed: 0.0,
            escape_speed: 0.0,
            specific_energy: 0.0,
            escaped: false,
        });
        true
    }

    pub fn has_heavy_launch_for(&self, player: usize) -> bool {
        self.world.terrain.heavy_launch(player).is_some()
    }

    pub fn is_planetary_start(&self) -> bool {
        self.combat_enabled() && !self.world.terrain.heavy_launches.is_empty()
    }

    /// True while a Planetary Start seat has not yet achieved its first
    /// scratch-built spaceflight (and has not crashed a first launch), gating
    /// surface ship recovery so a pilot cannot skip building & launching.
    pub(super) fn awaiting_scratch_launch(&self, player: usize) -> bool {
        self.world
            .terrain
            .heavy_launch(player)
            .is_some_and(|h| h.scratch_ship && !h.boarded_once && !h.crash_recovered)
    }

    /// True when `player`'s scratch-built `StarshipCore` has climbed clear of
    /// its homeworld's atmosphere under real rocket thrust and is ready for
    /// stage separation and live Spacewars starship commissioning (`X / B`).
    pub(super) fn scratch_deploy_ready(&self, player: usize) -> bool {
        let Some(heavy) = self.world.terrain.heavy_launch(player) else {
            return false;
        };
        if !heavy.scratch_ship || heavy.boarded_once || heavy.flight.is_none() {
            return false;
        }
        let Some(core) = heavy.starship_core else {
            return false;
        };
        let Some(tank) = heavy.tank.as_ref() else {
            return false;
        };
        let Some(pilot) = self.pilots.get(player).and_then(SurfacePilot::body) else {
            return false;
        };
        let world = &self.world.physics.world;
        if !heavy.pad.payload_mounted(world, tank) || !heavy.pad.harnessed(pilot, world, tank) {
            return false;
        }
        let Some(core_pose) = world.motion(core.body) else {
            return false;
        };
        let planet = &self.world.planets[heavy.planet];
        let rel_pos = core_pose.position - planet.position;
        let radius = rel_pos.length().max(1.0);
        let altitude = radius - planet.radius;
        if altitude < heavy.deploy_altitude {
            return false;
        }
        let planet_vel = self.planet_frame(heavy.planet).linear_velocity;
        let rel_vel = core_pose.linear_velocity - planet_vel;
        let radial_v = rel_vel.dot(rel_pos / radius);
        let dt = STEP.as_secs_f32();
        let mu = crate::GRAVITY * planet.mass / dt;
        let v_circ = libm::sqrtf(mu / radius);
        radial_v >= -4.0 || rel_vel.length() >= 0.45 * v_circ
    }

    /// Separate the forged `45 kg` `StarshipCore` from the spent `HeavyBooster`
    /// + `HeavyTank` lower stage in vacuum space, leaving the spent lower stage
    /// drifting physically behind while commissioning `player`'s live armed
    /// Spacewars starship at exact flight heading and momentum.
    pub(super) fn try_deploy_scratch_starship(&mut self, player: usize) -> bool {
        if !self.scratch_deploy_ready(player) {
            return false;
        }
        let Some((
            planet_index,
            core_id,
            core_clamp,
            harness_id,
            booster_body,
            tank_body,
            core_pose,
            axis,
            tank_top,
        )) = self.world.terrain.heavy_launch(player).and_then(|heavy| {
            let core = heavy.starship_core?;
            let stage = heavy.pad.payload?;
            let tank = heavy.tank.as_ref()?;
            let world = &self.world.physics.world;
            let booster_pose = world.motion(heavy.booster.body())?;
            let core_pose = world.motion(core.body)?;
            let tank_pose = world.motion(tank.body())?;
            let axis = Vec2::from_radians(booster_pose.angle).normalized();
            let tank_top = tank_pose.position + axis * tank.spec().half.x;
            Some((
                heavy.planet,
                heavy.ids.starship_core,
                stage.clamp,
                heavy.pad.harness,
                heavy.booster.body(),
                tank.body(),
                core_pose,
                axis,
                tank_top,
            ))
        })
        else {
            return false;
        };

        let v_core = core_pose.linear_velocity;
        let ship_center = tank_top + axis * 5.0;

        // Release stage-separation clamp & harness and impart a real backward
        // separation delta-v onto the spent HeavyBooster + HeavyTank lower stage.
        let _ = self.world.physics.world.remove_connection(core_clamp);
        let _ = self.world.physics.world.remove_connection(harness_id);
        let _ = self
            .world
            .physics
            .world
            .apply_velocity_delta(booster_body, -axis * 2.5, true);
        let _ = self
            .world
            .physics
            .world
            .apply_velocity_delta(tank_body, -axis * 2.5, true);

        // Remove the external StarshipCore rigid body and external pilot body,
        // transferring the pilot inside the newly commissioned starship.
        self.world.physics.world.remove_entity(core_id);
        self.world.terrain.wood.remove(&core_id);
        let body = self.pilots[player]
            .board(Occupancy::Ship)
            .expect("pilot on foot during scratch starship deployment");
        if let Some(pack) = body.jetpack() {
            self.pilots[player].jetpack_charge = Some(pack.charge);
        }
        self.world
            .physics
            .world
            .remove_entity(pilot_physics_id(self.pilots[player].owner));

        // Commission live armed Spacewars Starship at exact flight velocity.
        let vehicle = self.pilots[player].vehicle.0;
        let mut ship = self.replacement_ship(player);
        ship.position = ship_center - SHIP_PIVOT;
        ship.rotation_radians = rotation_for_direction(axis);
        ship.direction = axis;
        ship.velocity = v_core;
        ship.omega = 0.0;
        ship.dead = false;
        ship.life = ship.life_max;
        ship.form = ShipForm::Ship;
        self.world.ships[vehicle] = ship;
        self.world
            .physics
            .reconcile_surface_vehicle(vehicle, &self.world.ships[vehicle]);
        let ship_body = self.world.physics.ship_body(vehicle);
        if let Some(origin_vel) = self
            .world
            .physics
            .world
            .velocity_at_point(ship_body, ship_center)
        {
            let _ =
                self.world
                    .physics
                    .world
                    .apply_velocity_delta(ship_body, v_core - origin_vel, true);
        }
        if let Some(motion) = self.world.physics.world.motion(ship_body) {
            self.world.ships[vehicle].velocity = motion.linear_velocity;
        }

        let pilot = &mut self.pilots[player];
        pilot.planet = planet_index;
        pilot.landing = LandingTelemetry::default();
        pilot.landing.phase = LandingPhase::Flying;
        pilot.controls_armed = false;
        pilot.outpost_kit_loaded = true;
        if let Some(heavy) = self.world.terrain.heavy_launch_mut(player) {
            heavy.boarded_once = true;
            heavy.burning = false;
            heavy.starship_core = None;
        }
        self.world.physics.material_queries_dirty = true;
        true
    }

    pub fn is_crewed_escape_trial(&self) -> bool {
        !self.combat_enabled() && !self.world.terrain.heavy_launches.is_empty()
    }

    pub fn is_crewed_rendezvous_trial(&self) -> bool {
        !self.combat_enabled()
            && self
                .world
                .terrain
                .heavy_launch(0)
                .is_some_and(|h| h.orbital_target && !h.field_prep)
    }

    pub fn is_field_rescue_trial(&self) -> bool {
        !self.combat_enabled()
            && self
                .world
                .terrain
                .heavy_launch(0)
                .is_some_and(|h| h.field_prep && !h.isru_mode)
    }

    pub fn is_isru_rescue_trial(&self) -> bool {
        !self.combat_enabled()
            && self
                .world
                .terrain
                .heavy_launch(0)
                .is_some_and(|h| h.field_prep && h.isru_mode && !h.scratch_pad)
    }

    pub fn is_scratch_pad_trial(&self) -> bool {
        !self.combat_enabled()
            && self
                .world
                .terrain
                .heavy_launch(0)
                .is_some_and(|h| h.scratch_pad)
    }

    pub fn is_foundry_trial(&self) -> bool {
        !self.combat_enabled()
            && self
                .world
                .terrain
                .heavy_launch(0)
                .is_some_and(|h| h.foundry.is_some())
    }

    pub fn has_foundry_for(&self, player: usize) -> bool {
        self.world
            .terrain
            .heavy_launch(player)
            .is_some_and(|h| h.foundry.is_some())
    }

    /// Manually cycle the Field Foundry's active casting mold recipe for seat `0`.
    pub fn cycle_foundry_recipe(&mut self) -> Option<super::foundry::FoundryRecipe> {
        self.cycle_foundry_recipe_for(0)
    }

    pub fn has_anchored_foundry_on(&self, planet: usize, player: usize) -> bool {
        let home_anchored = self.world.terrain.heavy_launches.iter().any(|heavy| {
            heavy.planet == planet
                && self.world.same_side(heavy.owner, player)
                && heavy
                    .foundry
                    .as_ref()
                    .is_some_and(|f| f.anchored(&self.world.physics.world))
        });
        home_anchored
            || self.world.terrain.forward_outposts.iter().any(|outpost| {
                outpost.planet == planet
                    && self.world.same_side(outpost.owner, player)
                    && outpost.foundry.anchored(&self.world.physics.world)
            })
    }

    pub(super) fn rival_in_orbit_for(&self, player: usize) -> bool {
        self.combat_enabled()
            && self.pilots.iter().enumerate().any(|(seat, other_pilot)| {
                !self.world.same_side(player, seat)
                    && other_pilot.aboard_ship()
                    && !self.world.ships[other_pilot.vehicle.0].dead
                    && self.world.ships[other_pilot.vehicle.0].form == ShipForm::Ship
            })
    }

    /// Manually cycle the Field Foundry's active casting mold recipe for `player`.
    pub fn cycle_foundry_recipe_for(
        &mut self,
        player: usize,
    ) -> Option<super::foundry::FoundryRecipe> {
        if let Some(recipe) = self.cycle_forward_outpost_recipe_for(player) {
            return Some(recipe);
        }
        let pad_origin = self.heavy_pad_pose_for(player).map(|(o, _, _)| o);
        let allow_repair = self.combat_enabled();
        let owner = self.pilots.get(player)?.owner;
        let planet = self.world.terrain.heavy_launch(player)?.planet;
        let base_needs_minerals = self.base_needs_minerals_for(planet, owner);
        let rival_in_orbit = self.rival_in_orbit_for(player);
        let world = &self.world.physics.world;
        let heavy = self.world.terrain.heavy_launch_mut(player)?;
        let fallback = heavy
            .active_foundry_recipe(
                world,
                pad_origin,
                allow_repair,
                base_needs_minerals,
                rival_in_orbit,
            )
            .unwrap_or(super::foundry::FoundryRecipe::FrontPier);
        let foundry = heavy.foundry.as_mut()?;
        Some(foundry.cycle_recipe_for(fallback, allow_repair))
    }

    /// Hand off the Field Foundry in-situ fabrication + orbital rescue mission
    /// to `FoundryLauncher` for seat `0` without mutating physics.
    pub fn foundry_controller(&self) -> Option<FoundryLauncher> {
        FoundryLauncher::resume_for(self, 0)
    }

    /// Hand off the Field Foundry in-situ fabrication + orbital rescue mission
    /// to `FoundryLauncher` for `player` without mutating physics.
    pub fn foundry_controller_for(&self, player: usize) -> Option<FoundryLauncher> {
        FoundryLauncher::resume_for(self, player)
    }

    /// Hand off the Field Foundry mission for `player` with an explicit
    /// strategic [`PlanetaryDoctrine`] playstyle.
    pub fn foundry_controller_for_with_doctrine(
        &self,
        player: usize,
        doctrine: PlanetaryDoctrine,
    ) -> Option<FoundryLauncher> {
        FoundryLauncher::resume_for_with_doctrine(self, player, doctrine)
    }

    /// Compute one 60 Hz action packet from `FoundryLauncher` using only
    /// ordinary surface, mining, grip, tool, valve, transfer, and ship controls.
    pub fn foundry_actions(&self, launcher: &mut FoundryLauncher) -> Option<Vec<Action>> {
        launcher.actions(self)
    }

    /// Hand off the field-engineered orbital rescue mission (anchor both rail
    /// sills -> excavate trench -> assemble & launch -> orbital EVA boarding)
    /// to `FieldRescueLauncher` without mutating physics.
    pub fn field_rescue_controller(&self) -> Option<FieldRescueLauncher> {
        FieldRescueLauncher::resume(self)
    }

    /// Compute one 60 Hz action packet from `FieldRescueLauncher` using only
    /// ordinary surface, mining, tool, valve, transfer, and ship controls.
    pub fn field_rescue_actions(&self, launcher: &mut FieldRescueLauncher) -> Option<Vec<Action>> {
        launcher.actions(self)
    }

    /// Hand off the full ISRU planetary rescue mission (anchor sills -> dig
    /// blast trench -> airlift salvaged tank -> mine golden `ORE` boulders ->
    /// airlift ore -> assemble & fuel -> orbital EVA starship boarding) to
    /// `IsruRescueLauncher` without mutating physics.
    pub fn isru_rescue_controller(&self) -> Option<IsruRescueLauncher> {
        IsruRescueLauncher::resume_for(self, 0)
    }

    /// Compute one 60 Hz action packet from `IsruRescueLauncher` using only
    /// ordinary surface, mining, grip, tool, valve, transfer, and ship controls.
    pub fn isru_rescue_actions(&self, launcher: &mut IsruRescueLauncher) -> Option<Vec<Action>> {
        launcher.actions(self)
    }

    /// Hand off the from-scratch launch pad construction + ISRU planetary
    /// rescue mission (anchor sills -> erect & bolt both 72 kg piers ->
    /// incrementally launch & bolt 3.10 m truss deck -> mine blast trench ->
    /// airlift tank -> mine & airlift golden ORE -> assemble, launch, EVA &
    /// board starship) to `ScratchPadLauncher` without mutating physics.
    pub fn scratch_pad_controller(&self) -> Option<ScratchPadLauncher> {
        ScratchPadLauncher::resume_for(self, 0)
    }

    /// Compute one 60 Hz action packet from `ScratchPadLauncher` using only
    /// ordinary surface, mining, grip, tool, valve, transfer, and ship controls.
    pub fn scratch_pad_actions(&self, launcher: &mut ScratchPadLauncher) -> Option<Vec<Action>> {
        launcher.actions(self)
    }

    pub(super) fn heavy_gantry_top(&self) -> f32 {
        SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002
    }

    pub(super) fn heavy_grip_ready_for(&self, player: usize, collider: ColliderId) -> bool {
        let Some(pilot) = self.pilots.get(player) else {
            return false;
        };
        let Some(body) = pilot.body() else {
            return false;
        };
        body.grip_point(&self.world.physics.world, collider, pilot.facing)
            .is_some()
    }

    /// Return the world position and pad-local `(x, y)` of the shallowest
    /// intact natural golden `ORE` cell in `player`'s planet's left quarry zone.
    pub(super) fn nearest_surface_ore_cell_for(&self, player: usize) -> Option<(Vec2, Vec2)> {
        let heavy = self.world.terrain.heavy_launch(player)?;
        let terrain = self.world.terrain.planets.get(&heavy.planet)?;
        let (pad_origin, pad_up, pad_right) = self.heavy_pad_pose_for(player)?;
        let frame = self.planet_frame(heavy.planet);
        let local_origin = (pad_origin - frame.position).rotate_radians(-frame.angle);
        let local_up = pad_up.rotate_radians(-frame.angle);
        let local_right = pad_right.rotate_radians(-frame.angle);

        let turret_keepout_x = heavy.turret.as_ref().and_then(|t| {
            t.anchored(&self.world.physics.world).then(|| {
                let pos = self.world.physics.world.motion(t.body.body)?.position;
                Some((pos - pad_origin).dot(pad_right))
            })?
        });
        let preserve_turret_apron = heavy.scratch_ship
            && (heavy.turret.is_some()
                || heavy.foundry.as_ref().is_some_and(|f| {
                    f.selected_recipe == Some(super::foundry::FoundryRecipe::DefenseTurret)
                })
                || (self.rival_in_orbit_for(player) && heavy.tank.is_none()));
        let (x_start, x_steps, x_max) = if heavy.foundry.is_some() {
            if heavy.surface_radius < 45.0 {
                let left = if preserve_turret_apron {
                    -(heavy.surface_radius * 0.48).clamp(13.5, 15.5)
                } else {
                    -(heavy.surface_radius * 0.30).clamp(9.2, 12.5)
                };
                let right_lim = if preserve_turret_apron {
                    -8.15_f32
                } else {
                    -7.2_f32
                };
                let steps = (((right_lim - left) / 0.25).round() as usize).max(8);
                (left, steps, right_lim)
            } else {
                let left = if preserve_turret_apron {
                    -16.0_f32
                } else {
                    -12.5_f32
                };
                let right_lim = if preserve_turret_apron {
                    if heavy.surface_radius < 55.0 {
                        -8.15_f32
                    } else {
                        -8.70_f32
                    }
                } else {
                    -7.5_f32
                };
                let steps = if preserve_turret_apron {
                    32usize
                } else {
                    20usize
                };
                (left, steps, right_lim)
            }
        } else {
            (-9.5_f32, 20usize, -5.6_f32)
        };
        let (keepout_scan, keepout_cell) = if heavy.surface_radius < 55.0 {
            (0.58_f32, 0.85_f32)
        } else {
            (1.00_f32, 1.20_f32)
        };
        let max_yi = if preserve_turret_apron { 38 } else { 24 };
        let scan_zone = |x_start: f32,
                         x_steps: usize,
                         x_max: f32,
                         depth_steps: usize,
                         allow_wet: bool| {
            let mut best: Option<(f32, Vec2, Vec2)> = None;
            for xi in 0..=x_steps {
                let x = x_start + xi as f32 * 0.25;
                if x > x_max || turret_keepout_x.is_some_and(|tx| (x - tx).abs() < keepout_scan) {
                    continue;
                }
                let mut rock_overburden = 0u32;
                let mut last_rock_coord = None;
                for yi in 0..=depth_steps {
                    let y = 0.2 - yi as f32 * 0.25;
                    let sample = local_origin + local_right * x + local_up * y;
                    let Some(coord) = terrain.field.local_to_cell(sample) else {
                        continue;
                    };
                    let Some(cell) = terrain.field.cell(coord) else {
                        continue;
                    };
                    if cell.material == engine_terrain::MaterialId::VOID {
                        continue;
                    }
                    if cell.material != crate::terrain::ORE {
                        if !heavy.foundry.is_some() || last_rock_coord != Some(coord) {
                            rock_overburden += 1;
                            last_rock_coord = Some(coord);
                        }
                        continue;
                    }
                    let cell_local = terrain.field.cell_center(coord);
                    let cell_world = frame.position + cell_local.rotate_radians(frame.angle);
                    let rel = cell_world - pad_origin;
                    let pad_loc = Vec2::new(rel.dot(pad_right), rel.dot(pad_up));
                    if pad_loc.x > x_max
                        || turret_keepout_x.is_some_and(|tx| (pad_loc.x - tx).abs() < keepout_cell)
                    {
                        continue;
                    }
                    // Check both the rock cell itself and the headspace right
                    // above it (strict zero margin) so genuinely submerged
                    // lakebed / flooded quarry-pit cells are skipped whenever
                    // dry quarry ORE remains, without shifting dry/damp banks.
                    let wet = self.world.is_world_point_wet(heavy.planet, cell_world, 0.0)
                        && self.world.is_world_point_wet(
                            heavy.planet,
                            cell_world + pad_up * 0.55,
                            0.0,
                        );
                    if wet && !allow_wet {
                        continue;
                    }
                    // Strongly prefer exposed surface ORE (zero rock overburden)
                    // near the quarry center for clean, shallow bench cuts. In
                    // foundry mode score by true radial depth below the planet's
                    // surface (compensating for planetary curvature over
                    // `[-12.5, -7.5]`) so mining strip-mines shallow surface seams
                    // horizontally instead of drilling one deep vertical shaft.
                    let wet_penalty = if wet { 200.0 } else { 0.0 };
                    let score = if heavy.foundry.is_some() {
                        let radial_depth = (heavy.surface_radius - cell_local.length()).max(0.0);
                        let deep_penalty = (radial_depth - 1.55).max(0.0) * 18.0;
                        radial_depth * 9.0
                            + deep_penalty
                            + (pad_loc.x - heavy.ore_quarry_x).abs() * 0.12
                            + rock_overburden as f32 * 10.0
                            + wet_penalty
                    } else {
                        (pad_loc.x - heavy.ore_quarry_x).abs() * 0.35 - pad_loc.y * 1.4
                            + rock_overburden as f32 * 2.5
                            + wet_penalty
                    };
                    if best.is_none_or(|(b, _, _)| score < b) {
                        best = Some((score, cell_world, pad_loc));
                    }
                    break;
                }
            }
            best
        };
        let search_pass = |allow_wet: bool| {
            let mut best = scan_zone(x_start, x_steps, x_max, max_yi, allow_wet);
            // If a fortified planet exhausted every ORE cell left of the turret
            // apron, fall back to surviving ORE up to `-7.2 m` while still honoring
            // `turret_keepout_x` around the anchored turret.
            if best.is_none() && preserve_turret_apron && heavy.turret.is_some() && x_max < -7.2 {
                let fallback_steps = (((-7.2 - x_start) / 0.25).round() as usize).max(x_steps);
                best = scan_zone(x_start, fallback_steps, -7.2, max_yi, allow_wet);
            }
            // If a Fortifier (which smelts 8–9 castings while protecting its turret
            // footing) or bombarded quarry mined out the primary shallow bench,
            // first scan horizontally along the shallow surface bench (so boulders
            // never calve into unclimbable 8–9 m vertical shafts), and only deepen
            // as a last resort while still protecting the turret anchor.
            if best.is_none() && heavy.foundry.is_some() {
                let wide_left = if heavy.turret.is_some() {
                    -21.5_f32
                } else {
                    -15.5_f32
                };
                let wide_right = if preserve_turret_apron {
                    -6.8_f32
                } else {
                    -6.5_f32
                };
                let wide_steps = (((wide_right - wide_left) / 0.25).round() as usize).max(24);
                best = scan_zone(wide_left, wide_steps, wide_right, max_yi, allow_wet);
                if best.is_none() {
                    best = scan_zone(wide_left, wide_steps, wide_right, 52, allow_wet);
                }
            }
            best
        };
        let best = search_pass(false).or_else(|| search_pass(true));
        best.map(|(_, world_pos, pad_loc)| (world_pos, pad_loc))
    }

    /// Calve real 75.0 kg mineral ore boulders whenever mining edits excavate
    /// natural golden `ORE` (`MaterialId(2)`) cells on any planet with an
    /// active ISRU / Field Foundry site.
    pub(super) fn spawn_mined_isru_ore(&mut self) {
        let sites = std::mem::take(&mut self.world.terrain.mined_ore_sites);
        if sites.is_empty()
            || (self.world.terrain.heavy_launches.is_empty()
                && self.world.terrain.forward_outposts.is_empty())
        {
            return;
        }
        self.spawn_mined_outpost_ore(&sites);
        if self.world.terrain.heavy_launches.is_empty() {
            return;
        }
        let mut to_spawn = Vec::new();
        let combat_mode = self.combat_enabled();
        for (site_idx, heavy) in self.world.terrain.heavy_launches.iter_mut().enumerate() {
            if !heavy.isru_mode {
                continue;
            }
            let planet_entity = physics::planet_entity(heavy.planet);
            let max_total = if heavy.foundry.is_some() {
                if combat_mode {
                    MAX_TOTAL_COMBAT_FOUNDRY_ORE
                } else {
                    MAX_TOTAL_FOUNDRY_ORE
                }
            } else {
                MAX_TOTAL_ISRU_ORE
            };
            let mut site_spawned = 0usize;
            for &(body, center, cells) in &sites {
                if body != planet_entity {
                    continue;
                }
                heavy.mined_ore_cells = heavy.mined_ore_cells.saturating_add(cells);
                heavy.total_ore_cells_mined = heavy.total_ore_cells_mined.saturating_add(cells);
                while heavy.mined_ore_cells >= ORE_CELLS_PER_BOULDER
                    && heavy.feedstock.len() + site_spawned < MAX_LIVE_ISRU_ORE
                    && heavy.ore_spawned_total + site_spawned as u32 <= max_total
                {
                    heavy.mined_ore_cells -= ORE_CELLS_PER_BOULDER;
                    site_spawned += 1;
                    to_spawn.push((site_idx, heavy.planet, center));
                }
            }
        }
        for (site_idx, planet_index, center) in to_spawn {
            let frame = self.planet_frame(planet_index);
            let Some(cell_local) = self
                .world
                .terrain
                .planets
                .get(&planet_index)
                .map(|p| p.field.cell_center(center))
            else {
                continue;
            };
            let cell_world = frame.position + cell_local.rotate_radians(frame.angle);
            let local_up = (cell_world - frame.position).normalized();
            let angle = rotation_for_direction(local_up);
            let clear_half = Vec2::splat(ORE_BOULDER_HALF + 0.03);
            let mut spawn_pos = cell_world + local_up * 0.55;
            for step in 0..14 {
                let candidate = cell_world + local_up * (0.55 + step as f32 * 0.25);
                if self.world.physics.world.current_cuboid_is_clear(
                    candidate,
                    angle,
                    clear_half,
                    engine_rapier::world::CollisionGroups::ALL,
                    &[],
                ) {
                    spawn_pos = candidate;
                    break;
                }
            }
            let (base, seq) = {
                let heavy = &self.world.terrain.heavy_launches[site_idx];
                (heavy.ids.ore_boulder_base, heavy.ore_spawned_total)
            };
            let id = PhysicsId::new(base + u64::from(seq));
            let vel = motion::point_velocity(frame, spawn_pos) + local_up * 1.4;
            if let Some(piece) =
                insert_ore_boulder(self, id, spawn_pos, angle, vel, frame.angular_velocity)
            {
                let heavy = &mut self.world.terrain.heavy_launches[site_idx];
                heavy.ore_spawned_total += 1;
                heavy.feedstock.push(piece);
                heavy.ore_boulders.insert(id);
                self.world.physics.material_queries_dirty = true;
            }
        }
    }

    pub(super) fn heavy_pad_pose(&self) -> Option<(Vec2, Vec2, Vec2)> {
        self.heavy_pad_pose_for(0)
    }

    pub(super) fn heavy_pad_pose_for(&self, player: usize) -> Option<(Vec2, Vec2, Vec2)> {
        let heavy = self.world.terrain.heavy_launch(player)?;
        let frame = self.planet_frame(heavy.planet);
        let origin = frame.position + heavy.pad_local_origin.rotate_radians(frame.angle);
        let up = heavy.pad_local_up.rotate_radians(frame.angle).normalized();
        let right = Vec2::new(up.y, -up.x);
        Some((origin, up, right))
    }

    pub(super) fn heavy_trench_status_for(&self, player: usize) -> (bool, f32) {
        let Some(heavy) = self.world.terrain.heavy_launch(player) else {
            return (false, 0.0);
        };
        let Some((origin, up, _)) = self.heavy_pad_pose_for(player) else {
            return (false, 0.0);
        };
        if self.world.physics.material_queries_dirty {
            return (false, 0.0);
        }
        let depth = self
            .world
            .physics
            .material_ground_ray(heavy.planet, origin + up * SILL_TOP, -up, 6.0)
            .map_or(6.0, |hit| (hit.distance - SILL_TOP).max(0.0));
        let upright_angle = libm::atan2f(up.y, up.x);
        let half_len = ThrusterSpec::HEAVY.exhaust_length * 0.5;
        let center = origin + up * (SILL_TOP + SLED_DECK_HEIGHT - half_len);
        let pilot_id = self
            .pilots
            .get(player)
            .map_or(pilot_physics_id(PlayerId::PLAYER_1), |p| {
                pilot_physics_id(p.owner)
            });
        let clear = self.world.physics.world.current_cuboid_is_clear(
            center,
            upright_angle,
            Vec2::new(half_len, ThrusterSpec::HEAVY.nozzle_radius),
            engine_rapier::world::CollisionGroups::ALL,
            &[pilot_id, heavy.ids.booster, heavy.ids.sled],
        );
        (clear, depth)
    }

    fn combined_fuel_feedstock(&self, player: usize) -> Vec<LooseWood> {
        let Some(heavy) = self.world.terrain.heavy_launch(player) else {
            return Vec::new();
        };
        let mut combined = heavy.feedstock.clone();
        combined.extend(self.world.terrain.evergreens.fuel_offcuts(
            &self.world.physics.world,
            super::evergreen::EVERGREEN_FUEL_MIN_MASS,
        ));
        combined
    }

    /// Hand off the crewed heavy launch complex to the canonical autonomous
    /// `CrewLauncher` controller without altering the pilot or physics world.
    pub fn crew_launch_controller(&self) -> Option<CrewLauncher> {
        self.crew_launch_controller_for(0)
    }

    pub fn crew_launch_controller_for(&self, player: usize) -> Option<CrewLauncher> {
        let heavy = self.world.terrain.heavy_launch(player)?;
        let tank = heavy.tank.as_ref()?;
        let feedstock = self.combined_fuel_feedstock(player);
        let view = CrewLaunchView {
            pad: heavy.pad,
            booster: &heavy.booster,
            tank,
            feedstock: &feedstock,
            airborne: heavy.flight.is_some(),
        };
        let mut launcher = CrewLauncher::resume(
            view,
            self.pilots.get(player)?.body()?,
            &self.world.physics.world,
        );
        let windy = self.planet_winds().get(heavy.planet).copied().unwrap_or(0) != 0;
        launcher.set_crosswind_seat_assist(self.combat_enabled() && windy);
        launcher.set_boulder_clear_assist(self.combat_enabled());
        Some(launcher)
    }

    /// Compute one 60 Hz action packet from the canonical `CrewLauncher` using
    /// only ordinary on-foot hand, tool, and valve controls.
    pub fn crew_launcher_actions(&self, launcher: &mut CrewLauncher) -> Option<[Action; 3]> {
        self.crew_launcher_actions_for(0, launcher)
    }

    pub fn crew_launcher_actions_for(
        &self,
        player: usize,
        launcher: &mut CrewLauncher,
    ) -> Option<[Action; 3]> {
        let heavy = self.world.terrain.heavy_launch(player)?;
        let tank = heavy.tank.as_ref()?;
        let feedstock = self.combined_fuel_feedstock(player);
        let view = CrewLaunchView {
            pad: heavy.pad,
            booster: &heavy.booster,
            tank,
            feedstock: &feedstock,
            airborne: heavy.flight.is_some(),
        };
        let pilot = self.pilots.get(player)?;
        let mut input = launcher.decide(
            view,
            pilot.body()?,
            &self.world.physics.world,
            pilot.facing,
            STEP.as_secs_f32(),
        );
        // When sliding a forged heavy tank across the hand-bolted truss deck
        // onto the booster nose in foundry mode, ease the final approach walk
        // speed once the tank has crossed the deck gap and pause forward push
        // if the tank begins tipping clockwise into the 4.2 cm alignment stop.
        if self.has_foundry_for(player)
            && launcher.stage()
                == engine_rapier::spaceling::shelter::crew_launch::CrewLaunchStage::SeatTank
            && let Some((pad_origin, _pad_up, pad_right)) = self.heavy_pad_pose_for(player)
            && let Some(booster_pose) = self.world.physics.world.motion(view.booster.body())
            && let Some(tank_pose) = self.world.physics.world.motion(view.tank.body())
        {
            let bx = (booster_pose.position - pad_origin).dot(pad_right);
            let tx = (tank_pose.position - pad_origin).dot(pad_right);
            let forward_tilt = Vec2::from_radians(tank_pose.angle).dot(pad_right);
            if (bx - tx).abs() < 0.14 && input.walk > 0.0 && forward_tilt > 0.18 {
                input.walk = 0.0;
            } else if input.walk > 0.0 && (bx - tx).abs() < 0.32 {
                input.walk = input.walk.min(0.26);
            }
        }
        // On windy planets, gently counter sideways wind drift while bracing to
        // bolt the sled lock pin so gusts do not push the pilot over the 0.12 m/s
        // fastening stillness threshold.
        if self.combat_enabled()
            && matches!(
                launcher.stage(),
                engine_rapier::spaceling::shelter::crew_launch::CrewLaunchStage::LockSled
                    | engine_rapier::spaceling::shelter::crew_launch::CrewLaunchStage::ClampTank
            )
            && input.walk == 0.0
            && self
                .world
                .terrain
                .heavy_launch(player)
                .is_some_and(|h| self.planet_winds().get(h.planet).copied().unwrap_or(0) != 0)
            && let Some(suit) = self.spaceling_snapshot(player)
            && suit.grounded()
            && suit.relative_speed.abs() > 0.06
        {
            input.walk = (-suit.relative_speed * 1.5).clamp(-0.18, 0.18);
        }
        Some(SurfaceSortieAction::from_hand(input).with_launch(
            pilot.owner,
            launcher.tool_held(),
            launcher.fire_held(),
        ))
    }

    /// Hand off the orbital rendezvous mission to the closed-loop
    /// `RendezvousLauncher` without altering the pilot or physics world.
    pub fn rendezvous_controller(&self) -> Option<RendezvousLauncher> {
        RendezvousLauncher::resume_for(self, 0)
    }

    /// Compute one 60 Hz action packet from `RendezvousLauncher` using only
    /// ordinary surface, tool, valve, transfer, and ship flight controls.
    pub fn rendezvous_launcher_actions(
        &self,
        launcher: &mut RendezvousLauncher,
    ) -> Option<[Action; 3]> {
        launcher.actions(self)
    }

    pub fn heavy_launch(&self, player: usize) -> Option<HeavyLaunchObservation> {
        let heavy = self.world.terrain.heavy_launch(player)?;
        let world = &self.world.physics.world;
        let sled_pose = world.motion(heavy.pad.sled.body())?;
        let booster_pose_opt = world.motion(heavy.booster.body());
        let booster_present = booster_pose_opt.is_some();
        let booster_pose = booster_pose_opt.unwrap_or(sled_pose);
        let tank_pose = heavy.tank.as_ref().and_then(|t| world.motion(t.body()));
        let pilot_seat = self.pilots.get(player)?;
        let pilot = pilot_seat.body();
        let boarded = pilot_seat.aboard_ship();
        if pilot.is_none() && !boarded {
            return None;
        }
        let planet_center = self.world.planets[heavy.planet].position;
        let queries_ok = !self.world.physics.material_queries_dirty;
        let sled_locked = heavy.pad.sled_locked(world);
        let mounted = booster_present
            && heavy
                .tank
                .as_ref()
                .is_some_and(|t| heavy.pad.mounted(world, &heavy.booster, t));
        let harnessed = heavy
            .tank
            .as_ref()
            .zip(pilot)
            .is_some_and(|(t, body)| heavy.pad.harnessed(body, world, t));
        let all_joints = [
            Some(heavy.sills[0].foot),
            Some(heavy.sills[1].foot),
            Some(heavy.pier.foot),
            heavy.rear_pier.map(|p| p.foot),
            Some(heavy.deck_joint),
            heavy.rear_deck_joint,
            Some(heavy.pad.sled_lock),
            Some(heavy.pad.clamp),
            heavy.pad.payload.map(|s| s.clamp),
            Some(heavy.pad.harness),
        ];
        let front_pier_pin = world.connection_pose(heavy.pier.foot).map(|p| p.0);
        let rear_pier_pin = heavy
            .rear_pier
            .and_then(|p| world.connection_pose(p.foot).map(|pose| pose.0));
        let deck_bolted = world
            .connection(heavy.deck_joint)
            .is_some_and(|c| c.failure.is_none())
            && heavy
                .rear_deck_joint
                .is_none_or(|id| world.connection(id).is_some_and(|c| c.failure.is_none()));
        let tank_cast = heavy.tank.is_some() && tank_pose.is_some();
        let tank = if let (Some(t), Some(pose)) = (heavy.tank.as_ref(), tank_pose) {
            TankObservation {
                position: pose.position,
                angle: pose.angle,
                fuel: t.fuel(),
                capacity: t.capacity(),
                mass: t.mass(),
                burn_seconds: t.burn_seconds(),
            }
        } else {
            TankObservation {
                position: booster_pose.position,
                angle: booster_pose.angle,
                fuel: 0.0,
                capacity: TankSpec::HEAVY.capacity,
                mass: 0.0,
                burn_seconds: 0.0,
            }
        };
        let remaining = heavy.booster.remaining()
            + heavy
                .tank
                .as_ref()
                .map_or(0.0, PropellantTank::burn_seconds);
        let ship = &self.world.ships[pilot_seat.vehicle.0];
        let target_ship = (heavy.orbital_target && !ship.dead).then(|| {
            world
                .motion(self.world.physics.ship_body(pilot_seat.vehicle.0))
                .map_or(ship.position + physics::ship_pivot(ship.form), |m| {
                    m.position
                })
        });
        let approach = if heavy.orbital_target {
            self.orbital_hatch_approach(player)
        } else {
            None
        };
        let orbital_ready = heavy.orbital_target
            && !boarded
            && self.ship_readiness(player) == TransferResult::Ready;
        let (trench_clear, trench_depth) = self.heavy_trench_status_for(player);
        let pad_pose = self.heavy_pad_pose_for(player);
        let gantry_top = self.heavy_gantry_top();
        let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
        let deck_half = Vec2::new(1.55, deck_h);
        let rival_in_orbit = self.rival_in_orbit_for(player);
        let active_foundry_recipe = heavy.active_foundry_recipe(
            world,
            pad_pose.map(|(o, _, _)| o),
            self.combat_enabled(),
            self.base_needs_minerals_for(heavy.planet, self.pilots[player].owner),
            rival_in_orbit,
        );
        let foundry_obs = heavy.foundry.as_ref().and_then(|f| {
            f.observe(
                world,
                &heavy.feedstock,
                &heavy.ore_boulders,
                &self.world.terrain.salvage.ingots,
                active_foundry_recipe,
                pad_pose,
                deck_half,
            )
        });
        let foundry_anchored = foundry_obs.is_some_and(|f| f.anchored);
        let canopy_obs = heavy
            .canopy
            .as_ref()
            .and_then(|c| c.observe(world, foundry_anchored));
        let planet_frame = self.planet_frame(heavy.planet);
        let turret_obs = heavy.turret.as_ref().and_then(|t| {
            t.observe(
                &self.world.physics,
                heavy.planet,
                planet_frame,
                heavy.ids.foundry,
                pad_pose,
                heavy.surface_radius,
            )
        });
        let held_collider = pilot.and_then(|body| body.grip(world).map(|g| g.collider));
        let tank_on_gantry = mounted
            || (deck_bolted
                && heavy.tank.as_ref().zip(tank_pose).is_some_and(|(t, tp)| {
                    pad_pose.is_some_and(|(origin, up, right)| {
                        if held_collider == Some(t.collider()) {
                            return false;
                        }
                        let d = tp.position - origin;
                        let loc = Vec2::new(d.dot(right), d.dot(up));
                        let upright = Vec2::from_radians(tp.angle).dot(up).abs() >= 0.85;
                        (-3.36..=-0.28).contains(&loc.x)
                            && (gantry_top + 0.14..=gantry_top + 0.58).contains(&loc.y)
                            && upright
                    })
                }));
        let core_pose = heavy.starship_core.and_then(|c| world.motion(c.body));
        let core_cast = heavy.starship_core.is_some() && core_pose.is_some();
        let core_mounted = heavy
            .tank
            .as_ref()
            .is_some_and(|t| heavy.pad.payload.is_some() && heavy.pad.payload_mounted(world, t));
        let core_clamp = heavy
            .pad
            .payload
            .and_then(|s| world.connection_pose(s.clamp));
        let core_on_gantry = core_mounted
            || (deck_bolted
                && heavy.starship_core.zip(core_pose).is_some_and(|(c, cp)| {
                    pad_pose.is_some_and(|(origin, up, right)| {
                        if held_collider == Some(solid(c)) {
                            return false;
                        }
                        let d = cp.position - origin;
                        let loc = Vec2::new(d.dot(right), d.dot(up));
                        (-3.42..=-0.28).contains(&loc.x)
                            && (gantry_top + 0.08..=gantry_top + 0.52).contains(&loc.y)
                    })
                }));
        let scratch_deploy_ready = self.scratch_deploy_ready(player);
        let timber_fuel = self
            .world
            .terrain
            .evergreens
            .fuel_offcuts(world, super::evergreen::EVERGREEN_FUEL_MIN_MASS);
        let ore_on_gantry = if deck_bolted {
            pad_pose.map_or(0, |(origin, up, right)| {
                heavy
                    .feedstock
                    .iter()
                    .chain(timber_fuel.iter())
                    .filter(|piece| {
                        if held_collider == Some(solid(**piece)) {
                            return false;
                        }
                        world.motion(piece.body).is_some_and(|m| {
                            let d = m.position - origin;
                            let loc = Vec2::new(d.dot(right), d.dot(up));
                            (-3.42..=-0.30).contains(&loc.x)
                                && (gantry_top + 0.10..=gantry_top + 0.72).contains(&loc.y)
                        })
                    })
                    .count()
            })
        } else {
            0
        };
        let remaining_cap = heavy
            .tank
            .as_ref()
            .map_or(TankSpec::HEAVY.capacity, PropellantTank::remaining_capacity);
        let needed_blocks =
            ((remaining_cap / 0.075).round() as usize).saturating_sub(ore_on_gantry);
        let foundry_needs_ore =
            foundry_obs.is_some_and(|f| f.anchored && f.active_recipe.is_some() && !f.ore_ready);
        let ore_target = if heavy.isru_mode
            && heavy.flight.is_none()
            && (foundry_needs_ore || (deck_bolted && needed_blocks > 0))
        {
            self.nearest_surface_ore_cell_for(player).map(|(w, _)| w)
        } else {
            None
        };
        let sill_targets = [0, 1].map(|i| {
            if world.connection_pose(heavy.sills[i].foot).is_some() {
                None
            } else {
                pad_pose.map(|(origin, up, right)| {
                    let x = if i == 0 { -3.65 } else { 2.35 };
                    origin + right * x + up * SILL_TOP
                })
            }
        });
        let pier_targets = if heavy.scratch_pad && !heavy.flight.is_some() {
            [
                front_pier_pin
                    .is_none()
                    .then(|| {
                        pad_pose.map(|(origin, up, right)| {
                            origin
                                + right * SCRATCH_FRONT_PIER_X
                                + up * (SILL_TOP + SCRATCH_PIER_HALF.y)
                        })
                    })
                    .flatten(),
                rear_pier_pin
                    .is_none()
                    .then(|| {
                        pad_pose.map(|(origin, up, right)| {
                            origin
                                + right * SCRATCH_REAR_PIER_X
                                + up * (SILL_TOP + SCRATCH_PIER_HALF.y)
                        })
                    })
                    .flatten(),
            ]
        } else {
            [None, None]
        };
        let deck_target = if heavy.scratch_pad
            && !deck_bolted
            && front_pier_pin.is_some()
            && rear_pier_pin.is_some()
            && heavy.flight.is_none()
        {
            pad_pose.and_then(|(origin, up, right)| {
                let front_x = world
                    .motion(heavy.pier.timber.body)
                    .map_or(SCRATCH_FRONT_PIER_X, |m| (m.position - origin).dot(right));
                Some(origin + right * (front_x - 0.852) + up * (gantry_top - deck_h + 0.005))
            })
        } else {
            None
        };
        let left_sill = heavy.sills[0].timber;
        let sill_pose = world.motion(left_sill.body);
        let pier_aligned = if heavy.scratch_pad
            && heavy.sills[0].anchored(world)
            && heavy.flight.is_none()
            && let Some((origin, up, right)) = pad_pose
            && let Some(sp) = sill_pose
        {
            let check = |peg: TimberPeg, x_range: std::ops::RangeInclusive<f32>| -> bool {
                if peg.anchored(world) {
                    return false;
                }
                let Some(pose) = world.motion(peg.timber.body) else {
                    return false;
                };
                let d = pose.position - origin;
                let loc = Vec2::new(d.dot(right), d.dot(up));
                if !x_range.contains(&loc.x)
                    || (loc.y - (SILL_TOP + SCRATCH_PIER_HALF.y)).abs() > 0.04
                {
                    return false;
                }
                let p_up = Vec2::Y.rotate_radians(pose.angle);
                let p_right = Vec2::new(p_up.y, -p_up.x);
                if p_up.dot(up).abs() < 0.985 && p_right.dot(up).abs() < 0.985 {
                    return false;
                }
                let Some(v_pier) = world.velocity_at_point(peg.timber.body, pose.position) else {
                    return false;
                };
                let Some(v_sill) = world.velocity_at_point(left_sill.body, pose.position) else {
                    return false;
                };
                if (v_pier - v_sill).length() > 0.20
                    || (pose.angular_velocity - sp.angular_velocity).abs() > 0.25
                {
                    return false;
                }
                world
                    .surface_contacts(solid(peg.timber))
                    .any(|c| c.collider == solid(left_sill))
            };
            [
                check(heavy.pier, -0.992..=-0.950),
                heavy
                    .rear_pier
                    .is_some_and(|rear| check(rear, -3.12..=-2.55)),
            ]
        } else {
            [false, false]
        };
        let deck_aligned = if heavy.scratch_pad
            && !deck_bolted
            && front_pier_pin.is_some()
            && rear_pier_pin.is_some()
            && heavy.flight.is_none()
            && let Some((origin, up, right)) = pad_pose
            && let Some(sp) = sill_pose
            && let Some(rear) = heavy.rear_pier
            && let Some(pose) = world.motion(heavy.pad.gantry_deck.body)
            && let Some(front_pos) = world.motion(heavy.pier.timber.body).map(|m| m.position)
        {
            let front_x = (front_pos - origin).dot(right);
            let d = pose.position - origin;
            let loc = Vec2::new(d.dot(right), d.dot(up));
            let expected_y = SILL_TOP + 2.0 * SCRATCH_PIER_HALF.y + deck_h;
            let upright = Vec2::Y.rotate_radians(pose.angle).dot(up) >= 0.992;
            let slip_ok = world
                .velocity_at_point(heavy.pad.gantry_deck.body, pose.position)
                .zip(world.velocity_at_point(left_sill.body, pose.position))
                .is_some_and(|(a, b)| (a - b).length() <= 0.20)
                && (pose.angular_velocity - sp.angular_velocity).abs() <= 0.25;
            let touches_front = world
                .surface_contacts(solid(heavy.pad.gantry_deck))
                .any(|c| c.collider == solid(heavy.pier.timber));
            let touches_rear = world
                .surface_contacts(solid(heavy.pad.gantry_deck))
                .any(|c| c.collider == solid(rear.timber));
            (front_x - 0.880..=front_x - 0.838).contains(&loc.x)
                && (loc.y - expected_y).abs() <= 0.045
                && upright
                && slip_ok
                && touches_front
                && touches_rear
        } else {
            false
        };
        let tank_aligned = if booster_present
            && sled_locked
            && tank_cast
            && !mounted
            && heavy.flight.is_none()
            && let Some(tp) = tank_pose
        {
            let b_up = Vec2::from_radians(booster_pose.angle);
            let b_right = Vec2::new(b_up.y, -b_up.x);
            let rel = tp.position - booster_pose.position;
            let expected_y = ThrusterSpec::HEAVY.half.x + TankSpec::HEAVY.half.x;
            rel.dot(b_right).abs() <= 0.022
                && (rel.dot(b_up) - expected_y).abs() <= 0.045
                && Vec2::from_radians(tp.angle).dot(b_up).abs() >= 0.985
        } else {
            false
        };
        let core_aligned = if core_cast
            && !core_mounted
            && mounted
            && heavy.flight.is_none()
            && let Some(tp) = tank_pose
            && let Some(cp) = core_pose
        {
            let t_up = Vec2::from_radians(tp.angle);
            let t_right = Vec2::new(t_up.y, -t_up.x);
            let rel = cp.position - tp.position;
            let expected_y = TankSpec::HEAVY.half.x + super::foundry::STARSHIP_CORE_HALF.y;
            let c_up = Vec2::Y.rotate_radians(cp.angle);
            let c_right = Vec2::new(c_up.y, -c_up.x);
            let upright = c_up.dot(t_up).abs() >= 0.98 || c_right.dot(t_up).abs() >= 0.98;
            rel.dot(t_right).abs() <= 0.08 && (rel.dot(t_up) - expected_y).abs() <= 0.05 && upright
        } else {
            false
        };
        let anchoring_sill = heavy.sill_anchor_target.is_some();
        let bolting_gantry = heavy.pad_build_target.is_some();
        let foundry_busy = foundry_obs.is_some_and(|f| f.anchoring || f.smelting);
        let anchoring_turret = turret_obs.is_some_and(|t| t.anchoring);
        let hand = heavy
            .sill_anchor_hand
            .or(heavy.pad_build_hand)
            .or(turret_obs.and_then(|t| t.hand))
            .or(foundry_obs.and_then(|f| f.hand))
            .or_else(|| heavy.tool.hand());
        let progress = if anchoring_sill {
            (heavy.sill_anchor_elapsed / SILL_ANCHOR_SECONDS).clamp(0.0, 1.0)
        } else if bolting_gantry {
            (heavy.pad_build_elapsed / SILL_ANCHOR_SECONDS).clamp(0.0, 1.0)
        } else if anchoring_turret {
            turret_obs.map_or(0.0, |t| t.progress)
        } else if foundry_busy {
            foundry_obs.map_or(0.0, |f| f.progress)
        } else {
            heavy.tool.progress()
        };
        let (launch_window_open, launch_window_eta) = if let Some(ship_pos) = target_ship
            && !boarded
            && heavy.flight.is_none()
        {
            let planet = &self.world.planets[heavy.planet];
            let dt = STEP.as_secs_f32();
            let mu = crate::GRAVITY * planet.mass / dt;
            rendezvous::orbital_launch_window(
                booster_pose.position,
                ship_pos,
                planet_center,
                self.planet_frame(heavy.planet).angular_velocity,
                mu,
                heavy.orbit_radius,
                self.combat_enabled(),
            )
        } else {
            (false, 0.0)
        };
        Some(HeavyLaunchObservation {
            sled: sled_pose.position,
            sled_angle: sled_pose.angle,
            booster_present,
            booster: booster_pose.position,
            booster_angle: booster_pose.angle,
            gimbal: if booster_present && heavy.burning {
                heavy.booster.last_gimbal()
            } else {
                0.0
            },
            tank,
            tank_cast,
            scratch_ship: heavy.scratch_ship,
            core_cast,
            core_mounted,
            core_on_gantry,
            core_position: core_pose.map(|p| (p.position, p.angle)),
            core_clamp,
            clamping_core: !anchoring_sill
                && !bolting_gantry
                && !anchoring_turret
                && heavy.tool.clamping_payload(),
            deploy_altitude: heavy.deploy_altitude,
            scratch_deploy_ready,
            crash_recovered: heavy.crash_recovered,
            foundry: foundry_obs,
            canopy: canopy_obs,
            turret: turret_obs,
            remaining,
            burning: heavy.burning,
            airborne: heavy.flight.is_some(),
            sled_locked,
            mounted,
            harnessed,
            ready: booster_present
                && queries_ok
                && heavy.flight.is_none()
                && heavy
                    .tank
                    .as_ref()
                    .zip(pilot)
                    .is_some_and(|(t, body)| heavy.pad.ready(body, world, &heavy.booster, t)),
            exhaust_clear: booster_present && queries_ok && heavy.booster.exhaust_clear(world),
            broken: all_joints
                .into_iter()
                .flatten()
                .any(|id| world.connection(id).is_some_and(|c| c.failure.is_some())),
            field_prep: heavy.field_prep,
            isru_mode: heavy.isru_mode,
            scratch_pad: heavy.scratch_pad,
            bolting_gantry,
            pad_origin: pad_pose.map(|(o, _, _)| o),
            pad_up: pad_pose.map(|(_, u, _)| u),
            piers: [front_pier_pin, rear_pier_pin],
            pier_targets,
            pier_aligned,
            deck_bolted,
            deck_target,
            deck_aligned,
            tank_aligned,
            core_aligned,
            ore_cells_mined: heavy.total_ore_cells_mined,
            ore_spawned: heavy.ore_spawned_total,
            tank_on_gantry,
            ore_on_gantry,
            ore_target,
            trench_clear,
            trench_depth,
            anchoring_sill,
            sills: heavy
                .sills
                .map(|sill| world.connection_pose(sill.foot).map(|p| p.0)),
            sill_targets,
            lock_pin: world.connection_pose(heavy.pad.sled_lock).map(|p| p.0),
            clamp: world.connection_pose(heavy.pad.clamp),
            harness_pin: world.connection_pose(heavy.pad.harness),
            hand,
            progress,
            locking_sled: !anchoring_sill && !bolting_gantry && heavy.tool.locking_sled(),
            pressing_fuel: !anchoring_sill && !bolting_gantry && heavy.tool.pressing_fuel(),
            harnessing: !anchoring_sill && !bolting_gantry && heavy.tool.harnessing(),
            feedstock_count: heavy.feedstock.len() + timber_fuel.len(),
            height: heavy.height(world, planet_center),
            apogee: heavy.apogee,
            speed: heavy.speed,
            escape_speed: heavy.escape_speed,
            specific_energy: heavy.specific_energy,
            escaped: heavy.escaped,
            orbital_target: heavy.orbital_target,
            target_ship,
            target_hatch: approach.map(|(h, _, _, _)| h),
            target_distance: approach.map_or(0.0, |(_, d, _, _)| d),
            target_rel_speed: approach.map_or(0.0, |(_, _, _, v)| v),
            orbital_ready,
            boarded,
            boarded_once: heavy.boarded_once || boarded,
            launch_window_open,
            launch_window_eta,
            rival_in_orbit,
        })
    }

    pub(super) fn control_heavy_launch(&mut self, player: usize, dt: f32) {
        let Some(planet_index) = self.world.terrain.heavy_launch(player).map(|h| h.planet) else {
            return;
        };
        let mining = self.mining_observation(player).is_some_and(|m| m.held);
        let allow_repair = self.combat_enabled();
        let owner = self.pilots[player].owner;
        let base_operational = self
            .base_project(planet_index)
            .is_some_and(|project| self.base_operational_for(project, owner));
        let base_needs_minerals = self.base_needs_minerals_for(planet_index, owner);
        let rival_in_orbit = self.rival_in_orbit_for(player);
        let pad_pose = self.heavy_pad_pose_for(player);
        let planet_frame = self.planet_frame(planet_index);
        let planet_body = self
            .world
            .terrain
            .planets
            .get(&planet_index)
            .map(|p| p.assembly.body());
        let pilot = &mut self.pilots[player];
        let physics = &mut self.world.physics;
        let terrain_wood = &mut self.world.terrain.wood;
        let salvage = &mut self.world.terrain.salvage;
        let evergreens = &mut self.world.terrain.evergreens;
        let Some(heavy) = self
            .world
            .terrain
            .heavy_launches
            .iter_mut()
            .find(|h| h.owner == player)
        else {
            return;
        };
        if pilot.aboard_ship() {
            heavy.boarded_once = true;
        }
        // On orbiting match planets at large world coordinates (`~2000–4500 m`),
        // kinematic `f32` quantization (~0.5 mm/tick) can ratchet an unbolted
        // `RIGHT_SILL` + 265 kg crawler sled > 4.5 cm leftward into the `0.42 m`
        // exhaust vent before a player or bot can anchor it. If it creeps past
        // `+0.165 m` (`2.5 cm` clear of the `+0.14 m` booster nozzle) prior to
        // its first anchor, catch it on a temporary bedrock leveling stake that
        // is removed once the permanent structural `HULL` rock anchor is bolted.
        if allow_repair
            && !heavy.boarded_once
            && planet_frame.linear_velocity.length_squared() > 1e-4
            && heavy.sill_chocks[1].is_none()
            && physics.world.connection(heavy.sills[1].foot).is_none()
            && let Some((pad_origin, pad_up, pad_right)) = pad_pose
            && let Some(ground) = planet_body
            && let Some(sill_pose) = physics.world.motion(heavy.sills[1].timber.body)
        {
            let right_left_x =
                (sill_pose.position - pad_origin).dot(pad_right) - heavy.sills[1].timber.half.x;
            let pilot_on_right_sill = pilot
                .body()
                .and_then(|b| b.snapshot(&physics.world))
                .and_then(|s| s.support)
                .is_some_and(|c| c.collider.entity == heavy.sills[1].timber.body.entity);
            if !pilot_on_right_sill && right_left_x < 0.155 {
                let footing_point =
                    pad_origin + pad_right * heavy.sill_anchor_xs[1] + pad_up * 0.05;
                if let Some(hit) = bedrock_support_ray(
                    physics,
                    planet_index,
                    footing_point,
                    pad_up,
                    pad_right,
                    2.0,
                    1.25,
                    Some(heavy.sills[1].timber.body.entity),
                ) {
                    let chock = JointId::new(heavy.ids.right_sill, JointRole::new(3));
                    if physics
                        .world
                        .insert_connection(
                            chock,
                            ConnectionSpec {
                                root_body: ground,
                                body: heavy.sills[1].timber.body,
                                root: hit.point,
                                axis: pad_up,
                                connection: Connection::new(HULL, Beam::new(0.85, 0.85, SILL_TOP))
                                    .expect("valid sill leveling chock"),
                                bends: false,
                            },
                        )
                        .is_ok()
                    {
                        heavy.sill_chocks[1] = Some(chock);
                    }
                }
            }
        }
        let reset_sill_anchor = |heavy: &mut HeavyLaunch| {
            heavy.sill_anchor_target = None;
            heavy.sill_anchor_elapsed = 0.0;
            heavy.sill_anchor_hand = None;
        };
        let reset_pad_build = |heavy: &mut HeavyLaunch| {
            heavy.pad_build_target = None;
            heavy.pad_build_elapsed = 0.0;
            heavy.pad_build_hand = None;
        };
        let reset_foundry = |heavy: &mut HeavyLaunch| {
            if let Some(f) = heavy.foundry.as_mut() {
                f.reset_work();
            }
            if let Some(t) = heavy.turret.as_mut() {
                t.reset_work();
            }
        };
        let input = pilot.input;
        let tool = pilot.wing_input;
        let fire =
            self.damage.held[player] || pilot.combat.as_ref().is_some_and(|c| c.input.cannon);
        let Occupancy::OnFoot(body) = &mut pilot.occupancy else {
            heavy.tool.interrupt(tool);
            reset_sill_anchor(heavy);
            reset_pad_build(heavy);
            reset_foundry(heavy);
            return;
        };
        if heavy.flight.is_some()
            && fire
            && pilot.controls_armed
            && !mining
            && !input.interact_held
            && !input.claim_held
            && !tool
        {
            heavy.tool.interrupt(false);
            reset_sill_anchor(heavy);
            reset_pad_build(heavy);
            reset_foundry(heavy);
            if body.harness(&physics.world).is_some() {
                heavy.trigger = true;
                heavy.steer = input.horizontal;
            }
            return;
        }
        if physics.material_queries_dirty {
            // Another seat's wing sweep, mining edit, or base spawn refreshed
            // colliders on this tick: pause for one 1/60s tick without wiping
            // this player's in-progress bolting or smelting work.
            return;
        }
        if !pilot.controls_armed
            || mining
            || input.interact_held
            || input.claim_held
            || tool == fire
        {
            heavy.tool.interrupt(tool);
            reset_sill_anchor(heavy);
            reset_pad_build(heavy);
            reset_foundry(heavy);
            return;
        }
        if fire {
            heavy.tool.interrupt(false);
            reset_sill_anchor(heavy);
            reset_pad_build(heavy);
            reset_foundry(heavy);
            if body.harness(&physics.world).is_some() {
                heavy.trigger = true;
                heavy.steer = input.horizontal;
            }
            return;
        }
        if heavy.flight.is_some() || input.brake_held || input.primary_held {
            heavy.tool.interrupt(tool);
            reset_sill_anchor(heavy);
            reset_pad_build(heavy);
            reset_foundry(heavy);
            return;
        }

        // Field-prep sill rock anchoring: while holding J / RB grounded &
        // steady on an unbolted rail sill over surviving solid planetary rock,
        // drive the real structural HULL connection bolting that sill down.
        let unanchored_on = body.snapshot(&physics.world).and_then(|suit| {
            if !suit.grounded()
                || suit.needs_get_up()
                || suit.relative_speed.abs() > 0.20
                || body.grip(&physics.world).is_some()
            {
                return None;
            }
            let support_entity = suit.support?.collider.entity;
            [0, 1].into_iter().find(|&i| {
                !heavy.sills[i].anchored(&physics.world)
                    && heavy.sills[i].timber.body.entity == support_entity
            })
        });
        if let Some(i) = unanchored_on
            && let Some((pad_origin, pad_up, pad_right)) = pad_pose
            && let Some(ground) = planet_body
        {
            // Verify solid planetary rock survives directly under the sill's
            // structural footing AND under the pilot's feet before allowing a
            // rock anchor bolt (over-mining the bank refuses anchoring honestly).
            let sill = heavy.sills[i].timber;
            let sill_pose = physics.world.motion(sill.body);
            let pilot_pose = body.snapshot(&physics.world).map(|s| s.motion.position);
            // Cast from just below the sill deck excluding the sill itself so
            // timber above never occludes the planet rock beneath the footing
            // and beneath the pilot's boots.
            let footing_point = pad_origin + pad_right * heavy.sill_anchor_xs[i] + pad_up * 0.05;
            let footing_hit = bedrock_support_ray(
                physics,
                planet_index,
                footing_point,
                pad_up,
                pad_right,
                2.0,
                1.25,
                Some(sill.body.entity),
            );
            let pilot_rock_hit = pilot_pose.and_then(|p| {
                let local_x = (p - pad_origin).dot(pad_right);
                let under = pad_origin + pad_right * local_x + pad_up * 0.05;
                bedrock_support_ray(
                    physics,
                    planet_index,
                    under,
                    pad_up,
                    pad_right,
                    1.6,
                    1.6,
                    Some(sill.body.entity),
                )
            });
            let anchor_hit = if allow_repair {
                footing_hit.or(pilot_rock_hit)
            } else {
                footing_hit
            };
            let footing_ok =
                sill_pose.is_some() && pilot_rock_hit.is_some() && anchor_hit.is_some();
            if footing_ok {
                let hit = anchor_hit.unwrap();
                heavy.tool.interrupt(false);
                reset_pad_build(heavy);
                reset_foundry(heavy);
                if heavy.sill_anchor_target != Some(i) {
                    heavy.sill_anchor_target = Some(i);
                    heavy.sill_anchor_elapsed = 0.0;
                }
                heavy.sill_anchor_elapsed += dt;
                heavy.sill_anchor_hand = pilot_pose.map(|p| p - pad_up * 0.35);
                if heavy.sill_anchor_elapsed >= SILL_ANCHOR_SECONDS {
                    if let Some(chock) = heavy.sill_chocks[i].take() {
                        let _ = physics.world.remove_connection(chock);
                    }
                    let foot = heavy.sills[i].foot;
                    if allow_repair
                        && physics
                            .world
                            .connection(foot)
                            .is_some_and(|c| c.failure.is_some())
                    {
                        let _ = physics.world.remove_connection(foot);
                    }
                    // On orbiting match planets at large world coordinates
                    // (`~2000–3200 m`), kinematic `f32` quantization at orbit
                    // apex adds ~200 kN·m of solver noise to a rigid weld; size
                    // the planetary bedrock foundation anchor to match the
                    // sill's multi-meter footprint (`0.85 m`) while preserving
                    // the standalone trial's `0.45 m` beam unchanged.
                    let beam_width = if planet_frame.linear_velocity.length_squared() > 1e-4 {
                        0.85
                    } else {
                        0.45
                    };
                    if physics
                        .world
                        .insert_connection(
                            foot,
                            ConnectionSpec {
                                root_body: ground,
                                body: sill.body,
                                root: hit.point,
                                axis: pad_up,
                                connection: Connection::new(
                                    HULL,
                                    Beam::new(beam_width, beam_width, SILL_TOP),
                                )
                                .expect("valid heavy sill anchor beam"),
                                bends: false,
                            },
                        )
                        .is_ok()
                    {
                        heavy.sills[i].support = hit.collider;
                    }
                    reset_sill_anchor(heavy);
                }
                return;
            }
        }
        reset_sill_anchor(heavy);

        // From-scratch gantry erection bolting: requires anchored `LEFT_SILL`,
        // grounded steady empty-handed pilot within reach, and real physical
        // level contact of each 72 kg pier or the 3.10 m truss deck.
        if heavy.scratch_pad
            && heavy.sills[0].anchored(&physics.world)
            && let Some((pad_origin, pad_up, pad_right)) = pad_pose
            && let Some(suit) = body.snapshot(&physics.world)
            && suit.grounded()
            && !suit.needs_get_up()
            && suit.relative_speed.abs() <= 0.20
            && body.grip(&physics.world).is_none()
        {
            let left_sill = heavy.sills[0].timber;
            let sill_pose = physics.world.motion(left_sill.body);
            let support_entity = suit.support.map(|s| s.collider.entity);
            let gantry_top = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
            let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;

            let pier_fit =
                |peg: TimberPeg, x_range: std::ops::RangeInclusive<f32>| -> Option<Vec2> {
                    if peg.anchored(&physics.world)
                        || (!allow_repair && physics.world.connection(peg.foot).is_some())
                    {
                        return None;
                    }
                    let sp = sill_pose?;
                    let pose = physics.world.motion(peg.timber.body)?;
                    let d = pose.position - pad_origin;
                    let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
                    if !x_range.contains(&loc.x)
                        || (loc.y - (SILL_TOP + SCRATCH_PIER_HALF.y)).abs() > 0.04
                    {
                        return None;
                    }
                    // Square 0.57 × 0.57 m crib pier is upright on any of its 4 flat faces.
                    let p_up = Vec2::Y.rotate_radians(pose.angle);
                    let p_right = Vec2::new(p_up.y, -p_up.x);
                    if p_up.dot(pad_up).abs() < 0.985 && p_right.dot(pad_up).abs() < 0.985 {
                        return None;
                    }
                    let slip = physics
                        .world
                        .velocity_at_point(peg.timber.body, pose.position)?
                        - physics
                            .world
                            .velocity_at_point(left_sill.body, pose.position)?;
                    if slip.length() > 0.20
                        || (pose.angular_velocity - sp.angular_velocity).abs() > 0.25
                    {
                        return None;
                    }
                    let touches_sill = physics
                        .world
                        .surface_contacts(solid(peg.timber))
                        .any(|c| c.collider == solid(left_sill));
                    if !touches_sill {
                        return None;
                    }
                    let on_sill_or_pier = support_entity == Some(left_sill.body.entity)
                        || support_entity == Some(peg.timber.body.entity);
                    if !on_sill_or_pier || suit.motion.position.distance_to(pose.position) > 1.25 {
                        return None;
                    }
                    Some(pose.position - pad_up * SCRATCH_PIER_HALF.y)
                };

            let candidate: Option<(PadBuildTarget, Vec2)> = if let Some(root) =
                pier_fit(heavy.pier, -0.992..=-0.950)
            {
                Some((PadBuildTarget::FrontPier, root))
            } else if let Some(rear) = heavy.rear_pier
                && let Some(root) = pier_fit(rear, -3.12..=-2.55)
            {
                Some((PadBuildTarget::RearPier, root))
            } else if heavy.pier.anchored(&physics.world)
                && heavy
                    .rear_pier
                    .is_some_and(|rear| rear.anchored(&physics.world))
                && physics
                    .world
                    .connection(heavy.deck_joint)
                    .is_none_or(|c| allow_repair && c.failure.is_some())
                && heavy.rear_deck_joint.is_none_or(|id| {
                    physics
                        .world
                        .connection(id)
                        .is_none_or(|c| allow_repair && c.failure.is_some())
                })
            {
                let deck = heavy.pad.gantry_deck;
                let rear = heavy.rear_pier.unwrap();
                let deck_ok =
                    sill_pose
                        .zip(physics.world.motion(deck.body))
                        .and_then(|(sp, pose)| {
                            let front_pos = physics.world.motion(heavy.pier.timber.body)?.position;
                            let rear_pos = physics.world.motion(rear.timber.body)?.position;
                            let front_x = (front_pos - pad_origin).dot(pad_right);
                            let d = pose.position - pad_origin;
                            let loc = Vec2::new(d.dot(pad_right), d.dot(pad_up));
                            // Index the cantilevered deck overhang to the actual
                            // bolted front pier so the sled stop aligns cleanly
                            // with the booster nose under CrewLauncher.
                            let min_x = front_x - 0.880;
                            let max_x = front_x - 0.838;
                            let expected_y = SILL_TOP + 2.0 * SCRATCH_PIER_HALF.y + deck_h;
                            if !(min_x..=max_x).contains(&loc.x)
                                || (loc.y - expected_y).abs() > 0.045
                            {
                                return None;
                            }
                            // Right-side up & dead-level across both bolted piers.
                            if Vec2::Y.rotate_radians(pose.angle).dot(pad_up) < 0.992 {
                                return None;
                            }
                            let slip = physics.world.velocity_at_point(deck.body, pose.position)?
                                - physics
                                    .world
                                    .velocity_at_point(left_sill.body, pose.position)?;
                            if slip.length() > 0.20
                                || (pose.angular_velocity - sp.angular_velocity).abs() > 0.25
                            {
                                return None;
                            }
                            let touches_front = physics
                                .world
                                .surface_contacts(solid(deck))
                                .any(|c| c.collider == solid(heavy.pier.timber));
                            let touches_rear = physics
                                .world
                                .surface_contacts(solid(deck))
                                .any(|c| c.collider == solid(rear.timber));
                            if !touches_front || !touches_rear {
                                return None;
                            }
                            let near_work = support_entity == Some(deck.body.entity)
                                || (support_entity == Some(left_sill.body.entity)
                                    && (suit.motion.position.distance_to(front_pos) <= 1.35
                                        || suit.motion.position.distance_to(rear_pos) <= 1.35));
                            near_work.then_some(suit.motion.position - pad_up * 0.35)
                        });
                deck_ok.map(|hand| (PadBuildTarget::Deck, hand))
            } else {
                None
            };

            if let Some((target, hand_pos)) = candidate {
                heavy.tool.interrupt(false);
                reset_foundry(heavy);
                if heavy.pad_build_target != Some(target) {
                    heavy.pad_build_target = Some(target);
                    heavy.pad_build_elapsed = 0.0;
                }
                heavy.pad_build_elapsed += dt;
                heavy.pad_build_hand = Some(hand_pos);
                if heavy.pad_build_elapsed >= SILL_ANCHOR_SECONDS {
                    match target {
                        PadBuildTarget::FrontPier => {
                            if allow_repair
                                && physics
                                    .world
                                    .connection(heavy.pier.foot)
                                    .is_some_and(|c| c.failure.is_some())
                            {
                                let _ = physics.world.remove_connection(heavy.pier.foot);
                            }
                            let _ = physics.world.insert_connection(
                                heavy.pier.foot,
                                ConnectionSpec {
                                    root_body: left_sill.body,
                                    body: heavy.pier.timber.body,
                                    root: hand_pos,
                                    axis: pad_up,
                                    connection: Connection::new(
                                        HULL,
                                        Beam::new(0.45, 0.45, GANTRY_PIER_HEIGHT),
                                    )
                                    .expect("valid front pier beam"),
                                    bends: false,
                                },
                            );
                        }
                        PadBuildTarget::RearPier => {
                            if let Some(rear) = heavy.rear_pier {
                                if allow_repair
                                    && physics
                                        .world
                                        .connection(rear.foot)
                                        .is_some_and(|c| c.failure.is_some())
                                {
                                    let _ = physics.world.remove_connection(rear.foot);
                                }
                                let _ = physics.world.insert_connection(
                                    rear.foot,
                                    ConnectionSpec {
                                        root_body: left_sill.body,
                                        body: rear.timber.body,
                                        root: hand_pos,
                                        axis: pad_up,
                                        connection: Connection::new(
                                            HULL,
                                            Beam::new(0.45, 0.45, GANTRY_PIER_HEIGHT),
                                        )
                                        .expect("valid rear pier beam"),
                                        bends: false,
                                    },
                                );
                            }
                        }
                        PadBuildTarget::Deck => {
                            if let (Some(front_pose), Some(rear_peg)) = (
                                physics.world.motion(heavy.pier.timber.body),
                                heavy.rear_pier,
                            ) && let Some(rear_pose) = physics.world.motion(rear_peg.timber.body)
                            {
                                if allow_repair
                                    && physics
                                        .world
                                        .connection(heavy.deck_joint)
                                        .is_some_and(|c| c.failure.is_some())
                                {
                                    let _ = physics.world.remove_connection(heavy.deck_joint);
                                }
                                let _ = physics.world.insert_connection(
                                    heavy.deck_joint,
                                    ConnectionSpec {
                                        root_body: heavy.pier.timber.body,
                                        body: heavy.pad.gantry_deck.body,
                                        root: front_pose.position + pad_up * SCRATCH_PIER_HALF.y,
                                        axis: pad_up,
                                        connection: Connection::new(
                                            HULL,
                                            Beam::new(0.45, 0.45, deck_h * 2.0),
                                        )
                                        .expect("valid front deck joint"),
                                        bends: false,
                                    },
                                );
                                if let Some(rear_joint) = heavy.rear_deck_joint {
                                    if allow_repair
                                        && physics
                                            .world
                                            .connection(rear_joint)
                                            .is_some_and(|c| c.failure.is_some())
                                    {
                                        let _ = physics.world.remove_connection(rear_joint);
                                    }
                                    let _ = physics.world.insert_connection(
                                        rear_joint,
                                        ConnectionSpec {
                                            root_body: rear_peg.timber.body,
                                            body: heavy.pad.gantry_deck.body,
                                            root: rear_pose.position + pad_up * SCRATCH_PIER_HALF.y,
                                            axis: pad_up,
                                            connection: Connection::new(
                                                HULL,
                                                Beam::new(0.45, 0.45, deck_h * 2.0),
                                            )
                                            .expect("valid rear deck joint"),
                                            bends: false,
                                        },
                                    );
                                }
                            }
                        }
                    }
                    reset_pad_build(heavy);
                }
                return;
            }
        }
        reset_pad_build(heavy);

        // Ground-anchored anti-air defense turret bolting (`1.0 s`, `J / RB`
        // grounded beside an upright unanchored turret resting on solid bedrock).
        if let Some(ground) = planet_body
            && let Some(turret) = heavy.turret.as_mut()
            && !turret.anchored(&physics.world)
            && turret.step_anchor(
                physics,
                body,
                planet_index,
                ground,
                planet_frame,
                heavy.ids.foundry,
                allow_repair,
                dt,
            )
        {
            if let Some(f) = heavy.foundry.as_mut() {
                f.reset_work();
            }
            heavy.tool.interrupt(false);
            return;
        }
        if let Some(t) = heavy.turret.as_mut() {
            t.reset_work();
        }

        // Reusable Field Foundry: bedrock anchoring (`1.0 s`) and mass-conserving
        // induction smelting (`1.5 s`, consuming a real 75 kg ore boulder to cast
        // a real physical structural part, surface defense, or dry heavy tank).
        if heavy.foundry.is_some()
            && let Some((pad_origin, pad_up, pad_right)) = pad_pose
            && let Some(ground) = planet_body
        {
            let gantry_top = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
            let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
            let deck_half = Vec2::new(1.55, deck_h);
            let candidate_recipe = heavy
                .active_foundry_recipe(
                    &physics.world,
                    Some(pad_origin),
                    allow_repair,
                    base_needs_minerals,
                    rival_in_orbit,
                )
                .filter(|&r| {
                    if r == super::foundry::FoundryRecipe::MineralIngot {
                        base_operational && base_needs_minerals
                    } else if matches!(
                        r,
                        super::foundry::FoundryRecipe::FoundryCanopy
                            | super::foundry::FoundryRecipe::DefenseTurret
                    ) {
                        allow_repair
                            && !heavy.recipe_part_exists(
                                &physics.world,
                                Some(pad_origin),
                                r,
                                allow_repair,
                            )
                    } else {
                        !heavy.recipe_part_exists(&physics.world, Some(pad_origin), r, allow_repair)
                    }
                });
            let (handled, cast_req) = {
                let feedstock = &heavy.feedstock;
                let ore_boulders = &heavy.ore_boulders;
                let foundry = heavy.foundry.as_mut().unwrap();
                foundry.step_control(
                    physics,
                    body,
                    planet_index,
                    ground,
                    feedstock,
                    ore_boulders,
                    &salvage.ingots,
                    candidate_recipe,
                    pad_origin,
                    pad_up,
                    pad_right,
                    deck_half,
                    allow_repair,
                    dt,
                )
            };
            if let Some(req) = cast_req {
                // Strictly mass-conserving pour: consume the staged ore boulder
                // or salvaged alloy ingot(s) (`sum(input) >= output_mass`) before
                // inserting the cast hardware rigid body or crediting minerals.
                for id in req.consumed.ids().into_iter().flatten() {
                    physics.world.remove_entity(id);
                    heavy.feedstock.retain(|p| p.body.entity != id);
                    heavy.ore_boulders.remove(&id);
                    terrain_wood.remove(&id);
                    salvage.remove_entity(id);
                }
                let ids = heavy.ids;
                match req.recipe {
                    super::foundry::FoundryRecipe::FrontPier => {
                        if allow_repair && physics.world.motion(heavy.pier.timber.body).is_some() {
                            physics.world.remove_entity(ids.gantry_pier);
                            terrain_wood.remove(&ids.gantry_pier);
                        }
                        let _ = insert_gantry_part_into(
                            &mut physics.world,
                            terrain_wood,
                            ids.gantry_pier,
                            SCRATCH_PIER_HALF,
                            SCRATCH_GANTRY_PART_MASS,
                            0.45,
                            req.position,
                            req.angle,
                            planet_frame,
                        );
                    }
                    super::foundry::FoundryRecipe::RearPier => {
                        if allow_repair
                            && heavy
                                .rear_pier
                                .is_some_and(|r| physics.world.motion(r.timber.body).is_some())
                        {
                            physics.world.remove_entity(ids.gantry_pier_rear);
                            terrain_wood.remove(&ids.gantry_pier_rear);
                        }
                        let _ = insert_gantry_part_into(
                            &mut physics.world,
                            terrain_wood,
                            ids.gantry_pier_rear,
                            SCRATCH_PIER_HALF,
                            SCRATCH_GANTRY_PART_MASS,
                            0.45,
                            req.position,
                            req.angle,
                            planet_frame,
                        );
                    }
                    super::foundry::FoundryRecipe::TrussDeck => {
                        if allow_repair
                            && physics.world.motion(heavy.pad.gantry_deck.body).is_some()
                        {
                            physics.world.remove_entity(ids.gantry_deck);
                            terrain_wood.remove(&ids.gantry_deck);
                        }
                        let _ = insert_gantry_part_into(
                            &mut physics.world,
                            terrain_wood,
                            ids.gantry_deck,
                            deck_half,
                            SCRATCH_GANTRY_PART_MASS,
                            0.65,
                            req.position,
                            req.angle,
                            planet_frame,
                        );
                    }
                    super::foundry::FoundryRecipe::HeavyTank => {
                        if allow_repair && heavy.tank.is_some() {
                            physics.world.remove_entity(ids.heavy_tank);
                            heavy.tank = None;
                        }
                        if let Some(tank) = PropellantTank::insert_with_spec(
                            &mut physics.world,
                            ids.heavy_tank,
                            BodyMotion {
                                position: req.position,
                                angle: req.angle,
                                linear_velocity: motion::point_velocity(planet_frame, req.position),
                                angular_velocity: planet_frame.angular_velocity,
                            },
                            TankSpec::HEAVY,
                            0.0,
                        ) {
                            if planet_frame.linear_velocity.length_squared() > 1e-4 {
                                let _ = physics.world.set_ccd_enabled(tank.body(), false);
                            }
                            heavy.tank = Some(tank);
                        }
                    }
                    super::foundry::FoundryRecipe::StarshipCore => {
                        if allow_repair && heavy.starship_core.is_some() {
                            physics.world.remove_entity(ids.starship_core);
                            terrain_wood.remove(&ids.starship_core);
                            heavy.starship_core = None;
                        }
                        if let Some(core) = insert_gantry_part_into(
                            &mut physics.world,
                            terrain_wood,
                            ids.starship_core,
                            super::foundry::STARSHIP_CORE_HALF,
                            TankSpec::HEAVY.dry_mass,
                            0.75,
                            req.position,
                            req.angle,
                            planet_frame,
                        ) {
                            heavy.starship_core = Some(core);
                        }
                    }
                    super::foundry::FoundryRecipe::FoundryCanopy => {
                        let canopy_joint = JointId::new(ids.foundry_canopy, JointRole::PRIMARY);
                        if heavy.canopy.is_some() {
                            let _ = physics.world.remove_connection(canopy_joint);
                            physics.world.remove_entity(ids.foundry_canopy);
                            terrain_wood.remove(&ids.foundry_canopy);
                            heavy.canopy = None;
                        }
                        if let Some(canopy_body) = insert_gantry_part_into(
                            &mut physics.world,
                            terrain_wood,
                            ids.foundry_canopy,
                            defense::CANOPY_HALF,
                            SCRATCH_GANTRY_PART_MASS,
                            0.65,
                            req.position,
                            req.angle,
                            planet_frame,
                        ) && let Some(foundry) = heavy.foundry.as_ref()
                            && let Some(hearth_pose) =
                                physics.world.motion(foundry.hearth.timber.body)
                        {
                            let _ = physics.world.insert_connection(
                                canopy_joint,
                                ConnectionSpec {
                                    root_body: foundry.hearth.timber.body,
                                    body: canopy_body.body,
                                    root: hearth_pose.position
                                        + pad_up * super::foundry::FOUNDRY_HALF.y,
                                    axis: pad_up,
                                    connection: Connection::new(HULL, Beam::new(1.20, 1.20, 0.45))
                                        .expect("valid foundry canopy stanchion beam"),
                                    bends: false,
                                },
                            );
                            heavy.canopy =
                                Some(defense::FoundryCanopy::new(canopy_body, canopy_joint));
                            heavy.canopy_casts = heavy.canopy_casts.saturating_add(1);
                        }
                    }
                    super::foundry::FoundryRecipe::DefenseTurret => {
                        let turret_pin = JointId::new(ids.defense_turret, JointRole::PRIMARY);
                        if heavy.turret.is_some() {
                            let _ = physics.world.remove_connection(turret_pin);
                            physics.world.remove_entity(ids.defense_turret);
                            terrain_wood.remove(&ids.defense_turret);
                            heavy.turret = None;
                        }
                        if let Some(turret_body) = insert_gantry_part_into(
                            &mut physics.world,
                            terrain_wood,
                            ids.defense_turret,
                            defense::TURRET_HALF,
                            SCRATCH_GANTRY_PART_MASS,
                            0.85,
                            req.position,
                            req.angle,
                            planet_frame,
                        ) {
                            heavy.turret =
                                Some(defense::DefenseTurret::new(turret_body, turret_pin));
                            heavy.turret_casts = heavy.turret_casts.saturating_add(1);
                        }
                    }
                    super::foundry::FoundryRecipe::MineralIngot => {
                        if base_operational
                            && let Some(base) = physics.bases.live.get_mut(&planet_index)
                        {
                            let credited = base
                                .stores
                                .credit_minerals(super::foundry::FOUNDRY_MINERAL_INGOT_UNITS);
                            if let Some(foundry) = heavy.foundry.as_mut() {
                                foundry.minerals_smelted += credited;
                            }
                        }
                    }
                }
                if let Some(foundry) = heavy.foundry.as_mut() {
                    foundry.selected_recipe = None;
                }
                physics.material_queries_dirty = true;
            }
            if handled {
                heavy.tool.interrupt(false);
                return;
            }
        }
        reset_foundry(heavy);

        let Some(tank) = heavy.tank.as_mut() else {
            heavy.tool.interrupt(tool);
            return;
        };
        let world = &mut physics.world;
        if !world.contains_body(heavy.booster.body()) {
            heavy.tool.interrupt(false);
            return;
        }
        if allow_repair
            && let Some(stage) = heavy.pad.payload
            && world
                .connection(stage.clamp)
                .is_some_and(|c| c.failure.is_some())
        {
            let _ = world.remove_connection(stage.clamp);
        }
        let timber_fuel = evergreens.fuel_offcuts(world, super::evergreen::EVERGREEN_FUEL_MIN_MASS);
        let consumed = if salvage.ingots.is_empty() && timber_fuel.is_empty() {
            heavy.tool.work_heavy_launch(
                heavy.pad,
                &heavy.booster,
                tank,
                &heavy.feedstock,
                body,
                world,
                pilot.facing,
                true,
                dt,
            )
        } else {
            let mut combined = heavy.feedstock.clone();
            for ingot in salvage.ingots.values() {
                if ingot.mass + 1e-5 >= super::salvage::SALVAGE_INGOT_MASS {
                    combined.push(ingot.piece);
                }
            }
            combined.extend(timber_fuel);
            heavy.tool.work_heavy_launch(
                heavy.pad,
                &heavy.booster,
                tank,
                &combined,
                body,
                world,
                pilot.facing,
                true,
                dt,
            )
        };
        if let Some(consumed) = consumed {
            heavy.feedstock.retain(|p| p.body.entity != consumed);
            heavy.ore_boulders.remove(&consumed);
            terrain_wood.remove(&consumed);
            salvage.remove_entity(consumed);
            evergreens.remove_offcut(consumed);
        }
    }

    /// Hold each Planetary Start seat's unoccupied waiting starship in a clean
    /// circular prograde orbit around its moving homeworld using the ship's own
    /// real attitude and main thrusters to counter rival-planet N-body gravity
    /// until the pilot boards.
    pub(super) fn station_keep_orbital_ship(&mut self, player: usize) {
        if !self.combat_enabled() {
            return;
        }
        let Some(heavy) = self.world.terrain.heavy_launch(player) else {
            return;
        };
        if heavy.boarded_once || self.pilots[player].aboard_ship() {
            return;
        }
        let vehicle = self.pilots[player].vehicle.0;
        if self.world.ships[vehicle].dead || self.world.ships[vehicle].form != ShipForm::Ship {
            return;
        }
        let planet_index = heavy.planet;
        let target_r = heavy.orbit_radius;
        let planet = self.world.planets[planet_index];
        let planet_vel = self.planet_frame(planet_index).linear_velocity;
        let Some(ship_motion) = self
            .world
            .physics
            .world
            .motion(self.world.physics.ship_body(vehicle))
        else {
            return;
        };
        let dt = STEP.as_secs_f32();
        let mu = crate::GRAVITY * planet.mass / dt;
        let rel_pos = ship_motion.position - planet.position;
        let r_actual = rel_pos.length().max(1.0);
        let r_hat = rel_pos / r_actual;
        let prograde = Vec2::new(r_hat.y, -r_hat.x);
        let v_circ = libm::sqrtf(mu / target_r.max(1.0));
        let r_err = target_r - r_actual;
        let mut v_rel_des = prograde * v_circ + r_hat * (r_err * 0.55).clamp(-14.0, 14.0);
        // Active solar-corona & neighbor-planet hazard avoidance using real
        // ship thrusters on tight inner orbits.
        if let Some(sun) = self.world.sun {
            let from_sun = ship_motion.position - sun.position;
            let sun_dist = from_sun.length().max(1.0);
            let sun_safe = sun.radius + super::solar::CORONA_WIDTH + 16.0;
            if sun_dist < sun_safe {
                let away = from_sun / sun_dist;
                let push = ((sun_safe - sun_dist) * 1.6).clamp(4.0, 28.0);
                v_rel_des += away * push;
            }
        }
        for (other_idx, other) in self.world.planets.iter().enumerate() {
            if other_idx == planet_index {
                continue;
            }
            let from_other = ship_motion.position - other.position;
            let dist = from_other.length().max(1.0);
            let safe = other.radius + 22.0;
            if dist < safe {
                let away = from_other / dist;
                let push = ((safe - dist) * 1.6).clamp(4.0, 28.0);
                v_rel_des += away * push;
            }
        }
        let dv = (planet_vel + v_rel_des) - ship_motion.linear_velocity;
        let dv_mag = dv.length();
        // Keep attitude calm and prograde once close to circular velocity so
        // airlock hatches stay steady for EVA rendezvous.
        let near_eva = self
            .spaceling_snapshot(player)
            .is_some_and(|s| s.motion.position.distance_to(ship_motion.position) < 24.0);
        let deadband = if near_eva { 0.85 } else { 0.35 };
        let (desired_dir, want_thrust) = if dv_mag > deadband {
            (dv / dv_mag, true)
        } else {
            (prograde, false)
        };
        let desired_angle = rotation_for_direction(desired_dir);
        let err = (desired_angle - ship_motion.angle + core::f32::consts::PI)
            .rem_euclid(core::f32::consts::TAU)
            - core::f32::consts::PI;
        let turn = (-(err * 3.0 - ship_motion.angular_velocity * 0.7)).clamp(-1.0, 1.0);
        let thrust = if want_thrust && err.abs() < 0.45 {
            (dv_mag * 0.14).clamp(0.05, 1.0)
        } else {
            0.0
        };
        let ship = &mut self.world.ships[vehicle];
        ship.set_turn(turn);
        ship.set_thrust(thrust);
        ship.set_brake(0.0);
    }
}

#[cfg(test)]
mod tests;
