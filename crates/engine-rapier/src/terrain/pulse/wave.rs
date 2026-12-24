use super::*;
use crate::terrain::{GrainRotation, TerrainFragment};

/// An opt-in longer solve for a layered field. The weak layer has the
/// same mass and stiffness as the rock, but opens more readily in tension.
#[derive(Clone, Debug)]
pub struct Wave {
    pub(super) bed: MaterialId,
    pub interval_ms: f32,
    pub entry: CellCoord,
    pub frames: Vec<Vec<Sample>>,
    pub failures: Vec<CellCoord>,
}

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub cell: CellCoord,
    /// Largest local spring energy proxy in the interval, positive
    /// for opening and negative for compression. Never add these up.
    pub signed_work: f32,
    pub(super) velocity: Vec2,
}

impl Wave {
    pub fn new(bed: MaterialId) -> Self {
        Self {
            bed,
            interval_ms: 0.,
            entry: CellCoord::new(0, 0),
            frames: vec![],
            failures: vec![],
        }
    }

    pub fn solve(
        &mut self,
        field: &Terrain,
        entry: CellCoord,
        normal: Vec2,
        work: f32,
        fine_room: Option<usize>,
        lifts: &mut [dust::Lift],
    ) -> Response {
        self.begin(field, entry);
        run::<LONG_SIDE, true>(
            field,
            Source {
                entry,
                normal,
                work,
            },
            None,
            fine_room,
            lifts,
            |_, _| {},
            Some(self),
        )
    }

    /// One displacement field, history and damage decision for two
    /// simultaneous entries on the same moving block. Keep at least 25
    /// cells from each entry to the edge of the integration window.
    pub fn solve_opposed(
        &mut self,
        field: &Terrain,
        pair: [Source; 2],
        fine_room: Option<usize>,
    ) -> Option<Response> {
        let [a, b] = pair;
        self.begin(field, a.entry);
        if !(a.work + b.work).is_finite()
            || pair.iter().any(|s| {
                !s.work.is_finite()
                    || s.work <= 0.
                    || !s.normal.length_squared().is_finite()
                    || s.normal.length_squared() <= 0.
                    || field
                        .cell(s.entry)
                        .is_none_or(|c| c.material == MaterialId::VOID)
            })
            || a.entry.x.abs_diff(b.entry.x) > 10
            || a.entry.y.abs_diff(b.entry.y) > 10
        {
            return None;
        }
        Some(run::<LONG_SIDE, true>(
            field,
            a,
            Some(b),
            fine_room,
            &mut [],
            |_, _| {},
            Some(self),
        ))
    }

    fn begin(&mut self, field: &Terrain, entry: CellCoord) {
        self.frames.clear();
        self.failures.clear();
        self.entry = entry;
        self.interval_ms = 1000. * field.cell_size() * (INTERVAL as f32 * COURANT)
            / (ROCK.stiffness / ROCK.density).sqrt();
    }

    /// Project simultaneous cell velocities onto the translation and
    /// spin of each newly free island. Keep the strongest coherent sample
    /// per island. Scale the set together, since those times can differ.
    pub fn carry<'a>(
        &self,
        world: &mut PhysicsWorld,
        pose: BodyMotion,
        field: &Terrain,
        pieces: impl Iterator<Item = &'a TerrainFragment>,
        remaining: f32,
    ) -> f32 {
        let rotation = GrainRotation::Wide;
        let cell_mass = field.cell_size().powi(2);
        let mut total = 0.;
        let mut changes = vec![];
        for f in pieces {
            let body = f.assembly.body();
            let mass = world.body_mass(body).unwrap();
            let inertia = world.dynamic_body_inertia(body).unwrap();
            if mass <= 0. || inertia <= 0. {
                continue;
            }
            let motion = world.motion(body).unwrap();
            let local = |p: Vec2| rotation.rotate(p - pose.position, -pose.angle);
            let origin = local(motion.position);
            let center = local(world.center_of_mass(body).unwrap());
            let mut best = (0., Vec2::ZERO, 0.);
            for frame in &self.frames {
                let mut momentum = Vec2::ZERO;
                let mut angular = 0.;
                for s in frame {
                    let pos = field.cell_center(s.cell);
                    if let Some(at) = f.terrain.local_to_cell(pos - origin)
                        && f.terrain
                            .cell(at)
                            .is_some_and(|c| c.material != MaterialId::VOID)
                    {
                        let impulse = s.velocity * cell_mass;
                        let arm = pos - center;
                        momentum += impulse;
                        angular += arm.x * impulse.y - arm.y * impulse.x;
                    }
                }
                let v = momentum / mass;
                let spin = angular / inertia;
                let energy = 0.5 * (v.dot(momentum) + spin * angular);
                if energy > best.0 {
                    best = (energy, v, spin);
                }
            }
            total += best.0;
            changes.push((body, motion, rotation.rotate(best.1, pose.angle), best.2));
        }
        if total <= 0. {
            return 0.;
        }
        // Only the energy left after a reference cycle can go into bulk motion.
        let scale = (remaining.max(0.) * (1. - ROCK.damping) / total)
            .min(1.)
            .sqrt();
        for (body, motion, v, spin) in changes {
            assert!(world.set_velocity(
                body,
                motion.linear_velocity + v * scale,
                motion.angular_velocity + spin * scale,
                true
            ));
        }
        total * scale * scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_terrain::Material;

    fn slab(width: u32) -> Terrain {
        Terrain::generate(
            width + 2,
            5,
            0.5,
            vec![Material {
                id: MaterialId(1),
                hardness: HARDNESS,
            }],
            |c| {
                if (1..=width as i32).contains(&c.x) && (1..=3).contains(&c.y) {
                    MaterialId(1)
                } else {
                    MaterialId::VOID
                }
            },
        )
        .unwrap()
    }

    #[test]
    fn two_individually_elastic_blows_can_split_the_middle_of_a_slab_once() {
        let field = slab(2);
        let mut wave = Wave::new(MaterialId(3));
        let a = Source {
            entry: CellCoord::new(1, 2),
            normal: -Vec2::X,
            work: 4.,
        };
        let b = Source {
            entry: CellCoord::new(2, 2),
            normal: Vec2::X,
            work: 4.,
        };
        for s in [a, b] {
            let one = wave.solve(&field, s.entry, s.normal, s.work, None, &mut []);
            assert!(one.edits.is_empty());
        }
        for pair in [[a, b], [b, a]] {
            let result = wave.solve_opposed(&field, pair, None).unwrap();
            let cells: Vec<_> = result.kicks.iter().map(|k| k.cell).collect();
            assert_eq!(cells, [a.entry, b.entry]);
            assert_eq!(wave.frames.len(), 24);
            let (plan, _) = result.prepare(&field);
            assert_eq!((plan.fragment_count(), plan.grain_count()), (1, 2));
            let kinetic: f32 = result
                .kicks
                .iter()
                .map(|k| 0.125 * k.velocity.length_squared())
                .sum();
            assert!(result.fracture + kinetic <= a.work + b.work);
        }
    }

    #[test]
    fn distant_or_invalid_entries_cannot_leave_an_old_trace() {
        let field = slab(12);
        let mut wave = Wave::new(MaterialId(3));
        let a = Source {
            entry: CellCoord::new(1, 2),
            normal: -Vec2::X,
            work: 40.,
        };
        let b = Source {
            entry: CellCoord::new(12, 2),
            normal: Vec2::X,
            work: 40.,
        };
        wave.solve(&field, a.entry, a.normal, a.work, None, &mut []);
        assert!(!wave.frames.is_empty());
        assert!(wave.solve_opposed(&field, [a, b], None).is_none());
        assert!(wave.frames.is_empty());
        assert!(
            wave.solve_opposed(
                &field,
                [
                    a,
                    Source {
                        work: f32::NAN,
                        ..a
                    }
                ],
                None
            )
            .is_none()
        );
    }

    #[test]
    fn advancing_by_rows_matches_a_horizontal_strip() {
        // Horizontal bonds all share one row. Turning the same strip
        // upright exercises both boundaries of the advancing front.
        let strip = |vertical: bool, start, other: Option<i32>| {
            let at = |i| {
                if vertical {
                    CellCoord::new(0, i)
                } else {
                    CellCoord::new(i, 0)
                }
            };
            let axis = if vertical { Vec2::Y } else { Vec2::X };
            let field = Terrain::generate(
                if vertical { 1 } else { 61 },
                if vertical { 61 } else { 1 },
                0.5,
                vec![Material {
                    id: MaterialId(1),
                    hardness: HARDNESS,
                }],
                |_| MaterialId(1),
            )
            .unwrap();
            let mut wave = Wave::new(MaterialId(1));
            let result = if let Some(end) = other {
                wave.solve_opposed(
                    &field,
                    [
                        Source {
                            entry: at(start),
                            normal: -axis,
                            work: 12.,
                        },
                        Source {
                            entry: at(end),
                            normal: axis,
                            work: 8.,
                        },
                    ],
                    None,
                )
                .unwrap()
            } else {
                wave.solve(&field, at(start), -axis, 20., None, &mut [])
            };
            assert_eq!(wave.frames.len(), LONG_STEPS / INTERVAL);
            let frames = wave
                .frames
                .iter()
                .map(|frame| {
                    frame
                        .iter()
                        .map(|s| {
                            (
                                s.cell.x + s.cell.y,
                                s.signed_work.to_bits(),
                                s.velocity.dot(axis).to_bits(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            (frames, result.fracture.to_bits(), result.kicks.len())
        };
        for (start, other) in [
            (0, None),
            (60, None),
            (30, None),
            (21, Some(30)),
            (37, Some(27)),
        ] {
            assert_eq!(strip(true, start, other), strip(false, start, other));
        }
    }

    #[test]
    fn extended_wave_parallel_matches_single_threaded_bit_for_bit() {
        let field = Terrain::generate(
            64,
            64,
            0.5,
            vec![
                Material {
                    id: MaterialId(1),
                    hardness: HARDNESS,
                },
                Material {
                    id: MaterialId(2),
                    hardness: HARDNESS,
                },
            ],
            |c| {
                if (2..=61).contains(&c.x) && (2..=48).contains(&c.y) {
                    if c.y == 24 {
                        MaterialId(2)
                    } else {
                        MaterialId(1)
                    }
                } else {
                    MaterialId::VOID
                }
            },
        )
        .unwrap();
        let entry = CellCoord::new(32, 48);
        let run_once = move || {
            let mut wave = Wave::new(MaterialId(2));
            let res = wave.solve(&field, entry, -Vec2::Y, 180., Some(64), &mut []);
            let frames: Vec<Vec<(i32, i32, u32, u32, u32)>> = wave
                .frames
                .iter()
                .map(|f| {
                    f.iter()
                        .map(|s| {
                            (
                                s.cell.x,
                                s.cell.y,
                                s.signed_work.to_bits(),
                                s.velocity.x.to_bits(),
                                s.velocity.y.to_bits(),
                            )
                        })
                        .collect()
                })
                .collect();
            let kicks: Vec<(i32, i32, u32, u32, bool)> = res
                .kicks
                .iter()
                .map(|k| {
                    (
                        k.cell.x,
                        k.cell.y,
                        k.velocity.x.to_bits(),
                        k.velocity.y.to_bits(),
                        k.fine,
                    )
                })
                .collect();
            (frames, wave.failures, res.fracture.to_bits(), kicks)
        };
        let par = run_once();
        let seq = std::thread::spawn(move || {
            engine_core::parallel::disable_on_current_thread();
            run_once()
        })
        .join()
        .unwrap();
        assert_eq!(par, seq);
    }

    #[test]
    fn extended_wave_propagates_helper_and_caller_panics_without_hanging() {
        if !engine_core::parallel::enabled() {
            return;
        }
        let make_field = || {
            Terrain::generate(
                64,
                64,
                0.5,
                vec![Material {
                    id: MaterialId(1),
                    hardness: HARDNESS,
                }],
                |c| {
                    if (2..=61).contains(&c.x) && (2..=58).contains(&c.y) {
                        MaterialId(1)
                    } else {
                        MaterialId::VOID
                    }
                },
            )
            .unwrap()
        };
        for mode in [1u8, 2u8] {
            let field = make_field();
            let (tx, rx) = std::sync::mpsc::channel();
            let handle = std::thread::spawn(move || {
                // Retry briefly if a sibling test occupies the shared helper.
                let mut panicked = false;
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
                while std::time::Instant::now() < deadline {
                    TEST_INJECT_PULSE_PANIC.with(|c| c.set(mode));
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let mut wave = Wave::new(MaterialId(2));
                        wave.solve(
                            &field,
                            CellCoord::new(32, 32),
                            -Vec2::Y,
                            180.,
                            None,
                            &mut [],
                        )
                    }));
                    TEST_INJECT_PULSE_PANIC.with(|c| c.set(0));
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
                .expect("extended pulse panic must not hang caller or helper");
            handle.join().unwrap();
            assert!(panicked, "expected injected panic mode {mode} to propagate");
        }
        // Verify the shared helper remains healthy for normal runs afterward.
        let field = make_field();
        let mut wave = Wave::new(MaterialId(2));
        let res = wave.solve(
            &field,
            CellCoord::new(32, 32),
            -Vec2::Y,
            180.,
            None,
            &mut [],
        );
        assert_eq!(wave.frames.len(), LONG_STEPS / INTERVAL);
        assert!(res.fracture >= 0.0);
    }

    #[test]
    fn solve_traced_callback_can_reenter_pulse_solve() {
        let field = Terrain::generate(
            20,
            20,
            0.5,
            vec![Material {
                id: MaterialId(1),
                hardness: HARDNESS,
            }],
            |_| MaterialId(1),
        )
        .unwrap();
        let mut nested_runs = 0usize;
        let outer = solve_traced(
            &field,
            CellCoord::new(10, 10),
            -Vec2::Y,
            10.0,
            None,
            &mut [],
            |cell, _| {
                if nested_runs == 0 {
                    let inner = solve(&field, cell, -Vec2::Y, 1.0, None, &mut []);
                    assert!(inner.fracture >= 0.0);
                    nested_runs += 1;
                }
            },
        );
        assert_eq!(nested_runs, 1);
        assert!(outer.fracture >= 0.0);
    }

    #[test]
    fn extended_wave_unaligned_widths_match_single_threaded_bit_for_bit() {
        // Test row widths across all `len % 4` remainders (21, 22, 23, 24) and
        // active cell counts crossing the 200-cell parallel split threshold.
        for width in [21i32, 22, 23, 24] {
            let x_lo = 10;
            let x_hi = x_lo + width - 1;
            let field = Terrain::generate(
                64,
                64,
                0.5,
                vec![
                    Material {
                        id: MaterialId(1),
                        hardness: HARDNESS,
                    },
                    Material {
                        id: MaterialId(2),
                        hardness: HARDNESS,
                    },
                ],
                |c| {
                    if (x_lo..=x_hi).contains(&c.x) && (8..=36).contains(&c.y) {
                        if c.y == 20 {
                            MaterialId(2)
                        } else {
                            MaterialId(1)
                        }
                    } else {
                        MaterialId::VOID
                    }
                },
            )
            .unwrap();
            let entry = CellCoord::new(x_lo + width / 2, 36);
            let run_once = move || {
                let mut wave = Wave::new(MaterialId(2));
                let res = wave.solve(&field, entry, -Vec2::Y, 120., Some(32), &mut []);
                let frames: Vec<Vec<(i32, i32, u32, u32, u32)>> = wave
                    .frames
                    .iter()
                    .map(|f| {
                        f.iter()
                            .map(|s| {
                                (
                                    s.cell.x,
                                    s.cell.y,
                                    s.signed_work.to_bits(),
                                    s.velocity.x.to_bits(),
                                    s.velocity.y.to_bits(),
                                )
                            })
                            .collect()
                    })
                    .collect();
                (
                    frames,
                    wave.failures,
                    res.fracture.to_bits(),
                    res.kicks.len(),
                )
            };
            let par = run_once();
            let seq = std::thread::spawn(move || {
                engine_core::parallel::disable_on_current_thread();
                run_once()
            })
            .join()
            .unwrap();
            assert_eq!(par, seq, "width={width}");
        }
    }
}
