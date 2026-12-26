use super::super::damage_tests::{bare, pulse, rock, shell};
use super::*;
use crate::tanks::{ShotOutcome, ShotStop, TankCommand};

fn range() -> (SurfaceSortieState, Vec2, Vec2, Vec2) {
    let mut game = steady();
    advance(&mut game, 1200);
    let o = game.grass_observation().unwrap();
    (
        game,
        o.position + o.up * 0.5,
        Vec2::new(o.up.y, -o.up.x),
        o.up,
    )
}

fn dead(o: &GrassObservation, role: Role) -> usize {
    o.tissues
        .iter()
        .filter(|t| t.role == role && t.health == 0)
        .count()
}

#[test]
fn one_beam_pays_for_both_species_and_keeps_its_hard_endpoint() {
    let (mut game, center, right, up) = range();
    rock(&mut game, center + right * 9. + up * 3.);
    let head = center - right * 6. + up * 0.17;
    let mut plain = bare(&game);
    let mut blocked = game.clone();
    block(
        &mut blocked.world,
        91_002,
        center - right * 3.5 + up * 0.5,
        0.5,
    );
    advance(&mut blocked, 1);
    pulse(&mut blocked, head, right);
    let behind = blocked.grass_observation().unwrap();
    let [hit] = pulse(&mut game, head, right)[..] else {
        panic!("expected a hard target")
    };
    let [reference] = pulse(&mut plain, head, right)[..] else {
        panic!()
    };
    assert_eq!(
        (hit.shooter, hit.target, hit.point),
        (reference.shooter, reference.target, reference.point)
    );
    assert!(hit.damage < reference.damage && hit.damage > 0.9 * reference.damage);
    let cut = game.grass_observation().unwrap();
    let n = dead(&cut, Role::Moss);
    assert!(n >= 2 && dead(&cut, Role::Shoot) > 0);
    assert!(dead(&behind, Role::Moss) < n);
    assert!(behind.damage.failures < cut.damage.failures);
    assert_eq!(cut.damage.failures as usize, n + dead(&cut, Role::Shoot));
    assert!((cut.damage.laser_work - cut.damage.failures as f64 * 0.03).abs() < 1e-6);
    assert!(cut.damage.loss[0] > 0);
    pulse(&mut game, head, right);
    assert_eq!(game.grass_observation().unwrap().damage, cut.damage);
}

#[test]
fn a_shell_severs_moss_at_the_ground_stop_even_if_terrain_is_full() {
    for full in [false, true] {
        let (mut game, _, _, up) = range();
        let old = game.grass_observation().unwrap();
        let target = tissue(&old, 2);
        if full {
            game.world
                .enable_loose_terrain(engine_rapier::terrain::LooseTerrainConfig {
                    max_grains: 1,
                    ..Default::default()
                })
                .unwrap();
        }
        shell(&mut game, target.pose.position + up * 4., -up * 180.);
        let mut plain = bare(&game);
        let hash = game.planet_terrain(0).unwrap().hash();
        let mut hits = 0;
        for _ in 0..6 {
            advance(&mut game, 1);
            advance(&mut plain, 1);
            assert_eq!(
                game.world.terrain_cannon_hits(),
                plain.world.terrain_cannon_hits()
            );
            assert_eq!(game.world.shot_hits, plain.world.shot_hits);
            assert_eq!(
                game.planet_terrain(0).unwrap().hash(),
                plain.planet_terrain(0).unwrap().hash()
            );
            if game.world.terrain_cannon_hits() > hits {
                hits += 1;
                let shot = game.grass_observation().unwrap();
                assert_eq!(tissue(&shot, 2).health, 0);
                assert!(
                    (shot.damage.projectile_work - 0.03 * shot.damage.failures as f64).abs() < 1e-6
                );
                assert_eq!(shot.damage.blast_work, 0.);
            }
        }
        assert_eq!(hits, 1);
        assert_eq!(
            game.terrain_diagnostics().rejected_releases,
            u64::from(full)
        );
        assert_eq!(game.planet_terrain(0).unwrap().hash() == hash, full);
        let o = game.grass_observation().unwrap();
        assert_eq!(tissue(&o, 2).support.is_some(), full);
        assert_eq!(tissue(&o, 2).health, 0);
    }
}

#[test]
fn crossing_the_mat_as_a_spaceling_or_in_a_tank_keeps_the_same_motion() {
    let (mut game, center, right, up) = range();
    game.pilots[0] = SurfacePilot::standing(
        &mut game.world,
        PlayerId::PLAYER_1,
        center + up * (0.1 + spaceling_geometry::HALF_HEIGHT) - right * 3.5,
        rotation_for_direction(up),
    );
    advance(&mut game, 30);
    let mut control = bare(&game);
    for _ in 0..96 {
        let input = SurfaceSortieAction {
            horizontal: 1.,
            ..Default::default()
        };
        for state in [&mut game, &mut control] {
            SurfaceSortieScenario::step(state, &[input.encode(PlayerId::PLAYER_1)], DT);
        }
        assert_eq!(game.spaceling_snapshot(0), control.spaceling_snapshot(0));
    }
    assert!((game.observation(0).position - center).dot(right) > 3.5);
    assert_eq!(game.grass_observation().unwrap().damage.presses, 0);

    let mut game = mixed(1);
    advance(&mut game, 1800);
    let tank = game.place_grass_tank(-5.).unwrap();
    let mut control = bare(&game);
    for frame in 0..300 {
        let cmd = TankCommand {
            drive: if (60..260).contains(&frame) { 1. } else { 0. },
            brake: !(60..260).contains(&frame),
            ..Default::default()
        };
        for state in [&mut game, &mut control] {
            assert!(state.world.command_tank(tank, cmd));
            advance(state, 1);
        }
        assert_eq!(game.tank_snapshot(tank), control.tank_snapshot(tank));
    }
    let o = game.grass_observation().unwrap();
    assert!(dead(&o, Role::Moss) > 0 && dead(&o, Role::Shoot) > 0);
    assert_eq!(o.damage.rejected_contacts, 0);
    assert!((o.damage.crush_work - 0.03 * o.damage.failures as f64).abs() < 1e-6);
}

#[test]
fn a_ship_only_compresses_the_mat_after_touchdown() {
    let (mut game, center, right, up) = range();
    let ship = &mut game.world.ships[0];
    ship.position = center - right * 1. + up * 9.5 - SHIP_PIVOT;
    ship.rotation_radians = rotation_for_direction(up);
    ship.direction = up;
    ship.velocity = Vec2::ZERO;
    ship.omega = 0.;
    let mut control = bare(&game);
    advance(&mut game, 120);
    assert_eq!(game.grass_observation().unwrap().damage.presses, 0);
    advance(&mut game, 60);
    advance(&mut control, 180);
    assert_eq!(
        game.world.ships[0].position,
        control.world.ships[0].position
    );
    let landed = game.grass_observation().unwrap();
    assert!(dead(&landed, Role::Moss) > 0);
    assert!(landed.damage.crush_work > 0.);
}

#[test]
fn real_tank_round_shares_one_payload_and_keeps_the_burst_location() {
    let (mut game, _, _, _) = range();
    let tank = game.place_grass_tank(-6.).unwrap();
    advance(&mut game, 60);
    let mut control = bare(&game);
    let fire = |game: &mut SurfaceSortieState| {
        for tick in 0..160 {
            assert!(game.world.command_tank(
                tank,
                TankCommand {
                    brake: true,
                    fire: tick == 0,
                    power: cannon::MIN_POWER,
                    elevation: 75.0_f32.to_radians(),
                    ..Default::default()
                }
            ));
            advance(game, 1);
            if let [shot] = &game.world.tank_shots_ended[..] {
                return shot.end.clone().unwrap();
            }
        }
        panic!("round did not land");
    };
    let end = fire(&mut game);
    let reference = fire(&mut control);
    assert_eq!(
        (end.tick, end.position),
        (reference.tick, reference.position)
    );
    assert_eq!(
        end.outcome,
        ShotOutcome::Burst {
            on: Some(ShotStop::Ground)
        }
    );
    let ledger = end.ledger.unwrap();
    assert!(ledger.payload.delivered <= ledger.payload.budget);
    assert!(ledger.kinetic.delivered <= ledger.kinetic.budget);
    let o = game.grass_observation().unwrap();
    assert!(dead(&o, Role::Moss) > 0 && dead(&o, Role::Shoot) > 0);
    assert!(o.damage.blast_work > 0. && o.damage.blast_work <= ledger.payload.absorbed);
    let spent = o.damage.projectile_work + o.damage.blast_work + o.damage.crush_work;
    assert!((spent - 0.03 * o.damage.failures as f64).abs() < 1e-6);
    advance(&mut game, 1);
    assert_eq!(game.world.terrain_cannon_hits(), 1);
    assert_eq!(
        game.grass_observation().unwrap().damage.failures,
        o.damage.failures
    );
}
