use super::*;
use crate::{
    SURFACE_GRAVITY,
    spaceling::{SpacelingControl, SpacelingSpec, shelter::build::Fastening},
    world::{
        BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
        JointRole, PhysicsId, PhysicsWorldConfig,
    },
};
use engine_material::WOOD;
use std::f32::consts::FRAC_PI_2;

const DT: f32 = 1.0 / 60.0;
const VENT_HALF: f32 = 0.21;
const SILL_TOP: f32 = 0.20;
const GANTRY_TOP: f32 = SILL_TOP + SLED_DECK_HEIGHT + 2.0 * ThrusterSpec::HEAVY.half.x;

struct FlatHeavyPad {
    world: PhysicsWorld,
    pad: HeavyLaunchPad,
    booster: Thruster,
    tank: PropellantTank,
    feedstock: Vec<LooseWood>,
    pilot: SpacelingAssembly,
}

fn build_flat_heavy_pad(sled_x: f32, tank_x: f32, pilot_x: f32, pilot_y: f32) -> FlatHeavyPad {
    let gravity = -Vec2::Y * SURFACE_GRAVITY;
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity,
        solver_iterations: 8,
        ..Default::default()
    });
    let ground = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
    let left_sill = ColliderId::new(ground.entity, ColliderRole::PRIMARY, 0);
    let right_sill = ColliderId::new(ground.entity, ColliderRole::PRIMARY, 1);
    let mut ls = ColliderSpec::cuboid(left_sill, 1.8, SILL_TOP * 0.5);
    ls.local_position = Vec2::new(-VENT_HALF - 1.8, SILL_TOP * 0.5);
    let mut rs = ColliderSpec::cuboid(right_sill, 1.8, SILL_TOP * 0.5);
    rs.local_position = Vec2::new(VENT_HALF + 1.8, SILL_TOP * 0.5);
    assert!(world.insert_body(
        ground,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ls, rs],
    ));

    // Lower gantry pier stops the crawler sled at x = 0.0 (-SLED_OUTER_HALF - 4 mm right face).
    let pier = LooseWood {
        body: BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY),
        half: Vec2::new(1.1, 0.28),
        rounded: false,
    };
    let pier_pos = Vec2::new(
        -(SLED_OUTER_HALF + 0.004) - pier.half.x,
        SILL_TOP + pier.half.y,
    );
    assert!(pier.insert(
        &mut world,
        BodySpec {
            position: pier_pos,
            ..Default::default()
        },
    ));
    world
        .insert_connection(
            JointId::new(pier.body.entity, JointRole::PRIMARY),
            ConnectionSpec {
                root_body: ground,
                body: pier.body,
                root: Vec2::new(pier_pos.x, SILL_TOP),
                axis: Vec2::Y,
                connection: Connection::new(WOOD, Beam::new(0.40, 0.40, 0.56)).unwrap(),
                bends: false,
            },
        )
        .unwrap();

    // Cantilevered upper loading deck flush with the heavy booster nose.
    let deck_h = (GANTRY_TOP - (SILL_TOP + 0.56)) * 0.5;
    let gantry_deck = LooseWood {
        body: BodyId::new(PhysicsId::new(3), BodyRole::PRIMARY),
        half: Vec2::new(1.25, deck_h),
        rounded: false,
    };
    let deck_pos = Vec2::new(
        -GANTRY_DECK_EDGE_X - gantry_deck.half.x,
        GANTRY_TOP - deck_h,
    );
    assert!(gantry_deck.insert(
        &mut world,
        BodySpec {
            position: deck_pos,
            ..Default::default()
        },
    ));
    world
        .insert_connection(
            JointId::new(gantry_deck.body.entity, JointRole::PRIMARY),
            ConnectionSpec {
                root_body: pier.body,
                body: gantry_deck.body,
                root: Vec2::new(pier_pos.x, SILL_TOP + 0.56),
                axis: Vec2::Y,
                connection: Connection::new(WOOD, Beam::new(0.40, 0.40, deck_h * 2.0)).unwrap(),
                bends: false,
            },
        )
        .unwrap();

    let sled = CrawlerSled::insert(
        &mut world,
        PhysicsId::new(4),
        BodyMotion {
            position: Vec2::new(sled_x, SILL_TOP + SLED_SKID_HALF_Y),
            angle: 0.0,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
        },
    )
    .unwrap();
    let booster = Thruster::insert_with_spec(
        &mut world,
        PhysicsId::new(5),
        BodyMotion {
            position: Vec2::new(
                sled_x,
                SILL_TOP + SLED_DECK_HEIGHT + ThrusterSpec::HEAVY.half.x,
            ),
            angle: FRAC_PI_2,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
        },
        ThrusterSpec::HEAVY,
        0.0,
    )
    .unwrap();
    let tank = PropellantTank::insert_with_spec(
        &mut world,
        PhysicsId::new(6),
        BodyMotion {
            position: Vec2::new(tank_x, GANTRY_TOP + TankSpec::HEAVY.half.x),
            angle: FRAC_PI_2,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
        },
        TankSpec::HEAVY,
        0.0,
    )
    .unwrap();

    // Two standard 75 kg (0.50 m x 0.50 m) workshop timber blocks.
    let mut feedstock = Vec::new();
    for (i, x) in [-1.55_f32, -2.20].into_iter().enumerate() {
        let block = LooseWood {
            body: BodyId::new(PhysicsId::new(10 + i as u64), BodyRole::PRIMARY),
            half: Vec2::splat(0.25),
            rounded: false,
        };
        assert!(block.insert(
            &mut world,
            BodySpec {
                position: Vec2::new(x, GANTRY_TOP + 0.25),
                ..Default::default()
            },
        ));
        feedstock.push(block);
    }

    let spec = SpacelingSpec::default();
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        PhysicsId::new(20),
        Vec2::new(pilot_x, pilot_y + spec.half_height() + 0.02),
        0.0,
        spec,
    )
    .unwrap();
    assert!(pilot.equip_jetpack(1.0));
    for _ in 0..45 {
        pilot.apply_control(&mut world, SpacelingControl::default(), gravity, DT);
        world.step(DT);
    }

    let pad = HeavyLaunchPad {
        sled,
        sled_support: right_sill,
        sled_lock: JointId::new(sled.body().entity, JointRole::PRIMARY),
        gantry_deck,
        clamp: JointId::new(booster.body().entity, JointRole::PRIMARY),
        harness: JointId::new(pilot.body().entity, JointRole::new(31)),
        payload: None,
    };
    FlatHeavyPad {
        world,
        pad,
        booster,
        tank,
        feedstock,
        pilot,
    }
}

#[test]
fn heavy_booster_cannot_be_lifted_by_hand_but_rolls_across_pit_on_crawler_sled() {
    let gravity = -Vec2::Y * SURFACE_GRAVITY;

    // 1. Prove the 135 kg heavy booster (2.43 kN weight > 2.2 kN grip limit)
    //    cannot be hoisted off solid ground by hand + jetpack.
    let mut bare = build_flat_heavy_pad(0.95, -0.82, 1.45, SILL_TOP);
    // Remove sled so the booster rests directly on the solid right sill.
    assert!(bare.world.remove_entity(bare.pad.sled.body().entity));
    for _ in 0..45 {
        bare.pilot
            .apply_control(&mut bare.world, SpacelingControl::default(), gravity, DT);
        bare.world.step(DT);
    }
    let start_y = bare.world.motion(bare.booster.body()).unwrap().position.y;
    let booster_x = bare.world.motion(bare.booster.body()).unwrap().position.x;
    // Walk up to the booster and grip it.
    let mut facing = -1.0_f32;
    for _ in 0..90 {
        let px = bare.world.motion(bare.pilot.body()).unwrap().position.x;
        let walk = if px - booster_x > 0.56 { -0.5 } else { 0.0 };
        bare.pilot.apply_control(
            &mut bare.world,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            gravity,
            DT,
        );
        bare.world.step(DT);
        if bare
            .pilot
            .try_grip(&mut bare.world, bare.booster.collider(), facing)
        {
            break;
        }
    }
    assert!(
        bare.pilot.grip(&bare.world).is_some(),
        "pilot should reach and grip the heavy booster"
    );
    let mut peak_lift = 0.0_f32;
    for _ in 0..45 {
        bare.pilot.apply_control(
            &mut bare.world,
            SpacelingControl {
                walk: 0.0,
                jump_held: true,
            },
            gravity,
            DT,
        );
        bare.world.step(DT);
        let lift = bare.world.motion(bare.booster.body()).unwrap().position.y - start_y;
        peak_lift = peak_lift.max(lift);
    }
    let end_y = bare.world.motion(bare.booster.body()).unwrap().position.y;
    assert!(
        peak_lift < 0.12 && (end_y - start_y).abs() < 0.05,
        "135 kg booster may rock slightly on one edge under 2.2 kN grip, but must not hoist off the deck (weight 2.43 kN > 2.2 kN); peak_lift={peak_lift:.3} m, end_dy={:.3} m",
        end_y - start_y
    );

    // 2. Now put the 135 kg booster in the CrawlerSled staged at x = +0.95 m
    //    on the right rail: exhaust is blocked off-pad, locking is refused, and
    //    pushing the sled rolls smoothly across the 0.35 m vent pit to x = 0.0.
    let mut h = build_flat_heavy_pad(0.95, -0.82, 1.88, SILL_TOP);
    assert!(!h.booster.exhaust_clear(&h.world));
    assert!(
        h.pad
            .lock_fit(&h.pilot, &h.world, &h.booster, -1.0)
            .is_none()
    );

    facing = -1.0;
    for _ in 0..90 {
        let sled_x = h.world.motion(h.pad.sled.body()).unwrap().position.x;
        let px = h.world.motion(h.pilot.body()).unwrap().position.x;
        let walk = if px - (sled_x + SLED_OUTER_HALF) > 0.20 {
            -0.5
        } else {
            0.0
        };
        h.pilot.apply_control(
            &mut h.world,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            gravity,
            DT,
        );
        h.world.step(DT);
        if h.pilot
            .try_grip(&mut h.world, h.pad.sled.handle_collider(), facing)
        {
            break;
        }
    }
    assert!(
        h.pilot.grip(&h.world).is_some(),
        "pilot should grip the crawler sled handle"
    );
    let mut min_sled_y = f32::INFINITY;
    for _ in 0..360 {
        let sled_pose = h.world.motion(h.pad.sled.body()).unwrap();
        min_sled_y = min_sled_y.min(sled_pose.position.y);
        let walk = if sled_pose.position.x > 0.015 {
            -0.55
        } else {
            0.0
        };
        h.pilot.apply_control(
            &mut h.world,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            gravity,
            DT,
        );
        h.world.step(DT);
        if sled_pose.position.x <= 0.015 {
            break;
        }
    }
    h.pilot.release_grip(&mut h.world);
    for _ in 0..45 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    let end_sled = h.world.motion(h.pad.sled.body()).unwrap();
    let end_booster = h.world.motion(h.booster.body()).unwrap();
    assert!(
        end_sled.position.x.abs() < 0.03,
        "sled should reach gantry stop at x=0, got x={:.3}",
        end_sled.position.x
    );
    assert!(
        min_sled_y >= SILL_TOP + SLED_SKID_HALF_Y - 0.02,
        "sled should bridge the 0.35 m vent pit without dipping, min_y={min_sled_y:.3}"
    );
    assert!(
        end_booster.position.x.abs() < 0.03 && h.booster.exhaust_clear(&h.world),
        "booster should be centered over clear exhaust pit: x={:.3}, clear={}",
        end_booster.position.x,
        h.booster.exhaust_clear(&h.world)
    );
}

#[test]
fn heavy_pad_assembles_presses_fuel_latches_harness_launches_and_cuts_on_bailout() {
    let gravity = -Vec2::Y * SURFACE_GRAVITY;
    // Start with sled rolled to x = 0.0 and dry tank staged on the gantry deck
    // (real operational sequence: lock sled first, then mount tank, fuel, harness).
    let mut h = build_flat_heavy_pad(0.0, -0.82, 0.90, SILL_TOP);
    let mut tool = Fastening::default();

    // 1. Lock the crawler sled over the exhaust pit.
    assert!(!h.pad.sled_locked(&h.world));
    for _ in 0..65 {
        tool.work_heavy_launch(
            h.pad,
            &h.booster,
            &mut h.tank,
            &h.feedstock,
            &mut h.pilot,
            &mut h.world,
            -1.0,
            true,
            DT,
        );
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    tool.interrupt(false);
    assert!(h.pad.sled_locked(&h.world), "sled should lock over pit");

    // 2. Seat the dry 45 kg tank onto the booster nose, stand on gantry deck, and clamp.
    let spec = h.pilot.spec();
    assert!(h.world.set_pose(
        h.tank.body(),
        Vec2::new(0.0, GANTRY_TOP + TankSpec::HEAVY.half.x + 0.002),
        FRAC_PI_2,
        true
    ));
    assert!(h.world.set_pose(
        h.pilot.body(),
        Vec2::new(-0.48, GANTRY_TOP + spec.half_height() + 0.01),
        0.0,
        true
    ));
    for _ in 0..45 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    for _ in 0..75 {
        tool.work_heavy_launch(
            h.pad,
            &h.booster,
            &mut h.tank,
            &h.feedstock,
            &mut h.pilot,
            &mut h.world,
            1.0,
            true,
            DT,
        );
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    tool.interrupt(false);
    assert!(
        h.pad.mounted(&h.world, &h.booster, &h.tank),
        "heavy tank should clamp axially onto booster"
    );

    // 3. Stage both 75 kg blocks inside FEED_RANGE behind pilot and press them into fuel.
    for expected_fuel in [0.075_f32, 0.150] {
        let block = h.feedstock[0];
        assert!(
            h.world
                .set_pose(block.body, Vec2::new(-0.90, GANTRY_TOP + 0.25), 0.0, true)
        );
        for _ in 0..20 {
            h.pilot
                .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
            h.world.step(DT);
        }
        let mut consumed = None;
        for _ in 0..65 {
            if let Some(id) = tool.work_heavy_launch(
                h.pad,
                &h.booster,
                &mut h.tank,
                &h.feedstock,
                &mut h.pilot,
                &mut h.world,
                1.0,
                true,
                DT,
            ) {
                consumed = Some(id);
                break;
            }
            h.pilot
                .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
            h.world.step(DT);
        }
        tool.interrupt(false);
        let id = consumed.expect("75 kg workshop block should press into heavy tank");
        h.feedstock.retain(|p| p.body.entity != id);
        assert!(
            (h.tank.fuel() - expected_fuel).abs() < 1e-5,
            "expected {expected_fuel} t fuel, got {}",
            h.tank.fuel()
        );
    }
    assert!((h.world.body_mass(h.tank.body()).unwrap() - 0.195).abs() < 1e-5);

    // 4. Cannot ignite before strapping into the crew harness.
    assert!(!h.pad.ready(&h.pilot, &h.world, &h.booster, &h.tank));
    assert!(
        h.pad
            .ignite(&h.pilot, &mut h.world, &mut h.booster, &mut h.tank, 0.0, DT)
            .is_none()
    );

    // 5. Climb onto the tank's top crew deck and bolt the structural harness.
    let tank_top = GANTRY_TOP + 2.0 * TankSpec::HEAVY.half.x;
    assert!(h.world.set_pose(
        h.pilot.body(),
        Vec2::new(0.0, tank_top + spec.half_height() + 0.01),
        0.0,
        true
    ));
    for _ in 0..45 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    for _ in 0..75 {
        tool.work_heavy_launch(
            h.pad,
            &h.booster,
            &mut h.tank,
            &h.feedstock,
            &mut h.pilot,
            &mut h.world,
            1.0,
            true,
            DT,
        );
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    tool.interrupt(false);
    assert!(
        h.pad.harnessed(&h.pilot, &h.world, &h.tank),
        "pilot should be strapped into the real crew harness"
    );
    assert!(h.pad.ready(&h.pilot, &h.world, &h.booster, &h.tank));

    // 6. Ignite and ride 1.0 s of 14.4 kN thrust carrying the full 250.7 kg pilot!
    let start_pilot_y = h.world.motion(h.pilot.body()).unwrap().position.y;
    let flight = h
        .pad
        .ignite(&h.pilot, &mut h.world, &mut h.booster, &mut h.tank, 0.0, DT)
        .expect("crewed ignition should succeed");
    h.pilot
        .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
    h.world.step(DT);
    h.world.clear_body_forces(h.booster.body());

    for _ in 0..59 {
        let burned = flight.fire(&mut h.world, &mut h.booster, &mut h.tank, 0.0, DT);
        assert!(burned > 0.0, "burn should stay active while harnessed");
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
        h.world.clear_body_forces(h.booster.body());
    }
    let climbed = h.world.motion(h.pilot.body()).unwrap().position.y - start_pilot_y;
    assert!(
        climbed > 3.0,
        "full 580.7 kg crewed stack should climb > 3 m in 1.0 s under 18 m/s^2 gravity, got {climbed:.2} m"
    );
    assert!(h.pad.harnessed(&h.pilot, &h.world, &h.tank));
    assert!(h.pad.mounted(&h.world, &h.booster, &h.tank));

    // 7. Mid-burn bailout: detaching the harness immediately cuts thrust and
    //    preserves remaining propellant.
    let fuel_at_bailout = h.tank.fuel();
    assert!(fuel_at_bailout > 0.09);
    assert!(h.pilot.detach_harness(&mut h.world));
    assert!(h.pilot.harness(&h.world).is_none());
    assert_eq!(
        flight.fire(&mut h.world, &mut h.booster, &mut h.tank, 0.0, DT),
        0.0,
        "unlatching mid-burn must close the engine valve immediately"
    );
    assert_eq!(h.tank.fuel(), fuel_at_bailout);
}

#[test]
fn payload_stage_clamps_atop_heavy_tank_gates_harness_and_survives_live_burn() {
    let mut h = build_flat_heavy_pad(0.0, -0.74, -0.58, GANTRY_TOP);
    let gravity = Vec2::new(0.0, -SURFACE_GRAVITY);
    let spec = SpacelingSpec::default();
    let mut tool = Fastening::default();

    // Insert a real 45 kg forged upper-stage spacecraft core beside the pad.
    let core_id = PhysicsId::new(30);
    let core_half = Vec2::new(0.26, 0.17);
    let core_body = BodyId::new(core_id, BodyRole::PRIMARY);
    let core_mass = 0.045_f32;
    let mut core_col = ColliderSpec::cuboid(
        ColliderId::new(core_id, ColliderRole::PRIMARY, 0),
        core_half.x,
        core_half.y,
    );
    core_col.friction = 0.75;
    core_col.mass_properties = Some(ColliderMassProperties {
        center: Vec2::ZERO,
        mass: core_mass,
        inertia: core_mass * (core_half.x * core_half.x + core_half.y * core_half.y) / 3.0,
    });
    assert!(h.world.insert_body(
        core_body,
        BodySpec {
            position: Vec2::new(-2.4, GANTRY_TOP + core_half.y + 0.01),
            ccd_enabled: true,
            additional_solver_iterations: 12,
            ..Default::default()
        },
        &[core_col],
    ));
    let core = LooseWood {
        body: core_body,
        half: core_half,
        rounded: false,
    };
    let core_clamp = JointId::new(core_id, JointRole::PRIMARY);
    h.pad.payload = Some(PayloadStage {
        body: core,
        clamp: core_clamp,
    });

    // 1. Lock sled and clamp heavy tank onto booster nose.
    assert!(h.world.set_pose(
        h.pilot.body(),
        Vec2::new(SLED_OUTER_HALF + 0.25, SILL_TOP + spec.half_height() + 0.01),
        0.0,
        true
    ));
    for _ in 0..30 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    for _ in 0..75 {
        tool.work_heavy_launch(
            h.pad,
            &h.booster,
            &mut h.tank,
            &h.feedstock,
            &mut h.pilot,
            &mut h.world,
            -1.0,
            true,
            DT,
        );
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    tool.interrupt(false);
    assert!(h.pad.sled_locked(&h.world));

    let booster_nose =
        h.world.motion(h.booster.body()).unwrap().position.y + ThrusterSpec::HEAVY.half.x;
    assert!(h.world.set_pose(
        h.tank.body(),
        Vec2::new(0.0, booster_nose + TankSpec::HEAVY.half.x),
        std::f32::consts::FRAC_PI_2,
        true
    ));
    assert!(h.world.set_pose(
        h.pilot.body(),
        Vec2::new(-0.62, GANTRY_TOP + spec.half_height() + 0.01),
        0.0,
        true
    ));
    for _ in 0..35 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    for _ in 0..75 {
        tool.work_heavy_launch(
            h.pad,
            &h.booster,
            &mut h.tank,
            &h.feedstock,
            &mut h.pilot,
            &mut h.world,
            1.0,
            true,
            DT,
        );
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    tool.interrupt(false);
    assert!(h.pad.mounted(&h.world, &h.booster, &h.tank));
    assert!(!h.pad.payload_mounted(&h.world, &h.tank));

    // Press both 75 kg blocks into 150 kg propellant.
    for _ in 0..2 {
        let block = h.feedstock[0];
        assert!(
            h.world
                .set_pose(block.body, Vec2::new(-0.90, GANTRY_TOP + 0.25), 0.0, true)
        );
        for _ in 0..25 {
            h.pilot
                .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
            h.world.step(DT);
        }
        for _ in 0..75 {
            if let Some(consumed) = tool.work_heavy_launch(
                h.pad,
                &h.booster,
                &mut h.tank,
                &h.feedstock,
                &mut h.pilot,
                &mut h.world,
                1.0,
                true,
                DT,
            ) {
                h.feedstock.retain(|p| p.body.entity != consumed);
                break;
            }
            h.pilot
                .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
            h.world.step(DT);
        }
        tool.interrupt(false);
    }
    assert!((h.tank.fuel() - TankSpec::HEAVY.capacity).abs() < 1e-4);

    // 2. Attempting to harness directly onto the tank while payload is
    //    unmounted must be refused honestly.
    let tank_top = h.world.motion(h.tank.body()).unwrap().position.y + TankSpec::HEAVY.half.x;
    assert!(h.world.set_pose(
        h.pilot.body(),
        Vec2::new(0.0, tank_top + spec.half_height() + 0.01),
        0.0,
        true
    ));
    for _ in 0..30 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    assert!(
        h.pad
            .harness_fit(&h.pilot, &h.world, &h.booster, &h.tank)
            .is_none(),
        "harness must refuse raw tank when payload stage is required"
    );

    // 3. Seat the 45 kg StarshipCore atop the fueled tank and clamp it.
    assert!(
        h.world
            .set_pose(core.body, Vec2::new(0.0, tank_top + core_half.y), 0.0, true)
    );
    assert!(h.world.set_pose(
        h.pilot.body(),
        Vec2::new(-0.62, GANTRY_TOP + spec.half_height() + 0.01),
        0.0,
        true
    ));
    for _ in 0..35 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    let mut saw_clamping_payload = false;
    for _ in 0..75 {
        tool.work_heavy_launch(
            h.pad,
            &h.booster,
            &mut h.tank,
            &h.feedstock,
            &mut h.pilot,
            &mut h.world,
            1.0,
            true,
            DT,
        );
        saw_clamping_payload |= tool.clamping_payload();
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    tool.interrupt(false);
    assert!(saw_clamping_payload);
    assert!(
        h.pad.payload_mounted(&h.world, &h.tank),
        "45 kg payload stage should clamp onto the fueled tank"
    );

    // 4. Stand atop the bolted StarshipCore, latch harness, and ignite!
    let core_top = h.world.motion(core.body).unwrap().position.y + core_half.y;
    assert!(h.world.set_pose(
        h.pilot.body(),
        Vec2::new(0.0, core_top + spec.half_height() + 0.01),
        0.0,
        true
    ));
    for _ in 0..40 {
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    for _ in 0..75 {
        tool.work_heavy_launch(
            h.pad,
            &h.booster,
            &mut h.tank,
            &h.feedstock,
            &mut h.pilot,
            &mut h.world,
            1.0,
            true,
            DT,
        );
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
    }
    tool.interrupt(false);
    assert!(h.pad.harnessed(&h.pilot, &h.world, &h.tank));
    assert!(h.pad.ready(&h.pilot, &h.world, &h.booster, &h.tank));

    let start_core_y = h.world.motion(core.body).unwrap().position.y;
    let flight = h
        .pad
        .ignite(&h.pilot, &mut h.world, &mut h.booster, &mut h.tank, 0.0, DT)
        .expect("3-stage crewed ignition with payload should succeed");
    h.pilot
        .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
    h.world.step(DT);
    h.world.clear_body_forces(h.booster.body());
    for _ in 0..59 {
        let burned = flight.fire(&mut h.world, &mut h.booster, &mut h.tank, 0.0, DT);
        assert!(burned > 0.0);
        h.pilot
            .apply_control(&mut h.world, SpacelingControl::default(), gravity, DT);
        h.world.step(DT);
        h.world.clear_body_forces(h.booster.body());
    }
    let climbed = h.world.motion(core.body).unwrap().position.y - start_core_y;
    assert!(
        climbed > 2.0,
        "full 625.7 kg 3-stage stack should climb > 2 m in 1.0 s at 18 m/s^2, got {climbed:.2} m"
    );

    // 5. Removing payload clamp immediately cuts booster thrust without
    //    spending remaining fuel (honest stage-separation safety).
    let fuel_left = h.tank.fuel();
    assert!(h.world.remove_connection(core_clamp));
    assert_eq!(
        flight.fire(&mut h.world, &mut h.booster, &mut h.tank, 0.0, DT),
        0.0
    );
    assert_eq!(h.tank.fuel(), fuel_left);
}
