use super::*;
use crate::siege::{Floor, Hill};
use engine_terrain::{Brush, EditMode, TerrainEdit};

fn shaft(floor: Floor) -> Siege {
    Siege::new(7, Site::Shock(Hill::Shaft(floor)))
}

#[test]
fn the_same_falling_block_can_start_a_second_collapse_without_another_shot() {
    let mut fixed = shaft(Floor::Fixed);
    let mut live = shaft(Floor::Thin);
    let cells = live.material_cells();
    for g in [&mut fixed, &mut live] {
        advance(g, false, 138);
        assert_eq!(g.below_floor(), 0.);
        assert_eq!(g.impact().unwrap().detached_tonnes, 29.);
        assert!(g.shelf().is_none());
        check(g, cells);
    }
    assert_eq!(
        fixed.world.planet_terrain(0).unwrap().hash(),
        live.world.planet_terrain(0).unwrap().hash()
    );
    assert_eq!(fixed.impact().unwrap().work, live.impact().unwrap().work);
    assert!(live.landings().unwrap().pending());
    let gun_entry = live.wave().unwrap().entry;
    advance(&mut live, false, 139);
    let a = live.landings().unwrap();
    let l = a.last.as_ref().unwrap();
    assert_eq!(l.tick, 139);
    assert!((l.contact.mass - 1.75).abs() < 0.001);
    assert!(l.contact.approach > 18. && l.contact.rebound > 2.);
    assert_eq!(l.impact.work, l.contact.loss * 0.5);
    assert!(l.impact.kinetic + l.impact.fracture <= l.impact.work);
    assert_eq!((l.impact.coarse, l.impact.pulverized), (2, 2));
    assert_eq!(a.wave.frames.len(), 24);
    assert_ne!(a.wave.entry, gun_entry);
    assert_eq!(live.shelves().count(), 2);
    for g in [&mut live, &mut fixed] {
        advance(g, false, 240);
        check(g, cells);
        assert_eq!(g.world.terrain_cannon_hits(), 1);
        assert_eq!(g.wave().unwrap().entry, gun_entry);
        assert_eq!(g.wave().unwrap().failures.len(), 16);
    }
    assert!(fixed.landings().is_none());
    assert_eq!(fixed.below_floor(), 0.);
    assert!(live.below_floor() > 40.);
    let mut breaks = live
        .shelves()
        .map(|s| s.first_release.unwrap())
        .collect::<Vec<_>>();
    breaks.sort_unstable();
    assert_eq!(breaks, [142, 143]);
}

#[test]
fn matching_landings_break_the_buried_layer_but_the_solid_floor_carries_the_load() {
    let mut solid = shaft(Floor::Solid);
    let mut bed = shaft(Floor::Layered);
    let cells = solid.material_cells();
    for g in [&mut solid, &mut bed] {
        advance(g, false, 139);
        assert!(g.shelf().unwrap().bridge);
    }
    let read = |g: &Siege| {
        let l = g.landings().unwrap().last.as_ref().unwrap();
        (
            l.tick,
            l.contact.ground.position,
            l.contact.approach,
            l.contact.impulse,
            l.impact.work,
        )
    };
    assert_eq!(read(&solid), read(&bed));
    assert_eq!(read(&bed).0, 139);
    assert_eq!(solid.landings().unwrap().last.as_ref().unwrap().failures, 0);
    assert_eq!(bed.landings().unwrap().last.as_ref().unwrap().failures, 17);
    for g in [&mut solid, &mut bed] {
        advance(g, false, 360);
        assert!(g.shelf().unwrap().first_crack.is_some());
        check(g, cells);
    }
    assert!(solid.shelf().unwrap().first_break.is_none());
    assert_eq!(solid.below_floor(), 0.);
    let s = bed.shelf().unwrap();
    assert_eq!(s.first_release, Some(143));
    assert_eq!(s.released_tonnes, 12.25);
    assert!(bed.below_floor() > 40.);
}

#[test]
fn a_broken_floor_can_still_block_the_shaft() {
    let mut jammed = shaft(Floor::Thick);
    let mut open = jammed.clone();
    let cells = open.material_cells();
    for (g, side) in [(&mut jammed, false), (&mut open, true)] {
        advance(g, side, 360);
        assert!(g.shelf().unwrap().released_tonnes > 15.);
        assert_eq!(g.world.terrain_cannon_hits(), 1);
        check(g, cells);
    }
    assert!(jammed.landings().unwrap().peak > open.landings().unwrap().peak);
    assert!(jammed.below_floor() < 1.);
    assert!(open.below_floor() > 45.);
}

#[test]
fn a_landing_is_consumed_once_even_if_the_ground_changed_or_the_release_cannot_fit() {
    let mut live = shaft(Floor::Thin);
    advance(&mut live, false, 138);
    let cells = live.material_cells();
    let mut stale = live.clone();
    stale
        .world
        .terrain
        .planets
        .get_mut(&0)
        .unwrap()
        .field
        .apply(TerrainEdit {
            brush: Brush::Circle {
                center: CellCoord::new(96, 179),
                radius: 0,
            },
            mode: EditMode::Damage(1),
        })
        .unwrap();
    let prior = stale.landings().unwrap().count;
    commit(&mut stale.world);
    assert_eq!(stale.landings().unwrap().stale, 1);
    assert_eq!(stale.landings().unwrap().count, prior);
    assert!(!stale.landings().unwrap().pending());

    let hash = live.world.planet_terrain(0).unwrap().hash();
    let loose = live.world.loose_terrain().unwrap().len();
    let dust = live.dust().packets;
    live.world.terrain.next_fragment = u64::MAX;
    commit(&mut live.world);
    let l = live.landings().unwrap().last.as_ref().unwrap();
    assert!(l.impact.refused);
    assert_eq!(l.impact.fracture + l.impact.kinetic, 0.);
    commit(&mut live.world);
    assert!(!live.landings().unwrap().pending());
    assert_eq!(live.world.terrain_diagnostics().rejected_releases, 1);
    assert_eq!(live.world.planet_terrain(0).unwrap().hash(), hash);
    assert_eq!(live.world.loose_terrain().unwrap().len(), loose);
    assert_eq!(live.dust().packets, dust);
    check(&live, cells);
}
