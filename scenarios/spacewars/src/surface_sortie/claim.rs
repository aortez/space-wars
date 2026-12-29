//! Committed planet ownership and the surface-force gate. Flags are visual, surface-local markers.

use super::*;
use surface_forces::SurfaceOpposition;

const FLAG_STAGE_TIME: Duration = Duration::from_secs(3);
const FLAG_INTERACTION_RANGE: f32 = 3.0;
const CLAIM_MAX_SPEED: f32 = 1.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanetClaimPhase {
    #[default]
    Idle,
    Lowering,
    Raising,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanetClaimStatus {
    Aboard,
    Elsewhere,
    NeedSupport,
    NeedBalance,
    NeedSettle,
    ApproachFlag,
    Ready,
    Lowering,
    Raising,
    Contested,
    OpposingSurfaceForces,
    Secured,
}

impl PlanetClaimStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Aboard => "land and disembark to claim",
            Self::Elsewhere => "stand on this planet to claim",
            Self::NeedSupport => "stand on the planet's surface",
            Self::NeedBalance => "recover your balance",
            Self::NeedSettle => "stand still to claim",
            Self::Ready => "hold F / D-pad Up to claim",
            Self::ApproachFlag => "walk to the flag",
            Self::Lowering => "lowering enemy flag; keep holding",
            Self::Raising => "raising your flag; keep holding",
            Self::Contested => "contested; flag progress paused",
            Self::OpposingSurfaceForces => "clear opposing surface forces to claim",
            Self::Secured => "your planet",
        }
    }
}

/// The contact location and normal in the completed terrain body's frame.
/// Never reproject onto an assumed radius: future noncircular ground can use
/// the same attachment contract without adding a rigid body for the flag.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FlagAnchor {
    position: Vec2,
    normal: Vec2,
    footing: Option<engine_terrain::CellCoord>,
    surface_revision: u64,
}

impl FlagAnchor {
    fn world_position(self, frame: motion::SurfaceFrame) -> Vec2 {
        frame.position + self.position.rotate_radians(frame.angle)
    }
}

#[derive(Debug, Clone, Copy)]
struct PlanetFlag {
    player: PlayerId,
    anchor: FlagAnchor,
}

#[derive(Debug, Clone, Copy)]
struct ClaimProgress {
    player: PlayerId,
    phase: PlanetClaimPhase,
    elapsed: Duration,
}

#[derive(Debug, Clone, Copy)]
struct Claimant {
    player: PlayerId,
    planet: Option<usize>,
    status: PlanetClaimStatus,
    anchor: Option<FlagAnchor>,
    claim_held: bool,
}

#[derive(Clone)]
pub(super) struct SurfacePlanetClaim {
    pub planet: usize,
    flag: Option<PlanetFlag>,
    progress: Option<ClaimProgress>,
    statuses: [PlanetClaimStatus; MAX_SPACEWARS_SEATS],
    opposition: [SurfaceOpposition; MAX_SPACEWARS_SEATS],
    captures: u64,
    neutralizations: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PlanetFlagObservation {
    pub player: PlayerId,
    pub position: Vec2,
    pub normal: Vec2,
    pub raised_fraction: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanetClaimObservation {
    pub planet: usize,
    pub owner: Option<PlayerId>,
    pub claimant: Option<PlayerId>,
    pub phase: PlanetClaimPhase,
    pub progress: f32,
    pub stage_required_seconds: f32,
    pub flag_interaction_range: f32,
    pub status: PlanetClaimStatus,
    #[serde(skip_serializing_if = "SurfaceOpposition::is_empty")]
    pub opposition: SurfaceOpposition,
    pub flag: Option<PlanetFlagObservation>,
    pub captures: u64,
    pub neutralizations: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<BaseProject>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<BaseService>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production: Option<TankProduction>,
}

impl SurfacePlanetClaim {
    pub(super) fn new(planet: usize) -> Self {
        Self {
            planet,
            flag: None,
            progress: None,
            statuses: [PlanetClaimStatus::Aboard; MAX_SPACEWARS_SEATS],
            opposition: [SurfaceOpposition::default(); MAX_SPACEWARS_SEATS],
            captures: 0,
            neutralizations: 0,
        }
    }

    pub(super) fn flag_world_position(&self, frame: motion::SurfaceFrame) -> Option<Vec2> {
        self.flag.map(|flag| flag.anchor.world_position(frame))
    }

    pub(super) fn observation(
        &self,
        owner: Option<usize>,
        frame: motion::SurfaceFrame,
        player: usize,
    ) -> PlanetClaimObservation {
        let phase = self.progress.map_or(PlanetClaimPhase::Idle, |p| p.phase);
        let progress = self.progress.map_or(0.0, |p| {
            p.elapsed.as_secs_f32() / FLAG_STAGE_TIME.as_secs_f32()
        });
        PlanetClaimObservation {
            planet: self.planet,
            owner: owner.and_then(PlayerId::from_index),
            claimant: self.progress.map(|p| p.player),
            phase,
            progress,
            stage_required_seconds: FLAG_STAGE_TIME.as_secs_f32(),
            flag_interaction_range: FLAG_INTERACTION_RANGE,
            status: self.statuses[player],
            opposition: self.opposition[player],
            flag: self.flag.map(|flag| PlanetFlagObservation {
                player: flag.player,
                position: flag.anchor.world_position(frame),
                normal: flag.anchor.normal.rotate_radians(frame.angle),
                raised_fraction: match phase {
                    PlanetClaimPhase::Idle => 1.0,
                    PlanetClaimPhase::Lowering => 1.0 - progress,
                    PlanetClaimPhase::Raising => progress,
                },
            }),
            captures: self.captures,
            neutralizations: self.neutralizations,
            base: None,
            service: None,
            production: None,
        }
    }

    fn cancel_progress(&mut self) {
        if self
            .progress
            .take()
            .is_some_and(|p| p.phase == PlanetClaimPhase::Raising)
        {
            self.flag = None;
        }
        // An interrupted lowering restores the still-owned flag to full height.
        // A completed lowering has already removed both the flag and owner.
    }

    #[cfg(test)]
    fn update(
        &mut self,
        owner: &mut Option<usize>,
        frame: motion::SurfaceFrame,
        claimants: &[Claimant],
        opposition: [SurfaceOpposition; SPACEWARS_PLAYER_COUNT],
        dt: Duration,
    ) {
        let mut widened = [SurfaceOpposition::default(); MAX_SPACEWARS_SEATS];
        widened[..SPACEWARS_PLAYER_COUNT].copy_from_slice(&opposition);
        self.update_with_sides(owner, frame, claimants, widened, &SideId::ALL, dt);
    }

    fn update_with_sides(
        &mut self,
        owner: &mut Option<usize>,
        frame: motion::SurfaceFrame,
        claimants: &[Claimant],
        opposition: [SurfaceOpposition; MAX_SPACEWARS_SEATS],
        sides: &[SideId],
        dt: Duration,
    ) {
        let same_side = |a: usize, b: usize| seat_side_in(sides, a) == seat_side_in(sides, b);
        self.opposition = opposition;
        let mut eligible = [None; MAX_SPACEWARS_SEATS];
        let mut count = 0;
        let mut eligible_sides = [None; MAX_SPACEWARS_SEATS];
        let mut side_count = 0;
        for candidate in claimants {
            let status = if candidate.planet.is_some_and(|planet| planet != self.planet) {
                PlanetClaimStatus::Elsewhere
            } else if candidate.status == PlanetClaimStatus::Ready
                && self.flag.is_some_and(|flag| {
                    candidate.anchor.is_some_and(|anchor| {
                        anchor
                            .world_position(frame)
                            .distance_to(flag.anchor.world_position(frame))
                            > FLAG_INTERACTION_RANGE
                    })
                })
            {
                PlanetClaimStatus::ApproachFlag
            } else {
                candidate.status
            };
            let owned_by_side =
                owner.is_some_and(|current| same_side(current, candidate.player.index()));
            self.statuses[candidate.player.index()] = if owned_by_side {
                PlanetClaimStatus::Secured
            } else if status == PlanetClaimStatus::Ready
                && !opposition[candidate.player.index()].is_empty()
            {
                PlanetClaimStatus::OpposingSurfaceForces
            } else {
                status
            };
            if status == PlanetClaimStatus::Ready && candidate.claim_held && !owned_by_side {
                eligible[count] = Some(*candidate);
                count += 1;
                let side = seat_side_in(sides, candidate.player.index());
                if !eligible_sides[..side_count].contains(&Some(side)) {
                    eligible_sides[side_count] = Some(side);
                    side_count += 1;
                }
            }
        }
        // Resolve the complete set first; seat iteration cannot win a capture race.
        if side_count > 1 {
            if self
                .progress
                .is_some_and(|p| !eligible.iter().flatten().any(|c| c.player == p.player))
            {
                self.cancel_progress();
            }
            for candidate in eligible.into_iter().flatten() {
                self.statuses[candidate.player.index()] =
                    if opposition[candidate.player.index()].is_empty() {
                        PlanetClaimStatus::Contested
                    } else {
                        PlanetClaimStatus::OpposingSurfaceForces
                    };
            }
            return;
        }
        if count == 0 {
            self.cancel_progress();
            return;
        }
        let candidate = self
            .progress
            .and_then(|p| {
                eligible
                    .into_iter()
                    .flatten()
                    .find(|c| c.player == p.player)
            })
            .or(eligible[0])
            .expect("at least one eligible claimant");
        if owner.is_some_and(|current| same_side(current, candidate.player.index())) {
            self.cancel_progress();
            return;
        }
        // Opposition only pauses a still-valid attempt by the same claimant.
        // Contact, balance, range and claimant changes retain normal cancellation.
        if self.progress.is_some_and(|p| p.player != candidate.player) {
            self.cancel_progress();
        }
        if !opposition[candidate.player.index()].is_empty() {
            self.statuses[candidate.player.index()] = PlanetClaimStatus::OpposingSurfaceForces;
            return;
        }
        if self.progress.is_none_or(|p| p.player != candidate.player) {
            self.cancel_progress();
            let phase = if owner.is_some() {
                PlanetClaimPhase::Lowering
            } else {
                self.flag = Some(PlanetFlag {
                    player: candidate.player,
                    anchor: candidate
                        .anchor
                        .expect("eligible claimant has real support"),
                });
                PlanetClaimPhase::Raising
            };
            self.progress = Some(ClaimProgress {
                player: candidate.player,
                phase,
                elapsed: Duration::ZERO,
            });
        }
        let progress = self.progress.as_mut().expect("active claim");
        self.statuses[candidate.player.index()] = match progress.phase {
            PlanetClaimPhase::Lowering => PlanetClaimStatus::Lowering,
            PlanetClaimPhase::Raising => PlanetClaimStatus::Raising,
            PlanetClaimPhase::Idle => unreachable!("idle is not an active claim"),
        };
        progress.elapsed = progress.elapsed.saturating_add(dt).min(FLAG_STAGE_TIME);
        if progress.elapsed < FLAG_STAGE_TIME {
            return;
        }
        match progress.phase {
            PlanetClaimPhase::Lowering => {
                *owner = None;
                self.flag = Some(PlanetFlag {
                    player: candidate.player,
                    anchor: candidate
                        .anchor
                        .expect("eligible claimant has real support"),
                });
                self.neutralizations += 1;
                // The old flag is gone. Reserve the new flag at height zero;
                // raising receives no elapsed time from the lowering tick.
                self.progress = Some(ClaimProgress {
                    player: candidate.player,
                    phase: PlanetClaimPhase::Raising,
                    elapsed: Duration::ZERO,
                });
                self.statuses[candidate.player.index()] = PlanetClaimStatus::Raising;
            }
            PlanetClaimPhase::Raising => {
                *owner = Some(candidate.player.index());
                self.captures += 1;
                self.statuses[candidate.player.index()] = PlanetClaimStatus::Secured;
                self.progress = None;
            }
            PlanetClaimPhase::Idle => unreachable!("idle is not an active claim"),
        }
        // Ownership changes and all seat views must agree in this same observation.
        for other in claimants.iter().filter(|c| c.player != candidate.player) {
            let owned_by_side =
                owner.is_some_and(|current| same_side(current, other.player.index()));
            if owned_by_side {
                self.statuses[other.player.index()] = PlanetClaimStatus::Secured;
            } else if self.statuses[other.player.index()] == PlanetClaimStatus::Secured {
                self.statuses[other.player.index()] = other.status;
            }
        }
    }
}

impl SurfaceSortieState {
    pub(super) fn invalidate_flag_footings(&mut self) {
        for claim in &mut self.claims {
            let Some(terrain) = self.world.terrain.planets.get(&claim.planet) else {
                continue;
            };
            let mut lost = claim.flag.is_some_and(|flag| {
                !flag.anchor.footing.is_some_and(|cell| {
                    terrain
                        .field
                        .cell(cell)
                        .is_some_and(|cell| cell.material != engine_terrain::MaterialId::VOID)
                })
            });
            if !lost
                && terrain.geometry.surface() != engine_terrain::TerrainSurface::Blocks
                && let Some(flag) = &mut claim.flag
                && flag.anchor.surface_revision != terrain.field.revision()
            {
                if let Some((position, normal)) = flag.anchor.footing.and_then(|cell| {
                    terrain.geometry.project_source_surface(
                        &terrain.field,
                        cell,
                        flag.anchor.position,
                        flag.anchor.normal,
                    )
                }) {
                    flag.anchor.position = position;
                    flag.anchor.normal = normal;
                    flag.anchor.surface_revision = terrain.field.revision();
                } else {
                    lost = true;
                }
            }
            if lost {
                // The flag footing controls ownership even if a building survives.
                claim.neutralizations +=
                    u64::from(self.world.planets[claim.planet].owner_id.take().is_some());
                claim.flag = None;
                claim.progress = None;
                claim.statuses = [PlanetClaimStatus::NeedSupport; MAX_SPACEWARS_SEATS];
            }
        }
    }

    fn claim_candidate(&self, player: usize, claim_held: bool) -> Claimant {
        let mut candidate = Claimant {
            player: self.pilots[player].owner,
            planet: None,
            status: PlanetClaimStatus::Aboard,
            anchor: None,
            claim_held,
        };
        if self.pilots[player].vitals.is_some_and(|v| !v.alive()) {
            return candidate;
        }
        let Some(snapshot) = self.spaceling_snapshot(player) else {
            return candidate;
        };
        candidate.status = PlanetClaimStatus::NeedSupport;
        let Some((support, planet)) = snapshot.support.and_then(|support| {
            physics::planet_surface_support_index(support.collider)
                .filter(|&index| index < self.world.planets.len())
                .map(|planet| (support, planet))
        }) else {
            return candidate;
        };
        candidate.planet = Some(planet);
        if snapshot.balance != SpacelingBalance::Balanced {
            candidate.status = PlanetClaimStatus::NeedBalance;
            return candidate;
        }
        let offset = support.position - snapshot.motion.position;
        let relative = snapshot.motion.linear_velocity
            + Vec2::new(-offset.y, offset.x) * snapshot.motion.angular_velocity
            - support.velocity;
        if relative.length() > CLAIM_MAX_SPEED {
            candidate.status = PlanetClaimStatus::NeedSettle;
            return candidate;
        }
        // The solver world point predates integration. On an orbiting planet
        // it can already be outside the retained cell in the completed frame.
        let position = support.local_surface.position;
        let normal = support.local_surface.normal;
        let footing = self.world.terrain.planets.get(&planet).and_then(|terrain| {
            terrain
                .geometry
                .contact_cell(&terrain.field, position, normal)
                .filter(|cell| {
                    terrain
                        .field
                        .cell(*cell)
                        .is_some_and(|cell| cell.material != engine_terrain::MaterialId::VOID)
                })
        });
        if self.world.terrain.planets.contains_key(&planet) && footing.is_none() {
            return candidate;
        }
        candidate.anchor = Some(FlagAnchor {
            position,
            normal,
            footing,
            surface_revision: self
                .world
                .terrain
                .planets
                .get(&planet)
                .map_or(0, |t| t.field.revision()),
        });
        candidate.status = PlanetClaimStatus::Ready;
        candidate
    }

    pub(super) fn update_planet_claims(
        &mut self,
        match_dt: Duration,
        claim_held: [bool; MAX_SPACEWARS_SEATS],
    ) {
        if self.claims.is_empty() {
            return;
        }
        // A terminal loss can free the last place for a defender on this
        // very step. Keep work on the match clock and claims on physics time.
        self.prune_ground_forces();
        self.advance_tank_assemblies(match_dt);
        let dt = Duration::from_secs_f32(match_dt.as_secs_f32());
        // The same completed-step snapshot gates starting, advancing, and
        // committing every planet's claim. No actor mutation occurs in this loop.
        self.update_surface_forces(dt);
        // Sample each pilot once from the completed step, not once per planet.
        let candidates: [_; MAX_SPACEWARS_SEATS] = std::array::from_fn(|player| {
            if player < self.player_count() {
                self.claim_candidate(player, claim_held[player])
            } else {
                Claimant {
                    player: PlayerId::from_index(player).expect("bounded player seat"),
                    planet: None,
                    status: PlanetClaimStatus::Aboard,
                    anchor: None,
                    claim_held: false,
                }
            }
        });
        let count = self.player_count();
        for claim in &mut self.claims {
            let frame = motion::SurfaceFrame::read(&self.world.physics, claim.planet);
            claim.update_with_sides(
                &mut self.world.planets[claim.planet].owner_id,
                frame,
                &candidates[..count],
                std::array::from_fn(|player| {
                    self.surface_forces.opposition_in(
                        claim.planet,
                        PlayerId::from_index(player).expect("bounded player seat"),
                        &self.world.sides,
                    )
                }),
                &self.world.sides,
                dt,
            );
        }
    }

    pub(super) fn local_flag_position(&self, planet: usize) -> Option<Vec2> {
        Some(self.claims.get(planet)?.flag?.anchor.position)
    }

    pub(super) fn claim_observation(
        &self,
        planet: usize,
        player: usize,
    ) -> Option<PlanetClaimObservation> {
        if player >= MAX_SPACEWARS_SEATS {
            return None;
        }
        let claim = self.claims.get(planet)?;
        let mut observation = claim.observation(
            self.world.planets[planet].owner_id,
            motion::SurfaceFrame::read(&self.world.physics, planet),
            player,
        );
        observation.base = self.base_project(planet);
        observation.service = observation.base.and_then(|p| self.base_service(p, player));
        observation.production = self.tank_production(planet);
        Some(observation)
    }

    /// A rising flag has no authority. During lowering the old owner
    /// retains the planet until the lowering stage actually finishes.
    pub(super) fn committed_owner(&self, planet: usize) -> Option<PlayerId> {
        let claim = self.claims.get(planet)?;
        let owner = PlayerId::from_index(self.world.planets[planet].owner_id?)?;
        (claim.captures > 0 && claim.flag?.player == owner).then_some(owner)
    }

    pub(super) fn enable_planet_claims(&mut self) {
        self.surface_forces = Default::default();
        self.claims = (0..self.world.planets.len())
            .map(SurfacePlanetClaim::new)
            .collect();
        for pilot in &mut self.pilots {
            pilot.travel_enabled = true;
        }
    }
}

/// Controlled initial conditions for the prospective parked-ship route trial.
/// Only setup installs an opposing flag; capture and boarding then use ordinary
/// physics and actions. The second parked ship blocks the long walk around.
impl SurfaceSortieScenario {
    /// Two physical destinations for a mission-choice experiment. The initial
    /// opposing flag is anchored in retained material; subsequent travel,
    /// destruction, claim and boarding all use the ordinary shared simulation.
    pub fn init_capture_destination_trial(
        seed: u64,
        player: usize,
        mirror: bool,
        flag_bearing: f32,
    ) -> SurfaceSortieState {
        assert!(player < 2 && flag_bearing.is_finite());
        let mut state = Self::init_material_travel_surface_trial(
            seed,
            mirror,
            0.0,
            engine_terrain::TerrainSurface::Interpolated,
        );
        Self::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let planet = 1 - player;
        let enemy = PlayerId::from_index(1 - player).unwrap();
        Self::place_capture_trial_flag(&mut state, planet, enemy, flag_bearing);
        state
    }

    /// Compare enemy-versus-neutral value with an existing physical foothold.
    /// Flags are initial conditions; subsequent choices, movement, capture and
    /// boarding use the ordinary mission sensors, controller and physics.
    pub fn init_capture_destination_match_trial(
        seed: u64,
        player: usize,
        mirror: bool,
        flag_bearing: f32,
        owned_foothold: bool,
        time_limit: Option<Duration>,
    ) -> SurfaceSortieState {
        assert!(player < 2 && flag_bearing.is_finite());
        let mut state = Self::init_material_travel_fixture(
            seed,
            mirror,
            0.0,
            engine_terrain::TerrainSurface::Interpolated,
            owned_foothold,
        );
        state.enable_match_rules();
        state.set_match_time_limit(time_limit);
        Self::step(&mut state, &[], Duration::from_nanos(16_666_667));
        Self::place_capture_trial_flag(
            &mut state,
            1 - player,
            PlayerId::from_index(1 - player).unwrap(),
            flag_bearing,
        );
        if owned_foothold {
            Self::place_capture_trial_flag(
                &mut state,
                2,
                PlayerId::from_index(player).unwrap(),
                0.0,
            );
        }
        state
    }

    pub(super) fn place_capture_trial_flag(
        state: &mut SurfaceSortieState,
        planet: usize,
        owner: PlayerId,
        flag_bearing: f32,
    ) {
        let frame = motion::SurfaceFrame::read(&state.world.physics, planet);
        let up = Vec2::Y.rotate_radians(flag_bearing);
        let radius = state.world.planets[planet].radius * BODY_BOUNDS_RADIUS_SCALE;
        let hit = state
            .world
            .physics
            .material_ground_ray(
                planet,
                frame.position + up * (radius + 20.0),
                -up,
                radius + 20.0,
            )
            .expect("initial flag stands on retained material");
        let position = (hit.point - frame.position).rotate_radians(-frame.angle);
        let normal = hit.normal.rotate_radians(-frame.angle);
        let terrain = &state.world.terrain.planets[&planet];
        let footing = terrain
            .geometry
            .contact_cell(&terrain.field, position, normal)
            .expect("initial flag has material footing");
        state.world.planets[planet].owner_id = Some(owner.index());
        state.claims[planet].flag = Some(PlanetFlag {
            player: owner,
            anchor: FlagAnchor {
                position,
                normal,
                footing: Some(footing),
                surface_revision: terrain.field.revision(),
            },
        });
    }

    pub fn init_material_flag_crossing_trial(seed: u64, player: usize) -> SurfaceSortieState {
        assert!(player < 2);
        let mut state =
            Self::init_material_surface(seed, 2, engine_terrain::TerrainSurface::Interpolated);
        state.enable_jetpacks();
        Self::finish_flag_crossing_trial(state, player)
    }

    /// Controlled orbital initial conditions; all later movement, crossing,
    /// capture and boarding use the ordinary shared world and controls.
    pub fn init_material_moving_crossing_trial(
        seed: u64,
        player: usize,
        radius: f32,
        spin: f32,
        orbit: f32,
    ) -> SurfaceSortieState {
        assert!(player < 2 && (30.0..=128.0).contains(&radius));
        assert!(spin.is_finite() && orbit.is_finite());
        let mut world = Self::init(SurfaceMotionPreset::Orbit, seed).world;
        let planet = &mut world.planets[0];
        planet.radius = radius;
        planet.mass = surface_mass(radius);
        planet.wrapper_omega = spin;
        planet.orbit_omega = orbit;
        world.sun.as_mut().unwrap().mass =
            orbit.powi(2) * planet.orbit_radius.powi(3) / (60.0 * GRAVITY);
        let state = Self::on_surface(world, SurfaceMotionPreset::Orbit, 0, Vec2::Y, None);
        let mut state =
            Self::material_surface_on(state, 2, engine_terrain::TerrainSurface::Interpolated);
        state.enable_jetpacks();
        Self::finish_flag_crossing_trial(state, player)
    }

    fn finish_flag_crossing_trial(
        mut state: SurfaceSortieState,
        player: usize,
    ) -> SurfaceSortieState {
        for _ in 0..120 {
            Self::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let plan = state
            .crossing_plan(player, jetpack::CrossingDirection::Left)
            .expect("initial crossing corridor");
        let map = state
            .survey_ground_with_gravity(
                player,
                plan.planet,
                0..ground_navigation::GROUND_SAMPLES as u16,
                false,
                18.2,
            )
            .unwrap();
        let node = map
            .nodes
            .iter()
            .min_by(|a, b| {
                a.position
                    .distance_to(plan.destination)
                    .total_cmp(&b.position.distance_to(plan.destination))
            })
            .unwrap();
        let terrain = state.world.terrain.planets.get(&plan.planet).unwrap();
        let footing = terrain
            .geometry
            .contact_cell(&terrain.field, node.position, node.normal)
            .expect("retained initial flag footing");
        let enemy = PlayerId::from_index(1 - player).unwrap();
        state.world.planets[plan.planet].owner_id = Some(enemy.index());
        state.claims[plan.planet].flag = Some(PlanetFlag {
            player: enemy,
            anchor: FlagAnchor {
                position: node.position,
                normal: node.normal,
                footing: Some(footing),
                surface_revision: plan.revision,
            },
        });
        state
    }
}

#[cfg(test)]
mod tests;
