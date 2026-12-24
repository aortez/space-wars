use super::*;

fn quarry(mode: u8) -> ScorchedState {
    let mut s = ScorchedState::terrain_trial(Landscape::Quarry, 7);
    for _ in 0..mode {
        s.command(Command::Strength);
    }
    for _ in 0..90 {
        step(&mut s, false, 0.);
    }
    s
}

fn run(s: &mut ScorchedState, ticks: u32, fire: bool, drive: f32) {
    for _ in 0..ticks {
        step(s, fire, drive);
    }
    s.audit().unwrap();
}

#[test]
fn the_same_notch_can_stay_attached_or_grow_after_the_laser_stops() {
    let mut active = quarry(1);
    let mut rigid = quarry(0);
    let initial = active.audit().unwrap().initial;
    run(&mut active, 30, true, 0.);
    run(&mut rigid, 30, true, 0.);
    assert_eq!(active.terrain[0].hash, rigid.terrain[0].hash);
    let gun = active.lasers().unwrap()[0];
    assert_eq!((gun.cuts, gun.detached), (1, 0));
    let r = active.support_report().unwrap();
    assert!(r.ratio > 1. && r.damage == 0 && r.tank_tonnes == 0.);
    let mut positions = Vec::new();
    for _ in 0..390 {
        let before = active.support_report().unwrap();
        let peak = active
            .bearings()
            .iter()
            .max_by(|a, b| a.ratio.total_cmp(&b.ratio))
            .unwrap()
            .center;
        step(&mut active, false, 0.);
        let now = active.support_report().unwrap();
        if now.shed != before.shed {
            positions.push(peak.x);
            assert_eq!(active.audit().unwrap().initial, initial);
            assert_eq!(
                active.dust_report().unwrap().produced_cells,
                1 + u64::from(now.shed)
            );
        }
    }
    assert_eq!(positions.len(), 4);
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    let r = active.support_report().unwrap();
    assert_eq!((r.detached, r.damage), (1, 350));
    assert!((r.detached_tonnes - 55.).abs() < 0.001 && r.ratio < 1.);
    assert_eq!(active.lasers().unwrap()[0], gun);
    assert_eq!(active.tank_summary(1).0, 0.);
    assert_eq!((active.shots, active.impacts), (0, 0));
    run(&mut rigid, 390, false, 0.);
    assert_eq!(rigid.terrain.len(), 1);
    assert_eq!(rigid.tank_summary(1).0, 100.);
}

#[test]
fn a_crack_survives_replay_and_waits_for_room_to_shed() {
    let mut s = quarry(1);
    run(&mut s, 30, true, 0.);
    run(&mut s, 45, false, 0.);
    let mut replay = s.clone();
    let hash = s.observation_hash();
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    let _ = ScorchedScenario::render_frame(&s);
    assert_eq!(hash, s.observation_hash());
    let next = s.next_id;
    s.next_id = s.placement.material_ids_end();
    let hash = s.terrain[0].hash;
    let dust = s.dust_report().unwrap().produced_cells;
    step(&mut s, false, 0.);
    assert!(s.support_report().unwrap().refused);
    assert_eq!(s.terrain[0].hash, hash);
    assert_eq!(s.dust_report().unwrap().produced_cells, dust);
    s.next_id = next;
    step(&mut s, false, 0.);
    assert_eq!(s.support_report().unwrap().shed, 1);
    assert!(!s.support_report().unwrap().refused);
    s.audit().unwrap();
    let mut clone = replay.clone();
    run(&mut replay, 240, false, 0.);
    run(&mut clone, 240, false, 0.);
    assert_eq!(replay.observation_hash(), clone.observation_hash());
    assert_eq!(replay.support_report().unwrap().detached, 1);
}

#[test]
fn wheels_must_contact_the_rock_and_leverage_changes_the_result() {
    let mut s = quarry(2);
    let r = s.support_report().unwrap();
    assert!(r.on_top && (r.tank_tonnes - 33.02).abs() < 0.02);
    let mut airborne = s.clone();
    for body in airborne.running_gear[1].bodies() {
        let m = airborne.physics.motion(body).unwrap();
        assert!(
            airborne
                .physics
                .set_pose(body, m.position + Vec2::Y * 2., m.angle, true)
        );
    }
    run(&mut airborne, 2, false, 0.);
    assert_eq!(airborne.support_report().unwrap().tank_tonnes, 0.);
    let mut intact = s.clone();
    run(&mut s, 24, true, 0.);
    run(&mut intact, 24, false, 0.);
    let mut parked = s.clone();
    run(&mut parked, 420, false, 0.);
    assert_eq!(parked.support_report().unwrap().damage, 0);
    for game in [&mut s, &mut intact] {
        game.command(Command::Select);
        run(game, 15, false, 0.);
        run(game, 60, false, 1.);
        run(game, 320, false, 0.);
    }
    assert_eq!(intact.support_report().unwrap().damage, 0);
    assert!(intact.support_report().unwrap().moment_kn_m > r.moment_kn_m);
    assert_eq!(s.support_report().unwrap().detached, 1);
}

#[test]
fn reversing_can_unload_the_rock_but_does_not_heal_it() {
    let mut early = quarry(2);
    early.command(Command::Select);
    run(&mut early, 15, false, 0.);
    run(&mut early, 126, false, 1.);
    let mut late = early.clone();
    run(&mut late, 6, false, 1.);
    for game in [&mut early, &mut late] {
        run(game, 120, false, -1.);
        run(game, 275, false, 0.);
    }
    let r = early.support_report().unwrap();
    assert_eq!((r.damage, r.shed), (5, 0));
    assert!(r.ratio < 1. && early.bearings().iter().any(|b| b.durability == 95));
    assert_eq!(late.support_report().unwrap().detached, 1);
    assert_eq!(late.lasers().unwrap()[0].charge_kj, Laser::CAPACITY_KJ);
}

#[test]
fn the_support_modes_reset_and_stay_in_quarry() {
    let mut s = quarry(1);
    run(&mut s, 30, true, 0.);
    run(&mut s, 30, false, 0.);
    assert!(s.support_report().unwrap().damage > 0);
    s.command(Command::Reset);
    let r = s.support_report().unwrap();
    assert!(!r.on_top && r.damage == 0 && r.ratio < 1.);
    s.command(Command::Strength);
    assert!(s.support_report().unwrap().on_top && position(&s, 1).y > 5.);
    s.command(Command::Strength);
    assert!(s.support_report().is_none() && s.bearings().is_empty());
    assert!(position(&s, 1).y < 0.);
    s.command(Command::Strength);
    s.command(Command::Bank);
    assert!(s.support_report().is_none());
    s.command(Command::Quarry);
    assert!(s.support_report().is_none());
}
