//! A conifer's life in one bed, from seed 42, its wood physical from its
//! first segment. A gale blows once it has grown, trenches cut its root ball
//! loose, snow loads its lowest branch, and a drought hurts it before it
//! recovers. Shade kills needles that the bed, full of the young trees grown
//! from its seeds, leaves it no room to grow back. A second drought kills
//! it, and a gale blows against the dead tree. Each step is one of the bed's
//! commands. What follows is the conifer's own growth and the bodies'
//! physics.
use super::dirt_tests::owned;
use super::*;

/// One frame: the bodies step, and the trees' clock runs at the bed's speed.
fn frame(bed: &mut TreeBed) {
    bed.advance(Duration::from_secs_f32(WOOD_DT));
}

/// The trees' clock.
fn tick(bed: &TreeBed) -> u64 {
    bed.plants.observe().tick
}

/// Frames until the trees' clock reaches `end`.
fn until(bed: &mut TreeBed, end: u64) {
    while tick(bed) < end {
        frame(bed);
    }
}

/// The frames in `seconds`.
fn frames(seconds: f32) -> u32 {
    (seconds / WOOD_DT).round() as u32
}

/// Frames for `seconds`.
fn run(bed: &mut TreeBed, seconds: f32) {
    for _ in 0..frames(seconds) {
        frame(bed);
    }
}

/// Turn the wind until `name` blows.
fn wind(bed: &mut TreeBed, name: &str) {
    while WINDS[bed.wood.wind.level].0 != name {
        bed.command(Command::Wind);
    }
}

/// The conifer planted at the start, while it lives.
fn conifer(bed: &TreeBed) -> Option<u64> {
    let o = bed.plants.observe();
    bed.grove
        .trees
        .iter()
        .find(|t| t.origin == TREE_ORIGIN)
        .and_then(|t| t.organism(&o))
}

/// The conifer's living tissue of `role`, by cell, with its size.
fn living(bed: &TreeBed, role: Role) -> BTreeMap<[i32; 2], u16> {
    let Some(conifer) = conifer(bed) else {
        return BTreeMap::new();
    };
    bed.plants
        .observe()
        .tissues
        .iter()
        .filter(|t| t.organism == conifer && t.role == role && t.health > 0)
        .map(|t| (t.cell, t.size))
        .collect()
}

/// The lowest health among the conifer's living tissues, and how many of
/// them are short of what they need.
fn health(bed: &TreeBed) -> (u16, usize) {
    let conifer = conifer(bed).unwrap();
    let o = bed.plants.observe();
    let own = o
        .tissues
        .iter()
        .filter(|t| t.organism == conifer && t.health > 0);
    own.fold((u16::MAX, 0), |(low, short), t| {
        (low.min(t.health), short + usize::from(t.shortage_ticks > 0))
    })
}

/// The most any of the conifer's living hinges and any of its anchors
/// carries, over its safe load.
fn loads(bed: &TreeBed) -> (f32, f32) {
    let Some(conifer) = conifer(bed) else {
        return (0.0, 0.0);
    };
    let o = bed.plants.observe();
    let own = |id: u64| {
        o.tissues
            .iter()
            .any(|t| t.id == id && t.organism == conifer)
    };
    let hinge = bed
        .hinges()
        .iter()
        .filter(|h| own(h.tissue))
        .map(|h| h.utilization)
        .fold(0.0, f32::max);
    let anchor = bed
        .anchors()
        .iter()
        .filter(|a| own(a.tissue))
        .map(|a| a.utilization)
        .fold(0.0, f32::max);
    (hinge, anchor)
}

/// The bodies of the conifer's living wood.
fn wood_bodies(bed: &TreeBed) -> Vec<PhysicsId> {
    let Some(conifer) = conifer(bed) else {
        return Vec::new();
    };
    let o = bed.plants.observe();
    o.tissues
        .iter()
        .filter(|t| t.organism == conifer && t.role == Role::Wood && t.health > 0)
        .filter_map(|t| bed.wood.living.get(&t.id))
        .map(|s| s.entity)
        .collect()
}

/// Each tissue in the bed, where it is, its size and its health.
fn tissues(bed: &TreeBed) -> Vec<(u64, [i32; 2], u16, u16)> {
    let o = bed.plants.observe();
    o.tissues
        .iter()
        .map(|t| (t.id, t.cell, t.size, t.health))
        .collect()
}

/// How far the dead roots' body that grew from `seed` has turned from where
/// it was built.
fn dead_turn(bed: &TreeBed, seed: u64) -> f32 {
    let dead = bed.wood.dead_plates.iter().find(|d| d.plate.seed == seed);
    bed.plate_moved(&dead.unwrap().plate).unwrap().turn()
}

#[test]
fn a_conifer_grows_bears_its_loads_recovers_dies_standing_and_bears_a_gale_as_dead_wood() {
    let mut bed = TreeBed::new(42);
    let fresh = bed.world.body_count();
    let mut resting = TreeBed::new(42);
    assert_eq!(bed.speed, 16);

    // Physical from its seed, the bed grows as a resting bed does, tissue for
    // tissue, until tick 189, when the hinge where its lowest branch away
    // from the grass meets the trunk carries half its safe load. The conifer
    // thickens that segment at tick 195, as the resting conifer, which no
    // load strains, does not, and from then on the beds differ. Its most
    // loaded hinge carries at most 0.71 of its safe load, and its most loaded
    // anchor under 0.16. By tick 480 it has grown as much wood and as many
    // roots as the resting conifer. Each segment of wood is a body hinged to
    // what it grew from, and each root anchors its tree's roots' body in the
    // dirt.
    bed.command(Command::PhysicalWood);
    let mut most = (0.0f32, 0.0f32);
    let (mut strained, mut parted) = (None, None);
    while tick(&bed) < 480 {
        frame(&mut bed);
        let (hinge, anchor) = loads(&bed);
        if strained.is_none() && hinge >= 0.5 {
            let hinges = bed.hinges();
            let most = hinges
                .iter()
                .max_by(|a, b| a.utilization.total_cmp(&b.utilization));
            strained = Some((tick(&bed), most.unwrap().cell));
        }
        most = (most.0.max(hinge), most.1.max(anchor));
        until(&mut resting, tick(&bed));
        if parted.is_none() && tissues(&bed) != tissues(&resting) {
            parted = Some(tick(&bed));
        }
    }
    assert_eq!((strained, parted), (Some((189, [11, 10])), Some(195)));
    assert!(most.0 > 0.7 && most.0 < 0.71 && most.1 < 0.16, "{most:?}");
    let counts = |bed: &TreeBed| (living(bed, Role::Wood).len(), living(bed, Role::Root).len());
    assert_eq!((counts(&bed), counts(&resting)), ((54, 28), (54, 28)));
    let segments = bed.wood.living.len();
    assert_eq!(
        bed.world.body_count(),
        fresh + segments + bed.wood.plates.len()
    );
    assert_eq!(bed.world.joint_count(), segments + bed.anchors().len());
    let organism = conifer(&bed).unwrap();
    let seed = bed.wood.plates[&organism].seed;

    // A gale rises once it has grown its wood. Its most loaded anchor first
    // carries half its safe load at tick 523, and roots whose own anchors
    // carry half their safe load grow more beside them: by tick 608 it has 32
    // roots to the resting conifer's 28. Its most loaded anchor carries at
    // most 0.62 of its safe load, and none of its wood breaks or pulls out.
    // The one hinge the gale breaks is a young tree's. By tick 704 it has as
    // many needles as the resting conifer.
    let bodies = |bed: &TreeBed| wood_bodies(bed).into_iter().collect::<BTreeSet<_>>();
    let grown = bodies(&bed);
    wind(&mut bed, "gale");
    let (mut anchor, mut strained) = (0.0f32, None);
    for _ in 0..frames(8.0) {
        frame(&mut bed);
        let now = loads(&bed).1;
        if strained.is_none() && now >= 0.5 {
            strained = Some((tick(&bed), living(&bed, Role::Wood).len()));
        }
        anchor = anchor.max(now);
    }
    until(&mut resting, 608);
    assert_eq!(tick(&bed), 608);
    assert_eq!(strained, Some((523, 54)));
    assert!(anchor > 0.61 && anchor < 0.62, "{anchor}");
    assert_eq!((counts(&bed), counts(&resting)), ((54, 32), (54, 28)));
    assert_eq!(bodies(&bed), grown);
    assert_eq!(
        (bed.wood.breaks, bed.wood.pulls, bed.wood.uprooted),
        (1, 0, 0)
    );
    wind(&mut bed, "calm");
    run(&mut bed, 6.0);
    until(&mut resting, 704);
    assert_eq!(tick(&bed), 704);
    assert_eq!(living(&bed, Role::Wood).len(), 54);
    let needles = |bed: &TreeBed| living(bed, Role::Shoot).len();
    assert_eq!((needles(&bed), needles(&resting)), (36, 36));

    // Trenches beside its roots, to windward and then to lee, cut its root
    // ball loose, 56 cells of dirt holding all 32 of its anchors. The dirt
    // beyond the trench to windward holds the eight roots of the young tree
    // at the bed's left edge. In the calm the conifer stands on the ball as
    // it stood on fixed ground.
    for _ in 0..2 {
        bed.command(Command::Dig);
        run(&mut bed, 3.0);
    }
    let trenches: BTreeSet<i32> = bed.dirt.dug.keys().map(|c| c[0]).collect();
    assert_eq!(trenches, BTreeSet::from([8, 16]));
    let cut = |b: &Block| (b.cells, b.anchors);
    assert_eq!(
        bed.blocks().iter().map(cut).collect::<Vec<_>>(),
        [(64, 8), (56, 32)]
    );
    assert!(bed.leans()[&organism].abs() < 0.001, "{:?}", bed.leans());
    owned(&bed);

    // Light snow on the lowest branch's tip on the grass's side bends the
    // branch and loads its two segments nearest the trunk past half their
    // safe load, and no other hinge. The conifer thickens both, and no other
    // wood grows. Cleared, the thicker branch springs back higher
    // than it hung before the snow.
    bed.command(Command::LightSnow);
    let tip = bed.wood.snow.unwrap().on;
    let droop = |bed: &TreeBed| bed.hinges().iter().find(|h| h.tissue == tip).unwrap().droop;
    let hung = droop(&bed);
    let before = living(&bed, Role::Wood);
    assert_eq!(before.len(), 54);
    let mut strained = BTreeSet::new();
    for _ in 0..frames(5.0) {
        frame(&mut bed);
        let hinges = bed.hinges();
        strained.extend(
            hinges
                .iter()
                .filter(|h| h.utilization >= 0.5)
                .map(|h| h.cell),
        );
    }
    let bent = droop(&bed);
    assert!(bent > hung + 0.05, "{hung} {bent}");
    let thickened: Vec<_> = living(&bed, Role::Wood)
        .into_iter()
        .filter(|(cell, size)| before.get(cell) != Some(size))
        .map(|(cell, size)| (cell, before.get(&cell).copied().unwrap_or(0), size))
        .collect();
    assert_eq!(thickened, [([13, 10], 2, 3), ([14, 10], 2, 3)]);
    assert_eq!(strained, BTreeSet::from([[13, 10], [14, 10]]));
    bed.command(Command::LightSnow);
    run(&mut bed, 5.0);
    assert!(droop(&bed) < hung - 0.05, "{hung} {}", droop(&bed));

    // Heavy snow in its place breaks the branch from the trunk at tick 980,
    // and its six segments fall as dead wood. By tick 1040, 2 s after the
    // snow is cleared, the conifer has grown the branch's first two segments
    // again.
    let branch: BTreeSet<[i32; 2]> = (13..=18).map(|x| [x, 10]).collect();
    let o = bed.plants.observe();
    let fell: Vec<PhysicsId> = o
        .tissues
        .iter()
        .filter(|t| t.organism == organism && t.role == Role::Wood && branch.contains(&t.cell))
        .map(|t| bed.wood.living[&t.id].entity)
        .collect();
    assert_eq!(fell.len(), 6);
    bed.command(Command::HeavySnow);
    let mut broke = None;
    for _ in 0..frames(3.0) {
        let before = living(&bed, Role::Wood);
        frame(&mut bed);
        let after = living(&bed, Role::Wood);
        let lost: BTreeSet<[i32; 2]> = before
            .keys()
            .filter(|c| !after.contains_key(*c))
            .copied()
            .collect();
        if broke.is_none() && !lost.is_empty() {
            broke = Some((tick(&bed), lost));
        }
    }
    assert_eq!(broke, Some((980, branch.clone())));
    let dead = |body: &PhysicsId| bed.wood.dead.iter().any(|d| d.segment.entity == *body);
    assert!(fell.iter().all(dead));
    bed.command(Command::HeavySnow);
    run(&mut bed, 2.0);
    assert_eq!(tick(&bed), 1040);
    let wood = living(&bed, Role::Wood);
    assert_eq!(wood.len(), 50);
    let regrown: Vec<_> = branch.iter().filter(|c| wood.contains_key(*c)).collect();
    assert_eq!(regrown, [&[13, 10], &[14, 10]]);

    // A drought: 140 ticks without water. A tissue short of water for 60
    // ticks loses a point of health a tick, and the lowest falls to 36.
    // Watered, each recovers 10 points a tick: 7 ticks later all are whole
    // and none is short.
    bed.command(Command::Water);
    let start = tick(&bed);
    let mut lowest = u16::MAX;
    while tick(&bed) < start + 140 {
        frame(&mut bed);
        lowest = lowest.min(health(&bed).0);
    }
    assert_eq!(lowest, 36);
    bed.command(Command::Water);
    let start = tick(&bed);
    while health(&bed) != (100, 0) {
        frame(&mut bed);
        assert!(tick(&bed) < start + 40, "{:?}", health(&bed));
    }
    assert_eq!(tick(&bed) - start, 7);
    until(&mut bed, start + 40);

    // Shade over the crown's grass side for 40 ticks kills the eight needles
    // under it, though the lit needles feed the tree, and their bare tips,
    // nine segments of wood, are shed. The needles on the other side live, as
    // do its roots, which need no light. Unshaded, at the next tick its
    // leader grows back the needle beside it, the one tissue the bed has
    // room for. From then on the bed holds all the tissue it can, much of it
    // the young trees', and in 40 ticks it refuses the 122 more bids the
    // conifer makes to grow wood and needles.
    bed.command(Command::Shade);
    while bed.shade_x > 15 {
        bed.command(Command::Left);
    }
    let lit = living(&bed, Role::Shoot);
    let left = |n: &BTreeMap<[i32; 2], u16>| n.keys().filter(|c| c[0] < TREE_ORIGIN[0]).count();
    let start = tick(&bed);
    until(&mut bed, start + 40);
    let shaded = living(&bed, Role::Shoot);
    let died: Vec<[i32; 2]> = lit
        .keys()
        .filter(|c| !shaded.contains_key(*c))
        .copied()
        .collect();
    assert_eq!(
        died,
        [
            [13, 21],
            [14, 17],
            [14, 19],
            [15, 15],
            [15, 17],
            [16, 13],
            [16, 15],
            [17, 13]
        ]
    );
    assert_eq!((left(&lit), left(&shaded)), (20, 20));
    assert_eq!(living(&bed, Role::Root).len(), 32);
    assert_eq!(living(&bed, Role::Wood).len(), 40);
    bed.command(Command::Shade);
    let start = tick(&bed);
    // The conifer's bids to grow, by outcome, one decision a tick, and the
    // tick from which the bed is full.
    let (mut won, mut refused, mut other) = (0, 0, 0);
    let (mut decided, mut full) = (start, None);
    while tick(&bed) < start + 40 {
        frame(&mut bed);
        let o = bed.plants.observe();
        if o.tissues.len() < o.config.max_tissues {
            full = None;
        } else if full.is_none() {
            full = Some(tick(&bed));
        }
        if tick(&bed) == decided {
            continue;
        }
        decided = tick(&bed);
        let own = |r: &&tree::Record| {
            o.tissues
                .iter()
                .any(|t| t.id == r.view.point.tissue && t.organism == organism)
        };
        let records = bed.rounds.iter().flat_map(|r| &r.records).filter(own);
        for r in records.filter(|r| matches!(r.bid.action, tree::Action::Grow(_))) {
            match r.outcome {
                tree::Outcome::Won(_) => won += 1,
                tree::Outcome::Refused(tree::Refusal::Population) => refused += 1,
                _ => other += 1,
            }
        }
    }
    assert_eq!((full, won, refused, other), (Some(start + 1), 1, 122, 0));
    let needles = living(&bed, Role::Shoot);
    let regrown: Vec<_> = died.iter().filter(|c| needles.contains_key(*c)).collect();
    assert_eq!(regrown, [&[13, 21]]);
    assert_eq!(living(&bed, Role::Wood).len(), 40);
    assert_eq!(tick(&bed), 1300);

    // A second drought kills it. Its tissues start to lose health 78 ticks
    // after the water stops, and the last of them dies 100 ticks later. It
    // dies whole and standing: its wood stays, as dead bodies hinged where
    // they grew, and its roots' body stays anchored in the root ball at all
    // 32 anchors. The bed then holds 165 pieces of dead wood, the young
    // trees' with its own. The plants hold none of its tissue, so it pays no
    // upkeep.
    bed.command(Command::Water);
    let start = tick(&bed);
    let wood = wood_bodies(&bed);
    let mut hurt = None;
    while conifer(&bed).is_some() {
        frame(&mut bed);
        assert!(tick(&bed) < TREE_MAX_TICKS, "it lives on");
        if hurt.is_none() && conifer(&bed).is_some() && health(&bed).0 < 100 {
            hurt = Some(tick(&bed) - start);
        }
    }
    assert_eq!((hurt, tick(&bed) - start), (Some(78), 178));
    let o = bed.plants.observe();
    assert!(o.tissues.iter().all(|t| t.organism != organism));
    assert!(
        dead_turn(&bed, seed).abs() < 0.002,
        "{}",
        dead_turn(&bed, seed)
    );
    let hinged = |bed: &TreeBed, body: &PhysicsId| {
        let dead = bed.wood.dead.iter().find(|d| d.segment.entity == *body);
        dead.is_some_and(|d| bed.world.connection(d.segment.hinge()).is_some())
    };
    let dead_wood = |body: &&PhysicsId| bed.wood.dead.iter().any(|d| d.segment.entity == **body);
    assert_eq!(
        (
            wood.len(),
            wood.iter().filter(dead_wood).count(),
            wood.iter().filter(|b| hinged(&bed, b)).count()
        ),
        (40, 40, 40)
    );
    assert_eq!(bed.wood.dead.len(), 165);
    assert_eq!(bed.blocks()[1].anchors, 32);
    owned(&bed);
    // Watered, it never grows again, nor do the young trees, which the
    // drought killed with it.
    bed.command(Command::Water);
    run(&mut bed, 4.0);
    assert!(bed.grove.trees.is_empty());
    let o = bed.plants.observe();
    assert!(o.tissues.iter().all(|t| t.organism != organism));

    // A gale against the dead tree. It tips the root ball into the trench to
    // lee until the ball's top corner meets the trench's far wall, one cell
    // across, eight deep. All 32 of the dead roots' anchors hold the ball,
    // and the dead tree leans with it, a little farther. Its wood stays
    // hinged where it grew, while three hinges of the young trees' dead wood
    // break.
    let breaks = bed.wood.breaks;
    wind(&mut bed, "gale");
    let wedged = (1.0f32 / 8.0).asin();
    let mut tipped = 0.0f32;
    for _ in 0..frames(12.0) {
        frame(&mut bed);
        tipped = tipped.max(bed.blocks()[1].angle.abs());
    }
    assert!((tipped - wedged).abs() < 0.002, "{}", tipped.to_degrees());
    assert_eq!((bed.wood.pulls, bed.blocks()[1].anchors), (0, 32));
    let leaned = dead_turn(&bed, seed).abs();
    assert!(leaned > wedged + 0.005 && leaned < FALLEN, "{leaned}");
    assert_eq!(wood.iter().filter(|b| hinged(&bed, b)).count(), 40);
    assert_eq!(bed.wood.breaks - breaks, 3);
    assert_eq!(bed.wood.dead.len(), 165);
    owned(&bed);
    // In the calm the root ball rights itself, and the dead tree stands up
    // with it.
    wind(&mut bed, "calm");
    run(&mut bed, 8.0);
    assert!(
        dead_turn(&bed, seed).abs() < 0.002,
        "{}",
        dead_turn(&bed, seed)
    );
    assert!(bed.blocks()[1].angle.abs() < 0.002, "{:?}", bed.blocks());
    assert_eq!(bed.wood.dead.len(), 165);

    // Planting again clears every body and joint the trees held.
    bed.command(Command::PlantTree);
    assert!(bed.wood.dead.is_empty() && bed.wood.dead_plates.is_empty());
    assert_eq!(bed.world.body_count(), fresh);
    assert_eq!(bed.world.joint_count(), 0);
    assert_eq!(bed.world.identity_fault(), None);
}
