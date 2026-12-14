use super::*;
use engine_rapier::world::polar::policy::{OBJECT_CAPACITY, PolicyGeometry};

#[test]
fn saved_genome_reproduces_tournament_draws_and_mutation() {
    let parent = C3Genome::random(42, 0);
    let restored = C3Genome::from_json(&parent.to_json().unwrap()).unwrap();
    assert_eq!(parent.id(), restored.id());
    assert_eq!(
        parent.id(),
        "253c2e41ca6a11ddbcb6d33f2cafe18559e07cb2f3706b4831cce82fffd135cc"
    );
    assert_ne!(parent.id(), C3Genome::random(42, 1).id());
    let offspring = |genome: &C3Genome| {
        let mut draws = EvolutionDraws::new(42, 4, 2, b"offspring");
        let parent_rank = (0..3).map(|_| draws.index(8)).min();
        (
            parent_rank,
            genome.mutated(&mut draws, 200, 1, 0.05).unwrap(),
        )
    };
    let (rank, child) = offspring(&parent);
    let (resumed_rank, resumed) = offspring(&restored);
    assert_eq!(rank, resumed_rank);
    assert_ne!(child.id(), parent.id());
    assert_eq!(child.id(), resumed.id());
    assert_eq!(child.to_json().unwrap(), resumed.to_json().unwrap());
    assert_eq!(child.parameter_count(), parent.parameter_count());
}

#[test]
fn mutation_spends_its_budget_on_every_layer_and_then_by_size() {
    assert_eq!(layer_budgets(&[5, 7, 88], 2), [1, 1, 0]);
    assert_eq!(layer_budgets(&[5, 7, 88], 10), [1, 1, 8]);
    assert_eq!(layer_budgets(&[10, 30, 60], 13), [2, 4, 7]);
    let parent = C3Genome::random(3, 0);
    let mut draws = EvolutionDraws::new(3, 1, 0, b"offspring");
    let child = parent.mutated(&mut draws, 200, 1, 0.05).unwrap();
    let mut changed = BTreeMap::new();
    for (name, tensor) in &child.file.weights {
        let before = &parent.file.weights[name].values;
        let count = tensor
            .values
            .iter()
            .zip(before)
            .filter(|(a, b)| a != b)
            .count();
        *changed.entry(name.split('.').next().unwrap()).or_insert(0) += count;
    }
    assert_eq!(changed.len(), 10);
    assert!(changed.values().all(|&n| n > 0), "{changed:?}");
    // The reset can land on a perturbed weight.
    assert!(
        (200..=201).contains(&changed.values().sum::<usize>()),
        "{changed:?}"
    );
}

#[test]
fn single_layer_mutation_only_changes_one_logical_layer() {
    let parent = C3Genome::random(11, 0);
    let mut touched_layers = std::collections::BTreeSet::new();
    for child_idx in 0..40 {
        let mut draws = EvolutionDraws::new(11, 1, child_idx, b"single-layer");
        let child = parent
            .mutated_single_layer(&mut draws, 200, 1, 0.05)
            .unwrap();
        let mut changed = BTreeMap::new();
        for (name, tensor) in &child.file.weights {
            let before = &parent.file.weights[name].values;
            let count = tensor
                .values
                .iter()
                .zip(before)
                .filter(|(a, b)| a != b)
                .count();
            if count > 0 {
                *changed.entry(name.split('.').next().unwrap()).or_insert(0) += count;
            }
        }
        assert_eq!(changed.len(), 1, "child {child_idx}: {changed:?}");
        let (&layer, &count) = changed.iter().next().unwrap();
        assert!(count > 0 && count <= 201, "layer {layer}: {count}");
        touched_layers.insert(layer.to_owned());
    }
    assert!(
        touched_layers.len() >= 8,
        "expected uniform layer coverage across 40 draws, got {touched_layers:?}"
    );
    // Exact determinism on reload.
    let reloaded = C3Genome::from_json(&parent.to_json().unwrap()).unwrap();
    let a = parent
        .mutated_single_layer(&mut EvolutionDraws::new(11, 2, 5, b"det"), 500, 4, 0.08)
        .unwrap();
    let b = reloaded
        .mutated_single_layer(&mut EvolutionDraws::new(11, 2, 5, b"det"), 500, 4, 0.08)
        .unwrap();
    assert_eq!(a.id(), b.id());
}

#[test]
fn stored_shape_schema_cadence_and_range_are_checked() {
    let genome = C3Genome::random(1, 0);
    for field in ["shape", "value", "cadence", "senses", "required"] {
        let mut file = genome.file.clone();
        match field {
            "shape" => file.weights.get_mut("query.weight").unwrap().shape[1] -= 1,
            "value" => file.weights.get_mut("query.bias").unwrap().values[1] = PARAMETER_LIMIT + 1.,
            "cadence" => file.cadence_ticks = DECISION_TICKS + 1,
            "senses" => file.binding.senses.push('2'),
            _ => file.binding.required_controls.clear(),
        }
        assert!(
            C3Genome::from_json(&serde_json::to_vec(&file).unwrap()).is_err(),
            "{field}"
        );
    }
}

#[test]
fn masked_objects_do_not_affect_actions_and_inputs_are_checked() {
    let model = C3Genome::random(0, 2);
    let mut obs = observation();
    let before = model.infer(&obs).unwrap();
    obs.objects[0][3] = 1.;
    assert_eq!(before, model.infer(&obs).unwrap());
    obs.objects[0][0] = 1.;
    assert_ne!(before, model.infer(&obs).unwrap());
    obs.objects[0][0] = 0.5;
    assert!(model.infer(&obs).is_err());
    obs.objects[0][0] = 0.;
    obs.geometry.rays.pop();
    assert!(model.infer(&obs).is_err());
}

fn observation() -> CreatureObservation {
    CreatureObservation {
        self_goal: [0.; CREATURE_SELF_FEATURES.len()],
        geometry: PolicyGeometry {
            cells: vec![[0., 0.]; 1472],
            rays: vec![[0.; 4]; 128],
            nearest: [0.; 6],
            ray_sources: vec![],
            nearest_source: None,
        },
        objects: [[0.; 18]; OBJECT_CAPACITY],
        object_sources: [None; OBJECT_CAPACITY],
    }
}

#[test]
fn contributions_and_bias_reconstruct_every_inferred_action() {
    let initial = C3Genome::random(7, 2);
    // Resetting every weight gives the zero biases values too.
    let model = initial
        .mutated(
            &mut EvolutionDraws::new(7, 1, 3, b"offspring"),
            0,
            usize::MAX,
            0.25,
        )
        .unwrap();
    let mut obs = observation();
    obs.self_goal[0] = -0.75;
    obs.geometry.cells[23] = [0.25, 0.5];
    obs.objects[0][0] = 1.;
    let trace = model.inspect(&obs).unwrap();
    assert_eq!(trace.outputs, model.infer(&obs).unwrap());
    for (action, contributions) in trace.contributions.iter().enumerate() {
        assert!(contributions.iter().any(|v| *v < 0.));
        assert!(contributions.iter().any(|v| *v > 0.));
        assert_ne!(trace.biases[action], 0.);
        let latent = contributions
            .iter()
            .fold(trace.biases[action], |sum, term| sum + term);
        assert_eq!(latent.tanh(), trace.outputs[action]);
    }
}

#[test]
fn compiled_encoder_matches_unpacked_reference_forward_pass() {
    use engine_rapier::world::polar::policy::{BAND_EDGES_BODY_LENGTHS, DISTANCE_SCALE};

    fn ref_linear(x: &[f32], w: &Tensor, b: &Tensor, act: bool) -> Vec<f32> {
        w.values
            .chunks_exact(x.len())
            .zip(&b.values)
            .map(|(row, bias)| {
                let v = row.iter().zip(x).fold(*bias, |s, (wi, xi)| s + wi * xi);
                if act { v.tanh() } else { v }
            })
            .collect()
    }
    fn ref_conv<const W: usize>(
        x: &[f32],
        ch: usize,
        h: usize,
        w: &Tensor,
        b: &Tensor,
    ) -> Vec<f32> {
        let oh = h.div_ceil(2);
        let ow = W / 2;
        let mut out = vec![0.0; 8 * oh * ow];
        for (c, plane) in out.chunks_exact_mut(oh * ow).enumerate() {
            let filter = &w.values[c * ch * 9..][..ch * 9];
            for (r, sums) in plane.chunks_exact_mut(ow).enumerate() {
                sums.fill(b.values[c]);
                for (ic, kernel) in filter.chunks_exact(9).enumerate() {
                    for (kr, weights) in kernel.chunks_exact(3).enumerate() {
                        let Some(y) = (r * 2 + kr).checked_sub(1).filter(|&y| y < h) else {
                            continue;
                        };
                        let row = &x[(ic * h + y) * W..][..W];
                        for (a, sum) in sums.iter_mut().enumerate() {
                            let col = a * 2;
                            *sum += weights[0] * row[(col + W - 1) % W];
                            *sum += weights[1] * row[col];
                            *sum += weights[2] * row[col + 1];
                        }
                    }
                }
                for s in sums {
                    *s = s.tanh();
                }
            }
        }
        out
    }

    let genome = C3Genome::random(99, 1)
        .mutated(
            &mut EvolutionDraws::new(99, 1, 0, b"offspring"),
            500,
            20,
            0.25,
        )
        .unwrap();
    let mut obs = observation();
    for (i, v) in obs.self_goal.iter_mut().enumerate() {
        *v = ((i as f32) * 0.37).sin();
    }
    for (i, cell) in obs.geometry.cells.iter_mut().enumerate() {
        cell[0] = ((i % 5) as f32) * 0.25;
        cell[1] = (((i + 2) % 5) as f32) * 0.25;
    }
    for (i, ray) in obs.geometry.rays.iter_mut().enumerate() {
        *ray = [1.0, (i as f32) / 128.0, ((i as f32) * 0.1).cos(), -0.25];
    }
    obs.geometry.nearest = [1.0, 0.12, 0.08, -0.09, 0.02, -0.01];
    for obj_i in [0, 5, 19, 23, 31] {
        obs.objects[obj_i][0] = 1.0;
        for j in 1..18 {
            obs.objects[obj_i][j] = ((obj_i * 19 + j) as f32 * 0.23).sin();
        }
    }

    let w = &genome.file.weights;
    let mut map = vec![0.0; 4 * 23 * 64];
    for r in 0..23 {
        for a in 0..64 {
            let i = r * 64 + a;
            map[i] = obs.geometry.cells[i][0];
            map[23 * 64 + i] = obs.geometry.cells[i][1];
            map[2 * 23 * 64 + i] = BAND_EDGES_BODY_LENGTHS[r] / DISTANCE_SCALE;
            map[3 * 23 * 64 + i] = BAND_EDGES_BODY_LENGTHS[r + 1] / DISTANCE_SCALE;
        }
    }
    let m1 = ref_conv::<64>(&map, 4, 23, &w["conv1.weight"], &w["conv1.bias"]);
    let m2 = ref_conv::<32>(&m1, 8, 12, &w["conv2.weight"], &w["conv2.bias"]);
    let mut pooled = Vec::with_capacity(192);
    for c in 0..8 {
        for r in 0..3 {
            for a in 0..8 {
                let i = (c * 6 + r * 2) * 16 + a * 2;
                pooled.push((m2[i] + m2[i + 1] + m2[i + 16] + m2[i + 17]) * 0.25);
            }
        }
    }
    let mf = ref_linear(&pooled, &w["map_fc.weight"], &w["map_fc.bias"], true);
    let rf = ref_linear(
        obs.geometry.rays.as_flattened(),
        &w["rays_fc.weight"],
        &w["rays_fc.bias"],
        true,
    );
    let q = ref_linear(&obs.self_goal, &w["query.weight"], &w["query.bias"], false);
    let mut objs = Vec::new();
    let mut sc = Vec::new();
    for row in &obs.objects {
        if row[0] == 0.0 {
            continue;
        }
        let h = ref_linear(
            &row[1..],
            &w["object_fc1.weight"],
            &w["object_fc1.bias"],
            true,
        );
        let o = ref_linear(&h, &w["object_fc2.weight"], &w["object_fc2.bias"], true);
        sc.push(o.iter().zip(&q).map(|(a, b)| a * b).sum::<f32>() / (32.0_f32).sqrt());
        objs.push(o);
    }
    let max = sc.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let ew: Vec<_> = sc.iter().map(|s| (s - max).exp()).collect();
    let tot: f32 = ew.iter().sum();
    let mut op = vec![0.0; 32];
    for (o, weight) in objs.iter().zip(ew) {
        for (dst, v) in op.iter_mut().zip(o) {
            *dst += v * (weight / tot);
        }
    }
    let mut x = obs.self_goal.to_vec();
    x.extend(mf);
    x.extend(rf);
    x.extend(obs.geometry.nearest);
    x.extend(op);
    let f1 = ref_linear(&x, &w["fusion1.weight"], &w["fusion1.bias"], true);
    let f2 = ref_linear(&f1, &w["fusion2.weight"], &w["fusion2.bias"], true);
    let expected = ref_linear(&f2, &w["actor.weight"], &w["actor.bias"], true);

    let actual = genome.infer(&obs).unwrap();
    for (i, (a, e)) in actual.iter().zip(&expected).enumerate() {
        assert!(
            (a - e).abs() < 1e-6,
            "action {i} mismatch: compiled={a} reference={e} (diff={})",
            (a - e).abs()
        );
    }
}

#[test]
fn fast_tanh_matches_std_tanh_within_single_precision_tolerance() {
    use super::layers::fast_tanh;

    assert_eq!(fast_tanh(0.0), 0.0);
    assert_eq!(fast_tanh(f32::INFINITY), 1.0);
    assert_eq!(fast_tanh(f32::NEG_INFINITY), -1.0);
    assert!(fast_tanh(f32::NAN).is_nan());
    for i in -12000..=12000 {
        let x = i as f32 * 0.001;
        let err = (fast_tanh(x) - x.tanh()).abs();
        assert!(err < 5e-7, "fast_tanh({x}) error {err}");
    }
    for x in [
        5.7402925_f32,
        -5.7402925_f32,
        9.0,
        -9.0,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::MAX,
        f32::MIN,
    ] {
        let err = (fast_tanh(x) - x.tanh()).abs();
        assert!(err < 5e-7, "fast_tanh({x}) error {err}");
    }
}

#[test]
fn all_finite_rejects_every_non_finite_lane_and_accepts_subnormals() {
    use super::layers::all_finite;

    let finite = [
        0.0_f32,
        -0.0,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::MIN_POSITIVE * 0.5,
        -f32::MIN_POSITIVE * 0.5,
        f32::MAX,
        f32::MIN,
        1.0,
        -42.5,
        1e-30,
    ];
    assert!(all_finite(&[]));
    assert!(all_finite(&finite));
    for len in 1..=35 {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for pos in 0..len {
                let mut buf = vec![1.25_f32; len];
                buf[pos] = bad;
                assert!(
                    !all_finite(&buf),
                    "len={len} pos={pos} bad={bad} should be rejected"
                );
            }
        }
    }
}

#[test]
fn layer_rms_and_layer_distance_cover_all_ten_layers() {
    let a = C3Genome::random(7, 0);
    let mut draws = EvolutionDraws::new(7, 1, 0, b"layer_distance_test");
    let b = a.mutated(&mut draws, 200, 1, 0.05).unwrap();

    let rms = a.layer_rms();
    let expected_layers = [
        "actor",
        "conv1",
        "conv2",
        "fusion1",
        "fusion2",
        "map_fc",
        "object_fc1",
        "object_fc2",
        "query",
        "rays_fc",
    ];
    let names: Vec<&str> = rms.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, expected_layers);
    assert!(rms.iter().all(|(_, v)| v.is_finite() && *v > 0.0));

    let self_dist = a.layer_distance(&a);
    assert_eq!(self_dist.len(), expected_layers.len());
    assert!(self_dist.iter().all(|(_, d)| *d == 0.0));

    let diff = a.layer_distance(&b);
    assert_eq!(diff.len(), expected_layers.len());
    assert!(diff.iter().all(|(_, d)| d.is_finite() && *d > 0.0));
    // Symmetry
    let rev = b.layer_distance(&a);
    for ((na, da), (nb, db)) in diff.iter().zip(&rev) {
        assert_eq!(na, nb);
        assert!((da - db).abs() < 1e-12);
    }
}

#[test]
fn vectorized_fast_tanh_and_batched_linear_match_scalar_bit_for_bit() {
    use super::layers::{PackedLinear, fast_tanh, fast_tanh_16_into, fast_tanh_pair16_into};

    let sample_a: [f32; 16] = [
        0.0,
        -0.0,
        0.125,
        -0.5,
        1.0,
        -2.75,
        5.7402925,
        -5.7402925,
        9.0,
        -9.0,
        12.5,
        -12.5,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];
    let sample_b: [f32; 16] = std::array::from_fn(|i| (i as f32 - 7.5) * 0.93);
    let mut out16 = [0.0_f32; 16];
    fast_tanh_16_into(&sample_a, &mut out16);
    for i in 0..16 {
        assert_eq!(out16[i].to_bits(), fast_tanh(sample_a[i]).to_bits());
    }
    let mut pair_a = [0.0_f32; 16];
    let mut pair_b = [0.0_f32; 16];
    fast_tanh_pair16_into(&sample_a, &sample_b, &mut pair_a, &mut pair_b);
    for i in 0..16 {
        assert_eq!(pair_a[i].to_bits(), fast_tanh(sample_a[i]).to_bits());
        assert_eq!(pair_b[i].to_bits(), fast_tanh(sample_b[i]).to_bits());
    }
    let mut nan_in = sample_a;
    nan_in[7] = f32::NAN;
    fast_tanh_16_into(&nan_in, &mut out16);
    assert!(out16[7].is_nan());

    let genome = C3Genome::random(13, 0)
        .mutated(&mut EvolutionDraws::new(13, 1, 0, b"batch4"), 200, 20, 0.25)
        .unwrap();
    let w = &genome.file.weights["object_fc1.weight"];
    let b = &genome.file.weights["object_fc1.bias"];
    let layer = PackedLinear::from_tensors(w, b).unwrap();
    let inputs: [[f32; 17]; 4] =
        std::array::from_fn(|row| std::array::from_fn(|j| ((row * 17 + j) as f32 * 0.41).sin()));
    for activate in [false, true] {
        let mut batched = [[0.0_f32; 32]; 4];
        layer.run_batch4_32_into(
            [&inputs[0], &inputs[1], &inputs[2], &inputs[3]],
            &mut batched,
            activate,
        );
        for row in 0..4 {
            let mut single = [0.0_f32; 32];
            layer.run_into(&inputs[row], &mut single, activate);
            for (actual, expected) in batched[row].iter().zip(&single) {
                assert_eq!(actual.to_bits(), expected.to_bits());
            }
        }
    }
}
