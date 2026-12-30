//! Physical interactions between Crows (scripted flocks and player Joust crows)
//! and Tanks sharing the Clock arena.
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

#[test]
fn crow_and_tanks_coexist_in_both_orders_and_perches_never_steal_shells() {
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

    // While TANKS_DIGITS is live, a shell-group ray aimed at any perched top
    // digit cell must hit TANKS_DIGITS (never a duplicate CROW_PERCHES box).
    let world = state.arena.world().expect("arena world");
    assert!(world.contains_entity(digits::BODY));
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
        "shell ray aimed at perched digit cell must hit TANKS_DIGITS, not CROW_PERCHES"
    );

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
    let diag = tanks(&state2).duel.contact_diagnostics();
    assert_eq!(diag.rejected_batches, 0);
    assert_eq!(diag.refused_bindings, 0);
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

    // Keep stepping: the crow tumbles with carried momentum, then catches air
    // and keeps flying/recovering cleanly without dying or leaving NaNs.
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
        "crow must carry knockback momentum across multiple tumble ticks instead of instantly zeroing velocity"
    );
    let diag = tanks(&state).duel.contact_diagnostics();
    assert_eq!(diag.rejected_batches, 0);
    assert_eq!(diag.refused_bindings, 0);
}

#[test]
fn shell_blast_on_perched_digit_knocks_cell_loose_and_evicts_crow() {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    // Pause firing while the crow enters and perches cleanly on a standing digit.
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
    let escapes_before = perched.escapes;

    // Knock the perched digit cell loose with a burst right at that cell (same
    // path a face-hitting shell takes), and verify the crow immediately leaves
    // its perch and escapes rather than hovering over the missing cell.
    let layout = tanks(&state).layout;
    let burst = layout.slot_cell_center(
        usize::from(slot),
        GridCell {
            x: cx as i8,
            y: cy as i8,
        },
    );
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
        let scale = tanks_ev.duel.placement().scale;
        tanks_ev.damage.knock_loose(
            world,
            layout,
            segments,
            surfaces,
            burst,
            Vec2::new(10.0, 8.0),
        );
        knock_crows_from_impact(world, burst, Vec2::new(10.0, 8.0), digits::BODY, scale);
    }

    assert!(
        tanks(&state).damage.knocked_loose() > 0,
        "shelled digit cell must detach"
    );
    tick(&mut state);
    if let Some(after) = state.crow_state() {
        assert_ne!(
            after.phase,
            CrowPhase::Perched,
            "crow must startle off a shelled digit immediately"
        );
        assert!(
            after.escapes > escapes_before,
            "shell blast on perched digit must increment escapes (before={escapes_before}, after={})",
            after.escapes
        );
    }
}

#[test]
fn low_ground_crow_does_not_block_tanks_and_lifts_off_from_rising_hills() {
    let mut state = ready(16.0 / 9.0, 5, ClockTimeFormat::TwentyFourHour);
    assert!(state.preview_crows(1));
    tick(&mut state);

    // Place the crow right down at floor_y inside Tanks' 12.1 m hill band.
    let layout = Layout::new(state.aspect_ratio());
    let crow_id = crow_body(0).id();
    {
        let world = state.arena.held_mut(Owner::Crow).unwrap();
        assert!(world.set_pose(crow_id, Vec2::new(-10.0, layout.floor_y + 1.0), 0.0, true));
        assert!(world.set_velocity(crow_id, Vec2::ZERO, 0.0, true));
    }

    // Tanks admission must not be blocked by the low crow.
    assert_eq!(state.event_blocked_by_arena(ClockEventKind::Tanks), None);
    state.preview_event(ClockEventKind::Tanks);
    assert_eq!(state.event_kind(), Some(ClockEventKind::Tanks));
    assert!(!state.crow_ground_available());

    // Step through Raising: crow lifts cleanly above the rising hills.
    for _ in 0..140 {
        tick(&mut state);
    }
    if let Some(crow) = state.crow_state() {
        let y = crow.position_milli[1] as f32 / 1000.0;
        assert!(
            y > layout.floor_y + 5.0,
            "crow should lift clear of Tanks' rising hills (y={y:.2}, floor_y={:.2})",
            layout.floor_y
        );
    }
}

#[test]
fn player_joust_crow_coexists_with_tanks_without_duplicate_digits_and_takes_blast_knock() {
    let mut state = ready(4.0 / 3.0, 2, ClockTimeFormat::TwentyFourHour);
    start_fighting(&mut state);
    ClockScenario::step(
        &mut state,
        &[ClockAction::toggle_player_crow(1)],
        Duration::ZERO,
    );
    let (session_id, seat) = state.player_crow_session().expect("player crow active");
    assert!(state.player_crow_state().is_some());
    tick(&mut state);

    // Player Joust crow must reuse TANKS_DIGITS and never spawn CROW_DIGITS.
    let world = state.arena.world().expect("arena world");
    assert!(world.contains_entity(digits::BODY));
    assert!(
        !world.contains_entity(PhysicsId::new(canonical::CROW_DIGITS.start)),
        "Joust crow must not duplicate TANKS_DIGITS"
    );

    // Wait for a live fired cannon shell, then place the player Joust crow in
    // its path while holding horizontal steering: the real shell must detonate
    // on the Joust crow and carry knockback momentum across ticks instead of
    // instant-clamping to max_air.
    let shell = loop {
        tick(&mut state);
        if let Some(shot) = tanks(&state).duel.shells().find(|s| s.age >= 10) {
            break shot;
        }
    };
    let crow_id = crate::crow::body::joust_crow().id();
    let pitch = tanks(&state).layout.pitch;
    let radius = pitch * crate::crow::body::RADIUS_PITCH;
    let intercept = shell.position
        + shell.velocity.normalized() * (radius + 1.2 * shell.velocity.length() / 60.0);
    let feet = Vec2::new(intercept.x, intercept.y - radius);
    {
        let world = state.arena.held_mut(OWNER).unwrap();
        assert!(world.set_pose(crow_id, feet, 0.0, true));
        assert!(world.set_velocity(crow_id, Vec2::ZERO, 0.0, true));
    }

    let mut hit_joust = false;
    let mut carried_speed = 0.0f32;
    for _ in 0..8 {
        ClockScenario::step(
            &mut state,
            &[ClockAction::player_crow_input(ClockCrowInput {
                player: seat,
                session_id,
                move_x_milli: 1000,
                flap_y_milli: 0,
                flap: false,
                peck: false,
            })],
            Duration::from_secs_f64(1.0 / 60.0),
        );
        if tanks(&state)
            .duel
            .impacts()
            .iter()
            .any(|imp| imp.collider.entity == crow_id.entity)
        {
            hit_joust = true;
            // Step one more tick while steering so `player_crow.drive` commits
            // the preserved knockback velocity into the physics world.
            ClockScenario::step(
                &mut state,
                &[ClockAction::player_crow_input(ClockCrowInput {
                    player: seat,
                    session_id,
                    move_x_milli: 1000,
                    flap_y_milli: 0,
                    flap: false,
                    peck: false,
                })],
                Duration::from_secs_f64(1.0 / 60.0),
            );
            carried_speed = state
                .arena
                .world()
                .and_then(|w| w.motion(crow_id))
                .expect("joust crow alive")
                .linear_velocity
                .length();
            break;
        }
    }
    assert!(
        hit_joust,
        "live cannon shell should hit the player Joust crow"
    );
    assert!(
        carried_speed >= 15.0,
        "Joust crow must preserve shell knockback momentum even while steering (got {carried_speed:.2} m/s)"
    );
}
