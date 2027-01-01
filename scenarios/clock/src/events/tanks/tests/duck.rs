//! Physical interactions between Clock Ducks (automatic, C3, and player) and
//! Tanks sharing the live Clock arena in both start orders:
//! - Tanks first -> Duck joins directly on Tanks' live raised hills.
//! - Duck first with platforms -> Tanks skips its own hills and fights directly
//!   on the Duck's course platforms, leasing the course if the Duck leaves.
use super::*;
use crate::arena::{Owner, ids::canonical};
use crate::player::ClockDuckInput;

fn duck_body() -> BodyId {
    BodyId::new(PhysicsId::new(canonical::DUCK.start), BodyRole::PRIMARY)
}

fn step_clock(state: &mut ClockState) {
    ClockScenario::step(state, &[], Duration::from_secs_f64(1.0 / 60.0));
}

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
fn duck_joins_active_tanks_on_raised_hills_with_hill_anchored_doors() {
    let mut state = ready(16.0 / 9.0, 4, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    assert!(tanks(&state).has_own_terrain());

    // Automatic Duck joins Tanks without replacing the duel or inserting course slabs.
    state.preview_event(ClockEventKind::Duck);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
    assert!(state.duck_state().is_some());
    assert!(state.arena.holds(Owner::Event(ClockEventKind::Tanks)));

    // Wait for opening door + Duck spawn on top of Tanks' raised hills.
    assert!(
        tick_until(&mut state, 120, |s| {
            s.arena
                .world()
                .and_then(|w| w.motion(duck_body()))
                .is_some()
        }),
        "Duck should spawn on Tanks' raised hills"
    );
    assert!(state.arena.holds(Owner::Visit));
    let world = state.arena.world().expect("arena world");
    assert!(
        world
            .entity_ids()
            .all(|id| !canonical::COURSE.contains(&id.value())
                && !canonical::HURDLES.contains(&id.value())),
        "Tanks-joined Duck must not insert competing course or hurdle slabs"
    );
    let layout = Layout::new(state.aspect_ratio());
    let door_y = state.duck_exit_door_y().expect("duck exit door height");
    assert!(
        door_y >= layout.floor_y,
        "door height must never drop below floor_y (door_y={door_y:.2}, floor_y={:.2})",
        layout.floor_y
    );

    // Step across the hills for 3 seconds: Duck must stay alive, grounded/moving,
    // and never falsely fall out of bounds or trigger unpriced tank contacts.
    let start_x = state
        .arena
        .world()
        .and_then(|w| w.motion(duck_body()))
        .unwrap()
        .position
        .x;
    let mut moved = 0.0f32;
    for _ in 0..180 {
        tick(&mut state);
        if let Some(m) = state.arena.world().and_then(|w| w.motion(duck_body())) {
            moved = moved.max((m.position.x - start_x).abs());
            assert!(
                m.position.y > layout.bounds_min.y,
                "Duck fell out of bounds on Tanks hills: {:?}",
                m.position
            );
        }
    }
    assert!(
        state.duck_state().is_some(),
        "Duck should still be active on Tanks hills"
    );
    assert!(
        moved > 1.5,
        "scripted Duck should traverse Tanks hills (moved={moved:.2} m)"
    );
    assert_clean_contact_diagnostics(&state);

    // When Tanks finishes while Duck is still visiting, Duck transitions
    // seamlessly onto the restored flat Clock floor without falling through.
    state.finish_event();
    assert_eq!(state.event_kind(), None);
    assert!(state.duck_state().is_some());
    for _ in 0..60 {
        step_clock(&mut state);
    }
    let post = state
        .arena
        .world()
        .and_then(|w| w.motion(duck_body()))
        .expect("Duck survives Tanks finishing");
    assert!(
        post.position.y >= layout.floor_y,
        "Duck must stand cleanly on restored flat floor after Tanks withdraws (y={:.2}, floor_y={:.2})",
        post.position.y,
        layout.floor_y
    );
}

#[test]
fn tanks_starting_beside_duck_course_fights_on_ducks_platforms_and_leases_them() {
    let mut state = ready(16.0 / 9.0, 5, ClockTimeFormat::TwentyFourHour);
    state.preview_event(ClockEventKind::Duck);
    assert!(
        tick_until(&mut state, 120, |s| {
            s.arena
                .world()
                .and_then(|w| w.motion(duck_body()))
                .is_some()
        }),
        "Duck should spawn on its course first"
    );
    assert!(
        state
            .arena
            .world()
            .unwrap()
            .entity_ids()
            .any(|id| canonical::COURSE.contains(&id.value())),
        "precondition: Duck built course platforms"
    );

    // Now start Tanks: Tanks must skip its own dirt hills, start straight in
    // BeamDown, and beam both tanks onto the Duck's course platforms!
    assert_eq!(state.event_blocked_by_arena(ClockEventKind::Tanks), None);
    state.preview_event(ClockEventKind::Tanks);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
    assert!(
        !tanks(&state).has_own_terrain(),
        "Tanks must skip raising its own terrain when Duck platforms are present"
    );
    assert!(
        tanks(&state).duel.terrain().is_empty(),
        "HostedDuel must have zero dirt hills on Duck's platforms"
    );
    assert_eq!(
        state.event_phase(),
        Some(EventPhase::BeamDown),
        "Tanks on Duck platforms skips Raising and starts in BeamDown"
    );

    // Both tanks beam down, settle cleanly on the Duck's platforms, and start fighting!
    assert!(
        tick_until(
            &mut state,
            (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
            |s| { s.event_phase() == Some(EventPhase::Fighting) }
        ),
        "Tanks should settle onto Duck's platforms and reach Fighting: {:?}",
        state.tanks_state()
    );
    let diag = state.tanks_state().expect("tanks fighting");
    assert!(diag.terrain_ids.is_empty());
    assert!(diag.present.iter().all(|&p| p));
    assert!(diag.supported.iter().all(|&s| s));

    // Fight for 2 seconds alongside the Duck on its platforms.
    for _ in 0..120 {
        tick(&mut state);
    }
    assert_clean_contact_diagnostics(&state);

    // Now simulate the Duck finishing its visit and departing mid-fight:
    // Tanks must keep the Duck's course platforms alive via `arena.vacant`!
    state.finish_duck_visit();
    assert!(state.duck_state().is_none());
    assert!(
        state.arena.vacant.is_some(),
        "Tanks must keep departed Duck's platforms alive in arena.vacant"
    );
    assert!(state.arena.holds(Owner::Visit));
    assert!(
        state
            .arena
            .world()
            .unwrap()
            .entity_ids()
            .any(|id| canonical::COURSE.contains(&id.value())),
        "Duck's course slabs must stay physically present under the fighting tanks"
    );
    for _ in 0..60 {
        tick(&mut state);
    }
    assert_clean_contact_diagnostics(&state);

    // Once Tanks finishes, both Tanks and the vacant Duck platforms release cleanly.
    state.finish_event();
    assert!(state.arena.vacant.is_none());
    assert!(!state.arena.holds(Owner::Visit));
    assert!(!state.arena.holds(Owner::Event(ClockEventKind::Tanks)));
}

#[test]
fn direct_shell_hit_and_blast_knock_tough_duck_without_harm_or_unpriced_contacts() {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    state.toggle_player_duck(1);
    let (session_id, seat) = state.player_duck_session().expect("player duck active");
    assert!(
        tick_until(&mut state, 120, |s| {
            s.arena
                .world()
                .and_then(|w| w.motion(duck_body()))
                .is_some()
        }),
        "player duck should spawn on Tanks hills"
    );

    // 1. Out-of-range blast control (> 10 m away) must not shove the Duck.
    let duck_pos = state
        .arena
        .world()
        .and_then(|w| w.motion(duck_body()))
        .unwrap()
        .position;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(!knock_duck_from_impact(
            world,
            duck_pos + Vec2::new(0.0, 20.0),
            Vec2::X,
            PhysicsId::new(999_999),
            1.0
        ));
    }

    // 2. Real tank cannon shell fired directly into the Duck's flight path:
    //    detonates on the tough Duck, launches it flying, and leaves it alive!
    let (tank_pos, muzzle) = {
        let world = state.arena.world().unwrap();
        let t0 = tanks(&state).duel.tanks(world)[0];
        (t0.motion.position, t0.barrel[1])
    };
    let dir = Vec2::new(0.85, 0.52).normalized();
    let target_pos = muzzle + dir * 7.5;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(duck_body(), target_pos, 0.0, true));
        assert!(world.set_velocity(duck_body(), Vec2::ZERO, 0.0, true));
    }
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
    // Aim seat 0 directly at the Duck and fire one shell.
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
        // Keep the Duck positioned right in front of the muzzle while aiming.
        {
            let world = state.arena.held_mut(OWNER).unwrap();
            let _ = world.set_pose(duck_body(), target_pos, 0.0, true);
            let _ = world.set_velocity(duck_body(), Vec2::ZERO, 0.0, true);
        }
        tick(&mut state);
    }
    // Re-position Duck squarely along the final muzzle ray and pull trigger!
    let muzzle_now = {
        let world = state.arena.world().unwrap();
        let b = tanks(&state).duel.tanks(world)[0].barrel;
        (b[1], (b[1] - b[0]).normalized())
    };
    let duck_target = muzzle_now.0 + muzzle_now.1 * 6.0;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(duck_body(), duck_target, 0.0, true));
        assert!(world.set_velocity(duck_body(), Vec2::ZERO, 0.0, true));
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
        if let Some(m) = state.arena.world().and_then(|w| w.motion(duck_body())) {
            let speed = m.linear_velocity.length();
            peak_speed = peak_speed.max(speed);
            if speed > 12.0 {
                knocked = true;
            }
        }
    }
    assert!(
        knocked,
        "direct cannon shell hit must detonate on tough Duck and launch it (peak_speed={peak_speed:.2})"
    );
    assert!(
        state.player_duck_session() == Some((session_id, seat)),
        "tough Duck must remain alive and playable after shell hit"
    );

    // 3. Drop the Duck directly onto tank 0's hull and let them collide:
    //    `DUCK_BODY` is intentionally exempt from Scorched Earth armor-loading
    //    registration (soft actor, like loose dirt and crows), so Rapier
    //    solves the physical impact while Scorched Earth charges zero armor
    //    damage and keeps `ContactDiagnostics::unpriced == 0`.
    let tank0_entity = tanks(&state).duel.tanks(state.arena.world().unwrap())[0]
        .body
        .entity;
    let health_before = tanks(&state).duel.tanks(state.arena.world().unwrap())[0].health;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(duck_body(), tank_pos + Vec2::new(0.0, 2.2), 0.0, true));
        assert!(world.set_velocity(duck_body(), Vec2::new(0.0, -6.0), 0.0, true));
    }
    let mut max_hull_impulse = 0.0f32;
    for _ in 0..25 {
        ClockScenario::step(
            &mut state,
            &[ClockAction::player_duck_input(ClockDuckInput {
                player: seat,
                session_id,
                move_milli: 0,
                jump: false,
                run: false,
                dive: false,
            })],
            Duration::from_secs_f64(1.0 / 60.0),
        );
        if let Some(world) = state.arena.world() {
            for contact in world.contact_events() {
                let a = contact.collider_a.entity;
                let b = contact.collider_b.entity;
                let is_duck_tank = (canonical::DUCK.contains(&a.value()) && b == tank0_entity)
                    || (canonical::DUCK.contains(&b.value()) && a == tank0_entity);
                if is_duck_tank {
                    max_hull_impulse = max_hull_impulse.max(contact.impulse_magnitude);
                }
            }
        }
    }
    assert!(
        max_hull_impulse > 0.0,
        "expected a real physical Duck-tank hull collision impulse"
    );
    let health_after = tanks(&state).duel.tanks(state.arena.world().unwrap())[0].health;
    assert_eq!(
        health_after, health_before,
        "a soft Duck hopping onto a Tank hull must not damage Tank armor"
    );
    assert_clean_contact_diagnostics(&state);
}

#[test]
fn duck_step_does_not_clear_forces_on_other_arena_bodies() {
    // Regression for scoped `clear_body_forces(DUCK_BODY)`: forces applied to
    // other bodies in the shared arena before `duck.pre_step` must survive into
    // `arena.step`.
    let mut state = ready(16.0 / 9.0, 3, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    state.preview_event(ClockEventKind::Duck);
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));

    // Verify Tanks' tank 0 still responds normally while Duck steps every tick.
    let tank0 = tanks(&state).duel.tanks(state.arena.world().unwrap())[0].body;
    let start_x = state
        .arena
        .world()
        .unwrap()
        .motion(tank0)
        .unwrap()
        .position
        .x;
    event(&mut state).duel.set_driving(true);
    event(&mut state).duel.set_external_seat(
        0,
        Some(scenario_scorched_earth::SeatControls {
            drive: 1.0,
            aim: 0.0,
            power: 0.0,
            fire: false,
        }),
    );
    for _ in 0..45 {
        tick(&mut state);
    }
    let end_x = state
        .arena
        .world()
        .unwrap()
        .motion(tank0)
        .unwrap()
        .position
        .x;
    assert!(
        (end_x - start_x).abs() > 0.5,
        "Tank 0 driving must work cleanly alongside active Duck (dx={:.3})",
        end_x - start_x
    );
    assert_clean_contact_diagnostics(&state);
}

#[test]
fn fallen_tank_on_duck_platform_course_retires_and_resolves_duel() {
    let mut state = ready(16.0 / 9.0, 5, ClockTimeFormat::TwentyFourHour);
    state.preview_event(ClockEventKind::Duck);
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    state.preview_event(ClockEventKind::Tanks);
    assert!(tick_until(
        &mut state,
        (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
        |s| s.event_phase() == Some(EventPhase::Fighting)
    ));
    event(&mut state).duel.set_firing(false);

    // Move tank 0 (hull + both sprung wheels) below the room bottom
    // (simulating being blasted off a platform into a pit).
    let bodies: Vec<BodyId> = tanks(&state).duel.tank_bodies(0).collect();
    let below = Layout::new(state.aspect_ratio()).bounds_min.y - 6.0;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        let hull_pos = world.motion(bodies[0]).unwrap().position;
        let shift = Vec2::new(-10.0 - hull_pos.x, below - hull_pos.y);
        for body in bodies {
            let m = world.motion(body).unwrap();
            assert!(world.set_pose(body, m.position + shift, m.angle, true));
        }
    }
    tick(&mut state);
    let diag = state.tanks_state().expect("tanks resolving");
    assert_eq!(diag.health_milli[0], 0, "fallen tank must be knocked out");
    assert_ne!(
        state.event_phase(),
        Some(EventPhase::Fighting),
        "duel must leave Fighting once a tank falls below the room"
    );
}

fn full_width_floor_polygon_count(state: &ClockState) -> usize {
    let layout = Layout::new(state.aspect_ratio());
    let full_width = layout.bounds_max.x - layout.bounds_min.x;
    let frame = ClockScenario::render_frame(state);
    frame
        .layers
        .iter()
        .filter(|drawn| drawn.z == crate::render::ARENA_LAYER)
        .flat_map(|drawn| &drawn.primitives)
        .filter(|primitive| match primitive {
            engine_common::RenderPrimitive::Polygon(poly) if !poly.points.is_empty() => {
                let min_x = poly
                    .points
                    .iter()
                    .map(|p| p.x)
                    .fold(f32::INFINITY, f32::min);
                let max_x = poly
                    .points
                    .iter()
                    .map(|p| p.x)
                    .fold(f32::NEG_INFINITY, f32::max);
                let max_y = poly
                    .points
                    .iter()
                    .map(|p| p.y)
                    .fold(f32::NEG_INFINITY, f32::max);
                max_x - min_x > full_width * 0.8 && (max_y - layout.floor_y).abs() < 1.5
            }
            _ => false,
        })
        .count()
}

#[test]
fn duck_survives_full_hill_withdrawal_and_keeps_closed_floor_rendered() {
    // Regression for Codex #1: with ONLY `[Tanks, Visit]` holding the arena
    // (no resting owners), joining during natural 180-tick `Withdrawing` must
    // keep the closed floor collider and rendered wooden floor beneath the
    // sinking hills for both automatic and player Ducks.
    for as_player in [false, true] {
        let mut state = ready(16.0 / 9.0, 4, ClockTimeFormat::TwentyFourHour);
        start_fighting(&mut state);
        event(&mut state).duel.set_firing(false);
        event(&mut state).duel.set_driving(false);
        assert!(
            !state.arena.keeps_floor(),
            "precondition: no resting owners"
        );

        // Enter natural hill withdrawal.
        {
            let world = state.arena.held_mut(OWNER).unwrap();
            match state.active_event.as_mut().unwrap() {
                ActiveEvent::Tanks(t) => t.begin_withdrawal(world),
                _ => unreachable!(),
            }
        }
        assert_eq!(state.event_phase(), Some(EventPhase::Withdrawing));
        let floor_polys_before = full_width_floor_polygon_count(&state);
        assert!(
            floor_polys_before >= 1,
            "precondition: closed room floor renders before Duck joins"
        );

        if as_player {
            state.toggle_player_duck(1);
        } else {
            state.preview_event(ClockEventKind::Duck);
        }
        assert!(
            tick_until(&mut state, 90, |s| {
                s.arena
                    .world()
                    .and_then(|w| w.motion(duck_body()))
                    .is_some()
            }),
            "Duck should spawn during withdrawal (as_player={as_player})"
        );

        let floor_polys_during = full_width_floor_polygon_count(&state);
        assert!(
            floor_polys_during >= 1,
            "closed room floor must remain rendered behind Tanks hills when Duck joins (as_player={as_player})"
        );

        // Step across the entire remaining withdrawal plus 60 ticks on the
        // restored flat floor.
        let layout = Layout::new(state.aspect_ratio());
        let mut saw_tanks_finish = false;
        for step_idx in 0..(WITHDRAW_TICKS as usize + 60) {
            step_clock(&mut state);
            if state.event_kind().is_none() {
                saw_tanks_finish = true;
            }
            if let Some(m) = state.arena.world().and_then(|w| w.motion(duck_body())) {
                assert!(
                    m.position.y >= layout.floor_y - 0.5,
                    "Duck fell through floor during hill withdrawal at step {step_idx} (as_player={as_player}, y={:.2}, floor_y={:.2})",
                    m.position.y,
                    layout.floor_y
                );
            }
        }
        assert!(
            saw_tanks_finish,
            "Tanks must finish natural withdrawal during the run (as_player={as_player})"
        );
        let post = state
            .arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .expect("Duck survives full natural withdrawal");
        assert!(
            post.position.y >= layout.floor_y,
            "Duck stands cleanly on restored flat floor after natural withdrawal (as_player={as_player}, y={:.2})",
            post.position.y
        );
    }
}

#[test]
fn automatic_duck_exits_through_open_doorway_after_hill_withdrawal_and_player_rejoin() {
    // Regression for Codex #2 (Part A): automatic Duck joining Tanks' hills
    // creates physical side walls; after Tanks finishes (`leave_tanks_terrain`),
    // the far doorway must still open so the automatic Duck exits instead of
    // timing out behind a solid wall.
    let mut state = ready(16.0 / 9.0, 4, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    state.preview_event(ClockEventKind::Duck);
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    state.finish_event();
    assert_eq!(state.event_kind(), None);

    let mut outcome = None;
    for _ in 0..=(crate::events::duck::DUCK_TICKS as usize + 120) {
        if let Some(d) = state.duck_state()
            && d.outcome.is_some()
        {
            outcome = d.outcome;
            break;
        }
        step_clock(&mut state);
        if state.duck_state().is_none() {
            break;
        }
    }
    assert_eq!(
        outcome,
        Some(engine_common::ClockDuckOutcome::Exited),
        "automatic Duck must exit cleanly after leaving Tanks hills"
    );

    // Regression for Codex #2 (Part B): automatic Duck reclaiming a leased flat
    // course left behind by a player Duck whose exit never opened must also
    // open the far doorway and exit cleanly.
    let mut state2 = ready(16.0 / 9.0, 7, ClockTimeFormat::TwentyFourHour);
    assert!(state2.trigger_staged_event(ClockEventKind::Duck, None, true, Some(false)));
    assert!(tick_until(&mut state2, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    // Take over with player Duck (creates solid FAR_WALL) and start Tanks on
    // the flat course.
    state2.toggle_player_duck(1);
    state2.preview_event(ClockEventKind::Tanks);
    assert!(tick_until(
        &mut state2,
        (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
        |s| s.event_phase() == Some(EventPhase::Fighting)
    ));
    event(&mut state2).duel.set_firing(false);
    event(&mut state2).duel.set_driving(false);
    // Player departs before opening its exit -> flat course stays in `vacant`
    // with solid `FAR_WALL` still in the physics world.
    state2.finish_duck_visit();
    assert!(state2.arena.vacant.is_some());

    // Automatic Duck reclaims the vacant flat course and must exit cleanly.
    state2.preview_event(ClockEventKind::Duck);
    assert!(tick_until(&mut state2, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    let mut outcome2 = None;
    for _ in 0..=(crate::events::duck::DUCK_TICKS as usize + 120) {
        if let Some(d) = state2.duck_state()
            && d.outcome.is_some()
        {
            outcome2 = d.outcome;
            break;
        }
        step_clock(&mut state2);
        if state2.duck_state().is_none() {
            break;
        }
    }
    assert_eq!(
        outcome2,
        Some(engine_common::ClockDuckOutcome::Exited),
        "automatic Duck reclaiming a player-left leased flat course must exit cleanly"
    );
}

#[test]
fn tanks_on_steps_course_respects_full_hull_clearance_without_panicking() {
    // Regression for Codex #3: shelf admission must include the full
    // `hull_offset` (`(RESTS + 0.25) * scale`) so `beam_down_start` never
    // asserts `landing height exceeds below-face ceiling` on raised Steps
    // courses (notably aspect 2.25, seed 3).
    for aspect in [2.25_f32, 16.0 / 9.0, 4.0 / 3.0] {
        for seed in 0..6u64 {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: aspect,
                    event_profile: ClockEventProfile::Off,
                    time_format: ClockTimeFormat::TwentyFourHour,
                    duck_course_pattern: Some(engine_common::ClockDuckCoursePattern::Steps),
                    ..Default::default()
                },
                seed,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(23, 59, 58).unwrap(),
                )],
                Duration::ZERO,
            );
            state.preview_event(ClockEventKind::Duck);
            state.preview_event(ClockEventKind::Tanks);
            if state.event_kind() == Some(ClockEventKind::Tanks) {
                assert!(
                    tick_until(
                        &mut state,
                        (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
                        |s| s.event_phase() == Some(EventPhase::Fighting)
                    ),
                    "admitted Tanks on Steps course (aspect={aspect}, seed={seed}) must settle cleanly"
                );
                assert_clean_contact_diagnostics(&state);
            }
        }
    }
}

#[test]
fn duck_joining_tanks_hills_preserves_retained_soil() {
    // Regression for Codex #4: a Duck joining Tanks' hills has no course slabs
    // of its own and must report Ordinary closed-floor soil support so retained
    // soil is never detached/exported.
    let mut state = ready(16.0 / 9.0, 4, ClockTimeFormat::TwentyFourHour);
    state.admit_soil();
    step_clock(&mut state);
    let initial = state.soil().expect("soil habitat").accounting();
    assert!(initial.retained > 0, "precondition: soil retained");
    assert_eq!(initial.exported, 0);

    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    for _ in 0..60 {
        tick(&mut state);
    }
    let tanks_only = state.soil().unwrap().accounting();
    assert_eq!(tanks_only.retained, initial.retained);
    assert_eq!(tanks_only.exported, 0);

    state.preview_event(ClockEventKind::Duck);
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    for _ in 0..120 {
        tick(&mut state);
    }
    let during = state.soil().unwrap().accounting();
    assert_eq!(
        during.retained, initial.retained,
        "Duck joining Tanks hills must not detach retained soil"
    );
    assert_eq!(during.exported, 0);

    // Withdraw Tanks naturally and verify soil stays intact across handoff.
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        match state.active_event.as_mut().unwrap() {
            ActiveEvent::Tanks(t) => t.begin_withdrawal(world),
            _ => unreachable!(),
        }
    }
    for _ in 0..(WITHDRAW_TICKS as usize + 30) {
        step_clock(&mut state);
    }
    let after = state.soil().unwrap().accounting();
    assert_eq!(after.retained, initial.retained);
    assert_eq!(after.exported, 0);
}

#[test]
fn fallen_tank_during_finishing_shots_retires_before_resolution() {
    // Regression for Codex #6: a tank falling below the room during
    // `FinishingShots` (while the final shell is airborne) must retire via
    // `break_tank()` before `resolve()`, updating `retired_tank_mass` and
    // preventing the fallen tank from winning on health.
    let mut state = ready(16.0 / 9.0, 5, ClockTimeFormat::TwentyFourHour);
    state.preview_event(ClockEventKind::Duck);
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    state.preview_event(ClockEventKind::Tanks);
    assert!(tick_until(
        &mut state,
        (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
        |s| s.event_phase() == Some(EventPhase::Fighting)
    ));
    event(&mut state).duel.set_driving(false);
    event(&mut state).duel.set_firing(true);
    event(&mut state).duel.reset_reload(0);
    // Fire one high-arc shell from tank 0 so it stays airborne long enough to
    // enter FinishingShots.
    event(&mut state).duel.set_external_seat(
        0,
        Some(scenario_scorched_earth::SeatControls {
            drive: 0.0,
            aim: 0.0,
            power: 0.0,
            fire: true,
        }),
    );
    assert!(
        tick_until(&mut state, 60, |s| tanks(s).duel.active_shells() > 0),
        "expected an airborne shell before entering FinishingShots"
    );
    event(&mut state).duel.set_external_seat(0, None);
    event(&mut state).duel.set_firing(false);

    // Expire combat time so the next tick transitions into `FinishingShots`
    // while the shell is still in flight (with tank 0 otherwise at full health).
    event(&mut state).combat_ticks = COMBAT_TICKS - 1;
    tick(&mut state);
    assert_eq!(
        state.event_phase(),
        Some(EventPhase::FinishingShots),
        "must enter FinishingShots while shell is still airborne"
    );
    assert!(tanks(&state).duel.active_shells() > 0);

    // Drop tank 0 below the room bottom during `FinishingShots`.
    let bodies: Vec<BodyId> = tanks(&state).duel.tank_bodies(0).collect();
    let below = Layout::new(state.aspect_ratio()).bounds_min.y - 6.0;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        let hull_pos = world.motion(bodies[0]).unwrap().position;
        let shift = Vec2::new(-10.0 - hull_pos.x, below - hull_pos.y);
        for body in bodies {
            let m = world.motion(body).unwrap();
            assert!(world.set_pose(body, m.position + shift, m.angle, true));
        }
    }
    tick(&mut state);
    let diag_mid = state.tanks_state().expect("tanks active");
    assert_eq!(
        diag_mid.health_milli[0], 0,
        "fallen tank 0 must retire immediately during FinishingShots"
    );
    assert!(
        !diag_mid.present[0],
        "fallen tank 0 must be removed via break_tank during FinishingShots"
    );
    assert!(
        diag_mid.retired_tank_mass_milli > 0,
        "retired_tank_mass must account for fallen tank 0"
    );

    // Let the final shell land and resolve: tank 0 must NOT win!
    assert!(
        tick_until(&mut state, 600, |s| tanks(s).result.is_some()),
        "duel must resolve once airborne shell finishes"
    );
    assert_ne!(
        tanks(&state).result,
        Some(ResultKind::Left),
        "fallen tank 0 must never win the duel during FinishingShots"
    );
}

#[test]
fn blast_knock_disrupts_ledge_hang_preserving_stamina_and_counters() {
    // Regression for Codex #7: `on_blast_knock` must drop an active ledge hang
    // via `drop_ledge(Reason::Disrupted)` instead of `reset_ledge()`, preserving
    // drained energy, catch count, cooldown, rearm gate, and hull velocity.
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 16.0 / 9.0,
            event_profile: ClockEventProfile::Off,
            time_format: ClockTimeFormat::TwentyFourHour,
            duck_course_pattern: Some(engine_common::ClockDuckCoursePattern::Platforms),
            ..Default::default()
        },
        42,
    );
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(23, 59, 58).unwrap(),
        )],
        Duration::ZERO,
    );
    state.toggle_player_duck(1);
    let (session_id, seat) = state.player_duck_session().expect("player duck");
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));

    // Locate an elevated platform corner in the course and position the player
    // Duck beside it while holding Jump so it catches and hangs on the ledge.
    let (anchor, outward, radius) = {
        let duck = state.duck_visit.as_deref().expect("duck");
        let course = duck.terrain.course.as_ref().expect("platforms course");
        let surf = course
            .surfaces
            .iter()
            .find(|s| s.height > 1.0)
            .expect("raised platform surface");
        let local_x = surf.start;
        let world_pt = duck.terrain.render_position(Vec2::new(
            local_x,
            duck.terrain.layout.floor_y + surf.height,
        ));
        (-duck.terrain.direction, world_pt, duck.terrain.radius)
    };
    let (outward, anchor) = (anchor, outward);
    {
        let world = state.arena.held_mut(Owner::Visit).unwrap();
        assert!(world.set_pose(
            duck_body(),
            anchor + Vec2::new(outward * radius * 1.15, -radius * 0.6),
            0.0,
            true,
        ));
        assert!(world.set_velocity(duck_body(), Vec2::ZERO, 0.0, true));
    }

    // Hold Jump until the Duck catches and hangs long enough to spend energy.
    let mut hung_ticks = 0u32;
    for _ in 0..120 {
        ClockScenario::step(
            &mut state,
            &[ClockAction::player_duck_input(ClockDuckInput {
                player: seat,
                session_id,
                move_milli: 0,
                jump: true,
                run: false,
                dive: false,
            })],
            Duration::from_secs_f64(1.0 / 60.0),
        );
        let phase = state.duck_visit.as_deref().unwrap().ledge_state().phase;
        if phase == engine_common::ClockDuckLedgePhase::Hanging {
            hung_ticks += 1;
            if hung_ticks >= 45 {
                break;
            }
        }
    }
    assert!(
        hung_ticks >= 45,
        "precondition: player Duck should catch and hang on platform ledge (hung_ticks={hung_ticks}, ledge={:?})",
        state.duck_visit.as_deref().unwrap().ledge_state()
    );

    let energy_before = state
        .duck_visit
        .as_deref()
        .unwrap()
        .energy_meter()
        .expect("drained energy meter visible while hanging");
    let stats_before = state.duck_visit.as_deref().unwrap().ledge_state();
    assert!(
        energy_before < 0.95,
        "precondition: hanging must drain energy (energy_before={energy_before})"
    );
    assert!(stats_before.catches >= 1);

    let knock_vel = Vec2::new(14.0, 9.0);
    {
        let world = state.arena.held_mut(Owner::Visit).unwrap();
        assert!(world.set_velocity(duck_body(), knock_vel, 0.0, true));
    }
    // Regression for Codex N1: two simultaneous shell impacts in one step
    // increment `blast_knocks` by 2 while disrupting the active ledge hang once.
    state.duck_visit.as_deref_mut().unwrap().on_blast_knocks(2);

    let duck = state.duck_visit.as_deref().unwrap();
    let stats_after = duck.ledge_state();
    assert_eq!(duck.blast_knocks(), 2);
    assert_eq!(
        stats_after.phase,
        engine_common::ClockDuckLedgePhase::Dropping,
        "blast knock must detach the active ledge hang into Dropping"
    );
    assert!(
        duck.ledge_anchor(state.arena.world().unwrap()).is_none(),
        "blast knock must clear the active ledge attachment"
    );
    let energy_after = duck
        .energy_meter()
        .expect("energy meter must remain drained after disrupted blast release");
    assert!(
        (energy_after - energy_before).abs() < 1e-6,
        "blast knock must preserve drained energy (before={energy_before}, after={energy_after})"
    );
    assert_eq!(
        stats_after.catches, stats_before.catches,
        "blast knock must preserve ledge catch count"
    );
    assert_eq!(
        stats_after.releases,
        stats_before.releases + 1,
        "blast knock must record a disrupted ledge release"
    );
    assert_eq!(
        stats_after.reason,
        Some(engine_common::ClockDuckLedgeReason::Disrupted)
    );
    assert!(stats_after.rearm_required);
    assert!(stats_after.cooldown_ticks > 0);
    let vel_after = state
        .arena
        .world()
        .unwrap()
        .motion(duck_body())
        .unwrap()
        .linear_velocity;
    assert!(
        vel_after.distance_to(knock_vel) < 1e-4,
        "blast knock must preserve hull velocity (expected={knock_vel:?}, got={vel_after:?})"
    );
}

#[test]
fn vacant_course_rejoin_honors_staged_entry_side_and_rejects_asymmetric_flip() {
    // Regression for Codex #8 (Part A): reclaiming a vacant symmetric flat
    // course with an opposite staged `entry_right` spawns on the requested side
    // and reconciles `ENTRANCE_WALL` / `FAR_WALL`.
    let mut state = ready(16.0 / 9.0, 8, ClockTimeFormat::TwentyFourHour);
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, true, Some(false)));
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    state.preview_event(ClockEventKind::Tanks);
    assert!(tick_until(
        &mut state,
        (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
        |s| s.event_phase() == Some(EventPhase::Fighting)
    ));
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);
    state.finish_duck_visit();
    assert!(state.arena.vacant.is_some());

    // Now stage a RIGHT-entry Duck onto the vacant symmetric flat course.
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, true, Some(true)));
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    let duck_x = state
        .arena
        .world()
        .unwrap()
        .motion(duck_body())
        .unwrap()
        .position
        .x;
    assert!(
        duck_x > 20.0,
        "right-entry Duck reclaiming symmetric vacant flat course must spawn on right side (x={duck_x:.2})"
    );
    assert!(
        !state.duck_state().unwrap().left_to_right,
        "rejoined flat course must run right-to-left"
    );

    // Regression for Codex #8 (Part B): reclaiming an asymmetric vacant course
    // (Steps) with an incompatible staged `entry_right` must be rejected
    // cleanly without relocating live platforms under the fighting tanks, while
    // the matching side is accepted.
    let mut state2 = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 16.0 / 9.0,
            event_profile: ClockEventProfile::Off,
            time_format: ClockTimeFormat::TwentyFourHour,
            duck_course_pattern: Some(engine_common::ClockDuckCoursePattern::Steps),
            ..Default::default()
        },
        5,
    );
    ClockScenario::step(
        &mut state2,
        &[ClockAction::set_reading(
            ClockReading::new(23, 59, 58).unwrap(),
        )],
        Duration::ZERO,
    );
    assert!(state2.trigger_staged_event(ClockEventKind::Duck, None, false, Some(false)));
    assert!(tick_until(&mut state2, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    state2.preview_event(ClockEventKind::Tanks);
    assert!(tick_until(
        &mut state2,
        (BEAM_DOWN_TICKS + SETTLE_TICKS + 10) as usize,
        |s| s.event_phase() == Some(EventPhase::Fighting)
    ));
    event(&mut state2).duel.set_firing(false);
    event(&mut state2).duel.set_driving(false);
    state2.finish_duck_visit();
    assert!(state2.arena.vacant.is_some());

    // Opposite side (right) on asymmetric vacant course -> cleanly refused.
    assert!(
        !state2.trigger_staged_event(ClockEventKind::Duck, None, false, Some(true)),
        "incompatible entry_right on asymmetric vacant course must be rejected"
    );
    assert!(state2.duck_state().is_none());
    assert!(state2.arena.vacant.is_some());

    // Matching side (left) on asymmetric vacant course -> accepted!
    assert!(
        state2.trigger_staged_event(ClockEventKind::Duck, None, false, Some(false)),
        "matching entry_right on asymmetric vacant course must succeed"
    );
    assert!(state2.duck_state().is_some());
}

#[test]
fn duck_traverses_tall_hill_crest_beneath_standing_digits_while_colliding_with_loose_blocks() {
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
            ClockReading::new(12, 35, 0).unwrap(),
        )],
        Duration::ZERO,
    );
    start_fighting(&mut state);
    event(&mut state).duel.set_firing(false);
    event(&mut state).duel.set_driving(false);

    // Join Duck from the left onto the raised hills where the left ridge rises
    // close beneath digit '2's bottom bar (~2.5 m gap vs Duck's 2.8 m circle).
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, false, Some(false)));
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    // N6: Explicitly claim Duck and hold both Tanks with neutral brain controls
    // so every Duck command is verified accepted and no stray shots strike the
    // standing digits during traversal.
    assert!(
        state.claim_duck_for_brain(),
        "must claim live duck for brain controls"
    );
    let neutral_tank = engine_common::brain_controls::TankControls::default();
    let face_hits_before = state.tanks_state().expect("tanks active").face_hits;

    // Drive Duck steadily rightward over the tall hill crest beneath '2'.
    let mut max_x = f32::NEG_INFINITY;
    for _ in 0..420 {
        assert!(state.set_brain_tank_controls(0, Some(neutral_tank)));
        assert!(state.set_brain_tank_controls(1, Some(neutral_tank)));
        assert!(
            state.set_brain_duck_controls(engine_common::brain_controls::CreatureControls {
                move_milli: 1000,
                jump: false,
                run: true,
                dive: false,
            }),
            "claimed duck must accept brain controls on every tick"
        );
        step_clock(&mut state);
        if let Some(m) = state.arena.world().and_then(|w| w.motion(duck_body())) {
            max_x = max_x.max(m.position.x);
        }
    }
    assert_eq!(
        state.tanks_state().expect("tanks active").face_hits,
        face_hits_before,
        "standing clock digits must stay intact during controlled duck traversal"
    );
    assert!(
        max_x > 10.0,
        "claimed Duck must traverse raised Tanks hill crest beneath standing digit '2' without head pinch (max_x={max_x:.2}m)"
    );

    // Verify Duck still collides physically with loose shell-blasted digit
    // blocks (`TANKS_CELLS`), even though standing `TANKS_DIGITS` ignore Duck.
    assert!(state.set_brain_tank_controls(0, None));
    assert!(state.set_brain_tank_controls(1, None));
    event(&mut state).duel.set_firing(true);
    to_the_first_face_hit(&mut state);
    assert!(state.set_brain_tank_controls(0, Some(neutral_tank)));
    assert!(state.set_brain_tank_controls(1, Some(neutral_tank)));
    let block_body = tanks(&state).damage.blocks()[0].1;
    let duck_pos = state
        .arena
        .world()
        .and_then(|w| w.motion(duck_body()))
        .expect("duck present")
        .position;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(block_body, duck_pos + Vec2::new(0.0, 3.4), 0.0, true));
        assert!(world.set_velocity(block_body, Vec2::new(0.0, -8.0), 0.0, true));
    }
    let mut hit_duck = false;
    for _ in 0..30 {
        assert!(state.set_brain_tank_controls(0, Some(neutral_tank)));
        assert!(state.set_brain_tank_controls(1, Some(neutral_tank)));
        assert!(state.set_brain_duck_controls(
            engine_common::brain_controls::CreatureControls::default()
        ));
        step_clock(&mut state);
        let world = state.arena.world().unwrap();
        for contact in world.contact_events() {
            let (a, b) = (contact.collider_a.entity, contact.collider_b.entity);
            if (a == block_body.entity && b == duck_body().entity)
                || (b == block_body.entity && a == duck_body().entity)
            {
                hit_duck = true;
            }
        }
        if hit_duck {
            break;
        }
    }
    assert!(
        hit_duck,
        "loose shell-blasted TANKS_CELLS block must still physically collide with Duck"
    );
}

#[test]
fn neural_joust_crow_observes_standing_tanks_digits_while_duck_ignores_them() {
    // B2 regression: while Tanks owns standing `TANKS_DIGITS` (and Joust crows
    // suppress duplicate `CROW_DIGITS`), a neural crow's polar sensor must see
    // the standing digit geometry via `JOUST_CROW` while a Duck at the exact
    // same pose ignores standing `TANKS_DIGITS` via `DUCK_COLLISION`.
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
            ClockReading::new(12, 35, 0).unwrap(),
        )],
        Duration::ZERO,
    );
    start_fighting(&mut state);
    let neutral_tank = engine_common::brain_controls::TankControls::default();
    assert!(state.set_brain_tank_controls(0, Some(neutral_tank)));
    assert!(state.set_brain_tank_controls(1, Some(neutral_tank)));

    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, false, Some(false)));
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    assert!(state.claim_duck_for_brain());
    assert!(state.preview_crows(1));
    assert!(state.claim_crow_visit_for_brain());
    step_clock(&mut state);

    let perch = state.scene_digit_perches(2)[0];
    let probe_pos = perch + Vec2::new(0.0, 2.5);
    let crow_body_id = BodyId::new(PhysicsId::new(canonical::CROW.start), BodyRole::PRIMARY);
    let standing_digit_entity = PhysicsId::new(canonical::TANKS_DIGITS.start);
    let crow_sensor = state.crow_polar_sensor_shared().expect("crow polar sensor");
    let duck_sensor = state.duck_polar_sensor_shared().expect("duck polar sensor");

    // 1. Place neural crow right above standing digit 2 (with duck parked far away).
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(crow_body_id, probe_pos, 0.0, true));
        assert!(world.set_velocity(crow_body_id, Vec2::ZERO, 0.0, true));
        assert!(world.set_pose(duck_body(), Vec2::new(-55.0, -25.0), 0.0, true));
    }
    let mut crow_obs = engine_rapier::world::polar::policy::CreatureObservation::default();
    state
        .crow_polar_observation_into(
            0,
            &crow_sensor,
            engine_common::brain_controls::CrowControls::default(),
            &mut crow_obs,
        )
        .expect("neural crow observation");
    let crow_digit_rays = crow_obs
        .geometry
        .ray_sources
        .iter()
        .filter(|src| src.is_some_and(|c| c.entity == standing_digit_entity))
        .count();
    assert!(
        crow_digit_rays > 0,
        "B2: neural Joust crow polar sensor must detect standing TANKS_DIGITS (got {crow_digit_rays} rays)"
    );

    // 2. Place duck at the exact same probe pose above standing digit 2.
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(duck_body(), probe_pos, 0.0, true));
        assert!(world.set_velocity(duck_body(), Vec2::ZERO, 0.0, true));
        assert!(world.set_pose(crow_body_id, Vec2::new(-55.0, 25.0), 0.0, true));
    }
    let duck_ctx = engine_rapier::world::polar::policy::CreatureContext {
        goal: engine_rapier::navigation::NavigationGoal::target(
            0,
            Vec2::new(50.0, -30.0),
            Vec2::ZERO,
        ),
        remaining_seconds: 10.0,
        previous_move: 0.0,
        previous_jump: false,
        previous_run: false,
        previous_dive: false,
    };
    let duck_obs = state
        .duck_polar_observation(&duck_sensor, duck_ctx)
        .expect("duck polar observation");
    let duck_digit_rays = duck_obs
        .geometry
        .ray_sources
        .iter()
        .filter(|src| src.is_some_and(|c| c.entity == standing_digit_entity))
        .count();
    assert_eq!(
        duck_digit_rays, 0,
        "Duck polar sensor must ignore standing TANKS_DIGITS (got {duck_digit_rays} rays)"
    );
}

#[test]
fn non_tanks_crow_perch_mask_transitions_preserve_duck_support() {
    // N1 regression: outside Tanks, scripted crow perches alternate between
    // `CROW_PERCH_ALL` and `crow_perch(held)`. Neither mask may exclude
    // `DUCK_BODY`, so a Duck resting on a non-Tanks crow perch stays supported
    // when the crow drops below the perch height.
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
            ClockReading::new(12, 35, 0).unwrap(),
        )],
        Duration::ZERO,
    );
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, true, Some(false)));
    assert!(tick_until(&mut state, 120, |s| {
        s.arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .is_some()
    }));
    assert!(state.claim_duck_for_brain());
    assert!(state.preview_crows(1));

    let perch = state.scene_digit_perches(2)[0];
    let floor_y = state.scene_floor_y();
    assert!(state.direct_scripted_crow(0, perch, false));
    assert!(
        tick_until(&mut state, 360, |s| {
            let crow_landed = s
                .crow_state()
                .is_some_and(|c| c.phase == engine_common::ClockCrowPhase::Perched);
            let perch_present = s.arena.world().is_some_and(|w| {
                w.entity_ids()
                    .any(|id| canonical::CROW_PERCHES.contains(&id.value()))
            });
            crow_landed && perch_present
        }),
        "scripted crow should place and land on digit 2 perch"
    );

    // Place the Duck directly on top of the active non-Tanks crow perch.
    let duck_radius = state.duck_visit.as_ref().expect("duck visit").radius;
    {
        let world = state.arena.held_mut(Owner::Visit).unwrap();
        assert!(world.set_pose(
            duck_body(),
            perch + Vec2::new(0.0, duck_radius + 0.05),
            0.0,
            true,
        ));
        assert!(world.set_velocity(duck_body(), Vec2::ZERO, 0.0, true));
    }
    for _ in 0..15 {
        assert!(state.set_brain_duck_controls(
            engine_common::brain_controls::CreatureControls::default()
        ));
        step_clock(&mut state);
    }

    // Direct crow down to the floor so its feet drop below `perch.y`, switching
    // the perch collider from `CROW_PERCH_ALL` to `arena::crow_perch(0)`.
    assert!(state.direct_scripted_crow(0, Vec2::new(-50.0, floor_y), false));
    let mut below_ticks = 0u32;
    for _ in 0..360 {
        assert!(state.set_brain_duck_controls(
            engine_common::brain_controls::CreatureControls::default()
        ));
        step_clock(&mut state);
        if let Some(c) = state.crow_state()
            && (c.position_milli[1] as f32 / 1000.0) < perch.y - 2.0
        {
            below_ticks += 1;
        }
        let duck_y = state
            .arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .expect("duck alive")
            .position
            .y;
        assert!(
            duck_y >= perch.y - 0.5,
            "N1: Duck must remain supported on non-Tanks crow perch after CROW_PERCH_ALL -> crow_perch(0) (duck_y={duck_y:.2}, perch_y={:.2})",
            perch.y
        );
        if below_ticks >= 30 {
            break;
        }
    }
    assert!(
        below_ticks >= 30,
        "precondition: crow must fly below perch height for >=30 ticks to test CROW_PERCH_ALL -> crow_perch(0) (got {below_ticks})"
    );

    // Direct crow back above `perch.y` (offset laterally from the Duck) so the
    // perch collider transitions back `arena::crow_perch(0) -> CROW_PERCH_ALL`.
    assert!(state.direct_scripted_crow(0, Vec2::new(perch.x - 14.0, perch.y + 4.0), false));
    let mut above_ticks = 0u32;
    for _ in 0..360 {
        assert!(state.set_brain_duck_controls(
            engine_common::brain_controls::CreatureControls::default()
        ));
        step_clock(&mut state);
        if let Some(c) = state.crow_state()
            && (c.position_milli[1] as f32 / 1000.0) > perch.y + 1.0
        {
            above_ticks += 1;
        }
        let duck_y = state
            .arena
            .world()
            .and_then(|w| w.motion(duck_body()))
            .expect("duck alive")
            .position
            .y;
        assert!(
            duck_y >= perch.y - 0.5,
            "N1: Duck must remain supported on non-Tanks crow perch after crow_perch(0) -> CROW_PERCH_ALL (duck_y={duck_y:.2}, perch_y={:.2})",
            perch.y
        );
        if above_ticks >= 30 {
            break;
        }
    }
    assert!(
        above_ticks >= 30,
        "precondition: crow must climb back above perch height for >=30 ticks to test crow_perch(0) -> CROW_PERCH_ALL (got {above_ticks})"
    );
}
