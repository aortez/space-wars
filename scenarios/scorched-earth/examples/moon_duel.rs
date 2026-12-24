//! Paired runs of the Moon trial, using ordinary controller input.
//! Pass --trace to sample each half second as well as the final state.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, Landscape, ScorchedAction, ScorchedScenario, ScorchedState, Site,
    planet::Arena::{self, *},
};
use std::time::Duration;

fn step(s: &mut ScorchedState, fire: bool, drive: f32) {
    let act = ScorchedAction::Controls(Controls {
        fire,
        drive,
        ..Default::default()
    })
    .encode();
    ScorchedScenario::step(s, &[act], Duration::from_nanos(16_666_667));
}

struct Run {
    name: &'static str,
    arena: Arena,
    pulses: u32,
    select: u32,
    drive: f32,
    stop: u32,
}

fn run(case: Run, trace: bool) {
    let mut s = ScorchedState::terrain_trial(Landscape::Demolition(Site::Moon(case.arena)), 7);
    let initial = s.audit().unwrap().initial;
    for _ in 0..90 {
        step(&mut s, false, 0.);
    }
    for t in 1..=720 {
        if t == case.select {
            s.command(Command::Select);
        }
        let drive = if t > case.select && t < case.stop {
            case.drive
        } else {
            0.
        };
        step(&mut s, t <= case.pulses, drive);
        if t % 30 != 0 {
            continue;
        }
        assert_eq!(s.audit().unwrap().initial, initial);
        let b = s.demolition_report().unwrap();
        let r = s.response_report().unwrap();
        assert!(!r.refused && !b.refused);
        if !trace && t < 720 {
            continue;
        }
        let p = s.press_report().unwrap();
        let d = s.dust_report().unwrap();
        let a = s.moon_tank(0);
        let z = s.moon_tank(1);
        let laser = s.lasers().unwrap()[0];
        println!(
            "{} {t} {initial} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} {} {} {:.2} {} {} {} {:.3} {:.3} {:.1} {:.1} {} {}",
            case.name,
            a.position.x,
            a.position.y,
            z.position.x,
            z.position.y,
            s.tank_summary(0).0,
            s.tank_summary(1).0,
            p.integrity,
            laser.cuts,
            r.released,
            laser.detached_tonnes + r.detached_tonnes,
            d.landing_cells,
            b.damage,
            b.breaks,
            b.peak,
            b.borne,
            p.peak_kn,
            p.peak_steady_kn,
            d.packets,
            d.packed_cells
        );
    }
}

fn main() {
    let trace = std::env::args().any(|a| a == "--trace");
    println!(
        "case tick cells x1 y1 x2 y2 hp1 hp2 frame2 cuts blasted freed_t chips wear splits peak load_t peak_kN steady_kN fines packed"
    );
    for (name, arena, pulses, select, drive, stop) in [
        ("Crag", Crag, 1, 2, 0., 485),
        ("Dodge", Crag, 1, 2, 1., 485),
        ("Score", Ledge, 19, 21, 0., 215),
        ("Ledge", Ledge, 20, 21, 0., 215),
        ("Escape", Ledge, 20, 21, 1., 215),
        ("Span", Bridge, 0, 1, -1., 355),
        ("Causeway", Crossing, 0, 30, -1., 355),
        ("Breach", Crossing, 1, 30, -1., 355),
        ("Pit", Spire, 0, 170, -1., 550),
        ("Spire", Spire, 1, 170, -1., 550),
    ] {
        run(
            Run {
                name,
                arena,
                pulses,
                select,
                drive,
                stop,
            },
            trace,
        );
    }
}
