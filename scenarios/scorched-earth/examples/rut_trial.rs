//! Hold left, rock in reverse or simply wait for the wet bank to give way.
//! Reverse(n) applies reverse throttle for 30 ticks after n ticks of driving.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario, ScorchedState,
    driving_lab,
};
use std::time::Duration;

const SHOT: i32 = 480;
const DRIVE: i32 = 1020;

#[derive(Debug, Clone, Copy)]
enum Trial {
    Mud,
    Ruts,
    Reverse(i32),
    Debris,
    Slides,
    All,
}

fn run(trial: Trial, volume: i32, angle: i32) {
    let mut state = ScorchedState::terrain_trial(Landscape::Dam, 7);
    state.command(Command::Mud);
    if matches!(trial, Trial::Debris | Trial::Slides | Trial::All) {
        state.command(Command::Debris);
    }
    if matches!(trial, Trial::Ruts | Trial::Reverse(_) | Trial::All) {
        state.command(Command::Ruts);
    }
    if matches!(trial, Trial::Slides | Trial::All) {
        state.command(Command::Slides);
    }
    let length = if angle == 0 { 1200 } else { DRIVE + 540 };
    let x = |s: &ScorchedState| driving_lab::snapshot(s, 1, -1.).position[0];
    let mut start = 0.;
    let mut first = 0;
    let mut peak = 0f64;
    let mut wet_cuts = 0;
    let mut deepest = 0.;
    for t in -90..length {
        if angle != 0 && t == SHOT {
            state.command(Command::Select);
            for _ in 0..(angle - 19) / 3 {
                state.command(Command::AimUp);
            }
        }
        let drive = if t < DRIVE || angle == 0 {
            0.
        } else if matches!(trial, Trial::Reverse(delay) if (delay..delay+30).contains(&(t - DRIVE)))
        {
            1.
        } else {
            -1.
        };
        let action = ScorchedAction::Controls(Controls {
            drive,
            fire: (0..volume * 8).contains(&t) || (t == SHOT && angle != 0),
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(
            &mut state,
            &[action],
            Duration::from_secs_f64(1. / f64::from(FIXED_HZ)),
        );
        state.flood_report().unwrap().audit().unwrap();
        if (t + 1) % 30 == 0 {
            state.audit().unwrap();
        }
        if t + 1 == DRIVE {
            start = x(&state);
        }
        let soil = state.soil_report().unwrap_or_default();
        if first == 0 && soil.slips > 0 {
            first = t + 1;
        }
        peak = peak.max(state.debris_displaced().unwrap_or_default());
        if soil.open > 0 {
            let pool = &state.water().unwrap().pools()[0];
            let mut wet = 0;
            for p in state.wheel_cuts() {
                let x = f64::from(p.x);
                let c = pool.columns_in_range(x - 0.01, x + 0.01).next().unwrap();
                if c.surface >= f64::from(p.y) + 0.25 && c.bed <= f64::from(p.y) - 0.25 {
                    wet += 1;
                }
                deepest = f64::max(deepest, -5.75 - c.bed);
            }
            wet_cuts = wet_cuts.max(wet);
        }
    }
    let r = state.soil_report().unwrap_or_default();
    let distance = if angle == 0 { 0. } else { start - x(&state) };
    let downstream = state.flood_report().unwrap().downstream;
    assert_eq!(
        (state.shots, state.impacts),
        (u64::from(angle != 0), u64::from(angle != 0))
    );
    println!(
        "{trial:?} {volume} {angle} {distance:.5} {} {} {wet_cuts} {deepest:.2} {:.5} {first} {} {} {} {peak:.5} {downstream:.5}",
        r.dug[1], r.open, r.compressed_m3, r.slips, r.shed, r.detached
    );
}

fn main() {
    println!(
        "Trial m³ Angle Travel_m Cuts Open PeakWet BelowFloor_m Compacted_m³ FirstTick Slips Clods Slabs PeakDisplaced_m³ Downstream_m³"
    );
    for angle in [37, 19, 28] {
        for kind in [
            Trial::Mud,
            Trial::Ruts,
            Trial::Reverse(60),
            Trial::Reverse(90),
            Trial::Reverse(120),
            Trial::Debris,
            Trial::All,
        ] {
            run(kind, 24, angle);
        }
    }
    for volume in [8, 16, 24] {
        for kind in [Trial::Debris, Trial::Slides] {
            run(kind, volume, 0);
        }
    }
}
