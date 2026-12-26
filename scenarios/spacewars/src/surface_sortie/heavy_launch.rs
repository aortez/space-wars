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
            CrawlerSled, CrewedFlight, HeavyLaunchPad, TimberPeg,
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

mod field_rescue;
mod foundry_launch;
mod isru_rescue;
mod rendezvous;
mod scratch_pad;
pub use field_rescue::{FieldRescueLauncher, FieldRescueStage};
pub use foundry_launch::{FoundryLauncher, FoundryStage};
pub use isru_rescue::{IsruRescueLauncher, IsruRescueStage};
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
const ORE_BOULDER_BASE: u64 = 44_020;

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
    pub(crate) sills: [TimberPeg; 2],
    pub(crate) pier: TimberPeg,
    pub(crate) rear_pier: Option<TimberPeg>,
    pub(crate) deck_joint: JointId,
    pub(crate) rear_deck_joint: Option<JointId>,
    pub(crate) pad: HeavyLaunchPad,
    pub(crate) booster: Thruster,
    pub(crate) tank: Option<PropellantTank>,
    pub(crate) foundry: Option<super::foundry::FieldFoundry>,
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
    pub booster: Vec2,
    pub booster_angle: f32,
    pub gimbal: f32,
    pub tank: TankObservation,
    pub tank_cast: bool,
    pub foundry: Option<super::foundry::FoundryObservation>,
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
    pub piers: [Option<Vec2>; 2],
    pub pier_targets: [Option<Vec2>; 2],
    pub deck_bolted: bool,
    pub deck_target: Option<Vec2>,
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
    let spec = BodySpec {
        position,
        angle,
        linear_velocity: velocity,
        angular_velocity,
        linear_damping: DRAG,
        angular_damping: DRAG,
        ccd_enabled: true,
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
    let spec = BodySpec {
        position,
        angle,
        linear_velocity: motion::point_velocity(frame, position),
        angular_velocity: frame.angular_velocity,
        linear_damping: DRAG,
        angular_damping: DRAG,
        ccd_enabled: true,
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

/// Scout planet 0's real generated terrain for a solid launch shelf adjacent to
/// a natural exposed golden `ORE` (`MaterialId(2)`) deposit on the left quarry
/// bank (`x in [-9.0, -5.2]`). Tries `(0.8, 0.6)` first so seed 42 keeps the
/// canonical pad orientation.
fn find_isru_site(
    s: &SurfaceSortieState,
    extended_bank: bool,
    foundry_mode: bool,
) -> Option<(Vec2, f32)> {
    let terrain = s.world.terrain.planets.get(&0)?;
    let frame = s.planet_motion(0);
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
        let ray_at = |x: f32| {
            s.world.physics.material_ground_ray(
                0,
                frame.position + pad_up * (SURFACE_RADIUS + 3.0) + right * x,
                -pad_up,
                6.0,
            )
        };
        let check_xs = [-7.5_f32, -5.95, -5.15, -3.95, -0.55, 0.0, 0.55, 2.85];
        if check_xs.iter().any(|&x| ray_at(x).is_none()) {
            continue;
        }
        if (extended_bank || foundry_mode)
            && [-9.5_f32, -10.6, -11.5]
                .iter()
                .any(|&x| ray_at(x).is_none())
        {
            continue;
        }
        if foundry_mode && ray_at(-12.0).is_none() {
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
            (-12.0_f32, 18usize, 5usize, 16usize, -11.0_f32, -8.2_f32)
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
                let expected_r = base_r - (x * x) / (2.0 * SURFACE_RADIUS);
                if (hit_r - expected_r).abs() > 0.55 {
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

fn place_ship_in_prograde_orbit(
    s: &mut SurfaceSortieState,
    pad_up: Vec2,
    phase_ccw: f32,
    radius: f32,
) {
    let dt = STEP.as_secs_f32();
    let planet = &s.world.planets[0];
    let mu = crate::GRAVITY * planet.mass / dt;
    let radial = pad_up.rotate_radians(phase_ccw).normalized();
    let center = planet.position + radial * radius;
    let grav_pos = center - crate::SHIP_PIVOT;
    let grav_r = (grav_pos - planet.position).length().max(1.0);
    let grav_up = (grav_pos - planet.position) / grav_r;
    // Clockwise prograde tangent matching exact orbital gravity radius.
    let prograde = Vec2::new(grav_up.y, -grav_up.x);
    let speed = libm::sqrtf(mu / grav_r);
    let ship = &mut s.world.ships[0];
    ship.dead = false;
    ship.life = ship.life_max;
    ship.form = ShipForm::Ship;
    ship.position = center - crate::SHIP_PIVOT;
    ship.velocity = prograde * speed;
    ship.rotation_radians = rotation_for_direction(prograde);
    ship.direction = prograde;
    ship.omega = 0.0;
    ship.set_thrust(0.0);
    ship.set_turn(0.0);
    ship.set_brake(0.0);
    s.pilots[0].landing.phase = LandingPhase::Flying;
    s.world
        .physics
        .reconcile_surface_vehicle(0, &s.world.ships[0]);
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
        let drop = drop.clamp(0.01, 1.20);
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
    let spec = BodySpec {
        position,
        angle,
        linear_velocity: motion::point_velocity(frame, position),
        angular_velocity: frame.angular_velocity,
        linear_damping: DRAG,
        angular_damping: DRAG,
        ccd_enabled: true,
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
        };
        let origin_radius = booster_pos.distance_to(frame.position);
        s.world.terrain.heavy_launch = Some(Box::new(HeavyLaunch {
            sills: [left_peg, right_peg],
            pier: pier_peg,
            rear_pier,
            deck_joint,
            rear_deck_joint,
            pad,
            booster,
            tank,
            foundry,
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
        }));

        s.world.physics.material_queries_dirty = true;
        for _ in 0..45 {
            Self::step(&mut s, &[], STEP);
        }
        let settled_frame = s.planet_motion(0);
        let settled_pad_up = pad_local_up.rotate_radians(settled_frame.angle);
        place_ship_in_prograde_orbit(
            &mut s,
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
        };
        let pad_local_origin = (pad_origin - frame.position).rotate_radians(-frame.angle);
        let pad_local_up = pad_up.rotate_radians(-frame.angle);
        let origin_radius = booster_pos.distance_to(frame.position);
        s.world.terrain.heavy_launch = Some(Box::new(HeavyLaunch {
            sills: [left_peg, right_peg],
            pier: pier_peg,
            rear_pier: None,
            deck_joint,
            rear_deck_joint: None,
            pad,
            booster,
            tank: Some(tank),
            foundry: None,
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
        }));

        s.world.physics.material_queries_dirty = true;
        for _ in 0..45 {
            Self::step(&mut s, &[], STEP);
        }
        if orbital_target {
            let settled_frame = s.planet_motion(0);
            let settled_pad_up = local_up.rotate_radians(settled_frame.angle);
            place_ship_in_prograde_orbit(
                &mut s,
                settled_pad_up,
                INITIAL_ORBIT_PHASE,
                RENDEZVOUS_ORBIT_RADIUS,
            );
        }
        Some(s)
    }
}

impl HeavyLaunch {
    pub(crate) fn height(&self, world: &PhysicsWorld, planet_center: Vec2) -> f32 {
        world.motion(self.booster.body()).map_or(0.0, |pose| {
            pose.position.distance_to(planet_center) - self.origin_radius
        })
    }

    pub(crate) fn active_foundry_recipe(
        &self,
        world: &PhysicsWorld,
    ) -> Option<super::foundry::FoundryRecipe> {
        let foundry = self.foundry.as_ref()?;
        if let Some(selected) = foundry.selected_recipe {
            return Some(selected);
        }
        if world.motion(self.pier.timber.body).is_none() {
            Some(super::foundry::FoundryRecipe::FrontPier)
        } else if self
            .rear_pier
            .is_some_and(|rear| world.motion(rear.timber.body).is_none())
        {
            Some(super::foundry::FoundryRecipe::RearPier)
        } else if world.motion(self.pad.gantry_deck.body).is_none() {
            Some(super::foundry::FoundryRecipe::TrussDeck)
        } else if self.tank.is_none() {
            Some(super::foundry::FoundryRecipe::HeavyTank)
        } else {
            None
        }
    }

    pub(crate) fn recipe_part_exists(
        &self,
        world: &PhysicsWorld,
        recipe: super::foundry::FoundryRecipe,
    ) -> bool {
        match recipe {
            super::foundry::FoundryRecipe::FrontPier => {
                world.motion(self.pier.timber.body).is_some()
            }
            super::foundry::FoundryRecipe::RearPier => self
                .rear_pier
                .is_some_and(|rear| world.motion(rear.timber.body).is_some()),
            super::foundry::FoundryRecipe::TrussDeck => {
                world.motion(self.pad.gantry_deck.body).is_some()
            }
            super::foundry::FoundryRecipe::HeavyTank => self.tank.is_some(),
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
        }
    }
}

impl SurfaceSortieState {
    pub fn is_crewed_escape_trial(&self) -> bool {
        self.world.terrain.heavy_launch.is_some()
    }

    pub fn is_crewed_rendezvous_trial(&self) -> bool {
        self.world
            .terrain
            .heavy_launch
            .as_ref()
            .is_some_and(|h| h.orbital_target && !h.field_prep)
    }

    pub fn is_field_rescue_trial(&self) -> bool {
        self.world
            .terrain
            .heavy_launch
            .as_ref()
            .is_some_and(|h| h.field_prep && !h.isru_mode)
    }

    pub fn is_isru_rescue_trial(&self) -> bool {
        self.world
            .terrain
            .heavy_launch
            .as_ref()
            .is_some_and(|h| h.field_prep && h.isru_mode && !h.scratch_pad)
    }

    pub fn is_scratch_pad_trial(&self) -> bool {
        self.world
            .terrain
            .heavy_launch
            .as_ref()
            .is_some_and(|h| h.scratch_pad)
    }

    pub fn is_foundry_trial(&self) -> bool {
        self.world
            .terrain
            .heavy_launch
            .as_ref()
            .is_some_and(|h| h.foundry.is_some())
    }

    /// Manually cycle the Field Foundry's active casting mold recipe.
    pub fn cycle_foundry_recipe(&mut self) -> Option<super::foundry::FoundryRecipe> {
        let world = &self.world.physics.world;
        let heavy = self.world.terrain.heavy_launch.as_mut()?;
        let fallback = heavy
            .active_foundry_recipe(world)
            .unwrap_or(super::foundry::FoundryRecipe::FrontPier);
        let foundry = heavy.foundry.as_mut()?;
        Some(foundry.cycle_recipe(fallback))
    }

    /// Hand off the Field Foundry in-situ fabrication + orbital rescue mission
    /// to `FoundryLauncher` without mutating physics.
    pub fn foundry_controller(&self) -> Option<FoundryLauncher> {
        FoundryLauncher::resume(self)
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
        IsruRescueLauncher::resume(self)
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
        ScratchPadLauncher::resume(self)
    }

    /// Compute one 60 Hz action packet from `ScratchPadLauncher` using only
    /// ordinary surface, mining, grip, tool, valve, transfer, and ship controls.
    pub fn scratch_pad_actions(&self, launcher: &mut ScratchPadLauncher) -> Option<Vec<Action>> {
        launcher.actions(self)
    }

    pub(super) fn heavy_gantry_top(&self) -> f32 {
        SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002
    }

    pub(super) fn heavy_grip_ready(&self, collider: ColliderId) -> bool {
        let Some(pilot) = self.pilots.first() else {
            return false;
        };
        let Some(body) = pilot.body() else {
            return false;
        };
        body.grip_point(&self.world.physics.world, collider, pilot.facing)
            .is_some()
    }

    /// Return the world position and pad-local `(x, y)` of the shallowest
    /// intact natural golden `ORE` cell in planet 0's left quarry zone.
    pub(super) fn nearest_surface_ore_cell(&self) -> Option<(Vec2, Vec2)> {
        let heavy = self.world.terrain.heavy_launch.as_ref()?;
        let terrain = self.world.terrain.planets.get(&0)?;
        let (pad_origin, pad_up, pad_right) = self.heavy_pad_pose()?;
        let frame = self.planet_motion(0);
        let local_origin = (pad_origin - frame.position).rotate_radians(-frame.angle);
        let local_up = pad_up.rotate_radians(-frame.angle);
        let local_right = pad_right.rotate_radians(-frame.angle);

        let (x_start, x_steps, x_max) = if heavy.foundry.is_some() {
            (-12.5_f32, 20usize, -7.5_f32)
        } else {
            (-9.5_f32, 20usize, -5.6_f32)
        };
        let mut best: Option<(f32, Vec2, Vec2)> = None;
        for xi in 0..=x_steps {
            let x = x_start + xi as f32 * 0.25;
            if x > x_max {
                continue;
            }
            let mut rock_overburden = 0u32;
            let mut last_rock_coord = None;
            for yi in 0..=24 {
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
                if pad_loc.x > x_max {
                    continue;
                }
                // Strongly prefer exposed surface ORE (zero rock overburden)
                // near the quarry center for clean, shallow bench cuts. In
                // foundry mode score by true radial depth below the 60 m
                // planetary surface (compensating for planetary curvature over
                // `[-12.5, -7.5]`) so mining strip-mines shallow surface seams
                // horizontally instead of drilling one deep vertical shaft.
                let score = if heavy.foundry.is_some() {
                    let radial_depth = (SURFACE_RADIUS - cell_local.length()).max(0.0);
                    let deep_penalty = (radial_depth - 1.55).max(0.0) * 18.0;
                    radial_depth * 9.0
                        + deep_penalty
                        + (pad_loc.x - heavy.ore_quarry_x).abs() * 0.12
                        + rock_overburden as f32 * 10.0
                } else {
                    (pad_loc.x - heavy.ore_quarry_x).abs() * 0.35 - pad_loc.y * 1.4
                        + rock_overburden as f32 * 2.5
                };
                if best.is_none_or(|(b, _, _)| score < b) {
                    best = Some((score, cell_world, pad_loc));
                }
                break;
            }
        }
        best.map(|(_, world_pos, pad_loc)| (world_pos, pad_loc))
    }

    /// Calve real 75.0 kg mineral ore boulders whenever mining edits excavate
    /// natural golden `ORE` (`MaterialId(2)`) cells on planet 0 in ISRU mode.
    pub(super) fn spawn_mined_isru_ore(&mut self) {
        let sites = std::mem::take(&mut self.world.terrain.mined_ore_sites);
        if sites.is_empty() {
            return;
        }
        let Some(heavy) = self.world.terrain.heavy_launch.as_ref() else {
            return;
        };
        if !heavy.isru_mode {
            return;
        }
        let planet0 = physics::planet_entity(0);
        let frame = self.planet_motion(0);
        let mut to_spawn = Vec::new();
        {
            let heavy = self.world.terrain.heavy_launch.as_mut().unwrap();
            let max_total = if heavy.foundry.is_some() {
                MAX_TOTAL_FOUNDRY_ORE
            } else {
                MAX_TOTAL_ISRU_ORE
            };
            for (body, center, cells) in sites {
                if body != planet0 {
                    continue;
                }
                heavy.mined_ore_cells = heavy.mined_ore_cells.saturating_add(cells);
                heavy.total_ore_cells_mined = heavy.total_ore_cells_mined.saturating_add(cells);
                while heavy.mined_ore_cells >= ORE_CELLS_PER_BOULDER
                    && heavy.feedstock.len() + to_spawn.len() < MAX_LIVE_ISRU_ORE
                    && heavy.ore_spawned_total + to_spawn.len() as u32 <= max_total
                {
                    heavy.mined_ore_cells -= ORE_CELLS_PER_BOULDER;
                    to_spawn.push(center);
                }
            }
        }
        if to_spawn.is_empty() {
            return;
        }
        for center in to_spawn {
            let Some(cell_local) = self
                .world
                .terrain
                .planets
                .get(&0)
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
            let seq = self
                .world
                .terrain
                .heavy_launch
                .as_ref()
                .unwrap()
                .ore_spawned_total;
            let id = PhysicsId::new(ORE_BOULDER_BASE + u64::from(seq));
            let vel = motion::point_velocity(frame, spawn_pos) + local_up * 1.4;
            if let Some(piece) =
                insert_ore_boulder(self, id, spawn_pos, angle, vel, frame.angular_velocity)
            {
                let heavy = self.world.terrain.heavy_launch.as_mut().unwrap();
                heavy.ore_spawned_total += 1;
                heavy.feedstock.push(piece);
                heavy.ore_boulders.insert(id);
                self.world.physics.material_queries_dirty = true;
            }
        }
    }

    pub(super) fn heavy_pad_pose(&self) -> Option<(Vec2, Vec2, Vec2)> {
        let heavy = self.world.terrain.heavy_launch.as_ref()?;
        let frame = self.planet_motion(0);
        let origin = frame.position + heavy.pad_local_origin.rotate_radians(frame.angle);
        let up = heavy.pad_local_up.rotate_radians(frame.angle).normalized();
        let right = Vec2::new(up.y, -up.x);
        Some((origin, up, right))
    }

    pub(super) fn heavy_trench_status(&self) -> (bool, f32) {
        let Some((origin, up, _)) = self.heavy_pad_pose() else {
            return (false, 0.0);
        };
        if self.world.physics.material_queries_dirty {
            return (false, 0.0);
        }
        let depth = self
            .world
            .physics
            .material_ground_ray(0, origin + up * SILL_TOP, -up, 6.0)
            .map_or(6.0, |hit| (hit.distance - SILL_TOP).max(0.0));
        let upright_angle = libm::atan2f(up.y, up.x);
        let half_len = ThrusterSpec::HEAVY.exhaust_length * 0.5;
        let center = origin + up * (SILL_TOP + SLED_DECK_HEIGHT - half_len);
        let clear = self.world.physics.world.current_cuboid_is_clear(
            center,
            upright_angle,
            Vec2::new(half_len, ThrusterSpec::HEAVY.nozzle_radius),
            engine_rapier::world::CollisionGroups::ALL,
            &[pilot_physics_id(PlayerId::PLAYER_1), BOOSTER, SLED],
        );
        (clear, depth)
    }

    fn crew_launch_view(&self) -> Option<CrewLaunchView<'_>> {
        let heavy = self.world.terrain.heavy_launch.as_ref()?;
        let tank = heavy.tank.as_ref()?;
        Some(CrewLaunchView {
            pad: heavy.pad,
            booster: &heavy.booster,
            tank,
            feedstock: &heavy.feedstock,
            airborne: heavy.flight.is_some(),
        })
    }

    /// Hand off the crewed heavy launch complex to the canonical autonomous
    /// `CrewLauncher` controller without altering the pilot or physics world.
    pub fn crew_launch_controller(&self) -> Option<CrewLauncher> {
        let view = self.crew_launch_view()?;
        Some(CrewLauncher::resume(
            view,
            self.pilots.first()?.body()?,
            &self.world.physics.world,
        ))
    }

    /// Compute one 60 Hz action packet from the canonical `CrewLauncher` using
    /// only ordinary on-foot hand, tool, and valve controls.
    pub fn crew_launcher_actions(&self, launcher: &mut CrewLauncher) -> Option<[Action; 3]> {
        let view = self.crew_launch_view()?;
        let pilot = self.pilots.first()?;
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
        if self.is_foundry_trial()
            && launcher.stage()
                == engine_rapier::spaceling::shelter::crew_launch::CrewLaunchStage::SeatTank
            && let Some((pad_origin, _pad_up, pad_right)) = self.heavy_pad_pose()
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
        Some(SurfaceSortieAction::from_hand(input).with_launch(
            pilot.owner,
            launcher.tool_held(),
            launcher.fire_held(),
        ))
    }

    /// Hand off the orbital rendezvous mission to the closed-loop
    /// `RendezvousLauncher` without altering the pilot or physics world.
    pub fn rendezvous_controller(&self) -> Option<RendezvousLauncher> {
        RendezvousLauncher::resume(self)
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
        let heavy = self.world.terrain.heavy_launch.as_ref()?;
        let world = &self.world.physics.world;
        let sled_pose = world.motion(heavy.pad.sled.body())?;
        let booster_pose = world.motion(heavy.booster.body())?;
        let tank_pose = heavy.tank.as_ref().and_then(|t| world.motion(t.body()));
        let pilot_seat = self.pilots.get(player)?;
        let pilot = pilot_seat.body();
        let boarded = pilot_seat.aboard_ship();
        if pilot.is_none() && !boarded {
            return None;
        }
        let planet_center = self.world.planets[0].position;
        let queries_ok = !self.world.physics.material_queries_dirty;
        let sled_locked = heavy.pad.sled_locked(world);
        let mounted = heavy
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
        let (trench_clear, trench_depth) = self.heavy_trench_status();
        let pad_pose = self.heavy_pad_pose();
        let gantry_top = self.heavy_gantry_top();
        let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
        let deck_half = Vec2::new(1.55, deck_h);
        let active_foundry_recipe = heavy.active_foundry_recipe(world);
        let foundry_obs = heavy.foundry.as_ref().and_then(|f| {
            f.observe(
                world,
                &heavy.feedstock,
                &heavy.ore_boulders,
                active_foundry_recipe,
                pad_pose,
                deck_half,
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
                        let upright = Vec2::from_radians(tp.angle).dot(up) >= 0.85;
                        (-3.36..=-0.28).contains(&loc.x)
                            && (gantry_top + 0.14..=gantry_top + 0.58).contains(&loc.y)
                            && upright
                    })
                }));
        let ore_on_gantry = if deck_bolted {
            pad_pose.map_or(0, |(origin, up, right)| {
                heavy
                    .feedstock
                    .iter()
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
            self.nearest_surface_ore_cell().map(|(w, _)| w)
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
        let anchoring_sill = heavy.sill_anchor_target.is_some();
        let bolting_gantry = heavy.pad_build_target.is_some();
        let foundry_busy = foundry_obs.is_some_and(|f| f.anchoring || f.smelting);
        let hand = heavy
            .sill_anchor_hand
            .or(heavy.pad_build_hand)
            .or(foundry_obs.and_then(|f| f.hand))
            .or_else(|| heavy.tool.hand());
        let progress = if anchoring_sill {
            (heavy.sill_anchor_elapsed / SILL_ANCHOR_SECONDS).clamp(0.0, 1.0)
        } else if bolting_gantry {
            (heavy.pad_build_elapsed / SILL_ANCHOR_SECONDS).clamp(0.0, 1.0)
        } else if foundry_busy {
            foundry_obs.map_or(0.0, |f| f.progress)
        } else {
            heavy.tool.progress()
        };
        Some(HeavyLaunchObservation {
            sled: sled_pose.position,
            sled_angle: sled_pose.angle,
            booster: booster_pose.position,
            booster_angle: booster_pose.angle,
            gimbal: if heavy.burning {
                heavy.booster.last_gimbal()
            } else {
                0.0
            },
            tank,
            tank_cast,
            foundry: foundry_obs,
            remaining,
            burning: heavy.burning,
            airborne: heavy.flight.is_some(),
            sled_locked,
            mounted,
            harnessed,
            ready: queries_ok
                && heavy.flight.is_none()
                && heavy
                    .tank
                    .as_ref()
                    .zip(pilot)
                    .is_some_and(|(t, body)| heavy.pad.ready(body, world, &heavy.booster, t)),
            exhaust_clear: queries_ok && heavy.booster.exhaust_clear(world),
            broken: all_joints
                .into_iter()
                .flatten()
                .any(|id| world.connection(id).is_some_and(|c| c.failure.is_some())),
            field_prep: heavy.field_prep,
            isru_mode: heavy.isru_mode,
            scratch_pad: heavy.scratch_pad,
            bolting_gantry,
            piers: [front_pier_pin, rear_pier_pin],
            pier_targets,
            deck_bolted,
            deck_target,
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
            feedstock_count: heavy.feedstock.len(),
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
        })
    }

    pub(super) fn control_heavy_launch(&mut self, player: usize, dt: f32) {
        let mining = self.mining_observation(player).is_some_and(|m| m.held);
        let pad_pose = self.heavy_pad_pose();
        let planet_frame = self.planet_motion(0);
        let planet_body = self
            .world
            .terrain
            .planets
            .get(&0)
            .map(|p| p.assembly.body());
        let pilot = &mut self.pilots[player];
        let physics = &mut self.world.physics;
        let terrain = &mut self.world.terrain;
        let Some(heavy) = terrain.heavy_launch.as_mut() else {
            return;
        };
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
        };
        let input = pilot.input;
        let tool = pilot.wing_input;
        let fire = self.damage.held[player];
        let Occupancy::OnFoot(body) = &mut pilot.occupancy else {
            heavy.tool.interrupt(tool);
            reset_sill_anchor(heavy);
            reset_pad_build(heavy);
            reset_foundry(heavy);
            return;
        };
        if !pilot.controls_armed
            || physics.material_queries_dirty
            || mining
            || input.interact_held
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
            let footing_hit = physics.material_ground_ray_excluding(
                0,
                footing_point,
                -pad_up,
                2.0,
                Some(sill.body.entity),
            );
            let under_pilot_ok = pilot_pose.is_some_and(|p| {
                let local_x = (p - pad_origin).dot(pad_right);
                let under = pad_origin + pad_right * local_x + pad_up * 0.05;
                physics
                    .material_ground_ray_excluding(0, under, -pad_up, 1.6, Some(sill.body.entity))
                    .is_some_and(|h| h.normal.dot(pad_up) >= 0.65)
            });
            let footing_ok = sill_pose.is_some()
                && under_pilot_ok
                && footing_hit.is_some_and(|h| h.distance <= 1.25 && h.normal.dot(pad_up) >= 0.65);
            if footing_ok {
                let hit = footing_hit.unwrap();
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
                    let foot = heavy.sills[i].foot;
                    if physics
                        .world
                        .insert_connection(
                            foot,
                            ConnectionSpec {
                                root_body: ground,
                                body: sill.body,
                                root: hit.point,
                                axis: pad_up,
                                connection: Connection::new(HULL, Beam::new(0.45, 0.45, SILL_TOP))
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

            let pier_fit = |peg: TimberPeg,
                            x_range: std::ops::RangeInclusive<f32>|
             -> Option<Vec2> {
                if peg.anchored(&physics.world) || physics.world.connection(peg.foot).is_some() {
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
                && physics.world.connection(heavy.deck_joint).is_none()
                && heavy
                    .rear_deck_joint
                    .is_none_or(|id| physics.world.connection(id).is_none())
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

        // Reusable Field Foundry: bedrock anchoring (`1.0 s`) and mass-conserving
        // induction smelting (`1.5 s`, consuming a real 75 kg ore boulder to cast
        // a real physical structural part or dry heavy propellant tank).
        if heavy.foundry.is_some()
            && let Some((pad_origin, pad_up, pad_right)) = pad_pose
            && let Some(ground) = planet_body
        {
            let gantry_top = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x - 0.002;
            let deck_h = (gantry_top - (SILL_TOP + GANTRY_PIER_HEIGHT)) * 0.5;
            let deck_half = Vec2::new(1.55, deck_h);
            let candidate_recipe = heavy
                .active_foundry_recipe(&physics.world)
                .filter(|&r| !heavy.recipe_part_exists(&physics.world, r));
            let (handled, cast_req) = {
                let feedstock = &heavy.feedstock;
                let ore_boulders = &heavy.ore_boulders;
                let foundry = heavy.foundry.as_mut().unwrap();
                foundry.step_control(
                    physics,
                    body,
                    ground,
                    feedstock,
                    ore_boulders,
                    candidate_recipe,
                    pad_origin,
                    pad_up,
                    pad_right,
                    deck_half,
                    dt,
                )
            };
            if let Some(req) = cast_req {
                // Strictly mass-conserving pour: consume the 75 kg ore boulder
                // before inserting the cast hardware rigid body (`<= 72 kg`).
                physics.world.remove_entity(req.boulder_id);
                if req.boulder_index < heavy.feedstock.len()
                    && heavy.feedstock[req.boulder_index].body.entity == req.boulder_id
                {
                    heavy.feedstock.remove(req.boulder_index);
                } else {
                    heavy.feedstock.retain(|p| p.body.entity != req.boulder_id);
                }
                heavy.ore_boulders.remove(&req.boulder_id);
                terrain.wood.remove(&req.boulder_id);
                match req.recipe {
                    super::foundry::FoundryRecipe::FrontPier => {
                        let _ = insert_gantry_part_into(
                            &mut physics.world,
                            &mut terrain.wood,
                            GANTRY_PIER,
                            SCRATCH_PIER_HALF,
                            SCRATCH_GANTRY_PART_MASS,
                            0.45,
                            req.position,
                            req.angle,
                            planet_frame,
                        );
                    }
                    super::foundry::FoundryRecipe::RearPier => {
                        let _ = insert_gantry_part_into(
                            &mut physics.world,
                            &mut terrain.wood,
                            GANTRY_PIER_REAR,
                            SCRATCH_PIER_HALF,
                            SCRATCH_GANTRY_PART_MASS,
                            0.45,
                            req.position,
                            req.angle,
                            planet_frame,
                        );
                    }
                    super::foundry::FoundryRecipe::TrussDeck => {
                        let _ = insert_gantry_part_into(
                            &mut physics.world,
                            &mut terrain.wood,
                            GANTRY_DECK,
                            deck_half,
                            SCRATCH_GANTRY_PART_MASS,
                            0.65,
                            req.position,
                            req.angle,
                            planet_frame,
                        );
                    }
                    super::foundry::FoundryRecipe::HeavyTank => {
                        if let Some(tank) = PropellantTank::insert_with_spec(
                            &mut physics.world,
                            HEAVY_TANK,
                            BodyMotion {
                                position: req.position,
                                angle: req.angle,
                                linear_velocity: motion::point_velocity(planet_frame, req.position),
                                angular_velocity: planet_frame.angular_velocity,
                            },
                            TankSpec::HEAVY,
                            0.0,
                        ) {
                            heavy.tank = Some(tank);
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
        if let Some(consumed) = heavy.tool.work_heavy_launch(
            heavy.pad,
            &heavy.booster,
            tank,
            &heavy.feedstock,
            body,
            world,
            pilot.facing,
            true,
            dt,
        ) {
            heavy.feedstock.retain(|p| p.body.entity != consumed);
            heavy.ore_boulders.remove(&consumed);
            terrain.wood.remove(&consumed);
        }
    }
}

#[cfg(test)]
mod tests;
