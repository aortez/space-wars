use super::*;

fn range(shape: GrainShape, tuning: WheelTuning, seconds: u32) -> ScorchedState {
    let mut s = configured(ScorchedConfig {
        shape,
        wheel_tuning: tuning,
        ..Default::default()
    });
    steps(&mut s, seconds * FIXED_HZ);
    s.command(Command::Barrage);
    s
}

fn drive(s: &mut ScorchedState, drive: f32, n: u32) {
    let action = ScorchedAction::Controls(Controls {
        drive,
        ..Default::default()
    })
    .encode();
    for _ in 0..n {
        ScorchedScenario::step(
            s,
            std::slice::from_ref(&action),
            Duration::from_secs_f32(DT),
        );
    }
}

pub(super) fn stats(s: &ScorchedState) -> engine_rapier::grass::damage::GrassDamage {
    s.grass().unwrap().damage_stats().unwrap()
}

pub(super) fn bare(s: &ScorchedState) -> ScorchedState {
    let mut bare = s.clone();
    bare.duel.grass = None;
    // Keep the second gun parked in both worlds.
    bare.duel.config.two_player = true;
    bare
}

pub(super) fn hit(s: &mut ScorchedState) -> host::Impact {
    for _ in 0..300 {
        steps(s, 1);
        if let Some(hit) = s.impact_events().first() {
            assert_eq!(s.impact_events().len(), 1);
            return hit.clone();
        }
    }
    panic!("round never reached a solid target")
}

#[test]
fn cutting_through_a_full_patch_preserves_the_hard_hit_and_its_single_burst() {
    for shape in SHAPES {
        let base = range(shape, WheelTuning::default(), 16);
        assert_eq!(observed(&base).tissues.len(), CAPACITY);
        for speed in [36., 37.] {
            let mut game = base.clone();
            game.duel.tanks[0].speed = speed;
            let mut control = bare(&game);
            for s in [&mut game, &mut control] {
                s.command(Command::Fire);
                assert_eq!(s.shots, 1);
                assert_eq!(s.shells.len(), 1);
            }
            let mut replay = game.clone();
            let mut passed = false;
            for _ in 0..200 {
                steps(&mut game, 1);
                steps(&mut control, 1);
                assert_eq!(game.shells.len(), control.shells.len());
                if game.shells.is_empty() {
                    break;
                }
                assert_eq!(game.shells[0].position, control.shells[0].position);
                assert_eq!(game.shells[0].velocity, control.shells[0].velocity);
                passed |= stats(&game).projectile_work > 0.;
            }
            assert!(passed);
            assert_eq!(game.impacts, 1);
            assert_eq!(game.impact_events().len(), 1);
            let a = &game.impact_events()[0];
            let b = &control.impact_events()[0];
            assert_eq!(a.source, b.source);
            assert_eq!(a.collider, b.collider);
            assert_eq!(a.point, b.point);
            assert_eq!(a.velocity, b.velocity);
            assert_eq!(a.absorbed, b.absorbed);
            assert_eq!(a.pushed, b.pushed);
            assert_eq!(game.tank_summary(1), control.tank_summary(1));
            assert_eq!(game.audit(), control.audit());
            let d = stats(&game);
            let (cuts, blast) = game.grass().unwrap().weapon_losses();
            assert!(cuts >= 2 && d.projectile_work > 0.);
            assert_eq!(cuts + blast, d.failures);
            assert!(d.rejected_rays == 0 && d.rejected_contacts == 0);
            assert!(a.ledger.payload.delivered <= f64::from(cannon::PAYLOAD));
            if speed == 36. {
                assert!(blast > 0 && d.blast_work > 0.);
                assert!((a.ledger.payload.absorbed - d.blast_work).abs() < 1e-5);
                assert!(a.point.x < 7.);
            } else {
                assert!(a.point.x > 20. && a.absorbed[1] > 0.);
                assert_eq!(d.blast_work, 0.);
            }
            assert_eq!(hit(&mut replay), *a);
            assert_eq!(
                game.grass().unwrap().inspection(),
                replay.grass().unwrap().inspection()
            );
            let before = game.grass().unwrap().inspection();
            ScorchedScenario::step(&mut game, &[], Duration::ZERO);
            assert_eq!(before, game.grass().unwrap().inspection());
            steps(&mut game, 10);
            assert!(game.shells.is_empty());
            assert_eq!(game.impacts, 1);
            assert_eq!(stats(&game).failures, d.failures);
        }
    }
}

#[test]
fn an_intervening_wall_stops_the_round_and_shields_the_patch_from_its_blast() {
    let mut s = range(GrainShape::Round, WheelTuning::default(), 16);
    let wall = PhysicsId::new(800_311);
    let b = BodyId::new(wall, BodyRole::PRIMARY);
    let cover = ColliderSpec::cuboid(ColliderId::new(wall, ColliderRole::PRIMARY, 0), 0.1, 4.);
    assert!(s.physics.insert_body(
        b,
        BodySpec {
            position: Vec2::new(2.5, -1.),
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[cover]
    ));
    s.command(Command::Fire);
    let i = hit(&mut s);
    assert_eq!(i.collider.entity, wall);
    assert!(i.point.x < 2.5 && i.point.distance_to(Vec2::new(4.5, -1.)) < cannon::BLAST.radius);
    let d = stats(&s);
    assert!(d.visibility_visits > 0 && d.rejected_rays == 0);
    assert_eq!((d.failures, d.blast_work, d.projectile_work), (0, 0., 0.));
}

#[test]
fn refused_crater_keeps_soil_but_never_refunds_the_shot_or_the_blast() {
    for shape in SHAPES {
        let mut s = configured(ScorchedConfig {
            shape,
            max_grains: 1,
            ..Default::default()
        });
        steps(&mut s, 16 * FIXED_HZ);
        s.command(Command::Barrage);
        let initial = observed(&s);
        let mat = s.audit().unwrap();
        let hash = s.terrain[0].hash;
        s.command(Command::Fire);
        hit(&mut s);
        let d = stats(&s);
        assert_eq!(s.rejected_blasts, 1);
        assert!(d.blast_work > 0. && d.projectile_work > 0. && d.loss[0] > 0);
        assert_eq!(mat, s.audit().unwrap());
        assert_eq!(hash, s.terrain[0].hash);
        let after = observed(&s);
        let mut exposed = false;
        let mut buried = false;
        for root in initial
            .tissues
            .iter()
            .filter(|t| t.role == Role::Root && t.organism == 2)
        {
            let now = after.tissues.iter().find(|t| t.id == root.id).unwrap();
            assert_eq!((root.cell, root.support), (now.cell, now.support));
            if now.health == 0 {
                assert_eq!(now.stores, [0; 3]);
                exposed = true;
            } else {
                buried = true;
            }
        }
        assert!(exposed && buried);
        steps(&mut s, 6 * FIXED_HZ);
        let late = observed(&s);
        assert!(
            late.tissues.iter().any(|t| t.organism == 2
                && t.role == Role::Root
                && late.ledger.roots[&t.id].eligible)
        );
    }
}

#[test]
fn wheel_loads_crush_shoots_once_without_drag_and_living_roots_pay_to_replace_them() {
    for shape in SHAPES {
        for tuning in [
            WheelTuning::default(),
            WheelTuning::REFERENCE,
            WheelTuning {
                radius: 0.8,
                ..Default::default()
            },
        ] {
            let mut game = range(shape, tuning, 8);
            let mut control = bare(&game);
            for s in [&mut game, &mut control] {
                steps(s, 30);
            }
            let parked = stats(&game);
            assert!(parked.steady > 0 && parked.presses == 0 && parked.failures == 0);
            let before = observed(&game);
            for (duration, dir) in [(90, -1.), (120, 0.), (135, 1.)] {
                for _ in 0..duration {
                    drive(&mut game, dir, 1);
                    drive(&mut control, dir, 1);
                    for b in game.running_gear[0].bodies() {
                        assert_eq!(game.physics.motion(b), control.physics.motion(b));
                    }
                }
                assert_eq!(game.tank_summary(0), control.tank_summary(0));
            }
            let cut = observed(&game);
            let d = stats(&game);
            assert!(d.presses >= d.failures && d.failures >= 2 && d.crush_work > 0.);
            assert_eq!(d.rejected_contacts, 0);
            assert_eq!(game.shots, 0);
            let dead: Vec<_> = cut.tissues.iter().filter(|t| t.health == 0).collect();
            assert_eq!(dead.len(), d.failures as usize);
            assert!(
                dead.iter()
                    .all(|t| t.role == Role::Shoot && t.organism == 1 && t.stores == [0; 3])
            );
            assert!(
                before
                    .tissues
                    .iter()
                    .filter(|t| t.role == Role::Root)
                    .all(|t| cut.ledger.roots[&t.id].eligible)
            );
            let left = live_shoots(&game, 1);
            let mut paid = false;
            for _ in 0..10 {
                steps(&mut game, FIXED_HZ);
                let o = observed(&game);
                if o.tissues.iter().any(|t| {
                    t.organism == 1
                        && t.role == Role::Shoot
                        && t.id > cut.tissues.last().unwrap().id
                }) {
                    paid = o.ledger.growth.iter().all(|&n| n > 0);
                    break;
                }
            }
            assert!(paid && live_shoots(&game, 1) > left);
            assert_eq!(stats(&game).failures, d.failures);
            game.command(Command::Reset);
            assert_eq!(game.grass().unwrap().damage_stats(), None);
            assert!(!game.firing);
        }
    }
}

#[test]
fn simultaneous_shells_cannot_spend_the_same_tissue_twice() {
    for shape in SHAPES {
        let mut s = range(shape, WheelTuning::default(), 16);
        let before = observed(&s);
        for (x, id) in [(4., 301), (5.5, 302)] {
            s.duel.spawn_shell(
                &mut s.physics,
                0,
                Vec2::new(x, 4.),
                Vec2::new(0., -30.),
                10,
                None,
                id,
                None,
            );
        }
        let mut expected = [0; 3];
        for _ in 0..30 {
            // Both rounds can cut blades before reaching soil. The surviving
            // roots share their remaining reserves after each separate step.
            let entering = observed(&s);
            steps(&mut s, 1);
            for t in entering
                .tissues
                .iter()
                .filter(|t| t.health > 0 && s.grass().unwrap().broken(t.id))
            {
                for (loss, share) in expected.iter_mut().zip(t.stores) {
                    *loss += share;
                }
            }
            assert_eq!(stats(&s).loss, expected);
            if s.impacts > 0 {
                break;
            }
        }
        let events = s.impact_events();
        assert_eq!(events.len(), 2);
        assert_ne!(events[0].source.id, events[1].source.id);
        let d = stats(&s);
        let after = observed(&s);
        let lost: Vec<_> = before
            .tissues
            .iter()
            .filter(|t| s.grass().unwrap().broken(t.id))
            .collect();
        assert!(!lost.is_empty());
        assert_eq!(lost.len() as u64, d.failures);
        let retained = total(&after);
        for (i, initial) in total(&before).into_iter().enumerate() {
            assert_eq!(
                initial,
                retained[i] + d.loss[i] + s.grass().unwrap().carriers.lost[i]
            );
        }
        let capacity: f64 = lost.iter().map(|t| 0.03 * f64::from(t.size)).sum();
        assert!((capacity - d.blast_work - d.projectile_work).abs() < 1e-5);
        assert_eq!(
            d.failures,
            after.tissues.iter().filter(|t| t.health == 0).count() as u64
        );
        steps(&mut s, 30);
        assert_eq!(stats(&s).failures, d.failures);
        assert_eq!(s.impacts, 2);
        s.audit().unwrap();
    }
}

fn kill_last_root(s: &mut ScorchedState) {
    // Isolate the center shoot and its root. The other two patches stay intact.
    let before = observed(s);
    let keep = [before.tissues[8].id, before.tissues[9].id];
    let omit = before
        .tissues
        .iter()
        .filter(|t| t.organism == 2 && !keep.contains(&t.id))
        .map(|t| t.id)
        .collect::<Vec<_>>();
    let mut g = s.duel.grass.take().unwrap();
    g.plants.remove_many(&omit).unwrap();
    g.bind(Land::new(&s.duel, &s.physics));
    s.duel.grass = Some(g);
    s.command(Command::Fire);
    hit(s);
    assert!(keep.iter().all(|&id| s.grass().unwrap().broken(id)));
}

#[test]
fn manual_fire_can_end_a_patch_for_the_rest_of_a_duel_and_its_aftermath() {
    shoot_last_root(
        Preset::GrassOnly,
        &[Role::Root, Role::Shoot, Role::Runner],
        0,
    );
    shoot_last_root(Preset::Living, &[Role::Root], 3);
}

fn shoot_last_root(grass: Preset, child_losses: &[Role], moss_losses: usize) {
    let mut s = ScorchedState::new(
        ScorchedConfig {
            shape: GrainShape::Round,
            grass,
            two_player: true,
            ..Default::default()
        },
        309,
    );
    steps(&mut s, 16 * FIXED_HZ);
    s.duel.tanks[0].elevation = 22_f32.to_radians();
    s.duel.tanks[0].speed = 36.;
    // The middle patch has already seeded a new patch inside the blast.
    // Only the parent's original pair is isolated by kill_last_root.
    let before = observed(&s);
    let (&child, &parent) = before.parents.first_key_value().unwrap();
    assert_eq!(parent, 2);
    kill_last_root(&mut s);
    assert_eq!(s.shots, 1);
    let killed: Vec<_> = before
        .tissues
        .iter()
        .filter(|t| t.organism == child && s.grass().unwrap().broken(t.id))
        .map(|t| t.role)
        .collect();
    assert_eq!(killed, child_losses);
    let mats = before
        .tissues
        .iter()
        .filter(|t| t.role == Role::Moss && s.grass().unwrap().broken(t.id))
        .count();
    assert_eq!(mats, moss_losses);
    assert_eq!(stats(&s).failures, (2 + killed.len() + mats) as u64);

    s.set_two_player(false);
    play_to_result(&mut s);
    let shots = s.shots;
    for _ in 0..180 {
        steps(&mut s, FIXED_HZ);
        let g = s.grass().unwrap();
        let o = g.observe();
        assert!(o.tissues.iter().all(|t| t.organism != parent));
        assert!(o.tissues.len() <= CAPACITY);
        assert!(g.carriers.attached.len() <= CAPACITY);
        assert!(g.carriers.clips.len() <= CAPACITY);
        assert!(g.carriers.moves.0.len() <= CAPACITY);
        assert!(g.carriers.poses.len() <= CAPACITY);
        assert_eq!(g.refused, 0);
    }
    assert_eq!(s.shots, shots);
    assert_eq!(stats(&s).rejected_contacts, 0);
    assert_eq!(stats(&s).rejected_rays, 0);
    assert!(live_shoots(&s, 1) + live_shoots(&s, 3) > 0);
    s.command(Command::Reset);
    assert_eq!(live_shoots(&s, 2), 3);
}

#[test]
fn a_shot_that_kills_the_last_root_cannot_restart_the_patch() {
    let mut s = range(GrainShape::Round, WheelTuning::default(), 16);
    kill_last_root(&mut s);
    steps(&mut s, 15 * FIXED_HZ);
    let alive = observed(&s);
    assert!(alive.tissues.iter().all(|t| t.organism != 2));
    assert!(live_shoots(&s, 1) > 0 && live_shoots(&s, 3) > 0);
    assert_eq!(stats(&s).failures, 2);
}

#[test]
fn shell_passage_without_an_explosion_near_the_patch_allows_paid_regrowth() {
    let mut s = range(GrainShape::Hexagon, WheelTuning::default(), 16);
    s.command(Command::PowerUp);
    let before = observed(&s);
    s.command(Command::Fire);
    hit(&mut s);
    let survivors = live_shoots(&s, 2);
    let st = stats(&s);
    assert!(st.projectile_work > 0. && st.blast_work == 0.);
    let mut replaced = false;
    for _ in 0..16 {
        steps(&mut s, FIXED_HZ);
        let o = observed(&s);
        if o.tissues.iter().any(|t| {
            t.organism == 2 && t.role == Role::Shoot && t.id > before.tissues.last().unwrap().id
        }) {
            assert!(o.ledger.growth.iter().all(|&g| g > 0));
            replaced = true;
            break;
        }
    }
    assert!(replaced && live_shoots(&s, 2) > survivors);
}

#[test]
fn a_tank_already_at_rest_can_crush_shoots_with_its_static_load() {
    for shape in SHAPES {
        let mut s = ScorchedState::grass_trial(shape, 309);
        steps(&mut s, 8 * FIXED_HZ);
        drive(&mut s, -1., 90);
        steps(&mut s, 210);
        let speed = s
            .physics
            .motion(s.tanks[0].body)
            .unwrap()
            .linear_velocity
            .length();
        let count = live_shoots(&s, 1);
        assert!(count > 0);
        s.command(Command::Barrage);
        steps(&mut s, 1);
        let d = stats(&s);
        assert!(speed < 0.1);
        assert!(d.steady > 0 && d.crush_work > 0. && d.failures > 0);
        assert_eq!(live_shoots(&s, 1) + d.failures as usize, count);
        steps(&mut s, FIXED_HZ);
        assert_eq!(stats(&s).failures, d.failures);
    }
}

#[test]
fn choosing_live_fire_or_cut_hills_keeps_the_other_trial_off_until_reset() {
    let mut s = ScorchedState::grass_trial(GrainShape::Round, 309);
    s.command(Command::Collapse);
    s.command(Command::Barrage);
    assert!(s.grass().unwrap().cut_started());
    assert!(!s.grass().unwrap().armed());
    s.command(Command::Reset);
    s.command(Command::Barrage);
    s.command(Command::Collapse);
    assert!(!s.grass().unwrap().cut_started());
    assert!(s.grass().unwrap().armed());
    s.command(Command::Select);
    s.command(Command::PowerUp);
    s.command(Command::Barrage);
    assert_eq!(s.tanks[1].speed, 37.);
    s.command(Command::Fire);
    assert_eq!(s.shells[0].owner, 1);
}
