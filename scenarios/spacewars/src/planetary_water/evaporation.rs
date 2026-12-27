//! Lake water stays on its planet, either in the polar grid or as vapor.
//! Sample the completed rotating surface four times per simulated second.
use super::live::WaterPlanetSlot;
use crate::{SpacewarsState, climate, surface_sortie::SurfaceSortieState};
use engine_common::MatchClimate;
use engine_water::planetary::{PlanetaryWaterWorld, annular_volume};
use std::f64::consts::TAU;

const INTERVAL_S: f64 = 0.25;
// Gameplay tuning for a ten-minute match. Equivalent depth loss at 40 °C
// under a high sun, before air density, moisture and saturation.
const DRY_RATE_M_S: f64 = 0.05;
// Liquid-equivalent fraction of a thick shell's cross-section at saturation.
const VAPOR_FRACTION: f64 = 0.075;

#[derive(Debug, Clone)]
pub(crate) struct Evaporation {
    climates: Vec<MatchClimate>,
    elapsed: f64,
}

impl SurfaceSortieState {
    /// Set up after seeding the lakes and atmosphere. This does not require
    /// plants, change basin generation, or refill any water.
    pub fn enable_lake_evaporation(&mut self, choice: MatchClimate) {
        if self.world.atmosphere_profiles().is_empty() {
            return;
        }
        if let Some(water) = &mut self.world.planetary_water {
            water.evaporation.get_or_insert_with(|| Evaporation {
                climates: climate::assignments(self.world.seed, self.world.planets.len(), choice),
                elapsed: 0.,
            });
        }
    }
}

// The day/night estimate is shared with plants. Warm water can still
// evaporate slowly overnight. Frozen surfaces and vacuum supply no vapor.
fn rate(climate: MatchClimate, density: u16, sun: f64) -> f64 {
    let (temperature, moisture) = climate::conditions(climate, density, sun > 0.);
    if temperature <= 0 || density == 0 {
        return 0.;
    }
    let warmth = f64::from(temperature) / 40.;
    let dryness = 1. - f64::from(moisture) / 1600.;
    let ventilation = 1.35 - 0.65 * f64::from(density) / 1000.;
    DRY_RATE_M_S * warmth * dryness * ventilation * (0.18 + 0.82 * sun)
}

impl Evaporation {
    pub(super) fn advance(
        &mut self,
        state: &SpacewarsState,
        water: &mut PlanetaryWaterWorld,
        slots: &mut [WaterPlanetSlot],
        dt: f64,
    ) {
        self.elapsed += dt;
        if self.elapsed < INTERVAL_S {
            return;
        }
        self.elapsed -= INTERVAL_S;
        let Ok(air) = state.atmosphere_field(0.) else {
            return;
        };
        for slot in slots {
            // An airless planet cannot borrow a neighbor's passing shell.
            let Some(layer) = air
                .layers()
                .iter()
                .find(|l| l.planet.index() == slot.planet_index)
            else {
                continue;
            };
            let profile = layer.profile.v1();
            let radius = f64::from(layer.radius);
            let shell = annular_volume(radius, radius + f64::from(profile.height), TAU);
            let density = climate::relative_density(profile.surface_density);
            let capacity = VAPOR_FRACTION * shell * f64::from(density) / 1000.;
            let vapor = water.planets()[slot.water_index].vapor_volume();
            let unsaturated = (1. - vapor / capacity).max(0.);
            let climate = self.climates[slot.planet_index];
            water
                .evaporate(slot.water_index, capacity, |pool, col| {
                    let pose = pool.pose();
                    let up = pose.radial_dir(pool.column_angle(col));
                    let point = pose.center + up * pool.surface_radius_at(col) as f32;
                    let sun = state.sun.map_or(0., |sun| {
                        up.dot((sun.position - point).normalized()).clamp(0., 1.)
                    });
                    let local = climate::relative_density(layer.density(point));
                    rate(climate, local, f64::from(sun)) * unsaturated * INTERVAL_S
                })
                .expect("registered water planet with finite atmospheric capacity");
            if let Some(cloud) = &mut slot.cloud {
                cloud.gather(water, slot.water_index, climate, capacity, INTERVAL_S);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{atmosphere::Profile, surface_sortie::SurfaceSortieScenario};
    use engine_common::{MatchClimate::*, Scenario};
    use std::time::Duration;

    fn lake() -> SurfaceSortieState {
        let mut game = SurfaceSortieScenario::init_material_match(18);
        game.enable_seeded_atmospheres(18);
        assert_eq!(game.enable_seeded_planet_water(18), 1);
        game
    }

    fn advance(game: &mut SurfaceSortieState, ticks: u64) {
        let start = game.tick();
        for _ in 0..ticks {
            SurfaceSortieScenario::step(game, &[], Duration::from_nanos(16_666_667));
        }
        assert_eq!(game.tick(), start + ticks);
    }

    #[test]
    fn heat_air_and_sun_change_evaporation() {
        let day = rate(Mild, 327, 1.);
        assert!(day > rate(Mild, 1000, 1.));
        assert!(day > rate(Mild, 327, 0.));
        assert_eq!(rate(Frost, 327, 0.), 0.);
        assert!(rate(Frost, 327, 1.) > 0.);
        assert_eq!(rate(Arid, 0, 1.), 0.);
        assert!(rate(Arid, 327, 1.) > day && day > rate(Humid, 327, 1.));
    }

    #[test]
    fn the_same_lake_loses_more_water_in_arid_air_and_every_drop_is_accounted_for() {
        let initial = lake();
        let start = initial.planetary_water_diagnostics().unwrap();
        let run = |choice| {
            let mut game = initial.clone();
            game.enable_lake_evaporation(choice);
            assert_eq!(game.planetary_water_diagnostics(), Some(start));
            let mut vapor = 0.;
            for _ in 0..60 {
                advance(&mut game, 60);
                let d = game.planetary_water_diagnostics().unwrap();
                assert!(d.vapor_volume >= vapor);
                assert!((start.total_volume - d.total_volume).abs() < 1e-6);
                assert!(
                    (start.total_volume - d.surface_volume - d.droplet_volume - d.vapor_volume)
                        .abs()
                        < 1e-6
                );
                vapor = d.vapor_volume;
            }
            game.planetary_water_diagnostics().unwrap()
        };
        let arid = run(Arid);
        let humid = run(Humid);
        assert!(arid.vapor_volume > humid.vapor_volume && humid.vapor_volume > 0.);
        assert!(arid.surface_volume < humid.surface_volume);
    }

    #[test]
    fn the_same_arid_lake_evaporates_faster_in_thin_air_and_stops_in_vacuum() {
        let initial = lake();
        let index = initial.wet_planet_indices()[0];
        let run = |profile| {
            let mut game = initial.clone();
            if let Some(profile) = profile {
                game.world.atmospheres[index] = profile;
            } else {
                game.disable_atmospheres();
            }
            game.enable_lake_evaporation(Arid);
            advance(&mut game, 60);
            game.planetary_water_diagnostics().unwrap().vapor_volume
        };
        let thick = run(Some(Profile::Thick));
        assert!(run(Some(Profile::Thin)) > thick && thick > 0.);
        assert_eq!(run(Some(Profile::Airless)), 0.);
        assert_eq!(run(None), 0.);
    }

    #[test]
    fn cloning_between_samples_preserves_water_and_the_plant_climate() {
        let mut game = lake();
        game.enable_lake_evaporation(Varied);
        game.enable_match_plants();
        let water = game.world.planetary_water.as_ref().unwrap();
        assert_eq!(
            water.evaporation.as_ref().unwrap().climates,
            game.match_planting().unwrap().planet_climates
        );
        advance(&mut game, 44);
        let mut replay = game.clone();
        advance(&mut game, 61);
        advance(&mut replay, 61);
        let a = game.world.planetary_water().unwrap();
        let b = replay.world.planetary_water().unwrap();
        assert!(a.ledger().vapor_volume > 0.);
        assert_eq!(a.ledger(), b.ledger());
        assert_eq!(a.planets()[0].volumes(), b.planets()[0].volumes());
    }
}
