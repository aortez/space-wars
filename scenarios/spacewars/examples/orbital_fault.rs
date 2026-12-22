//! One line per solved tick. Keep traces in the local experiment directory.
use scenario_spacewars::{
    siege::{Bank, ChainTrial, Escape, FaultTrial, SecondStrike, SlideTrial, Slope},
    tanks::TankDamageCause,
};

#[derive(Clone, Copy)]
enum Trial {
    Bluff(FaultTrial),
    Slide(SlideTrial, Slope),
    Return(SecondStrike),
    Chain(ChainTrial),
    Escape(Escape),
}

fn main() {
    let mode = std::env::args().nth(1);
    let profile = match mode.as_deref() {
        Some("--landslide") => Some(Slope::Bank(Bank::Deep)),
        Some("--landslide-thin") => Some(Slope::Bank(Bank::Shallow)),
        Some("--landslide-empty") => Some(Slope::Bank(Bank::Empty)),
        Some("--rockslide") => Some(Slope::Steps),
        Some("--bare") => Some(Slope::Bare),
        Some("--catch") => Some(Slope::Catch),
        _ => None,
    };
    let escape = mode.as_deref() == Some("--escape");
    let chain = mode.as_deref() == Some("--chain");
    let second = mode.as_deref() == Some("--second-strike");
    let with_blocks = escape
        || chain
        || second
        || profile.is_some()
        || matches!(mode.as_deref(), Some("--shatter" | "--chips"));
    let cases = match profile {
        Some(slope @ Slope::Bank(_)) => {
            SlideTrial::LANDSLIDE.map(|row| row.map(|run| Trial::Slide(run, slope)))
        }
        Some(slope) => SlideTrial::RUNS.map(|row| row.map(|run| Trial::Slide(run, slope))),
        None if escape => Escape::RUNS.map(|row| row.map(Trial::Escape)),
        None if chain => ChainTrial::RUNS.map(|row| row.map(Trial::Chain)),
        None if second => SecondStrike::RUNS.map(|row| row.map(Trial::Return)),
        None if with_blocks => FaultTrial::SHATTER.map(|row| row.map(Trial::Bluff)),
        None => FaultTrial::RUNS.map(|row| row.map(Trial::Bluff)),
    };
    for (scene, runs) in cases.into_iter().enumerate() {
        for (variant, run) in runs.into_iter().enumerate() {
            let (mut g, line, ticks) = match run {
                Trial::Escape(s) => (s.start(7), SlideTrial::LINE, Escape::TICKS),
                Trial::Chain(s) => (s.start(7), SlideTrial::LINE, ChainTrial::TICKS),
                Trial::Return(s) => (s.start(7), SlideTrial::LINE, SecondStrike::TICKS),
                Trial::Bluff(f) => (f.start(7), FaultTrial::EDGE_X, FaultTrial::TICKS),
                // Allow another two seconds for the bank to pack after the tank leaves.
                Trial::Slide(s, slope @ Slope::Bank(_)) => {
                    (s.start(7, slope), SlideTrial::LINE, 600)
                }
                Trial::Slide(s, slope) => (s.start(7, slope), SlideTrial::LINE, SlideTrial::TICKS),
            };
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
            for tick in 1..=ticks {
                match run {
                    Trial::Escape(s) => s.step(&mut g),
                    Trial::Chain(s) => s.step(&mut g),
                    Trial::Return(s) => s.step(&mut g),
                    Trial::Bluff(f) => f.step(&mut g),
                    Trial::Slide(s, _) => s.step(&mut g),
                }
                let p = g.pressure.as_ref().unwrap();
                let d = g.traction.as_ref().unwrap();
                let gun = &g.lasers().unwrap()[1];
                let diagnostic = g.world.terrain_diagnostics();
                assert!(diagnostic.issues.is_empty());
                assert_eq!(diagnostic.rejected_releases, 0);
                assert_eq!(g.material_cells(), cells);
                gun.audit().unwrap();
                let gap = if escape { g.clearance() } else { None };
                if let Some(tank) = g.world.tank_snapshot(g.tank) {
                    at = g.local(tank.assembly.chassis.position);
                    if crossed == 0
                        && if escape {
                            gap.is_some_and(|c| c.gap() > 0.)
                        } else {
                            at.x >= line
                        }
                    {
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
                if with_blocks {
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
                if let Some(r) = g.runout() {
                    let mut extra = vec![land.detached, r.stages.len() as f32];
                    for i in 0..2 {
                        extra.extend(r.stages.get(i).map_or([0.; 6], |f| {
                            [
                                f.tick as f32,
                                f.tonnes,
                                f.total,
                                f.incoming,
                                f.point.x,
                                f.point.y,
                            ]
                        }));
                    }
                    for hit in [r.first, r.strongest] {
                        extra.extend(hit.map_or([0.; 4], |f| {
                            [f.tick as f32, f.tonnes, f.depth as f32, f.impulse]
                        }));
                    }
                    for value in extra {
                        assert!(value.is_finite());
                        print!(" {value}");
                    }
                    assert!(
                        (r.stages.iter().map(|s| s.total).sum::<f32>() - land.detached).abs()
                            < 0.001
                    );
                    assert_eq!(land.stale, 0);
                    if let Some(chain) = &r.reaction {
                        let marks = &chain.craters;
                        let opened: usize = marks.iter().map(|h| h.cells.len()).sum();
                        let deepest = marks.iter().map(|h| h.generation).max().unwrap_or(0);
                        print!(" {} {opened} {deepest}", marks.len());
                        for value in marks.last().map_or([0.; 9], |h| {
                            [
                                h.tick as f32,
                                h.parent.map_or(0., |p| marks[p].tick as f32),
                                h.generation as f32,
                                h.point.x,
                                h.point.y,
                                h.work,
                                h.incoming,
                                h.detached,
                                h.cells.len() as f32,
                            ]
                        }) {
                            assert!(value.is_finite());
                            print!(" {value}");
                        }
                    }
                }
                if escape {
                    let w = p.load.and_then(|l| l.window);
                    for value in [
                        p.load.map_or(0., |l| l.roof_kn),
                        p.load.map_or(0., |l| l.underside_kn),
                        w.map_or(0., |w| w.transmitted_kn),
                        w.is_some_and(|w| w.steady) as u8 as f32,
                        p.peak_kn,
                        p.peak_steady_kn,
                        p.first_yield.unwrap_or(0) as f32,
                        p.steady_kj,
                        p.impact_kj,
                        p.first_contact.unwrap_or(0) as f32,
                        p.loaded_ticks as f32,
                        w.map_or(0., |w| w.work_kj),
                        gap.map_or(0., |c| c.tonnes),
                        gap.map_or(0., |c| c.edge),
                        gap.map_or(0., |c| c.rear),
                        gap.map_or(0., |c| c.gap()),
                    ] {
                        assert!(value.is_finite());
                        print!(" {value}");
                    }
                }
                if let Some(f) = &g.flow {
                    let obstacle = g.rockfall().unwrap();
                    for value in [
                        f.initial() as f32,
                        f.loose.len() as f32,
                        f.packed.len() as f32,
                        f.strike.unwrap_or(0) as f32,
                        f.arrival.unwrap_or(0) as f32,
                        f.touch.unwrap_or(0) as f32,
                        f.beyond as f32,
                        f.peak as f32,
                        f.above as f32,
                        f.obstructed.unwrap_or(0) as f32,
                        f.blocked_ticks as f32,
                        obstacle.clod as u8 as f32,
                        obstacle.buried,
                        obstacle.clods_cut as f32,
                    ] {
                        assert!(value.is_finite());
                        print!(" {value}");
                    }
                    if second {
                        let cut = shot.excavated.as_deref();
                        let rock = f.summit;
                        assert_eq!(f.accounted_packets(), f.initial_packets());
                        assert!(shot.fracture + shot.kinetic <= shot.work + 0.001);
                        for value in [
                            f.on_rocks as f32,
                            f.fines.len() as f32,
                            f.reformed.len() as f32,
                            f.reopened as f32,
                            cut.map_or(0., |c| c.tick as f32),
                            cut.map_or(0., |c| c.coarse.len() as f32),
                            cut.map_or(0., |c| c.fine.len() as f32),
                            cut.map_or(0., |c| c.detached as f32),
                            rock.map_or(0., |r| r.at.x),
                            rock.map_or(0., |r| r.at.y),
                            rock.map_or(0., |r| r.angle),
                            rock.map_or(0., |r| r.tonnes),
                            g.world.terrain_cannon_hits() as f32,
                        ] {
                            assert!(value.is_finite());
                            print!(" {value}");
                        }
                    }
                }
                println!();
            }
        }
    }
}
