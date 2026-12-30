use super::*;
use engine_rapier::world::polar::policy::{OBJECT_CAPACITY, PolicyGeometry};

#[test]
fn saved_genome_reproduces_tournament_draws_and_mutation() {
    let parent = C3Genome::random(42, 0);
    let restored = C3Genome::from_json(&parent.to_json().unwrap()).unwrap();
    assert_eq!(parent.id(), restored.id());
    assert_eq!(parent.parameter_count(), 23_484);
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
fn mutation_spends_its_budget_on_every_layer_and_scales_by_sqrt_size_and_fan_in() {
    assert_eq!(layer_budgets(&[5, 7, 88], 2), [1, 1, 0]);
    // sqrt weights: [2.236, 2.646, 9.381] -> small layers get more share than linear [1,1,8].
    let small_split = layer_budgets(&[5, 7, 88], 10);
    assert_eq!(small_split.iter().sum::<usize>(), 10);
    assert!(
        small_split[0] >= 2 && small_split[1] >= 2 && small_split[2] < 8,
        "{small_split:?}"
    );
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
    assert_eq!(changed.len(), 15);
    assert!(changed.values().all(|&n| n > 0), "{changed:?}");
    // Compact actor/conv1/rec1 layers receive >= 5 perturbations under sqrt(N), vs <= 2 under linear.
    assert!(changed["actor"] >= 5, "{changed:?}");
    assert!(changed["conv1"] >= 6, "{changed:?}");
    assert!(changed["fusion1"] <= 40, "{changed:?}");
    // The reset can land on a perturbed weight.
    assert!(
        (200..=201).contains(&changed.values().sum::<usize>()),
        "{changed:?}"
    );

    // Fan-in sigma scaling gives wide map_fc a smaller per-weight step than narrow object_fc1.
    assert!(
        tensor_sigma_scale("map_fc.weight", &[16, 192])
            < tensor_sigma_scale("actor.weight", &[4, RECURRENT_UNITS])
    );
    assert!(
        tensor_sigma_scale("object_fc1.weight", &[32, 16])
            > tensor_sigma_scale("fusion1.weight", &[TRUNK_UNITS, 101])
    );
    assert_eq!(tensor_sigma_scale("ray_fc.bias", &[16]), 1.0);
    assert_eq!(tensor_sigma_scale("rec1.weight", &[TRUNK_UNITS]), 1.0);
}

#[test]
fn actor_row_mutation_flips_saturated_head_without_touching_other_outputs_or_trunk() {
    let mut file = C3Genome::random(21, 0).file;
    // Saturate the Dive head (row 3) deeply positive so it is stuck ON.
    file.weights.get_mut("actor.bias").unwrap().values[3] = 2.0;
    for w in &mut file.weights.get_mut("actor.weight").unwrap().values
        [3 * RECURRENT_UNITS..4 * RECURRENT_UNITS]
    {
        *w = 0.25;
    }
    let saturated = C3Genome::from_file(file);
    let obs = observation();
    let baseline = saturated.infer(&obs, &mut C3State::default()).unwrap();
    assert!(
        baseline[3] > 0.9,
        "Dive should start saturated ON: {baseline:?}"
    );

    let mut flipped_dive = false;
    for child_idx in 0..48 {
        let mut draws = EvolutionDraws::new(21, 1, child_idx, b"actor-row");
        let child = saturated.mutated_actor_row(&mut draws, 0.05).unwrap();
        // Every non-actor tensor is untouched.
        for (name, tensor) in &child.file.weights {
            if !name.starts_with("actor.") {
                assert_eq!(tensor.values, saturated.file.weights[name].values, "{name}");
            }
        }
        // Exactly 1 of the 4 outputs changed; the other 3 are bit-identical.
        let out = child.infer(&obs, &mut C3State::default()).unwrap();
        let diff_rows: Vec<usize> = (0..4)
            .filter(|&r| out[r].to_bits() != baseline[r].to_bits())
            .collect();
        assert_eq!(
            diff_rows.len(),
            1,
            "child {child_idx}: {out:?} vs {baseline:?}"
        );
        if diff_rows[0] == 3 && out[3] < 0.0 {
            flipped_dive = true;
        }
    }
    assert!(
        flipped_dive,
        "expected actor-row escape to flip deeply saturated Dive head below zero"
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
    let zero_state = C3State::default();
    let before = model.infer_with_state(&obs, &zero_state).unwrap();
    obs.objects[0][3] = 1.;
    assert_eq!(before, model.infer_with_state(&obs, &zero_state).unwrap());
    obs.objects[0][0] = 1.;
    assert_ne!(before, model.infer_with_state(&obs, &zero_state).unwrap());
    obs.objects[0][0] = 0.5;
    assert!(model.infer_with_state(&obs, &zero_state).is_err());
    obs.objects[0][0] = 0.;
    obs.geometry.rays.pop();
    assert!(model.infer_with_state(&obs, &zero_state).is_err());
    let mut bad_state = C3State::default();
    bad_state.hidden[3] = f32::NAN;
    obs.geometry.rays.push([0.; 4]);
    assert!(model.infer_with_state(&obs, &bad_state).is_err());
}

fn observation() -> CreatureObservation {
    CreatureObservation {
        self_goal: [0.; CREATURE_SELF_FEATURES.len()],
        crow_extras: [0.; CROW_EXTRA_FEATURES.len()],
        tank_extras: [0.; TANK_EXTRA_FEATURES.len()],
        spaceling_extras: [0.; SPACELING_EXTRA_FEATURES.len()],
        ship_extras: [0.; SHIP_EXTRA_FEATURES.len()],
        contra_extras: [0.; CONTRA_EXTRA_FEATURES.len()],
        smb2_extras: [0.; SMB2_EXTRA_FEATURES.len()],
        bb_extras: [0.; BUBBLE_BOBBLE_EXTRA_FEATURES.len()],
        smb3_extras: [0.; SMB3_EXTRA_FEATURES.len()],
        lf_extras: [0.; LIFE_FORCE_EXTRA_FEATURES.len()],
        geometry: PolicyGeometry {
            cells: vec![[0., 0.]; 1472],
            hazard_cells: Vec::new(),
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
fn crow_binding_genome_roundtrips_infers_and_respects_goal_lesion() {
    let model = C3Genome::random_for_binding(19, 0, BrainBinding::crow());
    assert_eq!(model.binding().profile, CROW_PROFILE);
    assert_eq!(model.binding().senses, CROW_SENSES);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::crow())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::duck())
            .is_err()
    );

    let mut obs = observation();
    obs.self_goal[0] = 0.6;
    obs.crow_extras = [1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.4, -0.2, 0.0];
    let mut state = C3State::default();
    let intact = loaded.infer(&obs, &mut state).unwrap();
    assert!(intact.iter().all(|v| (-1.0..=1.0).contains(v)));
    let mut lesioned_state = C3State::default();
    let no_goal = loaded
        .infer_lesioned(&obs, &mut lesioned_state, C3Lesion::NoGoal)
        .unwrap();
    assert_ne!(intact, no_goal, "NoGoal lesion should alter crow output");
}

#[test]
fn tank_binding_rejects_the_previous_sensor_schema() {
    let mut model = C3Genome::random_for_binding(23, 0, BrainBinding::tank());
    model.file.binding.senses = "tank_polar_v4".into();
    assert!(C3Genome::from_json(&model.to_json().unwrap()).is_err());
}

#[test]
fn tank_binding_genome_roundtrips_infers_and_respects_goal_lesion() {
    let model = C3Genome::random_for_binding(23, 0, BrainBinding::tank());
    assert_eq!(model.binding().profile, TANK_PROFILE);
    assert_eq!(model.binding().senses, TANK_SENSES);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::tank())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::duck())
            .is_err()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::crow())
            .is_err()
    );

    let mut obs = observation();
    obs.self_goal[0] = 0.55;
    obs.tank_extras = [
        0.707, 0.707, 0.6, 1.0, 1.0, 0.8, 0.25, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.25,
        -0.2, 0.9, 0.4, -0.8,
    ];
    let mut state = C3State::default();
    let intact = loaded.infer(&obs, &mut state).unwrap();
    assert!(intact.iter().all(|v| (-1.0..=1.0).contains(v)));
    let mut lesioned_state = C3State::default();
    let no_goal = loaded
        .infer_lesioned(&obs, &mut lesioned_state, C3Lesion::NoGoal)
        .unwrap();
    assert_ne!(intact, no_goal, "NoGoal lesion should alter tank output");
    for input in 12..TANK_EXTRA_FEATURES.len() {
        let mut changed = obs.clone();
        changed.tank_extras[input] = 1.0 - changed.tank_extras[input];
        let output = loaded.infer(&changed, &mut C3State::default()).unwrap();
        assert_ne!(intact, output, "unused tank input {input}");
        if input >= 19 {
            let masked = loaded
                .infer_lesioned(&changed, &mut C3State::default(), C3Lesion::NoGoal)
                .unwrap();
            assert_eq!(no_goal, masked);
        }
    }
}

#[test]
fn spaceling_binding_genome_roundtrips_infers_and_respects_goal_lesion() {
    let model = C3Genome::random_for_binding(29, 0, BrainBinding::spaceling());
    assert_eq!(model.binding().profile, SPACELING_PROFILE);
    assert_eq!(model.binding().senses, SPACELING_SENSES);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::spaceling())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::duck())
            .is_err()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::tank())
            .is_err()
    );

    let mut obs = observation();
    obs.self_goal[0] = 0.45;
    obs.spaceling_extras = [1.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0];
    let mut state = C3State::default();
    let intact = loaded.infer(&obs, &mut state).unwrap();
    assert!(intact.iter().all(|v| (-1.0..=1.0).contains(v)));
    let mut lesioned_state = C3State::default();
    let no_goal = loaded
        .infer_lesioned(&obs, &mut lesioned_state, C3Lesion::NoGoal)
        .unwrap();
    assert_ne!(
        intact, no_goal,
        "NoGoal lesion should alter spaceling output"
    );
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
    let mut inspect_state = C3State::default();
    let trace = model.inspect(&obs, &mut inspect_state).unwrap();
    let mut infer_state = C3State::default();
    assert_eq!(trace.action_count, 4);
    assert_eq!(
        trace.outputs4(),
        model.infer(&obs, &mut infer_state).unwrap()
    );
    assert_eq!(inspect_state, infer_state);
    for (action, contributions) in trace.contributions[..trace.action_count].iter().enumerate() {
        assert!(contributions.iter().any(|v| *v < 0.));
        assert!(contributions.iter().any(|v| *v > 0.));
        assert_ne!(trace.biases[action], 0.);
        let latent = contributions
            .iter()
            .fold(trace.biases[action], |sum, term| sum + term);
        assert_eq!(libm::tanhf(latent), trace.outputs[action]);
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
                if act { libm::tanhf(v) } else { v }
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
                for (ic, kernel) in filter.as_chunks::<9>().0.iter().enumerate() {
                    for (kr, weights) in kernel.as_chunks::<3>().0.iter().enumerate() {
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
                    *s = libm::tanhf(*s);
                }
            }
        }
        out
    }

    fn ref_conv1d<const W: usize>(x: &[f32], ch: usize, w: &Tensor, b: &Tensor) -> Vec<f32> {
        let ow = W / 2;
        let mut out = vec![0.0; 8 * ow];
        for (c, plane) in out.chunks_exact_mut(ow).enumerate() {
            let filter = &w.values[c * ch * 5..][..ch * 5];
            plane.fill(b.values[c]);
            for (ic, kernel) in filter.as_chunks::<5>().0.iter().enumerate() {
                let row = &x[ic * W..][..W];
                for (p, sum) in plane.iter_mut().enumerate() {
                    let center = p * 2;
                    for (k, &wk) in kernel.iter().enumerate() {
                        *sum += wk * row[(center + k + W - 2) % W];
                    }
                }
            }
            for s in plane {
                *s = libm::tanhf(*s);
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
        *v = libm::sinf((i as f32) * 0.37);
    }
    for (i, cell) in obs.geometry.cells.iter_mut().enumerate() {
        cell[0] = ((i % 5) as f32) * 0.25;
        cell[1] = (((i + 2) % 5) as f32) * 0.25;
    }
    obs.geometry.hazard_cells = (0..1472).map(|i| (((i + 1) % 5) as f32) * 0.25).collect();
    for (i, ray) in obs.geometry.rays.iter_mut().enumerate() {
        *ray = [1.0, (i as f32) / 128.0, libm::cosf((i as f32) * 0.1), -0.25];
    }
    obs.geometry.nearest = [1.0, 0.12, 0.08, -0.09, 0.02, -0.01];
    for obj_i in [0, 5, 19, 23, 31] {
        obs.objects[obj_i][0] = 1.0;
        for (j, slot) in obs.objects[obj_i].iter_mut().enumerate().skip(1) {
            *slot = libm::sinf((obj_i * 19 + j) as f32 * 0.23);
        }
    }

    let w = &genome.file.weights;
    let mut map = vec![0.0; 5 * 23 * 64];
    for r in 0..23 {
        for a in 0..64 {
            let i = r * 64 + a;
            map[i] = obs.geometry.cells[i][0];
            map[23 * 64 + i] = obs.geometry.cells[i][1];
            map[2 * 23 * 64 + i] = obs.geometry.hazard_cells[i];
            map[3 * 23 * 64 + i] = BAND_EDGES_BODY_LENGTHS[r] / DISTANCE_SCALE;
            map[4 * 23 * 64 + i] = BAND_EDGES_BODY_LENGTHS[r + 1] / DISTANCE_SCALE;
        }
    }
    let m1 = ref_conv::<64>(&map, 5, 23, &w["conv1.weight"], &w["conv1.bias"]);
    let m2 = ref_conv::<32>(&m1, 8, 12, &w["conv2.weight"], &w["conv2.bias"]);
    let mut pooled = Vec::with_capacity(384);
    for c in 0..8 {
        for r in 0..3 {
            for a in 0..16 {
                let i = (c * 6 + r * 2) * 16 + a;
                pooled.push((m2[i] + m2[i + 16]) * 0.5);
            }
        }
    }
    let mf = ref_linear(&pooled, &w["map_fc.weight"], &w["map_fc.bias"], true);
    let mut ray_in = vec![0.0_f32; 6 * 128];
    for i in 0..128 {
        let (sin_a, cos_a) = encoder::ray_bearing_sin_cos(i);
        ray_in[i] = obs.geometry.rays[i][0];
        ray_in[128 + i] = obs.geometry.rays[i][1];
        ray_in[2 * 128 + i] = obs.geometry.rays[i][2];
        ray_in[3 * 128 + i] = obs.geometry.rays[i][3];
        ray_in[4 * 128 + i] = sin_a;
        ray_in[5 * 128 + i] = cos_a;
    }
    let r1 = ref_conv1d::<128>(&ray_in, 6, &w["ray_conv1.weight"], &w["ray_conv1.bias"]);
    let r2 = ref_conv1d::<64>(&r1, 8, &w["ray_conv2.weight"], &w["ray_conv2.bias"]);
    let rf = ref_linear(&r2, &w["ray_fc.weight"], &w["ray_fc.bias"], true);
    let q = ref_linear(&obs.self_goal, &w["query.weight"], &w["query.bias"], false);
    let mut objs = Vec::new();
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
        objs.push(o);
    }
    let mut op = vec![0.0; 32];
    let inv_sqrt_8 = 1.0 / libm::sqrtf(8.0);
    for head in 0..4 {
        let off = head * 8;
        let sc: Vec<f32> = objs
            .iter()
            .map(|o| {
                o[off..off + 8]
                    .iter()
                    .zip(&q[off..off + 8])
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
                    * inv_sqrt_8
            })
            .collect();
        let max = sc.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let ew: Vec<_> = sc.iter().map(|s| libm::expf(s - max)).collect();
        let tot: f32 = ew.iter().sum();
        for (o, weight) in objs.iter().zip(ew) {
            for (dst, v) in op[off..off + 8].iter_mut().zip(&o[off..off + 8]) {
                *dst += v * (weight / tot);
            }
        }
    }
    let mut x = obs.self_goal.to_vec();
    x.extend(mf);
    x.extend(rf);
    x.extend(obs.geometry.nearest);
    x.extend(op);
    let mut ref_h1 = [0.0_f32; TRUNK_UNITS];
    let mut ref_h2 = [0.0_f32; RECURRENT_UNITS];
    let alpha1: Vec<f32> = w["rec1.leak"]
        .values
        .iter()
        .map(|&l| (1.0 / (1.0 + libm::expf(-l))).clamp(LEAK_ALPHA_MIN, LEAK_ALPHA_MAX))
        .collect();
    let alpha2: Vec<f32> = w["rec2.leak"]
        .values
        .iter()
        .map(|&l| (1.0 / (1.0 + libm::expf(-l))).clamp(LEAK_ALPHA_MIN, LEAK_ALPHA_MAX))
        .collect();
    let mut state = C3State::default();
    // Run two consecutive steps so non-zero recurrent state in h1 (diagonal leaky)
    // and h2 (16 fast leaky + 16 MGU latches) is verified against scalar f32 math.
    let zero_bias2 = Tensor {
        shape: vec![RECURRENT_UNITS],
        values: vec![0.0; RECURRENT_UNITS],
    };
    let zero_bias_latch = Tensor {
        shape: vec![LATCH_UNITS],
        values: vec![0.0; LATCH_UNITS],
    };
    for step in 0..2 {
        let f1_x = ref_linear(&x, &w["fusion1.weight"], &w["fusion1.bias"], false);
        let rec1_w = &w["rec1.weight"].values;
        for i in 0..TRUNK_UNITS {
            let cand = libm::tanhf(f1_x[i] + rec1_w[i] * ref_h1[i]);
            ref_h1[i] = (ref_h1[i] + alpha1[i] * (cand - ref_h1[i])).clamp(-1.0, 1.0);
        }
        let gx = ref_linear(
            &ref_h1,
            &w["latch_gate.x_weight"],
            &w["latch_gate.bias"],
            false,
        );
        let gr = ref_linear(&ref_h2, &w["latch_gate.r_weight"], &zero_bias_latch, false);
        let mut latch_z = [0.0_f32; LATCH_UNITS];
        for m in 0..LATCH_UNITS {
            latch_z[m] = 1.0 / (1.0 + libm::expf(-(gx[m] + gr[m])));
        }
        let f2_x = ref_linear(&ref_h1, &w["fusion2.weight"], &w["fusion2.bias"], false);
        let f2_r_fast = ref_linear(&ref_h2, &w["rec2.weight"], &zero_bias2, false);
        let mut gated_h2 = ref_h2;
        for m in 0..LATCH_UNITS {
            gated_h2[FAST_RECURRENT_UNITS + m] *= latch_z[m];
        }
        let f2_r_latch = ref_linear(&gated_h2, &w["rec2.weight"], &zero_bias2, false);
        for i in 0..FAST_RECURRENT_UNITS {
            let cand = libm::tanhf(f2_x[i] + f2_r_fast[i]);
            ref_h2[i] = (ref_h2[i] + alpha2[i] * (cand - ref_h2[i])).clamp(-1.0, 1.0);
        }
        for (m, &z) in latch_z.iter().enumerate() {
            let u = FAST_RECURRENT_UNITS + m;
            let cand = libm::tanhf(f2_x[u] + f2_r_latch[u]);
            ref_h2[u] = (ref_h2[u] + z * (cand - ref_h2[u])).clamp(-1.0, 1.0);
        }
        let expected = ref_linear(&ref_h2, &w["actor.weight"], &w["actor.bias"], true);

        let actual = genome.infer(&obs, &mut state).unwrap();
        for (i, (a, e)) in actual.iter().zip(&expected).enumerate() {
            assert!(
                (a - e).abs() < 2e-6,
                "step {step} action {i} mismatch: compiled={a} reference={e} (diff={})",
                (a - e).abs()
            );
        }
        for (i, (a, e)) in state.h1.iter().zip(&ref_h1).enumerate() {
            assert!(
                (a - e).abs() < 2e-6,
                "step {step} h1 {i} mismatch: compiled={a} reference={e}"
            );
        }
        for (i, (a, e)) in state.hidden.iter().zip(&ref_h2).enumerate() {
            assert!(
                (a - e).abs() < 2e-6,
                "step {step} hidden {i} mismatch: compiled={a} reference={e}"
            );
        }
    }
    assert!(
        state.hidden.iter().any(|&v| v.abs() > 1e-4),
        "recurrent state should carry non-zero activations across ticks"
    );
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
        let err = (fast_tanh(x) - libm::tanhf(x)).abs();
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
        let err = (fast_tanh(x) - libm::tanhf(x)).abs();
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
fn layer_rms_and_layer_distance_cover_all_fifteen_layers() {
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
        "latch_gate",
        "map_fc",
        "object_fc1",
        "object_fc2",
        "query",
        "ray_conv1",
        "ray_conv2",
        "ray_fc",
        "rec1",
        "rec2",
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
    let inputs: [[f32; 17]; 4] = std::array::from_fn(|row| {
        std::array::from_fn(|j| libm::sinf((row * 17 + j) as f32 * 0.41))
    });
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

#[test]
fn fast_sigmoid_16_matches_scalar_and_std_sigmoid() {
    use super::layers::{fast_sigmoid, fast_sigmoid_16_into};

    let sample: [f32; 16] = [
        0.0,
        -0.0,
        0.5,
        -0.5,
        -2.5,
        -5.5,
        2.5,
        5.5,
        18.0,
        -18.0,
        25.0,
        -25.0,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];
    let mut out = [0.0_f32; 16];
    fast_sigmoid_16_into(&sample, &mut out);
    for i in 0..16 {
        assert_eq!(out[i].to_bits(), fast_sigmoid(sample[i]).to_bits());
        if sample[i].is_finite() {
            let exact = 1.0 / (1.0 + libm::expf(-sample[i]));
            assert!(
                (out[i] - exact).abs() < 3e-7,
                "fast_sigmoid({})={} vs exact={exact}",
                sample[i],
                out[i]
            );
        }
    }
    assert_eq!(out[0], 0.5);
    assert_eq!(out[14], 1.0);
    assert_eq!(out[15], 0.0);

    let mut nan_in = sample;
    nan_in[4] = f32::NAN;
    fast_sigmoid_16_into(&nan_in, &mut out);
    assert!(out[4].is_nan());
}

#[test]
fn recurrent_state_persists_across_multi_second_horizon() {
    let genome = C3Genome::random(21, 0);
    let leak1 = &genome.file.weights["rec1.leak"].values;
    let leak2 = &genome.file.weights["rec2.leak"].values;
    let latch_bias = &genome.file.weights["latch_gate.bias"].values;
    assert_eq!(leak1.len(), TRUNK_UNITS);
    assert_eq!(leak2.len(), FAST_RECURRENT_UNITS);
    assert_eq!(latch_bias.len(), LATCH_UNITS);
    assert!((leak2[0] - LEAK_LOGIT_FAST).abs() < 1e-6);
    assert!((leak2[FAST_RECURRENT_UNITS - 1] - LEAK_LOGIT_MID).abs() < 1e-6);
    assert!((latch_bias[0] - LATCH_BIAS_FAST).abs() < 1e-6);
    assert!((latch_bias[LATCH_UNITS - 1] - LATCH_BIAS_SLOW).abs() < 1e-6);

    let obs = observation();
    let mut full_pos = C3State {
        h1: [1.0; TRUNK_UNITS],
        hidden: [1.0; RECURRENT_UNITS],
    };
    let mut full_neg = C3State {
        h1: [-1.0; TRUNK_UNITS],
        hidden: [-1.0; RECURRENT_UNITS],
    };
    let a0 = genome.infer_with_state(&obs, &C3State::default()).unwrap();
    let a_mem = genome.infer_with_state(&obs, &full_pos).unwrap();
    assert_ne!(a0, a_mem, "recurrent state must influence actor outputs");

    for _ in 0..60 {
        genome.infer(&obs, &mut full_pos).unwrap();
        genome.infer(&obs, &mut full_neg).unwrap();
    }
    let coupled_sep: f32 = full_pos
        .hidden
        .iter()
        .zip(&full_neg.hidden)
        .map(|(a, b)| (a - b).abs())
        .sum::<f32>()
        / RECURRENT_UNITS as f32;
    assert!(
        coupled_sep > 0.05,
        "coupled recurrent state should retain memory over 60 ticks, got mean sep {coupled_sep}",
    );

    // Single-unit impulse retention |h_u(+1) - h_u(-1)|: the fastest leaky unit
    // forgets within 1s while the slowest MGU latch retains strong separation
    // across a 3-second (180-tick) horizon when its gate stays closed.
    let mut fast_pos = C3State::default();
    let mut fast_neg = C3State::default();
    fast_pos.hidden[0] = 1.0;
    fast_neg.hidden[0] = -1.0;

    let mut slow_pos = C3State::default();
    let mut slow_neg = C3State::default();
    slow_pos.hidden[RECURRENT_UNITS - 1] = 1.0;
    slow_neg.hidden[RECURRENT_UNITS - 1] = -1.0;

    for _ in 0..180 {
        genome.infer(&obs, &mut fast_pos).unwrap();
        genome.infer(&obs, &mut fast_neg).unwrap();
        genome.infer(&obs, &mut slow_pos).unwrap();
        genome.infer(&obs, &mut slow_neg).unwrap();
    }
    let fast_sep = (fast_pos.hidden[0] - fast_neg.hidden[0]).abs();
    let slow_sep =
        (slow_pos.hidden[RECURRENT_UNITS - 1] - slow_neg.hidden[RECURRENT_UNITS - 1]).abs();
    assert!(
        slow_sep > 0.15 && slow_sep > fast_sep * 20.0,
        "slowest MGU latch should retain far more separation over 180 ticks than fastest leaky unit, got slow={slow_sep} fast={fast_sep}",
    );

    // Input-gated write test: a closed latch (bias = -6) holds +0.9 for 180 ticks
    // with neutral input, yet flips to < -0.5 within 2 ticks when a strong trigger
    // drives both latch_gate.x_weight and fusion2.weight.
    let mut file = genome.file.clone();
    for t in file.weights.values_mut() {
        t.values.fill(0.0);
    }
    file.weights.get_mut("rec1.leak").unwrap().values.fill(4.0);
    file.weights.get_mut("fusion1.weight").unwrap().values[0] = 4.0; // self_goal[0] -> h1[0]
    let m = LATCH_UNITS - 1;
    let u = FAST_RECURRENT_UNITS + m;
    file.weights.get_mut("latch_gate.bias").unwrap().values[m] = -6.0;
    file.weights.get_mut("latch_gate.x_weight").unwrap().values[m * TRUNK_UNITS] = 8.0;
    file.weights.get_mut("fusion2.weight").unwrap().values[u * TRUNK_UNITS] = -4.0;
    let latch_genome = C3Genome::from_file(file);
    let mut st = C3State::default();
    st.hidden[u] = 0.9;
    let neutral = observation();
    for _ in 0..180 {
        let tr = latch_genome.inspect(&neutral, &mut st).unwrap();
        assert!(tr.gate[u] < 0.01);
    }
    assert!(
        st.hidden[u] > 0.55,
        "closed MGU latch should hold state > 0.55 across 3s, got {}",
        st.hidden[u]
    );
    let mut trigger = observation();
    trigger.self_goal[0] = 1.0;
    let tr1 = latch_genome.inspect(&trigger, &mut st).unwrap();
    assert!(
        tr1.gate[u] > 0.8,
        "trigger should open MGU gate, got {}",
        tr1.gate[u]
    );
    latch_genome.inspect(&trigger, &mut st).unwrap();
    assert!(
        st.hidden[u] < -0.5,
        "opened MGU latch should overwrite quickly, got {}",
        st.hidden[u]
    );
}

#[test]
fn lesions_clamp_targeted_subsystems_and_preserve_intact_behavior() {
    let genome = C3Genome::random(37, 0);
    let mut obs = observation();
    obs.self_goal[0] = 0.4;
    obs.geometry.cells[10] = [0.75, 0.5];
    obs.geometry.rays[5] = [1.0, 0.3, 0.8, 0.2];
    obs.objects[0][0] = 1.0;
    obs.objects[0][3] = 0.5;

    let mut s_ref = C3State::default();
    let mut s_none = C3State::default();
    let out_ref = genome.infer(&obs, &mut s_ref).unwrap();
    let out_none = genome
        .infer_lesioned(&obs, &mut s_none, C3Lesion::None)
        .unwrap();
    assert_eq!(out_ref, out_none);
    assert_eq!(s_ref, s_none);

    // NoMemory keeps carried state strictly zero across multiple ticks and is
    // purely stateless feedforward (retaining non-zero sensory response).
    let mut s_mem = C3State {
        h1: [0.5; TRUNK_UNITS],
        hidden: [0.5; RECURRENT_UNITS],
    };
    let a1 = genome
        .infer_lesioned(&obs, &mut s_mem, C3Lesion::NoMemory)
        .unwrap();
    assert_eq!(s_mem, C3State::default());
    let a2 = genome
        .infer_lesioned(&obs, &mut s_mem, C3Lesion::NoMemory)
        .unwrap();
    assert_eq!(a1, a2);
    assert!(a1.iter().any(|&v| v.abs() > 1e-4));

    // NoSlowMem zeroes carried slow halves (h1[24..48], h2[16..32]) while updating fast halves; NoFastMem does the opposite.
    let h1_half = TRUNK_UNITS / 2;
    let h2_half = RECURRENT_UNITS / 2;
    let mut s_no_slow = C3State::default();
    genome
        .infer_lesioned(&obs, &mut s_no_slow, C3Lesion::NoSlowMem)
        .unwrap();
    assert!(s_no_slow.hidden[..h2_half].iter().any(|&v| v != 0.0));
    assert!(s_no_slow.hidden[h2_half..].iter().all(|&v| v == 0.0));
    assert!(s_no_slow.h1[..h1_half].iter().any(|&v| v != 0.0));
    assert!(s_no_slow.h1[h1_half..].iter().all(|&v| v == 0.0));

    let mut s_no_fast = C3State::default();
    genome
        .infer_lesioned(&obs, &mut s_no_fast, C3Lesion::NoFastMem)
        .unwrap();
    assert!(s_no_fast.hidden[..h2_half].iter().all(|&v| v == 0.0));
    assert!(s_no_fast.h1[..h1_half].iter().all(|&v| v == 0.0));
    assert!(s_no_fast.hidden[h2_half..].iter().any(|&v| v != 0.0));
    assert!(s_no_fast.h1[h1_half..].iter().any(|&v| v != 0.0));

    // ActionTrace exposes prev_hidden, updated hidden, and leak alphas matching recurrent_unit_stats.
    let stats = genome.recurrent_unit_stats();
    assert_eq!(stats.len(), RECURRENT_UNITS);
    assert!((stats[0].0 - LEAK_LOGIT_FAST).abs() < 1e-6);
    assert!(stats.iter().all(|&(_, rms)| rms > 0.0));

    let mut s_tr = C3State::default();
    let tr = genome.inspect(&obs, &mut s_tr).unwrap();
    assert_eq!(tr.prev_hidden, [0.0; RECURRENT_UNITS]);
    assert_eq!(tr.hidden, s_tr.hidden);
    assert!(
        tr.gate[..FAST_RECURRENT_UNITS]
            .iter()
            .all(|&z| (LEAK_ALPHA_MIN..=LEAK_ALPHA_MAX).contains(&z))
    );
    assert!(
        tr.gate[FAST_RECURRENT_UNITS..]
            .iter()
            .all(|&z| (0.0..=1.0).contains(&z) && z.is_finite())
    );
}

#[test]
fn ray_bearing_sin_cos_matches_independent_polar_quadrants_and_seam() {
    // Independent check against std f64 trig, quadrant signs, antipodal symmetry,
    // and wrap-around continuity across the 127 -> 0 seam.
    for i in 0..128 {
        let (s, c) = encoder::ray_bearing_sin_cos(i);
        let angle = (i as f64 + 0.5) * (std::f64::consts::TAU / 128.0);
        let (ref_s, ref_c) = libm::sincos(angle);
        assert_eq!(s.to_bits(), (ref_s as f32).to_bits(), "ray {i} sin");
        assert_eq!(c.to_bits(), (ref_c as f32).to_bits(), "ray {i} cos");
        assert!((s * s + c * c - 1.0).abs() < 1e-6, "ray {i} norm");
        let (opp_s, opp_c) = encoder::ray_bearing_sin_cos(i + 64);
        assert_eq!(opp_s, -s, "antipodal ray {i} sin");
        assert_eq!(opp_c, -c, "antipodal ray {i} cos");
    }
    // Seam symmetry around 0 rad: ray 0 (+pi/128) and ray 127 (-pi/128).
    let (s0, c0) = encoder::ray_bearing_sin_cos(0);
    let (s127, c127) = encoder::ray_bearing_sin_cos(127);
    assert!(s0 > 0.0 && c0 > 0.999);
    assert_eq!(s127, -s0);
    assert_eq!(c127, c0);
    // Quadrant boundaries around pi/2: rays 31 and 32.
    let (s31, c31) = encoder::ray_bearing_sin_cos(31);
    let (s32, c32) = encoder::ray_bearing_sin_cos(32);
    assert!(s31 > 0.999 && c31 > 0.0);
    assert_eq!(s32, s31);
    assert_eq!(c32, -c31);
}

#[test]
fn recurrent_unit_mutation_couples_one_h2_unit_across_fusion2_rec2_and_actor() {
    let parent = C3Genome::random(17, 0);
    let mut saw_fast = false;
    let mut saw_latch = false;
    for child_idx in 0..32 {
        let mut draws = EvolutionDraws::new(17, 1, child_idx, b"unit-mut");
        let child = parent.mutated_recurrent_unit(&mut draws, 0.05).unwrap();
        let mut changed_by_tensor = BTreeMap::new();
        for (name, tensor) in &child.file.weights {
            let before = &parent.file.weights[name].values;
            let count = tensor
                .values
                .iter()
                .zip(before)
                .filter(|(a, b)| a != b)
                .count();
            if count > 0 {
                changed_by_tensor.insert(name.as_str(), count);
            }
        }
        assert_eq!(changed_by_tensor["fusion2.weight"], TRUNK_UNITS);
        assert_eq!(changed_by_tensor["fusion2.bias"], 1);
        assert_eq!(changed_by_tensor["rec2.weight"], RECURRENT_UNITS * 2 - 1);
        assert_eq!(changed_by_tensor["actor.weight"], 4);
        if changed_by_tensor.contains_key("rec2.leak") {
            saw_fast = true;
            assert_eq!(
                changed_by_tensor.keys().copied().collect::<Vec<_>>(),
                vec![
                    "actor.weight",
                    "fusion2.bias",
                    "fusion2.weight",
                    "latch_gate.r_weight",
                    "rec2.leak",
                    "rec2.weight",
                ]
            );
            assert_eq!(changed_by_tensor["rec2.leak"], 1);
            assert_eq!(changed_by_tensor["latch_gate.r_weight"], LATCH_UNITS);
        } else {
            saw_latch = true;
            assert_eq!(
                changed_by_tensor.keys().copied().collect::<Vec<_>>(),
                vec![
                    "actor.weight",
                    "fusion2.bias",
                    "fusion2.weight",
                    "latch_gate.bias",
                    "latch_gate.r_weight",
                    "latch_gate.x_weight",
                    "rec2.weight",
                ]
            );
            assert_eq!(changed_by_tensor["latch_gate.bias"], 1);
            assert_eq!(changed_by_tensor["latch_gate.x_weight"], TRUNK_UNITS);
            assert_eq!(
                changed_by_tensor["latch_gate.r_weight"],
                RECURRENT_UNITS + LATCH_UNITS - 1
            );
        }
    }
    assert!(
        saw_fast && saw_latch,
        "expected both fast and MGU latch unit mutations"
    );

    // Exact determinism on reload.
    let reloaded = C3Genome::from_json(&parent.to_json().unwrap()).unwrap();
    let a = parent
        .mutated_recurrent_unit(&mut EvolutionDraws::new(17, 2, 3, b"det"), 0.05)
        .unwrap();
    let b = reloaded
        .mutated_recurrent_unit(&mut EvolutionDraws::new(17, 2, 3, b"det"), 0.05)
        .unwrap();
    assert_eq!(a.id(), b.id());

    // Zero sigma leaves the genome unchanged across actor-row, unit, and antithetic operators.
    assert_eq!(
        parent
            .mutated_actor_row(&mut EvolutionDraws::new(17, 3, 0, b"z"), 0.0)
            .unwrap()
            .id(),
        parent.id()
    );
    assert_eq!(
        parent
            .mutated_recurrent_unit(&mut EvolutionDraws::new(17, 3, 1, b"z"), 0.0)
            .unwrap()
            .id(),
        parent.id()
    );
    let (p0, m0, _) = parent
        .mutated_antithetic_pair(&mut EvolutionDraws::new(17, 3, 2, b"z"), 0.0)
        .unwrap();
    assert_eq!(p0.id(), parent.id());
    assert_eq!(m0.id(), parent.id());
}

#[test]
fn actor_row_mutation_exercises_all_three_modes_tune_recenter_and_flip() {
    let mut file = C3Genome::random(41, 0).file;
    // Set every actor row to a strong positive bias (+2.0) and positive weights (+0.8)
    // so tune (~+2.0), zero-recenter (~0.0), and polarity-flip (~-1.0) are unambiguously separated.
    file.weights
        .get_mut("actor.weight")
        .unwrap()
        .values
        .fill(0.8);
    file.weights.get_mut("actor.bias").unwrap().values.fill(2.0);
    let parent = C3Genome::from_file(file);
    let mut saw_tune = false;
    let mut saw_recenter = false;
    let mut saw_flip = false;
    for child_idx in 0..48 {
        let mut draws = EvolutionDraws::new(41, 1, child_idx, b"head-modes");
        let child = parent.mutated_actor_row(&mut draws, 0.05).unwrap();
        let biases = &child.file.weights["actor.bias"].values;
        let weights = &child.file.weights["actor.weight"].values;
        let changed_rows: Vec<usize> = (0..4).filter(|&r| biases[r] != 2.0).collect();
        assert_eq!(changed_rows.len(), 1);
        let r = changed_rows[0];
        let b = biases[r];
        let mean_w: f32 = weights[r * RECURRENT_UNITS..(r + 1) * RECURRENT_UNITS]
            .iter()
            .sum::<f32>()
            / RECURRENT_UNITS as f32;
        if b > 1.5 && mean_w > 0.6 {
            saw_tune = true;
        } else if b.abs() < 0.45 && (mean_w - 0.4).abs() < 0.15 {
            saw_recenter = true;
        } else if b < -0.5 && (mean_w + 0.4).abs() < 0.15 {
            saw_flip = true;
        } else {
            panic!("unexpected actor-row outcome: bias={b}, mean_w={mean_w}");
        }
    }
    assert!(
        saw_tune && saw_recenter && saw_flip,
        "expected all three modes: tune={saw_tune} recenter={saw_recenter} flip={saw_flip}"
    );
}

#[test]
fn antithetic_pair_and_scaled_direction_are_symmetric_and_scale_invariant() {
    let parent = C3Genome::random(23, 0);
    let mut draws = EvolutionDraws::new(23, 1, 0, b"nes-pair");
    let (plus, minus, eps) = parent.mutated_antithetic_pair(&mut draws, 0.05).unwrap();
    assert_eq!(eps.len(), parent.parameter_count());
    assert_ne!(plus.id(), parent.id());
    assert_ne!(minus.id(), parent.id());
    assert_ne!(plus.id(), minus.id());

    // Antithetic probes sit symmetrically opposite around unclamped parent weights.
    let mut checked = 0usize;
    for (((_, pw), (_, pl)), (_, mn)) in parent
        .file
        .weights
        .iter()
        .zip(&plus.file.weights)
        .zip(&minus.file.weights)
    {
        for ((&p, &a), &b) in pw.values.iter().zip(&pl.values).zip(&mn.values) {
            if a.abs() < PARAMETER_LIMIT - 1e-3 && b.abs() < PARAMETER_LIMIT - 1e-3 {
                assert!(((a + b) * 0.5 - p).abs() < 1e-5);
                checked += 1;
            }
        }
    }
    assert!(checked > 10_000);

    // Direction scaling is normalized to unit RMS, so scaling `eps` by 5.0 gives the exact same step.
    let step_a = parent.with_scaled_direction(&eps, 0.05).unwrap();
    let scaled_eps: Vec<f32> = eps.iter().map(|&v| v * 5.0).collect();
    let step_b = parent.with_scaled_direction(&scaled_eps, 0.05).unwrap();
    assert!(step_a.distance(&step_b) < 1e-6);

    // Zero direction is a no-op.
    let zero_dir = vec![0.0_f32; parent.parameter_count()];
    let unchanged = parent.with_scaled_direction(&zero_dir, 0.05).unwrap();
    assert_eq!(unchanged.id(), parent.id());
}

#[test]
fn soft_weight_decay_preserves_leak_logits_and_pulls_back_overgrown_actor() {
    let mut file = C3Genome::random(31, 0).file;
    // Inflate actor.weight to ~6x its Xavier init RMS so excess-RMS decay triggers.
    for w in &mut file.weights.get_mut("actor.weight").unwrap().values {
        *w *= 6.0;
    }
    let inflated = C3Genome::from_file(file);
    let decayed = inflated.with_soft_weight_decay();

    // Leak logits are bit-identical (never pulled toward zero).
    assert_eq!(
        decayed.file.weights["rec1.leak"].values,
        inflated.file.weights["rec1.leak"].values
    );
    assert_eq!(
        decayed.file.weights["rec2.leak"].values,
        inflated.file.weights["rec2.leak"].values
    );
    assert_eq!(
        decayed.file.weights["latch_gate.bias"].values,
        inflated.file.weights["latch_gate.bias"].values
    );
    // Uninflated non-readout layers stay untouched at init RMS.
    assert_eq!(
        decayed.file.weights["rec2.weight"].values,
        inflated.file.weights["rec2.weight"].values
    );
    // Inflated actor shrinks measurably (>0.5% pull when at 6x init RMS).
    let rms_before = inflated
        .layer_rms()
        .into_iter()
        .find(|(n, _)| n == "actor")
        .unwrap()
        .1;
    let rms_after = decayed
        .layer_rms()
        .into_iter()
        .find(|(n, _)| n == "actor")
        .unwrap()
        .1;
    assert!(
        rms_after < rms_before * 0.994,
        "expected overgrown actor RMS {rms_before} to shrink, got {rms_after}"
    );
}

#[test]
fn ship_six_action_genome_round_trips_infers_inspects_mutates_and_lesions() {
    use engine_common::brain_controls::{BodyProfile, ShipControls};

    let ship = C3Genome::random_for_binding(77, 0, BrainBinding::ship());
    assert_eq!(ship.action_count(), 6);
    assert_eq!(
        ship.file.weights["actor.weight"].shape,
        vec![6, RECURRENT_UNITS]
    );
    assert_eq!(ship.file.weights["actor.bias"].shape, vec![6]);

    // Round-trip JSON preserves identity and six-action contract.
    let loaded = C3Genome::from_json(&ship.to_json().unwrap()).unwrap();
    assert_eq!(loaded.id(), ship.id());
    assert_eq!(loaded.action_count(), 6);

    // 4-action `infer` rejects a 6-action ship genome, and `infer_ship` rejects a 4-action duck genome.
    let mut obs = observation();
    obs.self_goal[0] = 0.4;
    obs.ship_extras[0] = 0.8; // goal_near_x
    obs.ship_extras[4] = 0.5; // settle_progress
    obs.ship_extras[9] = 1.0; // previous_cannon
    obs.ship_extras[14] = 1.0; // weapons_free
    obs.ship_extras[15] = 0.25; // fire_target_x
    obs.ship_extras[20] = 0.45; // goal_vel_near_x
    obs.ship_extras[21] = -0.35; // goal_vel_near_y
    obs.geometry.cells[10] = [0.5, 0.25];
    obs.objects[0][0] = 1.0;
    assert!(ship.infer(&obs, &mut C3State::default()).is_err());
    let duck = C3Genome::random(77, 0);
    assert!(duck.infer_ship(&obs, &mut C3State::default()).is_err());

    // `infer_ship`, `infer_actions`, and `inspect` agree across all 6 channels.
    let mut s_infer = C3State::default();
    let out = ship.infer_ship(&obs, &mut s_infer).unwrap();
    let mut s_actions = C3State::default();
    let (padded, count) = ship.infer_actions(&obs, &mut s_actions).unwrap();
    assert_eq!(count, 6);
    assert_eq!(padded, out);
    assert_eq!(s_actions, s_infer);

    let mut s_inspect = C3State::default();
    let trace = ship.inspect(&obs, &mut s_inspect).unwrap();
    assert_eq!(trace.action_count, 6);
    assert_eq!(trace.outputs_slice(), &out[..]);
    assert_eq!(s_inspect, s_infer);
    for action in 0..6 {
        let latent = trace.contributions[action]
            .iter()
            .fold(trace.biases[action], |sum, term| sum + term);
        assert!((libm::tanhf(latent) - trace.outputs[action]).abs() < 1e-6);
    }

    // Decodes cleanly through ShipControls with zero invalid flag.
    let decoded = ShipControls::decode(&out, &BodyProfile::ship());
    assert!(!decoded.invalid);

    // Ship-specific extras genuinely influence forward outputs.
    let mut obs_alt = obs.clone();
    obs_alt.ship_extras[15] = -0.9;
    let out_alt = ship.infer_ship(&obs_alt, &mut C3State::default()).unwrap();
    assert_ne!(out, out_alt);
    let mut obs_vel = obs.clone();
    obs_vel.ship_extras[20] = -0.8;
    let out_vel = ship.infer_ship(&obs_vel, &mut C3State::default()).unwrap();
    assert_ne!(out, out_vel);

    // NoGoal and NoPrevCtrl lesions mask ship_extras channels properly.
    let mut obs_nogoal = obs.clone();
    C3Lesion::NoGoal.apply_observation(&mut obs_nogoal);
    assert_eq!(obs_nogoal.ship_extras[0], 0.0);
    assert_eq!(obs_nogoal.ship_extras[4], 0.0);
    assert_eq!(obs_nogoal.ship_extras[14], 0.0);
    assert_eq!(obs_nogoal.ship_extras[15], 0.0);
    assert_eq!(obs_nogoal.ship_extras[20], 0.0);
    assert_eq!(obs_nogoal.ship_extras[21], 0.0);
    let mut obs_noprev = obs.clone();
    C3Lesion::NoPrevCtrl.apply_observation(&mut obs_noprev);
    assert_eq!(obs_noprev.ship_extras[9], 0.0);
    assert_eq!(obs_noprev.ship_extras[10], 0.0);

    // Mutation arms (actor_row, coupled_unit, antithetic pair) and stats work on 6 rows.
    let stats = ship.recurrent_unit_stats();
    assert_eq!(stats.len(), RECURRENT_UNITS);
    assert!(stats.iter().all(|&(_, rms)| rms.is_finite() && rms > 0.0));
    let mut draws = EvolutionDraws::new(77, 1, 0, b"ship-mut");
    let head = ship.mutated_actor_row(&mut draws, 0.1).unwrap();
    assert_eq!(head.action_count(), 6);
    assert_ne!(head.id(), ship.id());
    let coupled = ship.mutated_recurrent_unit(&mut draws, 0.1).unwrap();
    assert_eq!(coupled.action_count(), 6);
    let (plus, minus, eps) = ship.mutated_antithetic_pair(&mut draws, 0.05).unwrap();
    assert_eq!(plus.action_count(), 6);
    assert_eq!(minus.action_count(), 6);
    assert_eq!(eps.len(), ship.parameter_count());
}

#[test]
fn contra_binding_genome_roundtrips_infers_and_masks_indoor_clear_on_no_goal() {
    let model = C3Genome::random_for_binding(42, 0, BrainBinding::contra());
    assert_eq!(model.binding().profile, CONTRA_PROFILE);
    assert_eq!(model.binding().senses, CONTRA_SENSES);
    assert_eq!(model.action_count(), 4);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_contra())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_smb())
            .is_err()
    );

    let mut obs = observation();
    obs.contra_extras = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
    let mut state = C3State::default();
    let out = loaded.infer(&obs, &mut state).unwrap();
    let decoded = engine_common::brain_controls::ContraControls::decode(
        &out,
        &engine_common::brain_controls::BodyProfile::nes_contra(),
    );
    assert!(!decoded.invalid);

    let mut obs_alt = obs.clone();
    obs_alt.contra_extras[6] = 0.0;
    let out_alt = loaded.infer(&obs_alt, &mut C3State::default()).unwrap();
    assert_ne!(out, out_alt);

    let mut obs_nogoal = obs.clone();
    C3Lesion::NoGoal.apply_observation(&mut obs_nogoal);
    assert_eq!(obs_nogoal.contra_extras[10], 0.0);
    assert_eq!(obs_nogoal.contra_extras[6], 1.0);
}

#[test]
fn smb2_binding_genome_roundtrips_infers_and_masks_boss_and_hawkmouth_on_no_goal() {
    let model = C3Genome::random_for_binding(43, 0, BrainBinding::smb2());
    assert_eq!(model.binding().profile, SMB2_PROFILE);
    assert_eq!(model.binding().senses, SMB2_SENSES);
    assert_eq!(model.action_count(), 4);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_smb2())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_contra())
            .is_err()
    );

    let mut obs = observation();
    obs.smb2_extras = [
        1.0, 0.5, 0.25, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.8,
    ];
    let mut state = C3State::default();
    let out = loaded.infer(&obs, &mut state).unwrap();
    let decoded = engine_common::brain_controls::Smb2Controls::decode(
        &out,
        &engine_common::brain_controls::BodyProfile::nes_smb2(),
    );
    assert!(!decoded.invalid);

    let mut obs_alt = obs.clone();
    obs_alt.smb2_extras[0] = 0.0;
    let out_alt = loaded.infer(&obs_alt, &mut C3State::default()).unwrap();
    assert_ne!(out, out_alt);

    let mut obs_nogoal = obs.clone();
    C3Lesion::NoGoal.apply_observation(&mut obs_nogoal);
    assert_eq!(obs_nogoal.smb2_extras[10], 0.0);
    assert_eq!(obs_nogoal.smb2_extras[11], 0.0);
    assert_eq!(obs_nogoal.smb2_extras[0], 1.0);
    assert_eq!(obs_nogoal.smb2_extras[12], 1.0);
}

#[test]
fn bubble_bobble_three_action_genome_roundtrips_infers_inspects_and_lesions() {
    let model = C3Genome::random_for_binding(77, 0, BrainBinding::bubble_bobble());
    assert_eq!(model.binding().profile, BUBBLE_BOBBLE_PROFILE);
    assert_eq!(model.binding().senses, BUBBLE_BOBBLE_SENSES);
    assert_eq!(model.action_count(), 3);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_bubble_bobble())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_smb2())
            .is_err()
    );

    let mut obs = observation();
    obs.bb_extras = [
        1.0, 0.4, 1.0, 0.25, 1.0, 0.0, 1.0, 0.0, 1.0, 0.5, 0.75, 0.2, 1.0, 0.0, 1.0, -0.3, 0.2,
    ];
    let mut state = C3State::default();
    let out = loaded.infer_bubble_bobble(&obs, &mut state).unwrap();
    let decoded = engine_common::brain_controls::BubbleBobbleControls::decode(
        &out,
        &engine_common::brain_controls::BodyProfile::nes_bubble_bobble(),
    );
    assert!(!decoded.invalid);

    let trace = loaded
        .inspect(&obs, &mut C3State::default())
        .expect("3-action inspect");
    assert_eq!(trace.action_count, 3);
    assert_eq!(trace.outputs_slice(), &out);

    let mut obs_alt = obs.clone();
    obs_alt.bb_extras[15] = 0.6;
    let out_alt = loaded
        .infer_bubble_bobble(&obs_alt, &mut C3State::default())
        .unwrap();
    assert_ne!(out, out_alt);

    let mut obs_nogoal = obs.clone();
    C3Lesion::NoGoal.apply_observation(&mut obs_nogoal);
    assert_eq!(obs_nogoal.bb_extras[12], 0.0);
    assert_eq!(obs_nogoal.bb_extras[0], 1.0);
    assert_eq!(obs_nogoal.bb_extras[14], 1.0);
}

#[test]
fn smb3_binding_genome_roundtrips_infers_and_masks_boss_on_no_goal() {
    let model = C3Genome::random_for_binding(91, 0, BrainBinding::smb3());
    assert_eq!(model.binding().profile, SMB3_PROFILE);
    assert_eq!(model.binding().senses, SMB3_SENSES);
    assert_eq!(model.action_count(), 4);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_smb3())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_smb2())
            .is_err()
    );

    let mut obs = observation();
    obs.smb3_extras = [
        1.0, 1.0, 0.0, 0.85, 0.5, 1.0, 0.0, 0.0, 0.0, 0.5, 0.0, 1.0, 0.0, 0.25, 1.0, 0.67, 1.0,
    ];
    let mut state = C3State::default();
    let out = loaded.infer(&obs, &mut state).unwrap();
    let decoded = engine_common::brain_controls::Smb3Controls::decode(
        &out,
        &engine_common::brain_controls::BodyProfile::nes_smb3(),
    );
    assert!(!decoded.invalid);

    let mut obs_alt = obs.clone();
    obs_alt.smb3_extras[3] = 0.0;
    let out_alt = loaded.infer(&obs_alt, &mut C3State::default()).unwrap();
    assert_ne!(out, out_alt);

    let mut obs_nogoal = obs.clone();
    C3Lesion::NoGoal.apply_observation(&mut obs_nogoal);
    assert_eq!(obs_nogoal.smb3_extras[14], 0.0);
    assert_eq!(obs_nogoal.smb3_extras[15], 0.0);
    assert_eq!(obs_nogoal.smb3_extras[1], 1.0);
    assert_eq!(obs_nogoal.smb3_extras[16], 1.0);
}

#[test]
fn life_force_binding_genome_roundtrips_infers_and_masks_boss_on_no_goal() {
    let model = C3Genome::random_for_binding(97, 0, BrainBinding::life_force());
    assert_eq!(model.binding().profile, LIFE_FORCE_PROFILE);
    assert_eq!(model.binding().senses, LIFE_FORCE_SENSES);
    assert_eq!(model.action_count(), 4);
    let bytes = model.to_json().unwrap();
    let loaded = C3Genome::from_json(&bytes).unwrap();
    assert_eq!(loaded.id(), model.id());
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_life_force())
            .is_ok()
    );
    assert!(
        loaded
            .binding()
            .bind(&engine_common::brain_controls::BodyProfile::nes_smb3())
            .is_err()
    );

    let mut obs = observation();
    obs.lf_extras = [
        0.0, 1.0, 0.25, 0.85, 0.5, 1.0, 0.2, 0.5, 1.0, 0.0, 0.5, 0.8, 0.0, 1.0, 0.75, 1.0, 0.1,
        -0.05,
    ];
    let mut state = C3State::default();
    let out = loaded.infer(&obs, &mut state).unwrap();
    let decoded = engine_common::brain_controls::LifeForceControls::decode(
        &out,
        &engine_common::brain_controls::BodyProfile::nes_life_force(),
    );
    assert!(!decoded.invalid);

    let mut obs_alt = obs.clone();
    obs_alt.lf_extras[5] = 0.0;
    let out_alt = loaded.infer(&obs_alt, &mut C3State::default()).unwrap();
    assert_ne!(out, out_alt);

    let mut obs_nogoal = obs.clone();
    // Include both a synthetic Life Force boss weakpoint (`ClockExit`) row and an
    // independent physical hazard (`OtherSolid`) row to verify `NoGoal` masks only the target.
    let exit_col = engine_rapier::world::polar::policy::ObjectKind::ClockExit as usize;
    let solid_col = engine_rapier::world::polar::policy::ObjectKind::OtherSolid as usize;
    obs_nogoal.objects[0][0] = 1.0;
    obs_nogoal.objects[0][exit_col] = 1.0;
    obs_nogoal.objects[0][exit_col + 1] = 0.25;
    obs_nogoal.objects[1][0] = 1.0;
    obs_nogoal.objects[1][solid_col] = 1.0;
    obs_nogoal.objects[1][exit_col + 1] = -0.15;

    let mut obs_without_exit = obs_nogoal.clone();
    obs_without_exit.objects[0] = [0.0; CREATURE_OBJECT_WIDTH];
    let out_nogoal_with_exit = loaded
        .infer_lesioned(&obs_nogoal, &mut C3State::default(), C3Lesion::NoGoal)
        .unwrap();
    let out_nogoal_without_exit = loaded
        .infer_lesioned(&obs_without_exit, &mut C3State::default(), C3Lesion::NoGoal)
        .unwrap();
    assert_eq!(
        out_nogoal_with_exit, out_nogoal_without_exit,
        "NoGoal on Life Force must mask the synthetic ClockExit boss weakpoint row"
    );

    C3Lesion::NoGoal.apply_observation_for_schema(&mut obs_nogoal, SensesSchema::LifeForce);
    assert_eq!(obs_nogoal.lf_extras[13], 0.0);
    assert_eq!(obs_nogoal.lf_extras[14], 0.0);
    assert_eq!(obs_nogoal.lf_extras[5], 1.0);
    assert_eq!(obs_nogoal.lf_extras[15], 1.0);
    assert_eq!(obs_nogoal.objects[0][0], 0.0);
    assert_eq!(obs_nogoal.objects[1][0], 1.0);
}

#[test]
fn no_cells_lesion_ablates_hazard_cells_only_signal() {
    let model = C3Genome::random(55, 0)
        .mutated(
            &mut EvolutionDraws::new(55, 1, 0, b"offspring"),
            400,
            10,
            0.3,
        )
        .unwrap();
    let baseline = observation();
    let mut haz_only = observation();
    haz_only.geometry.hazard_cells = (0..1472)
        .map(|i| if i % 7 == 0 { 1.0 } else { 0.0 })
        .collect();

    let out_base = model
        .infer_lesioned(&baseline, &mut C3State::default(), C3Lesion::None)
        .unwrap();
    let out_haz = model
        .infer_lesioned(&haz_only, &mut C3State::default(), C3Lesion::None)
        .unwrap();
    let out_lesioned = model
        .infer_lesioned(&haz_only, &mut C3State::default(), C3Lesion::NoCells)
        .unwrap();
    assert_ne!(
        out_haz, out_base,
        "non-empty hazard_cells alone must influence C3 v6 outputs"
    );
    assert_eq!(
        out_lesioned, out_base,
        "C3Lesion::NoCells must ablate hazard_cells back to the empty-cells baseline"
    );
}
