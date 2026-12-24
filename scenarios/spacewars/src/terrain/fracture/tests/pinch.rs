use super::*;
use crate::siege::Hill;
use engine_terrain::{Brush, EditMode, TerrainEdit};

fn run(g: &mut Siege, pan: u64, end: u64) {
    while g.tick() < end {
        g.step(Default::default(), Hill::input(pan, g.tick() + 1));
    }
}

#[test]
fn a_third_rock_can_split_a_block_that_one_hit_only_cracks() {
    let (pair, pan) = Hill::PINCH[2];
    let [mut single, mut live] = pair.map(|h| Siege::new(7, Site::Shock(h)));
    let cells = live.material_cells();
    for g in [&mut single, &mut live] {
        run(g, pan, 143);
        assert!(g.collisions().unwrap().pending());
        assert_eq!(g.collisions().unwrap().opened, 12);
        check(g, cells);
        run(g, pan, 144);
        check(g, cells);
    }
    let a = single.collisions().unwrap();
    let b = live.collisions().unwrap();
    assert_eq!((a.opened, b.opened), (15, 20));
    let hit = &b.latest[0];
    let pin = hit.pinch.as_ref().unwrap();
    let center = hit.contact.faces[0].body;
    let i = a.latest[0]
        .contact
        .faces
        .iter()
        .position(|x| x.body == center)
        .unwrap();
    let original = &a.latest[0].sides[i];
    assert_eq!(
        (original.cracked, original.coarse, original.pulverized),
        (3, 0, 0)
    );
    assert_eq!(a.latest[0].contact.work, hit.contact.work);
    assert_eq!(pin.other.faces[0].body, center);
    assert_eq!((hit.sides[0].coarse, hit.sides[0].cracked), (3, 1));
    assert_eq!((hit.sides[1].coarse, pin.outer.coarse), (3, 2));
    assert_eq!(hit.sides[0].work, 0.5 * (hit.contact.work + pin.other.work));
    assert_eq!(b.latest_pairs(), 2);
    assert_eq!(b.pinches, 1);
    assert_eq!(pin.outer_wave.frames.len(), 24);
    assert_eq!(hit.waves[0].frames.len(), 24);
    for g in [&mut single, &mut live] {
        run(g, pan, 360);
        check(g, cells);
        assert_eq!(g.world.terrain_diagnostics().rejected_releases, 0);
    }
}

#[test]
fn three_fields_share_one_loss_and_one_admission_decision() {
    let ([_, hill], pan) = Hill::PINCH[0];
    let mut g = Siege::new(7, Site::Shock(hill));
    let cells = g.material_cells();
    run(&mut g, pan, 150);
    let mut stale = g.clone();
    let mut full = g.clone();
    let before = g.collisions().unwrap().opened;
    run(&mut g, pan, 151);
    check(&g, cells);
    let c = g.collisions().unwrap();
    let h = &c.latest[0];
    let pin = h.pinch.as_ref().unwrap();
    let paid = h.contact.work + pin.other.work;
    assert!((paid - pin.lost).abs() < 0.001 && (paid - 95.99).abs() < 0.02);
    assert_eq!(c.opened - before, 12);
    assert_eq!(h.sides[0].coarse, 7);
    let ids = [h.contact.faces[0], h.contact.faces[1], pin.other.faces[1]].map(|f| f.body.entity);
    let hashes = |s: &Siege| ids.map(|id| s.world.terrain.field(id).unwrap().hash());
    let original = hashes(&full);
    // Even though each field would fit alone, the complete cut needs twelve slots.
    full.world.terrain.next_fragment = u64::MAX - 10;
    // Invalidate only the outer face on the second contact.
    let edit = TerrainEdit {
        brush: Brush::Circle {
            center: pin.outer_wave.entry,
            radius: 0,
        },
        mode: EditMode::Damage(1),
    };
    let plan = PreparedRelease::new(stale.world.terrain.field(ids[2]).unwrap(), &[edit]).unwrap();
    release(&mut stale.world, ids[2], plan, 0).unwrap();
    assert_ne!(original, hashes(&stale));
    for (test, expected) in [(&mut full, (1, 0)), (&mut stale, (0, 1))] {
        let after = hashes(test);
        let grains = test.world.loose_terrain().unwrap().len();
        commit(&mut test.world);
        commit(&mut test.world);
        let c = test.collisions().unwrap();
        assert_eq!((c.refused, c.stale), expected);
        assert!(!c.pending());
        assert_eq!(c.opened, before);
        assert_eq!(after, hashes(test));
        assert_eq!(test.world.loose_terrain().unwrap().len(), grains);
        check(test, cells);
    }
}
