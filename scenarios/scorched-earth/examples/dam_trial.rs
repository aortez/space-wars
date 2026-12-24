//! One fixed pour, then compare the intact dam and five shell elevations.
use engine_common::Scenario;
use scenario_scorched_earth::{
    Command, Controls, FIXED_HZ, Landscape, ScorchedAction, ScorchedScenario, ScorchedState,
    WaterGun,
};
use std::time::Duration;

fn step(s: &mut ScorchedState, fire: bool) {
    let a = ScorchedAction::Controls(Controls {
        fire,
        ..Default::default()
    })
    .encode();
    ScorchedScenario::step(s, &[a], Duration::from_secs_f64(1. / FIXED_HZ as f64));
    s.flood_report().unwrap().audit().unwrap();
}

fn reservoir(load: u16) -> ScorchedState {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    for _ in 0..90 {
        step(&mut s, false);
    }
    for tick in 0..480 {
        step(&mut s, tick < load);
    }
    assert_eq!(s.water_guns().unwrap()[0].remaining, WaterGun::STOCK - load);
    s.audit().unwrap();
    s.command(Command::Select);
    s
}

fn compare(mut s: ScorchedState, aim: Option<i32>) {
    let delta = aim.unwrap_or(0);
    for _ in 0..delta.abs() {
        s.command(if delta < 0 {
            Command::AimDown
        } else {
            Command::AimUp
        });
    }
    let angle = s.tank_summary(1).1;
    let mut hit = None;
    let mut wet = None;
    let mut peak = 0f64;
    let mut at_five = 0.;
    for i in 1..=480 {
        step(&mut s, i == 1 && aim.is_some());
        if let Some(contact) = s.impact_events().first() {
            hit = Some((contact.point.y, s.response_report().unwrap().released));
        }
        let r = s.flood_report().unwrap();
        peak = peak.max(r.immersed[1]);
        if r.immersed[1] > 0. && wet.is_none() {
            wet = Some(i);
        }
        if i == 300 {
            at_five = r.downstream;
        }
    }
    assert_eq!(s.shots, u64::from(aim.is_some()));
    s.audit().unwrap();
    let target = if aim.is_none() {
        "intact".to_owned()
    } else {
        format!("{angle:.0}°")
    };
    let r = s.flood_report().unwrap();
    println!(
        "  {target}, hit (height, cells) {hit:.2?}, downstream {:.7} m³ after 5 s and {:.7} m³ after 8 s, first wet tick {wet:?}, peak chassis immersion {:.1}%",
        at_five,
        r.downstream,
        peak * 100.
    );
}

fn main() {
    for n in [64, 128, WaterGun::STOCK] {
        let s = reservoir(n);
        println!("Pour {:.0} m³", f64::from(n) * WaterGun::VOLUME);
        for aim in [None, Some(-2), Some(0), Some(3), Some(6), Some(8)] {
            compare(s.clone(), aim);
        }
    }
}
