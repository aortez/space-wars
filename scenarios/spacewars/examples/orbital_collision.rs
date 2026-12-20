//! Compare ordinary chipping with two-sided impacts on three shaft floors.
use scenario_spacewars::siege::{Hill, Siege, Site};
const SAMPLES: [u64; 36] = [
    1, 60, 61, 65, 66, 83, 85, 88, 101, 120, 129, 130, 131, 138, 139, 140, 142, 143, 144, 145, 150,
    151, 152, 153, 155, 157, 164, 170, 180, 186, 193, 200, 220, 240, 300, 360,
];
fn main() {
    for pair in Hill::COLLISION {
        for (side, floor) in pair.into_iter().enumerate() {
            let site = Site::Shock(floor);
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
                let mut paired = [0.; 35];
                if let Some(c) = game.collisions() {
                    assert_eq!((c.stale, c.refused), (0, 0));
                    paired[..7].copy_from_slice(&[
                        c.count as f32,
                        c.opened as f32,
                        c.cracked as f32,
                        c.peak,
                        c.work,
                        c.stale as f32,
                        c.refused as f32,
                    ]);
                    if let Some(l) = c.latest.first() {
                        let p = l.contact;
                        assert!(p.work <= p.lost && p.work > 0.);
                        paired[7..13].copy_from_slice(&[
                            l.tick as f32,
                            p.approach,
                            p.rebound,
                            p.impulse,
                            p.lost,
                            p.work,
                        ]);
                        for (i, dst) in paired[13..].as_chunks_mut::<11>().0.iter_mut().enumerate()
                        {
                            let r = &l.sides[i];
                            assert_eq!(r.work, 0.5 * p.work);
                            assert!(!r.refused && r.kinetic + r.fracture <= r.work + 0.01);
                            dst.copy_from_slice(&[
                                p.faces[i].mass,
                                l.entries[i].x,
                                l.entries[i].y,
                                l.angles[i],
                                r.fracture,
                                r.kinetic,
                                r.coarse as f32,
                                r.pulverized as f32,
                                r.cracked as f32,
                                r.detached_tonnes,
                                l.waves[i].failures.len() as f32,
                            ]);
                        }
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
                .chain(paired)
                {
                    print!(" | {v:.6}");
                }
                println!(" | {cells} cells");
            }
            assert_eq!(game.world.terrain_cannon_hits(), 1);
        }
    }
}
