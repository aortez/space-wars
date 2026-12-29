use super::*;
use engine_rapier::terrain::PreparedRelease;
use engine_terrain::{Brush, EditMode, TerrainEdit};

fn cell(o: &plants::Observation, id: u64) -> &Tissue {
    o.tissues.iter().find(|t| t.id == id).unwrap()
}

fn exact_split(before: &plants::Observation, after: &plants::Observation) {
    assert_eq!(before.tissues.len(), after.tissues.len());
    assert_eq!(before.tick, after.tick);
    for t in &before.tissues {
        let n = cell(after, t.id);
        let mut expected = t.clone();
        expected.support = n.support;
        expected.cell = n.cell;
        assert_eq!(n, &expected);
    }
    for &(a, b) in &after.connections {
        assert_eq!(cell(after, a).support, cell(after, b).support);
    }
}

fn release(s: &mut ScorchedState, index: usize, at: [i32; 2]) -> bool {
    let edit = TerrainEdit {
        brush: Brush::Circle {
            center: CellCoord::new(at[0], at[1]),
            radius: 0,
        },
        mode: EditMode::Remove,
    };
    let plan = PreparedRelease::new(&s.terrain[index].terrain, &[edit]).unwrap();
    s.duel.commit_releases(&mut s.physics, vec![(index, plan)])
}

#[test]
fn two_splits_at_the_cap_carry_exact_shares_point_motion_light_and_contact() {
    for shape in SHAPES {
        let mut s = ScorchedState::grass_trial(shape, 309);
        let original = observed(&s);
        steps(&mut s, 16 * FIXED_HZ);
        let before = observed(&s);
        assert_eq!(before.tissues.len(), CAPACITY);
        let poses = s.grass().unwrap().carriers.poses.clone();
        s.command(Command::Collapse);
        let split = observed(&s);
        exact_split(&before, &split);
        assert_eq!(s.terrain.len(), 3);
        for t in &split.tissues {
            let pose = s.grass().unwrap().pose(t.id).unwrap();
            assert!(
                pose.position.distance_to(poses[&t.id].position) < 0.001,
                "{shape:?} {t:?} {pose:?}"
            );
            assert_eq!(
                t.support == before.tissues[0].support,
                t.organism == before.tissues[0].organism
            );
        }
        let root = before.tissues[8].id;
        let old = cell(&split, root);
        assert_ne!(old.cell, before.tissues[8].cell);
        steps(&mut s, FIXED_HZ / 2 - 1);
        let mut uncut = s.clone();
        uncut.duel.grass.as_mut().unwrap().cut = None;
        let mut replay = s.clone();
        steps(&mut uncut, 1);
        steps(&mut s, 1);
        let o = observed(&s);
        exact_split(&split, &o);
        let g = s.grass().unwrap();
        assert!(g.chipped() && g.carriers.severed > 0);
        assert!(s.audit().unwrap().loose > 0);
        let clipped: Vec<_> = o
            .tissues
            .iter()
            .filter(|t| t.support.is_none())
            .map(|t| t.id)
            .collect();
        assert!(clipped.iter().any(|&id| cell(&o, id).role == Role::Shoot));
        let still = s.grass().unwrap().pose(root).unwrap();
        assert!(still.position.y > poses[&root].position.y + 3.);
        assert!(still.up.x.abs() > 0.001);
        for &id in &clipped {
            assert_eq!(g.pose(id), uncut.grass().unwrap().pose(id));
        }
        let id = g.carriers.clips[0].members[0];
        let old_pose = g.pose(id).unwrap();
        assert!(old_pose.velocity.length() > 1.);
        steps(&mut s, 1);
        let now = s.grass().unwrap().pose(id).unwrap();
        assert!((now.velocity - old_pose.velocity - s.physics.gravity() * DT).length() < 0.001);
        assert!((now.position - old_pose.position - now.velocity * DT).length() < 0.001);
        steps(&mut s, FIXED_HZ / 2 - 1);
        steps(&mut replay, FIXED_HZ / 2 + 1);
        assert_eq!(
            s.grass().unwrap().inspection(),
            replay.grass().unwrap().inspection()
        );
        let mid = observed(&s);
        assert_eq!(cell(&mid, root).support, old.support);
        assert!(mid.ledger.roots[&root].eligible);
        let g = s.grass().unwrap();
        assert!(mid.tissues.iter().any(|t| t.support == old.support
            && t.role == Role::Shoot
            && g.sunlight(t.id).unwrap().intensity > 0.));
        let grain = mid
            .tissues
            .iter()
            .find(|t| t.role == Role::Root && t.organism == before.tissues[16].organism)
            .unwrap();
        assert_eq!(grain.cell, [0, 0]);
        assert_eq!(
            Land::new(&s.duel, &s.physics).grain(grain.support.unwrap().body),
            grain.support
        );
        assert!(mid.ledger.roots[&grain.id].eligible);
        let paused = ScorchedScenario::observe(&s).payload;
        ScorchedScenario::step(&mut s, &[], Duration::ZERO);
        assert_eq!(ScorchedScenario::observe(&s).payload, paused);
        steps(&mut s, 9 * FIXED_HZ);
        let settled = observed(&s);
        assert!(s.grass().unwrap().carriers.deposited > 0);
        assert!(
            clipped
                .iter()
                .all(|id| cell(&settled, *id).support.is_none())
        );
        assert!(clipped.iter().any(|id| s.grass().unwrap().landed(*id)));
        assert!(
            clipped
                .iter()
                .any(|id| cell(&settled, *id).stores[1] < cell(&o, *id).stores[1])
        );
        assert_eq!(s.grass().unwrap().refused, 0);
        s.audit().unwrap();
        s.command(Command::Reset);
        assert_eq!(observed(&s), original);
        assert!(s.grass().unwrap().carriers.clips.is_empty());
    }
}

#[test]
fn occupied_deposit_keeps_a_root_on_its_grain_until_the_slot_clears() {
    for shape in SHAPES {
        let mut s = ScorchedState::grass_trial(shape, 309);
        let o = observed(&s);
        let root = &o.tissues[0];
        let start = s.grass().unwrap().pose(root.id).unwrap().position;
        for cycle in 1..=2 {
            let before = observed(&s);
            assert!(release(&mut s, 0, root.cell));
            let after = observed(&s);
            exact_split(&before, &after);
            let on_grain = cell(&after, root.id);
            assert_ne!(on_grain.support, root.support);
            assert_eq!(on_grain.cell, [0, 0]);
            assert!(
                s.grass()
                    .unwrap()
                    .pose(root.id)
                    .unwrap()
                    .position
                    .distance_to(start)
                    < 0.001
            );
            let id = PhysicsId::new(900310);
            let block = ColliderSpec::cuboid(
                ColliderId::new(id, ColliderRole::PRIMARY, 0),
                0.0175,
                0.0175,
            );
            assert!(s.physics.insert_body(
                BodyId::new(id, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::Fixed,
                    position: start + Vec2::splat(0.2125),
                    ..Default::default()
                },
                &[block]
            ));
            steps(&mut s, 2 * FIXED_HZ);
            assert_eq!(s.loose.deposited_cells(), cycle - 1);
            assert_eq!(cell(&observed(&s), root.id).support, on_grain.support);
            assert!(observed(&s).ledger.roots[&root.id].eligible);
            assert!(s.physics.remove_entity(id));
            steps(&mut s, 3 * FIXED_HZ);
            let settled = observed(&s);
            assert_eq!(s.loose.deposited_cells(), cycle, "{shape:?}");
            assert_eq!(cell(&settled, root.id).support, root.support);
            assert_eq!(cell(&settled, root.id).cell, root.cell);
            assert!(settled.ledger.roots[&root.id].eligible);
            s.audit().unwrap();
        }
    }
}

fn configured(config: ScorchedConfig) -> ScorchedState {
    let mut s = ScorchedState::new(
        ScorchedConfig {
            cpu_driving: false,
            ..config
        },
        309,
    );
    s.duel.firing = false;
    s.duel.loose.track_release_origins(true);
    s.duel.grass = Some(Box::new(Trial::new(&s.duel, &s.physics)));
    s
}

#[test]
fn refused_material_edits_have_no_biological_consequences() {
    let mut s = configured(ScorchedConfig {
        max_grains: 1,
        ..Default::default()
    });
    steps(&mut s, FIXED_HZ);
    let report = s.grass().unwrap().inspection();
    let mat = s.audit().unwrap();
    let before = observed(&s);
    s.command(Command::Collapse);
    let at = s
        .grass()
        .unwrap()
        .pose(before.tissues[1].id)
        .unwrap()
        .position;
    s.explode(at);
    assert_eq!(s.rejected_blasts, 2);
    assert_eq!(mat, s.audit().unwrap());
    assert_eq!(s.grass().unwrap().inspection(), report);
    steps(&mut s, FIXED_HZ);
    assert!(observed(&s).ledger.roots[&before.tissues[0].id].eligible);
}

#[test]
fn moving_roots_can_pay_for_growth_in_each_collapse_preset() {
    for shape in SHAPES {
        for preset in [BankStrength::Off, BankStrength::Weak, BankStrength::Strong] {
            let mut s = configured(
                ScorchedConfig {
                    shape,
                    ..Default::default()
                }
                .with_destruction(preset),
            );
            let before = observed(&s);
            let root = &before.tissues[8];
            s.command(Command::Collapse);
            steps(&mut s, FIXED_HZ);
            let o = observed(&s);
            let current = cell(&o, root.id);
            assert_ne!(current.support, root.support);
            assert!(o.ledger.roots[&root.id].eligible);
            assert!(
                o.tissues.iter().any(
                    |t| t.organism == root.organism && t.id > before.tissues.last().unwrap().id
                )
            );
            assert!(o.ledger.growth.iter().all(|cost| *cost > 0));
            steps(&mut s, 3 * FIXED_HZ);
            s.audit().unwrap();
            let g = s.grass().unwrap();
            assert!(g.observe().tissues.len() <= CAPACITY && g.refused == 0);
            assert_eq!(g.carriers.poses.len(), g.observe().tissues.len());
        }
    }
}

#[test]
fn a_landed_clipping_withers_and_cleanup_keeps_the_dirt_and_survivors() {
    let mut s = ScorchedState::grass_trial(GrainShape::Round, 309);
    steps(&mut s, 16 * FIXED_HZ);
    s.command(Command::Collapse);
    steps(&mut s, FIXED_HZ);
    let early = observed(&s);
    let loose: Vec<_> = early
        .tissues
        .iter()
        .filter(|t| t.support.is_none())
        .map(|t| t.id)
        .collect();
    assert!(!loose.is_empty());
    steps(&mut s, 99 * FIXED_HZ);
    let g = s.grass().unwrap();
    let aging = g.observe();
    assert!(g.carriers.clips.iter().any(|c| c.landed()));
    for &id in &loose {
        let t = cell(&aging, id);
        assert!(
            t.support.is_none() && t.health > 0 && t.health < 100 && t.shortage_ticks > 60,
            "{t:?}"
        );
    }
    let balance = s.audit().unwrap();
    let hashes: Vec<_> = s.terrain.iter().map(|f| f.hash).collect();
    steps(&mut s, 100 * FIXED_HZ);
    let g = s.grass().unwrap();
    let end = g.observe();
    assert_eq!(s.audit().unwrap(), balance);
    assert_eq!(s.terrain.iter().map(|f| f.hash).collect::<Vec<_>>(), hashes);
    assert!(end.tissues.iter().all(|t| !loose.contains(&t.id)));
    assert!(g.carriers.clips.is_empty());
    assert!(g.retired >= loose.len());
    assert!(end.tissues.iter().any(|t| t.health == 100
        && t.role == Role::Shoot
        && t.support.is_some_and(|s| s.body != GROUND.value())));
    assert_eq!(g.refused, 0);
}

#[test]
fn no_living_tissue_can_respawn_after_the_last_clipping_expires() {
    let mut s = ScorchedState::grass_trial(GrainShape::Hexagon, 309);
    let cells: Vec<_> = (0..FIELD_WIDTH as i32)
        .flat_map(|x| (0..FIELD_HEIGHT as i32).map(move |y| CellCoord::new(x, y)))
        .filter(|c| s.terrain[0].terrain.cell(*c).unwrap().material == DIRT)
        .collect();
    paint(&mut s, &cells, MaterialId(7));
    steps(&mut s, FIXED_HZ);
    assert!(observed(&s).tissues.iter().all(|t| t.support.is_none()));
    paint(&mut s, &cells, DIRT);
    steps(&mut s, 200 * FIXED_HZ);
    let g = s.grass().unwrap();
    assert!(
        g.observe().tissues.is_empty()
            && g.carriers.clips.is_empty()
            && g.carriers.poses.is_empty()
    );
    assert_eq!(g.retired, 24);
    assert_eq!(g.observe().ledger.intake, [0; 3]);
    assert_eq!(s.audit().unwrap().loose, 0);
}

#[test]
fn recropping_a_moving_slab_does_not_change_the_root_position_or_charge_it_twice() {
    for shape in SHAPES {
        let mut s = ScorchedState::grass_trial(shape, 309);
        steps(&mut s, 16 * FIXED_HZ);
        s.command(Command::Collapse);
        steps(&mut s, 10);
        let before = observed(&s);
        let root = &before.tissues[8];
        let old_position = s.grass().unwrap().pose(root.id).unwrap();
        let source = root.support.unwrap();
        let index = s
            .terrain
            .iter()
            .position(|f| f.id.value() == source.body)
            .unwrap();
        let [x, y] = root.cell;
        let group: Vec<_> = (x - 1..=x + 1)
            .flat_map(|col| (y - 2..=y).map(move |row| CellCoord::new(col, row)))
            .collect();
        let plan = PreparedRelease::partition(&s.terrain[index].terrain, [group]).unwrap();
        assert!(s.duel.commit_releases(&mut s.physics, vec![(index, plan)]));
        let crop = observed(&s);
        exact_split(&before, &crop);
        let remapped = cell(&crop, root.id);
        let piece = remapped.support.unwrap();
        assert_ne!(piece, source);
        assert_ne!(remapped.cell, root.cell);
        let new_position = s.grass().unwrap().pose(root.id).unwrap();
        assert!(new_position.position.distance_to(old_position.position) < 0.001);
        assert!(new_position.velocity.distance_to(old_position.velocity) < 0.001);
        let index = s
            .terrain
            .iter()
            .position(|f| f.id.value() == piece.body)
            .unwrap();
        assert!(release(&mut s, index, remapped.cell));
        let after = observed(&s);
        exact_split(&crop, &after);
        let on_grain = cell(&after, root.id);
        assert_eq!(on_grain.cell, [0, 0]);
        assert_ne!(on_grain.support, remapped.support);
        let point = s.grass().unwrap().pose(root.id).unwrap();
        assert!(point.position.distance_to(old_position.position) < 0.001);
        assert!(point.velocity.distance_to(old_position.velocity) < 0.001);
        steps(&mut s, FIXED_HZ - 10);
        let o = observed(&s);
        assert_eq!(o.tick, before.tick + 1);
        assert_eq!(o.ledger.roots[&root.id].offered, [16, 16, 0]);
        s.audit().unwrap();
    }
}

#[test]
fn the_light_service_needs_the_actual_generation_and_position_of_the_second_support() {
    use engine_core::lighting::LightingError;
    let mut s = ScorchedState::grass_trial(GrainShape::Round, 309);
    s.command(Command::Collapse);
    let o = observed(&s);
    let mut blade = o.tissues[9].clone();
    let position = s.grass().unwrap().pose(blade.id).unwrap().position;
    assert_ne!(blade.support.unwrap().body, GROUND.value());
    let soil = ground(&s.duel, &s.physics).unwrap();
    let check = |t: &Tissue, position| {
        PlantLight::publish_terrain(
            &mut LightingPublisher::default(),
            60,
            full_sun(Vec2::Y),
            &soil,
            std::slice::from_ref(t),
            OPTICAL_NAMESPACE,
            &|_| position,
        )
        .map(|_| ())
    };
    assert_eq!(check(&blade, None), Err(LightingError::InvalidInput));
    assert_eq!(check(&blade, Some(position)), Ok(()));
    blade.support.as_mut().unwrap().generation += 1;
    assert_eq!(
        check(&blade, Some(position)),
        Err(LightingError::InvalidInput)
    );
}
