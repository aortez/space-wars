//! Two player input sequences per uncut site. The checks include the
//! ticks before and after the openings in the roof and the growing bore.
use scenario_spacewars::siege::{Siege, Site};
const SAMPLES: [u64; 20] = [
    1, 32, 35, 36, 49, 50, 58, 59, 60, 99, 100, 109, 110, 119, 120, 180, 240, 300, 360, 420,
];

fn main() {
    for site in Site::DIG {
        for side in 0..2 {
            let mut game = Siege::new(7, site);
            let cells = game.material_cells();
            assert_eq!(game.shelves().count(), 0);
            assert_eq!(game.world.terrain_fragments().count(), 0);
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
                let mut spans = game.shelves().map(|r| r.length);
                let a = spans.next().unwrap_or(0.);
                let b = spans.next().unwrap_or(0.);
                let count = game.shelves().count();
                let first = game.shelves().map(|r| r.formed).min().unwrap_or(0);
                let grow: usize = game.shelves().map(|r| r.extensions).sum();
                let mass: f32 = game.shelves().map(|r| r.discovered_tonnes).sum();
                let release = game
                    .shelves()
                    .filter_map(|r| r.first_break)
                    .min()
                    .unwrap_or(0);
                let breaks = game
                    .shelves()
                    .flat_map(|r| &r.joints)
                    .filter(|j| j.broken.is_some())
                    .count();
                let freed: f32 = game.shelves().map(|r| r.released_tonnes).sum();
                let sag = game.shelves().map(|r| 100. * r.sag).fold(0., f32::max);
                println!(
                    "{site:?} {side} {tick} | {first} first | {count} ledges | {a} m | {b} m | {grow} extensions | {mass:.2} t | {release} break | {breaks} joints broken | {freed:.2} t released | {sag:.2} cm | {} cuts | {} clods | {} fines | {cells} cells",
                    game.lasers().unwrap()[1].cuts,
                    d.loose_cells,
                    game.dust().packets
                );
            }
        }
    }
}
