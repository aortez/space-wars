//! One line per solved tick. Keep traces in the local experiment directory.
use scenario_spacewars::{siege::TransferTrial, tanks::TankDamageCause};

fn main() {
    for (scene, runs) in TransferTrial::RUNS.into_iter().enumerate() {
        for (variant, run) in runs.into_iter().enumerate() {
            let mut g = run.start(7);
            let cells = g.material_cells();
            let mut at = g.local(
                g.world
                    .tank_snapshot(g.tank)
                    .unwrap()
                    .assembly
                    .chassis
                    .position,
            );
            let mut crossed = 0;
            for tick in 1..=TransferTrial::TICKS {
                g.step(Default::default(), run.driver(tick));
                let bearings = g.bearings().unwrap();
                let p = g.pressure.as_ref().unwrap();
                let d = g.traction.as_ref().unwrap();
                let gun = &g.lasers().unwrap()[1];
                let diagnostic = g.world.terrain_diagnostics();
                assert!(diagnostic.issues.is_empty());
                assert_eq!(diagnostic.rejected_releases, 0);
                assert_eq!(g.material_cells(), cells);
                for r in bearings {
                    assert_eq!(r.refused, 0);
                    assert!(r.fracture_kj <= r.work_kj + 0.001);
                }
                gun.audit().unwrap();
                if let Some(tank) = g.world.tank_snapshot(g.tank) {
                    at = g.local(tank.assembly.chassis.position);
                    if crossed == 0 && at.x <= TransferTrial::REFUGE_X {
                        crossed = tick;
                    }
                    assert_eq!((p.armor, p.frame), (tank.health, tank.frame_integrity));
                } else {
                    assert!(p.loss.is_some())
                }
                let (lost, cause) = match p.loss {
                    None => (0, 0),
                    Some((t, TankDamageCause::Crush)) => (t, 2),
                    Some((t, _)) => (t, 1),
                };
                let readings = [
                    at.x,
                    at.y,
                    crossed as f32,
                    lost as f32,
                    cause as f32,
                    p.frame,
                    p.armor,
                    d.throttle,
                    d.rolled,
                    gun.charge_kj,
                    gun.cuts as f32,
                    g.detached_tonnes(),
                    g.dust().packets as f32,
                    diagnostic.loose_cells as f32,
                    diagnostic.rejected_releases as f32,
                    cells as f32,
                ];
                print!("{scene} {variant} {tick}");
                let ends = bearings.into_iter().flat_map(|r| {
                    [
                        r.tonnes,
                        r.toe.x,
                        r.toe.y,
                        r.sag,
                        r.max_sag,
                        r.turn,
                        r.force,
                        r.shear,
                        r.limit,
                        r.work_kj,
                        r.fracture_kj,
                        r.first_damage.unwrap_or(0) as f32,
                        r.spalled.unwrap_or(0) as f32,
                        r.dropped.unwrap_or(0) as f32,
                        r.worn as f32,
                        r.refused as f32,
                        f32::from(r.strength),
                    ]
                });
                for value in readings.into_iter().chain(ends) {
                    assert!(value.is_finite());
                    print!(" {value}");
                }
                println!();
            }
        }
    }
}
