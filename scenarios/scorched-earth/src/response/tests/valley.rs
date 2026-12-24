use super::*;

#[test]
fn a_clod_leaves_the_actual_moving_pivot_and_spends_one_cell() {
    let mut s = ready(Landscape::Valley);
    let before = s.audit().unwrap();
    let tank = s.tanks[0];
    assert!(
        s.physics
            .set_velocity(tank.body, Vec2::new(3., -0.5), 0.7, true)
    );
    let barrel = s.barrel(0);
    let expected = s
        .physics
        .velocity_at_point(tank.body, barrel.pivot)
        .unwrap()
        + tank.direction() * tank.speed;
    let id = s.next_id;
    s.command(Command::Fire);
    let grain = s.loose.iter().next().unwrap();
    let motion = s.physics.motion(grain.body()).unwrap();
    assert_eq!(grain.id(), PhysicsId::new(id));
    assert_eq!(grain.cell().material, DIRT);
    assert_eq!(grain.radius(), cannon::ROUND_RADIUS);
    assert_eq!(s.physics.body_mass(grain.body()), Some(cannon::ROUND_MASS));
    assert_eq!(grain.cell().durability, HARDNESS);
    assert_eq!(motion.position, barrel.muzzle);
    assert!(motion.linear_velocity.distance_to(expected) < 1e-5);
    assert_eq!(s.shots, 0);
    let after = s.audit().unwrap();
    assert_eq!(after.stored + 1, before.stored);
    assert_eq!(after.solid, before.solid);
    assert_eq!(after.loose, 1);
    assert_eq!(before.initial, after.initial);
}

#[test]
fn rejected_clods_do_not_spend_soil_identity_or_reload() {
    let mut s = ready(Landscape::Valley);
    let before = s.audit().unwrap();
    let id = s.next_id;
    let barrel = s.barrel(0);
    let obstacle = PhysicsId::new(920_000);
    assert!(s.physics.insert_body(
        BodyId::new(obstacle, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: (barrel.muzzle + barrel.pivot) * 0.5,
            ..Default::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(obstacle, ColliderRole::PRIMARY, 0),
            0.12
        )]
    ));
    step(&mut s, false, 0.);
    s.command(Command::Fire);
    assert_eq!(s.dirt_guns().unwrap()[0].feed, DirtFeed::Blocked);
    assert_eq!(s.next_id, id);
    assert_eq!(s.reload_ticks(0), 0);
    assert_eq!(s.audit().unwrap(), before);
    s.physics.remove_entity(obstacle);
    step(&mut s, false, 0.);
    s.next_id = s.placement.material_ids_end();
    s.command(Command::Fire);
    assert_eq!(s.dirt_guns().unwrap()[0].feed, DirtFeed::Full);
    assert_eq!(s.reload_ticks(0), 0);
    s.next_id = id;
    assert_eq!(s.audit().unwrap(), before);
    s.command(Command::Fire);
    assert_eq!(s.dirt_guns().unwrap()[0].feed, DirtFeed::Ready);
    assert_eq!(s.next_id, id + 1);
}

#[test]
fn load_selection_is_per_seat_and_respects_both_cooldowns() {
    let mut s = ready(Landscape::Valley);
    let original = s.observation_hash();
    s.command(Command::Barrage);
    assert_ne!(s.observation_hash(), original);
    s.command(Command::Barrage);
    assert_eq!(s.observation_hash(), original);
    s.command(Command::Fire);
    let after = s.audit().unwrap();
    s.command(Command::Barrage);
    s.command(Command::Fire);
    assert_eq!(s.shots, 0);
    assert_eq!(s.audit().unwrap(), after);
    s.command(Command::Select);
    s.command(Command::Fire);
    assert_eq!(s.shots, 1);
    s.command(Command::Barrage);
    s.command(Command::Fire);
    assert_eq!(s.reload_ticks(1), cannon::RELOAD_TICKS);
    assert_eq!(s.audit().unwrap(), after);
    let guns = s.dirt_guns().unwrap();
    assert!(!guns[0].dirt && guns[1].dirt);
    assert_eq!(guns[1].remaining, DirtGun::STOCK);
    assert_eq!(guns[0].remaining, DirtGun::STOCK - 1);
    s.command(Command::Shape);
    assert_eq!(s.stored_cells(), 2 * u64::from(DirtGun::STOCK));
    assert_eq!(s.loose_cells(), 0);
    s.command(Command::Bank);
    assert!(s.dirt_guns().is_none());
    assert_eq!(s.audit().unwrap().stored, 0);
}

#[test]
fn a_built_bank_intercepts_real_shells_until_they_cut_a_path() {
    let mut bare = ready(Landscape::Valley);
    let mut built = ready(Landscape::Valley);
    let start = bare.audit().unwrap();
    let cells = usize::from(DirtGun::STOCK);
    for _ in 0..520 {
        step(&mut bare, false, 0.);
        step(&mut built, true, 0.);
    }
    assert_eq!(built.shots, 0);
    assert_eq!(built.dirt_guns().unwrap()[0].remaining, 0);
    assert_eq!(built.loose_cells(), 0);
    assert_eq!(built.valley_fill().unwrap().count(), cells);
    assert_eq!(built.audit().unwrap().solid, start.solid + cells as u64);
    assert_eq!(bare.audit().unwrap(), start);
    bare.command(Command::Select);
    built.command(Command::Select);
    assert_eq!(bare.tank_summary(1), built.tank_summary(1));
    first_hit(&mut bare);
    assert!(bare.tank_summary(0).0 < 80.);
    let mut stops = 0;
    for i in 0..250 {
        step(&mut built, i % 90 == 0, 0.);
        if let Some(hit) = built.impact_events().first() {
            if stops < 2 {
                assert_eq!(hit.collider.entity, GROUND);
                assert!(hit.point.y > -4.75);
                assert!(built.response_report().unwrap().released > 0);
                assert!(built.response_report().unwrap().pulverized > 0);
                assert_eq!(built.tank_summary(0).0, 100.);
            } else {
                assert!(hit.point.x < -8.);
                assert!(built.tank_summary(0).0 < 80.);
            }
            stops += 1;
            assert_eq!(built.audit().unwrap().initial, start.initial);
        }
    }
    assert_eq!(stops, 3);
    assert!(built.valley_fill().unwrap().count() < cells);
}

#[test]
fn the_same_pile_can_pack_during_a_shells_flight() {
    for delay in [515, 520] {
        let mut s = ready(Landscape::Valley);
        let start = s.audit().unwrap();
        s.command(Command::AimUp);
        s.command(Command::PowerDown);
        for _ in 0..delay {
            step(&mut s, true, 0.);
        }
        let clods: Vec<_> = s.loose.iter().map(|g| g.id()).collect();
        assert!(clods.len() > usize::from(DirtGun::STOCK) / 2);
        let packed = s.deposited_cells();
        s.command(Command::Select);
        s.command(Command::PowerDown);
        s.command(Command::PowerDown);
        first_hit(&mut s);
        let target = s.impact_events()[0].collider.entity;
        if delay == 515 {
            assert!(clods.contains(&target));
            assert_eq!(s.deposited_cells(), packed);
            assert_eq!(s.response_report().unwrap().released, 0);
        } else {
            assert_eq!(target, GROUND);
            assert_eq!(s.deposited_cells(), u64::from(DirtGun::STOCK));
            assert!(s.response_report().unwrap().released > 0);
        }
        assert_eq!(s.tank_summary(0).0, 100.);
        assert_eq!(s.audit().unwrap().initial, start.initial);
    }
}

#[test]
fn a_faster_shell_can_clear_the_same_hill() {
    let mut s = ready(Landscape::Valley);
    for _ in 0..520 {
        step(&mut s, true, 0.);
    }
    let before = s.terrain[0].terrain.hash();
    assert_eq!(
        s.valley_fill().unwrap().count(),
        usize::from(DirtGun::STOCK)
    );
    s.command(Command::Select);
    s.command(Command::PowerUp);
    s.command(Command::PowerUp);
    first_hit(&mut s);
    assert_eq!(s.terrain[0].terrain.hash(), before);
    assert!(s.tank_summary(0).0 < 80.);
}
