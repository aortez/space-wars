use super::*;

fn prepared(site: Site) -> Siege {
    let game = Siege::new(7, site);
    let r = game.shelf().unwrap();
    assert!(r.bridge);
    assert_eq!(game.shelves().count(), 1);
    assert_eq!(r.length, 16.);
    assert_eq!(r.joints.len(), 9);
    assert_eq!(game.world.terrain_fragments().count(), 8);
    assert_eq!(r.discovered_tonnes, 24.);
    assert_eq!(game.detached_tonnes(), 0.);
    assert!(r.first_crack.is_none() && r.first_break.is_none());
    assert!(r.joints.iter().all(|j| j.height == 1.5 && j.face == 1.));
    game
}

#[test]
fn the_arch_pushes_against_both_banks_and_survives_the_same_shell() {
    let mut flat = prepared(Site::Deck);
    let mut arch = prepared(Site::Arch);
    let cells = flat.material_cells();
    assert_eq!(arch.material_cells(), cells);
    for game in [&mut flat, &mut arch] {
        advance(game, false, 1);
        let r = game.shelf().unwrap();
        for impulse in r.bank_impulses() {
            assert!(impulse.y > 0.);
            assert_eq!(impulse.x > 0., game.site == Site::Arch);
        }
    }
    assert!(flat.shelf().unwrap().sag > arch.shelf().unwrap().sag * 5.);
    for game in [&mut flat, &mut arch] {
        advance(game, false, 10);
        assert_eq!(game.world.terrain_cannon_hits(), 1);
        let left = &game.shelf().unwrap().joints[0];
        assert!((left.face - 1. / 3.).abs() < 0.001);
        assert!((left.integrity - 1. / 27.).abs() < 0.001);
        advance(game, false, 420);
        check(game, cells);
    }
    let r = flat.shelf().unwrap();
    assert!(r.first_crack.unwrap() < r.first_break.unwrap());
    assert!(r.first_break.unwrap() < r.first_release.unwrap());
    assert_eq!(r.released_tonnes, 24.);
    let r = arch.shelf().unwrap();
    assert!(r.first_break.is_none());
    assert!(r.max_sag < 0.02);
    assert_eq!(r.released_tonnes, 0.);
}

#[test]
fn either_bank_can_hold_after_a_break_and_each_section_is_freed_only_once() {
    for further in [false, true] {
        let mut game = prepared(Site::Causeway);
        let cells = game.material_cells();
        advance(&mut game, further, 130);
        let r = game.shelf().unwrap();
        assert!(r.joints[0].broken.is_some());
        assert!(r.joints[1..].iter().all(|j| j.broken.is_none()));
        assert_eq!(r.bank_impulses()[0], Vec2::ZERO);
        assert!(r.bank_impulses()[1].y > 0.);
        assert_eq!(game.detached_tonnes(), 0.);
        assert!(r.first_release.is_none());
        advance(&mut game, further, 420);
        let r = game.shelf().unwrap();
        assert_eq!(r.first_release.is_some(), further);
        assert_eq!(r.released_tonnes, if further { 24. } else { 0. });
        assert_eq!(game.world.terrain_cannon_hits(), 0);
        let y = game
            .local(
                game.world
                    .tank_snapshot(game.tank)
                    .unwrap()
                    .assembly
                    .chassis
                    .position,
            )
            .y;
        assert_eq!(y < 40., further);
        check(&game, cells);
    }
}

#[test]
fn splitting_the_crown_leaves_two_attached_arms_until_the_right_bank_fails() {
    for center in [false, true] {
        let mut game = prepared(Site::Crown);
        let cells = game.material_cells();
        advance(&mut game, center, 78);
        let r = game.shelf().unwrap();
        assert_eq!(game.lasers().unwrap()[1].cuts, 3);
        assert_eq!(r.joints[4].broken.is_some(), center);
        assert_eq!(game.detached_tonnes(), 0.);
        assert!(r.first_release.is_none());
        if center {
            assert!(r.joints[0].broken.is_none() && r.joints[8].broken.is_none());
            advance(&mut game, true, 102);
            let r = game.shelf().unwrap();
            assert_eq!(r.bank_impulses()[1], Vec2::ZERO);
            assert!(r.bank_impulses()[0].y > 0.);
            assert_eq!(game.detached_tonnes(), 12.);
            assert_eq!(r.first_release, Some(102));
        }
        advance(&mut game, center, 420);
        let r = game.shelf().unwrap();
        assert_eq!(r.released_tonnes, if center { 12. } else { 0. });
        assert!(r.joints[0].broken.is_none());
        check(&game, cells);
    }
}

#[test]
fn a_moving_load_can_free_two_sections_before_the_rest_come_down() {
    let mut game = prepared(Site::Causeway);
    let cells = game.material_cells();
    let (ship, tank) = game.site.opening(true, 1);
    for tick in 1..=190 {
        game.step(ship, tank);
        let r = game.shelf().unwrap();
        match tick {
            134 => {
                assert!(r.first_break.is_some());
                assert_eq!(r.first_release, None);
                assert_eq!(game.detached_tonnes(), 0.);
            }
            146 => {
                assert_eq!(r.released_tonnes, 6.);
                assert_eq!(game.detached_tonnes(), 6.);
            }
            149 => {
                assert_eq!(r.released_tonnes, 24.);
                assert_eq!(game.detached_tonnes(), 24.);
            }
            _ => {}
        }
    }
    advance(&mut game, false, 420);
    assert_eq!(game.shelf().unwrap().released_tonnes, 24.);
    check(&game, cells);
}
