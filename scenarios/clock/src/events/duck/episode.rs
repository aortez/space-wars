//! A seeded Platforms visit with the ordinary duck actuator and Clock renderer.
use super::*;
use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState};
use engine_common::{
    ClockDuckCoursePattern, ClockEventKind, ClockEventProfile, RenderFrame, Scenario,
};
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

/// What DirtSim's duck evaluator tracks on a visit. Crossings run from the
/// wall zone touched last to the opposite one; the duck enters from the
/// entrance, which counts as touched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckProgress {
    pub tick: u64,
    /// Completed wall-to-wall crossings.
    pub crossings: u32,
    /// The furthest point of the crossing under way, in thousandths of the
    /// distance between the wall zones.
    pub crossing_milli: u32,
    /// Gaps cleared. A landing on a course surface clears the gaps between it
    /// and the furthest surface reached on this crossing.
    pub cleared: u32,
    /// The course's gaps, counted each time the duck sets out on a crossing.
    pub opportunities: u32,
    /// The duck's closest approach to the open exit, in thousandths of a duck width.
    pub exit_distance_milli: Option<u32>,
    pub landings: u32,
    pub outcome: Option<ClockDuckOutcome>,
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

pub struct DuckEpisode {
    state: ClockState,
    driver: DuckDriver,
    progress: DuckProgress,
    controls: DuckControls,
    last_wall: Wall,
    /// The crossing under way has counted its gaps.
    set_out: bool,
    last_surface: Option<usize>,
    furthest_surface: usize,
    on_floor: bool,
}

impl DuckEpisode {
    pub fn new(case: DuckCase, driver: DuckDriver) -> Result<Self, &'static str> {
        let aspect = f32::from(case.width) / f32::from(case.height);
        if !(crate::MIN_ASPECT_RATIO..=crate::MAX_ASPECT_RATIO).contains(&aspect)
            || case.clock_second >= 86400
        {
            return Err("invalid duck case dimensions or clock reading");
        }
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: aspect,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(case.pattern),
                ..Default::default()
            },
            case.seed,
        );
        let seconds = case.clock_second;
        let reading = ClockReading::new(
            (seconds / 3600) as u8,
            (seconds / 60 % 60) as u8,
            (seconds % 60) as u8,
        )
        .ok_or("invalid clock reading")?;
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
            visit.player = Some(PlayerControl::new(
                None,
                1.0,
                OPENING_TICKS + EXIT_DELAY_TICKS,
            ));
        }
        Ok(Self {
            state,
            driver,
            progress: DuckProgress::default(),
            controls: DuckControls::default(),
            last_wall: Wall::Entrance,
            set_out: false,
            last_surface: None,
            furthest_surface: 0,
            on_floor: false,
        })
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

    /// World-space arrival positions for the two walls (screen order) and exit.
    pub fn goals(&self) -> ([Vec2; 2], Vec2) {
        let duck = self
            .state
            .duck_visit
            .as_ref()
            .expect("episode retains its terminal visit");
        let target = |x| duck.render_position(Vec2::new(x, duck.layout.floor_y + duck.radius));
        let mut walls = [
            target(3. * duck.radius),
            target(duck.width - 3. * duck.radius),
        ];
        if duck.direction < 0. {
            walls.swap(0, 1);
        }
        (walls, target(duck.width + 2. * duck.radius))
    }

    pub fn sensor(&self) -> Result<PolarSensor, &'static str> {
        self.state.duck_polar_sensor()
    }

    /// The goal is the wall opposite the one touched last, or the exit when
    /// that wall is the far one and the exit is open. A duck heading back
    /// when the exit opens finishes its crossing first, as its score counts it.
    pub fn observation(&self, sensor: &PolarSensor) -> Result<CreatureObservation, &'static str> {
        let duck = self.state.duck_visit.as_ref().ok_or("duck visit ended")?;
        let (walls, exit) = self.goals();
        let toward_far = self.last_wall == Wall::Entrance;
        let right = toward_far == (duck.direction > 0.);
        let goal = if toward_far && duck.exit_visible() {
            exit
        } else {
            walls[usize::from(right)]
        };
        self.state.duck_polar_observation(
            sensor,
            CreatureContext {
                goal,
                goal_velocity: Vec2::ZERO,
                remaining_seconds: VISIT_TICKS.saturating_sub(duck.tick) as f32 / 60.,
                previous_move: f32::from(self.controls.move_milli) / 1000.,
                previous_jump: self.controls.jump,
                previous_run: self.controls.run,
                previous_dive: self.controls.dive,
            },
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
        if duck.outcome == Some(ClockDuckOutcome::Exited) {
            self.progress.exit_distance_milli = Some(0);
        }
        if let Some(world) = self.state.arena.held(Owner::Visit)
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
                self.progress.crossings += 1;
                self.progress.crossing_milli = 0;
                self.set_out = false;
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
                if milli > 0 && !self.set_out {
                    self.set_out = true;
                    self.progress.opportunities += gaps as u32;
                }
                self.progress.crossing_milli = self.progress.crossing_milli.max(milli);
            }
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
                    self.furthest_surface = index;
                }
            }
            self.on_floor = support.is_some();
            if duck.exit_visible() {
                let exit = Vec2::new(
                    duck.width + 2. * duck.radius,
                    duck.layout.floor_y + duck.radius,
                );
                let widths = position.distance_to(exit) / (2. * duck.radius);
                let milli = (widths * 1000.).min(u32::MAX as f32) as u32;
                self.progress.exit_distance_milli = Some(
                    self.progress
                        .exit_distance_milli
                        .map_or(milli, |d| d.min(milli)),
                );
            }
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

    /// Run and hop to the far wall, back to the entrance wall, then on until
    /// the exit takes the duck. `forward` is the move toward the far end.
    fn lap(progress: DuckProgress, forward: i16) -> DuckControls {
        DuckControls {
            move_milli: if progress.crossings == 1 {
                -forward
            } else {
                forward
            },
            run: true,
            jump: progress.tick.is_multiple_of(15),
            dive: false,
        }
    }

    #[test]
    fn a_brain_driven_duck_stays_in_view_until_its_exit_opens_on_the_timer() {
        let timer = OPENING_TICKS + EXIT_DELAY_TICKS;
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                pattern: ClockDuckCoursePattern::Platforms,
                ..DuckCase::seeded(0)
            };
            let direction = if entrance_right { -1000 } else { 1000 };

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

            // Pressing on at the far end, the duck stays in view until the
            // timer opens the exit, then leaves after one crossing.
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let progress = loop {
                let tick = episode.progress().tick;
                let progress = episode.step(DuckControls {
                    move_milli: direction,
                    run: true,
                    jump: tick.is_multiple_of(15),
                    dive: false,
                });
                if let Some((x, width, exit)) = duck_x(&episode) {
                    assert_eq!(exit, progress.tick >= timer);
                    assert!(exit || x < width, "the duck passed the closed far end");
                }
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::Exited));
            assert!(progress.tick > timer);
            assert_eq!(progress.crossings, 1);
            assert_eq!(progress.exit_distance_milli, Some(0));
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
            let progress = loop {
                let progress = episode.step(lap(previous, forward));
                if progress.crossings > previous.crossings {
                    // Each finished crossing cleared every gap once.
                    assert_eq!(progress.cleared, gaps * progress.crossings, "{case:?}");
                    assert_eq!(progress.crossing_milli, 0);
                } else {
                    assert!(progress.crossing_milli >= previous.crossing_milli);
                    assert!(progress.cleared <= gaps * (progress.crossings + 1));
                }
                previous = progress;
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::Exited), "{case:?}");
            assert_eq!(progress.crossings, 3, "{case:?}: {progress:?}");
            // The exit took the duck at the end of a crossing, before it set out again.
            assert_eq!(progress.opportunities, gaps * progress.crossings);
            assert_eq!(progress.cleared, progress.opportunities);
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
                loop {
                    let controls = match outcome {
                        // Walk into the course without jumping.
                        ClockDuckOutcome::Fell => DuckControls {
                            move_milli: direction,
                            ..Default::default()
                        },
                        ClockDuckOutcome::Exited => lap(first.progress(), direction),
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
                        } else {
                            assert_eq!((progress.crossings, progress.cleared), (0, 0));
                            assert!(progress.crossing_milli > 0);
                        }
                        assert_eq!(first.step(controls), progress);
                        break;
                    }
                }
            }
        }
    }
}
