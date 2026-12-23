//! The shower starts after release, before the builder can climb.
use super::*;

fn interrupted(amount: ClockRainAmount) -> (Build, BodyId) {
    let (mut build, board) = level_landing();
    let state = &mut build.state;
    for _ in 0..16 * SECOND {
        advance_clock(state);
        if job(state).stage == Stage::Fitting && spaceling(state).hand().is_some() {
            break;
        }
    }
    assert_eq!(job(state).stage, Stage::Fitting);
    assert!(spaceling(state).hand().is_some());
    let world = state.arena.world().unwrap();
    assert!(ledges::supports(world, build.block.entity, board));
    let foot = spaceling(state).spaceling.snapshot(world).unwrap().support;
    assert_eq!(foot.unwrap().collider.entity, build.plank.entity);
    state.config.rain_amount = amount;
    start(state, ClockEventKind::Rain);
    advance_clock(state);
    assert_eq!(job(state).stage, Stage::Abandoned);
    no_hand_joint(state);
    (build, board)
}

#[test]
fn runoff_prompts_one_short_hop_and_a_soft_landing_on_the_loose_board() {
    let (
        Build {
            mut state,
            plank,
            block,
            site,
            ..
        },
        board,
    ) = interrupted(Medium);
    let before = spaceling(&state)
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    let mut splash = false;
    let mut braked = false;
    let mut high = 0;
    let mut dry = 0;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let world = state.arena.world().unwrap();
        if !world.contains_joint(site.anchor()) {
            break;
        }
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(site.bracing_cleat(world, plank), Some(block));
        assert_eq!(pilot.perch, Some(site));
        assert_eq!(suit.knockdowns, before.knockdowns);
        let wet = site.wet_boot(rain, pilot.feet, pilot.angle);
        if suit
            .support
            .is_some_and(|s| s.collider.entity == plank.entity)
            && wet
        {
            splash = true;
        }
        if suit.jumps > before.jumps {
            assert!(splash);
            assert_eq!(suit.jumps, before.jumps + 1);
            braked |=
                pilot.spaceling.jetpack().unwrap().active && suit.motion.linear_velocity.y < 0.;
        }
        if suit
            .support
            .is_some_and(|s| s.collider.entity == board.entity)
            && ledges::supports(world, block.entity, board)
        {
            assert!(braked);
            assert_eq!(job(&state).stage, Stage::Abandoned);
            assert!(pilot.shelter.knows_step(plank, site));
            assert_eq!(pilot.shelter.steps().len(), 1);
            high += 1;
            if !wet {
                dry += 1;
            }
        }
        advance_clock(&mut state);
    }
    assert!(
        high > 40 * SECOND && dry > 34 * SECOND,
        "{high} aboard, {dry} dry"
    );
}

#[test]
fn a_light_shower_spares_the_jump_and_only_a_clear_braced_landing_qualifies() {
    let (
        Build {
            mut state,
            plank,
            site,
            ..
        },
        board,
    ) = interrupted(Light);
    let jumps = spaceling(&state)
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap()
        .jumps;
    for _ in 0..crate::rain::RAINING_TICKS {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        assert_eq!(suit.jumps, jumps);
        assert_eq!(suit.support.unwrap().collider.entity, plank.entity);
    }
    let other = |state: &ClockState| {
        let pilot = spaceling(state);
        let world = state.arena.world().unwrap();
        let foot = pilot.spaceling.snapshot(world).unwrap().support.unwrap();
        pilot.higher_tread(world, site, foot.collider).map(|t| t.0)
    };
    assert_eq!(other(&state), Some(board));
    // A low ceiling over the higher step leaves no room for the jump.
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    let world = state.arena.world_mut().unwrap();
    let top = world.body_solid_bounds(board).unwrap().1;
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(world.motion(board).unwrap().position.x, top.y + 1.1),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.1,
            0.05
        )]
    ));
    assert_eq!(other(&state), None);
    assert!(state.arena.world_mut().unwrap().remove_entity(id));
    assert_eq!(other(&state), Some(board));
    assert!(
        state
            .arena
            .world_mut()
            .unwrap()
            .remove_connection(site.anchor())
    );
    assert_eq!(other(&state), None);
}
