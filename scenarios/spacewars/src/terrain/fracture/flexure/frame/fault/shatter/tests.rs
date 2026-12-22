use super::*;
use crate::siege::{FaultTrial, Siege};

#[test]
fn joint_axes_match_projection_and_force_on_both_faces() {
    let a = Motion {
        v: Vec2::new(0.5, -1.25),
        spin: -0.25,
    };
    let b = Motion {
        v: Vec2::new(-0.75, 2.5),
        spin: 1.5,
    };
    let h = 0.25;
    for (up, normal) in [(false, Vec2::X), (true, Vec2::Y)] {
        let joint = Joint {
            a: 0,
            b: 1,
            key: (0, 0, up),
            broken: false,
            k: [1.; 3],
            face: Face {
                normal,
                ..Default::default()
            },
        };
        let d = b.v - a.v;
        assert_eq!(
            joint.modes(a, b, h),
            [
                d.dot(normal),
                d.dot(perp(normal)) - h * (a.spin + b.spin),
                b.spin - a.spin,
            ]
        );
        assert_eq!(joint.force(2., -3.), normal * 2. - perp(normal) * 3.);
    }
}

#[test]
fn a_cropped_piece_keeps_only_the_cracks_between_its_own_cells() {
    let id = physics::primary_body(PhysicsId::new(1234));
    let cells = [(8, 6), (8, 7), (9, 7), (9, 6), (10, 6)].map(|(x, y)| CellCoord::new(x, y));
    let cracks = BTreeSet::from([(7, 6, false), (8, 6, true), (9, 7, false), (10, 6, true)]);
    let mut lab = Shatter::default();
    lab.inherit(id, &cells, &cracks);
    assert_eq!(lab.open[&id], BTreeSet::from([(0, 0, true)]));
}

fn before_impact() -> (Siege, Landing) {
    let run = FaultTrial::Drive(52);
    let mut g = run.start(7);
    g.enable_shatter();
    for _ in 0..262 {
        run.step(&mut g);
    }
    assert!(g.landings().unwrap().pending());
    let mut after = g.clone();
    run.step(&mut after);
    let hit = after.landings().unwrap().last.as_ref().unwrap().contact;
    (g, hit)
}

#[test]
fn the_wave_splits_the_actual_block_and_conserves_its_solved_motion() {
    let (mut g, hit) = before_impact();
    let cells = g.material_cells();
    let world = &g.world.physics.world;
    let motion = world.motion(hit.body).unwrap();
    let origin = world.center_of_mass(hit.body).unwrap();
    let inertia = world.dynamic_body_inertia(hit.body).unwrap();
    assert_eq!(g.world.terrain_fragments().count(), 1);
    // Publish the queued impact without integrating another frame of
    // orbital motion or another round of ground and tank contacts.
    crate::terrain::fracture::commit(&mut g.world);
    let b = g.shatter().unwrap().latest.as_ref().unwrap();
    assert_eq!((b.tick, b.breaks.len(), b.pieces.len()), (263, 20, 6));
    assert_eq!(b.frames.len(), 24);
    assert!(
        b.breaks
            .iter()
            .all(|c| c.face.energy >= c.face.price && c.ms > 0.)
    );
    assert!(b.breaks.windows(2).all(|w| w[1].ms >= w[0].ms));
    let price = b.breaks.iter().map(|c| c.face.price).sum::<f32>();
    assert_eq!(price, b.fracture);
    assert_eq!(
        b.work + g.landings().unwrap().last.as_ref().unwrap().impact.work,
        hit.loss
    );
    assert!(b.fracture + b.kinetic <= b.work && b.kinetic > 0.);
    assert_eq!(cells, g.material_cells());
    assert_eq!(g.world.terrain_fragments().count(), 6);
    assert!(g.world.terrain_diagnostics().issues.is_empty());

    // Compare in the solved parent's translating and rotating frame.
    let world = &g.world.physics.world;
    let mut linear = Vec2::ZERO;
    let mut angular = 0.;
    let mut relative = 0.;
    let mut total = 0.;
    let mut combined = 0.;
    for part in g.world.terrain_fragments() {
        let id = part.assembly.body();
        let arm = world.center_of_mass(id).unwrap() - origin;
        let mass = world.body_mass(id).unwrap();
        let moment = world.dynamic_body_inertia(id).unwrap();
        let after = world.motion(id).unwrap();
        let v =
            after.linear_velocity - motion.linear_velocity - perp(arm) * motion.angular_velocity;
        let spin = after.angular_velocity - motion.angular_velocity;
        total += mass;
        combined += moment + mass * arm.length_squared();
        linear += v * mass;
        angular += perp(arm).dot(v) * mass + moment * spin;
        relative += 0.5 * (mass * v.length_squared() + moment * spin * spin);
    }
    assert!((total - hit.mass).abs() < 1e-4);
    assert!(
        (combined - inertia).abs() < 0.005,
        "{combined} vs {inertia}"
    );
    assert!(linear.length_squared() < 1e-5, "{linear:?}");
    assert!(angular.abs() < 0.005, "{angular}");
    assert!(
        (relative - b.kinetic).abs() < 0.005,
        "{relative} vs {}",
        b.kinetic
    );
}

#[test]
fn stale_or_unfunded_partitions_leave_no_partial_break() {
    let (mut g, hit) = before_impact();
    let cells = g.material_cells();
    let first = g.world.terrain.next_fragment;
    let mut lab = Shatter::default();
    lab.strike(
        &mut g.world,
        Landing {
            revision: hit.revision + 1,
            ..hit
        },
    );
    assert_eq!(lab.stale, 1);
    g.world.terrain.next_fragment = u64::MAX;
    lab.strike(&mut g.world, hit);
    assert_eq!(lab.refused, 1);
    assert_eq!(lab.count, 0);
    assert_eq!(g.material_cells(), cells);
    assert!(lab.open.is_empty());
    assert_eq!(g.world.terrain_fragments().count(), 1);
    g.world.terrain.next_fragment = first;
    lab.strike(&mut g.world, hit);
    assert_eq!(lab.splits, 1);
    assert_eq!(g.material_cells(), cells);
}

#[test]
fn a_soft_landing_leaves_the_entire_block_together() {
    let run = FaultTrial::Cannon(32);
    let mut g = run.start(7);
    g.enable_shatter();
    for _ in 0..157 {
        run.step(&mut g);
    }
    let s = g.shatter().unwrap();
    let b = s.latest.as_ref().unwrap();
    assert!(b.work > 0. && b.frames.iter().any(|f| !f.is_empty()));
    assert_eq!(b.pieces, [49.25]);
    assert_eq!((s.breaks, s.splits, s.refused, s.stale), (0, 0, 0, 0));
    assert_eq!(s.kinetic, 0.);
    assert_eq!(g.landings().unwrap().opened, 2);
}

#[test]
fn a_new_impact_can_split_a_survivor() {
    let run = FaultTrial::Drive(53);
    let mut g = run.start(7);
    g.enable_shatter();
    for _ in 0..270 {
        run.step(&mut g);
    }
    let s = g.shatter().unwrap();
    let big = s.strongest.as_ref().unwrap();
    let next = s.latest.as_ref().unwrap();
    assert_eq!(s.splits, 2);
    assert_eq!(big.tick, 258);
    assert_eq!(big.pieces, [39., 9.5]);
    assert_eq!(next.tick, 270);
    assert_eq!(next.mass, 39.);
    assert!(next.pieces.len() > 1);
    assert_eq!((s.stale, s.refused), (0, 0));
}
