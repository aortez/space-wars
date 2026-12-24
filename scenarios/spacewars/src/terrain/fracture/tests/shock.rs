use super::*;
use crate::siege::Hill;

fn shot(hill: Hill, reply: bool, end: u64) -> Siege {
    let mut game = Siege::new(7, Site::Shock(hill));
    let cells = game.material_cells();
    advance(&mut game, reply, end);
    check(&game, cells);
    assert!(!game.impact().unwrap().refused);
    assert_eq!(game.world.terrain_diagnostics().rejected_releases, 0);
    game
}

#[test]
fn the_path_to_the_crest_matters_even_with_the_same_entry_cell() {
    let bluff = shot(Hill::Bluff, false, 80);
    let slot = shot(Hill::Slot, true, 80);
    let a = bluff.wave().unwrap();
    let b = slot.wave().unwrap();
    assert_eq!(a.entry, b.entry);
    assert_eq!(a.frames.len(), 24);
    assert!((24. * a.interval_ms - 8.485).abs() < 0.001);
    // From the centre of the marked strip toward the back slope.
    let crest = |s: &pulse::Sample| s.cell.x <= 96 - 4 && s.cell.y == 132 + 81;
    assert!(!a.frames[0].iter().any(crest));
    assert!(a.frames.iter().flatten().any(crest));
    assert!(!b.frames.iter().flatten().any(crest));
    let r = bluff.impact().unwrap();
    let control = slot.impact().unwrap();
    assert!((r.work - control.work).abs() < 2.);
    assert!(r.marked_lifts > 10 && r.max_launch > 3.);
    assert_eq!(control.marked_lifts, 0);
    assert!(bluff.marked().any(|v| v.y > 41.1));
    assert!(slot.marked().all(|v| v.y < 40.83));
    let (field, geo) = source(&slot.world.terrain, physics::planet_entity(0)).unwrap();
    assert!(corner_contact(field, geo, Vec2::new(0., 39.)).is_none());
}

#[test]
fn a_weak_bed_separates_under_the_same_pulse_and_spends_work_on_motion() {
    let solid = shot(Hill::Solid, false, 66);
    let layered = shot(Hill::Layered, true, 66);
    let r = layered.impact().unwrap();
    let control = solid.impact().unwrap();
    assert!((r.work - control.work).abs() < 0.1);
    assert_eq!(control.detached_tonnes, 0.);
    assert_eq!(control.carried, 0.);
    assert!(r.detached_tonnes > 25.);
    assert!(r.carried > 0. && r.carried <= r.kinetic);
    let wave = layered.wave().unwrap();
    assert_eq!(wave.failures.len(), 23);
    assert!(wave.failures.iter().all(|c| c.y == 132 + 74));
    assert!(wave.frames.iter().flatten().any(|s| s.signed_work < 0.));
    assert!(
        wave.frames
            .iter()
            .flatten()
            .any(|s| s.signed_work > 0. && wave.failures.contains(&s.cell))
    );
}

#[test]
fn a_tick_of_aim_changes_whether_the_bank_still_has_support() {
    let holds = shot(Hill::Bank, false, 120);
    let falls = shot(Hill::Bank, true, 120);
    assert_eq!(holds.wave().unwrap().entry, falls.wave().unwrap().entry);
    assert!(holds.impact().unwrap().detached_tonnes < 1.);
    assert!(falls.impact().unwrap().detached_tonnes > 27.);
    assert!(holds.marked().all(|v| v.y > 40.7));
    assert!(falls.marked().any(|v| v.y < 38.5));
}

#[test]
fn a_refused_shot_cannot_move_the_roof_or_lift_the_strip() {
    let mut game = Siege::new(7, Site::Shock(Hill::Bank));
    advance(&mut game, true, 64);
    let before = game.world.planet_terrain(0).unwrap().hash();
    let cells = game.material_cells();
    game.world.terrain.next_fragment = u64::MAX;
    advance(&mut game, true, 65);
    let r = game.impact().unwrap();
    assert!(r.refused && r.work > 0.);
    assert_eq!(r.fracture + r.kinetic + r.carried, 0.);
    assert_eq!(r.shaken, 0);
    assert_eq!(game.detached_tonnes(), 0.);
    assert_eq!(game.dust().packets, 16);
    assert_eq!(game.world.planet_terrain(0).unwrap().hash(), before);
    check(&game, cells);
}

#[test]
fn a_grazing_stop_on_a_convex_corner_still_loads_the_struck_face() {
    for (hill, pan) in [(Hill::Bluff, 15), (Hill::Bank, 6)] {
        let mut game = Siege::new(7, Site::Shock(hill));
        let cells = game.material_cells();
        for t in 1..=70 {
            game.step(Default::default(), Hill::input(pan, t));
        }
        check(&game, cells);
        assert!(game.impact().unwrap().fracture > 0.);
        assert!(!game.wave().unwrap().frames.is_empty());
    }
}

#[test]
fn the_new_blocks_receive_the_reported_energy_relative_to_the_rotating_planet() {
    let mut game = Siege::new(7, Site::Shock(Hill::Bank));
    let cells = game.material_cells();
    advance(&mut game, true, 64);
    let parent = game.world.terrain.planets[&0].assembly.body();
    let physics = &game.world.physics.world;
    let pose = physics.motion(parent).unwrap();
    let center = physics.center_of_mass(parent).unwrap();

    // Inspect the release before the first contacts can exchange momentum.
    commit(&mut game.world);
    let physics = &game.world.physics.world;
    let mut linear = 0.;
    let mut spin = 0.;
    for f in game.world.terrain_fragments() {
        let body = f.assembly.body();
        let motion = physics.motion(body).unwrap();
        let arm = physics.center_of_mass(body).unwrap() - center;
        let inherited = pose.linear_velocity + Vec2::new(-arm.y, arm.x) * pose.angular_velocity;
        let v = motion.linear_velocity - inherited;
        let omega = motion.angular_velocity - pose.angular_velocity;
        linear += 0.5 * physics.body_mass(body).unwrap() * v.length_squared();
        spin += 0.5 * physics.dynamic_body_inertia(body).unwrap() * omega.powi(2);
    }
    let r = game.impact().unwrap();
    assert!(linear > 0. && spin > 0.);
    assert!((linear + spin - r.carried).abs() < 0.001);
    check(&game, cells);
}

#[test]
fn the_contact_direction_changes_the_load_at_fixed_energy() {
    let mut higher = Siege::new(7, Site::Shock(Hill::Bank));
    let mut lower = higher.clone();
    advance(&mut higher, false, 64);
    advance(&mut lower, true, 64);
    let a = &higher.world.terrain.fracture.as_ref().unwrap().pending[0];
    let b = &lower.world.terrain.fracture.as_ref().unwrap().pending[0];
    let cells = higher.material_cells();
    // Keep the first point, rock, grain supports and body pose fixed.
    // Cross both real contact normals with both delivered energies.
    for work in [a.work, b.work] {
        for (normal, failed, mass) in [(a.local.normal, 19, 0.25), (b.local.normal, 23, 28.25)] {
            let mut game = higher.clone();
            let strike = &mut game.world.terrain.fracture.as_mut().unwrap().pending[0];
            strike.work = work;
            strike.local.normal = normal;
            commit(&mut game.world);
            check(&game, cells);
            let wave = game.wave().unwrap();
            let r = game.impact().unwrap();
            assert_eq!(wave.entry, CellCoord::new(96 + 7, 132 + 77));
            assert_eq!(wave.failures.len(), failed);
            assert_eq!(r.detached_tonnes, mass);
            assert!(!r.refused);
        }
    }
}
