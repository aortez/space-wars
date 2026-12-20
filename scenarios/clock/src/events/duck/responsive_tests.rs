use super::*;
use crate::floor::responsive::FloorShape;

fn player(opening: f64, direction: f32) -> TestDuck {
    let layout = Layout::new(4.0 / 3.0);
    let mut floor = ResponsiveFloor::new(FloorShape::clock(layout), 0.0);
    floor.opening = opening;
    TestDuck::new_responsive_player(layout, 42, 1, 1, direction, floor)
}

#[test]
fn moving_panel_grounding_and_single_edge_jump_work_in_both_directions() {
    for direction in [-1.0, 1.0] {
        let mut duck = player(0.9, direction);
        for _ in 0..90 {
            duck.step();
        }
        assert!(duck.grounded());
        let before = duck.terrain.responsive_floor().unwrap().opening;
        let start_x = duck.position().unwrap().x;
        let mut grounded = 0;
        for _ in 0..180 {
            duck.step();
            grounded += usize::from(duck.grounded());
            assert!(!duck.feet_moving(), "riding a closing panel is not walking");
            let count = 5 + duck.flap_body_count();
            assert_eq!(duck.physics_counts(), (count, count));
            let p = duck.position().unwrap();
            let x = duck.render_position(p).x;
            let floor = duck.terrain.responsive_floor().unwrap();
            let bed = floor.shape.surface_y(f64::from(x), floor.opening) as f32;
            assert!((p.y - bed - duck.radius).abs() < duck.radius * 0.1);
        }
        assert!(grounded > 170);
        assert!(
            duck.position().unwrap().x > start_x + duck.radius * 0.15,
            "neutral rides the closing panel"
        );
        assert!(duck.terrain.responsive_floor().unwrap().opening < before);
        duck.set_player_input(0, true, false, false);
        duck.step();
        assert_eq!(duck.jumps, 1);
        assert!(
            duck.arena
                .world()
                .unwrap()
                .motion(DUCK_BODY)
                .unwrap()
                .linear_velocity
                .y
                > 8.5
        );
        for _ in 0..120 {
            duck.step();
        }
        assert!(duck.grounded());
        assert_eq!(duck.jumps, 1, "held button cannot auto-hop");
        duck.set_player_input(0, false, false, false);
        duck.step();
        duck.set_player_input(0, true, false, false);
        duck.step();
        assert_eq!(duck.jumps, 2);
    }
}

#[test]
fn a_player_standing_on_the_closed_seam_does_not_open_a_dry_floor() {
    let mut duck = player(0.0, 1.0);
    duck.spawn_motion = Some((
        Vec2::new(0.0, duck.layout.floor_y + duck.radius * 1.05),
        Vec2::ZERO,
    ));
    duck.spawn();
    duck.enter(EventPhase::Running);
    for _ in 0..600 {
        duck.step();
    }
    assert_eq!(duck.terrain.responsive_floor().unwrap().opening, 0.0);
    assert!(duck.grounded());
}

#[test]
fn dry_recovery_holds_an_occupied_drain_until_the_character_leaves_the_view() {
    let mut duck = player(0.75, 1.0);
    duck.spawn_motion = Some((
        Vec2::new(0.0, duck.layout.floor_y - duck.radius * 2.0),
        Vec2::ZERO,
    ));
    duck.spawn();
    duck.enter(EventPhase::Exiting);
    for _ in 0..180 {
        duck.step();
        assert!(duck.terrain.responsive_floor().unwrap().opening >= 0.75);
        if duck.outcome.is_some() {
            break;
        }
    }
    assert_eq!(duck.outcome, Some(ClockDuckOutcome::Fell));
    assert!(duck.terrain.responsive_floor().unwrap().clearance_holds > 0);
    assert!(duck.actor_body().is_none());
    for _ in 0..RESET_TICKS {
        duck.step();
    }
    assert_eq!(duck.physics_counts(), (0, 0));
}

#[test]
fn adopting_rains_passive_actor_opens_the_far_doorway_and_lets_player_exit_both_ways() {
    let layout = Layout::new(4.0 / 3.0);
    for direction in [-1.0_f32, 1.0] {
        let floor = ResponsiveFloor::new(FloorShape::clock(layout), 0.0);
        let mut duck = TestDuck::new_responsive_player(layout, 42, 1, 1, direction, floor);
        let spawn = Vec2::new(0.0, layout.floor_y + duck.radius * 1.1);
        duck.duck
            .adopt_passive_actor(&mut duck.arena, (spawn, Vec2::ZERO));
        assert_eq!(duck.phase, EventPhase::Exiting);
        assert!(duck.exit_visible());
        // Walk toward the exit until the duck leaves through the open doorway.
        let toward_exit = (direction * 1000.0) as i16;
        for _ in 0..420 {
            duck.set_player_input(toward_exit, false, true, false);
            duck.step();
            if duck.outcome.is_some() {
                break;
            }
        }
        assert_eq!(
            duck.outcome,
            Some(ClockDuckOutcome::Exited),
            "adopted Rain actor facing {direction} must be able to walk out the open exit"
        );
    }
}

#[test]
fn shared_arena_rejoins_reconcile_room_walls_for_courses_and_panel_only_leases() {
    let layout = Layout::new(4.0 / 3.0);

    // 1. Panel-only responsive lease: rejoining installs both ENTRANCE_WALL and FAR_WALL,
    //    preventing the duck from walking past the entrance edge.
    let mut arena = ClockArena::default();
    let floor = ResponsiveFloor::new(FloorShape::clock(layout), 0.0);
    ArenaTerrain::lease_panels(&mut arena, layout, 7, floor);
    arena.claim(Owner::Event(engine_common::ClockEventKind::Snow));
    let mut duck = DuckEvent::rejoin_arena(&mut arena, 1.0, 1, 1).expect("rejoin leased panels");
    let world = arena.world().expect("leased world");
    let entrance_body = BodyId::new(
        PhysicsId::new(crate::arena::ids::canonical::ENTRANCE_WALL.start),
        BodyRole::PRIMARY,
    );
    let far_body = BodyId::new(
        PhysicsId::new(crate::arena::ids::canonical::FAR_WALL.start),
        BodyRole::PRIMARY,
    );
    assert!(
        world.motion(entrance_body).is_some() && world.motion(far_body).is_some(),
        "panel-only rejoin must install both entrance and far room walls"
    );
    let toward_entrance = (-duck.direction * 1000.0) as i16;
    for _ in 0..OPENING_TICKS + 180 {
        duck.set_player_input(toward_entrance, false, true, false);
        let step = duck.pre_step(&mut arena, &[], PanelAuthority::Visit, None);
        if let Some(world) = arena.world_mut() {
            world.step(DT);
        }
        let _ = duck.post_step(&mut arena, &[], step);
    }
    let pos = duck
        .position(arena.world().expect("leased world"))
        .expect("duck inside room");
    assert!(
        pos.x >= layout.frame_width + duck.radius - 0.1,
        "entrance wall must stop panel-only rejoined duck inside the wooden frame (x={})",
        pos.x
    );

    // 2. Rejoining a previously opened course closes FAR_WALL again for the new visit.
    let mut first = TestDuck::new_player(
        layout,
        42,
        Some(engine_common::ClockDuckCoursePattern::Platforms),
        1,
        1,
    );
    first
        .duck
        .claim_arena(&mut first.arena, engine_common::ClockEventKind::Snow);
    for _ in 0..OPENING_TICKS + PLAYER_EXIT_DELAY_TICKS + 5 {
        first.step();
    }
    assert!(
        first.exit_visible(),
        "first visit should have opened its exit"
    );
    let mut arena = first.arena;
    first.duck.leave_arena(&mut arena);
    let mut second = DuckEvent::rejoin_arena(&mut arena, 1.0, 2, 1).expect("rejoin opened course");
    assert!(
        !second.exit_visible(),
        "new visit starts with a closed exit"
    );
    // Place the duck right beside the far doorway height; closed FAR_WALL must stop it.
    let far_x = second.width - layout.frame_width - second.radius * 2.5;
    let spawn_y = second
        .terrain
        .course
        .as_ref()
        .unwrap()
        .surfaces
        .last()
        .unwrap()
        .height
        + layout.floor_y
        + second.radius * 1.1;
    let spawn_world = second.physics_position(Vec2::new(far_x, spawn_y));
    second.spawn_motion = Some((spawn_world, Vec2::ZERO));
    let toward_far = (second.direction * 1000.0) as i16;
    for _ in 0..OPENING_TICKS + 35 {
        second.set_player_input(toward_far, false, true, false);
        let step = second.pre_step(&mut arena, &[], PanelAuthority::Visit, None);
        if let Some(world) = arena.world_mut() {
            world.step(DT);
        }
        let _ = second.post_step(&mut arena, &[], step);
    }
    assert!(
        !second.exit_visible(),
        "test must check closed-exit wall before exit opens"
    );
    let pos = second
        .position(arena.world().expect("rejoined world"))
        .expect("duck stopped by closed far wall");
    assert!(
        pos.x <= second.width - layout.frame_width - second.radius + 0.1,
        "rejoined visit must restore full-height FAR_WALL while exit is closed (x={} vs limit={})",
        pos.x,
        second.width - layout.frame_width - second.radius
    );
}
