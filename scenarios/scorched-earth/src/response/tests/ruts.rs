use super::*;

fn trial(commands: &[Command]) -> ScorchedState {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    for &cmd in commands {
        s.command(cmd);
    }
    for _ in 0..90 {
        step(&mut s, false, 0.);
    }
    s
}

#[test]
fn a_loaded_slipping_wheel_digs_wet_ground_and_reversing_changes_the_exit() {
    let mut s = trial(&[Command::Ruts]);
    let mass = s.audit().unwrap().initial;
    for i in 0..480 {
        step(&mut s, i < 192, 0.);
    }
    s.command(Command::Select);
    for _ in 0..6 {
        s.command(Command::AimUp);
    }
    for i in 0..540 {
        step(&mut s, i == 0, 0.);
    }
    assert_eq!(s.soil_report().unwrap().dug, [0, 0]);
    let start = position(&s, 1).x;
    for _ in 0..60 {
        step(&mut s, false, -1.);
    }
    let mut rock = s.clone();
    for i in 0..480 {
        step(&mut s, false, -1.);
        step(&mut rock, false, if i < 30 { 1. } else { -1. });
    }
    // These bounds describe this particular shot and drive window.
    assert!(start - position(&s, 1).x < 1.);
    assert!(start - position(&rock, 1).x > 3.);
    for drive in [&s, &rock] {
        let soil = drive.soil_report().unwrap();
        assert!(soil.dug[1] > 0 && soil.open > 0 && soil.compressed_m3 > 0.);
        assert_eq!(drive.wheel_cuts().count(), soil.open);
        assert!(drive.wheel_cuts().any(|p| {
            let x = f64::from(p.x);
            let water = drive.water().unwrap().pools()[0]
                .columns_in_range(x - 0.01, x + 0.01)
                .next()
                .unwrap();
            water.bed <= f64::from(p.y) - 0.25 && water.surface >= f64::from(p.y) + 0.25
        }));
        assert_eq!(drive.audit().unwrap().initial, mass);
        drive.flood_report().unwrap().audit().unwrap();
    }
    // Pause releases held inputs without advancing the cuts or wetting history.
    let snapshot =
        |s: &mut ScorchedState| (s.tick, position(s, 1), s.flood_mut().unwrap().observe());
    let before = snapshot(&mut s);
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    let _ = ScorchedScenario::render_frame(&s);
    assert_eq!(before, snapshot(&mut s));
    let mut replay = s.clone();
    for _ in 0..60 {
        step(&mut s, false, 1.);
        step(&mut replay, false, 1.);
    }
    assert_eq!(s.observation_hash(), replay.observation_hash());
}

#[test]
fn a_dry_drive_cannot_excavate_the_bed() {
    let mut s = trial(&[Command::Ruts]);
    let start = position(&s, 0);
    for _ in 0..240 {
        step(&mut s, false, 1.);
    }
    assert!((start - position(&s, 0)).length() > 1.);
    let soil = s.soil_report().unwrap();
    assert_eq!(soil.dug, [0, 0]);
    assert_eq!(soil.compressed_m3, 0.);
    s.audit().unwrap();
}

#[test]
fn deep_water_alone_can_drop_a_slab_but_a_shallow_pour_leaves_the_bank_standing() {
    let mut s = trial(&[Command::Mud, Command::Debris, Command::Slides]);
    let mass = s.audit().unwrap().initial;
    let mut shallow = s.clone();
    for t in 0..1200 {
        step(&mut shallow, t < 64, 0.);
    }
    assert_eq!(shallow.soil_report().unwrap().slips, 0);
    assert_eq!(shallow.audit().unwrap().initial, mass);
    shallow.flood_report().unwrap().audit().unwrap();
    let mut warned = false;
    for t in 0..600 {
        step(&mut s, t < 192, 0.);
        if s.soil_report().unwrap().slips > 0 {
            break;
        }
        warned |= s
            .bank_strain()
            .is_some_and(|(low, high, f)| high.y > low.y && (0.5..1.).contains(&f));
    }
    assert!(warned);
    let r = s.soil_report().unwrap();
    assert_eq!((r.slips, r.shed, r.detached), (1, 9, 1));
    let body = s.terrain[1].assembly.body();
    assert!((s.physics.body_mass(body).unwrap() - 2.).abs() < 0.001);
    let y = s.physics.center_of_mass(body).unwrap().y;
    let mut peak = 0f64;
    for _ in 0..120 {
        step(&mut s, false, 0.);
        peak = peak.max(s.debris_displaced().unwrap());
        s.flood_report().unwrap().audit().unwrap();
    }
    assert!(s.physics.center_of_mass(body).unwrap().y < y - 0.1);
    assert!(peak > 1.);
    assert_eq!((s.shots, s.impacts), (0, 0));
    assert_eq!(s.audit().unwrap().initial, mass);
}

#[test]
fn ruts_need_mud_but_the_slides_switch_is_independent() {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    let original = s.observation_hash();
    for cmd in [Command::Ruts, Command::Slides] {
        assert_eq!(
            ScorchedAction::decode(&ScorchedAction::Command(cmd).encode()),
            Some(ScorchedAction::Command(cmd))
        );
        s.command(cmd);
    }
    let configured = s.observation_hash();
    assert!(s.mud_report().is_some() && s.debris_displaced().is_none());
    step(&mut s, true, 0.);
    s.command(Command::Reset);
    assert_eq!(configured, s.observation_hash());
    s.command(Command::Mud);
    let r = s.soil_report().unwrap();
    assert!(!r.ruts && r.slides && s.mud_report().is_none());
    s.command(Command::Strength);
    assert_eq!(original, s.observation_hash());
    s.command(Command::Ruts);
    s.command(Command::Bank);
    assert!(s.soil_report().is_none());
    let hash = s.observation_hash();
    s.command(Command::Ruts);
    s.command(Command::Slides);
    assert_eq!(s.observation_hash(), hash);
}
