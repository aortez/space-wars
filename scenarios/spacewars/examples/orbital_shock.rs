//! Three matched shots. Keep raw measurements on the workstation.
use scenario_spacewars::siege::{Hill, Siege, Site};

const SAMPLES: [u64; 24] = [
    1, 10, 30, 60, 61, 63, 64, 65, 66, 67, 68, 69, 70, 73, 76, 80, 85, 90, 100, 110, 120, 150, 180,
    240,
];

fn main() {
    for pair in Hill::PAIRS {
        for (side, hill) in pair.into_iter().enumerate() {
            let site = Site::Shock(hill);
            let mut game = Siege::new(7, site);
            let cells = game.material_cells();
            let mut hit = 0;
            for tick in 1..=240 {
                let (ship, tank) = site.opening(side == 1, tick);
                game.step(ship, tank);
                let wave = game.wave().unwrap();
                if hit == 0 && !wave.frames.is_empty() {
                    hit = tick;
                }
                if !SAMPLES.contains(&tick) {
                    continue;
                }
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.rejected_releases, 0);
                assert_eq!(game.material_cells(), cells);
                assert_eq!(game.elapsed(), tick);
                let r = game.impact().unwrap();
                assert!(!r.refused);
                assert!(r.fracture + r.kinetic <= r.work + 0.01);
                let dust = game.dust();
                let high = game.marked().map(|p| p.y).fold(0f32, f32::max);
                let low = game.marked().map(|p| p.y).fold(100f32, f32::min);
                print!("{hill:?} {side} {tick}");
                for value in [
                    r.work,
                    r.fracture,
                    r.kinetic,
                    r.marked_lifts as f32,
                    r.max_launch,
                    r.carried,
                    r.detached_tonnes,
                    wave.failures.len() as f32,
                    hit as f32,
                    high,
                    low,
                    wave.frames.len() as f32,
                    game.detached_tonnes(),
                    game.world.terrain_fragments().count() as f32,
                    game.world.loose_terrain().unwrap().len() as f32,
                    dust.packets as f32,
                    dust.resting as f32,
                    dust.packed_cells as f32,
                ] {
                    print!(" | {value:.6}");
                }
                println!(" | {cells} cells");
            }
            assert!(hit > 0);
        }
    }
}
