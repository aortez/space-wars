//! One more trip from the secured plank before the digit changes.
use super::*;

mod levels;

fn lifting() -> (Build, BodyId) {
    let mut build = secured();
    let Build {
        ref mut state,
        plank,
        block,
        site,
    } = build;
    let log = BodyId::new(
        PhysicsId::new(job(state).cut_from.unwrap()),
        BodyRole::PRIMARY,
    );
    let before = state.arena.world().unwrap().body_mass(log).unwrap();
    let mut pulled = None;
    for _ in 0..45 * SECOND {
        advance_clock(state);
        let trip = job(state);
        if !matches!(trip.stage, Stage::Pulling | Stage::Carrying) {
            continue;
        }
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        let board = BodyId::new(PhysicsId::new(trip.entity), BodyRole::PRIMARY);
        assert!(![plank, block, log].contains(&board));
        assert_eq!(trip.cut_from, Some(log.entity.value()));
        assert_eq!(
            pilot.spaceling.grip(world).unwrap().collider.entity,
            board.entity
        );
        assert_eq!(site.bracing_cleat(world, plank), Some(block));
        if trip.stage == Stage::Pulling {
            pulled.get_or_insert((board, trip.at_milli));
        } else {
            let (wood, from) = pulled.unwrap();
            assert_eq!(wood, board);
            assert!(from.abs_diff(trip.at_milli) > 1000);
            let mass = world.body_mass(board).unwrap();
            assert!((mass - 0.028125).abs() < 1e-6);
            assert!((before - world.body_mass(log).unwrap() - mass).abs() < 1e-6);
            return (build, board);
        }
    }
    panic!("no lift from the remaining log")
}

// This drop catches the near corner on the plank. Let it settle on
// its own before testing either a loose tread or a full bearing face.
fn resting() -> (Build, BodyId) {
    let (mut build, board) = lifting();
    let state = &mut build.state;
    let mut flew = false;
    for _ in 0..20 * SECOND {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        if job(state).stage == Stage::Carrying && pilot.feet.y > pilot.layout.floor_y + 10. {
            assert_eq!(
                pilot.spaceling.grip(world).unwrap().collider.entity,
                board.entity
            );
            flew = true;
        }
        if job(state).stage == Stage::Settling && ledges::supports(world, build.block.entity, board)
        {
            let pose = world.motion(board).unwrap();
            if pose.linear_velocity.length() < 0.02 && pose.angular_velocity.abs() < 0.25 {
                assert!(flew);
                assert!(pilot.spaceling.grip(world).is_none());
                assert!(!world.contains_joint(ledges::seam(board)));
                return (build, board);
            }
        }
    }
    panic!("board never came to rest on the cleat")
}

#[test]
fn an_angled_landing_can_take_the_boots_but_not_a_pin() {
    let (mut build, board) = resting();
    let state = &mut build.state;
    let mut tried = false;
    for _ in 0..10 * SECOND {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        assert!(!world.contains_joint(ledges::seam(board)));
        let pilot = spaceling(state);
        if job(state).stage == Stage::Fitting {
            assert!(pilot.hand().is_none());
            tried = true;
        }
        if job(state).stage == Stage::Delivered {
            assert!(tried);
            assert!(ledges::supports(world, build.block.entity, board));
            let foot = pilot.spaceling.snapshot(world).unwrap().support.unwrap();
            assert_eq!(foot.collider.entity, board.entity);
            return;
        }
    }
    panic!("did not climb the loose tread")
}

// For the fastening cases only, knock the loose corner clear of the
// plank. The pilot still has to wait for the bounce, reach the face
// from the lower plank and do the full press before jumping.
fn level_landing() -> (Build, BodyId) {
    let (mut build, board) = resting();
    let world = build.state.arena.world_mut().unwrap();
    let mass = world.body_mass(board).unwrap();
    assert!(world.apply_impulse(board, Vec2::X * (-0.58 * mass), true));
    (build, board)
}

#[test]
fn a_board_pinned_from_the_lower_plank_raises_the_boots_until_the_digit_changes() {
    let (
        Build {
            mut state,
            plank,
            block,
            site,
        },
        board,
    ) = level_landing();
    let mut work = 0;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if job(&state).stage == Stage::Fitting && pilot.hand().is_some() {
            let foot = pilot.spaceling.snapshot(world).unwrap().support.unwrap();
            assert_eq!(foot.collider.entity, plank.entity);
            assert!(pilot.spaceling.grip(world).is_none());
            assert!(!world.contains_joint(ledges::seam(board)));
            work += 1;
        }
        if job(&state).stage == Stage::Delivered {
            break;
        }
    }
    assert!(work >= SECOND - 1);
    no_hand_joint(&state);
    assert_eq!(job(&state).stage, Stage::Delivered);
    assert_eq!(job(&state).entity, board.entity.value());
    let pilot = spaceling(&state);
    assert_eq!(pilot.shelter.steps().len(), 1);
    assert!(pilot.shelter.knows_step(plank, site));
    let world = state.arena.world().unwrap();
    let joint = world.connection(ledges::seam(board)).unwrap();
    assert_eq!((joint.root_body, joint.body), (block, board));
    assert!(joint.failure.is_none());
    assert!(pilot.feet.y > world.body_solid_bounds(plank).unwrap().1.y + 0.08);

    state.config.rain_amount = Medium;
    start(&mut state, ClockEventKind::Rain);
    let mut aboard = 0;
    let mut dry = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let world = state.arena.world().unwrap();
        if !world.contains_joint(site.anchor()) {
            break;
        }
        let pilot = spaceling(&state);
        assert_eq!(site.bracing_cleat(world, plank), Some(block));
        let foot = pilot.spaceling.snapshot(world).unwrap().support;
        if pilot.perch == Some(site)
            && foot.is_some_and(|s| s.collider.entity == board.entity)
            && ledges::stacked(world, block, board)
            && world.contains_joint(ledges::seam(board))
        {
            aboard += 1;
            if !site.wet_boot(rain, pilot.feet, pilot.angle) {
                dry += 1;
            }
        }
        advance_clock(&mut state);
    }
    assert!(aboard > 40 * SECOND);
    assert!(dry > 35 * SECOND);
    // Let the clock reach the change of the tens digit. The storm
    // itself ends while the same 3 still supports the assembly.
    for _ in 0..4 * 60 * SECOND {
        if !state.arena.world().unwrap().contains_joint(site.anchor()) {
            break;
        }
        advance_clock(&mut state);
    }
    assert_ne!(state.reading().unwrap().minute() / 10, 3);
    // The digit takes its peg away, but the tread still covers the
    // block that the two-piece salvage job would try to stand on.
    use engine_rapier::spaceling::joinery::Cleat;
    let world = state.arena.world_mut().unwrap();
    assert!(!world.contains_joint(site.anchor()));
    assert!(!Cleat::free_pair(world, block, plank, ledges::seam(plank)));
    assert!(world.remove_connection(ledges::seam(board)));
    assert!(Cleat::free_pair(world, block, plank, ledges::seam(plank)));
}

#[test]
fn a_shower_interrupts_the_fitting_without_undoing_the_previous_work() {
    let (
        Build {
            mut state,
            plank,
            block,
            site,
        },
        board,
    ) = level_landing();
    for _ in 0..25 * SECOND {
        advance_clock(&mut state);
        if job(&state).stage == Stage::Fitting && spaceling(&state).hand().is_some() {
            break;
        }
    }
    assert_eq!(job(&state).stage, Stage::Fitting);
    assert!(spaceling(&state).hand().is_some());
    state.config.rain_amount = Medium;
    start(&mut state, ClockEventKind::Rain);
    advance_clock(&mut state);
    let world = state.arena.world().unwrap();
    assert_eq!(job(&state).stage, Stage::Abandoned);
    assert!(spaceling(&state).hand().is_none());
    assert!(!world.contains_joint(ledges::seam(board)));
    assert!(ledges::supports(world, block.entity, board));
    assert_eq!(site.bracing_cleat(world, plank), Some(block));
}

#[test]
fn rain_during_the_jump_does_not_cancel_braking_onto_a_pinned_board() {
    let (
        Build {
            mut state,
            plank,
            block,
            site,
        },
        board,
    ) = level_landing();
    for _ in 0..25 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if job(&state).stage == Stage::Climbing
            && !pilot.spaceling.snapshot(world).unwrap().grounded()
        {
            break;
        }
    }
    assert_eq!(job(&state).stage, Stage::Climbing);
    state.config.rain_amount = Medium;
    start(&mut state, ClockEventKind::Rain);
    let mut braking = false;
    for _ in 0..3 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        assert_eq!(site.bracing_cleat(world, plank), Some(block));
        assert_eq!(site.bracing_cleat(world, board), Some(block));
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        braking |=
            !suit.grounded() && suit.motion.linear_velocity.y < 0. && pilot.control.jump_held;
    }
    assert!(braking);
    assert_eq!(job(&state).stage, Stage::Delivered);
    let world = state.arena.world().unwrap();
    let foot = spaceling(&state).spaceling.snapshot(world).unwrap().support;
    assert_eq!(foot.unwrap().collider.entity, board.entity);
}

#[test]
fn the_extra_pin_keeps_the_empty_tread_in_place_during_runoff() {
    let [pinned, loose] = [true, false].map(|pinned| {
        let (
            Build {
                mut state,
                plank,
                block,
                site,
            },
            board,
        ) = level_landing();
        for _ in 0..25 * SECOND {
            advance_clock(&mut state);
            if job(&state).stage == Stage::Delivered {
                break;
            }
        }
        assert_eq!(job(&state).stage, Stage::Delivered);
        let world = state.arena.world_mut().unwrap();
        assert_eq!(site.bracing_cleat(world, board), Some(block));
        if !pinned {
            assert!(world.remove_connection(ledges::seam(board)));
        }
        spaceling_mut(&mut state).skip(STAY_TICKS + GRACE_TICKS);
        for _ in 0..=3 * SECOND {
            advance_clock(&mut state);
        }
        assert!(state.stranded.spaceling.is_none());
        state.config.rain_amount = Medium;
        start(&mut state, ClockEventKind::Rain);
        let mut supported = 0;
        while state.event_kind().is_some() {
            let world = state.arena.world().unwrap();
            if !world.contains_joint(site.anchor()) {
                break;
            }
            assert_eq!(site.bracing_cleat(world, plank), Some(block));
            if ledges::stacked(world, block, board) {
                supported += 1;
            }
            advance_clock(&mut state);
        }
        supported
    });
    assert!(
        pinned >= crate::rain::RAIN_TICKS && loose < crate::rain::RAINING_TICKS,
        "{pinned} pinned, {loose} loose"
    );
}

#[test]
fn rain_during_the_lift_leaves_the_plank_available_and_the_cut_spent() {
    let (
        Build {
            mut state,
            plank,
            block,
            site,
        },
        board,
    ) = lifting();
    for _ in 0..6 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        if pilot.feet.y > pilot.layout.floor_y + 10. {
            break;
        }
    }
    assert!(spaceling(&state).feet.y > spaceling(&state).layout.floor_y + 10.);
    let trip = job(&state);
    assert_eq!(trip.stage, Stage::Carrying);
    let log = BodyId::new(PhysicsId::new(trip.cut_from.unwrap()), BodyRole::PRIMARY);
    assert!(site.braced(state.arena.world().unwrap(), plank));
    state.config.rain_amount = Medium;
    start(&mut state, ClockEventKind::Rain);
    advance_clock(&mut state);
    no_hand_joint(&state);
    assert_eq!(job(&state).stage, Stage::Abandoned);
    // Free the body slot while the original assembly and log are
    // still present. The short tip must not supply a duplicate.
    let world = state.arena.world_mut().unwrap();
    assert!(world.remove_entity(board.entity));
    assert!(world.contains_body(log));
    assert_eq!(site.bracing_cleat(world, plank), Some(block));
    assert!(state.grove.iter().all(|tree| {
        tree.offcut(
            world,
            log,
            Cut::Riser {
                plank,
                cleat: block,
            },
        )
        .is_none()
    }));

    let mut aboard = 0;
    while state.event_kind().is_some() {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let foot = pilot.spaceling.snapshot(world).unwrap().support;
        if pilot.perch == Some(site)
            && site.braced(world, plank)
            && foot.is_some_and(|s| s.collider.entity == plank.entity)
        {
            aboard += 1;
        }
    }
    assert!(aboard > 45 * SECOND);
}

#[test]
fn losing_the_peg_before_the_cut_spares_the_remaining_log() {
    let Build {
        mut state,
        plank,
        block,
        site,
    } = secured();
    let log = BodyId::new(
        PhysicsId::new(job(&state).cut_from.unwrap()),
        BodyRole::PRIMARY,
    );
    let cut = Cut::Riser {
        plank,
        cleat: block,
    };
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        if job(&state).stage == Stage::Cutting {
            let world = state.arena.world_mut().unwrap();
            let stock = world.body_mass(log);
            assert!(
                state
                    .grove
                    .iter()
                    .any(|tree| tree.offcut(world, log, cut).is_some())
            );
            assert!(world.remove_connection(site.anchor()));
            advance_clock(&mut state);
            assert_eq!(job(&state).stage, Stage::Abandoned);
            for _ in 0..SECOND {
                advance_clock(&mut state);
            }
            no_hand_joint(&state);
            let world = state.arena.world().unwrap();
            assert_eq!(world.body_mass(log), stock);
            return;
        }
    }
    panic!("no cut attempted")
}
