//! Headless tests for the rotating, destructible Spacewars planetary launch pad.
//! Every pilot action goes through the same 60 Hz action packets as manual play.
use super::*;
use crate::surface_sortie::workshop::tests as workshop_tests;
use engine_rapier::{
    navigation::NavigationGoal,
    spaceling::{jetpack::Carry, joinery::PlankCut},
    world::{BodyKind, ColliderId, ColliderRole},
};

type State = SurfaceSortieState;

fn step(s: &mut State, input: SurfaceSortieAction, tool: bool, fire: bool) {
    let actions = input.with_launch(PlayerId::PLAYER_1, tool, fire);
    SurfaceSortieScenario::step(s, &actions, STEP);
}

fn hold(s: &mut State, n: usize, tool: bool, fire: bool) {
    for _ in 0..n {
        step(s, Default::default(), tool, fire);
    }
}

fn pad_frame(s: &State) -> (Vec2, Vec2, Vec2) {
    let motor = s.launch(0).unwrap().motor;
    let planet = s.planet_motion(0).position;
    let up = (motor - planet).normalized();
    let right = Vec2::new(up.y, -up.x);
    (motor, up, right)
}

fn pilot_x(s: &State) -> f32 {
    let (origin, _, right) = pad_frame(s);
    let pos = s.spaceling_snapshot(0).unwrap().motion.position;
    (pos - origin).dot(right)
}

fn walk_to(s: &mut State, target_x: f32, ticks: usize, limit: f32) {
    for _ in 0..ticks {
        let dx = target_x - pilot_x(s);
        let horizontal = (dx * 1.8).clamp(-limit, limit);
        step(
            s,
            SurfaceSortieAction {
                horizontal,
                ..Default::default()
            },
            false,
            false,
        );
    }
}

fn toggle_grip(s: &mut State) {
    step(
        s,
        SurfaceSortieAction {
            brake_held: true,
            ..Default::default()
        },
        false,
        false,
    );
}

fn hold_tool_until(s: &mut State, max_ticks: usize, done: impl Fn(LaunchObservation) -> bool) {
    for _ in 0..max_ticks {
        hold(s, 1, true, false);
        if done(s.launch(0).unwrap()) {
            break;
        }
    }
}

fn hop_onto_left_sill(
    s: &mut State,
    goal_id: u64,
    target_offset: f32,
    target_height: f32,
    max_ticks: usize,
    done_x: impl Fn(f32) -> bool,
) {
    let mut fly = Carry::default();
    for _ in 0..max_ticks {
        let p = s.spaceling_snapshot(0).unwrap();
        let (motor, up, right) = pad_frame(s);
        let frame = s.planet_motion(0);
        let at = motor - right * target_offset + up * target_height;
        let goal = NavigationGoal::target(goal_id, at, motion::point_velocity(frame, at));
        let pack = s.pilots[0].body().unwrap().jetpack().unwrap();
        let a = fly.control(&p, pack, goal, STEP.as_secs_f32());
        step(
            s,
            SurfaceSortieAction {
                horizontal: a.walk,
                primary_held: a.jump_held,
                ..Default::default()
            },
            false,
            false,
        );
        if p.grounded() && done_x(pilot_x(s)) {
            break;
        }
    }
}

/// Assemble the pad through ordinary 60 Hz controls: peg stop, hop vent,
/// peg table, slide board flush to stop, clamp board to motor nose.
fn assembled() -> State {
    let mut s = SurfaceSortieScenario::init_launch_trial(42).unwrap();
    // 1. Peg the stop on the right sill.
    hold_tool_until(&mut s, 90, |p| p.guides[1].is_some());
    assert!(s.launch(0).unwrap().guides[1].is_some(), "stop peg");
    hold(&mut s, 2, false, false);

    // 2. Hop left over the motor and vent onto the left sill, then approach table.
    hop_onto_left_sill(&mut s, 0, 1.18, 0.12, 160, |x| x < -0.95);
    walk_to(&mut s, -0.825, 80, 0.25);
    hold(&mut s, 25, false, false);

    // 3. Peg the loading table onto the left sill.
    hold_tool_until(&mut s, 90, |p| p.guides[0].is_some());
    assert!(s.launch(0).unwrap().guides[0].is_some(), "table peg");
    hold(&mut s, 2, false, false);

    // 4. Grip the nose board, slide it right until it meets the stop, release.
    toggle_grip(&mut s);
    assert!(
        matches!(s.hand(0), Some(SurfaceHand::Holding { object, .. }) if object == BOARD.value()),
        "expected holding nose board, got {:?}",
        s.hand(0)
    );
    walk_to(&mut s, -0.645, 95, 0.16);
    toggle_grip(&mut s);
    assert!(
        s.hand(0)
            .is_none_or(|h| !matches!(h, SurfaceHand::Holding { .. }))
    );

    // 5. Let the board settle flush against the stop (matching Spaceling Lab's
    // 141-tick settle) before clamping it to the upright motor nose.
    hold(&mut s, 145, false, false);
    hold_tool_until(&mut s, 120, |p| p.mounted);
    assert!(s.launch(0).unwrap().mounted, "nose board clamped");
    hold(&mut s, 20, false, false);
    s
}

#[test]
fn init_excavates_pit_anchors_sills_and_stays_isolated_from_other_trials() {
    let s = SurfaceSortieScenario::init_launch_trial(42).unwrap();
    let pad = s.launch(0).unwrap();
    assert_eq!(s.observation(0).launch, Some(pad));
    assert_eq!(s.pilot_observation(0, None).launch, Some(pad));
    assert!(s.observation(0).workshop.is_none());
    assert!(s.observation(0).field_build.is_none());
    assert!(pad.sills.iter().all(Option::is_some));
    assert_eq!(pad.guides, [None, None]);
    assert!(!pad.mounted && !pad.airborne && !pad.broken);
    assert!(pad.exhaust_clear, "excavated pit must clear 1.5 m exhaust");
    assert_eq!(pad.remaining, thruster::BURN_SECONDS);

    // Normal and workshop trials must never emit launch fields.
    let shop = SurfaceSortieScenario::init_workshop_trial(42).unwrap();
    assert!(shop.launch(0).is_none());
    assert!(
        !String::from_utf8(SurfaceSortieScenario::observe(&shop).payload)
            .unwrap()
            .contains("\"launch\"")
    );
}

#[test]
fn full_and_proved_flights_climb_coast_and_fall_in_radial_gravity() {
    let mut full = assembled();
    let mut proved = full.clone();

    // --- Branch A: full 1.0 s burn off the rotating 60 m planet ---
    walk_to(&mut full, -2.65, 160, 0.65);
    hold(&mut full, 55, false, false);
    assert!(full.launch(0).unwrap().ready, "full pad ready");

    let start_pos = full.launch(0).unwrap().motor;
    let planet_center = full.planet_motion(0).position;
    let start_radial = (start_pos - planet_center).normalized();

    for tick in 1..=60 {
        hold(&mut full, 1, false, true);
        let pad = full.launch(0).unwrap();
        assert!(pad.burning && pad.airborne, "full pulse {tick}: {pad:?}");
        if tick == 10 {
            let frame = SurfaceSortieScenario::render_frame(&full);
            let axis = Vec2::from_radians(pad.angle);
            let tip = pad.motor - axis * (thruster::HALF.x + thruster::EXHAUST_LENGTH);
            assert!(
                frame.layers.iter().flat_map(|l| &l.primitives).any(|p| matches!(
                    p,
                    RenderPrimitive::Polygon(poly)
                        if poly.points.iter().any(|pt| Vec2::new(pt.x, pt.y).distance_to(tip) < 0.05)
                )),
                "expected flame cone during live launch burn"
            );
            let cam = SurfaceSortieScenario::camera_target(&full, 0, false);
            assert!(
                Vec2::new(cam.anchor.x, cam.anchor.y).distance_to(pad.motor) < 0.05,
                "camera must track airborne rocket"
            );
        }
    }
    let burnout = full.launch(0).unwrap();
    assert_eq!(burnout.remaining, 0.);
    // Verify force clear on the final pulse: holding trigger spends nothing and
    // stops burning cleanly.
    hold(&mut full, 1, false, true);
    assert!(!full.launch(0).unwrap().burning);

    // Coast to apogee and fall back under inverse-square radial gravity.
    let mut reached_apogee = false;
    let mut falling = false;
    for _ in 0..300 {
        let before = full.launch(0).unwrap().height;
        hold(&mut full, 1, false, false);
        let pad = full.launch(0).unwrap();
        if pad.height < before && !reached_apogee {
            reached_apogee = true;
            falling = true;
        }
        if falling && pad.height < 2.0 {
            break;
        }
    }
    let full_end = full.launch(0).unwrap();
    assert!(
        reached_apogee && falling,
        "expected coast over apogee and descent"
    );
    // Under inverse-square gravity on a 60 m planet, a 48.75 kg rocket on a
    // full 1.0 s 1.8 kN burn climbs higher than 19.4 m flat gravity (~24-32 m).
    assert!(
        (20.0..40.0).contains(&full_end.apogee),
        "unexpected full-burn planetary apogee: {:.2} m",
        full_end.apogee
    );
    assert!(full_end.mounted, "nose clamp stays intact through flight");
    // Tangential motion inherited from planet rotation carries the craft
    // sideways relative to the initial radial vector.
    let tangent = Vec2::new(start_radial.y, -start_radial.x);
    let lateral = (full_end.motor - planet_center).dot(tangent).abs();
    assert!(
        lateral > 0.05,
        "expected real planetary spin drift, got {lateral}"
    );

    // --- Branch B: 0.5 s restrained proof burn, pull proof pin, 0.5 s flight ---
    hold_tool_until(&mut proved, 260, |p| p.restrained);
    assert!(
        proved.launch(0).unwrap().restrained,
        "proof restraint pinned"
    );
    hold(&mut proved, 2, false, false);

    walk_to(&mut proved, -2.65, 160, 0.65);
    hold(&mut proved, 55, false, false);
    let before_proof = proved.launch(0).unwrap();
    assert!(before_proof.proof_ready && !before_proof.ready);

    for _ in 0..30 {
        hold(&mut proved, 1, false, true);
        let pad = proved.launch(0).unwrap();
        assert!(
            pad.burning && !pad.airborne,
            "restrained proof must stay on pad"
        );
    }
    hold(&mut proved, 2, false, false);
    let after_proof = proved.launch(0).unwrap();
    assert!(
        (after_proof.remaining - 0.5).abs() < 1e-4,
        "expected 0.5 s left, got {}",
        after_proof.remaining
    );
    assert!(!after_proof.airborne && after_proof.mounted && after_proof.restrained);

    // Return onto the left sill and withdraw the proof pin.
    hop_onto_left_sill(&mut proved, 1, 1.05, 0.15, 120, |x| x > -1.35);
    walk_to(&mut proved, -0.66, 100, 0.45);
    hold(&mut proved, 130, false, false);
    hold_tool_until(&mut proved, 260, |p| !p.restrained);
    assert!(!proved.launch(0).unwrap().restrained, "proof pin withdrawn");
    hold(&mut proved, 2, false, false);

    // Retreat and launch on the remaining 0.5 s charge.
    walk_to(&mut proved, -2.65, 160, 0.65);
    hold(&mut proved, 55, false, false);
    assert!(
        proved.launch(0).unwrap().ready,
        "ready after proof pin removed"
    );

    for t in 1..=35 {
        hold(&mut proved, 1, false, true);
        let p = proved.launch(0).unwrap();
        if t <= 30 {
            assert!(p.burning && p.airborne, "proved pulse {t}: {p:?}");
        }
    }
    assert_eq!(proved.launch(0).unwrap().remaining, 0.);
    for _ in 0..200 {
        hold(&mut proved, 1, false, false);
        let pad = proved.launch(0).unwrap();
        if pad.apogee > 2.0 && pad.height < 1.0 {
            break;
        }
    }
    let proved_end = proved.launch(0).unwrap();
    assert!(
        proved_end.apogee > 4.0 && proved_end.apogee < full_end.apogee * 0.45,
        "expected proved apogee ~5 m vs full {:.2} m, got {:.2} m",
        full_end.apogee,
        proved_end.apogee
    );
}

#[test]
fn close_operator_blocked_exhaust_and_cratered_sills_save_propellant() {
    let mut near = assembled();
    // Standing right beside the pad (< 2 m): valve refuses ignition.
    assert!(!near.launch(0).unwrap().ready);
    hold(&mut near, 10, false, true);
    assert!(!near.launch(0).unwrap().airborne);
    assert_eq!(near.launch(0).unwrap().remaining, thruster::BURN_SECONDS);

    // Move clear so the pad is ready, then test blocking exhaust and cratering
    // each sill's bedrock anchor.
    walk_to(&mut near, -2.65, 130, 0.65);
    hold(&mut near, 30, false, false);
    assert!(near.launch(0).unwrap().ready);

    // 1. Block the exhaust pit directly beneath the bell.
    let mut blocked = near.clone();
    let (motor, up, _) = pad_frame(&blocked);
    let plug_pos = motor - up * (thruster::HALF.x + 0.65);
    let plug_id = PhysicsId::new(43_099);
    assert!(blocked.world.physics.world.insert_body(
        physics::primary_body(plug_id),
        BodySpec {
            kind: BodyKind::Fixed,
            position: plug_pos,
            ..Default::default()
        },
        &[engine_rapier::world::ColliderSpec::cuboid(
            ColliderId::new(plug_id, ColliderRole::PRIMARY, 0),
            0.25,
            0.25,
        )],
    ));
    blocked.world.physics.material_queries_dirty = false;
    assert!(!blocked.launch(0).unwrap().exhaust_clear);
    assert!(!blocked.launch(0).unwrap().ready);
    hold(&mut blocked, 10, false, true);
    assert!(!blocked.launch(0).unwrap().airborne);
    assert_eq!(blocked.launch(0).unwrap().remaining, thruster::BURN_SECONDS);

    // 2. Crater the bedrock under either sill's anchor pin.
    for sill_idx in 0..2 {
        let mut crater = near.clone();
        let frame = crater.planet_motion(0);
        let root = crater.launch(0).unwrap().sills[sill_idx].unwrap();
        let local = (root - frame.position).rotate_radians(-frame.angle);
        crater.world.queue_fixture_release(0, local, 2).unwrap();
        hold(&mut crater, 2, false, true);
        let pad = crater.launch(0).unwrap();
        assert!(
            pad.sills[sill_idx].is_none(),
            "cratering sill {sill_idx} must release its ground anchor"
        );
        assert!(!pad.ready && !pad.airborne);
        assert_eq!(pad.remaining, thruster::BURN_SECONDS);
    }
}

#[test]
fn pilot_excavates_exhaust_pit_with_mining_tool_until_exhaust_clears() {
    // Start on solid, unmined destructible planet rock with the two sills
    // flanking the throat and a thruster seated above unmined rock (so exhaust
    // is blocked), then stand over the open throat and mine straight down using
    // ordinary SurfaceMiningAction packets until 1.5 m of exhaust clears.
    let mut s = SurfaceSortieScenario::init_material_surface(
        42,
        1,
        engine_terrain::TerrainSurface::Interpolated,
    );
    s.claims.clear();
    s.enable_loose_terrain();
    s.pilots[0].recovery = None;
    s.world.ships[0].dead = true;
    s.world.ships[0].life = 0.;
    SurfaceSortieScenario::step(&mut s, &[], STEP);

    let frame = s.planet_motion(0);
    let up = Vec2::new(0.8, 0.6);
    let hit = s
        .world
        .physics
        .material_ground_ray(0, frame.position + up * (SURFACE_RADIUS + 2.), -up, 5.)
        .unwrap();
    let spec = SurfaceSortieState::spec();
    let pilot_pos = hit.point + up * (spec.half_height() + 0.04);
    let body = SpacelingAssembly::insert(
        &mut s.world.physics.world,
        pilot_physics_id(PlayerId::PLAYER_1),
        pilot_pos,
        rotation_for_direction(up),
        spec,
    )
    .unwrap();
    s.world.physics.world.set_velocity(
        body.body(),
        motion::point_velocity(frame, pilot_pos),
        frame.angular_velocity,
        true,
    );
    s.pilots[0].set_on_foot(body);
    s.enable_jetpacks();
    s.world.physics.material_queries_dirty = true;
    for _ in 0..30 {
        SurfaceSortieScenario::step(&mut s, &[], STEP);
    }

    // Track the surface spot in planet-local coordinates as the planet turns.
    let frame = s.planet_motion(0);
    let local_spot = (hit.point - frame.position).rotate_radians(-frame.angle);
    let local_up = up.rotate_radians(-frame.angle);

    let exhaust_is_clear = |state: &State| {
        let f = state.planet_motion(0);
        let world_up = local_up.rotate_radians(f.angle);
        let bell = f.position + local_spot.rotate_radians(f.angle) + world_up * SILL_TOP;
        let half = thruster::EXHAUST_LENGTH * 0.5;
        state.world.physics.world.current_cuboid_is_clear(
            bell - world_up * half,
            libm::atan2f(world_up.y, world_up.x),
            Vec2::new(half, thruster::NOZZLE_RADIUS),
            engine_rapier::world::CollisionGroups::ALL,
            &[pilot_physics_id(PlayerId::PLAYER_1)],
        )
    };
    assert!(
        !exhaust_is_clear(&s),
        "solid unmined planet rock must block thruster exhaust"
    );

    // Arm the mining tool, then hold E / RT aimed radially down into the rock
    // while keeping the pilot steady beside the rim so mining digs a real pit.
    let mut cleared = false;
    for tick in 0..160 {
        let f = s.planet_motion(0);
        let world_up = local_up.rotate_radians(f.angle);
        let right = Vec2::new(world_up.y, -world_up.x);
        let aim_target = f.position + local_spot.rotate_radians(f.angle) - world_up * 1.5;
        let pilot_now = s.spaceling_snapshot(0).unwrap().motion.position;
        let aim_dir = (aim_target - (pilot_now + world_up * 0.2)).normalized();
        let dx =
            (f.position + local_spot.rotate_radians(f.angle) - right * 1.1 - pilot_now).dot(right);
        let move_action = SurfaceSortieAction {
            horizontal: (dx * 1.5).clamp(-0.6, 0.6),
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1);
        let mine_action = SurfaceMiningAction {
            aim: aim_dir,
            held: tick >= 20,
            cycle: false,
        }
        .encode(PlayerId::PLAYER_1);
        SurfaceSortieScenario::step(&mut s, &[move_action, mine_action], STEP);
        if tick > 30 && !s.world.physics.material_queries_dirty && exhaust_is_clear(&s) {
            cleared = true;
            break;
        }
    }
    assert!(
        cleared,
        "mining with real SurfaceMiningAction must clear 1.5 m exhaust pit"
    );
}

#[test]
fn workshop_sawyer_cut_board_matches_launch_board_and_flies_with_same_motor() {
    // 1. Cut a real floorboard in Spacewars' powered workshop using canonical Sawyer.
    let mut shop = workshop_tests::low_mill_ready();
    let mut sawyer = shop.workshop_sawyer().unwrap();
    for _ in 0..1200 {
        let actions = shop.sawyer_actions(&mut sawyer).unwrap();
        SurfaceSortieScenario::step(&mut shop, &actions, STEP);
        if shop.workshop(0).unwrap().cuts >= 1 {
            break;
        }
    }
    let cut_board = shop.world.terrain.workshop.as_ref().unwrap().mill.planks[0];
    let cut_mass = shop.world.physics.world.body_mass(cut_board.body).unwrap();
    let cut_inertia = shop
        .world
        .physics
        .world
        .dynamic_body_inertia(cut_board.body)
        .unwrap();
    let shop_remaining = shop.workshop(0).unwrap().remaining;
    assert!(
        (cut_board.half.x - 0.25).abs() < 1e-5
            && (cut_board.half.y - PlankCut::Floor.thickness() * 0.5).abs() < 1e-5,
        "unexpected cut board half: {:?}",
        cut_board.half
    );

    // 2. Compare against the launch trial's staged nose board (same physical
    // dimensions, mass, and rotational inertia; only local X/Y axes swapped).
    let pad = SurfaceSortieScenario::init_launch_trial(42).unwrap();
    let staged = pad.world.terrain.wood[&BOARD];
    let staged_mass = pad.world.physics.world.body_mass(staged.body).unwrap();
    let staged_inertia = pad
        .world
        .physics
        .world
        .dynamic_body_inertia(staged.body)
        .unwrap();
    assert!(
        (cut_mass - staged_mass).abs() < 1e-5,
        "{cut_mass} vs {staged_mass}"
    );
    assert!(
        (cut_inertia - staged_inertia).abs() < 1e-5,
        "{cut_inertia} vs {staged_inertia}"
    );

    // 3. Transfer the exact physical board dimensions & remaining charge from
    // the workshop's cut/proved motor onto the launch cradle and fly it!
    // (The workshop motor ran a 0.5 s proof burn before sawing, leaving 0.5 s.)
    assert!((shop_remaining - 0.5).abs() < 1e-4);
    let mut launched = assembled();
    // Spend the same 0.5 s in proof before launching to match the workshop motor.
    hold_tool_until(&mut launched, 260, |p| p.restrained);
    assert!(launched.launch(0).unwrap().restrained);
    hold(&mut launched, 2, false, false);
    walk_to(&mut launched, -2.65, 160, 0.65);
    hold(&mut launched, 55, false, false);
    hold(&mut launched, 30, false, true);
    hold(&mut launched, 2, false, false);
    assert!(
        (launched.launch(0).unwrap().remaining - shop_remaining).abs() < 1e-4,
        "remaining={} vs shop_remaining={}",
        launched.launch(0).unwrap().remaining,
        shop_remaining,
    );
    hop_onto_left_sill(&mut launched, 2, 1.05, 0.15, 120, |x| x > -1.35);
    walk_to(&mut launched, -0.66, 100, 0.45);
    hold(&mut launched, 130, false, false);
    hold_tool_until(&mut launched, 260, |p| !p.restrained);
    assert!(!launched.launch(0).unwrap().restrained);
    hold(&mut launched, 2, false, false);
    walk_to(&mut launched, -2.65, 160, 0.65);
    hold(&mut launched, 55, false, false);
    for _ in 0..35 {
        hold(&mut launched, 1, false, true);
    }
    for _ in 0..160 {
        hold(&mut launched, 1, false, false);
    }
    assert!(
        launched.launch(0).unwrap().apogee > 4.0,
        "workshop-equivalent motor + board must achieve powered flight"
    );
}

/// Assemble the `spacewars-escape` pad via ordinary 60 Hz controls:
/// peg stop, hop vent, peg table, carry and press `boards_to_press` workshop
/// floorboards into the dry propellant tank, then slide and clamp the tank onto
/// the spent 0.0 s thruster.
fn escape_assembled(boards_to_press: usize) -> State {
    assert!(boards_to_press <= FEEDSTOCK.len());
    let mut s = SurfaceSortieScenario::init_escape_trial(42).unwrap();

    // 1. Peg the stop on the right sill.
    hold_tool_until(&mut s, 90, |p| p.guides[1].is_some());
    assert!(s.launch(0).unwrap().guides[1].is_some(), "stop peg");
    hold(&mut s, 2, false, false);

    // 2. Hop left over the motor/vent onto the open left sill deck and peg table.
    hop_onto_left_sill(&mut s, 0, 1.05, 0.12, 160, |x| x < -0.90);
    walk_to(&mut s, -0.825, 80, 0.25);
    hold(&mut s, 25, false, false);
    hold_tool_until(&mut s, 90, |p| p.guides[0].is_some());
    assert!(s.launch(0).unwrap().guides[0].is_some(), "table peg");
    hold(&mut s, 2, false, false);

    // 3. Carry each requested 11.25 kg board from the staging stack to the tank
    // and press it into real propellant mass with RB / J.
    for pressed in 0..boards_to_press {
        let before_count = s.launch(0).unwrap().feedstock_count;
        let before_fuel = s.launch(0).unwrap().tank.unwrap().fuel;

        // Walk left up to the feedstock stack (centered at -1.72, right edge -1.47).
        walk_to(&mut s, -1.24, 90, 0.30);
        // Ensure pilot faces left (-X) toward the board stack.
        step(
            &mut s,
            SurfaceSortieAction {
                horizontal: -0.25,
                ..Default::default()
            },
            false,
            false,
        );
        hold(&mut s, 10, false, false);
        toggle_grip(&mut s);
        let held = match s.hand(0) {
            Some(SurfaceHand::Holding { object, .. }) => object,
            other => panic!("expected holding feedstock board #{pressed}, got {other:?}"),
        };
        assert!(
            FEEDSTOCK.iter().any(|id| id.value() == held),
            "expected feedstock id, held {held}"
        );

        // Drag the board into the press zone without bumping the tank, pause
        // briefly so it drops flat on the sill, then release it.
        walk_to(&mut s, -0.84, 130, 0.28);
        hold(&mut s, 15, false, false);
        toggle_grip(&mut s);
        assert!(
            s.hand(0)
                .is_none_or(|h| !matches!(h, SurfaceHand::Holding { .. })),
            "expected board released"
        );

        // Stand cleanly on bare sill clear of both the dropped board and the
        // tank, turn to face +X toward the tank without bumping it, and press.
        walk_to(&mut s, -0.84, 30, 0.20);
        step(
            &mut s,
            SurfaceSortieAction {
                horizontal: 0.05,
                ..Default::default()
            },
            false,
            false,
        );
        hold(&mut s, 60, false, false);

        let mut saw_pressing = false;
        let mut max_progress = 0.0_f32;
        for _ in 0..160 {
            hold(&mut s, 1, true, false);
            let pad = s.launch(0).unwrap();
            if pad.pressing_fuel {
                saw_pressing = true;
                max_progress = max_progress.max(pad.progress);
            }
            if pad.feedstock_count < before_count {
                break;
            }
        }
        assert!(
            saw_pressing,
            "expected pressing_fuel telemetry on board #{pressed} (pilot_x={:.3}, facing={}, tank={:?}, board_pos={:?})",
            pilot_x(&s),
            s.pilots[0].facing,
            s.launch(0).unwrap().tank.map(|t| t.position),
            s.world
                .physics
                .world
                .motion(physics::primary_body(PhysicsId::new(held)))
                .map(|m| m.position),
        );
        let pad = s.launch(0).unwrap();
        assert_eq!(
            pad.feedstock_count,
            before_count - 1,
            "board #{pressed} did not finish pressing (max_progress={max_progress:.3}, progress={:.3}, hand={:?}, pilot_x={:.3})",
            pad.progress,
            pad.hand,
            pilot_x(&s),
        );
        assert!(
            !s.world.terrain.wood.contains_key(&PhysicsId::new(held)),
            "consumed board must be removed from wood registry"
        );
        let vessel = pad.tank.unwrap();
        assert!(
            (vessel.fuel - (before_fuel + 0.01125)).abs() < 1e-5,
            "expected exact +11.25 kg fuel gain, got {:.5} -> {:.5}",
            before_fuel,
            vessel.fuel
        );
        let live_mass = s
            .world
            .physics
            .world
            .body_mass(physics::primary_body(TANK))
            .unwrap();
        assert!(
            (live_mass - vessel.mass).abs() < 1e-6,
            "live Rapier mass {live_mass} must match vessel.mass {}",
            vessel.mass
        );
        hold(&mut s, 4, false, false);
    }

    // 4. Grip the propellant tank, slide it flush against the stop, release,
    // settle, and clamp it onto the upright spent thruster nose.
    walk_to(&mut s, -0.825, 90, 0.25);
    for _ in 0..6 {
        step(
            &mut s,
            SurfaceSortieAction {
                horizontal: 0.15,
                ..Default::default()
            },
            false,
            false,
        );
    }
    hold(&mut s, 20, false, false);
    toggle_grip(&mut s);
    assert!(
        matches!(s.hand(0), Some(SurfaceHand::Holding { object, .. }) if object == TANK.value()),
        "expected holding propellant tank, got {:?}",
        s.hand(0)
    );
    walk_to(&mut s, -0.635, 110, 0.22);
    toggle_grip(&mut s);
    assert!(
        s.hand(0)
            .is_none_or(|h| !matches!(h, SurfaceHand::Holding { .. }))
    );
    hold(&mut s, 145, false, false);
    hold_tool_until(&mut s, 120, |p| p.mounted);
    assert!(s.launch(0).unwrap().mounted, "propellant tank clamped");
    hold(&mut s, 20, false, false);
    s
}

#[test]
fn escape_trial_starts_dry_and_spent_and_stays_isolated_from_launch_trial() {
    let esc = SurfaceSortieScenario::init_escape_trial(42).unwrap();
    assert!(esc.is_escape_trial() && esc.is_launch_trial());
    let pad = esc.launch(0).unwrap();
    let vessel = pad.tank.expect("escape trial exposes propellant tank");
    assert_eq!(vessel.fuel, 0.0);
    assert!((vessel.mass - tank::DRY_MASS).abs() < 1e-6);
    assert_eq!(pad.remaining, 0.0, "salvaged workshop motor starts spent");
    assert_eq!(pad.feedstock_count, 2);
    assert!(!pad.ready && !pad.airborne && !pad.escaped);
    assert!(pad.exhaust_clear);
    for id in FEEDSTOCK {
        let piece = esc.world.terrain.wood[&id];
        let mass = esc.world.physics.world.body_mass(piece.body).unwrap();
        assert!((mass - 0.01125).abs() < 1e-6, "feedstock mass {mass}");
    }

    // Standard launch trial remains untouched with no tank or feedstock.
    let launch = SurfaceSortieScenario::init_launch_trial(42).unwrap();
    assert!(!launch.is_escape_trial() && launch.is_launch_trial());
    let lpad = launch.launch(0).unwrap();
    assert!(lpad.tank.is_none());
    assert_eq!(lpad.feedstock_count, 0);
    assert_eq!(lpad.remaining, thruster::BURN_SECONDS);
}

fn retreat_clear(s: &mut State) {
    // Hop cleanly over any unused feedstock boards on the left sill onto the
    // left rock bank at least 2.0 m clear of the motor, then settle.
    hop_onto_left_sill(s, 3, 2.65, 0.18, 180, |x| x < -2.35);
    walk_to(s, -2.65, 80, 0.45);
    hold(s, 45, false, false);
}

#[test]
fn dry_tank_cannot_ignite_half_tank_arcs_suborbital_and_full_tank_escapes_planet() {
    // Regime 0: Dry tank + spent 0.0 s motor clamped on pad -> refuses ignition.
    let mut dry = escape_assembled(0);
    retreat_clear(&mut dry);
    let dry_pad = dry.launch(0).unwrap();
    assert!(dry_pad.mounted && !dry_pad.ready && dry_pad.remaining == 0.0);
    hold(&mut dry, 15, false, true);
    assert!(!dry.launch(0).unwrap().airborne);

    // Regime 1: 1 board pressed (11.25 kg fuel, 1.5 s burn, 61.25 -> 50.0 kg)
    // -> climbs high suborbital arc, stays gravitationally bound, falls back.
    let mut half = escape_assembled(1);
    retreat_clear(&mut half);
    assert!(
        half.launch(0).unwrap().ready,
        "1-board pad ready (pilot_x={:.2}, pad={:?})",
        pilot_x(&half),
        half.launch(0).unwrap()
    );
    let half_start_mass = half
        .world
        .physics
        .world
        .body_mass(physics::primary_body(TANK))
        .unwrap();
    assert!((half_start_mass - (tank::DRY_MASS + 0.01125)).abs() < 1e-5);
    for _ in 0..95 {
        hold(&mut half, 1, false, true);
    }
    let half_burnout = half.launch(0).unwrap();
    assert!(half_burnout.airborne);
    assert!(!half_burnout.burning);
    assert_eq!(half_burnout.tank.unwrap().fuel, 0.0);
    let half_end_mass = half
        .world
        .physics
        .world
        .body_mass(physics::primary_body(TANK))
        .unwrap();
    assert!(
        (half_end_mass - tank::DRY_MASS).abs() < 1e-6,
        "expected dry tank mass after burnout, got {half_end_mass}"
    );
    assert!(
        !half_burnout.escaped && half_burnout.specific_energy < 0.0,
        "1-board flight must remain suborbital: v={:.2}, v_esc={:.2}, E={:.1}",
        half_burnout.speed,
        half_burnout.escape_speed,
        half_burnout.specific_energy
    );
    let mut half_apogee_seen = false;
    let mut half_falling = false;
    for _ in 0..480 {
        let before = half.launch(0).unwrap().height;
        hold(&mut half, 1, false, false);
        let pad = half.launch(0).unwrap();
        if pad.height < before && !half_apogee_seen {
            half_apogee_seen = true;
        }
        if half_apogee_seen && pad.height < pad.apogee - 2.0 {
            half_falling = true;
            break;
        }
    }
    let half_end = half.launch(0).unwrap();
    assert!(
        half_apogee_seen && half_falling,
        "1-board suborbital flight must coast over apogee and fall back (apogee={:.2} m, h={:.2} m)",
        half_end.apogee,
        half_end.height
    );
    assert!(
        half_end.apogee > 45.0 && half_end.apogee < 130.0,
        "unexpected 1-board suborbital apogee: {:.2} m",
        half_end.apogee
    );

    // Regime 2: 2 boards pressed (22.5 kg full tank, 3.0 s burn, 72.5 -> 50.0 kg)
    // -> live Tsiolkovsky mass drop achieves positive specific orbital energy
    // (planetary escape!) on the rotating 60 m Spacewars planet.
    let mut full = escape_assembled(2);
    retreat_clear(&mut full);
    let ready_pad = full.launch(0).unwrap();
    assert!(ready_pad.ready, "2-board full tank pad ready");
    assert!((ready_pad.remaining - 3.0).abs() < 1e-4);
    assert!((ready_pad.tank.unwrap().mass - (tank::DRY_MASS + tank::CAPACITY)).abs() < 1e-5);

    let mut saw_midburn_mass_drop = false;
    let mut saw_flame = false;
    for tick in 0..190 {
        hold(&mut full, 1, false, true);
        let pad = full.launch(0).unwrap();
        if tick == 90 {
            let mid_mass = full
                .world
                .physics
                .world
                .body_mass(physics::primary_body(TANK))
                .unwrap();
            assert!(
                mid_mass > tank::DRY_MASS + 0.005
                    && mid_mass < tank::DRY_MASS + tank::CAPACITY - 0.005,
                "expected mid-burn tank mass drop, got {mid_mass}"
            );
            saw_midburn_mass_drop = true;
        }
        if tick == 10 {
            let frame = SurfaceSortieScenario::render_frame(&full);
            let axis = Vec2::from_radians(pad.angle);
            let tip = pad.motor - axis * (thruster::HALF.x + thruster::EXHAUST_LENGTH);
            saw_flame = frame.layers.iter().flat_map(|l| &l.primitives).any(|p| matches!(
                p,
                RenderPrimitive::Polygon(poly)
                    if poly.points.iter().any(|pt| Vec2::new(pt.x, pt.y).distance_to(tip) < 0.05)
            ));
        }
        if !pad.burning && pad.airborne {
            break;
        }
    }
    assert!(saw_midburn_mass_drop && saw_flame);
    let burnout = full.launch(0).unwrap();
    assert!(burnout.airborne && !burnout.burning);
    assert_eq!(burnout.tank.unwrap().fuel, 0.0);
    let dry_mass = full
        .world
        .physics
        .world
        .body_mass(physics::primary_body(TANK))
        .unwrap();
    assert!((dry_mass - tank::DRY_MASS).abs() < 1e-6);
    assert!(
        burnout.escaped && burnout.specific_energy > 0.0 && burnout.speed > burnout.escape_speed,
        "2-board full burn must achieve planetary escape: h={:.2} m, v={:.2} m/s, v_esc={:.2} m/s, E={:.1}",
        burnout.height,
        burnout.speed,
        burnout.escape_speed,
        burnout.specific_energy
    );

    // Coast for 3.0 s post-burnout: craft must keep climbing monotonically with
    // conserved positive specific orbital energy (true hyperbolic escape).
    let mut prev_h = burnout.height;
    for _ in 0..180 {
        hold(&mut full, 1, false, false);
        let pad = full.launch(0).unwrap();
        assert!(
            pad.height > prev_h,
            "escaping craft must keep climbing: {:.2} -> {:.2}",
            prev_h,
            pad.height
        );
        assert!(
            pad.escaped && pad.specific_energy > 0.0,
            "specific orbital energy must remain positive during coast: E={:.1}",
            pad.specific_energy
        );
        prev_h = pad.height;
    }
    let coast_end = full.launch(0).unwrap();
    assert!(
        coast_end.height > burnout.height + 100.0,
        "expected >100 m coast climb in 3 s, went {:.1} -> {:.1} m",
        burnout.height,
        coast_end.height
    );
}

#[test]
fn escape_safety_cratering_blocked_exhaust_and_lost_clamp_save_tank_propellant() {
    let mut ready = escape_assembled(1);
    retreat_clear(&mut ready);
    assert!(ready.launch(0).unwrap().ready);
    let initial_fuel = ready.launch(0).unwrap().tank.unwrap().fuel;

    // 1. Crater a sill -> disarms ignition without spending pressed fuel.
    let mut cratered = ready.clone();
    let frame = cratered.planet_motion(0);
    let root = cratered.launch(0).unwrap().sills[0].unwrap();
    let local = (root - frame.position).rotate_radians(-frame.angle);
    cratered.world.queue_fixture_release(0, local, 2).unwrap();
    hold(&mut cratered, 4, false, true);
    let cpad = cratered.launch(0).unwrap();
    assert!(!cpad.ready && !cpad.airborne);
    assert_eq!(cpad.tank.unwrap().fuel, initial_fuel);

    // 2. Break the nose clamp mid-burn -> immediately shuts valve and saves remaining fuel.
    let mut severed = ready.clone();
    for _ in 0..20 {
        hold(&mut severed, 1, false, true);
    }
    let before_break = severed.launch(0).unwrap();
    assert!(before_break.airborne && before_break.burning);
    let remaining_at_break = before_break.tank.unwrap().fuel;
    assert!(remaining_at_break > 0.0 && remaining_at_break < initial_fuel);
    let clamp = severed.world.terrain.launch.as_ref().unwrap().cradle.clamp;
    assert!(severed.world.physics.world.remove_connection(clamp));
    for _ in 0..20 {
        hold(&mut severed, 1, false, true);
    }
    let after_break = severed.launch(0).unwrap();
    assert!(!after_break.burning);
    assert_eq!(
        after_break.tank.unwrap().fuel,
        remaining_at_break,
        "breaking clamp mid-flight must save remaining tank fuel"
    );
}

#[test]
fn canonical_launcher_assembles_and_launches_spacewars_launch_unassisted() {
    // 1. From scratch on the sealed-motor `spacewars-launch` pad, canonical
    // `Launcher` skips refueling stages, pegs both guides, clamps the nose
    // board, retreats clear, and ignites through ordinary 60 Hz controls.
    let mut s = SurfaceSortieScenario::init_launch_trial(42).unwrap();
    let mut launcher = s.launch_controller().unwrap();
    for _ in 0..2000 {
        let actions = s.launcher_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut s, &actions, STEP);
        assert!(
            !matches!(
                launcher.stage(),
                LaunchStage::FetchFuel | LaunchStage::CarryFuel | LaunchStage::PressFuel
            ),
            "sealed-motor spacewars-launch must skip refueling stages"
        );
        if launcher.stage() == LaunchStage::Launched {
            break;
        }
    }
    assert_eq!(
        launcher.stage(),
        LaunchStage::Launched,
        "canonical Launcher stalled on spacewars-launch at {:?}",
        launcher.stage()
    );
    let from_scratch = s.launch(0).unwrap();
    assert!(
        from_scratch.guides.iter().all(Option::is_some)
            && from_scratch.mounted
            && from_scratch.airborne
            && from_scratch.remaining < thruster::BURN_SECONDS,
        "expected unassisted assembly and liftoff on spacewars-launch: {from_scratch:?}"
    );

    // 2. Handing off an assembled `spacewars-launch` pad to `Launcher::resume`
    // retreats clear, fires the full 1.0 s ungimbaled burn, and coasts to ~29 m.
    let mut handoff = assembled();
    let mut resumed = handoff.launch_controller().unwrap();
    assert_eq!(resumed.stage(), LaunchStage::Retreat);
    for _ in 0..600 {
        let actions = handoff.launcher_actions(&mut resumed).unwrap();
        SurfaceSortieScenario::step(&mut handoff, &actions, STEP);
        if resumed.stage() == LaunchStage::Launched {
            break;
        }
    }
    assert_eq!(resumed.stage(), LaunchStage::Launched);
    for _ in 0..240 {
        hold(&mut handoff, 1, false, false);
    }
    let pad = handoff.launch(0).unwrap();
    assert!(
        pad.airborne && pad.remaining == 0.0,
        "expected full resumed launch burn: {pad:?}"
    );
    assert!(
        pad.apogee > 20.0 && pad.apogee < 40.0,
        "unexpected resumed spacewars-launch apogee: {:.2} m",
        pad.apogee
    );
}

#[test]
fn canonical_launcher_refuels_and_escapes_planet_unassisted() {
    let mut s = SurfaceSortieScenario::init_escape_trial(42).unwrap();
    let mut launcher = s.launch_controller().unwrap();
    let mut saw_press = false;
    let mut saw_ignite = false;
    for _ in 0..2600 {
        let actions = s.launcher_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut s, &actions, STEP);
        if launcher.stage() == LaunchStage::PressFuel {
            saw_press = true;
        }
        if launcher.stage() == LaunchStage::Ignite {
            saw_ignite = true;
        }
        if launcher.stage() == LaunchStage::Launched {
            break;
        }
    }
    assert!(saw_press && saw_ignite);
    assert_eq!(
        launcher.stage(),
        LaunchStage::Launched,
        "canonical Launcher stalled on spacewars-escape at {:?}",
        launcher.stage()
    );
    let burnout = s.launch(0).unwrap();
    assert!(burnout.airborne && !burnout.burning);
    assert_eq!(burnout.feedstock_count, 0, "both boards pressed into fuel");
    assert_eq!(burnout.tank.unwrap().fuel, 0.0, "full 3.0 s burn spent");
    let dry_mass = s
        .world
        .physics
        .world
        .body_mass(physics::primary_body(TANK))
        .unwrap();
    assert!((dry_mass - tank::DRY_MASS).abs() < 1e-6);
    assert!(
        burnout.escaped && burnout.specific_energy > 0.0 && burnout.speed > burnout.escape_speed,
        "autonomous escape failed: h={:.2} m, v={:.2} m/s, v_esc={:.2} m/s, E={:.1}",
        burnout.height,
        burnout.speed,
        burnout.escape_speed,
        burnout.specific_energy
    );
    // Coast 3.0 s post-burnout and verify continuous hyperbolic departure.
    let mut prev_h = burnout.height;
    for _ in 0..180 {
        hold(&mut s, 1, false, false);
        let pad = s.launch(0).unwrap();
        assert!(pad.height > prev_h);
        assert!(pad.escaped && pad.specific_energy > 0.0);
        prev_h = pad.height;
    }
    assert!(s.launch(0).unwrap().height > burnout.height + 100.0);
}

#[test]
fn canonical_launcher_resumes_mid_assembly_and_halts_on_cratered_pad() {
    // 1. Hand off mid-assembly after 1 board is already pressed and clamped.
    let mut half = escape_assembled(1);
    let mut launcher = half.launch_controller().unwrap();
    assert_eq!(launcher.stage(), LaunchStage::Retreat);
    for _ in 0..900 {
        let actions = half.launcher_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut half, &actions, STEP);
        if launcher.stage() == LaunchStage::Launched {
            break;
        }
    }
    assert_eq!(launcher.stage(), LaunchStage::Launched);
    for _ in 0..320 {
        hold(&mut half, 1, false, false);
    }
    let half_pad = half.launch(0).unwrap();
    assert!(
        half_pad.airborne && !half_pad.escaped && half_pad.apogee > 45.0,
        "resumed 1-board launch should reach suborbital apogee, got {half_pad:?}"
    );

    // 2. Crater a sill on a ready pad: Launcher must halt cleanly without
    // spending any pressed propellant.
    let mut cratered = escape_assembled(1);
    retreat_clear(&mut cratered);
    let fuel_before = cratered.launch(0).unwrap().tank.unwrap().fuel;
    let frame = cratered.planet_motion(0);
    let root = cratered.launch(0).unwrap().sills[0].unwrap();
    let local = (root - frame.position).rotate_radians(-frame.angle);
    cratered.world.queue_fixture_release(0, local, 2).unwrap();
    hold(&mut cratered, 3, false, false);
    let mut halted = cratered.launch_controller().unwrap();
    for _ in 0..240 {
        let actions = cratered.launcher_actions(&mut halted).unwrap();
        SurfaceSortieScenario::step(&mut cratered, &actions, STEP);
        if halted.stage() == LaunchStage::Stopped {
            break;
        }
    }
    assert_eq!(halted.stage(), LaunchStage::Stopped);
    let cpad = cratered.launch(0).unwrap();
    assert!(!cpad.airborne);
    assert_eq!(cpad.tank.unwrap().fuel, fuel_before);
}

#[test]
fn sawyer_milled_boards_match_escape_feedstock_for_autonomous_escape() {
    // 1. Canonical Sawyer mills two real floorboards from raw timber in Spacewars'
    // powered workshop without any manual input.
    let mut shop = workshop_tests::low_mill_ready();
    let mut sawyer = shop.workshop_sawyer().unwrap();
    for _ in 0..2400 {
        let actions = shop.sawyer_actions(&mut sawyer).unwrap();
        SurfaceSortieScenario::step(&mut shop, &actions, STEP);
        if shop.workshop(0).unwrap().cuts >= 2 {
            break;
        }
    }
    let mill = &shop.world.terrain.workshop.as_ref().unwrap().mill;
    assert!(mill.planks.len() >= 2, "expected at least 2 Sawyer cuts");

    // 2. Verify both real Sawyer cuts match the two staged feedstock boards in
    // spacewars-escape in exact dimensions, mass (11.25 kg each), and inertia.
    let mut esc = SurfaceSortieScenario::init_escape_trial(42).unwrap();
    for i in 0..2 {
        let cut = mill.planks[i];
        let cut_mass = shop.world.physics.world.body_mass(cut.body).unwrap();
        let cut_inertia = shop
            .world
            .physics
            .world
            .dynamic_body_inertia(cut.body)
            .unwrap();
        let staged = esc.world.terrain.wood[&FEEDSTOCK[i]];
        let staged_mass = esc.world.physics.world.body_mass(staged.body).unwrap();
        let staged_inertia = esc
            .world
            .physics
            .world
            .dynamic_body_inertia(staged.body)
            .unwrap();
        assert!((cut.half.x - staged.half.y).abs() < 1e-5);
        assert!((cut.half.y - staged.half.x).abs() < 1e-5);
        assert!((cut_mass - staged_mass).abs() < 1e-5);
        assert!((cut_inertia - staged_inertia).abs() < 1e-5);
    }

    // 3. Canonical Launcher presses both Sawyer-equivalent boards into propellant
    // and launches to hyperbolic planetary escape unassisted.
    let mut launcher = esc.launch_controller().unwrap();
    for _ in 0..2600 {
        let actions = esc.launcher_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut esc, &actions, STEP);
        if launcher.stage() == LaunchStage::Launched {
            break;
        }
    }
    assert_eq!(launcher.stage(), LaunchStage::Launched);
    let pad = esc.launch(0).unwrap();
    assert!(
        pad.escaped && pad.specific_energy > 0.0 && pad.feedstock_count == 0,
        "expected autonomous escape after Sawyer-equivalent feedstock: {pad:?}"
    );
}
