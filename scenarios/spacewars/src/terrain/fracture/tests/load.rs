use super::*;

#[test]
fn intact_and_arrested_rock_survive_a_full_planet_rotation() {
    for notch in [false, true] {
        let mut game = Siege::new(7, Site::Shelf);
        let initial = game.material_cells();
        assert_eq!(game.detached_tonnes(), 0.);
        assert_eq!(game.world.terrain_fragments().count(), 4);
        // At 0.08 rad/s the planet turns through 2π in about 4713 steps.
        for tick in 1..=4800 {
            let (ship, mut tank) = game.site.opening(false, tick);
            tank.fire &= notch;
            game.step(ship, tank);
            if tick % 600 == 0 {
                let shelf = game.shelf().unwrap();
                assert_eq!(shelf.first_break, None);
                assert_eq!(shelf.first_crack.is_some(), notch);
                assert!((0.05..0.16).contains(&shelf.sag));
                let root = &shelf.joints[0];
                assert!(root.load < 1.);
                if notch {
                    assert!((0.58..0.61).contains(&root.integrity));
                } else {
                    assert_eq!(root.integrity, 1.);
                    assert_eq!(root.work_kj, 0.);
                }
                assert_eq!(game.detached_tonnes(), 0.);
                check(&game, initial);
            }
        }
    }
}

#[test]
fn the_crack_runs_after_the_cutter_stops_without_drilling_through() {
    let mut game = Siege::new(7, Site::Shelf);
    let initial = game.material_cells();
    advance(&mut game, true, 13);
    let notch = game.shelf().unwrap().joints[0].clone();
    assert!((0.83..0.84).contains(&notch.face));
    advance(&mut game, true, 60);
    let root = &game.shelf().unwrap().joints[0];
    assert_eq!(root.face, notch.face);
    assert!(root.work_kj > notch.work_kj && root.integrity < notch.integrity);
    assert_eq!(game.detached_tonnes(), 0.);
    advance(&mut game, true, 80);
    let r = game.shelf().unwrap();
    assert!(r.first_break.unwrap() > 60);
    assert_eq!(r.joints[0].broken, r.first_break);
    assert!(r.sag > 0.17);
    assert_eq!(r.released_tonnes, 15.75);
    assert_eq!(game.detached_tonnes(), r.released_tonnes);
    assert_eq!(game.lasers().unwrap()[1].cuts, 0);
    let sag = r.sag;
    advance(&mut game, true, 420);
    assert_eq!(game.shelf().unwrap().sag, sag);
    assert!(game.world.terrain_diagnostics().loose_cells > 0);
    check(&game, initial);
}

#[test]
fn the_braking_point_changes_whether_the_shelf_can_carry_the_tank() {
    for farther in [false, true] {
        let mut game = Siege::new(7, Site::Crossing);
        let initial = game.material_cells();
        advance(&mut game, farther, 90);
        let r = game.shelf().unwrap();
        assert!(r.first_crack.unwrap() > 52);
        assert!(r.first_break.is_none());
        assert_eq!(r.joints[0].face, 1.);
        advance(&mut game, farther, 420);
        let r = game.shelf().unwrap();
        assert_eq!(r.first_break.is_some(), farther);
        let tank = game.world.tank_snapshot(game.tank).unwrap();
        assert_eq!(game.local(tank.assembly.chassis.position).y < 40., farther);
        assert_eq!(game.world.terrain_cannon_hits(), 0);
        assert_eq!(game.lasers().unwrap()[1].charge_kj, Laser::CAPACITY_KJ);
        check(&game, initial);
    }
}

#[test]
fn a_physical_pier_can_hold_the_roof_after_the_same_shell() {
    for site in [Site::WidePier, Site::NarrowPier] {
        let mut game = Siege::new(7, site);
        let initial = game.material_cells();
        advance(&mut game, false, 420);
        let r = game.shelf().unwrap();
        assert_eq!(game.world.terrain_cannon_hits(), 1);
        assert!(game.dust().produced_cells > 0);
        assert_eq!(r.joints[0].face, 1.);
        if site == Site::WidePier {
            assert_eq!(r.first_crack, None);
            assert_eq!(r.first_break, None);
        } else {
            assert!(r.first_crack.unwrap() < r.first_break.unwrap());
            assert_eq!(r.released_tonnes, 27.75);
            assert!(r.joints.iter().filter(|j| j.broken.is_some()).count() >= 2);
        }
        check(&game, initial);
    }
}

#[test]
fn erasing_an_inner_face_disconnects_just_the_outer_panels_before_the_solve() {
    let mut game = Siege::new(7, Site::Shelf);
    let initial = game.material_cells();
    let id = game.world.terrain_fragments().nth(2).unwrap().id;
    let edits: Vec<_> = (0..4)
        .map(|y| TerrainEdit {
            brush: Brush::Circle {
                center: CellCoord::new(0, y),
                radius: 0,
            },
            mode: EditMode::Damage(100),
        })
        .collect();
    let plan = PreparedRelease::new(game.world.terrain.field(id).unwrap(), &edits).unwrap();
    release(&mut game.world, id, plan, 0).unwrap();
    terrain::commit(&mut game.world);
    let r = game.shelf().unwrap();
    assert_eq!(r.joints[2].face, 0.);
    assert_eq!(r.joints[2].broken, Some(1));
    assert!(r.joints[0].broken.is_none());
    assert_eq!(r.first_crack, None);
    assert_eq!(game.detached_tonnes(), 6.75);
    check(&game, initial);
}
