//! Quarry. Compare an identical notch with and without progressive failure,
//! drive on a scored ledge or intact rock, then try reversing under load.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario, ScorchedState,
    driving_lab,
};
use std::time::Duration;

fn run(mode: u8, burn: u32, start: u32, drive: u32, reverse: u32) {
    let mut s = ScorchedState::terrain_trial(Landscape::Quarry, 7);
    for _ in 0..mode {
        s.command(Command::Strength);
    }
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut events = [0; 5];
    let mut peak = 0f32;
    let mut wheel_load = 0f32;
    for tick in 0..720 {
        if mode == 2 && tick + 15 == start {
            s.command(Command::Select);
        }
        let throttle = if (start..start + drive).contains(&tick) {
            1.
        } else if (start + drive..start + drive + reverse).contains(&tick) {
            -1.
        } else {
            0.
        };
        let action = ScorchedAction::Controls(Controls {
            drive: throttle,
            fire: tick < burn,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[action], dt);
        let r = s.support_report().unwrap_or_default();
        assert!(!r.refused && r.ratio.is_finite());
        peak = peak.max(r.ratio);
        wheel_load = wheel_load.max(r.tank_tonnes);
        for (at, event) in events.iter_mut().zip([
            r.ratio > 1.,
            r.damage > 0,
            r.shed > 0,
            r.detached > 0,
            s.tank_summary(1).0 <= 0.,
        ]) {
            if event && *at == 0 {
                *at = tick + 1;
            }
        }
        if (tick + 1) % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let r = s.support_report().unwrap_or_default();
    let g = s.lasers().unwrap()[0];
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let d = s.dust_report().unwrap();
    assert_eq!((s.shots, s.impacts, g.detached), (0, 0, 0));
    let [over, crack, shed, drop, out] = events;
    println!(
        "{mode} {burn} {start} {drive} {reverse} {over} {crack} {shed} {drop} {out} {:.5} {:.5} {} {} {:.2} {} {:.3} {:.5} {:.5} {:.5} {} {} {total}",
        peak,
        wheel_load,
        r.damage,
        r.shed,
        r.detached_tonnes,
        g.cuts,
        g.charge_kj,
        tank.health,
        tank.position[0],
        tank.position[1],
        d.packets,
        d.packed_cells
    );
}

fn main() {
    println!(
        "Mode Burn Start Drive Reverse Over Crack Shed Drop Out Peak Wheels_t Damage Cells Slab_t Cuts Charge_kJ HP X Y Grains Packed Initial"
    );
    for burn in [27, 28, 30] {
        for mode in [1, 0] {
            run(mode, burn, 0, 0, 0);
        }
    }
    for drive in [45, 60, 90] {
        for burn in [24, 0] {
            run(2, burn, 39, drive, 0);
        }
    }
    for drive in [120, 126, 132] {
        for reverse in [120, 0] {
            run(2, 0, 15, drive, reverse);
        }
    }
}
