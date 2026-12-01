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
//! Cut while a gale blows, it goes over at 1x before it can, and at 4x the
//! roots it grows back take hold and it stands. A young tree whose anchors
//! the gale strains, and none of its hinges, spreads its canopy no further.
//! Roots whose anchors a gale strains grow more beside them, and the
//! conifer's anchors end the gale under half their safe load. A trench
//! leaves it short of water, and its strained roots grow more all the same.
//! It drops the roots a trench lays bare, and two trenches that would starve
//! it while it kept them, growing no root from less than the margin, leave it
//! standing. Two trenches whose bared roots it keeps, since they join roots
//! still in the dirt to it, drain its water store under half, and then it
//! grows roots from less than the margin and stands.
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

    // Standing in the calm, it leans none, its weight lies 4.75 cells over
    // its foot, and all 32 of its anchors hold with their whole capacity.
    let mut bed = standing();
    let wood: f32 = bed
        .wood
        .living
        .values()
        .map(|s| bed.world.body_mass(s.body()).unwrap())
        .sum();
    let (anchors, hinges) = (bed.anchors(), bed.hinges());
    let (b, m) = decide(&mut bed);
    assert_eq!((b.lean, b.center), (Some(0), Some([4752, -52])));
    assert_eq!(b.mass, (wood * 1000.0).round() as u32);
    assert_eq!(
        (b.anchors, b.capacity, b.failing, b.lost),
        (32, 32000, 0, 0)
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
        line.ends_with(" | lean 0.0°, weight 0.05 left and 4.75 up"),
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
    assert_eq!((b.anchors, b.failing, b.lost), (32, 0, 0));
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
    // Seventeen anchors are left, each with its whole capacity, and the most
    // loaded carries over half as much again.
    let left = now(&bed).unwrap();
    assert_eq!(
        (left.anchors, left.capacity, left.failing, left.lost),
        (17, 17000, 0, 0)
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
        assert_eq!(b.anchors + b.lost, 17, "{b:?}");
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
    // hold the tree no more: 25 anchors hold it, with their whole capacity.
    let (b, m) = decide(&mut bed);
    assert_eq!(bed.dirt.bare_roots.len(), 7);
    assert_eq!((b.anchors, b.lost, b.capacity), (25, 7, 25000));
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
fn the_conifer_grows_cut_roots_back_and_in_a_gale_they_hold_it_at_4x_but_not_at_1x() {
    // With its clock running, the conifer grows back the roots it lost, four
    // at a decision, until 29 anchors hold it again.
    let mut bed = standing();
    cut(&mut bed, [13, 7]);
    cut(&mut bed, [11, 7]);
    let anchors: Vec<_> = run(&mut bed, 1, 5).iter().map(|b| b.anchors).collect();
    assert_eq!(anchors, [17, 21, 25, 29, 29]);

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
    // At 4x, a quarter of one away, the roots it grows back take hold, each
    // its share of the load by where it holds. One root, past its safe load
    // before they have, lets go. The rest hold, and through half a minute of
    // the gale the tree leans less and less as it grows more.
    let (uprooted, pulls, seen) = cut_in_the_gale(4, 3, 30);
    assert_eq!((uprooted, pulls), (0, 1));
    let anchors: Vec<_> = seen[..4].iter().map(|b| b.anchors).collect();
    assert_eq!(anchors, [17, 21, 25, 28]);
    assert!(seen[1..3].iter().all(|b| b.failing > 0), "{seen:?}");
    assert!(
        seen[3..].iter().all(|b| b.anchors >= 28 && b.failing == 0),
        "{seen:?}"
    );
    let lean = |b: &tree::Balance| b.lean.unwrap();
    assert!(lean(seen.last().unwrap()) < lean(&seen[3]) / 2, "{seen:?}");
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
    // its most loaded anchor carries 0.59 of its safe load.
    let (braced, most, bed) = gale(u16::MAX);
    assert!(braced.is_empty());
    assert_eq!(most[&ELDEST], 32);
    let unbraced = roots(&bed);
    assert!(unbraced[&ELDEST].1 > 0.58, "{unbraced:?}");
    // With them, it grows five roots beside anchors that carry half their safe
    // load, 37 in all, and its most loaded anchor ends the minute under half
    // its safe load. A young tree that sprouts as the gale blows grows six
    // beside its own, 14 in all. No root lets go and no wood breaks. Seeds
    // land elsewhere once the conifer grows roots for strain, so the young
    // trees differ from those without them.
    const YOUNG: u64 = 4;
    let (braced, most, bed) = gale(tree::Conifer::default().brace);
    assert_eq!(braced, BTreeMap::from([(ELDEST, 5), (YOUNG, 6)]));
    assert_eq!((most[&ELDEST], most[&YOUNG]), (37, 14));
    let ends = (bed.wood.uprooted, bed.wood.pulls, bed.wood.breaks);
    assert_eq!(ends, (0, 0, 0));
    let held = roots(&bed);
    assert!(held[&ELDEST].1 < 0.5, "{held:?}");
}

/// The grown conifer with `brain`, once the gale has blown 12 s with the trees'
/// clock held and trenches at `columns` have laid its roots there bare, set to
/// run at 16x. The trenches are dug at tick 600, each through the conifer's
/// root at row 4 of its column, or the nearest below it, and each takes the
/// whole column.
fn trenched(columns: &[i32], brain: tree::Conifer) -> TreeBed {
    let mut bed = standing();
    bed.brain = brain;
    gale(&mut bed);
    hold(&mut bed, 12.0);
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
        select(&mut bed, [x, row]);
        bed.command(Command::Dig);
    }
    while bed.speed != 16 {
        bed.command(Command::Faster);
    }
    bed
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
    // A trench lays bare the conifer's seven roots in column 10 while the gale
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
        assert_eq!(bed.dirt.bare_roots.len(), 7);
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
    // Without roots grown for strain, it drops the seven bared roots and grows
    // eight short of water, 33 roots in all, and its most loaded anchor ends
    // the minute above 0.48 of its safe load.
    let (braced, bed) = dug(u16::MAX);
    assert!(braced.is_empty());
    let unbraced = roots(&bed);
    assert_eq!(unbraced[&ELDEST].0, 33, "{unbraced:?}");
    assert!(unbraced[&ELDEST].1 > 0.48, "{unbraced:?}");
    assert_eq!((bed.wood.uprooted, bed.wood.pulls), (0, 0));
    // With them, three of its roots grow roots beside their strained anchors
    // at its first decision, while it takes up less water than its upkeep,
    // and one more once it has dropped its bared roots. Its most loaded anchor
    // ends the minute under 0.46. No root lets go either way.
    let (braced, bed) = dug(tree::Conifer::default().brace);
    assert_eq!(braced.len(), 4, "{braced:?}");
    assert_eq!(
        braced.iter().filter(|b| b.0 == 601 && b.1 < b.2).count(),
        3,
        "{braced:?}"
    );
    let held = roots(&bed);
    assert_eq!(held[&ELDEST].0, 33, "{held:?}");
    assert!(held[&ELDEST].1 < 0.46, "{held:?}");
    assert_eq!((bed.wood.uprooted, bed.wood.pulls), (0, 0));
}

#[test]
fn a_trenched_tree_drops_its_bared_roots_and_stands_where_keeping_them_starves_it() {
    // Trenches at columns 10 and 11 lay bare all 14 of the conifer's roots on
    // the side the gale blows from, and it runs a minute at 16x. Each living
    // root it drops out of the dirt, with the tick and its ticks out of the
    // dirt, the roots it grows, the tick its water first runs out and the
    // first tick any of its tissue is damaged by a shortage, and the bed after
    // the minute.
    let dug = |root_bare_ticks: u32, root_soil: u16| {
        let mut bed = trenched(
            &[10, 11],
            tree::Conifer {
                root_bare_ticks,
                root_soil,
                ..tree::Conifer::default()
            },
        );
        assert_eq!(bed.dirt.bare_roots.len(), 14);
        let (mut dropped, mut grown) = (Vec::new(), 0);
        let (mut dry, mut damaged) = (None, None);
        watch(&mut bed, 60, |o, r| {
            let p = &r.view.point;
            if matches!(r.outcome, tree::Outcome::Won(_)) {
                match r.bid.action {
                    tree::Action::Shed if p.alive && p.bare_ticks > 0 => {
                        dropped.push((o.tick, p.bare_ticks))
                    }
                    tree::Action::Grow(Role::Root) => grown += 1,
                    _ => {}
                }
            }
            if dry.is_none() && r.view.whole.stores[1] == 0 {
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
        (dropped, grown, dry, damaged, bed)
    };
    // It drops the 14 from the tips in, two at a decision from tick 607 to
    // 614, each once it has lain out of the dirt more than five ticks. That
    // leaves it the margin a root short of water grows from, and it grows 16
    // roots, four for strain first. Its water never runs out, no tissue is
    // damaged, and it stands through the minute on 34 roots, its most loaded
    // anchor under 0.4 of its safe load, with no root let go.
    let (bare, soil) = (
        tree::Conifer::default().root_bare_ticks,
        tree::Conifer::default().root_soil,
    );
    let (dropped, grown, dry, damaged, bed) = dug(bare, soil);
    assert_eq!(dropped.len(), 14, "{dropped:?}");
    assert!(
        dropped
            .iter()
            .all(|&(tick, ticks)| (607..=614).contains(&tick) && ticks > bare)
    );
    assert_eq!((grown, dry, damaged), (16, None, None));
    let stood = roots(&bed);
    assert_eq!(stood[&ELDEST].0, 34, "{stood:?}");
    assert!(stood[&ELDEST].1 < 0.4, "{stood:?}");
    assert_eq!((bed.wood.uprooted, bed.wood.pulls), (0, 0));
    // Kept, the bared roots cost their upkeep and leave it short of water
    // without the margin. With `root_soil` at its most, so that it grows no
    // root from less, it grows only nine roots for strain, its water runs out
    // within 5 s, its tissues are damaged from then on, and the gale uproots
    // it.
    let (dropped, grown, dry, damaged, bed) = dug(u32::MAX, u16::MAX);
    assert_eq!((dropped.len(), grown), (0, 9));
    assert!(dry.is_some_and(|tick| tick < 600 + 5 * 16), "{dry:?}");
    assert!(damaged > dry, "{damaged:?} {dry:?}");
    assert!(!bed.wood.plates.contains_key(&ELDEST));
    assert_eq!(bed.wood.uprooted, 1);
}

#[test]
fn a_trenched_tree_that_keeps_its_bared_roots_grows_roots_from_less_than_the_margin_and_stands() {
    // Trenches at columns 13 and 14 lay bare nine of the conifer's roots, each
    // of which joins its two roots in column 15 to the tree, so it drops none
    // of them, and it runs a minute at 16x. The roots it grows short of water
    // and for strain, its least store of water with the capacity then, the
    // tick its water first runs out and the first tick any of its tissue is
    // damaged by a shortage, and the bed after the minute.
    let dug = |root_soil: u16| {
        let mut bed = trenched(
            &[13, 14],
            tree::Conifer {
                root_soil,
                ..tree::Conifer::default()
            },
        );
        assert_eq!(bed.dirt.bare_roots.len(), 9);
        let (mut short, mut braced) = (0, 0);
        let mut least = (u64::MAX, 0);
        let (mut dry, mut damaged) = (None, None);
        watch(&mut bed, 60, |o, r| {
            let w = &r.view.whole;
            if matches!(r.outcome, tree::Outcome::Won(_))
                && r.bid.action == tree::Action::Grow(Role::Root)
            {
                if r.bid.priority == 640 {
                    braced += 1;
                } else {
                    short += 1;
                }
            }
            if w.stores[1] < least.0 {
                least = (w.stores[1], w.capacity[1]);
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
        (short, braced, least, dry, damaged, bed)
    };
    // The bared roots cost their upkeep and leave it short of water without
    // the margin. It grows two roots for strain, and once its store of water
    // is under half, eight short of water from less, all out past its roots
    // in column 15. Its water never runs out, no tissue is damaged, and it
    // stands through the minute on 42 roots with no root let go.
    let (short, braced, least, dry, damaged, bed) = dug(tree::Conifer::default().root_soil);
    assert_eq!((short, braced), (8, 2));
    assert!(least.0 * 2 < least.1, "{least:?}");
    assert_eq!((dry, damaged), (None, None));
    assert_eq!(roots(&bed)[&ELDEST].0, 42);
    let past = bed
        .plants
        .observe()
        .tissues
        .iter()
        .filter(|t| t.organism == ELDEST && t.role == Role::Root && t.cell[0] > 15)
        .count();
    assert_eq!(past, 10);
    assert_eq!((bed.wood.uprooted, bed.wood.pulls), (0, 0));
    // With `root_soil` at its most, it grows none short of water, its water
    // runs out within 10 s, its tissue is damaged from then on, and it dies
    // standing within the minute.
    let (short, _, _, dry, damaged, bed) = dug(u16::MAX);
    assert_eq!(short, 0);
    assert!(dry.is_some_and(|tick| tick < 600 + 10 * 16), "{dry:?}");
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
    assert!(held > 30, "{held}");
    assert!(trees.iter().any(|&t| t != ELDEST), "{trees:?}");
}
