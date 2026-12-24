//! Compare driver inputs at full tick resolution in the rotating planet's frame.
use scenario_spacewars::{
    siege::{Excavation, Rescue},
    tanks::TankDamageCause,
};

fn main() {
    for (scene, runs) in Excavation::RUNS.into_iter().enumerate() {
        for (variant, run) in runs.into_iter().enumerate() {
            let mut game = run.start(7);
            let initial = game.material_cells();
            let mut at = game.local(
                game.world
                    .tank_snapshot(game.tank)
                    .unwrap()
                    .assembly
                    .chassis
                    .position,
            );
            let mut crossed = 0;
            let mut peak = 0_f32;
            for tick in 1..=Excavation::TICKS {
                let (angle, burning) = run.tunnel(tick);
                game.aim_tunnel(angle, burning);
                game.step(Default::default(), run.driver(tick));

                let meter = game.pressure.as_ref().unwrap();
                let drive = game.traction.as_ref().unwrap();
                let rig = &game.tunnel_cutter().unwrap().gun;
                let [ship, gun] = game.lasers().unwrap();
                for weapon in [ship, gun, rig] {
                    weapon.audit().unwrap();
                }
                let terrain = game.world.terrain_diagnostics();
                assert!(terrain.issues.is_empty());
                assert_eq!(game.material_cells(), initial);
                assert_eq!(terrain.rejected_releases, 0);
                if let Some(tank) = game.world.tank_snapshot(game.tank) {
                    at = game.local(tank.assembly.chassis.position);
                    if crossed == 0 && at.x <= Rescue::REFUGE_X {
                        crossed = tick;
                    }
                    assert_eq!(
                        (tank.health, tank.frame_integrity),
                        (meter.armor, meter.frame)
                    );
                } else {
                    assert!(meter.loss.is_some());
                }
                let (loss, cause) = match meter.loss {
                    None => (0, 0),
                    Some((t, TankDamageCause::Crush)) => (t, 2),
                    Some((t, _)) => (t, 1),
                };
                let force = meter.load.map_or(0., |l| l.roof_kn);
                peak = peak.max(force);
                let beam = gun.beam.map_or([-1., -1., 0., 0., 0., 0.], |b| {
                    let from = game.local(b.from);
                    let to = game.local(b.to);
                    [
                        b.durability.map_or(-1., f32::from),
                        b.stop as u8 as f32,
                        from.x,
                        from.y,
                        to.x,
                        to.y,
                    ]
                });
                let values = [
                    at.x,
                    at.y,
                    crossed as f32,
                    loss as f32,
                    cause as f32,
                    meter.frame,
                    meter.armor,
                    force,
                    peak,
                    meter.peak_steady_kn,
                    meter.steady_kj,
                    meter.first_yield.unwrap_or(0) as f32,
                    drive.throttle,
                    drive.rolled,
                    drive.tilt,
                    game.rockfall().unwrap().buried,
                    game.world.terrain_cannon_hits() as f32,
                    game.detached_tonnes(),
                    rig.charge_kj,
                    rig.cuts as f32,
                    gun.charge_kj,
                    gun.cuts as f32,
                    gun.detached_tonnes,
                    gun.fracture_kj,
                    gun.ejection_kj,
                ];
                let counts = [
                    game.dust().packets as f32,
                    terrain.loose_cells as f32,
                    terrain.rejected_releases as f32,
                    initial as f32,
                ];
                print!("{scene} {variant} {tick}");
                for value in values
                    .into_iter()
                    .chain(beam)
                    .chain(Excavation::strengths(&game).map(f32::from))
                    .chain(counts)
                {
                    assert!(value.is_finite());
                    print!(" {value}");
                }
                println!();
            }
        }
    }
}
