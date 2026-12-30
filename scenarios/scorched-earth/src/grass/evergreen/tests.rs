use super::*;
use crate::grass::tests::{steps, total};

mod cuts;
mod duel;
mod fire;

fn fixture() -> ScorchedState {
    ScorchedState::evergreen_trial(GrainShape::Hexagon, 320)
}

fn grove(s: &ScorchedState) -> &Grove {
    s.grass().unwrap().grove.as_ref().unwrap()
}

#[test]
fn ordinary_seed_survey_preserves_the_bed_hills_tanks_and_rng() {
    for shape in [GrainShape::Hexagon, GrainShape::Round] {
        let mut counts = [0; 3];
        for seed in (0..1000).step_by(10).chain([19, 309, u64::MAX]) {
            let plain = ScorchedState::new(
                ScorchedConfig {
                    shape,
                    cpu_driving: false,
                    ..Default::default()
                },
                seed,
            );
            let s = ScorchedState::evergreen_trial(shape, seed);
            assert_eq!(
                plain.duel.observe(plain.world()).payload,
                s.duel.observe(s.world()).payload
            );
            assert_eq!(
                plain.grass().unwrap().observe(),
                s.grass().unwrap().observe()
            );
            assert!(plain.grass().unwrap().grove.is_none());
            let g = grove(&s);
            counts[g.trees.len()] += 1;
            assert_eq!(
                g.placement.attempts,
                g.placement.no_shelf + g.placement.refused + g.placement.occupied + g.trees.len()
            );
            assert_eq!(s.body_count() - plain.body_count(), 55 * g.trees.len());
            assert_eq!(
                s.physics.joint_count() - plain.physics.joint_count(),
                82 * g.trees.len()
            );
            if let [a, b] = g.trees.as_slice() {
                assert!(b.origin.x - a.origin.x >= CLEARANCE * 2.);
            }
            for p in &g.trees {
                // Check the actual boxes, not just the tissue endpoints.
                // The first meter of trunk alone may meet the hillside.
                let own: Vec<_> = p.wood.values().map(|b| b.body.entity).collect();
                for b in p.wood.values().filter(|b| p.wood.contains_key(&b.parent)) {
                    let m = s.physics.motion(b.body).unwrap();
                    assert!(
                        s.physics.current_cuboid_is_clear(
                            m.position,
                            m.angle,
                            Vec2::new(b.shape.width, b.shape.length) * 0.5,
                            CollisionGroups::ALL,
                            &own
                        ),
                        "{shape:?} {seed} {:?}",
                        b.shape.rest
                    );
                }
                for (i, tank) in s.tanks.iter().enumerate() {
                    assert!(
                        (s.physics.motion(tank.body).unwrap().position.x - p.origin.x).abs()
                            >= CLEARANCE + 2.
                    );
                    assert!((s.barrel(i).muzzle.x - p.origin.x).abs() >= CLEARANCE);
                }
            }
        }
        assert_eq!(counts, [0, 17, 86], "{shape:?}");
    }
}

#[test]
fn both_specimens_bring_the_captured_tissue_and_pay_for_their_next_thirty_ticks() {
    let mut s = fixture();
    assert_eq!(grove(&s).trees.len(), 2);
    let hill = ground(&s.duel, s.world()).unwrap();
    let stock = tree::grown_conifer();
    for p in &grove(&s).trees {
        let o = p.plants.observe();
        let mut actual = Established::of(&o, p.imported.organism).unwrap();
        actual.age += tree::GROWN_TICK;
        assert_eq!(actual, stock);
        assert_eq!(total(&o), p.imported.reserves);
        assert_eq!(o.ledger.intake, [0; 3]);
        assert_eq!(p.wood.len(), 54);
        assert_eq!(p.foliage_count(), 37);
        assert_eq!(p.roots.len(), 28);
        let plate_mass = p
            .roots
            .iter()
            .map(|r| f32::from(r.size) * structure::ROOT_MASS)
            .sum::<f32>();
        assert!((s.physics.body_mass(p.plate).unwrap() - plate_mass).abs() < 0.001);
        let env = biology::Habitat::new(
            Land::new(&s.duel, s.world()),
            p.plate,
            Frame::of(&s.physics, p.plate),
            &s.grass().unwrap().carriers,
        );
        for t in &p.roots {
            let j = s.physics.connection(p.anchors[&t.id]).unwrap();
            assert_eq!((j.root_body, j.body), (hill.assembly.body(), p.plate));
            assert_eq!(j.connection, structure::root_grip(t.size));
            assert!(env.soil(t.cell).is_some());
        }
        for b in p.wood.values() {
            assert_eq!(s.physics.connection(b.hinge()).unwrap().body, b.body);
            assert!((s.physics.body_mass(b.body).unwrap() - b.shape.mass.mass).abs() < 0.001);
        }
    }
    let mut stores: Vec<_> = grove(&s)
        .trees
        .iter()
        .map(|p| p.imported.reserves)
        .collect();
    let mut shaded = 0;
    for second in 1..=30 {
        steps(&mut s, FIXED_HZ);
        for (p, previous) in grove(&s).trees.iter().zip(&mut stores) {
            let o = p.plants.observe();
            assert_eq!(o.tick, second);
            let next = total(&o);
            let l = &o.ledger;
            for i in 0..3 {
                assert_eq!(
                    previous[i] + l.intake[i],
                    next[i] + l.growth[i] + l.maintenance[i] + l.loss[i]
                );
            }
            *previous = next;
            assert!(l.maintenance.iter().all(|&v| v > 0) && l.intake.iter().all(|&v| v > 0));
            assert!(p.balance.mass > 0 && p.balance.hinge_load > 0 && p.balance.anchor_load > 0);
            assert_eq!(p.breaks, 0);
            assert_eq!(p.balance.anchors as usize, p.anchors.len());
            assert!(p.pulled.is_empty());
            assert!(p.queries <= MAX_FOLIAGE + tree::MAX_PROBES);
            shaded += p.shaded;
        }
    }
    assert!(shaded > 0);
    assert!(
        grove(&s)
            .trees
            .iter()
            .all(|p| p.spent.iter().all(|&cost| cost > 0))
    );
    assert_eq!(s.grass().unwrap().refused, 0);
    assert_eq!(s.shots, 0);
}

#[test]
fn replay_pause_restart_and_leaving_the_hills() {
    let mut s = fixture();
    let initial = s.observation_hash();
    let counts = |s: &ScorchedState| (s.body_count(), s.collider_count(), s.physics.joint_count());
    let populated = counts(&s);
    let mut replay = fixture();
    for _ in 0..4 {
        steps(&mut s, FIXED_HZ);
        steps(&mut replay, FIXED_HZ);
        s.command(Command::Fire);
        ScorchedScenario::step(&mut s, &[], Duration::ZERO);
        ScorchedScenario::render_frame(&s);
        assert_eq!(s.observation_hash(), replay.observation_hash());
        for p in &grove(&s).trees {
            for b in p.wood.values() {
                assert_eq!(s.physics.motion(b.body), replay.physics.motion(b.body));
            }
        }
    }
    for _ in 0..2 {
        s.command(Command::Reset);
        assert_eq!(s.observation_hash(), initial);
        assert_eq!(counts(&s), populated);
    }
    s.command(Command::Barrage);
    assert!(s.grass().unwrap().armed());
    s.command(Command::Barrage);
    assert!(s.grass().is_none());
    let plain = ScorchedState::new(
        ScorchedConfig {
            grass: Preset::Bare,
            ..s.config
        },
        s.seed,
    );
    assert_eq!(counts(&s), counts(&plain));
    for p in &grove(&replay).trees {
        assert!(!s.physics.contains_body(p.plate));
        assert!(
            p.wood
                .values()
                .all(|b| !s.physics.contains_body(b.body) && !s.physics.contains_joint(b.hinge()))
        );
        assert!(p.anchors.values().all(|&j| !s.physics.contains_joint(j)));
    }
}

#[test]
fn both_layers_claim_space_and_share_light() {
    let mut s = fixture();
    let mut control = ScorchedState::new(
        ScorchedConfig {
            cpu_driving: false,
            ..Default::default()
        },
        320,
    );
    control.duel.firing = false;
    steps(&mut s, FIXED_HZ);
    steps(&mut control, FIXED_HZ);
    let bed = s.grass().unwrap();
    let hill = ground(&s.duel, s.world()).unwrap();
    let g = grove(&s);
    let p = &g.trees[0];
    // Roots claim space in both directions, even where there is no
    // collision shape above the dirt.
    let lateral = p.roots.iter().find(|t| t.cell == [1, -4]).unwrap();
    let local =
        Frame::of(&s.physics, hill.assembly.body()).local(p.root_position(&s.physics, lateral));
    let c = hill.terrain.local_to_cell(local).unwrap();
    let mut env = Habitat::new(Land::new(&s.duel, s.world()), &bed.carriers);
    assert!(env.space_available([c.x, c.y], Role::Root, 1));
    env.grove = Some(g);
    assert!(!env.space_available([c.x, c.y], Role::Root, 1));
    let root = bed
        .observe()
        .tissues
        .into_iter()
        .find(|t| t.role == Role::Root)
        .unwrap();
    let mut at = bed.pose(root.id).unwrap().position;
    if at.x == 0. {
        at.x += 0.01;
    }
    let e = biology::Habitat::new(
        Land::new(&s.duel, s.world()),
        p.plate,
        Frame { at, angle: 0. },
        &bed.carriers,
    );
    assert!(e.soil([0, 0]).is_some());
    assert!(!e.space_available([0, 0], Role::Root, 1));
    for role in [Role::Shoot, Role::Moss] {
        assert!(
            bed.observe()
                .tissues
                .iter()
                .filter(|t| t.role == role)
                .any(|t| {
                    bed.sunlight(t.id).is_some_and(|light| {
                        light.intensity == 0.
                            && light.first_blocker.is_some_and(|id| id.0 >= FIRST_PLATE)
                    }) && control
                        .grass()
                        .unwrap()
                        .sunlight(t.id)
                        .is_some_and(|light| light.intensity == 1000.)
                })
        );
    }
    // Probe the edge of a needle fan, clear of the opaque wood.
    let (mut crown, _) = g.canopy(Land::new(&s.duel, s.world()), &bed.carriers);
    let highest = crown
        .disks
        .iter()
        .max_by(|a, b| a.center.y.total_cmp(&b.center.y))
        .unwrap();
    crown.receivers = vec![engine_core::lighting::Receiver {
        position: highest.center - Vec2::Y * 0.8 + Vec2::X * 0.34,
        surface: None,
    }];
    let sample = |canopy: &engine_rapier::plant_light::TerrainCanopy| {
        PlantLight::publish_terrain_with_canopy(
            &mut LightingPublisher::default(),
            1,
            full_sun(Vec2::Y),
            &hill,
            &[],
            OPTICAL_NAMESPACE,
            &|_| None,
            canopy,
        )
        .unwrap()
        .canopy[0]
            .intensity
    };
    assert_eq!(sample(&crown), 600.);
    crown.disks.clear();
    assert_eq!(sample(&crown), 1000.);
}

#[test]
fn dead_wood_stands_and_fallen_wood_survives_its_tissues() {
    let mut s = fixture();
    let g = s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap();
    let p = &mut g.trees[0];
    let body = p.wood.values().next().unwrap().body;
    let mass = s.physics.body_mass(body);
    // Sever one outer tip and exhaust the biology on both sides.
    let b = p.wood.values().last().unwrap();
    let tip = b.body;
    let hinge = b.hinge();
    p.separate(&mut s.physics, hinge);
    for t in p.plants.observe().tissues {
        p.plants.damage(t.id, 100).unwrap();
    }
    g.sync(&mut s.physics);
    let y = s.physics.motion(tip).unwrap().position.y;
    steps(&mut s, 15 * FIXED_HZ);
    let p = &grove(&s).trees[0];
    assert_eq!(p.wood.len(), 54);
    assert!(
        p.wood
            .values()
            .all(|b| !b.alive && s.physics.contains_body(b.body))
    );
    assert_eq!(s.physics.body_mass(body), mass);
    assert!(
        s.physics
            .contains_joint(p.wood.values().next().unwrap().hinge())
    );
    assert!(s.physics.motion(tip).unwrap().position.y < y - 1.);
    assert!(!s.physics.contains_joint(hinge));
    assert!(
        p.plants
            .observe()
            .tissues
            .iter()
            .all(|t| t.organism == p.imported.organism)
    );
}

#[test]
fn growth_caps_cannot_use_the_last_break_slot() {
    let mut s = fixture();
    let p = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    let mut intents = Vec::new();
    for (role, left) in [
        (Role::Root, MAX_ROOTS - p.roots.len()),
        (Role::Wood, MAX_WOOD - p.wood.len()),
        (Role::Shoot, MAX_FOLIAGE - p.foliage_count()),
    ] {
        for i in 0..=left {
            intents.push(Intent::Grow {
                role,
                parent: 1,
                size: 1,
                cell: [i as i32, 3],
                support: Some(p.tree.support),
            });
        }
    }
    intents.push(Intent::Develop { tissue: 1 });
    assert_eq!(p.reserve_growth(&mut intents), 3);
    assert_eq!(
        intents.len(),
        MAX_WOOD + MAX_FOLIAGE + MAX_ROOTS - p.plants.observe().tissues.len() + 1
    );
    assert!(matches!(intents.last(), Some(Intent::Develop { .. })));
    let ids: Vec<_> = p.wood.values().map(Branch::hinge).collect();
    for id in ids {
        p.separate(&mut s.physics, id);
    }
    let o = p.plants.observe();
    assert_eq!(
        o.tissues
            .iter()
            .map(|t| t.organism)
            .collect::<BTreeSet<_>>()
            .len(),
        p.wood.len() + 1
    );
    assert_eq!(o.config.max_organisms, MAX_WOOD + 1);
    assert!(p.wood.values().all(|b| s.physics.contains_body(b.body)));
}

#[test]
fn a_solver_break_creates_a_fragment_and_a_pulled_root_stays_bare() {
    let mut s = fixture();
    steps(&mut s, FIXED_HZ);
    let pine = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    let (&root, &grip) = pine.anchors.iter().next_back().unwrap();
    pine.separate(&mut s.physics, grip);
    let tip = pine.wood.values().last().unwrap().body;
    s.physics.apply_impulse(tip, Vec2::X * 20., true);
    steps(&mut s, FIXED_HZ);
    let pine = &grove(&s).trees[0];
    let o = pine.plants.observe();
    assert!(pine.breaks > 0);
    assert!(
        o.tissues
            .iter()
            .any(|t| t.organism != pine.imported.organism)
    );
    assert!(s.physics.contains_body(tip));
    assert!(pine.pulled.contains(&root));
    assert!(!pine.anchors.contains_key(&root));
    assert_eq!(
        o.tissues.iter().find(|t| t.id == root).unwrap().bare_ticks,
        1
    );
}

#[test]
fn no_ground_or_a_blocked_sky_does_not_create_an_empty_plate() {
    let mut s = ScorchedState::new(Default::default(), 320);
    let id = PhysicsId::new(1 << 38);
    let block = BodyId::new(id, BodyRole::PRIMARY);
    assert!(s.physics.insert_body(
        block,
        BodySpec {
            position: Vec2::new(0., 4.),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            50.,
            0.5
        )]
    ));
    let n = s.body_count();
    let g = Grove::plant(&s.duel, &mut s.physics, s.duel.grass.as_ref().unwrap());
    assert_eq!(g.inspection()["skipped"], 2);
    assert!(g.placement.refused > 0);
    assert_eq!(s.body_count(), n);
    assert!(s.physics.contains_body(block));
    s.physics.remove_entity(GROUND);
    let n = s.body_count();
    let g = Grove::plant(&s.duel, &mut s.physics, s.duel.grass.as_ref().unwrap());
    assert_eq!(g.inspection()["skipped"], 2);
    assert_eq!(s.body_count(), n);
}

#[test]
fn losing_the_last_grip_returns_the_trunk_foot_to_ground_contacts() {
    let mut s = fixture();
    let pine = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    let foot = pine.wood.values().next().unwrap().body;
    assert!(s.physics.passes_through_entity(foot.entity, GROUND));
    let anchors: Vec<_> = pine.anchors.values().copied().collect();
    for grip in anchors {
        pine.separate(&mut s.physics, grip);
    }
    assert!(!s.physics.passes_through_entity(foot.entity, GROUND));
    assert!(pine.plants.observe().tissues.iter().all(|t| t.health == 0));
    steps(&mut s, 2 * FIXED_HZ);
    let pine = &grove(&s).trees[0];
    assert_eq!(pine.plants.observe().ledger.intake, [0; 3]);
    assert!(pine.anchors.is_empty());
    assert!(s.physics.contains_body(foot));
}
