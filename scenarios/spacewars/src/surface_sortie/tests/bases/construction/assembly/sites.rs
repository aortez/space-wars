//! Construction reach, both ramps, query limits and the reserved actor.
use super::*;
use engine_common::DirtMode;

#[test]
fn both_ramps_stay_walkable_when_the_other_entrance_already_has_a_tank() {
    let mut s = fixture(Duration::from_secs(1));
    s.world.planets[0].wrapper_omega = 0.03;
    wait_for(&mut s, |s| project(s).operational_for(P1));
    let b = s.base(0).unwrap();
    let axis = Vec2::X.rotate_radians(b.motion.angle);
    let up = Vec2::Y.rotate_radians(b.motion.angle);
    let parked = s
        .world
        .place_tank(
            b.motion.position + axis * 6. + up * 4.,
            -up,
            Allegiance::Player(P1),
        )
        .unwrap();
    idle(&mut s, 12);
    let id = admit(&mut s, Duration::from_secs(5));
    let pos = s.tank_snapshot(id).unwrap().assembly.chassis.position;
    assert!((pos - b.motion.position).dot(axis) < -building::WIDTH);
    assert_ne!(parked, id);
    for sign in [-1., 1.] {
        let mut s = s.clone();
        service::place(&mut s, P1, sign * 2.32, -0.36, 0.);
        idle(&mut s, 18);
        for _ in 0..64 {
            service::walk(&mut s, -sign, 1);
            if service::care(&s, P1).inside {
                break;
            }
        }
        assert!(
            service::care(&s, P1).inside,
            "{sign} {:?}",
            service::relative(&s, P1)
        );
        assert_eq!(build(&s, id).status, AssemblyStatus::Working);
    }
}

#[test]
fn blocked_pass_is_atomic_and_changed_ground_cannot_buy_an_early_retry() {
    use TankAdmissionError::*;
    let mut s = base_ready();
    let b = s.base(0).unwrap();
    let obstacle = obstruct(&mut s, b.motion.position, 12.);
    let before = physics_counts(&s);
    let funds = project(&s).stores;
    assert_eq!(s.try_assemble_tank(b.id, P2, DT), Err(BaseUnavailable));
    assert_eq!(
        s.try_assemble_tank(b.id, P1, Duration::ZERO),
        Err(InvalidDuration)
    );
    assert!(s.tank_search(0).is_none());
    assert_eq!(s.try_assemble_tank(b.id, P1, DT), Err(Occupied));
    let blocked = s.tank_search(0).unwrap();
    assert_eq!(blocked.candidates, TANK_CANDIDATES);
    assert_eq!(blocked.retry_in, TANK_RETRY);
    assert_eq!(physics_counts(&s), before);
    assert_eq!(s.world.tank_ids().count(), 0);
    assert_eq!(project(&s).stores, funds);
    assert!(s.world.physics.world.remove_entity(obstacle));
    SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
    assert_eq!(s.tank_search(0).unwrap(), blocked);
    let revision = s.world.planet_terrain(0).unwrap().revision();
    trench(&mut s, 15., 18.);
    for _ in 0..29 {
        idle(&mut s, 1);
        assert_eq!(s.try_assemble_tank(b.id, P1, DT), Err(RetryLater));
        assert_eq!(s.tank_search(0).unwrap().tick, blocked.tick);
    }
    assert_ne!(s.world.planet_terrain(0).unwrap().revision(), revision);
    idle(&mut s, 1);
    let id = admit(&mut s, DT);
    assert_eq!(s.world.tank_ids().collect::<Vec<_>>(), [id]);
    assert_eq!(s.tank_search(0).unwrap().tick, blocked.tick + 30);
}

pub(super) fn trench(s: &mut SurfaceSortieState, l: f32, r: f32) {
    let b = s.base(0).unwrap().motion;
    let f = motion::SurfaceFrame::read(&s.world.physics, 0);
    for d in 0..8 {
        let field = s.world.planet_terrain(0).unwrap();
        let cell = |x| {
            let point = b.position + Vec2::new(x, -(d as f32)).rotate_radians(b.angle);
            field
                .local_to_cell((point - f.position).rotate_radians(-f.angle))
                .unwrap()
        };
        s.world
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Capsule {
                        start: cell(l),
                        end: cell(r),
                        radius: 0,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
    }
}

#[test]
fn deep_cuts_at_both_doors_refuse_the_whole_pass() {
    let mut s = base_ready();
    trench(&mut s, 3., 11.);
    trench(&mut s, -11., -3.);
    idle(&mut s, 4);
    let b = s.base(0).unwrap();
    let counts = physics_counts(&s);
    let money = project(&s).stores;
    assert_eq!(
        s.try_assemble_tank(b.id, P1, DT),
        Err(TankAdmissionError::Unsupported)
    );
    assert_eq!(s.tank_search(0).unwrap().candidates, TANK_CANDIDATES);
    assert_eq!(physics_counts(&s), counts);
    assert_eq!(project(&s).stores, money);
    assert!(s.world.tank_ids().next().is_none());
}

#[test]
fn moving_material_sites_use_the_live_frame_and_never_offer_an_unfinished_hatch() {
    for (surface, mirror, mode) in [
        (TerrainSurface::Blocks, true, DirtMode::Angular),
        (TerrainSurface::Contour, false, DirtMode::Round),
        (TerrainSurface::Interpolated, false, DirtMode::Angular),
        (TerrainSurface::Interpolated, true, DirtMode::Round),
    ] {
        let mut s =
            SurfaceSortieScenario::init_material_arena_surface_trial(2, mirror, 0., surface);
        s.enable_match_rules();
        s.enable_garrisons();
        s.enable_base_construction(DT);
        s.enable_dirt_mode(mode);
        wait_for(&mut s, |s| s.vehicle_settled(0));
        tick(
            &mut s,
            SurfaceSortieAction {
                interact_held: true,
                ..Default::default()
            },
        );
        wait_for(&mut s, |s| project(s).operational_for(P1));
        let id = admit(&mut s, Duration::from_secs(2));
        let p = &s.world.physics;
        let ground = p.planet_body(0);
        let frame = p.world.motion(ground).unwrap();
        assert_ne!(frame.angular_velocity, 0.);
        assert_ne!(frame.linear_velocity, Vec2::ZERO);
        for body in s.world.tank_bodies(id).unwrap() {
            let m = p.world.motion(body).unwrap();
            let center = p.world.center_of_mass(body).unwrap();
            assert_eq!(
                m.linear_velocity,
                p.world.velocity_at_point(ground, center).unwrap()
            );
            assert_eq!(m.angular_velocity, frame.angular_velocity);
        }
        idle(&mut s, 90);
        assert_eq!(build(&s, id).status, AssemblyStatus::Working);
        assert!(
            !s.mission_observation(0, None)
                .tanks
                .iter()
                .any(|t| t.id == id)
        );
        wait_for(&mut s, |s| s.tank_snapshot(id).unwrap().phase.operational());
        assert!(
            s.mission_observation(0, None)
                .tanks
                .iter()
                .any(|t| t.id == id && t.station.is_some())
        );
        assert_eq!(defenders(&s, id), [Allegiance::Player(P1)]);
    }
}

#[test]
fn capacity_is_checked_before_search_and_a_reserved_chassis_can_finish_at_the_limit() {
    use engine_rapier::rover::RoverSpawnPose;
    let mut s = base_ready();
    let mut last = None;
    for i in 0..crate::tanks::MAX_TANKS {
        let p = &mut s.world.physics;
        last = p.tanks.insert(
            &mut p.world,
            RoverSpawnPose {
                wheel_center: Vec2::new(170. + i as f32 * 6., 350.),
                up_angle: 0.,
            },
            physics::tank_spec(),
            Allegiance::Player(P1),
        );
        assert!(last.is_some());
    }
    let before = physics_counts(&s);
    assert_eq!(
        s.try_assemble_tank(project(&s).id.unwrap(), P1, DT),
        Err(TankAdmissionError::AtCapacity)
    );
    assert_eq!(physics_counts(&s), before);
    assert!(s.tank_search(0).is_none());
    assert!(s.world.remove_tank(last.unwrap()));
    idle(&mut s, 1);
    let id = admit(&mut s, DT);
    assert_eq!(physics_counts(&s), before);
    wait_for(&mut s, |s| s.tank_snapshot(id).unwrap().phase.operational());
    assert_eq!(s.world.tank_ids().count(), crate::tanks::MAX_TANKS);
    assert_eq!(physics_counts(&s), before);
}

/// Reproduce the placement and contact measurements with ordinary match
/// timing. Request once the base can operate. No purchases or replacements.
#[test]
#[ignore = "90 seconds on each of eight seeds with both dirt shapes"]
fn adjacent_tank_site_survey() {
    for seed in [2, 42, 7, 1, 13, 31, 17, 11] {
        for mode in [DirtMode::Round, DirtMode::Angular] {
            let mut s = SurfaceSortieScenario::init_material_match(seed);
            s.enable_dirt_mode(mode);
            let mut exited = false;
            let mut ids = [None; 2];
            let mut peaks = [0; 2];
            for _ in 0..5400 {
                let exit = !exited && (0..2).all(|seat| s.vehicle_settled(seat));
                exited |= exit;
                let inputs = [P1, P2].map(|p| {
                    SurfaceSortieAction {
                        interact_held: exit,
                        ..Default::default()
                    }
                    .encode(p)
                });
                SurfaceSortieScenario::step(&mut s, &inputs, DT);
                for (seat, home) in [0, 2].into_iter().enumerate() {
                    let p = s.base_project(home).unwrap();
                    if ids[seat].is_none() && p.phase == BasePhase::Operational {
                        let before = physics_counts(&s);
                        let admitted = s.try_assemble_tank(
                            p.id.unwrap(),
                            p.owner.unwrap(),
                            Duration::from_secs(20),
                        );
                        if let Some(search) = s.tank_search(home).filter(|q| q.tick == s.tick()) {
                            eprintln!("search {seed} {mode:?} {home} {admitted:?} {search:?}");
                            assert!(search.candidates <= TANK_CANDIDATES);
                            assert!(search.ground_rays <= 17 * search.candidates);
                            assert!(search.clearance_work <= TANK_SEARCH_WORK);
                        }
                        if let Ok(id) = admitted {
                            ids[seat] = Some(id);
                            assert_eq!(
                                physics_counts(&s),
                                (before.0 + 3, before.1 + 3, before.2 + 2)
                            );
                        } else {
                            assert_eq!(physics_counts(&s), before);
                        }
                    }
                    if let Some(t) = ids[seat].and_then(|id| s.tank_snapshot(id))
                        && let TankPhase::Assembling(b) = t.phase
                    {
                        assert!(b.contact_work <= crate::tanks::CONTACT_BUDGET);
                        peaks[seat] = peaks[seat].max(b.contact_work);
                    }
                }
            }
            for (seat, home) in [0, 2].into_iter().enumerate() {
                let p = s.base_project(home).unwrap();
                let tank = ids[seat]
                    .and_then(|id| s.tank_snapshot(id))
                    .map(|t| t.phase);
                eprintln!(
                    "end {seed} {mode:?} {home} {:?} {:?} {tank:?} peak {}",
                    p.phase, p.id, peaks[seat]
                );
            }
        }
    }
}

#[test]
fn neither_a_pilot_nor_a_ship_can_be_displaced_to_make_room() {
    let mut s = base_ready();
    let base = s.base(0).unwrap();
    service::place(&mut s, P1, 6., 0.65, 0.);
    let pilot = physics::primary_body(pilot_physics_id(P1));
    let ship = s.world.physics.ship_body(1);
    let position = base.motion.position + Vec2::new(-6., 1.).rotate_radians(base.motion.angle);
    assert!(
        s.world
            .physics
            .world
            .set_pose(ship, position, base.motion.angle, true)
    );
    let motions =
        |s: &SurfaceSortieState| [pilot, ship].map(|id| s.world.physics.world.motion(id).unwrap());
    let before = motions(&s);
    assert_eq!(
        s.try_assemble_tank(base.id, P1, DT),
        Err(TankAdmissionError::Occupied)
    );
    assert_eq!(s.tank_search(0).unwrap().candidates, TANK_CANDIDATES);
    assert_eq!(motions(&s), before);
    assert!(s.world.tank_ids().next().is_none());
}

pub(crate) fn fill_ground_registry(
    s: &mut SurfaceSortieState,
) -> Vec<surface_forces::GroundSurfaceForce> {
    use surface_forces::{GroundSurfaceForce, MAX_GROUND_FORCES};
    let mut forces = Vec::new();
    for i in 0..MAX_GROUND_FORCES {
        let id = PhysicsId::new(70_000 + i as u64);
        let body = physics::primary_body(id);
        let collider = ColliderId::new(id, ColliderRole::PRIMARY, 0);
        assert!(s.world.physics.world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(40. + i as f32, 125.),
                ..Default::default()
            },
            &[ColliderSpec::ball(collider, 0.1)],
        ));
        let force = GroundSurfaceForce {
            body,
            colliders: vec![collider],
            allegiance: Some(Allegiance::INITIAL_GOVERNMENT),
        };
        assert!(s.register_ground_surface_force(force.clone()));
        forces.push(force);
    }
    forces
}

#[test]
fn an_unarmed_chassis_reserves_its_place_without_registering_a_defender() {
    let mut s = base_ready();
    let mut forces = fill_ground_registry(&mut s);
    assert_eq!(
        s.try_assemble_tank(project(&s).id.unwrap(), P1, DT),
        Err(TankAdmissionError::AtCapacity)
    );
    assert!(s.tank_search(0).is_none());
    let last = forces.pop().unwrap();
    s.unregister_ground_surface_force(last.body.entity);
    let tank = admit(&mut s, DT);
    assert!(!s.register_ground_surface_force(last));
    assert!(defenders(&s, tank).is_empty());
    wait_for(&mut s, |s| {
        s.tank_snapshot(tank).unwrap().phase.operational()
    });
    assert_eq!(defenders(&s, tank), [Allegiance::Player(P1)]);
}
