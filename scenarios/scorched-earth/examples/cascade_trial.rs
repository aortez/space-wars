//! Repeat the same upper cut with each combination of receiver effects.
//! Event ticks start at one after settling. Zero means no such event.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario, ScorchedState,
    driving_lab,
};
use std::time::Duration;

fn run(mode: u8, burn: u32) {
    let mut s = ScorchedState::terrain_trial(Landscape::Cascade, 7);
    for _ in 0..mode {
        s.command(Command::Strength);
    }
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut events = [0; 4];
    let mut on_failure = 0.;
    for tick in 1..=840 {
        let action = ScorchedAction::Controls(Controls {
            fire: tick <= burn,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[action], dt);
        let r = s.support_report().unwrap();
        let c = s.cascade_report().unwrap();
        assert!(!r.refused && r.ratio.is_finite() && c.refused == 0);
        assert!(c.fracture_kj + c.ejection_kj <= c.received_kj + 0.001);
        if events[3] == 0 && c.secondary_tonnes > 0. {
            on_failure = c.carried_tonnes;
        }
        for (at, event) in events.iter_mut().zip([
            r.detached > 0 || s.lasers().unwrap()[0].detached > 0,
            c.lower_hits > 0,
            c.lower_damage > 0,
            c.secondary_tonnes > 0.,
        ]) {
            if event && *at == 0 {
                *at = tick;
            }
        }
        if tick % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let c = s.cascade_report().unwrap();
    let r = s.support_report().unwrap();
    let g = s.lasers().unwrap()[0];
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let d = s.dust_report().unwrap();
    assert_eq!((s.shots, s.impacts), (0, 0));
    let [drop, hit, crack, fall] = events;
    println!(
        "{mode} {burn} {drop} {hit} {crack} {fall} {:.5} {:.5} {:.5} {:.2} {} {} {} {:.5} {:.5} {:.5} {} {} {:.2} {} {:.3} {:.5} {:.5} {:.5} {} {} {total}",
        c.first_speed,
        c.first_received_kj,
        on_failure,
        c.secondary_tonnes,
        c.hits,
        c.lower_damage,
        c.lower_shed,
        c.received_kj,
        c.fracture_kj,
        c.ejection_kj,
        c.cracked,
        c.released,
        r.detached_tonnes,
        g.cuts,
        g.charge_kj,
        tank.health,
        tank.position[0],
        tank.position[1],
        d.packets,
        d.packed_cells,
    );
}

fn main() {
    println!(
        "Mode Burn Drop Hit Bend Fall Speed First_kJ Load_t Lower_t Hits Damage Shed Bank_kJ Break_kJ Kick_kJ Cracked Released Bending_t Cuts Charge_kJ HP X Y Grains Packed Initial"
    );
    for burn in [28, 30, 60] {
        for mode in 0..4 {
            run(mode, burn);
        }
    }
}
