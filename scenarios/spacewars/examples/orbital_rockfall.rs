//! Compare two cutter durations in each of three jointed roofs.
use scenario_spacewars::siege::{Siege, Site};

const SAMPLES: [u64; 22] = [
    1, 19, 20, 39, 45, 46, 62, 66, 67, 80, 81, 100, 101, 103, 104, 122, 165, 200, 270, 330, 369,
    420,
];

fn main() {
    for site in Site::ROCKFALL {
        for side in 0..2 {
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
                let rock = game.rockfall().unwrap();
                let wheels = u8::from(rock.wheels[0]) + 2 * u8::from(rock.wheels[1]);
                let w = r.load.and_then(|l| l.window);
                let pos = game
                    .world
                    .tank_snapshot(game.tank)
                    .map(|t| game.local(t.assembly.chassis.position))
                    .unwrap_or_default();
                println!(
                    "{site:?} {side} {tick} | {:.4} kN roof | {:.4} kN underside | {:.4} kN through | {} steady | {:.4} kN peak | {:.4} kN steady peak | {} yield | {:.4} kJ pressing | {:.4} kJ moving | {:.6} frame | {:.4} armor | {} loss | {} touch | {} loaded | {:.4} m x | {:.4} m y | {} cuts | {:.2} t | {} clods | {} fines | {cells} cells | {wheels} wheels | {} wheel ticks | {:.4} buried | {} buried ticks | {} clod | {} clods cut | {} route ticks | {} blocks | {} stale",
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
                    game.dust().packets,
                    rock.wheel_ticks,
                    rock.buried,
                    rock.buried_ticks,
                    u8::from(rock.clod),
                    rock.clods_cut,
                    rock.route_ticks,
                    game.world.terrain_fragments().count(),
                    d.impact_fracture.stale_hits
                );
            }
        }
    }
}
