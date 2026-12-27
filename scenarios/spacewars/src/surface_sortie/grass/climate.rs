//! Read the same habitat for living tissue and potential growth sites.
//! The host limits available water. Contact, storage, maintenance and death
//! remain the responsibility of the shared plant runtime.
use super::*;
use crate::atmosphere::Profile;

const CLIMATE_STREAM: u64 = 0x434c_494d_4154_4501;
const SHORE_REACH: f64 = 16.0;

pub(super) fn assignments(seed: u64, count: usize, choice: MatchClimate) -> Vec<MatchClimate> {
    use MatchClimate::*;
    if choice != Varied {
        return vec![choice; count];
    }
    let mut rng = seeded_rng(seed ^ CLIMATE_STREAM);
    let mut climates = Vec::with_capacity(count);
    while climates.len() < count {
        let mut bag = [Mild, Humid, Arid, Frost];
        for i in (1..bag.len()).rev() {
            let j = random_range_f32(&mut rng, 0., (i + 1) as f32) as usize;
            bag.swap(i, j.min(i));
        }
        climates.extend(bag.into_iter().take(count - climates.len()));
    }
    climates
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HabitatSample {
    pub tissue: u64,
    pub planet: usize,
    pub climate: MatchClimate,
    /// Density relative to thick surface air, or None when atmospheres are off.
    pub air: Option<u16>,
    pub temperature_c: i16,
    /// Shore influence and available water, in thousandths.
    pub shore: u16,
    pub water: u16,
    pub sunlit: bool,
}

// Use the live rotating polar grid, including craters and emptied columns.
// Measure distance to the wet column's volume, not to its planet's center.
// The angular window is bounded even on a tiny fragment near the axis.
fn shore(world: &SpacewarsState, planet: usize, point: Vec2) -> u16 {
    let Some(water) = &world.planetary_water else {
        return 0;
    };
    let Some(slot) = water.slots.iter().find(|s| s.planet_index == planet) else {
        return 0;
    };
    let pool = &water.world.planets()[slot.water_index];
    let (r, theta) = pool.pose().world_to_local_polar(point);
    let middle = pool.angle_to_column(theta);
    let width = pool.dtheta();
    let reach = ((SHORE_REACH / (r * width)).ceil() as usize).min(12);
    let mut nearest = SHORE_REACH;
    for i in 0..=2 * reach {
        let col = (middle + pool.columns() + i - reach) % pool.columns();
        if pool.depth_at(col) <= 0.05 {
            continue;
        }
        let surface = pool.surface_radius_at(col);
        let radial = r - r.clamp(pool.bed_radii()[col], surface);
        let angle = (theta - pool.column_angle(col)).rem_euclid(std::f64::consts::TAU);
        let arc = r * (angle.min(std::f64::consts::TAU - angle) - width * 0.5).max(0.);
        nearest = nearest.min((arc * arc + radial * radial).sqrt());
    }
    (1000. * (1. - nearest / SHORE_REACH)).round() as u16
}

// A local growing-season approximation, not a weather or heat simulation.
// Thin air cools the night and increases the day/night swing. Ice locks
// up liquid water until the site thaws. Bare stone retains less than soil.
fn conditions(
    climate: MatchClimate,
    air: Option<u16>,
    shore: u16,
    soil: bool,
    sunlit: bool,
) -> (i16, u16) {
    let (night, moisture) = match climate {
        MatchClimate::Mild => (12, 780),
        MatchClimate::Humid => (18, 1400),
        MatchClimate::Arid => (26, 150),
        MatchClimate::Frost => (-7, 900),
        MatchClimate::Varied => unreachable!("resolved at match creation"),
    };
    let thin = 1000 - air.unwrap_or(1000) as i16;
    let temperature = night + if sunlit { 12 + thin / 100 } else { -thin / 80 };
    let retained = moisture + shore as i16 - thin / 4 - if soil { 0 } else { 120 };
    let evaporation = (temperature - 25).max(0) * 6;
    let water = if air == Some(0) || temperature <= 0 {
        0
    } else {
        (retained - evaporation).clamp(0, 1000) as u16
    };
    (temperature, water)
}

/// One snapshot for the established plants and all proposed neighbors.
/// Candidates never receive stores or consume an extra sunlight ray.
pub(super) struct Sites<'a> {
    world: &'a SpacewarsState,
    setup: &'a MatchPlanting,
    air: Option<crate::atmosphere::AtmosphereField>,
    before: &'a plants::Observation,
    poses: &'a BTreeMap<u64, Pose>,
    light: &'a Sunlight,
}

impl<'a> Sites<'a> {
    pub fn new(
        world: &'a SpacewarsState,
        setup: &'a MatchPlanting,
        before: &'a plants::Observation,
        poses: &'a BTreeMap<u64, Pose>,
        light: &'a Sunlight,
    ) -> Self {
        Self {
            world,
            setup,
            air: world.atmosphere_field(0.).ok(),
            before,
            poses,
            light,
        }
    }

    // Underground roots share the nearest shoot's temperature signal.
    fn soil_sunlit(&self, support: Support, point: Vec2) -> bool {
        self.before
            .tissues
            .iter()
            .filter(|s| s.role == Role::Shoot && s.health > 0 && s.support == Some(support))
            .map(|s| (point.distance_to(self.poses[&s.id].position), s.id))
            .filter(|(d, _)| *d <= 3.)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .is_some_and(|(_, id)| self.light.intensity(id) > 0)
    }

    fn local(&self, support: Support, point: Vec2) -> (usize, Option<u16>, u16) {
        let world = self.world;
        // A separated fragment samples its current surroundings, even if
        // it has crossed to a different planet since the last update.
        let planet = physics::planet_index(PhysicsId::new(support.body)).unwrap_or_else(|| {
            let distance = |p: &crate::PlanetState| point.distance_to(p.position) - p.radius;
            world
                .planets
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
                .unwrap()
                .0
        });
        let density = (!world.atmosphere_profiles().is_empty()).then(|| {
            let actual = self
                .air
                .as_ref()
                .and_then(|f| f.sample(point).ok())
                .map_or(0., |s| s.air.density);
            (1000. * actual / Profile::Thick.v1().surface_density)
                .round()
                .clamp(0., 1000.) as u16
        });
        (planet, density, shore(world, planet, point))
    }

    pub fn sample(&self, moss: Option<&moss::HabitatState>, samples: &mut Vec<HabitatSample>) {
        samples.clear();
        for t in &self.before.tissues {
            let Some(support) = t.support else { continue };
            if t.health == 0 || !matches!(t.role, Role::Root | Role::Moss) {
                continue;
            }
            let point = self.poses[&t.id].position;
            let sunlit = if t.role == Role::Moss {
                self.light.intensity(t.id) > 0
            } else {
                self.soil_sunlit(support, point)
            };
            let soil = t.role == Role::Root
                || moss
                    .and_then(|m| m.anchors.get(&t.id))
                    .is_some_and(|a| a.material == SOIL.id);
            let (planet, air, shore) = self.local(support, point);
            let climate = self.setup.planet_climates[planet];
            let (temperature_c, water) = conditions(climate, air, shore, soil, sunlit);
            samples.push(HabitatSample {
                tissue: t.id,
                planet,
                climate,
                air,
                shore,
                sunlit,
                temperature_c,
                water,
            });
        }
    }

    /// Evaluate the destination before the policy commits to it. A moss bud
    /// starts next to a lit parent. On its next tick it has its own ray.
    /// Runners use the root water threshold in the soil they cross.
    pub fn can_spread(&self, support: Support, point: Vec2, surface: Option<moss::Anchor>) -> bool {
        let config = &self.before.config;
        let (role, rate, soil, sunlit) = match surface {
            Some(a) => (
                Role::Moss,
                config.moss_intake_per_size[1],
                a.material == SOIL.id,
                true,
            ),
            None => (
                Role::Root,
                config.root_intake_per_size[1],
                true,
                self.soil_sunlit(support, point),
            ),
        };
        let (planet, air, shore) = self.local(support, point);
        let (_, water) = conditions(self.setup.planet_climates[planet], air, shore, soil, sunlit);
        // Both intake and maintenance scale with size. Compare a single
        // unit at the same integer precision as the plant ledger.
        rate * u64::from(water) / 1000 >= config.maintenance(role, 1)[1]
    }
}

#[test]
fn soil_retains_more_water_than_rock_and_thin_air_increases_the_temperature_swing() {
    let site = |density, soil, lit| conditions(MatchClimate::Mild, Some(density), 0, soil, lit);
    let (day, water) = site(1000, true, true);
    assert!(water > site(1000, false, true).1);
    let (thin_day, thin_water) = site(327, true, true);
    assert!(thin_water < water);
    assert!(thin_day > day && site(327, true, false).0 < site(1000, true, false).0);
}
