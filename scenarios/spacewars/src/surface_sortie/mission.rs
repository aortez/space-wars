//! Controlled interplanetary missions. Destination selection belongs to the AI;
//! support, approach frames and every action still belong to the shared world.
use super::*;
use combat::TacticalSortieObservationV1;
use pilot::{LandingSiteId, LandingSiteQuery, PilotMotion, PilotPlanetObservation};

/// Fixed-tick planning cadence; immediate selected-site and transfer checks
/// still run on every observation. EveryTick is retained for paired probes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum LandingSurveyCadence {
    EveryTick,
    #[default]
    FourHz,
}

/// Planner-owned history, never a cached collision result. A new planet or
/// ship form gets an immediate first scan; subsequent scans use the fixed cadence.
/// Flag approaches wait for their route survey, which is required to select a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LandingSurveyStamp {
    pub tick: u64,
    pub planet: usize,
    pub form: ShipForm,
}

#[derive(Debug, Clone, Copy)]
pub struct MissionSensorRequest {
    pub vehicle_flight: Option<jetpack::forecast::VehicleFlightRequest>,
    pub destination_cover: Option<destination_cover::DestinationCoverRequest>,
    pub site: Option<LandingSiteId>,
    pub last_survey: Option<LandingSurveyStamp>,
    pub objective_planning: landing_objective::ObjectivePlanning,
}

impl LandingSurveyCadence {
    /// Pure scheduling only: delay until a requested survey's next slot. This
    /// does not establish query readiness, landing geometry or site eligibility.
    /// History is keyed by planet and ship form, not by vehicle identity.
    pub fn survey_delay_ticks(
        self,
        tick: u64,
        player: usize,
        context: (usize, ShipForm),
        last: Option<LandingSurveyStamp>,
        flag_approach: bool,
    ) -> u64 {
        if self == Self::EveryTick {
            return 0;
        }
        let (period, offset) = if flag_approach {
            (
                ground_navigation::GROUND_REFRESH_TICKS,
                ground_navigation::ground_refresh_offset(player),
            )
        } else {
            let offset = match player {
                0 => 0,
                1 => 7,
                2 => 4,
                3 => 11,
                other => (other as u64 % 15) * 7,
            };
            (15, offset)
        };
        let phase = (tick % period + offset) % period;
        let same_survey = last.is_some_and(|s| (s.planet, s.form) == context && s.tick < tick);
        if (flag_approach || same_survey) && phase != 0 {
            period - phase
        } else {
            0
        }
    }

    fn query(
        self,
        query: LandingSiteQuery,
        tick: u64,
        player: usize,
        context: (usize, ShipForm),
        last: Option<LandingSurveyStamp>,
        flag_approach: bool,
    ) -> LandingSiteQuery {
        if self == Self::EveryTick || query != LandingSiteQuery::Survey {
            return query;
        }
        // A flag approach cannot select a candidate without a route to the
        // flag and back. Preserve those decision ticks and skip unused scans.
        let delay = self.survey_delay_ticks(tick, player, context, last, flag_approach);
        if delay != 0 {
            LandingSiteQuery::Deferred {
                next_tick: tick + delay,
            }
        } else {
            query
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SeatMatchContext {
    pub owner: PlayerId,
    pub side: SideId,
    pub owned_planets: usize,
    pub alive: bool,
    pub health: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissionMatchContext {
    /// None is an unlimited match; absence of the whole context is a lab.
    pub remaining_seconds: Option<f64>,
    pub owned_planets: [usize; 2],
    pub pilots_alive: [bool; 2],
    pub pilot_health: [f32; 2],
    pub finished: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seats: Option<Vec<SeatMatchContext>>,
}

impl MissionMatchContext {
    pub fn seat_count(&self) -> usize {
        self.seats.as_ref().map_or(2, Vec::len)
    }

    pub fn seat_side(&self, seat: usize) -> SideId {
        self.seats
            .as_ref()
            .and_then(|seats| seats.get(seat).map(|s| s.side))
            .unwrap_or_else(|| SideId::from_index(seat).unwrap_or(SideId::SIDE_1))
    }

    pub fn side_planets(&self, side: SideId) -> usize {
        if let Some(seats) = &self.seats {
            seats
                .iter()
                .filter(|seat| seat.side == side)
                .map(|seat| seat.owned_planets)
                .sum()
        } else {
            self.owned_planets.get(side.index()).copied().unwrap_or(0)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissionObservationV1 {
    /// Absent means not requested. Remote samples are separate from the local
    /// approach planet and never authorize landing or ground actions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_cover: Option<destination_cover::DestinationCoverObservation>,
    pub version: u32,
    /// Finished-match priorities are opt-in; historical capture labs retain
    /// their original itinerary and survival rules.
    pub match_rules: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_context: Option<MissionMatchContext>,
    pub local: TacticalSortieObservationV1,
    /// Cheap world context. Only the current approach planet receives detailed
    /// landing/ground surveys; these bounds never authorize surface actions.
    pub planets: Vec<PilotPlanetObservation>,
    /// A flight obstacle only; it never becomes a landing or claim destination.
    pub sun: Option<MissionObstacle>,
    /// The arena encloses flight space. Unlike a planet, its navigable side is
    /// inside the radius. The physical wall is a polygonal approximation.
    pub boundary: MissionBoundary,
    /// Actual nearest opposing pilot motion, including during on-foot or pod recovery.
    /// Weapon eligibility remains in the local combat observation.
    pub opponent: Option<MissionOpponent>,
    /// All living opposing pilots in matches with more than two seats.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub opponents: Vec<MissionOpponent>,
    /// All living teammates on this seat's side in team matches.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allies: Vec<MissionOpponent>,
    /// Every live tank, in id order, as the minimap and each tank's health bar
    /// show it to a player. Absent when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tanks: Vec<MissionTank>,
    /// Live Planetary Start Field Foundry complexes and surface defenses
    /// (`FoundryCanopy` and `DefenseTurret`), read-only with honest first-solid
    /// sight lines. Empty in standard `Start: Ships` matches and labs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub launch_sites: Vec<MissionLaunchSite>,
    /// Planetary Start non-homeworld planets currently owned by this seat's
    /// side that carry natural dry golden `ORE` seams (or an existing friendly
    /// `ForwardOutpost` needing repair/fortification). Empty outside Planetary
    /// Start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outpost_opportunities: Vec<MissionOutpostOpportunity>,
}

/// How far from a seat's ship a tank's line of sight is asked, a little
/// beyond the laser's reach of 250.
pub const MISSION_TANK_SIGHT: f32 = 260.0;
/// Canonical engagement range of an anchored Planetary Start `DefenseTurret`.
pub const MISSION_TURRET_RANGE: f32 = heavy_launch::defense::TURRET_RANGE;

/// One Field-Foundry-forged surface defense structure (`FoundryCanopy` or
/// `DefenseTurret`) as an orbital ship sees it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionDefenseTarget {
    pub position: Vec2,
    pub velocity: Vec2,
    pub health_fraction: f32,
    /// True when the defense is actively armed (e.g. a bedrock-anchored
    /// `DefenseTurret` able to track and fire anti-air rounds).
    pub armed: bool,
    /// First-solid line-of-sight check from the observing ship within
    /// [`MISSION_TANK_SIGHT`].
    pub visible: bool,
}

/// One live Planetary Start launch complex as an orbital ship sees it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionLaunchSite {
    pub owner: PlayerId,
    pub hostile: bool,
    pub planet: usize,
    /// True while the owning seat has not yet commissioned its scratch-built
    /// starship and is still working on the surface.
    pub pre_launch: bool,
    /// True when this site is a post-launch forward Field Foundry outpost
    /// deployed on an expanded planet rather than a starting homeworld pad.
    #[serde(default)]
    pub forward_outpost: bool,
    /// Local planetary radial up at the Field Foundry hearth.
    pub pad_up: Vec2,
    pub foundry_position: Vec2,
    pub foundry_velocity: Vec2,
    pub foundry_anchored: bool,
    /// True when the observing ship has an unobstructed sight line to the
    /// Field Foundry hearth or its immediate bedrock/sill footing.
    pub foundry_visible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canopy: Option<MissionDefenseTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turret: Option<MissionDefenseTarget>,
}

/// A claimed non-homeworld planet eligible for autonomous forward Field Foundry
/// colonization, outpost repair/fortification, or stronghold/economy upgrade
/// in Planetary Start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionOutpostOpportunity {
    pub planet: usize,
    /// True when the observing pilot's starship currently carries an onboard
    /// Forward Foundry Kit ready to unpack on dry bedrock.
    pub kit_loaded: bool,
    /// True when a friendly `ForwardOutpost` already stands on `planet` but
    /// its hearth is unbolted/cratered or its `DefenseTurret` is missing or
    /// unanchored (can be repaired/completed without consuming a fresh kit).
    pub needs_service: bool,
    /// True when a friendly `ForwardOutpost` already has an anchored hearth
    /// and armed `DefenseTurret`, but can still be hardened with an overhead
    /// `FoundryCanopy` or smelt `+25` `MineralIngot` loads for an operational
    /// friendly `Base` currently stalled on a mineral shortage (no kit needed).
    #[serde(default)]
    pub needs_upgrade: bool,
    /// World coordinates of a dry, clear bedrock landing spot right next to
    /// the golden `ORE` seam (or beside the existing forward hearth).
    pub landing_spot: Vec2,
    /// Outward planetary radial normal at `landing_spot`.
    pub pad_up: Vec2,
}

/// A live tank as a seat sees it: where its chassis is and how it moves, the
/// planet whose claim counts it, what its armor has left, and whether the
/// seat's ship has a clear line to it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionTank {
    pub id: crate::tanks::TankId,
    /// A braking request holds the seat without moving the pilot into it.
    pub lease: TankLease,
    /// Local controls and hatch floors are only for the tank's own side.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub station: Option<TankStation>,
    /// Whether the tank opposes the seat. A government's tanks oppose both
    /// seats.
    pub hostile: bool,
    /// The planet whose claim counts the tank as a ground unit, if one does.
    pub planet: Option<usize>,
    /// The chassis.
    pub motion: PilotMotion,
    /// The barrel's pivot, which the tank's guard measures its range from.
    pub mount: Vec2,
    /// Out of a full tank's health.
    pub health_fraction: f32,
    /// A crewed opponent shares the combat target's first-solid sight line.
    /// Other tanks are surveyed from the ship within [`MISSION_TANK_SIGHT`].
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionOpponent {
    pub owner: PlayerId,
    pub motion: PilotMotion,
    /// A reference to the same defender in the tank list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tank: Option<TankId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TankStation {
    /// Clear ground at the two hatches. Only the transfer gate gives permission.
    pub hatches: [Option<Vec2>; 2],
    /// Signed hull speed along the chassis relative to the moving surface.
    pub speed: f32,
    /// Radians above the horizontal, on the side named by facing.
    pub elevation: f32,
    pub facing: f32,
    pub power: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionObstacle {
    pub position: Vec2,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionBoundary {
    pub center: Vec2,
    pub radius: f32,
}

/// A lab variant of the match arena for training and evaluation worlds. The
/// standard layout is the match arena itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaLayout {
    /// Without a sun nothing moves the planets, so they spin in place.
    pub sun: bool,
    /// The generator's first planets, at least two. Seats start on the first
    /// and third, or the first and second when there are two.
    pub planets: usize,
    /// From the outermost planet's farthest reach to the world edge.
    pub edge_margin: u32,
}

impl ArenaLayout {
    pub const STANDARD: Self = Self {
        sun: true,
        planets: 3,
        edge_margin: profiles::FLIGHT_MARGIN,
    };

    /// Five-planet arena for three- and four-seat matches: every seat starts on
    /// its own planet and the middle orbit starts unowned for the garrison.
    pub const FOUR_SEAT: Self = Self {
        sun: true,
        planets: 5,
        edge_margin: profiles::FLIGHT_MARGIN,
    };
}

fn start_planets(planet_count: usize, seat_count: usize) -> Vec<usize> {
    assert!(
        planet_count >= seat_count,
        "arena needs at least one planet per seat ({planet_count} < {seat_count})"
    );
    match seat_count {
        2 => vec![0, if planet_count == 2 { 1 } else { 2 }],
        3 if planet_count >= 5 => vec![0, 4, 2],
        3 => vec![0, planet_count - 1, 1],
        4 if planet_count >= 5 => vec![0, 4, 1, 3],
        4 => vec![0, 3, 1, 2],
        _ => (0..seat_count).collect(),
    }
}

impl SurfaceSortieScenario {
    pub fn init_material_arena(seed: u64) -> SurfaceSortieState {
        Self::init_material_arena_trial(seed, false, 0.0)
    }

    /// Keep the generator's first three planets, including their sizes and
    /// orbital spacing. Surface V1 supplies the established force/motion profile.
    pub fn init_material_arena_trial(seed: u64, mirror: bool, bearing: f32) -> SurfaceSortieState {
        Self::init_material_arena_surface_trial(
            seed,
            mirror,
            bearing,
            engine_terrain::TerrainSurface::Interpolated,
        )
    }

    /// Matched diagnostic worlds retain the previous surface without changing
    /// the normal match or adding a player-facing physics setting.
    pub fn init_material_arena_surface_trial(
        seed: u64,
        mirror: bool,
        bearing: f32,
        surface: engine_terrain::TerrainSurface,
    ) -> SurfaceSortieState {
        Self::init_material_arena_collision_trial(
            seed,
            mirror,
            bearing,
            surface,
            engine_rapier::terrain::TerrainColliders::default(),
        )
    }

    /// Compare collision layouts with the same generated material and boundary.
    pub fn init_material_arena_collision_trial(
        seed: u64,
        mirror: bool,
        bearing: f32,
        surface: engine_terrain::TerrainSurface,
        colliders: engine_rapier::terrain::TerrainColliders,
    ) -> SurfaceSortieState {
        Self::init_material_arena_layout_trial(
            seed,
            ArenaLayout::STANDARD,
            mirror,
            bearing,
            surface,
            colliders,
        )
    }

    /// Lab worlds for training and evaluation. Matches and the launcher keep
    /// the standard layout.
    pub fn init_material_arena_layout(seed: u64, layout: ArenaLayout) -> SurfaceSortieState {
        Self::init_material_arena_layout_trial(
            seed,
            layout,
            false,
            0.0,
            engine_terrain::TerrainSurface::Interpolated,
            engine_rapier::terrain::TerrainColliders::default(),
        )
    }

    /// Arena for two to four seats with an explicit side table. Standard
    /// two-seat rosters reuse `init_material_arena_layout` verbatim so
    /// two-seat matches remain tick-for-tick unchanged.
    pub fn init_material_arena_roster(
        seed: u64,
        layout: ArenaLayout,
        roster: match_rules::MatchRoster,
    ) -> SurfaceSortieState {
        if roster.is_standard_two_seat() {
            return Self::init_material_arena_layout(seed, layout);
        }
        Self::init_material_arena_layout_with_roster(
            seed,
            layout,
            roster,
            false,
            0.0,
            engine_terrain::TerrainSurface::Interpolated,
            engine_rapier::terrain::TerrainColliders::default(),
        )
    }

    fn init_material_arena_layout_trial(
        seed: u64,
        layout: ArenaLayout,
        mirror: bool,
        bearing: f32,
        surface: engine_terrain::TerrainSurface,
        colliders: engine_rapier::terrain::TerrainColliders,
    ) -> SurfaceSortieState {
        Self::init_material_arena_layout_with_roster(
            seed,
            layout,
            match_rules::MatchRoster::one_vs_one(),
            mirror,
            bearing,
            surface,
            colliders,
        )
    }

    fn init_material_arena_layout_with_roster(
        seed: u64,
        layout: ArenaLayout,
        roster: match_rules::MatchRoster,
        mirror: bool,
        bearing: f32,
        surface: engine_terrain::TerrainSurface,
        colliders: engine_rapier::terrain::TerrainColliders,
    ) -> SurfaceSortieState {
        assert!(bearing.is_finite());
        assert!((2..=transfer_environment::MAX_TRANSFER_PLANETS).contains(&layout.planets));
        let seat_count = roster.seat_count();
        let starts = start_planets(layout.planets, seat_count);
        // Even three maximum-size generated planets fit in this bound. Widen
        // it only when a seed places fewer planets than the layout asks for.
        let mut bound = 1600;
        let mut world = loop {
            let world = SpacewarsScenario::init(
                SpacewarsConfig {
                    universe_radius: bound,
                    use_starfield: false,
                    asteroid_probability_per_sec: 0.0,
                    ..SpacewarsConfig::default()
                },
                seed,
            );
            if world.planets.len() >= layout.planets {
                break world;
            }
            bound *= 2;
        };
        if !roster.is_standard_two_seat() {
            world.configure_seats(seat_count, roster.sides);
        }
        world.terrain.colliders = colliders;
        world.planets.truncate(layout.planets);
        let radius = world
            .planets
            .iter()
            .map(|p| p.orbit_radius + p.radius)
            .fold(0.0_f32, f32::max)
            .ceil() as u32;
        let offset = Vec2::splat(radius as f32 - world.config.universe_radius as f32);
        world.config.universe_radius = radius;
        world.sun.as_mut().unwrap().position += offset;
        for planet in &mut world.planets {
            planet.position += offset;
        }
        GeneratedSurfaceProfile::SurfaceV1.apply(&mut world);
        if layout.edge_margin != profiles::FLIGHT_MARGIN {
            // Keep the layout at the center of the moved edge.
            world.config.universe_radius =
                world.config.universe_radius - profiles::FLIGHT_MARGIN + layout.edge_margin;
            let shift = Vec2::splat(layout.edge_margin as f32 - profiles::FLIGHT_MARGIN as f32);
            world.sun.as_mut().unwrap().position += shift;
            for planet in &mut world.planets {
                planet.position += shift;
            }
        }
        let sun = world.sun.unwrap();
        if mirror {
            for planet in &mut world.planets {
                planet.position.x = 2.0 * sun.position.x - planet.position.x;
                planet.orbit_angle = std::f32::consts::PI - planet.orbit_angle;
                planet.orbit_omega = -planet.orbit_omega;
                planet.wrapper_omega = -planet.wrapper_omega;
            }
        }
        let up = |planet: &PlanetState| {
            (planet.position - sun.position)
                .normalized()
                .rotate_radians(if mirror { -bearing } else { bearing })
        };
        let first_up = up(&world.planets[starts[0]]);
        let preset = if layout.sun {
            SurfaceMotionPreset::GeneratedSurfaceV1
        } else {
            // Seats still start on the side away from the world's center,
            // where the sun would be.
            world.sun = None;
            for planet in &mut world.planets {
                planet.orbit_omega = 0.0;
            }
            SurfaceMotionPreset::Stationary
        };
        let mut state = Self::on_surface(world, preset, starts[0], first_up, None);
        state.world.terrain.legacy_services = false;
        state.world.terrain.surface = surface;
        for index in 0..state.world.planets.len() {
            state
                .world
                .enable_planet_terrain(index)
                .expect("generated material planet");
        }
        for seat in 1..seat_count {
            let planet_index = starts[seat];
            let planet = state.world.planets[planet_index];
            let up = up(&planet);
            let center = planet.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + 5.5);
            let ship = &mut state.world.ships[seat];
            ship.position = center - SHIP_PIVOT;
            ship.rotation_radians = rotation_for_direction(up);
            ship.direction = up;
            ship.velocity = state.motion_preset.initial_velocity(&planet)
                + Vec2::new(-(center - planet.position).y, (center - planet.position).x)
                    * planet.wrapper_omega;
            ship.omega = planet.wrapper_omega;
            state.pilots.push(SurfacePilot::new(
                PlayerId::from_index(seat).expect("bounded seat"),
                planet_index,
                true,
            ));
        }
        for pilot in &mut state.pilots {
            pilot.travel_enabled = true;
            pilot.flight_enabled = true;
            pilot.combat = Some(combat::CombatSeat::default());
            let ship = &mut state.world.ships[pilot.vehicle.0];
            ship.life = ship.life_max;
            ship.enable_weapon_supply();
        }
        let surface_seats: Vec<usize> = (0..seat_count).collect();
        state
            .world
            .physics
            .enable_surface_sortie(&surface_seats, &state.world.ships);
        state.enable_planet_claims();
        state.enable_recovery();
        state.mining = Some(material::SurfaceMining::default());
        state.enable_jetpacks();
        state
    }

    pub fn init_material_travel(seed: u64, mirror: bool) -> SurfaceSortieState {
        Self::init_material_travel_trial(seed, mirror, 0.0)
    }

    /// Vary launch faces without prescribing any motion after construction.
    pub fn init_material_travel_trial(seed: u64, mirror: bool, bearing: f32) -> SurfaceSortieState {
        Self::init_material_travel_surface_trial(
            seed,
            mirror,
            bearing,
            engine_terrain::TerrainSurface::default(),
        )
    }

    pub(super) fn init_material_travel_surface_trial(
        seed: u64,
        mirror: bool,
        bearing: f32,
        surface: engine_terrain::TerrainSurface,
    ) -> SurfaceSortieState {
        Self::init_material_travel_fixture(seed, mirror, bearing, surface, false)
    }

    /// The optional third body supplies a physical foothold in value-policy
    /// trials. Ordinary two-planet travel fixtures retain their original world.
    pub(super) fn init_material_travel_fixture(
        seed: u64,
        mirror: bool,
        bearing: f32,
        surface: engine_terrain::TerrainSurface,
        extra_planet: bool,
    ) -> SurfaceSortieState {
        assert!(bearing.is_finite());
        let up = Vec2::Y.rotate_radians(bearing);
        let mut world = Self::init(SurfaceMotionPreset::Stationary, seed).world;
        let mut second = world.planets[0];
        let side = if mirror { -1.0 } else { 1.0 };
        world.planets[0].position = Vec2::new(500.0 - side * 220.0, 500.0);
        second.position = Vec2::new(500.0 + side * 220.0, 500.0);
        second.wrapper_omega = -second.wrapper_omega;
        world.planets.push(second);
        if extra_planet {
            let mut third = world.planets[0];
            third.position = Vec2::new(500.0, 850.0);
            world.planets.push(third);
        }
        let planet_count = world.planets.len();
        let mut state = Self::on_surface(world, SurfaceMotionPreset::Stationary, 0, up, None);
        state.world.terrain.legacy_services = false;
        state.world.terrain.surface = surface;
        for index in 0..planet_count {
            state
                .world
                .enable_planet_terrain(index)
                .expect("fixed material planet");
        }
        let planet = state.world.planets[1];
        let center = planet.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + 5.5);
        let ship = &mut state.world.ships[1];
        ship.position = center - SHIP_PIVOT;
        ship.rotation_radians = rotation_for_direction(up);
        ship.direction = up;
        ship.velocity = Vec2::new(-(center - planet.position).y, (center - planet.position).x)
            * planet.wrapper_omega;
        state
            .pilots
            .push(SurfacePilot::new(PlayerId::PLAYER_2, 1, true));
        for pilot in &mut state.pilots {
            pilot.travel_enabled = true;
            pilot.flight_enabled = true;
            pilot.combat = Some(combat::CombatSeat::default());
            let ship = &mut state.world.ships[pilot.vehicle.0];
            ship.life = ship.life_max;
            ship.enable_weapon_supply();
        }
        state
            .world
            .physics
            .enable_surface_sortie(&[0, 1], &state.world.ships);
        state.enable_planet_claims();
        state.enable_recovery();
        state.mining = Some(material::SurfaceMining::default());
        state.enable_jetpacks();
        state
    }
}

impl SurfaceSortieState {
    /// Historical uncadenced observation for standalone policies and fixtures.
    /// Interactive missions supply their planner's history to the cadenced API.
    pub fn mission_observation(
        &self,
        player: usize,
        site: Option<LandingSiteId>,
    ) -> MissionObservationV1 {
        self.mission_observation_with_cadence(
            player,
            MissionSensorRequest {
                vehicle_flight: None,
                destination_cover: None,
                objective_planning: Default::default(),
                site,
                last_survey: None,
            },
            LandingSurveyCadence::EveryTick,
        )
    }

    pub fn mission_observation_with_cadence(
        &self,
        player: usize,
        request: MissionSensorRequest,
        cadence: LandingSurveyCadence,
    ) -> MissionObservationV1 {
        self.mission_observation_profile(player, request, cadence, true)
    }

    pub fn mission_observation_for_live_planning(
        &self,
        player: usize,
        request: MissionSensorRequest,
        cadence: LandingSurveyCadence,
    ) -> MissionObservationV1 {
        assert!(!request.objective_planning.is_legacy());
        self.mission_observation_profile(player, request, cadence, false)
    }

    fn mission_observation_profile(
        &self,
        player: usize,
        request: MissionSensorRequest,
        cadence: LandingSurveyCadence,
        objective_surveys: bool,
    ) -> MissionObservationV1 {
        self.mission_observation_with_local(player, request, cadence, |query| {
            self.tactical_sortie_observation_profile(
                player,
                query,
                request.objective_planning,
                objective_surveys,
            )
        })
    }

    /// Experimental recovery preserves mission cadence, context and objectives.
    #[cfg(feature = "terrain-recovery")]
    pub fn mission_observation_with_rebuild_search(
        &self,
        player: usize,
        request: MissionSensorRequest,
        cadence: LandingSurveyCadence,
        search: &rebuild_placement::RebuildSearchProgress,
    ) -> MissionObservationV1 {
        self.mission_observation_with_local(player, request, cadence, |query| {
            self.tactical_sortie_with_rebuild_search(
                player,
                query,
                request.objective_planning,
                search,
            )
        })
    }

    fn mission_observation_with_local(
        &self,
        player: usize,
        request: MissionSensorRequest,
        cadence: LandingSurveyCadence,
        local: impl FnOnce(LandingSiteQuery) -> TacticalSortieObservationV1,
    ) -> MissionObservationV1 {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("mission_observation");
        let current = self.motion_planet_index(player);
        let site = request
            .site
            .map(|mut id| {
                if id.bearing >= pilot::LANDING_SITE_COUNT {
                    id.planet = current;
                }
                id
            })
            .filter(|id| id.planet == current);
        let site = if self.world.ships[self.pilots[player].vehicle.0].form == ShipForm::EscapePod
            && site.is_some_and(|id| id.bearing >= pilot::LANDING_SITE_COUNT)
        {
            None
        } else if site.is_none()
            && self.location(player) == PilotLocation::OnFoot
            && self.world.ships[self.pilots[player].vehicle.0].form == ShipForm::Ship
        {
            // Walking/boarding does not consume landing candidates. Use the
            // same no-site request as travel, without suppressing local sensors.
            Some(LandingSiteId {
                planet: current,
                bearing: pilot::LANDING_SITE_COUNT,
            })
        } else {
            site
        };
        let planets: Vec<_> = self
            .world
            .planets
            .iter()
            .enumerate()
            .map(|(index, planet)| {
                let frame = motion::SurfaceFrame::read(&self.world.physics, index);
                PilotPlanetObservation {
                    index,
                    motion: PilotMotion {
                        position: frame.position,
                        velocity: frame.linear_velocity,
                        angle: frame.angle,
                        spin: frame.angular_velocity,
                    },
                    radius: planet.radius,
                    revision: self
                        .world
                        .terrain
                        .planets
                        .get(&index)
                        .map_or(0, |p| p.field.revision()),
                    claim: self.claim_observation(index, player),
                }
            })
            .collect();
        let form = self.world.ships[self.pilots[player].vehicle.0].form;
        let flag_approach = form == ShipForm::Ship
            && matches!(self.location(player), PilotLocation::Aboard(_))
            && planets[current].claim.as_ref().is_some_and(|claim| {
                claim.flag.is_some()
                    && !claim
                        .owner
                        .is_some_and(|owner| self.world.same_side(owner.index(), player))
            });
        let query = cadence.query(
            site.into(),
            self.world.tick,
            player,
            (current, form),
            request.last_survey,
            flag_approach,
        );
        let mut local = local(query);
        if request.objective_planning == landing_objective::ObjectivePlanning::JetpackRoundTrip
            && let Some(flight) = request.vehicle_flight
            && local
                .combat
                .recovery
                .jetpack
                .as_ref()
                .is_some_and(|j| j.surveyed)
        {
            let continuation =
                self.vehicle_flight_continuation(player, &local.combat.recovery, flight);
            local
                .combat
                .recovery
                .jetpack
                .as_mut()
                .unwrap()
                .vehicle_continuation = Some(continuation);
        }
        let tanks = self.mission_tanks(player, &local.combat);
        let launch_sites = self.mission_launch_sites(player, &local.combat);
        let outpost_opportunities = self.mission_outpost_opportunities(player, &tanks);
        let observer_position = self
            .world
            .physics
            .world
            .motion(self.occupied_body(&self.pilots[player]))
            .map(|m| m.position);
        let mut opposing: Vec<(f32, usize, MissionOpponent)> = Vec::new();
        let mut allies: Vec<MissionOpponent> = Vec::new();
        for (seat, other) in self.pilots.iter().enumerate() {
            if seat == player || other.vitals.is_some_and(|v| !v.alive()) {
                continue;
            }
            if other.aboard_ship() && self.world.ships[other.vehicle.0].dead {
                continue;
            }
            let Some(motion) = self.world.physics.world.motion(self.occupied_body(other)) else {
                continue;
            };
            let entry = MissionOpponent {
                owner: other.owner,
                tank: other.tank(),
                motion: PilotMotion {
                    position: motion.position,
                    velocity: motion.linear_velocity,
                    angle: motion.angle,
                    spin: motion.angular_velocity,
                },
            };
            if self.world.same_side(player, seat) {
                allies.push(entry);
            } else {
                let dist_sq = observer_position
                    .map_or(0.0, |origin| (motion.position - origin).length_squared());
                opposing.push((dist_sq, seat, entry));
            }
        }
        opposing.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let opponent = opposing.first().map(|(_, _, entry)| *entry);
        let opponents = if self.player_count() > 2 {
            opposing.into_iter().map(|(_, _, entry)| entry).collect()
        } else {
            Vec::new()
        };
        MissionObservationV1 {
            destination_cover: request
                .destination_cover
                .map(destination_cover::DestinationCoverObservation::pending),
            version: 1,
            match_rules: self.round.is_some(),
            match_context: self.mission_match_context(),
            local,
            planets,
            sun: self.world.sun.map(|sun| MissionObstacle {
                position: sun.position,
                radius: sun.radius * BODY_BOUNDS_RADIUS_SCALE,
            }),
            boundary: MissionBoundary {
                center: Vec2::splat(self.world.config.universe_radius as f32),
                radius: self.world.config.universe_radius as f32,
            },
            opponent,
            opponents,
            allies,
            tanks,
            launch_sites,
            outpost_opportunities,
        }
    }

    /// Live Planetary Start Field Foundry complexes and surface defenses as
    /// seat `player` sees them, with honest first-solid sight lines.
    fn mission_launch_sites(
        &self,
        player: usize,
        combat: &combat::CombatObservationV2,
    ) -> Vec<MissionLaunchSite> {
        if !self.is_planetary_start() {
            return Vec::new();
        }
        let pilot = &combat.recovery.flight.pilot;
        let aboard = pilot.queries_ready
            && pilot.ship_available
            && matches!(pilot.location, PilotLocation::Aboard(_));
        let world = &self.world.physics.world;
        let sight_hits = |target_pos: Vec2, expected_entity: PhysicsId, allow_footing: bool| {
            if !aboard {
                return false;
            }
            let delta = target_pos - pilot.ship.position;
            let dist = delta.length();
            if dist <= 0.01 || dist > MISSION_TANK_SIGHT {
                return false;
            }
            let Some((hit_entity, hit_point)) = self.world.physics.cast_sight_entity(
                pilot.vehicle.0,
                pilot.ship.position,
                delta / dist,
                dist,
            ) else {
                return false;
            };
            hit_entity == expected_entity
                || (allow_footing && hit_point.distance_to(target_pos) <= 2.6)
        };

        self.world
            .terrain
            .heavy_launches
            .iter()
            .filter_map(|heavy| {
                let seat = heavy.owner;
                let owner_pilot = self.pilots.get(seat)?;
                let foundry = heavy.foundry.as_ref()?;
                let hearth_pose = world.motion(foundry.hearth.timber.body)?;
                let planet = self.world.planets.get(heavy.planet)?;
                let pad_up = (hearth_pose.position - planet.position).normalized();
                let hostile = !self.world.same_side(player, seat);
                let owner_alive = owner_pilot.vitals.is_none_or(|v| v.alive());
                let ship = self.world.ships.get(owner_pilot.vehicle.0);
                let in_orbit_ship = owner_pilot.aboard_ship()
                    && ship.is_some_and(|s| !s.dead && s.form == ShipForm::Ship);
                let ascending = heavy.flight.is_some();
                let pre_launch = owner_alive
                    && !heavy.boarded_once
                    && !heavy.crash_recovered
                    && !ascending
                    && !in_orbit_ship;
                let foundry_anchored = foundry.anchored(world);
                let foundry_visible = sight_hits(hearth_pose.position, heavy.ids.foundry, true);

                let canopy = heavy.canopy.as_ref().and_then(|c| {
                    let pose = world.motion(c.body.body)?;
                    Some(MissionDefenseTarget {
                        position: pose.position,
                        velocity: pose.linear_velocity,
                        health_fraction: (c.health
                            / heavy_launch::defense::CANOPY_MAX_HEALTH.max(1.0))
                        .clamp(0.0, 1.0),
                        armed: false,
                        visible: sight_hits(pose.position, heavy.ids.foundry_canopy, false),
                    })
                });

                let turret = heavy.turret.as_ref().and_then(|t| {
                    let pose = world.motion(t.body.body)?;
                    let armed = t.anchored(world);
                    Some(MissionDefenseTarget {
                        position: pose.position,
                        velocity: pose.linear_velocity,
                        health_fraction: (t.health
                            / heavy_launch::defense::TURRET_MAX_HEALTH.max(1.0))
                        .clamp(0.0, 1.0),
                        armed,
                        visible: sight_hits(pose.position, heavy.ids.defense_turret, false),
                    })
                });

                Some(MissionLaunchSite {
                    owner: owner_pilot.owner,
                    hostile,
                    planet: heavy.planet,
                    pre_launch,
                    forward_outpost: false,
                    pad_up,
                    foundry_position: hearth_pose.position,
                    foundry_velocity: hearth_pose.linear_velocity,
                    foundry_anchored,
                    foundry_visible,
                    canopy,
                    turret,
                })
            })
            .chain(
                self.world
                    .terrain
                    .forward_outposts
                    .iter()
                    .filter_map(|outpost| {
                        let seat = outpost.owner;
                        let owner_pilot = self.pilots.get(seat)?;
                        let hearth_pose = world.motion(outpost.foundry.hearth.timber.body)?;
                        let planet = self.world.planets.get(outpost.planet)?;
                        let pad_up = (hearth_pose.position - planet.position).normalized();
                        let hostile = !self.world.same_side(player, seat);
                        let foundry_anchored = outpost.foundry.anchored(world);
                        let foundry_visible =
                            sight_hits(hearth_pose.position, outpost.ids.foundry, true);

                        let canopy = outpost.canopy.as_ref().and_then(|c| {
                            let pose = world.motion(c.body.body)?;
                            Some(MissionDefenseTarget {
                                position: pose.position,
                                velocity: pose.linear_velocity,
                                health_fraction: (c.health
                                    / heavy_launch::defense::CANOPY_MAX_HEALTH.max(1.0))
                                .clamp(0.0, 1.0),
                                armed: false,
                                visible: sight_hits(
                                    pose.position,
                                    outpost.ids.foundry_canopy,
                                    false,
                                ),
                            })
                        });

                        let turret = outpost.turret.as_ref().and_then(|t| {
                            let pose = world.motion(t.body.body)?;
                            let armed = t.anchored(world);
                            Some(MissionDefenseTarget {
                                position: pose.position,
                                velocity: pose.linear_velocity,
                                health_fraction: (t.health
                                    / heavy_launch::defense::TURRET_MAX_HEALTH.max(1.0))
                                .clamp(0.0, 1.0),
                                armed,
                                visible: sight_hits(
                                    pose.position,
                                    outpost.ids.defense_turret,
                                    false,
                                ),
                            })
                        });

                        Some(MissionLaunchSite {
                            owner: owner_pilot.owner,
                            hostile,
                            planet: outpost.planet,
                            pre_launch: false,
                            forward_outpost: true,
                            pad_up,
                            foundry_position: hearth_pose.position,
                            foundry_velocity: hearth_pose.linear_velocity,
                            foundry_anchored,
                            foundry_visible,
                            canopy,
                            turret,
                        })
                    }),
            )
            .collect()
    }

    /// Claimed non-homeworld planets eligible for forward Field Foundry
    /// colonization or service in Planetary Start. Empty in standard matches.
    fn mission_outpost_opportunities(
        &self,
        player: usize,
        tanks: &[MissionTank],
    ) -> Vec<MissionOutpostOpportunity> {
        if !self.is_planetary_start() || player >= self.pilots.len() {
            return Vec::new();
        }
        let Some(heavy) = self.world.terrain.heavy_launch(player) else {
            return Vec::new();
        };
        if !heavy.boarded_once {
            return Vec::new();
        }
        let pilot = &self.pilots[player];
        if pilot.vitals.is_some_and(|v| !v.alive()) {
            return Vec::new();
        }
        let kit_loaded = pilot.outpost_kit_loaded;
        let world = &self.world.physics.world;
        let mut out = Vec::new();

        for planet in 0..self.world.planets.len() {
            // Skip homeworld launch planets (they already hold homeworld launch pads).
            if self
                .world
                .terrain
                .heavy_launches
                .iter()
                .any(|h| h.planet == planet)
            {
                continue;
            }
            // Only colonize/service planets currently claimed by our side and uncontested.
            let Some(claim) = self.claim_observation(planet, player) else {
                continue;
            };
            if !claim
                .owner
                .is_some_and(|owner| self.world.same_side(owner.index(), player))
            {
                continue;
            }
            if tanks.iter().any(|t| t.hostile && t.planet == Some(planet)) {
                continue;
            }

            if let Some(outpost) = self
                .world
                .terrain
                .forward_outposts
                .iter()
                .find(|o| o.planet == planet && self.world.same_side(o.owner, player))
            {
                let foundry_anchored = outpost.foundry.anchored(world);
                let turret_anchored = outpost.turret.as_ref().is_some_and(|t| t.anchored(world));
                let canopy_anchored = outpost
                    .canopy
                    .as_ref()
                    .is_some_and(|c| c.anchored(world, foundry_anchored));
                let base_waiting = self.base_waiting_for_minerals_for(planet, pilot.owner);
                let needs_service = !foundry_anchored || !turret_anchored;
                let needs_upgrade = !needs_service && (!canopy_anchored || base_waiting);
                if !needs_service && !needs_upgrade {
                    continue;
                }
                let Some(hearth_pose) = world.motion(outpost.foundry.hearth.timber.body) else {
                    continue;
                };
                let has_ore = !outpost.feedstock.is_empty()
                    || self
                        .nearest_ore_cell_on_planet(planet, hearth_pose.position)
                        .is_some();
                let can_progress = if needs_service {
                    !foundry_anchored || outpost.turret.is_some() || has_ore
                } else {
                    has_ore
                };
                if !can_progress {
                    continue;
                }
                if let Some((landing_spot, pad_up)) = self.outpost_landing_spot(planet, player) {
                    out.push(MissionOutpostOpportunity {
                        planet,
                        kit_loaded,
                        needs_service,
                        needs_upgrade,
                        landing_spot,
                        pad_up,
                    });
                }
            } else if kit_loaded
                && self.world.terrain.forward_outposts.len() < heavy_launch::MAX_FORWARD_OUTPOSTS
                && let Some((landing_spot, pad_up)) = self.outpost_landing_spot(planet, player)
            {
                out.push(MissionOutpostOpportunity {
                    planet,
                    kit_loaded: true,
                    needs_service: false,
                    needs_upgrade: false,
                    landing_spot,
                    pad_up,
                });
            }
        }
        out
    }

    /// The live tanks as seat `player` sees them.
    fn mission_tanks(
        &self,
        player: usize,
        combat: &combat::CombatObservationV2,
    ) -> Vec<MissionTank> {
        let pilot = &combat.recovery.flight.pilot;
        let forces = self.surface_force_observations();
        let owner = self.pilots[player].owner;
        let aboard = pilot.queries_ready
            && pilot.ship_available
            && matches!(pilot.location, PilotLocation::Aboard(_));
        self.world
            .tank_ids()
            .filter(|&id| self.world.physics.tanks.operational(id))
            .filter_map(|id| {
                let tank = self.world.tank_snapshot(id)?;
                let chassis = tank.assembly.chassis;
                let delta = chassis.position - pilot.ship.position;
                // The occupied hull has already had its first-solid ray.
                let visible = if let Some(target) = combat.target.filter(|t| t.tank == Some(id)) {
                    target.visible
                } else {
                    aboard
                        && delta.length() > 0.01
                        && delta.length() <= MISSION_TANK_SIGHT
                        && self
                            .world
                            .physics
                            .cast_laser(
                                pilot.vehicle.0,
                                pilot.ship.position,
                                delta.normalized(),
                                delta.length(),
                            )
                            .is_some_and(|hit| {
                                hit.target == Some(physics::MechanicalEntity::Tank(id.entity()))
                            })
                };
                let force = surface_forces::SurfaceForceId::Ground(
                    engine_rapier::world::PhysicsId::new(id.entity()),
                );
                let hostile = self.world.allegiance_opposes_player(tank.allegiance, owner);
                let station = (!hostile).then(|| {
                    let hatches = if pilot.queries_ready {
                        self.tank_hatches(id, Some(pilot_physics_id(owner)))
                            .map(|(_, hits)| hits.map(|h| h.map(|hit| hit.point)))
                            .unwrap_or_default()
                    } else {
                        [None; 2]
                    };
                    let planet = self
                        .nearest_planet(chassis.position)
                        .unwrap_or(pilot.planet.index);
                    let frame = motion::SurfaceFrame::read(&self.world.physics, planet);
                    let relative =
                        chassis.linear_velocity - motion::point_velocity(frame, chassis.position);
                    TankStation {
                        hatches,
                        speed: relative.dot(Vec2::X.rotate_radians(chassis.angle)),
                        elevation: tank.command.elevation,
                        facing: tank.command.facing,
                        power: tank.command.power,
                    }
                });
                Some(MissionTank {
                    id,
                    lease: tank.lease,
                    station,
                    hostile,
                    planet: forces.iter().find(|f| f.id == force).map(|f| f.planet),
                    motion: PilotMotion {
                        position: chassis.position,
                        velocity: chassis.linear_velocity,
                        angle: chassis.angle,
                        spin: chassis.angular_velocity,
                    },
                    mount: tank.mount_position,
                    health_fraction: tank.health / crate::tanks::TANK_HEALTH,
                    visible,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_schedule_preserves_phases_context_and_non_survey_requests() {
        for seat in 0..2 {
            for tick in 60..120 {
                for cadence in [
                    LandingSurveyCadence::FourHz,
                    LandingSurveyCadence::EveryTick,
                ] {
                    for flag in [false, true] {
                        for last in [
                            None,
                            Some(LandingSurveyStamp {
                                tick: 1,
                                planet: 2,
                                form: ShipForm::Ship,
                            }),
                            Some(LandingSurveyStamp {
                                tick: 1,
                                planet: 1,
                                form: ShipForm::Ship,
                            }),
                            Some(LandingSurveyStamp {
                                tick,
                                planet: 2,
                                form: ShipForm::Ship,
                            }),
                        ] {
                            let matching = last.is_some_and(|s| s.tick < tick && s.planet == 2);
                            let (period, offset) = if flag {
                                (ground_navigation::GROUND_REFRESH_TICKS, seat as u64 * 15)
                            } else {
                                (15, seat as u64 * 7)
                            };
                            let expected = if cadence == LandingSurveyCadence::EveryTick
                                || !(flag || matching)
                            {
                                0
                            } else {
                                (period - (tick + offset) % period) % period
                            };
                            assert_eq!(
                                cadence.survey_delay_ticks(
                                    tick,
                                    seat,
                                    (2, ShipForm::Ship),
                                    last,
                                    flag
                                ),
                                expected
                            );
                            assert_eq!(
                                cadence.query(
                                    LandingSiteQuery::Survey,
                                    tick,
                                    seat,
                                    (2, ShipForm::Ship),
                                    last,
                                    flag
                                ),
                                if expected == 0 {
                                    LandingSiteQuery::Survey
                                } else {
                                    LandingSiteQuery::Deferred {
                                        next_tick: tick + expected,
                                    }
                                }
                            );
                            for query in [
                                LandingSiteQuery::NotRequested,
                                LandingSiteQuery::Deferred {
                                    next_tick: tick + 3,
                                },
                                LandingSiteQuery::Selected(LandingSiteId {
                                    planet: 2,
                                    bearing: 7,
                                }),
                            ] {
                                assert_eq!(
                                    cadence.query(
                                        query,
                                        tick,
                                        seat,
                                        (2, ShipForm::Ship),
                                        last,
                                        flag
                                    ),
                                    query
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn mission_boundary_exposes_the_enclosing_world_without_a_query() {
        for state in [
            SurfaceSortieScenario::init_material_combat(42),
            SurfaceSortieScenario::init_material_arena_trial(2, false, 0.0),
        ] {
            let before = state.world.physics.world.snapshot_bytes().unwrap();
            let o = state.mission_observation(0, None);
            let radius = state.world.config.universe_radius as f32;
            assert_eq!(
                o.boundary,
                MissionBoundary {
                    center: Vec2::splat(radius),
                    radius
                }
            );
            assert_eq!(before, state.world.physics.world.snapshot_bytes().unwrap());
        }
    }

    #[test]
    fn scheduled_surveys_are_staggered_and_keep_selected_sites_and_live_gates_current() {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        let dt = Duration::from_nanos(16_666_667);
        let mut full = [Vec::new(), Vec::new()];
        let mut last = [None; 2];
        for tick in 1..=60 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
            let before = state.world.physics.world.snapshot_bytes().unwrap();
            for seat in 0..2 {
                let request = MissionSensorRequest {
                    vehicle_flight: None,
                    destination_cover: None,
                    objective_planning: Default::default(),
                    site: None,
                    last_survey: last[seat],
                };
                let scheduled = state.mission_observation_with_cadence(
                    seat,
                    request,
                    LandingSurveyCadence::FourHz,
                );
                let mut every = state.mission_observation(seat, None);
                let p = &scheduled.local.combat.recovery.flight.pilot;
                assert_eq!(p.tick, tick);
                let selected = every.local.combat.recovery.flight.pilot.sites[0].id;
                match p.site_query {
                    LandingSiteQuery::Survey => {
                        full[seat].push(tick);
                        last[seat] = Some(LandingSurveyStamp {
                            tick,
                            planet: p.planet.index,
                            form: p.ship_form,
                        });
                        assert_eq!(scheduled, every);
                    }
                    LandingSiteQuery::Deferred { next_tick } => {
                        assert!(next_tick > tick && next_tick - tick < 15);
                        assert!(p.sites.is_empty());
                        assert!(scheduled.local.combat.recovery.sites.is_empty());
                        every.local.combat.recovery.flight.pilot.sites.clear();
                        every.local.combat.recovery.sites.clear();
                        every.local.cover.clear();
                        every.local.combat.recovery.flight.pilot.site_query = p.site_query;
                        assert_eq!(scheduled, every, "live gates must not be deferred");
                    }
                    other => panic!("unexpected query {other:?}"),
                }
                let request = MissionSensorRequest {
                    vehicle_flight: None,
                    destination_cover: None,
                    objective_planning: Default::default(),
                    site: Some(selected),
                    last_survey: last[seat],
                };
                let checked = state.mission_observation_with_cadence(
                    seat,
                    request,
                    LandingSurveyCadence::FourHz,
                );
                let p = &checked.local.combat.recovery.flight.pilot;
                assert_eq!(p.site_query, LandingSiteQuery::Selected(selected));
                assert_eq!(p.sites.len(), 1);
                assert_eq!(p.tick, tick);
                assert_eq!(
                    checked,
                    state.mission_observation_with_cadence(
                        seat,
                        request,
                        LandingSurveyCadence::FourHz
                    )
                );
            }
            assert_eq!(before, state.world.physics.world.snapshot_bytes().unwrap());
        }
        assert_eq!(full[0], [1, 15, 30, 45, 60]);
        assert_eq!(full[1], [1, 8, 23, 38, 53]);
    }

    #[test]
    fn four_seat_survey_phases_never_collide_on_any_tick() {
        let last = Some(LandingSurveyStamp {
            tick: 0,
            planet: 0,
            form: ShipForm::Ship,
        });
        for flag_approach in [false, true] {
            let period = if flag_approach {
                ground_navigation::GROUND_REFRESH_TICKS
            } else {
                15
            };
            let mut per_seat = [0usize; MAX_SPACEWARS_SEATS];
            for tick in 1..=period {
                let active: Vec<usize> = (0..MAX_SPACEWARS_SEATS)
                    .filter(|&seat| {
                        LandingSurveyCadence::FourHz.survey_delay_ticks(
                            tick,
                            seat,
                            (0, ShipForm::Ship),
                            last,
                            flag_approach,
                        ) == 0
                    })
                    .collect();
                assert!(
                    active.len() <= 1,
                    "tick {tick} (flag={flag_approach}) had colliding seats: {active:?}"
                );
                for seat in active {
                    per_seat[seat] += 1;
                }
            }
            assert_eq!(per_seat, [1; MAX_SPACEWARS_SEATS]);
        }
    }

    #[test]
    fn a_removed_selected_site_is_rejected_between_full_surveys() {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        let dt = Duration::from_nanos(16_666_667);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        let site = state.pilot_observation(0, None).sites[0];
        let mut request = MissionSensorRequest {
            vehicle_flight: None,
            destination_cover: None,
            objective_planning: Default::default(),
            site: Some(site.id),
            last_survey: Some(LandingSurveyStamp {
                tick: 1,
                planet: site.id.planet,
                form: ShipForm::Ship,
            }),
        };
        let terrain = &state.world.terrain.planets[&site.id.planet];
        let center = terrain.field.local_to_cell(site.local_position).unwrap();
        state
            .world
            .queue_planet_edit(
                site.id.planet,
                engine_terrain::TerrainEdit {
                    brush: engine_terrain::Brush::Circle { center, radius: 12 },
                    mode: engine_terrain::EditMode::Remove,
                },
            )
            .unwrap();
        SpacewarsScenario::prepare_terrain(&mut state.world, &[]);
        let dirty =
            state.mission_observation_with_cadence(0, request, LandingSurveyCadence::FourHz);
        assert!(!dirty.local.combat.recovery.flight.pilot.queries_ready);
        assert!(state.world.physics.material_queries_dirty);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        let checked =
            state.mission_observation_with_cadence(0, request, LandingSurveyCadence::FourHz);
        let p = &checked.local.combat.recovery.flight.pilot;
        assert_eq!(p.tick, 2);
        assert_eq!(p.site_query, LandingSiteQuery::Selected(site.id));
        assert!(p.queries_ready && p.planet.revision > site.revision);
        assert!(
            p.sites.is_empty() || p.sites[0].local_position.distance_to(site.local_position) > 1.0
        );
        request.site = None;
        assert!(
            state
                .mission_observation_with_cadence(0, request, LandingSurveyCadence::FourHz)
                .local
                .combat
                .recovery
                .flight
                .pilot
                .site_query
                .is_deferred()
        );
    }

    #[test]
    fn on_foot_missions_skip_landing_candidates_but_keep_local_gates_and_selected_sites() {
        let mut state = SurfaceSortieScenario::init_material_surface(
            42,
            1,
            engine_terrain::TerrainSurface::Interpolated,
        );
        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..120 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        assert!(
            !state
                .mission_observation(0, None)
                .local
                .combat
                .recovery
                .sites
                .is_empty()
        );
        assert_eq!(state.try_transfer(0), TransferResult::Exited);
        for _ in 0..60 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        assert_eq!(state.location(0), PilotLocation::OnFoot);
        let before = SurfaceSortieScenario::observe(&state);
        let mut original = state.recovery_task_observation(0, None);
        assert!(!original.sites.is_empty());
        assert!(original.ground.is_some());
        let selected = original.sites[0].id;
        original.sites.clear();
        original.flight.pilot.sites.clear();
        original.flight.pilot.site_query = LandingSiteQuery::NotRequested;
        let observation = state.mission_observation(0, None);
        assert_eq!(observation.local.combat.recovery, original);
        assert!(observation.local.cover.is_empty());
        assert_eq!(
            state.mission_observation(0, Some(selected)).local,
            state.tactical_sortie_observation(0, Some(selected))
        );
        assert_eq!(
            before.payload,
            SurfaceSortieScenario::observe(&state).payload
        );

        // Returning aboard restores the ordinary full survey on the next read.
        assert_eq!(state.try_transfer(0), TransferResult::Boarded);
        assert!(
            !state
                .mission_observation(0, None)
                .local
                .combat
                .recovery
                .sites
                .is_empty()
        );
    }

    #[test]
    fn mission_no_site_request_keeps_escape_pod_landing_surveys() {
        let mut state = SurfaceSortieScenario::init_material(42, 1);
        let dt = Duration::from_nanos(16_666_667);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        let health = state.world.ships[0].life_max;
        state.world.ships[0].translate_life(-health);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        assert_eq!(state.world.ships[0].form, ShipForm::EscapePod);
        let request = MissionSensorRequest {
            vehicle_flight: None,
            destination_cover: None,
            objective_planning: Default::default(),
            site: None,
            last_survey: Some(LandingSurveyStamp {
                tick: 1,
                planet: 0,
                form: ShipForm::Ship,
            }),
        };
        let first_pod =
            state.mission_observation_with_cadence(0, request, LandingSurveyCadence::FourHz);
        assert_eq!(
            first_pod.local.combat.recovery.flight.pilot.site_query,
            LandingSiteQuery::Survey
        );
        assert!(!first_pod.local.combat.recovery.sites.is_empty());
        let expected = state.tactical_sortie_observation(0, None);
        assert!(!expected.combat.recovery.sites.is_empty());
        for request in [
            None,
            Some(LandingSiteId {
                planet: 0,
                bearing: pilot::LANDING_SITE_COUNT,
            }),
        ] {
            assert_eq!(state.mission_observation(0, request).local, expected);
        }
    }

    #[test]
    fn generated_match_uses_round_surfaces_with_the_same_material_and_world() {
        use engine_terrain::TerrainSurface;
        for seed in [0, 7, 42] {
            let mut round = SurfaceSortieScenario::init_material_match(seed);
            let blocks = SurfaceSortieScenario::init_material_arena_surface_trial(
                seed,
                false,
                0.0,
                TerrainSurface::Blocks,
            );
            assert_eq!(round.world.terrain.surface, TerrainSurface::Interpolated);
            let before = round.terrain_diagnostics();
            assert!(before.issues.is_empty());
            assert_eq!(before.surface_sample_bytes, before.cell_bytes * 2);
            assert_eq!(
                round
                    .world
                    .terrain
                    .planets
                    .values()
                    .map(|p| {
                        p.geometry
                            .chunks()
                            .iter()
                            .filter(|c| c.shape_count() > 0)
                            .count()
                    })
                    .sum::<usize>(),
                before.terrain_colliders
            );
            assert!(before.terrain_rectangles + before.terrain_polygons > before.terrain_colliders);
            assert!(before.terrain_polygons > 0);
            for i in 0..3 {
                let field = round.planet_terrain(i).unwrap();
                assert_eq!(field.cells(), blocks.planet_terrain(i).unwrap().cells());
                assert_eq!(
                    round.world.planets[i].position,
                    blocks.world.planets[i].position
                );
                assert_eq!(
                    round.world.planets[i].radius,
                    blocks.world.planets[i].radius
                );
                assert_eq!(
                    round.world.terrain.planets[&i].geometry.surface(),
                    TerrainSurface::Interpolated
                );
                let center = field.local_to_cell(Vec2::ZERO).unwrap();
                round
                    .world
                    .queue_planet_edit(
                        i,
                        engine_terrain::TerrainEdit {
                            brush: engine_terrain::Brush::Circle { center, radius: 3 },
                            mode: engine_terrain::EditMode::Remove,
                        },
                    )
                    .unwrap();
            }
            let mut copy = round.clone();
            for _ in 0..60 {
                SurfaceSortieScenario::step(&mut round, &[], Duration::from_nanos(16_666_667));
                SurfaceSortieScenario::step(&mut copy, &[], Duration::from_nanos(16_666_667));
            }
            let after = round.terrain_diagnostics();
            assert!(after.issues.is_empty());
            assert!(after.removed_cells > 0);
            assert_eq!(
                after.occupied_cells + after.removed_cells,
                before.occupied_cells
            );
            assert_eq!(
                SurfaceSortieScenario::observe(&round).payload,
                SurfaceSortieScenario::observe(&copy).payload
            );
            assert_eq!(after.motion_hash, copy.terrain_diagnostics().motion_hash);
        }
    }

    #[test]
    fn arena_preserves_generated_sizes_spacing_and_seeded_reflections() {
        for seed in [0, 1, 2, 3, 7, 42] {
            let original = SpacewarsScenario::init(
                SpacewarsConfig {
                    universe_radius: 1600,
                    ..Default::default()
                },
                seed,
            );
            let state = SurfaceSortieScenario::init_material_arena(seed);
            let copy = SurfaceSortieScenario::init_material_arena(seed);
            let reflected = SurfaceSortieScenario::init_material_arena_trial(seed, true, 0.0);
            assert_eq!(
                state.mission_observation(0, None),
                copy.mission_observation(0, None)
            );
            assert_eq!(state.world.planets.len(), 3);
            assert_eq!(state.world.terrain.planets.len(), 3);
            assert_eq!(state.claims.len(), 3);
            assert_eq!(
                state.pilots.iter().map(|p| p.planet).collect::<Vec<_>>(),
                vec![0, 2]
            );
            assert!(!state.world.terrain.legacy_services && state.outposts.is_empty());
            let sun = state.world.sun.unwrap();
            for (i, planet) in state.world.planets.iter().enumerate() {
                assert_eq!(planet.radius, original.planets[i].radius);
                assert_eq!(planet.orbit_radius, original.planets[i].orbit_radius);
                assert!(
                    planet.orbit_radius + planet.radius + 199.0
                        < state.world.config.universe_radius as f32
                );
                let other = reflected.world.planets[i];
                assert!(
                    (other.position.x + planet.position.x - 2.0 * sun.position.x).abs() < 0.001
                );
                assert_eq!(other.position.y, planet.position.y);
                assert_eq!(other.wrapper_omega, -planet.wrapper_omega);
                assert_eq!(other.orbit_omega, -planet.orbit_omega);
                assert!(state.world.planet_terrain(i).is_some());
                assert!(planet.owner_id.is_none());
            }
        }
    }

    #[test]
    fn layouts_vary_the_sun_planets_and_edge_of_the_generated_arena() {
        let dt = Duration::from_nanos(16_666_667);
        let seed = 42;
        let mut standard = SurfaceSortieScenario::init_material_match(seed);
        let mut same =
            SurfaceSortieScenario::init_material_match_layout(seed, ArenaLayout::STANDARD);
        for _ in 0..10 {
            assert_eq!(
                SurfaceSortieScenario::observe(&same).payload,
                SurfaceSortieScenario::observe(&standard).payload
            );
            SurfaceSortieScenario::step(&mut standard, &[], dt);
            SurfaceSortieScenario::step(&mut same, &[], dt);
        }
        // Wide enough for the first eight planets of this seed.
        let original = SpacewarsScenario::init(
            SpacewarsConfig {
                universe_radius: 3200,
                ..Default::default()
            },
            seed,
        );
        let layouts = [true, false]
            .into_iter()
            .flat_map(|sun| {
                [2, 3, 5, 8].map(|planets| ArenaLayout {
                    sun,
                    planets,
                    edge_margin: 200,
                })
            })
            .chain([120, 320].map(|edge_margin| ArenaLayout {
                edge_margin,
                ..ArenaLayout::STANDARD
            }));
        for layout in layouts {
            let mut state = SurfaceSortieScenario::init_material_match_layout(seed, layout);
            assert_eq!(state.world.sun.is_some(), layout.sun);
            assert_eq!(state.world.planets.len(), layout.planets);
            assert_eq!(state.world.terrain.planets.len(), layout.planets);
            assert_eq!(state.claims.len(), layout.planets);
            assert_eq!(
                state.pilots.iter().map(|p| p.planet).collect::<Vec<_>>(),
                vec![0, if layout.planets == 2 { 1 } else { 2 }]
            );
            let center = Vec2::splat(state.world.config.universe_radius as f32);
            for (i, planet) in state.world.planets.iter().enumerate() {
                assert_eq!(planet.radius, original.planets[i].radius);
                assert_eq!(planet.orbit_radius, original.planets[i].orbit_radius);
                assert!(
                    (planet.position.distance_to(center) - planet.orbit_radius).abs() < 0.01,
                    "{layout:?}"
                );
            }
            // The generated reach is rounded up to a whole unit.
            let reach = state
                .world
                .planets
                .iter()
                .map(|p| p.orbit_radius + p.radius)
                .fold(0.0_f32, f32::max);
            let margin = state.world.config.universe_radius as f32 - reach;
            let expected = layout.edge_margin as f32;
            assert!(
                (expected..expected + 1.0).contains(&margin),
                "{layout:?}: {margin}"
            );
            let before: Vec<_> = state.world.planets.iter().map(|p| p.position).collect();
            for _ in 0..30 {
                SurfaceSortieScenario::step(&mut state, &[], dt);
            }
            for (planet, start) in state.world.planets.iter().zip(before) {
                assert_eq!(planet.position != start, layout.sun, "{layout:?}");
            }
            assert!(state.pilots.iter().all(|p| p.vitals.unwrap().alive()));
        }
    }
}
