use super::*;

#[test]
fn a_bore_moves_the_bearing_before_the_last_pulse_decides_the_outcome() {
    for deeper in [false, true] {
        let mut game = Siege::new(7, Site::Gallery);
        let initial = game.material_cells();
        assert_eq!(game.world.terrain_fragments().count(), 0);
        advance(&mut game, deeper, 59);
        assert!(game.shelf().is_none());
        advance(&mut game, deeper, 60);
        let lip = game.shelf().unwrap();
        assert_eq!(lip.formed, 60);
        assert_eq!(lip.length, 1.);
        assert_eq!(lip.discovered_tonnes, 0.5);
        let first = game.world.terrain_fragments().next().unwrap().id;
        advance(&mut game, deeper, 100);
        let r = game.shelf().unwrap();
        assert_eq!(r.extensions, 1);
        assert_eq!(r.length, 2.);
        assert_eq!(r.formed, 60);
        assert_eq!(r.joints.len(), 2);
        assert_eq!(game.shelves().count(), 1);
        assert!(game.world.terrain_fragment_motion(first).is_some());
        assert_eq!(game.detached_tonnes(), 0.);
        advance(&mut game, deeper, 111);
        assert_eq!(game.shelf().unwrap().first_break, None);
        advance(&mut game, deeper, 420);
        let r = game.shelf().unwrap();
        assert_eq!(game.lasers().unwrap()[1].cuts, 5);
        assert_eq!(r.discovered_tonnes, 1.);
        assert_eq!(r.first_break.is_some(), deeper);
        if deeper {
            assert!(r.first_break.unwrap() > 110);
            assert_eq!(r.released_tonnes, 1.);
        } else {
            assert!(r.joints[0].integrity > 0.);
            assert_eq!(game.detached_tonnes(), 0.);
        }
        check(&game, initial);
    }
}

#[test]
fn weight_of_the_pier_still_attached_to_the_tip_matters() {
    for low in [false, true] {
        let mut game = Siege::new(7, Site::Lintel);
        let initial = game.material_cells();
        advance(&mut game, low, 49);
        assert!(game.shelf().is_none());
        assert_eq!(game.world.terrain_fragments().count(), 0);
        advance(&mut game, low, 50);
        let r = game.shelf().unwrap();
        assert_eq!(r.length, 8.);
        assert_eq!(r.discovered_tonnes, if low { 17. } else { 16.25 });
        assert_eq!(game.detached_tonnes(), 0.);
        advance(&mut game, low, 420);
        let r = game.shelf().unwrap();
        assert_eq!(r.first_break.is_some(), low);
        assert_eq!(game.lasers().unwrap()[1].cuts, 1);
        assert_eq!(r.released_tonnes, if low { 17. } else { 0. });
        check(&game, initial);
    }
}

#[test]
fn a_single_impact_can_form_opposed_ledges_that_fail_independently() {
    for offset in [false, true] {
        let mut game = Siege::new(7, Site::Vault);
        let initial = game.material_cells();
        advance(&mut game, offset, 32);
        assert!(game.shelf().is_none());
        advance(&mut game, offset, 36);
        let shelves = game.shelves().collect::<Vec<_>>();
        assert_eq!(shelves.len(), 2);
        assert_eq!(shelves[0].axis, Vec2::X);
        assert_eq!(shelves[1].axis, -Vec2::X);
        assert_eq!(
            shelves.iter().map(|r| r.discovered_tonnes).sum::<f32>(),
            18.
        );
        assert_eq!(shelves[0].length + shelves[1].length, 13.);
        assert_eq!(game.world.terrain_cannon_hits(), 1);
        advance(&mut game, offset, 420);
        let shelves = game.shelves().collect::<Vec<_>>();
        assert_eq!(shelves.len(), 2);
        assert!(shelves[0].first_break.is_none());
        assert_eq!(shelves[1].first_break.is_some(), offset);
        assert_eq!(shelves[1].released_tonnes, if offset { 12. } else { 0. });
        check(&game, initial);
    }
}

fn open(game: &mut Siege, holes: impl Iterator<Item = (i32, i32, u8)>) {
    let ground = &game.world.terrain.planets[&0];
    let origin = ground.field.local_to_cell(Vec2::ZERO).unwrap();
    let id = ground.assembly.body().entity;
    let edits = holes
        .map(|(x, y, n)| TerrainEdit {
            brush: Brush::Circle {
                center: CellCoord::new(origin.x + x, origin.y + y),
                radius: 0,
            },
            mode: EditMode::Damage(n),
        })
        .collect::<Vec<_>>();
    let plan = PreparedRelease::new(&ground.field, &edits).unwrap();
    release(&mut game.world, id, plan, 0).unwrap();
    shelf::refresh(&mut game.world);
}

#[test]
fn a_sideways_cut_in_the_round_planet_obeys_radial_gravity() {
    for side in [-1, 1] {
        for along in [-1, 1] {
            let mut game = Siege::new(7, Site::Gallery);
            let initial = game.material_cells();
            // Open a slot in the original curved surface, far from the
            // demo. Corner contact at the end of a slot is not support.
            open(&mut game, (0..=19).map(|y| (78 * side, y * along, 100)));
            let r = game.shelf().unwrap();
            assert_eq!(r.up, Vec2::X * side as f32);
            assert_eq!(r.axis, Vec2::Y * along as f32);
            assert!(r.length >= 7.);
            assert!(r.joints.iter().all(|j| j.face == 1.));
            check(&game, initial);
            for _ in 0..10 {
                game.step(Default::default(), Default::default());
            }
            check(&game, initial);
        }
    }
}

#[test]
fn relocating_an_already_damaged_bearing_preserves_its_stiffness() {
    let mut game = Siege::new(7, Site::Gallery);
    let initial = game.material_cells();
    // A partial cut by itself must not create a free face.
    open(&mut game, std::iter::once((-2, 76, 35)));
    assert!(game.shelf().is_none());
    open(&mut game, (-1..=0).map(|x| (x, 75, 100)));
    let old = game.shelf().unwrap().joints[0].clone();
    assert!(old.integrity > 0. && old.integrity < 0.5);
    open(&mut game, (-3..=-2).map(|x| (x, 75, 100)));
    let r = game.shelf().unwrap();
    assert_eq!(r.extensions, 1);
    assert_eq!(r.joints[1].integrity, old.integrity);
    assert_eq!(r.joints[1].work_kj, old.work_kj);
    for _ in 0..10 {
        game.step(Default::default(), Default::default());
    }
    assert!(game.shelf().unwrap().joints[1].integrity <= old.integrity);
    assert_eq!(game.shelves().count(), 1);
    check(&game, initial);
}

#[test]
fn two_cuts_can_destroy_the_old_lip_and_expose_a_new_one_in_one_update() {
    let mut game = Siege::new(7, Site::Gallery);
    let initial = game.material_cells();
    open(&mut game, (-1..=0).map(|x| (x, 75, 100)));
    let id = game.world.terrain_fragments().next().unwrap().id;
    let all = TerrainEdit {
        brush: Brush::Circle {
            center: CellCoord::new(0, 0),
            radius: 2,
        },
        mode: EditMode::Damage(100),
    };
    let plan = PreparedRelease::new(game.world.terrain.field(id).unwrap(), &[all]).unwrap();
    release(&mut game.world, id, plan, 0).unwrap();
    assert!(game.world.terrain_fragment_motion(id).is_none());
    open(&mut game, (-3..=-2).map(|x| (x, 75, 100)));
    let ledges: Vec<_> = game.shelves().collect();
    assert_eq!(ledges.len(), 2);
    assert!(ledges[0].first_break.is_some());
    assert_eq!(ledges[1].length, 1.);
    assert_eq!(ledges[1].extensions, 0);
    assert!(ledges[1].first_break.is_none());
    check(&game, initial);
}

#[test]
fn angled_rounds_can_open_the_vault_from_below() {
    // Two angles used to resolve just beyond the underside after the
    // planet moved between the hit and the end of the solver step.
    for pan in [0, 10, 14, 26, 30] {
        let mut game = Siege::new(7, Site::Vault);
        let initial = game.material_cells();
        for tick in 1..=40 {
            let (ship, mut tank) = Site::Vault.opening(true, tick);
            tank.aim = if tick <= pan { 1. } else { 0. };
            game.step(ship, tank);
        }
        check(&game, initial);
        assert_eq!(game.world.terrain_cannon_hits(), 1);
        assert!(game.impact().unwrap().fracture > 0., "pan {pan}");
        assert_eq!(game.shelves().count(), 2, "pan {pan}");
    }
}
