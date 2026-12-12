use super::*;
use crate::crow::{self, Phase};

fn visit_until(s: &mut ClockState, phase: Phase) -> Treetop {
    assert!(s.preview_crows(1));
    let mut digit = false;
    for _ in 0..crow::CROW_TICKS {
        advance(s, 1);
        let c = s.crow_state().expect("crow left before visiting the tree");
        digit |= c.phase == Phase::Perched && c.target.is_some();
        if let Some(id) = c.treetop_body {
            assert!(digit && c.target.is_none() && c.ground_target_milli.is_none());
            if c.phase == phase {
                let world = s.arena.world().unwrap();
                return s
                    .grove
                    .iter()
                    .filter_map(|tree| tree.treetop(world))
                    .find(|top| top.body.entity.value() == id)
                    .unwrap();
            }
        }
    }
    panic!("no treetop visit");
}

#[test]
fn a_crow_lands_after_snow_and_flies_out_without_breaking_a_branch() {
    for aspect in [4. / 3., 5. / 3., 16. / 9., 3. / 5.] {
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio: aspect,
                event_profile: ClockEventProfile::Off,
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut s,
            &[ClockAction::set_reading(
                ClockReading::new(18, 34, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        s.preview_event(Event::Evergreen);
        advance(&mut s, 3060);
        let breaks = |s: &ClockState| s.grove.iter().map(|t| t.breaks).collect::<Vec<_>>();
        let before = breaks(&s);
        let top = visit_until(&mut s, Phase::Perched);
        let mut held = 0;
        let mut last = s.crow_state().unwrap();
        while let Some(c) = s.crow_state() {
            if c.phase == Phase::Perched {
                assert_eq!(c.treetop_body, Some(top.body.entity.value()));
                assert!(crow::body::crow(0).on_wood(s.arena.world().unwrap(), top.body));
                held += 1;
            } else {
                assert_eq!(c.phase, Phase::Leaving);
                assert_eq!(c.treetop_body, None);
            }
            assert_eq!(c.escapes, 0);
            last = c;
            advance(&mut s, 1);
        }
        assert!(held >= 60);
        assert_eq!(last.phase, Phase::Leaving);
        assert!(last.age_ticks + 1 < crow::CROW_TICKS);
        assert_eq!(before, breaks(&s));
    }
}

#[test]
fn losing_a_parent_releases_the_perch_before_biology_steps() {
    let mut s = grown();
    let free = s.grove[0].treetop(s.arena.world().unwrap()).unwrap();
    let top = visit_until(&mut s, Phase::Perched);
    assert_eq!(top.body, free.body);
    advance(&mut s, 30);
    let loaded = s.grove[0].treetop(s.arena.world().unwrap()).unwrap();
    assert!(
        free.feet.y - loaded.feet.y > 0.02,
        "the stem takes the weight"
    );
    let tree = &mut s.grove[0];
    let tip = tree.wood.values().find(|b| b.body == top.body).unwrap();
    let hinge = tree.wood[&tip.parent].hinge();
    tree.separate(s.arena.world_mut().unwrap(), hinge);
    assert!(tree.treetop(s.arena.world().unwrap()).is_none());
    leaves_without_moving(&mut s, &[]);
}

#[test]
fn a_digit_closing_the_descent_calls_off_the_landing() {
    let mut s = grown();
    visit_until(&mut s, Phase::Flying);
    leaves_without_moving(
        &mut s,
        &[ClockAction::set_reading(
            ClockReading::new(22, 34, 0).unwrap(),
        )],
    );
}

fn leaves_without_moving(s: &mut ClockState, actions: &[engine_common::Action]) {
    let before = s.crow_state().unwrap();
    ClockScenario::step(s, actions, Duration::ZERO);
    let after = s.crow_state().unwrap();
    assert_eq!(after.position_milli, before.position_milli);
    assert_eq!(after.age_ticks, before.age_ticks);
    assert_eq!(after.escapes, before.escapes + 1);
    assert_eq!(after.phase, Phase::Leaving);
    assert_eq!(after.treetop_body, None);
}

#[test]
fn only_the_first_crow_of_a_flock_uses_the_treetop() {
    let mut s = grown();
    assert!(s.preview_crows(crow::MAX_CROWS));
    let mut landed = false;
    for _ in 0..crow::CROW_TICKS {
        advance(&mut s, 1);
        let crows = s.crow_states();
        if crows.is_empty() {
            break;
        }
        for c in crows {
            if c.treetop_body.is_some() {
                assert_eq!(c.member, 0);
                landed |= c.phase == Phase::Perched;
            }
        }
    }
    assert!(landed);
    assert!(s.crow_state().is_none());
}
