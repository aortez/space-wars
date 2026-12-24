use super::*;
use crate::siege::{Collisions, Hill};
use engine_terrain::{Brush, EditMode, TerrainEdit};
use std::collections::BTreeSet;

fn run(g: &mut Siege, pan: u64, through: u64) {
    while g.tick() < through {
        g.step(Default::default(), Hill::input(pan, g.tick() + 1));
    }
}

#[test]
fn a_second_collision_can_break_two_more_blocks_in_the_same_tick() {
    let (pair, pan) = Hill::CASCADE[0];
    let [mut single, mut live] = pair.map(|h| Siege::new(7, Site::Shock(h)));
    let cells = live.material_cells();
    for g in [&mut single, &mut live] {
        run(g, pan, 151);
        assert!(g.collisions().unwrap().pending());
        check(g, cells);
    }
    let previous = live.collisions().unwrap().opened;
    let mut changed = live.clone();
    for g in [&mut single, &mut live] {
        run(g, pan, 152);
        assert_eq!(g.world.terrain_cannon_hits(), 1);
        check(g, cells);
    }
    let a = single.collisions().unwrap();
    let b = live.collisions().unwrap();
    assert_eq!((a.latest.len(), a.limited), (1, 1));
    assert_eq!((b.latest.len(), b.simultaneous, b.limited), (2, 1, 0));
    assert_eq!(b.latest[0].contact.work, a.latest[0].contact.work);
    assert_eq!((a.opened - previous, b.opened - previous), (7, 11));
    assert!(b.latest.iter().all(|h| h.tick == 152));
    assert!(b.latest[1].sides.iter().all(|r| r.coarse == 2));

    // Invalidate the stronger hit while both are queued. Only its two
    // fields should be skipped. The other pair still owns its own work.
    let first = &b.latest[0];
    let id = first.contact.faces[0].body.entity;
    let edit = TerrainEdit {
        brush: Brush::Circle {
            center: first.waves[0].entry,
            radius: 0,
        },
        mode: EditMode::Damage(1),
    };
    let plan = PreparedRelease::new(changed.world.terrain.field(id).unwrap(), &[edit]).unwrap();
    release(&mut changed.world, id, plan, 0).unwrap();
    check(&changed, cells);
    commit(&mut changed.world);
    commit(&mut changed.world);
    let c = changed.collisions().unwrap();
    assert_eq!((c.stale, c.latest.len(), c.opened - previous), (1, 1, 4));
    assert_eq!(c.latest[0].contact.work, b.latest[1].contact.work);
    assert!(!c.pending());
    check(&changed, cells);
}

#[test]
fn six_waves_reach_six_distinct_bodies_without_forcing_six_breaks() {
    let ([_, live], pan) = Hill::CASCADE[1];
    let mut g = Siege::new(7, Site::Shock(live));
    let cells = g.material_cells();
    run(&mut g, pan, 170);
    let c = g.collisions().unwrap();
    assert_eq!(c.latest.len(), 3);
    let mut ids = BTreeSet::new();
    for (j, hit) in c.latest.iter().enumerate() {
        assert_eq!(hit.tick, 170);
        for (i, r) in hit.sides.iter().enumerate() {
            assert!(ids.insert(hit.contact.faces[i].body));
            assert_eq!(hit.waves[i].frames.len(), 24);
            assert_eq!(r.work, hit.contact.work * 0.5);
            assert!(r.fracture + r.kinetic <= r.work + 0.01);
            assert_eq!(r.coarse > 0, j == 0);
        }
    }
    assert_eq!(ids.len(), Collisions::WAVE_BUDGET);
    run(&mut g, pan, 360);
    check(&g, cells);
    assert_eq!(g.world.terrain_diagnostics().rejected_releases, 0);
}
