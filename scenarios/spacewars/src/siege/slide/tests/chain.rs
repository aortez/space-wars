use super::*;

fn run(trial: ChainTrial) -> Vec<Crater> {
    let mut game = trial.start(7);
    let initial = game.material_cells();
    let mut sites = std::collections::BTreeSet::new();
    for tick in 1..=ChainTrial::TICKS {
        trial.step(&mut game);
        assert_eq!(game.material_cells(), initial);
        let craters = &game.runout().unwrap().reaction.as_ref().unwrap().craters;
        for c in craters.iter().rev().take_while(|c| c.tick == tick) {
            let impact = if let Some(parent) = c.parent {
                assert!(craters[parent].tick < tick);
                assert_eq!(craters[parent].generation + 1, c.generation);
                let h = game.landings().unwrap().last.as_ref().unwrap();
                assert_eq!(h.tick, tick);
                assert_eq!(h.contact.mass, c.incoming);
                assert_eq!(h.contact.loss * 0.5, c.work);
                &h.impact
            } else {
                assert_eq!(c.generation, 0);
                game.impact().unwrap()
            };
            assert_eq!(impact.work, c.work);
            assert!(impact.fracture + impact.kinetic <= c.work + 0.001);
            assert_eq!(impact.coarse + impact.pulverized, c.cells.len());
            for p in &c.cells {
                assert!(sites.insert((p.x.to_bits(), p.y.to_bits())));
            }
        }
    }
    let d = game.world.terrain_diagnostics();
    assert!(d.issues.is_empty());
    assert_eq!(d.rejected_releases, 0);
    assert_eq!(game.tunnel_cutter().unwrap().gun.cuts, 0);
    assert_eq!(game.world.terrain_cannon_hits(), u64::from(trial.fire));
    game.runout()
        .unwrap()
        .reaction
        .as_ref()
        .unwrap()
        .craters
        .clone()
}

#[test]
fn follow_the_road_impact_back_through_both_ledges_to_one_shell() {
    let marks = run(ChainTrial::RUNS[0][1]);
    assert_eq!(marks.iter().map(|m| m.cells.len()).sum::<usize>(), 46);
    let mut link = marks.iter().find(|m| m.generation == 3).unwrap();
    assert_eq!(link.point.y, 34.25);
    for (tick, mass, cells) in [(313, 3., 2), (280, 7.75, 3), (246, 18., 2)] {
        assert_eq!(link.tick, tick);
        assert!((link.incoming - mass).abs() < 0.001);
        assert_eq!(link.cells.len(), cells);
        link = &marks[link.parent.unwrap()];
    }
    assert_eq!((link.tick, link.parent, link.cells.len()), (85, None, 25));
    // The same piece hits again after its child reaches the road.
    assert_eq!(marks.last().unwrap().generation, 2);
}

#[test]
fn a_small_piece_can_land_without_opening_the_road() {
    let [hold, lower, higher] = ChainTrial::RUNS[1];
    assert!(run(hold).is_empty());
    let a = run(lower);
    let b = run(higher);
    assert_eq!(a.len(), 3);
    assert_eq!((a[2].tick, a[2].generation), (297, 2));
    assert_eq!(b.len(), 2);
    assert!(b[1].detached > 0. && b[1].detached < a[1].detached);
}

#[test]
fn splits_keep_the_origin_and_unmarked_landings_do_not_join_the_chain() {
    let mut report = Runout {
        reaction: Some(Reaction::default()),
        ..Default::default()
    };
    let mark = Crater {
        tick: 1,
        point: Vec2::ZERO,
        work: 10.,
        parent: None,
        generation: 0,
        incoming: 0.,
        detached: 3.,
        cells: vec![Vec2::Y],
    };
    report
        .reaction
        .as_mut()
        .unwrap()
        .record(mark.clone(), None, [1].into_iter());
    report.inherit(1, true, [2].into_iter());
    report.inherit(2, false, [3].into_iter());
    let r = report.reaction.as_mut().unwrap();
    for id in [2, 4, 3, 1] {
        r.record(
            Crater {
                tick: 2,
                ..mark.clone()
            },
            Some(id),
            std::iter::empty(),
        );
    }
    assert_eq!(r.craters.len(), 3);
    assert!(r.craters[1..].iter().all(|h| h.parent == Some(0)));
}
