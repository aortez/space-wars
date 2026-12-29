//! Read the same habitat for living tissue and potential growth sites.
//! The host limits available water. Contact, storage, maintenance and death
//! remain the responsibility of the shared plant runtime.
use super::*;

const SHORE_REACH: f64 = 16.0;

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
    /// Saturation of the local soil column in thousandths.
    pub soil_moisture: u16,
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
    let mut strongest = 0_f64;
    for i in 0..=2 * reach {
        let col = (middle + pool.columns() + i - reach) % pool.columns();
        let depth = pool.depth_at(col);
        if depth <= 0.05 {
            continue;
        }
        let surface = pool.surface_radius_at(col);
        let radial = r - r.clamp(pool.bed_radii()[col], surface);
        let angle = (theta - pool.column_angle(col)).rem_euclid(std::f64::consts::TAU);
        let arc = r * (angle.min(std::f64::consts::TAU - angle) - width * 0.5).max(0.);
        // A one-metre lake supplies the full 16 m reach. A shallow
        // rain puddle has proportionally less influence and range.
        let distance = (arc * arc + radial * radial).sqrt();
        strongest = strongest.max(depth.min(1.) - distance / SHORE_REACH);
    }
    (1000. * strongest).round() as u16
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
    let density = air.unwrap_or(1000);
    let (temperature, moisture) = crate::climate::conditions(climate, density, sunlit);
    let thin = 1000 - density as i16;
    let retained = moisture + shore as i16 - thin / 4 - if soil { 0 } else { 120 };
    let evaporation = (temperature - 25).max(0) * 6;
    let water = if air == Some(0) || temperature <= 0 {
        0
    } else {
        (retained - evaporation).clamp(0, 1000) as u16
    };
    (temperature, water)
}

fn local(
    world: &SpacewarsState,
    air: Option<&crate::atmosphere::AtmosphereField>,
    support: Support,
    point: Vec2,
) -> (usize, Option<u16>, u16) {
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
        let actual = air
            .and_then(|f| f.sample(point).ok())
            .map_or(0., |s| s.air.density);
        crate::climate::relative_density(actual)
    });
    (planet, density, shore(world, planet, point))
}

/// Loose roots draw the climate's ambient allowance for their time on
/// this patch. Access to the finite soil reservoir starts after attachment.
pub(super) fn ambient_water(
    world: &SpacewarsState,
    air: Option<&crate::atmosphere::AtmosphereField>,
    setup: &MatchPlanting,
    support: Support,
    point: Vec2,
    lit: bool,
) -> u16 {
    let (planet, air, shore) = local(world, air, support, point);
    conditions(setup.planet_climates[planet], air, shore, true, lit).1
}

/// One snapshot for the established plants and all proposed neighbors.
/// Candidates never receive stores or consume an extra sunlight ray.
pub(super) struct Sites<'a> {
    world: &'a SpacewarsState,
    setup: &'a MatchPlanting,
    pub(super) air: Option<crate::atmosphere::AtmosphereField>,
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

    fn moisture(&self, support: Support, cell: [i32; 2]) -> Option<moisture::Moisture> {
        // A detached clipping or fragment has no access to the old planet.
        let planet = physics::planet_index(PhysicsId::new(support.body))?;
        moisture::at(self.world, planet, CellCoord::new(cell[0], cell[1]))
    }

    pub fn sample(
        &self,
        moss: Option<&moss::HabitatState>,
        samples: &mut Vec<HabitatSample>,
    ) -> moisture::Claims {
        let mut claims = moisture::Claims::default();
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
            let (planet, air, shore) = local(self.world, self.air.as_ref(), support, point);
            let climate = self.setup.planet_climates[planet];
            let (temperature_c, mut water) = conditions(climate, air, shore, soil, sunlit);
            let mut soil_moisture = 0;
            if t.role == Role::Root
                && let Some(source) = self.moisture(support, t.cell)
            {
                soil_moisture = source.saturation;
                if temperature_c > 0 && air != Some(0) {
                    let rate = self.before.config.root_intake_per_size[1] * u64::from(t.size);
                    water = claims.offer(source, t.id, rate, water);
                }
            }
            samples.push(HabitatSample {
                tissue: t.id,
                planet,
                climate,
                air,
                shore,
                soil_moisture,
                sunlit,
                temperature_c,
                water,
            });
        }
        claims
    }

    /// Evaluate the destination before the policy commits to it. A moss bud
    /// starts next to a lit parent. On its next tick it has its own ray.
    /// Runners use the root water threshold in the soil they cross.
    pub fn can_spread(
        &self,
        support: Support,
        cell: [i32; 2],
        point: Vec2,
        surface: Option<moss::Anchor>,
    ) -> bool {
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
        let (planet, air, shore) = local(self.world, self.air.as_ref(), support, point);
        let (temp, mut water) =
            conditions(self.setup.planet_climates[planet], air, shore, soil, sunlit);
        if role == Role::Root
            && temp > 0
            && air != Some(0)
            && let Some(source) = self.moisture(support, cell)
        {
            // A prospective root can inspect supply but never spends it.
            water = source.supply(rate, water, 0);
        }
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
