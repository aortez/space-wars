//! Compare tank frame readings under three paired slab drops.
use scenario_spacewars::siege::{Siege, Site};

const SAMPLES: [u64; 20] = [
    1, 19, 20, 39, 46, 49, 50, 55, 57, 62, 63, 74, 103, 130, 180, 219, 254, 300, 332, 420,
];

fn main() {
    for pair in Site::PRESSURE {
        for (side, site) in pair.into_iter().enumerate() {
            let mut game = Siege::new(7, site);
            let cells = game.material_cells();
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
                let r = game.pressure.as_ref().unwrap();
                let w = r.load.and_then(|l| l.window);
                let pos = game
                    .world
                    .tank_snapshot(game.tank)
                    .map(|t| game.local(t.assembly.chassis.position))
                    .unwrap_or_default();
                println!(
                    "{site:?} {side} {tick} | {:.4} kN roof | {:.4} kN underside | {:.4} kN through | {} steady | {:.4} kN peak | {:.4} kN steady peak | {} yield | {:.4} kJ pressing | {:.4} kJ moving | {:.6} frame | {:.4} armor | {} loss | {} touch | {} loaded | {:.4} m x | {:.4} m y | {} cuts | {:.2} t | {} clods | {} fines | {cells} cells",
                    r.load.map_or(0., |l| l.roof_kn),
                    r.load.map_or(0., |l| l.underside_kn),
                    w.map_or(0., |w| w.transmitted_kn),
                    u8::from(w.is_some_and(|w| w.steady)),
                    r.peak_kn,
                    r.peak_steady_kn,
                    r.first_yield.unwrap_or(0),
                    r.steady_kj,
                    r.impact_kj,
                    r.frame,
                    r.armor,
                    r.loss.map_or(0, |l| l.0),
                    r.first_contact.unwrap_or(0),
                    r.loaded_ticks,
                    pos.x,
                    pos.y,
                    game.lasers().unwrap()[1].cuts,
                    game.detached_tonnes(),
                    d.loose_cells,
                    game.dust().packets
                );
            }
        }
    }
}
