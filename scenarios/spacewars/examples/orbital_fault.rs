//! One line per solved tick. Keep traces in the local experiment directory.
use scenario_spacewars::{siege::FaultTrial, tanks::TankDamageCause};

fn main() {
    for (scene, runs) in FaultTrial::RUNS.into_iter().enumerate() {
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
            for tick in 1..=FaultTrial::TICKS {
                run.step(&mut g);
                let p = g.pressure.as_ref().unwrap();
                let d = g.traction.as_ref().unwrap();
                let gun = &g.lasers().unwrap()[1];
                let diagnostic = g.world.terrain_diagnostics();
                assert!(diagnostic.issues.is_empty());
                assert_eq!(diagnostic.rejected_releases, 0);
                assert_eq!(g.material_cells(), cells);
                gun.audit().unwrap();
                if let Some(tank) = g.world.tank_snapshot(g.tank) {
                    at = g.local(tank.assembly.chassis.position);
                    if crossed == 0 && at.x >= FaultTrial::EDGE_X {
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
                let fault = g.fault().unwrap();
                let tool = &g.tunnel_cutter().unwrap().gun;
                let shot = g.impact().unwrap();
                let land = g.landings().unwrap();
                let peak = fault.peak;
                let slope = [
                    tool.charge_kj,
                    tool.cuts as f32,
                    fault.faces as f32,
                    peak.at.x,
                    peak.at.y,
                    peak.normal.x,
                    peak.normal.y,
                    peak.energy,
                    peak.price,
                    fault.cracks.len() as f32,
                    fault.cracks.first().map_or(0, |c| c.tick) as f32,
                    fault.cracks.last().map_or(0, |c| c.tick) as f32,
                    fault.cracks.iter().map(|c| c.face.price).sum::<f32>(),
                    fault.falls.len() as f32,
                    fault.falls.first().map_or(0, |f| f.tick) as f32,
                    fault.falls.iter().map(|f| f.tonnes).sum::<f32>(),
                    fault.falls.iter().map(|f| f.pieces).sum::<usize>() as f32,
                    fault.refused as f32,
                    shot.work,
                    shot.fracture,
                    shot.kinetic,
                    shot.coarse as f32,
                    shot.pulverized as f32,
                    shot.cracked as f32,
                    land.count as f32,
                    land.work,
                    land.peak,
                    land.opened as f32,
                    land.stale as f32,
                    land.last.as_ref().map_or(0, |l| l.tick) as f32,
                ];
                tool.audit().unwrap();
                assert_eq!(fault.refused, 0);
                assert!(!shot.refused);
                for c in &fault.cracks {
                    assert!(c.face.price > 0. && c.face.energy >= c.face.price);
                }
                for value in readings.into_iter().chain(slope) {
                    assert!(value.is_finite());
                    print!(" {value}");
                }
                println!();
            }
        }
    }
}
