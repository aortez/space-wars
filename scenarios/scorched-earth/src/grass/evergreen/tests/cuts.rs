use super::*;
use engine_rapier::terrain::PreparedRelease;
use engine_terrain::{Brush, EditMode, TerrainEdit};

const SHAPES: [GrainShape; 2] = [GrainShape::Hexagon, GrainShape::Round];

fn pine(s: &ScorchedState) -> &Pine {
    &grove(s).trees[0]
}

pub(super) fn audit(s: &ScorchedState) {
    s.audit().unwrap();
    let land = Land::new(&s.duel, s.world());
    for p in &grove(s).trees {
        assert_eq!(p.trace.0.len(), p.anchors.len());
        assert_eq!(p.anchors.len() + p.pulled.len(), p.roots.len());
        assert_eq!(
            p.anchors.values().copied().collect::<BTreeSet<_>>().len(),
            p.anchors.len()
        );
        assert!(p.wood.len() <= MAX_WOOD && p.roots.len() <= MAX_ROOTS);
        for sample in &p.trace.0 {
            assert!(support::uptake(land, sample).is_some());
            let j = p.anchors[&sample.tissue];
            let c = s.physics.connection(j).unwrap();
            assert_eq!((c.root_body.entity, c.body), (sample.body, p.plate));
            assert!(c.failure.is_none() && s.physics.contains_joint(j));
            let (at, _) = s.physics.connection_pose(j).unwrap();
            assert!(
                Frame::of(&s.physics, c.root_body)
                    .local(at)
                    .distance_to(sample.local)
                    < 0.001
            );
        }
        for b in p.wood.values() {
            assert!((s.physics.body_mass(b.body).unwrap() - b.shape.mass.mass).abs() < 0.001);
        }
    }
}

fn unchanged(s: &ScorchedState, before: &ScorchedState) {
    audit(s);
    let p = pine(s);
    let old = pine(before);
    assert_eq!(p.plants.observe(), old.plants.observe());
    assert_eq!(p.anchors, old.anchors);
    for b in p.wood.values().map(|b| b.body).chain([p.plate]) {
        assert_eq!(s.physics.motion(b), before.physics.motion(b));
        assert_eq!(s.physics.body_mass(b), before.physics.body_mass(b));
    }
    for &id in p.anchors.values() {
        let c = s.physics.connection(id).unwrap();
        let was = before.physics.connection(id).unwrap();
        // Snapshot restoration gives materials generic names. Compare
        // the actual section, carried load and remaining work budget.
        assert_eq!(c.connection.beam(), was.connection.beam());
        assert_eq!(
            c.connection.region().remaining_precise(),
            was.connection.region().remaining_precise()
        );
        assert_eq!(c.load, was.load);
        let (at, _) = before.physics.connection_pose(id).unwrap();
        assert!(at.distance_to(s.physics.connection_pose(id).unwrap().0) < 0.001);
        let old_v = before.physics.velocity_at_point(was.root_body, at).unwrap();
        assert!(old_v.distance_to(s.physics.velocity_at_point(c.root_body, at).unwrap()) < 0.001);
    }
}

#[test]
fn a_bank_cut_then_an_undercut_topple_one_pine_with_no_direct_tree_input() {
    for shape in SHAPES {
        let mut s = ScorchedState::evergreen_trial(shape, 320);
        let initial = s.observation_hash();
        let counts =
            |s: &ScorchedState| (s.body_count(), s.collider_count(), s.physics.joint_count());
        let fresh = counts(&s);
        steps(&mut s, 3 * FIXED_HZ);
        let foot = pine(&s).wood.values().next().unwrap();
        let (body, rest) = (foot.body, foot.shape.rest.1);
        let tilt = |s: &ScorchedState| (s.physics.motion(body).unwrap().angle - rest).abs();
        assert!(tilt(&s) < 0.001);
        s.command(Command::Collapse);
        audit(&s);
        assert_eq!(pine(&s).support_counts(), [23, 0, 5]);
        let mut lean = 0f32;
        for _ in 0..3 * FIXED_HZ {
            steps(&mut s, 1);
            assert!(pine(&s).support_counts()[0] >= 23);
            lean = lean.max(tilt(&s));
        }
        assert!(lean > 0.005 && lean < 0.1);
        assert!(!pine(&s).pulled.is_empty());
        let expected = pine(&s).plants.observe();
        s.command(Command::Collapse);
        assert_eq!(pine(&s).plants.observe(), expected);
        assert_eq!(pine(&s).support_counts()[0], 0);
        audit(&s);
        let mut fork = s.clone();
        let paused = s.observation_hash();
        ScorchedScenario::step(&mut s, &[], Duration::ZERO);
        assert_eq!(s.observation_hash(), paused);
        for _ in 0..5 {
            steps(&mut s, FIXED_HZ);
            steps(&mut fork, FIXED_HZ);
            assert_eq!(s.observation_hash(), fork.observation_hash());
            assert_eq!(pine(&s).plants.observe(), pine(&fork).plants.observe());
            audit(&s);
        }
        assert!(tilt(&s) > 1.4);
        let p = pine(&s);
        assert_eq!(p.wood.len(), 54);
        assert!(p.breaks > 0 && p.anchors.is_empty());
        assert!(p.roots.iter().all(|t| t.health == 0));
        let other = &grove(&s).trees[1];
        assert_eq!(other.support_counts(), [28, 0, 0]);
        assert_eq!(other.breaks, 0);
        let debris: Vec<_> = s.loose.iter().map(|g| g.body()).collect();
        s.command(Command::Reset);
        assert_eq!(s.observation_hash(), initial);
        assert_eq!(counts(&s), fresh);
        assert!(debris.into_iter().all(|b| !s.physics.contains_body(b)));
        audit(&s);
    }
}

fn chip(s: &mut ScorchedState, tissue: u64) -> PhysicsId {
    let contact = pine(s).trace.0.iter().find(|c| c.tissue == tissue).unwrap();
    let index = s.terrain.iter().position(|f| f.id == contact.body).unwrap();
    let field = &s.terrain[index].terrain;
    let center = field.local_to_cell(contact.local).unwrap();
    let edit = TerrainEdit {
        brush: Brush::Circle { center, radius: 0 },
        mode: EditMode::Remove,
    };
    let plan = PreparedRelease::new(field, &[edit]).unwrap();
    let before = s.clone();
    assert!(s.duel.commit_releases(&mut s.physics, vec![(index, plan)]));
    unchanged(s, &before);
    let sample = pine(s).trace.0.iter().find(|c| c.tissue == tissue).unwrap();
    assert!(sample.loose);
    sample.body
}

#[test]
fn root_follows_the_grain_back_into_soil_but_a_pulled_root_does_not() {
    for shape in SHAPES {
        let mut s = ScorchedState::evergreen_trial(shape, 320);
        steps(&mut s, 10);
        let id = pine(&s)
            .roots
            .iter()
            .find(|r| r.cell == [-2, 0])
            .unwrap()
            .id;
        let j = pine(&s).anchors[&id];
        let count = s.physics.joint_count();
        for cycle in 1..=2 {
            let grain = chip(&mut s, id);
            if cycle == 2 {
                let p = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
                p.separate(&mut s.physics, j);
            }
            steps(&mut s, 3 * FIXED_HZ);
            audit(&s);
            assert_eq!(s.loose.deposited_cells(), cycle);
            assert!(
                !s.physics
                    .contains_body(BodyId::new(grain, BodyRole::PRIMARY))
            );
            assert_eq!(s.physics.joint_count(), count - usize::from(cycle == 2));
            assert_eq!(
                pine(&s).plants.observe().ledger.roots[&id].eligible,
                cycle == 1
            );
            if cycle == 1 {
                assert_eq!(s.physics.connection(j).unwrap().root_body.entity, GROUND);
            } else {
                assert!(s.physics.connection(j).is_none());
                assert!(pine(&s).pulled.contains(&id));
            }
        }
    }
}

#[test]
fn refused_cut_preserves_every_hold() {
    let mut s = ScorchedState::new(
        ScorchedConfig {
            max_grains: 1,
            grass: Preset::Evergreen,
            ..Default::default()
        },
        320,
    );
    steps(&mut s, 60);
    let before = s.clone();
    s.command(Command::Collapse);
    assert!(s.last_capacity_rejection.is_some());
    assert_eq!(grove(&s).cuts, 0);
    assert_eq!(s.next_id, before.next_id);
    unchanged(&s, &before);
}

fn partition(s: &mut ScorchedState, index: usize, groups: Vec<Vec<CellCoord>>) {
    let before = s.clone();
    let plan = PreparedRelease::partition(&s.terrain[index].terrain, groups).unwrap();
    assert!(s.duel.commit_releases(&mut s.physics, vec![(index, plan)]));
    unchanged(s, &before);
}

fn crop(s: &mut ScorchedState) -> BodyId {
    let field = &s.terrain[0].terrain;
    let c = field.local_to_cell(pine(s).origin).unwrap();
    let mut block = Vec::new();
    for x in c.x - 6..=c.x + 6 {
        for y in c.y - 14..=c.y + 4 {
            let cell = CellCoord::new(x, y);
            if field.cell(cell).is_some_and(|v| v.material == DIRT) {
                block.push(cell);
            }
        }
    }
    partition(s, 0, vec![block]);
    assert_eq!(pine(s).support_counts(), [0, pine(s).roots.len(), 0]);
    s.terrain[1].assembly.body()
}

fn bisect(s: &mut ScorchedState) {
    let field = &s.terrain[1].terrain;
    let mut halves = [Vec::new(), Vec::new()];
    for (i, c) in field.cells().iter().enumerate() {
        if c.material == DIRT {
            let w = field.width() as usize;
            let at = CellCoord::new((i % w) as i32, (i / w) as i32);
            halves[usize::from(at.x >= w as i32 / 2)].push(at);
        }
    }
    partition(s, 1, Vec::from(halves));
    assert_eq!(
        pine(s)
            .trace
            .0
            .iter()
            .map(|c| c.body)
            .collect::<BTreeSet<_>>()
            .len(),
        2
    );
}

#[test]
fn moving_soil_takes_the_load_then_splits_in_flight() {
    for shape in SHAPES {
        let mut s = ScorchedState::evergreen_trial(shape, 320);
        let field = &s.terrain[0].terrain;
        let c = field.local_to_cell(pine(&s).origin).unwrap();
        let edits = [-8, -7, 7, 8].map(|dx| TerrainEdit {
            brush: Brush::Capsule {
                start: CellCoord::new(c.x + dx, c.y - 15),
                end: CellCoord::new(c.x + dx, c.y + 4),
                radius: 0,
            },
            mode: EditMode::Remove,
        });
        let plan = PreparedRelease::new(field, &edits).unwrap();
        assert!(s.duel.commit_releases(&mut s.physics, vec![(0, plan)]));
        for g in s.duel.loose.iter() {
            s.physics.apply_impulse(
                g.body(),
                Vec2::Y * (23. * s.physics.body_mass(g.body()).unwrap()),
                true,
            );
        }
        steps(&mut s, 50);
        let slab = crop(&mut s);
        let mass = s.physics.body_mass(slab).unwrap();
        let origin = pine(&s).origin;
        s.physics
            .apply_impulse_at_point(slab, Vec2::Y * (3. * mass), origin + Vec2::X * 0.5, true);
        // Remove just the springs in a physics snapshot. A real uproot
        // would also turn on collisions between the foot and the slab.
        let mut free = s.physics.clone();
        for &joint in pine(&s).anchors.values() {
            assert!(free.remove_connection(joint));
        }
        free.step(DT);
        free.step(DT);
        steps(&mut s, 2);
        let moving = s.physics.motion(slab).unwrap();
        assert!(moving.linear_velocity.y > 0.1 && moving.angular_velocity.abs() > 0.001);
        assert!(free.motion(slab).unwrap().linear_velocity.y > moving.linear_velocity.y + 0.05);
        assert!(s.physics.motion(pine(&s).plate).unwrap().position.y > origin.y);
        bisect(&mut s);
        assert!(!s.physics.contains_body(slab));
        let source = pine(&s)
            .roots
            .iter()
            .find(|r| r.cell == [-2, -1])
            .unwrap()
            .id;
        chip(&mut s, source);
        steps(&mut s, 8);
        audit(&s);
        let p = pine(&s);
        let o = p.plants.observe();
        assert_eq!(o.tick, 1);
        assert_eq!(p.anchors.len(), 28);
        assert!(p.roots.iter().all(|r| o.ledger.roots[&r.id].eligible));
        for f in &s.duel.terrain[1..] {
            let b = f.assembly.body();
            let outward = (s.physics.motion(b).unwrap().position.x - origin.x).signum();
            s.physics.apply_impulse(
                b,
                Vec2::new(outward, 1.) * (20. * s.physics.body_mass(b).unwrap()),
                true,
            );
        }
        steps(&mut s, 20);
        audit(&s);
        assert!(!pine(&s).pulled.is_empty());
        assert!(
            pine(&s)
                .trace
                .0
                .iter()
                .all(|s| s.body != GROUND && s.body != slab.entity)
        );
    }
}

#[test]
fn dead_conductor_stays_in_the_wood_without_intake_or_energy_from_the_crown() {
    let mut s = fixture();
    let p = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    let at = |cell| p.roots.iter().find(|r| r.cell == cell).unwrap().id;
    let (dead, tip) = (at([-2, -3]), at([-2, -4]));
    let grip = p.anchors[&dead];
    let mass = s.physics.body_mass(p.plate);
    p.plants.damage(dead, 100).unwrap();
    let energy = |p: &Pine| {
        p.plants
            .observe()
            .tissues
            .iter()
            .find(|t| t.id == tip)
            .unwrap()
            .stores[2]
    };
    let start = energy(p);
    s.duel
        .grass
        .as_mut()
        .unwrap()
        .grove
        .as_mut()
        .unwrap()
        .sync(&mut s.physics);
    crop(&mut s);
    chip(&mut s, dead);
    steps(&mut s, FIXED_HZ);
    audit(&s);
    let p = pine(&s);
    let o = p.plants.observe();
    assert_eq!(s.physics.body_mass(p.plate), mass);
    assert_eq!(p.anchors[&dead], grip);
    assert!(p.root_links.contains(&(dead, tip)));
    assert!(!o.ledger.roots.contains_key(&dead));
    assert!(o.ledger.roots[&tip].eligible);
    assert!(o.ledger.intake[2] > 0);
    assert!(energy(p) < start);
    let r = p.roots.iter().find(|r| r.id == dead).unwrap();
    assert_eq!((r.health, r.stores), (0, [0; 3]));
    let env = p.habitat(
        Land::new(&s.duel, s.world()),
        &s.grass().unwrap().carriers,
        &o,
    );
    assert!(!env.exposure(r).dirt_contact);
}

#[test]
fn full_assembly_reuses_grips_and_reserves_every_fragment() {
    // A connected stress specimen using all 35 root and 96 wood slots.
    let mut stock = tree::grown_conifer();
    let root = stock.tissues[0].clone();
    let wood = stock
        .tissues
        .iter()
        .find(|t| t.role == Role::Wood && t.size == 1)
        .unwrap()
        .clone();
    stock.tissues.truncate(1);
    stock.connections.clear();
    let mut append = |parent, cell, t: &plants::EstablishedTissue| {
        let index = stock.tissues.len() as u16;
        stock.connections.push([index, parent]);
        let mut t = t.clone();
        t.cell = cell;
        stock.tissues.push(t);
        index
    };
    let mut tap = 0;
    for y in 0..=6 {
        if y > 0 {
            tap = append(tap, [0, -y], &root);
        }
        for side in [-1, 1] {
            let arm = append(tap, [side, -y], &root);
            if side < 0 || y > 0 {
                append(arm, [2 * side, -y], &root);
            }
        }
    }
    append(tap, [0, -7], &root);
    let mut trunk = 0;
    for y in 1..=16 {
        trunk = append(trunk, [0, y], &wood);
        if y % 2 == 0 {
            for side in [-1, 1] {
                let mut limb = trunk;
                for x in 1..=5 {
                    limb = append(limb, [side * x, y], &wood);
                }
            }
        }
    }
    let mut s = ScorchedState::new(ScorchedConfig::default(), 320);
    let env = biology::Habitat::new(
        Land::new(&s.duel, s.world()),
        Pine::plate_id(0),
        Frame {
            at: pine(&fixture()).origin,
            angle: 0.,
        },
        &s.grass().unwrap().carriers,
    );
    let p = Pine::admit(0, &env, &stock).unwrap();
    let mut g = Grove::default();
    g.trees.push(p);
    g.sync(&mut s.physics);
    s.duel.grass.as_mut().unwrap().grove = Some(g);
    assert_eq!(
        (pine(&s).anchors.len(), pine(&s).wood.len()),
        (MAX_ROOTS, MAX_WOOD)
    );
    let joints = s.physics.joint_count();
    let old = crop(&mut s);
    bisect(&mut s);
    assert!(!s.physics.contains_body(old));
    let id = pine(&s).roots[1].id;
    chip(&mut s, id);
    assert_eq!(s.physics.joint_count(), joints);
    // With the dirt already split, exhaust every section in one pass.
    // Fragmentation must keep the original bodies and material identities.
    {
        use engine_rapier::world::weapon::Recipients;
        let mut fired = s.clone();
        let trial = fired.duel.grass.as_deref_mut().unwrap();
        let sections: Vec<_> = trial.grove.as_ref().unwrap().trees[0]
            .wood
            .values()
            .map(|b| (b.body.entity.value(), b.source, b.material.remaining()))
            .collect();
        for &(key, _, work) in &sections {
            trial.absorb(key, work);
        }
        let g = trial.grove.as_mut().unwrap();
        g.settle(&mut fired.physics, &[]);
        assert_eq!(g.trees[0].breaks as usize, MAX_WOOD);
        assert_eq!(fired.physics.joint_count(), joints - MAX_WOOD);
        for (b, &(key, source, _)) in g.trees[0].wood.values().zip(&sections) {
            assert_eq!((b.body.entity.value(), b.source), (key, source));
            assert!(b.material.failed());
            assert!(fired.physics.contains_body(b.body));
        }
        audit(&fired);
    }
    let p = &mut s.duel.grass.as_mut().unwrap().grove.as_mut().unwrap().trees[0];
    let before = total(&p.plants.observe());
    let bodies = s.physics.body_count();
    let colliders = s.physics.collider_count();
    let hinges: Vec<_> = p.wood.values().map(Branch::hinge).collect();
    for j in hinges {
        let body = s.physics.connection(j).unwrap().body;
        let motion = s.physics.motion(body);
        p.separate(&mut s.physics, j);
        assert_eq!(s.physics.motion(body), motion);
        assert!(s.physics.connection(j).is_none());
    }
    let o = p.plants.observe();
    assert_eq!(
        o.tissues
            .iter()
            .map(|t| t.organism)
            .collect::<BTreeSet<_>>()
            .len(),
        MAX_WOOD + 1
    );
    assert_eq!(total(&o), before);
    assert_eq!(s.physics.body_count(), bodies);
    assert_eq!(s.physics.collider_count(), colliders);
    assert_eq!(s.physics.joint_count(), joints - MAX_WOOD);
    audit(&s);
}

#[test]
fn paid_growth_uses_the_fragment_and_shed_needles_stop_casting_shade() {
    let mut s = fixture();
    let slab = crop(&mut s);
    let mut g = s.duel.grass.as_mut().unwrap().grove.take().unwrap();
    let p = &mut g.trees[0];
    let o = p.plants.observe();
    let bed = &s.grass().unwrap().carriers;
    let land = Land::new(&s.duel, s.world());
    let parent = p.roots.iter().find(|t| t.cell == [-2, -4]).unwrap().id;
    let b = p
        .wood
        .values()
        .find(|b| b.foliage.iter().any(|t| t.role == Role::Shoot))
        .unwrap();
    let leaf = b
        .foliage
        .iter()
        .find(|t| t.role == Role::Shoot)
        .unwrap()
        .clone();
    let (branch, hinge) = (b.body, b.hinge());
    let mass = s.physics.body_mass(branch).unwrap();
    let receivers = g.canopy(land, bed).0.disks.len();
    let p = &mut g.trees[0];
    let env = p.habitat(land, bed, &o);
    let intents = [
        Intent::Grow {
            parent,
            role: Role::Root,
            size: 1,
            cell: [-2, -5],
            support: Some(p.tree.support),
        },
        Intent::Shed { tissue: leaf.id },
    ];
    assert!(env.soil([-2, -5]).is_some());
    assert!(env.soil([0, 2]).is_none());
    p.plants.tick(o.tick, false, 1, &intents, &env).unwrap();
    let after = p.plants.observe();
    assert_eq!(after.ledger.results, [Ok(()), Ok(())]);
    assert!(after.ledger.growth.iter().all(|&paid| paid > 0));
    p.trace_growth(&env, &after);
    let new = after
        .tissues
        .iter()
        .find(|t| t.cell == [-2, -5])
        .unwrap()
        .id;
    g.sync(&mut s.physics);
    let p = &g.trees[0];
    let c = s.physics.connection(p.anchors[&new]).unwrap();
    assert_eq!(c.root_body, slab);
    assert!(s.physics.contains_joint(hinge));
    assert!(
        (mass
            - s.physics.body_mass(branch).unwrap()
            - structure::NEEDLE_MASS * f32::from(leaf.size))
        .abs()
            < 0.001
    );
    assert_eq!(
        g.canopy(Land::new(&s.duel, s.world()), &s.grass().unwrap().carriers)
            .0
            .disks
            .len(),
        receivers - 1
    );
    s.duel.grass.as_mut().unwrap().grove = Some(g);
    audit(&s);
}
