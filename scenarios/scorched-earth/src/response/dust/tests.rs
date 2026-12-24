use super::*;
use engine_rapier::{
    terrain::{
        GrainSeed,
        fines::{SCATTER, WAIT, WIDTH},
    },
    world::BodyMotion,
};
use engine_terrain::{Cell, CellCoord};

fn seed(at: Vec2) -> GrainSeed {
    GrainSeed {
        cell: Cell {
            material: DIRT,
            durability: 76,
        },
        cell_size: CELL_SIZE,
        parent_offset: at,
    }
}

fn stationary() -> BodyMotion {
    BodyMotion {
        position: Vec2::ZERO,
        angle: 0.,
        linear_velocity: Vec2::ZERO,
        angular_velocity: 0.,
    }
}

#[test]
fn packing_waits_for_sixteen_compatible_grains_and_clear_ground() {
    let mut s = ScorchedState::terrain_trial(Landscape::Bank, 7);
    let mut dust = Dust::new();
    let mut next = 1000;
    let field = &mut s.duel.terrain[0];
    let at = CellCoord::new(FIELD_WIDTH as i32 / 2 - 20, FIELD_HEIGHT as i32 / 2 - 9);
    let center = field.terrain.cell_center(at);
    let seed = seed(center);
    dust.scatter(
        &mut s.physics,
        &mut next,
        stationary(),
        Vec2::ZERO,
        seed,
        Vec2::ZERO,
    );
    for _ in 0..90 {
        s.physics.step(DT);
        // Sample the real contacts, leaving publication for the test.
        dust.settle(&mut s.physics, field, 1);
    }
    assert_eq!(dust.report().resting, PER_CELL);
    let unchanged = field.terrain.hash();
    dust.packets[0].quiet = 0;
    dust.pack(&mut s.physics, field);
    assert_eq!(dust.packets.len(), PER_CELL);
    dust.packets[0].quiet = WAIT;
    let id = PhysicsId::new(2000);
    let collider = ColliderId::new(id, ColliderRole::PRIMARY, 0);
    // A body has just moved over the proposed surface. The contact index
    // from the previous step cannot see the new obstacle.
    assert!(s.physics.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: center,
            ..Default::default()
        },
        &[ColliderSpec::ball(collider, 0.6)]
    ));
    dust.pack(&mut s.physics, field);
    assert_eq!(field.terrain.hash(), unchanged);
    dust.audit(&s.physics, &field.terrain).unwrap();
    assert_eq!(dust.packets.len(), PER_CELL);
    assert!(s.physics.remove_entity(id));
    let bodies: Vec<_> = dust.packets.iter().map(|p| p.grain.body()).collect();
    dust.pack(&mut s.physics, field);
    assert_eq!(dust.totals.packed_cells, 1);
    assert!(dust.packets.is_empty());
    assert!(bodies.iter().all(|&body| s.physics.motion(body).is_none()));
    let &(x, y) = dust.deposits.first().unwrap();
    let deposit = CellCoord::new(x, y);
    assert_eq!(field.terrain.cell(deposit), Some(seed.cell));
    assert_eq!(field.hash, field.terrain.hash());
    assert!(field.geometry.is_current(&field.terrain));
    assert_ne!(field.hash, unchanged);
    dust.audit(&s.physics, &field.terrain).unwrap();
}

#[test]
fn splitting_a_spinning_cell_preserves_mass_and_inherited_motion_and_pays_for_spread() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    let mut dust = Dust::new();
    let parent = BodyMotion {
        position: Vec2::new(3., -2.),
        angle: 0.6,
        linear_velocity: Vec2::new(-1., 4.),
        angular_velocity: 3.,
    };
    let center = Vec2::new(4., -2.);
    let seed = seed(Vec2::new(2., 3.));
    let at = parent.position + seed.parent_offset.rotate_radians(parent.angle);
    let kick = Vec2::new(3., -7.);
    let mut next = 91;
    let paid = dust.scatter(&mut world, &mut next, parent, center, seed, kick);
    assert_eq!(next, 91 + PER_CELL as u64);
    assert_eq!(dust.cells(), 1);
    let mut total = 0.;
    let mut centroid = Vec2::ZERO;
    let mut energy = 0.;
    let mut momentum = Vec2::ZERO;
    let mut inertia = 0.;
    let mut spin = 0.;
    for p in &dust.packets {
        assert_eq!(p.grain.cell(), seed.cell);
        let m = world.motion(p.grain.body()).unwrap();
        let mass = world.body_mass(p.grain.body()).unwrap();
        let lever = m.position - at;
        let offset = m.position - center;
        assert!((m.angular_velocity - parent.angular_velocity).abs() < 1e-5);
        let relative = m.linear_velocity
            - parent.linear_velocity
            - Vec2::new(-offset.y, offset.x) * parent.angular_velocity;
        total += mass;
        centroid += m.position * mass;
        momentum += relative * mass;
        energy += 0.5 * mass * relative.length_squared();
        inertia += mass * (lever.length_squared() + WIDTH * WIDTH / 6.);
        spin += mass * (lever.x * relative.y - lever.y * relative.x);
    }
    assert_eq!(total, CELL_SIZE * CELL_SIZE);
    assert!((centroid - at * total).length() < 1e-5);
    assert!((inertia - total * CELL_SIZE * CELL_SIZE / 6.).abs() < 1e-5);
    assert!(spin.abs() < 1e-5);
    let drift = kick.rotate_radians(parent.angle) * (1. - SCATTER * SCATTER).sqrt();
    assert!((momentum - drift * total).length() < 1e-5);
    assert!((paid - 0.5 * total * kick.length_squared()).abs() < 1e-5);
    assert!((energy - paid).abs() < 1e-5);
}

#[test]
fn a_cloud_in_front_of_the_barrel_does_not_shorten_the_launch() {
    let mut s = ScorchedState::terrain_trial(Landscape::Bank, 7);
    let barrel = s.barrel(0);
    let duel = &mut s.duel;
    duel.response.as_mut().unwrap().dust.scatter(
        &mut s.physics,
        &mut duel.next_id,
        stationary(),
        Vec2::ZERO,
        seed(barrel.pivot.midpoint(barrel.muzzle)),
        Vec2::ZERO,
    );
    duel.initial_cells += 1;
    // Publish the new bodies to the world's spatial queries.
    s.advance(0.);
    let muzzle = s.barrel(0).muzzle;
    s.fire(0);
    assert_eq!(s.shells[0].position, muzzle);
    s.audit().unwrap();
}

#[test]
fn a_physical_round_scatters_dust_then_bursts_once_on_solid_ground() {
    let mut s = ScorchedState::terrain_trial(Landscape::Bank, 7);
    let duel = &mut s.duel;
    let dust = &mut duel.response.as_mut().unwrap().dust;
    dust.scatter(
        &mut s.physics,
        &mut duel.next_id,
        stationary(),
        Vec2::ZERO,
        seed(Vec2::new(-8., 0.)),
        Vec2::ZERO,
    );
    duel.initial_cells += 1;
    let grains: Vec<_> = dust.packets.iter().map(|p| p.grain.body()).collect();
    // Isolate the collision from atmospheric drag for the momentum check.
    for &body in &grains {
        s.physics.set_damping(body, 0., 0.);
    }
    let v = Vec2::X * 32.;
    duel.spawn_shell(&mut s.physics, 0, Vec2::new(-9., 0.), v, 0, None, 1, None);
    let round = duel.shells[0].body;
    for _ in 0..3 {
        s.advance(0.);
    }
    assert_eq!(s.impacts, 0);
    let after = s.physics.motion(round).unwrap().linear_velocity;
    assert!(after.x > 0. && after.x < v.x);
    let mut energy = 0.5 * cannon::ROUND_MASS * after.x.powi(2);
    let mut momentum = after.x * cannon::ROUND_MASS;
    for body in grains {
        let speed = s.physics.motion(body).unwrap().linear_velocity.x;
        energy += 0.5 * WIDTH * WIDTH * speed.powi(2);
        momentum += speed * WIDTH * WIDTH;
    }
    assert!(
        (momentum - v.x * cannon::ROUND_MASS).abs() < 0.001,
        "{momentum} vs {} after {after:?}",
        v.x * cannon::ROUND_MASS
    );
    assert!(energy < 0.5 * cannon::ROUND_MASS * v.length_squared());
    // A cloud as heavy as the round can deflect it onto the floor.
    for _ in 0..60 {
        s.advance(0.);
        if s.impacts == 1 {
            break;
        }
    }
    assert_eq!(s.impacts, 1);
    assert!(s.physics.motion(round).is_none());
    let [event] = s.impact_events.as_slice() else {
        panic!("expected one impact");
    };
    let ground = s.terrain[0].assembly.body();
    assert_eq!(event.collider.entity, ground.entity);
    let report = s.response_report().unwrap();
    assert_eq!(event.intercepted, [(ground, report.work)]);
    assert_eq!(event.unmodeled, report.work);
    assert!(report.released > 0);
    s.audit().unwrap();
}

#[test]
fn a_fast_grain_at_an_internal_seam_keeps_sliding_along_the_exposed_floor() {
    let mut s = ScorchedState::terrain_trial(Landscape::Bank, 7);
    let mut dust = Dust::new();
    let at = Vec2::new(-12.5, -4.75);
    let mut next = 1000;
    dust.scatter(
        &mut s.physics,
        &mut next,
        stationary(),
        Vec2::ZERO,
        seed(at + Vec2::Y),
        Vec2::ZERO,
    );
    let body = dust.packets[0].grain.body();
    s.physics
        .set_pose(body, at - Vec2::Y * WIDTH * 0.5, 0., true);
    s.physics.set_velocity(body, Vec2::new(2., -7.), 1., true);
    dust.constrain(&mut s.physics, &s.duel.terrain[0]);
    let m = s.physics.motion(body).unwrap();
    assert!((m.position - (at + Vec2::Y * (WIDTH * 0.5))).length() < 0.001);
    assert_eq!(m.linear_velocity, Vec2::new(2., 0.));
    assert_eq!(m.angular_velocity, 1.);
}

#[test]
fn crack_dust_spends_only_its_share_without_adding_drift_or_spin() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    let mut dust = Dust::new();
    let mut next = 1000;
    let parent = BodyMotion {
        angle: 0.63,
        ..stationary()
    };
    let at = Vec2::new(0.5, 1.5);
    dust.scatter(
        &mut world,
        &mut next,
        parent,
        Vec2::ZERO,
        seed(at),
        Vec2::ZERO,
    );
    let work = dust.separate_cell(&mut world, 0, at, parent.angle, 0.04);
    let mut momentum = Vec2::ZERO;
    let mut spin = 0.;
    let mut energy = 0.;
    for p in &dust.packets {
        let m = world.motion(p.grain.body()).unwrap();
        let mass = world.body_mass(p.grain.body()).unwrap();
        let lever = m.position - at.rotate_radians(parent.angle);
        let impulse = m.linear_velocity * mass;
        momentum += impulse;
        spin += lever.x * impulse.y - lever.y * impulse.x;
        energy += 0.5 * mass * m.linear_velocity.length_squared();
    }
    assert!(momentum.length() < 1e-5 && spin.abs() < 1e-5);
    assert!((energy - work).abs() < 1e-5 && (work - 0.04).abs() < 1e-5);
}
