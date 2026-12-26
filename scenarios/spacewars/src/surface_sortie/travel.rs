//! Per-pilot travel policy. Raw/profile probes remain pinned positive controls.
use super::*;

// Avoid switching approach frames back and forth at a free-space bisector.
// Contact always wins; this tolerance never grants or extends physical support.
const APPROACH_HYSTERESIS: f32 = 2.0;

impl SurfacePilot {
    pub(super) fn select_approach_planet(
        &mut self,
        physics: &physics::SpacewarsPhysics,
        planets: &[PlanetState],
    ) {
        if !self.travel_enabled || planets.is_empty() {
            return;
        }
        let Some(ship) = physics.world.motion(physics.ship_body(self.vehicle.0)) else {
            return;
        };
        let sample = |index: usize| {
            let frame = motion::SurfaceFrame::read(physics, index);
            let offset = ship.position - frame.position;
            (
                physics.landing_feet_supported(self.vehicle.0, index, offset.normalized()),
                offset.length() - planets[index].radius * BODY_BOUNDS_RADIUS_SCALE,
            )
        };
        let mut best = self.planet.min(planets.len() - 1);
        let (mut feet, mut distance) = sample(best);
        for index in 0..planets.len() {
            let (candidate_feet, candidate_distance) = sample(index);
            if candidate_feet > feet
                || (candidate_feet == feet && candidate_distance + APPROACH_HYSTERESIS < distance)
            {
                best = index;
                feet = candidate_feet;
                distance = candidate_distance;
            }
        }
        self.planet = best;
    }
}

impl SurfaceSortieState {
    pub fn travel_enabled(&self) -> bool {
        self.pilots[0].travel_enabled
    }

    pub(super) fn ship_support_planet(&self, player: usize) -> Option<usize> {
        (self.pilots[player].landing.supported_feet > 0)
            .then_some(self.pilots[player].landing.planet)
            .flatten()
    }

    pub(super) fn pilot_support_planet(&self, player: usize) -> Option<usize> {
        self.pilot_surface_planet(self.spaceling_snapshot(player)?)
    }

    pub(super) fn pilot_surface_planet(&self, snapshot: SpacelingSnapshot) -> Option<usize> {
        snapshot
            .support
            .and_then(|s| physics::planet_surface_support_index(s.collider))
            .filter(|&index| index < self.world.planets.len())
            .or_else(|| self.supporting_base_planet(snapshot))
    }

    pub(super) fn motion_planet_index(&self, player: usize) -> usize {
        if !self.travel_enabled() {
            return self.pilots[player].planet;
        }
        if let Some(planet) = self.pilot_support_planet(player) {
            return planet;
        }
        // The diagnostics and site focus of a pilot airborne or in a tank must
        // not follow the unoccupied ship if the pilot has independently
        // reached another planet.
        let carrier = self
            .spaceling_snapshot(player)
            .map(|s| s.motion)
            .or_else(|| {
                let tank = self.pilots[player].tank()?;
                self.tank_chassis(tank)
            });
        carrier
            .and_then(|carrier| self.nearest_planet(carrier.position))
            .unwrap_or(self.pilots[player].planet)
    }

    pub(super) fn focused_outpost(&self, player: usize) -> Option<&outpost::SurfaceOutpost> {
        let planet = self.motion_planet_index(player);
        self.outposts
            .iter()
            .find(|post| post.planet == planet)
            .or_else(|| self.outposts.first())
    }

    /// Retain the earlier outpost-based travel journey as a regression fixture.
    /// Playable Expedition now uses planet claims without site infrastructure.
    #[cfg(test)]
    pub(super) fn enable_travel(&mut self) {
        for (index, planet) in self.world.planets.iter().enumerate() {
            if self.outposts.iter().any(|post| post.planet == index) {
                continue;
            }
            let away = self
                .world
                .sun
                .map_or(Vec2::Y, |sun| (planet.position - sun.position).normalized());
            let angle = libm::atan2f(away.y, away.x) - planet.wrapper_angle - 20.4 / planet.radius;
            assert!(
                self.world
                    .physics
                    .insert_surface_terminal(index, planet.radius, angle)
            );
            self.outposts.push(outpost::SurfaceOutpost::new(
                OutpostId(index as u64 + 1),
                index,
                angle,
            ));
        }
        self.outposts.sort_by_key(|post| post.planet);
        for pilot in &mut self.pilots {
            pilot.travel_enabled = true;
        }
    }
}

impl SurfaceSortieScenario {
    /// Opt-in travel on the named Surface V1 world. Compatibility cases still
    /// use their original single-site, pinned-planet setup for paired evidence.
    pub fn init_expedition(seed: u64, player_count: usize) -> SurfaceSortieState {
        assert!((1..=SPACEWARS_PLAYER_COUNT).contains(&player_count));
        let mut state = compatibility::GeneratedSurfaceCase::new(seed, 0, 0)
            .with_profile(GeneratedSurfaceProfile::SurfaceV1)
            .init_with_outpost(false)
            .expect("default generated world has a planet");
        state.enable_planet_claims();
        state.world.ships[0].life = state.world.ships[0].life_max;
        if player_count == 2 {
            let index = (state.pilots[0].planet + 1) % state.world.planets.len();
            let planet = state.world.planets[index];
            let up = state
                .world
                .sun
                .map_or(Vec2::Y, |sun| (planet.position - sun.position).normalized());
            let up = if index == state.pilots[0].planet {
                -up
            } else {
                up
            };
            let center = planet.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + 5.5);
            let ship = &mut state.world.ships[1];
            ship.position = center - SHIP_PIVOT;
            ship.rotation_radians = rotation_for_direction(up);
            ship.direction = up;
            ship.velocity = state.motion_preset.initial_velocity(&planet)
                + Vec2::new(-(center - planet.position).y, (center - planet.position).x)
                    * planet.wrapper_omega;
            ship.life = ship.life_max;
            state
                .pilots
                .push(SurfacePilot::new(PlayerId::PLAYER_2, index, true));
            state
                .world
                .physics
                .enable_surface_sortie(&[0, 1], &state.world.ships);
        }
        state.enable_recovery();
        state
    }
}
