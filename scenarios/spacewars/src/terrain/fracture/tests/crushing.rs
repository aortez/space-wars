use super::*;
use crate::siege::{Floor, Hill};

fn run(g: &mut Siege, pan: u64, through: u64) {
    while g.tick() < through {
        g.step(Default::default(), Hill::input(pan, g.tick() + 1));
    }
}

#[test]
fn a_column_survives_the_fall_then_pulverizes_one_bearing_cell() {
    let (pair, pan) = Hill::CREEP[0];
    let [mut control, mut live] = pair.map(|h| Siege::new(7, Site::Shock(h)));
    let cells = live.material_cells();
    assert!(control.creep().is_none());
    run(&mut control, pan, 268);
    run(&mut live, pan, 268);
    let c = live.creep().unwrap();
    assert_eq!(c.damage, 0);
    let b = c.latest[0];
    assert_eq!((b.mass, b.remaining), (1.5, 100));
    assert!(b.load > b.limit);
    let durability = |s: &Siege| {
        s.world
            .terrain
            .field(b.id)
            .unwrap()
            .cell(b.cell)
            .unwrap()
            .durability
    };
    assert_eq!(durability(&control), 100);
    run(&mut live, pan, 290);
    assert!((1..100).contains(&durability(&live)));
    assert_eq!(live.creep().unwrap().opened, 0);
    run(&mut live, pan, 319);
    assert_eq!(durability(&live), 2);
    let before = live.dust().packets;
    run(&mut live, pan, 320);
    let at = live.creep().unwrap().latest[0];
    assert_eq!((at.id, at.cell, at.remaining), (b.id, b.cell, 0));
    assert!(at.seconds > 0.95 && at.lower >= at.load && at.upper >= at.load);
    assert_eq!(live.dust().packets, before + PER_CELL);
    for game in [&mut control, &mut live] {
        run(game, pan, 360);
        check(game, cells);
        assert_eq!(game.collisions().unwrap().count, 0);
    }
    assert_eq!(durability(&control), 100);
    assert_eq!(live.creep().unwrap().opened, 1);
    assert_eq!(live.dust().packets, control.dust().packets + PER_CELL);
    assert_eq!(control.detached_tonnes() - live.detached_tonnes(), 0.25);
}

#[test]
fn unloading_or_changing_the_support_cancels_the_pending_cut() {
    let ([_, hill], pan) = Hill::CREEP[0];
    let mut live = Siege::new(7, Site::Shock(hill));
    let cells = live.material_cells();
    run(&mut live, pan, 319);
    let b = live.creep().unwrap().latest[0];
    let hash = |s: &Siege| s.world.terrain.field(b.id).unwrap().hash();
    let mut stale = live.clone();
    let mut full = live.clone();
    let edit = TerrainEdit {
        brush: Brush::Circle {
            center: b.cell,
            radius: 0,
        },
        mode: EditMode::Damage(1),
    };
    let plan = PreparedRelease::new(stale.world.terrain.field(b.id).unwrap(), &[edit]).unwrap();
    release(&mut stale.world, b.id, plan, 0).unwrap();
    full.world.terrain.next_fragment = u64::MAX - 1;
    for (game, expected) in [(&mut stale, (1, 0)), (&mut full, (0, 1))] {
        let before = (hash(game), game.dust().packets);
        commit(&mut game.world);
        commit(&mut game.world);
        let c = game.creep().unwrap();
        assert_eq!((c.stale, c.refused), expected);
        assert_eq!(c.opened, 0);
        assert_eq!((hash(game), game.dust().packets), before);
        check(game, cells);
    }
    // Replace the pending sample with an empty contact set. The next
    // solve sees the same compressed rock, but must establish dwell again.
    let p = live.world.terrain.planets[&0].assembly.body();
    let trial = live.world.terrain.fracture.as_mut().unwrap();
    trial.creep.as_mut().unwrap().sample(
        &live.world.physics.world,
        p,
        std::iter::empty(),
        1. / 60.,
    );
    let before = hash(&live);
    run(&mut live, pan, 325);
    assert_eq!(hash(&live), before);
    assert_eq!(live.creep().unwrap().opened, 0);
    check(&live, cells);
}

#[test]
fn a_long_light_load_does_not_eat_rock() {
    let mut game = Siege::new(7, Site::Shock(Hill::Creep(Floor::Layered)));
    let cells = game.material_cells();
    run(&mut game, 12, 360);
    let c = game.creep().unwrap();
    assert!(c.latest.iter().any(|b| b.seconds > 2. && b.load < b.limit));
    assert_eq!((c.damage, c.opened), (0, 0));
    check(&game, cells);
}
