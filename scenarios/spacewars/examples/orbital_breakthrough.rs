//! One tank round, then only contact work from moving terrain.
use scenario_spacewars::siege::{Floor, Hill, Siege, Site};
const SAMPLES: [u64; 36] = [
    1, 60, 61, 65, 66, 71, 80, 90, 105, 120, 125, 132, 137, 138, 139, 140, 141, 142, 143, 144, 145,
    146, 150, 156, 160, 164, 170, 174, 180, 185, 190, 200, 220, 240, 300, 360,
];
fn main() {
    for pair in Floor::PAIRS {
        for (side, floor) in pair.into_iter().enumerate() {
            let site = Site::Shock(Hill::Shaft(floor));
            let mut game = Siege::new(7, site);
            let cells = game.material_cells();
            for tick in 1..=360 {
                let (ship, tank) = site.opening(side == 1, tick);
                game.step(ship, tank);
                let mut landing = [0.; 10];
                if let Some(a) = game.landings() {
                    landing[0] = a.count as f32;
                    landing[1] = a.opened as f32;
                    landing[2] = a.peak;
                    landing[3] = a.work;
                    assert_eq!(a.stale, 0);
                    if let Some(l) = &a.last {
                        let r = &l.impact;
                        assert!(!r.refused && r.kinetic + r.fracture <= r.work + 0.01);
                        assert!(r.work <= l.contact.loss * 0.5);
                        landing[4..].copy_from_slice(&[
                            l.tick as f32,
                            l.contact.mass,
                            l.contact.approach,
                            r.work,
                            r.fracture,
                            r.kinetic,
                        ]);
                    }
                }
                if !SAMPLES.contains(&tick) {
                    continue;
                }
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.rejected_releases, 0);
                assert_eq!(game.material_cells(), cells);
                let hit = game.impact().unwrap();
                assert!(!hit.refused && hit.fracture + hit.kinetic <= hit.work + 0.01);
                print!("{floor:?} {side} {tick}");
                for v in [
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
                ]
                .into_iter()
                .chain(landing)
                {
                    print!(" | {v:.6}");
                }
                println!(" | {cells} cells");
            }
            assert_eq!(game.world.terrain_cannon_hits(), 1);
        }
    }
}
