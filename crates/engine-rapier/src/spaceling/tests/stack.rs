use super::*;
use crate::{
    spaceling::{
        grip::HandAction,
        joinery::{TimberPeg, TimberStack},
        shelter::build::{BuildStage, Fastening, ShelterBuilder, ShelterSite},
        swimming::SwimSample,
    },
    tree::LooseWood,
    world::{JointId, JointRole},
};

mod loft;
mod splice;

const FOOT: JointId = JointId::new(PhysicsId::new(3), JointRole::PRIMARY);
const SEAM: JointId = JointId::new(PhysicsId::new(4), JointRole::PRIMARY);

fn advance(world: &mut PhysicsWorld, pilot: &mut SpacelingAssembly, steps: usize) {
    for _ in 0..steps {
        let gravity = world.gravity();
        pilot.apply_control(world, SpacelingControl::default(), gravity, DT);
        world.step(DT);
    }
}

fn moving_floor(angle: f32, velocity: Vec2, span: f32) -> (PhysicsWorld, ColliderId) {
    moving_floor_with(angle, velocity, span, PhysicsWorldConfig::default())
}

fn moving_floor_with(
    angle: f32,
    velocity: Vec2,
    span: f32,
    config: PhysicsWorldConfig,
) -> (PhysicsWorld, ColliderId) {
    let up = Vec2::Y.rotate_radians(angle);
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: GRAVITY.rotate_radians(angle),
        ..config
    });
    let support = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 0);
    assert!(world.insert_body(
        BodyId::new(FLOOR, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::KinematicVelocity,
            position: up * -0.5,
            angle,
            linear_velocity: velocity,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(support, span * 0.5, 0.5)],
    ));
    (world, support)
}

// A known pair of blocks isolates the reach and contact checks from
// the flight that delivers the upper block in the shelter trial.
fn stack(
    angle: f32,
    speed: f32,
    side: f32,
    offset: f32,
) -> (PhysicsWorld, SpacelingAssembly, TimberStack) {
    let up = Vec2::Y.rotate_radians(angle);
    let out = right(up) * side;
    let velocity = out * speed;
    let (mut world, support) = moving_floor(angle, velocity, 6.);
    let block = |world: &mut PhysicsWorld, id: JointId, position| {
        let wood = LooseWood {
            body: BodyId::new(id.entity, BodyRole::PRIMARY),
            half: Vec2::new(0.25, 0.25),
            rounded: false,
        };
        assert!(wood.insert(
            world,
            BodySpec {
                position,
                angle,
                linear_velocity: velocity,
                ..Default::default()
            }
        ));
        wood
    };
    let lower = block(&mut world, FOOT, up * 0.25);
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        up * 0.45 + out * 0.56,
        angle,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    advance(&mut world, &mut pilot, 35);
    let peg = TimberPeg {
        timber: lower,
        support,
        foot: FOOT,
    };
    assert!(!peg.fasten(&pilot, &mut world, side));
    assert!(peg.fasten(&pilot, &mut world, -side));
    advance(&mut world, &mut pilot, 40);
    let bottom = world.motion(lower.body).unwrap().position;
    let upper = block(&mut world, SEAM, bottom + out * offset + up * 0.505);
    advance(&mut world, &mut pilot, 125);
    (
        world,
        pilot,
        TimberStack {
            lower,
            upper: upper.into(),
            support: FOOT,
        },
    )
}

#[test]
fn the_builder_compensates_for_drag_in_both_directions_on_moving_ground() {
    // Carry the roof into the drag, mirror the job, then reverse travel.
    for (angle, speed, side) in [(0.8, 1.5, 1.), (2.7, -3., -1.), (-2.4, -2.5, 1.)] {
        for (raised, splice) in [(false, false), (true, false), (true, true)] {
            build_on_moving_floor(angle, speed, side, raised, splice, Default::default());
        }
    }
}

#[test]
fn brake_as_the_wall_block_swings_back_under_the_boots() {
    // The tighter grip constraint transfers enough torque to tip the
    // pilot past 45° on the way back to the raised base.
    build_on_moving_floor(0., -3., 1., true, true, tighter_solver());
}

fn tighter_solver() -> PhysicsWorldConfig {
    PhysicsWorldConfig {
        solver_iterations: 8,
        internal_stabilization_iterations: 2,
        max_ccd_substeps: 2,
        ..Default::default()
    }
}

#[test]
fn moving_to_the_inset_hole_needs_a_fresh_second_even_with_the_button_held() {
    use crate::spaceling::joinery::BraceHole;

    // A slow drift lets the wider hole fit briefly before the post
    // rocks out of contact. The suit can still reach the inner hole.
    let (mut world, mut pilot, site) = yard(0., 0.05, 1., true, true, tighter_solver());
    let mut facing = -1.;
    let mut builder = ShelterBuilder::default();
    let mut work = Fastening::default();
    let mut switched = None;
    for tick in 0..45 * 60 {
        let previous = work.progress();
        let change = builder.stage() == BuildStage::Brace && previous > DT && {
            let fits = |hole| {
                site.base
                    .inside_fit(site.floor.unwrap(), &pilot, &world, facing, hole)
                    .is_some()
            };
            !fits(BraceHole::Wide) && fits(BraceHole::Inset)
        };
        drive(
            &mut world,
            &mut pilot,
            site,
            &mut builder,
            &mut work,
            &mut facing,
        );
        if change && switched.is_none() && builder.fasten_held() {
            assert_eq!(work.progress(), DT);
            switched = Some(tick);
        }
        if site.reinforced(&world) {
            assert_eq!(tick + 1 - switched.expect("the pilot changed holes"), 60);
            let [a, b] = [site.base.foot, site.inside_foot.unwrap()]
                .map(|pin| world.connection_pose(pin).unwrap().0);
            assert!((a.distance_to(b) - 0.2375).abs() < 0.005);
            return;
        }
    }
    panic!("the builder never braced the wall");
}

fn yard(
    angle: f32,
    speed: f32,
    side: f32,
    raised: bool,
    splice: bool,
    config: PhysicsWorldConfig,
) -> (PhysicsWorld, SpacelingAssembly, ShelterSite) {
    use crate::spaceling::joinery::{TimberBeam, TimberEnd};
    use crate::spaceling::shelter::build::{FLOORBOARD_HALF, RAISED_BASE_HALF};
    use crate::tree::DRAG;

    let up = Vec2::Y.rotate_radians(angle);
    let out = right(up) * side;
    let velocity = right(up) * speed;
    let (mut world, support) = moving_floor_with(angle, velocity, 12., config);
    let mut stock = |joint: JointId, offset: f32, half: Vec2, turned: bool| {
        let wood = LooseWood {
            body: BodyId::new(joint.entity, BodyRole::PRIMARY),
            half,
            rounded: false,
        };
        assert!(wood.insert(
            &mut world,
            BodySpec {
                position: out * offset + up * if turned { half.x } else { half.y },
                angle: if turned {
                    angle + std::f32::consts::FRAC_PI_2
                } else {
                    angle
                },
                linear_velocity: velocity,
                linear_damping: DRAG,
                angular_damping: DRAG,
                can_sleep: false,
                ccd_enabled: true,
                ..Default::default()
            }
        ));
        wood
    };
    let half = Vec2::new(0.25, 0.25);
    let roof_joint = JointId::new(PhysicsId::new(5), JointRole::PRIMARY);
    let base = if raised { RAISED_BASE_HALF } else { half };
    let site = ShelterSite {
        base: TimberPeg {
            timber: stock(FOOT, 0., base, raised),
            support,
            foot: FOOT,
        },
        block: stock(SEAM, 1.70, half, false),
        roof: if splice {
            TimberBeam {
                middle: stock(roof_joint, -2.75, FLOORBOARD_HALF, true),
                ends: Some([(7, -2.13), (8, -3.37)].map(|(id, x)| {
                    let seam = JointId::new(PhysicsId::new(id), JointRole::PRIMARY);
                    TimberEnd {
                        plank: stock(seam, x, FLOORBOARD_HALF, true),
                        seam,
                    }
                })),
            }
        } else {
            stock(
                roof_joint,
                if raised { -2.75 } else { -2.15 },
                Vec2::new(0.8, 0.125),
                false,
            )
            .into()
        },
        floor: raised.then(|| {
            let foot = JointId::new(PhysicsId::new(6), JointRole::PRIMARY);
            TimberPeg {
                timber: stock(foot, -1.12, FLOORBOARD_HALF, true),
                support,
                foot,
            }
        }),
        wall_joint: SEAM,
        roof_joint,
        inside_foot: splice.then(|| JointId::new(FOOT.entity, JointRole::new(1))),
    };
    let spec = SpacelingSpec::default();
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        out * 0.63 + up * spec.half_height(),
        angle,
        spec,
    )
    .unwrap();
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    assert!(pilot.equip_jetpack(1.));
    (world, pilot, site)
}

fn build_on_moving_floor(
    angle: f32,
    speed: f32,
    side: f32,
    raised: bool,
    splice: bool,
    config: PhysicsWorldConfig,
) {
    let (mut world, mut pilot, site) = yard(angle, speed, side, raised, splice, config);
    let velocity = right(Vec2::Y.rotate_radians(angle)) * speed;
    let mut facing = -side;
    let mut builder = ShelterBuilder::default();
    let mut work = Fastening::default();
    let seconds = if splice {
        45
    } else if raised {
        38
    } else {
        30
    };
    for _ in 0..seconds * 60 {
        drive(
            &mut world,
            &mut pilot,
            site,
            &mut builder,
            &mut work,
            &mut facing,
        );
        for end in site.roof.ends.into_iter().flatten() {
            if let Some(seam) = world.connection(end.seam) {
                assert!(
                    seam.load.utilization < 1.,
                    "overloaded {:?} during {:?} at {speed} m/s",
                    end.seam,
                    builder.stage()
                );
            }
        }
    }
    assert_eq!(builder.stage(), BuildStage::Inside, "speed {speed}");
    assert!(site.intact(&world));
    if let Some(board) = site.floor {
        assert_eq!(
            pilot
                .snapshot(&world)
                .unwrap()
                .support
                .unwrap()
                .collider
                .entity,
            board.timber.body.entity
        );
    }
    assert!(pilot.grip(&world).is_none());
    assert_eq!(pilot.snapshot(&world).unwrap().knockdowns, 0);
    if splice {
        check_wave(
            &mut world, &mut pilot, site, builder, facing, side, velocity,
        );
    }
}

fn drive(
    world: &mut PhysicsWorld,
    pilot: &mut SpacelingAssembly,
    site: ShelterSite,
    builder: &mut ShelterBuilder,
    work: &mut Fastening,
    facing: &mut f32,
) -> HandAction {
    let action = builder.decide(site, pilot, world, *facing, DT);
    pilot.control_grip(world, facing, action.walk, action.toggle, |id| {
        id != site.base.support
    });
    if builder.fasten_held() {
        assert_eq!(action.walk, 0.);
        assert!(!action.jump_held && !action.toggle);
    }
    work.apply(site, pilot, world, *facing, builder.fasten_held(), DT);
    let control = SpacelingControl {
        walk: action.walk,
        jump_held: action.jump_held,
    };
    let gravity = world.gravity();
    world.clear_body_forces(pilot.body());
    pilot.apply_swim_forces(world, control);
    pilot.apply_control(world, control, gravity, DT);
    world.step(DT);
    action
}

// A single wave at the visor. The escape target must travel with
// the floor in both directions, even when gravity is tilted.
fn check_wave(
    world: &mut PhysicsWorld,
    pilot: &mut SpacelingAssembly,
    site: ShelterSite,
    mut builder: ShelterBuilder,
    mut facing: f32,
    side: f32,
    velocity: Vec2,
) {
    let up = pilot.snapshot(world).unwrap().up;
    let out = right(up) * side;
    let mut work = Fastening::default();
    // With drag pulling the post away from the second hole, the
    // base can lean too far to seat the optional pin. The exit
    // works with either footing.
    if !site.reinforced(world) {
        let base = world.motion(site.base.timber.body).unwrap();
        let normal = Vec2::from_radians(base.angle);
        let at = base.position
            - normal * site.base.timber.half.x
            - right(normal) * side * site.base.timber.half.y * 0.5;
        let (under, _) = world.nearest_boundary_point(site.base.support, at).unwrap();
        assert!(at.distance_to(under) > crate::spaceling::joinery::GAP);
    }
    pilot.update_water_immersion(
        Some(SwimSample {
            up,
            submerged_fraction: 1.,
            visor_submerged: true,
            water_velocity: velocity,
        }),
        DT,
    );
    let post = world.motion(site.base.timber.body).unwrap();
    let paddle = drive(world, pilot, site, &mut builder, &mut work, &mut facing);
    assert_eq!(builder.stage(), BuildStage::SeekAir);
    assert!(paddle.walk * side < 0. && !paddle.jump_held && !paddle.toggle);
    let goal = builder.goal().unwrap();
    assert!((post.position - goal.position).dot(out) > 2.5);
    assert!(goal.velocity.distance_to(velocity) < 0.01);

    pilot.update_water_immersion(None, DT);
    let mut returning = false;
    for _ in 0..8 * 60 {
        drive(world, pilot, site, &mut builder, &mut work, &mut facing);
        returning |= builder.stage() == BuildStage::Return;
    }
    assert!(returning);
    assert_eq!(builder.stage(), BuildStage::Inside);
    let boots = pilot.snapshot(world).unwrap().support.unwrap();
    assert_eq!(
        boots.collider.entity,
        site.floor.unwrap().timber.body.entity
    );
}

#[test]
fn join_from_either_side_on_moving_ground_without_repositioning() {
    for (angle, speed, side) in [(0., 0., 1.), (0.9, 1.7, -1.), (-1.4, -0.8, 1.)] {
        let (mut world, mut pilot, pair) = stack(angle, speed, side, 0.045);
        assert!(pair.fitting_point(&pilot, &world, -side).is_some());
        assert!(!pair.fasten(&pilot, &mut world, side, SEAM));
        assert!(!pair.fasten(&pilot, &mut world, -side, FOOT));
        let poses =
            |w: &PhysicsWorld| [pair.lower, pair.upper.middle].map(|p| w.motion(p.body).unwrap());
        let before = poses(&world);
        assert!(pair.fasten(&pilot, &mut world, -side, SEAM));
        assert_eq!(before, poses(&world));
        assert!(!pair.fasten(
            &pilot,
            &mut world,
            -side,
            JointId::new(SPACELING, JointRole::PRIMARY)
        ));
        advance(&mut world, &mut pilot, 120);
        assert!(pair.secured(&world, SEAM));
        assert!(world.connection(SEAM).unwrap().load.axial < -1.);
        assert!(world.remove_connection(FOOT));
        assert!(!pair.secured(&world, SEAM));
        assert!(world.contains_joint(SEAM));
    }
}

#[test]
fn a_slipping_block_an_occupied_hand_or_a_lost_peg_interrupt_the_fit() {
    let (mut world, mut pilot, pair) = stack(0., 0., 1., 0.045);
    assert!(pair.fitting_point(&pilot, &world, -1.).is_some());
    let upper = pair.upper.middle.body;
    let id = ColliderId::new(upper.entity, ColliderRole::PRIMARY, 0);
    assert!(pilot.try_grip(&mut world, id, -1.));
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    assert!(pilot.release_grip(&mut world));
    assert!(world.set_velocity(upper, Vec2::X, 0., true));
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    assert!(world.set_velocity(upper, Vec2::ZERO, 0., true));
    assert!(pair.fitting_point(&pilot, &world, -1.).is_some());
    assert!(world.remove_connection(FOOT));
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn require_a_bearing_face_and_room_around_the_pin() {
    let (mut world, pilot, pair) = stack(0., 0., 1., 0.15);
    assert!(
        pilot
            .grip_point(
                &world,
                ColliderId::new(SEAM.entity, ColliderRole::PRIMARY, 0),
                -1.
            )
            .is_some()
    );
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    let (mut world, pilot, pair) = stack(0., 0., 1., 0.045);
    let upper = pair.upper.middle.body;
    let pose = world.motion(upper).unwrap();
    for (gap, angle) in [(0.08, 0.), (0., 0.2)] {
        assert!(world.set_pose(upper, pose.position + Vec2::Y * gap, angle, true));
        assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    }
    assert_eq!(world.joint_count(), 1);
}

#[test]
fn a_deep_peg_can_cross_a_rigid_seam_but_needs_ground_at_the_hole() {
    // The centre rests on the left panel. The boots and the hole
    // are on the right. Both panels travel at the same speed.
    for (slope, split, gap, fits) in [
        (0.06, false, 0., true),
        (0.06, true, 0., false),
        (0.06, false, 0.24, false),
        (0.18, false, 0., false),
    ] {
        let velocity = Vec2::X * 1.2;
        let (mut world, support) = moving_floor(slope, velocity, 2.);
        assert!(world.set_gravity(GRAVITY));
        let rotate = |p: Vec2| p.rotate_radians(slope);
        let right = ColliderId::new(
            if split { PhysicsId::new(9) } else { FLOOR },
            ColliderRole::PRIMARY,
            1,
        );
        let mut panel = ColliderSpec::cuboid(right, 1., 0.5);
        panel.local_position = Vec2::X * (2. + gap);
        if split {
            assert!(world.insert_body(
                BodyId::new(right.entity, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::KinematicVelocity,
                    position: rotate(-Vec2::Y * 0.5),
                    angle: slope,
                    linear_velocity: velocity,
                    ..Default::default()
                },
                &[panel],
            ));
        } else {
            assert!(world.insert_collider(world.collider_body(support).unwrap(), &panel));
        }
        let timber = LooseWood {
            body: BodyId::new(FOOT.entity, BodyRole::PRIMARY),
            half: Vec2::splat(0.25),
            rounded: false,
        };
        assert!(timber.insert(
            &mut world,
            BodySpec {
                position: rotate(Vec2::new(0.93, 0.25)),
                angle: slope,
                linear_velocity: velocity,
                ..Default::default()
            }
        ));
        let mut pilot = SpacelingAssembly::insert(
            &mut world,
            SPACELING,
            rotate(Vec2::new(1.48, 0.45)),
            0.,
            SpacelingSpec::default(),
        )
        .unwrap();
        assert!(world.set_velocity(pilot.body(), velocity, 0., true));
        advance(&mut world, &mut pilot, 40);
        let peg = TimberPeg {
            timber,
            support,
            foot: FOOT,
        };
        assert_eq!(
            pilot.snapshot(&world).unwrap().support.unwrap().collider,
            right
        );
        if fits {
            // With a centimetre of solver slop the same contact can
            // bear under compression, but cannot span an open gap.
            let pose = world.motion(timber.body).unwrap();
            for (offset, bears) in [(-0.015, true), (0.015, false), (-0.025, false)] {
                let mut loaded = world.clone();
                assert!(loaded.set_length_unit(10.));
                assert!(loaded.set_pose(
                    timber.body,
                    pose.position + rotate(Vec2::Y) * offset,
                    pose.angle,
                    true
                ));
                let mut suit = pilot.clone();
                advance(&mut loaded, &mut suit, 1);
                assert_eq!(peg.fasten(&suit, &mut loaded, -1.), bears, "{offset}");
            }
        }
        assert_eq!(
            peg.fasten(&pilot, &mut world, -1.),
            fits,
            "{slope} {split} {gap}"
        );
        if fits {
            let (at, angle) = world.connection_pose(FOOT).unwrap();
            assert!(Vec2::from_radians(angle).dot(rotate(Vec2::Y)) > 0.9999);
            assert!(
                world
                    .nearest_boundary_point(right, at)
                    .unwrap()
                    .0
                    .distance_to(at)
                    < 0.001
            );
            // Switching the reference face between colliders on the same
            // rigid body mid-press must not reset peg withdrawal.
            let mut work = Fastening::default();
            let make_site = |face| ShelterSite {
                base: TimberPeg {
                    support: face,
                    ..peg
                },
                floor: None,
                block: timber,
                roof: timber.into(),
                wall_joint: JointId::new(PhysicsId::new(20), JointRole::PRIMARY),
                roof_joint: JointId::new(PhysicsId::new(21), JointRole::PRIMARY),
                inside_foot: None,
            };
            work.work_shelter(make_site(support), &pilot, &mut world, -1., true, 0.5);
            assert!(work.withdrawing() && (work.progress() - 0.5).abs() < 1e-5);
            work.work_shelter(make_site(right), &pilot, &mut world, -1., true, 0.5);
            assert!(world.connection(FOOT).is_none());
        }
    }
}

#[test]
fn drill_square_to_a_sagging_ledge_only_while_the_whole_board_bears() {
    for (slope, x, fits) in [
        (0.04, 0., true),
        (-0.04, 0., true),
        (0.04, 0.32, false),
        (0.18, 0., false),
    ] {
        let (mut world, support) = moving_floor(slope, Vec2::ZERO, 1.);
        assert!(world.set_gravity(GRAVITY));
        let timber = LooseWood {
            body: BodyId::new(FOOT.entity, BodyRole::PRIMARY),
            half: Vec2::new(0.25, 0.0375),
            rounded: false,
        };
        assert!(timber.insert(
            &mut world,
            BodySpec {
                position: Vec2::new(x, timber.half.y).rotate_radians(slope),
                angle: slope,
                ..Default::default()
            }
        ));
        let mut pilot = SpacelingAssembly::insert(
            &mut world,
            SPACELING,
            Vec2::new(x - 0.41, 0.45).rotate_radians(slope),
            0.,
            SpacelingSpec::default(),
        )
        .unwrap();
        advance(&mut world, &mut pilot, 30);
        let board = TimberPeg {
            timber,
            support,
            foot: FOOT,
        };
        assert_eq!(
            board.fasten_floor(&pilot, &mut world, 1.),
            fits,
            "slope {slope}, x {x}"
        );
        if fits {
            let (_, axis) = world.connection_pose(FOOT).unwrap();
            assert!(Vec2::from_radians(axis).dot(Vec2::Y.rotate_radians(slope)) > 0.9999);
        }
    }
}

#[test]
fn a_floor_pin_needs_a_clear_reach_and_a_board_supported_at_both_ends() {
    for (x, turned) in [(0., true), (0., false), (0.4, true)] {
        let (mut world, support) = moving_floor(0., Vec2::ZERO, 1.);
        // The same 40 cm stock after a cut along either axis.
        let (half, angle) = if turned {
            (Vec2::new(0.04, 0.20), std::f32::consts::FRAC_PI_2)
        } else {
            (Vec2::new(0.20, 0.04), 0.)
        };
        let timber = LooseWood {
            body: BodyId::new(FOOT.entity, BodyRole::PRIMARY),
            half,
            rounded: false,
        };
        let board = TimberPeg {
            timber,
            support,
            foot: FOOT,
        };
        let mut pilot = SpacelingAssembly::insert(
            &mut world,
            SPACELING,
            Vec2::new(x - 0.36, 0.45),
            0.,
            SpacelingSpec::default(),
        )
        .unwrap();
        let handle = ColliderId::new(timber.body.entity, ColliderRole::PRIMARY, 0);
        let mut shape = ColliderSpec::cuboid(handle, half.x, half.y);
        shape.density = engine_material::WOOD.density * 0.4;
        assert!(world.insert_body(
            timber.body,
            BodySpec {
                position: Vec2::new(x, 0.04),
                angle,
                ..Default::default()
            },
            &[shape]
        ));
        advance(&mut world, &mut pilot, 30);
        assert!(!board.fasten(&pilot, &mut world, 1.));
        assert!(!board.fasten_floor(&pilot, &mut world, -1.));
        assert!(pilot.try_grip(&mut world, handle, 1.));
        assert!(!board.fasten_floor(&pilot, &mut world, 1.));
        assert!(pilot.release_grip(&mut world));
        if x > 0. {
            assert!(!board.fasten_floor(&pilot, &mut world, 1.));
            continue;
        }
        let before = world.motion(timber.body).unwrap();
        let hand = board.floor_point(&pilot, &world, 1.).unwrap();
        assert!(hand.distance_to(Vec2::new(0., 0.08)) < 0.01);
        assert!(board.fasten_floor(&pilot, &mut world, 1.));
        assert_eq!(world.motion(timber.body).unwrap(), before);
        assert!(board.anchored(&world));
        let pin = world.connection(FOOT).unwrap().connection.beam();
        assert!((pin.thickness - 0.20).abs() < 1e-6);
        assert!(!board.fasten_floor(&pilot, &mut world, 1.));
        assert!(!board.unpin_floor(&pilot, &mut world, -1.));
        let other = TimberPeg {
            foot: SEAM,
            ..board
        };
        assert!(!other.unpin_floor(&pilot, &mut world, 1.));
        assert!(board.anchored(&world));
        let head = board.floor_unpin_point(&pilot, &world, 1.).unwrap();
        assert!(head.distance_to(hand) < 0.01);
        assert!(board.unpin_floor(&pilot, &mut world, 1.));
        assert_eq!(world.motion(timber.body).unwrap(), before);
        assert!(!board.anchored(&world));
        assert!(!board.unpin_floor(&pilot, &mut world, 1.));
    }
}

#[test]
fn severed_foot_is_rejected_by_fastening_and_floor_points() {
    let (mut world, support) = moving_floor(0., Vec2::ZERO, 6.);
    let timber = LooseWood {
        body: BodyId::new(FOOT.entity, BodyRole::PRIMARY),
        half: Vec2::new(0.25, 0.0375),
        rounded: false,
    };
    let board = TimberPeg {
        timber,
        support,
        foot: FOOT,
    };
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        Vec2::new(-0.36, 0.45),
        0.,
        SpacelingSpec::default(),
    )
    .unwrap();
    let handle = ColliderId::new(timber.body.entity, ColliderRole::PRIMARY, 0);
    let mut shape = ColliderSpec::cuboid(handle, timber.half.x, timber.half.y);
    shape.density = engine_material::WOOD.density * 0.5;
    assert!(world.insert_body(
        timber.body,
        BodySpec {
            position: Vec2::new(0., 0.04),
            ..Default::default()
        },
        &[shape],
    ));
    advance(&mut world, &mut pilot, 30);
    assert!(board.floor_point(&pilot, &world, 1.).is_some());
    assert!(board.fasten_floor(&pilot, &mut world, 1.));
    // Overload the connection with a real force so it severs while its record
    // stays in world.connections.
    for _ in 0..30 {
        assert!(world.apply_force(timber.body, Vec2::new(0., 1e5), true));
        advance(&mut world, &mut pilot, 1);
        world.clear_body_forces(timber.body);
        if world
            .connection(FOOT)
            .is_some_and(|record| record.failure.is_some())
        {
            break;
        }
    }
    assert!(
        world
            .connection(FOOT)
            .is_some_and(|record| record.failure.is_some()),
        "expected foot connection to sever"
    );
    assert!(world.set_pose(timber.body, Vec2::new(0., 0.04), 0., true));
    advance(&mut world, &mut pilot, 30);
    assert!(board.floor_point(&pilot, &world, 1.).is_none());
    assert!(board.fastening_point(&pilot, &world, 1.).is_none());
}

#[test]
fn a_flat_board_can_pin_across_a_rigid_seam_and_respects_release_latch() {
    let slope = 0.04;
    let velocity = Vec2::X * 0.8;
    let (mut world, left) = moving_floor(slope, velocity, 2.);
    assert!(world.set_gravity(GRAVITY));
    let rotate = |p: Vec2| p.rotate_radians(slope);
    let right = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 1);
    let mut panel = ColliderSpec::cuboid(right, 1., 0.5);
    panel.local_position = Vec2::X * 2.;
    assert!(world.insert_collider(world.collider_body(left).unwrap(), &panel));
    let timber = LooseWood {
        body: BodyId::new(FOOT.entity, BodyRole::PRIMARY),
        half: Vec2::new(0.25, 0.0375),
        rounded: false,
    };
    assert!(timber.insert(
        &mut world,
        BodySpec {
            position: rotate(Vec2::new(0.95, 0.04)),
            angle: slope,
            linear_velocity: velocity,
            ..Default::default()
        }
    ));
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        rotate(Vec2::new(1.36, 0.45)),
        0.,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    advance(&mut world, &mut pilot, 40);
    assert_eq!(
        pilot.snapshot(&world).unwrap().support.unwrap().collider,
        right
    );
    let mut tool = Fastening::default();
    let peg_on = |support| TimberPeg {
        timber,
        support,
        foot: FOOT,
    };
    // Alternating reference faces on the same rigid body mid-press must
    // keep the board-pin press alive and finish in one second.
    for tick in 0..60 {
        let support = if tick % 2 == 0 { left } else { right };
        tool.plank(peg_on(support), &pilot, &mut world, -1., true, DT);
        advance(&mut world, &mut pilot, 1);
    }
    assert!(peg_on(left).anchored(&world));
    assert!(
        peg_on(right)
            .floor_unpin_point(&pilot, &world, -1.)
            .is_some()
    );
    // Keeping the button down after pinning must not start a second board
    // without a real release first.
    let second = LooseWood {
        body: BodyId::new(SEAM.entity, BodyRole::PRIMARY),
        half: Vec2::new(0.25, 0.0375),
        rounded: false,
    };
    let shift = world
        .motion(world.collider_body(left).unwrap())
        .unwrap()
        .position
        - rotate(-Vec2::Y * 0.5);
    assert!(second.insert(
        &mut world,
        BodySpec {
            position: shift + rotate(Vec2::new(1.75, 0.04)),
            angle: slope,
            linear_velocity: velocity,
            ..Default::default()
        }
    ));
    advance(&mut world, &mut pilot, 30);
    let second_peg = TimberPeg {
        timber: second,
        support: right,
        foot: SEAM,
    };
    assert!(second_peg.floor_point(&pilot, &world, 1.).is_some());
    tool.plank(second_peg, &pilot, &mut world, 1., true, 0.5);
    assert_eq!(tool.progress(), 0.);
    tool.interrupt(false);
    tool.plank(second_peg, &pilot, &mut world, 1., true, 0.5);
    assert!((tool.progress() - 0.5).abs() < 1e-5);
}

#[test]
fn stack_fit_uses_sawn_stock_depth_and_guards_clamp_bounds() {
    let (mut world, support) = moving_floor(0., Vec2::ZERO, 6.);
    let lower = LooseWood {
        body: BodyId::new(FOOT.entity, BodyRole::PRIMARY),
        half: Vec2::new(0.25, 0.25),
        rounded: false,
    };
    assert!(lower.insert(
        &mut world,
        BodySpec {
            position: Vec2::new(0., 0.25),
            ..Default::default()
        }
    ));
    let lower_peg = TimberPeg {
        timber: lower,
        support,
        foot: FOOT,
    };
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        Vec2::new(-0.55, 0.45),
        0.,
        SpacelingSpec::default(),
    )
    .unwrap();
    advance(&mut world, &mut pilot, 30);
    assert!(lower_peg.fasten(&pilot, &mut world, 1.));

    // Sawn upper plank (half.y = 0.0375 from 0.50 m deep stock) resting near the clamp edge.
    let upper_half = Vec2::new(0.075, 0.0375);
    let upper = LooseWood {
        body: BodyId::new(SEAM.entity, BodyRole::PRIMARY),
        half: upper_half,
        rounded: false,
    };
    let mut shape = ColliderSpec::cuboid(
        ColliderId::new(upper.body.entity, ColliderRole::PRIMARY, 0),
        upper_half.x,
        upper_half.y,
    );
    shape.density = engine_material::WOOD.density * 0.5;
    assert!(world.insert_body(
        upper.body,
        BodySpec {
            position: Vec2::new(0.049999926, 0.5 + upper_half.y),
            ..Default::default()
        },
        &[shape],
    ));
    advance(&mut world, &mut pilot, 30);
    let stack = TimberStack {
        lower,
        support: FOOT,
        upper: upper.into(),
    };
    // Must not panic even at the tightest clamp boundary; verify stock depth when fitted.
    let _ = stack.fitting_point(&pilot, &world, 1.);

    // Move to a normal 0.50 m sawn plank (half.y = 0.0375 from 0.50 m deep stock)
    // and verify depth reflects the 0.50 m stock (half = 0.25), not upper.half.y.
    assert!(world.remove_entity(SEAM.entity));
    let wide_half = Vec2::new(0.25, 0.0375);
    let wide = LooseWood {
        body: BodyId::new(SEAM.entity, BodyRole::PRIMARY),
        half: wide_half,
        rounded: false,
    };
    let mut wide_shape = ColliderSpec::cuboid(
        ColliderId::new(wide.body.entity, ColliderRole::PRIMARY, 0),
        wide_half.x,
        wide_half.y,
    );
    wide_shape.density = engine_material::WOOD.density * 0.5;
    assert!(world.insert_body(
        wide.body,
        BodySpec {
            position: Vec2::new(0., 0.5 + wide_half.y),
            ..Default::default()
        },
        &[wide_shape],
    ));
    advance(&mut world, &mut pilot, 30);
    let wide_stack = TimberStack {
        lower,
        support: FOOT,
        upper: wide.into(),
    };
    assert!(wide_stack.fasten(&pilot, &mut world, 1., SEAM));
    let pin = world.connection(SEAM).unwrap().connection.beam();
    assert!(
        (pin.thickness - 0.25).abs() < 1e-4,
        "expected stock half-depth 0.25, got {}",
        pin.thickness
    );
}
