//! Physical interactions between Crows (scripted flocks, C3 neural flocks, and
//! player Joust crows) and Tanks sharing the Clock arena.
use super::*;
use crate::GridCell;
use crate::arena::{Owner, ids::canonical};
use crate::crow::{Phase as CrowPhase, body::crow as crow_body};
use crate::player::ClockCrowInput;
use scenario_scorched_earth::host::{SCENERY, SHELL};

fn tick_until(
    state: &mut ClockState,
    max_ticks: usize,
    mut cond: impl FnMut(&ClockState) -> bool,
) -> bool {
    for _ in 0..max_ticks {
        if cond(state) {
            return true;
        }
        tick(state);
    }
    cond(state)
}

fn assert_clean_contact_diagnostics(state: &ClockState) {
    let diag = tanks(state).duel.contact_diagnostics();
    assert_eq!(
        diag.rejected_batches, 0,
        "rejected contact batches: {diag:?}"
    );
    assert_eq!(
        diag.refused_bindings, 0,
        "refused contact bindings: {diag:?}"
    );
    assert_eq!(diag.unpriced, 0, "unpriced tank contacts: {diag:?}");
}

#[test]
fn crow_and_tanks_coexist_in_both_orders_without_duplicate_perch_bodies() {
    // 1. Crow first, then Tanks.
    let mut state = ready(16.0 / 9.0, 7, ClockTimeFormat::TwentyFourHour);
    assert!(state.preview_crows(2));
    assert!(
        tick_until(&mut state, 400, |s| {
            s.crow_states()
                .iter()
                .any(|c| c.phase == CrowPhase::Perched)
        }),
        "at least one crow should perch before Tanks starts"
    );
    assert_eq!(state.event_blocked_by_arena(ClockEventKind::Tanks), None);
    assert!(!state.event_blocked_by_crow(ClockEventKind::Tanks));

    state.preview_event(ClockEventKind::Tanks);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
    assert!(state.arena.holds(Owner::Crow));
    assert!(state.arena.holds(Owner::Event(ClockEventKind::Tanks)));
    assert!(!state.crow_ground_available());

    for _ in 0..15 {
        tick(&mut state);
    }

    // B1: While TANKS_DIGITS is live, ZERO CROW_PERCHES bodies exist (the
    // single physical TANKS_DIGITS face holds scripted crows directly), and a
    // shell ray aimed at a perched top digit cell hits TANKS_DIGITS.
    let world = state.arena.world().expect("arena world");
    assert!(world.contains_entity(digits::BODY));
    for entity in canonical::CROW_PERCHES.clone() {
        assert!(
            !world.contains_entity(PhysicsId::new(entity)),
            "CROW_PERCHES entity {entity} must be cleared while TANKS_DIGITS is live"
        );
    }
    let perched = state
        .crow_states()
        .into_iter()
        .find(|c| c.phase == CrowPhase::Perched)
        .expect("at least one perched crow");
    let [slot, cx, cy] = perched.target.expect("perched digit cell");
    let layout = tanks(&state).layout;
    let cell_center = layout.slot_cell_center(
        usize::from(slot),
        GridCell {
            x: cx as i8,
            y: cy as i8,
        },
    );
    let hit = world
        .cast_ray(
            cell_center - Vec2::Y * (layout.pitch * 2.0),
            Vec2::Y,
            RayCastOptions {
                max_distance: layout.pitch * 3.0,
                collision_groups: CollisionGroups::new(SHELL, !(SCENERY | SHELL)),
                ..Default::default()
            },
        )
        .expect("shell ray must strike standing digit cell");
    assert_eq!(
        hit.collider.entity,
        digits::BODY,
        "shell ray aimed at perched digit cell must hit TANKS_DIGITS"
    );
    assert_clean_contact_diagnostics(&state);

    // 2. Tanks first, then Crow; verify clean independent teardown.
    let mut state2 = ready(16.0 / 9.0, 11, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state2);
    assert!(!state2.event_blocked_by_tanks(ClockEventKind::Crow));
    assert_eq!(state2.event_blocked_by_arena(ClockEventKind::Crow), None);
    assert!(state2.preview_crows(2));
    assert!(state2.arena.holds(Owner::Crow));
    assert!(state2.arena.holds(Owner::Event(ClockEventKind::Tanks)));

    for _ in 0..60 {
        tick(&mut state2);
    }
    state2.finish_crow_visit();
    assert!(!state2.arena.holds(Owner::Crow));
    assert!(state2.arena.holds(Owner::Event(ClockEventKind::Tanks)));
    assert_clean_contact_diagnostics(&state2);
}

#[test]
fn loose_block_digit_impact_is_identical_with_and_without_perched_crow() {
    // B1 regression: a 7 m/s loose block striking a standing top digit cell
    // must deliver the exact same contact impulse and detach the exact same
    // cell whether or not a scripted crow is perched on the face.
    let measure = |with_crow: bool| -> (f32, u32) {
        let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
        start_fighting(&mut state);
        to_the_first_face_hit(&mut state);
        let block_id = tanks(&state).damage.blocks()[0].1;
        {
            let duel = &mut event(&mut state).duel;
            duel.set_firing(false);
            duel.set_driving(false);
        }
        while tanks(&state).duel.active_shells() > 0 {
            tick(&mut state);
        }
        if with_crow {
            assert!(state.preview_crows(1));
            assert!(
                tick_until(&mut state, 450, |s| {
                    s.crow_state()
                        .is_some_and(|c| c.phase == CrowPhase::Perched)
                }),
                "crow should perch on the face"
            );
        }
        // Pick an undamaged digit's top-most standing cell (not the one the
        // crow sits on if present) and slam the loose block straight down into
        // it at 7 m/s.
        let layout = tanks(&state).layout;
        let standing = tanks(&state).standing_cells();
        let crow_slot = state
            .crow_state()
            .and_then(|c| c.target)
            .map(|[slot, _, _]| usize::from(slot));
        let (target_slot, target_cell) = (0..DIGIT_SLOT_COUNT)
            .filter(|slot| standing[*slot].is_none() && Some(*slot) != crow_slot)
            .find_map(|slot| {
                let mut best: Option<GridCell> = None;
                for seg in state
                    .segments()
                    .iter()
                    .filter(|s| s.lit && usize::from(s.id.digit_slot) == slot)
                {
                    for cell in seg.cells() {
                        if best.is_none_or(|b| cell.y > b.y) {
                            best = Some(cell);
                        }
                    }
                }
                best.map(|cell| (slot, cell))
            })
            .expect("undamaged standing digit cell");
        let cell_center = layout.slot_cell_center(target_slot, target_cell);
        let side = 2.0 * crate::digit_surfaces::CELL_HALF * layout.pitch;
        let knocked_before = tanks(&state).damage.knocked_loose();
        {
            let world = state.arena.held_mut(OWNER).unwrap();
            assert!(world.set_pose(
                block_id,
                cell_center + Vec2::new(0.0, side + 0.15),
                0.0,
                true
            ));
            assert!(world.set_velocity(block_id, Vec2::new(0.0, -7.0), 0.0, true));
        }
        let mut max_impulse = 0.0f32;
        for _ in 0..8 {
            tick(&mut state);
            let world = state.arena.world().unwrap();
            for contact in world.contact_events() {
                if (contact.collider_a.entity == digits::BODY
                    && contact.collider_b.entity == block_id.entity)
                    || (contact.collider_b.entity == digits::BODY
                        && contact.collider_a.entity == block_id.entity)
                {
                    max_impulse = max_impulse.max(contact.impulse_magnitude);
                }
            }
        }
        let detached = tanks(&state).damage.knocked_loose() - knocked_before;
        assert_clean_contact_diagnostics(&state);
        (max_impulse, detached)
    };

    let (imp_no_crow, det_no_crow) = measure(false);
    let (imp_with_crow, det_with_crow) = measure(true);
    assert!(
        imp_no_crow > 180.0 && det_no_crow >= 1,
        "baseline 7 m/s block impact should exceed RAM_IMPULSE and detach cell (imp={imp_no_crow:.2}, det={det_no_crow})"
    );
    assert_eq!(
        det_with_crow, det_no_crow,
        "B1: perched crow must not alter loose-block digit detachment (without={det_no_crow}, with={det_with_crow})"
    );
    assert!(
        (imp_with_crow - imp_no_crow).abs() < 1.0,
        "B1: perched crow must not split digit contact impulse (without={imp_no_crow:.2}, with={imp_with_crow:.2})"
    );
}

#[test]
fn damaged_digit_preserves_unaffected_perches_and_evicts_only_detached_support() {
    // B2 regression: knocking loose a distant cell at the bottom of the same
    // digit (>10 m below a perched crow) must keep the crow's intact top perch
    // alive; detaching the supporting cell itself must immediately evict it.
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    assert!(state.preview_crows(1));
    assert!(
        tick_until(&mut state, 450, |s| {
            s.crow_state()
                .is_some_and(|c| c.phase == CrowPhase::Perched)
        }),
        "crow should perch on a digit during Tanks"
    );
    let perched = state.crow_state().unwrap();
    let [slot, cx, cy] = perched.target.expect("perched on digit cell");
    let layout = tanks(&state).layout;
    let top_center = layout.slot_cell_center(
        usize::from(slot),
        GridCell {
            x: cx as i8,
            y: cy as i8,
        },
    );

    // Find a lit cell on the SAME digit that is > 12 m below the perched crow.
    let far_cell = state
        .segments()
        .iter()
        .filter(|s| s.lit && s.id.digit_slot == slot)
        .flat_map(|s| s.cells())
        .find(|cell| {
            let c = layout.slot_cell_center(usize::from(slot), *cell);
            c.distance_to(top_center) > 12.0
        })
        .expect("lit cell >12m away on same digit");
    let far_center = layout.slot_cell_center(usize::from(slot), far_cell);
    let escapes_before = perched.escapes;

    {
        let ClockState {
            active_event,
            arena,
            segments,
            surfaces,
            ..
        } = &mut state;
        let ActiveEvent::Tanks(tanks_ev) = active_event.as_mut().unwrap() else {
            panic!("expected Tanks");
        };
        let world = arena.held_mut(OWNER).unwrap();
        tanks_ev.damage.knock_loose(
            world,
            layout,
            segments,
            surfaces,
            far_center,
            Vec2::new(6.0, -4.0),
        );
    }
    assert!(
        tanks(&state).damage.knocked_loose() > 0,
        "far bottom cell should detach"
    );
    // Unaffected top perch must still be published by scene_digit_perches!
    let slot_perches = state.scene_digit_perches(usize::from(slot));
    assert!(
        slot_perches
            .iter()
            .any(|p| (p.x - top_center.x).abs() < 0.1),
        "B2: undamaged top cell on damaged digit must stay in scene_digit_perches: {slot_perches:?}"
    );
    for _ in 0..5 {
        tick(&mut state);
    }
    let still_perched = state
        .crow_state()
        .expect("crow must remain present after distant cell loss");
    assert_eq!(
        still_perched.phase,
        CrowPhase::Perched,
        "B2: crow must remain perched when only a distant cell (>12m away) on its digit detaches"
    );
    assert_eq!(still_perched.escapes, escapes_before);

    // Now detach the crow's OWN supporting top cell: crow must immediately evict!
    {
        let ClockState {
            active_event,
            arena,
            segments,
            surfaces,
            ..
        } = &mut state;
        let ActiveEvent::Tanks(tanks_ev) = active_event.as_mut().unwrap() else {
            panic!("expected Tanks");
        };
        let world = arena.held_mut(OWNER).unwrap();
        tanks_ev.damage.knock_loose(
            world,
            layout,
            segments,
            surfaces,
            top_center,
            Vec2::new(6.0, 6.0),
        );
    }
    tick(&mut state);
    let evicted = state
        .crow_state()
        .expect("evicted crow must remain present in flight");
    assert_ne!(
        evicted.phase,
        CrowPhase::Perched,
        "crow must immediately leave perch when its own supporting cell detaches"
    );
    assert!(evicted.escapes > escapes_before);
}

#[test]
fn real_nearby_shell_blast_knocks_perched_crow_while_out_of_range_blast_does_not() {
    // N2 regression: verify radial blast knockback directly with INTACT digit
    // support (no cell detachment!), plus an out-of-range control.
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    assert!(state.preview_crows(1));
    assert!(
        tick_until(&mut state, 450, |s| {
            s.crow_state()
                .is_some_and(|c| c.phase == CrowPhase::Perched)
        }),
        "crow should perch on intact digit"
    );
    let perched = state.crow_state().unwrap();
    let crow_pos = Vec2::new(
        perched.position_milli[0] as f32 / 1000.0,
        perched.position_milli[1] as f32 / 1000.0,
    );
    let crow_id = crow_body(0).id();

    // 1. Out-of-range blast control (20 m away > 10 m blast reach): must NOT
    //    disturb the perched crow.
    let far_burst = crow_pos + Vec2::new(0.0, -20.0);
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        knock_crows_from_impact(world, far_burst, Vec2::Y, PhysicsId::new(999_999), 1.0);
        // Step crow observation without overwriting the just-applied impulse.
        let env = crate::crow::Environment {
            water: None,
            treetops: [None; crate::evergreen::MAX_TREES],
            ground_available: false,
            claimed: crate::crow::Claimed::default(),
            spider: None,
        };
        let standing = state.active_tanks_standing();
        let kind = state.event_kind();
        let ClockState {
            crow_visit,
            segments,
            arena,
            ..
        } = &mut state;
        let world = arena.held_mut(Owner::Crow).unwrap();
        let finished = crow_visit
            .as_mut()
            .unwrap()
            .step(segments, kind, standing, env, world);
        assert!(!finished);
    }
    let after_far = state.crow_state().expect("crow present after far blast");
    assert_eq!(after_far.phase, CrowPhase::Perched);
    assert_eq!(after_far.escapes, perched.escapes);

    // 2. Real in-range nearby blast (3.5 m below the perched crow, NO cell
    //    detached): must physically shove and startle the crow off its intact
    //    perch and carry knockback momentum into subsequent ticks!
    // Drive the crow once so `last_driven_velocity` is recorded just as in a
    // real tick, then apply the nearby blast impulse and run crow.step.
    tick(&mut state);
    let pre = state.crow_state().expect("still perched");
    assert_eq!(pre.phase, CrowPhase::Perched);
    let near_burst = Vec2::new(
        pre.position_milli[0] as f32 / 1000.0,
        pre.position_milli[1] as f32 / 1000.0 - 3.5,
    );
    let post_blast_speed = {
        let standing = state.active_tanks_standing();
        let kind = state.event_kind();
        let ClockState {
            crow_visit,
            segments,
            arena,
            ..
        } = &mut state;
        let world = arena.held_mut(Owner::Crow).unwrap();
        crow_visit
            .as_mut()
            .unwrap()
            .drive(world, segments, kind, standing);
        knock_crows_from_impact(world, near_burst, Vec2::new(0.0, 20.0), digits::BODY, 1.0);
        let speed = world.motion(crow_id).unwrap().linear_velocity.length();
        let env = crate::crow::Environment {
            water: None,
            treetops: [None; crate::evergreen::MAX_TREES],
            ground_available: false,
            claimed: crate::crow::Claimed::default(),
            spider: None,
        };
        let finished = crow_visit
            .as_mut()
            .unwrap()
            .step(segments, kind, standing, env, world);
        assert!(!finished);
        speed
    };
    assert!(
        post_blast_speed >= 10.0,
        "N2: nearby radial blast must impart strong shove (got {post_blast_speed:.2} m/s)"
    );
    let after_near = state
        .crow_state()
        .expect("crow must remain present after nearby blast");
    assert_eq!(
        after_near.phase,
        CrowPhase::Flying,
        "N2: nearby blast with intact support must startle perched crow into flight"
    );
    assert!(after_near.escapes > pre.escapes);
    // Keep stepping and verify recovery without disappearing.
    for _ in 0..30 {
        tick(&mut state);
    }
    assert!(
        state.crow_state().is_some(),
        "crow should remain alive and recovering after nearby blast"
    );
}

#[test]
fn direct_shell_hit_detonates_on_tough_crow_knocks_it_tumbling_and_it_recovers() {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    assert!(state.preview_crows(1));

    // Wait for a live fired cannon shell in flight.
    let shell = loop {
        tick(&mut state);
        if let Some(shot) = tanks(&state).duel.shells().find(|s| s.age >= 10) {
            break shot;
        }
    };

    // Place the live crow right in front of the shell's trajectory so the real
    // shell collides with and detonates on the crow in the next 1-2 ticks.
    let crow_id = crow_body(0).id();
    let aim = shell.velocity.normalized();
    let pitch = tanks(&state).layout.pitch;
    let radius = pitch * crate::crow::body::RADIUS_PITCH;
    let intercept = shell.position + aim * (radius + 1.2 * shell.velocity.length() / 60.0);
    let feet = Vec2::new(intercept.x, intercept.y - radius);
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(crow_id, feet, 0.0, true));
        assert!(world.set_velocity(crow_id, Vec2::ZERO, 0.0, true));
    }

    let escapes_before = state.crow_state().expect("crow").escapes;
    let mut hit_crow = false;
    let mut post_hit_speed = 0.0f32;
    for _ in 0..8 {
        tick(&mut state);
        if tanks(&state)
            .duel
            .impacts()
            .iter()
            .any(|imp| imp.collider.entity == crow_id.entity)
        {
            hit_crow = true;
            if let Some(motion) = state.arena.world().and_then(|w| w.motion(crow_id)) {
                post_hit_speed = motion.linear_velocity.length();
            }
            break;
        }
    }
    assert!(
        hit_crow,
        "live cannon shell should collide with and detonate on the crow"
    );
    assert!(
        post_hit_speed >= 15.0,
        "direct shell hit must knock the tough crow hard (got speed {post_hit_speed:.2} m/s)"
    );
    let after_hit = state
        .crow_state()
        .expect("tough crow survives direct shell hit");
    assert!(
        after_hit.escapes > escapes_before,
        "shell hit must register an escape/startle (before={escapes_before}, after={})",
        after_hit.escapes
    );

    let mut carried_momentum = false;
    for step_idx in 0..90 {
        tick(&mut state);
        if let Some(motion) = state.arena.world().and_then(|w| w.motion(crow_id)) {
            assert!(
                motion.position.x.is_finite() && motion.position.y.is_finite(),
                "crow position must stay finite after shell hit"
            );
            if step_idx == 5 && motion.linear_velocity.length() > 6.0 {
                carried_momentum = true;
            }
        }
    }
    assert!(
        carried_momentum,
        "crow must carry knockback momentum across multiple tumble ticks"
    );
    assert!(
        state.crow_state().is_some(),
        "tough crow must remain present and recover after shell tumble"
    );
    assert_clean_contact_diagnostics(&state);
}

#[test]
fn knock_across_leave_deadline_transitions_to_leaving_without_losing_momentum() {
    // N1 regression: a crow knocked right before `leave_deadline` must still
    // enter `Phase::Leaving` on the exact tick `age >= leave_deadline` during
    // tumble, without waiting 22 extra ticks or discarding its knockback
    // velocity.
    let mut state = ready(16.0 / 9.0, 9, ClockTimeFormat::TwentyFourHour);
    assert!(state.preview_crows(1));
    assert!(
        tick_until(&mut state, 400, |s| {
            s.crow_state()
                .is_some_and(|c| c.phase == CrowPhase::Perched)
        }),
        "crow should perch before deadline test"
    );
    let pre = state.crow_state().expect("crow present before deadline");
    let deadline = pre.age_ticks + 5;
    state
        .crow_visit
        .as_mut()
        .unwrap()
        .set_test_leave_deadline(0, deadline);

    // Apply a shell-strength knock 5 ticks before `leave_deadline`.
    let crow_id = crow_body(0).id();
    let standing = state.active_tanks_standing();
    let kind = state.event_kind();
    {
        let ClockState {
            crow_visit,
            segments,
            arena,
            ..
        } = &mut state;
        let world = arena.held_mut(Owner::Crow).unwrap();
        crow_visit
            .as_mut()
            .unwrap()
            .drive(world, segments, kind, standing);
        world.apply_velocity_delta(crow_id, Vec2::new(22.0, 10.0), true);
        let env = crate::crow::Environment {
            water: None,
            treetops: [None; crate::evergreen::MAX_TREES],
            ground_available: true,
            claimed: crate::crow::Claimed::default(),
            spider: None,
        };
        let finished = crow_visit
            .as_mut()
            .unwrap()
            .step(segments, kind, standing, env, world);
        assert!(!finished);
    }

    // Step across `deadline` while still inside the 22-tick knock tumble!
    let mut checked_deadline = false;
    for _ in 0..10 {
        ClockScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
        if let Some(c) = state.crow_state()
            && c.age_ticks >= deadline
        {
            assert_eq!(
                c.phase,
                CrowPhase::Leaving,
                "N1: crow tumbling across leave_deadline must enter Leaving immediately at age {}",
                c.age_ticks
            );
            let vel = state
                .arena
                .world()
                .and_then(|w| w.motion(crow_id))
                .expect("crow body")
                .linear_velocity;
            assert!(
                vel.length() > 8.0,
                "N1: transitioning to Leaving mid-tumble must preserve momentum (vel={vel:?})"
            );
            checked_deadline = true;
            break;
        }
    }
    assert!(checked_deadline, "N1: must reach leave_deadline mid-tumble");
    for _ in 0..400 {
        if state.crow_state().is_none() {
            break;
        }
        ClockScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
    }
    assert!(
        state.crow_state().is_none(),
        "N1: crow knocked across deadline must depart cleanly"
    );
}

#[test]
fn neural_flock_drops_floor_stages_on_tanks_and_crow_state_works() {
    // B3 + S2 regression: a C3 neural flock that planned an autonomous floor
    // peck before Tanks starts must drop floor stages immediately when Tanks
    // starts (so no crow tries to peck 10 m underground), and `crow_state()`
    // must work cleanly without panicking on neural flocks.
    let mut chosen = None;
    for seed in 1u64..80 {
        let mut s = ready(16.0 / 9.0, seed, ClockTimeFormat::TwentyFourHour);
        assert!(s.preview_crows(2));
        assert!(s.claim_crow_visit_for_brain());
        // S2: `crow_state()` must not panic on a neural flock!
        assert!(
            s.crow_state().is_some(),
            "S2: crow_state() must return member diagnostics for neural flocks"
        );
        let has_floor_stage = (0..2).any(|m| {
            s.crow_scene_kinematics(m)
                .and_then(|(_, _, _, goal)| goal)
                .is_some_and(|(label, _)| label == "peck")
        }) || (0..2).any(|m| {
            // Check upcoming stages via stepping until floor or peeking via goal
            let mut probe = ready(16.0 / 9.0, seed, ClockTimeFormat::TwentyFourHour);
            probe.preview_crows(2);
            probe.claim_crow_visit_for_brain();
            probe
                .crow_visit
                .as_ref()
                .unwrap()
                .has_autonomous_floor_stage(m)
        });
        if has_floor_stage {
            chosen = Some(s);
            break;
        }
    }
    let mut state = chosen.expect("expected a neural flock seed with an autonomous floor stage");
    assert!(
        (0..2).any(|m| state
            .crow_visit
            .as_ref()
            .unwrap()
            .has_autonomous_floor_stage(m)),
        "precondition: neural flock has floor stage before Tanks"
    );

    // Start Tanks beside the neural flock!
    state.preview_event(ClockEventKind::Tanks);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
    tick(&mut state);
    for m in 0..2 {
        assert!(
            !state
                .crow_visit
                .as_ref()
                .unwrap()
                .has_autonomous_floor_stage(m),
            "B3: neural member {m} must drop autonomous floor stages once Tanks starts"
        );
    }
    // B3: `scene_ground_y_at` resolves onto live raised Tanks hills once raised.
    assert!(
        tick_until(&mut state, 400, |s| {
            s.event_phase() == Some(EventPhase::Fighting)
        }),
        "Tanks should reach Fighting beside neural flock"
    );
    let hill_y = state
        .scene_ground_y_at(0.0)
        .expect("hill surface at x=0 during Tanks");
    assert!(
        hill_y > state.scene_floor_y() + 1.0,
        "B3: scene_ground_y_at(0.0) must return raised hill height (got {hill_y:.2}, floor_y={:.2})",
        state.scene_floor_y()
    );
    assert_clean_contact_diagnostics(&state);
}

#[test]
fn low_ground_crow_does_not_block_tanks_and_lifts_off_from_rising_hills() {
    let mut state = ready(16.0 / 9.0, 5, ClockTimeFormat::TwentyFourHour);
    assert!(state.preview_crows(1));
    tick(&mut state);

    let layout = Layout::new(state.aspect_ratio());
    let crow_id = crow_body(0).id();
    {
        let world = state.arena.held_mut(Owner::Crow).unwrap();
        assert!(world.set_pose(crow_id, Vec2::new(-10.0, layout.floor_y + 1.0), 0.0, true));
        assert!(world.set_velocity(crow_id, Vec2::ZERO, 0.0, true));
    }

    assert_eq!(state.event_blocked_by_arena(ClockEventKind::Tanks), None);
    state.preview_event(ClockEventKind::Tanks);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
    assert!(!state.crow_ground_available());

    for _ in 0..140 {
        tick(&mut state);
    }
    let crow = state.crow_state().expect("crow must remain present");
    let y = crow.position_milli[1] as f32 / 1000.0;
    assert!(
        y > layout.floor_y + 5.0,
        "crow should lift clear of Tanks' rising hills (y={y:.2}, floor_y={:.2})",
        layout.floor_y
    );
}

#[test]
fn player_joust_crow_coexists_with_tanks_preserves_overspeed_and_countersteers_faster_than_coast() {
    // N2 + N3 regression: Joust crow reuses TANKS_DIGITS, preserves horizontal
    // overspeed above normal air cap (~26 m/s) while steering, and weak
    // opposing countersteering slows strictly faster than neutral coasting.
    let step_joust = |move_x_milli: i16| -> f32 {
        let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
        start_fighting(&mut state);
        event(&mut state).duel.set_firing(false);
        ClockScenario::step(
            &mut state,
            &[ClockAction::toggle_player_crow(1)],
            Duration::ZERO,
        );
        let (session_id, seat) = state.player_crow_session().expect("player crow active");
        tick(&mut state);
        let world = state.arena.world().expect("arena world");
        assert!(world.contains_entity(digits::BODY));
        assert!(
            !world.contains_entity(PhysicsId::new(canonical::CROW_DIGITS.start)),
            "Joust crow must not duplicate TANKS_DIGITS"
        );
        let crow_id = crate::crow::body::joust_crow().id();
        let mid = Vec2::new(0.0, Layout::new(state.aspect_ratio()).floor_y + 22.0);
        // Launch into clear air at 40 m/s horizontal overspeed (well above the
        // ~26 m/s normal Joust air cap) and step one tick of Joust control.
        {
            let ClockState {
                player_crow, arena, ..
            } = &mut state;
            let world = arena.held_mut(OWNER).unwrap();
            assert!(world.set_pose(crow_id, mid, 0.0, true));
            assert!(world.set_velocity(crow_id, Vec2::new(40.0, 2.0), 0.0, true));
            player_crow
                .as_mut()
                .unwrap()
                .set_test_air_velocity(mid, Vec2::new(40.0, 2.0));
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::player_crow_input(ClockCrowInput {
                player: seat,
                session_id,
                move_x_milli,
                flap_y_milli: 0,
                flap: false,
                peck: false,
            })],
            Duration::from_secs_f64(1.0 / 60.0),
        );
        // Commit the post-step velocity through drive on the next tick.
        ClockScenario::step(
            &mut state,
            &[ClockAction::player_crow_input(ClockCrowInput {
                player: seat,
                session_id,
                move_x_milli,
                flap_y_milli: 0,
                flap: false,
                peck: false,
            })],
            Duration::from_secs_f64(1.0 / 60.0),
        );
        assert_clean_contact_diagnostics(&state);
        state
            .arena
            .world()
            .and_then(|w| w.motion(crow_id))
            .expect("joust crow alive")
            .linear_velocity
            .x
    };

    let vx_same = step_joust(1000);
    let vx_neutral = step_joust(0);
    let vx_weak_counter = step_joust(-250);

    // Above-cap horizontal knockback must NOT instant-clamp down to ~26 m/s!
    assert!(
        vx_same > 35.0,
        "N2: steering in knock direction must preserve overspeed >35 m/s (got {vx_same:.3})"
    );
    assert!(
        (vx_same - vx_neutral).abs() < 0.05,
        "N3: forward steering at overspeed must coast at same rate as neutral (same={vx_same:.3}, neutral={vx_neutral:.3})"
    );
    assert!(
        vx_weak_counter < vx_neutral,
        "N3: weak countersteering must slow strictly faster than neutral coasting (counter={vx_weak_counter:.3}, neutral={vx_neutral:.3})"
    );
}
