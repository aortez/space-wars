//! Seeded continental lakes and seas for Material Spacewars planets (#1044).
//!
//! When water is enabled for a Material Spacewars match, a deterministic subset
//! of destructible planets (1 planet in a 2–3 planet match, 1–2 in a 4–5 planet
//! match) carves 1–2 sloped surface basins strictly outside starting ship and
//! outpost arcs, then fills only those basins below the surrounding continental
//! rim so dry ground remains available for bases, landings, and tank battles.

use std::f64::consts::{PI, TAU};

use engine_core::Vec2;
use engine_terrain::{Brush, EditMode, TerrainEdit};

use crate::{
    BODY_BOUNDS_RADIUS_SCALE, SpacewarsState, random_range_f32, seeded_rng,
    surface_sortie::SurfaceSortieState, terrain,
};

const LAKE_SEED_SALT: u64 = 0x5741_5445_524C_414B;
const MIN_LAKE_PLANET_RADIUS: f32 = 38.0;
const DRY_AVOID_MARGIN_RAD: f64 = 0.55;
const SHORE_FREEBOARD_METERS: f64 = 1.35;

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

fn carve_basin_in_terrain(
    state: &mut SpacewarsState,
    planet_index: usize,
    basin: LakeBasinSpec,
) -> bool {
    let Some(&planet) = state.planets.get(planet_index) else {
        return false;
    };
    if !state.terrain.planets.contains_key(&planet_index) {
        return false;
    }
    let bed_nominal = planet.radius * BODY_BOUNDS_RADIUS_SCALE;
    let arc_meters = (2.0 * basin.half_arc * f64::from(bed_nominal)).max(6.0);
    let steps = (arc_meters / 2.0).ceil().clamp(5.0, 28.0) as usize;
    let mut queued = 0usize;

    for i in 0..steps {
        let frac = if steps == 1 {
            0.0
        } else {
            (i as f64 / (steps - 1) as f64) * 2.0 - 1.0
        };
        let u = frac * 0.85;
        let theta = (basin.local_angle + u * basin.half_arc).rem_euclid(TAU);
        let bell = 0.5 * (1.0 + (PI * frac.abs()).cos());
        let depth = (basin.max_depth * bell).max(1.8);
        let brush_radius = (depth + 0.5).round().clamp(2.0, 10.0) as u32;
        let local_pos = Vec2::new(theta.cos() as f32, theta.sin() as f32) * (bed_nominal + 0.5);
        let Some(center) = state
            .planet_terrain(planet_index)
            .and_then(|field| field.local_to_cell(local_pos))
        else {
            continue;
        };
        if state
            .queue_planet_edit(
                planet_index,
                TerrainEdit {
                    brush: Brush::Circle {
                        center,
                        radius: brush_radius,
                    },
                    mode: EditMode::Remove,
                },
            )
            .is_ok()
        {
            queued += 1;
        }
    }
    queued > 0
}

/// Carves `basins` into `planet_index`'s destructible terrain, commits the
/// updated colliders cleanly (without generating loose-dirt debris from world
/// generation), and fills only the carved basin arcs below the dry continental
/// rim. Returns total liquid volume added (m²).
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

    let mut carved_any = false;
    for &basin in basins {
        carved_any |= carve_basin_in_terrain(state, planet_index, basin);
    }
    if !carved_any {
        return 0.0;
    }

    // Commit world-gen basins without spawning loose-dirt grains if loose dirt
    // was already enabled on the match.
    let saved_loose = state.terrain.loose.take();
    terrain::commit(state);
    state.terrain.loose = saved_loose;

    let Ok(water_idx) = state.enable_planet_water_empty(planet_index) else {
        return 0.0;
    };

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

        // Keep waterline strictly below dry continental rims so each lake sits
        // in hydrostatic equilibrium inside its carved banks.
        let waterline = bed_nominal - SHORE_FREEBOARD_METERS;
        if waterline <= min_bed + 1.0 {
            continue;
        }
        if let Ok(added) = state.fill_planet_water_arc(
            planet_index,
            basin.local_angle,
            basin.half_arc * 0.95,
            waterline,
        ) {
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
            angular_distance(angle, other.local_angle) >= half_arc + other.half_arc + 0.65
        });
        if clear_of_avoid && clear_of_existing {
            return Some(angle);
        }
    }
    None
}

impl SurfaceSortieState {
    /// Seeds uncommon continental lakes and seas onto a deterministic subset of
    /// destructible Material Spacewars planets (typically 1 planet in a 2–3
    /// planet match, 1–2 in a 4–5 planet match), strictly avoiding starting
    /// ships and outposts. Returns the number of planets seeded with water.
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
                let angle = (f64::from(offset.y).atan2(f64::from(offset.x))
                    - f64::from(planet.wrapper_angle))
                .rem_euclid(TAU);
                avoid_by_planet[p_idx].push(angle);
            }
            if let Some(snapshot) = pilot.snapshot(&self.world.physics) {
                let offset = snapshot.motion.position - planet.position;
                let angle = (f64::from(offset.y).atan2(f64::from(offset.x))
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

        let eligible: Vec<usize> = (0..self.world.planets.len())
            .filter(|&i| {
                self.world.terrain.planets.contains_key(&i)
                    && self.world.planets[i].radius >= MIN_LAKE_PLANET_RADIUS
            })
            .collect();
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

        // Keep lakes uncommon at first: 1 planet in a 2–3 planet match, 1–2 in
        // a 4–5 planet arena, preferring neutral worlds most of the time.
        let target_planets = if eligible.len() >= 4 && random_range_f32(&mut rng, 0.0, 1.0) < 0.35 {
            2
        } else {
            1
        };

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
            let broad_sea = random_range_f32(&mut rng, 0.0, 1.0) < 0.60;
            let desired_basins = if broad_sea { 1 } else { 2 };
            let mut basins = Vec::new();
            for _ in 0..desired_basins {
                let half_arc = if broad_sea {
                    f64::from(random_range_f32(&mut rng, 0.36, 0.48))
                } else {
                    f64::from(random_range_f32(&mut rng, 0.22, 0.31))
                };
                let max_depth = f64::from(random_range_f32(&mut rng, 6.0, 8.0))
                    .min(radius * 0.15)
                    .max(4.5);
                if let Some(local_angle) =
                    pick_safe_basin_angle(&mut rng, half_arc, &avoid_by_planet[planet_idx], &basins)
                {
                    basins.push(LakeBasinSpec {
                        local_angle,
                        half_arc,
                        max_depth,
                    });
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
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine_common::Scenario;
    use engine_rapier::spaceling::{SpacelingAssembly, SpacelingControl};

    use super::*;
    use crate::surface_sortie::{
        SurfaceSortieAction, SurfaceSortieScenario, match_rules::MatchRoster, motion::SurfaceFrame,
        pilot::LandingSiteId, pilot_physics_id,
    };
    use crate::{PlayerId, rotation_for_direction};

    const STEP_DT: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn seeded_material_match_lakes_are_uncommon_dry_at_starts_and_hydrostatic() {
        for seed in 0..8_u64 {
            let mut state = SurfaceSortieScenario::init_material_match(seed);
            let planet_count = state.world.planets.len();
            assert!(planet_count >= 2);

            let wet_planets = state.enable_seeded_planet_water(seed);
            assert_eq!(
                wet_planets, 1,
                "expected 1 lake planet in 2-seat match seed {seed}"
            );
            // Idempotent repeat call returns the same count without refilling.
            let initial_volume = state.world.planetary_water().unwrap().total_volume();
            assert!(
                initial_volume > 50.0,
                "expected real lake volume on seed {seed}"
            );
            assert_eq!(state.enable_seeded_planet_water(seed), 1);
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

            // Step 90 ticks: lakes remain trapped in their basins and conserve volume.
            for _ in 0..90 {
                SurfaceSortieScenario::step(&mut state, &[], STEP_DT);
            }
            let after_volume = state.world.planetary_water().unwrap().total_volume();
            assert!(
                (after_volume - initial_volume).abs() < 1e-3,
                "seed {seed} lake volume drifted: {initial_volume} -> {after_volume}"
            );
        }

        // 4-seat arena seeds 1..=2 wet planets out of 5 (uncommon).
        let mut four =
            SurfaceSortieScenario::init_material_match_roster(42, MatchRoster::free_for_all(4));
        let wet_four = four.enable_seeded_planet_water(42);
        assert!(
            (1..=2).contains(&wet_four),
            "expected 1..=2 lake planets in 5-planet arena, got {wet_four}"
        );
    }

    #[test]
    fn base_and_landing_site_searches_reject_lakes_and_accept_dry_continents() {
        let mut state = SurfaceSortieScenario::init_material_match(11);
        let planet_idx = 0;
        let planet = state.world.planets[planet_idx];
        // Pick a lake angle directly opposite Player 1's starting ship.
        let ship_dir = (state.world.ships[0].position - planet.position).normalized();
        let ship_local = (f64::from(ship_dir.y).atan2(f64::from(ship_dir.x))
            - f64::from(planet.wrapper_angle))
        .rem_euclid(TAU);
        let lake_angle = (ship_local + PI).rem_euclid(TAU);

        let added = install_planet_lakes(
            &mut state.world,
            planet_idx,
            &[LakeBasinSpec {
                local_angle: lake_angle,
                half_arc: 0.42,
                max_depth: 7.0,
            }],
        );
        assert!(added > 80.0);

        // One step clears `material_queries_dirty` after carving.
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

        // Landing site bearing inside the lake must be rejected; at least one
        // dry continental bearing must be accepted.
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
        let any_dry_landing =
            (0..crate::surface_sortie::pilot::LANDING_SITE_COUNT).any(|bearing| {
                state
                    .pilot_landing_site(
                        0,
                        LandingSiteId {
                            planet: planet_idx,
                            bearing,
                        },
                    )
                    .is_some()
            });
        assert!(
            any_dry_landing,
            "dry continents must remain landable on a lake planet"
        );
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
                max_depth: 7.5,
            }],
        );
        assert!(added > 80.0);
        SurfaceSortieScenario::step(&mut state, &[], STEP_DT);

        let pose = state.world.planetary_water().unwrap().planets()[0].pose();
        let col = state.world.planetary_water().unwrap().planets()[0].angle_to_column(lake_angle);
        let bed_r = state.world.planetary_water().unwrap().planets()[0].bed_radii()[col];
        let surf_r = state.world.planetary_water().unwrap().planets()[0].surface_radius_at(col);
        assert!(
            surf_r - bed_r > 4.0,
            "expected deep swimmable lake, depth={}",
            surf_r - bed_r
        );

        // Place an on-foot spaceling with equipped jetpack deep inside the lake.
        let deep_r = bed_r + 1.8;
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
        // Put the ship out of the way and set the pilot on foot.
        state.world.ships[0].position = pose.world_point(surf_r + 30.0, lake_angle + PI);
        state.pilots[0].control = SpacelingControl::default();
        state.pilots[0].set_on_foot(body);
        state.pilots[0].controls_armed = true;

        // Step with Jump + Walk held: underwater, the spaceling swims (kicking
        // radially outward and paddling laterally) while jetpack stays OFF
        // until the visor clears the surface, then jetpack ignites and lifts clear.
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

            let visor = engine_rapier::spaceling::swimming::visor_position(
                SurfaceSortieState::spec(),
                snap.motion,
            );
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
            "spaceling never entered swimming mode underwater"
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
}
