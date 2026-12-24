//! Reproduce matched rockfalls and check the budget at every material update.
use scenario_spacewars::siege::{Collision, Collisions, Floor, Hill, QuarryCut, Siege, Site};
use std::collections::BTreeSet;
fn audit(game: &Siege, tick: u64) {
    let c = game.collisions().unwrap();
    let l = game.landings().unwrap();
    assert_eq!((c.stale, c.refused, l.stale), (0, 0, 0));
    let mut bodies = BTreeSet::new();
    let mut waves = 0;
    if let Some(landing) = l.last.as_ref().filter(|l| l.tick == tick) {
        let r = &landing.impact;
        assert!(!r.refused && r.fracture + r.kinetic <= r.work + 0.01);
        bodies.insert(landing.contact.body);
        waves += 1;
    }
    for hit in c.latest.iter().filter(|hit| hit.tick == tick) {
        let p = hit.contact;
        assert!(p.work > 0. && p.work <= p.lost);
        let mut center_work = p.work * 0.5;
        for face in p.faces {
            assert!(bodies.insert(face.body));
        }
        waves += 2;
        if let Some(pin) = &hit.pinch {
            let other = pin.other;
            assert_eq!(p.faces[0].body, other.faces[0].body);
            assert!(bodies.insert(other.faces[1].body));
            assert!(other.work > 0. && other.work <= other.lost);
            assert!(p.work + other.work <= pin.lost + 0.001);
            assert_eq!(pin.outer.work, 0.5 * other.work);
            center_work += pin.outer.work;
            waves += 2;
        }
        assert_eq!(hit.sides[0].work, center_work);
        assert_eq!(hit.sides[1].work, p.work * 0.5);
        for r in hit.sides.iter().chain(hit.pinch.iter().map(|p| &p.outer)) {
            assert!(!r.refused && r.fracture + r.kinetic <= r.work + 0.01);
        }
    }
    assert!(waves <= Collisions::WAVE_BUDGET);
}

// A fixed number of columns lets the browser compare every contact,
// including a second or third pair from the same solve.
fn contact(hit: Option<&Collision>) -> [f32; 28] {
    let mut fields = [0.; 28];
    if let Some(h) = hit {
        let p = h.contact;
        fields[..6].copy_from_slice(&[
            h.tick as f32,
            p.approach,
            p.rebound,
            p.impulse,
            p.lost,
            p.work,
        ]);
        for (i, dst) in fields[6..].as_chunks_mut::<11>().0.iter_mut().enumerate() {
            let r = &h.sides[i];
            dst.copy_from_slice(&[
                p.faces[i].mass,
                h.entries[i].x,
                h.entries[i].y,
                h.angles[i],
                r.fracture,
                r.kinetic,
                r.coarse as f32,
                r.pulverized as f32,
                r.cracked as f32,
                r.detached_tonnes,
                h.waves[i].failures.len() as f32,
            ]);
        }
    }
    fields
}

fn pinch_info(c: &Collisions) -> [f32; 21] {
    let mut data = [0.; 21];
    data[0] = c.pinches as f32;
    for (i, h) in c.latest.iter().enumerate() {
        let Some(p) = &h.pinch else { continue };
        let q = p.other;
        let r = &p.outer;
        data[1..].copy_from_slice(&[
            (i + 1) as f32,
            p.lost,
            q.approach,
            q.rebound,
            q.impulse,
            q.lost,
            q.work,
            p.entries[0].x,
            p.entries[0].y,
            q.faces[1].mass,
            p.entries[1].x,
            p.entries[1].y,
            p.outer_angle,
            r.fracture,
            r.kinetic,
            r.coarse as f32,
            r.pulverized as f32,
            r.cracked as f32,
            r.detached_tonnes,
            p.outer_wave.failures.len() as f32,
        ]);
    }
    data
}

fn bearings(s: &Siege) -> impl Iterator<Item = f32> + '_ {
    let c = s.creep();
    let latest = c.map_or(&[][..], |c| c.latest.as_slice());
    let totals = c.map_or([0.; 6], |c| {
        [
            c.damage as f32,
            c.opened as f32,
            c.limited as f32,
            c.stale as f32,
            c.refused as f32,
            latest.len() as f32,
        ]
    });
    totals.into_iter().chain(latest.iter().flat_map(|b| {
        [
            b.id.value() as u32 as f32,
            b.cell.x as f32,
            b.cell.y as f32,
            b.local.x,
            b.local.y,
            b.angle,
            b.remaining as f32,
            b.damage as f32,
            b.upper,
            b.lower,
            b.load,
            b.limit,
            b.seconds,
            b.mass,
        ]
    }))
}

fn bending(s: &Siege) -> [f32; 54] {
    let mut data = [0.; 54];
    if let Some(f) = s.flexure() {
        data[..6].copy_from_slice(&[
            f.first.unwrap_or(0) as f32,
            f.opened.unwrap_or(0) as f32,
            f.damage as f32,
            f.stale as f32,
            f.refused as f32,
            f.limited as f32,
        ]);
        if let Some(r) = &f.latest {
            data[6..18].copy_from_slice(&[
                r.tick as f32,
                r.column as f32,
                r.local.x,
                r.local.y,
                r.reactions[0],
                r.reactions[1],
                r.stress,
                r.instant,
                r.limit,
                r.remaining as f32,
                r.damage as f32,
                r.loads.iter().sum(),
            ]);
            data[18..36].copy_from_slice(&r.loads);
            data[36..].copy_from_slice(&r.moments);
        }
    }
    data
}

fn stonework(s: &Siege) -> impl Iterator<Item = f32> + '_ {
    let map = s.flexure().and_then(|f| f.stress_map());
    let (header, cells) = map.map_or(([0.; 6], &[][..]), |m| {
        let [l, r, b] = m.reactions;
        (
            [b.x, b.y, l.x, r.x, m.peak as f32, m.cells.len() as f32],
            m.cells.as_slice(),
        )
    });
    header.into_iter().chain(
        cells
            .iter()
            .flat_map(|c| [c.local.x, c.local.y, c.stress, c.limit, c.axis.x, c.axis.y]),
    )
}

pub fn run(trials: [([Hill; 2], u64); 3], samples: &[u64]) {
    for (i, (pair, pan)) in trials.into_iter().enumerate() {
        let stone = matches!(pair[1], Hill::Keystone(_));
        let flexure = stone || matches!(pair[1], Hill::Flexure(_));
        let creep = flexure || matches!(pair[1], Hill::Creep(_));
        let pinch = creep || matches!(pair[1], Hill::Pinch(_));
        for (side, hill) in pair.into_iter().enumerate() {
            let divide = pair[1] == Hill::Keystone(Floor::Divide);
            let progressive = pair[1] == Hill::Keystone(Floor::Rupture);
            let pass = if divide {
                Some(QuarryCut::DIVIDE[i])
            } else if progressive {
                Some(QuarryCut::RUPTURE[i])
            } else {
                (hill == Hill::Keystone(Floor::Quarry)).then(|| QuarryCut::PAIRS[i].0[side])
            };
            let mut game = Siege::new(7, Site::Shock(hill));
            let cells = game.material_cells();
            let end = if divide {
                QuarryCut::DIVIDE_TICKS
            } else if progressive {
                QuarryCut::RUPTURE_TICKS
            } else if stone {
                480
            } else {
                360
            };
            for tick in 1..=end {
                if let Some(pass) = pass {
                    let (angle, fire) = pass.input(tick);
                    game.aim_tunnel(angle, fire);
                }
                game.step(Default::default(), Hill::input(pan, tick));
                audit(&game, tick);
                if !samples.contains(&tick) {
                    continue;
                }
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.rejected_releases, 0);
                assert_eq!(game.material_cells(), cells);
                let hit = game.impact().unwrap();
                assert!(!hit.refused && hit.fracture + hit.kinetic <= hit.work + 0.01);
                let l = game.landings().unwrap();
                let c = game.collisions().unwrap();
                let totals = [
                    hit.work,
                    hit.detached_tonnes,
                    game.detached_tonnes(),
                    d.loose_cells as f32,
                    game.dust().packets as f32,
                    game.below_floor(),
                    game.shelves().map(|r| r.released_tonnes).sum::<f32>(),
                    game.shelves()
                        .filter_map(|r| r.first_release)
                        .min()
                        .unwrap_or(0) as f32,
                    l.count as f32,
                    l.opened as f32,
                    l.peak,
                    l.work,
                    c.count as f32,
                    c.opened as f32,
                    c.cracked as f32,
                    c.peak,
                    c.work,
                    c.stale as f32,
                    c.refused as f32,
                ];
                let batch = [
                    c.latest.len() as f32,
                    c.simultaneous as f32,
                    c.limited as f32,
                    c.most_pairs as f32,
                ];
                if let Some(pass) = pass {
                    print!("{pass:?}/{pan} {side} {tick}");
                } else {
                    print!("{hill:?}/{pan} {side} {tick}");
                }
                let pairs = (0..Collisions::WAVE_BUDGET / 2).flat_map(|i| contact(c.latest.get(i)));
                for v in totals.into_iter().chain(pairs).chain(batch) {
                    print!(" | {v:.6}");
                }
                if pinch {
                    for v in pinch_info(c) {
                        print!(" | {v:.6}");
                    }
                }
                if creep {
                    if let Some(c) = game.creep() {
                        assert_eq!((c.stale, c.refused, c.limited), (0, 0, 0));
                        for b in &c.latest {
                            assert!(b.load <= b.upper + 0.001 && b.load <= b.lower + 0.001);
                            if b.damage > 0 {
                                assert!(b.load > b.limit && b.seconds > 0.1);
                            }
                        }
                    }
                    for v in bearings(&game) {
                        print!(" | {v:.6}");
                    }
                }
                if flexure {
                    if let Some(f) = game.flexure() {
                        assert_eq!((f.refused, f.limited), (0, 0));
                        if let Some(r) = f.latest {
                            let base = if let Some(map) = f.stress_map() {
                                let mut weight = [0.; 2];
                                for panel in &map.panels {
                                    let net = panel
                                        .reactions
                                        .iter()
                                        .copied()
                                        .fold(panel.weight, |a, b| a + b);
                                    assert!(
                                        net.x.abs() < 0.002
                                            && (net.y - panel.pressure).abs() < 0.002
                                    );
                                    weight[0] += panel.weight.x;
                                    weight[1] += panel.weight.y;
                                    assert!(panel.cells.contains(&panel.peak));
                                }
                                assert!(
                                    (map.reactions.iter().map(|b| b.x).sum::<f32>() + weight[0])
                                        .abs()
                                        < 0.002
                                );
                                let critical = map.cells[map.peak];
                                assert_eq!(
                                    (critical.local, critical.stress.abs()),
                                    (r.local, r.stress)
                                );
                                map.reactions[2].y + weight[1]
                            } else {
                                0.
                            };
                            assert!(
                                (r.loads.iter().sum::<f32>()
                                    - r.reactions.iter().sum::<f32>()
                                    - base)
                                    .abs()
                                    < 0.001
                            );
                            if r.damage > 0 {
                                assert!(r.instant.min(r.stress) > r.limit);
                            }
                        }
                    }
                    for v in bending(&game) {
                        print!(" | {v:.6}");
                    }
                }
                if stone {
                    for v in stonework(&game) {
                        print!(" | {v:.6}");
                    }
                }
                if let Some(t) = game.tunnel_cutter() {
                    t.gun.audit().unwrap();
                    for v in [
                        t.degrees as f32,
                        t.sight.x,
                        t.sight.y,
                        t.gun.charge_kj,
                        t.gun.cuts as f32,
                        t.gun.fracture_kj,
                        t.gun.ejection_kj,
                        t.gun.beam.is_some() as u8 as f32,
                        t.gun.beam.and_then(|b| b.durability).map_or(-1., f32::from),
                    ] {
                        print!(" | {v:.6}");
                    }
                }
                if progressive || divide {
                    let f = game.flexure().unwrap();
                    assert_eq!(f.opened, f.failures.first().map(|b| b.tick));
                    print!(" | {} | {}", f.handoff.unwrap_or(0), f.failures.len());
                    for b in &f.failures {
                        let p = b.stone.local;
                        print!(
                            " | {} | {} | {} | {:.6} | {:.6}",
                            b.tick, p.x, p.y, b.stone.stress, b.stone.limit
                        );
                    }
                }
                if divide {
                    let f = game.flexure().unwrap();
                    let panels = f.stress_map().map_or(&[][..], |m| m.panels.as_slice());
                    print!(
                        " | {} | {} | {}",
                        f.breach.unwrap_or(0),
                        f.panel_count(),
                        panels.len()
                    );
                    for p in panels {
                        print!(" | {} | {} | {}", p.cells.start, p.cells.len(), p.peak);
                        for value in [p.pressure, p.weight.x, p.weight.y]
                            .into_iter()
                            .chain(p.reactions.into_iter().flat_map(|v| [v.x, v.y]))
                        {
                            print!(" | {value:.6}");
                        }
                        print!(" | {} | {}", p.remaining, p.damage);
                    }
                }
                println!(" | {cells} cells");
            }
            assert_eq!(game.world.terrain_cannon_hits(), 1);
        }
    }
}
