use super::*;
use combat::{bare, hit, stats};
use transfers::cell;

fn fire(game: &mut ScorchedState) {
    steps(game, 2 * FIXED_HZ);
    game.command(Command::Barrage);
    game.command(Command::Fire);
    assert_eq!(game.shots, 1);
}

#[test]
fn only_the_surviving_rim_can_pay_for_new_moss() {
    // Same Round hill, different shot times. Firing before the tank
    // settles digs a second, remote site well outside any mat's reach.
    let mut game = ScorchedState::moss_trial(GrainShape::Round, 108);
    let mut remote = game.clone();
    remote.command(Command::Barrage);
    remote.command(Command::Fire);
    let far = hit(&mut remote).point;
    assert!(remote.audit().unwrap().loose > 0);
    steps(&mut remote, 15 * FIXED_HZ);
    let g = remote.grass().unwrap();
    assert!(
        cushions(&observed(&remote)).all(|t| g.pose(t.id).unwrap().position.distance_to(far) > 10.)
    );

    fire(&mut game);
    let site = CellCoord::new(105, 63);
    assert_eq!(game.terrain[0].terrain.cell(site).unwrap().material, DIRT);
    let before = observed(&game);
    let parent = cushions(&before).find(|t| t.cell == [104, 63]).unwrap();
    let near = hit(&mut game).point;
    let view = game.grass().unwrap().moss_impact().unwrap();
    assert_eq!(view.point, near);
    assert!(
        view.displaced
            .contains(&game.terrain[0].terrain.cell_center(site))
    );
    assert!(near.distance_to(far) > 10.);
    assert_eq!(
        game.terrain[0].terrain.cell(site),
        Some(engine_terrain::Cell::VOID)
    );
    assert_eq!(
        cushions(&observed(&game)).count(),
        cushions(&before).count()
    );
    let mut replay = game.clone();
    let until_four = 4 * FIXED_HZ - game.tick as u32;
    steps(&mut game, until_four);
    let prior = observed(&game);
    assert!(prior.tissues.iter().all(|t| t.cell != [105, 63]));
    steps(&mut game, FIXED_HZ);
    let after = observed(&game);
    let child = cushions(&after).find(|t| t.cell == [105, 63]).unwrap();
    assert_eq!(child.organism, parent.organism);
    assert_eq!(child.support, parent.support);
    assert!(after.connections.contains(&(parent.id, child.id)));
    let g = game.grass().unwrap();
    let purchase = g.moss.as_ref().unwrap().last.decisions.last().unwrap();
    assert_eq!(
        (purchase.cell, purchase.parent, purchase.cost),
        (child.cell, parent.id, [20; 3])
    );
    assert_eq!(purchase.limit, plants::Limit::Proposed);
    for i in 0..3 {
        assert!(after.ledger.growth[i] >= purchase.cost[i]);
        assert_eq!(
            total(&prior)[i] + after.ledger.intake[i],
            total(&after)[i]
                + after.ledger.maintenance[i]
                + after.ledger.growth[i]
                + after.ledger.loss[i]
        );
    }
    assert!(labels(&game).iter().any(|l| l == "New since impact   1"));
    steps(&mut game, FIXED_HZ);
    let dt = game.tick - replay.tick;
    steps(&mut replay, dt as u32);
    let settled = observed(&game);
    assert!(settled.ledger.surfaces[&child.id].eligible);
    assert!(game.grass().unwrap().sunlight(child.id).unwrap().intensity > 0.);
    assert_eq!(settled, observed(&replay));
}

#[test]
fn real_shell_and_blast_cut_moss_once_even_when_the_crater_is_refused() {
    for shape in SHAPES {
        // The first shell bursts by the far mat. The second crosses
        // the center mat on its way to a more distant hard target.
        for (seed, patch) in [(43, 2), (110, 1)] {
            for refuse in [false, true] {
                let mut config = ScorchedConfig {
                    shape,
                    grass: Preset::Moss,
                    cpu_driving: false,
                    ..Default::default()
                };
                if refuse {
                    config.max_grains = 1;
                }
                let mut game = ScorchedState::new(config, seed);
                let mut grass = ScorchedState::new(
                    ScorchedConfig {
                        grass: Preset::Trial,
                        ..config
                    },
                    seed,
                );
                let bed = game.grass().unwrap().moss.as_ref().unwrap();
                let target = bed.patches[patch].clone();
                let original = observed(&game);
                let hash = game.terrain[0].hash;
                fire(&mut game);
                fire(&mut grass);
                let a = hit(&mut game);
                let b = hit(&mut grass);
                assert_eq!(game.impacts, 1);
                assert_eq!(a.source, b.source);
                assert_eq!(a.collider, b.collider);
                assert_eq!(a.point, b.point);
                assert_eq!(a.velocity, b.velocity);
                assert_eq!(a.absorbed, b.absorbed);
                assert_eq!(a.pushed, b.pushed);
                assert_eq!(game.audit(), grass.audit());
                assert_eq!(game.tank_summary(1), grass.tank_summary(1));
                assert_eq!(game.rejected_blasts, u64::from(refuse));
                assert_eq!(game.terrain[0].hash == hash, refuse);
                assert_eq!(
                    game.grass()
                        .unwrap()
                        .moss_impact()
                        .unwrap()
                        .displaced
                        .is_empty(),
                    refuse
                );
                let after = observed(&game);
                for id in target.tissues {
                    let t = cell(&after, id);
                    assert_eq!((t.health, t.stores), (0, [0; 3]));
                    if refuse {
                        let old = cell(&original, id);
                        assert_eq!((t.support, t.cell), (old.support, old.cell));
                    }
                }
                let (direct, blast) = game.grass().unwrap().weapon_losses();
                let (other_direct, other_blast) = grass.grass().unwrap().weapon_losses();
                assert_eq!(direct + blast, stats(&game).failures);
                assert_eq!(direct + blast, other_direct + other_blast + 2);
                if seed == 43 {
                    assert_eq!(blast, other_blast + 2);
                } else {
                    assert_eq!(direct, other_direct + 2);
                }
                steps(&mut game, 10 * FIXED_HZ);
                assert!(!cushions(&observed(&game)).any(|t| t.organism == target.organism));
            }
        }
    }
}

#[test]
fn wheels_require_contact_and_cannot_kill_the_same_cushion_twice() {
    for shape in SHAPES {
        for wheel_tuning in [WheelTuning::default(), WheelTuning::REFERENCE] {
            let mut game = ScorchedState::new(
                ScorchedConfig {
                    shape,
                    grass: Preset::Moss,
                    cpu_driving: false,
                    wheel_tuning,
                    ..Default::default()
                },
                21,
            );
            steps(&mut game, 8 * FIXED_HZ);
            game.command(Command::Barrage);
            let mut control = bare(&game);
            for s in [&mut game, &mut control] {
                steps(s, 30);
                drive(s, 1., FIXED_HZ);
            }
            assert_eq!(stats(&game).failures, 0);
            for dir in [1., 1., -1., -1.] {
                for s in [&mut game, &mut control] {
                    drive(s, dir, FIXED_HZ);
                }
                for body in game.running_gear[0].bodies() {
                    assert_eq!(game.physics.motion(body), control.physics.motion(body));
                }
                let o = observed(&game);
                let d = stats(&game);
                let dead = o.tissues.iter().filter(|t| t.health == 0).count();
                assert_eq!(dead, d.failures as usize);
                assert!(d.crush_work > 0. && d.presses >= d.failures && d.rejected_contacts == 0);
                assert!(cushions(&o).any(|t| t.health == 0 && t.stores == [0; 3]));
                assert!(cushions(&o).any(|t| t.health == 100));
            }
        }
    }
}

#[test]
fn a_tank_can_coast_over_moss_after_the_win_without_power_or_new_shots() {
    let mut s = ScorchedState::new(
        ScorchedConfig {
            two_player: true,
            ..Default::default()
        },
        21,
    );
    steps(&mut s, 8 * FIXED_HZ + FIXED_HZ / 2);
    drive(&mut s, 1., FIXED_HZ);
    assert_eq!(stats(&s).failures, 0);
    let tank = &mut s.duel.tanks[1];
    tank.absorb(tank.armor.remaining());
    assert_eq!(s.winner(), Some(0));
    let mut coast = s.clone();
    s.command(Command::Fire);
    drive(&mut s, -1., FIXED_HZ);
    steps(&mut coast, FIXED_HZ);
    assert_eq!(s.shots, 0);
    assert_eq!(s.winner(), Some(0));
    for body in s.running_gear[0].bodies() {
        assert_eq!(s.physics.motion(body), coast.physics.motion(body));
    }
    assert_eq!(observed(&s), observed(&coast));
    assert!(stats(&s).crush_work > 0.);
    let g = s.grass().unwrap();
    let left = g.moss.as_ref().unwrap().patches[0].organism;
    assert!(cushions(&g.observe()).any(|t| t.organism == left && t.health == 0));
}
