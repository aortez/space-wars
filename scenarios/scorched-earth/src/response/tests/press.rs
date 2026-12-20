use super::*;

fn cut(mode: Press, pulses: usize, ticks: usize, drive: bool) -> ScorchedState {
    let mut s = ready(Landscape::Press(mode));
    let total = s.audit().unwrap().initial;
    for t in 1..=ticks {
        if drive && t == 21 {
            s.command(Command::Select);
        }
        step(&mut s, t <= pulses, if drive && t >= 22 { 1. } else { 0. });
        assert!(!s.response_report().unwrap().refused);
        let r = s.press_report().unwrap();
        assert!(((1. - r.integrity) * 1280. - r.steady_kj - r.impact_kj).abs() < 0.01);
    }
    assert_eq!(s.audit().unwrap().initial, total);
    s
}

#[test]
fn the_last_pulse_releases_the_load_and_only_the_heavier_block_buckles_the_frame() {
    let held = cut(Press::Heavy, 19, 120, false);
    assert_eq!(held.lasers().unwrap()[0].cuts, 0);
    assert_eq!(held.press_report().unwrap().peak_kn, 0.);
    let light = cut(Press::Light, 20, 600, false);
    let heavy = cut(Press::Heavy, 20, 600, false);
    for (s, mass) in [(&light, 241.), (&heavy, 321.)] {
        let gun = s.lasers().unwrap()[0];
        assert_eq!(gun.cuts, 1);
        assert!((gun.detached_tonnes - mass).abs() < 0.001);
        let r = s.press_report().unwrap();
        assert_eq!((r.armor, r.impact_kj), (100., 0.));
        assert!(r.peak_kn > PressReport::YIELD_KN);
    }
    let a = light.press_report().unwrap();
    let b = heavy.press_report().unwrap();
    assert!(a.peak_steady_kn < PressReport::YIELD_KN && b.peak_steady_kn > PressReport::YIELD_KN);
    assert_eq!((a.integrity, b.integrity), (1., 0.));
    assert_eq!(
        (light.tank_summary(1).0, heavy.tank_summary(1).0),
        (100., 0.)
    );
    assert!(b.load.unwrap().window.unwrap().work_kj > 0.);
}

#[test]
fn support_and_position_change_the_result_at_the_same_mass() {
    for (mode, intact) in [
        (Press::Prop, false),
        (Press::Offset, true),
        (Press::Braced, true),
    ] {
        let s = cut(mode, 20, 260, false);
        assert!((s.lasers().unwrap()[0].detached_tonnes - 321.).abs() < 0.001);
        assert_eq!(s.press_report().unwrap().integrity == 1., intact);
        assert_eq!(s.tank_summary(1).0 > 0., intact);
    }
}

#[test]
fn ignoring_unloaded_points_changes_work_without_changing_wheel_motion() {
    let current = cut(Press::Heavy, 20, 300, true);
    let trial = cut(Press::Rolling, 20, 300, true);
    assert_eq!(position(&current, 1), position(&trial, 1));
    assert!(position(&trial, 1).x > 8.);
    let a = current.press_report().unwrap();
    let b = trial.press_report().unwrap();
    assert_eq!(a.peak_kn, b.peak_kn);
    assert_eq!((a.steady_kj, b.impact_kj), (0., 0.));
    assert!(b.steady_kj > 0. && b.integrity > 0.);
    let parked = cut(Press::Rolling, 20, 120, false);
    assert_eq!(parked.press_report().unwrap().integrity, 0.);
}

#[test]
fn changing_the_rig_clears_the_last_reading_and_keeps_the_trial_opt_in() {
    let mut s = cut(Press::Heavy, 20, 120, false);
    for mode in [
        Press::Light,
        Press::Prop,
        Press::Offset,
        Press::Braced,
        Press::Rolling,
        Press::Heavy,
    ] {
        s.command(Command::Strength);
        s.command(Command::Reset);
        assert_eq!(s.response.as_ref().unwrap().scene, Landscape::Press(mode));
        let r = s.press_report().unwrap();
        assert!(r.load.is_none());
        assert_eq!((r.integrity, r.steady_kj, r.impact_kj), (1., 0., 0.));
        assert!(s.lasers().unwrap()[0].enabled);
        assert!(s.water().is_none() && s.support_report().is_none());
    }
    s.command(Command::Demo);
    assert!(s.fracture_report().is_some());
    s.command(Command::Demo);
    assert!(s.fault_report().is_some() && s.fracture_report().is_none());
    s.command(Command::Demo);
    assert!(s.fault_report().is_none() && s.crossing_report().is_some());
    s.command(Command::Demo);
    assert!(s.crossing_report().is_none() && s.demolition_report().is_some());
    s.command(Command::Demo);
    assert_eq!(s.arena(), Some(planet::Arena::Crag));
    assert_eq!(s.demolition_report().unwrap().breaks, 0);
    s.command(Command::Demo);
    assert!(s.demolition_report().is_none());
    assert!(s.press_report().is_none());
}
