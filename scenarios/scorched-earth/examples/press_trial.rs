//! Cut one cell above P2. Compare block widths, props, position and driving.
//! Ticks start at one after settling. Zero means an event did not occur.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Formation, Landscape, Press, ScorchedAction, ScorchedScenario,
    ScorchedState, driving_lab,
};
use std::time::Duration;

fn run(scene: Landscape, pulses: u32, high: bool, drive: i32) {
    let mut s = ScorchedState::terrain_trial(scene, 7);
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    if high {
        s.command(Command::AimUp);
    }
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut events = [0; 6];
    let ticks = if matches!(scene, Landscape::Seam(_)) {
        1200
    } else if drive != 0 {
        720
    } else {
        600
    };
    for tick in 1..=ticks {
        if drive != 0 && tick == 21 {
            s.command(Command::Select);
        }
        let action = ScorchedAction::Controls(Controls {
            drive: if (22..22 + drive.unsigned_abs()).contains(&tick) {
                drive.signum() as f32
            } else {
                0.
            },
            fire: tick <= pulses,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[action], dt);
        let p = s.press_report().unwrap();
        for (at, event) in events.iter_mut().zip([
            s.lasers().unwrap()[0].detached_tonnes > 5.,
            p.load.is_some_and(|l| l.roof_kn.min(l.underside_kn) > 1.),
            p.impact_kj > 0.,
            p.steady_kj > 0.,
            p.integrity <= 0.,
            s.tank_summary(1).0 <= 0.,
        ]) {
            if *at == 0 && event {
                *at = tick;
            }
        }
        assert!(!s.response_report().unwrap().refused);
        if tick % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let gun = s.lasers().unwrap()[0];
    let r = s.press_report().unwrap();
    let p2 = driving_lab::snapshot(&s, 1, 1.);
    let sample = r.load.expect("last frame reading");
    let mode = match scene {
        Landscape::Press(p) => p.label(),
        _ => "Seam",
    };
    print!("{mode} {pulses} {} {drive} {total}", u8::from(high));
    for t in events {
        print!(" {t}");
    }
    for v in [
        s.tank_summary(0).1,
        gun.charge_kj,
        gun.cuts as f32,
        gun.detached_tonnes,
        p2.health,
        p2.position[0],
        p2.position[1],
        p2.pitch_degrees,
        r.integrity,
        r.armor,
        r.impact_kj,
        r.steady_kj,
        r.peak_kn,
        r.peak_steady_kn,
        sample.roof_kn,
        sample.underside_kn,
    ] {
        print!(" {v:.6}");
    }
    println!();
}
fn main() {
    use Press::*;
    println!(
        "scene pulses high drive_ticks cells drop squeeze impact yield buckle out angle charge_kJ cuts tonnes health x y pitch frame armor impact_kJ steady_kJ peak_kN steady_peak_kN roof_kN underside_kN"
    );
    run(Landscape::Seam(Formation::Clay), 1, false, 0);
    for mode in [Light, Heavy, Prop, Braced, Offset] {
        for (pulses, high) in [(19, false), (20, false), (20, true)] {
            run(Landscape::Press(mode), pulses, high, 0);
        }
    }
    for drive in [-420, 699, 420] {
        for mode in [Heavy, Rolling] {
            run(Landscape::Press(mode), 20, false, drive);
        }
    }
}
