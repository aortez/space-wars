use super::*;
use engine_rapier::terrain::GrainSeed;
use engine_terrain::Cell;

fn local(pose: BodyMotion, position: Vec2) -> Vec2 {
    (position - pose.position).rotate_radians(-pose.angle)
}

fn check_centers(trial: &PlanetTrial) {
    let ground = &trial.terrain[0];
    let pose = trial.pose();
    for (m, _) in trial.fines() {
        let point = local(pose, m.position);
        assert!(point.length().is_finite());
        assert_eq!(
            ground.geometry.source_cell(&ground.terrain, point),
            None,
            "buried grain at {point:?}"
        );
    }
}

#[test]
fn gravity_matches_the_surface_and_weakens_in_both_directions() {
    let center = Vec2::new(7., -3.);
    assert_eq!(gravity(center, center), Vec2::ZERO);
    for up in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
        for (radius, strength) in [(0.5, 0.5), (1., 1.), (2., 0.25)] {
            let pull = gravity(center, center + up * (radius * RADIUS));
            assert!(pull.distance_to(-up * (GRAVITY * strength)) < 1e-4);
        }
    }
}

#[test]
fn ballistic_dirt_returns_packs_turns_and_takes_another_round() {
    let mut trial = PlanetTrial::new(0.24);
    let initial = trial.audit().unwrap().initial;
    assert!(trial.fire(-4f32.to_radians(), 22.));
    assert!(!trial.fire(0., 22.));
    for _ in 0..30 {
        trial.step();
        if trial.impact().is_some() {
            break;
        }
    }
    let hit = &trial.impact().unwrap().report;
    assert!(hit.pulverized > 0 && hit.kinetic > 0. && hit.fracture + hit.kinetic <= hit.work);
    let ground = &trial.terrain[0];
    let old = ground.terrain.clone();
    let pose = trial.pose();
    let launched: Vec<_> = trial
        .dust
        .packets
        .iter()
        .map(|p| {
            let m = trial.world.motion(p.grain.body()).unwrap();
            (p.grain.id(), local(pose, m.position), p.grain.cell())
        })
        .collect();
    assert_eq!(launched.len(), hit.pulverized * dust::PER_CELL);
    for _ in 0..330 {
        trial.step();
        check_centers(&trial);
        if trial.deposits().next().is_some() {
            break;
        }
    }
    let site = trial
        .deposits()
        .next()
        .expect("dirt collected in the basin");
    let at = old.local_to_cell(site).unwrap();
    assert_eq!(old.cell(at), Some(Cell::VOID));
    let new = trial.terrain[0].terrain.cell(at).unwrap();
    let returned: Vec<_> = launched
        .iter()
        .filter(|(id, _, _)| !trial.dust.contains(*id))
        .collect();
    assert_eq!(returned.len(), dust::PER_CELL);
    for &(_, start, cell) in returned {
        assert_eq!(cell, new);
        assert!(
            start.distance_to(site) > 2.,
            "the new cell came from the ridge"
        );
    }
    assert_eq!(trial.audit().unwrap().initial, initial);
    let deposited = trial.pose();
    let half_turn = (std::f32::consts::PI / (trial.spin * DT)).ceil() as u64;
    for _ in 0..half_turn {
        trial.step();
    }
    let pose = trial.pose();
    assert!(pose.position.distance_to(deposited.position) > 5.);
    let radial = site.rotate_radians(pose.angle);
    assert!(radial.dot(site.rotate_radians(deposited.angle)) < -0.99 * site.length_squared());
    assert_eq!(trial.terrain[0].terrain.cell(at), Some(new));
    // The new collider must turn with the field. Query it through any dust.
    let ray = trial
        .world
        .cast_ray_keeping(
            pose.position + radial + radial.normalized(),
            -radial.normalized(),
            RayCastOptions {
                max_distance: 1.5,
                ..Default::default()
            },
            |collider| collider.entity == GROUND,
        )
        .unwrap();
    assert!(ray.point.distance_to(pose.position + radial) < 0.4);
    assert!(trial.fire(libm::atan2f(site.x, site.y), 30.));
    for _ in 0..45 {
        trial.step();
        if trial.impact().is_some() {
            break;
        }
    }
    let impact = trial.impact().unwrap();
    assert_eq!(impact.target, Target::Crust);
    let report = &impact.report;
    assert!(local(trial.pose(), impact.position).distance_to(site) < 0.4);
    assert!(report.released > 0 && !report.refused);
    assert_eq!(trial.terrain[0].terrain.cell(at), Some(Cell::VOID));
    assert!(trial.dust_report().reopened_cells > 0);
    assert_eq!(trial.audit().unwrap().initial, initial);
}

#[test]
fn a_moving_side_or_underside_can_support_a_whole_cell() {
    for (up, spin) in [(Vec2::X, 0.24), (-Vec2::Y, -0.24), (-Vec2::X, 0.)] {
        let mut trial = PlanetTrial::new(spin);
        trial.step();
        let pose = trial.pose();
        let center = trial
            .world
            .center_of_mass(trial.terrain[0].assembly.body())
            .unwrap();
        // Break exactly one exposed cell into a supported pocket to
        // isolate the support test from differences in blast footprints.
        use engine_rapier::terrain::{MaterialEdit, PreparedRelease};
        use engine_terrain::{Brush, EditMode, TerrainEdit};
        let site = up * (RADIUS - 0.25);
        let field = &trial.terrain[0].terrain;
        let at = field.local_to_cell(site).unwrap();
        let cell = field.cell(at).unwrap();
        let plan = PreparedRelease::from_edits(
            field,
            [MaterialEdit::Discard(TerrainEdit {
                brush: Brush::Circle {
                    center: at,
                    radius: 0,
                },
                mode: EditMode::Remove,
            })],
        )
        .unwrap();
        let (mut ground, world, _) = trial.materials();
        assert!(ground.commit(world, vec![(0, plan)]).is_ok());
        trial.dust.scatter(
            &mut trial.world,
            &mut trial.next_id,
            pose,
            center,
            GrainSeed {
                cell,
                cell_size: CELL_SIZE,
                parent_offset: site,
            },
            Vec2::ZERO,
        );
        for _ in 0..300 {
            trial.step();
        }
        trial.audit().unwrap();
        assert_eq!(
            trial.dust_report().packed_cells,
            1,
            "{up:?} {:?}",
            trial.dust_report()
        );
        let field = &trial.terrain[0].terrain;
        let packed = trial.deposits().next().unwrap();
        assert!(packed.distance_to(site) <= CELL_SIZE);
        assert_eq!(field.cell(field.local_to_cell(packed).unwrap()), Some(cell));
    }
}

#[test]
fn groove_has_no_buried_centers_and_fast_ejecta_can_escape() {
    let mut trial = PlanetTrial::new(0.24);
    assert!(trial.fire(8f32.to_radians(), 22.));
    for _ in 0..240 {
        trial.step();
        check_centers(&trial);
    }
    let pose = trial.pose();
    assert!(trial.fines().any(|(m, resting)| {
        let delta = m.position - pose.position;
        let v = m.linear_velocity - DRIFT;
        !resting
            && delta.length() > 2. * RADIUS
            && v.dot(delta) > 0.
            && v.length_squared() * delta.length() > 2. * GRAVITY * RADIUS * RADIUS
    }));
    trial.audit().unwrap();
}

#[test]
fn repeated_shots_keep_material_when_the_fine_pool_fills() {
    let mut trial = PlanetTrial::new(0.24);
    for i in 0..5 {
        let sign = if i % 2 == 0 { 1. } else { -1. };
        assert!(trial.fire((sign * i as f32 * 31.).to_radians(), 18. + i as f32 * 5.));
        for _ in 0..38 {
            trial.step();
        }
        let report = &trial.impact().unwrap().report;
        assert!(!report.refused);
        trial.audit().unwrap();
    }
    assert!(trial.dust_report().kept_coarse > 0);
    assert!(trial.clods().count() > 0);
}

mod quarry;
