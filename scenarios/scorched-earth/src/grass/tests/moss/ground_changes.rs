use super::*;
use engine_terrain::{Brush, Cell, CellDeposit, EditMode, TerrainEdit};
use transfers::{cell, exact_split, release};

#[test]
fn full_field_keeps_its_hill_slab_and_rolling_grains_through_two_cuts() {
    for shape in SHAPES {
        let mut game = ScorchedState::moss_trial(shape, 309);
        steps(&mut game, 16 * FIXED_HZ);
        let before = observed(&game);
        assert_eq!(before.tissues.len(), CAPACITY);
        let poses = game.grass().unwrap().carriers.poses.clone();
        game.command(Command::Collapse);
        let split = observed(&game);
        exact_split(&before, &split);
        game.audit().unwrap();
        let original = before.tissues[0].support;
        let g = game.grass().unwrap();
        let patches = &g.moss.as_ref().unwrap().patches;
        let [hill, slab, chips] = std::array::from_fn(|i| patches[i].tissues[0]);
        assert_eq!(cell(&split, hill).support, original);
        let lifted = cell(&split, slab);
        assert_ne!(lifted.support, original);
        assert_ne!(lifted.support, cell(&split, chips).support);
        assert_ne!(lifted.cell, cell(&before, slab).cell);
        for t in cushions(&split) {
            assert!(
                g.pose(t.id)
                    .unwrap()
                    .position
                    .distance_to(poses[&t.id].position)
                    < 0.001
            );
        }
        steps(&mut game, FIXED_HZ / 2);
        let broken = observed(&game);
        exact_split(&split, &broken);
        let g = game.grass().unwrap();
        assert!(g.chipped());
        let panel = labels(&game);
        assert!(
            panel
                .iter()
                .any(|l| l == "Field  ·  9 attached  ·  0 loose")
        );
        assert!(panel.iter().any(|l| l == "3 on grains  ·  0 buried"));
        let grain = cell(&broken, chips);
        assert!(g.carriers.mats[&chips].loose);
        assert_eq!(grain.cell, [0, 1]);
        assert!(
            broken
                .connections
                .iter()
                .all(|&(a, b)| a != chips && b != chips)
        );
        let pose = g.pose(slab).unwrap();
        assert!(pose.position.y > poses[&slab].position.y + 3. && pose.up.x.abs() > 0.01);
        assert_eq!(
            pose.velocity,
            game.physics
                .velocity_at_point(transfer::body(lifted.support.unwrap()), pose.position)
                .unwrap()
        );
        steps(&mut game, FIXED_HZ / 2);
        let mid = observed(&game);
        let g = game.grass().unwrap();
        for id in [hill, slab, chips] {
            assert_eq!(mid.ledger.surfaces[&id].offered, [2, 2, 0]);
            assert!(g.sunlight(id).is_some());
        }
        assert_eq!(cell(&mid, slab).support, lifted.support);
        assert!(g.sunlight(slab).unwrap().intensity > 0.);
        assert_eq!(g.refused, 0);
        game.audit().unwrap();
    }
}

#[test]
fn repeated_deposition_follows_the_rotating_face_even_under_the_ground() {
    for shape in SHAPES {
        let mut s = ScorchedState::moss_trial(shape, 309);
        let initial = observed(&s);
        let t = cushions(&initial).next().unwrap();
        let [x, y] = t.cell;
        for turn_over in [false, true] {
            let before = observed(&s);
            assert!(release(&mut s, 0, [x, y - 1]));
            let loose = observed(&s);
            exact_split(&before, &loose);
            let body = transfer::body(cell(&loose, t.id).support.unwrap());
            let p = s.physics.motion(body).unwrap().position;
            if turn_over {
                assert!(s.physics.set_pose(body, p, std::f32::consts::PI, true));
            }
            // Check the actual deposition boundary independently of upkeep.
            let mut arrived = false;
            for _ in 0..3 * FIXED_HZ {
                let last = observed(&s);
                steps(&mut s, 1);
                let now = observed(&s);
                if cell(&now, t.id).support == t.support {
                    if now.tick == last.tick {
                        exact_split(&last, &now);
                    }
                    arrived = true;
                    break;
                }
            }
            assert!(arrived);
            steps(&mut s, FIXED_HZ);
            let o = observed(&s);
            let settled = cell(&o, t.id);
            let g = s.grass().unwrap();
            let face = g.carriers.mats[&t.id];
            assert_eq!(face.source(settled.cell), [x, y - 1]);
            assert_eq!(face.up, if turn_over { [0, -1] } else { [0, 1] });
            assert_eq!(face.buried, turn_over);
            assert!(!face.loose);
            assert_eq!(o.ledger.surfaces[&t.id].eligible, !turn_over);
            assert_eq!(g.moss_foot(settled).is_none(), turn_over);
            s.audit().unwrap();
        }
        assert_eq!(s.loose.deposited_cells(), 2);
    }
}

// Add a real layer, or destroy the material in place instead of releasing
// it into the grain pool. Publish exactly the geometry the plants will see.
fn edit(s: &mut ScorchedState, index: usize, cells: &[[i32; 2]], cover: bool) {
    let f = &mut s.duel.terrain[index];
    for &[x, y] in cells {
        let at = CellCoord::new(x, y);
        if cover {
            f.terrain
                .deposit_cells(&[CellDeposit {
                    coordinate: at,
                    cell: Cell {
                        material: DIRT,
                        durability: 100,
                    },
                    cell_size: CELL_SIZE,
                }])
                .unwrap();
        } else {
            f.terrain
                .apply(TerrainEdit {
                    brush: Brush::Circle {
                        center: at,
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                })
                .unwrap();
        }
    }
    f.geometry.refresh(&f.terrain);
    f.assembly
        .synchronize(&mut s.physics, &f.terrain, &f.geometry)
        .unwrap();
    f.hash = f.terrain.hash();
    let mut g = s.duel.grass.take().unwrap();
    g.reconcile(Land::new(&s.duel, &s.physics));
    s.duel.grass = Some(g);
}

#[test]
fn covering_does_not_move_the_mat_or_let_it_escape_and_reveal_has_a_deadline() {
    let mut s = ScorchedState::moss_trial(GrainShape::Round, 309);
    let initial = observed(&s);
    let pair = &s.grass().unwrap().moss.as_ref().unwrap().patches[1];
    let id = pair.organism;
    let cells = cushions(&initial)
        .filter(|t| t.organism == id)
        .map(|t| t.cell)
        .collect::<Vec<_>>();
    assert_eq!(cells.len(), 2);
    edit(&mut s, 0, &cells, true);
    steps(&mut s, FIXED_HZ * 61);
    let dark = observed(&s);
    let g = s.grass().unwrap();
    assert_eq!(cushions(&dark).filter(|t| t.organism == id).count(), 2);
    for t in cushions(&dark).filter(|t| t.organism == id) {
        assert_eq!(t.cell, cell(&initial, t.id).cell);
        assert!(g.carriers.mats[&t.id].buried && g.moss_foot(t).is_none());
        assert_eq!(g.sunlight(t.id).unwrap().intensity, 0.);
        assert_eq!(dark.ledger.surfaces[&t.id].offered, [0; 3]);
        assert_eq!((t.shade_ticks, t.health), (61, 99));
    }
    let mut rescued = s.clone();
    edit(&mut rescued, 0, &cells, false);
    steps(&mut rescued, FIXED_HZ);
    let bright = observed(&rescued);
    for t in cushions(&initial).filter(|t| t.organism == id) {
        let back = cell(&bright, t.id);
        assert_eq!((back.cell, back.shade_ticks, back.health), (t.cell, 0, 100));
        assert!(bright.ledger.surfaces[&t.id].eligible);
    }
    steps(&mut s, 99 * FIXED_HZ);
    let dead = observed(&s);
    for t in cushions(&initial).filter(|t| t.organism == id) {
        assert_eq!(cell(&dead, t.id).health, 0);
    }
    edit(&mut s, 0, &cells, false);
    steps(&mut s, 10 * FIXED_HZ);
    assert!(!cushions(&observed(&s)).any(|t| t.organism == id));
}

#[test]
fn vanished_support_releases_the_whole_mat_without_replanting_on_landing() {
    // Ordinary play also tests the clipping recovery path. A detached mat
    // must never enter the grass rooting queue.
    let mut s = ScorchedState::new(
        ScorchedConfig {
            two_player: true,
            ..Default::default()
        },
        309,
    );
    let initial = observed(&s);
    let pair = s.grass().unwrap().moss.as_ref().unwrap().patches[0].clone();
    let [x, y] = pair.origin;
    edit(&mut s, 0, &[[x, y - 1], [x + 1, y - 1]], false);
    let free = observed(&s);
    exact_split(&initial, &free);
    for &id in &pair.tissues {
        assert_eq!(cell(&free, id).support, None);
    }
    let hash = s.terrain[0].hash;
    steps(&mut s, 100 * FIXED_HZ);
    let landing = observed(&s);
    let g = s.grass().unwrap();
    for &id in &pair.tissues {
        let t = cell(&landing, id);
        assert!(
            g.landed(id) && t.support.is_none() && (1..100).contains(&t.health),
            "{t:?}"
        );
        assert_eq!(landing.ledger.surfaces[&id].offered, [0; 3]);
        assert!(!g.recovery.as_ref().unwrap().points.contains_key(&id));
        assert_eq!(t.stores[0], 0);
    }
    steps(&mut s, 100 * FIXED_HZ);
    assert_eq!(s.terrain[0].hash, hash);
    let g = s.grass().unwrap();
    assert!(!cushions(&observed(&s)).any(|t| t.organism == pair.organism));
    for id in pair.tissues {
        assert!(g.pose(id).is_none() && !g.carriers.mats.contains_key(&id) && !g.landed(id));
    }
}

#[test]
fn a_broken_attachment_in_flight_keeps_the_material_point_velocity() {
    let mut s = ScorchedState::moss_trial(GrainShape::Round, 309);
    s.command(Command::Collapse);
    steps(&mut s, FIXED_HZ / 4);
    let before = observed(&s);
    let g = s.grass().unwrap();
    let id = g.moss.as_ref().unwrap().patches[1].tissues[0];
    let t = cell(&before, id);
    let face = g.carriers.mats[&id];
    let index = s
        .terrain
        .iter()
        .position(|f| f.id.value() == t.support.unwrap().body)
        .unwrap();
    assert_ne!(index, 0);
    let old = g.pose(id).unwrap();
    assert!(old.velocity.length() > 1. && old.spin.abs() > 0.01);
    edit(&mut s, index, &[face.source(t.cell)], false);
    let after = observed(&s);
    exact_split(&before, &after);
    assert_eq!(cell(&after, id).support, None);
    assert!(after.connections.iter().all(|&(a, b)| a != id && b != id));
    assert_eq!(s.grass().unwrap().pose(id).unwrap(), old);
    steps(&mut s, 1);
    let now = s.grass().unwrap().pose(id).unwrap();
    assert!((now.velocity - old.velocity - s.physics.gravity() * DT).length() < 0.001);
}

#[test]
fn a_mat_can_buy_a_neighbor_on_a_cropped_moving_surface() {
    let mut s = ScorchedState::moss_trial(GrainShape::Round, 309);
    steps(&mut s, 4 * FIXED_HZ + FIXED_HZ / 2);
    s.command(Command::Collapse);
    let start = observed(&s);
    steps(&mut s, FIXED_HZ / 2);
    let next = observed(&s);
    let child = cushions(&next)
        .find(|t| t.id > start.tissues.last().unwrap().id)
        .unwrap();
    let srf = child.support.unwrap();
    assert_ne!(srf.body, GROUND.value());
    assert!(!s.grass().unwrap().carriers.mats[&child.id].loose);
    let parent = next
        .connections
        .iter()
        .find(|(_, b)| *b == child.id)
        .unwrap()
        .0;
    assert_eq!(cell(&start, parent).support, child.support);
    assert!(next.ledger.growth.iter().all(|&n| n >= 20));
    steps(&mut s, FIXED_HZ);
    assert!(observed(&s).ledger.surfaces[&child.id].eligible);
}

#[test]
fn covering_shields_the_mat_from_shells_but_transmits_a_press_once() {
    use engine_rapier::grass::damage::Patch;
    let mut s = ScorchedState::moss_trial(GrainShape::Hexagon, 309);
    let initial = observed(&s);
    let t = cushions(&initial).next().unwrap();
    s.command(Command::Barrage);
    s.duel.move_grass(&s.physics);
    let visible = s
        .grass()
        .unwrap()
        .damage
        .as_ref()
        .unwrap()
        .circles()
        .count();
    edit(&mut s, 0, &[t.cell], true);
    s.duel.move_grass(&s.physics);
    let actor = s.tanks[0].body.entity;
    let damage = s.duel.grass.as_mut().unwrap().damage.as_mut().unwrap();
    assert_eq!(damage.circles().count() + 1, visible);
    let mat = damage
        .footprints()
        .iter()
        .find(|f| f.id == t.id)
        .unwrap()
        .clone();
    for _ in 0..2 {
        damage.press(
            [Patch {
                actor,
                ground: mat.body.unwrap(),
                point: mat.foot,
                normal: Vec2::Y,
                width: 0.1,
                force: 20.,
            }],
            DT,
        );
    }
    s.duel.finish_grass_damage(&mut s.physics, &[]);
    s.duel.finish_grass_damage(&mut s.physics, &[]);
    let stats = combat::stats(&s);
    assert_eq!(stats.failures, 1);
    assert_eq!(stats.loss, t.stores);
    assert_eq!(cell(&observed(&s), t.id).health, 0);
}

#[test]
fn full_duel_preserves_both_species_and_the_seedling_when_dirt_breaks_away() {
    for shape in SHAPES {
        let mut s = ScorchedState::new(
            ScorchedConfig {
                shape,
                two_player: true,
                ..Default::default()
            },
            19,
        );
        steps(&mut s, 16 * FIXED_HZ);
        let before = observed(&s);
        assert_eq!(before.tissues.len(), CAPACITY);
        assert_eq!(before.grass_seeds.sprouted, 1);
        let pair = s.grass().unwrap().moss.as_ref().unwrap().patches[1].clone();
        for id in pair.tissues {
            let t = cell(&before, id);
            let at = s.grass().unwrap().carriers.mats[&id].source(t.cell);
            assert!(release(&mut s, 0, at));
            let split = observed(&s);
            exact_split(&before, &split);
            assert_eq!(split.parents, before.parents);
            assert_ne!(cell(&split, id).support, t.support);
            assert!(s.grass().unwrap().carriers.mats[&id].loose);
            s.audit().unwrap();
        }
    }
}
