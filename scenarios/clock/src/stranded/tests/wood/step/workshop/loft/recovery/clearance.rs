//! A peg can save the board and still leave it under other timber.
//! Follow the actual hand and both bodies after the bank drains.
use super::*;

// A real flood interrupts a pickup and makes the pilot peg the
// deck again. Once the drain closes, let a loose log settle over
// the exposed end or over the whole deck before the pilot returns.
fn flood_the_stock(offset: f32) -> (ClockState, Loft) {
    let (mut state, loft) = stock::lifting_deck();
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert!(pilot.spaceling.snapshot(world).unwrap().grounded());
    assert_eq!(
        pilot.spaceling.grip(world).map(|g| g.collider.entity),
        Some(loft.deck.timber.body.entity)
    );
    let falls = pilot.knockdowns;
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut secured = false;
    let mut covered = false;
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        secured |= loft.stock_peg().anchored(world);
        let pilot = spaceling(&state);
        covered |= pilot.phase == Phase::Sheltering;
        assert!(loft.roof.anchored(world));
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
    }
    assert!(secured && covered);
    assert!(!loft.stock_peg().anchored(state.arena.world().unwrap()));
    state.config.rain_amount = ClockRainAmount::Light;
    for _ in 0..SECOND {
        advance_clock(&mut state);
    }
    assert_eq!(workshop(&state).stage, Work::Away);
    let log = bank_logs(&state)[0];
    let world = state.arena.world().unwrap();
    let deck = world.motion(loft.deck.timber.body).unwrap().position;
    let floor = spaceling(&state).layout.floor_y;
    loose_at(&mut state, log, Vec2::new(deck.x + offset, floor + 0.36));
    (state, loft)
}

#[test]
fn step_back_to_pick_up_the_exposed_end_without_grabbing_the_nearer_log() {
    let (mut state, loft) = flood_the_stock(-0.46);
    let deck = loft.deck.timber.body;
    let solid = ColliderId::new(deck.entity, ColliderRole::PRIMARY, 0);
    let falls = spaceling(&state).knockdowns;
    let mut crowded = None;
    let mut lifted = false;
    for _ in 0..24 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        let suit = &pilot.spaceling;
        let stance = (pilot.feet.x - world.motion(deck).unwrap().position.x) * loft.side;
        if let Some(g) = suit.grip(world) {
            assert_eq!(g.collider, solid);
            if !lifted {
                assert!(stance > crowded.expect("the log never blocked the grip") + 0.10);
                lifted = true;
            }
        } else if !lifted
            && stance < 0.42
            && pilot.facing * loft.side < 0.
            && suit.grip_point(world, solid, pilot.facing).is_some()
            && let Some((near, _)) = suit.grip_target(world, pilot.facing, |c| {
                canonical::EVERGREEN.contains(&c.entity.value())
            })
            && near.entity != deck.entity
        {
            crowded = Some(stance);
        }
        if workshop(&state).stage == Work::Inside {
            assert!(lifted && loft.intact(world));
            return;
        }
    }
    panic!("the original deck never made it home")
}

fn buried_deck() -> (ClockState, Loft, BodyId) {
    let (mut state, loft) = flood_the_stock(0.);
    wait_for(&mut state, Work::Returning, 8);
    let world = state.arena.world().unwrap();
    let pilot = &spaceling(&state).spaceling;
    assert!(matches!(
        loft.inspect(pilot, world),
        Some(BoardWork::Uncover(_))
    ));
    let deck = loft.deck.timber.body;
    let solid = ColliderId::new(deck.entity, ColliderRole::PRIMARY, 0);
    let top = world
        .surface_contacts(solid)
        .find(|c| c.normal.y < -0.98)
        .unwrap();
    let log = world.collider_body(top.collider).unwrap();
    assert!(world.body_mass(log).unwrap() > 10. * world.body_mass(deck).unwrap());
    (state, loft, log)
}

#[test]
fn push_the_log_off_the_plank_and_take_only_the_plank_home() {
    let (mut state, loft, log) = buried_deck();
    let deck = loft.deck.timber.body;
    let falls = spaceling(&state).knockdowns;
    let world = state.arena.world().unwrap();
    let start = world.motion(deck).unwrap().position;
    let before = world.motion(log).unwrap().position;
    let mut pushed = false;
    let mut opened = false;
    let mut lifted = false;
    for _ in 0..22 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(loft.roof.anchored(world));
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(pilot.hand_pose(Some(world)), Some(grip.point));
            if grip.collider.entity == log.entity {
                assert!(!opened && !pilot.control.jump_held);
                assert!(pilot.spaceling.snapshot(world).unwrap().grounded());
                pushed |= pilot.control.walk * loft.side < 0.;
            } else {
                assert_eq!(grip.collider.entity, deck.entity);
                assert!(opened);
                lifted = true;
            }
        } else if pushed && !opened {
            assert_eq!(pilot.hand_pose(Some(world)), None);
            let after = world.motion(log).unwrap().position;
            assert!((before.x - after.x) * loft.side > 0.25);
            assert!(world.motion(deck).unwrap().position.distance_to(start) < 0.05);
            opened = true;
        }
        if workshop(&state).stage == Work::Inside {
            assert!(lifted && loft.intact(world));
            assert!(world.joints_on(log).next().is_none());
            return;
        }
    }
    panic!("failed to bring the buried deck home")
}

#[test]
fn another_shower_interrupts_the_push_and_frees_the_hand_for_escape() {
    let (mut state, loft, log) = buried_deck();
    for _ in 0..8 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(grip.collider.entity, log.entity);
            if pilot.control.walk * loft.side < 0. {
                let falls = pilot.knockdowns;
                start(&mut state, ClockEventKind::Rain);
                for _ in 0..12 * SECOND {
                    advance_clock(&mut state);
                    let world = state.arena.world().unwrap();
                    let pilot = spaceling(&state);
                    assert!(pilot.spaceling.grip(world).is_none());
                    assert_eq!(pilot.knockdowns, falls);
                    assert_eq!(pilot.swim.breath_used, 0);
                    if pilot.phase == Phase::Sheltering {
                        return;
                    }
                }
                panic!("the pilot did not reach cover")
            }
        }
    }
    panic!("the pilot never pushed the log")
}
