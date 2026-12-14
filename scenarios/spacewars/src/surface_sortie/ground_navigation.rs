//! Bounded measurements of surviving outer ground and spaceling clearance.
//! The AI chooses routes. Sensors never edit material or advance physics.
use super::*;
use rayon::prelude::*;
use std::sync::OnceLock;

mod routes;
mod survey_job;
pub use routes::{GroundRoundTrip, GroundRoundTripJob, GroundRoutes, GroundTripWork};
pub(crate) use survey_job::GroundNodeWindowJob;
pub use survey_job::ReusedGroundWork;
pub(super) use survey_job::{GroundMeasurements, GroundSurveyJob};
pub(crate) use survey_job::{WalkCorridorBounds, WalkCorridorJob, WalkCorridorResult};

pub const GROUND_SAMPLES: usize = 512;
pub const GROUND_NEIGHBOR_SPAN: usize = 6;
pub const GROUND_REFRESH_TICKS: u64 = 30;
pub const HATCH_APPROACH_RANGE: f32 = BOARDING_RANGE - 0.2;

/// Staggered phase offset within [`GROUND_REFRESH_TICKS`] so up to four seats
/// never refresh ground maps, flag routes, or relocation previews on the same
/// tick. Seats 0 and 1 retain their original 0 and 15 tick offsets.
pub fn ground_refresh_offset(player: usize) -> u64 {
    match player {
        0 => 0,
        1 => 15,
        2 => 6,
        3 => 21,
        other => (other as u64 * 15) % GROUND_REFRESH_TICKS,
    }
}

/// Threads that ground surveys share, once the host has given them any. A
/// survey's map is the same on any number of threads: each bearing's footing
/// and each footing's paths are measured on their own, and gathered in order.
static SURVEY_THREADS: OnceLock<rayon::ThreadPool> = OnceLock::new();

/// Lets ground surveys spread their measurements over `threads` threads of
/// their own from now on. Fewer than two leaves surveys on the caller's
/// thread, as they are by default. Only the first call that starts threads
/// takes effect.
pub fn use_survey_threads(threads: usize) -> Result<(), rayon::ThreadPoolBuildError> {
    if threads < 2 || SURVEY_THREADS.get().is_some() {
        return Ok(());
    }
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|index| format!("ground-survey-{index}"))
        .build()?;
    let _ = SURVEY_THREADS.set(pool);
    Ok(())
}

/// Measures `items` in order, each by `measure`, which adds what it finds to
/// the list it is given. On `threads`, runs of items are measured at once and
/// their lists joined in order, so the list is the same either way.
fn measured_in_order<T: Sync, R: Send>(
    threads: Option<&rayon::ThreadPool>,
    items: &[T],
    measure: impl Fn(&T, &mut Vec<R>) + Sync,
) -> Vec<R> {
    let run = |items: &[T]| {
        let mut found = Vec::new();
        for item in items {
            measure(item, &mut found);
        }
        found
    };
    match threads {
        Some(threads) => threads
            .install(|| items.par_chunks(16).map(run).collect::<Vec<_>>())
            .into_iter()
            .flatten()
            .collect(),
        None => run(items),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GroundNode {
    pub id: u16,
    pub position: Vec2,
    pub normal: Vec2,
}
impl GroundNode {
    fn supports_route_start(&self, start: Vec2) -> bool {
        self.position.distance_to(start) < 3.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundEdgeKind {
    Walk,
    Jump,
    /// Added only to the AI's route graph from a measured flight corridor.
    Jetpack,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GroundEdge {
    pub from: u16,
    pub to: u16,
    pub kind: GroundEdgeKind,
    pub length: f32,
}
/// Positions and normals are in the retained planet body's local frame.
/// This profile samples its outer contour, not caves or arbitrary mining routes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroundMap {
    pub version: u32,
    pub actor: PlayerId,
    pub planet: usize,
    pub revision: u64,
    pub tick: u64,
    pub nodes: Vec<GroundNode>,
    pub edges: Vec<GroundEdge>,
    pub rejected: Vec<GroundRejectedNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundNodeRejection {
    NoRetainedFloor,
    SteepFloor,
    CapsuleObstructed,
    ReplacementObstructed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct GroundRejectedNode {
    pub id: u16,
    pub reason: GroundNodeRejection,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundRouteFailure {
    NoStartFooting,
    NoDestinationFooting,
    Disconnected,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroundRouteDiagnostics {
    pub failure: Option<GroundRouteFailure>,
    /// A measured advance toward a destination beyond the current connections.
    pub partial: bool,
    pub start_node: Option<u16>,
    pub start_distance: Option<f32>,
    pub destination_nodes: usize,
    pub nearest_destination_distance: Option<f32>,
    pub reachable_nodes: usize,
    pub closest_reachable_distance: Option<f32>,
    pub length: f32,
    pub jumps: usize,
    pub flights: usize,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroundRoute {
    pub path: Vec<u16>,
    pub diagnostics: GroundRouteDiagnostics,
}

pub(super) fn standing_height() -> f32 {
    let spec = SurfaceSortieState::spec();
    spec.half_segment + (spec.radius + 0.04) / spec.min_support_alignment + 0.08
}

impl GroundMap {
    fn nearest_node(&self, point: Vec2) -> Option<&GroundNode> {
        self.nodes.iter().min_by(|a, b| {
            a.position
                .distance_to(point)
                .total_cmp(&b.position.distance_to(point))
        })
    }

    pub(super) fn take_contents(&mut self) -> Self {
        Self {
            version: self.version,
            actor: self.actor,
            planet: self.planet,
            revision: self.revision,
            tick: self.tick,
            nodes: std::mem::take(&mut self.nodes),
            edges: std::mem::take(&mut self.edges),
            rejected: std::mem::take(&mut self.rejected),
        }
    }
    /// Join matching surveyed endpoints. The caller must supply a physically
    /// measured corridor; this graph operation performs no world query or move.
    pub fn connect_jetpack(&mut self, start: Vec2, destination: Vec2) -> Option<(u16, u16)> {
        let nearest = |point: Vec2| {
            self.nodes
                .iter()
                .filter(|n| n.position.distance_to(point) < 1.4)
                .min_by(|a, b| {
                    a.position
                        .distance_to(point)
                        .total_cmp(&b.position.distance_to(point))
                })
                .map(|n| n.id)
        };
        let (from, to) = (nearest(start)?, nearest(destination)?);
        if from == to || self.edges.iter().any(|e| e.from == from && e.to == to) {
            return None;
        }
        self.edges.push(GroundEdge {
            from,
            to,
            kind: GroundEdgeKind::Jetpack,
            length: start.distance_to(destination),
        });
        Some((from, to))
    }

    /// Build reusable lookup for multiple routes on this immutable survey.
    pub fn routes(&self) -> GroundRoutes<'_> {
        GroundRoutes::new(self)
    }

    /// Bounded shortest measured route. Absence is evidence about this survey,
    /// not proof that a human cannot traverse the physical terrain.
    pub fn route(&self, start: Vec2, target: Vec2, range: f32) -> GroundRoute {
        self.routes().route(start, target, range)
    }

    /// Boarding measures the supported actor's center against the hatch.
    pub fn route_to_hatch(&self, start: Vec2, target: Vec2) -> GroundRoute {
        self.routes().route_to_hatch(start, target)
    }

    /// Route using the standing-center envelope for the target region.
    pub fn route_to_actor_target(&self, start: Vec2, target: Vec2, range: f32) -> GroundRoute {
        self.routes().route_to_actor_target(start, target, range)
    }

    /// A partial route never establishes arrival or authorizes an unmeasured edge.
    pub fn route_toward_actor_target(&self, start: Vec2, target: Vec2, range: f32) -> GroundRoute {
        self.routes()
            .route_toward_actor_target(start, target, range)
    }

    /// Filter a measured route against the proposed ship's real hull and feet.
    pub(super) fn avoiding(&self, gravity: f32, clear: impl Fn(Vec2) -> bool) -> Self {
        self.avoiding_with_start(gravity, None, clear)
    }

    /// Keep node-based rejection diagnostics, but only filter edges if this
    /// start can use them. The incomplete graph never escapes this query.
    pub(super) fn route_to_hatch_avoiding(
        &self,
        start: Vec2,
        target: Vec2,
        gravity: f32,
        clear: impl Fn(Vec2) -> bool,
    ) -> GroundRoute {
        self.avoiding_with_start(gravity, Some(start), clear)
            .route_to_hatch(start, target)
    }

    fn avoiding_with_start(
        &self,
        gravity: f32,
        start: Option<Vec2>,
        clear: impl Fn(Vec2) -> bool,
    ) -> Self {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("ground_avoiding");
        let mut map = self.clone();
        #[cfg(feature = "sensor-profile")]
        let _nodes_profile = super::sensor_profile::Scope::new("ground_avoiding_nodes");
        map.nodes.retain(|node| {
            let ok = clear(node.position + node.position.normalized() * standing_height());
            if !ok {
                map.rejected.push(GroundRejectedNode {
                    id: node.id,
                    reason: GroundNodeRejection::ReplacementObstructed,
                });
            }
            ok
        });
        #[cfg(feature = "sensor-profile")]
        drop(_nodes_profile);
        if start.is_some_and(|start| {
            !map.nearest_node(start)
                .is_some_and(|node| node.supports_route_start(start))
        }) {
            map.edges.clear();
            return map;
        }
        #[cfg(feature = "sensor-profile")]
        let _edges_profile = super::sensor_profile::Scope::new("ground_avoiding_edges");
        #[cfg(feature = "sensor-profile")]
        let edge_samples = super::sensor_profile::Counter::new("ground_avoiding_edge_samples");
        let mut nodes = [None; GROUND_SAMPLES];
        for node in &map.nodes {
            nodes[usize::from(node.id)] = Some(*node);
        }
        let jump_height = SurfaceSortieState::spec().jump_speed.powi(2) / (2.0 * gravity.max(1.0));
        map.edges.retain(|edge| {
            let (Some(a), Some(b)) = (nodes[usize::from(edge.from)], nodes[usize::from(edge.to)])
            else {
                return false;
            };
            (0..=8).all(|sample| {
                #[cfg(feature = "sensor-profile")]
                edge_samples.add(1);
                let t = sample as f32 / 8.0;
                let foot = a.position + (b.position - a.position) * t;
                clear(
                    foot + foot.normalized()
                        * (standing_height()
                            + if edge.kind == GroundEdgeKind::Jump {
                                4.0 * t * (1.0 - t) * jump_height * 0.85
                            } else {
                                0.0
                            }),
                )
            })
        });
        map
    }
}

impl SurfaceSortieState {
    pub fn ground_navigation_map(&self, player: usize) -> Option<GroundMap> {
        if !(self.world.tick + ground_refresh_offset(player)).is_multiple_of(GROUND_REFRESH_TICKS)
            || self.location(player) != PilotLocation::OnFoot
            || self.world.physics.material_queries_dirty
        {
            return None;
        }
        self.survey_ground(
            player,
            self.motion_planet_index(player),
            0..GROUND_SAMPLES as u16,
            false,
        )
    }

    /// Local rebuild previews use the same measurements at a bounded subset of
    /// bearings. The old pod is absent only in the proposed replacement world.
    pub(super) fn survey_ground(
        &self,
        player: usize,
        planet: usize,
        bearings: impl Iterator<Item = u16>,
        replacing: bool,
    ) -> Option<GroundMap> {
        self.survey_ground_with_gravity(
            player,
            planet,
            bearings,
            replacing,
            self.pilots[player].gravity.length(),
        )
    }

    pub(super) fn survey_ground_with_gravity(
        &self,
        player: usize,
        planet: usize,
        bearings: impl Iterator<Item = u16>,
        replacing: bool,
        gravity: f32,
    ) -> Option<GroundMap> {
        self.survey_ground_on(
            SURVEY_THREADS.get(),
            player,
            planet,
            bearings,
            replacing,
            gravity,
        )
    }

    fn survey_ground_on(
        &self,
        threads: Option<&rayon::ThreadPool>,
        player: usize,
        planet: usize,
        bearings: impl Iterator<Item = u16>,
        replacing: bool,
        gravity: f32,
    ) -> Option<GroundMap> {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("survey_ground_with_gravity");
        if self.world.physics.material_queries_dirty {
            return None;
        }
        let terrain = self.world.terrain.planets.get(&planet)?;
        // The survey's measurements read only the physics world, which its
        // threads share.
        let physics = &self.world.physics;
        let frame = motion::SurfaceFrame::read(physics, planet);
        let spec = Self::spec();
        // On a staircase the support normal and gravity-relative capsule axis
        // differ. Reserve the capsule's full projected foot radius on slopes.
        let standing_height = standing_height();
        let radius = self.world.planets[planet].radius;
        let world_point = |point: Vec2| frame.position + point.rotate_radians(frame.angle);
        let mut excluded = vec![pilot_physics_id(self.pilots[player].owner)];
        if replacing {
            excluded.push(physics.surface_vehicle_entity(self.pilots[player].vehicle.0));
        }
        let capsule_clear = physics.world.capsule_clearance_test_excluding(
            spec.half_segment,
            spec.radius + 0.02,
            spec.collision_groups,
            excluded.clone(),
        );
        // A path's samples are tested as a run, which answers as testing each
        // in turn would, mostly with one query for all nine.
        let capsule_run_clear = physics.world.capsule_run_clearance_test_excluding(
            spec.half_segment,
            spec.radius + 0.02,
            spec.collision_groups,
            excluded,
        );
        let placement = |point: Vec2| {
            let up = point.normalized();
            (
                world_point(point),
                rotation_for_direction(up.rotate_radians(frame.angle)),
            )
        };
        let clear = |point: Vec2| {
            let (position, angle) = placement(point);
            capsule_clear(position, angle)
        };
        #[cfg(feature = "sensor-profile")]
        let _nodes_profile = super::sensor_profile::Scope::new("ground_nodes");
        let bearings: Vec<u16> = bearings.collect();
        let footings = measured_in_order(threads, &bearings, |&id, footings| {
            let up =
                Vec2::Y.rotate_radians(id as f32 * std::f32::consts::TAU / GROUND_SAMPLES as f32);
            let world_up = up.rotate_radians(frame.angle);
            let Some(hit) = physics.material_ground_ray(
                planet,
                frame.position + world_up * (radius + 8.0),
                -world_up,
                radius + 8.0,
            ) else {
                footings.push(Err(GroundRejectedNode {
                    id,
                    reason: GroundNodeRejection::NoRetainedFloor,
                }));
                return;
            };
            if hit.normal.dot(world_up) < spec.min_support_alignment {
                footings.push(Err(GroundRejectedNode {
                    id,
                    reason: GroundNodeRejection::SteepFloor,
                }));
                return;
            }
            let position = (hit.point - frame.position).rotate_radians(-frame.angle);
            if !clear(position + up * standing_height) {
                footings.push(Err(GroundRejectedNode {
                    id,
                    reason: GroundNodeRejection::CapsuleObstructed,
                }));
                return;
            }
            footings.push(Ok(GroundNode {
                id,
                position,
                normal: hit.normal.rotate_radians(-frame.angle),
            }));
        });
        let mut nodes = Vec::new();
        let mut rejected = Vec::new();
        for footing in footings {
            match footing {
                Ok(node) => nodes.push(node),
                Err(rejection) => rejected.push(rejection),
            }
        }
        #[cfg(feature = "sensor-profile")]
        drop(_nodes_profile);
        #[cfg(feature = "sensor-profile")]
        let _edges_profile = super::sensor_profile::Scope::new("ground_edges");
        #[cfg(feature = "sensor-profile")]
        let candidate_pairs = super::sensor_profile::Counter::new("ground_edge_candidate_pairs");
        #[cfg(feature = "sensor-profile")]
        let walk_paths = super::sensor_profile::Counter::new("ground_edge_walk_paths");
        #[cfg(feature = "sensor-profile")]
        let jump_paths = super::sensor_profile::Counter::new("ground_edge_jump_paths");
        #[cfg(feature = "sensor-profile")]
        let capsule_samples = super::sensor_profile::Counter::new("ground_edge_capsule_samples");
        #[cfg(feature = "sensor-profile")]
        let floor_samples = super::sensor_profile::Counter::new("ground_edge_floor_samples");
        let gravity = gravity.max(1.0);
        let jump_height = spec.jump_speed.powi(2) / (2.0 * gravity);
        let mut nodes_by_id = [None; GROUND_SAMPLES];
        for node in &nodes {
            nodes_by_id[usize::from(node.id)] = Some(node);
        }
        let edges = measured_in_order(threads, &nodes, |a, edges| {
            for direction in [-1_i32, 1] {
                for span in 1..=GROUND_NEIGHBOR_SPAN {
                    let id = (i32::from(a.id) + direction * span as i32)
                        .rem_euclid(GROUND_SAMPLES as i32) as u16;
                    let Some(b) = nodes_by_id[usize::from(id)] else {
                        continue;
                    };
                    #[cfg(feature = "sensor-profile")]
                    candidate_pairs.add(1);
                    let offset = b.position - a.position;
                    let length = offset.length();
                    let up = (a.position + b.position).normalized();
                    let rise = offset.dot(up);
                    if rise > jump_height * 0.75 || rise < -2.5 {
                        continue;
                    }
                    let path_clear = |jump: bool| {
                        #[cfg(feature = "sensor-profile")]
                        {
                            if jump {
                                jump_paths.add(1);
                            } else {
                                walk_paths.add(1);
                            }
                            capsule_samples.add(9);
                        }
                        let samples: [_; 9] = std::array::from_fn(|sample| {
                            let t = sample as f32 / 8.0;
                            let foot = a.position + offset * t;
                            placement(
                                foot + foot.normalized()
                                    * (standing_height
                                        + if jump {
                                            4.0 * t * (1.0 - t) * jump_height * 0.85
                                        } else {
                                            0.0
                                        }),
                            )
                        });
                        capsule_run_clear(&samples)
                    };
                    let continuous_floor = || {
                        (1..4).all(|sample| {
                            #[cfg(feature = "sensor-profile")]
                            floor_samples.add(1);
                            let point = a.position + offset * (sample as f32 / 4.0);
                            let up = point.normalized().rotate_radians(frame.angle);
                            physics
                                .material_ground_ray(
                                    planet,
                                    world_point(point) + up * 0.4,
                                    -up,
                                    0.75,
                                )
                                .is_some_and(|hit| hit.normal.dot(up) >= spec.min_support_alignment)
                        })
                    };
                    let walk =
                        rise.abs() < 0.3 && span == 1 && path_clear(false) && continuous_floor();
                    let kind = if walk {
                        GroundEdgeKind::Walk
                    } else if length <= spec.walk_speed * (2.0 * spec.jump_speed / gravity) * 0.9
                        && path_clear(true)
                    {
                        GroundEdgeKind::Jump
                    } else {
                        continue;
                    };
                    edges.push(GroundEdge {
                        from: a.id,
                        to: b.id,
                        kind,
                        length,
                    });
                    // Walk to the next footing before considering a jump.
                    // Testing every longer shortcut along clear floor multiplies
                    // capsule queries without adding a necessary connection.
                    if walk {
                        break;
                    }
                }
            }
        });
        Some(GroundMap {
            version: 1,
            actor: self.pilots[player].owner,
            planet,
            revision: terrain.field.revision(),
            tick: self.world.tick,
            nodes,
            edges,
            rejected,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::impact::RecoveryDisruption;
    use super::*;

    #[test]
    fn ground_map_measures_retained_material_without_writing_or_flushing_queries() {
        let mut state = SurfaceSortieScenario::init_material(42, 1);
        let dt = Duration::from_nanos(16_666_667);
        assert!(
            state.ground_navigation_map(0).is_none(),
            "no survey while aboard"
        );
        for _ in 0..120 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceSortieAction {
                interact_held: true,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        for _ in 0..59 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        assert_eq!(state.location(0), PilotLocation::OnFoot);
        let before = state.observation(0);
        let bodies = state.world.physics.world.body_count();
        let map = state.ground_navigation_map(0).unwrap();
        assert_eq!(state.ground_navigation_map(0), Some(map.clone()));
        assert_eq!(state.observation(0), before);
        assert_eq!(state.world.physics.world.body_count(), bodies);
        assert_eq!(map.tick, state.world.tick);
        assert_eq!(map.actor, PlayerId::PLAYER_1);
        assert!(!map.nodes.is_empty() && map.nodes.len() <= GROUND_SAMPLES);
        assert!(
            !map.edges.is_empty() && map.edges.len() <= GROUND_SAMPLES * GROUND_NEIGHBOR_SPAN * 2
        );
        let frame = motion::SurfaceFrame::read(&state.world.physics, map.planet);
        for node in &map.nodes {
            let point = frame.position + node.position.rotate_radians(frame.angle);
            // A normal ray through an exact staircase vertex may graze its
            // neighbor. Probe inward along the sample bearing at that corner.
            let normal = node.position.normalized().rotate_radians(frame.angle);
            let hit = state
                .world
                .physics
                .material_ground_ray(map.planet, point + normal * 0.1, -normal, 0.2)
                .unwrap_or_else(|| panic!("waypoint {}: {point:?}, normal {normal:?}", node.id));
            assert!(hit.point.distance_to(point) < 0.01);
        }
        for edge in &map.edges {
            assert!(map.nodes.iter().any(|n| n.id == edge.from));
            assert!(map.nodes.iter().any(|n| n.id == edge.to));
        }
        state.world.physics.material_queries_dirty = true;
        assert!(state.ground_navigation_map(0).is_none());
        assert!(
            state.world.physics.material_queries_dirty,
            "observation must not flush"
        );
        SurfaceSortieScenario::step(&mut state, &[], dt);
        assert!(
            state.ground_navigation_map(0).is_none(),
            "surveys have a bounded cadence"
        );
        assert!(state.queue_recovery_disruption(
            0,
            RecoveryDisruption::GroundRouteNode {
                node: map.nodes[0].id,
                radius: 1,
            }
        ));
        for _ in 0..29 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        let after = state.ground_navigation_map(0).unwrap();
        assert!(after.revision > map.revision);
        assert_ne!(after.nodes, map.nodes);
    }

    #[test]
    fn surveys_on_threads_make_the_same_maps() {
        let threads = rayon::ThreadPoolBuilder::new()
            .num_threads(3)
            .build()
            .unwrap();
        let mut state = SurfaceSortieScenario::init_material(42, 1);
        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..120 {
            SurfaceSortieScenario::step(&mut state, &[], dt);
        }
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceSortieAction {
                interact_held: true,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1)],
            dt,
        );
        // Every bearing, and a window across bearing 0 as a rebuild preview takes.
        let windows: [fn() -> Vec<u16>; 2] = [
            || (0..GROUND_SAMPLES as u16).collect(),
            || {
                (-56..=56)
                    .map(|offset: i32| offset.rem_euclid(GROUND_SAMPLES as i32) as u16)
                    .collect()
            },
        ];
        let (mut nodes, mut rejected, mut walks, mut jumps) = (0, 0, 0, 0);
        for _ in 0..4 {
            for _ in 0..15 {
                SurfaceSortieScenario::step(&mut state, &[], dt);
            }
            assert_eq!(state.location(0), PilotLocation::OnFoot);
            let planet = state.motion_planet_index(0);
            for (replacing, gravity) in [
                (false, engine_rapier::SURFACE_GRAVITY),
                (true, engine_rapier::SURFACE_GRAVITY),
                (false, 4.0),
            ] {
                for bearings in windows {
                    let survey = |threads| {
                        state
                            .survey_ground_on(
                                threads,
                                0,
                                planet,
                                bearings().into_iter(),
                                replacing,
                                gravity,
                            )
                            .unwrap()
                    };
                    let one = survey(None);
                    assert_eq!(survey(Some(&threads)), one);
                    nodes += one.nodes.len();
                    rejected += one.rejected.len();
                    for edge in &one.edges {
                        match edge.kind {
                            GroundEdgeKind::Walk => walks += 1,
                            GroundEdgeKind::Jump => jumps += 1,
                            _ => {}
                        }
                    }
                }
            }
        }
        assert!(nodes > 0 && rejected > 0 && walks > 0 && jumps > 0);
    }
}
