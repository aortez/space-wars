use super::*;

fn fill(angle: u16) -> ScorchedState {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    s.command(Command::Strength);
    for _ in 0..90 {
        step(&mut s, false, 0.);
    }
    for i in 0..480 {
        step(&mut s, i < 192, 0.);
    }
    s.command(Command::Select);
    for _ in 0..(angle - 19) / 3 {
        s.command(Command::AimUp);
    }
    s
}

#[test]
fn the_same_settled_deposit_slows_the_drive_and_can_be_churned_then_settle_again() {
    let mut control = fill(37);
    for i in 0..540 {
        step(&mut control, i == 0, 0.);
    }
    let x = |s: &ScorchedState| s.physics.motion(s.tanks[1].body).unwrap().position.x;
    let start = x(&control);
    let balance = control.audit().unwrap();
    assert!(
        control
            .mud_patches()
            .any(|(lo, _)| (lo.x - start).abs() < 2.)
    );
    let mut mud = control.clone();
    mud.flood_mut().unwrap().enable_mud();
    let mut idle = mud.clone();
    assert_eq!(mud.sediment_report(), control.sediment_report());
    let mut airborne = 0;
    for _ in 0..120 {
        step(&mut control, false, -1.);
        step(&mut mud, false, -1.);
        step(&mut idle, false, 0.);
        airborne = airborne.max(mud.sediment_report().unwrap().suspended);
    }
    let r = mud.mud_report().unwrap();
    assert!(airborne > 0 && r.churned[1] > 0 && r.work[1] > 0.);
    assert_eq!(idle.mud_report().unwrap().churned, [0; 2]);
    assert!(x(&mud) < start && x(&mud) > x(&control) + 0.5);
    assert_eq!(mud.audit().unwrap().initial, balance.initial);
    // Pausing intentionally releases held controls. Only physics and
    // material state must be identical across that input transition.
    let before = (mud.tick, x(&mud), mud.flood_mut().unwrap().observe());
    ScorchedScenario::step(&mut mud, &[], Duration::ZERO);
    let _ = ScorchedScenario::render_frame(&mud);
    assert_eq!(
        before,
        (mud.tick, x(&mud), mud.flood_mut().unwrap().observe())
    );
    let mut other = mud.clone();
    for _ in 0..180 {
        step(&mut mud, false, 0.);
        step(&mut other, false, 0.);
    }
    assert_eq!(mud.observation_hash(), other.observation_hash());
    assert!(mud.sediment_report().unwrap().suspended < airborne);
    mud.audit().unwrap();
}

#[test]
fn debris_from_the_same_low_shot_raises_pressure_and_moves_the_front() {
    let mut control = fill(19);
    let mut coupled = control.clone();
    coupled.flood_mut().unwrap().debris = true;
    let initial = control.audit().unwrap().initial;
    let mut wet = [None; 2];
    let mut peak = 0.0_f64;
    for i in 0..240 {
        for (slot, s) in [&mut control, &mut coupled].into_iter().enumerate() {
            step(s, i == 0, 0.);
            let r = s.flood_report().unwrap();
            r.audit().unwrap();
            if r.immersed[1] > 0. {
                wet[slot].get_or_insert(i);
            }
            if i % 20 == 0 {
                assert_eq!(s.audit().unwrap().initial, initial);
            }
        }
        peak = peak.max(coupled.debris_displaced().unwrap());
        assert_eq!(control.water().unwrap().stats().displaced, 0.);
    }
    assert!(peak > 1.);
    assert!(wet[1].unwrap() < wet[0].unwrap());
    assert_eq!(control.impacts, 1);
    assert_eq!(coupled.impacts, 1);
    assert_eq!(coupled.audit().unwrap().initial, initial);
}

#[test]
fn the_new_dam_switches_are_independent_and_local_to_this_trial() {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    let original = s.observation_hash();
    for cmd in [Command::Mud, Command::Debris] {
        assert_eq!(
            ScorchedAction::decode(&ScorchedAction::Command(cmd).encode()),
            Some(ScorchedAction::Command(cmd))
        );
        s.command(cmd);
    }
    assert!(s.sediment_report().is_some());
    assert_ne!(s.observation_hash(), original);
    step(&mut s, true, 0.);
    s.command(Command::Reset);
    assert_eq!(s.mud_report(), Some(MudReport::default()));
    assert_eq!(s.debris_displaced(), Some(0.));
    s.command(Command::Mud);
    assert!(s.mud_report().is_none());
    assert!(s.debris_displaced().is_some());
    s.command(Command::Strength);
    assert_eq!(s.observation_hash(), original);
    s.command(Command::Mud);
    s.command(Command::Bank);
    assert!(s.mud_report().is_none() && s.debris_displaced().is_none());
    let hash = s.observation_hash();
    s.command(Command::Mud);
    s.command(Command::Debris);
    assert_eq!(s.observation_hash(), hash);
}
