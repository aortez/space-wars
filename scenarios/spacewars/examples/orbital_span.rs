//! Sample the two-seat bridge openings in the planet frame.
use scenario_spacewars::siege::{Siege, Site};

const SAMPLES: [u64; 20] = [
    1, 8, 9, 13, 15, 34, 55, 77, 78, 89, 91, 93, 98, 102, 116, 120, 177, 200, 270, 420,
];

fn main() {
    for pair in Site::SPAN {
        for (side, site) in pair.into_iter().enumerate() {
            let mut game = Siege::new(7, site);
            let cells = game.material_cells();
            assert_eq!(game.shelves().count(), 1);
            let span = game.shelf().unwrap();
            assert!(span.bridge && span.first_crack.is_none() && span.first_break.is_none());
            for tick in 1..=420 {
                let (ship, tank) = site.opening(side != 0, tick);
                game.step(ship, tank);
                if !SAMPLES.contains(&tick) {
                    continue;
                }
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.rejected_releases, 0);
                assert_eq!(game.material_cells(), cells);
                let r = game.shelf().unwrap();
                let [a, b] = r.bank_impulses();
                let broken = r.joints.iter().filter(|j| j.broken.is_some()).count();
                let tank = game.world.tank_snapshot(game.tank).unwrap();
                let p = game.local(tank.assembly.chassis.position);
                println!(
                    "{site:?} {side} {tick} | {} release | {} spans | {:.3} kN·s left | {:.3} kN·s right | {:.3} kN·s inward left | {:.3} kN·s inward right | {} break | {broken} broken | {:.2} t | {:.3} cm | {:.4} stiffness | {} crack | {:.3} m x | {:.3} m y | {} cuts | {} clods | {} fines | {cells} cells",
                    r.first_release.unwrap_or(0),
                    game.shelves().count(),
                    a.y,
                    b.y,
                    a.x,
                    b.x,
                    r.first_break.unwrap_or(0),
                    r.released_tonnes,
                    100. * r.sag,
                    r.joints[0].integrity,
                    r.first_crack.unwrap_or(0),
                    p.x,
                    p.y,
                    game.lasers().unwrap()[1].cuts,
                    d.loose_cells,
                    game.dust().packets
                );
            }
        }
    }
}
