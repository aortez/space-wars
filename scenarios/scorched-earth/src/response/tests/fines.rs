use super::*;

fn spent_within_budget(s: &ScorchedState) {
    let r = s.response_report().unwrap();
    assert!(r.fracture >= 0. && r.kinetic >= 0.);
    assert!(r.fracture + r.kinetic <= r.work + 0.001);
    assert!(r.pulverized <= r.released);
    let d = s.dust_report().unwrap();
    assert_eq!(
        d.packets,
        (d.produced_cells + d.initial_cells - d.packed_cells) as usize * dust::PER_CELL
    );
    s.audit().unwrap();
}

#[test]
fn a_packed_cell_on_the_bank_becomes_a_real_surface_that_can_break_again() {
    let mut s = ready(Landscape::Bank);
    for tick in 0..420 {
        step(&mut s, tick == 0, 0.);
        if s.dust_report().unwrap().packed_cells > 0 {
            break;
        }
    }
    spent_within_budget(&s);
    let d = s.dust_report().unwrap();
    assert!(d.packed_cells > 0 && d.reopened_cells == 0);
    let &(x, y) = s.response.as_ref().unwrap().dust.deposits.first().unwrap();
    let cell = CellCoord::new(x, y);
    let point = s.terrain[0].terrain.cell_center(cell);
    // The rebuilt floor is present in the next spatial query and carries
    // ordinary dirt. Isolate that contact from any clods passing above.
    step(&mut s, false, 0.);
    let ray = s
        .physics
        .cast_ray_keeping(
            point + Vec2::Y,
            -Vec2::Y,
            RayCastOptions {
                max_distance: 1.,
                ..Default::default()
            },
            |id| id.entity == s.placement.ground(),
        )
        .unwrap();
    let body = s.physics.collider_body(ray.collider).unwrap();
    let contact = ContactPoint {
        position: ray.point,
        normal: ray.normal,
    };
    s.duel.displace(&mut s.physics, body, contact, 500.);
    assert_eq!(
        s.terrain[0].terrain.cell(cell).unwrap().material,
        MaterialId::VOID
    );
    assert_eq!(s.dust_report().unwrap().reopened_cells, 1);
    spent_within_budget(&s);
}

#[test]
fn the_bank_can_be_reopened_with_ordinary_controls() {
    let mut s = ready(Landscape::Bank);
    for tick in 0..380 {
        if tick == 315 {
            let d = s.dust_report().unwrap();
            assert!(d.packed_cells > 0 && d.reopened_cells == 0);
            spent_within_budget(&s);
        }
        // Replay the two taps and held controls. Nothing edits the pile or
        // selects the target after the first shot.
        let action = ScorchedAction::Controls(Controls {
            fire: matches!(tick, 0 | 315),
            aim: if (254..284).contains(&tick) { -1. } else { 0. },
            power: if (254..288).contains(&tick) { -1. } else { 0. },
            ..Default::default()
        })
        .encode();
        ScorchedScenario::step(
            &mut s,
            &[action],
            Duration::from_secs_f64(1. / FIXED_HZ as f64),
        );
    }
    assert_eq!(s.impacts, 2);
    assert!(s.dust_report().unwrap().reopened_cells > 0);
    spent_within_budget(&s);
}

#[test]
fn replays_include_settling_and_a_second_shot_lifts_old_dirt() {
    let mut s = ready(Landscape::Bank);
    for i in 0..315 {
        step(&mut s, i == 0, 0.);
    }
    let before = s.dust_report().unwrap();
    assert!(before.resting > 100);
    let mut replay = s.clone();
    let hash = s.observation_hash();
    let _ = ScorchedScenario::render_frame(&s);
    ScorchedScenario::step(&mut s, &[], Duration::ZERO);
    assert_eq!(hash, s.observation_hash());
    for i in 0..180 {
        step(&mut s, i == 0, 0.);
        step(&mut replay, i == 0, 0.);
    }
    let after = s.dust_report().unwrap();
    assert_eq!(s.impacts, 2);
    assert!(after.produced_cells > before.produced_cells);
    assert!(after.relifted > before.relifted);
    assert_eq!(s.observation_hash(), replay.observation_hash());
    spent_within_budget(&s);
}

#[test]
fn coarse_comparison_is_optional_and_resets_cannot_leak_dust() {
    assert!(
        ScorchedState::new(Default::default(), 7)
            .dust_report()
            .is_none()
    );
    let mut s = ready(Landscape::Bank);
    first_hit(&mut s);
    s.command(Command::Barrage);
    for _ in 0..90 {
        step(&mut s, false, 0.);
    }
    first_hit(&mut s);
    assert_eq!(s.dust_report(), Some(DustReport::default()));
    assert_eq!(s.loose.len(), s.response_report().unwrap().released);
    s.command(Command::Demo);
    assert_eq!(s.dust_report(), Some(DustReport::default()));
    s.command(Command::Barrage);
    assert!(s.dust_report().unwrap().enabled);
    assert_eq!(s.loose_cells(), 0);
    s.audit().unwrap();
}

#[test]
fn only_the_most_strained_cells_split_and_a_full_pool_leaves_whole_grains() {
    let mut s = ready(Landscape::Bank);
    first_hit(&mut s);
    let r = s.response_report().unwrap();
    assert!(r.pulverized > 0 && r.pulverized < r.released);
    assert_eq!(r.released, s.loose.len() + r.pulverized);
    assert_eq!(
        s.dust_report().unwrap().packets,
        r.pulverized * dust::PER_CELL
    );
    spent_within_budget(&s);
    let field = Landscape::Bank.terrain();
    let entry = CellCoord::new(FIELD_WIDTH as i32 / 2 - 7, FIELD_HEIGHT as i32 / 2);
    let solve = |room| pulse::solve(&field, entry, -Vec2::X, r.work, room, &mut []);
    let full = solve(Some(0));
    let limited = solve(Some(1));
    let off = solve(None);
    assert_eq!(limited.kicks.iter().filter(|k| k.fine).count(), 1);
    assert_eq!(full.limited, limited.limited + 1);
    assert_eq!(full.limited, r.pulverized);
    assert_eq!(full.edits, off.edits);
    assert_eq!(full.fracture, off.fracture);
    assert_eq!(limited.edits, off.edits);
    assert!(limited.fracture > full.fracture);
    assert!(full.kicks.iter().all(|k| !k.fine));
}

#[test]
fn an_id_conflict_inside_the_fine_range_refuses_every_edit() {
    let mut s = ready(Landscape::Bank);
    let before = (s.next_id, s.terrain[0].terrain.hash(), s.audit().unwrap());
    let id = BodyId::new(PhysicsId::new(s.next_id + 80), BodyRole::PRIMARY);
    assert!(s.physics.insert_body(
        id,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[]
    ));
    first_hit(&mut s);
    assert!(s.response_report().unwrap().refused);
    assert_eq!(s.dust_report().unwrap().produced_cells, 0);
    assert_eq!(
        (s.next_id, s.terrain[0].terrain.hash(), s.audit().unwrap()),
        before
    );
    assert!(s.physics.motion(id).is_some());
}

#[test]
fn a_clod_transmits_compression_only_while_touching_the_field() {
    let mut s = ready(Landscape::Bank);
    first_hit(&mut s);
    let grain = s.loose.iter().next().unwrap().clone();
    for touching in [false, true] {
        let mut test = s.clone();
        let world = &mut test.physics;
        let at = Vec2::new(-27., if touching { -4.52 } else { -3.52 });
        assert!(world.set_pose(grain.body(), at, 0., true));
        assert!(world.set_velocity(grain.body(), Vec2::ZERO, 0., true));
        for _ in 0..12 {
            world.step(DT);
        }
        let point = world.motion(grain.body()).unwrap().position + Vec2::Y * grain.radius();
        let contact = ContactPoint {
            position: point,
            normal: Vec2::Y,
        };
        let before = test.duel.terrain[0].terrain.hash();
        test.duel.displace(world, grain.body(), contact, 500.);
        let r = test.response_report().unwrap();
        assert_eq!(r.transmitted > 0., touching);
        assert_eq!(before != test.terrain[0].terrain.hash(), touching);
        assert!(
            r.kinetic + r.fracture
                <= r.transmitted
                    + (r.work - r.transmitted) * (1. - engine_material::ROCK.damping)
                    + 0.001
        );
        spent_within_budget(&test);
    }
}

#[test]
fn the_same_layer_is_lifted_by_the_connected_bank_but_not_across_the_cut() {
    let mut inputs = Vec::new();
    for scene in [Landscape::Bank, Landscape::Split] {
        let mut s = ScorchedState::terrain_trial(scene, 7);
        let initial = s.audit().unwrap().initial;
        s.command(Command::Strength);
        for _ in 0..90 {
            step(&mut s, false, 0.);
        }
        assert_eq!(s.audit().unwrap().initial, initial + 1);
        assert_eq!(s.dust_report().unwrap().resting, dust::PER_CELL);
        let strip = |s: &ScorchedState| {
            s.response
                .as_ref()
                .unwrap()
                .dust
                .packets
                .iter()
                .filter(|p| p.on_starting_strip)
                .map(|p| s.physics.motion(p.grain.body()).unwrap().position)
                .collect::<Vec<_>>()
        };
        let original = strip(&s);
        let field = s.terrain[0].terrain.clone();
        first_hit(&mut s);
        let hit = s.response_report().unwrap();
        inputs.push((s.flashes.last().unwrap().0, hit.work, original.clone()));
        let connected = scene == Landscape::Bank;
        assert_eq!(hit.shaken > 0, connected);
        assert_eq!(hit.crest_shaken, hit.shaken);
        assert_eq!(hit.shaken as u64, s.dust_report().unwrap().relifted);
        spent_within_budget(&s);
        let mut height = 0f32;
        for _ in 0..60 {
            step(&mut s, false, 0.);
            for (p, q) in strip(&s).iter().zip(&original) {
                height = height.max(p.y - q.y);
            }
        }
        if connected {
            assert!(height > 0.05);
        } else {
            assert!(height < 0.001);
        }
        for p in original {
            let c = field.local_to_cell(p - Vec2::Y * 0.15).unwrap();
            assert_eq!(s.terrain[0].terrain.cell(c).unwrap().material, DIRT);
        }
        assert!(
            s.response
                .as_ref()
                .unwrap()
                .dust
                .packets
                .iter()
                .filter(|p| p.on_starting_strip)
                .all(|p| p.resting())
        );
        spent_within_budget(&s);
    }
    assert_eq!(inputs[0], inputs[1]);
}
