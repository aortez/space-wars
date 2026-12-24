use super::*;
use crate::siege::{Hill, Siege, Site};

fn profile(floor: Floor) -> Profile {
    let g = Siege::new(7, Site::Shock(Hill::Keystone(floor)));
    let f = &g.world.terrain.planets[&0].field;
    let zero = f.local_to_cell(Vec2::ZERO).unwrap();
    let low = floor.bottom() - Floor::CHAMBER;
    Profile::trace(
        f,
        CellCoord::new(zero.x + Floor::LEFT, zero.y + low),
        (Floor::TOP - low) as usize,
    )
}

#[test]
fn removing_an_abutment_or_pier_removes_its_reaction() {
    let loads = [10.; Floor::WIDTH];
    let solve = |floor| {
        let frame = Frame::new(profile(floor), 0.5).unwrap();
        let (_, banks) = frame.solve(&loads, &[]);
        let total = banks[0] + banks[1] + banks[2];
        assert!(total.x.abs() < 0.001 && (total.y - 180.).abs() < 0.001);
        banks
    };
    let [l, r, b] = solve(Floor::Vault);
    assert!((l.y - 90.).abs() < 0.001 && (r.y - 90.).abs() < 0.001);
    assert!(l.x > 1. && r.x < -1.);
    assert_eq!(b, Vec2::ZERO);
    let pier = solve(Floor::Pier);
    assert!(pier[2].y > 40.);
    let cut = solve(Floor::Undercut);
    assert_eq!(cut[0], Vec2::ZERO);
    assert!(cut[2].y > pier[2].y);
    assert_eq!(solve(Floor::Severed)[2], Vec2::ZERO);
}

#[test]
fn no_artificial_support_for_a_floating_roof() {
    let mut p = profile(Floor::Thin);
    p.links.retain(|l| matches!(l.b, End::Node(_)));
    assert!(Frame::new(p, 0.5).is_none());
}

#[test]
fn irregular_rows_match_scalar_elimination_including_fill() {
    // The long link spans two shorter rows. Eliminating 0 creates an
    // indirect coupling between 1 and 3, absent from the input.
    let links = [(0, 1), (1, 2), (0, 3), (2, 4)].map(|(a, b)| Link {
        a,
        b: End::Node(b),
        axis: Vec2::X,
    });
    let mut band = Band::new(5, links.into_iter());
    let mut dense = [[0.0_f64; 15]; 15];
    for (i, row) in dense.iter_mut().enumerate() {
        for (j, v) in row[..=i].iter_mut().enumerate() {
            if i == j {
                *v = 20. + i as f64;
            } else if i / 3 == j / 3
                || links
                    .iter()
                    .any(|l| l.a == j / 3 && l.b == End::Node(i / 3))
            {
                *v = (3 * i + j + 1) as f64 / 40.;
            } else {
                continue;
            }
            band.add(i, j, *v);
        }
    }
    assert!(band.factor(None));
    // Independent dense solve in scalar index order.
    for i in 0..15 {
        for j in 0..=i {
            let mut v = dense[i][j];
            for (&x, &y) in dense[i][..j].iter().zip(&dense[j]) {
                v -= x * y;
            }
            dense[i][j] = if i == j { v.sqrt() } else { v / dense[j][j] };
        }
    }
    assert_ne!(dense[9][3], 0.);
    for loaded in 0..15 {
        let mut f = [0.; 15];
        f[loaded] = 1.;
        let mut actual = f;
        band.solve(&mut actual);
        for i in 0..15 {
            for j in 0..i {
                f[i] -= dense[i][j] * f[j];
            }
            f[i] /= dense[i][i];
        }
        for i in (0..15).rev() {
            for j in i + 1..15 {
                f[i] -= dense[j][i] * f[j];
            }
            f[i] /= dense[i][i];
        }
        assert_eq!(actual.map(f64::to_bits), f.map(f64::to_bits));
    }
}

#[test]
fn a_detached_foot_is_not_a_second_support() {
    let mut p = profile(Floor::Quarry);
    assert!(p.braced());
    p.links.retain(|l| l.b != End::Bank(0));
    assert!(p.braced());
    let mut gap = profile(Floor::Severed);
    assert!(gap.braced());
    gap.links.retain(|l| l.b != End::Bank(0));
    assert!(!gap.braced());
}

#[test]
fn a_notch_needs_to_cut_through_the_lower_course_to_isolate_a_panel() {
    let mut p = profile(Floor::Divide);
    let top = p.cells[p.roof[4].unwrap()];
    // Cut the connection to column 5 first along the top, then underneath.
    let across = |link: &Link| p.cells[link.a].x == top.x && link.axis == Vec2::X;
    p.links.retain(|l| !across(l) || p.cells[l.a].y < top.y);
    assert_eq!(p.sections().len(), 1);
    p.links.retain(|l| !across(l));
    let mut sections = p.sections();
    assert_eq!(sections.len(), 2);
    let right = Frame::new(sections.pop().unwrap(), 0.5).unwrap();
    let mut loads = [0.; Floor::WIDTH];
    loads[4] = 200.;
    let (stress, reactions) = right.solve(&loads, &[]);
    assert_eq!(reactions, [Vec2::ZERO; 3]);
    assert!(stress.iter().all(|&s| s == Vec2::ZERO));
    // No anchorage is left on the short side. It cannot contribute a
    // reaction and must not make the other panel's matrix singular.
    p.links.retain(|l| l.b != End::Bank(0));
    assert_eq!(p.sections(), vec![right.profile]);
}

#[test]
fn rigid_rotation_does_not_load_a_face() {
    for axis in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
        let link = Link {
            a: 0,
            b: End::Node(1),
            axis,
        };
        let x = f64::from(axis.x);
        let y = f64::from(axis.y);
        let pose = [2., 3., 0.25, 2. - y / 8., 3. + x / 8., 0.25];
        for mode in link.modes(0.5) {
            let strain: f64 = mode.iter().zip(pose).map(|(v, d)| v * d).sum();
            assert_eq!(strain, 0.);
        }
    }
}

fn run(g: &mut Siege, pan: u64, to: u64) {
    while g.tick() < to {
        g.step(Default::default(), Hill::input(pan, g.tick() + 1));
    }
}

#[test]
fn one_missing_course_crushes_the_neck_but_the_two_banks_hold() {
    let (pair, pan) = Hill::KEYSTONE[1];
    let [mut wide, mut narrow] = pair.map(|h| Siege::new(7, Site::Shock(h)));
    let count = narrow.material_cells();
    assert_eq!(wide.material_cells(), count + 1);
    run(&mut narrow, pan, 229);
    let f = narrow.flexure().unwrap();
    let map = f.stress_map().unwrap();
    assert_eq!(map.cells[map.peak].local, Vec2::new(-2., 22.));
    assert!(map.cells[map.peak].stress < 0.);
    let before = narrow.dust().packets;
    let mut denied = narrow.clone();
    denied.world.terrain.next_fragment = u64::MAX;
    let hash = denied.world.terrain.planets[&0].field.hash();
    super::super::super::commit(&mut denied.world);
    assert_eq!(denied.flexure().unwrap().refused, 1);
    assert_eq!(denied.world.terrain.planets[&0].field.hash(), hash);
    assert_eq!(denied.dust().packets, before);
    assert_eq!(denied.material_cells(), count);
    run(&mut narrow, pan, 230);
    assert_eq!(narrow.flexure().unwrap().opened, Some(230));
    assert_eq!(narrow.dust().packets, before + PER_CELL);
    run(&mut narrow, pan, 480);
    run(&mut wide, pan, 480);
    assert_eq!(wide.flexure().unwrap().damage, 0);
    assert_eq!(narrow.material_cells(), count);
    let span = narrow.shelves().find(|s| s.formed == 230).unwrap();
    assert!(span.bridge && span.first_release.is_none());
}

#[test]
fn a_cut_at_the_wall_moves_weight_to_the_pier_then_drops_the_roof() {
    let (pair, pan) = Hill::KEYSTONE[2];
    let [mut intact, mut cut] = pair.map(|h| Siege::new(7, Site::Shock(h)));
    let cells = cut.material_cells();
    assert_eq!(intact.material_cells(), cells + 4);
    run(&mut intact, pan, 211);
    run(&mut cut, pan, 211);
    let bearing = |g: &Siege| g.flexure().unwrap().stress_map().unwrap().reactions;
    assert_eq!(bearing(&cut)[0], Vec2::ZERO);
    assert!(bearing(&intact)[0].y > 0.);
    assert!(bearing(&cut)[2].y > 1.8 * bearing(&intact)[2].y);
    run(&mut cut, pan, 212);
    assert_eq!(cut.flexure().unwrap().opened, Some(212));
    let span = cut.shelves().find(|s| s.formed == 212).unwrap();
    assert!(!span.bridge && span.first_release.is_none());
    run(&mut cut, pan, 480);
    run(&mut intact, pan, 480);
    let span = cut.shelves().find(|s| s.formed == 212).unwrap();
    assert_eq!(
        (span.first_release, span.released_tonnes),
        (Some(228), 8.75)
    );
    assert_eq!(intact.flexure().unwrap().opened, Some(285));
    assert_eq!((intact.below_floor(), cut.below_floor()), (0., 10.25));
    assert_eq!(cut.material_cells(), cells);
    assert_eq!(intact.material_cells(), cells + 4);
}
