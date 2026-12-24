use super::*;
use crate::siege::{FaultTrial, Siege};

fn joint(a: usize, b: usize, cell: CellCoord, up: bool) -> Joint {
    Joint {
        a,
        b,
        key: (cell.x, cell.y, up),
        broken: false,
        k: [2., 4., 1.],
        face: Face {
            at: Vec2::new(cell.x as f32, cell.y as f32),
            normal: if up { Vec2::Y } else { Vec2::X },
            price: 1.,
            energy: 0.,
        },
    }
}

const STEP: wave::Step = wave::Step {
    h: 0.25,
    damping: 0.005,
    dt: 0.004,
    mass: 0.25,
    inertia: 0.25 / 24.,
};

#[test]
fn simultaneous_cracks_spend_work_in_mesh_order_and_keep_the_first_signed_peak() {
    // The bottom link compresses. The top two reach the same breaking
    // load on the same step, with only enough work to break the right one.
    let cells = [(0, 2), (0, 3), (0, 4), (1, 3)].map(|(x, y)| CellCoord::new(x, y));
    let links = [
        joint(0, 1, cells[0], true),
        joint(1, 3, cells[1], false),
        joint(1, 2, cells[1], true),
    ];
    let mut nodes = [Node::default(); 4];
    nodes[0].u.v = Vec2::Y;
    nodes[2].u.v = Vec2::Y;
    nodes[3].u.v = Vec2::X;
    let mut wave = wave::Wave::new(&cells, &nodes, &links);
    let mut burst = Burst {
        work: 1.,
        ..Default::default()
    };
    let mut open = BTreeSet::new();
    wave.transmit(&links, STEP, 1., &mut burst, &mut open);
    assert_eq!(open, BTreeSet::from([links[1].key]));
    assert_eq!(burst.fracture, 1.);
    assert_eq!(burst.breaks.len(), 1);
    assert_eq!(burst.breaks[0].face.normal, Vec2::X);
    assert_eq!(wave.get(3).rate.v, Vec2::ZERO);
    assert!(wave.get(2).rate.v.y < 0.);
    assert_eq!(wave.take_peak(1), -1.);
    assert_eq!(wave.take_peak(1), 0.);
    assert_eq!(wave.take_peak(3), 1.);
    // That same face can push on the next step, without pulling or
    // transmitting shear, and can never consume fracture work twice.
    nodes[3].u.v = Vec2::new(-1., 1.);
    wave.set(3, nodes[3]);
    wave.transmit(&links, STEP, 2., &mut burst, &mut open);
    assert!(wave.get(3).rate.v.x > 0.);
    assert_eq!(wave.get(3).rate.v.y, 0.);
    assert_eq!(wave.take_peak(3), -1.);
    assert_eq!(burst.breaks.len(), 1);
}

#[test]
fn strips_match_scalar_forces_through_holes_and_partial_columns() {
    // Include missing rows, a whole missing strip and different column
    // heights. The offsets put the same mesh across every lane boundary.
    for offset in 0..4 {
        let cells: Vec<_> = (0..6)
            .flat_map(|x| {
                (0..18 - x)
                    .filter(move |&y| (x + y) % 5 != 2 && !(x == 2 && (4..12).contains(&y)))
                    .map(move |y| CellCoord::new(x, y + offset))
            })
            .collect();
        let mut links = Vec::new();
        let mut nodes = Vec::new();
        for (a, &c) in cells.iter().enumerate() {
            let val = |i: usize| ((a * 17 + i * 13) % 41) as f32 * 0.03 - 0.6;
            nodes.push(Node {
                u: Motion {
                    v: Vec2::new(val(0), val(1)),
                    spin: val(2),
                },
                rate: Motion {
                    v: Vec2::new(val(3), val(4)),
                    spin: val(5),
                },
            });
            for (dx, dy) in [(1, 0), (0, 1)] {
                let other = CellCoord::new(c.x + dx, c.y + dy);
                if let Some(b) = cells.iter().position(|&cell| cell == other) {
                    let mut link = joint(a, b, c, dy == 1);
                    link.k[0] += a as f32 * 0.02;
                    link.broken = a % 7 == 0;
                    links.push(link);
                }
            }
        }
        let mut wave = wave::Wave::new(&cells, &nodes, &links);
        let mut burst = Burst::default();
        let mut open = BTreeSet::new();
        for _ in 0..32 {
            wave.drift(STEP.dt);
            wave.transmit(&links, STEP, 0., &mut burst, &mut open);
            let peaks = scalar_step(&mut nodes, &links);
            for (i, expected) in nodes.iter().enumerate() {
                let actual = wave.get(i);
                let bits = |m: Motion| [m.v.x, m.v.y, m.spin].map(f32::to_bits);
                assert_eq!(bits(actual.u), bits(expected.u));
                assert_eq!(bits(actual.rate), bits(expected.rate));
                assert_eq!(wave.take_peak(i).to_bits(), peaks[i].to_bits());
            }
        }
        assert!(burst.breaks.is_empty());
    }
}

// A zero fracture budget leaves the initial cracks unchanged. Accumulate
// both ends of one joint at a time using the original vector projections.
fn scalar_step(nodes: &mut [Node], links: &[Joint]) -> Vec<f32> {
    let mut impulses = vec![Motion::default(); nodes.len()];
    let mut peaks = vec![0.0_f32; nodes.len()];
    let wave::Step {
        h,
        damping,
        dt,
        mass,
        inertia,
    } = STEP;
    for n in nodes.iter_mut() {
        n.u.v += n.rate.v * dt;
        n.u.spin += n.rate.spin * dt;
    }
    for l in links {
        let (a, b) = (l.a, l.b);
        let normal = l.face.normal;
        let modes = |p: Motion, q: Motion| {
            let d = q.v - p.v;
            [
                d.dot(normal),
                d.dot(perp(normal)) - h * (p.spin + q.spin),
                q.spin - p.spin,
            ]
        };
        let u = modes(nodes[a].u, nodes[b].u);
        let [x, y, t] = u;
        let [kx, ky, kt] = l.k;
        let energy = 0.5 * (kx * x.max(0.).powi(2) + ky * y * y + kt * t * t);
        let squeeze = 0.5 * kx * x.min(0.).powi(2);
        let sample = if l.broken || squeeze > energy {
            -squeeze
        } else {
            energy
        };
        for i in [a, b] {
            if sample.abs() > peaks[i].abs() {
                peaks[i] = sample;
            }
        }
        let rate = modes(nodes[a].rate, nodes[b].rate);
        let [axial, shear, bend] = if l.broken {
            if x >= 0. {
                continue;
            }
            [(kx * (x + damping * rate[0]) * dt).min(0.), 0., 0.]
        } else {
            std::array::from_fn(|i| l.k[i] * (u[i] + damping * rate[i]) * dt)
        };
        let f = normal * axial + perp(normal) * shear;
        impulses[a].v += f;
        impulses[b].v -= f;
        impulses[a].spin += h * shear + bend;
        impulses[b].spin += h * shear - bend;
    }
    for (node, d) in nodes.iter_mut().zip(impulses) {
        node.rate.v += d.v / mass;
        node.rate.spin += d.spin / inertia;
    }
    peaks
}

#[test]
fn a_cropped_piece_keeps_only_the_cracks_between_its_own_cells() {
    let id = physics::primary_body(PhysicsId::new(1234));
    let cells = [(8, 6), (8, 7), (9, 7), (9, 6), (10, 6)].map(|(x, y)| CellCoord::new(x, y));
    let cracks = BTreeSet::from([(7, 6, false), (8, 6, true), (9, 7, false), (10, 6, true)]);
    let mut lab = Shatter::default();
    lab.inherit(id, &cells, &cracks);
    assert_eq!(lab.open[&id], BTreeSet::from([(0, 0, true)]));
}

fn before_impact() -> (Siege, Landing) {
    let run = FaultTrial::Drive(52);
    let mut g = run.start(7);
    g.enable_shatter();
    for _ in 0..262 {
        run.step(&mut g);
    }
    assert!(g.landings().unwrap().pending());
    let mut after = g.clone();
    run.step(&mut after);
    let hit = after.landings().unwrap().last.as_ref().unwrap().contact;
    (g, hit)
}

#[test]
fn the_wave_splits_the_actual_block_and_conserves_its_solved_motion() {
    let (mut g, hit) = before_impact();
    let cells = g.material_cells();
    let world = &g.world.physics.world;
    let motion = world.motion(hit.body).unwrap();
    let origin = world.center_of_mass(hit.body).unwrap();
    let inertia = world.dynamic_body_inertia(hit.body).unwrap();
    assert_eq!(g.world.terrain_fragments().count(), 1);
    // Publish the queued impact without integrating another frame of
    // orbital motion or another round of ground and tank contacts.
    crate::terrain::fracture::commit(&mut g.world);
    let b = g.shatter().unwrap().latest.as_ref().unwrap();
    assert_eq!((b.tick, b.breaks.len(), b.pieces.len()), (263, 20, 6));
    assert_eq!(b.frames.len(), 24);
    assert!(
        b.breaks
            .iter()
            .all(|c| c.face.energy >= c.face.price && c.ms > 0.)
    );
    assert!(b.breaks.windows(2).all(|w| w[1].ms >= w[0].ms));
    let price = b.breaks.iter().map(|c| c.face.price).sum::<f32>();
    assert_eq!(price, b.fracture);
    assert_eq!(
        b.work + g.landings().unwrap().last.as_ref().unwrap().impact.work,
        hit.loss
    );
    assert!(b.fracture + b.kinetic <= b.work && b.kinetic > 0.);
    assert_eq!(cells, g.material_cells());
    assert_eq!(g.world.terrain_fragments().count(), 6);
    assert!(g.world.terrain_diagnostics().issues.is_empty());

    // Compare in the solved parent's translating and rotating frame.
    let world = &g.world.physics.world;
    let mut linear = Vec2::ZERO;
    let mut angular = 0.;
    let mut relative = 0.;
    let mut total = 0.;
    let mut combined = 0.;
    for part in g.world.terrain_fragments() {
        let id = part.assembly.body();
        let arm = world.center_of_mass(id).unwrap() - origin;
        let mass = world.body_mass(id).unwrap();
        let moment = world.dynamic_body_inertia(id).unwrap();
        let after = world.motion(id).unwrap();
        let v =
            after.linear_velocity - motion.linear_velocity - perp(arm) * motion.angular_velocity;
        let spin = after.angular_velocity - motion.angular_velocity;
        total += mass;
        combined += moment + mass * arm.length_squared();
        linear += v * mass;
        angular += perp(arm).dot(v) * mass + moment * spin;
        relative += 0.5 * (mass * v.length_squared() + moment * spin * spin);
    }
    assert!((total - hit.mass).abs() < 1e-4);
    assert!(
        (combined - inertia).abs() < 0.005,
        "{combined} vs {inertia}"
    );
    assert!(linear.length_squared() < 1e-5, "{linear:?}");
    assert!(angular.abs() < 0.005, "{angular}");
    assert!(
        (relative - b.kinetic).abs() < 0.005,
        "{relative} vs {}",
        b.kinetic
    );
}

#[test]
fn stale_or_unfunded_partitions_leave_no_partial_break() {
    let (mut g, hit) = before_impact();
    let cells = g.material_cells();
    let first = g.world.terrain.next_fragment;
    let mut lab = Shatter::default();
    lab.strike(
        &mut g.world,
        Landing {
            revision: hit.revision + 1,
            ..hit
        },
    );
    assert_eq!(lab.stale, 1);
    g.world.terrain.next_fragment = u64::MAX;
    lab.strike(&mut g.world, hit);
    assert_eq!(lab.refused, 1);
    assert_eq!(lab.count, 0);
    assert_eq!(g.material_cells(), cells);
    assert!(lab.open.is_empty());
    assert_eq!(g.world.terrain_fragments().count(), 1);
    g.world.terrain.next_fragment = first;
    lab.strike(&mut g.world, hit);
    assert_eq!(lab.splits, 1);
    assert_eq!(g.material_cells(), cells);
}

#[test]
fn a_soft_landing_leaves_the_entire_block_together() {
    let run = FaultTrial::Cannon(32);
    let mut g = run.start(7);
    g.enable_shatter();
    for _ in 0..157 {
        run.step(&mut g);
    }
    let s = g.shatter().unwrap();
    let b = s.latest.as_ref().unwrap();
    assert!(b.work > 0. && b.frames.iter().any(|f| !f.is_empty()));
    assert_eq!(b.pieces, [49.25]);
    assert_eq!((s.breaks, s.splits, s.refused, s.stale), (0, 0, 0, 0));
    assert_eq!(s.kinetic, 0.);
    assert_eq!(g.landings().unwrap().opened, 2);
}

#[test]
fn a_new_impact_can_split_a_survivor() {
    let run = FaultTrial::Drive(53);
    let mut g = run.start(7);
    g.enable_shatter();
    for _ in 0..270 {
        run.step(&mut g);
    }
    let s = g.shatter().unwrap();
    let big = s.strongest.as_ref().unwrap();
    let next = s.latest.as_ref().unwrap();
    assert_eq!(s.splits, 2);
    assert_eq!(big.tick, 258);
    assert_eq!(big.pieces, [39., 9.5]);
    assert_eq!(next.tick, 270);
    assert_eq!(next.mass, 39.);
    assert!(next.pieces.len() > 1);
    assert_eq!((s.stale, s.refused), (0, 0));
}

#[test]
fn run_steps_matches_step_by_step_transmit_bit_for_bit() {
    // Exercise holes, partial columns, an interior contact cell, intact
    // uniform faces, open faces, and mid-block cracks that force fallback.
    for entry_idx in [0usize, 17, 52] {
        let cells: Vec<_> = (0..12)
            .flat_map(|x| {
                (0..14)
                    .filter(move |&y| !(x == 5 && (4..8).contains(&y)))
                    .map(move |y| CellCoord::new(x, y))
            })
            .collect();
        let entry = entry_idx.min(cells.len() - 1);
        let mut links = Vec::new();
        let mut nodes = Vec::new();
        for (a, &c) in cells.iter().enumerate() {
            let val = |i: usize| ((a * 19 + i * 7) % 37) as f32 * 0.02 - 0.35;
            nodes.push(Node {
                u: Motion {
                    v: Vec2::new(val(0), val(1)),
                    spin: val(2),
                },
                rate: Motion {
                    v: Vec2::new(val(3), val(4)),
                    spin: val(5),
                },
            });
            for (dx, dy) in [(1, 0), (0, 1)] {
                let other = CellCoord::new(c.x + dx, c.y + dy);
                if let Some(b) = cells.iter().position(|&cell| cell == other) {
                    let mut link = joint(a, b, c, dy == 1);
                    if a == entry && dy == 0 {
                        link.face.price = 0.25;
                    } else {
                        link.face.price = 100.0;
                    }
                    links.push(link);
                }
            }
        }
        let contact = wave::ContactProjection {
            entry,
            normal: Vec2::new(0.6, -0.8),
            arm: 0.12,
            local_mass: 0.2,
            mass: STEP.mass,
            inertia: STEP.inertia,
        };
        let mut wf = wave::Wave::new(&cells, &nodes, &links);
        let mut seq = wave::Wave::new(&cells, &nodes, &links);
        wf.drift(STEP.dt);
        seq.drift(STEP.dt);
        let mut burst_wf = Burst {
            work: 5.0,
            ..Default::default()
        };
        let mut burst_seq = burst_wf.clone();
        let mut open_wf = BTreeSet::new();
        let mut open_seq = BTreeSet::new();

        const TOTAL: usize = 32;
        wf.run_steps(
            &links,
            STEP,
            contact,
            1,
            TOTAL,
            TOTAL,
            &mut burst_wf,
            &mut open_wf,
        );
        for s in 1..=TOTAL {
            let mut n = seq.get(entry);
            let pen = n.u.v.dot(contact.normal) + contact.arm * n.u.spin;
            if pen > 0. {
                let corr = contact.local_mass * pen;
                n.u.v -= contact.normal * (corr / contact.mass);
                n.u.spin -= contact.arm * corr / contact.inertia;
                let app = contact.local_mass
                    * (n.rate.v.dot(contact.normal) + contact.arm * n.rate.spin).max(0.);
                n.rate.v -= contact.normal * (app / contact.mass);
                n.rate.spin -= contact.arm * app / contact.inertia;
            }
            seq.set(entry, n);
            seq.transmit(
                &links,
                STEP,
                s as f32 * STEP.dt * 1000.,
                &mut burst_seq,
                &mut open_seq,
            );
            if s < TOTAL {
                seq.drift(STEP.dt);
            }
        }

        assert_eq!(open_wf, open_seq);
        assert_eq!(burst_wf.fracture.to_bits(), burst_seq.fracture.to_bits());
        assert_eq!(burst_wf.breaks.len(), burst_seq.breaks.len());
        for (a, b) in burst_wf.breaks.iter().zip(&burst_seq.breaks) {
            assert_eq!(a.ms.to_bits(), b.ms.to_bits());
            assert_eq!(a.face.energy.to_bits(), b.face.energy.to_bits());
        }
        let bits = |m: Motion| [m.v.x, m.v.y, m.spin].map(f32::to_bits);
        for i in 0..cells.len() {
            let a = wf.get(i);
            let b = seq.get(i);
            assert_eq!(bits(a.u), bits(b.u), "u mismatch at cell {i}");
            assert_eq!(bits(a.rate), bits(b.rate), "rate mismatch at cell {i}");
            assert_eq!(wf.take_peak(i).to_bits(), seq.take_peak(i).to_bits());
        }
    }
}

#[test]
fn parallel_wave_matches_sequential_bit_for_bit_including_fractures() {
    // 18x20 slab with holes (> 64 strips) and fractures crossing the split seam.
    let cells: Vec<_> = (0..18)
        .flat_map(|x| {
            (0..20)
                .filter(move |&y| !((x == 5 || x == 12) && (7..11).contains(&y)))
                .map(move |y| CellCoord::new(x, y))
        })
        .collect();
    let index: BTreeMap<_, _> = cells
        .iter()
        .enumerate()
        .map(|(i, &c)| ((c.x, c.y), i))
        .collect();
    let mut links = Vec::new();
    let mut nodes = Vec::new();
    for (a, &c) in cells.iter().enumerate() {
        let val = |k: usize| ((a * 13 + k * 19) % 37) as f32 * 0.025 - 0.45;
        nodes.push(Node {
            u: Motion {
                v: Vec2::new(val(0), val(1)),
                spin: val(2),
            },
            rate: Motion {
                v: Vec2::new(val(3), val(4)),
                spin: val(5),
            },
        });
        for (dx, dy, up) in [(1, 0, false), (0, 1, true)] {
            if let Some(&b) = index.get(&(c.x + dx, c.y + dy)) {
                let mut j = joint(a, b, c, up);
                j.face.price = 0.05 + ((a + b) % 7) as f32 * 0.04;
                links.push(j);
            }
        }
    }
    let contact = wave::ContactProjection {
        entry: index[&(9, 0)],
        normal: Vec2::Y,
        arm: 0.12,
        local_mass: 0.2,
        mass: STEP.mass,
        inertia: STEP.inertia,
    };
    let run_with = |seq_only: bool| {
        let mut w = wave::Wave::new(&cells, &nodes, &links);
        let mut burst = Burst {
            work: 2.5,
            ..Default::default()
        };
        let mut open = BTreeSet::new();
        w.drift(STEP.dt);
        for frame in 0..4 {
            let first = frame * 16 + 1;
            if seq_only {
                for s in 0..16 {
                    let cur = first + s;
                    let mut n = w.get(contact.entry);
                    let pen = n.u.v.dot(contact.normal) + contact.arm * n.u.spin;
                    if pen > 0. {
                        let corr = contact.local_mass * pen;
                        n.u.v -= contact.normal * (corr / contact.mass);
                        n.u.spin -= contact.arm * corr / contact.inertia;
                        let app = contact.local_mass
                            * (n.rate.v.dot(contact.normal) + contact.arm * n.rate.spin).max(0.);
                        n.rate.v -= contact.normal * (app / contact.mass);
                        n.rate.spin -= contact.arm * app / contact.inertia;
                    }
                    w.set(contact.entry, n);
                    w.transmit(
                        &links,
                        STEP,
                        cur as f32 * STEP.dt * 1000.,
                        &mut burst,
                        &mut open,
                    );
                    if cur < 64 {
                        w.drift(STEP.dt);
                    }
                }
            } else {
                w.run_steps(&links, STEP, contact, first, 16, 64, &mut burst, &mut open);
            }
        }
        let peaks: Vec<u32> = (0..cells.len()).map(|i| w.take_peak(i).to_bits()).collect();
        let states: Vec<[u32; 6]> = (0..cells.len())
            .map(|i| {
                let n = w.get(i);
                [
                    n.u.v.x,
                    n.u.v.y,
                    n.u.spin,
                    n.rate.v.x,
                    n.rate.v.y,
                    n.rate.spin,
                ]
                .map(f32::to_bits)
            })
            .collect();
        let breaks: Vec<(u32, u32)> = burst
            .breaks
            .iter()
            .map(|b| (b.ms.to_bits(), b.face.energy.to_bits()))
            .collect();
        (open, burst.fracture.to_bits(), breaks, peaks, states)
    };
    let par = run_with(false);
    let seq = run_with(true);
    assert!(!par.2.is_empty(), "test should trigger real fractures");
    assert_eq!(par, seq);
}

#[test]
fn parallel_wave_propagates_helper_and_caller_panics_without_hanging() {
    if !engine_core::parallel::enabled() {
        return;
    }
    let cells: Vec<_> = (0..18)
        .flat_map(|x| (0..20).map(move |y| CellCoord::new(x, y)))
        .collect();
    let index: BTreeMap<_, _> = cells
        .iter()
        .enumerate()
        .map(|(i, &c)| ((c.x, c.y), i))
        .collect();
    let mut links = Vec::new();
    let mut nodes = Vec::new();
    for (a, &c) in cells.iter().enumerate() {
        nodes.push(Node {
            u: Motion {
                v: Vec2::new(0.01, -0.02),
                spin: 0.0,
            },
            rate: Motion {
                v: Vec2::new(0.1, 0.2),
                spin: 0.0,
            },
        });
        for (dx, dy, up) in [(1, 0, false), (0, 1, true)] {
            if let Some(&b) = index.get(&(c.x + dx, c.y + dy)) {
                let mut j = joint(a, b, c, up);
                j.face.price = 100.0;
                links.push(j);
            }
        }
    }
    let contact = wave::ContactProjection {
        entry: index[&(9, 0)],
        normal: Vec2::Y,
        arm: 0.0,
        local_mass: STEP.mass,
        mass: STEP.mass,
        inertia: STEP.inertia,
    };
    let links = std::sync::Arc::new(links);
    for mode in [1u8, 2u8] {
        let cells_c = cells.clone();
        let nodes_c = nodes.clone();
        let links_c = std::sync::Arc::clone(&links);
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let mut panicked = false;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
            while std::time::Instant::now() < deadline {
                wave::TEST_INJECT_WAVE_PANIC.with(|c| c.set(mode));
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut w = wave::Wave::new(&cells_c, &nodes_c, &links_c);
                    let mut burst = Burst {
                        work: 1.0,
                        ..Default::default()
                    };
                    let mut open = BTreeSet::new();
                    w.run_steps(&links_c, STEP, contact, 1, 4, 4, &mut burst, &mut open);
                }));
                wave::TEST_INJECT_WAVE_PANIC.with(|c| c.set(0));
                if res.is_err() {
                    panicked = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let _ = tx.send(panicked);
        });
        let panicked = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("shatter wave panic must not hang caller or helper");
        handle.join().unwrap();
        assert!(panicked, "expected injected panic mode {mode} to propagate");
    }
    // Verify the shared helper remains healthy for normal runs afterward.
    let mut w = wave::Wave::new(&cells, &nodes, &links);
    let mut burst = Burst {
        work: 1.0,
        ..Default::default()
    };
    let mut open = BTreeSet::new();
    w.run_steps(&links, STEP, contact, 1, 4, 4, &mut burst, &mut open);
    assert!(w.get(0).rate.v.x.is_finite());
}

#[test]
fn run_all_frames_preserves_frame_count_and_bits_under_helper_contention() {
    let field = Terrain::generate(
        20,
        20,
        0.5,
        vec![engine_terrain::Material {
            id: MaterialId(1),
            hardness: 100,
        }],
        |_| MaterialId(1),
    )
    .unwrap();
    let cells: Vec<_> = (0..18)
        .flat_map(|x| (0..20).map(move |y| CellCoord::new(x, y)))
        .collect();
    let index: BTreeMap<_, _> = cells
        .iter()
        .enumerate()
        .map(|(i, &c)| ((c.x, c.y), i))
        .collect();
    let mut links = Vec::new();
    let mut nodes = Vec::new();
    for (a, &c) in cells.iter().enumerate() {
        let vx = if c.x == 10 && c.y <= 3 { 25.0 } else { 0.05 };
        nodes.push(Node {
            u: Motion {
                v: Vec2::new(0.002 * c.x as f32, -0.001 * c.y as f32),
                spin: 0.0,
            },
            rate: Motion {
                v: Vec2::new(vx, 0.0),
                spin: 0.0,
            },
        });
        for (dx, dy, up) in [(1, 0, false), (0, 1, true)] {
            if let Some(&b) = index.get(&(c.x + dx, c.y + dy)) {
                let mut j = joint(a, b, c, up);
                j.face.price = if c.x == 9 && c.y <= 3 && !up {
                    0.02
                } else {
                    100.0
                };
                links.push(j);
            }
        }
    }
    let contact = wave::ContactProjection {
        entry: index[&(9, 0)],
        normal: Vec2::Y,
        arm: 0.0,
        local_mass: STEP.mass,
        mass: STEP.mass,
        inertia: STEP.inertia,
    };

    let run_once = move || {
        let mut w = wave::Wave::new(&cells, &nodes, &links);
        let mut burst = Burst {
            work: 50.0,
            ..Default::default()
        };
        let mut open = BTreeSet::new();
        w.drift(STEP.dt);
        w.run_all_frames(
            &cells, &field, &links, STEP, contact, 16, 4, 64, &mut burst, &mut open,
        );
        let frames: Vec<Vec<(u32, u32, u32)>> = burst
            .frames
            .iter()
            .map(|f| {
                f.iter()
                    .map(|(p, l)| (p.x.to_bits(), p.y.to_bits(), l.to_bits()))
                    .collect()
            })
            .collect();
        let breaks: Vec<(u32, u32)> = burst
            .breaks
            .iter()
            .map(|b| (b.ms.to_bits(), b.face.energy.to_bits()))
            .collect();
        (open, burst.fracture.to_bits(), breaks, frames)
    };

    struct ResetFallback;
    impl Drop for ResetFallback {
        fn drop(&mut self) {
            wave::TEST_FORCE_FALLBACK_AFTER_STEP.with(|c| c.set(usize::MAX));
        }
    }
    let _reset = ResetFallback;

    let uncontended = run_once();
    assert_eq!(uncontended.3.len(), 4);
    assert!(
        !uncontended.2.is_empty(),
        "test should fracture mid-interval"
    );
    let break_step = (f32::from_bits(uncontended.2[0].0) / (STEP.dt * 1000.0) + 0.5) as usize;
    assert!(
        break_step > 1 && !break_step.is_multiple_of(16),
        "expected mid-interval break step, got {break_step}"
    );

    // Deterministic check: force `try_join` to hand off to `run_frames_seq`
    // before the fracture (`1`, `break_step - 1`), immediately after resolving
    // the fracture inside `try_join` (`break_step`), one parallel step after
    // (`break_step + 1`), and at `0` (full sequential).
    for cutoff in [0usize, 1, break_step - 1, break_step, break_step + 1] {
        wave::TEST_FORCE_FALLBACK_AFTER_STEP.with(|c| c.set(cutoff));
        if cutoff >= break_step && engine_core::parallel::enabled() {
            // Retry briefly if a sibling test momentarily holds the shared worker
            // so we prove the parallel join actually acquired the worker and
            // resolved a fracture before the forced handoff.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
            let mut proved_parallel_break = false;
            while std::time::Instant::now() < deadline {
                wave::TEST_PARALLEL_JOIN_RUNS.with(|c| c.set(0));
                wave::TEST_PARALLEL_BREAKS_RESOLVED.with(|c| c.set(0));
                let result = run_once();
                assert_eq!(result, uncontended, "cutoff={cutoff}");
                let joined = wave::TEST_PARALLEL_JOIN_RUNS.with(|c| c.get());
                let breaks = wave::TEST_PARALLEL_BREAKS_RESOLVED.with(|c| c.get());
                if joined > 0 && breaks > 0 {
                    proved_parallel_break = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert!(
                proved_parallel_break,
                "expected try_join to acquire helper and resolve a fracture before handoff at cutoff={cutoff}"
            );
        } else {
            let result = run_once();
            assert_eq!(result, uncontended, "cutoff={cutoff}");
        }
    }

    wave::TEST_FORCE_FALLBACK_AFTER_STEP.with(|c| c.set(usize::MAX));

    // Also exercise live helper-pool contention across `try_join`.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_c = std::sync::Arc::clone(&stop);
    let contender = std::thread::spawn(move || {
        while !stop_c.load(std::sync::atomic::Ordering::Relaxed) {
            engine_core::parallel::join(
                || std::thread::sleep(std::time::Duration::from_millis(2)),
                || std::thread::sleep(std::time::Duration::from_millis(2)),
            );
        }
    });
    for _ in 0..8 {
        let contended = run_once();
        assert_eq!(contended, uncontended);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    contender.join().unwrap();
}

#[test]
fn parallel_wave_matches_sequential_when_fracture_budget_exhausts_mid_burst() {
    let field = Terrain::generate(
        20,
        20,
        0.5,
        vec![engine_terrain::Material {
            id: MaterialId(1),
            hardness: 100,
        }],
        |_| MaterialId(1),
    )
    .unwrap();
    let cells: Vec<_> = (0..18)
        .flat_map(|x| (0..20).map(move |y| CellCoord::new(x, y)))
        .collect();
    let index: BTreeMap<_, _> = cells
        .iter()
        .enumerate()
        .map(|(i, &c)| ((c.x, c.y), i))
        .collect();
    let mut links = Vec::new();
    let mut nodes = Vec::new();
    for (a, &c) in cells.iter().enumerate() {
        let vx = if c.x == 10 && c.y <= 6 { 30.0 } else { 0.05 };
        nodes.push(Node {
            u: Motion {
                v: Vec2::new(0.002 * c.x as f32, -0.001 * c.y as f32),
                spin: 0.0,
            },
            rate: Motion {
                v: Vec2::new(vx, 0.0),
                spin: 0.0,
            },
        });
        for (dx, dy, up) in [(1, 0, false), (0, 1, true)] {
            if let Some(&b) = index.get(&(c.x + dx, c.y + dy)) {
                let mut j = joint(a, b, c, up);
                j.face.price = if c.x == 9 && c.y <= 6 && !up {
                    0.02
                } else {
                    0.5
                };
                links.push(j);
            }
        }
    }
    let contact = wave::ContactProjection {
        entry: index[&(9, 0)],
        normal: Vec2::Y,
        arm: 0.0,
        local_mass: STEP.mass,
        mass: STEP.mass,
        inertia: STEP.inertia,
    };

    let run_once = move || {
        let mut w = wave::Wave::new(&cells, &nodes, &links);
        // Budget enough for ~2 low-price cracks, then exhausts mid-burst so
        // `can_break` transitions from `true` to `false` inside `try_join`.
        let mut burst = Burst {
            work: 0.05,
            ..Default::default()
        };
        let mut open = BTreeSet::new();
        w.drift(STEP.dt);
        w.run_all_frames(
            &cells, &field, &links, STEP, contact, 16, 4, 64, &mut burst, &mut open,
        );
        let final_nodes: Vec<(u32, u32, u32, u32, u32, u32)> = (0..cells.len())
            .map(|i| {
                let n = w.get(i);
                (
                    n.u.v.x.to_bits(),
                    n.u.v.y.to_bits(),
                    n.u.spin.to_bits(),
                    n.rate.v.x.to_bits(),
                    n.rate.v.y.to_bits(),
                    n.rate.spin.to_bits(),
                )
            })
            .collect();
        let frames: Vec<Vec<(u32, u32, u32)>> = burst
            .frames
            .iter()
            .map(|f| {
                f.iter()
                    .map(|(p, l)| (p.x.to_bits(), p.y.to_bits(), l.to_bits()))
                    .collect()
            })
            .collect();
        let breaks: Vec<(u32, u32)> = burst
            .breaks
            .iter()
            .map(|b| (b.ms.to_bits(), b.face.energy.to_bits()))
            .collect();
        (open, burst.fracture.to_bits(), breaks, frames, final_nodes)
    };

    let par = run_once();
    assert_eq!(par.2.len(), 2, "expected 2 breaks before budget exhaustion");
    let seq = std::thread::spawn(move || {
        engine_core::parallel::disable_on_current_thread();
        run_once()
    })
    .join()
    .unwrap();
    assert_eq!(par, seq);
}
