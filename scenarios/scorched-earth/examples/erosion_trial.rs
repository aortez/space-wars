//! Compare identical inputs with and without the current cutting the bed.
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

fn pour(qty: u16, erosion: bool) -> ScorchedState {
    let mut s = ScorchedState::terrain_trial(Landscape::Dam, 7);
    if erosion {
        s.command(Command::Strength);
    }
    for _ in 0..90 {
        step(&mut s, false);
    }
    for i in 0..480 {
        step(&mut s, i < qty);
    }
    assert_eq!(s.water_guns().unwrap()[0].remaining, WaterGun::STOCK - qty);
    s.audit().unwrap();
    s.command(Command::Select);
    s
}

fn compare(mut s: ScorchedState, angle: u16) {
    for _ in 0..angle.saturating_sub(19) / 3 {
        s.command(Command::AimUp);
    }
    let mut hit = None;
    let mut wet = None;
    let mut at_five = 0.;
    for i in 1..=720 {
        step(&mut s, i == 1 && angle != 0);
        if let Some(contact) = s.impact_events().first() {
            hit = Some((contact.point.y, s.response_report().unwrap().released));
        }
        let w = s.flood_report().unwrap();
        if w.immersed[1] > 0. && wet.is_none() {
            wet = Some(i);
        }
        if i == 300 {
            at_five = w.downstream;
        }
    }
    s.audit().unwrap();
    assert_eq!(s.shots, u64::from(angle != 0));
    let w = s.flood_report().unwrap();
    let r = s.sediment_report().unwrap_or_default();
    let target = if angle == 0 {
        "quiet".to_owned()
    } else {
        format!("{angle}°")
    };
    println!(
        "  {target} hit {hit:.2?}, downstream {at_five:.7} m³ at 5 s, {:.7} m³ at 12 s, wet tick {wet:?}, cut {} packed {} suspended {} resting {} relifted {} farthest {:.1} m",
        w.downstream,
        r.eroded_cells,
        r.packed_cells,
        r.suspended,
        r.resting,
        r.lifted_again,
        r.farthest_m
    );
}

fn main() {
    for qty in [64, 128, WaterGun::STOCK] {
        for erosion in [false, true] {
            let s = pour(qty, erosion);
            println!(
                "Pour {:.0} m³, erosion {erosion}",
                f64::from(qty) * WaterGun::VOLUME
            );
            for angle in [0, 19, 28, 37] {
                compare(s.clone(), angle);
            }
        }
    }
}
