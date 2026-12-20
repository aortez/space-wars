use super::*;

fn advance(game: &mut Siege, run: Recovery, second: bool, until: u64) {
    let cells = game.material_cells();
    while game.elapsed() < until {
        let t = game.elapsed() + 1;
        game.step(Default::default(), run.input(second, t));
        assert_eq!(game.elapsed(), t);
    }
    let d = game.world.terrain_diagnostics();
    assert!(d.issues.is_empty(), "{:?}", d.issues);
    assert_eq!(d.rejected_releases, 0);
    assert_eq!(game.material_cells(), cells);
}

#[test]
fn the_same_refusal_stops_only_the_guarded_driver() {
    let mut guarded = Siege::recovery(7, Recovery::Exit, false);
    let mut direct = guarded.clone();
    let pose = |g: &Siege| g.world.tank_snapshot(g.tank).unwrap();
    assert_eq!(guarded.tick(), 420);
    assert_eq!(guarded.elapsed(), 0);
    assert_eq!(guarded.rockfall().unwrap().wheels, [true; 2]);
    direct.set_direct_drive(true);
    assert_eq!(pose(&direct), pose(&guarded));
    for (game, second) in [(&mut guarded, false), (&mut direct, true)] {
        advance(game, Recovery::Exit, second, 1);
        let m = game.traction.as_ref().unwrap();
        assert!(m.refused && m.requested == 1.);
        assert_eq!(m.brake, !second);
        assert_eq!(m.throttle, if second { 1. } else { 0. });
        assert_eq!(pose(game).drive_blocked, !second);
    }
    advance(&mut guarded, Recovery::Exit, false, 360);
    advance(&mut direct, Recovery::Exit, true, 360);
    let a = guarded.traction.as_ref().unwrap();
    let b = direct.traction.as_ref().unwrap();
    assert!(a.refused_ticks > 260 && a.powered_ticks + a.refused_ticks == 300);
    assert!(a.travel.abs() < 0.2 && a.rolled < 1.5);
    assert_eq!(b.powered_ticks, 300);
    assert!(b.travel > 11. && b.rolled > 11. && b.slid > 1.);
    assert!(a.brake && b.brake && b.throttle == 0.);
    assert_eq!(direct.rockfall().unwrap().buried, 0.);
    assert_eq!(
        guarded.lasers().unwrap()[1].cuts,
        direct.lasers().unwrap()[1].cuts
    );
}

#[test]
fn reverse_climbs_the_pile_and_unloaded_wheels_can_spin_without_sliding() {
    let mut early = Siege::recovery(7, Recovery::Roll, true);
    advance(&mut early, Recovery::Roll, false, 90);
    let mut late = early.clone();
    advance(&mut late, Recovery::Roll, true, 180);
    let m = late.traction.as_ref().unwrap();
    assert_eq!(m.tipped, Some(138));
    assert!(m.tilt < -140.);
    assert!(m.rim.iter().all(|v| *v > 2.));
    assert_eq!(m.slip, [None; 2]);
    advance(&mut late, Recovery::Roll, true, 360);
    advance(&mut early, Recovery::Roll, false, 360);
    let m = early.traction.unwrap();
    assert!(m.tipped.is_none() && m.tilt.abs() < 5. && m.travel > 5.);
    let m = late.traction.unwrap();
    assert!(m.tilt < -150. && m.travel < 1. && m.rolled > 11.);
}

#[test]
fn the_cap_can_crush_a_driver_who_pushes_back_into_the_pile() {
    let mut forward = Siege::recovery(7, Recovery::Cap, true);
    assert_eq!(forward.tick(), 150);
    let mut reverse = forward.clone();
    for (game, second) in [(&mut forward, false), (&mut reverse, true)] {
        advance(game, Recovery::Cap, second, 360);
        let m = game.traction.as_ref().unwrap();
        assert!(m.travel.abs() < 0.2 && m.rolled < 0.5);
        assert_eq!(m.powered_ticks, m.refused_ticks);
    }
    let p = forward.pressure.unwrap();
    assert!(p.loss.is_none() && (0.15..0.16).contains(&p.frame));
    let p = reverse.pressure.unwrap();
    assert_eq!(p.loss, Some((150 + 281, tanks::TankDamageCause::Crush)));
    assert_eq!(p.armor, 100.);
}

#[test]
fn an_uncrewed_tank_cannot_use_the_override() {
    let mut game = Siege::recovery(7, Recovery::Exit, true);
    let physics = &mut game.world.physics;
    assert!(physics.tanks.release_lease(game.tank, SpacelingId(1)));
    assert!(physics.tanks.command(
        &mut physics.world,
        game.tank,
        TankCommand {
            drive: 1.,
            brake: false,
            ..Default::default()
        }
    ));
    physics.tanks.prepare_controls(&mut physics.world, false);
    assert!(
        physics
            .tanks
            .snapshot(&physics.world, game.tank)
            .unwrap()
            .drive_blocked
    );
    let mut ordinary = Siege::new(7, Site::Slide);
    ordinary.set_direct_drive(true);
    assert!(ordinary.world.physics.tanks.drive_probe.is_none());
}

#[test]
fn powered_wheels_move_the_clods_they_touch() {
    let mut guarded = Siege::recovery(7, Recovery::Exit, false);
    let mut driven = guarded.clone();
    driven.set_direct_drive(true);
    let p = &driven.world.physics;
    let wheels = p.tanks.wheel_colliders(driven.tank).unwrap();
    // Only track clods present in both copies at the start. A new
    // fragment can receive the same ID in two different histories.
    let stones: Vec<_> = driven
        .world
        .loose_terrain()
        .unwrap()
        .iter()
        .map(|g| (g.id(), g.body(), g.cell_size()))
        .collect();
    let mut touched = std::collections::BTreeSet::new();
    let position = |game: &Siege, id| {
        game.world
            .physics
            .world
            .motion(id)
            .map(|m| game.local(m.position))
    };
    let mut difference = 0f32;
    let mut first = 0f32;
    for tick in 0..=60 {
        if tick > 0 {
            let action = Recovery::Exit.input(false, tick);
            guarded.step(Default::default(), action);
            driven.step(Default::default(), action);
        }
        for e in driven
            .world
            .physics
            .world
            .contact_events()
            .iter()
            .filter(|e| e.impulse_magnitude > 0.)
        {
            if wheels.contains(&e.collider_a) {
                touched.insert(e.collider_b.entity);
            }
            if wheels.contains(&e.collider_b) {
                touched.insert(e.collider_a.entity);
            }
        }
        for &(entity, id, size) in &stones {
            if !touched.contains(&entity) {
                continue;
            }
            if let (Some(a), Some(b)) = (position(&guarded, id), position(&driven, id)) {
                let shift = a.distance_to(b) / size;
                if tick == 1 {
                    first = first.max(shift);
                }
                difference = difference.max(shift);
            }
        }
    }
    println!(
        "Initial difference after one step {first:.5} cells, peak in one second {difference:.5} cells"
    );
    // At least half a cell width separates the two paths.
    assert!(first > 0. && difference > 0.5);
}
