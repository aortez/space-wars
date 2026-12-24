use super::*;
use crate::siege::{Siege, Site};
use engine_rapier::terrain::cutter::LaserStop;
mod aftershock;
mod breakthrough;
mod cascade;
mod collision;
mod crushing;
mod pinch;
mod rockfall;
mod shock;

fn advance(game: &mut Siege, reply: bool, through: u64) {
    while game.tick() < through {
        let (ship, tank) = game.site.opening(reply, game.tick() + 1);
        game.step(ship, tank);
    }
}

fn check(game: &Siege, initial: u64) {
    let d = game.world.terrain_diagnostics();
    assert!(d.issues.is_empty(), "{:?}", d.issues);
    assert_eq!(game.material_cells(), initial);
    let r = game.impact().unwrap();
    assert!(r.kinetic + r.fracture <= r.work + 0.01);
    let d = game.dust();
    assert_eq!(
        d.packets as u64,
        (d.initial_cells + d.produced_cells - d.packed_cells) * PER_CELL as u64
    );
}

#[test]
fn the_crest_moves_only_when_rock_carries_the_pulse() {
    for site in [Site::Ridge, Site::Rift] {
        let mut game = Siege::new(7, site);
        let initial = game.material_cells();
        assert_eq!(game.dust().initial_cells, 1);
        advance(&mut game, false, 15);
        assert_eq!(game.dust().packets, PER_CELL);
        // Measure the actual starting grains in the rotating frame.
        let mut rise = 0f32;
        for tick in 16..=39 {
            advance(&mut game, false, tick);
            let trial = game.world.terrain.fracture.as_ref().unwrap();
            for p in trial.dust.packets.iter().filter(|p| p.on_starting_strip) {
                let pos = game
                    .world
                    .physics
                    .world
                    .motion(p.grain.body())
                    .unwrap()
                    .position;
                rise = rise.max(game.local(pos).y - 40.25 - p.grain.radius());
            }
        }
        let hit = game.impact().unwrap();
        assert_eq!(game.world.terrain_cannon_hits(), 1);
        assert!(hit.work > 1100. && hit.work < 1300. && hit.pulverized > 0 && hit.coarse > 0);
        if site == Site::Ridge {
            assert!(hit.shaken > 0 && rise > 0.12, "{rise} m");
        } else {
            assert_eq!(hit.shaken, 0);
            assert!(rise < 0.015, "{rise} m");
        }
        check(&game, initial);
    }
}

#[test]
fn the_last_pulse_frees_a_slab_and_its_fines_can_become_ground() {
    let mut game = Siege::new(7, Site::Seam);
    let initial = game.material_cells();
    advance(&mut game, true, 59);
    let gun = game.lasers().unwrap()[1];
    assert_eq!(gun.cuts, 2);
    assert_eq!(gun.beam.unwrap().durability, Some(5));
    assert_eq!(game.detached_tonnes(), 0.);
    assert_eq!(game.dust().packets, 2 * PER_CELL);
    advance(&mut game, true, 60);
    let gun = game.lasers().unwrap()[1];
    assert_eq!(gun.cuts, 3);
    assert_eq!(gun.charge_kj, 39.);
    assert_eq!(gun.beam.unwrap().stop, LaserStop::Cut);
    assert!((game.detached_tonnes() - 33.).abs() < 0.01);
    assert_eq!(game.dust().packets, 3 * PER_CELL);
    check(&game, initial);
    advance(&mut game, true, 420);
    assert!(game.dust().packed_cells > 0);
    assert_eq!(game.world.terrain_cannon_hits(), 0);
    check(&game, initial);
}

#[test]
fn a_refused_breakthrough_leaves_the_face_and_its_charge_intact_except_for_the_pulse() {
    let mut game = Siege::new(7, Site::Seam);
    advance(&mut game, true, 19);
    let initial = game.material_cells();
    let before = game.world.planet_terrain(0).unwrap().hash();
    let gun = game.lasers().unwrap()[1];
    assert_eq!(gun.beam.unwrap().durability, Some(5));
    game.world.terrain.next_fragment = u64::MAX;
    advance(&mut game, true, 20);
    let after = game.lasers().unwrap()[1];
    assert_eq!(after.charge_kj, gun.charge_kj - Laser::PULSE);
    assert_eq!(after.beam.unwrap().stop, LaserStop::Full);
    assert_eq!(after.cuts, 0);
    assert_eq!(game.world.planet_terrain(0).unwrap().hash(), before);
    assert_eq!(game.dust().packets, 0);
    assert_eq!(game.world.terrain_diagnostics().rejected_releases, 1);
    check(&game, initial);
}

#[test]
fn both_seats_use_separate_finite_tools() {
    let mut game = Siege::new(7, Site::Seam);
    let initial = game.material_cells();
    let mut inputs = game.site.opening(true, 1);
    inputs.0.laser = true;
    game.step(inputs.0, inputs.1);
    let pair = *game.lasers().unwrap();
    assert_eq!(pair[0].beam.unwrap().stop, LaserStop::Clear);
    assert_eq!(pair[1].beam.unwrap().stop, LaserStop::Scored);
    assert_eq!(pair[0].charge_kj, Laser::CAPACITY_KJ - Laser::PULSE);
    game.toggle_cutter();
    game.toggle_cutter();
    assert_eq!(game.lasers().unwrap(), &pair);
    // Empty tools cannot punch a free hole or silently switch to shells.
    game.world.terrain.fracture.as_mut().unwrap().guns[1].charge_kj = 0.;
    advance(&mut game, true, 60);
    assert_eq!(game.world.terrain_cannon_hits(), 0);
    assert!(game.lasers().unwrap()[1].beam.is_none());
    assert_eq!(game.lasers().unwrap()[1].cuts, 0);
    check(&game, initial);
}

#[test]
fn orbital_round_spends_only_the_surface_share_and_keeps_excess_grains_coarse() {
    let mut game = Siege::new(7, Site::Pillar);
    let initial = game.material_cells();
    advance(&mut game, true, 30);
    let hit = game.impact().unwrap();
    assert_eq!(game.world.terrain_cannon_hits(), 1);
    assert!(hit.work > 30000. && hit.kinetic > 0. && hit.fracture > 0.);
    assert!(hit.detached_tonnes > 300.);
    assert!(game.dust().kept_coarse > 0);
    assert_eq!(
        game.world.terrain.fracture.as_ref().unwrap().dust.room(),
        Some(0)
    );
    assert!(hit.coarse > 0);
    check(&game, initial);
}

#[test]
fn the_pilot_must_reach_the_rock_and_pay_for_missed_pulses() {
    for approach in [false, true] {
        let mut game = Siege::new(7, Site::Ridge);
        let initial = game.material_cells();
        let intent = ShipIntent {
            thrust: if approach { 1. } else { 0. },
            laser: true,
            ..Default::default()
        };
        for _ in 0..60 {
            game.step(
                intent,
                surface_sortie::SurfaceTankAction {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        let [pilot, tank] = game.lasers().unwrap();
        assert_eq!(tank.charge_kj, Laser::CAPACITY_KJ);
        assert_eq!(pilot.cuts > 0, approach);
        if !approach {
            assert_eq!(pilot.charge_kj, Laser::CAPACITY_KJ - 60. * Laser::PULSE);
        }
        assert_eq!(game.dust().produced_cells, u64::from(pilot.cuts));
        assert_eq!(game.world.terrain_cannon_hits(), 0);
        check(&game, initial);
    }
}

#[test]
fn a_nearby_tank_blocks_the_pilots_cutter() {
    let mut game = Siege::new(7, Site::Ridge);
    let tank = game.world.tank_snapshot(game.tank).unwrap();
    let ship = &mut game.world.ships[0];
    // Look straight down through the tank at the road.
    ship.position = tank.assembly.chassis.position + Vec2::Y * 15.;
    ship.direction = -Vec2::Y;
    ship.laser_firing = true;
    let before = game.world.planet_terrain(0).unwrap().hash();
    fire(&mut game.world, game.tank, false);
    let beam = game.lasers().unwrap()[0].beam.unwrap();
    assert_eq!(beam.stop, LaserStop::Blocked);
    assert!(beam.to.y >= tank.assembly.chassis.position.y);
    assert_eq!(game.world.planet_terrain(0).unwrap().hash(), before);
}

mod load;

mod dig;

mod span;

mod pressure;

mod quarry;
