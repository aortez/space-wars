//! Physical interactions between Clock Spiders and Tanks sharing the live
//! Clock arena (including alongside Ducks and Crows in both start orders).
use super::*;
use crate::GridCell;
use crate::arena::{Owner, ids::canonical};
use crate::spider::Hold;
use engine_common::ClockSpiderHold;
use scenario_scorched_earth::host::SHELL;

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

fn spider_body(world: &PhysicsWorld) -> BodyId {
    world
        .body_ids()
        .find(|b| canonical::SPIDER.contains(&b.entity.value()))
        .expect("live spider body")
}

fn assert_clean_contact_diagnostics(state: &ClockState) {
    let diag = tanks(state).duel.contact_diagnostics();
    let contacts = tanks(state).duel.contacts();
    assert_eq!(
        diag.rejected_batches, 0,
        "rejected contact batches: {diag:?}, contacts={contacts:?}"
    );
    assert_eq!(
        diag.refused_bindings, 0,
        "refused contact bindings: {diag:?}, contacts={contacts:?}"
    );
    assert_eq!(
        diag.unpriced, 0,
        "unpriced tank contacts: {diag:?}, contacts={contacts:?}"
    );
}

fn first_undamaged_top_cell(state: &ClockState) -> (usize, GridCell) {
    let standing = tanks(state).standing_cells();
    (0..DIGIT_SLOT_COUNT)
        .filter(|slot| standing[*slot].is_none())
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
        .expect("undamaged standing digit cell")
}

#[test]
fn spider_and_tanks_coexist_in_both_orders_and_with_full_clock_cast() {
    // 1. Spider first -> climbs onto a digit -> Tanks starts cleanly beside it.
    //    Compare against a no-Spider baseline on the exact same Tanks duel seed
    //    to prove Spider causes zero extra unpriced contacts or settling drift.
    let mut baseline = ready(16.0 / 9.0, 4, ClockTimeFormat::TwentyFourHour);
    baseline.preview_event(ClockEventKind::ColorCycle);
    baseline.preview_event(ClockEventKind::Tanks);
    assert!(
        tick_until(
            &mut baseline,
            (RAISE_TICKS + BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
            |s| s.event_phase() == Some(EventPhase::Fighting)
        ),
        "baseline Tanks should settle into Fighting"
    );
    let baseline_diag = tanks(&baseline).duel.contact_diagnostics();
    assert_eq!(baseline_diag.rejected_batches, 0);
    assert_eq!(baseline_diag.refused_bindings, 0);

    let mut state = ready(16.0 / 9.0, 4, ClockTimeFormat::TwentyFourHour);
    state.preview_event(ClockEventKind::Spider);
    assert!(
        tick_until(&mut state, 720, |s| {
            s.spider_state()
                .is_some_and(|sp| matches!(sp.support, Some(ClockSpiderHold::Surface { .. })))
        }),
        "spider should climb onto a digit before Tanks starts"
    );
    assert_eq!(state.event_blocked_by_arena(ClockEventKind::Tanks), None);
    assert!(!state.event_blocked_by_spider(ClockEventKind::Tanks));

    state.preview_event(ClockEventKind::Tanks);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
    assert!(state.arena.holds(Owner::Spider));
    assert!(state.arena.holds(Owner::Event(ClockEventKind::Tanks)));
    assert_eq!(
        tanks(&state).seed,
        tanks(&baseline).seed,
        "precondition: baseline and spider-first runs share the exact Tanks seed"
    );
    assert!(
        tick_until(
            &mut state,
            (RAISE_TICKS + BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
            |s| s.event_phase() == Some(EventPhase::Fighting)
        ),
        "Tanks should raise hills and settle into Fighting beside an active Spider: {:?}",
        state.tanks_state()
    );
    assert_eq!(
        tanks(&state).duel.contact_diagnostics(),
        baseline_diag,
        "Spider presence must not add any unpriced contacts, refused bindings, or rejected batches"
    );

    // Collision isolation check on a standing digit cell:
    // - Shell ray hits TANKS_DIGITS (never SPIDER_SURFACES).
    // - Spider ray hits SPIDER_SURFACES (never TANKS_DIGITS).
    let (slot, cell) = first_undamaged_top_cell(&state);
    let layout = tanks(&state).layout;
    let cell_center = layout.slot_cell_center(slot, cell);
    let world = state.arena.world().expect("arena world");
    let shell_hit = world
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
        shell_hit.collider.entity,
        digits::BODY,
        "shell ray must hit TANKS_DIGITS and never SPIDER_SURFACES"
    );
    let spider_hit = world
        .cast_ray(
            cell_center - Vec2::Y * (layout.pitch * 2.0),
            Vec2::Y,
            RayCastOptions {
                max_distance: layout.pitch * 3.0,
                collision_groups: crate::arena::SPIDER_COLLISION,
                ..Default::default()
            },
        )
        .expect("spider ray must strike standing digit proxy");
    assert!(
        canonical::SPIDER_SURFACES.contains(&spider_hit.collider.entity.value()),
        "spider ray must hit SPIDER_SURFACES and never TANKS_DIGITS (got {:?})",
        spider_hit.collider.entity
    );

    // 2. Full cast coexistence on Tanks' raised hills: Tanks + Duck + Crow + Spider!
    let mut full = ready(16.0 / 9.0, 11, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut full);
    event(&mut full).duel.set_firing(false);
    assert!(!full.event_blocked_by_tanks(ClockEventKind::Spider));
    assert_eq!(full.event_blocked_by_arena(ClockEventKind::Spider), None);
    full.preview_event(ClockEventKind::Spider);
    assert!(full.preview_crows(2));
    full.preview_event(ClockEventKind::Duck);
    assert!(full.duck_state().is_some());
    // Advance one moving tick so the newly previewed Duck claims Owner::Visit.
    tick(&mut full);
    assert!(full.arena.holds(Owner::Event(ClockEventKind::Tanks)));
    assert!(full.arena.holds(Owner::Spider));
    assert!(full.arena.holds(Owner::Crow));
    assert!(full.arena.holds(Owner::Visit));

    for _ in 0..180 {
        tick(&mut full);
    }
    assert!(full.tanks_state().is_some());
    assert!(full.spider_state().is_some());
    assert!(!full.crow_states().is_empty());
    assert!(full.duck_state().is_some());
    assert_clean_contact_diagnostics(&full);

    // Independent teardown: removing Spider leaves Tanks, Duck, and Crows intact.
    assert!(full.remove_spider());
    assert!(!full.arena.holds(Owner::Spider));
    assert!(full.arena.holds(Owner::Event(ClockEventKind::Tanks)));
    assert!(full.arena.holds(Owner::Visit));
    assert!(full.arena.holds(Owner::Crow));
    for _ in 0..30 {
        tick(&mut full);
    }
    assert_clean_contact_diagnostics(&full);

    // 3. Full cast coexistence on Duck's course platforms: Duck + Crow + Spider -> Tanks!
    let mut duck_first = ready(16.0 / 9.0, 13, ClockTimeFormat::TwentyFourHour);
    assert!(duck_first.trigger_staged_event(ClockEventKind::Duck, None, true, None));
    assert!(duck_first.trigger_staged_event(ClockEventKind::Crow, Some(2), false, None));
    assert!(duck_first.trigger_staged_event(ClockEventKind::Spider, None, false, None));
    for _ in 0..90 {
        tick(&mut duck_first);
    }
    assert!(duck_first.trigger_staged_event(ClockEventKind::Tanks, None, false, None));
    assert_eq!(duck_first.event_kind(), Some(ClockEventKind::Tanks));
    assert!(!tanks(&duck_first).has_own_terrain());
    assert!(
        tick_until(
            &mut duck_first,
            (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
            |s| s.event_phase() == Some(EventPhase::Fighting)
        ),
        "Tanks should settle on Duck's flat stage beside Spider and Crows: {:?}",
        duck_first.tanks_state()
    );
    for _ in 0..90 {
        tick(&mut duck_first);
    }
    assert!(duck_first.spider_state().is_some());
    assert!(duck_first.duck_state().is_some());
    assert!(!duck_first.crow_states().is_empty());
    assert_clean_contact_diagnostics(&duck_first);
}

#[test]
fn loose_block_digit_impact_is_identical_with_and_without_spider() {
    let measure = |with_spider: bool| -> (f32, u32) {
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
        if with_spider {
            state.preview_event(ClockEventKind::Spider);
            assert!(
                tick_until(&mut state, 720, |s| {
                    s.spider_state().is_some_and(|sp| {
                        matches!(sp.support, Some(ClockSpiderHold::Surface { .. }))
                    })
                }),
                "spider should grip a digit surface"
            );
        }
        let layout = tanks(&state).layout;
        let (target_slot, target_cell) = first_undamaged_top_cell(&state);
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
        let knocked_delta = tanks(&state).damage.knocked_loose() - knocked_before;
        assert_clean_contact_diagnostics(&state);
        (max_impulse, knocked_delta)
    };

    let (imp_without, knocked_without) = measure(false);
    let (imp_with, knocked_with) = measure(true);
    assert!(
        imp_without > 0.0,
        "expected non-zero loose-block impact impulse"
    );
    assert_eq!(
        knocked_with, knocked_without,
        "Spider digit proxies must not alter loose-block cell detachment"
    );
    assert!(
        (imp_with - imp_without).abs() < 1.0,
        "Spider digit proxies must not split loose-block digit impact impulse (without={imp_without:.2}, with={imp_with:.2})"
    );
}

#[test]
fn direct_shell_hit_blast_and_tank_hull_contact_on_tough_spider_keep_contacts_priced() {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    state.preview_event(ClockEventKind::Spider);
    assert!(
        tick_until(&mut state, 720, |s| {
            s.spider_state().is_some_and(|sp| {
                matches!(sp.support, Some(ClockSpiderHold::Surface { .. }))
                    && sp.line_length_milli.is_none()
            })
        }),
        "spider should crawl onto a digit with its climb line cut: {:?}",
        state.spider_state()
    );

    // 1. Out-of-range blast control (> 10 m away) must not shove the Spider,
    //    while a nearby radial blast (3.5 m away against intact digit support)
    //    must pop the Spider off its grip cleanly without killing it.
    let sp_body = spider_body(state.arena.world().unwrap());
    let sp_pos = state
        .arena
        .world()
        .unwrap()
        .motion(sp_body)
        .unwrap()
        .position;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(!knock_spider_from_impact(
            world,
            sp_pos + Vec2::new(0.0, -20.0),
            Vec2::X,
            PhysicsId::new(999_999),
            1.0
        ));
    }
    let sp_up = {
        let sp = state.spider_state().expect("spider present");
        Vec2::new(
            sp.up_milli[0] as f32 / 1000.0,
            sp.up_milli[1] as f32 / 1000.0,
        )
    };
    let burst_offset = if sp_up.length_squared() > 0.25 {
        -sp_up.normalized() * 3.5
    } else {
        Vec2::new(0.0, -3.5)
    };
    let vel_before = state
        .arena
        .world()
        .unwrap()
        .motion(sp_body)
        .unwrap()
        .linear_velocity;
    let knocked_near = {
        let world = state.arena.held_mut(OWNER).unwrap();
        knock_spider_from_impact(
            world,
            sp_pos + burst_offset,
            Vec2::new(0.0, 18.0),
            digits::BODY,
            1.0,
        )
    };
    assert!(knocked_near, "nearby blast within 10 m must knock Spider");
    let vel_after = state
        .arena
        .world()
        .unwrap()
        .motion(sp_body)
        .unwrap()
        .linear_velocity;
    let near_delta = (vel_after - vel_before).length();
    assert!(
        near_delta >= 10.0,
        "nearby blast must impart strong shove (delta={near_delta:.2} m/s)"
    );
    let mut popped_off = false;
    for _ in 0..8 {
        tick(&mut state);
        if state.spider_state().is_some_and(|sp| sp.support.is_none()) {
            popped_off = true;
            break;
        }
    }
    assert!(
        popped_off,
        "nearby blast against intact digit support must pop Spider off its leg grip"
    );
    assert!(
        state.spider_state().is_some(),
        "tough Spider must remain alive after nearby blast"
    );

    // 2. Real tank cannon shell fired directly into the Spider:
    //    detonates on the tough Spider, launches it flying, and leaves it alive!
    let (tank_pos, muzzle) = {
        let world = state.arena.world().unwrap();
        let t0 = tanks(&state).duel.tanks(world)[0];
        (t0.motion.position, t0.barrel[1])
    };
    let dir = Vec2::new(0.85, 0.52).normalized();
    let target_pos = muzzle + dir * 7.5;
    let aim_angle = libm::atan2f(dir.y, dir.x.abs());
    let ev = event(&mut state);
    ev.duel.set_firing(true);
    ev.duel.reset_reload(0);
    ev.duel.set_external_seat(
        0,
        Some(scenario_scorched_earth::SeatControls {
            drive: 0.0,
            aim: 0.0,
            power: 0.0,
            fire: false,
        }),
    );
    for _ in 0..80 {
        let cur = tanks(&state).duel.tank_control_state(0).elevation;
        let err = aim_angle - cur;
        if err.abs() < 0.03 {
            break;
        }
        event(&mut state).duel.set_external_seat(
            0,
            Some(scenario_scorched_earth::SeatControls {
                drive: 0.0,
                aim: err.signum(),
                power: 0.0,
                fire: false,
            }),
        );
        {
            let world = state.arena.held_mut(OWNER).unwrap();
            let _ = world.set_pose(sp_body, target_pos, 0.0, true);
            let _ = world.set_velocity(sp_body, Vec2::ZERO, 0.0, true);
        }
        tick(&mut state);
    }
    let muzzle_now = {
        let world = state.arena.world().unwrap();
        let b = tanks(&state).duel.tanks(world)[0].barrel;
        (b[1], (b[1] - b[0]).normalized())
    };
    let sp_target = muzzle_now.0 + muzzle_now.1 * 6.0;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(sp_body, sp_target, 0.0, true));
        assert!(world.set_velocity(sp_body, Vec2::ZERO, 0.0, true));
    }
    event(&mut state).duel.set_external_seat(
        0,
        Some(scenario_scorched_earth::SeatControls {
            drive: 0.0,
            aim: 0.0,
            power: 0.0,
            fire: true,
        }),
    );
    tick(&mut state);
    event(&mut state).duel.set_external_seat(
        0,
        Some(scenario_scorched_earth::SeatControls {
            drive: 0.0,
            aim: 0.0,
            power: 0.0,
            fire: false,
        }),
    );

    let mut peak_speed = 0.0f32;
    let mut knocked = false;
    for _ in 0..35 {
        tick(&mut state);
        if let Some(m) = state.arena.world().and_then(|w| w.motion(sp_body)) {
            let speed = m.linear_velocity.length();
            peak_speed = peak_speed.max(speed);
            if speed > 12.0 {
                knocked = true;
            }
        }
    }
    assert!(
        knocked,
        "direct cannon shell hit must detonate on tough Spider and launch it (peak_speed={peak_speed:.2})"
    );
    assert!(
        state.spider_state().is_some(),
        "tough Spider must remain alive after direct shell hit"
    );

    // 3. Drop the Spider directly onto tank 0's hull and verify a real physical
    //    collision occurs with zero armor damage and zero unpriced contacts.
    let tank0_entity = tanks(&state).duel.tanks(state.arena.world().unwrap())[0]
        .body
        .entity;
    let health_before = tanks(&state).duel.tanks(state.arena.world().unwrap())[0].health;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(sp_body, tank_pos + Vec2::new(0.0, 2.2), 0.0, true));
        assert!(world.set_velocity(sp_body, Vec2::new(0.0, -6.0), 0.0, true));
    }
    let mut max_hull_impulse = 0.0f32;
    for _ in 0..25 {
        tick(&mut state);
        if let Some(world) = state.arena.world() {
            for contact in world.contact_events() {
                let a = contact.collider_a.entity;
                let b = contact.collider_b.entity;
                let is_spider_tank = (canonical::SPIDER.contains(&a.value()) && b == tank0_entity)
                    || (canonical::SPIDER.contains(&b.value()) && a == tank0_entity);
                if is_spider_tank {
                    max_hull_impulse = max_hull_impulse.max(contact.impulse_magnitude);
                }
            }
        }
    }
    assert!(
        max_hull_impulse > 0.0,
        "expected a real physical Spider-tank hull collision impulse"
    );
    let health_after = tanks(&state).duel.tanks(state.arena.world().unwrap())[0].health;
    assert_eq!(
        health_after, health_before,
        "a soft Spider landing on a Tank hull must not damage Tank armor"
    );
    assert_clean_contact_diagnostics(&state);
}

#[test]
fn spider_holds_tanks_hills_as_floor_recovers_from_detached_cell_and_releases_on_withdraw() {
    let mut state = ready(16.0 / 9.0, 5, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    state.preview_event(ClockEventKind::Spider);
    assert!(
        state.spider_state().is_some(),
        "Spider preview during Tanks failed: refusal={:?}, notice={:?}, owners={:?}",
        state.event_refusal(ClockEventKind::Spider),
        state.event_notice,
        state.arena.owners(),
    );
    assert!(
        tick_until(&mut state, 720, |s| {
            s.spider_state()
                .is_some_and(|sp| matches!(sp.support, Some(ClockSpiderHold::Surface { .. })))
        }),
        "spider should grip a standing digit cell: {:?}",
        state.spider_state()
    );

    // Knock loose the digit cell right at the Spider's position!
    let sp_pos = {
        let sp = state.spider_state().unwrap();
        Vec2::new(
            sp.position_milli[0] as f32 / 1000.0,
            sp.position_milli[1] as f32 / 1000.0,
        )
    };
    let layout = tanks(&state).layout;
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
            sp_pos,
            Vec2::new(4.0, -2.0),
        );
    }
    assert!(
        tanks(&state).damage.knocked_loose() > 0,
        "cell beside Spider should detach into a loose rigid block"
    );
    tick(&mut state);
    assert!(
        state.spider_state().is_some(),
        "Spider must remain valid after its supporting digit cell knocks loose"
    );

    // Direct Spider physically down onto Tanks' raised hill crest at x = 0 and
    // verify it grips the hill cleanly as Hold::Floor (zero foreign refusal on
    // the hill) without any teleportation.
    let hill_x = 0.0;
    let hill_y = tanks(&state).hill_surface_y(state.arena.world().unwrap(), hill_x);
    assert!(
        hill_y > layout.floor_y + 1.0,
        "expected raised hill above flat floor at x=0 (hill_y={hill_y:.2}, floor_y={:.2})",
        layout.floor_y
    );
    let sp_body = spider_body(state.arena.world().unwrap());
    let sp_r = state.spider_body_radius();
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: Vec2::new(hill_x, hill_y + sp_r),
        slot: None,
        arrival_radius: 2.5,
        require_support: true,
        floor_goal: true,
    })));
    assert!(
        tick_until(&mut state, 720, |s| {
            s.spider_fixture_state().is_some_and(|f| {
                f.support == Some(Hold::Floor) && f.spider.position.y > layout.floor_y + 1.0
            })
        }),
        "Spider must navigate onto and grip Tanks' raised hills as Hold::Floor: {:?}",
        state.spider_fixture_state()
    );
    let hill_entity = tanks(&state).duel.terrain()[0].id;
    let supported_by_hill = state
        .spider_fixture_state()
        .and_then(|f| f.spider.support)
        .is_some_and(|s| s.collider.entity == hill_entity);
    assert!(
        supported_by_hill,
        "Spider should be holding Tanks' live hill collider before withdrawal"
    );
    // Clear director goal so Spider resumes autonomous recovery after withdraw.
    assert!(state.direct_spider(None));

    // Now start Tanks withdrawal while Spider is on the hill: Spider must
    // release the sinking hill on the very first withdrawal step rather than
    // being dragged downward with it.
    {
        let ClockState {
            active_event,
            arena,
            ..
        } = &mut state;
        let ActiveEvent::Tanks(tanks_ev) = active_event.as_mut().unwrap() else {
            panic!("expected Tanks");
        };
        let world = arena.held_mut(OWNER).unwrap();
        tanks_ev.begin_withdrawal(world);
    }
    tick(&mut state);
    assert!(
        state
            .spider_fixture_state()
            .and_then(|f| f.spider.support)
            .is_none_or(|s| s.collider.entity != hill_entity),
        "Spider must release Tanks' sinking hill collider on the very first withdrawal tick"
    );
    for _ in 1..WITHDRAW_TICKS {
        tick(&mut state);
    }
    assert!(state.event_kind().is_none(), "Tanks finished withdrawing");
    assert!(
        state.spider_state().is_some(),
        "Spider survived Tanks hill withdrawal"
    );
    let after = state
        .arena
        .world()
        .and_then(|w| w.motion(sp_body))
        .expect("spider body still alive");
    assert!(
        after.position.y >= layout.floor_y,
        "Spider must stay above floor_y after Tanks hills withdraw (y={:.2}, floor_y={:.2})",
        after.position.y,
        layout.floor_y
    );
}

#[test]
fn spider_completes_clean_hatch_exit_alongside_active_tanks_across_seeds() {
    let cases = [
        (16.0 / 9.0, 3u64, false),
        (16.0 / 9.0, 17u64, true),
        (4.0 / 3.0, 9u64, false),
        (4.0 / 3.0, 21u64, true),
    ];
    for (aspect, seed, spider_first) in cases {
        let mut state = ready(aspect, seed, ClockTimeFormat::TwentyFourHour);
        if spider_first {
            state.preview_event(ClockEventKind::Spider);
            for _ in 0..180 {
                tick(&mut state);
            }
            state.preview_event(ClockEventKind::Tanks);
        } else {
            start_fighting(&mut state);
            state.preview_event(ClockEventKind::Spider);
        }
        assert!(
            state.spider_state().is_some(),
            "aspect={aspect}, seed={seed}, spider_first={spider_first}: spider admitted"
        );
        let max_ticks = (crate::spider::visit::SPIDER_TICKS
            + crate::spider::visit::EXIT_GRACE_TICKS
            + 600) as usize;
        let mut exited = false;
        for _ in 0..max_ticks {
            tick(&mut state);
            if state.event_kind() == Some(ClockEventKind::Tanks) {
                assert_clean_contact_diagnostics(&state);
            }
            if state.spider_state().is_none() {
                exited = true;
                break;
            }
        }
        let acct = state.spider_accounting();
        assert!(
            exited && acct.departed == 1 && acct.failed_exits == 0,
            "aspect={aspect}, seed={seed}, spider_first={spider_first}: expected clean Spider exit beside live Tanks, got exited={exited}, acct={acct:?}"
        );
    }
}

#[test]
fn tanks_entry_steers_landing_lane_clear_of_floor_spider_and_settles_cleanly() {
    for aspect in [16.0 / 9.0, 4.0 / 3.0] {
        let mut state = ready(aspect, 4, ClockTimeFormat::TwentyFourHour);
        state.preview_event(ClockEventKind::Spider);
        let layout = Layout::new(aspect);
        let sp_r = state.spider_body_radius();
        assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
            target: Vec2::new(-40.0, layout.floor_y + sp_r),
            slot: None,
            arrival_radius: 3.0,
            require_support: true,
            floor_goal: true,
        })));
        for _ in 0..1200 {
            tick(&mut state);
        }
        assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Hold)));
        state.preview_event(ClockEventKind::Tanks);
        assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
        assert!(
            tick_until(
                &mut state,
                (RAISE_TICKS + BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
                |s| s.event_phase() == Some(EventPhase::Fighting)
            ),
            "aspect={aspect}: Tanks must steer clear of floor Spider and settle cleanly: {:?}",
            state.tanks_state()
        );
        assert!(
            state.tanks_state().unwrap().entry_failure.is_none(),
            "aspect={aspect}: Tanks entry must not fail when Spider occupies a default lane"
        );
    }
}

#[test]
fn native_hill_debris_grain_hits_tanks_digits_without_touching_spider_proxies() {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    state.preview_event(ClockEventKind::Spider);
    // Wait until real cannon fire generates at least one native loose dirt grain.
    assert!(
        tick_until(&mut state, 720, |s| {
            tanks(s).duel.grains().next().is_some()
        }),
        "expected a shell blast to create a native loose hill grain"
    );
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    let grain = tanks(&state).duel.grains().next().unwrap().body();
    let layout = tanks(&state).layout;
    let (slot, cell) = first_undamaged_top_cell(&state);
    let cell_center = layout.slot_cell_center(slot, cell);
    let side = 2.0 * crate::digit_surfaces::CELL_HALF * layout.pitch;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(
            grain,
            cell_center + Vec2::new(0.0, side * 0.5 + 1.0),
            0.0,
            true
        ));
        assert!(world.set_velocity(grain, Vec2::new(0.0, -6.0), 0.0, true));
    }
    let mut hit_tanks_digits = false;
    let mut hit_spider_proxy = false;
    for _ in 0..15 {
        tick(&mut state);
        let world = state.arena.world().unwrap();
        for contact in world.contact_events() {
            let (a, b) = (contact.collider_a.entity, contact.collider_b.entity);
            if a == grain.entity || b == grain.entity {
                let other = if a == grain.entity { b } else { a };
                if other == digits::BODY {
                    hit_tanks_digits = true;
                }
                if canonical::SPIDER_SURFACES.contains(&other.value())
                    || canonical::SPIDER_FRAME.contains(&other.value())
                {
                    hit_spider_proxy = true;
                }
            }
        }
    }
    assert!(
        hit_tanks_digits,
        "native hill debris grain should collide with TANKS_DIGITS"
    );
    assert!(
        !hit_spider_proxy,
        "native hill debris grain must never collide with duplicate SPIDER_SURFACES or SPIDER_FRAME"
    );
}

#[test]
fn spider_reaches_floor_target_after_loose_digit_blocks_fall_onto_hills() {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    to_the_first_face_hit(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    assert!(
        !tanks(&state).damage.blocks().is_empty(),
        "precondition: loose digit blocks present in arena"
    );
    state.preview_event(ClockEventKind::Spider);
    let hill_y = tanks(&state).hill_surface_y(state.arena.world().unwrap(), 0.0);
    let sp_r = state.spider_body_radius();
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: Vec2::new(0.0, hill_y + sp_r),
        slot: None,
        arrival_radius: 3.0,
        require_support: true,
        floor_goal: true,
    })));
    assert!(
        tick_until(&mut state, 1200, |s| {
            s.spider_fixture_state().is_some_and(|f| {
                f.support == Some(Hold::Floor)
                    && f.spider.up.y > 0.25
                    && (f.spider.position.x).abs() <= 3.0
            })
        }),
        "explicit floor_goal must reach hill floor(0) cleanly even with loose digit blocks on the hills: {:?}",
        state.spider_fixture_state()
    );
}

#[test]
fn directed_spider_crosses_over_hills_to_hover_above_tank_zero_during_fighting() {
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 16.0 / 9.0,
            event_profile: ClockEventProfile::Off,
            time_format: ClockTimeFormat::TwentyFourHour,
            ..Default::default()
        },
        19,
    );
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(12, 34, 56).unwrap(),
        )],
        Duration::ZERO,
    );
    start_fighting(&mut state);
    // Hold both tanks' fire/drive via ordinary zero `TankControls` so the duel
    // stays in live `Fighting` on the raised hills while testing Spider crossing
    // and floor-perch navigation.
    for slot in 0..2 {
        assert!(state.set_brain_tank_controls(
            slot,
            Some(engine_common::brain_controls::TankControls::default()),
        ));
    }
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, false, None));
    assert!(state.trigger_staged_event(ClockEventKind::Crow, Some(1), false, None));
    assert!(state.trigger_staged_event(ClockEventKind::Spider, None, false, None));

    let layout = tanks(&state).layout;
    let r = state.spider_body_radius();
    let digit_low_y = layout.digit_band()[0];
    let max_hover_y = (digit_low_y - 1.5 * r).max(layout.floor_y + 3.0 * r);
    let min_hover_y = (layout.floor_y + 5.5 * r).min(max_hover_y);

    let mut min_dx = f32::INFINITY;
    for _ in 0..2400 {
        let tank_pos = tanks(&state).duel.tanks(state.arena.world().unwrap())[0]
            .motion
            .position;
        let hover_y = (tank_pos.y + 8.5).clamp(min_hover_y, max_hover_y);
        assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
            target: Vec2::new(tank_pos.x, hover_y),
            slot: None,
            arrival_radius: 3.0,
            require_support: false,
            floor_goal: false,
        })));
        tick(&mut state);
        if let Some(f) = state.spider_fixture_state() {
            let dx = (f.spider.position.x - tank_pos.x).abs();
            min_dx = min_dx.min(dx);
            if dx < 8.0 {
                break;
            }
        }
    }
    assert!(
        min_dx < 10.0,
        "Spider should cross from slot 1 to slot 0 and hover near Tank 0 (min_dx={min_dx:.2}m): {:?}",
        state.spider_fixture_state()
    );

    // Follow up immediately with Perch floor(0) from slot 0 across the raised
    // Tanks hills (matching the multi-step director rehearsal).
    let flat_floor_y = state.scene_floor_y();
    let hill_y = state
        .scene_spider_ground_y_at(0.0)
        .expect("Tanks hill ground at x=0");
    assert!(hill_y > flat_floor_y + 1.0);
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: Vec2::new(0.0, hill_y + r),
        slot: None,
        arrival_radius: 3.0,
        require_support: true,
        floor_goal: true,
    })));
    assert!(
        tick_until(&mut state, 3000, |s| {
            s.spider_fixture_state().is_some_and(|f| {
                f.support == Some(Hold::Floor)
                    && f.spider.up.y > 0.25
                    && f.spider.position.x.abs() <= 3.0
                    && f.spider.position.y > flat_floor_y + 1.0
            })
        }),
        "Spider should transition from Tank 0 hover to upright floor(0) on raised Tanks hills: {:?}",
        state.spider_fixture_state()
    );
}
