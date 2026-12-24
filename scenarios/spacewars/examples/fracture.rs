//! Six input traces for the moving-planet fracture trial.
use scenario_spacewars::siege::{Siege, Site};

fn main() {
    for pair in Site::COMPARISONS {
        for (variant, site) in pair.into_iter().enumerate() {
            let mut game = Siege::new(7, site);
            let initial = game.material_cells();
            let mut peak = 0f32;
            for tick in 1..=420 {
                let (ship, tank) = site.opening(variant != 0, tick);
                game.step(ship, tank);
                peak = peak.max(game.detached_tonnes());
                if let Some(loss) = game.world.tank_losses.first() {
                    println!("{site:?} {variant} {tick} loss {:?}", loss.damage.cause);
                }
                if tick % 60 != 0 {
                    continue;
                }
                let w = &game.world;
                let d = w.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(game.material_cells(), initial);
                assert_eq!(d.rejected_releases, 0);
                let hit = game.impact().unwrap();
                let dust = game.dust();
                let gun = game.lasers().unwrap()[1];
                let frame = w.tank_snapshot(game.tank).map_or(0., |t| t.frame_integrity);
                println!(
                    "{site:?} {variant} {tick} | {peak:.2} t | {:.2} kJ | {} shaken | {} cuts | {} clods | {} fines | {} quiet | {} packed | {frame:.3} frame | {initial} cells",
                    hit.work,
                    hit.shaken,
                    gun.cuts,
                    d.loose_cells,
                    dust.packets,
                    dust.resting,
                    dust.packed_cells
                );
            }
        }
    }
}
