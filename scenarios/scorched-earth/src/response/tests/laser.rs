use super::*;

fn burn(s: &mut ScorchedState, ticks: usize) {
    for _ in 0..ticks {
        step(s, true, 0.);
        let laser = s.lasers().unwrap()[0];
        assert!(laser.charge_kj >= 0.);
        assert!(
            laser.fracture_kj + laser.ejection_kj + laser.charge_kj <= Laser::CAPACITY_KJ + 0.001
        );
    }
}

#[test]
fn one_more_pulse_detaches_a_real_slab_and_the_driver_can_escape() {
    let mut s = ready(Landscape::Quarry);
    let initial = s.audit().unwrap().initial;
    burn(&mut s, 119);
    let before = s.lasers().unwrap()[0];
    assert_eq!(
        (before.cuts, before.detached, before.charge_kj),
        (5, 0, 10.625)
    );
    assert_eq!(before.beam.unwrap().durability, Some(5));
    let mut short = s.clone();
    let mut replay = s.clone();
    let frozen = s.observation_hash();
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    let _ = ScorchedScenario::render_frame(&s);
    assert_eq!(frozen, s.observation_hash());
    burn(&mut s, 1);
    burn(&mut replay, 1);
    assert_eq!(s.observation_hash(), replay.observation_hash());
    let gun = s.lasers().unwrap()[0];
    assert_eq!((gun.cuts, gun.detached, gun.charge_kj), (6, 1, 0.));
    assert_eq!(gun.beam.unwrap().stop, LaserStop::Cut);
    assert!((gun.fracture_kj - 63.).abs() < 0.001);
    assert!((gun.ejection_kj - 6.75).abs() < 0.001);
    assert_eq!(s.dust_report().unwrap().produced_cells, 6);
    assert_eq!(s.tanks[1].health, 100.);
    let slab = s.terrain[1].assembly.body();
    assert!((s.physics.body_mass(slab).unwrap() - 54.75).abs() < 0.001);
    assert_eq!(s.physics.body_mass(slab).unwrap(), gun.detached_tonnes);
    let mut escaping = s.clone();
    escaping.command(Command::Select);
    let mut falling = false;
    for i in 0..240 {
        step(&mut short, false, 0.);
        step(&mut s, true, 0.);
        step(
            &mut escaping,
            false,
            if (15..180).contains(&i) { 1. } else { 0. },
        );
        if let Some(m) = s.physics.motion(slab) {
            falling |= m.linear_velocity.y < -10. && m.angle.abs() > 0.25;
        }
        if i % 30 == 0 {
            for state in [&short, &s, &escaping] {
                assert_eq!(state.audit().unwrap().initial, initial);
            }
        }
    }
    assert!(falling && s.tanks[1].frame.failed());
    assert_eq!(s.tanks[1].health, 0.);
    assert_eq!(short.terrain.len(), 1);
    assert_eq!(short.tanks[1].health, 100.);
    assert!(position(&escaping, 1).x > 13. && escaping.tanks[1].health > 95.);
    assert_eq!(s.lasers().unwrap()[0], gun);
    assert!(gun.active_beam(s.tick).is_none());
    assert_eq!((s.shots, s.impacts), (0, 0));
}

#[test]
fn an_obstruction_inside_the_barrel_or_a_miss_spends_charge_without_cutting() {
    let mut s = ready(Landscape::Quarry);
    let barrel = s.barrel(0);
    let position = barrel.pivot + s.tanks[0].direction() * 2.;
    let id = PhysicsId::new(920_000);
    assert!(s.physics.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position,
            ..Default::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.1
        )]
    ));
    step(&mut s, false, 0.);
    let hash = s.terrain[0].hash;
    burn(&mut s, 1);
    let beam = s.lasers().unwrap()[0].beam.unwrap();
    assert_eq!(beam.stop, LaserStop::Blocked);
    assert!((beam.to - position).length() < 0.11);
    assert!((beam.from - barrel.pivot).length() < 0.01);
    s.physics.remove_entity(id);
    s.tanks[0].elevation = 45f32.to_radians();
    burn(&mut s, 1);
    let laser = s.lasers().unwrap()[0];
    assert_eq!(laser.beam.unwrap().stop, LaserStop::Clear);
    assert!(laser.charge_kj < Laser::CAPACITY_KJ && laser.fracture_kj == 0.);
    assert_eq!(s.terrain[0].hash, hash);
}

#[test]
fn the_next_pulse_finds_the_new_face_and_refusing_a_cut_keeps_it_intact() {
    let mut s = ready(Landscape::Quarry);
    burn(&mut s, 20);
    let first = s.lasers().unwrap()[0].beam.unwrap();
    assert_eq!(first.stop, LaserStop::Cut);
    burn(&mut s, 1);
    let second = s.lasers().unwrap()[0].beam.unwrap();
    assert!(second.to.x > first.to.x + 0.1);
    assert_eq!(second.durability, Some(95));
    burn(&mut s, 18);
    let hash = s.terrain[0].hash;
    let mut full = s.clone();
    full.next_id = full.placement.material_ids_end();
    burn(&mut full, 1);
    assert_eq!(
        full.lasers().unwrap()[0].beam.unwrap().stop,
        LaserStop::Full
    );
    s.response.as_mut().unwrap().lasers.as_mut().unwrap()[0].charge_kj = 1.;
    burn(&mut s, 1);
    assert_eq!(
        s.lasers().unwrap()[0].beam.unwrap().stop,
        LaserStop::LowCharge
    );
    for game in [&s, &full] {
        assert_eq!(game.terrain[0].hash, hash);
        assert_eq!(game.dust_report().unwrap().produced_cells, 1);
        game.audit().unwrap();
    }
}

#[test]
fn the_beam_can_score_a_moving_slab_after_it_detaches() {
    let mut s = ready(Landscape::Quarry);
    s.command(Command::AimDown);
    burn(&mut s, 100);
    assert_eq!(s.lasers().unwrap()[0].detached, 1);
    let hash = s.terrain[1].hash;
    let slab = s.terrain[1].assembly.body();
    burn(&mut s, 20);
    assert_ne!(s.terrain[1].hash, hash);
    assert!(s.physics.motion(slab).unwrap().angle.abs() > 0.02);
    assert_eq!(s.lasers().unwrap()[0].cuts, 5);
    s.audit().unwrap();
}

#[test]
fn quarry_weapons_switch_per_seat_and_stay_in_the_trial() {
    let mut s = ready(Landscape::Quarry);
    let initial = *s.lasers().unwrap();
    s.command(Command::Fire);
    burn(&mut s, 1);
    let spent = *s.lasers().unwrap();
    assert_eq!(spent[0].beam.unwrap().durability, Some(95));
    assert_eq!(spent[1], initial[1]);
    s.command(Command::Barrage);
    let guns = s.lasers().unwrap();
    assert!(!guns[0].enabled && guns[1].enabled);
    assert_eq!(guns[0].charge_kj, spent[0].charge_kj);
    step(&mut s, true, 0.);
    assert_eq!(s.shots, 1);
    s.command(Command::Barrage);
    assert_eq!(s.lasers().unwrap()[0].charge_kj, spent[0].charge_kj);
    s.command(Command::Reset);
    assert_eq!(s.lasers(), Some(&initial));
    s.command(Command::Bank);
    assert!(s.lasers().is_none());
    s.command(Command::Quarry);
    assert_eq!(s.lasers(), Some(&initial));
    let mut normal = ScorchedState::new(Default::default(), 7);
    let hash = normal.observation_hash();
    normal.command(Command::Quarry);
    assert_eq!(normal.observation_hash(), hash);
    let cmd = ScorchedAction::Command(Command::Quarry);
    assert_eq!(ScorchedAction::decode(&cmd.encode()), Some(cmd));
}
