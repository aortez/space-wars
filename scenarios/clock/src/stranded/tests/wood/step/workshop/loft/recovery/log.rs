//! Arrange loose timber after the bank drains. Let the pilot choose
//! where to put its boots, how to free each piece and when to fly.
use super::*;

// The roof rests on the end nearer the mill. Only the other end
// has enough room for the boots. The pilot must change grips below.
pub(super) fn log_pickup() -> (ClockState, Loft) {
    let mut state = outbound(Roof, Climbing(5.));
    interrupt_flight(&mut state, ClockRainAmount::Light);
    let loft = workshop(&state).loft().unwrap();
    for _ in 0..SECOND {
        advance_clock(&mut state);
    }
    let log = bank_logs(&state)[1];
    crossing::lay_on(&mut state, loft.roof.timber.body, log, 0.25);
    (state, loft)
}

fn after_stock_stop() -> (ClockState, Loft) {
    let (mut state, loft) = log_pickup();
    let falls = spaceling(&state).knockdowns;
    let mut landed = None;
    let mut picked_up = false;
    for _ in 0..18 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let job = workshop(&state);
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_ne!(job.stage, Work::Milling);
        assert_eq!(pilot.knockdowns, falls);
        if job.stage == Work::Returning
            && let Some(log) = job.landing_log()
        {
            assert!(loft.stock_peg().anchored(world));
            assert!(pilot.spaceling.grip(world).is_none());
            if let Some(contact) = suit.support {
                assert_ne!(contact.collider.entity, loft.roof.timber.body.entity);
                if contact.collider == log {
                    landed = Some(log);
                }
            }
        }
        if !picked_up && let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(grip.collider.entity, loft.roof.timber.body.entity);
            assert_eq!(grip.side, loft.side);
            assert_eq!(suit.support.unwrap().collider, landed.unwrap());
            picked_up = true;
            break;
        }
    }
    assert!(picked_up);
    let world = state.arena.world().unwrap();
    assert!(loft.stock_peg().anchored(world));
    let hand = spaceling(&state).spaceling.grip(world).unwrap();
    assert_eq!(hand.collider.entity, loft.roof.timber.body.entity);
    (state, loft)
}

#[test]
fn secure_the_deck_before_flying_to_the_log_and_pull_the_original_roof_again() {
    let (mut state, loft) = after_stock_stop();
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert_eq!(pilot.spaceling.grip(world).unwrap().side, loft.side);
    let falls = pilot.knockdowns;
    start(&mut state, ClockEventKind::Rain);
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        assert!(pilot.spaceling.grip(state.arena.world().unwrap()).is_none());
        assert!(pilot.spaceling.energy() > 0.);
        assert_eq!(pilot.swim.breath_used, 0);
    }
    wait_for(&mut state, Work::Inside, 60);
    assert_eq!(spaceling(&state).knockdowns, falls);
    assert!(loft.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, loft);
}

#[test]
fn even_a_short_haul_can_need_a_stop_on_the_branch_to_reach_cover() {
    stop_on_branch(5.);
}

#[test]
fn leave_enough_charge_to_cross_over_the_digit_after_the_climb() {
    // At the earlier point there is more charge left, but the
    // pilot still has to allow for the climb over the digit.
    stop_on_branch(6.);
}

fn stop_on_branch(gap: f32) {
    let (mut state, loft) = after_stock_stop();
    follow_load(&mut state, loft, Roof, Approaching(gap));
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert_eq!(pilot.spaceling.grip(world).unwrap().side, -loft.side);
    assert!(!pilot.spaceling.snapshot(world).unwrap().grounded());
    let falls = pilot.knockdowns;
    let mut landed = false;
    start(&mut state, ClockEventKind::Rain);
    for _ in 0..12 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(suit.energy > flight::RESERVE);
        assert_eq!(pilot.knockdowns, falls);
        landed |= suit
            .support
            .is_some_and(|s| s.collider == loft.roof.support);
        if pilot.phase == Phase::Sheltering {
            assert!(landed);
            return;
        }
    }
    panic!("the pilot did not reach a sheltered digit");
}

#[test]
fn rain_cancels_the_pickup_but_leaves_the_dry_log_in_reach() {
    let (mut state, loft) = log_pickup();
    for _ in 0..16 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        if workshop(&state).landing_log().is_some()
            && (spaceling(&state).feet.x - world.motion(loft.roof.timber.body).unwrap().position.x)
                .abs()
                < 2.
        {
            break;
        }
    }
    let job = workshop(&state);
    assert_eq!(job.stage, Work::Returning);
    let log = job.landing_log().unwrap();
    let loft = job.loft().unwrap();
    let pilot = spaceling(&state);
    let falls = pilot.knockdowns;
    let world = state.arena.world().unwrap();
    assert!(loft.stock_peg().anchored(world));
    assert!(!pilot.spaceling.snapshot(world).unwrap().grounded());
    start(&mut state, ClockEventKind::Rain);
    let mut landed = false;
    let mut sheltered = false;
    while state.active_event.is_some() {
        advance_clock(&mut state);
        assert_eq!(workshop(&state).stage, Work::Away);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(suit.energy > 0.);
        if !sheltered {
            landed |= suit.support.is_some_and(|s| s.collider == log);
            sheltered = pilot.phase == Phase::Sheltering;
        }
    }
    assert!(landed && sheltered);
    wait_for(&mut state, Work::Inside, 60);
    assert_eq!(spaceling(&state).knockdowns, falls);
    assert!(loft.intact(state.arena.world().unwrap()));
}

#[test]
fn a_roof_that_tips_past_the_middle_of_the_branch_can_be_pulled_back() {
    let mut state = straddling_roof();
    let loft = workshop(&state).loft().unwrap();
    caught_on(
        &mut state,
        loft.roof.timber.body,
        loft.roof.support,
        0.,
        Rest::Upright,
    );
    let falls = spaceling(&state).knockdowns;
    let roof = loft.roof;
    let mut pulls = 0;
    let mut holding = false;
    for _ in 0..60 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        assert_eq!(pilot.knockdowns, falls);
        let grip = pilot.spaceling.grip(world);
        if !holding
            && grip.is_some_and(|g| g.collider.entity == roof.timber.body.entity)
            && pilot
                .spaceling
                .snapshot(world)
                .unwrap()
                .support
                .is_some_and(|s| s.collider == roof.support)
        {
            let (low, high) = world.body_solid_bounds(roof.timber.body).unwrap();
            if pulls == 0 {
                assert!(high.y - low.y > 0.45);
            } else {
                let branch = world.collider_body(roof.support).unwrap();
                let x = world.motion(branch).unwrap().position.x;
                assert!(high.x - low.x > 0.45);
                assert!(high.x < x || low.x > x);
            }
            pulls += 1;
        }
        holding = grip.is_some();
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert_eq!(pulls, 2);
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert!(loft.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, loft);
}

#[test]
fn land_clear_of_the_overhanging_roof_then_step_in_and_lift_it() {
    let (mut state, loft) = crossing::second_drain();
    let log = bank_logs(&state)[1];
    crossing::lay_on(&mut state, loft.roof.timber.body, log, -0.46);
    wait_for(&mut state, Work::Returning, 6);
    let falls = spaceling(&state).knockdowns;
    let world = state.arena.world().unwrap();
    let roof = loft.roof.timber.body;
    let Some(BoardWork::FromLog {
        support,
        feet,
        pull: false,
    }) = loft.inspect(&spaceling(&state).spaceling, world)
    else {
        panic!("expected to lift the roof from the log");
    };
    let log = world.collider_body(support).unwrap();
    let (edge, _) = world.body_solid_bounds(log).unwrap();
    let original = world.motion(roof).unwrap().position;
    let (corner, _) = world.body_solid_bounds(roof).unwrap();
    assert!(corner.x + 0.20 < edge.x && edge.x < original.x);
    assert!(feet.x - original.x > 0.50);
    let mut landed = false;
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        landed |= suit.support.is_some_and(|s| s.collider == support);
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(grip.collider.entity, roof.entity);
            assert_eq!(suit.support.unwrap().collider, support);
            assert!((pilot.feet.x - original.x).abs() < 0.45);
            break;
        }
        assert!(world.motion(roof).unwrap().position.distance_to(original) < 0.02);
    }
    assert!(
        landed
            && spaceling(&state)
                .spaceling
                .grip(state.arena.world().unwrap())
                .is_some()
    );
    wait_for(&mut state, Work::Inside, 50);
    assert_eq!(spaceling(&state).knockdowns, falls);
    assert!(loft.intact(state.arena.world().unwrap()));
}
