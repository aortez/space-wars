//! Compare the last pulse, the direction of the cut and the time to move.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, Laser, ScorchedAction, ScorchedScenario, ScorchedState,
    driving_lab,
};
use std::time::Duration;

fn run(angle: i32, burn: i32, delay: Option<i32>) {
    let mut s = ScorchedState::terrain_trial(Landscape::Quarry, 7);
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    for _ in 0..(angle - 14).abs() / 3 {
        s.command(if angle > 14 {
            Command::AimUp
        } else {
            Command::AimDown
        });
    }
    let mass = s.audit().unwrap().initial;
    let mut detached = 0;
    let mut out = 0;
    for tick in 0..480 {
        if delay.is_some() && tick == burn {
            s.command(Command::Select);
        }
        let drive = if delay.is_some_and(|d| (burn + d..burn + 180).contains(&tick)) {
            1.
        } else {
            0.
        };
        let action = ScorchedAction::Controls(Controls {
            drive,
            fire: tick < burn,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[action], dt);
        let g = s.lasers().unwrap()[0];
        if detached == 0 && g.detached > 0 {
            detached = tick + 1;
        }
        if out == 0 && s.tank_summary(1).0 <= 0. {
            out = tick + 1;
        }
        assert!(
            g.charge_kj >= 0.
                && g.charge_kj + g.fracture_kj + g.ejection_kj <= Laser::CAPACITY_KJ + 0.001
        );
        if (tick + 1) % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, mass);
        }
    }
    let g = s.lasers().unwrap()[0];
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let d = s.dust_report().unwrap();
    assert_eq!((s.shots, s.impacts), (0, 0));
    println!(
        "{angle} {burn} {} {} {:.3} {:.4} {:.4} {detached} {:.2} {out} {:.4} {:.4} {} {} {} {mass}",
        delay.unwrap_or(-1),
        g.cuts,
        g.charge_kj,
        g.fracture_kj,
        g.ejection_kj,
        g.detached_tonnes,
        tank.health,
        tank.position[0],
        d.packets,
        d.packed_cells,
        d.landing_cells
    );
}
fn main() {
    println!(
        "Angle Pulses DelayTicks Cuts Charge_kJ Fracture_kJ Ejection_kJ FirstDrop Slab_t Out P2_HP P2_X Packets Packed Landing Initial"
    );
    for (angle, burn) in [(5, 80), (11, 100), (14, 120)] {
        run(angle, burn - 1, None);
        run(angle, burn, None);
    }
    for angle in [8, 11, 20] {
        run(angle, 120, None);
    }
    for delay in [15, 30, 45] {
        run(14, 120, Some(delay));
    }
}
