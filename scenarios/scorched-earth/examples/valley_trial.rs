//! Fire the same three rounds across an open valley and across player-built
//! banks. Use only controls for setup so every run can be played by hand.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, DirtGun, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario,
    ScorchedState,
};
use std::time::Duration;

fn step(state: &mut ScorchedState, fire: bool) {
    let action = ScorchedAction::Controls(Controls {
        fire,
        ..Default::default()
    })
    .encode();
    ScorchedScenario::step(
        state,
        &[action],
        Duration::from_secs_f64(1. / FIXED_HZ as f64),
    );
}

fn adjust(s: &mut ScorchedState, delta: i32, up: Command, down: Command) {
    for _ in 0..delta.abs() {
        s.command(if delta > 0 { up } else { down });
    }
}

fn compare(load: u16, aim: i32, power: i32, incoming: i32) -> [f32; 3] {
    let mut s = ScorchedState::terrain_trial(Landscape::Valley, 7);
    let initial = s.audit().unwrap().initial;
    for _ in 0..90 {
        step(&mut s, false);
    }
    adjust(&mut s, aim, Command::AimUp, Command::AimDown);
    adjust(&mut s, power, Command::PowerUp, Command::PowerDown);
    let (_, angle, speed, _) = s.tank_summary(0);
    for _ in 0..520 {
        let fire = DirtGun::STOCK - s.dirt_guns().unwrap()[0].remaining < load;
        step(&mut s, fire);
    }
    let fired = DirtGun::STOCK - s.dirt_guns().unwrap()[0].remaining;
    assert_eq!(fired, load);
    let filled = s.valley_fill().unwrap().count();
    assert_eq!(s.audit().unwrap().initial, initial);
    s.command(Command::Select);
    adjust(&mut s, incoming, Command::PowerUp, Command::PowerDown);
    let shot = s.tank_summary(1).2;
    let mut health = [0.; 3];
    let mut released = [0; 3];
    for volley in 0..3 {
        for i in 0..90 {
            step(&mut s, i == 0);
            if !s.impact_events().is_empty() {
                released[volley] += s.response_report().unwrap().released;
            }
        }
        assert_eq!(s.audit().unwrap().initial, initial);
        health[volley] = s.tank_summary(0).0;
    }
    assert_eq!(s.shots, 3);
    println!(
        "{fired} clods at {angle:.0}° and {speed} m/s, {filled} solid above the starting surface, shells at {shot} m/s, HP {health:.1?}, cells released {released:?}"
    );
    health
}

fn main() {
    for incoming in [-2, 0, 2] {
        let bare = compare(0, 0, 0, incoming);
        assert!(bare[0] < 100.);
        for load in [16, 32, 48, DirtGun::STOCK] {
            let mut protected = [0; 3];
            for aim in -1..=1 {
                for power in -1..=1 {
                    let hp = compare(load, aim, power, incoming);
                    for i in 0..3 {
                        protected[i] += usize::from(hp[i] == 100.);
                    }
                }
            }
            println!(
                "Unhurt after each shot, {load} clods against {} m/s, {protected:?} of 9",
                31 + incoming
            );
        }
    }
}
