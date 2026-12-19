//! Compare the same shot across buried strata, then repeat on a hard band.
//! Ticks start at one after settling. Pass --trace to include every crack
//! step and the final mass and pose of each piece in the same body order.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, Outcrop, ScorchedAction, ScorchedScenario,
    ScorchedState, driving_lab,
};
use std::time::Duration;

fn run(kind: Outcrop, power: u32, repeat: bool, trace: bool) {
    let mut s = ScorchedState::terrain_trial(Landscape::Faults(kind), 7);
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    match power {
        31 => s.command(Command::PowerDown),
        33 => s.command(Command::PowerUp),
        _ => {}
    }
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut out = 0;
    let mut hit = [0.; 2];
    for tick in 1..=360 {
        let act = ScorchedAction::Controls(Controls {
            fire: tick == 1 || repeat && tick == 100,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[act], dt);
        if let Some(event) = s.impact_events().first() {
            hit = [event.point.x, event.point.y];
        }
        if out == 0 && s.tank_summary(1).0 <= 0. {
            out = tick;
        }
        let f = s.fault_report().unwrap();
        assert!(!f.refused && !s.response_report().unwrap().refused);
        assert!((f.reserved - f.spent - f.pending - f.dissipated).abs() < 0.001);
        if tick % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let f = s.fault_report().unwrap();
    let p = s.press_report().unwrap();
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let d = s.dust_report().unwrap();
    let at = |t: u64| t.saturating_sub(90);
    print!(
        "{kind:?} {power} {} {total} {} {}",
        s.shots,
        s.impacts,
        at(f.hit)
    );
    for t in [f.release, f.landing, f.split] {
        print!(" {}", at(t));
    }
    print!(
        " {} {} {} {} {} {out}",
        f.count,
        s.fault_pieces().count(),
        d.landing_cells,
        d.produced_cells,
        d.packed_cells
    );
    for v in [
        hit[0],
        hit[1],
        f.released_tonnes,
        f.split_tonnes,
        f.input,
        f.reserved,
        f.spent,
        f.dissipated,
        f.pending,
        f.branch_kj,
        tank.health,
        tank.position[0],
        tank.position[1],
        p.integrity,
        p.armor,
        p.impact_kj,
        p.steady_kj,
    ] {
        print!(" {v:.6}");
    }
    println!();
    if trace {
        for j in &f.steps {
            println!(
                "  step {} {:.6} {:.6} {} {} {} {} {:.6}",
                at(j.tick),
                j.x,
                j.y,
                j.material.0,
                u8::from(j.landing),
                u8::from(j.branch),
                u8::from(j.removed),
                j.spent
            );
        }
        for (m, c, a) in s.fault_pieces() {
            println!("  body {m:.6} {:.6} {:.6} {a:.6}", c.x, c.y);
        }
    }
}
fn main() {
    let trace = std::env::args().any(|s| s == "--trace");
    println!(
        "outcrop speed shots cells impacts hit freed landing split steps pieces chips fines packed out last_x last_y freed_t split_t input_kJ reserve_kJ spent_kJ dissipated_kJ pending_kJ branch_kJ hp x y frame armor impact_kJ steady_kJ"
    );
    for power in [32, 31, 33] {
        for kind in [
            Outcrop::Right,
            Outcrop::Left,
            Outcrop::Plain,
            Outcrop::Band,
            Outcrop::Tooth,
            Outcrop::Flat,
            Outcrop::Lens,
        ] {
            run(kind, power, false, trace);
            if kind == Outcrop::Band {
                run(kind, power, true, trace);
            }
        }
    }
}
