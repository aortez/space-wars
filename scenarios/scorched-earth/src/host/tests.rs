use super::*;
use engine_material::{SOFT_TISSUE, Section, WOOD};
use engine_rapier::world::loading::charges::{ContactSurface, Depth};
use engine_rapier::world::loading::{CaptureConfig, ContactSource, RegionId, RegionToken};
use engine_rapier::world::physics_activity;
use engine_rapier::world::weapon::{Reachable, Recipient};
use std::collections::BTreeMap;

fn world() -> PhysicsWorld {
    PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::new(0.0, -GRAVITY),
        solver_iterations: 8,
        internal_stabilization_iterations: 2,
        max_ccd_substeps: 4,
        ..Default::default()
    })
}

fn config(shape: GrainShape) -> ScorchedConfig {
    ScorchedConfig {
        grass: grass::Preset::Bare,
        demo: true,
        shape,
        cpu_policy: [CpuPolicy::Reactive; 2],
        ..Default::default()
    }
    .with_destruction(BankStrength::Weak)
}

fn step(duel: &mut HostedDuel, world: &mut PhysicsWorld) {
    let before = physics_activity().steps;
    let drives = duel.prepare_step(world).unwrap();
    assert_eq!(physics_activity().steps, before);
    world.step_with_surface_drives(DT, &drives);
    duel.finish_step(world).unwrap();
    assert_eq!(physics_activity().steps, before + 1);
}

#[test]
fn wider_hills_reserve_their_chunks_and_support_custom_landings() {
    let mut world = world();
    let config = config(GrainShape::Round);
    let mut place = Placement::new(20_000..60_000, Budget::required(config));
    place.terrain_width = 385;
    place.spawn_x = [-80.0, 80.0];
    assert!(matches!(
        HostedDuel::attach(&mut world, config, 42, place.clone()),
        Err(HostError::Capacity)
    ));
    assert_eq!(world.entity_ids().count(), 0);
    place.available = Budget::for_terrain(config.max_grains, place.terrain_width);
    let mut duel = HostedDuel::attach(&mut world, config, 42, place).unwrap();
    assert_eq!(
        duel.tanks(&world).map(|tank| tank.motion.position.x),
        [-80.0, 80.0]
    );
    // Held fire leaves the CPUs driving in, so hold it only long enough to
    // see both move and keep the shots long.
    duel.set_firing(false);
    for _ in 0..120 {
        step(&mut duel, &mut world);
    }
    assert!(
        duel.duel
            .driving_diagnostics()
            .iter()
            .all(|drive| drive.powered_ticks > 0),
        "both tanks must drive from the wider landing positions"
    );
    duel.set_firing(true);
    for _ in 0..1200 {
        step(&mut duel, &mut world);
    }
    assert!(duel.duel.shots > 0);
    assert!(
        duel.duel
            .tanks
            .iter()
            .any(|tank| tank.speed > cannon::MAX_POWER),
        "wider duels retain enough firing range"
    );
    assert!(duel.material_balance(&world).is_ok());
    duel.retire(&mut world);
    assert_eq!(world.entity_ids().count(), 0);
}

fn obstacle(world: &mut PhysicsWorld, id: u64, point: Vec2, half: Vec2, dynamic: bool) -> BodyId {
    let entity = PhysicsId::new(id);
    let body = BodyId::new(entity, BodyRole::PRIMARY);
    assert!(world.insert_body(
        body,
        BodySpec {
            position: point,
            kind: if dynamic {
                BodyKind::Dynamic
            } else {
                BodyKind::Fixed
            },
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            half.x,
            half.y
        )]
    ));
    body
}

/// A box of the host's scenery: in the duel's world and out of its fight.
fn scenery(world: &mut PhysicsWorld, id: u64, point: Vec2, half: Vec2, dynamic: bool) -> BodyId {
    let body = obstacle(world, id, point, half, dynamic);
    assert!(world.set_collision_groups(
        ColliderId::new(body.entity, ColliderRole::PRIMARY, 0),
        CollisionGroups {
            memberships: SCENERY,
            filter: u32::MAX,
        },
    ));
    body
}

#[test]
fn scenery_rests_on_the_hills_but_the_tanks_and_shells_pass_through_it() {
    let (mut duel, mut world) = quiet(1.0);
    let (mut baseline_duel, mut baseline_world) = quiet(1.0);
    let place = duel.placement().clone();
    let down = RayCastOptions {
        max_distance: 100.0,
        ..Default::default()
    };
    let tank = tank_at(&duel, &world, 1);
    let between = (tank_at(&duel, &world, 0).x + tank.x) / 2.0;
    let hill = duel
        .duel
        .cast_ray(&world, Vec2::new(between, 60.0), -Vec2::Y, down)
        .expect("the hill between the tanks");
    let block = scenery(
        &mut world,
        900_000,
        place.point_to_world(hill.point + Vec2::Y * 3.0),
        Vec2::splat(0.4),
        true,
    );
    // A slab through the right tank's hull and over it.
    scenery(
        &mut world,
        900_001,
        place.point_to_world(tank + Vec2::Y * 0.5),
        Vec2::new(4.0, 2.0),
        false,
    );
    for _ in 0..420 {
        step(&mut duel, &mut world);
        step(&mut baseline_duel, &mut baseline_world);
    }
    // The block lands on the hill, and the duel's own ray down through it
    // finds the hill under it, not the block.
    let rest = world.motion(block).unwrap();
    assert!(rest.linear_velocity.length() < 0.2, "{rest:?}");
    let at = place.point_from_world(rest.position);
    let ground = duel
        .duel
        .cast_ray(&world, at + Vec2::Y * 10.0, -Vec2::Y, down)
        .expect("the hill under the block");
    assert_ne!(ground.collider.entity, block.entity);
    assert!(
        (at.y - 0.4 - ground.point.y).abs() < 0.15,
        "the block rests on the hill: {at:?} over {:?}",
        ground.point
    );
    // The tank inside the slab never felt it, and a shell falling through
    // the slab strikes the tank under it.
    assert_eq!(
        world.motion(duel.duel.tanks[1].body),
        baseline_world.motion(baseline_duel.duel.tanks[1].body),
        "the slab must not disturb the tank"
    );
    drop_shell(
        &mut duel,
        &mut world,
        &mut armor::NoRecipients,
        1,
        8.0,
        20.0,
    );
}

#[test]
fn shared_duel_matches_standalone_with_both_dirt_shapes() {
    for shape in [GrainShape::Round, GrainShape::Hexagon] {
        let config = config(shape);
        let mut standalone = ScorchedState::new(config, 42);
        let mut world = world();
        let before = physics_activity().steps;
        let mut duel = HostedDuel::attach(
            &mut world,
            config,
            42,
            Placement::new(0..1_000_000, Budget::required(config)),
        )
        .unwrap();
        assert_eq!(
            physics_activity().steps,
            before,
            "attach must not step the host"
        );
        // Standalone has always performed this one initial physics step.
        world.step(DT);
        for tick in 0..1200 {
            standalone.advance(0.0);
            step(&mut duel, &mut world);
            assert_eq!(
                duel.observe(&world).payload,
                ScorchedScenario::observe(&standalone).payload,
                "{shape:?} tick {tick}"
            );
        }
        assert!(duel.shots() > 2);
        assert!(duel.duel.impacts > 0);
        assert!(duel.duel.loose.deposited_cells() > 0);
        assert!(
            duel.duel
                .driving_diagnostics()
                .iter()
                .any(|d| d.distance_while_driven > 1.0)
        );
        assert!(duel.tanks(&world).iter().any(|tank| tank.health < 100.0));
        assert_eq!(
            duel.material_balance(&world).unwrap(),
            standalone.audit().unwrap()
        );
    }
}

#[test]
fn translated_duel_hits_foreign_obstacles_and_leaves_them_owned_by_the_host() {
    let config = config(GrainShape::Hexagon);
    let mut world = world();
    let origin = Vec2::new(128.0, 64.0);
    let wall = obstacle(
        &mut world,
        900_000,
        origin + Vec2::new(0.0, 20.0),
        Vec2::new(0.5, 50.0),
        false,
    );
    let ball = obstacle(
        &mut world,
        900_001,
        origin + Vec2::new(80.0, 10.0),
        Vec2::splat(0.5),
        true,
    );
    let mut placement = Placement::new(1000..100_000, Budget::required(config));
    placement.origin = origin;
    let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
    let foreign_pose = world.motion(wall);
    let mut hits = 0;
    for _ in 0..600 {
        step(&mut duel, &mut world);
        for hit in duel.impacts() {
            if hit.collider.entity == wall.entity {
                hits += 1;
                assert!((hit.point.x - origin.x).abs() <= 0.51);
                assert!([1010, 1011].contains(&hit.source.owner.value()));
                assert!(hit.source.id > 0);
            }
        }
    }
    assert!(hits > 0, "real sweeps must hit the unrelated wall");
    assert!(world.motion(ball).unwrap().position.y < origin.y);
    assert_eq!(world.motion(wall), foreign_pose);
    duel.material_balance(&world).unwrap();
    duel.retire(&mut world);
    duel.retire(&mut world);
    assert_eq!(world.body_count(), 2);
    assert_eq!(world.collider_count(), 2);
    assert_eq!(world.joint_count(), 0);
    assert_eq!(world.motion(wall), foreign_pose);
    assert!(world.contains_body(ball));
}

#[test]
fn foreign_support_and_sprung_assembly_cleanup_share_the_real_world() {
    let mut config = config(GrainShape::Round);
    config.cpu_driving = false;
    let mut world = world();
    let bridge = obstacle(
        &mut world,
        900_000,
        Vec2::new(-27.0, hill(-27.0, 42) + 0.5),
        Vec2::new(4.0, 0.5),
        false,
    );
    for _ in 0..3 {
        let mut duel = HostedDuel::attach(
            &mut world,
            config,
            42,
            Placement::new(1000..100_000, Budget::required(config)),
        )
        .unwrap();
        duel.set_firing(false);
        for _ in 0..120 {
            step(&mut duel, &mut world);
        }
        assert!(duel.tanks(&world)[0].supported);
        let contacts_bridge = world
            .collider_ids()
            .filter(|c| c.entity == duel.tanks(&world)[0].body.entity)
            .any(|collider| {
                world
                    .surface_contacts(collider)
                    .any(|c| c.collider.entity == bridge.entity)
            });
        assert!(contacts_bridge, "tank must stand on a host-owned body");
        duel.retire(&mut world);
        assert_eq!(
            (
                world.body_count(),
                world.collider_count(),
                world.joint_count()
            ),
            (1, 1, 0)
        );
        assert!(world.identity_fault().is_none());
    }
}

#[test]
fn fire_cutoff_preserves_airborne_shots_after_firing_tank_removal_and_replays() {
    let config = config(GrainShape::Hexagon);
    let mut world = world();
    let mut duel = HostedDuel::attach(
        &mut world,
        config,
        42,
        Placement::new(1000..100_000, Budget::required(config)),
    )
    .unwrap();
    for _ in 0..360 {
        step(&mut duel, &mut world);
        if duel.active_shells() > 0 {
            break;
        }
    }
    assert!(duel.active_shells() > 0);
    let shots = duel.shots();
    let source = duel.duel.tanks[0].body.entity;
    duel.set_firing(false);
    duel.retire_tank(&mut world, 0).unwrap();
    assert!(!world.contains_entity(source));
    assert!(duel.tanks(&world)[0].bounds.is_none());
    assert_eq!(duel.winner(), Some(1));
    let mut replay = duel.clone();
    let mut replay_world = world.clone();
    let mut ticks = 0;
    while duel.active_shells() > 0 {
        step(&mut duel, &mut world);
        step(&mut replay, &mut replay_world);
        assert_eq!(
            duel.observe(&world).payload,
            replay.observe(&replay_world).payload
        );
        assert_eq!(duel.impacts(), replay.impacts());
        assert_eq!(duel.shots(), shots);
        ticks += 1;
        assert!(ticks <= SHELL_LIFETIME_TICKS);
    }
    assert!(!duel.shot_observations().is_empty());
    assert_eq!(duel.shot_observations()[0].launch.owner, 0);
    assert_eq!(world.snapshot_bytes(), replay_world.snapshot_bytes());
    duel.retire(&mut world);
    assert!(
        duel.tanks(&world)
            .iter()
            .all(|t| !t.present && t.bounds.is_none())
    );
    duel.observe(&world);
    assert_eq!(world.body_count(), 0);
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn admission_refuses_before_mutating_and_reservations_bound_material_work() {
    let mut config = config(GrainShape::Round);
    config.max_grains = 32;
    let mut world = world();
    obstacle(
        &mut world,
        1010,
        Vec2::new(80.0, 0.0),
        Vec2::splat(1.0),
        false,
    );
    let before = world.snapshot_bytes();
    assert_eq!(
        HostedDuel::attach(
            &mut world,
            config,
            42,
            Placement::new(1000..100_000, Budget::required(config))
        )
        .err(),
        Some(HostError::Namespace)
    );
    assert_eq!(world.snapshot_bytes(), before);
    let mut placement = Placement::new(2000..100_000, Budget::required(config));
    placement.available.bodies -= 1;
    assert_eq!(
        HostedDuel::attach(&mut world, config, 42, placement).err(),
        Some(HostError::Capacity)
    );
    assert_eq!(world.snapshot_bytes(), before);
    let mut placement = Placement::new(2000..100_000, Budget::required(config));
    placement.reserved_grains = 28;
    let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
    let balance = duel.material_balance(&world).unwrap();
    let tank = duel.tanks(&world)[0];
    duel.duel
        .explode(&mut world, tank.motion.position - Vec2::Y * 2.0);
    assert_eq!(duel.material_balance(&world).unwrap(), balance);
    assert!(duel.tanks(&world)[0].health < tank.health);
    assert_eq!(duel.reserved_grains(), 28);
    assert_eq!(duel.duel.loose.config().max_grains, 4);
    let conversion_ids = duel.conversion_ids();
    assert_eq!(
        (conversion_ids.end - conversion_ids.start) as usize,
        duel.reserved_grains()
    );
    let conversion = obstacle(
        &mut world,
        conversion_ids.start,
        Vec2::new(85.0, 0.0),
        Vec2::splat(0.25),
        false,
    );
    duel.duel.next_id = conversion_ids.start - 1;
    duel.duel.explode(&mut world, tank.motion.position);
    assert_eq!(duel.material_balance(&world).unwrap(), balance);
    assert!(world.contains_entity(PhysicsId::new(1010)));
    duel.retire(&mut world);
    assert_eq!(
        (
            world.body_count(),
            world.collider_count(),
            world.joint_count()
        ),
        (2, 2, 0)
    );
    assert!(world.contains_body(conversion));
    assert!(world.identity_fault().is_none());
}

#[test]
fn a_host_points_a_tanks_barrel_either_way_and_below_the_level() {
    let config = config(GrainShape::Round);
    let mut world = world();
    world.set_gravity(Vec2::new(0.0, -GRAVITY * 2.0));
    let mut place = Placement::new(1000..100_000, Budget::required(config));
    place.scale = 2.0;
    let mut duel = HostedDuel::attach(&mut world, config, 42, place).unwrap();
    for direction in [
        Vec2::new(1.0, 0.5),
        Vec2::new(-1.0, -0.3),
        Vec2::new(-0.2, 1.0),
        Vec2::new(0.6, -0.8),
    ] {
        duel.point_barrel(1, direction);
        let [pivot, muzzle] = duel.tanks(&world)[1].barrel;
        let barrel = muzzle - pivot;
        assert!((barrel.length() - cannon::BARREL_LENGTH * 2.0).abs() < 1e-4);
        assert!(
            (barrel.normalized() - direction.normalized()).length() < 1e-5,
            "{barrel:?} along {direction:?}"
        );
    }
    duel.retire(&mut world);
    assert_eq!(world.entity_ids().count(), 0);
}

#[test]
fn a_host_plots_a_shot_at_a_point_fires_it_once_the_duel_is_over_and_traces_its_burst() {
    for scale in [1.0, 3.0] {
        let (mut duel, mut world) = quiet(scale);
        duel.retire_tank(&mut world, 0).unwrap();
        let shooter = duel.tanks(&world)[1].motion.position;
        // A point just above the hill, 24 units in front of the winner.
        let ground = world
            .cast_ray(
                shooter + Vec2::new(-24.0, 20.0) * scale,
                Vec2::new(0.0, -1.0),
                RayCastOptions {
                    max_distance: 60.0 * scale,
                    ..Default::default()
                },
            )
            .unwrap()
            .point;
        let target = ground + Vec2::Y * (0.5 * scale);
        // The retired tank can still be aimed, and its arcs plotted from where
        // it last stood, though it fires nothing.
        let mut retired = duel.aim_at(&world, 0, target);
        for _ in 0..40 {
            duel.plot(&world, &mut retired);
        }
        assert!(
            retired.direction().is_some(),
            "an arc from the retired tank"
        );
        assert!(duel.fire_aim(&mut world, &retired).is_none());
        let mut aim = duel.aim_at(&world, 1, target);
        let mut ticks = 0;
        while !aim.plotted() {
            duel.plot(&world, &mut aim);
            ticks += 1;
        }
        assert!((5..=40).contains(&ticks), "{ticks} ticks to plot");
        let direction = aim.direction().expect("an arc that reaches the point");
        assert!(direction.x < 0.0 && direction.y > 0.0, "{direction:?}");
        let flight = aim.flight_ticks().unwrap();
        let (shots, observations) = (duel.shots(), duel.shot_observations().len());
        // A host's shot skips the reload, but not the cap on a cannon's rounds.
        for id in 1..=cannon::MAX_ROUNDS_PER_CANNON as u64 {
            duel.duel.spawn_shell(
                &mut world,
                1,
                Vec2::new(0.0, 500.0 + id as f32),
                Vec2::ZERO,
                10,
                None,
                1_000_000 + id,
                None,
            );
        }
        assert!(duel.fire_aim(&mut world, &aim).is_none());
        for id in 1..=cannon::MAX_ROUNDS_PER_CANNON as u64 {
            duel.duel.retire_shell(&mut world, 1_000_000 + id);
        }
        let source = duel.fire_aim(&mut world, &aim).expect("a shot");
        assert_eq!(duel.shots(), shots + 1);
        let [pivot, muzzle] = duel.tanks(&world)[1].barrel;
        assert!(((muzzle - pivot).normalized() - direction).length() < 1e-4);
        let traced = duel.landing(&world, source, None).expect("a burst");
        assert!(
            traced.distance_to(target) < 1.5 * scale,
            "{traced:?} for {target:?}"
        );
        let mut flown = 0_u32;
        let impact = loop {
            step(&mut duel, &mut world);
            flown += 1;
            if let Some(impact) = duel.impacts().iter().find(|i| i.source == source) {
                break impact;
            }
            assert!(flown < 400, "the shell never burst");
        };
        assert!(
            flown.abs_diff(flight) <= 2,
            "flew {flown} ticks, plotted {flight}"
        );
        assert!(
            impact.point.distance_to(traced) < 0.05 * scale,
            "{:?} from {traced:?}",
            impact.point
        );
        assert_eq!(duel.active_shells(), 0);
        assert!(duel.landing(&world, source, None).is_none());
        // The CPUs neither learned from it nor took it for their own.
        assert_eq!(duel.shot_observations().len(), observations);
        assert!(duel.material_balance(&world).is_ok());
        duel.retire(&mut world);
        assert_eq!(world.entity_ids().count(), 0);
    }
}

#[test]
fn host_gravity_and_step_order_keep_controls_and_material_in_the_shared_world() {
    let config = config(GrainShape::Round);
    let mut world = world();
    // A duel shares only a world that pulls as its own does.
    for gravity in [
        Vec2::new(0.0, -f32::from_bits(1)),
        Vec2::new(0.0, -400.0),
        Vec2::new(1.0, -GRAVITY),
    ] {
        world.set_gravity(gravity);
        let before = world.snapshot_bytes();
        assert_eq!(
            HostedDuel::attach(
                &mut world,
                config,
                42,
                Placement::new(1000..100_000, Budget::required(config)),
            )
            .err(),
            Some(HostError::Gravity),
        );
        assert_eq!(world.snapshot_bytes(), before);
    }
    world.set_gravity(Vec2::new(0.0, -GRAVITY));
    let foreign = obstacle(
        &mut world,
        900_000,
        Vec2::new(80.0, 0.0),
        Vec2::splat(0.5),
        true,
    );
    let mut duel = HostedDuel::attach(
        &mut world,
        config,
        42,
        Placement::new(1000..100_000, Budget::required(config)),
    )
    .unwrap();
    duel.set_firing(false);
    duel.set_driving(false);
    assert_eq!(duel.finish_step(&mut world), Err(HostError::StepOrder));
    let drives = duel.prepare_step(&mut world).unwrap();
    assert_eq!(
        duel.prepare_step(&mut world).err(),
        Some(HostError::StepOrder)
    );
    world.step_with_surface_drives(DT, &drives);
    duel.finish_step(&mut world).unwrap();
    assert_eq!(duel.finish_step(&mut world), Err(HostError::StepOrder));
    for _ in 0..120 {
        step(&mut duel, &mut world);
    }
    assert_eq!(duel.shots(), 0);
    for tank in duel.tanks(&world) {
        assert!(tank.supported);
        assert!(tank.bounds.unwrap().contains(tank.motion.position));
    }
    // A real crater creates material bodies after the solve. They fall as
    // the tanks and the foreign body do, at the world's own pull.
    let tank = duel.tanks(&world)[0];
    duel.duel
        .explode(&mut world, tank.motion.position - Vec2::Y * 2.0);
    assert!(duel.grains().count() > 0);
    step(&mut duel, &mut world);
    assert_eq!(world.gravity_scale(foreign), Some(1.0));
    for body in duel.body_ids() {
        assert_eq!(world.gravity_scale(body), Some(1.0));
    }
    duel.material_balance(&world).unwrap();
    // A host that changes its world's pull leaves the duel nothing to share.
    world.set_gravity(Vec2::new(0.0, -400.0));
    assert_eq!(
        duel.prepare_step(&mut world).err(),
        Some(HostError::Gravity)
    );
    world.set_gravity(Vec2::new(0.0, -GRAVITY));
    step(&mut duel, &mut world);
    duel.retire(&mut world);
    assert_eq!(
        duel.prepare_step(&mut world).err(),
        Some(HostError::Retired)
    );
    assert_eq!(world.body_count(), 1);
    assert!(world.contains_body(foreign));
}

#[test]
fn scaled_duels_drive_deform_and_replay_with_native_mass_accounting() {
    for scale in [0.75, 3.0] {
        let config = config(GrainShape::Hexagon);
        let mut world = world();
        world.set_gravity(Vec2::new(0.0, -GRAVITY * scale));
        world.set_length_unit(scale);
        let mut placement = Placement::new(1000..100_000, Budget::required(config));
        placement.scale = scale;
        placement.origin = Vec2::new(128.0, 64.0);
        let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
        for _ in 0..600 {
            step(&mut duel, &mut world);
        }
        let mut replay = duel.clone();
        let mut replay_world = world.clone();
        for _ in 0..600 {
            step(&mut duel, &mut world);
            step(&mut replay, &mut replay_world);
            assert_eq!(
                duel.observe(&world).payload,
                replay.observe(&replay_world).payload
            );
            assert_eq!(duel.impacts(), replay.impacts());
        }
        assert!(duel.shots() > 0, "scale={scale}");
        assert!(duel.duel.impacts > 0);
        // Each tank's bodies and running gear in host units.
        for slot in 0..2 {
            let hull = duel.tanks(&world)[slot].body;
            let bodies: Vec<_> = duel.tank_bodies(slot).collect();
            assert_eq!(bodies[0], hull);
            let gear = duel.running_gear(&world, slot).expect("sprung tank");
            assert_eq!(bodies.len(), 3);
            assert_eq!(gear.hull_half_extents, Vec2::new(1.6, 0.4) * scale);
            assert_eq!(gear.wheel_radius, WheelTuning::default().radius * scale);
            // In the hull's frame, a wheel hangs below each end.
            let hull = world.motion(hull).unwrap();
            let [left, right] = gear
                .wheels
                .map(|wheel| (wheel.position - hull.position).rotate_radians(-hull.angle));
            assert!(left.x < 0.0 && right.x > 0.0, "{left:?} {right:?}");
            assert!(left.y < 0.0 && right.y < 0.0, "{left:?} {right:?}");
        }
        assert!(
            duel.duel
                .driving_diagnostics()
                .iter()
                .any(|drive| drive.distance_while_driven > 1.0)
        );
        assert_eq!(duel.terrain()[0].terrain.cell_size(), CELL_SIZE * scale);
        duel.material_balance(&world).unwrap();
        duel.retire(&mut world);
        assert_eq!(
            (
                world.body_count(),
                world.collider_count(),
                world.joint_count()
            ),
            (0, 0, 0)
        );
    }
}

#[test]
fn a_host_rebuilds_a_retired_tank_that_fights_on() {
    for scale in [1.0, 3.0] {
        let config = config(GrainShape::Hexagon);
        let mut world = world();
        world.set_gravity(Vec2::new(0.0, -GRAVITY * scale));
        world.set_length_unit(scale);
        let mut placement = Placement::new(1000..100_000, Budget::required(config));
        placement.scale = scale;
        let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
        for _ in 0..60 {
            step(&mut duel, &mut world);
        }
        let x = tank_at(&duel, &world, 0).x + 4.0;
        let at = duel
            .placement()
            .point_to_world(Vec2::new(x, duel.placement().hill(x, 42) + 2.0));
        let bodies = duel.tank_bodies(0).count();
        let entity = duel.duel.tanks[0].body.entity;
        // Only a retired tank is rebuilt, between steps, with some health.
        assert_eq!(
            duel.rebuild_tank(&mut world, 0, at, 25.0),
            Err(HostError::Configuration)
        );
        duel.retire_tank(&mut world, 0).unwrap();
        assert!(!world.contains_entity(entity));
        for (slot, health) in [(2, 25.0), (0, 0.0), (0, 101.0), (0, f32::NAN)] {
            assert_eq!(
                duel.rebuild_tank(&mut world, slot, at, health),
                Err(HostError::Configuration)
            );
        }
        let drives = duel.prepare_step(&mut world).unwrap();
        assert_eq!(
            duel.rebuild_tank(&mut world, 0, at, 25.0),
            Err(HostError::StepOrder)
        );
        world.step_with_surface_drives(DT, &drives);
        duel.finish_step(&mut world).unwrap();
        duel.rebuild_tank(&mut world, 0, at, 25.0).unwrap();
        let tank = duel.tanks(&world)[0];
        assert!(tank.present && tank.body.entity == entity);
        assert_eq!(tank.health, 25.0);
        assert!(tank.motion.position.distance_to(at) < 1e-4);
        assert_eq!(duel.tank_bodies(0).count(), bodies);
        assert!(duel.running_gear(&world, 0).is_some());
        for body in duel.tank_bodies(0) {
            assert_eq!(world.gravity_scale(body), Some(1.0));
        }
        // It settles on its wheels, and both CPUs fire again.
        let fired = duel.tanks(&world).map(|tank| tank.shots);
        for _ in 0..600 {
            step(&mut duel, &mut world);
        }
        assert!(duel.tanks(&world)[0].supported);
        let now = duel.tanks(&world).map(|tank| tank.shots);
        assert!(now[0] > fired[0] && now[1] > fired[1], "{fired:?} {now:?}");
        let mut replay = duel.clone();
        let mut replay_world = world.clone();
        for _ in 0..120 {
            step(&mut duel, &mut world);
            step(&mut replay, &mut replay_world);
            assert_eq!(
                duel.observe(&world).payload,
                replay.observe(&replay_world).payload
            );
        }
        // A shell that strikes it takes its armor as one that strikes a
        // fresh tank does.
        let health = duel.duel.tanks[0].health;
        for tank in &mut duel.duel.tanks {
            tank.next_shot = u64::MAX;
        }
        drop_shell(
            &mut duel,
            &mut world,
            &mut armor::NoRecipients,
            0,
            6.0,
            30.0,
        );
        assert!(duel.duel.tanks[0].health < health);
        duel.material_balance(&world).unwrap();
        duel.retire(&mut world);
        assert_eq!(
            (
                world.body_count(),
                world.collider_count(),
                world.joint_count()
            ),
            (0, 0, 0)
        );
        assert!(world.identity_fault().is_none());
    }
}

/// A hosted duel at `scale` whose tanks have settled and hold their fire.
fn quiet(scale: f32) -> (HostedDuel, PhysicsWorld) {
    let mut config = config(GrainShape::Hexagon);
    config.cpu_driving = false;
    let mut world = world();
    world.set_gravity(Vec2::new(0.0, -GRAVITY * scale));
    world.set_length_unit(scale);
    let mut placement = Placement::new(1000..100_000, Budget::required(config));
    placement.scale = scale;
    let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
    for tank in &mut duel.duel.tanks {
        tank.next_shot = u64::MAX;
    }
    for _ in 0..90 {
        step(&mut duel, &mut world);
    }
    (duel, world)
}

#[test]
fn a_ground_hit_can_only_spend_its_work_once_on_the_bank_it_hit() {
    for scale in [1.0, 3.0] {
        let (mut duel, mut world) = quiet(scale);
        let field = &duel.terrain()[0];
        let pose = world.motion(field.assembly.body()).unwrap();
        let hit = world
            .cast_ray(
                Vec2::Y * (20.0 * scale),
                -Vec2::Y,
                RayCastOptions {
                    max_distance: 60.0 * scale,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(hit.collider.entity, field.id);
        let revision = field.terrain.revision();
        let strike = |work| armor::contacts::GroundImpact {
            revision,
            contact: engine_rapier::world::ContactPoint {
                position: hit.point - pose.position,
                normal: hit.normal,
            },
            speed: 18.0,
            work,
        };
        // One 0.5 m square of rock through the 2 m section costs 7.5.
        let before = duel.material_balance(&world).unwrap();
        duel.duel.chip_ground(&mut world, strike(7.4));
        let first = duel.duel.next_id;
        duel.duel.next_id = duel.placement().ids.end;
        duel.duel.chip_ground(&mut world, strike(7.5));
        duel.duel.next_id = first;
        assert_eq!(duel.material_balance(&world).unwrap(), before);
        assert_eq!(duel.terrain()[0].terrain.revision(), revision);

        duel.duel.chip_ground(&mut world, strike(7.5));
        let after = duel.material_balance(&world).unwrap();
        assert_eq!(after.solid + 1, before.solid);
        assert_eq!(after.loose, before.loose + 1);
        assert_eq!(after.initial, before.initial);
        duel.duel.chip_ground(&mut world, strike(1000.0));
        assert_eq!(duel.material_balance(&world).unwrap(), after);
    }
}

/// Where tank `slot` is, in the duel's units.
fn tank_at(duel: &HostedDuel, world: &PhysicsWorld, slot: usize) -> Vec2 {
    let body = duel.duel.tanks[slot].body;
    duel.placement()
        .point_from_world(world.motion(body).unwrap().position)
}

/// Drops a shell at `speed` from `height` above tank `slot` and steps until
/// it strikes the tank, with `recipients` in its way.
fn drop_shell(
    duel: &mut HostedDuel,
    world: &mut PhysicsWorld,
    recipients: &mut impl Recipients,
    slot: usize,
    height: f32,
    speed: f32,
) {
    let pos = tank_at(duel, world, slot) + Vec2::Y * height;
    duel.duel.spawn_shell(
        world,
        1 - slot,
        pos,
        Vec2::new(0.0, -speed),
        10,
        None,
        500 + duel.duel.impacts,
        None,
    );
    let impacts = duel.duel.impacts;
    for _ in 0..120 {
        let drives = duel.prepare_step(world).unwrap();
        world.step_with_surface_drives(DT, &drives);
        duel.finish_step_with(world, recipients).unwrap();
        if duel.duel.impacts > impacts {
            let body = duel.duel.tanks[slot].body;
            assert_eq!(duel.impacts()[0].collider.entity, body.entity);
            return;
        }
    }
    panic!("the shell never struck");
}

#[test]
fn scaled_duels_take_the_same_damage_from_the_same_shell() {
    let mut lost = Vec::new();
    for scale in [1.0, 3.0] {
        let (mut duel, mut world) = quiet(scale);
        drop_shell(
            &mut duel,
            &mut world,
            &mut armor::NoRecipients,
            0,
            6.0,
            30.0,
        );
        lost.push(100.0 - duel.duel.tanks[0].health);
    }
    assert!(lost[0] > 0.0);
    assert!((lost[0] - lost[1]).abs() < 0.01, "{lost:?}");
}

/// Moss the host keeps, and bodies outside the material model, in world
/// units at `scale`.
struct Field {
    scale: f32,
    /// The depth of every bed's section, a fifth of a unit unless a test
    /// spoils it.
    depth: f32,
    circles: Vec<Reachable>,
    moss: BTreeMap<u64, Region>,
    /// Each tuft's charges: how many, and the work they came to.
    charges: BTreeMap<u64, (u32, f32)>,
}

impl Field {
    fn new(scale: f32) -> Self {
        Self {
            scale,
            depth: 0.2,
            circles: Vec::new(),
            moss: BTreeMap::new(),
            charges: BTreeMap::new(),
        }
    }

    /// A bed of moss a unit across at `center`, in the duel's units, with
    /// `volume` of tissue.
    fn with_moss(mut self, duel: &HostedDuel, key: u64, center: Vec2, volume: f32) -> Self {
        let region = Region::new(SOFT_TISSUE, volume * self.scale.powi(3)).unwrap();
        self.moss.insert(key, region);
        self.circles.push(Reachable {
            recipient: Recipient::Tissue(key),
            center: duel.placement().point_to_world(center),
            radius: 0.5 * self.scale,
            thickness: 0.5 * self.scale,
        });
        self
    }

    /// A body outside the material model as thick as a burst's front, at
    /// `center` in the duel's units.
    fn with_obstacle(mut self, duel: &HostedDuel, center: Vec2, radius: f32) -> Self {
        let body = BodyId::new(PhysicsId::new(77_777), BodyRole::PRIMARY);
        self.circles.push(Reachable {
            recipient: Recipient::Unmodeled(body),
            center: duel.placement().point_to_world(center),
            radius: radius * self.scale,
            thickness: 2.0 * self.scale,
        });
        self
    }
}

impl Recipients for Field {
    fn near(&self, center: Vec2, radius: f32) -> Vec<Reachable> {
        self.circles
            .iter()
            .filter(|circle| circle.center.distance_to(center) - circle.radius <= radius)
            .copied()
            .collect()
    }

    fn region(&self, key: u64) -> Option<(Region, Section)> {
        let section = Section::new(0.5 * self.scale, self.depth * self.scale);
        Some((*self.moss.get(&key)?, section))
    }

    fn absorb(&mut self, key: u64, work: f32) {
        self.moss.get_mut(&key).unwrap().absorb(work).unwrap();
        let charge = self.charges.entry(key).or_default();
        charge.0 += 1;
        charge.1 += work;
    }
}

#[test]
fn a_shell_passes_the_hosts_moss_on_its_way_and_hits_as_it_would_without_it() {
    let mut struck = Vec::new();
    for moss in [false, true] {
        let (mut duel, mut world) = quiet(1.0);
        let tank = tank_at(&duel, &world, 1);
        let mut field = Field::new(1.0);
        if moss {
            // Beyond the burst's reach.
            field = field
                .with_moss(&duel, 1, tank + Vec2::Y * 9.0, 0.1)
                .with_moss(&duel, 2, tank + Vec2::Y * 11.0, 0.1);
        }
        drop_shell(&mut duel, &mut world, &mut field, 1, 14.0, 30.0);
        if moss {
            // Each tuft is charged once, though the shell crosses it over
            // several steps.
            assert_eq!(field.charges.keys().copied().collect::<Vec<_>>(), [1, 2]);
            for (calls, work) in field.charges.values() {
                assert_eq!(*calls, 1);
                assert!(*work > 0.0);
            }
        }
        let event = &duel.impacts()[0];
        struck.push((duel.duel.tanks[1].health, event.ledger.payload));
    }
    assert!(struck[0].0 < 100.0);
    assert_eq!(struck[0], struck[1]);
}

#[test]
fn a_burst_shares_its_payload_with_the_hosts_moss_and_stops_at_its_bodies() {
    let (mut duel, mut world) = quiet(1.0);
    let tank = tank_at(&duel, &world, 1);
    let mut field = Field::new(1.0).with_moss(&duel, 1, tank + Vec2::new(3.0, 0.5), 20.0);
    let mut open = duel.clone();
    let mut flawed = duel.clone();
    drop_shell(&mut duel, &mut world, &mut field, 1, 6.0, 30.0);
    let event = &duel.impacts()[0];
    let (calls, work) = field.charges[&1];
    assert_eq!(calls, 1);
    assert!(work > 0.0);
    assert!(field.moss[&1].integrity() > 0.0);
    let payload = event.ledger.payload;
    assert!(payload.delivered <= f64::from(cannon::PAYLOAD));
    // The payload went to the tank's armor and the moss, and nowhere twice.
    let armor = f64::from(event.absorbed[1]) - event.ledger.kinetic.absorbed;
    assert!((armor + f64::from(work) - payload.absorbed).abs() < 0.1);
    assert_eq!(event.unmodeled, 0.0);

    // A host body between a burst and the tank stops what meets it first.
    let center = tank - Vec2::X * 3.0;
    let mut shielded = open.clone();
    let mut open_world = world.clone();
    let mut shielded_world = world.clone();
    let mut flawed_world = world.clone();
    let release = |duel: &mut HostedDuel, world: &mut PhysicsWorld, recipients: &mut Field| {
        duel.duel
            .detonate_at(world, recipients, center, None, false, false)
    };
    let open = release(&mut open, &mut open_world, &mut Field::new(1.0));
    let mut obstacle = Field::new(1.0).with_obstacle(&duel, tank - Vec2::X * 2.4, 0.4);
    let shielded = release(&mut shielded, &mut shielded_world, &mut obstacle);
    assert!(open.absorbed[1] > 0.0);
    assert!(shielded.absorbed[1] < open.absorbed[1]);
    assert_eq!(open.unmodeled, 0.0);
    assert!(open.intercepted.is_empty());
    assert!(shielded.unmodeled > 0.0);
    let body = BodyId::new(PhysicsId::new(77_777), BodyRole::PRIMARY);
    assert_eq!(shielded.intercepted, [(body, shielded.unmodeled)]);

    // Tissue the law refuses stops energy as a body does, and the tank still
    // takes the share that passes it.
    let mut spoiled = Field::new(1.0).with_moss(&duel, 2, tank - Vec2::X * 2.4, 20.0);
    spoiled.depth = 0.0;
    let flawed = release(&mut flawed, &mut flawed_world, &mut spoiled);
    assert!(flawed.absorbed[1] > 0.0);
    assert!(flawed.absorbed[1] < open.absorbed[1]);
    assert!(flawed.unmodeled > 0.0);
    assert!(flawed.intercepted.is_empty());
    assert!(spoiled.charges.is_empty());
}

#[test]
fn the_hosts_moss_loses_the_same_share_of_its_capacity_at_any_scale() {
    let mut left = Vec::new();
    for scale in [1.0, 3.0] {
        let (mut duel, mut world) = quiet(scale);
        let tank = tank_at(&duel, &world, 1);
        // A bed a slow shell passes and the burst reaches, and one only
        // reached.
        let mut field = Field::new(scale)
            .with_moss(&duel, 1, tank + Vec2::Y * 4.5, 20.0)
            .with_moss(&duel, 2, tank + Vec2::new(4.5, 0.5), 20.0);
        drop_shell(&mut duel, &mut world, &mut field, 1, 6.0, 2.0);
        assert_eq!(field.charges[&1].0, 2);
        left.push(
            field
                .moss
                .values()
                .map(|moss| moss.integrity())
                .collect::<Vec<_>>(),
        );
    }
    assert!(
        left[0]
            .iter()
            .all(|&integrity| integrity > 0.0 && integrity < 1.0)
    );
    for (one, three) in left[0].iter().zip(&left[1]) {
        assert!((one - three).abs() < 1e-4, "{left:?}");
    }
}

#[test]
fn a_retired_tank_takes_no_share_and_its_airborne_shell_still_counts() {
    let mut config = config(GrainShape::Round);
    config.cpu_driving = false;
    let mut world = world();
    let placement = Placement::new(1000..100_000, Budget::required(config));
    let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
    for tank in &mut duel.duel.tanks {
        tank.next_shot = u64::MAX;
    }
    for _ in 0..30 {
        step(&mut duel, &mut world);
    }
    let firer = duel.duel.tanks[0].body.entity;
    let at = world.motion(duel.duel.tanks[0].body).unwrap().position;
    let target = world.motion(duel.duel.tanks[1].body).unwrap().position;
    duel.duel.spawn_shell(
        &mut world,
        0,
        target + Vec2::Y * 6.0,
        Vec2::new(0.0, -30.0),
        10,
        None,
        500,
        Some(firer.value()),
    );
    duel.retire_tank(&mut world, 0).unwrap();
    let impacts = duel.duel.impacts;
    for _ in 0..60 {
        step(&mut duel, &mut world);
        if duel.duel.impacts > impacts {
            break;
        }
    }
    let event = &duel.impacts()[0];
    assert_eq!(event.source.owner, firer);
    assert!(event.absorbed[1] > 0.0);
    assert!(duel.duel.tanks[1].health < 100.0);
    duel.duel.explode(&mut world, at + Vec2::Y);
    assert_eq!(duel.duel.tanks[0].armor.integrity(), 1.0);
    assert_eq!(duel.duel.tanks[0].health, 0.0);
}

/// A hosted duel at `scale` whose tanks have settled and hold their fire, in
/// a world that captures contacts if `capture` says so.
fn quiet_gear(scale: f32, capture: bool) -> (HostedDuel, PhysicsWorld) {
    let mut config = config(GrainShape::Hexagon);
    config.cpu_driving = false;
    let mut world = world();
    world.set_gravity(Vec2::new(0.0, -GRAVITY * scale));
    world.set_length_unit(scale);
    assert_eq!(capture && capture_contacts(&mut world), capture);
    let mut placement = Placement::new(1000..100_000, Budget::required(config));
    placement.scale = scale;
    let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
    for tank in &mut duel.duel.tanks {
        tank.next_shot = u64::MAX;
    }
    for _ in 0..90 {
        step(&mut duel, &mut world);
    }
    (duel, world)
}

/// Lifts tank 1 above and beside tank 0 and throws it at tank 0 at 8 u/s, in
/// the duel's units.
fn throw(duel: &HostedDuel, world: &mut PhysicsWorld) {
    let scale = duel.placement().scale;
    let by = (tank_at(duel, world, 0) + Vec2::new(8.0, 2.5) - tank_at(duel, world, 1)) * scale;
    let bodies: Vec<BodyId> = duel.tank_bodies(1).collect();
    for body in bodies {
        let motion = world.motion(body).unwrap();
        assert!(world.set_pose(body, motion.position + by, motion.angle, true));
        assert!(world.set_velocity(body, Vec2::new(-8.0, 2.0) * scale, 0.0, true));
    }
}

/// Throws tank 1 at tank 0, then steps until they have met and settled.
/// Returns the contacts the steps listed.
fn knock(duel: &mut HostedDuel, world: &mut PhysicsWorld) -> Vec<Contact> {
    throw(duel, world);
    let mut contacts = Vec::new();
    for _ in 0..150 {
        step(duel, world);
        contacts.extend_from_slice(duel.contacts());
    }
    contacts
}

#[test]
fn a_hosted_duel_prices_a_knock_as_a_standalone_one_does() {
    let mut config = config(GrainShape::Hexagon);
    config.cpu_driving = false;
    let mut standalone = ScorchedState::new(config, 42);
    let mut world = world();
    assert!(capture_contacts(&mut world));
    let place = Placement::new(0..1_000_000, Budget::required(config));
    let mut duel = HostedDuel::attach(&mut world, config, 42, place).unwrap();
    // Standalone has always performed this one initial physics step.
    world.step(DT);
    let tanks = standalone.duel.tanks.iter_mut();
    for tank in tanks.chain(&mut duel.duel.tanks) {
        tank.next_shot = u64::MAX;
    }
    let mut listed = [Vec::new(), Vec::new()];
    for tick in 0..240 {
        if tick == 90 {
            // Tank 1 is lifted above and beside tank 0 and thrown at it,
            // alike in both worlds.
            let by = tank_at(&duel, &world, 0) + Vec2::new(8.0, 2.5) - tank_at(&duel, &world, 1);
            let bodies: Vec<BodyId> = duel.tank_bodies(1).collect();
            for physics in [&mut standalone.physics, &mut world] {
                for &body in &bodies {
                    let motion = physics.motion(body).unwrap();
                    assert!(physics.set_pose(body, motion.position + by, motion.angle, true));
                    assert!(physics.set_velocity(body, Vec2::new(-8.0, 2.0), 0.0, true));
                }
            }
        }
        standalone.advance(0.0);
        step(&mut duel, &mut world);
        listed[0].extend_from_slice(standalone.contacts());
        listed[1].extend_from_slice(duel.contacts());
        assert_eq!(
            duel.observe(&world).payload,
            ScorchedScenario::observe(&standalone).payload,
            "tick {tick}"
        );
    }
    // The same impacts, the same work and the same health, to the bit.
    assert_eq!(listed[0], listed[1]);
    assert!(
        listed[0].iter().any(|contact| {
            contact.tanks.iter().all(Option::is_some) && contact.absorbed[0] > 0.0
        })
    );
    assert_eq!(
        duel.tanks(&world).map(|tank| tank.health),
        standalone.tanks.map(|tank| tank.health)
    );
    assert!(standalone.tanks.iter().all(|tank| tank.health < 100.0));
}

/// The work the tanks' armor took in `contacts`, by slot.
fn listed_work(contacts: &[Contact]) -> [f32; 2] {
    let mut work = [0.0; 2];
    for contact in contacts {
        for side in 0..2 {
            if let Some(slot) = contact.tanks[side] {
                work[slot] += contact.absorbed[side];
            }
        }
    }
    work
}

/// The tanks' first impact on each other in `contacts`.
fn blow(contacts: &[Contact]) -> Contact {
    *contacts
        .iter()
        .find(|contact| contact.tanks.iter().all(Option::is_some))
        .expect("the thrown tank strikes the other")
}

#[test]
fn a_duel_in_a_world_like_clocks_takes_about_the_same_knock() {
    let (mut duel, mut world) = quiet_gear(1.0, true);
    let plain = blow(&knock(&mut duel, &mut world));
    // Clock's solver defaults and two CCD substeps, with a length unit
    // several times the duel's scale.
    let scale = 3.37;
    let mut config = config(GrainShape::Hexagon);
    config.cpu_driving = false;
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::new(0.0, -GRAVITY * scale),
        length_unit: 24.0,
        max_ccd_substeps: 2,
        collect_events: true,
        ..Default::default()
    });
    assert!(capture_contacts(&mut world));
    let mut placement = Placement::new(1000..100_000, Budget::required(config));
    placement.scale = scale;
    let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
    for tank in &mut duel.duel.tanks {
        tank.next_shot = u64::MAX;
    }
    for _ in 0..90 {
        step(&mut duel, &mut world);
    }
    let contacts = knock(&mut duel, &mut world);
    let hosted = blow(&contacts);
    // The same blow to within the two solvers' difference.
    for (plain, hosted) in [
        (plain.closing_speed, hosted.closing_speed / scale),
        (plain.energy, hosted.energy),
        (plain.absorbed[0], hosted.absorbed[0]),
    ] {
        assert!(plain > 0.0);
        assert!(
            (plain - hosted).abs() < 0.04 * plain,
            "{plain} against {hosted}"
        );
    }
    let lost = duel.tanks(&world).map(|tank| 100.0 - tank.health);
    let work = listed_work(&contacts);
    for slot in 0..2 {
        let listed = 100.0 * work[slot] / armor::armor().capacity();
        assert!((lost[slot] - listed).abs() < 1.0e-3, "{lost:?} {work:?}");
    }
}

#[test]
fn scaled_duels_take_the_same_damage_from_the_same_knock() {
    let mut blows = Vec::new();
    for scale in [1.0, 3.0] {
        let (mut duel, mut world) = quiet_gear(scale, true);
        let contacts = knock(&mut duel, &mut world);
        // The blow itself: the tanks' first impact on each other.
        let blow = blow(&contacts);
        assert!(blow.absorbed[0] > 0.0 && blow.absorbed[0] == blow.absorbed[1]);
        // Each tank's health fell by the work listed against it, whatever
        // the scale: the armor was charged in Scorched's own units.
        let lost = duel.tanks(&world).map(|tank| 100.0 - tank.health);
        let work = listed_work(&contacts);
        for slot in 0..2 {
            let listed = 100.0 * work[slot] / armor::armor().capacity();
            assert!((lost[slot] - listed).abs() < 1.0e-3, "{lost:?} {work:?}");
            assert!(lost[slot] > 0.05, "{lost:?}");
        }
        // Speeds are the world's. Energy and work are Scorched's own.
        blows.push((blow.closing_speed / scale, blow.energy, blow.absorbed[0]));
        assert_eq!(duel.contact_diagnostics().rejected_batches, 0);
        assert_eq!(duel.contact_diagnostics().refused_bindings, 0);
    }
    let [small, large] = blows[..] else {
        unreachable!()
    };
    for (small, large) in [(small.0, large.0), (small.1, large.1), (small.2, large.2)] {
        assert!((small - large).abs() < 1.0e-3 * small, "{blows:?}");
    }
}

#[test]
fn a_world_that_captures_no_contacts_charges_none() {
    let (mut duel, mut world) = quiet_gear(1.0, false);
    assert!(!world.admits_speculative_arrivals());
    let contacts = knock(&mut duel, &mut world);
    assert!(contacts.is_empty());
    assert_eq!(duel.tanks(&world).map(|tank| tank.health), [100.0; 2]);
    assert_eq!(duel.contact_diagnostics(), ContactDiagnostics::default());

    // Capture can start under a duel already in the world. The contacts
    // its tanks rest on cost nothing, and the next knock is priced.
    let (mut duel, mut world) = quiet_gear(1.0, false);
    assert!(capture_contacts(&mut world));
    assert!(
        capture_contacts(&mut world),
        "a second call changes nothing"
    );
    for _ in 0..30 {
        step(&mut duel, &mut world);
    }
    assert_eq!(duel.tanks(&world).map(|tank| tank.health), [100.0; 2]);
    let contacts = knock(&mut duel, &mut world);
    assert!(blow(&contacts).absorbed[0] > 0.0);
    assert!(duel.tanks(&world).iter().all(|tank| tank.health < 100.0));
}

/// Wood the host keeps, in world units at `scale`: each piece's region and
/// its depth into the screen.
struct Woods {
    scale: f32,
    pieces: BTreeMap<RegionToken, (Region, f32)>,
}

impl Woods {
    /// A trunk 6 by 1, and 1 into the screen, in the duel's units, with its
    /// middle `height` above tank 0's roof, bound as the host's own.
    fn trunk(duel: &HostedDuel, world: &mut PhysicsWorld, height: f32) -> Self {
        let scale = duel.placement().scale;
        let entity = PhysicsId::new(500);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let collider = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let mut spec = ColliderSpec::cuboid(collider, 3.0 * scale, 0.5 * scale);
        spec.density = WOOD.density;
        let center = tank_at(duel, world, 0) + Vec2::Y * (1.5 + height);
        assert!(world.insert_body(
            body,
            BodySpec {
                position: duel.placement().point_to_world(center),
                ccd_enabled: true,
                ..Default::default()
            },
            &[spec],
        ));
        // The world's gravity is the duel's at every scale here.
        let region = world
            .create_loading_region(RegionId { entity, part: 0 }, body)
            .unwrap();
        world
            .bind_loading_collider(collider, ContactSource { region, patch: 0 })
            .unwrap();
        let wood = Region::new(WOOD, 6.0 * scale.powi(3)).unwrap();
        Self {
            scale,
            pieces: [(region, (wood, scale))].into(),
        }
    }
}

impl ContactSurfaces for Woods {
    fn surface(&self, source: ContactSource) -> Option<ContactSurface> {
        let (region, depth) = *self.pieces.get(&source.region)?;
        Some(ContactSurface {
            region,
            thickness: depth,
            depth: Depth::Patch(Some(depth)),
            radius: None,
        })
    }

    fn absorb(&mut self, source: ContactSource, work: f32) {
        let (region, _) = self.pieces.get_mut(&source.region).unwrap();
        // What the duel charges back is in the wood's own units.
        assert!(work > 0.0 && work <= region.capacity(), "{}", self.scale);
        region.absorb(work).unwrap();
    }
}

#[test]
fn the_hosts_wood_loses_the_same_share_of_its_capacity_at_any_scale() {
    let mut left = Vec::new();
    for scale in [1.0, 3.0] {
        let (mut duel, mut world) = quiet_gear(scale, true);
        let mut woods = Woods::trunk(&duel, &mut world, 2.0);
        // Until the trunk first lands on the tank.
        let mut struck = false;
        for _ in 0..240 {
            let drives = duel.prepare_step(&mut world).unwrap();
            world.step_with_surface_drives(DT, &drives);
            duel.finish_step_among(&mut world, &mut armor::NoRecipients, &mut woods)
                .unwrap();
            struck = duel.contacts().iter().any(|contact| {
                contact.entities.contains(&PhysicsId::new(500)) && contact.tanks.contains(&Some(0))
            });
            if struck {
                break;
            }
        }
        assert!(struck, "scale={scale}");
        assert_eq!(duel.tanks(&world)[0].health, 100.0);
        let (wood, _) = woods.pieces.values().next().unwrap();
        left.push(wood.integrity());
    }
    // The trunk yields without breaking, alike at both scales.
    assert!((0.2..0.9).contains(&left[0]), "{left:?}");
    assert!((left[0] - left[1]).abs() < 1.0e-3, "{left:?}");
}

#[test]
fn retired_tanks_and_duels_leave_no_region_behind() {
    let (mut duel, mut world) = quiet_gear(1.0, true);
    let bound = |world: &PhysicsWorld, body: BodyId| {
        world
            .collider_ids()
            .filter(|&collider| world.collider_body(collider) == Some(body))
            .filter(|&collider| world.loading_binding(collider).is_some())
            .count()
    };
    // A sprung tank's hull and wheels are bound, and the ground's chunks.
    let bodies: Vec<BodyId> = duel.tank_bodies(0).collect();
    assert_eq!(bodies.len(), 3);
    assert!(bodies.iter().all(|&body| bound(&world, body) == 1));
    let ground = duel.terrain()[0].assembly.body();
    assert!(bound(&world, ground) > 1);
    let hull = world.loading_binding(
        world
            .collider_ids()
            .find(|&collider| world.collider_body(collider) == Some(bodies[0]))
            .unwrap(),
    );
    duel.retire_tank(&mut world, 0).unwrap();
    assert!(!world.loading_region_is_live(hull.unwrap().region));
    // The other tank's landings are still priced, and list only it.
    let bodies: Vec<BodyId> = duel.tank_bodies(1).collect();
    for body in bodies {
        let motion = world.motion(body).unwrap();
        assert!(world.set_pose(body, motion.position + Vec2::Y, motion.angle, true));
    }
    let mut landings = Vec::new();
    for _ in 0..90 {
        step(&mut duel, &mut world);
        landings.extend_from_slice(duel.contacts());
    }
    assert!(!landings.is_empty());
    assert!(
        landings.iter().all(|contact| {
            contact.tanks.contains(&Some(1)) && !contact.tanks.contains(&Some(0))
        })
    );
    duel.retire(&mut world);
    assert_eq!(world.body_count(), 0);
    assert!(duel.contacts().is_empty());
    // A new duel under the same ids binds afresh.
    let config = duel.duel.config;
    let mut placement = Placement::new(1000..100_000, Budget::required(config));
    placement.scale = 1.0;
    let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
    let mut landings = 0;
    for _ in 0..90 {
        step(&mut duel, &mut world);
        landings += duel.contacts().len();
    }
    assert!(landings > 0);
    assert_eq!(duel.contact_diagnostics().refused_bindings, 0);
    assert_eq!(duel.contact_diagnostics().rejected_batches, 0);
}

#[test]
fn a_rebuilt_tank_is_bound_afresh_and_its_contacts_charge_its_armor() {
    let (mut duel, mut world) = quiet_gear(1.0, true);
    let hull_region = |duel: &HostedDuel, world: &PhysicsWorld| {
        let hull = duel.duel.tanks[0].body;
        world
            .collider_ids()
            .find(|&collider| world.collider_body(collider) == Some(hull))
            .and_then(|collider| world.loading_binding(collider))
            .map(|source| source.region)
    };
    let retired = hull_region(&duel, &world).unwrap();
    let x = tank_at(&duel, &world, 0).x;
    let at = duel
        .placement()
        .point_to_world(Vec2::new(x, duel.placement().hill(x, 42) + 2.0));
    // Retiring the tank removes its entity, which retires its regions,
    // so the rebuilt tank in the same entity can take new ones.
    duel.retire_tank(&mut world, 0).unwrap();
    assert!(!world.loading_region_is_live(retired));
    duel.rebuild_tank(&mut world, 0, at, 100.0).unwrap();
    let mut landings = Vec::new();
    for _ in 0..90 {
        step(&mut duel, &mut world);
        landings.extend_from_slice(duel.contacts());
    }
    // Its hull and wheels are bound to new regions, and its landing is
    // listed against it and costs nothing.
    let rebuilt = hull_region(&duel, &world).unwrap();
    assert!(rebuilt != retired && world.loading_region_is_live(rebuilt));
    for body in duel.tank_bodies(0) {
        assert!(
            world
                .collider_ids()
                .filter(|&collider| world.collider_body(collider) == Some(body))
                .all(|collider| world.loading_binding(collider).is_some())
        );
    }
    assert!(
        landings
            .iter()
            .any(|contact| contact.tanks.contains(&Some(0)))
    );
    assert_eq!(listed_work(&landings), [0.0; 2]);
    // The other tank thrown into it costs both alike, and each tank's
    // health falls by the work listed against it.
    let contacts = knock(&mut duel, &mut world);
    let blow = blow(&contacts);
    assert!(blow.absorbed[0] > 0.0 && blow.absorbed[0] == blow.absorbed[1]);
    let lost = duel.tanks(&world).map(|tank| 100.0 - tank.health);
    let work = listed_work(&contacts);
    for slot in 0..2 {
        let listed = 100.0 * work[slot] / armor::armor().capacity();
        assert!((lost[slot] - listed).abs() < 1.0e-3, "{lost:?} {work:?}");
        assert!(lost[slot] > 0.05, "{lost:?}");
    }
    assert_eq!(duel.contact_diagnostics().refused_bindings, 0);
    assert_eq!(duel.contact_diagnostics().rejected_batches, 0);
}

#[test]
fn a_duel_past_captures_bounds_counts_each_batch_it_refuses() {
    // The tanks settle, then tank 1 is thrown at tank 0, in a world with the
    // duel's own capture or with room for two contacts open at once. Returns
    // the batches the world refused, the contacts listed, and the health each
    // tank lost.
    let knock_in = |room: Option<CaptureConfig>| {
        let mut config = config(GrainShape::Hexagon);
        config.cpu_driving = false;
        let mut world = world();
        if let Some(room) = room {
            world.enable_loading_capture(room).unwrap();
        }
        // The duel keeps a capture the world already has.
        assert!(capture_contacts(&mut world));
        let placement = Placement::new(1000..100_000, Budget::required(config));
        let mut duel = HostedDuel::attach(&mut world, config, 42, placement).unwrap();
        for tank in &mut duel.duel.tanks {
            tank.next_shot = u64::MAX;
        }
        let mut refused = 0;
        let mut contacts = Vec::new();
        for at in 0..240 {
            if at == 90 {
                throw(&duel, &mut world);
            }
            step(&mut duel, &mut world);
            refused += world.loading_diagnostics().rejected_batches;
            contacts.extend_from_slice(duel.contacts());
        }
        // Each batch the world refused is counted.
        let diagnostics = duel.contact_diagnostics();
        assert_eq!(diagnostics.rejected_batches, refused);
        assert_eq!(diagnostics.refused_bindings, 0);
        // Each tank lost only the work listed against it.
        let lost = duel.tanks(&world).map(|tank| 100.0 - tank.health);
        let work = listed_work(&contacts);
        for slot in 0..2 {
            let listed = 100.0 * work[slot] / armor::armor().capacity();
            assert!((lost[slot] - listed).abs() < 1.0e-3, "{lost:?} {work:?}");
        }
        (refused, contacts, lost)
    };
    let blows = |contacts: &[Contact]| {
        contacts
            .iter()
            .filter(|contact| contact.tanks.iter().all(Option::is_some))
            .count()
    };
    let tight = CaptureConfig {
        max_episodes: 2,
        ..CaptureConfig::default()
    };
    let partial = CaptureConfig {
        max_episodes: 3,
        ..CaptureConfig::default()
    };
    let (none, roomy, whole) = knock_in(None);
    assert_eq!(none, 0);
    assert!(blows(&roomy) >= 2, "{roomy:?}");
    assert!(whole[0] > 0.0 && whole[1] > 0.0, "{whole:?}");
    // With room for only two episodes, every tank-on-tank blow is refused.
    let (refused, contacts, lost) = knock_in(Some(tight));
    assert!(refused > 0);
    assert_eq!(blows(&contacts), 0, "{contacts:?}");
    assert_eq!(lost, [0.0, 0.0], "{lost:?}");
    // With room for three episodes, one blow fits and damage is strictly partial.
    let (partial_refused, partial_contacts, partial_lost) = knock_in(Some(partial));
    assert!(partial_refused > 0);
    assert!(
        blows(&partial_contacts) > 0 && blows(&partial_contacts) < blows(&roomy),
        "{partial_contacts:?}"
    );
    for slot in 0..2 {
        assert!(
            partial_lost[slot] > 0.0 && partial_lost[slot] < whole[slot],
            "{partial_lost:?} {whole:?}"
        );
    }
}

#[test]
fn attach_requires_contact_event_collection() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::new(0.0, -GRAVITY),
        collect_events: false,
        ..Default::default()
    });
    let config = config(GrainShape::Round);
    let place = Placement::new(20_000..60_000, Budget::required(config));
    assert_eq!(
        HostedDuel::attach(&mut world, config, 42, place).err(),
        Some(HostError::Configuration)
    );
    assert_eq!(world.entity_ids().count(), 0);
}

#[test]
fn physical_cannon_rounds_collide_midair_and_push_a_dynamic_target() {
    // Two cannon rounds fired head-on in midair stop and burst on each other.
    let (mut duel, mut world) = quiet(1.0);
    duel.duel.spawn_shell(
        &mut world,
        0,
        Vec2::new(-8.0, 26.0),
        Vec2::new(24.0, 4.0),
        10,
        None,
        201,
        None,
    );
    duel.duel.spawn_shell(
        &mut world,
        1,
        Vec2::new(8.0, 26.0),
        Vec2::new(-24.0, 4.0),
        10,
        None,
        202,
        None,
    );
    let mut impacts = Vec::new();
    for _ in 0..60 {
        step(&mut duel, &mut world);
        impacts.extend_from_slice(duel.impacts());
        if duel.active_shells() == 0 {
            break;
        }
    }
    assert_eq!(duel.active_shells(), 0);
    assert_eq!(impacts.len(), 2, "both rounds burst on impact: {impacts:?}");
    assert!(
        impacts
            .iter()
            .all(|impact| impact.point.y > 20.0 && impact.point.x.abs() < 1.0),
        "rounds collided midair near x=0: {impacts:?}"
    );

    // A physical cannon round transfers momentum to an ordinary dynamic body it strikes.
    let (mut duel, mut world) = quiet(1.0);
    let target = obstacle(
        &mut world,
        910_000,
        Vec2::new(0.0, 26.0),
        Vec2::splat(1.0),
        true,
    );
    assert!(world.set_gravity_scale(target, 0.0, false));
    duel.duel.spawn_shell(
        &mut world,
        0,
        Vec2::new(-6.0, 26.0),
        Vec2::new(30.0, 1.5),
        1,
        None,
        200,
        None,
    );
    let mut hit = false;
    for _ in 0..60 {
        step(&mut duel, &mut world);
        if duel
            .impacts()
            .iter()
            .any(|i| i.collider.entity == target.entity)
        {
            hit = true;
            break;
        }
    }
    assert!(hit, "round struck the dynamic target");
    let velocity = world.motion(target).unwrap().linear_velocity;
    assert!(
        velocity.x > 0.5,
        "physical round transferred forward momentum: {velocity:?}"
    );
}

#[test]
fn midair_round_interceptions_break_cpu_lockstep() {
    use engine_common::Scenario;
    use std::time::Duration;

    // Seed 30 with two plotted CPUs collides midair when both launch on the
    // same 300-tick cadence; de-syncing reload and arc bias lets the duel
    // finish cleanly in a kill instead of stalemating.
    let config = ScorchedConfig {
        shape: GrainShape::Hexagon,
        demo: true,
        cpu_policy: [CpuPolicy::Plotted; 2],
        cpu_driving: true,
        ..Default::default()
    };
    let mut state = ScorchedState::new(config, 30);
    let mut saw_intercept = false;
    let mut killed = false;
    for _ in 0..60 * 60 {
        ScorchedScenario::step(&mut state, &[], Duration::from_secs_f64(1.0 / 60.0));
        if state
            .shot_observations()
            .iter()
            .any(|shot| shot.termination == "shell" && shot.assessment == "intercepted")
        {
            saw_intercept = true;
        }
        if state.duel.tanks[0].health <= 0.0 || state.duel.tanks[1].health <= 0.0 {
            killed = true;
            break;
        }
    }
    assert!(saw_intercept, "expected a midair round interception");
    assert!(
        killed,
        "plotted CPUs must break lockstep after a midair interception"
    );
}

#[test]
fn barrel_sweep_detects_off_axis_obstacle_and_obstructed_pivot_consistently() {
    for scale in [1.0_f32, 3.0] {
        let (mut duel, mut world) = quiet(scale);
        duel.duel.tanks[0].elevation = 5.0_f32.to_radians();
        duel.duel.tanks[0].speed = 30.0;
        let barrel = duel.duel.barrel(&world, 0);
        let dir = (barrel.muzzle - barrel.pivot).normalized();
        let perp = Vec2::new(-dir.y, dir.x);
        // Place a radius-0.1 obstacle beside the barrel centerline: a point ray
        // misses it completely, while a radius-aware sweep touches at ~2.384.
        let obs_pos = barrel.pivot + dir * 2.7 + perp * 0.15;
        let obs_id = PhysicsId::new(920_000);
        let obs_body = BodyId::new(obs_id, BodyRole::PRIMARY);
        assert!(world.insert_body(
            obs_body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: duel.duel.placement.point_to_world(obs_pos),
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(obs_id, ColliderRole::PRIMARY, 0),
                0.1 * scale,
            )],
        ));
        step(&mut duel, &mut world);
        assert!(
            duel.duel
                .barrel_sweep(&world, duel.duel.tanks[0].body.entity, barrel)
                .is_some(),
            "scale={scale}: barrel_sweep must see off-axis obstacle"
        );
        let id = duel.duel.launch(&mut world, 0, true);
        let launched = duel
            .duel
            .shells
            .iter()
            .find(|s| s.source == id)
            .expect("launched shell");
        let dist_to_obs = launched.position.distance_to(obs_pos);
        assert!(
            (dist_to_obs - (cannon::ROUND_RADIUS + 0.1)).abs() < 0.02,
            "scale={scale}: shell spawned inside or away from obstacle (dist={dist_to_obs:.4})"
        );
        step(&mut duel, &mut world);
        assert!(
            duel.impacts().iter().any(|i| i.collider.entity == obs_id),
            "scale={scale}: shell spawned flush against obstacle must impact immediately"
        );

        // An initially obstructed pivot spawns at the pivot (travel = 0) and
        // reports blocked rather than tunneling past.
        let (mut duel2, mut world2) = quiet(scale);
        duel2.duel.tanks[0].elevation = 5.0_f32.to_radians();
        let barrel2 = duel2.duel.barrel(&world2, 0);
        let pivot_obs_id = PhysicsId::new(920_001);
        assert!(world2.insert_body(
            BodyId::new(pivot_obs_id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: duel2.duel.placement.point_to_world(barrel2.pivot),
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(pivot_obs_id, ColliderRole::PRIMARY, 0),
                0.1 * scale,
            )],
        ));
        step(&mut duel2, &mut world2);
        let id2 = duel2.duel.launch(&mut world2, 0, true);
        let launched2 = duel2
            .duel
            .shells
            .iter()
            .find(|s| s.source == id2)
            .expect("pivot-obstructed shell");
        assert!(
            launched2.position.distance_to(barrel2.pivot) < 1e-4,
            "scale={scale}: obstructed pivot must place center at pivot"
        );
    }
}

#[test]
fn landing_forecast_expires_shooter_clearance_and_plot_flight_ticks_match_actual() {
    // 1. High-angle minimum-power shot predicts self-hit at launch (age 0),
    //    matching age >= CLEARANCE_TICKS and actual landing.
    let (mut duel, mut world) = quiet(1.0);
    duel.duel.tanks[0].elevation = 85.0_f32.to_radians();
    duel.duel.tanks[0].speed = cannon::MIN_POWER;
    let tank_pos = world.motion(duel.duel.tanks[0].body).unwrap().position;
    let id = duel.duel.launch(&mut world, 0, true);
    let source = ShotSource {
        owner: duel.duel.tanks[0].body.entity,
        id,
    };
    let at_launch = duel
        .landing(&world, source, None)
        .expect("launch forecast should hit shooter");
    for _ in 0..cannon::CLEARANCE_TICKS {
        step(&mut duel, &mut world);
    }
    let after_clearance = duel
        .landing(&world, source, None)
        .expect("post-clearance forecast should hit shooter");
    assert!(
        at_launch.distance_to(after_clearance) < 0.25,
        "launch forecast {at_launch:?} must match post-clearance {after_clearance:?}"
    );
    assert!(
        at_launch.distance_to(tank_pos) < 3.0,
        "85-deg min-power forecast {at_launch:?} must hit near shooter {tank_pos:?}"
    );

    // 2. Plotted flight_ticks equals actual simulated ticks including the hit tick,
    //    not overestimated from the target surface coordinate.
    let (mut duel, mut world) = quiet(1.0);
    let wall_x = 6.0_f32;
    let wall_id = PhysicsId::new(920_002);
    assert!(world.insert_body(
        BodyId::new(wall_id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(wall_x + 0.5, 5.0),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(wall_id, ColliderRole::PRIMARY, 0),
            0.5,
            20.0,
        )],
    ));
    step(&mut duel, &mut world);
    let mut plot = crate::bot::Plot::at(&duel.duel, &world, 0, Vec2::new(wall_x, 0.0));
    while plot.finished.is_none() {
        plot.advance(&duel.duel, &world, 0);
    }
    let predicted_ticks = plot.flight_ticks().expect("reaching plot flight_ticks");
    let fired = duel
        .duel
        .fire_plot(&mut world, 0, &plot)
        .expect("fire plot");
    let mut actual_ticks = 0_u32;
    for _ in 0..300 {
        actual_ticks += 1;
        step(&mut duel, &mut world);
        if duel.impacts().iter().any(|i| i.source.id == fired) {
            break;
        }
    }
    assert!(
        predicted_ticks.abs_diff(actual_ticks) <= 1,
        "predicted flight_ticks={predicted_ticks} diverged from actual={actual_ticks}"
    );
}

#[test]
fn host_recipient_keys_at_u64_max_and_max_minus_one_receive_deliveries() {
    use engine_material::{Region, SOFT_TISSUE, Section};
    use engine_rapier::world::weapon::{Reachable, Recipient, Recipients};

    struct EdgeKeyHost {
        key: u64,
        pos: Vec2,
        region: Region,
        absorbed: f32,
    }
    impl Recipients for EdgeKeyHost {
        fn near(&self, center: Vec2, radius: f32) -> Vec<Reachable> {
            if self.pos.distance_to(center) - 0.5 <= radius {
                vec![Reachable {
                    recipient: Recipient::Tissue(self.key),
                    center: self.pos,
                    radius: 0.5,
                    thickness: 0.2,
                }]
            } else {
                Vec::new()
            }
        }
        fn region(&self, key: u64) -> Option<(Region, Section)> {
            (key == self.key).then_some((self.region, Section::new(0.2, 0.2)))
        }
        fn absorb(&mut self, key: u64, work: f32) {
            if key == self.key {
                self.absorbed += work;
            }
        }
    }

    for key in [0_u64, 1, u64::MAX - 1, u64::MAX] {
        let (mut duel, mut world) = quiet(1.0);
        let mut host = EdgeKeyHost {
            key,
            pos: Vec2::new(0.0, 20.0),
            region: Region::new(SOFT_TISSUE, 1.0).unwrap(),
            absorbed: 0.0,
        };
        duel.duel.spawn_shell(
            &mut world,
            0,
            Vec2::new(-4.0, 20.0),
            Vec2::new(24.0, 0.0),
            10,
            None,
            700 + (key & 7),
            None,
        );
        for _ in 0..30 {
            let drives = duel.prepare_step(&mut world).unwrap();
            world.step_with_surface_drives(DT, &drives);
            duel.finish_step_with(&mut world, &mut host).unwrap();
            if host.absorbed > 0.0 {
                break;
            }
        }
        assert!(
            host.absorbed > 0.0,
            "host recipient key {key} lost its weapon delivery"
        );
    }
}

#[test]
fn human_and_scripted_interceptions_do_not_delay_cpu_reload_or_bias_aim() {
    // Set up player 0 as human (demo=false, seat 0 human, seat 1 CPU) and
    // intercept CPU 1's recorded shot with a human shot: CPU 1's next_shot
    // must NOT receive the +150 lockstep delay, and CPU-vs-CPU interceptions
    // still apply the delay to the later-firing CPU in both orders.
    for (human_interception, first_to_fire) in [(true, 0), (false, 0), (false, 1)] {
        let config = ScorchedConfig {
            demo: !human_interception,
            cpu_policy: [CpuPolicy::Plotted; 2],
            first_to_fire,
            ..Default::default()
        };
        let mut state = ScorchedState::new(config, 1);
        state.duel.tanks[0].next_shot = 600;
        state.duel.tanks[1].next_shot = 600;
        // Spawn recorded shots on a head-on collision course at identical age.
        let flight0 = state.duel.record_launch(
            &mut state.physics,
            0,
            Vec2::new(-8.0, 26.0),
            Vec2::new(24.0, 4.0),
            false,
        );
        let flight1 = state.duel.record_launch(
            &mut state.physics,
            1,
            Vec2::new(8.0, 26.0),
            Vec2::new(-24.0, 4.0),
            false,
        );
        state.duel.spawn_shell(
            &mut state.physics,
            0,
            Vec2::new(-8.0, 26.0),
            Vec2::new(24.0, 4.0),
            10,
            Some(flight0),
            901,
            None,
        );
        state.duel.spawn_shell(
            &mut state.physics,
            1,
            Vec2::new(8.0, 26.0),
            Vec2::new(-24.0, 4.0),
            10,
            Some(flight1),
            902,
            None,
        );
        for _ in 0..60 {
            use engine_common::Scenario;
            ScorchedScenario::step(
                &mut state,
                &[],
                std::time::Duration::from_secs_f64(1.0 / 60.0),
            );
            if state.duel.shells.is_empty() {
                break;
            }
        }
        assert!(state.duel.shells.is_empty(), "rounds must collide midair");
        if human_interception {
            assert_eq!(
                state.duel.tanks[1].next_shot, 600,
                "human interception must not delay CPU reload"
            );
            assert!(
                !state.duel.bots[1].last_interception_cpu,
                "human interception must not bias CPU aim band"
            );
        } else {
            let delayed = 1 - first_to_fire;
            assert_eq!(
                state.duel.tanks[delayed].next_shot, 750,
                "CPU-vs-CPU interception must delay the non-first CPU (first={first_to_fire})"
            );
            assert_eq!(
                state.duel.tanks[first_to_fire].next_shot, 600,
                "CPU-vs-CPU interception must not delay the first CPU"
            );
            assert!(
                state.duel.bots[0].last_interception_cpu
                    && state.duel.bots[1].last_interception_cpu,
                "CPU-vs-CPU interception must arm band bias for both CPUs"
            );
        }
    }
}

#[test]
fn external_seat_controls_drive_aim_power_fire_and_preserve_cpu_on_other_slot() {
    let mut world = world();
    capture_contacts(&mut world);
    let mut cfg = ScorchedConfig::default();
    cfg.demo = true;
    cfg.cpu_driving = true;
    cfg.cpu_policy = [CpuPolicy::Reactive; 2];
    let mut duel = HostedDuel::attach(
        &mut world,
        cfg,
        17,
        Placement::new(100..2000, Budget::for_limits(cfg.max_grains)),
    )
    .unwrap();
    // Let sprung wheels settle onto the hill before opening fire.
    duel.set_driving(false);
    duel.set_firing(false);
    for _ in 0..45 {
        let drives = duel.prepare_step(&mut world).unwrap();
        world.step_with_surface_drives(DT, &drives);
        duel.finish_step(&mut world).unwrap();
    }
    duel.set_driving(true);
    duel.set_firing(true);
    duel.reset_reload(0);

    let before0 = duel.tank_control_state(0);
    let pos0_before = duel.tanks(&world)[0].motion.position.x;

    // Bind external controls only to slot 0; slot 1 stays on its Reactive CPU.
    let sc0 = SeatControls {
        drive: 1.0,
        aim: 1.0,
        power: 1.0,
        fire: true,
    };
    duel.duel.driving[0].diagnostics.track_speed = -2.;
    duel.set_external_seat(0, Some(sc0));
    assert_eq!(duel.duel.driving[0].diagnostics.track_speed, 0.);
    duel.set_seat_label(0, Some("BRAIN-0".into()));
    assert!(!duel.duel.is_cpu_controlled(0));
    assert!(duel.duel.is_cpu_controlled(1));

    for _ in 0..45 {
        let drives = duel.prepare_step(&mut world).unwrap();
        world.step_with_surface_drives(DT, &drives);
        duel.finish_step(&mut world).unwrap();
    }

    let after0 = duel.tank_control_state(0);
    let pos0_after = duel.tanks(&world)[0].motion.position.x;
    assert!(
        after0.elevation > before0.elevation + 0.35,
        "expected continuous aim slew"
    );
    assert!(
        after0.speed > before0.speed + 6.0,
        "expected continuous power slew"
    );
    assert!(
        pos0_after > pos0_before + 0.5,
        "expected external drive to move tank (before={pos0_before}, after={pos0_after})"
    );
    assert_eq!(
        after0.shots, 1,
        "reload gate must allow exactly 1 shot in 45 ticks (< 75)"
    );
    assert!(!after0.reload_ready);

    // Binding slot 1 too enables neural-vs-neural (both non-CPU).
    duel.set_external_seat(
        1,
        Some(SeatControls {
            drive: -1.0,
            aim: -1.0,
            power: -1.0,
            fire: true,
        }),
    );
    duel.reset_reload(1);
    assert!(!duel.duel.is_cpu_controlled(1));
    let before1 = duel.tank_control_state(1);
    for _ in 0..10 {
        let drives = duel.prepare_step(&mut world).unwrap();
        world.step_with_surface_drives(DT, &drives);
        duel.finish_step(&mut world).unwrap();
    }
    let after1 = duel.tank_control_state(1);
    assert!(after1.elevation < before1.elevation);
    assert!(after1.speed < before1.speed);
    assert_eq!(after1.shots, 1);

    // Updating a live pilot preserves the ramp. Handing the seat back
    // clears the command without modifying the other seat.
    let [own, other] = duel.duel.driving_diagnostics();
    assert!(own.track_speed > 1.);
    duel.set_external_seat(0, Some(sc0));
    assert_eq!(
        duel.duel.driving[0].diagnostics.track_speed,
        own.track_speed
    );
    duel.set_external_seat(0, None);
    assert_eq!(duel.duel.driving[0].diagnostics.track_speed, 0.);
    assert_eq!(duel.duel.driving[0].diagnostics.mode, "idle");
    assert_eq!(
        duel.duel.driving[1].diagnostics.track_speed,
        other.track_speed
    );
    assert!(duel.duel.is_cpu_controlled(0));
}

#[test]
fn clock_scale_combat_duel_throughput_benchmark() {
    // Benchmark 4 combat-only 20-second Clock-scale duels (1,200 ticks each)
    // to establish real single-core simulation cost for Slice 2 curriculum sizing.
    let episodes = 4_usize;
    let ticks_per_ep = 20 * 60_u64;
    let mut total_ticks = 0_u64;
    let mut total_shots = 0_u64;
    let started = std::time::Instant::now();
    for seed in 1..=(episodes as u64) {
        let mut world = world();
        capture_contacts(&mut world);
        let mut cfg = ScorchedConfig {
            shape: GrainShape::Hexagon,
            max_grains: 192,
            demo: true,
            cpu_dodging: [false, true],
            cpu_driving: true,
            cpu_policy: [CpuPolicy::Reactive, CpuPolicy::Reactive],
            cpu_range: FiringRange {
                near: 72.0,
                far: 88.0,
            },
            first_to_fire: 0,
            slumping: true,
            cohesion: BankStrength::Weak,
            ..Default::default()
        };
        let width = 264_u32; // ~132 m Clock cabinet width at 0.5 m cells
        let mut place = Placement::new(100..2000, Budget::for_terrain(cfg.max_grains, width));
        place.terrain_width = width;
        place.spawn_x = [-40.0, 40.0];
        let edge = width as f32 * 0.25 + 5.0;
        place.bounds = Bounds {
            min: Vec2::new(-edge, -40.0),
            max: Vec2::new(edge, 80.0),
        };
        cfg.cpu_policy[0] = CpuPolicy::Sweep;
        let mut duel = HostedDuel::attach(&mut world, cfg, seed, place).unwrap();
        duel.set_firing(true);
        duel.reset_reload(0);
        duel.set_external_seat(
            0,
            Some(SeatControls {
                drive: 0.25,
                aim: 0.1,
                power: 0.2,
                fire: true,
            }),
        );
        for _ in 0..ticks_per_ep {
            let drives = duel.prepare_step(&mut world).unwrap();
            world.step_with_surface_drives(DT, &drives);
            duel.finish_step(&mut world).unwrap();
            total_ticks += 1;
            if duel.winner().is_some() {
                break;
            }
        }
        total_shots += duel.shots();
    }
    let elapsed = started.elapsed().as_secs_f64();
    let ticks_per_sec = total_ticks as f64 / elapsed.max(1e-6);
    let ms_per_ep = elapsed * 1000.0 / episodes as f64;
    eprintln!(
        "Clock-scale Tanks combat bench: {episodes} eps, {total_ticks} ticks, {total_shots} shots in {elapsed:.3}s ({ms_per_ep:.1} ms/ep, {ticks_per_sec:.0} ticks/s, {:.1}x realtime)",
        ticks_per_sec / 60.0
    );
    assert!(total_ticks >= episodes as u64 * 120);
    assert!(total_shots >= episodes as u64);
}

#[test]
fn range_wall_raises_symmetric_steep_barrier_between_level_firing_bays() {
    let mut place = Placement::new(100..200, Budget::for_limits(100));
    place.level_range = true;
    place.spawn_x = [-24.0, 24.0];
    place.range_wall = Some(RangeWall {
        half_width: 13.0,
        height: 8.0,
    });
    assert!((place.hill(0.0, 42) - 3.0).abs() < 1e-5);
    assert!((place.hill(-13.0, 42) - 3.0).abs() < 1e-5);
    assert!((place.hill(13.0, 42) - 3.0).abs() < 1e-5);
    assert!((place.hill(-13.5, 42) - (-1.0)).abs() < 1e-5);
    assert!((place.hill(13.5, 42) - (-1.0)).abs() < 1e-5);
    assert!((place.hill(-14.0, 42) - (-5.0)).abs() < 1e-5);
    assert!((place.hill(14.0, 42) - (-5.0)).abs() < 1e-5);
    let [left, right] = place.landing_positions(42);
    assert!((left.y - right.y).abs() < 1e-5);
    assert!((left.y - (-3.0)).abs() < 1e-5);
}

#[test]
fn attach_rejects_invalid_range_wall_dimensions_without_modifying_world() {
    let invalid_walls = [
        RangeWall {
            half_width: 30.0,
            height: f32::INFINITY,
        },
        RangeWall {
            half_width: f32::NAN,
            height: 8.0,
        },
        RangeWall {
            half_width: 0.0,
            height: 8.0,
        },
        RangeWall {
            half_width: 10.0,
            height: -1.0,
        },
        RangeWall {
            half_width: 10.0,
            height: 40.0,
        },
    ];
    for wall in invalid_walls {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -GRAVITY),
            collect_events: true,
            ..Default::default()
        });
        let config = config(GrainShape::Round);
        let mut place = Placement::new(20_000..60_000, Budget::required(config));
        place.level_range = true;
        place.range_wall = Some(wall);
        assert_eq!(
            HostedDuel::attach(&mut world, config, 42, place).err(),
            Some(HostError::Configuration),
            "invalid wall {wall:?} must be rejected before touching world"
        );
        assert_eq!(world.entity_ids().count(), 0);
    }
}
