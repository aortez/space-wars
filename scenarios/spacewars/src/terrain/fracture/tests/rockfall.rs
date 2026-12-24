use super::*;

fn travel(game: &Siege) -> f32 {
    let tank = game.world.tank_snapshot(game.tank).unwrap();
    game.local(tank.assembly.chassis.position).x
}

fn run(site: Site, extra: bool) -> Siege {
    let mut game = Siege::new(7, site);
    let total = game.material_cells();
    advance(&mut game, extra, 420);
    check(&game, total);
    let d = game.world.terrain_diagnostics();
    assert_eq!(d.rejected_releases, 0);
    assert_eq!(d.impact_fracture.stale_hits, 0);
    game
}

#[test]
fn only_the_last_support_releases_the_jointed_bed() {
    for (site, pieces, mass) in [
        (Site::Scree, 11, 13.25),
        (Site::Slide, 20, 57.25),
        (Site::Caprock, 24, 417.75),
    ] {
        let mut game = Siege::new(7, site);
        let initial = game.material_cells();
        advance(&mut game, false, 19);
        assert_eq!(game.lasers().unwrap()[1].beam.unwrap().durability, Some(5));
        assert_eq!(game.world.terrain_fragments().count(), 0);
        advance(&mut game, false, 20);
        let laser = game.lasers().unwrap()[1];
        assert_eq!(laser.detached as usize, pieces);
        assert_eq!(game.world.terrain_fragments().count(), pieces);
        assert!((game.detached_tonnes() - mass).abs() < 0.001);
        assert!((laser.detached_tonnes - mass).abs() < 0.001);
        assert_eq!(game.dust().packets, PER_CELL);
        check(&game, initial);
    }
}

#[test]
fn a_clod_blocks_the_bore_until_the_paid_cut_and_needs_room_for_every_fine() {
    let mut game = Siege::new(7, Site::Slide);
    let initial = game.material_cells();
    advance(&mut game, true, 66);
    assert!(game.rockfall().unwrap().clod);
    assert_eq!(game.lasers().unwrap()[1].beam.unwrap().durability, Some(5));
    let mut full = game.clone();
    full.world.terrain.next_fragment = u64::MAX;
    advance(&mut full, true, 67);
    let laser = full.lasers().unwrap()[1];
    assert_eq!(laser.beam.unwrap().stop, LaserStop::Full);
    assert_eq!(laser.beam.unwrap().durability, Some(5));
    assert_eq!(full.rockfall().unwrap().clods_cut, 0);
    assert_eq!(full.dust().packets, PER_CELL);
    assert_eq!(full.world.terrain.next_fragment, u64::MAX);
    check(&full, initial);

    advance(&mut game, true, 67);
    let laser = game.lasers().unwrap()[1];
    assert_eq!(laser.beam.unwrap().stop, LaserStop::Cut);
    assert_eq!(game.rockfall().unwrap().clods_cut, 1);
    assert_eq!(game.dust().packets, 2 * PER_CELL);
    assert_eq!(
        game.world.loose_terrain().unwrap().len() + 1,
        full.world.loose_terrain().unwrap().len()
    );
    check(&game, initial);
}

#[test]
fn a_clear_barrel_and_a_clear_road_are_different_outcomes() {
    let short = run(Site::Scree, false);
    let long = run(Site::Scree, true);
    assert!(travel(&short) > 9. && travel(&long) > 9.);
    assert!(short.rockfall().unwrap().buried > 2.);
    assert_eq!(long.rockfall().unwrap().buried, 0.);
    assert!(long.rockfall().unwrap().buried_ticks > 200);

    let stuck = run(Site::Slide, false);
    let free = run(Site::Slide, true);
    assert!(travel(&stuck) < 5. && travel(&free) > 10.);
    assert_eq!(stuck.rockfall().unwrap().wheels, [true; 2]);
    assert!(stuck.rockfall().unwrap().route_ticks > 100);
    assert_eq!(free.rockfall().unwrap().wheel_ticks, 0);
    assert_eq!(free.rockfall().unwrap().buried, 0.);
    assert_eq!(free.rockfall().unwrap().clods_cut, 1);
    assert_eq!(stuck.lasers().unwrap()[1].cuts, 1);
    assert_eq!(free.lasers().unwrap()[1].cuts, 2);
}

#[test]
fn scoring_the_clod_alone_does_not_move_the_pile() {
    let scored = run(Site::Slide, false);
    let mut idle = Siege::new(7, Site::Slide);
    for tick in 1..=420 {
        let (ship, mut action) = Site::Slide.opening(false, tick);
        action.fire &= tick <= 20;
        idle.step(ship, action);
    }
    assert_eq!(travel(&idle), travel(&scored));
    assert_eq!(
        idle.rockfall().unwrap().wheel_ticks,
        scored.rockfall().unwrap().wheel_ticks
    );
    assert!(idle.lasers().unwrap()[1].charge_kj > scored.lasers().unwrap()[1].charge_kj);
}

#[test]
fn the_last_caprock_cut_saves_the_frame_but_both_wheels_remain_buried() {
    let lost = run(Site::Caprock, false);
    let pinned = run(Site::Caprock, true);
    assert_eq!(
        lost.pressure.unwrap().loss,
        Some((122, tanks::TankDamageCause::Crush))
    );
    let p = pinned.pressure.as_ref().unwrap();
    assert!(p.loss.is_none() && (0.15..0.16).contains(&p.frame));
    let r = pinned.rockfall().unwrap();
    assert!(travel(&pinned).abs() < 0.2 && r.buried > 2.);
    assert_eq!(r.wheels, [true; 2]);
    assert!(r.wheel_ticks > 300);
}
