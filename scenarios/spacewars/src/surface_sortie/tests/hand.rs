//! Drive the same per-seat controls a player or controller can issue.
use super::*;
use engine_rapier::spaceling::grip::{GripLoss, GripMotion};
use engine_rapier::terrain::{GrainShape, LooseTerrainConfig};

fn press(state: &mut SurfaceSortieState, down: bool, walk: f32, interact: bool, ticks: usize) {
    for _ in 0..ticks {
        tick(
            state,
            SurfaceSortieAction {
                brake_held: down,
                horizontal: walk,
                interact_held: interact,
                ..Default::default()
            },
        );
    }
}

#[test]
fn carry_the_beam_away_from_the_hatch_on_a_rotating_planet() {
    use engine_rapier::{
        navigation::{ArrivalCriteria, NavigationGoal},
        spaceling::jetpack::Carry,
    };

    // The hatch beam has the same mass as a Clock offcut, but the hand
    // grips one end of a two-meter lever instead of a short block.
    let mut state = SurfaceSortieScenario::init_hatch_trial(42, HatchTrial::Beam).unwrap();
    assert!(state.boarding_access(0)[0].is_none());
    let beam = state.world.terrain.wood.values().next().unwrap().body;
    let mass = state.world.physics.world.body_mass(beam).unwrap();
    assert!(Carry::can_lift(mass, engine_rapier::SURFACE_GRAVITY));
    press(&mut state, true, 0., false, 1);
    let planet = state.planet_motion(0);
    assert_ne!(planet.angular_velocity, 0.);
    let suit = state.spaceling_snapshot(0).unwrap();
    let right = Vec2::new(suit.up.y, -suit.up.x);
    let landing = state
        .world
        .physics
        .material_ground_ray(
            0,
            suit.motion.position + right * 4. + suit.up * 2.,
            -suit.up,
            5.,
        )
        .unwrap();
    let destination = landing.point + landing.normal * SurfaceSortieState::spec().half_height();
    let local = (destination - planet.position).rotate_radians(-planet.angle);
    let radius =
        (state.world.physics.world.motion(beam).unwrap().position - planet.position).length();
    let solid = ColliderId::new(beam.entity, ColliderRole::PRIMARY, 0);
    let mut carry = Carry::default();
    let mut lifted = false;
    let mut thrust = false;
    for t in 0..360 {
        let surface = state.planet_motion(0);
        let position = surface.position + local.rotate_radians(surface.angle);
        let goal = NavigationGoal {
            id: 1,
            position,
            velocity: motion::point_velocity(surface, position),
            arrival: Some(ArrivalCriteria {
                require_grounded: true,
                require_balanced: true,
                max_speed: Some(0.65),
                ..ArrivalCriteria::within(0.18)
            }),
            deadline_ticks: None,
        };
        let suit = state.spaceling_snapshot(0).unwrap();
        let pack = state.pilots[0].body().unwrap().jetpack().unwrap();
        let wood = state.world.physics.world.motion(beam).unwrap();
        let height = (wood.position - surface.position).length() - radius;
        let hand = state.hand(0);
        assert!(
            matches!(hand, Some(SurfaceHand::Holding {object, ..}) if object == beam.entity.value()),
            "tick {t}, hand {hand:?}"
        );
        lifted |= !suit.grounded()
            && height > 0.75
            && state
                .world
                .physics
                .world
                .surface_contacts(solid)
                .next()
                .is_none();
        thrust |= pack.active;
        if lifted && goal.qualifies(suit.navigation_sample(state.pilots[0].facing)) {
            assert!(thrust);
            press(&mut state, true, 0., false, 1);
            idle(&mut state, 90);
            assert!(!matches!(state.hand(0), Some(SurfaceHand::Holding { .. })));
            assert!(state.boarding_access(0)[0].is_some());
            assert_eq!(state.world.physics.world.body_mass(beam), Some(mass));
            assert!(
                state
                    .world
                    .physics
                    .world
                    .surface_contacts(solid)
                    .next()
                    .is_some()
            );
            return;
        }
        let input = carry.control(&suit, pack, goal, 1. / 60.);
        tick(
            &mut state,
            SurfaceSortieAction {
                horizontal: input.walk,
                primary_held: input.jump_held,
                ..Default::default()
            },
        );
    }
    panic!("did not land with the beam");
}

#[test]
fn easing_off_keeps_the_grip_on_a_stalled_load_on_a_rotating_planet() {
    use engine_rapier::spaceling::grip::Haul;

    let mut start = SurfaceSortieScenario::init_hatch_trial(42, HatchTrial::Rock).unwrap();
    let before = start.world.physics.world.joint_count();
    press(&mut start, true, 0., false, 1);
    let Some(SurfaceHand::Holding { object, point, .. }) = start.hand(0) else {
        panic!("no grip on the rock");
    };
    let surface = start.planet_motion(0);
    assert_ne!(surface.angular_velocity, 0.);
    let local = (point - surface.position).rotate_radians(-surface.angle);

    // Continuing at the starting pace tears the same hand loose.
    let mut steady = start.clone();
    press(&mut steady, false, 0.25, false, 60);
    assert_eq!(steady.hand(0), Some(SurfaceHand::Lost(GripLoss::Slipped)));

    let mut haul = Haul::default();
    let mut stalled = false;
    for _ in 0..90 {
        let Some(SurfaceHand::Holding {
            object: held,
            point,
            motion,
            ..
        }) = start.hand(0)
        else {
            panic!("lost the grip while slowing down");
        };
        assert_eq!(held, object);
        let suit = start.spaceling_snapshot(0).unwrap();
        let surface = start.planet_motion(0);
        let origin = surface.position + local.rotate_radians(surface.angle);
        let travel = (point - origin).dot(Vec2::new(suit.up.y, -suit.up.x));
        assert!(travel.abs() < 0.05, "rock moved {travel} m");
        stalled |= motion == GripMotion::Stalled;
        let reach = point.distance_to(suit.motion.position);
        let walk = haul.walk(motion, reach, 3. - travel);
        press(&mut start, false, walk, false, 1);
    }
    assert!(stalled);
    press(&mut start, true, 0., false, 1);
    assert_eq!(start.world.physics.world.joint_count(), before);
}

#[test]
fn the_practice_hatch_needs_a_tug_even_after_the_hand_closes() {
    let mut start = SurfaceSortieScenario::init_grip_trial(42).unwrap();
    idle(&mut start, 120);
    press(&mut start, true, 0., false, 6);
    idle(&mut start, 72);
    assert!(matches!(start.hand(0), Some(SurfaceHand::Holding { .. })));
    assert!(start.boarding_access(0)[0].is_none());

    // A quick press on the pad should work on either side of a quarter second.
    for ticks in [0, 12, 15, 18] {
        let mut s = start.clone();
        press(&mut s, false, 1., false, ticks);
        idle(&mut s, 30);
        press(&mut s, true, 0., false, 6);
        idle(&mut s, 72);
        assert_eq!(s.boarding_access(0)[0].is_some(), ticks > 0, "{ticks}");
        assert_eq!(
            s.ship_readiness(0) == TransferResult::Ready,
            ticks > 0,
            "{ticks}"
        );
    }
}

#[test]
fn a_grip_clears_the_near_hatch_and_the_same_walk_with_an_open_hand_does_not() {
    let mut start = SurfaceSortieScenario::init_grip_trial(42).unwrap();
    assert_eq!(start.player_hud(0).prompt.unwrap().title, "Hatch blocked");
    let wood = start.world.terrain.wood.values().next().unwrap();
    let load = wood.body;
    let before = start.world.physics.world.joint_count();
    assert!((start.world.physics.world.body_mass(load).unwrap() - 0.075).abs() < 1e-5);
    assert!(
        matches!(start.hand(0), Some(SurfaceHand::Reachable { object, .. }) if object == load.entity.value())
    );
    assert_eq!(start.hand(0), start.pilot_observation(0, None).hand);
    assert_eq!(start.hand(0), start.observation(0).hand);
    assert!(start.boarding_access(0)[0].is_none());
    press(&mut start, false, 0., true, 6);
    idle(&mut start, 72);
    assert!(start.pilots[0].on_foot());

    for grip in [false, true] {
        let mut state = start.clone();
        press(&mut state, grip, 0., false, 6);
        idle(&mut state, 72);
        // Keep pulling past the first open spot to clear the center too.
        press(&mut state, false, 0.5, false, 42);
        if grip {
            assert!(
                matches!(state.hand(0), Some(SurfaceHand::Holding {
                object, side: -1., motion: GripMotion::Moving, ..
            }) if object == load.entity.value()),
                "{:?}",
                state.hand(0)
            );
            assert!(state.player_hud(0).note.contains("Load moving"));
            assert_eq!(state.pilots[0].facing, -1.);
            assert_eq!(state.world.physics.world.joint_count(), before + 1);
        }
        idle(&mut state, 30);
        press(&mut state, grip, 0., false, 6);
        idle(&mut state, 72);
        assert_eq!(state.world.physics.world.joint_count(), before);
        assert_eq!(state.ship_readiness(0) == TransferResult::Ready, grip);
        assert_eq!(
            state.player_hud(0).prompt.unwrap().title,
            if grip {
                "Ready to board"
            } else {
                "Hatch blocked"
            }
        );
        press(&mut state, false, 0., true, 1);
        assert_eq!(state.pilots[0].aboard_ship(), grip);
        assert!(state.world.physics.world.contains_body(load));
        if grip {
            assert!(state.hand(0).is_none());
            idle(&mut state, 36);
            assert_eq!(state.player_hud(0).prompt.unwrap().title, "Pilot aboard");
            let height = |s: &SurfaceSortieState| {
                let ship = s.world.physics.ship_body(0);
                s.world
                    .physics
                    .world
                    .motion(ship)
                    .unwrap()
                    .position
                    .distance_to(s.planet_motion(0).position)
            };
            let h = height(&state);
            for _ in 0..60 {
                tick(
                    &mut state,
                    SurfaceSortieAction {
                        primary_held: true,
                        ..Default::default()
                    },
                );
            }
            assert!(height(&state) > h + 5.);
            assert!(state.world.physics.world.contains_body(load));
        }
    }
}

#[test]
fn the_same_beam_works_in_a_match_without_the_practice_mode() {
    let mut s = SurfaceSortieScenario::init_material_match(42);
    assert!(s.world.terrain.wood.is_empty());
    SurfaceSortieScenario::prepare_hatch_trial(&mut s, HatchTrial::Beam).unwrap();
    assert!(!s.is_grip_trial());
    assert_eq!(s.player_count(), 2);
    assert!(s.hand(1).is_none());
    assert_eq!(
        s.pilot_observation(0, None).transfer,
        TransferResult::TooFar
    );
    press(&mut s, false, 0., true, 1);
    idle(&mut s, 45);
    assert!(s.pilots[0].on_foot());
    press(&mut s, true, 0., false, 1);
    idle(&mut s, 44);
    // Pulling past one opening can leave it out of reach before the next one clears.
    let opened = (0..60).any(|_| {
        press(&mut s, false, 0.5, false, 1);
        let pilot = s.pilot_observation(0, None);
        let position = pilot.actor.expect("pilot on foot").position;
        matches!(
            pilot.hand,
            Some(SurfaceHand::Holding {
                motion: GripMotion::Moving,
                ..
            })
        ) && pilot
            .nearest_boarding_hatch(position)
            .is_some_and(|hatch| position.distance_to(hatch) <= BOARDING_RANGE)
    });
    assert!(opened, "no hatch in reach while moving the beam");
    idle(&mut s, 30);
    assert!(s.pilot_observation(0, None).ship_transfer_ready());
    press(&mut s, true, 0., false, 1);
    idle(&mut s, 59);
    assert!(s.pilot_observation(0, None).ship_transfer_ready());
    // The nearby beam must leave room for both the claim and boarding prompts.
    assert_eq!(s.player_hud(0).prompt.unwrap().title, "Claim this planet");
    for _ in 0..30 {
        tick(
            &mut s,
            SurfaceSortieAction {
                claim_held: true,
                ..Default::default()
            },
        );
    }
    assert_eq!(s.player_hud(0).prompt.unwrap().title, "Raising your flag");
    for _ in 0..180 {
        tick(
            &mut s,
            SurfaceSortieAction {
                claim_held: true,
                ..Default::default()
            },
        );
    }
    idle(&mut s, 1);
    assert!(matches!(s.hand(0), Some(SurfaceHand::Reachable { .. })));
    assert_eq!(s.player_hud(0).prompt.unwrap().title, "At your hatch");
    press(&mut s, false, 0., true, 1);
    assert!(s.pilots[0].aboard_ship());
    assert_eq!(s.world.terrain.wood.len(), 1);
}

#[test]
fn boarding_lets_go_and_a_held_button_cannot_reach_back_through_the_ship() {
    let mut state = SurfaceSortieScenario::init_grip_trial(7).unwrap();
    let before = state.world.physics.world.joint_count();
    press(&mut state, true, 0., false, 45);
    press(&mut state, true, 0.5, false, 42);
    press(&mut state, true, 0., false, 60);
    assert!(matches!(state.hand(0), Some(SurfaceHand::Holding { .. })));
    let prompt = state.player_hud(0).prompt.unwrap();
    assert_eq!(prompt.title, "Ready to board");
    assert_eq!(prompt.detail, "B/X boards · Pad Down/S lets go");
    press(&mut state, true, 0., true, 1);
    assert!(
        state.pilots[0].aboard_ship(),
        "{:?}",
        state.ship_readiness(0)
    );
    assert!(state.hand(0).is_none());
    assert_eq!(state.world.physics.world.joint_count(), before);
    press(&mut state, true, 0., false, 10);
    assert!(!state.pilots[0].controls_armed);
    idle(&mut state, 2);
    assert!(state.pilots[0].controls_armed);
    assert!(state.world.physics.world.identity_fault().is_none());
}

#[test]
fn a_held_press_never_catches_an_object_that_comes_into_reach_later() {
    let mut s = SurfaceSortieScenario::init_grip_trial(42).unwrap();
    press(&mut s, true, 0.1, false, 1);
    assert_eq!(s.hand(0), Some(SurfaceHand::Missed));
    press(&mut s, true, -0.1, false, 4);
    assert!(matches!(s.hand(0), Some(SurfaceHand::Reachable { .. })));
    idle(&mut s, 2);
    press(&mut s, true, 0., false, 1);
    assert!(matches!(s.hand(0), Some(SurfaceHand::Holding { .. })));
}

// Release one existing cell on an ordinary rotating match planet. Let the
// material system decide whether and when it can return to the terrain.
fn excavated(seed: u64, shape: GrainShape) -> SurfaceSortieState {
    let mut s = SurfaceSortieScenario::init_material_match(seed);
    s.enable_loose_terrain_with_config(LooseTerrainConfig {
        shape,
        ..Default::default()
    })
    .unwrap();
    idle(&mut s, 120);
    press(&mut s, false, 0., true, 1);
    idle(&mut s, 65);
    let (foot, up) = s.boarding_access(0)[0].unwrap();
    let frame = s.planet_motion(0);
    let foot = (foot - frame.position).rotate_radians(-frame.angle);
    let up = up.rotate_radians(-frame.angle);
    let right = Vec2::new(up.y, -up.x);
    press(&mut s, false, 1., false, 24);
    idle(&mut s, 36);
    let frame = s.planet_motion(0);
    let pilot = (s.spaceling_snapshot(0).unwrap().motion.position - frame.position)
        .rotate_radians(-frame.angle);
    let start = foot + right * ((pilot - foot).dot(right) - 0.94) + up * 2.;
    let hit = s
        .world
        .physics
        .material_ground_ray(
            0,
            frame.position + start.rotate_radians(frame.angle),
            -up.rotate_radians(frame.angle),
            5.,
        )
        .unwrap();
    let terrain = &s.world.terrain.planets[&0];
    let coord = terrain
        .geometry
        .contact_cell(
            &terrain.field,
            (hit.point - frame.position).rotate_radians(-frame.angle),
            hit.normal.rotate_radians(-frame.angle),
        )
        .unwrap();
    let cell = terrain.field.cell_center(coord);
    s.world.queue_fixture_release(0, cell, 0).unwrap();
    idle(&mut s, 1);
    for _ in 0..85 {
        if matches!(s.hand(0), Some(SurfaceHand::Reachable { .. })) && s.pilots[0].facing < 0. {
            break;
        }
        press(&mut s, false, -0.32, false, 1);
    }
    assert!(matches!(s.hand(0), Some(SurfaceHand::Reachable { .. })));
    assert!(s.hand(1).is_none());
    s
}

#[test]
fn a_tonne_of_rock_can_stall_or_leave_the_pilot_without_footing() {
    for (seed, shape, expected) in [
        (42, GrainShape::Round, GripMotion::Stalled),
        (10, GrainShape::Hexagon, GripMotion::Stalled),
        (25, GrainShape::Round, GripMotion::NeedFooting),
    ] {
        let mut s = excavated(seed, shape);
        let grain = s
            .world
            .loose_terrain()
            .unwrap()
            .iter()
            .next()
            .unwrap()
            .body();
        assert_eq!(s.world.physics.world.body_mass(grain), Some(1.0));
        let before = s.world.physics.world.joint_count();
        press(&mut s, true, 0., false, 12);
        press(&mut s, false, 0.5, false, 55);
        assert!(
            matches!(s.hand(0), Some(SurfaceHand::Holding { motion, object, .. })
            if motion == expected && object == grain.entity.value()),
            "{:?}",
            s.hand(0)
        );
        assert_eq!(s.hand(0), s.pilot_observation(0, None).hand);
        press(&mut s, true, 0., false, 1);
        assert!(
            s.pilots[0]
                .body()
                .unwrap()
                .grip(&s.world.physics.world)
                .is_none()
        );
        assert_eq!(s.world.physics.world.joint_count(), before);
        s.world
            .loose_terrain()
            .unwrap()
            .audit(&s.world.physics.world)
            .unwrap();
    }
}

#[test]
fn a_slip_is_visible_and_a_held_button_cannot_automatically_regrip() {
    let mut state = excavated(1, GrainShape::Round);
    let before = state.world.physics.world.joint_count();
    press(&mut state, true, 0., false, 12);
    press(&mut state, true, 0.5, false, 36);
    assert_eq!(state.hand(0), Some(SurfaceHand::Lost(GripLoss::Slipped)));
    assert_eq!(state.world.physics.world.joint_count(), before);
}

#[test]
fn a_grip_does_not_prevent_loose_rock_from_settling_back_into_terrain() {
    let mut state = excavated(31, GrainShape::Round);
    let before = state.world.physics.world.joint_count();
    let grain = state
        .world
        .loose_terrain()
        .unwrap()
        .iter()
        .next()
        .unwrap()
        .body();
    press(&mut state, true, 0., false, 12);
    assert!(matches!(state.hand(0), Some(SurfaceHand::Holding { .. })));
    press(&mut state, false, 0.5, false, 40);
    assert_eq!(state.hand(0), Some(SurfaceHand::Lost(GripLoss::Removed)));
    assert!(!state.world.physics.world.contains_body(grain));
    assert_eq!(state.world.physics.world.joint_count(), before);
    assert!(state.world.physics.world.identity_fault().is_none());
    state
        .world
        .loose_terrain()
        .unwrap()
        .audit(&state.world.physics.world)
        .unwrap();
}

#[test]
fn the_practice_prompt_distinguishes_a_clear_hatch_out_of_reach() {
    let mut s = SurfaceSortieScenario::init_grip_trial(42).unwrap();
    press(&mut s, true, 0., false, 6);
    idle(&mut s, 72);
    press(&mut s, false, 1., false, 40);
    idle(&mut s, 30);
    assert!(matches!(s.hand(0), Some(SurfaceHand::Holding { .. })));
    assert_eq!(s.player_hud(0).prompt.unwrap().title, "Hatch clear");
    press(&mut s, true, 0., false, 6);
    idle(&mut s, 72);
    assert!(s.boarding_access(0)[0].is_some());
    assert_eq!(s.ship_readiness(0), TransferResult::TooFar);
    assert_eq!(s.player_hud(0).prompt.unwrap().title, "Hatch clear");
}

#[test]
fn player_two_can_grip_the_southern_crust_only_after_it_breaks_free() {
    use engine_terrain::{Brush, CellCoord, EditMode, TerrainEdit, TerrainSurface};

    let mut s = SurfaceSortieScenario::init_material_surface(42, 2, TerrainSurface::Interpolated);
    let second = |s: &mut SurfaceSortieState, interact_held, brake_held| {
        let input = SurfaceSortieAction {
            interact_held,
            brake_held,
            ..Default::default()
        };
        SurfaceSortieScenario::step(
            s,
            &[input.encode(PlayerId::PLAYER_2)],
            Duration::from_nanos(16_666_667),
        );
    };
    idle(&mut s, 120);
    second(&mut s, true, false);
    second(&mut s, false, false);
    idle(&mut s, 64);
    assert!(s.world.loose_terrain().is_none());
    assert!(s.spaceling_snapshot(1).unwrap().up.y < -0.9);
    second(&mut s, false, true);
    assert_eq!(s.hand(1), Some(SurfaceHand::Missed));

    // On this planet the south pole is on the field's left edge. Cut
    // behind the pilot's footing, detaching the whole cap in one piece.
    s.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Capsule {
                    start: CellCoord::new(4, 0),
                    end: CellCoord::new(4, 120),
                    radius: 0,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    second(&mut s, false, false);
    let fragment = s.world.terrain_fragments().next().unwrap().assembly.body();
    assert!(
        matches!(s.hand(1), Some(SurfaceHand::Reachable { object, .. }) if object == fragment.entity.value())
    );
    second(&mut s, false, true);
    assert!(
        matches!(s.hand(1), Some(SurfaceHand::Holding { object, .. }) if object == fragment.entity.value())
    );
    assert_eq!(s.hand(1), s.pilot_observation(1, None).hand);
    assert!(s.hand(0).is_none());
}

// Keep the tangent at the start of the job fixed to the rotating ground.
fn ground_coordinate(
    state: &SurfaceSortieState,
) -> impl Fn(&SurfaceSortieState, Vec2) -> f32 + use<> {
    let suit = state.spaceling_snapshot(0).unwrap();
    let right = Vec2::new(suit.up.y, -suit.up.x).rotate_radians(-state.planet_motion(0).angle);
    move |s: &SurfaceSortieState, p: Vec2| {
        let surface = s.planet_motion(0);
        (p - surface.position)
            .rotate_radians(-surface.angle)
            .dot(right)
    }
}

#[test]
fn the_shelter_builders_fetch_task_retrieves_the_beam_in_a_match() {
    use engine_rapier::spaceling::fetch::{Fetch, FetchStep};

    let mut state = SurfaceSortieScenario::init_material_match(42);
    SurfaceSortieScenario::prepare_hatch_trial(&mut state, HatchTrial::Beam).unwrap();
    let beam = state.world.terrain.wood.values().next().unwrap().body;
    assert!(
        state
            .visible_material(0)
            .iter()
            .any(|(object, _)| *object == beam.entity.value())
    );
    assert!(state.visible_material(1).is_empty()); // Still aboard.
    state.world.physics.material_queries_dirty = true;
    assert!(state.visible_material(0).is_empty());
    state.world.physics.material_queries_dirty = false;

    // Walk out of sight. Ask for a piece at the pilot's feet, without
    // identifying the beam or telling the controller where to find it.
    press(&mut state, false, 1., false, 15);
    idle(&mut state, 36);
    assert!(state.hand(0).is_none() && state.visible_material(0).is_empty());
    let mut untouched = state.clone();
    let suit = state.spaceling_snapshot(0).unwrap();
    let along = ground_coordinate(&state);
    let site = along(&state, suit.motion.position);
    let beam_x =
        |s: &SurfaceSortieState| along(s, s.world.physics.world.motion(beam).unwrap().position);
    let initial = beam_x(&state);
    let goal = site - engine_rapier::spaceling::grip::HAND_OFFSET;
    let mut job = Fetch::new(goal, site - 5.);
    for _ in 0..420 {
        let action = job.decide(
            &state.spaceling_snapshot(0).unwrap(),
            state.hand(0),
            || state.visible_material(0),
            |p| along(&state, p),
            1. / 60.,
        );
        if job.step() == FetchStep::Ready {
            break;
        }
        let input = SurfaceSortieAction::from_hand(action);
        tick(&mut state, input);
        tick(
            &mut untouched,
            SurfaceSortieAction {
                brake_held: false,
                ..input
            },
        );
    }
    assert_eq!(job.step(), FetchStep::Ready);
    assert_eq!(job.target(), Some(beam.entity.value()));
    assert!(
        matches!(state.hand(0), Some(SurfaceHand::Holding { point, .. }) if (along(&state,point) - goal).abs() < 0.1)
    );
    press(&mut state, true, 0., false, 1);
    idle(&mut state, 72);
    idle(&mut untouched, 73);
    assert!(beam_x(&state) - initial > 1.4);
    assert!(untouched.boarding_access(0)[0].is_none());
    assert_eq!(state.ship_readiness(0), TransferResult::Ready);
    press(&mut state, false, 0., true, 1);
    assert!(state.pilots[0].aboard_ship());
}

#[test]
fn an_interrupted_fetch_clears_a_jammed_hatch_before_boarding() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    SurfaceSortieScenario::prepare_hatch_trial(&mut state, HatchTrial::Jammed).unwrap();
    // Open ground lets the pilot push the log aside (`false`); once a Base
    // scaffold stands behind the log after claiming the planet, the log
    // catches and forces a clearance lift (`true`).
    let lifted = [0, 2, 185].map(|delay| {
        let mut trial = state.clone();
        if delay >= 180 {
            for _ in 0..delay {
                tick(
                    &mut trial,
                    SurfaceSortieAction {
                        claim_held: true,
                        ..Default::default()
                    },
                );
            }
            idle(&mut trial, 1);
        } else {
            idle(&mut trial, delay);
        }
        interrupted_fetch(trial)
    });
    assert!(lifted.contains(&false), "no push alone: {lifted:?}");
    assert!(lifted.contains(&true), "no lift: {lifted:?}");
}

fn interrupted_fetch(mut state: SurfaceSortieState) -> bool {
    use engine_rapier::spaceling::{
        clearance::ClearanceStep,
        fetch::{Fetch, FetchStep},
    };
    assert_ne!(state.planet_motion(0).angular_velocity, 0.);
    assert!(state.boarding_access(0)[0].is_none());

    // The pilot has chosen the beam at the hatch. Move its near end half
    // a meter along the ground. A second log is against the pilot's back.
    let Some(SurfaceHand::Reachable {
        object: beam,
        point,
    }) = state.hand(0)
    else {
        panic!("expected a reachable beam");
    };
    let along = ground_coordinate(&state);
    let start = along(&state, point);
    let goal = start + 0.5;
    let mut job = Fetch::new(goal, start - 3.).with_load(beam, start);
    press(&mut state, true, 0., false, 1);
    let mut control = state.clone();
    let mut holds = vec![];
    let mut stalled = false;
    let jumps = state.spaceling_snapshot(0).unwrap().jumps;
    let mut skipped = 0;
    let mut lift = false;
    for _ in 0..420 {
        let hand = state.hand(0);
        if let Some(SurfaceHand::Holding { object, motion, .. }) = hand {
            stalled |= object == beam && motion == GripMotion::Stalled;
            if holds.last() != Some(&object) {
                holds.push(object);
            }
        }
        let action = job.decide(
            &state.spaceling_snapshot(0).unwrap(),
            hand,
            || state.visible_material(0),
            |p| along(&state, p),
            1. / 60.,
        );
        assert_eq!(job.target(), Some(beam));
        if job.step() == FetchStep::Ready {
            break;
        }
        if action.jump_held {
            assert_eq!(job.clearance().unwrap().step(), ClearanceStep::Lift);
            assert!(matches!(hand, Some(SurfaceHand::Holding { object, .. }) if object != beam));
            lift = true;
        }
        // Keep every walk, jump and beam press in the comparison.
        let input = SurfaceSortieAction::from_hand(action);
        let other = matches!(hand, Some(SurfaceHand::Reachable { object, .. } |
            SurfaceHand::Holding { object, .. }) if object != beam);
        skipped += u32::from(other && input.brake_held);
        tick(
            &mut control,
            SurfaceSortieAction {
                brake_held: input.brake_held && !other,
                ..input
            },
        );
        tick(&mut state, input);
    }
    assert!(stalled);
    assert_eq!(skipped, 2);
    assert_eq!(
        state.spaceling_snapshot(0).unwrap().jumps - jumps,
        u64::from(lift)
    );
    assert!(matches!(holds.as_slice(), [a, b, c] if *a == beam && a != b && c == a));
    assert_eq!(job.step(), FetchStep::Ready);
    assert!(
        matches!(state.hand(0), Some(SurfaceHand::Holding { object, point, .. })
        if object == beam && (along(&state, point) - goal).abs() < 0.1)
    );
    for s in [&mut state, &mut control] {
        press(s, true, 0., false, 1);
        idle(s, 30);
    }
    // Step back within boarding range after releasing the load.
    for _ in 0..30 {
        if state.ship_readiness(0) == TransferResult::Ready {
            break;
        }
        press(&mut state, false, -0.2, false, 1);
        press(&mut control, false, -0.2, false, 1);
    }
    idle(&mut state, 30);
    idle(&mut control, 30);
    assert!(control.boarding_access(0)[0].is_none());
    assert!(state.boarding_access(0)[0].is_some());
    assert_eq!(state.ship_readiness(0), TransferResult::Ready);
    press(&mut state, false, 0., true, 1);
    assert!(state.pilots[0].aboard_ship());
    lift
}
