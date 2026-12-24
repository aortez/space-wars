use super::*;
use crate::siege::{Hill, Siege, Site};

#[test]
fn equal_weight_at_the_banks_and_in_the_middle_has_different_leverage() {
    let supported = |i| {
        let mut loads = [0.; Floor::WIDTH];
        loads[i] = 12.;
        loads[Floor::WIDTH - 1 - i] = 12.;
        bend(&loads, 0.5)
    };
    let (outer, small) = supported(0);
    let (inner, large) = supported(8);
    for r in outer.into_iter().chain(inner) {
        assert!((r - 12.).abs() < 1e-5);
    }
    assert!((small[8] - 3.).abs() < 1e-5);
    assert!((large[8] - 51.).abs() < 1e-5);
    assert!((large[8] - large[9]).abs() < 1e-5);
    let mut one = [0.; Floor::WIDTH];
    one[0] = 36.;
    let (banks, m) = bend(&one, 0.5);
    assert_eq!(banks, [35., 1.]);
    assert_eq!((m[0], m[17]), (8.75, 0.25));
}

#[test]
fn one_violent_contact_cannot_count_as_sustained_pressure() {
    let mut row = [0.; Floor::WIDTH];
    row[5] = 10.;
    let mut h = VecDeque::from([row; WINDOW]);
    h[2][5] = 1.;
    h[3][12] = 500.;
    assert_eq!(sustained(&h), row);
}

fn run(game: &mut Siege, pan: u64, end: u64) {
    while game.tick() < end {
        game.step(Default::default(), Hill::input(pan, game.tick() + 1));
    }
}

#[test]
fn the_underside_lets_go_between_loads_then_the_joints_carry_the_floor() {
    let (pair, pan) = Hill::FLEXURE[2];
    let [mut control, mut game] = pair.map(|h| Siege::new(7, Site::Shock(h)));
    let cells = game.material_cells();
    run(&mut game, pan, 225);
    let f = game.flexure().unwrap();
    let r = f.latest.unwrap();
    assert_eq!((f.first, f.opened, r.remaining), (Some(154), None, 1));
    assert_eq!(r.local, Vec2::new(-2.5, 23.));
    assert!(r.loads[12] > r.loads[r.column]);
    assert!(game.shelves().next().is_none());
    run(&mut game, pan, 226);
    let f = game.flexure().unwrap();
    assert_eq!((f.opened, f.damage), (Some(226), 100));
    let r = f.latest.unwrap();
    assert_eq!((r.damage, r.remaining), (1, 0));
    assert!(r.stress.min(r.instant) > r.limit);
    run(&mut game, pan, 281);
    assert_eq!(game.below_floor(), 0.25);
    assert_eq!(game.shelves().next().unwrap().first_release, None);
    run(&mut game, pan, 360);
    run(&mut control, pan, 360);
    assert!(control.flexure().is_none());
    assert_eq!(control.below_floor(), 0.);
    assert_eq!(game.below_floor(), 39.5);
    let shelf = game.shelves().next().unwrap();
    assert_eq!(
        (shelf.formed, shelf.first_release, shelf.released_tonnes),
        (226, Some(282), 8.75)
    );
    let f = game.flexure().unwrap();
    assert_eq!((f.latest.unwrap().tick, f.damage), (226, 100));
    for trial in [control, game] {
        assert_eq!(trial.material_cells(), cells);
        assert!(trial.world.terrain_diagnostics().issues.is_empty());
        assert_eq!(trial.world.terrain_cannon_hits(), 1);
    }
}

#[test]
fn a_weak_seam_can_shed_a_clod_without_losing_the_span() {
    let ([_, layered], pan) = Hill::FLEXURE[1];
    let [mut solid, mut weak] =
        [Hill::Flexure(Floor::Solid), layered].map(|h| Siege::new(7, Site::Shock(h)));
    let cells = weak.material_cells();
    for trial in [&mut solid, &mut weak] {
        run(trial, pan, 240);
        assert_eq!(trial.flexure().unwrap().damage, 0);
    }
    let reading = |s: &Siege| s.flexure().unwrap().latest.unwrap();
    let (a, b) = (reading(&solid), reading(&weak));
    assert_eq!(a.loads, b.loads);
    assert_eq!(a.stress, b.stress);
    assert_eq!(a.limit, b.limit * 2.);
    for trial in [&mut solid, &mut weak] {
        run(trial, pan, 360);
        assert_eq!(trial.material_cells(), cells);
    }
    assert_eq!(solid.flexure().unwrap().damage, 0);
    assert_eq!(solid.below_floor(), 0.);
    assert_eq!(weak.flexure().unwrap().opened, Some(333));
    assert_eq!(weak.below_floor(), 0.25);
    assert_eq!(weak.shelves().next().unwrap().first_release, None);
}

#[test]
fn the_same_cut_is_cancelled_by_unloading_an_intervening_edit_or_no_room() {
    let ([_, hill], pan) = Hill::FLEXURE[2];
    let mut unloaded = Siege::new(7, Site::Shock(hill));
    run(&mut unloaded, pan, 225);
    let cells = unloaded.material_cells();
    let mut stale = unloaded.clone();
    let mut full = unloaded.clone();
    let id = physics::planet_entity(0);
    let field = stale.world.terrain.field(id).unwrap();
    let edit = TerrainEdit {
        brush: Brush::Circle {
            center: field.local_to_cell(Vec2::new(1., 23.5)).unwrap(),
            radius: 0,
        },
        mode: EditMode::Damage(1),
    };
    let plan = PreparedRelease::new(field, &[edit]).unwrap();
    release(&mut stale.world, id, plan, 0).unwrap();
    full.world.terrain.next_fragment = u64::MAX;
    unloaded
        .world
        .terrain
        .fracture
        .as_mut()
        .unwrap()
        .flexure
        .as_mut()
        .unwrap()
        .pending = None;
    for (game, expected) in [
        (&mut stale, (1, 0)),
        (&mut full, (0, 1)),
        (&mut unloaded, (0, 0)),
    ] {
        let before = game.world.terrain.field(id).unwrap().hash();
        super::super::commit(&mut game.world);
        super::super::commit(&mut game.world);
        let f = game.flexure().unwrap();
        assert_eq!((f.stale, f.refused), expected);
        assert_eq!((f.damage, f.opened), (99, None));
        assert_eq!(game.world.terrain.field(id).unwrap().hash(), before);
        assert_eq!(game.material_cells(), cells);
    }
    run(&mut unloaded, pan, 236);
    assert!(unloaded.flexure().unwrap().latest.is_none());
    assert_eq!(unloaded.flexure().unwrap().damage, 99);
}
