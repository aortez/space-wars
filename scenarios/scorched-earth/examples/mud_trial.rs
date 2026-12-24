//! Drive into the settled deposit after the same shell and pour in each valley.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario, ScorchedState,
    driving_lab,
};
use std::time::Duration;

const SHOT: i32 = 480;
const DRIVE: i32 = SHOT + 540;

fn run(angle: u16, mud: bool, debris: bool) {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    s.command(Command::Strength);
    if mud {
        s.command(Command::Mud);
    }
    if debris {
        s.command(Command::Debris);
    }
    let mut peak = 0.0_f64;
    let mut wet = None;
    let mut start = 0.;
    let mut at_two = 0.;
    let mut before = 0;
    let x = |s: &ScorchedState| driving_lab::snapshot(s, 1, -1.).position[0];
    for tick in -90..DRIVE + 300 {
        if tick == SHOT {
            s.command(Command::Select);
            for _ in 0..(angle - 19) / 3 {
                s.command(Command::AimUp);
            }
        }
        let action = ScorchedAction::Controls(Controls {
            fire: (0..192).contains(&tick) || tick == SHOT,
            drive: if tick >= DRIVE { -1. } else { 0. },
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(
            &mut s,
            &[action],
            Duration::from_secs_f64(1. / f64::from(FIXED_HZ)),
        );
        let w = s.flood_report().unwrap();
        w.audit().unwrap();
        peak = peak.max(s.debris_displaced().unwrap_or_default());
        if w.immersed[1] > 0. {
            wet.get_or_insert(tick + 1 - SHOT);
        }
        if (tick + 1) % 30 == 0 {
            s.audit().unwrap();
        }
        if tick + 1 == DRIVE {
            start = x(&s);
            before = s.mud_report().unwrap_or_default().churned[1];
        }
        if tick + 1 == DRIVE + 120 {
            at_two = start - x(&s);
        }
    }
    assert_eq!((s.shots, s.impacts), (1, 1));
    let churned = s.mud_report().unwrap_or_default().churned[1] - before;
    let end = s.sediment_report().unwrap();
    println!(
        "{angle:2} {mud:5} {debris:5} {:3} {peak:7.4} {at_two:7.4} {:7.4} {churned:3} {:3} {:3}",
        wet.expect("the wave reaches P2"),
        start - x(&s),
        end.eroded_cells,
        end.packed_cells,
    );
}

fn main() {
    println!("°  Mud   Debris Wet Peak_m³   2s_m    5s_m Lifts Cut Packed");
    for angle in [37, 19, 28] {
        for debris in [false, true] {
            for mud in [false, true] {
                run(angle, mud, debris);
            }
        }
    }
}
