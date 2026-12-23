//! A second suit gets only a recording of the four player controls.
use super::*;
use engine_rapier::spaceling::shelter::loft::LoftStage;

#[test]
fn an_observed_flood_rules_out_low_seats_and_can_rule_out_the_rack() {
    let state = construction::yard(Layout::Loft);
    let survey = |mark| crate::shelter::loft::survey(&state.physics, &state.spaceling, mark);
    let low = survey(0.).expect("two low ledges");
    let high = trial(&state).loft.expect("two high ledges");
    assert_eq!(high.deck.support, low.roof.support);
    assert_ne!(high.roof.support, low.roof.support);
    assert!(survey(crate::shelter::loft::RAILS[1]).is_none());
}

#[test]
fn two_real_loads_and_two_dry_showers_on_the_selected_rails() {
    let mut state = SpacelingLabState::new(Default::default(), Some(Layout::Loft));
    let mut manual = SpacelingLabState::new(Default::default(), Some(Layout::Loft));
    let loft = trial(&state).loft.expect("pair of clear rails");
    let mut lifts = Vec::new();
    let mut pegs = Vec::new();
    for t in 0..4 * CYCLE {
        hold(
            &mut state,
            if t == 0 {
                builder_button()
            } else {
                Default::default()
            },
            1,
        );
        let Some(Builder::Loft(b)) = state.builder else {
            panic!()
        };
        let suit = state.spaceling_snapshot();
        assert_ne!(b.stage(), LoftStage::Stopped);
        if let Some(g) = state.grip()
            && state.spaceling.jetpack().unwrap().active
            && !lifts.contains(&g.collider.entity)
        {
            lifts.push(g.collider.entity);
        }
        for peg in [loft.roof, loft.deck] {
            if peg.anchored(&state.physics) && !pegs.contains(&peg.foot) {
                assert!(state.grip().is_none() && suit.grounded() && state.fasten_held);
                pegs.push(peg.foot);
            }
        }
        if t >= 2 * CYCLE {
            assert_eq!(b.stage(), LoftStage::Inside);
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            assert!(!trial(&state).hit, "wet on tick {t}");
        }
        let input = SpacelingLabAction {
            walk: state.control.walk,
            jump_held: state.control.jump_held,
            grip_held: state.grip_held,
            fasten_held: state.fasten_held,
            ..Default::default()
        };
        hold(&mut manual, input, 1);
        assert!(manual.builder.is_none());
        assert_eq!(suit, manual.spaceling_snapshot(), "tick {t}");
        assert_eq!(state.grip(), manual.grip());
        for wood in manual.wood() {
            assert_eq!(
                state.physics.motion(wood.body),
                manual.physics.motion(wood.body)
            );
        }
    }
    assert_eq!(
        lifts,
        [loft.roof.timber.body.entity, loft.deck.timber.body.entity]
    );
    assert_eq!(pegs, [loft.roof.foot, loft.deck.foot]);
    assert!(loft.intact(&manual.physics));
    assert_eq!(state.slips, 0);
    assert_eq!(state.spaceling_snapshot().knockdowns, 0);
}

#[test]
fn the_rack_needs_a_clear_approach_and_the_roof_needs_a_wind_allowance() {
    let mut blocked = construction::yard(Layout::Loft);
    let id = PhysicsId::new(31);
    assert!(blocked.physics.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(1., 5.8),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.2,
            0.2
        )]
    ));
    assert!(
        crate::shelter::loft::survey(
            &blocked.physics,
            &blocked.spaceling,
            crate::shelter::loft::HIGH_WATER
        )
        .is_none()
    );

    // Same breeze and controls, but the pilot assumes vertical rain.
    // Some drops blow in past the roof and slide across the deck.
    let mut state = construction::yard(Layout::Loft);
    let Ground::Bank(t) = &mut state.ground else {
        unreachable!()
    };
    t.loft.as_mut().unwrap().drift = Vec2::ZERO;
    wait_until(&mut state, 3 * CYCLE);
    assert!(trial(&state).loft.unwrap().intact(&state.physics));
    assert!(trial(&state).contact_ticks > 0);
}

#[test]
fn return_from_the_bank_for_a_board_left_loose_on_a_rail() {
    let mut state = construction::yard(Layout::Loft);
    let loft = trial(&state).loft.unwrap();
    while state.tick < CYCLE && state.fastening.progress() < 0.5 {
        walk(&mut state, 0., 1);
    }
    assert!(state.fastening.hand().is_some());
    // Take over mid-press, walk clear of the rails and feather the
    // pack on the way down. Leave the board where it came to rest.
    hold(&mut state, builder_button(), 1);
    assert!(state.builder.is_none());
    walk(&mut state, 0.4, 30);
    for _ in 0..180 {
        let suit = state.spaceling_snapshot();
        if suit.grounded() {
            break;
        }
        hold(
            &mut state,
            SpacelingLabAction {
                jump_held: suit.motion.linear_velocity.y < -5.,
                ..Default::default()
            },
            1,
        );
    }
    assert_eq!(
        state.spaceling_snapshot().support.unwrap().collider,
        loft.ground
    );
    assert!(!loft.roof.anchored(&state.physics));
    hold(&mut state, builder_button(), 1);
    assert!(matches!(state.builder, Some(Builder::Loft(b)) if b.stage() == LoftStage::Rejoin));
    wait_until(&mut state, 4 * CYCLE);
    assert!(loft.intact(&state.physics));
    assert!(matches!(state.builder, Some(Builder::Loft(b)) if b.stage() == LoftStage::Inside));
    assert_eq!(state.spaceling_snapshot().knockdowns, 0);
}

fn catch_roof(state: &mut SpacelingLabState, rail: ColliderId, offset: f32) {
    let plan = trial(state).loft.unwrap();
    let bearing = state.physics.collider_body(rail).unwrap();
    let centre = state.physics.motion(bearing).unwrap().position;
    assert!(state.physics.set_pose(
        plan.roof.timber.body,
        centre + Vec2::new(offset, 0.35),
        std::f32::consts::FRAC_PI_2,
        true,
    ));
    walk(state, 0., 60);
}

fn hand_back(state: &mut SpacelingLabState) {
    hold(state, builder_button(), 1);
    assert!(state.builder.is_none());
    walk(state, 0., 1);
    hold(state, builder_button(), 1);
}

fn beside_the_waiting_deck() -> SpacelingLabState {
    let mut state = SpacelingLabState::new(Default::default(), Some(Layout::Loft));
    let loft = trial(&state).loft.unwrap();
    catch_roof(&mut state, loft.roof.support, 0.);
    let stock = loft.stock_peg();
    let x = state.spaceling_snapshot().motion.position.x - 0.41;
    assert!(state.physics.set_pose(
        stock.timber.body,
        Vec2::new(x, 0.15),
        std::f32::consts::FRAC_PI_2,
        true,
    ));
    walk(&mut state, 0., 30);
    state
}

#[test]
fn a_held_tool_cannot_drive_and_pull_the_same_stock_peg() {
    let mut state = beside_the_waiting_deck();
    let loft = trial(&state).loft.unwrap();
    let stock = loft.stock_peg();
    let press = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    hold(&mut state, press, 59);
    assert!(!stock.anchored(&state.physics));
    assert!(state.fastening.hand().is_some());
    hold(&mut state, press, 121);
    assert!(stock.anchored(&state.physics));
    assert!(!loft.deck.anchored(&state.physics));
    assert!(state.fastening.hand().is_none());

    // Let go just before the pull completes. The next press owes
    // the whole second, even from the very same stance.
    walk(&mut state, 0., 1);
    hold(&mut state, press, 59);
    assert!(state.fastening.hand().is_some());
    walk(&mut state, 0., 1);
    hold(&mut state, press, 59);
    assert!(stock.anchored(&state.physics));
    hold(&mut state, press, 1);
    assert!(!stock.anchored(&state.physics));
    hold(&mut state, press, 120);
    assert!(state.physics.joints_on(stock.timber.body).next().is_none());
    assert!(state.fastening.hand().is_none());
}

#[test]
fn finish_the_roof_then_pull_a_peg_left_by_the_player() {
    let mut state = beside_the_waiting_deck();
    let loft = trial(&state).loft.unwrap();
    let stock = loft.stock_peg();
    hold(
        &mut state,
        SpacelingLabAction {
            fasten_held: true,
            ..Default::default()
        },
        60,
    );
    walk(&mut state, 0., 1);
    assert!(stock.anchored(&state.physics));
    assert!(!loft.roof.anchored(&state.physics));
    hold(&mut state, builder_button(), 1);
    let mut pulled = false;
    for _ in 0..4 * CYCLE {
        hold(&mut state, Default::default(), 1);
        if !pulled && !stock.anchored(&state.physics) {
            assert!(loft.roof.anchored(&state.physics));
            assert!(state.physics.connection(stock.foot).is_none());
            assert!(state.fasten_held && state.spaceling_snapshot().grounded());
            pulled = true;
        }
        if matches!(state.builder, Some(Builder::Loft(b)) if b.stage() == LoftStage::Inside) {
            break;
        }
    }
    assert!(pulled);
    assert!(loft.intact(&state.physics));
    assert!(matches!(state.builder, Some(Builder::Loft(b)) if b.stage() == LoftStage::Inside));
    assert_eq!(state.spaceling_snapshot().knockdowns, 0);
}

#[test]
fn handing_back_a_load_mid_recharge_keeps_the_board_and_waits_for_takeoff() {
    let mut state = SpacelingLabState::new(Default::default(), Some(Layout::Loft));
    let loft = trial(&state).loft.unwrap();
    hold(&mut state, builder_button(), 1);
    for _ in 0..2 * FIXED_HZ {
        if state.grip().is_some() {
            break;
        }
        walk(&mut state, 0., 1);
    }
    assert_eq!(
        state.grip().unwrap().collider.entity,
        loft.roof.timber.body.entity
    );
    // A player can stop in the middle of a loaded trip. The builder
    // resumes with the actual board and the charge the player left.
    assert!(state.spaceling.set_energy(0.28));
    hand_back(&mut state);
    for _ in 0..4 * FIXED_HZ {
        let suit = state.spaceling_snapshot();
        assert_eq!(
            state.grip().unwrap().collider.entity,
            loft.roof.timber.body.entity
        );
        if state.control.jump_held {
            assert!(suit.energy > 0.85, "launched on {:?}", suit.energy);
            return;
        }
        assert!(suit.grounded());
        walk(&mut state, 0., 1);
    }
    panic!("never resumed the loaded flight")
}

#[test]
fn resume_storage_in_the_hand_and_then_on_the_rail() {
    let mut state = SpacelingLabState::new(Default::default(), Some(Layout::Loft));
    let loft = trial(&state).loft.unwrap();
    catch_roof(&mut state, loft.roof.support, 0.);
    hold(&mut state, builder_button(), 1);
    let storing = |state: &SpacelingLabState, stage| matches!(state.builder, Some(Builder::Loft(b)) if b.storing_deck() && b.stage() == stage);
    let mut lifted = false;
    let mut took_over = false;
    for _ in 0..CYCLE {
        walk(&mut state, 0., 1);
        if let Some(load) = state.grip() {
            assert_eq!(load.collider.entity, loft.deck.timber.body.entity);
            if !took_over && storing(&state, LoftStage::Grip) {
                hand_back(&mut state);
                assert!(storing(&state, LoftStage::Grip));
                took_over = true;
            }
            lifted |= state.spaceling.jetpack().unwrap().active;
        }
        if storing(&state, LoftStage::Recharge) {
            break;
        }
    }
    assert!(took_over && lifted);
    assert!(storing(&state, LoftStage::Recharge));
    assert!(state.grip().is_none());
    for peg in [loft.deck, loft.roof] {
        assert!(state.physics.joints_on(peg.timber.body).next().is_none());
    }
    hand_back(&mut state);
    assert!(storing(&state, LoftStage::Recharge));
    wait_until(&mut state, 4 * CYCLE);
    assert!(loft.intact(&state.physics));
    assert_eq!(trial(&state).contact_ticks, 0);
    assert!(matches!(state.builder, Some(Builder::Loft(b)) if b.stage() == LoftStage::Inside));
    assert_eq!(state.spaceling_snapshot().knockdowns, 0);
}

#[test]
fn bring_a_loose_roof_upwind_of_the_stored_deck() {
    for offset in [-0.04, 0.08, 0.20] {
        let mut state = SpacelingLabState::new(Default::default(), Some(Layout::Loft));
        let loft = trial(&state).loft.unwrap();
        catch_roof(&mut state, loft.roof.support, offset);
        hold(&mut state, builder_button(), 1);
        wait_until(&mut state, 3 * CYCLE);
        assert!(loft.intact(&state.physics), "offset {offset}");
        let at = |id| state.physics.motion(id).unwrap().position;
        assert!((at(loft.deck.timber.body) - at(loft.roof.timber.body)).dot(loft.drift) > 0.);
        for _ in 0..CYCLE {
            walk(&mut state, 0., 1);
            assert!(
                matches!(state.builder, Some(Builder::Loft(b)) if b.stage() == LoftStage::Inside)
            );
            assert!(!trial(&state).hit, "offset {offset}, tick {}", state.tick);
        }
        assert_eq!(state.spaceling_snapshot().knockdowns, 0);
    }
}

#[test]
fn a_lower_rail_can_catch_the_roof_and_save_a_loaded_flight() {
    let mut state = SpacelingLabState::new(Default::default(), Some(Layout::Loft));
    let plan = trial(&state).loft.unwrap();
    catch_roof(&mut state, plan.deck.support, 0.);
    hold(&mut state, builder_button(), 1);
    let loft = trial(&state).loft.unwrap();
    assert_eq!(loft.deck.timber.body, plan.roof.timber.body);
    assert_eq!(loft.deck.foot, plan.roof.foot);
    assert_eq!(loft.roof.timber.body, plan.deck.timber.body);
    assert_eq!(loft.roof.foot, plan.deck.foot);
    let mut carried = false;
    for _ in 0..3 * CYCLE {
        walk(&mut state, 0., 1);
        if state.spaceling.jetpack().unwrap().active
            && let Some(load) = state.grip()
        {
            assert_eq!(load.collider.entity, plan.deck.timber.body.entity);
            carried = true;
        }
        if loft.deck.anchored(&state.physics) {
            assert!(loft.roof.anchored(&state.physics));
        }
    }
    assert!(carried);
    assert!(loft.intact(&state.physics));
    assert!(matches!(state.builder, Some(Builder::Loft(b)) if b.stage() == LoftStage::Inside));
    assert_eq!(state.spaceling_snapshot().knockdowns, 0);
}

#[test]
fn interrupt_the_press_and_resume_at_the_actual_board() {
    let mut state = construction::yard(Layout::Loft);
    let loft = trial(&state).loft.unwrap();
    while state.tick < CYCLE && state.fastening.progress() < 0.5 {
        walk(&mut state, 0., 1);
    }
    assert!(state.fastening.hand().is_some());
    assert!(!loft.roof.anchored(&state.physics));
    hold(&mut state, builder_button(), 1);
    assert!(state.builder.is_none());
    assert_eq!(state.fastening.progress(), 0.);
    let press = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    hold(&mut state, press, 59);
    assert!(!loft.roof.anchored(&state.physics));
    hold(&mut state, press, 1);
    assert!(loft.roof.anchored(&state.physics));
    hold(&mut state, builder_button(), 1);
    wait_until(&mut state, 3 * CYCLE);
    assert!(loft.intact(&state.physics));
    assert!(matches!(state.builder,Some(Builder::Loft(b)) if b.stage()==LoftStage::Inside));
    assert!(state.physics.remove_connection(loft.roof.foot));
    walk(&mut state, 0., 1);
    assert!(matches!(state.builder,Some(Builder::Loft(b)) if b.stage()==LoftStage::Evacuate));
    walk(&mut state, 0., 100);
    assert!(matches!(state.builder,Some(Builder::Loft(b)) if b.stage()==LoftStage::Outside));
}
