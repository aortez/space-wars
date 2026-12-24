//! Matched shots with live structural loading on the rotating planet.
use scenario_spacewars::siege::{Hill, Siege, Site};

const SAMPLES: [u64; 30] = [
    1, 60, 61, 64, 65, 67, 71, 72, 75, 76, 85, 89, 100, 120, 129, 151, 179, 180, 183, 188, 191,
    203, 215, 240, 249, 250, 255, 256, 290, 360,
];

fn main() {
    for pair in Hill::AFTERSHOCK {
        for (side, hill) in pair.into_iter().enumerate() {
            let site = Site::Shock(hill);
            let mut game = Siege::new(7, site);
            let cells = game.material_cells();
            for tick in 1..=360 {
                let (ship, tank) = site.opening(side == 1, tick);
                game.step(ship, tank);
                if !SAMPLES.contains(&tick) {
                    continue;
                }
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.rejected_releases, 0);
                assert_eq!(game.material_cells(), cells);
                assert_eq!(game.elapsed(), tick);
                let r = game.impact().unwrap();
                assert!(r.fracture + r.kinetic <= r.work + 0.01 && !r.refused);
                let mut roof = [0.; 13];
                if let Some(gauge) = game.roof() {
                    let s = gauge.report;
                    let root = &s.joints[0];
                    roof = [
                        s.formed as f32,
                        s.discovered_tonnes,
                        gauge.attached,
                        s.sag,
                        s.max_sag,
                        s.first_crack.unwrap_or(0) as f32,
                        s.first_break.unwrap_or(0) as f32,
                        root.broken.unwrap_or(0) as f32,
                        root.integrity,
                        root.load,
                        gauge.brace.map_or(0., |b| b.impulse),
                        s.joints.len() as f32,
                        s.joints.iter().map(|j| j.work_kj).sum(),
                    ];
                }
                print!("{hill:?} {side} {tick}");
                for value in [
                    r.work,
                    r.detached_tonnes,
                    game.detached_tonnes(),
                    game.world.terrain_fragments().count() as f32,
                    game.world.loose_terrain().unwrap().len() as f32,
                    game.dust().packets as f32,
                ]
                .into_iter()
                .chain(roof)
                {
                    print!(" | {value:.6}");
                }
                println!(" | {cells} cells");
            }
        }
    }
}
