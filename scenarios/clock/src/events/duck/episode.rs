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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuckProgress {
    pub tick: u64,
    /// Screen left and right. Only the currently requested wall counts.
    pub wall_tags: [u32; 2],
    pub cleared: u32,
    pub landings: u32,
    pub outcome: Option<ClockDuckOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuckDriver {
    External,
    Scripted,
}

pub struct DuckEpisode {
    state: ClockState,
    driver: DuckDriver,
    progress: DuckProgress,
    controls: DuckControls,
    toward_exit: bool,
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
        // Every driver must lap the course before its exit opens, so waiting
        // near the entrance or the far wall never reaches the exit.
        visit.awaiting_lap = true;
        if driver == DuckDriver::External {
            visit.player = Some(PlayerControl::new(
                None,
                1.0,
                OPENING_TICKS + EXIT_DELAY_TICKS,
                &visit.movement,
            ));
        }
        Ok(Self {
            state,
            driver,
            progress: DuckProgress::default(),
            controls: DuckControls::default(),
            toward_exit: true,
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

    /// World-space arrival positions for the two tag lines (screen order) and exit.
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

    pub fn observation(&self, sensor: &PolarSensor) -> Result<CreatureObservation, &'static str> {
        let duck = self.state.duck_visit.as_ref().ok_or("duck visit ended")?;
        let (walls, exit) = self.goals();
        let right = self.toward_exit == (duck.direction > 0.);
        let goal = if duck.exit_visible() {
            exit
        } else {
            walls[usize::from(right)]
        };
        self.state.duck_polar_observation(
            sensor,
            CreatureContext {
                goal,
                goal_velocity: Vec2::ZERO,
                remaining_seconds: (DUCK_TICKS - RESET_TICKS).saturating_sub(duck.tick) as f32
                    / 60.,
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
        if let Some(world) = self.state.arena.held(Owner::Visit)
            && let Some(position) = duck.position(world)
        {
            let support = duck.supported_surface(world);
            if duck.exit_visible() && !self.toward_exit {
                self.toward_exit = true;
                self.furthest_surface = self.last_surface.unwrap_or(self.furthest_surface);
            }
            if let Some(index) = support {
                if !self.on_floor && self.last_surface.is_some() {
                    self.progress.landings += 1;
                }
                self.last_surface = Some(index);
                let forward = self.toward_exit;
                let passed = if forward {
                    index.saturating_sub(self.furthest_surface)
                } else {
                    self.furthest_surface.saturating_sub(index)
                };
                if passed > 0 {
                    self.progress.cleared += passed as u32;
                    self.furthest_surface = index;
                }
                let at_wall = if forward {
                    position.x >= duck.width - 3.3 * duck.radius
                } else {
                    position.x <= 3.3 * duck.radius
                };
                if at_wall && !duck.exit_visible() {
                    let right = self.toward_exit == (duck.direction > 0.);
                    self.progress.wall_tags[usize::from(right)] += 1;
                    self.toward_exit = !self.toward_exit;
                    self.furthest_surface = index;
                }
            }
            self.on_floor = support.is_some();
        }
        // Tags alternate from the far wall, so the second one completes a lap.
        // The exit still waits for its timer.
        if self.progress.wall_tags.iter().sum::<u32>() >= 2
            && let Some(visit) = self.state.duck_visit.as_mut()
        {
            visit.awaiting_lap = false;
        }
        self.progress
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

    /// A Platforms course that `lap` completes from both entrances, and that
    /// a duck walking in without jumping falls from.
    const LAP_SEED: u64 = 66;

    /// `ticks` at the duck's full pace, at the visit's pace.
    fn paced(episode: &DuckEpisode, ticks: u32) -> u64 {
        let duck = episode.state.duck_visit.as_ref().expect("a visit");
        u64::from(duck.movement.ticks(ticks))
    }

    /// Run and hop to the far wall, back to the entrance wall, then out
    /// through the exit. `forward` is the move toward the far end, and jump is
    /// pressed every `cadence` ticks.
    fn lap(progress: DuckProgress, forward: i16, cadence: u64) -> DuckControls {
        let tags = progress.wall_tags.iter().sum::<u32>();
        DuckControls {
            move_milli: if tags == 1 { -forward } else { forward },
            run: true,
            jump: progress.tick.is_multiple_of(cadence),
            dive: false,
        }
    }

    #[test]
    fn a_brain_driven_duck_stays_in_view_and_its_exit_shut_without_a_lap() {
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

            // Pressing on at the far end, the duck stays in view. Without a lap
            // its exit never opens.
            let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
            let cadence = paced(&episode, 15);
            let mut furthest = f32::NEG_INFINITY;
            let mut width = 0.0;
            let progress = loop {
                let tick = episode.progress().tick;
                let progress = episode.step(DuckControls {
                    move_milli: direction,
                    run: true,
                    jump: tick.is_multiple_of(cadence),
                    dive: false,
                });
                if let Some((x, course, exit)) = duck_x(&episode) {
                    assert!(!exit, "the exit opened without a lap");
                    furthest = furthest.max(x);
                    width = course;
                }
                if progress.outcome.is_some() {
                    break progress;
                }
            };
            assert_eq!(progress.outcome, Some(ClockDuckOutcome::TimedOut));
            assert_eq!(progress.wall_tags.iter().sum::<u32>(), 1);
            assert!(
                furthest < width,
                "the duck passed the closed far end: {furthest} of {width}"
            );
        }
    }

    /// A start, at the duck's full pace, from which `lap` still laps
    /// `LAP_SEED`, finishing after the exit's timer has run out.
    const LATE_LAP_START: u32 = 1300;

    /// Stands at the entrance until tick `start` at the duck's full pace, then
    /// laps the course with `lap` and exits. Returns the ticks of the second
    /// tag and of the exit opening.
    fn lap_and_exit(case: DuckCase, start: u32) -> (u64, u64) {
        let forward = if case.entrance_right { -1000 } else { 1000 };
        let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
        let (start, cadence) = (paced(&episode, start), paced(&episode, 15));
        let (mut lapped, mut opened) = (None, None);
        loop {
            let before = episode.progress();
            let controls = if before.tick < start {
                DuckControls::default()
            } else {
                lap(before, forward, cadence)
            };
            let progress = episode.step(controls);
            if lapped.is_none() && progress.wall_tags.iter().sum::<u32>() == 2 {
                lapped = Some(progress.tick);
            }
            if opened.is_none() && duck_x(&episode).is_some_and(|(_, _, exit)| exit) {
                opened = Some(progress.tick);
            }
            if let Some(outcome) = progress.outcome {
                assert_eq!(outcome, ClockDuckOutcome::Exited, "case {case:?}");
                return (lapped.expect("a lap"), opened.expect("an open exit"));
            }
        }
    }

    #[test]
    fn the_exit_opens_on_its_timer_only_after_a_lap() {
        let timer = OPENING_TICKS + EXIT_DELAY_TICKS;
        for entrance_right in [false, true] {
            let case = DuckCase {
                entrance_right,
                pattern: ClockDuckCoursePattern::Platforms,
                ..DuckCase::seeded(LAP_SEED)
            };
            // An early lap leaves the exit to its timer.
            let (lapped, opened) = lap_and_exit(case, 0);
            assert!(
                lapped < timer && opened == timer,
                "case {case:?}: lap at {lapped}, exit at {opened}"
            );
            // Once the timer has run out, the second tag opens the exit.
            let (lapped, opened) = lap_and_exit(case, LATE_LAP_START);
            assert!(
                lapped > timer && opened == lapped,
                "case {case:?}: lap at {lapped}, exit at {opened}"
            );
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
                let cadence = paced(&first, 15);
                loop {
                    let controls = match outcome {
                        // Walk into the course without jumping.
                        ClockDuckOutcome::Fell => DuckControls {
                            move_milli: direction,
                            ..Default::default()
                        },
                        ClockDuckOutcome::Exited => lap(first.progress(), direction, cadence),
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
                            assert_eq!(progress.tick, DUCK_TICKS - RESET_TICKS);
                            assert_eq!(progress.wall_tags, [0, 0]);
                        }
                        assert_eq!(first.step(controls), progress);
                        break;
                    }
                }
            }
        }
    }
}
