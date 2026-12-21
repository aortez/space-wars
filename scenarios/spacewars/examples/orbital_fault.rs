//! One line per solved tick. Keep traces in the local experiment directory.
use scenario_spacewars::{siege::FaultTrial, tanks::TankDamageCause};

fn main() {
    // Both landing trials use exactly the same controls. The default
    // remains the original supported-bluff comparison.
    let mode = std::env::args().nth(1);
    let shatter = matches!(mode.as_deref(), Some("--shatter" | "--chips"));
    let cases = if shatter {
        FaultTrial::SHATTER
    } else {
        FaultTrial::RUNS
    };
    for (scene, runs) in cases.into_iter().enumerate() {
        for (variant, run) in runs.into_iter().enumerate() {
            let mut g = run.start(7);
            if mode.as_deref() == Some("--shatter") {
                g.enable_shatter();
            }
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
                if shatter {
                    let s = g.shatter();
                    let b = s.and_then(|r| r.strongest.as_deref());
                    let last = s.and_then(|r| r.latest.as_deref());
                    let block = [
                        s.map_or(0., |r| r.count as f32),
                        s.map_or(0., |r| r.splits as f32),
                        s.map_or(0., |r| r.breaks as f32),
                        s.map_or(0., |r| r.work),
                        s.map_or(0., |r| r.fracture),
                        s.map_or(0., |r| r.kinetic),
                        s.map_or(0., |r| r.refused as f32),
                        s.map_or(0., |r| r.stale as f32),
                        b.map_or(0., |x| x.tick as f32),
                        b.map_or(0., |x| x.mass),
                        b.map_or(0., |x| x.work),
                        b.map_or(0., |x| x.fracture),
                        b.map_or(0., |x| x.kinetic),
                        b.map_or(0., |x| x.breaks.len() as f32),
                        b.map_or(0., |x| x.pieces.len() as f32),
                        b.and_then(|x| x.pieces.first()).copied().unwrap_or(0.),
                        b.and_then(|x| x.pieces.get(1)).copied().unwrap_or(0.),
                        b.and_then(|x| x.breaks.last()).map_or(0., |c| c.ms),
                        b.map_or(0., |x| x.speed),
                        last.map_or(0., |x| x.tick as f32),
                        last.map_or(0., |x| x.pieces.len() as f32),
                        s.is_some() as u8 as f32,
                    ];
                    if let Some(r) = s {
                        assert_eq!((r.stale, r.refused), (0, 0));
                        assert!(r.kinetic + r.fracture <= r.work + 0.001);
                    }
                    if let Some(hit) = last.filter(|x| x.tick == tick) {
                        assert!((hit.pieces.iter().sum::<f32>() - hit.mass).abs() < 0.001);
                        assert!(hit.fracture + hit.kinetic <= hit.work + 0.001);
                        assert_eq!(hit.work, land.last.as_ref().unwrap().impact.work);
                        assert_eq!(hit.frames.len(), 24);
                    }
                    for value in block {
                        assert!(value.is_finite());
                        print!(" {value}");
                    }
                }
                println!();
            }
        }
    }
}
