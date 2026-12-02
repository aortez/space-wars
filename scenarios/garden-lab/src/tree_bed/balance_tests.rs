//! The trees' balance as their brains see it. At rest no tree is a body, and
//! no brain sees a balance. Standing, each point of a tree sees what the bed
//! measured of its body just before the decision, the same loads the bed's
//! inspection shows, and a decision leaves the bodies as they were. The grown
//! conifer stands straight on all its roots with its weight over its foot. A
//! gale leans it and its weight toward the grass and loads its roots and
//! wood. Cut side roots leave fewer anchors to carry more, and in the gale
//! they carry past their safe load, spend their capacity and let go one after
//! another as it leans further. Snow on one side draws its weight that way,
//! as far as it has built up. A trench's bared roots count as lost. With its
//! clock running, the conifer grows cut roots back within a few decisions.
//! Cut while a gale blows, it goes over at 1x before it can, and at 4x as the
//! roots it grows back let go; at 8x they take hold and it stands. Faster,
//! the bodies move faster too, and the trees decide as they do at 8x. A young
//! tree whose anchors the gale strains, and none of its hinges, spreads its
//! canopy no further. Roots whose anchors a gale strains grow more beside
//! them, and the conifer's anchors end the gale under half their safe load.
//! A trench leaves it short of water, and its strained roots grow more all
//! the same. It drops the roots a trench lays bare from the tips in; kept,
//! they cost it upkeep for nothing. In dim light it has less than the margin,
//! and once a trench has drained its water store under half, it grows roots
//! from less and stands.
use super::dirt_tests::select;
use super::roots_tests::{cut, gale, grown, hold, longest_line, standing};
use super::*;

/// The eldest tree, which each test watches.
const ELDEST: u64 = 1;

/// Decide once, and return the balance the eldest tree's brain saw, with
/// what the bed measured just before: every one of its points saw that
/// balance, and what held the point.
fn decide(bed: &mut TreeBed) -> (tree::Balance, tree::Mechanics) {
    let measured = bed.mechanics(&bed.plants.observe());
    bed.tick();
    let round = &bed.rounds[0];
    let balance = round.records[0].view.whole.balance.unwrap();
    assert_eq!(measured.balance[&ELDEST], balance);
    for r in &round.records {
        assert_eq!(r.view.whole.balance, Some(balance));
        let hold = measured.holds.get(&r.view.point.tissue).copied();
        assert_eq!(r.view.point.hold, hold);
    }
    (balance, measured)
}

/// The eldest tree's balance as the last step left it.
fn now(bed: &TreeBed) -> Option<tree::Balance> {
    let mechanics = bed.mechanics(&bed.plants.observe());
    mechanics.balance.get(&ELDEST).copied()
}

/// A load over its safe one, read as a brain reads it.
fn thousandths(v: f32) -> u16 {
    (v * 1000.0).round() as u16
}

#[test]
fn a_brain_sees_its_trees_balance_while_its_wood_is_a_body() {
    // At rest the bed measures nothing, and no point sees a balance or what
    // holds it.
    let mut bed = grown();
    let o = bed.plants.observe();
    assert_eq!(bed.mechanics(&o), tree::Mechanics::default());
    bed.tick();
    for r in bed.rounds.iter().flat_map(|r| &r.records) {
        assert_eq!((r.view.whole.balance, r.view.point.hold), (None, None));
    }
    assert!(!bed.tree_summary().contains("lean"));

    // Standing in the calm, it leans none, its weight lies 4.80 cells over
    // its foot, and all 28 of its anchors hold with their whole capacity.
    let mut bed = standing();
    let o = bed.plants.observe();
    let wood: f32 = o
        .tissues
        .iter()
        .filter(|t| t.organism == ELDEST)
        .filter_map(|t| bed.wood.living.get(&t.id))
        .map(|s| bed.world.body_mass(s.body()).unwrap())
        .sum();
    let (anchors, hinges) = (bed.anchors(), bed.hinges());
    let (b, m) = decide(&mut bed);
    assert_eq!((b.lean, b.center), (Some(0), Some([4799, -56])));
    assert_eq!(b.mass, (wood * 1000.0).round() as u32);
    assert_eq!(
        (b.anchors, b.capacity, b.failing, b.lost),
        (28, 28000, 0, 0)
    );
    // Each anchor's and hinge's hold is the load the bed's inspection shows,
    // and the balance reads the most loaded of each.
    assert_eq!(m.holds.len(), anchors.len() + hinges.len());
    for a in &anchors {
        let load = thousandths(a.utilization);
        assert_eq!(
            m.holds[&a.tissue],
            tree::Hold {
                load,
                integrity: 1000
            }
        );
    }
    for h in &hinges {
        assert_eq!(m.holds[&h.tissue].load, thousandths(h.utilization));
    }
    let most = |loads: Vec<f32>| loads.into_iter().map(thousandths).max().unwrap();
    assert_eq!(
        b.anchor_load,
        most(anchors.iter().map(|a| a.utilization).collect())
    );
    assert_eq!(
        b.hinge_load,
        most(hinges.iter().map(|h| h.utilization).collect())
    );
    assert!(b.anchor_load < b.hinge_load && b.hinge_load < 500, "{b:?}");
    // The tree's line shows what its brain saw.
    let line = bed.tree_summary();
    assert!(
        line.ends_with(" | lean 0.0°, weight 0.06 left and 4.80 up"),
        "{line}"
    );
}

#[test]
fn a_gale_leans_the_tree_and_its_weight_toward_the_grass_and_loads_it() {
    let mut bed = standing();
    let (calm, _) = decide(&mut bed);
    gale(&mut bed);
    hold(&mut bed, 12.0);
    // A decision leaves its bodies where they were.
    let plate = bed.wood.plates[&ELDEST].body();
    let before = bed.world.motion(plate).unwrap();
    let (b, _) = decide(&mut bed);
    let after = bed.world.motion(plate).unwrap();
    assert_eq!(
        (after.position, after.angle),
        (before.position, before.angle)
    );
    // It leans toward the grass, on its right, and its weight lies that way,
    // over a third of a cell further than in the calm.
    assert!(b.lean.unwrap() > 5, "{b:?}");
    let ([_, calm_across], [_, across]) = (calm.center.unwrap(), b.center.unwrap());
    assert!(across > calm_across + 300, "{b:?} after {calm:?}");
    // Its most loaded root carries over four and a half times what it did,
    // and its wood more too, all within their safe loads.
    assert!(
        2 * b.anchor_load > 9 * calm.anchor_load && b.anchor_load < 1000,
        "{b:?} after {calm:?}"
    );
    assert!(b.hinge_load > calm.hinge_load + 200 && b.hinge_load < 1000);
    assert_eq!((b.anchors, b.failing, b.lost), (28, 0, 0));
    let line = bed.tree_summary();
    assert!(line.contains("° right, weight 0.") && line.ends_with(" up"));
    assert!(longest_line(&bed) <= 192, "{line}");
}

#[test]
fn cut_roots_carry_more_then_past_their_safe_load_and_let_go_as_it_leans() {
    let mut bed = standing();
    let calm = now(&bed).unwrap();
    cut(&mut bed, [13, 7]);
    cut(&mut bed, [11, 7]);
    hold(&mut bed, 8.0);
    // Fifteen anchors are left, each with its whole capacity, and the most
    // loaded carries over half as much again.
    let left = now(&bed).unwrap();
    assert_eq!(
        (left.anchors, left.capacity, left.failing, left.lost),
        (15, 15000, 0, 0)
    );
    assert!(left.anchor_load > 3 * calm.anchor_load / 2, "{left:?}");

    // In the gale, an anchor carries past its safe load before any lets go.
    // Then they spend their capacity and let go one after another, each
    // counted lost, while the tree leans further, until it is uprooted.
    gale(&mut bed);
    let mut seen = Vec::new();
    while bed.wood.uprooted == 0 {
        bed.step_wood(WOOD_DT);
        seen.extend(now(&bed));
        assert!(seen.len() < 600, "the gale left it standing");
    }
    let failing = seen.iter().position(|b| b.failing > 0).unwrap();
    let lost = seen.iter().position(|b| b.lost > 0).unwrap();
    assert!(failing < lost, "{:?}", seen[failing]);
    assert!(seen[failing].anchor_load > 1000, "{:?}", seen[failing]);
    for b in &seen {
        assert_eq!(b.anchors + b.lost, 15, "{b:?}");
        assert!(b.capacity <= u32::from(b.anchors) * 1000, "{b:?}");
    }
    assert!(seen.windows(2).all(|w| w[1].capacity <= w[0].capacity));
    let last = seen.last().unwrap();
    assert!(last.lost > 10, "{last:?}");
    assert!(
        last.lean.unwrap() > seen[failing].lean.unwrap() + 30,
        "{last:?}"
    );
    // Uprooted, it has no roots to stand on, and the bed measures none.
    assert_eq!(now(&bed), None);
}

#[test]
fn snow_on_one_side_draws_the_trees_weight_toward_it() {
    let mut bed = standing();
    let calm = now(&bed).unwrap();
    // Light snow lands on the tip of the lowest branch toward the grass. As
    // it builds up, it weighs as much as it bears on the branch.
    bed.command(Command::LightSnow);
    bed.step_wood(WOOD_DT);
    let snow = bed.wood.snow.unwrap();
    let share = bed.world.gravity_scale(snow.body()).unwrap();
    assert!(share > 0.0 && share < 0.1, "{share}");
    let building = now(&bed).unwrap();
    assert_eq!(
        building.mass,
        calm.mass + (snow.mass * share * 1000.0).round() as u32
    );
    // Built up, it adds its whole mass, draws the tree's weight toward it by
    // over a seventh of a cell, and loads the wood more.
    hold(&mut bed, SNOW_SECONDS + 4.0);
    let b = now(&bed).unwrap();
    assert_eq!(b.mass, calm.mass + (LIGHT_SNOW * 1000.0) as u32);
    let ([_, calm_across], [_, across]) = (calm.center.unwrap(), b.center.unwrap());
    assert!(across > calm_across + 150, "{b:?} after {calm:?}");
    assert!(b.hinge_load > calm.hinge_load, "{b:?} after {calm:?}");
    // Cleared, the tree's weight lies where it did.
    bed.command(Command::LightSnow);
    hold(&mut bed, 10.0);
    let cleared = now(&bed).unwrap();
    assert_eq!(cleared.mass, calm.mass);
    let [_, cleared_across] = cleared.center.unwrap();
    assert!((cleared_across - calm_across).abs() <= 2, "{cleared:?}");
}

#[test]
fn a_trench_counts_the_roots_it_lays_bare_as_lost() {
    let mut bed = standing();
    select(&mut bed, [13, 4]);
    bed.command(Command::Dig);
    hold(&mut bed, 4.0);
    // Its seven roots in the trench have let go of the dirt for good, and
    // hold the tree no more: 21 anchors hold it, with their whole capacity.
    let (b, m) = decide(&mut bed);
    assert_eq!(bed.dirt.bare_roots.len(), 7);
    assert_eq!((b.anchors, b.lost, b.capacity), (21, 7, 21000));
    assert!(
        bed.dirt
            .bare_roots
            .iter()
            .all(|id| !m.holds.contains_key(id))
    );
}

/// Run the bed a frame at a time, as the lab drives it, at `speed` for up to
/// `seconds` or until a tree is uprooted, and return the balance the eldest
/// tree's brain saw at each decision.
fn run(bed: &mut TreeBed, speed: u64, seconds: u32) -> Vec<tree::Balance> {
    while bed.speed != speed {
        bed.command(if bed.speed < speed {
            Command::Faster
        } else {
            Command::Slower
        });
    }
    let mut seen = Vec::new();
    let mut tick = bed.plants.observe().tick;
    for _ in 0..seconds * 60 {
        bed.advance(Duration::from_nanos(16_666_667));
        if bed.wood.uprooted > 0 {
            break;
        }
        let o = bed.plants.observe();
        if o.tick != tick {
            tick = o.tick;
            seen.extend(bed.rounds[0].records[0].view.whole.balance);
        }
    }
    seen
}

#[test]
fn the_conifer_grows_cut_roots_back_and_in_a_gale_they_hold_it_at_8x_but_not_at_4x() {
    // With its clock running, the conifer grows back the roots it lost, four
    // at a decision, until 27 anchors hold it again.
    let mut bed = standing();
    cut(&mut bed, [13, 7]);
    cut(&mut bed, [11, 7]);
    let anchors: Vec<_> = run(&mut bed, 1, 5).iter().map(|b| b.anchors).collect();
    assert_eq!(anchors, [15, 19, 23, 27, 27]);

    // Cut while the gale blows, it goes over within two seconds at 1x, its
    // next decision a whole tick away, and makes one decision at most.
    let cut_in_the_gale = |speed, quarters, seconds| {
        let mut bed = standing();
        gale(&mut bed);
        hold(&mut bed, 12.0);
        cut(&mut bed, [13, 7]);
        cut(&mut bed, [11, 7]);
        bed.pending_ns = quarters * TICK_MS * 250_000;
        let seen = run(&mut bed, speed, seconds);
        (bed.wood.uprooted, bed.wood.pulls, seen)
    };
    let (uprooted, _, seen) = cut_in_the_gale(1, 0, 2);
    assert_eq!(uprooted, 1);
    assert!(seen.len() <= 1, "{seen:?}");
    // At 4x, a quarter of one away, it grows roots back four at a decision,
    // but as it leans they carry past their safe load and let go one after
    // another, until it goes over.
    let (uprooted, pulls, _) = cut_in_the_gale(4, 3, 30);
    assert_eq!(uprooted, 1);
    assert!(pulls > 15, "{pulls}");
    // At 8x the roots it grows back take hold, each its share of the load by
    // where it holds. Four roots, past their safe load before they have, let
    // go. The rest hold, and through half a minute of the gale the tree
    // leans less and less as it grows more.
    let (uprooted, pulls, seen) = cut_in_the_gale(8, 3, 30);
    assert_eq!((uprooted, pulls), (0, 4));
    let anchors: Vec<_> = seen[..5].iter().map(|b| b.anchors).collect();
    assert_eq!(anchors, [15, 19, 22, 26, 28]);
    assert!(seen[1..5].iter().all(|b| b.failing > 0), "{seen:?}");
    assert!(
        seen[5..].iter().all(|b| b.anchors >= 29 && b.failing == 0),
        "{seen:?}"
    );
    let lean = |b: &tree::Balance| b.lean.unwrap();
    assert!(lean(seen.last().unwrap()) < lean(&seen[4]) / 2, "{seen:?}");
}

#[test]
fn above_8x_the_bodies_move_faster_so_the_trees_decide_as_at_8x() {
    // In the gale, eight seconds of the lab's updates at 8x, four at 16x and
    // one at 64x each move the bodies on eight seconds while the trees make
    // 64 decisions, so each bed ends as the one at 8x does, body for body.
    let gale_at = |speed, seconds| {
        let mut bed = standing();
        gale(&mut bed);
        hold(&mut bed, 12.0);
        run(&mut bed, speed, seconds);
        let hinges: Vec<_> = bed
            .hinges()
            .iter()
            .map(|h| (h.tissue, h.utilization.to_bits(), h.turn.to_bits()))
            .collect();
        (bed.plants.observe(), bed.rounds, hinges)
    };
    let (o, rounds, hinges) = gale_at(8, 8);
    assert_eq!(o.tick, 664);
    for (speed, seconds) in [(16, 4), (64, 1)] {
        let (faster, faster_rounds, faster_hinges) = gale_at(speed, seconds);
        assert!(faster == o, "{speed}x");
        assert!(faster_rounds == rounds, "{speed}x");
        assert!(faster_hinges == hinges, "{speed}x");
    }
}

/// Each living tree's roots, and its most loaded anchor's load over its safe
/// limit, by its organism.
fn roots(bed: &TreeBed) -> BTreeMap<u64, (usize, f32)> {
    let o = bed.plants.observe();
    let anchors = bed.anchors();
    bed.wood
        .plates
        .iter()
        .map(|(&organism, plate)| {
            let own = |t: &&plants::Tissue| t.organism == organism && t.health > 0;
            let roots = o
                .tissues
                .iter()
                .filter(|t| own(t) && t.role == Role::Root)
                .count();
            let most = anchors
                .iter()
                .filter(|a| plate.anchors.contains_key(&a.tissue))
                .map(|a| a.utilization)
                .fold(0.0, f32::max);
            (organism, (roots, most))
        })
        .collect()
}

#[test]
fn in_a_gale_roots_grow_beside_strained_anchors_and_relieve_them() {
    // The gale blows 12 s on the grown conifer's bed with the trees' clock
    // held, and then a minute at 16x. Each tree's roots grown by a root whose
    // own anchor carried at least `brace` as it bid, the most roots each tree
    // had, and the bed then.
    let gale = |brace: u16| {
        let mut bed = standing();
        bed.brain.brace = brace;
        gale(&mut bed);
        hold(&mut bed, 12.0);
        while bed.speed != 16 {
            bed.command(Command::Faster);
        }
        let (mut braced, mut most) = (BTreeMap::new(), BTreeMap::new());
        let mut tick = bed.plants.observe().tick;
        for _ in 0..60 * 60 {
            bed.advance(Duration::from_nanos(16_666_667));
            let o = bed.plants.observe();
            if o.tick == tick {
                continue;
            }
            tick = o.tick;
            for (organism, (n, _)) in roots(&bed) {
                let seen = most.entry(organism).or_insert(0);
                *seen = n.max(*seen);
            }
            for r in bed.rounds.iter().flat_map(|r| &r.records) {
                if r.bid.action == tree::Action::Grow(Role::Root)
                    && matches!(r.outcome, tree::Outcome::Won(Some(_)))
                    && r.view.point.hold.is_some_and(|h| h.load >= brace)
                {
                    let tissue = o.tissues.iter().find(|t| t.id == r.view.point.tissue);
                    *braced.entry(tissue.unwrap().organism).or_insert(0) += 1;
                }
            }
        }
        (braced, most, bed)
    };
    // Without them, the conifer grows no root in the minute, and at its end
    // its most loaded anchor carries 0.60 of its safe load.
    let (braced, most, bed) = gale(u16::MAX);
    assert!(braced.is_empty());
    assert_eq!(most[&ELDEST], 28);
    let unbraced = roots(&bed);
    assert!(unbraced[&ELDEST].1 > 0.59, "{unbraced:?}");
    // With them, it grows four roots beside anchors that carry half their
    // safe load, 32 in all, and its most loaded anchor ends the minute under
    // half its safe load. The young tree at the bed's left edge, grown from
    // its seed before the gale, grows six beside its own, 15 in all, and the
    // one that sprouts beyond the grass at tick 1229 one. No root lets go
    // and no wood breaks.
    const YOUNG: u64 = 4;
    const SPROUTED: u64 = 10;
    let (braced, most, bed) = gale(tree::Conifer::default().brace);
    assert_eq!(
        braced,
        BTreeMap::from([(ELDEST, 4), (YOUNG, 6), (SPROUTED, 1)])
    );
    assert_eq!((most[&ELDEST], most[&YOUNG]), (32, 15));
    let ends = (bed.wood.uprooted, bed.wood.pulls, bed.wood.breaks);
    assert_eq!(ends, (0, 0, 0));
    let held = roots(&bed);
    assert!(held[&ELDEST].1 < 0.5, "{held:?}");
}

/// The grown conifer with `brain`, once the gale has blown 12 s with the trees'
/// clock held and trenches at `columns` have laid its roots there bare, set to
/// run at 16x.
fn trenched(columns: &[i32], brain: tree::Conifer) -> TreeBed {
    let mut bed = standing();
    bed.brain = brain;
    gale(&mut bed);
    hold(&mut bed, 12.0);
    dig_through(&mut bed, columns);
    bed
}

/// Dig trenches at `columns`, each through the conifer's root at row 4 of its
/// column, or the nearest below it, and each taking the whole column, then
/// set the bed to run at 16x.
fn dig_through(bed: &mut TreeBed, columns: &[i32]) {
    for &x in columns {
        let row = bed
            .plants
            .observe()
            .tissues
            .iter()
            .filter(|t| {
                t.organism == ELDEST && t.role == Role::Root && t.cell[0] == x && t.cell[1] <= 4
            })
            .map(|t| t.cell[1])
            .max()
            .unwrap();
        select(bed, [x, row]);
        bed.command(Command::Dig);
    }
    while bed.speed != 16 {
        bed.command(Command::Faster);
    }
}

/// Assert that the eldest stands on all `roots` of its roots, each holding in
/// the dirt, with none lost and none past its safe load.
fn stands_on(bed: &TreeBed, roots: u16) {
    let b = now(bed).expect("the eldest standing");
    assert_eq!((b.anchors, b.lost, b.failing), (roots, 0, 0), "{b:?}");
}

/// Run the bed for `seconds`, or until the eldest's wood is no longer living,
/// handing each record of the eldest's round at each decision to `seen`, with
/// the tissues after it, which no longer hold a tissue the round dropped.
fn watch(
    bed: &mut TreeBed,
    seconds: u32,
    mut seen: impl FnMut(&plants::Observation, &tree::Record),
) {
    let mut tick = bed.plants.observe().tick;
    for _ in 0..seconds * 60 {
        bed.advance(Duration::from_nanos(16_666_667));
        if !bed.wood.plates.contains_key(&ELDEST) {
            return;
        }
        let o = bed.plants.observe();
        if o.tick == tick {
            continue;
        }
        tick = o.tick;
        let eldest = |r: &tree::Record| {
            o.tissues
                .iter()
                .any(|t| t.id == r.view.point.tissue && t.organism == ELDEST)
        };
        for round in bed.rounds.iter().filter(|r| r.records.iter().any(eldest)) {
            round.records.iter().for_each(|r| seen(&o, r));
        }
    }
}

#[test]
fn a_trenched_tree_short_of_water_grows_roots_beside_its_strained_anchors() {
    // A trench lays bare the conifer's five roots in column 10 while the gale
    // blows, and it runs a minute at 16x. Each root grown by a root whose own
    // anchor carried at least `brace` as it bid, with the tree's water intake
    // and upkeep then, and the bed after the minute.
    let dug = |brace: u16| {
        let mut bed = trenched(
            &[10],
            tree::Conifer {
                brace,
                ..tree::Conifer::default()
            },
        );
        assert_eq!(bed.dirt.bare_roots.len(), 5);
        let mut braced = Vec::new();
        watch(&mut bed, 60, |o, r| {
            if r.bid.action == tree::Action::Grow(Role::Root)
                && matches!(r.outcome, tree::Outcome::Won(Some(_)))
                && r.view.point.hold.is_some_and(|h| h.load >= brace)
            {
                let w = &r.view.whole;
                braced.push((o.tick, w.intake[1], w.upkeep[1]));
            }
        });
        (braced, bed)
    };
    // Without roots grown for strain, it drops the five bared roots and grows
    // eight short of water, and it stands through the minute on all 31 of its
    // roots, its most loaded anchor still carrying half its safe load.
    let (braced, bed) = dug(u16::MAX);
    assert!(braced.is_empty());
    stands_on(&bed, 31);
    let unbraced = roots(&bed);
    assert!(unbraced[&ELDEST].1 > 0.5, "{unbraced:?}");
    // With them, two of its roots grow roots beside their strained anchors at
    // its first decision, while it takes up less water than its upkeep, and
    // two more at its third. It stands on all 33 of its roots, its most
    // loaded anchor under 0.45. The young trees left of the trench stand in
    // the dirt it cuts loose, which no root grows into, and stand through
    // the gale.
    let (braced, bed) = dug(tree::Conifer::default().brace);
    assert_eq!(braced.len(), 4, "{braced:?}");
    assert_eq!(
        braced.iter().filter(|b| b.0 == 601 && b.1 < b.2).count(),
        2,
        "{braced:?}"
    );
    assert_eq!(
        braced.iter().filter(|b| b.0 == 603).count(),
        2,
        "{braced:?}"
    );
    stands_on(&bed, 33);
    let held = roots(&bed);
    assert!(held[&ELDEST].1 < 0.45, "{held:?}");
    assert_eq!(bed.wood.uprooted, 0);
}

#[test]
fn a_trenched_tree_drops_its_bared_roots_from_the_tips_in() {
    // Trenches at columns 10 and 11 lay bare all 12 of the conifer's roots on
    // the side the gale blows from, and it runs a minute at 16x. Each living
    // root it drops out of the dirt, with the tick, its ticks out of the dirt
    // and whether it was a tip, the roots it grows, its least store of water
    // with the capacity then, the upkeep it last paid and the bed after the
    // minute.
    let dug = |root_bare_ticks: u32| {
        let mut bed = trenched(
            &[10, 11],
            tree::Conifer {
                root_bare_ticks,
                ..tree::Conifer::default()
            },
        );
        assert_eq!(bed.dirt.bare_roots.len(), 12);
        let (mut dropped, mut grown) = (Vec::new(), 0);
        let (mut least, mut upkeep) = ((u64::MAX, 0), [0; 3]);
        watch(&mut bed, 60, |o, r| {
            let p = &r.view.point;
            if matches!(r.outcome, tree::Outcome::Won(_)) {
                match r.bid.action {
                    tree::Action::Shed if p.alive && p.bare_ticks > 0 => {
                        dropped.push((o.tick, p.bare_ticks, p.kind == tree::Kind::RootTip))
                    }
                    tree::Action::Grow(Role::Root) => grown += 1,
                    _ => {}
                }
            }
            let w = &r.view.whole;
            if w.stores[1] < least.0 {
                least = (w.stores[1], w.capacity[1]);
            }
            upkeep = w.upkeep;
        });
        (dropped, grown, least, upkeep, bed)
    };
    // It drops the 12 from the tips in, from tick 607 to 612, each once it has
    // lain out of the dirt more than five ticks. It grows 18 roots, short of
    // water and beside strained anchors, and its water store never falls
    // under half. The gale pulls two of its roots out, and it stands through
    // the minute on the other 32, its most loaded anchor under 0.46 of its
    // safe load.
    let bare = tree::Conifer::default().root_bare_ticks;
    let (dropped, grown, least, dropping, bed) = dug(bare);
    assert_eq!(dropped.len(), 12, "{dropped:?}");
    assert!(
        dropped
            .iter()
            .all(|&(tick, ticks, tip)| (607..=612).contains(&tick) && ticks > bare && tip),
        "{dropped:?}"
    );
    assert_eq!(grown, 18);
    assert!(least.0 * 2 > least.1, "{least:?}");
    let b = now(&bed).unwrap();
    assert_eq!((b.anchors, b.lost, b.failing), (32, 2, 0), "{b:?}");
    assert_eq!(bed.wood.pulls, 2);
    let stood = roots(&bed);
    assert!(stood[&ELDEST].1 < 0.46, "{stood:?}");
    // Kept, the bared roots stay out of the dirt through the minute, holding
    // nothing and taking nothing up, and at its end it pays more upkeep than
    // when it drops them. In full light it has energy to spare, so it grows
    // the same 18 roots and stands on the same 32 in the dirt all the same.
    let (dropped, grown, _, keeping, bed) = dug(u32::MAX);
    assert_eq!((dropped.len(), grown), (0, 18));
    let b = now(&bed).unwrap();
    assert_eq!((b.anchors, b.lost), (32, 14), "{b:?}");
    assert!(
        (0..3).all(|r| keeping[r] > dropping[r]),
        "{keeping:?} {dropping:?}"
    );
}

#[test]
fn a_tree_short_of_light_and_water_grows_roots_from_less_than_the_margin_and_stands() {
    // In light at three quarters of full, the grown conifer takes in less
    // energy over its upkeep than the margin a root short of water grows
    // from. Trenches at columns 10 and 11 lay bare 12 of its roots with no
    // wind blowing, and it runs a minute at 16x. The roots it grows, the tick
    // and store of water as it first grows one, the tick its water first runs
    // out and the first tick any of its tissue is damaged by a shortage, and
    // the bed after the minute.
    let dug = |root_soil: u16| {
        let mut bed = standing();
        bed.brain = tree::Conifer {
            root_soil,
            ..tree::Conifer::default()
        };
        bed.intensity = 750;
        dig_through(&mut bed, &[10, 11]);
        assert_eq!(bed.dirt.bare_roots.len(), 12);
        let (mut grown, mut first) = (0, None);
        let (mut dry, mut damaged) = (None, None);
        watch(&mut bed, 60, |o, r| {
            let w = &r.view.whole;
            if matches!(r.outcome, tree::Outcome::Won(_))
                && r.bid.action == tree::Action::Grow(Role::Root)
            {
                // The margin, as its brain reckons it: six over a quarter of
                // its upkeep in energy.
                let net = w.intake[2] as i64 - w.upkeep[2] as i64;
                assert!(net < 6 + w.upkeep[2] as i64 / 4, "{w:?}");
                grown += 1;
                first.get_or_insert((o.tick, w.stores[1], w.capacity[1]));
            }
            if dry.is_none() && w.stores[1] == 0 {
                dry = Some(o.tick);
            }
            let grace = o.config.grace_ticks;
            if damaged.is_none()
                && o.tissues
                    .iter()
                    .any(|t| t.organism == ELDEST && t.health > 0 && t.shortage_ticks > grace)
            {
                damaged = Some(o.tick);
            }
        });
        (grown, first, dry, damaged, bed)
    };
    // It drops the bared roots and is short of water. Once its store of water
    // is under half, it grows 12 roots from less than the margin into dirt
    // that supplies water. Its water never runs out, no tissue is damaged,
    // and it stands through the minute on all 28 of its roots.
    let (grown, first, dry, damaged, bed) = dug(tree::Conifer::default().root_soil);
    assert_eq!(grown, 12);
    let (_, store, capacity) = first.unwrap();
    assert!(store * 2 < capacity, "{first:?}");
    assert_eq!((dry, damaged), (None, None));
    stands_on(&bed, 28);
    // With `root_soil` at its most, it grows none, its water runs out within
    // 4 s, its tissue is damaged from then on, and it dies standing within the
    // minute.
    let (grown, _, dry, damaged, bed) = dug(u16::MAX);
    assert_eq!(grown, 0);
    assert!(dry.is_some_and(|tick| tick < 600 + 4 * 16), "{dry:?}");
    assert!(damaged > dry, "{damaged:?} {dry:?}");
    let o = bed.plants.observe();
    assert!(o.tissues.iter().all(|t| t.organism != ELDEST));
    assert_eq!(bed.wood.uprooted, 0);
}

#[test]
fn a_young_tree_whose_anchor_is_strained_spreads_its_canopy_no_further() {
    use tree::{Action, Kind, TreeBrain};
    // In the gale, a young tree's anchors are strained and none of its
    // hinges. Wherever a brain that no load strains would spread its canopy,
    // with the leader, a tier's branch or a tip, its brain waits. A tree with
    // no needle yet climbs past the grass whatever it carries.
    let mut bed = standing();
    gale(&mut bed);
    hold(&mut bed, 12.0);
    let strain = bed.brain.strain;
    let mut unstrained = tree::Conifer {
        strain: u16::MAX,
        ..bed.brain.clone()
    };
    while bed.speed != 16 {
        bed.command(Command::Faster);
    }
    let (mut held, mut trees) = (0, BTreeSet::new());
    let mut tick = bed.plants.observe().tick;
    for _ in 0..30 * 60 {
        bed.advance(Duration::from_nanos(16_666_667));
        let o = bed.plants.observe();
        if o.tick == tick {
            continue;
        }
        tick = o.tick;
        for r in bed.rounds.iter().flat_map(|r| &r.records) {
            let Some(b) = r.view.whole.balance else {
                continue;
            };
            let spreads = r.view.whole.needles > 0
                && matches!(
                    r.view.point.kind,
                    Kind::Leader | Kind::Trunk | Kind::BranchTip
                )
                && unstrained.bid(&r.view).action == Action::Grow(Role::Wood);
            if b.anchor_load >= strain && b.hinge_load < strain && spreads {
                assert_ne!(r.bid.action, Action::Grow(Role::Wood));
                held += 1;
                trees.extend(
                    o.tissues
                        .iter()
                        .find(|t| t.id == r.view.point.tissue)
                        .map(|t| t.organism),
                );
            }
        }
    }
    assert!(held > 5, "{held}");
    assert!(trees.iter().any(|&t| t != ELDEST), "{trees:?}");
}
