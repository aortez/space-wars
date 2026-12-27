//! Paired headless runs through the same registration, pilots, survey budgets
//! and simulation as a local match. No trainer or model selection.
use super::*;
use engine_common::SpacewarsController::{
    DestinationBot, PlannerBot, RecoveryBot, RuleBot, ValueBot,
};
use scenario_spacewars::surface_sortie::LandingPhase;

const PAIRS: &[(usize, u64)] = &[(0, 7), (1, 11), (2, 42), (3, 2), (4, 0)];

#[test]
#[ignore = "paired wind qualification, including the two longer flights"]
fn paired_wind_matches() {
    run_pairs(60, PAIRS, Trial::Wind);
    run_pairs(180, &[(2, 42), (3, 2)], Trial::Wind);
}

#[test]
#[ignore = "paired atmosphere qualification, five one-minute matches per setting"]
fn paired_atmosphere_matches() {
    run_pairs(60, PAIRS, Trial::Air);
}

#[test]
#[ignore = "three-minute runs for the two slower pairings"]
fn paired_atmosphere_matches_extended() {
    run_pairs(180, &[(2, 42), (3, 2)], Trial::Air);
}

#[test]
#[ignore = "paired steady and stormy flights through the normal host"]
fn paired_storm_matches() {
    run_pairs(60, PAIRS, Trial::Storms);
    run_pairs(180, &[(2, 42), (3, 2)], Trial::Storms);
}

#[derive(Clone, Copy, PartialEq)]
enum Trial {
    Air,
    Wind,
    Storms,
}

fn run_pairs(seconds: u32, pairs: &[(usize, u64)], trial: Trial) {
    let controllers = [RuleBot, PlannerBot, DestinationBot, ValueBot, RecoveryBot];
    for &(i, seed) in pairs {
        for enabled in [false, true] {
            let mut settings = Settings::default();
            settings.spacewars.player_1_controller = controllers[i];
            settings.spacewars.player_2_controller = controllers[(i + 1) % controllers.len()];
            settings.spacewars_match.time_limit_seconds = seconds;
            settings.spacewars_match.atmospheres = trial != Trial::Air || enabled;
            settings.spacewars_match.wind =
                trial == Trial::Storms || (trial == Trial::Wind && enabled);
            settings.spacewars_match.storms = trial == Trial::Storms && enabled;
            let mut client = MATCH_REGISTRATION
                .create(
                    seed,
                    &settings,
                    Viewport::new(800., 480.),
                    ScenarioStartMode::Normal,
                )
                .unwrap();
            let host = client
                .as_any_mut()
                .downcast_mut::<MaterialMissionClientScenario>()
                .unwrap();
            let mut timings = Vec::new();
            let mut flown = [false; 2];
            let mut landed = [false; 2];
            let mut in_air = [0; 2];
            let mut trace = Vec::new();
            for tick in 0..=seconds * 60 {
                if host.is_game_over() {
                    break;
                }
                let sensed = host.sense();
                timings.push(sensed.elapsed.as_micros());
                host.sensed = Some(sensed);
                host.step(&[], Duration::from_nanos(16_666_667));
                let state = &host.sortie.state;
                assert_eq!(state.last_step_metrics().drag.rejected, 0);
                if tick % 15 != 0 {
                    continue;
                }
                for seat in 0..2 {
                    let p = state.pilot_observation(seat, None);
                    let planet = &p.planet;
                    let altitude =
                        (p.ship.position - planet.motion.position).length() - planet.radius;
                    if altitude > 40. {
                        flown[seat] = true;
                    }
                    if flown[seat] && p.landing.phase == LandingPhase::Landed {
                        landed[seat] = true;
                    }
                    assert_eq!(p.atmosphere.is_some(), settings.spacewars_match.atmospheres);
                    if p.atmosphere.as_ref().is_some_and(|air| air.density > 0.) {
                        in_air[seat] += 1;
                    }
                    if tick % 300 == 0 {
                        let t = host.pilots[seat].telemetry();
                        trace.push(format!(
                            "{}:{}:{:?}:{}:{:.0}:{:?}",
                            tick / 60,
                            seat,
                            t.goal,
                            p.planet.index,
                            altitude,
                            t.reason
                        ));
                    }
                }
            }
            timings.sort_unstable();
            let state = &host.sortie.state;
            assert_eq!(state.storms_enabled(), settings.spacewars_match.storms);
            let result = state.match_observation().unwrap();
            let seats = [0, 1].map(|seat| {
                let t = host.pilots[seat].telemetry();
                (
                    host.controller_name(seat),
                    flown[seat],
                    landed[seat],
                    in_air[seat],
                    t.completed_sorties,
                    t.completed_recoveries,
                    t.replans,
                    t.goal,
                    t.reason,
                )
            });
            println!(
                "seed={seed} enabled={enabled} profiles={:?} winds={:?} tick={} reason={:?} owned={:?} sense_p95_us={} seats={seats:?}",
                state.atmosphere_profiles(),
                state.planet_winds(),
                state.tick(),
                result.reason,
                result.owned_planets,
                timings[timings.len() * 95 / 100]
            );
            println!("{}", trace.join(" "));
            assert!(result.reason.is_some());
            assert!(flown.into_iter().all(|departed| departed));
            if matches!(seed, 7 | 11 | 0) || (trial == Trial::Storms && seconds == 180) {
                assert!(landed.into_iter().all(|arrived| arrived));
            }
        }
    }
}
