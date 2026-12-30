//! Client-side inference for the standalone duel. The simulation knows only
//! ordinary seat controls, never a genome or a saved library path.
use std::{path::Path, sync::Arc};

use engine_agent::creature_brains::LiveCreatureDriver;
use engine_common::{ClockTankBrainMode, Settings, brain_controls::TankControls};
use engine_rapier::world::polar::{PolarSensor, policy::CreatureObservation};
use scenario_scorched_earth::{ScorchedState, pilot::TANK_BODY_LENGTH};

use crate::creature_brain_host::{LiveBrainRoster, TankHistory, resolve_tank_roster};

pub(super) struct TankPilots {
    roster: LiveBrainRoster,
    seed: u64,
    seats: [Option<Pilot>; 2],
    sensor: Arc<PolarSensor>,
    observation: CreatureObservation,
}

struct Pilot {
    driver: LiveCreatureDriver,
    history: TankHistory,
    caption: String,
    previous: TankControls,
    decisions: u64,
}

impl TankPilots {
    pub(super) fn load(
        state: &mut ScorchedState,
        settings: &Settings,
        seed: u64,
        directory: Option<&Path>,
    ) -> Option<Box<Self>> {
        if !state.supports_pilots() {
            return None;
        }
        let roster = resolve_tank_roster(
            directory,
            settings.creature_brains.clock_tank_brain.as_deref(),
            settings.clock.tank_brains,
        )?;
        let sensor = PolarSensor::shared_for_body_length(TANK_BODY_LENGTH).ok()?;
        state.enable_pilots(if roster.includes_scripted() {
            ClockTankBrainMode::Mix
        } else {
            ClockTankBrainMode::Neural
        });
        Some(Box::new(Self {
            roster,
            seed,
            seats: [None, None],
            sensor,
            observation: CreatureObservation::default(),
        }))
    }

    pub(super) fn reset(&mut self) {
        self.seats = [None, None];
    }

    pub(super) fn caption(&self, slot: usize) -> Option<&str> {
        Some(&self.seats[slot].as_ref()?.caption)
    }

    pub(super) fn status(&self, slot: usize) -> Option<(&str, u64)> {
        let seat = self.seats[slot].as_ref()?;
        Some((seat.driver.slug(), seat.decisions))
    }

    pub(super) fn decide(&mut self, state: &ScorchedState) -> [Option<TankControls>; 2] {
        if state.tick == 0 {
            self.reset();
        }
        std::array::from_fn(|slot| {
            if !state.pilot_seat(slot) {
                self.seats[slot] = None;
                return None;
            }
            let mixed = state.pilot_mode() == Some(ClockTankBrainMode::Mix);
            let Some(pick) = self.roster.select_with_mix(self.seed, slot as u64, mixed) else {
                self.seats[slot] = None;
                return None;
            };
            // Keep the pilots on the results screen without another inference.
            if !state.fighting() {
                return self.seats[slot].as_ref().map(|_| TankControls::default());
            }
            let (health, _, _, shots) = state.tank_summary(slot);
            let seat = self.seats[slot].get_or_insert_with(|| {
                let driver = self.roster.drivers()[pick].clone_fresh();
                // Keep the end of a long slug so island numbers remain visible.
                let slug = driver.slug();
                let len = slug.chars().count();
                let caption = if len > 16 {
                    format!(
                        "{}…{}",
                        slug.chars().take(9).collect::<String>(),
                        slug.chars().skip(len - 6).collect::<String>()
                    )
                } else {
                    slug.to_owned()
                };
                Pilot {
                    driver,
                    caption,
                    previous: TankControls::default(),
                    history: TankHistory::taking_over(shots),
                    decisions: 0,
                }
            });
            let (shot_age, hit_age) = seat.history.sample(state.tick, Some((shots, health)));
            state
                .tank_observation_into(
                    slot,
                    seat.previous,
                    shot_age,
                    hit_age,
                    &self.sensor,
                    &mut self.observation,
                )
                .ok()?;
            let mut controls = seat.driver.decide_tank(&self.observation);
            if !state.config.cpu_driving {
                controls.drive_milli = 0;
            }
            seat.previous = controls;
            seat.decisions += 1;
            Some(controls)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ClientScenario, ScorchedClient, Viewport, launch_state};
    use super::*;
    use engine_agent::creature_brains::{CreatureBrainEntry, CreatureBrainOrigin, save_compressed};
    use engine_common::{CreatureTask, brain_controls::BrainBinding};
    use scenario_scorched_earth::{Command, ScorchedAction, SeatControls};
    use spacewars_ai::c3::C3Genome;
    use std::time::Duration;

    const TICK: Duration = Duration::from_nanos(16_666_667);

    fn save_tank(path: &Path, slug: &str, seed: u64) {
        let genome = C3Genome::random_for_binding(seed, 0, BrainBinding::tank());
        let entry = CreatureBrainEntry::new(
            slug,
            CreatureBrainOrigin {
                name: slug.into(),
                task: CreatureTask::ClockTank,
                source_run_id: None,
                generation: None,
                recipe: None,
                notes: None,
            },
            genome,
        )
        .unwrap();
        save_compressed(path, &entry, false).unwrap();
    }

    fn client(path: &Path, spec: &str, seed: u64) -> ScorchedClient {
        let mut state = launch_state(seed, None);
        let mut settings = Settings::default();
        settings.creature_brains.clock_tank_brain = Some(spec.into());
        let pilots = TankPilots::load(&mut state, &settings, seed, Some(path));
        ScorchedClient {
            state,
            pilots,
            profile: None,
        }
    }

    fn command(scene: &mut ScorchedClient, command: Command) {
        scene.step(&[ScorchedAction::Command(command).encode()], TICK);
    }

    fn labels(scene: &ScorchedClient) -> Vec<String> {
        let viewport = Viewport::new(800., 480.);
        let frames = scene.render_frames(viewport);
        crate::render::raster_text_overlay(&frames, viewport, scene.frame_layout())
            .into_iter()
            .map(|item| item.text.to_string())
            .collect()
    }

    #[test]
    fn pine_duel_loads_two_saved_clock_tanks_and_replays_from_fresh_memory() {
        let dir = tempfile::tempdir().unwrap();
        save_tank(dir.path(), "birch", 41);
        save_tank(dir.path(), "cedar", 83);
        let mut scene = client(dir.path(), "neural", 42);
        scene.step(&[], TICK);
        let diag = scene.runtime_diagnostics();
        assert!(diag.contains("scorched_t1_brain=human\n"));
        assert!(diag.contains("scorched_t2_brain=cedar\n"));
        assert!(labels(&scene).iter().any(|s| s == "NN · 100"));
        assert!(labels(&scene).iter().any(|s| s == "cedar"));
        command(&mut scene, Command::Demo);
        scene.reset_round();
        let mut first_run = None;
        for _ in 0..2 {
            for _ in 0..90 {
                scene.step(&[], TICK);
            }
            let pilots = scene.pilots.as_ref().unwrap();
            assert_eq!(pilots.status(0), Some(("birch", 90)));
            assert_eq!(pilots.status(1), Some(("cedar", 90)));
            for seat in pilots.seats.iter().flatten() {
                assert_eq!(seat.driver.invalid_decisions(), 0);
            }
            assert_eq!(
                labels(&scene)
                    .iter()
                    .filter(|s| s.starts_with("NN ·"))
                    .count(),
                2
            );
            let hash = scene.state.observation_hash();
            assert_eq!(*first_run.get_or_insert(hash), hash);
            scene.step(&[], Duration::ZERO);
            assert_eq!(
                scene.pilots.as_ref().unwrap().status(1),
                Some(("cedar", 90))
            );
            scene.reset_round();
        }
    }

    #[test]
    fn mix_can_switch_to_neural_and_yields_to_local_and_remote_players() {
        let dir = tempfile::tempdir().unwrap();
        save_tank(dir.path(), "pine", 41);
        let mut scene = client(dir.path(), "mix", 42);
        command(&mut scene, Command::Demo);
        assert_eq!(scene.pilots.as_ref().unwrap().status(0), Some(("pine", 1)));
        assert_eq!(scene.pilots.as_ref().unwrap().status(1), None);
        command(&mut scene, Command::CpuAim);
        let pilots = scene.pilots.as_ref().unwrap();
        assert_eq!(pilots.status(0), Some(("pine", 1)));
        assert_eq!(pilots.status(1), Some(("pine", 1)));
        assert!(labels(&scene).iter().any(|s| s == "Neural"));
        command(&mut scene, Command::Demo);
        assert_eq!(scene.pilots.as_ref().unwrap().status(0), None);
        assert_eq!(scene.pilots.as_ref().unwrap().status(1), Some(("pine", 2)));
        command(&mut scene, Command::CpuDrive);
        assert_eq!(
            scene.pilots.as_ref().unwrap().seats[1]
                .as_ref()
                .unwrap()
                .previous
                .drive_milli,
            0
        );
        let join = ScorchedAction::SeatControls {
            player: 1,
            controls: SeatControls {
                aim: 1.,
                ..Default::default()
            },
        }
        .encode();
        scene.step(&[join], TICK);
        assert!(
            scene
                .pilots
                .as_ref()
                .unwrap()
                .seats
                .iter()
                .all(Option::is_none)
        );
        command(&mut scene, Command::Demo);
        assert!(scene.state.config.two_player);
        for slot in 0..2 {
            assert_eq!(
                scene.pilots.as_ref().unwrap().status(slot),
                Some(("pine", 1))
            );
        }
        command(&mut scene, Command::Demo);
        assert!(
            scene
                .pilots
                .as_ref()
                .unwrap()
                .seats
                .iter()
                .all(Option::is_none)
        );
        assert!(scene.hand_seat_to_bot(1));
        scene.step(&[], TICK);
        assert_eq!(scene.pilots.as_ref().unwrap().status(1), Some(("pine", 1)));
        let mut remote: [Option<String>; scenario_spacewars::MAX_SPACEWARS_SEATS] =
            Default::default();
        remote[1] = Some("Guest".into());
        scene.configure_remote_seats(vec![0], remote);
        assert!(labels(&scene).iter().any(|s| s.starts_with("Guest ·")));
        command(&mut scene, Command::Demo);
        assert_eq!(scene.pilots.as_ref().unwrap().status(1), Some(("pine", 1)));
        command(&mut scene, Command::Demo);
        assert!(labels(&scene).iter().any(|s| s.starts_with("Guest ·")));
        assert!(scene.hand_seat_to_bot(1));
        command(&mut scene, Command::Course);
        assert!(scene.state.pilot_mode().is_none());
        assert!(
            scene
                .pilots
                .as_ref()
                .unwrap()
                .seats
                .iter()
                .all(Option::is_none)
        );
    }

    #[test]
    fn permanent_trials_skip_a_compatible_roster() {
        let dir = tempfile::tempdir().unwrap();
        save_tank(dir.path(), "pine", 41);
        for trial in ["evergreen", "moss", "grass", "ridge"] {
            let mut state = launch_state(42, Some(trial));
            assert!(
                TankPilots::load(&mut state, &Settings::default(), 42, Some(dir.path())).is_none(),
                "{trial}"
            );
        }
    }

    #[test]
    fn unavailable_and_scripted_brains_preserve_the_original_cpu_and_button_cycle() {
        let dir = tempfile::tempdir().unwrap();
        for spec in ["no-such-tank", "scripted", "neural"] {
            let mut scene = client(dir.path(), spec, 7);
            assert!(scene.pilots.is_none());
            let mut reference = launch_state(7, None);
            for _ in 0..6 {
                command(&mut scene, Command::CpuAim);
                reference.command(Command::CpuAim);
                <scenario_scorched_earth::ScorchedScenario as engine_common::Scenario>::step(
                    &mut reference,
                    &[],
                    TICK,
                );
                assert_eq!(scene.state.observation_hash(), reference.observation_hash());
            }
        }
    }
}
