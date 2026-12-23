use super::*;
use engine_rapier::{
    navigation::NavigationGoal,
    spaceling::{jetpack::Carry, shelter::build::BuildStage},
    world::{ColliderId, ColliderRole},
};
use engine_terrain::{Brush, CellCoord, EditMode, TerrainEdit};

fn press(state: &mut SurfaceSortieState, input: SurfaceSortieAction, held: bool, ticks: usize) {
    let actions = input.with_fastening(PlayerId::PLAYER_1, held);
    for _ in 0..ticks {
        SurfaceSortieScenario::step(state, &actions, STEP);
    }
}

fn local(s: &SurfaceSortieState, p: Vec2) -> Vec2 {
    let frame = s.planet_motion(0);
    (p - frame.position).rotate_radians(-frame.angle)
}

fn timber(s: &SurfaceSortieState, id: u64) -> Vec2 {
    let wood = s.world.terrain.wood[&PhysicsId::new(id)];
    local(s, s.world.physics.world.motion(wood.body).unwrap().position)
}

fn excavate(s: &mut SurfaceSortieState, center: CellCoord, radius: u32) {
    s.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Circle { center, radius },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
}

#[test]
fn a_fresh_press_pulls_the_unloaded_peg_and_returns_the_same_timber() {
    let mut s = SurfaceSortieScenario::init_field_build_trial(42).unwrap();
    let input = SurfaceSortieAction::default();
    let base = site(&s.world).unwrap().base;
    let boots = s.spaceling_snapshot(0).unwrap().support.unwrap();
    assert_ne!(boots.collider, base.support);
    let mass = s.world.physics.world.body_mass(base.timber.body).unwrap();
    press(&mut s, input, true, 30);
    let work = s.observation(0).field_build.unwrap();
    assert_eq!(work.progress, 0.5);
    assert!(work.hand.is_some());
    assert_eq!(s.player_hud(0).prompt.unwrap().progress, Some(0.5));
    assert_eq!(s.pilot_observation(0, None).field_build, Some(work));
    press(&mut s, input, true, 29);
    assert!(!base.anchored(&s.world.physics.world));
    press(&mut s, input, true, 1);
    assert!(base.anchored(&s.world.physics.world));
    // Interrupting the tool without releasing it must not start a pull.
    press(
        &mut s,
        SurfaceSortieAction {
            interact_held: true,
            ..input
        },
        true,
        1,
    );
    press(&mut s, input, true, 90);
    let root = s.field_build(0).unwrap().pins[0].unwrap();
    let frame = SurfaceSortieScenario::render_frame(&s);
    assert!(
        frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .any(|p| { matches!(p, RenderPrimitive::Circle(c) if c.center == render_point(root)) })
    );
    press(&mut s, input, false, 1);
    press(&mut s, input, true, 59);
    assert!(s.field_build(0).unwrap().withdrawing && base.anchored(&s.world.physics.world));
    press(&mut s, input, true, 90);
    assert_eq!(s.field_build(0).unwrap().pins, [None; 3]);
    let world = &s.world.physics.world;
    assert!(world.connection(base.foot).is_none());
    assert_eq!(world.body_mass(base.timber.body), Some(mass));
    assert!(matches!(
        s.hand(0),
        Some(SurfaceHand::Reachable { object: BASE, .. })
    ));
}

#[test]
fn a_broken_peg_loses_its_marker_but_keeps_its_failure_record() {
    let mut s = SurfaceSortieScenario::init_field_build_trial(42).unwrap();
    let base = site(&s.world).unwrap().base;
    let idle = SurfaceSortieAction::default();
    press(&mut s, idle, true, 60);
    assert!(base.anchored(&s.world.physics.world));
    let up = s.spaceling_snapshot(0).unwrap().up;
    assert!(
        s.world
            .physics
            .world
            .apply_impulse(base.timber.body, up * 5., true)
    );
    press(&mut s, idle, false, 1);
    let world = &s.world.physics.world;
    assert!(!world.contains_joint(base.foot));
    assert!(world.connection(base.foot).unwrap().failure.is_some());
    let work = s.field_build(0).unwrap();
    assert!(work.pins[0].is_none() && work.broken);
    assert_eq!(s.player_hud(0).prompt.unwrap().title, "Broken pin");
}

#[test]
fn controls_and_dirty_queries_interrupt_the_press() {
    let mut s = SurfaceSortieScenario::init_field_build_trial(42).unwrap();
    let idle = SurfaceSortieAction::default();
    press(&mut s, idle, true, 29);
    for input in [
        SurfaceSortieAction {
            interact_held: true,
            ..idle
        },
        SurfaceSortieAction {
            brake_held: true,
            ..idle
        },
        SurfaceSortieAction {
            primary_held: true,
            ..idle
        },
        SurfaceSortieAction {
            horizontal: 1.,
            ..idle
        },
    ] {
        let mut interrupted = s.clone();
        press(&mut interrupted, input, true, 1);
        assert_eq!(interrupted.field_build(0).unwrap().progress, 0.);
        if input.brake_held {
            assert!(matches!(
                interrupted.hand(0),
                Some(SurfaceHand::Holding { object: BASE, .. })
            ));
        }
    }
    // The edit commits before the last tick of work. A fresh set of
    // contacts must earn the whole second again.
    press(&mut s, idle, false, 1);
    press(&mut s, idle, true, 59);
    assert!(s.field_build(0).unwrap().progress > 0.98);
    excavate(&mut s, CellCoord::new(60, 60), 1);
    press(&mut s, idle, true, 1);
    let tool = s.field_build(0).unwrap();
    assert_eq!(tool.progress, 0.);
    assert!(tool.pins[0].is_none());
    press(&mut s, idle, true, 59);
    assert!(s.field_build(0).unwrap().pins[0].is_none());

    let mut hatch = SurfaceSortieScenario::init_grip_trial(42).unwrap();
    press(&mut hatch, idle, true, 90);
    assert!(hatch.field_build(0).is_none());
    assert_eq!(hatch.world.physics.world.joint_count(), 0);
    let payload = SurfaceSortieScenario::observe(&hatch).payload;
    assert!(!String::from_utf8(payload).unwrap().contains("field_build"));
}

#[test]
fn carry_the_base_and_peg_it_where_it_lands() {
    let mut s = SurfaceSortieScenario::init_field_build_trial(42).unwrap();
    let start = timber(&s, BASE);
    let idle = SurfaceSortieAction::default();
    let grip = SurfaceSortieAction {
        brake_held: true,
        ..idle
    };
    let p = s.spaceling_snapshot(0).unwrap();
    let landing = local(&s, p.motion.position - Vec2::new(p.up.y, -p.up.x) * 0.8);
    let mut carry = Carry::default();
    press(&mut s, grip, false, 1);
    let mut peak = 0.0f32;
    let mut landed = false;
    for _ in 0..260 {
        assert!(matches!(
            s.hand(0),
            Some(SurfaceHand::Holding { object: BASE, .. })
        ));
        let p = s.spaceling_snapshot(0).unwrap();
        let frame = s.planet_motion(0);
        // Clear the ground first, then descend to the rotating destination.
        let mut point = frame.position + landing.rotate_radians(frame.angle);
        if peak < 0.55 {
            point += p.up;
        }
        let goal = NavigationGoal::target(0, point, motion::point_velocity(frame, point));
        let pack = s.pilots[0].body().unwrap().jetpack().unwrap();
        peak = peak.max(timber(&s, BASE).length() - start.length());
        if peak > 0.55
            && p.grounded()
            && p.motion.position.distance_to(point) < 0.10
            && p.relative_speed.abs() < 0.12
        {
            landed = true;
            break;
        }
        let a = carry.control(&p, pack, goal, STEP.as_secs_f32());
        press(
            &mut s,
            SurfaceSortieAction {
                horizontal: a.walk,
                primary_held: a.jump_held,
                ..idle
            },
            false,
            1,
        );
    }
    assert!(landed && peak > 0.75);
    press(&mut s, grip, false, 1);
    press(&mut s, idle, false, 60);
    let resting = timber(&s, BASE);
    assert!(resting.distance_to(start) > 0.5);
    press(&mut s, idle, true, 160);
    let base = site(&s.world).unwrap().base;
    assert!(base.anchored(&s.world.physics.world));
    assert!(timber(&s, BASE).distance_to(resting) < 0.04);
}

#[test]
fn build_enter_and_load_the_shelter_then_crater_its_footing() {
    let mut s = SurfaceSortieScenario::init_field_build_trial(42).unwrap();
    let mut builder = ShelterBuilder::default();
    let mut carried = [false; 2];
    for _ in 0..1800 {
        let actions = s.field_build_actions(&mut builder).unwrap();
        SurfaceSortieScenario::step(&mut s, &actions, STEP);
        if let Some(SurfaceHand::Holding { object, .. }) = s.hand(0) {
            for (i, id) in [BLOCK, ROOF].into_iter().enumerate() {
                carried[i] |=
                    object == id && timber(&s, id).length() - timber(&s, BASE).length() > 0.75;
            }
        }
        if matches!(builder.stage(), BuildStage::Inside | BuildStage::Stopped) {
            break;
        }
    }
    assert_eq!(builder.stage(), BuildStage::Inside);
    assert_eq!(carried, [true; 2]);
    let shelter = site(&s.world).unwrap();
    assert!(shelter.intact(&s.world.physics.world));
    let root = s.field_build(0).unwrap().pins[0].unwrap();
    let hole = local(&s, root);
    let base = timber(&s, BASE);
    let ground = &s.world.terrain.planets[&0];
    let cell = ground
        .geometry
        .contact_cell(&ground.field, hole, hole.normalized())
        .unwrap();
    // Remove material in the same chunk, away from the pin.
    excavate(&mut s, CellCoord::new(cell.x - 4, cell.y + 2), 1);
    SurfaceSortieScenario::step(&mut s, &[], STEP);
    assert!(shelter.intact(&s.world.physics.world));

    let hit = impact::SurfaceImpactAction {
        held: true,
        ..Default::default()
    }
    .encode(PlayerId::PLAYER_1);
    SurfaceSortieScenario::step(&mut s, &[hit], STEP);
    let load = ColliderId::new(PhysicsId::new(OFFCUT), ColliderRole::PRIMARY, 0);
    let mut struck = false;
    for _ in 0..1200 {
        SurfaceSortieScenario::step(&mut s, &[], STEP);
        let world = &s.world.physics.world;
        struck |= world.surface_contacts(load).any(|c| {
            c.collider.entity == shelter.roof.middle.body.entity
                && c.impulses_enabled
                && c.separation < 0.01
        });
        assert!(shelter.intact(world));
    }
    assert!(struck);
    assert_eq!(s.spaceling_snapshot(0).unwrap().knockdowns, 0);
    let turned = s.field_build(0).unwrap().pins[0].unwrap();
    assert!(root.distance_to(turned) > 15.);
    assert!(local(&s, turned).distance_to(hole) < 0.001);
    assert!(timber(&s, BASE).distance_to(base) < 0.05);

    // A blast release and a mining edit must both cut only the ground
    // connection, even though the planet and its body ID survive.
    let mut blast = s.clone();
    blast.world.queue_fixture_release(0, hole, 2).unwrap();
    excavate(&mut s, cell, 2);
    for trial in [&mut blast, &mut s] {
        SurfaceSortieScenario::step(trial, &[], STEP);
        let world = &trial.world.physics.world;
        assert!(world.connection(shelter.base.foot).is_none());
        assert!(shelter.standing_roof(world));
        assert!(trial.field_build(0).unwrap().pins[0].is_none());
    }
    press(&mut s, SurfaceSortieAction::default(), false, 30);
    assert!(base.length() - timber(&s, BASE).length() > 0.5);
}
