//! Drive the three orbital load comparisons with the same inputs as the player.
use scenario_spacewars::siege::{Siege, Site};

fn main() {
    for pair in Site::LOAD {
        for (side, site) in pair.into_iter().enumerate() {
            let mut game = Siege::new(7, site);
            let initial = game.material_cells();
            assert_eq!(game.detached_tonnes(), 0.);
            for tick in 1..=420 {
                let (ship, tank) = site.opening(side != 0, tick);
                game.step(ship, tank);
                if tick % 60 != 0 {
                    continue;
                }
                let w = &game.world;
                let r = game.shelf().unwrap();
                let d = w.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(game.material_cells(), initial);
                assert_eq!(d.rejected_releases, 0);
                let breaks = r.joints.iter().filter(|j| j.broken.is_some()).count();
                let work: f32 = r.joints.iter().map(|j| j.work_kj).sum();
                let x = w
                    .tank_snapshot(game.tank)
                    .map_or(0., |tank| game.local(tank.assembly.chassis.position).x);
                println!(
                    "{site:?} {side} {tick} | {} crack | {} release | {} broken | {:.2} cm sag | {:.2} % root | {:.3} kJ | {:.2} t freed | {:.2} m tank x | {} clods | {} fines | {initial} cells",
                    r.first_crack.unwrap_or(0),
                    r.first_break.unwrap_or(0),
                    breaks,
                    100. * r.sag,
                    100. * r.joints[0].integrity,
                    work,
                    r.released_tonnes,
                    x,
                    d.loose_cells,
                    game.dust().packets
                );
            }
        }
    }
}
