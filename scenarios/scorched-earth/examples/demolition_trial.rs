//! Settle for 90 ticks, cut at the original sight setting and let go.
//! Add --trace for the wear history and the final bodies and bearings.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Controls, Landscape, ScorchedAction, ScorchedScenario, ScorchedState, Site, driving_lab,
};
use std::time::Duration;

fn run(site: Site, hold: u64, trace: bool) {
    let mut s = ScorchedState::terrain_trial(Landscape::Demolition(site), 7);
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let start = s.demolition_report().unwrap();
    assert_eq!(start.damage, 0);
    let depth = start.depth;
    let load = start.borne;
    let mut wear = Vec::new();
    let mut damage = 0;
    let mut events = [0; 6];
    for tick in 1..=960 {
        let act = ScorchedAction::Controls(Controls {
            fire: tick <= hold,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[act], dt);
        let r = s.demolition_report().unwrap();
        let press = s.press_report().unwrap();
        for (at, event) in events.iter_mut().zip([
            s.lasers().unwrap()[0].cuts > 0,
            s.dust_report().unwrap().landing_cells > 0,
            r.breaks > 1,
            press.integrity < 1.,
            press.integrity == 0.,
            s.tank_summary(1).0 <= 0.,
        ]) {
            if *at == 0 && event {
                *at = tick;
            }
        }
        if damage != r.damage {
            damage = r.damage;
            wear.push((tick, damage, r.axis, r.borne, r.ratio));
        }
        assert!(!r.refused && !s.response_report().unwrap().refused);
        if tick % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let r = s.demolition_report().unwrap();
    let gun = s.lasers().unwrap()[0];
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let press = s.press_report().unwrap();
    let dust = s.dust_report().unwrap();
    print!("{site:?} {hold} {total} {depth} {load:.6}");
    for t in events {
        print!(" {t}");
    }
    print!(
        " {} {} {} {} {} {} {} {} {} {} {}",
        r.cracked.saturating_sub(90),
        r.split.saturating_sub(90),
        r.damage,
        r.shed,
        r.breaks,
        r.depth,
        dust.landing_cells,
        dust.produced_cells,
        dust.packed_cells,
        s.moving_terrain().count(),
        r.paths.len()
    );
    for v in [
        gun.detached_tonnes,
        r.peak,
        r.peak_load,
        r.ratio,
        r.borne,
        tank.position[0],
        tank.position[1],
        tank.pitch_degrees,
        tank.health,
        press.integrity,
        press.armor,
        press.peak_kn,
        press.peak_steady_kn,
        gun.charge_kj,
    ] {
        print!(" {v:.6}");
    }
    println!();
    if trace {
        for (t, n, [x, y], load, ratio) in wear {
            println!("  wear {t} {n} {x:.6} {y:.6} {load:.6} {ratio:.6}");
        }
        for (m, p, a) in s.moving_terrain() {
            println!("  body {m:.6} {:.6} {:.6} {a:.6}", p.x, p.y);
        }
        for path in &r.paths {
            println!(
                "  support {:.6} {:.6} {:.6} {}",
                path.point[0],
                path.point[1],
                path.tonnes,
                u8::from(path.ground)
            );
        }
    }
}

fn main() {
    let trace = std::env::args().any(|s| s == "--trace");
    println!(
        "site hold cells levels initial_t cut chips second yield buckle death crack split wear shed breaks depth hits fines packed bodies paths freed_t peak peak_t ratio carried_t x y pitch hp frame armor peak_kn steady_kn charge"
    );
    for site in [
        Site::Tower,
        Site::Vault,
        Site::Stack,
        Site::Rib,
        Site::Braced,
        Site::Crown,
        Site::Props,
    ] {
        for hold in [0, 19, 20] {
            run(site, hold, trace);
        }
    }
}
