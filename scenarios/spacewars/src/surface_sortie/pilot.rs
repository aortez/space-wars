//! Read-only, bounded sensors for a pilot controller. No Rapier handles cross
//! this boundary, and observations never advance physics or flush its queries.
use super::*;
use engine_rapier::world::RayHit;

mod air;
pub use air::{AirBody, PilotAtmosphere};

pub const PILOT_OBSERVATION_VERSION: u32 = 1;
pub const LANDING_SITE_COUNT: u8 = 64;

/// One charged query in the site check. Preview queries use only the retained
/// hypothetical vehicle geometry; the other variants query the live world.
#[derive(Debug, Clone, Copy)]
pub(super) enum LandingQuery {
    MaterialRay {
        origin: Vec2,
        direction: Vec2,
        distance: f32,
    },
    Hull {
        position: Vec2,
        angle: f32,
    },
    Capsule {
        position: Vec2,
        angle: f32,
    },
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LandingSiteId {
    pub planet: usize,
    /// Fixed bearing in the material body's local frame, not world north.
    pub bearing: u8,
}

/// Echoes the requested candidate work. Deferred lists are absent planning
/// data, not evidence that no landing ground exists. Returned sites are always
/// measured at the observation's tick; physical query readiness is separate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LandingSiteQuery {
    Survey,
    Selected(LandingSiteId),
    Deferred { next_tick: u64 },
    NotRequested,
}

impl From<Option<LandingSiteId>> for LandingSiteQuery {
    fn from(site: Option<LandingSiteId>) -> Self {
        match site {
            None => Self::Survey,
            Some(id) if id.bearing < LANDING_SITE_COUNT => Self::Selected(id),
            Some(_) => Self::NotRequested,
        }
    }
}

impl LandingSiteQuery {
    pub fn is_deferred(self) -> bool {
        matches!(self, Self::Deferred { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PilotMotion {
    pub position: Vec2,
    pub velocity: Vec2,
    pub angle: f32,
    pub spin: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PilotLandingSite {
    /// The hatch stays usable across small combined slide/tilt corrections.
    pub hatch_has_settling_margin: bool,
    pub id: LandingSiteId,
    pub revision: u64,
    pub local_position: Vec2,
    pub position: Vec2,
    pub normal: Vec2,
    pub velocity: Vec2,
    /// Suggested body origin with both rear feet on the measured surface.
    pub vehicle_position: Vec2,
    /// Normal exit, unchanged by the choice of return entrance.
    pub hatch_position: Vec2,
    /// Clear return entrances at this proposed pose, in world coordinates.
    pub boarding_hatches: [Option<Vec2>; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PilotPlanetObservation {
    pub index: usize,
    pub motion: PilotMotion,
    /// A conservative routing bound, never proof of standing or landing.
    pub radius: f32,
    pub revision: u64,
    pub claim: Option<PlanetClaimObservation>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PilotObservationV1 {
    pub version: u32,
    pub tick: u64,
    pub owner: PlayerId,
    pub spaceling: SpacelingId,
    pub vehicle: VehicleId,
    pub location: PilotLocation,
    pub controls_armed: bool,
    /// The seat is in learned flight control, as the learned transfer host
    /// leaves it on exactly the ticks the stack flies the published leg.
    pub learned_control: bool,
    pub queries_ready: bool,
    pub ship: PilotMotion,
    /// Last shared gravity solve expressed as acceleration at the scenario's
    /// fixed 60 Hz. Zero before the first completed tick.
    pub gravity: Vec2,
    /// Conditions at the occupied ship, pod, external pilot or tank chassis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub atmosphere: Option<Box<PilotAtmosphere>>,
    pub ship_available: bool,
    pub ship_form: ShipForm,
    pub ship_health: f32,
    pub actor: Option<PilotMotion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<SurfaceHand>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_build: Option<FieldBuildObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workshop: Option<WorkshopObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch: Option<LaunchObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heavy_launch: Option<HeavyLaunchObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_repair: Option<heavy_launch::FieldRepairObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forward_outpost_deploy: Option<heavy_launch::ForwardOutpostDeployObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salvage: Option<salvage::SalvageObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evergreen_cut: Option<evergreen::EvergreenCutObservation>,
    pub actor_up: Vec2,
    pub supported_planet: Option<usize>,
    pub balanced: bool,
    pub relative_speed: f32,
    /// Remaining regenerating organism energy in `[0.0, 1.0]` (1.0 when aboard).
    pub actor_energy: f32,
    pub landing: LandingTelemetry,
    /// Normal exit floor. A blocked capsule can still leave this observable.
    pub hatch: Option<Vec2>,
    /// Independently measured clear entrances; neither grants transfer permission.
    pub boarding_hatches: [Option<Vec2>; 2],
    /// Tank selected for boarding or exit. The ship's hatches stay separate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer_tank: Option<TankId>,
    pub transfer: TransferResult,
    pub last_transfer: TransferResult,
    pub transfers: u64,
    pub recovery: Option<SurfaceRecoveryObservation>,
    pub planet: PilotPlanetObservation,
    /// Applies to the current vehicle: full-ship sites are below; escape-pod
    /// candidates are supplied by the additive recovery observation.
    pub site_query: LandingSiteQuery,
    /// With a requested ID, revalidates only that site. Otherwise surveys at
    /// most 64 bearings. Empty while queries are dirty does not mean no ground.
    pub sites: Vec<PilotLandingSite>,
}

impl PilotObservationV1 {
    /// Ready at a tank hatch does not authorize a ship or pod transfer.
    pub fn ship_transfer_ready(&self) -> bool {
        self.transfer_tank.is_none() && self.transfer == TransferResult::Ready
    }

    /// Doors fixed to the hull, even if neither has anywhere to stand.
    /// Only `boarding_hatches` measures the clear spots at those doors.
    pub fn hatch_positions(&self) -> [Vec2; 2] {
        [0, 1].map(|side| {
            self.ship.position + hatch_offset(self.ship_form, side).rotate_radians(self.ship.angle)
        })
    }

    pub fn nearest_boarding_hatch(&self, point: Vec2) -> Option<Vec2> {
        self.boarding_hatches
            .into_iter()
            .flatten()
            .min_by(|a, b| a.distance_to(point).total_cmp(&b.distance_to(point)))
    }
}

impl PilotPlanetObservation {
    pub fn velocity_at(&self, position: Vec2) -> Vec2 {
        let offset = position - self.motion.position;
        self.motion.velocity + Vec2::new(-offset.y, offset.x) * self.motion.spin
    }
}

impl SurfaceSortieState {
    pub fn pilot_observation(
        &self,
        player: usize,
        requested_site: Option<LandingSiteId>,
    ) -> PilotObservationV1 {
        self.pilot_observation_with_query(player, requested_site.into())
    }

    pub(super) fn pilot_observation_with_query(
        &self,
        player: usize,
        query: LandingSiteQuery,
    ) -> PilotObservationV1 {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("pilot_observation");
        let pilot = &self.pilots[player];
        let ship = &self.world.ships[pilot.vehicle.0];
        let body = self.world.physics.ship_body(pilot.vehicle.0);
        let ship_motion = self.world.physics.world.motion(body);
        let snapshot = self.spaceling_snapshot(player);
        let index = self.motion_planet_index(player);
        let frame = motion::SurfaceFrame::read(&self.world.physics, index);
        let ready = !self.world.physics.material_queries_dirty;
        let revision = self
            .world
            .terrain
            .planets
            .get(&index)
            .map_or(0, |p| p.field.revision());
        let sites = if !ready || !self.has_material_ground() || ship.form != ShipForm::Ship {
            Vec::new()
        } else if let LandingSiteQuery::Selected(id) = query {
            self.pilot_landing_site(player, id).into_iter().collect()
        } else if query == LandingSiteQuery::Survey {
            (0..LANDING_SITE_COUNT)
                .filter_map(|bearing| {
                    self.pilot_landing_site(
                        player,
                        LandingSiteId {
                            planet: index,
                            bearing,
                        },
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let (transfer_tank, transfer) = if ready {
            self.transfer_target(player)
        } else {
            (None, TransferResult::ExitBlocked)
        };
        PilotObservationV1 {
            version: PILOT_OBSERVATION_VERSION,
            tick: self.world.tick,
            owner: pilot.owner,
            spaceling: pilot.id,
            vehicle: pilot.vehicle,
            location: self.location(player),
            controls_armed: pilot.controls_armed,
            learned_control: self.flight_control_mode(player)
                == Some(flight::FlightControlMode::Learned),
            queries_ready: ready,
            ship: PilotMotion {
                position: ship_motion.map_or(ship.position + physics::ship_pivot(ship.form), |m| {
                    m.position
                }),
                velocity: ship_motion
                    .and_then(|m| self.world.physics.world.velocity_at_point(body, m.position))
                    .unwrap_or(ship.velocity),
                angle: ship_motion.map_or(ship.rotation_radians, |m| m.angle),
                spin: ship_motion.map_or(0.0, |m| m.angular_velocity),
            },
            ship_available: self.vehicle_accessible(player),
            gravity: pilot.ship_gravity_delta * 60.0,
            atmosphere: self.pilot_atmosphere(player),
            ship_form: ship.form,
            ship_health: ship.life,
            actor: snapshot.map(|s| PilotMotion {
                position: s.motion.position,
                velocity: s.motion.linear_velocity,
                angle: s.motion.angle,
                spin: s.motion.angular_velocity,
            }),
            hand: self.hand(player),
            field_build: self.field_build(player),
            workshop: self.workshop(player),
            launch: self.launch(player),
            heavy_launch: self.heavy_launch(player),
            field_repair: self.field_repair_observation(player),
            forward_outpost_deploy: self.forward_outpost_deploy_observation(player),
            salvage: self.salvage_observation(player),
            evergreen_cut: self.evergreen_cut_observation(player),
            actor_up: snapshot.map_or(Vec2::Y, |s| s.up),
            supported_planet: self.pilot_support_planet(player),
            balanced: snapshot.is_some_and(|s| s.balance == SpacelingBalance::Balanced),
            relative_speed: snapshot.map_or(0.0, |s| s.relative_speed),
            actor_energy: snapshot.map_or(1.0, |s| s.energy),
            landing: pilot.landing,
            hatch: self.material_access(player).map(|hit| hit.point),
            boarding_hatches: self
                .boarding_access(player)
                .map(|entry| entry.map(|(point, _)| point)),
            transfer_tank,
            transfer,
            last_transfer: pilot.last_transfer,
            transfers: pilot.transfers,
            recovery: pilot.recovery.as_ref().map(|r| r.observation()),
            planet: PilotPlanetObservation {
                index,
                motion: PilotMotion {
                    position: frame.position,
                    velocity: frame.linear_velocity,
                    angle: frame.angle,
                    spin: frame.angular_velocity,
                },
                radius: self.world.planets[index].radius,
                revision,
                claim: self.claim_observation(index, player),
            },
            site_query: query,
            sites,
        }
    }

    pub(crate) fn pilot_landing_site(
        &self,
        player: usize,
        id: LandingSiteId,
    ) -> Option<PilotLandingSite> {
        self.vehicle_landing_site(player, id, false)
    }

    pub(super) fn vehicle_landing_site(
        &self,
        player: usize,
        id: LandingSiteId,
        pod: bool,
    ) -> Option<PilotLandingSite> {
        self.vehicle_landing_site_with_queries(player, id, pod, || true)
    }

    /// The ordinary site check, with permission charged before each ray, hull
    /// intersection or capsule test. Exhaustion is unknown, not blocked ground;
    /// a budgeted caller must discard the entire result if any charge failed.
    pub(super) fn vehicle_landing_site_with_queries(
        &self,
        player: usize,
        id: LandingSiteId,
        pod: bool,
        charge: impl Fn() -> bool,
    ) -> Option<PilotLandingSite> {
        self.vehicle_landing_site_with_query_observer(player, id, pod, |_| charge())
    }

    pub(super) fn vehicle_landing_site_with_query_observer(
        &self,
        player: usize,
        id: LandingSiteId,
        pod: bool,
        charge: impl Fn(LandingQuery) -> bool,
    ) -> Option<PilotLandingSite> {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("vehicle_landing_site");
        if id.bearing >= LANDING_SITE_COUNT || self.world.physics.material_queries_dirty {
            return None;
        }
        let terrain = self.world.terrain.planets.get(&id.planet)?;
        let frame = motion::SurfaceFrame::read(&self.world.physics, id.planet);
        let up = Vec2::Y.rotate_radians(
            frame.angle
                + f32::from(id.bearing) * std::f32::consts::TAU / f32::from(LANDING_SITE_COUNT),
        );
        let right = Vec2::new(up.y, -up.x);
        let origin = frame.position + up * (self.world.planets[id.planet].radius + 10.0);
        let ground = |origin, direction, length| {
            charge(LandingQuery::MaterialRay {
                origin,
                direction,
                distance: length,
            })
            .then(|| {
                self.world
                    .physics
                    .material_ground_ray(id.planet, origin, direction, length)
            })
            .flatten()
        };
        let foot_span = if pod { 0.7 } else { 3.0 };
        let left = ground(origin - right * foot_span, -up, 35.0)?;
        let right_hit = ground(origin + right * foot_span, -up, 35.0)?;
        if left.normal.dot(up) < 0.65 || right_hit.normal.dot(up) < 0.65 {
            return None;
        }
        let position = left.point.midpoint(right_hit.point);
        if self.world.is_world_point_wet(id.planet, left.point, 0.5)
            || self
                .world
                .is_world_point_wet(id.planet, right_hit.point, 0.5)
            || self.world.is_world_point_wet(id.planet, position, 0.5)
        {
            return None;
        }
        let tangent = (right_hit.point - left.point).normalized();
        let normal = Vec2::new(-tangent.y, tangent.x);
        // A pod recovery also needs a short walk to the rebuilt ship. Prefer
        // flatter ground so it does not strand the pilot beside a cell ledge.
        if normal.dot(up) < if pod { 0.995 } else { 0.98 } {
            return None;
        }
        let vehicle_position = position + normal * if pod { 0.85 } else { 5.45 };
        // Rays can miss a step under the hull between the feet. Allow modest
        // sideways drift and settling depth when checking the complete hull.
        if !pod
            && !{
                #[cfg(feature = "sensor-profile")]
                let _profile = super::sensor_profile::Scope::new("landing_hull_placement");
                [-0.75, 0.0, 0.75].into_iter().all(|offset| {
                    let position =
                        vehicle_position + Vec2::new(normal.y, -normal.x) * offset - normal * 0.2;
                    let angle = rotation_for_direction(normal);
                    charge(LandingQuery::Hull { position, angle })
                        && self.world.physics.surface_hull_fits_at(
                            self.pilots[player].vehicle.0,
                            position,
                            angle,
                        )
                })
            }
        {
            return None;
        }
        // Other pilots' vehicles occupy space even though they cannot be
        // mistaken for material ground by the footing rays.
        if !self.landing_vehicle_neighborhood_clear(player, vehicle_position) {
            return None;
        }
        // Check the belly and the exit floor separately. Rays stop on fragments,
        // which therefore cannot masquerade as retained planet material.
        let belly = ground(vehicle_position, -normal, 8.0)?;
        if belly.distance < if pod { 0.6 } else { 4.4 } {
            return None;
        }
        if pod {
            // The pod hull is wider than its feet. A cell step under either
            // lower corner can hold both feet off the ground even when the
            // central belly and the two foot rays look suitable.
            let tangent = Vec2::new(normal.y, -normal.x);
            for side in [-1.0, 1.0] {
                let corner = ground(vehicle_position + tangent * side, -normal, 3.0)?;
                if corner.distance < 0.42 {
                    return None;
                }
            }
        }
        let spec = Self::spec();
        // Forecast the exit beside the proposed landed vehicle. Testing against
        // this ship's current airborne pose can reject its own destination and
        // repeatedly interrupt touchdown. Keep the proposed hull/feet and every
        // other obstacle in the clearance test; this grants no real transfer.
        let vehicle = self.pilots[player].vehicle.0;
        #[cfg(feature = "sensor-profile")]
        let _setup_profile = super::sensor_profile::Scope::new("landing_preview_shapes");
        let world_clear = self.world.physics.world.capsule_clearance_test_excluding(
            spec.half_segment,
            spec.radius + 0.04,
            spec.collision_groups,
            vec![
                self.world.physics.surface_vehicle_entity(vehicle),
                pilot_physics_id(self.pilots[player].owner),
            ],
        );
        let vehicle_clear = self.world.physics.surface_vehicle_capsule_clearance(
            vehicle,
            &self.world.ships[vehicle],
            spec.half_segment,
            spec.radius + 0.04,
        );
        #[cfg(feature = "sensor-profile")]
        drop(_setup_profile);
        // Floor selection and hatch validation often ask about the same capsule
        // consecutively. Reuse only an identical query at this proposed pose;
        // nothing survives this read-only site check.
        let last_clearance = std::cell::Cell::new(None);
        let clear_at = |point, rotation, position, angle| {
            let query = (point, rotation, position, angle);
            if let Some((previous, clear)) = last_clearance.get() {
                if query == previous {
                    return clear;
                }
            }
            let clear = charge(LandingQuery::Capsule {
                position: point,
                angle: rotation,
            }) && world_clear(point, rotation)
                && charge(LandingQuery::Preview)
                && vehicle_clear(point, rotation, position, angle);
            last_clearance.set(Some((query, clear)));
            clear
        };
        let hatch_clear = |hatch: RayHit, position: Vec2, angle: f32| {
            let radial = (position - frame.position).normalized();
            !self.world.is_world_point_wet(id.planet, hatch.point, 0.5)
                && hatch.normal.dot(radial) >= 0.65
                && [hatch.normal, radial].into_iter().all(|axis| {
                    let point = hatch.point + axis * (spec.half_height() + 0.12);
                    let rotation = rotation_for_direction(axis);
                    clear_at(point, rotation, position, angle)
                })
        };
        let mut hatch_has_settling_margin = false;
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("landing_hatch_clearance");
        let hatch = if pod {
            let origin = vehicle_position + Vec2::new(normal.y, -normal.x) * 2.8;
            let hatch = ground(origin, -normal, 5.0)?;
            hatch_clear(hatch, vehicle_position, rotation_for_direction(normal)).then_some(hatch)?
        } else {
            // Use the real exit pose and leave room to stand radially upright.
            // Require room for lateral drift, then report whether a combined
            // slide and tilt is also safe. A bot may need to retry a one-foot
            // stop when rotating here would close the hatch.
            let hatch_at = |position: Vec2, angle: f32| {
                self.material_access_with_ray(
                    id.planet,
                    ShipForm::Ship,
                    position,
                    angle,
                    |point, rotation| clear_at(point, rotation, position, angle),
                    &ground,
                )
                .filter(|hit| hatch_clear(*hit, position, angle))
            };
            let angle = rotation_for_direction(normal);
            for offset in [-0.75, 0.75] {
                hatch_at(
                    vehicle_position + Vec2::new(normal.y, -normal.x) * offset,
                    angle,
                )?;
            }
            let center_hatch = hatch_at(vehicle_position, angle)?;
            // All three untilted poses have already passed. Only the tilted
            // poses remain for the combined settling margin.
            hatch_has_settling_margin = [-0.75, 0.0, 0.75].into_iter().all(|offset| {
                [-0.1, 0.1].into_iter().all(|turn| {
                    hatch_at(
                        vehicle_position + Vec2::new(normal.y, -normal.x) * offset,
                        angle + turn,
                    )
                    .is_some()
                })
            });
            center_hatch
        };
        Some(PilotLandingSite {
            hatch_has_settling_margin,
            id,
            revision: terrain.field.revision(),
            local_position: (position - frame.position).rotate_radians(-frame.angle),
            position,
            normal,
            velocity: motion::point_velocity(frame, vehicle_position),
            vehicle_position,
            hatch_position: hatch.point,
            boarding_hatches: self
                .material_boarding_with_ray(
                    id.planet,
                    if pod {
                        ShipForm::EscapePod
                    } else {
                        ShipForm::Ship
                    },
                    vehicle_position,
                    rotation_for_direction(normal),
                    |point, rotation| {
                        clear_at(
                            point,
                            rotation,
                            vehicle_position,
                            rotation_for_direction(normal),
                        )
                    },
                    &ground,
                )
                .map(|hit| {
                    hit.filter(|h| !self.world.is_world_point_wet(id.planet, h.point, 0.5))
                        .map(|h| h.point)
                }),
        })
    }

    pub(super) fn landing_vehicle_neighborhood_clear(&self, player: usize, position: Vec2) -> bool {
        !self.pilots.iter().enumerate().any(|(index, pilot)| {
            index != player
                && !self.world.ships[pilot.vehicle.0].dead
                && self
                    .world
                    .physics
                    .world
                    .motion(self.world.physics.ship_body(pilot.vehicle.0))
                    .is_some_and(|body| body.position.distance_to(position) < 16.0)
        })
    }
}

/// Initial conditions for a material flight acceptance case. These only place
/// the initial vehicle; all landing, transfers and claims use ordinary actions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MaterialFlightStart {
    pub bearing: f32,
    pub altitude: f32,
    pub radial_speed: f32,
    pub lateral_speed: f32,
    pub heading_offset: f32,
}

impl SurfaceSortieScenario {
    /// Controlled flag trial on the normal generated material arena. Both pilots
    /// start above planet zero; only initial placement is prescribed. The
    /// defender must still land, exit and raise a real flag through controls.
    pub fn init_generated_flag_flight(
        seed: u64,
        attacker: PlayerId,
        bearing_offset: f32,
    ) -> SurfaceSortieState {
        assert!(bearing_offset.is_finite());
        let mut state = Self::init_material_arena(seed);
        let planet = state.world.planets[0];
        for seat in 0..2 {
            state.pilots[seat].planet = 0;
            let frame = state.planet_motion(seat);
            let bearing = (1 - attacker.index()) as f32 * std::f32::consts::PI
                + if seat == attacker.index() {
                    bearing_offset
                } else {
                    0.0
                };
            let up = Vec2::Y.rotate_radians(bearing);
            let altitude = if seat == attacker.index() { 20.0 } else { 0.5 };
            let position =
                frame.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + altitude + 5.45);
            let velocity = motion::point_velocity(frame, position);
            let angle = rotation_for_direction(up);
            let ship = &mut state.world.ships[seat];
            ship.position = position - SHIP_PIVOT;
            ship.velocity = velocity;
            ship.rotation_radians = angle;
            ship.direction = up;
            ship.omega = frame.angular_velocity;
            let body = state.world.physics.ship_body(seat);
            assert!(
                state
                    .world
                    .physics
                    .world
                    .set_pose(body, position, angle, true)
            );
            assert!(state.world.physics.world.set_velocity(
                body,
                velocity,
                frame.angular_velocity,
                true
            ));
        }
        state.world.physics.material_queries_dirty = true;
        state
    }

    pub fn init_material_flight(
        seed: u64,
        players: usize,
        starts: &[(PlayerId, MaterialFlightStart)],
    ) -> SurfaceSortieState {
        let mut state = Self::init_material(seed, players);
        for &(owner, start) in starts {
            assert!(owner.index() < players);
            assert!(
                [
                    start.bearing,
                    start.altitude,
                    start.radial_speed,
                    start.lateral_speed,
                    start.heading_offset
                ]
                .into_iter()
                .all(f32::is_finite)
            );
            assert!((15.0..=150.0).contains(&start.altitude));
            let frame = state.planet_motion(owner.index());
            let up = Vec2::Y.rotate_radians(start.bearing);
            let position = frame.position + up * (SURFACE_RADIUS + start.altitude + 5.45);
            let velocity = motion::point_velocity(frame, position)
                + up * start.radial_speed
                + Vec2::new(up.y, -up.x) * start.lateral_speed;
            let angle = rotation_for_direction(up) + start.heading_offset;
            let ship = &mut state.world.ships[owner.index()];
            ship.position = position - SHIP_PIVOT;
            ship.velocity = velocity;
            ship.rotation_radians = angle;
            ship.direction = Vec2::Y.rotate_radians(angle);
            let body = state.world.physics.ship_body(owner.index());
            assert!(
                state
                    .world
                    .physics
                    .world
                    .set_pose(body, position, angle, true)
            );
            assert!(state.world.physics.world.set_velocity(
                body,
                velocity,
                frame.angular_velocity,
                true
            ));
        }
        state.world.physics.material_queries_dirty = true;
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_rapier::world::{
        BodyId as PhysicsBodyId, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
    };
    use engine_terrain::{Brush, EditMode, TerrainEdit};
    const DT: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn generated_flag_setup_preserves_world_geometry_and_starts_both_pilots_aboard() {
        let mut radii = Vec::new();
        for seed in [41, 42] {
            let reference = SurfaceSortieScenario::init_material_arena(seed);
            for seat in 0..2 {
                let state = SurfaceSortieScenario::init_generated_flag_flight(
                    seed,
                    PlayerId::from_index(seat).unwrap(),
                    0.6,
                );
                for (actual, original) in state.world.planets.iter().zip(&reference.world.planets) {
                    assert_eq!(actual.radius, original.radius);
                    assert_eq!(actual.mass, original.mass);
                    assert_eq!(actual.position, original.position);
                    assert_eq!(actual.wrapper_omega, original.wrapper_omega);
                    assert_eq!(actual.orbit_omega, original.orbit_omega);
                }
                for player in 0..2 {
                    let p = state.pilot_observation(player, None);
                    assert_eq!(p.planet.index, 0);
                    assert!(matches!(p.location, PilotLocation::Aboard(_)));
                    assert!(p.planet.claim.unwrap().owner.is_none());
                    let body = state
                        .world
                        .physics
                        .world
                        .motion(state.world.physics.ship_body(player))
                        .unwrap();
                    assert!(body.position.distance_to(p.planet.motion.position) > p.planet.radius);
                }
                assert!(state.terrain_diagnostics().issues.is_empty());
            }
            radii.push(reference.world.planets[0].radius);
        }
        assert_ne!(radii[0], radii[1]);
    }

    #[test]
    fn landing_forecast_moves_its_own_ship_but_keeps_other_obstacles() {
        let mut state = SurfaceSortieScenario::init_material_surface(
            42,
            1,
            engine_terrain::TerrainSurface::Interpolated,
        );
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let site = state.pilot_observation(0, None).sites[0];
        let body = state.world.physics.ship_body(0);
        let right = Vec2::new(site.normal.y, -site.normal.x);
        // The arriving hull overlaps the forecast exit, while both feet remain
        // airborne. The ship will occupy a different pose after touchdown.
        state.world.physics.world.set_pose(
            body,
            site.vehicle_position + right * 8.0 - site.normal * 0.5,
            rotation_for_direction(site.normal),
            true,
        );
        state
            .world
            .physics
            .world
            .set_velocity(body, Vec2::ZERO, 0.0, true);
        state.world.physics.world.step(DT.as_secs_f32());
        let spec = SurfaceSortieState::spec();
        let hatch = site.hatch_position + site.normal * (spec.half_height() + 0.12);
        let clear = |excluded| {
            state.world.physics.world.capsule_is_clear_except(
                hatch,
                rotation_for_direction(site.normal),
                spec.half_segment,
                spec.radius + 0.04,
                spec.collision_groups,
                excluded,
            )
        };
        assert!(
            !clear(None),
            "the live ship really obstructs the proposed exit"
        );
        assert!(clear(Some(body.entity)));
        let before = state.world.physics.world.snapshot_bytes().unwrap();
        let forecast = state.pilot_observation(0, Some(site.id));
        assert_eq!(
            forecast.sites.len(),
            1,
            "own airborne hull must not invalidate the site"
        );
        assert_ne!(forecast.landing.phase, LandingPhase::Landed);
        assert_ne!(forecast.transfer, TransferResult::Ready);
        assert_eq!(before, state.world.physics.world.snapshot_bytes().unwrap());

        let obstacle = PhysicsId::new(45_124);
        assert!(state.world.physics.world.insert_body(
            PhysicsBodyId::new(obstacle, BodyRole::PRIMARY),
            BodySpec {
                kind: engine_rapier::world::BodyKind::Fixed,
                position: hatch,
                ..BodySpec::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(obstacle, ColliderRole::PRIMARY, 0),
                2.0
            )],
        ));
        state.world.physics.world.step(DT.as_secs_f32());
        assert!(
            state.pilot_observation(0, Some(site.id)).sites.is_empty(),
            "a different solid obstacle must still reject the forecast"
        );
    }

    #[test]
    fn sensors_are_read_only_and_sites_follow_material_frames_and_revisions() {
        let mut state = SurfaceSortieScenario::init_material_flight(
            42,
            1,
            &[(
                PlayerId::PLAYER_1,
                MaterialFlightStart {
                    bearing: 0.0,
                    altitude: 45.0,
                    radial_speed: 0.0,
                    lateral_speed: 0.0,
                    heading_offset: 0.0,
                },
            )],
        );
        let dirty = state.pilot_observation(0, None);
        assert!(!dirty.queries_ready && dirty.sites.is_empty());
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let before = SurfaceSortieScenario::observe(&state);
        let survey = state.pilot_observation(0, None);
        assert!(survey.queries_ready && !survey.sites.is_empty());
        assert!(survey.sites.len() <= LANDING_SITE_COUNT as usize);
        assert_eq!(
            before.payload,
            SurfaceSortieScenario::observe(&state).payload
        );
        let site = survey.sites[0];
        for _ in 0..30 {
            SurfaceSortieScenario::step(&mut state, &[], DT);
        }
        let moved = state.pilot_observation(0, Some(site.id));
        assert_eq!(moved.sites.len(), 1);
        assert!(site.position.distance_to(moved.sites[0].position) > 0.1);
        assert!(
            site.local_position
                .distance_to(moved.sites[0].local_position)
                < 0.01
        );
        let point = site.local_position - (site.local_position.normalized() * 0.1);
        let cell = state.world.terrain.planets[&0]
            .field
            .local_to_cell(point)
            .unwrap();
        state
            .world
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle {
                        center: cell,
                        radius: 10,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
        // A survey cannot force the queued edit to commit or update the index.
        assert_eq!(
            state.pilot_observation(0, Some(site.id)).planet.revision,
            site.revision
        );
        SpacewarsScenario::prepare_terrain(&mut state.world, &[]);
        let dirty = state.pilot_observation(0, Some(site.id));
        assert!(!dirty.queries_ready && dirty.sites.is_empty());
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let changed = state.pilot_observation(0, Some(site.id));
        assert!(changed.queries_ready);
        assert!(changed.planet.revision > site.revision);
        assert!(
            changed.sites.is_empty()
                || changed.sites[0]
                    .local_position
                    .distance_to(site.local_position)
                    > 2.0
        );
        assert!(state.terrain_diagnostics().issues.is_empty());
    }
}
