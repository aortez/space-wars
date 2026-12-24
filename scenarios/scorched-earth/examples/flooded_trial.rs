//! The same cut with lift, displacement or scour removed in turn.
//! Event ticks start at one after settling. Zero means no such event.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario, ScorchedState,
    driving_lab,
};
use std::time::Duration;

fn run(mode: u8, burn: u32) {
    let mut s = ScorchedState::terrain_trial(Landscape::Flooded, 7);
    for _ in 0..mode {
        s.command(Command::Strength);
    }
    let dt = Duration::from_secs_f64(1. / f64::from(FIXED_HZ));
    for _ in 0..90 {
        ScorchedScenario::step(&mut s, &[], dt);
    }
    let total = s.audit().unwrap().initial;
    let mut events = [0; 6];
    for tick in 1..=1200 {
        let action = ScorchedAction::Controls(Controls {
            fire: tick <= burn,
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(&mut s, &[action], dt);
        let g = s.lasers().unwrap()[0];
        let r = s.reservoir_report().unwrap();
        let u = s.support_report().unwrap();
        let f = s.flood_report().unwrap();
        let soil = s.soil_report().unwrap();
        let dirt = s.sediment_report().unwrap();
        assert!(!u.refused && r.rejected == 0 && r.peak_torque_kn_m.is_finite());
        for (at, event) in events.iter_mut().zip([
            g.detached > 0 || u.detached > 0,
            r.wet_m3 > 0.001,
            f.downstream > 0.01,
            f.immersed[1] > 0.001,
            dirt.eroded_cells > 0,
            soil.slips > 0,
        ]) {
            if event && *at == 0 {
                *at = tick;
            }
        }
        if tick % 20 == 0 {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
    let r = s.reservoir_report().unwrap();
    let f = s.flood_report().unwrap();
    let u = s.support_report().unwrap();
    let d = s.sediment_report().unwrap();
    let b = s.soil_report().unwrap();
    let tank = driving_lab::snapshot(&s, 1, 1.);
    let g = s.lasers().unwrap()[0];
    assert_eq!((s.shots, s.impacts), (0, 0));
    let [drop, entry, spill, wet, scour, slide] = events;
    println!(
        "{mode} {burn} {drop} {entry} {spill} {wet} {scour} {slide} {:.2} {:.5} {:.5} {:.5} {:.5} {:.5} {:.5} {:.5} {:.5} {} {} {} {} {} {} {:.3} {:.5} {:.5} {:.5} {:.2} {total}",
        u.detached_tonnes + g.detached_tonnes,
        r.peak_sink_mps,
        r.peak_wet_m3,
        r.peak_lift_kn,
        r.peak_torque_kn_m,
        r.peak_displaced_m3,
        f.downstream,
        r.peak_downstream_m3,
        r.peak_immersed,
        d.eroded_cells,
        d.packed_cells,
        b.slips,
        b.detached,
        d.suspended,
        d.resting,
        g.charge_kj,
        tank.health,
        tank.position[0],
        tank.position[1],
        f.pooled
    );
}

fn main() {
    println!(
        "Mode Burn Drop Entry Spill Wet Scour Slide Slab_t Speed Wet_m3 Lift_kN Torque_kNm Displaced Downstream Peak Immersion Eroded Packed Slides Pieces Suspended Resting Charge_kJ HP X Y Water Initial"
    );
    for burn in [28, 30, 60] {
        for mode in 0..4 {
            run(mode, burn);
        }
    }
}
