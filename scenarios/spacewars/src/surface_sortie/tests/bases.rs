//! Explicit placement in the material world. Every change after admission goes
//! through the ordinary match step, including cuts under a live building.

mod construction;
mod damage;
mod rollout;
use super::*;
use crate::{
    bases::{self as building, BaseObservation, CONTACT_BUDGET, Support},
    spaceling_geometry as pilot,
};
use engine_rapier::world::{BodyKind, CollisionGroups, RayCastOptions};
use engine_terrain::{Brush, EditMode, TerrainEdit, TerrainSurface};

// The same generated world and garrison, with explicit placement for
// the geometry probes and paired timing fixture.
fn manual_match() -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material_match_without_garrison(42);
    state.enable_garrisons();
    state
}

/// The #4 rules for paired measurements and manual assembly fixtures.
fn match_without_production(seed: u64) -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material_match_without_garrison(seed);
    state.enable_garrisons();
    state.enable_base_construction(BASE_BUILD_TIME);
    state
}

fn admitted(s: &mut SurfaceSortieState) -> BaseObservation {
    assert!(s.request_base(0));
    assert!(!s.request_base(0));
    for _ in 0..base_sites::BEARINGS / base_sites::BATCH {
        idle(s, 1);
        if let Some(b) = s.base(0) {
            assert!(s.base_search(0).is_none());
            assert_eq!(b.support, Support::Unsupported);
            return b;
        }
        assert!(s.base_search(0).unwrap().checked_this_step <= base_sites::BATCH);
    }
    panic!("no site: {:?}", s.base_search(0))
}

fn settled() -> SurfaceSortieState {
    let mut s = SurfaceSortieScenario::init_material(42, 2);
    admitted(&mut s);
    idle(&mut s, 60);
    assert_eq!(s.base(0).unwrap().support, Support::Usable);
    s
}

fn local(s: &SurfaceSortieState) -> Vec2 {
    let f = motion::SurfaceFrame::read(&s.world.physics, 0);
    (s.base(0).unwrap().motion.position - f.position).rotate_radians(-f.angle)
}

// On the block planet the pads sit on x=58, on either side of y=8.7.
// Cuts are in the turning field's coordinates, one meter per cell.
fn cut(s: &mut SurfaceSortieState, x: f32, y0: f32, y1: f32) {
    let field = s.world.planet_terrain(0).unwrap();
    let cell = |y| field.local_to_cell(Vec2::new(x, y)).unwrap();
    s.world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Capsule {
                    start: cell(y0),
                    end: cell(y1),
                    radius: 0,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
}

#[test]
fn material_shapes_and_moving_worlds_settle_relative_to_the_ground() {
    for mut s in [
        SurfaceSortieScenario::init_material(42, 2),
        SurfaceSortieScenario::init_material_surface(42, 2, TerrainSurface::Contour),
        SurfaceSortieScenario::init_material_surface(42, 2, TerrainSurface::Interpolated),
        SurfaceSortieScenario::material_surface_on(
            SurfaceSortieScenario::init(SurfaceMotionPreset::Orbit, 42),
            2,
            TerrainSurface::Blocks,
        ),
        manual_match(),
    ] {
        let initial = admitted(&mut s);
        let start = local(&s);
        let p = &s.world.physics;
        let center = p.world.center_of_mass(initial.id.body()).unwrap();
        let inherited = p.world.velocity_at_point(p.planet_body(0), center).unwrap();
        assert!((initial.motion.linear_velocity - inherited).length() < 0.001);
        assert!(inherited.length() > building::MAX_SPEED);
        idle(&mut s, 29);
        let b = s.base(0).unwrap();
        assert_eq!(b.support, Support::Settling);
        assert!(b.settled_seconds < building::SETTLE_SECONDS);
        idle(&mut s, 151);
        let b = s.base(0).unwrap();
        assert_eq!(b.id, initial.id);
        assert_eq!(b.support, Support::Usable);
        assert!((local(&s) - start).length() < 0.06);
        assert!((b.motion.position - initial.motion.position).length() > 2.0);
        assert!((b.motion.angle - initial.motion.angle).abs() > 0.02);
    }
}

#[test]
fn undermining_releases_once_and_a_new_landing_has_to_settle() {
    let mut s = settled();
    let first = s.base(0).unwrap();
    assert!(s.complete_base(first.id));
    let population = counts(&s);
    for x in (55..=58).rev() {
        let start = local(&s);
        let before = s.base(0).unwrap().motion;
        cut(&mut s, x as f32, 5.0, 12.0);
        SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
        assert_eq!(s.base(0).unwrap().motion, before);
        assert_eq!(s.base(0).unwrap().support, Support::Usable);
        idle(&mut s, 1);
        let release = s.base(0).unwrap();
        assert_eq!(release.support, Support::Unsupported);
        assert_eq!(release.settled_seconds, 0.0);
        assert!((local(&s) - start).length() < 0.02);
        // One gravity kick. Carrying the whole ground velocity a second time
        // would add almost a metre per second.
        assert!((release.motion.linear_velocity - before.linear_velocity).length() < 0.6);
        idle(&mut s, 11);
        assert!((0.2..0.6).contains(&(start.x - local(&s).x)));
        assert!(!s.request_base(0));
        let mut supported_ticks = 0;
        for _ in 0..88 {
            idle(&mut s, 1);
            let step = s.base(0).unwrap();
            assert!(step.contact_work <= CONTACT_BUDGET);
            assert!(step.motion.position.length().is_finite());
            match step.support {
                Support::Settling => supported_ticks += 1,
                Support::Usable => {
                    assert!(supported_ticks >= 29);
                    break;
                }
                _ => supported_ticks = 0,
            }
        }
        let landed = s.base(0).unwrap();
        assert_eq!(landed.id, first.id);
        assert!(!landed.scaffold);
        assert_eq!(
            landed.support,
            Support::Usable,
            "x={x} {landed:?} {:?}",
            local(&s)
        );
        assert!((start.x - local(&s).x - 1.0).abs() < 0.04);
        assert!(landed.contact_work <= CONTACT_BUDGET);
        assert_eq!(counts(&s).0, population.0);
    }
}

#[test]
fn losing_one_pad_tips_the_base_onto_its_roof_and_keeps_the_slot() {
    let mut s = settled();
    let start = s.base(0).unwrap();
    for x in 54..=58 {
        cut(&mut s, x as f32, 9., 12.);
    }
    idle(&mut s, 1);
    assert_eq!(s.base(0).unwrap().support, Support::Unsupported);
    idle(&mut s, 159);
    let b = s.base(0).unwrap();
    assert_eq!(b.id, start.id);
    assert_eq!(b.support, Support::Tilted);
    assert!(libm::cosf(b.motion.angle - start.motion.angle) < -0.99);
    assert!(local(&s).x < 55.0);
    assert!(!s.request_base(0));
}

#[test]
fn a_real_detached_slab_can_carry_the_building_but_cannot_enable_it() {
    let mut s = settled();
    cut(&mut s, 57.0, -25., 25.);
    for _ in 0..120 {
        idle(&mut s, 1);
        assert_eq!(s.base(0).unwrap().support, Support::Unsupported);
    }
    let fragment = s.world.terrain_fragments().next().unwrap().id();
    let body = s.base(0).unwrap().id.body();
    let world = &s.world.physics.world;
    let pads = world
        .collider_ids()
        .filter(|c| c.entity == body.entity && c.part < 2);
    assert_eq!(
        pads.filter(|&pad| world
            .surface_contacts(pad)
            .any(|c| c.collider.entity == fragment))
            .count(),
        2
    );
    assert!(!s.request_base(0));
}

fn counts(s: &SurfaceSortieState) -> (usize, usize) {
    let world = &s.world.physics.world;
    (world.body_count(), world.collider_count())
}

#[test]
fn flag_first_then_fresh_footprints_after_retirement() {
    let mut s = SurfaceSortieScenario::init_material_flag_crossing_trial(42, 0);
    let flag = s.local_flag_position(0).unwrap();
    let initial = admitted(&mut s);
    assert!((local(&s) - flag).length() < 3.0);
    assert!(s.retire_base(initial.id));
    assert!(!s.retire_base(initial.id));
    assert!(!s.complete_base(initial.id));
    let next = admitted(&mut s);
    assert_ne!(next.id, initial.id);
    assert!(!s.world.physics.world.contains_body(initial.id.body()));
    let f = motion::SurfaceFrame::read(&s.world.physics, 0);
    let up = (next.motion.position - f.position).normalized();
    assert_eq!(s.base_site(0, f, up), Err(SiteStatus::Occupied));
    assert!(s.retire_base(next.id));
    assert!(s.base_site(0, f, up).is_ok());
}

#[test]
fn blocked_search_backs_off_and_restarts_on_a_terrain_revision() {
    let mut s = SurfaceSortieScenario::init_material(42, 2);
    assert!(!s.request_base(1));
    let initial = counts(&s);
    // A test obstruction that only participates in the building's clearance
    // query. It cannot move the ships or replace the material in a ray.
    let id = PhysicsId::new(9841);
    let mut block = ColliderSpec::ball(ColliderId::new(id, ColliderRole::PRIMARY, 0), 70.0);
    block.collision_groups = CollisionGroups::new(
        physics::base_groups().memberships,
        physics::base_groups().memberships,
    );
    assert!(s.world.physics.world.insert_body(
        physics::primary_body(id),
        BodySpec {
            kind: BodyKind::Fixed,
            position: s.world.planets[0].position,
            ..Default::default()
        },
        &[block]
    ));
    assert!(s.request_base(0));
    for _ in 0..base_sites::BEARINGS / base_sites::BATCH {
        idle(&mut s, 1);
        assert_eq!(
            s.base_search(0).unwrap().checked_this_step,
            base_sites::BATCH
        );
    }
    let waiting = s.base_search(0).unwrap();
    assert_eq!(waiting.status, SiteStatus::WaitingForGround);
    assert!(waiting.retry_in > 0);
    idle(&mut s, 1);
    assert_eq!(s.base_search(0).unwrap().checked_this_step, 0);
    assert!(s.world.physics.world.remove_entity(id));
    assert_eq!(counts(&s), initial);
    cut(&mut s, 58.0, 5.0, 12.0);
    idle(&mut s, 1);
    assert!(s.base(0).is_some() || s.base_search(0).unwrap().checked_this_step > 0);
    idle(&mut s, 40);
    let b = s.base(0).unwrap();
    assert!(local(&s).x < 59.0 || local(&s).y < 5.0);
    assert_eq!(counts(&s).0, initial.0 + 1);
    assert!(s.retire_base(b.id));
    assert!(s.request_base(0));
    assert!(s.cancel_base_request(0));
    idle(&mut s, 40);
    assert!(s.base(0).is_none());
}

#[test]
fn a_real_capsule_fits_through_both_doors_and_completion_preserves_it() {
    let mut s = settled();
    let b = s.base(0).unwrap();
    let at = |x, y| b.motion.position + Vec2::new(x, y).rotate_radians(b.motion.angle);
    for i in -16..=16 {
        let pos = at(i as f32 * 0.1, -0.1);
        assert!(s.world.physics.world.capsule_is_clear(
            pos,
            b.motion.angle,
            pilot::HALF_SEGMENT,
            pilot::RADIUS,
            physics::spaceling_collision_groups()
        ));
    }
    assert!(!b.contains_pilot(at(1.2, 0.0), b.motion.angle));
    assert!(!b.contains_pilot(at(0.0, 0.5), b.motion.angle));
    let actor = SpacelingAssembly::insert(
        &mut s.world.physics.world,
        pilot_physics_id(PlayerId::PLAYER_1),
        at(0.0, 0.0),
        b.motion.angle,
        SurfaceSortieState::spec(),
    )
    .unwrap();
    s.pilots[0].set_on_foot(actor);
    idle(&mut s, 45);
    let pilot = s.spaceling_snapshot(0).unwrap().motion;
    let occupied = s.base(0).unwrap();
    assert!(
        occupied.contains_pilot(pilot.position, pilot.angle),
        "{occupied:?} {pilot:?}"
    );
    let before = counts(&s);
    assert!(s.complete_base(b.id));
    assert_eq!(counts(&s), before);
    assert_eq!(occupied.motion, s.base(0).unwrap().motion);
    assert_eq!(pilot, s.spaceling_snapshot(0).unwrap().motion);
    assert!(!s.base(0).unwrap().scaffold);
}

#[test]
fn rendered_rectangles_match_each_live_collider_in_both_stages() {
    let mut s = settled();
    let b = s.base(0).unwrap();
    let world = &s.world.physics.world;
    let mut outlines = Vec::new();
    for (i, part) in building::PARTS.into_iter().enumerate() {
        let id = ColliderId::new(b.id.body().entity, ColliderRole::PRIMARY, i as u16);
        let mut corners = Vec::new();
        for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            let corner = part.center + Vec2::new(x * part.half.x, y * part.half.y);
            corners.push(render_point(
                b.motion.position + corner.rotate_radians(b.motion.angle),
            ));
        }
        outlines.push(corners);
        for dir in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
            let n = dir.rotate_radians(b.motion.angle);
            let center = b.motion.position + part.center.rotate_radians(b.motion.angle);
            let hit = world
                .cast_ray_keeping(
                    center + n * 2.,
                    -n,
                    RayCastOptions {
                        max_distance: 3.,
                        ..Default::default()
                    },
                    |c| c == id,
                )
                .unwrap();
            let expected = part.half.dot(dir).abs();
            assert!((hit.point - center - n * expected).length() < 0.001);
        }
    }
    let rendered = |s: &SurfaceSortieState| {
        let frame = SurfaceSortieScenario::render_frame(s);
        let polygons: Vec<_> = frame
            .layers
            .into_iter()
            .flat_map(|l| l.primitives)
            .filter_map(|p| match p {
                RenderPrimitive::Polygon(p) if outlines.contains(&p.points) => Some(p),
                _ => None,
            })
            .collect();
        assert_eq!(polygons.len(), building::PARTS.len());
        polygons
    };
    let scaffold = rendered(&s);
    assert!(s.complete_base(b.id));
    assert_ne!(scaffold, rendered(&s));
}

#[test]
fn explicit_only_and_retirement_in_a_fresh_match() {
    for mode in [
        engine_common::DirtMode::Round,
        engine_common::DirtMode::Angular,
    ] {
        let fresh = || {
            let mut s = manual_match();
            s.enable_dirt_mode(mode);
            s
        };
        let mut s = fresh();
        idle(&mut s, 5);
        assert!(s.base(0).is_none() && s.base_search(0).is_none());
        let population = counts(&s);
        let mut replay = s.clone();
        let a = admitted(&mut s);
        let b = admitted(&mut replay);
        assert_eq!(a.motion, b.motion);
        assert_eq!(
            counts(&s),
            (population.0 + 1, population.1 + building::PARTS.len())
        );
        assert!(s.retire_base(a.id));
        assert_eq!(counts(&s), population);
        let mut rematch = fresh();
        idle(&mut rematch, 5);
        assert_eq!(counts(&rematch), population);
        assert!(rematch.base(0).is_none() && rematch.base_search(0).is_none());
    }
}

#[test]
#[ignore = "paired workstation measurement, run alone with --nocapture"]
fn paired_base_cost() {
    use std::time::Instant;
    let bare = manual_match();
    let mut cases = [bare.clone(), bare];
    assert!(cases[1].request_base(0));
    let mut samples = [Vec::new(), Vec::new()];
    let mut work = 0;
    for tick in 0..720 {
        for index in [tick % 2, 1 - tick % 2] {
            let s = &mut cases[index];
            let start = Instant::now();
            SurfaceSortieScenario::step(s, &[], Duration::from_nanos(16_666_667));
            let step = start.elapsed();
            let frame =
                SurfaceSortieScenario::player_frame_in_view(s, 0, RenderPoint::new(1024., 768.));
            std::hint::black_box(frame);
            if tick >= 120 {
                samples[index].push([
                    step.as_secs_f64() * 1e6,
                    start.elapsed().as_secs_f64() * 1e6,
                ]);
                if index == 1 {
                    let b = s.base(0).unwrap();
                    work = work.max(b.contact_work);
                }
            }
        }
    }
    for (s, measurements) in cases.iter().zip(samples.iter_mut()) {
        assert!(s.match_outcome().is_none());
        eprintln!(
            "bodies/colliders {:?}, base {:?}",
            counts(s),
            s.base(0).map(|b| b.support)
        );
        for (k, label) in ["step", "step+frame"].into_iter().enumerate() {
            measurements.sort_by(|a, b| a[k].total_cmp(&b[k]));
            eprintln!(
                "{label} median {:.2} us, p95 {:.2} us",
                measurements[299][k], measurements[569][k]
            );
        }
    }
    eprintln!("max contact work {work}");
}

#[test]
fn a_gap_between_the_pads_or_an_occupied_room_prevents_admission() {
    let mut s = settled();
    let first = s.base(0).unwrap();
    let bearing = local(&s).normalized();
    assert!(s.retire_base(first.id));
    let site = |s: &SurfaceSortieState| {
        let f = motion::SurfaceFrame::read(&s.world.physics, 0);
        s.base_site(0, f, bearing.rotate_radians(f.angle))
    };
    let (position, angle) = site(&s).unwrap();
    let mut occupied = s.clone();
    let actor = SpacelingAssembly::insert(
        &mut occupied.world.physics.world,
        pilot_physics_id(PlayerId::PLAYER_1),
        position,
        angle,
        SurfaceSortieState::spec(),
    )
    .unwrap();
    occupied.pilots[0].set_on_foot(actor);
    let before = occupied.spaceling_snapshot(0).unwrap().motion;
    assert_eq!(site(&occupied), Err(SiteStatus::Occupied));
    assert_eq!(occupied.spaceling_snapshot(0).unwrap().motion, before);
    cut(&mut s, 58., 9., 9.);
    idle(&mut s, 1);
    assert_eq!(site(&s), Err(SiteStatus::WaitingForGround));
}

#[test]
fn sliding_across_intact_ground_breaks_continuous_support() {
    let mut s = settled();
    let b = s.base(0).unwrap();
    let slide = Vec2::X.rotate_radians(b.motion.angle) * 2.0;
    assert!(s.world.physics.world.set_velocity(
        b.id.body(),
        b.motion.linear_velocity + slide,
        b.motion.angular_velocity,
        true
    ));
    idle(&mut s, 1);
    let moved = s.base(0).unwrap();
    assert_eq!(moved.support, Support::Moving);
    assert_eq!(moved.settled_seconds, 0.);
}
