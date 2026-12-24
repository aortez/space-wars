use super::*;

#[test]
fn water_leaves_the_moving_muzzle_and_each_seat_shares_one_reload_between_loads() {
    let mut s = ready(Landscape::Dam);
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
    let hash = s.observation_hash();
    s.command(Command::Barrage);
    assert_ne!(s.observation_hash(), hash);
    s.command(Command::Barrage);
    assert_eq!(s.observation_hash(), hash);
    s.command(Command::Fire);
    let jet = s.water().unwrap().parcels()[0];
    assert_eq!(jet.position, barrel.muzzle);
    assert!(jet.velocity.distance_to(expected) < 1e-5);
    assert_eq!(jet.volume, WaterGun::VOLUME);
    s.command(Command::Barrage);
    s.command(Command::Fire);
    assert_eq!(s.shots, 0);
    s.command(Command::Select);
    s.command(Command::Fire);
    s.command(Command::Barrage);
    s.command(Command::Fire);
    assert_eq!(s.shots, 1);
    let guns = s.water_guns().unwrap();
    assert!(!guns[0].water && guns[1].water);
    assert_eq!(guns[0].remaining, WaterGun::STOCK - 1);
    assert_eq!(guns[1].remaining, WaterGun::STOCK);
    assert_eq!(s.flood_report().unwrap().in_flight, WaterGun::VOLUME);
    assert_eq!(s.audit().unwrap(), before);
    s.command(Command::Reset);
    assert_eq!(s.flood_report().unwrap().stored, 48.);
    assert!(s.water().unwrap().parcels().is_empty());
    s.command(Command::Bank);
    assert!(s.water().is_none());
    assert!(s.water_guns().is_none());
    assert!(s.flood_report().is_none());
}

#[test]
fn blocked_jet_keeps_its_water_and_does_not_reload() {
    let mut s = ready(Landscape::Dam);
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
    assert!(s.water_guns().unwrap()[0].blocked);
    assert_eq!(s.flood_report().unwrap().stored, 48.);
    assert_eq!(s.reload_ticks(0), 0);
    s.physics.remove_entity(obstacle);
    step(&mut s, false, 0.);
    s.command(Command::Fire);
    assert!(!s.water_guns().unwrap()[0].blocked);
    assert_eq!(s.flood_report().unwrap().in_flight, WaterGun::VOLUME);
    s.audit().unwrap();
}

#[test]
fn two_high_arcs_can_fill_the_flight_budget_and_resume_as_drops_leave_the_field() {
    let mut s = ready(Landscape::Dam);
    for tank in &mut s.tanks {
        tank.elevation = 60f32.to_radians();
        tank.speed = cannon::MAX_POWER;
    }
    for _ in 0..WaterGun::STOCK {
        step(&mut s, true, 0.);
    }
    s.command(Command::Select);
    s.command(Command::Barrage);
    for _ in 0..64 {
        step(&mut s, true, 0.);
    }
    let stock = s.water_guns().unwrap()[1].remaining;
    assert_eq!(stock, WaterGun::STOCK - 64);
    assert_eq!(s.water().unwrap().parcels().len(), 256);
    step(&mut s, true, 0.);
    assert!(s.water_guns().unwrap()[1].blocked);
    assert_eq!(s.water_guns().unwrap()[1].remaining, stock);
    assert_eq!(s.reload_ticks(1), 0);
    for _ in 0..150 {
        step(&mut s, true, 0.);
    }
    assert!(s.flood_report().unwrap().drained > 0.);
    assert!(s.water_guns().unwrap()[1].remaining < stock);
    s.audit().unwrap();
}

#[test]
fn off_map_jets_are_accounted_for_and_pause_cannot_advance_a_jet() {
    let mut s = ready(Landscape::Dam);
    s.tanks[0].elevation = 60f32.to_radians();
    s.tanks[0].speed = 48.;
    step(&mut s, true, 0.);
    assert_eq!(s.flood_report().unwrap().in_flight, WaterGun::VOLUME);
    let hash = s.observation_hash();
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    let _ = ScorchedScenario::render_frame(&s);
    assert_eq!(s.observation_hash(), hash);
    let mut replay = s.clone();
    for _ in 0..420 {
        step(&mut s, false, 0.);
        step(&mut replay, false, 0.);
    }
    assert_eq!(s.observation_hash(), replay.observation_hash());
    assert_eq!(s.flood_report().unwrap().drained, WaterGun::VOLUME);
    s.audit().unwrap();
}

// The full pour briefly washes over the crest. Allow less than 10 mL
// downstream, while the accounting test still covers every drop.
const TRICKLE: f64 = 1e-5;

fn fill(ticks: usize) -> ScorchedState {
    let mut s = ready(Landscape::Dam);
    let soil = s.audit().unwrap();
    let mut first = None;
    for i in 0..480 {
        step(&mut s, i < ticks, 0.);
        let report = s.flood_report().unwrap();
        report.audit().unwrap();
        assert!(report.downstream < TRICKLE);
        if first.is_none() && report.pooled > 0. {
            first = s.water().unwrap().pools()[0]
                .columns()
                .find(|c| c.volume > 0.);
        }
    }
    // The first drop lands up the slope. Water must run into the reservoir.
    let landing = first.unwrap();
    assert!(landing.bed > -2.75 && landing.left < -4.);
    assert!(
        s.water().unwrap().pools()[0]
            .columns_in_range(-2., -1.)
            .all(|c| c.volume > 0.)
    );
    let r = s.flood_report().unwrap();
    assert_eq!(r.in_flight, 0.);
    assert!(
        (r.pooled - ticks.min(usize::from(WaterGun::STOCK)) as f64 * WaterGun::VOLUME).abs() < 1e-8
    );
    assert_eq!(s.shots, 0);
    assert_eq!(s.audit().unwrap(), soil);
    s.command(Command::Select);
    s
}

#[test]
fn a_low_cut_floods_the_lower_valley_and_pushes_the_chassis_without_a_damage_rule() {
    let mut s = fill(480);
    assert_eq!(s.water_guns().unwrap()[0].remaining, 0);
    let mut intact = s.clone();
    let mut wet = None;
    let mut peak = 0f64;
    for tick in 1..=300 {
        step(&mut intact, false, 0.);
        step(&mut s, tick == 1, 0.);
        let r = s.flood_report().unwrap();
        r.audit().unwrap();
        assert!(intact.flood_report().unwrap().downstream < TRICKLE);
        if let Some(hit) = s.impact_events().first() {
            assert_eq!(hit.collider.entity, s.terrain[0].id);
            assert!(hit.point.y < -1.);
            assert!(s.response_report().unwrap().released > 0);
            assert!(r.downstream < TRICKLE);
        }
        if r.immersed[1] > 0. {
            wet.get_or_insert(tick);
        }
        peak = peak.max(r.immersed[1]);
    }
    assert_eq!(s.impacts, 1);
    assert!((60..120).contains(&wet.unwrap()));
    assert!(peak > 0.95);
    assert!((23.0..=24.0).contains(&s.flood_report().unwrap().downstream));
    assert_eq!(s.tank_summary(1).0, intact.tank_summary(1).0);
    assert_eq!(s.audit().unwrap().initial, intact.audit().unwrap().initial);

    // Duplicate every solid and its velocity, then remove just the water.
    let mut dry = s.clone();
    dry.response.as_mut().unwrap().flood = None;
    for _ in 0..20 {
        step(&mut s, false, 0.);
        step(&mut dry, false, 0.);
    }
    assert!(position(&s, 1).distance_to(position(&dry, 1)) > 1e-5);
}

#[test]
fn the_same_high_cut_retains_a_small_pour_and_only_partially_drains_a_large_one() {
    for (ticks, range) in [(64, 0.0..=1e-8), (192, 8.0..=10.)] {
        let mut s = fill(ticks);
        for _ in 0..6 {
            s.command(Command::AimUp);
        }
        for i in 0..300 {
            step(&mut s, i == 0, 0.);
        }
        assert_eq!(s.impacts, 1);
        assert!(s.response_report().unwrap().released > 0);
        assert!(range.contains(&s.flood_report().unwrap().downstream));
        s.audit().unwrap();
    }
}
