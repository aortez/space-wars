//! One line per solved tick. Keep traces in the local experiment directory.
//! Pass `--minute` to follow the three neighbouring pulse counts for 60 s.
use scenario_spacewars::{siege::CleaveTrial, tanks::TankDamageCause};

fn main() {
    let minute = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--minute") => true,
        _ => panic!("usage: orbital_cleave [--minute]"),
    };
    let ticks = if minute { 60 * 60 } else { CleaveTrial::TICKS };
    for (scene, runs) in CleaveTrial::RUNS.into_iter().enumerate() {
        if minute && scene != 1 {
            continue;
        }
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
            for tick in 1..=ticks {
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
                    if crossed == 0 && at.x <= CleaveTrial::REFUGE_X {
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
                let span = g.span().unwrap();
                let tool = &g.tunnel_cutter().unwrap().gun;
                tool.audit().unwrap();
                let slab = [tool.charge_kj, tool.cuts as f32, span.sag]
                    .into_iter()
                    .chain(span.mass)
                    .chain(span.released.map(|tick| tick.unwrap_or(0) as f32))
                    .chain(span.joints.iter().flat_map(|s| {
                        [s.shear, s.opened.unwrap_or(0) as f32].into_iter().chain(
                            s.layers.iter().flat_map(|l| {
                                [
                                    f32::from(l.strength),
                                    l.ratio,
                                    l.broken.unwrap_or(0) as f32,
                                    l.work_kj,
                                    l.cost_kj,
                                ]
                            }),
                        )
                    }));
                for value in readings.into_iter().chain(slab) {
                    assert!(value.is_finite());
                    print!(" {value}");
                }
                println!();
            }
        }
    }
}
