use super::*;
use crate::{
    SURFACE_GRAVITY,
    rover::RoverSpawnPose,
    tank,
    world::{
        BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
        PhysicsId, PhysicsWorldConfig,
        loading::{CaptureConfig, ContactSource, RegionId},
    },
};

#[test]
fn a_blow_can_reach_the_wheels_later_but_spends_its_surplus_only_once() {
    let mut frame = Frame::default();
    let dt = TRANSFER_SECONDS / 2.0;
    let capacity = frame.members.capacity();
    let impulse = f64::from(SAFE_FORCE * TRANSFER_SECONDS * 5.0);
    // The first contact alone would have enough force to wreck it.
    // Only a quarter of the work to do so survived the surface charges.
    assert!(
        frame
            .integrate(dt, [impulse, 0.0], f64::from(capacity / 4.0), false)
            .is_none()
    );
    assert_eq!(frame.integrity(), 1.0);
    let w = frame.integrate(dt, [0.0, impulse], 0.0, true).unwrap();
    assert!(!w.steady);
    assert_eq!(w.seconds, TRANSFER_SECONDS);
    assert_eq!(w.work_kj, capacity / 4.0);
    assert!((w.transmitted_kn - 5. * Frame::YIELD_KN).abs() < 0.01);
    assert_eq!(frame.integrity(), 0.75);
    // No new impact budget, then two blows too far apart to transmit.
    frame.integrate(TRANSFER_SECONDS, [impulse; 2], 0.0, false);
    frame.integrate(TRANSFER_SECONDS, [impulse, 0.0], f64::from(capacity), false);
    frame.integrate(TRANSFER_SECONDS, [0.0, impulse], f64::from(capacity), false);
    assert_eq!(frame.integrity(), 0.75);
    frame.integrate(TRANSFER_SECONDS, [impulse; 2], f64::from(capacity), false);
    assert!(frame.failed());
}

#[test]
fn the_weaker_face_limits_the_press_and_the_same_seconds_cost_the_same_work() {
    for hz in [30, 60, 90, 120, 240] {
        let mut frame = Frame::default();
        let step = 1.0 / hz as f32;
        let safe = f64::from(SAFE_FORCE * step);
        for _ in 0..hz {
            frame.integrate(step, [safe * 10.0, safe * 0.99], 0.0, true);
        }
        assert_eq!(frame.integrity(), 1.0);
        for _ in 0..hz / 10 {
            frame.integrate(step, [safe * 1.5, safe * 2.0], 0.0, true);
        }
        // 0.1 s at 1.5 times yield, carried across 0.8 m members.
        assert!((frame.integrity() - 0.4).abs() < 1e-5, "{hz} {frame:?}");
    }
}

const FLOOR: PhysicsId = PhysicsId::new(1);
const TANK: PhysicsId = PhysicsId::new(2);
const ROCK: PhysicsId = PhysicsId::new(3);

fn bind(world: &mut PhysicsWorld, collider: ColliderId) {
    let body = world.collider_body(collider).unwrap();
    let id = RegionId {
        entity: body.entity,
        part: body.role.value(),
    };
    let region = world.create_loading_region(id, body).unwrap();
    world
        .bind_loading_collider(collider, ContactSource { region, patch: 0 })
        .unwrap();
}

/// A level, settled chassis in its own frame. Turn gravity, the bank and
/// the whole assembly together so that "down" need not be screen down.
fn setup(angle: f32, events: bool) -> (PhysicsWorld, RoverAssembly) {
    let up = Vec2::Y.rotate_radians(angle);
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: -up * SURFACE_GRAVITY,
        collect_events: events,
        solver_iterations: 8,
        max_ccd_substeps: 4,
        ..Default::default()
    });
    world
        .enable_loading_capture(CaptureConfig::default())
        .unwrap();
    world.enable_speculative_arrivals().unwrap();
    let floor = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 0);
    assert!(world.insert_body(
        BodyId::new(FLOOR, BodyRole::PRIMARY),
        BodySpec {
            position: -up,
            angle,
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(floor, 6.0, 1.0)]
    ));
    bind(&mut world, floor);
    let gear = RoverAssembly::insert_at(
        &mut world,
        TANK,
        RoverSpawnPose {
            wheel_center: up * 0.66,
            up_angle: std::f32::consts::FRAC_PI_2 + angle,
        },
        tank::spec(CollisionGroups::ALL),
    )
    .unwrap();
    let [left, right] = gear.wheel_colliders();
    for collider in [gear.chassis_collider(), left, right] {
        bind(&mut world, collider);
    }
    for _ in 0..60 {
        world.step(1.0 / 60.0);
    }
    (world, gear)
}

fn add_block(world: &mut PhysicsWorld, gear: &RoverAssembly, density: f32, speed: f32) {
    let hull = world.motion(gear.bodies()[0]).unwrap();
    let up = Vec2::Y.rotate_radians(hull.angle);
    let mut rock = ColliderSpec::cuboid(ColliderId::new(ROCK, ColliderRole::PRIMARY, 0), 1.6, 1.6);
    rock.density = density;
    assert!(world.insert_body(
        BodyId::new(ROCK, BodyRole::PRIMARY),
        BodySpec {
            position: hull.position + up * (CHASSIS_HEIGHT * 0.5 + 1.6 + 0.01),
            angle: hull.angle,
            linear_velocity: -up * speed,
            ccd_enabled: true,
            ..Default::default()
        },
        &[rock]
    ));
    bind(world, ColliderId::new(ROCK, ColliderRole::PRIMARY, 0));
}

#[test]
fn a_rotated_chassis_feels_the_support_the_solver_actually_gave_it() {
    use std::f32::consts::{FRAC_PI_2, PI};
    for angle in [0.0, FRAC_PI_2, PI] {
        let (settled, gear) = setup(angle, angle != 0.0);
        let root = gear.bodies()[0];
        let mut matched = Vec::new();
        for support in [None, Some(BodyKind::Dynamic), Some(BodyKind::Fixed)] {
            let mut world = settled.clone();
            let floor = BodyId::new(FLOOR, BodyRole::PRIMARY);
            match support {
                None => {
                    world.remove_entity(FLOOR);
                }
                Some(BodyKind::Dynamic) => {
                    assert!(world.set_body_kind(floor, BodyKind::Dynamic, true));
                }
                _ => {}
            }
            add_block(&mut world, &gear, 2.5, 30.0);
            let mut sum = [0.0; 2];
            let mut events = 0;
            for _ in 0..2 {
                Frame::observe(&mut world, &gear);
                world.step(1.0 / 60.0);
                let load = world.take_compression(root).unwrap();
                assert!(world.take_compression(root).is_none());
                sum[0] += load[0];
                sum[1] += load[1];
                events += world.contact_events().len();
            }
            assert_eq!(events > 0, angle != 0.0);
            assert!(sum[0] > 250.0, "{angle} {sum:?}");
            matched.push(sum[0].min(sum[1]));
        }
        assert_eq!(matched[0], 0.0);
        // A support which can move takes some of the blow away with it.
        assert!(
            matched[1] > 0.0 && matched[2] > 2.0 * matched[1],
            "{angle} {matched:?}"
        );
    }
}

#[test]
fn a_resting_weight_can_overload_the_frame_without_a_new_impact() {
    for mode in [FrameSupport::AllContacts, FrameSupport::LoadedContacts] {
        for (density, fails) in [(2.5, false), (40.0, true)] {
            let (mut world, gear) = setup(0.0, false);
            add_block(&mut world, &gear, density, 0.0);
            let mut frame = Frame::default();
            for _ in 0..180 {
                Frame::observe(&mut world, &gear);
                world.step(1.0 / 60.0);
                frame.advance_measured(&mut world, &gear, &[], 1.0, mode);
            }
            assert_eq!(frame.failed(), fails, "{density} {mode:?} {frame:?}");
            if !fails {
                assert_eq!(frame.integrity(), 1.0);
            }
        }
    }
}

#[test]
fn filtering_idle_points_does_not_let_a_moving_blow_spend_unpaid_work() {
    let (mut world, gear) = setup(0., true);
    add_block(&mut world, &gear, 2.5, 30.);
    let mut frame = Frame::default();
    let mut peak = 0.0_f32;
    for _ in 0..6 {
        Frame::observe(&mut world, &gear);
        world.step(1. / 60.);
        let load = frame
            .advance_measured(&mut world, &gear, &[], 1., FrameSupport::LoadedContacts)
            .unwrap();
        if let Some(w) = load.window {
            peak = peak.max(w.transmitted_kn);
            if w.transmitted_kn > Frame::YIELD_KN {
                assert!(!w.steady);
            }
            assert_eq!(w.work_kj, 0.);
        }
    }
    assert!(peak > Frame::YIELD_KN);
    assert_eq!(frame.integrity(), 1.);
}

#[test]
fn two_blows_share_one_budget_and_only_the_priced_surplus_can_buckle_the_frame() {
    use crate::world::loading::charges::{ContactSurface, ContactSurfaces, Depth};
    // A thin layer of rock over each test weight. Keep what it took,
    // just as the host keeps what the tank's plate took.
    #[derive(Default)]
    struct Surfaces(f32);
    impl ContactSurfaces for Surfaces {
        fn prices_impact(&self, sources: [ContactSource; 2]) -> bool {
            // The floor can brace the chassis but contributes no surplus.
            sources.iter().all(|s| s.region.id.entity != FLOOR)
        }
        fn surface(&self, source: ContactSource) -> Option<ContactSurface> {
            let region = if source.region.id.entity == TANK {
                tank::armor()
            } else {
                // One cubic metre of Spacewars' tough asteroid rock.
                let rock = engine_material::Material {
                    toughness: 1750.0,
                    ..engine_material::ROCK
                };
                Region::new(rock, 1.0).unwrap()
            };
            Some(ContactSurface {
                region,
                thickness: 2.0,
                depth: Depth::Fixed(0.2),
                radius: Some(0.5),
            })
        }
        fn absorb(&mut self, _: ContactSource, work: f32) {
            self.0 += work;
        }
    }
    let (mut world, gear) = setup(0.0, false);
    let root = gear.bodies()[0];
    let hull = world.motion(root).unwrap();
    for (id, x) in [(ROCK, -0.8), (PhysicsId::new(4), 0.8)] {
        let collider = ColliderId::new(id, ColliderRole::PRIMARY, 0);
        let mut weight = ColliderSpec::cuboid(collider, 0.75, 1.6);
        weight.density = 3.0;
        assert!(world.insert_body(
            BodyId::new(id, BodyRole::PRIMARY),
            BodySpec {
                position: hull.position + Vec2::new(x, CHASSIS_HEIGHT * 0.5 + 1.61),
                linear_velocity: -Vec2::Y * 25.0,
                ccd_enabled: true,
                ..Default::default()
            },
            &[weight]
        ));
        bind(&mut world, collider);
    }
    let mut control = world.clone();
    let mut unpaid = Frame::default();
    let mut faces = Surfaces::default();
    let mut paid = Frame::default();
    let mut excess = 0.0;
    let mut roof_hits = 0;
    for _ in 0..4 {
        Frame::observe(&mut control, &gear);
        control.step(1.0 / 60.0);
        unpaid.advance(&mut control, &gear, &[], 1.0);
        Frame::observe(&mut world, &gear);
        world.step(1.0 / 60.0);
        let charges = world.charge_contact_impacts(&mut faces).unwrap();
        for c in &charges {
            let ContactCharge::Charged {
                sources, outcome, ..
            } = c
            else {
                panic!("{c:?}")
            };
            // Both weights strike the roof. They can reach the wheels
            // as well while the suspension is compressed.
            roof_hits += usize::from(
                sources
                    .iter()
                    .any(|s| world.loading_region_body(s.region) == Some(root)),
            );
            excess += f64::from(outcome.ledger.excess);
        }
        paid.advance(&mut world, &gear, &charges, 1.0);
        let after = paid;
        paid.advance(&mut world, &gear, &charges, 1.0);
        assert_eq!(paid.integrity(), after.integrity());
        assert_eq!(paid.pulse.seconds, after.pulse.seconds);
    }
    assert_eq!(roof_hits, 2);
    assert_eq!(unpaid.integrity(), 1.0);
    assert!(faces.0 > 0.0);
    let spent = f64::from(paid.members.capacity()) - paid.members.remaining_precise();
    assert!(spent > 0.0 && !paid.failed(), "{spent} {excess}");
    // The roof is nearly level. The projection can lose a little of
    // the surplus to rotation but can never spend more than is left.
    assert!(
        (0.99 * excess..=excess + 0.001).contains(&spent),
        "{spent} {excess}"
    );
}

#[test]
fn a_loaded_wheel_or_missing_sample_cannot_be_discarded_as_rolling_off() {
    let (mut world, gear) = setup(0., true);
    Frame::observe(&mut world, &gear);
    world.step(1. / 60.);
    let mut frame = Frame::default();
    let load = frame
        .advance_measured(&mut world, &gear, &[], 1., FrameSupport::LoadedWheels)
        .unwrap();
    assert_eq!(load.roof_kn, 0.);
    assert!(load.underside_kn > 0. && load.window.is_none());
    assert!(
        frame
            .advance_measured(&mut world, &gear, &[], 1., FrameSupport::AllContacts)
            .is_none()
    );

    let [batch] = world.loading_batches() else {
        panic!("expected a single resting solve")
    };
    let mut sample = *batch
        .contacts
        .iter()
        .find(|r| {
            r.colliders
                .iter()
                .any(|c| gear.wheel_colliders().contains(c))
                && world.contact_loaded(r) == Some(true)
        })
        .unwrap();
    sample.closing_speed = -0.2;
    sample.tangent_speed = 0.;
    assert!(sample.rolling_off(world.length_unit()));
    assert_eq!(world.contact_loaded(&sample), Some(true));
    sample.point.x += 1.;
    assert_eq!(world.contact_loaded(&sample), None);
    sample.tangent_speed = 0.2;
    assert!(!sample.rolling_off(world.length_unit()));
    sample.tangent_speed = 0.;
    sample.closing_speed = 0.2;
    assert!(!sample.rolling_off(world.length_unit()));
}
