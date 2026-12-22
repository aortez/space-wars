//! Seeded continental lakes and seas for Material Spacewars planets (#1044).
//!
//! When water is enabled for a Material Spacewars match, a deterministic subset
//! of destructible planets (1–2 planets in a 3-planet match, 2–3 in a 4–5
//! planet match, always keeping dry worlds in the system) carves 1–2 deep,
//! flat-bottomed continental basins with smooth wadable beaches strictly
//! outside starting ship and outpost arcs, then flood-fills each connected
//! basin below its enclosing continental rims so dry ground remains available
//! for bases, garrisons, landings, rebuilds, and tank battles.

use std::f64::consts::{PI, TAU};

use crate::{
    BODY_BOUNDS_RADIUS_SCALE, SpacewarsState, random_range_f32, seeded_rng,
    surface_sortie::SurfaceSortieState, terrain,
};

const LAKE_SEED_SALT: u64 = 0x5741_5445_524C_414B;
const PREFERRED_LAKE_PLANET_RADIUS: f32 = 32.0;
const FALLBACK_LAKE_PLANET_RADIUS: f32 = 22.0;
const DRY_AVOID_MARGIN_RAD: f64 = 0.45;
/// Caps `depth / (beach_arc * bed_nominal)` so the raised-cosine beach slope
/// stays below ~27° (`normal.dot(up) >= 0.89 >> 0.65`) and spacelings can
/// smoothly wade onto both shores without getting stuck on steep ledges, while
/// wider seas carve a flat deep abyssal floor between the two beaches.
const MAX_BEACH_DEPTH_TO_RAMP: f64 = 0.32;
const MIN_BEACH_ARC_FRACTION: f64 = 0.28;

/// Descriptor of one carved continental basin on a planet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LakeBasinSpec {
    pub local_angle: f64,
    pub half_arc: f64,
    pub max_depth: f64,
}

fn angular_distance(a: f64, b: f64) -> f64 {
    let mut d = (a - b).rem_euclid(TAU);
    if d > PI {
        d = TAU - d;
    }
    d
}

fn effective_basin_depth(bed_nominal: f64, basin: LakeBasinSpec) -> f64 {
    let slope_cap = (basin.half_arc * bed_nominal * MAX_BEACH_DEPTH_TO_RAMP).max(2.0);
    basin
        .max_depth
        .min(slope_cap)
        .min(bed_nominal * 0.25)
        .max(2.0)
}

fn basin_profile_cut(bed_nominal: f64, dtheta: f64, half_arc: f64, depth: f64) -> f64 {
    if dtheta >= half_arc {
        return 0.0;
    }
    let beach_arc = (depth / (bed_nominal * MAX_BEACH_DEPTH_TO_RAMP))
        .max(half_arc * MIN_BEACH_ARC_FRACTION)
        .min(half_arc);
    let flat_half_arc = (half_arc - beach_arc).max(0.0);
    if dtheta <= flat_half_arc || beach_arc <= 1e-6 {
        depth
    } else {
        let u = (dtheta - flat_half_arc) / beach_arc;
        depth * 0.5 * (1.0 + libm::cos(PI * u))
    }
}

fn carve_basins_smoothly(
    state: &mut SpacewarsState,
    planet_index: usize,
    basins: &[LakeBasinSpec],
) -> bool {
    let Some(&planet) = state.planets.get(planet_index) else {
        return false;
    };
    let Some(planet_terrain) = state.terrain.planets.get_mut(&planet_index) else {
        return false;
    };
    let bed_nominal = f64::from(planet.radius * BODY_BOUNDS_RADIUS_SCALE);
    let clamped: Vec<(f64, f64, f64)> = basins
        .iter()
        .filter(|b| b.local_angle.is_finite() && b.half_arc.is_finite() && b.half_arc > 0.05)
        .map(|&b| {
            (
                b.local_angle,
                b.half_arc,
                effective_basin_depth(bed_nominal, b),
            )
        })
        .collect();
    if clamped.is_empty() {
        return false;
    }

    let removed = planet_terrain
        .field
        .carve_distance_band(|point| {
            let r = f64::from(point.length());
            let theta = libm::atan2(f64::from(point.y), f64::from(point.x)).rem_euclid(TAU);
            let mut max_cut = 0.0_f64;
            for &(center, half_arc, depth) in &clamped {
                let dtheta = angular_distance(theta, center);
                max_cut = max_cut.max(basin_profile_cut(bed_nominal, dtheta, half_arc, depth));
            }
            ((bed_nominal - max_cut) - r) as f32
        })
        .unwrap_or(0);

    if removed > 0 {
        terrain::refresh_planet_terrain(state, planet_index);
    }
    removed > 0
}

/// Carves smooth, gentle-bank `basins` into `planet_index`'s destructible
/// terrain, refreshes Rapier colliders and water bed radii silently, and
/// flood-fills each connected recessed basin below its enclosing continental
/// rims so lakes start in exact hydrostatic equilibrium. Returns total liquid
/// volume added (m²).
pub fn install_planet_lakes(
    state: &mut SpacewarsState,
    planet_index: usize,
    basins: &[LakeBasinSpec],
) -> f64 {
    if basins.is_empty()
        || planet_index >= state.planets.len()
        || !state.terrain.planets.contains_key(&planet_index)
    {
        return 0.0;
    }

    if !carve_basins_smoothly(state, planet_index, basins) {
        return 0.0;
    }

    let Ok(water_idx) = state.enable_planet_water_empty(planet_index) else {
        return 0.0;
    };
    // Always sync bed radii and terrain hash immediately so repeated calls on
    // an already-enabled planet see the fresh basins without stale beds or
    // phantom crater-sync diagnostics.
    state.sync_planet_bed_silently(planet_index);

    let bed_nominal = f64::from(state.planets[planet_index].radius * BODY_BOUNDS_RADIUS_SCALE);
    let mut total_added = 0.0;

    for &basin in basins {
        let min_bed = state
            .planetary_water()
            .and_then(|w| w.planets().get(water_idx))
            .map(|planet| {
                let mut best = bed_nominal;
                for col in 0..planet.columns() {
                    let theta = planet.column_angle(col);
                    if angular_distance(theta, basin.local_angle) <= basin.half_arc {
                        best = best.min(planet.bed_radii()[col]);
                    }
                }
                best
            })
            .unwrap_or(bed_nominal);

        let carved_depth = (bed_nominal - min_bed).max(0.0);
        if carved_depth < 1.4 {
            continue;
        }
        // Keep waterline strictly below dry continental rims so each sea sits
        // in exact hydrostatic equilibrium inside its carved banks while
        // filling almost the entire carved basin depth.
        let freeboard = (carved_depth * 0.06).clamp(0.50, 1.00);
        let waterline = bed_nominal - freeboard;
        if waterline <= min_bed + 0.8 {
            continue;
        }
        if let Ok(added) =
            state.fill_planet_connected_basin(planet_index, basin.local_angle, waterline)
        {
            total_added += added;
        }
    }

    total_added
}

fn pick_safe_basin_angle(
    rng: &mut crate::SpacewarsRng,
    half_arc: f64,
    avoid: &[f64],
    existing: &[LakeBasinSpec],
) -> Option<f64> {
    let start = f64::from(random_range_f32(rng, 0.0, TAU as f32));
    const CANDIDATES: usize = 36;
    for step in 0..CANDIDATES {
        let angle = (start + (step as f64 / CANDIDATES as f64) * TAU).rem_euclid(TAU);
        let clear_of_avoid = avoid
            .iter()
            .all(|&a| angular_distance(angle, a) >= half_arc + DRY_AVOID_MARGIN_RAD);
        let clear_of_existing = existing.iter().all(|other| {
            angular_distance(angle, other.local_angle) >= half_arc + other.half_arc + 0.55
        });
        if clear_of_avoid && clear_of_existing {
            return Some(angle);
        }
    }
    None
}

impl SurfaceSortieState {
    /// Seeds prominent continental lakes and seas onto a deterministic subset
    /// of destructible Material Spacewars planets (1–2 planets in a 3-planet
    /// match, 2–3 in a 4–5 planet match, always keeping dry worlds in the
    /// system), strictly avoiding starting ships and outposts. Falls back
    /// deterministically to the largest planet if all planets in a seed are
    /// below the preferred 32 m radius. Returns the number of planets seeded
    /// with water.
    pub fn enable_seeded_planet_water(&mut self, seed: u64) -> usize {
        if self.world.planetary_water().is_some() {
            return self
                .world
                .planetary_water_diagnostics()
                .map_or(0, |d| d.planets);
        }

        let mut avoid_by_planet: Vec<Vec<f64>> = vec![Vec::new(); self.world.planets.len()];
        let mut occupied_home = vec![false; self.world.planets.len()];

        for pilot in &self.pilots {
            let p_idx = pilot.planet;
            if p_idx >= self.world.planets.len() {
                continue;
            }
            occupied_home[p_idx] = true;
            let planet = self.world.planets[p_idx];
            if let Some(ship) = self.world.ships.get(pilot.vehicle_index()) {
                let offset = ship.position - planet.position;
                let angle = (libm::atan2(f64::from(offset.y), f64::from(offset.x))
                    - f64::from(planet.wrapper_angle))
                .rem_euclid(TAU);
                avoid_by_planet[p_idx].push(angle);
            }
            if let Some(snapshot) = pilot.snapshot(&self.world.physics) {
                let offset = snapshot.motion.position - planet.position;
                let angle = (libm::atan2(f64::from(offset.y), f64::from(offset.x))
                    - f64::from(planet.wrapper_angle))
                .rem_euclid(TAU);
                avoid_by_planet[p_idx].push(angle);
            }
        }
        for outpost in &self.outposts {
            if outpost.planet < avoid_by_planet.len() {
                avoid_by_planet[outpost.planet]
                    .push(f64::from(outpost.local_angle).rem_euclid(TAU));
            }
        }

        let mut eligible: Vec<usize> = (0..self.world.planets.len())
            .filter(|&i| {
                self.world.terrain.planets.contains_key(&i)
                    && self.world.planets[i].radius >= PREFERRED_LAKE_PLANET_RADIUS
            })
            .collect();
        if eligible.is_empty() {
            // Deterministic fallback when a seed generates only smaller
            // planets (< 32 m): pick the largest destructible planets >= 22 m.
            eligible = (0..self.world.planets.len())
                .filter(|&i| {
                    self.world.terrain.planets.contains_key(&i)
                        && self.world.planets[i].radius >= FALLBACK_LAKE_PLANET_RADIUS
                })
                .collect();
            eligible.sort_by(|&a, &b| {
                self.world.planets[b]
                    .radius
                    .total_cmp(&self.world.planets[a].radius)
                    .then_with(|| a.cmp(&b))
            });
        }
        if eligible.is_empty() {
            return 0;
        }

        let mut rng = seeded_rng(seed ^ LAKE_SEED_SALT);
        let neutral: Vec<usize> = eligible
            .iter()
            .copied()
            .filter(|&i| !occupied_home[i])
            .collect();
        let homes: Vec<usize> = eligible
            .iter()
            .copied()
            .filter(|&i| occupied_home[i])
            .collect();

        // Give most matches multiple seas across the system while always
        // leaving at least one dry planet: 1 in 2-planet systems, 1–2 in
        // 3-planet matches, 2 in 4-planet matches, and 2–3 in 5+ planet arenas.
        let total_planets = self.world.planets.len();
        let max_wet = eligible.len().min(total_planets.saturating_sub(1).max(1));
        let desired_planets = match total_planets {
            0 => 0,
            1..=2 => 1,
            3 => {
                if random_range_f32(&mut rng, 0.0, 1.0) < 0.70 {
                    2
                } else {
                    1
                }
            }
            4 => 2,
            _ => {
                if random_range_f32(&mut rng, 0.0, 1.0) < 0.55 {
                    3
                } else {
                    2
                }
            }
        };
        let target_planets = desired_planets.min(max_wet);

        let mut ordered = Vec::with_capacity(eligible.len());
        let prefer_neutral = random_range_f32(&mut rng, 0.0, 1.0) < 0.70;
        let (first_group, second_group) = if prefer_neutral && !neutral.is_empty() {
            (&neutral, &homes)
        } else {
            (&homes, &neutral)
        };
        for group in [first_group, second_group] {
            if group.is_empty() {
                continue;
            }
            let start =
                (random_range_f32(&mut rng, 0.0, group.len() as f32) as usize).min(group.len() - 1);
            for offset in 0..group.len() {
                ordered.push(group[(start + offset) % group.len()]);
            }
        }

        let mut seeded_planets = 0usize;
        for planet_idx in ordered {
            if seeded_planets >= target_planets {
                break;
            }
            let radius = f64::from(self.world.planets[planet_idx].radius);
            let small_planet = radius < f64::from(PREFERRED_LAKE_PLANET_RADIUS);
            let broad_sea = small_planet || random_range_f32(&mut rng, 0.0, 1.0) < 0.65;
            let desired_basins = if broad_sea { 1 } else { 2 };
            let mut basins = Vec::new();
            for _ in 0..desired_basins {
                let primary_half_arc = if small_planet {
                    f64::from(random_range_f32(&mut rng, 0.65, 0.85))
                } else if broad_sea {
                    f64::from(random_range_f32(&mut rng, 0.85, 1.25))
                } else {
                    f64::from(random_range_f32(&mut rng, 0.52, 0.72))
                };
                // Scale ocean depth proportionally to planet radius (matching
                // `spacewars-water`'s ~20–24% depth-to-radius proportion so
                // oceans read clearly from orbit and feel deep on the surface).
                let depth_fraction = if broad_sea {
                    f64::from(random_range_f32(&mut rng, 0.19, 0.24))
                } else {
                    f64::from(random_range_f32(&mut rng, 0.15, 0.20))
                };
                let max_depth = (radius * depth_fraction).min(radius * 0.25).max(5.5);
                let fallback_arcs = [
                    primary_half_arc,
                    (primary_half_arc * 0.78).max(0.44),
                    (primary_half_arc * 0.60).max(0.42),
                    0.42,
                ];
                for half_arc in fallback_arcs {
                    if let Some(local_angle) = pick_safe_basin_angle(
                        &mut rng,
                        half_arc,
                        &avoid_by_planet[planet_idx],
                        &basins,
                    ) {
                        basins.push(LakeBasinSpec {
                            local_angle,
                            half_arc,
                            max_depth,
                        });
                        break;
                    }
                }
            }
            if basins.is_empty() {
                continue;
            }
            let added = install_planet_lakes(&mut self.world, planet_idx, &basins);
            if added > 1.0 {
                seeded_planets += 1;
            }
        }

        seeded_planets
    }

    /// Returns planetary water diagnostics for this sortie world, or `None`
    /// when planetary water is disabled.
    pub fn planetary_water_diagnostics(
        &self,
    ) -> Option<crate::planetary_water::PlanetaryWaterDiagnostics> {
        self.world.planetary_water_diagnostics()
    }

    /// Read-only view of this sortie world's planets.
    pub fn planets(&self) -> &[crate::PlanetState] {
        &self.world.planets
    }

    /// Planet indices that currently have planetary water installed.
    pub fn wet_planet_indices(&self) -> Vec<usize> {
        self.world
            .planetary_water
            .as_deref()
            .map_or_else(Vec::new, |water| {
                water.slots.iter().map(|slot| slot.planet_index).collect()
            })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine_common::Scenario;
    use engine_core::Vec2;
    use engine_rapier::spaceling::{
        SpacelingAssembly, SpacelingBalance, SpacelingControl, swimming as shared_swim,
    };

    use super::*;
    use crate::surface_sortie::{
        SurfaceSortieAction, SurfaceSortieScenario, match_rules::MatchRoster, motion::SurfaceFrame,
        pilot::LandingSiteId, pilot_physics_id,
    };
    use crate::{PlayerId, rotation_for_direction};

    const STEP_DT: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn seeded_material_match_lakes_are_uncommon_dry_at_starts_and_hydrostatic() {
        // Include Codex's small-planet seeds (118, 202, 247) and previously
        // non-hydrostatic seeds (359, 746) in addition to 0..8.
        for seed in [0, 1, 2, 3, 4, 5, 6, 7, 118, 202, 247, 359, 746_u64] {
            let mut state = SurfaceSortieScenario::init_material_match(seed);
            let planet_count = state.world.planets.len();
            assert!(planet_count >= 2);

            let wet_planets = state.enable_seeded_planet_water(seed);
            assert!(
                (1..=2).contains(&wet_planets) && wet_planets < planet_count,
                "expected 1..=2 lake planets (leaving a dry world) in 2-seat match seed {seed}, got {wet_planets}/{planet_count}"
            );
            let initial_volume = state.world.planetary_water().unwrap().total_volume();
            let initial_cols: Vec<Vec<f64>> = state
                .world
                .planetary_water()
                .unwrap()
                .planets()
                .iter()
                .map(|p| p.volumes().to_vec())
                .collect();
            assert!(
                initial_volume > 60.0,
                "expected prominent sea volume on seed {seed}: {initial_volume}"
            );
            // Idempotent repeat call returns the same count without refilling.
            assert_eq!(state.enable_seeded_planet_water(seed), wet_planets);
            assert!(
                (state.world.planetary_water().unwrap().total_volume() - initial_volume).abs()
                    < 1e-6
            );

            // Starting ships must sit on dry continents (never submerged).
            for seat in 0..state.player_count() {
                let planet_idx = state.pilots[seat].planet;
                let ship_pos = state.world.ships[seat].position;
                assert!(
                    !state.world.is_world_point_wet(planet_idx, ship_pos, 1.0),
                    "seed {seed} seat {seat} started over wet lake"
                );
            }

            // Step 90 ticks: every wet planet remains in exact hydrostatic
            // equilibrium (zero spurious initial currents and zero column drift).
            let mut peak_face_v = 0.0_f64;
            for _ in 0..90 {
                SurfaceSortieScenario::step(&mut state, &[], STEP_DT);
                for planet in state.world.planetary_water().unwrap().planets() {
                    for &v in planet.face_velocities() {
                        peak_face_v = peak_face_v.max(v.abs());
                    }
                }
            }
            let max_col_drift = initial_cols
                .iter()
                .zip(state.world.planetary_water().unwrap().planets())
                .flat_map(|(before, after)| {
                    before
                        .iter()
                        .zip(after.volumes())
                        .map(|(a, b)| (a - b).abs())
                })
                .fold(0.0_f64, f64::max);
            assert!(
                peak_face_v < 1e-2,
                "seed {seed} lake started outside hydrostatic equilibrium: peak_v={peak_face_v}"
            );
            assert!(
                max_col_drift < 1e-2,
                "seed {seed} lake column volume drifted: max_col_drift={max_col_drift}"
            );
            let after_volume = state.world.planetary_water().unwrap().total_volume();
            assert!(
                (after_volume - initial_volume).abs() < 1e-3,
                "seed {seed} lake volume drifted: {initial_volume} -> {after_volume}"
            );
        }

        // 4-seat arena (including Codex's small-planet seed 8024) seeds 1..=3 wet planets
        // while keeping dry worlds in the system.
        for seed in [42, 8024_u64] {
            let mut four = SurfaceSortieScenario::init_material_match_roster(
                seed,
                MatchRoster::free_for_all(4),
            );
            let planet_count = four.world.planets.len();
            let wet_four = four.enable_seeded_planet_water(seed);
            assert!(
                (1..=3).contains(&wet_four) && wet_four < planet_count,
                "expected 1..=3 lake planets (leaving dry worlds) in arena seed {seed}, got {wet_four}/{planet_count}"
            );
        }
    }

    #[test]
    fn repeated_lake_install_syncs_bed_silently_and_fills_second_basin() {
        let mut state = SurfaceSortieScenario::init_material_match(42);
        let first = install_planet_lakes(
            &mut state.world,
            0,
            &[LakeBasinSpec {
                local_angle: 0.0,
                half_arc: 0.35,
                max_depth: 5.5,
            }],
        );
        assert!(first > 15.0, "expected first basin fill: {first}");

        let second = install_planet_lakes(
            &mut state.world,
            0,
            &[LakeBasinSpec {
                local_angle: PI,
                half_arc: 0.35,
                max_depth: 5.5,
            }],
        );
        assert!(
            second > 15.0,
            "repeated install on same planet must refresh bed and fill second basin: {second}"
        );

        SurfaceSortieScenario::step(&mut state, &[], STEP_DT);
        let diag = state.planetary_water_diagnostics().unwrap();
        assert_eq!(
            diag.crater_syncs, 0,
            "world-gen lake install must not register as gameplay crater damage: {diag:?}"
        );
    }

    #[test]
    fn base_garrison_and_landing_site_searches_reject_lakes_and_wet_hatches() {
        let mut state = SurfaceSortieScenario::init_material_match(11);
        let planet_idx = 0;
        let planet = state.world.planets[planet_idx];
        let ship_dir = (state.world.ships[0].position - planet.position).normalized();
        let ship_local = (libm::atan2(f64::from(ship_dir.y), f64::from(ship_dir.x))
            - f64::from(planet.wrapper_angle))
        .rem_euclid(TAU);
        let lake_angle = (ship_local + PI).rem_euclid(TAU);

        let added = install_planet_lakes(
            &mut state.world,
            planet_idx,
            &[LakeBasinSpec {
                local_angle: lake_angle,
                half_arc: 0.42,
                max_depth: 6.5,
            }],
        );
        assert!(added > 25.0, "expected carved lake volume: {added}");

        SurfaceSortieScenario::step(&mut state, &[], STEP_DT);

        let frame = SurfaceFrame::read(&state.world.physics, planet_idx);
        let lake_world_dir = Vec2::from_radians(frame.angle + lake_angle as f32);
        let dry_world_dir = Vec2::from_radians(frame.angle + (lake_angle + PI * 0.5) as f32);

        assert!(
            state.base_site(planet_idx, frame, lake_world_dir).is_err(),
            "base placement must reject carved lake bearing"
        );
        assert!(
            state.base_site(planet_idx, frame, dry_world_dir).is_ok(),
            "base placement must accept dry continental bearing"
        );

        // Every approved landing site must keep both its center AND its exit
        // and boarding hatches dry, while rejecting the lake bearing.
        let lake_bearing = ((((lake_angle - std::f64::consts::FRAC_PI_2).rem_euclid(TAU) / TAU)
            * f64::from(crate::surface_sortie::pilot::LANDING_SITE_COUNT))
        .round() as usize
            % usize::from(crate::surface_sortie::pilot::LANDING_SITE_COUNT))
            as u8;
        assert!(
            state
                .pilot_landing_site(
                    0,
                    LandingSiteId {
                        planet: planet_idx,
                        bearing: lake_bearing,
                    },
                )
                .is_none(),
            "bot landing site search must skip lake bearing {lake_bearing}"
        );
        let mut dry_count = 0usize;
        for bearing in 0..crate::surface_sortie::pilot::LANDING_SITE_COUNT {
            if let Some(site) = state.pilot_landing_site(
                0,
                LandingSiteId {
                    planet: planet_idx,
                    bearing,
                },
            ) {
                dry_count += 1;
                assert!(
                    !state
                        .world
                        .is_world_point_wet(planet_idx, site.hatch_position, 0.45),
                    "approved landing site bearing {bearing} placed exit hatch underwater"
                );
                for boarding in site.boarding_hatches.into_iter().flatten() {
                    assert!(
                        !state.world.is_world_point_wet(planet_idx, boarding, 0.45),
                        "approved landing site bearing {bearing} placed boarding hatch underwater"
                    );
                }
            }
        }
        assert!(
            dry_count > 0,
            "dry continents must remain landable on a lake planet"
        );

        // Seed 29 garrison check (previously spawned a tank 5.1 m underwater).
        let mut s29 = SurfaceSortieScenario::init_material_match(29);
        assert!((1..=2).contains(&s29.enable_seeded_planet_water(29)));
        for _ in 0..30 {
            SurfaceSortieScenario::step(&mut s29, &[], STEP_DT);
        }
        for tank in s29.world.tank_ids() {
            let chassis = s29
                .world
                .tank_snapshot(tank)
                .unwrap()
                .assembly
                .chassis
                .position;
            assert!(
                !s29.world.is_point_submerged(chassis),
                "seed 29 garrison tank spawned submerged at {chassis:?}"
            );
        }

        // Seed 100 landing hatch check across all planets & bearings.
        let mut s100 = SurfaceSortieScenario::init_material_match(100);
        assert!((1..=2).contains(&s100.enable_seeded_planet_water(100)));
        SurfaceSortieScenario::step(&mut s100, &[], STEP_DT);
        for p in 0..s100.world.planets.len() {
            for bearing in 0..crate::surface_sortie::pilot::LANDING_SITE_COUNT {
                if let Some(site) = s100.pilot_landing_site(0, LandingSiteId { planet: p, bearing })
                {
                    assert!(
                        !s100.world.is_world_point_wet(p, site.hatch_position, 0.45),
                        "seed 100 planet {p} bearing {bearing} approved submerged hatch"
                    );
                }
            }
        }
    }

    #[test]
    fn spacewars_spaceling_swims_in_lake_suppresses_underwater_jetpack_and_lifts_off_at_surface() {
        let mut state = SurfaceSortieScenario::init_material(42, 1);
        state.world.planets[0].wrapper_omega = 0.0;
        let lake_angle = 0.0_f64;
        let added = install_planet_lakes(
            &mut state.world,
            0,
            &[LakeBasinSpec {
                local_angle: lake_angle,
                half_arc: 0.45,
                max_depth: 6.5,
            }],
        );
        assert!(added > 25.0, "expected carved lake volume: {added}");
        SurfaceSortieScenario::step(&mut state, &[], STEP_DT);

        let pose = state.world.planetary_water().unwrap().planets()[0].pose();
        let col = state.world.planetary_water().unwrap().planets()[0].angle_to_column(lake_angle);
        let bed_r = state.world.planetary_water().unwrap().planets()[0].bed_radii()[col];
        let surf_r = state.world.planetary_water().unwrap().planets()[0].surface_radius_at(col);
        assert!(
            surf_r - bed_r > 3.5,
            "expected deep swimmable lake, depth={}",
            surf_r - bed_r
        );

        let deep_r = bed_r + 1.5;
        let up = pose.radial_dir(lake_angle);
        let start_pos = pose.world_point(deep_r, lake_angle);
        let mut body = SpacelingAssembly::insert(
            &mut state.world.physics.world,
            pilot_physics_id(PlayerId::PLAYER_1),
            start_pos,
            rotation_for_direction(up),
            SurfaceSortieState::spec(),
        )
        .unwrap();
        assert!(body.equip_jetpack(1.0));
        state.world.ships[0].position = pose.world_point(surf_r + 30.0, lake_angle + PI);
        state.pilots[0].control = SpacelingControl::default();
        state.pilots[0].set_on_foot(body);
        state.pilots[0].controls_armed = true;

        let swim_action = SurfaceSortieAction {
            horizontal: 1.0,
            primary_held: true,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1);

        let mut saw_swimming_underwater = false;
        let mut saw_jetpack_underwater = false;
        let mut saw_surface_jetpack = false;
        let mut max_radius = deep_r;
        let mut max_tangential_shift = 0.0_f64;

        for _ in 0..160 {
            SurfaceSortieScenario::step(&mut state, &[swim_action.clone()], STEP_DT);
            let snap = state.spaceling_snapshot(0).unwrap();
            let jetpack_active = state.pilots[0]
                .body()
                .and_then(|b| b.jetpack())
                .is_some_and(|j| j.active);
            let pose_now = state.world.planetary_water().unwrap().planets()[0].pose();
            let (r_now, theta_now) = pose_now.world_to_local_polar(snap.motion.position);
            max_radius = max_radius.max(r_now);
            max_tangential_shift =
                max_tangential_shift.max(angular_distance(theta_now, lake_angle) * surf_r);

            let visor = shared_swim::visor_position(SurfaceSortieState::spec(), snap.motion);
            let visor_wet = state.world.is_point_submerged(visor);
            if visor_wet {
                if snap.swimming {
                    saw_swimming_underwater = true;
                }
                if jetpack_active {
                    saw_jetpack_underwater = true;
                }
            } else if jetpack_active {
                saw_surface_jetpack = true;
            }
        }

        assert!(
            saw_swimming_underwater,
            "spaceling never entered swimming mode"
        );
        assert!(
            !saw_jetpack_underwater,
            "jetpack must stay suppressed while visor is submerged underwater"
        );
        assert!(
            saw_surface_jetpack,
            "jetpack should ignite once visor clears the waterline"
        );
        assert!(
            max_radius > surf_r + 1.5,
            "spaceling should swim to the surface and lift clear: max_r={max_radius}, surf_r={surf_r}"
        );
        assert!(
            max_tangential_shift > 1.0,
            "holding walk while swimming should paddle laterally across the lake: shift={max_tangential_shift}"
        );
    }

    #[test]
    fn visor_submerged_with_zero_disk_immersion_blocks_jetpack_and_restores_dry_friction() {
        let mut state = SurfaceSortieScenario::init_material(42, 1);
        state.world.planets[0].wrapper_omega = 0.0;
        let lake_angle = 0.0_f64;
        assert!(
            install_planet_lakes(
                &mut state.world,
                0,
                &[LakeBasinSpec {
                    local_angle: lake_angle,
                    half_arc: 0.45,
                    max_depth: 6.5,
                }],
            ) > 60.0
        );
        SurfaceSortieScenario::step(&mut state, &[], STEP_DT);

        let pose = state.world.planetary_water().unwrap().planets()[0].pose();
        let col = state.world.planetary_water().unwrap().planets()[0].angle_to_column(lake_angle);
        let surf_r = state.world.planetary_water().unwrap().planets()[0].surface_radius_at(col);
        let spec = SurfaceSortieState::spec();
        let disk_r = f64::from(shared_swim::equivalent_water_radius(spec));
        // Inverted just above the waterline: buoyancy disk clears the surface
        // (`center_r > surf_r + disk_r`), while the visor (`0.30 m` toward the
        // water) dips below `surf_r`!
        let center_r = surf_r + disk_r + 0.008;
        let up = pose.radial_dir(lake_angle);
        let mut body = SpacelingAssembly::insert(
            &mut state.world.physics.world,
            pilot_physics_id(PlayerId::PLAYER_1),
            pose.world_point(center_r, lake_angle),
            rotation_for_direction(-up),
            spec,
        )
        .unwrap();
        assert!(body.equip_jetpack(1.0));
        // Knock down first (friction becomes 0.6) to verify swimming restores 0.0.
        body.go_limp(&mut state.world.physics.world);
        assert_eq!(
            body.snapshot(&state.world.physics.world).unwrap().balance,
            SpacelingBalance::KnockedDown
        );

        let visor_before = shared_swim::visor_position(
            spec,
            body.snapshot(&state.world.physics.world).unwrap().motion,
        );
        assert!(
            state.world.is_point_submerged(visor_before),
            "expected inverted visor dipped below waterline"
        );
        let disk_imm = state.world.planetary_water().unwrap().immersion(
            engine_water::planetary::PlanetaryBodyQuery {
                center: pose.world_point(center_r, lake_angle),
                radius: disk_r as f32,
                velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
        );
        assert_eq!(
            disk_imm.submerged_area, 0.0,
            "setup must isolate visor-wet / disk-dry boundary"
        );

        state.world.ships[0].position = pose.world_point(surf_r + 30.0, lake_angle + PI);
        state.pilots[0].set_on_foot(body);
        state.pilots[0].controls_armed = true;

        let hold_jump = SurfaceSortieAction {
            primary_held: true,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1);
        SurfaceSortieScenario::step(&mut state, &[hold_jump], STEP_DT);

        let pack = state.pilots[0].body().unwrap().jetpack().unwrap();
        assert!(
            !pack.active && (pack.charge - 1.0).abs() < 1e-6,
            "jetpack ignited with submerged visor and zero disk overlap: {pack:?}"
        );
        assert_eq!(
            state.spaceling_snapshot(0).unwrap().balance,
            SpacelingBalance::Balanced,
            "swimming must restore balanced posture"
        );
        let collider = state.pilots[0].body().unwrap().collider();
        let friction = state
            .world
            .physics
            .world
            .collider_friction(collider)
            .expect("spaceling collider");
        assert!(
            friction.abs() < 1e-6,
            "swimming recovery left knockdown friction enabled: {friction}"
        );
    }

    #[test]
    fn spaceling_can_wade_out_of_both_generated_banks_without_jetpack() {
        // Test both directions across seeded lakes on Codex's failing seeds
        // (10, 381, 1919) using ONLY lateral walking/paddling (no jetpack!).
        for seed in [10, 381, 1919_u64] {
            for dir in [-1.0_f32, 1.0_f32] {
                let mut state = SurfaceSortieScenario::init_material(seed, 1);
                state.world.planets[0].wrapper_omega = 0.0;
                let lake_angle = 0.0_f64;
                assert!(
                    install_planet_lakes(
                        &mut state.world,
                        0,
                        &[LakeBasinSpec {
                            local_angle: lake_angle,
                            half_arc: 0.42,
                            max_depth: 6.5,
                        }],
                    ) > 50.0
                );
                SurfaceSortieScenario::step(&mut state, &[], STEP_DT);

                let pose = state.world.planetary_water().unwrap().planets()[0].pose();
                let col =
                    state.world.planetary_water().unwrap().planets()[0].angle_to_column(lake_angle);
                let surf_r =
                    state.world.planetary_water().unwrap().planets()[0].surface_radius_at(col);
                let start_pos = pose.world_point(surf_r - 0.5, lake_angle);
                let up = pose.radial_dir(lake_angle);
                let body = SpacelingAssembly::insert(
                    &mut state.world.physics.world,
                    pilot_physics_id(PlayerId::PLAYER_1),
                    start_pos,
                    rotation_for_direction(up),
                    SurfaceSortieState::spec(),
                )
                .unwrap();
                state.world.ships[0].position = pose.world_point(surf_r + 35.0, lake_angle + PI);
                state.pilots[0].set_on_foot(body);
                state.pilots[0].controls_armed = true;

                let walk_out = SurfaceSortieAction {
                    horizontal: dir,
                    primary_held: false,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_1);

                let mut reached_dry_bank = false;
                for _ in 0..900 {
                    SurfaceSortieScenario::step(&mut state, &[walk_out.clone()], STEP_DT);
                    let snap = state.spaceling_snapshot(0).unwrap();
                    if snap.grounded()
                        && !snap.swimming
                        && !state
                            .world
                            .is_world_point_wet(0, snap.motion.position, 0.05)
                    {
                        reached_dry_bank = true;
                        break;
                    }
                }
                assert!(
                    reached_dry_bank,
                    "seed {seed} dir {dir} spaceling failed to wade out onto dry bank without jetpack"
                );
            }
        }

        // Also verify actual seeded Material Match seas on Codex's seeds 381
        // and 1919 are wadable in both directions without jetpack.
        for seed in [381, 1919_u64] {
            for dir in [-1.0_f32, 1.0_f32] {
                let mut state = SurfaceSortieScenario::init_material_match(seed);
                assert!((1..=2).contains(&state.enable_seeded_planet_water(seed)));
                SurfaceSortieScenario::step(&mut state, &[], STEP_DT);
                let wet_p = state.wet_planet_indices()[0];
                state.world.planets[wet_p].wrapper_omega = 0.0;
                let water_planet = &state.world.planetary_water().unwrap().planets()[0];
                let (deep_col, _) = (0..water_planet.columns())
                    .map(|c| (c, water_planet.depth_at(c)))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap();
                let lake_angle = water_planet.column_angle(deep_col);
                let surf_r = water_planet.surface_radius_at(deep_col);
                let pose = water_planet.pose();
                let body = SpacelingAssembly::insert(
                    &mut state.world.physics.world,
                    pilot_physics_id(PlayerId::PLAYER_1),
                    pose.world_point(surf_r - 0.4, lake_angle),
                    rotation_for_direction(pose.radial_dir(lake_angle)),
                    SurfaceSortieState::spec(),
                )
                .unwrap();
                state.pilots[0].planet = wet_p;
                state.pilots[0].set_on_foot(body);
                state.pilots[0].controls_armed = true;

                let walk_out = SurfaceSortieAction {
                    horizontal: dir,
                    primary_held: false,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_1);
                let mut reached_dry = false;
                for _ in 0..4200 {
                    SurfaceSortieScenario::step(&mut state, &[walk_out.clone()], STEP_DT);
                    let snap = state.spaceling_snapshot(0).unwrap();
                    if snap.grounded()
                        && !snap.swimming
                        && !state
                            .world
                            .is_world_point_wet(wet_p, snap.motion.position, 0.05)
                    {
                        reached_dry = true;
                        break;
                    }
                }
                assert!(
                    reached_dry,
                    "seeded Material Match seed {seed} dir {dir} spaceling failed to wade out"
                );
            }
        }
    }
}
