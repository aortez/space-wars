//! A held laser cuts through the foot. All subsequent motion comes from
//! gravity, collision and the selected tank's normal drive controls.
//! Add --trace to include every wear step and the final terrain bodies.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, Crossing, Landscape, ScorchedAction, ScorchedScenario, ScorchedState,
    driving_lab,
};
use std::time::Duration;

fn run(mode: Crossing, change: u64, reverse: bool, trace: bool) {
    let mut s = ScorchedState::terrain_trial(Landscape::Crossing(mode), 7);
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut steps = Vec::new();
    let mut damage = 0;
    let mut released = 0;
    for tick in 1..=1100 {
        if tick == 260 {
            s.command(Command::Select);
        }
        let drive = if tick > 260 && tick < change {
            -1.
        } else if reverse && (change..change + 200).contains(&tick) {
            1.
        } else {
            0.
        };
        let act = ScorchedAction::Controls(Controls {
            fire: tick <= 20,
            drive,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[act], dt);
        let r = s.crossing_report().unwrap();
        if released == 0 && s.lasers().unwrap()[0].detached > 0 {
            released = tick;
        }
        if r.damage != damage {
            damage = r.damage;
            steps.push((tick, damage, r.axis, r.borne, r.ratio));
        }
        assert!(!r.refused && !s.response_report().unwrap().refused);
        if tick % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let r = s.crossing_report().unwrap();
    let gun = s.lasers().unwrap()[0];
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let press = s.press_report().unwrap();
    let dust = s.dust_report().unwrap();
    let rev = u8::from(reverse);
    print!("{mode:?} {change} {rev} {total} {released}");
    for t in [r.landed, r.loaded, r.cracked, r.split] {
        print!(" {}", t.saturating_sub(90));
    }
    print!(
        " {} {} {} {} {} {}",
        r.damage,
        r.shed,
        dust.landing_cells,
        dust.produced_cells,
        dust.packed_cells,
        s.moving_terrain().count()
    );
    for v in [
        gun.detached_tonnes,
        r.split_tonnes,
        r.peak,
        r.peak_load,
        r.ratio,
        r.borne,
        r.moment,
        tank.position[0],
        tank.position[1],
        tank.pitch_degrees,
        tank.health,
        press.integrity,
        press.armor,
        gun.charge_kj,
    ] {
        print!(" {v:.6}");
    }
    println!();
    if trace {
        for (t, n, [x, y], load, ratio) in steps {
            println!("  wear {t} {n} {x:.6} {y:.6} {load:.6} {ratio:.6}");
        }
        for (m, p, a) in s.moving_terrain() {
            println!("  body {m:.6} {:.6} {:.6} {a:.6}", p.x, p.y);
        }
    }
}

fn main() {
    let trace = std::env::args().any(|s| s == "--trace");
    println!(
        "rock change reverse cells cut seated wheels damage split wear shed chips fines packed bodies freed_t split_t peak peak_t ratio load_t moment x y pitch hp frame armor charge"
    );
    for mode in [
        Crossing::Upper,
        Crossing::Lower,
        Crossing::Bedrock,
        Crossing::Clay,
    ] {
        for change in [0, 1060] {
            run(mode, change, false, trace);
        }
    }
    for brake in [630, 670, 720] {
        run(Crossing::Upper, brake, false, trace);
    }
    for reverse in [625, 626, 629, 630, 651, 652] {
        run(Crossing::Lower, reverse, true, trace);
    }
}
