//! One drifting rain cloud per wet atmosphere. The solver owns every
//! phase of the water. This host selects where and when to transfer it.
use crate::{atmosphere::Profile, surface_sortie::SurfaceSortieState};
use engine_common::{MatchClimate, RenderFrame};
use engine_core::rng::{SpacewarsRng, random_range_f32, seeded_rng};
use engine_water::planetary::{PlanetaryWaterWorld, PolarPlanet};

mod draw;

const RAIN_STREAM: u64 = 0x5241_494e_0000_0001;
const CLOUD_M2: f64 = 12.;
const BUILD_S: f64 = 7.;
const SHOWER_S: f64 = 9.;
// Let the last droplets and their splashes settle before a new bank forms.
const CLEAR_S: f64 = 5.;

#[derive(Clone, Debug)]
pub(super) struct Cloud {
    target: f64,
    initial: f64,
    radius: f64,
    anchor: f64,
    age: f64,
    first_shower: bool,
    raining: bool,
    clearing: f64,
    rng: SpacewarsRng,
}

impl SurfaceSortieState {
    /// Start after the match has assigned its air and lakes. Keep the
    /// evaporation-only entry point for the paired dry-down experiment.
    pub fn enable_water_cycle(&mut self, choice: MatchClimate) {
        self.enable_lake_evaporation(choice);
        let Some(water) = &mut self.world.planetary_water else {
            return;
        };
        for slot in &mut water.slots {
            let Some(&profile) = self.world.atmospheres.get(slot.planet_index) else {
                continue;
            };
            if profile == Profile::Airless || slot.cloud.is_some() {
                continue;
            }
            let pool = &water.world.planets()[slot.water_index];
            let initial = pool.total_volume();
            if initial <= 0. {
                continue;
            }
            slot.cloud = Some(Cloud {
                target: CLOUD_M2.min(initial * 0.1),
                initial,
                radius: pool.reference_radius() + 0.4 * f64::from(profile.v1().height),
                anchor: 0.,
                age: 0.,
                first_shower: true,
                raining: false,
                clearing: 0.,
                rng: seeded_rng(self.world.seed ^ RAIN_STREAM ^ slot.planet_index as u64),
            });
            if let Some(terrain) = self.world.terrain.planets.get(&slot.planet_index) {
                slot.sync_bed(&mut water.world, &terrain.field);
            }
        }
    }
}

// A weighted direction follows a lake across the angular seam. If
// separate basins put that direction on land, use the deepest column.
fn source(pool: &PolarPlanet) -> f64 {
    let (mut x, mut y) = (0., 0.);
    let mut deepest = 0;
    for (i, &v) in pool.volumes().iter().enumerate() {
        if v <= 0. {
            continue;
        }
        let (s, c) = libm::sincos(pool.column_angle(i));
        x += c * v;
        y += s * v;
        if pool.depth_at(i) > pool.depth_at(deepest) {
            deepest = i;
        }
    }
    let center = libm::atan2(y, x);
    if pool.depth_at(pool.angle_to_column(center)) > 0. {
        center
    } else {
        pool.column_angle(deepest)
    }
}

impl Cloud {
    pub(super) fn gather(
        &mut self,
        water: &mut PlanetaryWaterWorld,
        index: usize,
        climate: MatchClimate,
        capacity: f64,
        dt: f64,
    ) {
        if self.raining {
            return;
        }
        if self.clearing > 0. {
            self.clearing -= dt;
            return;
        }
        // Humid air reaches its condensation threshold early. Small lakes
        // can supply a complete shower even on a planet with a deep shell.
        let fraction = match climate {
            MatchClimate::Humid => 0.02,
            MatchClimate::Frost => 0.05,
            MatchClimate::Mild => 0.12,
            MatchClimate::Arid => 0.75,
            MatchClimate::Varied => unreachable!("resolved at setup"),
        };
        let threshold = fraction * capacity.min(self.initial * 0.5);
        let pool = &water.planets()[index];
        let amount = (pool.vapor_volume() - threshold)
            .min(self.target - pool.cloud_volume())
            .min(self.target * dt / BUILD_S);
        if amount <= 0. {
            return;
        }
        if pool.cloud_volume() == 0. {
            if self.first_shower {
                self.anchor = source(pool);
            }
            self.age = 0.;
        }
        water
            .condense(index, amount)
            .expect("finite local condensation");
        self.raining = water.planets()[index].cloud_volume() >= self.target;
    }

    fn angle(&self) -> f64 {
        self.anchor + 6. * libm::sin(self.age * 0.085) / self.radius
    }

    pub(super) fn advance(
        &mut self,
        water: &mut PlanetaryWaterWorld,
        index: usize,
        wind_m_s: f32,
        storm: Option<crate::atmosphere::Storm>,
        dt: f64,
    ) {
        let stored = water.planets()[index].cloud_volume();
        if stored == 0. {
            return;
        }
        self.age += dt;
        // Wind replaces the calm weather pattern's slow inland progression.
        // Both the anchor and drop velocity are relative to the moving planet.
        let wind_m_s = wind_m_s + storm.map_or(0., |front| front.gust_at(self.angle() as f32));
        let drift = if wind_m_s == 0. && !self.first_shower {
            3.
        } else {
            f64::from(wind_m_s)
        };
        self.anchor += drift * dt / self.radius;
        if !self.raining {
            return;
        }
        let width = 7. * (stored / self.target).sqrt();
        let x = f64::from(random_range_f32(&mut self.rng, -1., 1.)) * width;
        let angle = self.angle() + x / self.radius;
        let amount = self.target * dt / SHOWER_S;
        water
            .rain_with_wind(index, angle, self.radius, amount, wind_m_s)
            .expect("finite cloud parcel");
        self.raining = water.planets()[index].cloud_volume() > 0.;
        if !self.raining {
            self.clearing = CLEAR_S;
            self.first_shower = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface_sortie::SurfaceSortieScenario;
    use engine_common::Scenario;
    use std::time::Duration;

    fn lake() -> SurfaceSortieState {
        let mut game = SurfaceSortieScenario::init_material_match(18);
        game.enable_seeded_atmospheres(18);
        assert_eq!(game.enable_seeded_planet_water(18), 1);
        game
    }

    fn step(game: &mut SurfaceSortieState, ticks: usize) {
        for _ in 0..ticks {
            SurfaceSortieScenario::step(game, &[], Duration::from_nanos(16_666_667));
        }
    }

    #[test]
    fn a_shower_returns_evaporated_water_to_the_same_rotating_lake() {
        let mut game = lake();
        game.enable_water_cycle(MatchClimate::Humid);
        let initial = game.planetary_water_diagnostics().unwrap();
        let mut before = initial;
        let mut lowest = initial.surface_volume;
        let mut finished = false;
        for _ in 1..=120 {
            step(&mut game, 60);
            let d = game.planetary_water_diagnostics().unwrap();
            assert!(
                (initial.total_volume
                    - d.surface_volume
                    - d.droplet_volume
                    - d.cloud_volume
                    - d.vapor_volume)
                    .abs()
                    < 1e-6
            );
            assert!(d.rainfall >= before.rainfall);
            if d.rainfall > 0. && before.rainfall == 0. {
                assert!(before.cloud_volume > 0.);
                assert!(d.droplet_volume > 0.);
            }
            lowest = lowest.min(d.surface_volume);
            if d.rainfall >= CLOUD_M2 - 1e-6 && d.cloud_volume == 0. && d.droplets == 0 {
                finished = true;
            }
            before = d;
        }
        assert!(finished && before.droplets_landed > 0);
        assert!(before.surface_volume > lowest);
        assert_eq!(
            game.world.planetary_water().unwrap().ledger().added,
            initial.total_volume
        );
    }

    #[test]
    fn replay_during_wind_preserves_rain_flight_and_cloud_state() {
        let mut game = lake();
        game.enable_seeded_wind(18);
        let wind = f64::from(game.planet_winds()[1]);
        assert_ne!(wind, 0.);
        let initial = game.planetary_water_diagnostics().unwrap().total_volume;
        game.enable_water_cycle(MatchClimate::Humid);
        step(&mut game, 110 * 60);
        let d = game.planetary_water_diagnostics().unwrap();
        assert!(d.rainfall > 0. && d.cloud_volume > 0. && d.droplets > 0);
        let cloud = |game: &SurfaceSortieState| {
            let c = game.world.planetary_water.as_ref().unwrap().slots[0]
                .cloud
                .as_ref()
                .unwrap();
            (c.anchor, c.radius)
        };
        let (start, radius) = cloud(&game);
        eprintln!("lake wind={wind} cloud={start} radius={radius}");
        let mut copy = game.clone();
        step(&mut game, 90);
        assert!(((cloud(&game).0 - start) * radius - wind * 1.5).abs() < 1e-5);
        assert!((game.planetary_water_diagnostics().unwrap().total_volume - initial).abs() < 1e-6);
        step(&mut copy, 90);
        let a = game.world.planetary_water().unwrap();
        let b = copy.world.planetary_water().unwrap();
        assert_eq!(a.ledger(), b.ledger());
        assert_eq!(a.droplets(), b.droplets());
        assert_eq!(a.planets()[0].volumes(), b.planets()[0].volumes());
    }

    #[test]
    fn arid_and_airless_skies_do_not_share_the_humid_shower() {
        let mut dry = lake();
        let mut bare = dry.clone();
        bare.world.atmospheres[1] = Profile::Airless;
        bare.enable_water_cycle(MatchClimate::Humid);
        dry.enable_water_cycle(MatchClimate::Arid);
        step(&mut bare, 120 * 60);
        step(&mut dry, 120 * 60);
        for game in [&bare, &dry] {
            let d = game.planetary_water_diagnostics().unwrap();
            assert_eq!(d.rainfall, 0.);
            assert_eq!(d.cloud_volume, 0.);
        }
        assert_eq!(bare.planetary_water_diagnostics().unwrap().vapor_volume, 0.);
        assert!(dry.planetary_water_diagnostics().unwrap().vapor_volume > 0.);
    }
}
