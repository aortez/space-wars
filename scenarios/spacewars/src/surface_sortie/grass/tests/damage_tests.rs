use super::*;
use crate::tanks::{ShotOutcome, ShotStop, TankCommand};

fn living(o: &GrassObservation) -> usize {
    o.tissues
        .iter()
        .filter(|t| t.health > 0 && t.role == Role::Shoot)
        .count()
}

// An identical physical world, including the soil. Only tissue is absent.
pub(super) fn bare(game: &SurfaceSortieState) -> SurfaceSortieState {
    let mut plain = game.clone();
    plain.grass = None;
    plain.world.grass_damage = None;
    plain
}

fn range() -> (SurfaceSortieState, Vec2, Vec2, Vec2) {
    let mut game = noon();
    advance(&mut game, 1200);
    let o = game.grass_observation().unwrap();
    let right = Vec2::new(o.up.y, -o.up.x);
    assert_eq!(living(&o), 7);
    (game, o.position + o.up * 0.5, right, o.up)
}

#[test]
fn commanded_tank_crosses_rotating_ground_once_and_roots_pay_to_replace_shoots() {
    let mut game = fixture(1);
    advance(&mut game, 1800);
    let start = game.grass_observation().unwrap();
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
        if frame == 59 {
            assert_eq!(game.grass_observation().unwrap().damage.failures, 0);
        }
    }
    let cut = game.grass_observation().unwrap();
    assert!(start.up.dot(cut.up) < 0.999);
    assert_eq!((living(&cut), cut.contacts, cut.damage.failures), (0, 7, 7));
    assert!((cut.damage.crush_work - 0.21).abs() < 1e-6);
    assert!(cut.damage.loss[0] > 0);
    assert_eq!(cut.damage.rejected_contacts, 0);
    assert_eq!(cut.crushed, 0);
    SurfaceSortieScenario::step(&mut game, &[], Duration::ZERO);
    assert_eq!(game.grass_observation().unwrap(), cut);
    let mut replay = game.clone();
    let mut paid = [0; 3];
    for _ in 0..10 {
        advance(&mut game, 60);
        advance(&mut replay, 60);
        let o = game.grass_observation().unwrap();
        assert_eq!(o, replay.grass_observation().unwrap());
        for (sum, cost) in paid.iter_mut().zip(o.growth) {
            *sum += cost;
        }
    }
    let after = game.grass_observation().unwrap();
    assert!((1..7).contains(&living(&after)));
    assert!(paid.iter().all(|v| *v > 0));
    assert_eq!(after.damage.failures, 7);
    assert!(after.rejected_growth > cut.rejected_growth);
    assert!(game.world.remove_tank(tank));
    advance(&mut game, 600);
    assert_eq!(living(&game.grass_observation().unwrap()), 7);
}

#[test]
fn ship_above_the_bed_does_nothing_until_landing() {
    let (mut game, center, _, up) = range();
    let ship = &mut game.world.ships[0];
    ship.position = center + up * 9.5 - SHIP_PIVOT;
    ship.rotation_radians = rotation_for_direction(up);
    ship.direction = up;
    ship.velocity = Vec2::ZERO;
    ship.omega = 0.;
    let mut control = bare(&game);
    advance(&mut game, 120);
    let above = game.grass_observation().unwrap();
    assert_eq!((living(&above), above.damage.presses), (7, 0));
    advance(&mut game, 60);
    advance(&mut control, 180);
    let landed = game.grass_observation().unwrap();
    assert_eq!(
        game.world.ships[0].position,
        control.world.ships[0].position
    );
    assert_eq!(landed.contacts, 7);
    assert_eq!(landed.damage.failures, 2);
    assert!(landed.damage.crush_work > 0. && landed.damage.steady > above.damage.steady);
}

#[test]
fn walking_through_the_bed_matches_bare_ground() {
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
    let o = game.grass_observation().unwrap();
    assert_eq!((living(&o), o.damage.presses), (7, 0));
}

pub(super) fn rock(game: &mut SurfaceSortieState, point: Vec2) {
    game.world.debris.push(DebrisState::new(
        DebrisKind::Asteroid,
        point,
        Vec2::ZERO,
        3.,
        ASTEROID_DAMAGE_SCALAR,
        Color::WHITE,
    ));
    advance(game, 1);
}

// Drive the ordinary active-beam resolution directly so the beam can skim
// the whole row without embedding the firing ship's wings in the surface.
pub(super) fn pulse(game: &mut SurfaceSortieState, head: Vec2, right: Vec2) -> Vec<LaserHit> {
    game.world.ships[0].laser_beam = Some(LaserBeamState {
        head,
        direction: right,
        tail: head + right * 25.,
    });
    let hits = resolve_laser_hits(&mut game.world, &game.pilots);
    if let Some(bed) = game.grass.as_mut() {
        bed.apply_failures(&mut game.world);
    }
    hits
}

#[test]
fn laser_shares_one_pulse_and_keeps_its_solid_target_and_endpoint() {
    let (mut game, center, right, up) = range();
    rock(&mut game, center + right * 9. + up * 3.);
    let head = center - right * 4. + up * 0.4;
    let mut control = bare(&game);
    let [hit] = pulse(&mut game, head, right)[..] else {
        panic!("expected one laser hit")
    };
    let [plain] = pulse(&mut control, head, right)[..] else {
        panic!("expected the same hit")
    };
    assert_eq!(hit.target, LaserTarget::Debris(0));
    assert_eq!(
        (hit.shooter, hit.target, hit.point),
        (plain.shooter, plain.target, plain.point)
    );
    assert!(hit.damage > 0.9 * plain.damage && hit.damage < plain.damage);
    let cut = game.grass_observation().unwrap();
    assert_eq!((living(&cut), cut.damage.failures, cut.contacts), (0, 7, 7));
    assert!((cut.damage.laser_work - 0.21).abs() < 1e-6);
    pulse(&mut game, head, right);
    assert_eq!(game.grass_observation().unwrap().damage, cut.damage);
    // No free seed once the entire network dies.
    let bed = game.grass.as_mut().unwrap();
    for t in bed.plants.observe().tissues {
        if t.health > 0 {
            bed.plants.damage(t.id, 100).unwrap();
        }
    }
    advance(&mut game, 1200);
    assert!(game.grass_observation().unwrap().tissues.is_empty());
}

pub(super) fn shell(game: &mut SurfaceSortieState, at: Vec2, velocity: Vec2) {
    game.world
        .debris
        .push(DebrisState::new_shell(0, game.world.tick, at, velocity, 0.));
}

#[test]
fn shell_crosses_several_shoots_without_changing_its_flight_or_hard_hit() {
    let (mut game, center, right, up) = range();
    rock(&mut game, center + right * 9. + up * 3.);
    shell(&mut game, center + up * 2.25 - right * 5., right * 120.);
    let mut control = bare(&game);
    let mut hits = 0;
    let mut replay = game.clone();
    for _ in 0..9 {
        SurfaceSortieScenario::step(&mut replay, &[], Duration::ZERO);
        let _ = SurfaceSortieScenario::player_frame(&replay, 0);
        advance(&mut replay, 1);
        advance(&mut game, 1);
        advance(&mut control, 1);
        let trajectory = |s: &SurfaceSortieState| {
            s.world
                .debris
                .iter()
                .find(|d| d.kind == DebrisKind::Shell)
                .map(|d| (d.position, d.velocity, d.owner_id, d.physics_id))
        };
        assert_eq!(trajectory(&game), trajectory(&control));
        assert_eq!(trajectory(&game), trajectory(&replay));
        assert_eq!(game.grass_observation(), replay.grass_observation());
        assert_eq!(game.world.shot_hits, replay.world.shot_hits);
        assert_eq!(game.world.shot_hits, control.world.shot_hits);
        for hit in game.world.shot_hits.values() {
            assert!(matches!(hit.target, MechanicalEntity::Debris(_)) && hit.health > 0.);
            hits += 1;
        }
        assert!(game.world.blast_hits.is_empty());
    }
    let o = game.grass_observation().unwrap();
    assert_eq!((hits, o.damage.failures), (1, 7));
    assert!((o.damage.projectile_work - 0.21).abs() < 1e-6);
}

#[test]
fn hard_wall_stops_both_paths_and_simultaneous_shells_do_not_charge_a_shoot_twice() {
    let (mut game, center, right, up) = range();
    block(&mut game.world, 91_000, center + up * 1.5, 1.5);
    advance(&mut game, 1);
    let mut laser = game.clone();
    pulse(&mut laser, center - right * 4. + up * 0.4, right);
    let o = laser.grass_observation().unwrap();
    assert!(o.damage.failures > 0 && o.damage.failures < 4);
    assert!(
        o.tissues
            .iter()
            .filter(|t| t.role == Role::Shoot && (t.pose.position - center).dot(right) > 0.)
            .all(|t| t.health > 0)
    );
    for sign in [-1., 1.] {
        shell(
            &mut game,
            center + up * 2.25 - right * (sign * 6.),
            right * (120. * sign),
        );
    }
    advance(&mut game, 8);
    let o = game.grass_observation().unwrap();
    assert!((2..=4).contains(&o.damage.failures), "{:?}", o.damage);
    assert!((o.damage.projectile_work - 0.03 * o.damage.failures as f64).abs() < 1e-6);
    assert!(
        o.tissues
            .iter()
            .filter(|t| t.role == Role::Shoot && (t.pose.position - center).dot(right).abs() < 1.1)
            .all(|t| t.health > 0)
    );
}

#[test]
fn commanded_round_bursts_once_and_shares_its_payload_with_visible_shoots() {
    let (mut game, center, right, up) = range();
    let tank = game.place_grass_tank(-6.).unwrap();
    advance(&mut game, 60);
    let mut control = bare(&game);
    let mut wall = game.clone();
    block(
        &mut wall.world,
        91_000,
        center + right * 1.5 + up * 0.4,
        0.4,
    );
    let lob = |state: &mut SurfaceSortieState| {
        let before = state.world.terrain_cannon_hits();
        for t in 0..160 {
            assert!(state.world.command_tank(
                tank,
                TankCommand {
                    brake: true,
                    fire: t == 0,
                    power: cannon::MIN_POWER,
                    elevation: 75.0_f32.to_radians(),
                    ..Default::default()
                }
            ));
            advance(state, 1);
            if let [shot] = &state.world.tank_shots_ended[..] {
                assert_eq!(shot.tank, tank);
                assert_eq!(state.world.terrain_cannon_hits(), before + 1);
                let end = shot.end.clone().unwrap();
                assert_eq!(
                    end.outcome,
                    ShotOutcome::Burst {
                        on: Some(ShotStop::Ground)
                    }
                );
                return end;
            }
        }
        panic!("the round must land");
    };
    let end = lob(&mut game);
    let plain = lob(&mut control);
    assert_eq!((end.tick, end.position), (plain.tick, plain.position));
    let ledger = end.ledger.unwrap();
    assert!(ledger.payload.delivered <= ledger.payload.budget);
    assert!(ledger.kinetic.delivered <= ledger.kinetic.budget);
    let o = game.grass_observation().unwrap();
    assert_eq!(o.damage.failures, 7);
    assert!((o.damage.projectile_work - 0.03).abs() < 1e-6);
    assert!((o.damage.blast_work - 0.18).abs() < 1e-6);
    assert!((ledger.kinetic.absorbed - o.damage.projectile_work).abs() < 1e-6);
    assert!(ledger.payload.absorbed >= o.damage.blast_work);
    lob(&mut wall);
    let sheltered = wall.grass_observation().unwrap();
    assert!(
        sheltered.damage.blast_work > 0. && sheltered.damage.blast_work < o.damage.blast_work,
        "{:?}",
        sheltered.damage
    );
    assert!(
        sheltered
            .tissues
            .iter()
            .filter(|t| t.role == Role::Shoot && (t.pose.position - center).dot(right) > 1.6)
            .all(|t| t.health > 0)
    );
    advance(&mut game, 1);
    assert_eq!(game.grass_observation().unwrap().damage.failures, 7);
}

#[test]
fn a_terrain_stop_keeps_the_last_sweep_and_queues_only_one_cut() {
    let (mut game, center, _, up) = range();
    let before = game.world.terrain_cannon_hits();
    shell(&mut game, center + up * 4., -up * 180.);
    let mut plain = bare(&game);
    for _ in 0..4 {
        advance(&mut game, 1);
        advance(&mut plain, 1);
        assert_eq!(
            game.world.terrain_cannon_hits(),
            plain.world.terrain_cannon_hits()
        );
        if game.world.terrain_cannon_hits() > before {
            break;
        }
    }
    let o = game.grass_observation().unwrap();
    assert_eq!(game.world.terrain_cannon_hits(), before + 1);
    assert!(o.damage.projectile_work > 0., "{:?}", o.damage);
    assert_eq!(o.damage.blast_work, 0.);
    advance(&mut game, 1);
    advance(&mut plain, 1);
    assert_eq!(
        game.world.terrain_removed_cells(),
        plain.world.terrain_removed_cells()
    );
    assert_eq!(
        game.grass_observation().unwrap().damage.failures,
        o.damage.failures
    );
}

#[test]
fn match_laser_hits_one_patch_without_drawing_from_the_other() {
    let mut game = SurfaceSortieScenario::init_material_match(42);
    game.enable_match_plants();
    advance(&mut game, 1);
    let before = game.grass_observation().unwrap();
    let shoot = before
        .tissues
        .iter()
        .find(|t| t.role == Role::Shoot)
        .unwrap();
    let up = shoot.pose.up;
    let right = Vec2::new(up.y, -up.x);
    pulse(
        &mut game,
        shoot.pose.position - up * 0.15 - right * 2.,
        right,
    );
    let cut = game.grass_observation().unwrap();
    assert!(cut.damage.failures > 0 && cut.damage.laser_work > 0.);
    assert_eq!(cut.contacts, 6);
    for t in before.tissues.iter().filter(|t| t.support != shoot.support) {
        assert!(cut.tissues.contains(t));
    }
    let mut reset = SurfaceSortieScenario::init_material_match(42);
    reset.enable_match_plants();
    advance(&mut reset, 1);
    assert_eq!(reset.grass_observation().unwrap(), before);
}
