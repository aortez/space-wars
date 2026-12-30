//! A seeded Platforms visit with the ordinary duck actuator and Clock renderer.
use super::*;
use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState};
use engine_common::{
    ClockDuckCoursePattern, ClockEventKind, ClockEventProfile, RenderFrame, Scenario,
};
use engine_rapier::navigation::NavigationGoal;
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{CreatureContext, CreatureObservation},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckCase {
    pub seed: u64,
    pub pattern: ClockDuckCoursePattern,
    pub entrance_right: bool,
    pub clock_second: u32,
    pub width: u16,
    pub height: u16,
}

impl DuckCase {
    pub fn seeded(seed: u64) -> Self {
        let mut rng = StdRng::seed_from_u64(seed);
        let patterns = [
            ClockDuckCoursePattern::Platforms,
            ClockDuckCoursePattern::Terraces,
            ClockDuckCoursePattern::TwoJump,
            ClockDuckCoursePattern::Shortcut,
            ClockDuckCoursePattern::Parkour,
        ];
        Self {
            seed,
            pattern: patterns[rng.random_range(0..patterns.len())],
            entrance_right: rng.random_bool(0.5),
            clock_second: rng.random_range(0..86400),
            width: 800,
            height: 480,
        }
    }
}

pub use engine_common::brain_controls::CreatureControls as DuckControls;

/// A visit times out on this tick unless the duck has exited or fallen.
pub const VISIT_TICKS: u64 = DUCK_TICKS - RESET_TICKS;

/// A crossing starts and ends within this many radii of the course's edges.
const WALL_ZONE_RADII: f32 = 3.3;

/// The crossings that open a brain's exit: to the far wall and back.
const LAP_CROSSINGS: u32 = 2;

/// The crossings a visit counts: the lap, then the crossing to the exit at the
/// far end.
const COUNTED_CROSSINGS: u32 = LAP_CROSSINGS + 1;

/// What a visit's score counts. Crossings run from the wall zone touched last
/// to the opposite one; the duck enters from the entrance, which counts as
/// touched. Crossings, gaps and progress stop at the third crossing, so another
/// lap before leaving earns nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckProgress {
    pub tick: u64,
    /// Completed wall-to-wall crossings, at most three.
    pub crossings: u32,
    /// The furthest point of the crossing under way, in thousandths of the
    /// distance between the wall zones.
    pub crossing_milli: u32,
    /// Gaps cleared across the counted crossings. A landing on a course surface
    /// or reaching the opposite wall clears the gaps ahead of the furthest
    /// surface reached on this crossing.
    pub cleared: u32,
    /// Gaps cleared on the crossing under way. Resets to zero when a crossing
    /// finishes, and stays zero once three crossings are done.
    pub crossing_cleared: u32,
    /// The crossing under way has brought the duck's front to the edge of the
    /// gap ahead.
    pub gap_reached: bool,
    pub landings: u32,
    pub outcome: Option<ClockDuckOutcome>,
    /// True for 2D portal courses whose `crossings` counts waypoints and whose
    /// `crossing_milli` tracks monotonic geodesic distance along the 2D graph.
    #[serde(default)]
    pub portal_course: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DuckTickSample {
    /// Duck body center in world (screen) coordinates.
    pub position: Vec2,
    /// Duck linear velocity in world (screen) coordinates.
    pub velocity: Vec2,
    /// Active navigation goal in world (screen) coordinates.
    pub goal: Vec2,
    /// Duck body radius in world units.
    pub radius: f32,
    /// True when supported by a surface and not hanging from a ledge.
    pub grounded: bool,
    /// True when hanging from a ledge.
    pub ledge_attached: bool,
    /// Cumulative wall jumps executed so far during this visit.
    pub wall_jumps: u32,
    /// Cumulative ticks spent in wall-slide posture (airborne, descending, and
    /// pushing into a steep vertical wall; braking engages above the slide cap).
    pub wall_slide_ticks: u32,
    /// True while in wall-slide posture (airborne, descending, and pushing into
    /// a steep vertical wall; downward braking engages above the slide cap).
    pub wall_sliding: bool,
    /// Cumulative Tanks shell hits / nearby blast knocks suffered during this visit.
    pub blast_knocks: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuckDriver {
    External,
    Scripted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wall {
    Entrance,
    Far,
}

struct PortalRouting {
    graph: planner::graph::Graph,
    /// Precomputed shortest-path route fields for each waypoint in order,
    /// followed by the exit portal.
    fields: Vec<planner::graph::RouteField>,
    leg: usize,
    leg_start_dist: f32,
    best_dist: f32,
    hop_start_dist: f32,
    hop_best_dist: f32,
    best_hops: u32,
}

pub struct DuckEpisode {
    pub(super) state: ClockState,
    driver: DuckDriver,
    progress: DuckProgress,
    controls: DuckControls,
    last_wall: Wall,
    last_surface: Option<usize>,
    furthest_surface: usize,
    on_floor: bool,
    portal_routing: Option<PortalRouting>,
}

impl DuckEpisode {
    pub fn new(case: DuckCase, driver: DuckDriver) -> Result<Self, &'static str> {
        let aspect = f32::from(case.width) / f32::from(case.height);
        if !(crate::MIN_ASPECT_RATIO..=crate::MAX_ASPECT_RATIO).contains(&aspect)
            || case.clock_second >= 86400
        {
            return Err("invalid duck case dimensions or clock reading");
        }
        let seconds = case.clock_second;
        let reading = ClockReading::new(
            (seconds / 3600) as u8,
            (seconds / 60 % 60) as u8,
            (seconds % 60) as u8,
        )
        .ok_or("invalid clock reading")?;
        let state = if case.pattern == ClockDuckCoursePattern::Tanks {
            Self::init_tanks_state(aspect, reading, case, driver)?
        } else {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: aspect,
                    event_profile: ClockEventProfile::Off,
                    duck_course_pattern: Some(case.pattern),
                    ..Default::default()
                },
                case.seed,
            );
            ClockScenario::step(
                &mut state,
                &[
                    ClockAction::set_reading(reading),
                    ClockAction::preview_event(ClockEventKind::Duck),
                ],
                Duration::ZERO,
            );
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            visit.face(if case.entrance_right { -1. } else { 1. });
            if driver == DuckDriver::External {
                // A brain's exit has no timer. `step` opens it after a lap (1D) or
                // once all waypoints are claimed (2D portal courses).
                visit.player = Some(PlayerControl::new(None, 1.0, u64::MAX, &visit.movement));
            }
            state
        };
        let visit = state.duck_visit.as_ref().ok_or("duck visit unavailable")?;
        let portal_routing = visit.terrain.course.as_ref().and_then(|course| {
            let portals = course.portals?;
            let caps = planner::courses_2d::conservative_2d(visit.width, visit.radius);
            let graph = planner::graph::Graph::build(course, visit.radius, caps);
            let mut fields = Vec::with_capacity(course.waypoints.len() + 1);
            for wp in &course.waypoints {
                fields.push(graph.route_to(course, wp.surface, wp.x, visit.radius));
            }
            fields.push(graph.route_to(course, portals.exit.surface, portals.exit.x, visit.radius));
            Some(PortalRouting {
                graph,
                fields,
                leg: 0,
                leg_start_dist: 0.0,
                best_dist: f32::INFINITY,
                hop_start_dist: 0.0,
                hop_best_dist: f32::INFINITY,
                best_hops: u32::MAX,
            })
        });
        let progress = DuckProgress {
            portal_course: portal_routing.is_some(),
            ..DuckProgress::default()
        };
        Ok(Self {
            state,
            driver,
            progress,
            controls: DuckControls::default(),
            last_wall: Wall::Entrance,
            last_surface: None,
            furthest_surface: 0,
            on_floor: false,
            portal_routing,
        })
    }

    /// Deterministic, full-avalanche split choosing Duck-first `Platforms` vs
    /// Tanks-first raised hills for `ClockDuckCoursePattern::Tanks`.
    /// Independent of `seed % mix.len()` so even-sized custom mixes (`[Tanks,
    /// Steps]`, `[Steps, Tanks]`, all 6 tiers) sample both layouts evenly.
    pub fn tanks_uses_platforms(seed: u64) -> bool {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) & 1) == 1
    }

    /// Initializes a live Clock Tanks + Duck coexistence episode with Tanks
    /// already fast-forwarded into `Fighting` using Scorched Earth's built-in
    /// plotted CPU bots (completely isolated from `ClockTank` C3 training).
    ///
    /// Roughly half of seeds run Tanks-first raised hills and half run
    /// Duck-first `Platforms` with Tanks beamed onto its wooden shelves
    /// (falling back to raised hills if a narrow aspect declines platform
    /// placement).
    fn init_tanks_state(
        aspect: f32,
        reading: ClockReading,
        case: DuckCase,
        driver: DuckDriver,
    ) -> Result<ClockState, &'static str> {
        let step_dt = Duration::from_nanos(16_666_667);
        if Self::tanks_uses_platforms(case.seed) {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: aspect,
                    event_profile: ClockEventProfile::Off,
                    duck_course_pattern: Some(ClockDuckCoursePattern::Platforms),
                    ..Default::default()
                },
                case.seed,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(reading)],
                Duration::ZERO,
            );
            if state.trigger_staged_event(
                ClockEventKind::Duck,
                None,
                false,
                Some(case.entrance_right),
            ) {
                // Step once so the Duck inserts its `Platforms` course slabs into the arena.
                ClockScenario::step(&mut state, &[], step_dt);
                state.preview_event(ClockEventKind::Tanks);
                if state.event_kind() == Some(ClockEventKind::Tanks) {
                    // Vacate the Duck while Tanks beams down and settles onto
                    // its platforms, then reclaim the exact same course at
                    // Duck tick 0 so the visit starts in live `Fighting`.
                    state.finish_duck_visit();
                    let max_intro = (crate::events::tanks::BEAM_DOWN_TICKS
                        + crate::events::tanks::SETTLE_TICKS
                        + 30) as usize;
                    for _ in 0..max_intro {
                        if state.event_phase() == Some(EventPhase::Fighting) {
                            break;
                        }
                        ClockScenario::step(&mut state, &[], step_dt);
                    }
                    if state.event_phase() == Some(EventPhase::Fighting)
                        && state.trigger_staged_event(
                            ClockEventKind::Duck,
                            None,
                            false,
                            Some(case.entrance_right),
                        )
                    {
                        if driver == DuckDriver::External {
                            let visit =
                                state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
                            visit.player =
                                Some(PlayerControl::new(None, 1.0, u64::MAX, &visit.movement));
                            if let Some(world) = state.arena.held_mut(Owner::Visit) {
                                visit.sync_room_walls(world);
                            }
                        }
                        return Ok(state);
                    }
                }
            }
        }

        // Tanks-first raised hills: fast-forward Raising + BeamDown + Settling
        // into live Fighting before the Duck enters from the requested door.
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: aspect,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: None,
                ..Default::default()
            },
            case.seed,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading),
                ClockAction::preview_event(ClockEventKind::Tanks),
            ],
            Duration::ZERO,
        );
        if state.event_kind() != Some(ClockEventKind::Tanks) {
            return Err("tanks unavailable for duck aspect ratio");
        }
        let max_intro = (crate::events::tanks::RAISE_TICKS
            + crate::events::tanks::BEAM_DOWN_TICKS
            + crate::events::tanks::SETTLE_TICKS
            + 30) as usize;
        for _ in 0..max_intro {
            if state.event_phase() == Some(EventPhase::Fighting) {
                break;
            }
            ClockScenario::step(&mut state, &[], step_dt);
        }
        if state.event_phase() != Some(EventPhase::Fighting) {
            return Err("tanks failed to enter fighting phase");
        }
        if !state.trigger_staged_event(ClockEventKind::Duck, None, false, Some(case.entrance_right))
        {
            return Err("duck visit unavailable on tanks hills");
        }
        if driver == DuckDriver::External {
            let visit = state.duck_visit.as_mut().ok_or("duck visit unavailable")?;
            visit.player = Some(PlayerControl::new(None, 1.0, u64::MAX, &visit.movement));
        }
        Ok(state)
    }

    pub fn progress(&self) -> DuckProgress {
        self.progress
    }

    pub fn controls_active(&self) -> bool {
        self.state
            .duck_visit
            .as_ref()
            .is_some_and(|v| matches!(v.phase, EventPhase::Running | EventPhase::Exiting))
    }

    /// True while the duck is attached to or climbing a ledge (O(1) read, no physics query).
    pub fn ledge_attached(&self) -> bool {
        self.state
            .duck_visit
            .as_ref()
            .is_some_and(|v| v.ledge_attached())
    }

    /// Cumulative wall jumps executed so far in this visit.
    pub fn wall_jumps(&self) -> u32 {
        self.state.duck_visit.as_ref().map_or(0, |v| v.wall_jumps())
    }

    /// Cumulative ticks spent in wall-slide posture so far in this visit.
    pub fn wall_slide_ticks(&self) -> u32 {
        self.state
            .duck_visit
            .as_ref()
            .map_or(0, |v| v.wall_slide_ticks())
    }

    /// True while in wall-slide posture against a steep vertical wall
    /// (descending while pushing into the wall; braking engages above the cap).
    pub fn wall_sliding(&self) -> bool {
        self.state
            .duck_visit
            .as_ref()
            .is_some_and(|v| v.wall_sliding())
    }

    /// Cumulative Tanks shell hits / nearby blast knocks suffered so far.
    pub fn blast_knocks(&self) -> u32 {
        self.state
            .duck_visit
            .as_ref()
            .map_or(0, |v| v.blast_knocks())
    }

    /// Read-only world-space kinematic sample for offline behavioral analysis.
    /// Returns `None` before the body spawns or after the arena is released.
    pub fn tick_sample(&self) -> Option<DuckTickSample> {
        let duck = self.state.duck_visit.as_ref()?;
        let world = self.state.arena.held(Owner::Visit)?;
        let motion = world.motion(DUCK_BODY)?;
        let goal = self.navigation_goal()?.position;
        Some(DuckTickSample {
            position: motion.position,
            velocity: motion.linear_velocity,
            goal,
            radius: duck.radius,
            grounded: duck.grounded(world),
            ledge_attached: duck.ledge_attached(),
            wall_jumps: duck.wall_jumps(),
            wall_slide_ticks: duck.wall_slide_ticks(),
            wall_sliding: duck.wall_sliding(),
            blast_knocks: duck.blast_knocks(),
        })
    }

    /// World-space arrival positions for the two walls (screen order) and exit.
    pub fn goals(&self) -> ([Vec2; 2], Vec2) {
        let duck = self
            .state
            .duck_visit
            .as_ref()
            .expect("episode retains its terminal visit");
        let [entrance, far, exit] = duck.wall_targets();
        let mut walls = [entrance, far];
        if duck.direction < 0. {
            walls.swap(0, 1);
        }
        (walls, exit)
    }

    pub fn sensor(&self) -> Result<PolarSensor, &'static str> {
        self.state.duck_polar_sensor()
    }

    pub fn shared_sensor(&self) -> Result<std::sync::Arc<PolarSensor>, &'static str> {
        self.state.duck_polar_sensor_shared()
    }

    /// The goal is the wall opposite the one touched last until the exit
    /// opens, and then the exit (1D courses), or the active 2D waypoint / open
    /// magic exit portal (2D portal courses).
    pub fn navigation_goal(&self) -> Option<NavigationGoal> {
        let duck = self.state.duck_visit.as_ref()?;
        Some(duck.navigation_goal(self.last_wall == Wall::Far))
    }

    pub fn observation(&self, sensor: &PolarSensor) -> Result<CreatureObservation, &'static str> {
        let mut out = CreatureObservation::default();
        self.observation_into(sensor, &mut out)?;
        Ok(out)
    }

    pub fn observation_into(
        &self,
        sensor: &PolarSensor,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let duck = self.state.duck_visit.as_ref().ok_or("duck visit ended")?;
        let goal = self.navigation_goal().ok_or("duck visit ended")?;
        self.state.duck_polar_observation_into(
            sensor,
            CreatureContext {
                goal,
                remaining_seconds: VISIT_TICKS.saturating_sub(duck.tick) as f32 / 60.,
                previous_move: f32::from(self.controls.move_milli) / 1000.,
                previous_jump: self.controls.jump,
                previous_run: self.controls.run,
                previous_dive: self.controls.dive,
            },
            out,
        )
    }

    pub fn render(&self) -> RenderFrame {
        ClockScenario::render_frame(&self.state)
    }

    pub fn step(&mut self, controls: DuckControls) -> DuckProgress {
        if self.progress.outcome.is_some() {
            return self.progress;
        }
        if self.driver == DuckDriver::External {
            self.controls = DuckControls {
                move_milli: controls.move_milli.clamp(-1000, 1000),
                ..controls
            };
            let v = self.state.duck_visit.as_mut().expect("active duck visit");
            v.set_controls(self.controls);
        }
        ClockScenario::step(&mut self.state, &[], Duration::from_nanos(16_666_667));
        let duck = self
            .state
            .duck_visit
            .as_ref()
            .expect("episode stops on outcome before reset ends");
        self.progress.tick = duck.tick;
        self.progress.outcome = duck.outcome;
        if let Some(routing) = &mut self.portal_routing {
            let active_leg = duck.active_waypoint();
            self.progress.crossings = active_leg as u32;
            if active_leg != routing.leg {
                routing.leg = active_leg;
                routing.leg_start_dist = 0.0;
                routing.best_dist = f32::INFINITY;
                routing.hop_start_dist = 0.0;
                routing.hop_best_dist = f32::INFINITY;
                routing.best_hops = u32::MAX;
                self.progress.crossing_cleared = 0;
                self.progress.crossing_milli = 0;
                self.progress.gap_reached = false;
            }
            if self.progress.outcome.is_none()
                && let Some(world) = self.state.arena.held(Owner::Visit)
                && let Some(position) = duck.position(world)
                && let Some(course) = &duck.terrain.course
                && let Some(field) = routing.fields.get(routing.leg)
            {
                let support = course_surface(duck, world);
                if let Some(index) = support {
                    if !self.on_floor && self.last_surface.is_some() {
                        self.progress.landings += 1;
                    }
                    self.last_surface = Some(index);
                    if let Some(step) =
                        field.query(course, &routing.graph, index, position.x, duck.radius)
                    {
                        let surf_hops = field.surface_hops(index).unwrap_or(step.hops);
                        if routing.leg_start_dist <= 0.0 {
                            routing.leg_start_dist = step.distance.max(duck.radius);
                            routing.best_dist = step.distance;
                            routing.hop_start_dist = step.distance.max(duck.radius);
                            routing.hop_best_dist = step.distance;
                            routing.best_hops = surf_hops;
                        }
                        if surf_hops < routing.best_hops
                            && step.distance + duck.radius <= routing.hop_start_dist
                        {
                            let gained = routing.best_hops - surf_hops;
                            self.progress.cleared += gained;
                            self.progress.crossing_cleared += gained;
                            self.progress.gap_reached = false;
                            routing.hop_start_dist = step.distance.max(duck.radius);
                            routing.hop_best_dist = step.distance;
                            routing.best_hops = surf_hops;
                        }
                        if step.distance < routing.best_dist {
                            routing.best_dist = step.distance;
                            let frac = ((routing.leg_start_dist - routing.best_dist)
                                / routing.leg_start_dist)
                                .clamp(0.0, 1.0);
                            self.progress.crossing_milli =
                                self.progress.crossing_milli.max((frac * 1000.0) as u32);
                        }
                        routing.hop_best_dist = routing.hop_best_dist.min(step.distance);
                        let hop_moved = routing.hop_start_dist - routing.hop_best_dist;
                        // Require genuine forward geodesic motion before crediting
                        // `gap_reached`, so standing at spawn or leaning against the
                        // entrance wall never earns a milestone on tick 1.
                        if let Some(edge_idx) = step.next_edge {
                            let takeoff_x = routing.graph.edges[edge_idx].plan.takeoff.x;
                            self.progress.gap_reached |= hop_moved >= duck.radius * 2.0
                                && (position.x - takeoff_x).abs() <= duck.radius * 2.0;
                        } else {
                            let target_reach =
                                (routing.hop_start_dist * 0.5).max(duck.radius * 2.0);
                            self.progress.gap_reached |= hop_moved >= target_reach;
                        }
                    }
                }
                self.on_floor = support.is_some();
            }
            return self.progress;
        }
        if self.progress.crossings < COUNTED_CROSSINGS
            && let Some(world) = self.state.arena.held(Owner::Visit)
            && let Some(position) = duck.position(world)
        {
            let gaps = duck
                .terrain
                .course
                .as_ref()
                .map_or(0, |course| course.surfaces.len().saturating_sub(1));
            let zone = WALL_ZONE_RADII * duck.radius;
            let reached = match self.last_wall {
                Wall::Entrance => position.x >= duck.width - zone,
                Wall::Far => position.x <= zone,
            };
            if reached {
                let remaining = match self.last_wall {
                    Wall::Entrance => gaps.saturating_sub(self.furthest_surface),
                    Wall::Far => self.furthest_surface,
                };
                self.progress.cleared += remaining as u32;
                self.progress.crossings += 1;
                self.progress.crossing_cleared = 0;
                self.progress.crossing_milli = 0;
                self.progress.gap_reached = false;
                (self.last_wall, self.furthest_surface) = match self.last_wall {
                    Wall::Entrance => (Wall::Far, gaps),
                    Wall::Far => (Wall::Entrance, 0),
                };
            } else {
                let span = (duck.width - 2. * zone).max(1.);
                let fraction = match self.last_wall {
                    Wall::Entrance => position.x - zone,
                    Wall::Far => duck.width - zone - position.x,
                } / span;
                let milli = (fraction.clamp(0., 1.) * 1000.) as u32;
                self.progress.crossing_milli = self.progress.crossing_milli.max(milli);
            }
            // Nothing counts toward a fourth crossing, from the tick that
            // ends the third.
            if self.progress.crossings < COUNTED_CROSSINGS {
                let support = course_surface(duck, world);
                if let Some(index) = support {
                    if !self.on_floor && self.last_surface.is_some() {
                        self.progress.landings += 1;
                    }
                    self.last_surface = Some(index);
                    let passed = match self.last_wall {
                        Wall::Entrance => index.saturating_sub(self.furthest_surface),
                        Wall::Far => self.furthest_surface.saturating_sub(index),
                    };
                    if passed > 0 {
                        self.progress.cleared += passed as u32;
                        self.progress.crossing_cleared += passed as u32;
                        self.progress.gap_reached = false;
                        self.furthest_surface = index;
                    }
                }
                self.on_floor = support.is_some();
                let gap_ahead = match self.last_wall {
                    Wall::Entrance => self.furthest_surface < gaps,
                    Wall::Far => self.furthest_surface > 0,
                };
                if gap_ahead
                    && let Some(surface) = (duck.terrain.course.as_ref())
                        .and_then(|course| course.surfaces.get(self.furthest_surface))
                {
                    self.progress.gap_reached |= match self.last_wall {
                        Wall::Entrance => position.x + duck.radius >= surface.end,
                        Wall::Far => position.x - duck.radius <= surface.start,
                    };
                }
            }
        }
        // A brain's exit opens once its duck has been to the far wall and back.
        // A duck that leans on the far wall after one crossing never leaves.
        if self.progress.crossings >= LAP_CROSSINGS
            && let Some(visit) = self.state.duck_visit.as_mut()
        {
            visit.open_exit();
        }
        self.progress
    }
}

/// The course surface under the duck. Soil can split one course surface into
/// several footholds, which are not gaps.
fn course_surface(duck: &DuckEvent, world: &PhysicsWorld) -> Option<usize> {
    let index = duck.supported_surface(world)?;
    if duck.terrain.soil_course.is_some() {
        duck.terrain.soil_navigation_owners.get(index).copied()
    } else {
        Some(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The duck's distance from the entrance edge, the course width, and
    /// whether the exit is open.
    fn duck_x(episode: &DuckEpisode) -> Option<(f32, f32, bool)> {
        let duck = episode.state.duck_visit.as_ref()?;
        let world = episode.state.arena.held(Owner::Visit)?;
        Some((duck.position(world)?.x, duck.width, duck.exit_visible()))
    }

    /// A Platforms course that `lap` crosses from both entrances.
    const LAP_SEED: u64 = 4;

    /// Run to the far wall and back to the entrance wall, which opens the exit,
    /// then to the far wall again and out along the ground. The duck jumps at
    /// each gap's edge and holds Jump until it lands beyond: hopping all the
    /// way, it would spend most of its time in the air, where a push barely
    /// speeds it up. `forward` is the move toward the far end.
    fn lap(
        episode: &DuckEpisode,
        progress: DuckProgress,
        forward: i16,
        recharging: &mut bool,
    ) -> DuckControls {
        let (grounded, energy) = episode
            .state
            .duck_visit
            .as_ref()
            .map_or((false, 1.0), |duck| {
                let g = episode
                    .state
                    .arena
                    .held(Owner::Visit)
                    .is_some_and(|world| duck.grounded(world));
                (g, duck.energy_fraction())
            });
        if *recharging {
            if energy >= 0.95 || progress.gap_reached {
                *recharging = false;
            } else if grounded {
                return DuckControls::default();
            }
        } else if progress.crossings < 3
            && grounded
            && !progress.gap_reached
            && progress.crossing_milli < 80
            && energy < 0.80
        {
            *recharging = true;
            return DuckControls::default();
        }
        DuckControls {
            move_milli: if progress.crossings == 1 {
                -forward
            } else {
                forward
            },
            run: true,
            jump: progress.crossings < 3 && progress.gap_reached,
            dive: false,
        }
    }

    /// Stand the duck still on the course's first or last surface, `inset`
    /// from that end of the course.
    fn place(episode: &mut DuckEpisode, far: bool, inset: f32) {
        let duck = episode.state.duck_visit.as_ref().unwrap();
        let surfaces = &duck.terrain.course.as_ref().unwrap().surfaces;
        let (x, height) = if far {
            (duck.width - inset, surfaces.last().unwrap().height)
        } else {
            (inset, surfaces[0].height)
        };
        let at = duck.physics_position(Vec2::new(
            x,
            duck.layout.floor_y + height + duck.radius * 1.05,
        ));
        let world = episode.state.arena.held_mut(Owner::Visit).unwrap();
        assert!(world.set_pose(DUCK_BODY, at, 0.0, true));
        assert!(world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true));
    }

    /// Carry the duck to the far wall and back to the entrance wall.
    fn carry_a_lap(episode: &mut DuckEpisode) {
        while duck_x(episode).is_none() {
            episode.step(DuckControls::default());
        }
        let radius = episode.state.duck_visit.as_ref().unwrap().radius;
        for (far, crossings) in [(true, 1), (false, 2)] {
            place(episode, far, 2.5 * radius);
            assert_eq!(episode.step(DuckControls::default()).crossings, crossings);
        }
    }

    #[test]
    fn a_brain_driven_ducks_exit_opens_once_it_has_been_to_the_far_wall_and_back() {
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                pattern: ClockDuckCoursePattern::Platforms,
                ..DuckCase::seeded(0)
            };
            let direction = if entrance_right { -1000 } else { 1000 };
            let forward = DuckControls {
                move_milli: direction,
                run: true,
                ..Default::default()
            };

            // The floor runs on past the entrance. The wall keeps the duck in view.
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let mut nearest = f32::INFINITY;
            let progress = loop {
                let progress = episode.step(DuckControls {
                    move_milli: -direction,
                    run: true,
                    ..Default::default()
                });
                if let Some((x, _, _)) = duck_x(&episode) {
                    nearest = nearest.min(x);
                }
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::TimedOut));
            assert!(nearest > 0.0, "the duck left by its entrance: {nearest}");
            // The duck appears a little past the entrance's wall zone.
            assert_eq!(progress.crossings, 0);
            assert!(progress.crossing_milli < 50, "{progress:?}");

            // A duck that crosses once and presses on at the far end stays in
            // view, and its exit stays shut for the rest of the visit.
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            while duck_x(&episode).is_none() {
                episode.step(DuckControls::default());
            }
            let goal_exit = episode.goals().1;
            let radius = episode.state.duck_visit.as_ref().unwrap().radius;
            place(&mut episode, true, 2.5 * radius);
            let progress = loop {
                let progress = episode.step(forward);
                if let Some((x, width, exit)) = duck_x(&episode) {
                    assert!(!exit, "the exit opened without a lap");
                    assert!(x < width, "the duck passed the closed far end");
                    assert_ne!(episode.navigation_goal().unwrap().position, goal_exit);
                }
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::TimedOut));
            assert_eq!(progress.crossings, 1);

            // Back at the entrance wall the lap is done. The exit opens at the
            // far end and takes the far wall's place as the goal.
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            carry_a_lap(&mut episode);
            let (_, _, exit) = duck_x(&episode).unwrap();
            assert!(exit, "the exit stayed shut after a lap");
            let exit_request = episode.navigation_goal().unwrap();
            assert_eq!(exit_request.position, goal_exit);
            assert!(exit_request.arrival.is_none());
            assert_eq!(episode.state.duck_live_goal(), Some(exit_request));
            let open = |episode: &DuckEpisode| {
                let duck = episode.state.duck_visit.as_ref();
                duck.is_some_and(|duck| duck.door_openness().1 >= 1.0)
            };
            while !open(&episode) {
                assert_eq!(episode.step(DuckControls::default()).outcome, None);
            }
            // The third crossing ends at the far end, by the exit. Nothing on
            // another lap counts: not the gaps behind the duck, the way back or
            // the entrance wall. The duck can still leave.
            place(&mut episode, true, 3.0 * radius);
            let counted = episode.step(DuckControls::default());
            assert_eq!(episode.navigation_goal().unwrap(), exit_request);
            assert_eq!(counted.crossings, 3);
            for inset in [6.0, 2.5] {
                place(&mut episode, false, inset * radius);
                for _ in 0..10 {
                    let progress = episode.step(DuckControls::default());
                    assert_eq!(
                        (progress.outcome, progress.crossings, progress.cleared),
                        (None, 3, counted.cleared)
                    );
                    assert_eq!(
                        (
                            progress.crossing_cleared,
                            progress.crossing_milli,
                            progress.gap_reached,
                        ),
                        (0, 0, false)
                    );
                }
            }
            // From the far end's floor the duck walks out through its door.
            place(&mut episode, true, 6.0 * radius);
            let progress = loop {
                let progress = episode.step(forward);
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::Exited));
            assert_eq!(progress.crossings, 3);
        }
    }

    #[test]
    fn a_brain_driven_duck_leaves_through_its_door_and_not_over_the_open_flap() {
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                pattern: ClockDuckCoursePattern::Platforms,
                ..DuckCase::seeded(0)
            };
            let direction = if entrance_right { -1000 } else { 1000 };
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            // After a lap, wait at the entrance until the exit's flap lies open
            // and level.
            carry_a_lap(&mut episode);
            let open = |episode: &DuckEpisode| {
                let duck = episode.state.duck_visit.as_ref();
                duck.is_some_and(|duck| duck.door_openness().1 >= 1.0)
            };
            while !open(&episode) {
                assert_eq!(episode.step(DuckControls::default()).outcome, None);
            }
            // Stand the duck on the flap, above the doorway.
            let duck = episode.state.duck_visit.as_ref().unwrap();
            let (width, radius) = (duck.width, duck.radius);
            let lintel = duck.doorway_top(width);
            let perch = duck.physics_position(Vec2::new(
                width - radius * 2.0,
                lintel + duck.layout.frame_width + radius * 1.05,
            ));
            let world = episode.state.arena.held_mut(Owner::Visit).unwrap();
            assert!(world.set_pose(DUCK_BODY, perch, 0.0, true));
            assert!(world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true));
            let position = |episode: &DuckEpisode| {
                let duck = episode.state.duck_visit.as_ref().unwrap();
                duck.position(episode.state.arena.held(Owner::Visit).unwrap())
            };
            // Pressing on toward the exit, it stays on the flap and in view.
            for _ in 0..180 {
                let progress = episode.step(DuckControls {
                    move_milli: direction,
                    run: true,
                    ..Default::default()
                });
                assert_eq!(progress.outcome, None, "the duck left over its door");
                let at = position(&episode).unwrap();
                assert!(at.x < width && at.y > lintel, "{at:?}");
            }
            // Back off the flap's end and under it, the doorway lets it out.
            let progress = loop {
                let above = position(&episode).is_some_and(|at| at.y > lintel - radius);
                let progress = episode.step(DuckControls {
                    move_milli: if above { -direction } else { direction },
                    run: true,
                    ..Default::default()
                });
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::Exited));
        }
    }

    #[test]
    fn a_crossing_counts_each_gap_once_and_its_progress_starts_again_at_the_wall() {
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                pattern: ClockDuckCoursePattern::Platforms,
                ..DuckCase::seeded(LAP_SEED)
            };
            let forward = if entrance_right { -1000 } else { 1000 };
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let gaps = {
                let duck = episode.state.duck_visit.as_ref().unwrap();
                duck.terrain.course.as_ref().unwrap().surfaces.len() as u32 - 1
            };
            let mut previous = episode.progress();
            let mut recharging = false;
            let progress = loop {
                let progress = episode.step(lap(&episode, previous, forward, &mut recharging));
                if progress.crossings > previous.crossings {
                    // Each finished crossing cleared every gap once.
                    assert_eq!(progress.cleared, gaps * progress.crossings, "{case:?}");
                    assert_eq!(progress.crossing_cleared, 0);
                    assert_eq!(progress.crossing_milli, 0);
                    assert!(!progress.gap_reached);
                } else {
                    assert_eq!(
                        progress.cleared,
                        gaps * progress.crossings + progress.crossing_cleared,
                        "{case:?}"
                    );
                    assert!(progress.crossing_milli >= previous.crossing_milli);
                    assert!(progress.cleared <= gaps * (progress.crossings + 1));
                    if progress.cleared > previous.cleared {
                        assert!(previous.gap_reached, "{case:?}: cleared an unreached gap");
                    }
                }
                previous = progress;
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::Exited), "{case:?}");
            assert_eq!(progress.crossings, 3, "{case:?}: {progress:?}");
            assert_eq!(progress.cleared, gaps * progress.crossings);
            assert_eq!(progress.crossing_cleared, 0);
        }
    }

    #[test]
    fn reaching_the_wall_zone_in_midair_credits_the_final_gap_and_resets_crossing_cleared() {
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                pattern: ClockDuckCoursePattern::Platforms,
                ..DuckCase::seeded(LAP_SEED)
            };
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            while duck_x(&episode).is_none() {
                episode.step(DuckControls::default());
            }
            let (width, radius, floor_y, gaps, first_height, mid_x, mid_height, far_height) = {
                let duck = episode.state.duck_visit.as_ref().unwrap();
                let surfaces = &duck.terrain.course.as_ref().unwrap().surfaces;
                let gaps = surfaces.len() as u32 - 1;
                assert!(gaps >= 2, "expected at least two gaps on Platforms");
                let mid = &surfaces[1];
                (
                    duck.width,
                    duck.radius,
                    duck.layout.floor_y,
                    gaps,
                    surfaces[0].height,
                    (mid.start + mid.end) * 0.5,
                    mid.height,
                    surfaces.last().unwrap().height,
                )
            };
            // Place the duck in the air inside the far wall zone without first
            // landing on the final runway.
            let place_at = |episode: &mut DuckEpisode, x: f32, y: f32| {
                let pos = episode
                    .state
                    .duck_visit
                    .as_ref()
                    .unwrap()
                    .physics_position(Vec2::new(x, y));
                let world = episode.state.arena.held_mut(Owner::Visit).unwrap();
                assert!(world.set_pose(DUCK_BODY, pos, 0.0, true));
                assert!(world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true));
            };
            place_at(
                &mut episode,
                width - 2.0 * radius,
                floor_y + far_height + radius * 3.0,
            );
            let progress = episode.step(DuckControls::default());
            assert_eq!(progress.crossings, 1);
            assert_eq!(progress.cleared, gaps);
            assert_eq!(progress.crossing_cleared, 0);

            // On the return crossing (Wall::Far -> Wall::Entrance), earn
            // partial gap credit on an intermediate surface, then enter the
            // entrance wall zone airborne without landing on the first runway.
            place_at(&mut episode, mid_x, floor_y + mid_height + radius * 1.05);
            let mut partial = progress;
            for _ in 0..30 {
                partial = episode.step(DuckControls::default());
                if partial.crossing_cleared > 0 {
                    break;
                }
            }
            assert!(
                partial.crossing_cleared > 0 && partial.crossing_cleared < gaps,
                "expected partial return-crossing credit before wall zone: {partial:?}"
            );
            place_at(
                &mut episode,
                2.0 * radius,
                floor_y + first_height + radius * 3.0,
            );
            let progress = episode.step(DuckControls::default());
            assert_eq!(progress.crossings, 2);
            assert_eq!(progress.cleared, 2 * gaps);
            assert_eq!(progress.crossing_cleared, 0);
        }
    }

    #[test]
    fn both_entrances_replay_player_controls_with_the_timed_visit_rules() {
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                pattern: ClockDuckCoursePattern::Platforms,
                ..DuckCase::seeded(LAP_SEED)
            };
            let direction = if entrance_right { -1000 } else { 1000 };
            for outcome in [
                ClockDuckOutcome::TimedOut,
                ClockDuckOutcome::Fell,
                ClockDuckOutcome::Exited,
            ] {
                let mut first = DuckEpisode::new(case, DuckDriver::External).unwrap();
                let mut replay = DuckEpisode::new(case, DuckDriver::External).unwrap();
                let mut recharging = false;
                loop {
                    let controls = match outcome {
                        // Walk into the course without jumping.
                        ClockDuckOutcome::Fell => DuckControls {
                            move_milli: direction,
                            ..Default::default()
                        },
                        ClockDuckOutcome::Exited => {
                            lap(&first, first.progress(), direction, &mut recharging)
                        }
                        _ => DuckControls::default(),
                    };
                    let progress = first.step(controls);
                    assert_eq!(progress, replay.step(controls));
                    if let Some(actual) = progress.outcome {
                        assert_eq!(actual, outcome, "case {case:?}");
                        assert_eq!(first.render(), replay.render());
                        if actual == ClockDuckOutcome::Exited {
                            assert!(progress.cleared > 0 && progress.landings > 0);
                        } else if actual == ClockDuckOutcome::TimedOut {
                            assert_eq!(progress.tick, VISIT_TICKS);
                            assert_eq!(progress.crossings, 0);
                            assert!(!progress.gap_reached);
                        } else {
                            assert_eq!((progress.crossings, progress.cleared), (0, 0));
                            assert!(progress.crossing_milli > 0 && progress.gap_reached);
                        }
                        assert_eq!(first.step(controls), progress);
                        break;
                    }
                }
            }
        }
    }

    #[test]
    fn geodesic_episode_progress_rises_when_detouring_away_from_overhang_goal() {
        let case = DuckCase {
            pattern: ClockDuckCoursePattern::Overhangs,
            entrance_right: false,
            ..DuckCase::seeded(0)
        };
        let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
        // Replace course with deterministic authored overhang (entrance directly
        // under waypoint on overhang; step access to the left).
        {
            let visit = episode.state.duck_visit.as_mut().unwrap();
            let authored = planner::Course::authored(
                visit.width,
                visit.radius,
                ClockDuckCoursePattern::Overhangs,
            );
            visit.terrain.course = Some(authored.clone());
            let portals = authored.portals.unwrap();
            let caps = planner::courses_2d::conservative_2d(visit.width, visit.radius);
            let graph = planner::graph::Graph::build(&authored, visit.radius, caps);
            let mut fields = authored
                .waypoints
                .iter()
                .map(|wp| graph.route_to(&authored, wp.surface, wp.x, visit.radius))
                .collect::<Vec<_>>();
            fields.push(graph.route_to(
                &authored,
                portals.exit.surface,
                portals.exit.x,
                visit.radius,
            ));
            episode.portal_routing = Some(PortalRouting {
                graph,
                fields,
                leg: 0,
                leg_start_dist: 0.0,
                best_dist: f32::INFINITY,
                hop_start_dist: 0.0,
                hop_best_dist: f32::INFINITY,
                best_hops: u32::MAX,
            });
        }
        // Step past opening so the duck stands directly under the overhang waypoint.
        while !episode.controls_active() {
            episode.step(DuckControls::default());
        }
        for _ in 0..10 {
            episode.step(DuckControls::default());
        }
        let start_progress = episode.progress().crossing_milli;
        // Walk RIGHT (away from the overhead waypoint at x = 0.56 * width) toward
        // the overhang's right climb edge at x = 0.76 * width.
        for _ in 0..90 {
            episode.step(DuckControls {
                move_milli: 1000,
                run: true,
                jump: false,
                dive: false,
            });
        }
        assert!(
            episode.progress().crossing_milli > start_progress + 100,
            "walking away from goal.x toward overhang opening must increase geodesic progress: start={} after={}",
            start_progress,
            episode.progress().crossing_milli
        );
        assert!(episode.progress().portal_course);
    }

    #[test]
    fn scripted_2d_episode_exits_and_tracks_waypoints_from_both_doors() {
        for pattern in ClockDuckCoursePattern::CURRICULUM_2D {
            for entrance_right in [false, true] {
                let case = DuckCase {
                    pattern,
                    entrance_right,
                    ..DuckCase::seeded(1)
                };
                let mut episode = DuckEpisode::new(case, DuckDriver::Scripted).unwrap();
                let wp_count = episode
                    .state
                    .duck_visit
                    .as_ref()
                    .unwrap()
                    .terrain
                    .course
                    .as_ref()
                    .unwrap()
                    .waypoints
                    .len() as u32;
                let mut progress = episode.progress();
                while progress.outcome.is_none() {
                    progress = episode.step(DuckControls::default());
                }
                assert_eq!(
                    progress.outcome,
                    Some(ClockDuckOutcome::Exited),
                    "{pattern:?} entrance_right={entrance_right} progress={progress:?}"
                );
                assert!(progress.portal_course);
                assert_eq!(progress.crossings, wp_count);
            }
        }
    }

    #[test]
    fn tick_sample_reports_world_kinematics_while_active() {
        let case = DuckCase {
            pattern: ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..DuckCase::seeded(3)
        };
        let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
        while !episode.controls_active() {
            episode.step(DuckControls::default());
        }
        let s0 = episode.tick_sample().expect("active sample");
        assert!(s0.position.x.is_finite() && s0.position.y.is_finite());
        assert!(s0.goal.x.is_finite() && s0.goal.y.is_finite());
        assert!(s0.radius > 0.0);

        // Push right (+1000) and verify world X advances rightward.
        for _ in 0..20 {
            episode.step(DuckControls {
                move_milli: 1000,
                run: true,
                jump: false,
                dive: false,
            });
        }
        let s1 = episode.tick_sample().expect("active sample after moving");
        assert!(
            s1.position.x > s0.position.x,
            "positive move_milli should advance world x: before={} after={}",
            s0.position.x,
            s1.position.x
        );
    }

    #[test]
    fn standing_still_never_earns_2d_gap_reached_on_any_tier() {
        for pattern in ClockDuckCoursePattern::CURRICULUM_2D {
            for seed in 1..=4 {
                for entrance_right in [false, true] {
                    let case = DuckCase {
                        pattern,
                        entrance_right,
                        ..DuckCase::seeded(seed)
                    };
                    let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
                    let mut progress = episode.progress();
                    for _ in 0..180 {
                        progress = episode.step(DuckControls::default());
                        if progress.outcome.is_some() {
                            break;
                        }
                    }
                    assert!(
                        !progress.gap_reached,
                        "{pattern:?} seed={seed} entrance_right={entrance_right}: standing still earned gap_reached ({progress:?})"
                    );
                    assert_eq!(
                        progress.crossing_milli, 0,
                        "{pattern:?} seed={seed} entrance_right={entrance_right}: standing still earned progress ({progress:?})"
                    );
                }
            }
        }
    }

    #[test]
    fn one_way_controls_earn_zero_exits_and_zero_worse_milestones_on_steps() {
        for seed in 1..=8 {
            for move_milli in [-1000_i16, 1000_i16] {
                for entrance_right in [false, true] {
                    let case = DuckCase {
                        pattern: ClockDuckCoursePattern::Steps,
                        entrance_right,
                        ..DuckCase::seeded(seed)
                    };
                    let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
                    let mut progress = episode.progress();
                    for tick in 0..900 {
                        progress = episode.step(DuckControls {
                            move_milli,
                            run: true,
                            jump: tick % 45 == 0,
                            dive: false,
                        });
                        if progress.outcome.is_some() {
                            break;
                        }
                    }
                    assert_ne!(
                        progress.outcome,
                        Some(ClockDuckOutcome::Exited),
                        "one-way move={move_milli} must never exit round-trip Steps (seed={seed}, entrance_right={entrance_right}): {progress:?}"
                    );
                    let opposing_door = (move_milli < 0) != entrance_right;
                    if opposing_door {
                        assert_eq!(
                            (
                                progress.crossings,
                                progress.crossing_cleared,
                                progress.gap_reached,
                                progress.crossing_milli,
                            ),
                            (0, 0, false, 0),
                            "one-way move={move_milli} must earn zero milestones/progress on opposing Steps door (seed={seed}, entrance_right={entrance_right}): {progress:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn tanks_episode_starts_in_fighting_in_both_hills_and_platform_modes_from_both_doors() {
        let mut saw_hills = false;
        let mut saw_platforms = false;
        for seed in 0..8u64 {
            let expect_platforms = DuckEpisode::tanks_uses_platforms(seed);
            saw_platforms |= expect_platforms;
            saw_hills |= !expect_platforms;
            for entrance_right in [false, true] {
                let case = DuckCase {
                    pattern: ClockDuckCoursePattern::Tanks,
                    entrance_right,
                    ..DuckCase::seeded(seed)
                };
                let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
                assert_eq!(
                    episode.state.event_kind(),
                    Some(ClockEventKind::Tanks),
                    "Tanks course seed={seed} entrance_right={entrance_right} must start live Tanks"
                );
                assert_eq!(
                    episode.state.event_phase(),
                    Some(EventPhase::Fighting),
                    "Tanks course seed={seed} entrance_right={entrance_right} must fast-forward into Fighting"
                );
                let tanks_diag = episode.state.tanks_state().expect("tanks state");
                assert_eq!(
                    tanks_diag.terrain_ids.is_empty(),
                    expect_platforms,
                    "seed={seed} entrance_right={entrance_right} terrain mode mismatch"
                );
                assert!(
                    tanks_diag.present.iter().all(|&p| p),
                    "both tanks must be present at episode start (seed={seed})"
                );
                let duck = episode.state.duck_visit.as_ref().expect("duck visit");
                assert_eq!(duck.tick, 0, "duck must start at tick 0 after Tanks intro");
                assert_eq!(duck.terrain.course.is_some(), expect_platforms);
                assert_eq!(duck.direction < 0.0, entrance_right);

                // Step until controls activate and verify PolarSensor observation + tick sample.
                while !episode.controls_active() {
                    episode.step(DuckControls::default());
                }
                let sensor = episode.sensor().expect("duck polar sensor");
                let obs = episode.observation(&sensor).expect("polar observation");
                assert!(
                    obs.self_goal.iter().all(|v| v.is_finite()),
                    "finite self_goal on Tanks course"
                );
                let sample = episode.tick_sample().expect("active tick sample");
                assert!(sample.position.x.is_finite() && sample.position.y.is_finite());
                assert_eq!(sample.position.x > 0.0, entrance_right);
            }
        }
        assert!(saw_hills && saw_platforms, "0..8 must exercise both modes");
    }

    #[test]
    fn tanks_episode_is_deterministic_and_scripted_runs_cleanly_in_both_modes() {
        for seed in [2u64, 3u64] {
            for entrance_right in [false, true] {
                let case = DuckCase {
                    pattern: ClockDuckCoursePattern::Tanks,
                    entrance_right,
                    ..DuckCase::seeded(seed)
                };
                // Determinism check for identical seed and external controls.
                let mut a = DuckEpisode::new(case, DuckDriver::External).unwrap();
                let mut b = DuckEpisode::new(case, DuckDriver::External).unwrap();
                let dir = if entrance_right { -1000_i16 } else { 1000_i16 };
                for tick in 0..360 {
                    let ctrl = DuckControls {
                        move_milli: dir,
                        run: true,
                        jump: tick % 40 == 0,
                        dive: false,
                    };
                    let pa = a.step(ctrl);
                    let pb = b.step(ctrl);
                    assert_eq!(pa, pb, "determinism mismatch at tick {tick} seed={seed}");
                    if pa.outcome.is_some() {
                        break;
                    }
                }
                assert_eq!(a.blast_knocks(), b.blast_knocks());

                // Scripted reference baseline runs to clean terminal outcome without panicking.
                let mut scripted = DuckEpisode::new(case, DuckDriver::Scripted).unwrap();
                let mut progress = scripted.progress();
                while progress.outcome.is_none() {
                    progress = scripted.step(DuckControls::default());
                }
                assert!(
                    progress.outcome.is_some(),
                    "scripted Duck must reach terminal outcome on Tanks course (seed={seed}, right={entrance_right})"
                );
            }
        }
    }
}
