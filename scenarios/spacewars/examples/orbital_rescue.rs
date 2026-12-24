//! Follow the tank in planet coordinates. No replay poses or scripted failures.
use scenario_spacewars::{
    siege::{Rescue, Siege},
    tanks::TankDamageCause,
};

fn main() {
    for (i, test) in Rescue::ALL.into_iter().enumerate() {
        for reply in [false, true] {
            let mut s = Siege::new(7, test.site());
            let initial = s.material_cells();
            let start = test.start(reply);
            let mut at = s.local(
                s.world
                    .tank_snapshot(s.tank)
                    .unwrap()
                    .assembly
                    .chassis
                    .position,
            );
            let mut refuge = 0;
            let mut peak = 0_f32;
            for tick in 1..=Rescue::TICKS {
                let (angle, burn) = test.cutter(tick);
                s.aim_tunnel(angle, burn);
                s.step(Default::default(), test.driver(reply, start, tick));
                let pressure = s.pressure.as_ref().unwrap();
                let motor = s.traction.as_ref().unwrap();
                let rock = s.rockfall().unwrap();
                let rig = &s.tunnel_cutter().unwrap().gun;
                let [ship, tank] = s.lasers().unwrap();
                for gun in [rig, ship, tank] {
                    gun.audit().unwrap();
                }
                let d = s.world.terrain_diagnostics();
                assert!(d.issues.is_empty());
                assert_eq!(s.material_cells(), initial);
                if let Some(t) = s.world.tank_snapshot(s.tank) {
                    at = s.local(t.assembly.chassis.position);
                    if refuge == 0 && at.x <= Rescue::REFUGE_X {
                        refuge = tick;
                    }
                    assert_eq!(t.frame_integrity, pressure.frame);
                    assert_eq!(t.health, pressure.armor);
                } else {
                    assert!(pressure.loss.is_some());
                }
                let force = pressure.load.map_or(0., |v| v.roof_kn);
                peak = peak.max(force);
                let (loss, cause) = pressure.loss.map_or((0, 0), |(tick, cause)| {
                    (
                        tick,
                        if cause == TankDamageCause::Crush {
                            2
                        } else {
                            1
                        },
                    )
                });
                let f = s.flexure();
                let data = [
                    at.x,
                    at.y,
                    refuge as f32,
                    loss as f32,
                    cause as f32,
                    pressure.frame,
                    pressure.armor,
                    force,
                    peak,
                    pressure.peak_kn,
                    pressure.peak_steady_kn,
                    pressure.steady_kj,
                    pressure.impact_kj,
                    pressure.first_contact.unwrap_or(0) as f32,
                    pressure.first_yield.unwrap_or(0) as f32,
                    pressure.loaded_ticks as f32,
                    motor.throttle,
                    motor.rolled,
                    motor.tilt,
                    rock.buried,
                    rock.buried_ticks as f32,
                    rock.wheel_ticks as f32,
                    s.world.terrain_cannon_hits() as f32,
                    s.detached_tonnes(),
                    s.below_floor(),
                    rig.charge_kj,
                    rig.cuts as f32,
                    f.and_then(|f| f.breach).unwrap_or(0) as f32,
                    f.map_or(0., |f| f.failures.len() as f32),
                    f.map_or(0., |f| f.damage as f32),
                    s.dust().packets as f32,
                    d.loose_cells as f32,
                    d.rejected_releases as f32,
                    initial as f32,
                ];
                print!("{i} {} {tick}", u8::from(reply));
                for value in data {
                    assert!(value.is_finite());
                    print!(" {value}");
                }
                println!();
            }
        }
    }
}
