use super::*;
use engine_common::{
    ClockDuckFlapHold, ClockDuckLedgePhase as Phase, ClockDuckLedgeReason as Reason,
};

fn ready(aspect: f32, direction: f32) -> TestDuck {
    let mut duck = TestDuck::new_player(Layout::new(aspect), 42, None, 1, 1);
    duck.face(direction);
    for _ in 0..OPENING_TICKS {
        duck.step();
    }
    duck
}

// Ordinary spawn and controls only: no actuator commands or body placement.
fn jump_to_flap(duck: &mut TestDuck, hold: bool) {
    for _ in 0..65 {
        let steer = if duck.position().unwrap().x > duck.radius * 5.6 {
            (-duck.direction * 300.0) as i16
        } else {
            0
        };
        let jump = if duck.jumps == 0 {
            duck.grounded()
        } else {
            hold
        };
        duck.set_player_input(steer, jump, false, false);
        duck.step();
        if duck.ledge_state().phase == Phase::Hanging {
            return;
        }
    }
}

#[test]
fn player_hold_catches_release_hangs_and_fresh_press_climbs_without_auto_hop() {
    for aspect in [5.0 / 3.0, 4.0 / 3.0, 0.6] {
        for direction in [-1.0, 1.0] {
            let mut duck = ready(aspect, direction);
            jump_to_flap(&mut duck, true);
            assert_eq!(
                duck.ledge_state().phase,
                Phase::Hanging,
                "{:?}",
                duck.diagnostics()
            );
            assert_eq!(duck.jumps, 1);
            let anchor = duck.ledge_anchor();
            for _ in 0..60 {
                duck.step();
                assert_eq!(duck.ledge_state().phase, Phase::Hanging);
                assert_eq!(duck.ledge_state().climbs, 0, "launch hold cannot climb");
            }
            let counts = (
                duck.arena.world().unwrap().body_count(),
                duck.arena.world().unwrap().collider_count(),
            );
            duck.set_player_input(0, false, false, false);
            for _ in 0..120 {
                let grip = duck.energy_fraction();
                duck.step();
                assert_eq!(duck.ledge_state().phase, Phase::Hanging);
                assert!(duck.energy_fraction() < grip, "hanging spends grip");
                assert_eq!(duck.ledge_anchor(), anchor);
                assert_eq!(
                    duck.diagnostics().flaps[0].hold,
                    Some(ClockDuckFlapHold::Attachment)
                );
                assert!(duck.ledge_state().clearance_queries <= 64);
                assert_eq!(
                    (
                        duck.arena.world().unwrap().body_count(),
                        duck.arena.world().unwrap().collider_count()
                    ),
                    counts
                );
            }
            let grip = duck.energy_fraction();
            duck.set_player_input(0, true, false, false);
            for _ in 0..150 {
                duck.step();
                if duck.ledge_state().climbs == 1 {
                    break;
                }
            }
            assert_eq!(duck.ledge_state().climbs, 1);
            assert_eq!(duck.energy_fraction(), grip, "climbing spends no grip");
            assert!(duck.grounded());
            for _ in 0..30 {
                duck.step();
            }
            assert_eq!(duck.jumps, 1, "climb hold cannot become a landing jump");
            duck.set_player_input(0, false, false, false);
            duck.step();
            duck.set_player_input((direction * 1000.0) as i16, true, false, false);
            duck.step();
            assert_eq!(duck.jumps, 2, "a fresh grounded press still jumps");
        }
    }
}

#[test]
fn player_grip_lasts_four_seconds_and_two_seconds_of_standing_refill_it() {
    for direction in [-1.0, 1.0] {
        let mut duck = ready(5.0 / 3.0, direction);
        assert_eq!((duck.energy_fraction(), duck.energy_meter()), (1.0, None));
        jump_to_flap(&mut duck, true);
        assert_eq!(duck.ledge_state().phase, Phase::Hanging);
        duck.set_player_input(0, false, false, false);
        // Jumping up to the ledge spends takeoff + ascent energy from the
        // unified pool, and each hang tick spends `1 / full` of it.
        let full = duck.full_grip();
        assert_eq!(full, duck.movement.ticks(ledge::GRIP_TICKS));
        let left = (duck.energy_fraction() * full as f32 - 1e-6).ceil() as u32;
        assert!(
            left > full / 2 && left < full,
            "left={left} full={full} energy={}",
            duck.energy_fraction()
        );
        for _ in 1..left {
            duck.step();
            assert_eq!(duck.ledge_state().phase, Phase::Hanging);
        }
        let last_tick_meter = duck.energy_meter().expect("still holding last tick");
        assert!(
            last_tick_meter > 0.0 && last_tick_meter <= 1.0 / full as f32 + 1e-5,
            "meter={last_tick_meter}"
        );
        duck.step();
        assert!(!duck.ledge_attached());
        assert_eq!(duck.ledge_state().reason, Some(Reason::OutOfGrip));
        assert_eq!(duck.ledge_state().releases, 1);
        assert_eq!(duck.energy_meter(), Some(0.0));
        for _ in 0..duck.movement.ticks(120) {
            if duck.grounded() {
                break;
            }
            duck.step();
            assert_eq!(duck.energy_fraction(), 0.0, "falling refills nothing");
        }
        assert!(duck.grounded(), "{:?}", duck.diagnostics());
        for tick in 1..=full.div_ceil(2) {
            duck.step();
            assert!(duck.grounded());
            let expected = (2 * tick).min(full) as f32 / full as f32;
            assert!(
                (duck.energy_fraction() - expected).abs() < 1e-4,
                "tick={tick} got={} expected={expected}",
                duck.energy_fraction()
            );
        }
        assert_eq!((duck.energy_fraction(), duck.energy_meter()), (1.0, None));
    }
}

#[test]
fn player_releasing_jump_before_the_edge_does_not_catch() {
    for direction in [-1.0, 1.0] {
        let mut duck = ready(5.0 / 3.0, direction);
        jump_to_flap(&mut duck, false);
        assert_eq!(duck.jumps, 1);
        assert_eq!(duck.ledge_state().catches, 0);
    }
}

#[test]
fn player_down_beats_a_fresh_climb_and_held_jump_cannot_cancel_the_drop() {
    for release_first in [false, true] {
        let mut duck = ready(5.0 / 3.0, 1.0);
        jump_to_flap(&mut duck, true);
        assert_eq!(duck.ledge_state().phase, Phase::Hanging);
        if release_first {
            duck.set_player_input(0, false, false, false);
            duck.step();
        }
        let before = duck.arena.world().unwrap().motion(DUCK_BODY).unwrap();
        duck.set_player_input(0, true, false, true);
        duck.step();
        let after = duck.arena.world().unwrap().motion(DUCK_BODY).unwrap();
        assert_eq!(duck.ledge_state().reason, Some(Reason::Released));
        assert_eq!(duck.ledge_state().climbs, 0);
        assert_eq!(duck.ledge_state().releases, 1);
        assert!(
            (after.linear_velocity.y - before.linear_velocity.y + duck.movement.gravity * DT).abs()
                < 0.001
        );
        for _ in 0..40 {
            duck.set_player_input(0, true, false, false);
            duck.step();
            assert_eq!(duck.ledge_state().catches, 1);
            assert!(duck.ledge_state().rearm_required);
            assert_eq!(duck.ledge_state().releases, 1);
            assert_eq!(duck.jumps, 1);
        }
        duck.set_player_input(0, false, false, false);
        duck.step();
        assert!(!duck.ledge_state().rearm_required);
    }
}

#[test]
fn player_ledge_hang_away_plus_jump_kicks_off_while_down_and_low_energy_preserve_rules() {
    for direction in [-1.0_f32, 1.0] {
        // 1. Hanging on the entrance flap (whose outward normal points in
        //    `+direction` screen X): Away + Jump kicks off away from the flap,
        //    spends wall-jump energy, and keeps rearm_required while Jump stays held.
        let mut duck = ready(5.0 / 3.0, direction);
        jump_to_flap(&mut duck, true);
        assert_eq!(duck.ledge_state().phase, Phase::Hanging);
        duck.set_player_input(0, false, false, false);
        duck.step();
        let energy_before = duck.energy_fraction();
        let away = (direction * 1000.0) as i16;
        duck.set_player_input(away, true, false, false);
        duck.step();
        assert!(!duck.ledge_attached(), "Away + Jump must detach from ledge");
        assert_eq!(
            duck.duck.wall_jumps, 1,
            "Away + Jump must wall-kick off ledge"
        );
        assert!(duck.ledge_state().rearm_required);
        assert!(duck.energy_fraction() < energy_before - 0.10);
        let vel = duck
            .arena
            .world()
            .unwrap()
            .motion(DUCK_BODY)
            .unwrap()
            .linear_velocity;
        assert!(
            vel.x * direction > duck.movement.run_speed * 0.3
                && vel.y > duck.movement.jump_speed() * 0.7,
            "ledge wall-kick should launch away and up, got vel={vel:?} dir={direction}"
        );
        // Continuing to hold Jump must NOT immediately re-catch the same ledge.
        for _ in 0..10 {
            duck.set_player_input(away, true, false, false);
            duck.step();
            assert!(!duck.ledge_attached());
        }

        // 2. Down still beats Away + Jump on a ledge hang (drops without wall-kick).
        let mut drop = ready(5.0 / 3.0, direction);
        jump_to_flap(&mut drop, true);
        drop.set_player_input(0, false, false, false);
        drop.step();
        drop.set_player_input(away, true, false, true);
        drop.step();
        assert!(!drop.ledge_attached());
        assert_eq!(
            drop.duck.wall_jumps, 0,
            "Down must beat Away + Jump on ledge"
        );

        // 3. When energy is below WALL_JUMP_MIN_ENERGY, Away + Jump falls back
        //    to normal Climb so a low-energy duck is never stranded on a ledge.
        let mut tired = ready(5.0 / 3.0, direction);
        jump_to_flap(&mut tired, true);
        tired.set_player_input(0, false, false, false);
        while tired.energy_fraction() >= player_control::WALL_JUMP_MIN_ENERGY {
            tired.step();
            assert_eq!(tired.ledge_state().phase, Phase::Hanging);
        }
        tired.set_player_input(away, true, false, false);
        for _ in 0..150 {
            tired.step();
            if tired.ledge_state().climbs == 1 {
                break;
            }
        }
        assert_eq!(tired.duck.wall_jumps, 0);
        assert_eq!(
            tired.ledge_state().climbs,
            1,
            "low-energy Away + Jump should still climb"
        );
    }
}
