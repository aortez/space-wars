use super::*;
use planet::Arena::{self, *};

fn moon(arena: Arena) -> ScorchedState {
    ready(Landscape::Demolition(Site::Moon(arena)))
}

fn run(s: &mut ScorchedState, ticks: usize, drive: f32) {
    let total = s.audit().unwrap().initial;
    for t in 1..=ticks {
        step(s, false, drive);
        assert!(!s.demolition_report().unwrap().refused && !s.response_report().unwrap().refused);
        if t % 30 == 0 || t == ticks {
            assert_eq!(s.audit().unwrap().initial, total);
        }
    }
}

fn hand_over(s: &mut ScorchedState) {
    s.command(Command::Select);
    step(s, false, 0.);
}

#[test]
fn a_shell_can_win_without_delivering_any_energy_to_the_opponent() {
    let mut s = moon(Crag);
    let armor = s.press_report().unwrap().armor;
    let total = s.audit().unwrap().initial;
    step(&mut s, true, 0.);
    let mut moving = s.clone();
    hand_over(&mut moving);
    run(&mut moving, 482, 1.);
    assert!(moving.moon_tank(1).position.x > 3.);
    assert!(moving.moon_tank(1).integrity > 0.9);
    assert_eq!(moving.winner(), None);
    run(&mut s, 7, 0.);
    let hit = &s.impact_events()[0];
    assert_eq!([hit.absorbed[1], hit.pushed[1]], [0., 0.]);
    assert_eq!(s.response_report().unwrap().detached_tonnes, 575.);
    assert_eq!(s.moon_tank(1).integrity, 1.);
    run(&mut s, 280, 0.);
    let p = s.press_report().unwrap();
    assert!(p.peak_steady_kn > PressReport::YIELD_KN);
    assert_eq!(p.integrity, 0.);
    assert_eq!(p.armor, armor);
    assert_eq!(s.winner(), Some(0));
    assert_eq!(s.audit().unwrap().initial, total);
}

#[test]
fn a_driver_can_clear_the_falling_ledge() {
    let mut s = moon(Ledge);
    let total = s.audit().unwrap().initial;
    for _ in 0..19 {
        step(&mut s, true, 0.);
    }
    assert_eq!(s.lasers().unwrap()[0].cuts, 0);
    step(&mut s, true, 0.);
    assert_eq!(s.lasers().unwrap()[0].detached_tonnes, 43.5);
    hand_over(&mut s);
    let mut parked = s.clone();
    run(&mut parked, 193, 0.);
    run(&mut s, 193, 1.);
    assert!(parked.press_report().unwrap().peak_kn > 3000.);
    assert_eq!(s.press_report().unwrap().peak_kn, 0.);
    assert!(s.moon_tank(1).position.x > 12.);
    assert_eq!(s.audit().unwrap().initial, total);
}

#[test]
fn wheel_load_breaks_the_thin_span_but_the_thick_one_needs_a_shell() {
    for (arena, fire, holds) in [
        (Bridge, false, false),
        (Crossing, false, true),
        (Crossing, true, false),
    ] {
        let mut s = moon(arena);
        let total = s.audit().unwrap().initial;
        if arena == Crossing {
            step(&mut s, fire, 0.);
            run(&mut s, 28, 0.);
        }
        hand_over(&mut s);
        run(&mut s, if arena == Crossing { 324 } else { 353 }, -1.);
        run(&mut s, 246, 0.);
        let p = s.moon_tank(1).position;
        if holds {
            assert!(p.x < -3. && p.y > 19.);
        } else {
            assert!(p.y < 13.);
        }
        assert_eq!(s.demolition_report().unwrap().breaks > 0, arena == Bridge);
        assert_eq!(s.dust_report().unwrap().landing_cells > 0, arena == Bridge);
        assert_eq!(s.audit().unwrap().initial, total);
    }
}

#[test]
fn a_toppled_spire_bears_wheels_on_the_way_across() {
    for fire in [false, true] {
        let mut s = moon(Spire);
        step(&mut s, fire, 0.);
        run(&mut s, 168, 0.);
        hand_over(&mut s);
        run(&mut s, 270, -1.);
        if fire {
            assert!(s.demolition_report().unwrap().borne > 25.);
            assert!(s.dust_report().unwrap().landing_cells > 0);
        }
        run(&mut s, 109, -1.);
        run(&mut s, 171, 0.);
        let p = s.moon_tank(1).position;
        assert!(
            if fire {
                p.x < -5. && p.y > 21.
            } else {
                p.y < 12.
            },
            "{p:?}"
        );
    }
}

#[test]
fn the_suspension_and_gun_work_on_the_far_side_without_a_world_floor() {
    let mut s = moon(Bridge);
    let half = (std::f32::consts::PI / Bridge.spin() / DT).round() as usize;
    run(&mut s, half - 90, 0.);
    let mut parked = s.clone();
    run(&mut parked, half + 100, 0.);
    assert_eq!(parked.demolition_report().unwrap().damage, 0);
    assert!(parked.tank_summary(1).0 > 99.);
    let mut facing_right = s.clone();
    for _ in 0..60 {
        s.command(Command::AimDown);
    }
    assert_eq!(s.moon_tank(0).facing, -1.);
    let muzzle = s.barrel(0);
    assert!(muzzle.muzzle.x > muzzle.pivot.x);
    for state in [&mut s, &mut facing_right] {
        let x = state.moon_tank(0).position.x;
        run(state, 90, 1.);
        assert!(state.moon_tank(0).position.x > x + 2.);
    }
    assert_eq!(s.moon_tank(0).position, facing_right.moon_tank(0).position);
    let frame = ScorchedScenario::render_frame(&s);
    assert!(frame.geometry_hints.iter().any(|h| h.angle.abs() < 0.0001));
}

#[test]
fn moon_sites_reset_and_leave_the_trial_through_the_normal_menu() {
    let mut s = ready(Landscape::Bank);
    s.command(Command::Moon);
    for a in Arena::ALL {
        assert_eq!(s.arena(), Some(a));
        step(&mut s, true, 0.);
        s.command(Command::Reset);
        assert_eq!(s.arena(), Some(a));
        assert_eq!(s.shots, 0);
        s.command(Command::Strength);
    }
    assert_eq!(s.arena(), Some(Crag));
    s.command(Command::Demo);
    assert_eq!(s.response.as_ref().unwrap().scene, Landscape::Bank);
    assert_eq!(s.arena(), None);
}

#[test]
fn both_seats_drive_pan_and_fire_independently() {
    let mut s = moon(Crossing);
    s.set_two_player(true);
    s.switch_laser(1);
    let before = s.audit().unwrap().initial;
    let start = [s.moon_tank(0).position.x, s.moon_tank(1).position.x];
    for t in 1..=102 {
        let actions = [0, 1].map(|player| {
            let dir = if player == 0 { 1. } else { -1. };
            ScorchedAction::SeatControls {
                player,
                controls: SeatControls {
                    drive: dir,
                    aim: -dir,
                    power: dir,
                    fire: t == 102,
                },
            }
            .encode()
        });
        ScorchedScenario::step(
            &mut s,
            &actions,
            Duration::from_secs_f64(1. / FIXED_HZ as f64),
        );
    }
    assert!(s.moon_tank(0).position.x > start[0] + 2.);
    assert!(s.moon_tank(1).position.x < start[1] - 2.);
    assert_eq!(s.moon_tank(1).facing, 1.);
    assert_eq!(s.tank_summary(0).3, 1);
    let [a, b] = *s.lasers().unwrap();
    assert!(!a.enabled && b.enabled && b.charge_kj < a.charge_kj);
    assert_eq!(s.audit().unwrap().initial, before);
}
