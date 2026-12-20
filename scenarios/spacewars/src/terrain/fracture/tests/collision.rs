use super::*;
use crate::siege::{Floor, Hill};
use engine_terrain::{Brush, EditMode, TerrainEdit};

#[test]
fn the_same_shot_can_clear_the_shaft_when_falling_blocks_break_in_flight() {
    let [mut chips, mut live] = Hill::COLLISION[0].map(|h| Siege::new(7, Site::Shock(h)));
    let cells = live.material_cells();
    for g in [&mut chips, &mut live] {
        advance(g, false, 129);
        assert_eq!(g.impact().unwrap().detached_tonnes, 29.25);
        check(g, cells);
    }
    assert!(chips.collisions().is_none());
    assert_eq!(chips.impact().unwrap().work, live.impact().unwrap().work);
    assert_eq!(
        chips.world.planet_terrain(0).unwrap().hash(),
        live.world.planet_terrain(0).unwrap().hash()
    );
    assert_eq!(live.collisions().unwrap().opened, 0);
    advance(&mut live, false, 130);
    let c = live.collisions().unwrap();
    let hit = c.latest.first().unwrap();
    assert_eq!((hit.tick, c.opened), (130, 6));
    assert!(hit.entries.iter().all(|e| e.y > 28.));
    assert!(hit.sides.iter().any(|r| r.coarse == 6));
    assert!(hit.sides.iter().any(|r| r.fracture == 0.));
    for g in [&mut chips, &mut live] {
        advance(g, false, 360);
        check(g, cells);
        assert_eq!(g.world.terrain_cannon_hits(), 1);
        assert_eq!(g.world.terrain_diagnostics().rejected_releases, 0);
    }
    assert_eq!(chips.below_floor(), 0.);
    assert!(live.below_floor() > 40.);
    let c = live.collisions().unwrap();
    assert!(c.peak > 140. && c.opened > 40);
    assert_eq!((c.refused, c.stale), (0, 0));
}

#[test]
fn two_moving_faces_share_a_budget_and_neither_can_commit_alone() {
    let mut live = Siege::new(7, Site::Shock(Hill::Collision(Floor::Thin)));
    let cells = live.material_cells();
    advance(&mut live, false, 154);
    let prior = live.collisions().unwrap().count;
    assert!(live.collisions().unwrap().pending());
    let mut denied = live.clone();
    let mut stale = live.clone();

    advance(&mut live, false, 155);
    let c = live.collisions().unwrap();
    let hit = c.latest.first().unwrap();
    assert_eq!((c.count, hit.tick), (prior + 1, 155));
    assert!(hit.contact.work > 79. && hit.contact.work <= hit.contact.lost);
    for (i, r) in hit.sides.iter().enumerate() {
        assert!((hit.contact.faces[i].mass - 3.).abs() < 0.001);
        assert_eq!(r.work, hit.contact.work * 0.5);
        assert!(r.fracture > 0. && r.kinetic > 0. && r.fracture + r.kinetic <= r.work);
        assert_eq!(r.coarse, 4);
        assert_eq!(hit.waves[i].frames.len(), 24);
    }
    check(&live, cells);

    let [a, b] = hit.contact.faces.map(|face| face.body.entity.value());
    let hashes = |g: &Siege| [a, b].map(|id| g.world.terrain.fragments[&id].terrain.hash());
    let before = hashes(&denied);
    let loose = denied.world.loose_terrain().unwrap().len();
    denied.world.terrain.next_fragment = u64::MAX - 4; // Each side fits separately.
    commit(&mut denied.world);
    commit(&mut denied.world);
    let rejected = denied.collisions().unwrap();
    assert_eq!((rejected.count, rejected.refused), (prior + 1, 1));
    assert!(
        rejected
            .latest
            .first()
            .unwrap()
            .sides
            .iter()
            .all(|r| r.refused && r.fracture + r.kinetic == 0.)
    );
    assert_eq!(hashes(&denied), before);
    assert_eq!(denied.world.loose_terrain().unwrap().len(), loose);
    assert_eq!(denied.world.terrain_diagnostics().rejected_releases, 1);
    check(&denied, cells);

    stale
        .world
        .terrain
        .fragments
        .get_mut(&b)
        .unwrap()
        .terrain
        .apply(TerrainEdit {
            brush: Brush::Circle {
                center: hit.waves[1].entry,
                radius: 0,
            },
            mode: EditMode::Damage(1),
        })
        .unwrap();
    let edited = hashes(&stale);
    assert_ne!(edited[1], before[1]);
    commit(&mut stale.world);
    commit(&mut stale.world);
    let dropped = stale.collisions().unwrap();
    assert_eq!((dropped.stale, dropped.count), (1, prior));
    assert!(!dropped.pending());
    assert_eq!(hashes(&stale), edited);
}
