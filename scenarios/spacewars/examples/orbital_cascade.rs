//! Reproduce matched rockfalls and check the budget at every material update.
use scenario_spacewars::siege::{Collision, Collisions, Hill, Siege, Site};
use std::collections::BTreeSet;
const SAMPLES: [u64; 36] = [
    1, 60, 61, 65, 66, 83, 88, 101, 120, 130, 139, 143, 147, 150, 151, 152, 153, 154, 156, 157,
    158, 159, 160, 161, 162, 164, 166, 169, 170, 171, 172, 180, 202, 240, 300, 360,
];

fn audit(game: &Siege, tick: u64) {
    let c = game.collisions().unwrap();
    let l = game.landings().unwrap();
    assert_eq!((c.stale, c.refused, l.stale), (0, 0, 0));
    let mut bodies = BTreeSet::new();
    let mut waves = 0;
    if let Some(landing) = l.last.as_ref().filter(|l| l.tick == tick) {
        let r = &landing.impact;
        assert!(!r.refused && r.fracture + r.kinetic <= r.work + 0.01);
        bodies.insert(landing.contact.body);
        waves += 1;
    }
    for hit in c.latest.iter().filter(|hit| hit.tick == tick) {
        let p = hit.contact;
        assert!(p.work > 0. && p.work <= p.lost);
        for (face, r) in p.faces.iter().zip(&hit.sides) {
            assert!(bodies.insert(face.body));
            assert_eq!(r.work, p.work * 0.5);
            assert!(!r.refused && r.fracture + r.kinetic <= r.work + 0.01);
            waves += 1;
        }
    }
    assert!(waves <= Collisions::WAVE_BUDGET);
}

// A fixed number of columns lets the browser compare every contact,
// including a second or third pair from the same solve.
fn contact(hit: Option<&Collision>) -> [f32; 28] {
    let mut fields = [0.; 28];
    if let Some(h) = hit {
        let p = h.contact;
        fields[..6].copy_from_slice(&[
            h.tick as f32,
            p.approach,
            p.rebound,
            p.impulse,
            p.lost,
            p.work,
        ]);
        for (i, dst) in fields[6..].as_chunks_mut::<11>().0.iter_mut().enumerate() {
            let r = &h.sides[i];
            dst.copy_from_slice(&[
                p.faces[i].mass,
                h.entries[i].x,
                h.entries[i].y,
                h.angles[i],
                r.fracture,
                r.kinetic,
                r.coarse as f32,
                r.pulverized as f32,
                r.cracked as f32,
                r.detached_tonnes,
                h.waves[i].failures.len() as f32,
            ]);
        }
    }
    fields
}

fn main() {
    for (pair, pan) in Hill::CASCADE {
        for (side, hill) in pair.into_iter().enumerate() {
            let mut game = Siege::new(7, Site::Shock(hill));
            let cells = game.material_cells();
            for tick in 1..=360 {
                game.step(Default::default(), Hill::input(pan, tick));
                audit(&game, tick);
                if !SAMPLES.contains(&tick) {
                    continue;
                }
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.rejected_releases, 0);
                assert_eq!(game.material_cells(), cells);
                let hit = game.impact().unwrap();
                assert!(!hit.refused && hit.fracture + hit.kinetic <= hit.work + 0.01);
                let l = game.landings().unwrap();
                let c = game.collisions().unwrap();
                let totals = [
                    hit.work,
                    hit.detached_tonnes,
                    game.detached_tonnes(),
                    d.loose_cells as f32,
                    game.dust().packets as f32,
                    game.below_floor(),
                    game.shelves().map(|r| r.released_tonnes).sum::<f32>(),
                    game.shelves()
                        .filter_map(|r| r.first_release)
                        .min()
                        .unwrap_or(0) as f32,
                    l.count as f32,
                    l.opened as f32,
                    l.peak,
                    l.work,
                    c.count as f32,
                    c.opened as f32,
                    c.cracked as f32,
                    c.peak,
                    c.work,
                    c.stale as f32,
                    c.refused as f32,
                ];
                let batch = [
                    c.latest.len() as f32,
                    c.simultaneous as f32,
                    c.limited as f32,
                    c.most_pairs as f32,
                ];
                print!("{hill:?}/{pan} {side} {tick}");
                let pairs = (0..Collisions::WAVE_BUDGET / 2).flat_map(|i| contact(c.latest.get(i)));
                for v in totals.into_iter().chain(pairs).chain(batch) {
                    print!(" | {v:.6}");
                }
                println!(" | {cells} cells");
            }
            assert_eq!(game.world.terrain_cannon_hits(), 1);
        }
    }
}
