//! Two drivers start from the same physics state for each recovery.
use scenario_spacewars::siege::{Recovery, Siege};

const SAMPLES: [u64; 24] = [
    1, 10, 20, 30, 45, 60, 75, 90, 91, 100, 120, 135, 150, 151, 180, 210, 240, 270, 280, 281, 300,
    301, 330, 360,
];

fn main() {
    for run in Recovery::ALL {
        let initial = Siege::recovery(7, run, true);
        let cells = initial.material_cells();
        for side in 0..2 {
            let second = side == 1;
            let mut game = initial.clone();
            game.set_direct_drive(run.direct(second));
            for tick in 1..=360 {
                game.step(Default::default(), run.input(second, tick));
                if !SAMPLES.contains(&tick) {
                    continue;
                }
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.rejected_releases, 0);
                assert_eq!(game.material_cells(), cells);
                assert_eq!(game.elapsed(), tick);
                let m = game.traction.as_ref().unwrap();
                let q = game.pressure.as_ref().unwrap();
                let r = game.rockfall().unwrap();
                println!(
                    "{run:?} {side} {tick} | {:.5} m | {:.5} degrees | {:.5} m rolled | {:.5} m slid | {:.5} left | {:.5} right | {:.5} left slip | {:.5} right slip | {} requested | {} throttle | {} brake | {} refused | {} refusals | {} powered | {} tipped | {} direct | {:.6} frame | {} loss | {} wheels | {:.5} buried | {} clods | {} fines | {} blocks | {cells} cells",
                    m.travel,
                    m.tilt,
                    m.rolled,
                    m.slid,
                    m.rim[0],
                    m.rim[1],
                    m.slip[0].unwrap_or(-1.),
                    m.slip[1].unwrap_or(-1.),
                    m.requested,
                    m.throttle,
                    u8::from(m.brake),
                    u8::from(m.refused),
                    m.refused_ticks,
                    m.powered_ticks,
                    m.tipped.unwrap_or(0),
                    u8::from(m.direct),
                    q.frame,
                    q.loss.map_or(0, |l| l.0 - m.start),
                    u8::from(r.wheels[0]) + 2 * u8::from(r.wheels[1]),
                    r.buried,
                    d.loose_cells,
                    game.dust().packets,
                    game.world.terrain_fragments().count()
                );
            }
        }
    }
}
