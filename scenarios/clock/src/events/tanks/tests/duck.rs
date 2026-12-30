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
    //    physical bounce, zero armor damage to tank 0, zero unpriced contacts!
    let health_before = tanks(&state).duel.tanks(state.arena.world().unwrap())[0].health;
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(duck_body(), tank_pos + Vec2::new(0.0, 2.2), 0.0, true));
        assert!(world.set_velocity(duck_body(), Vec2::new(0.0, -6.0), 0.0, true));
    }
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
    }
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
