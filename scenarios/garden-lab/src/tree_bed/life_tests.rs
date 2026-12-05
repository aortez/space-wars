//! A conifer's life in one bed, from seed 42, its wood physical from its
//! first segment. A gale blows once it has grown, trenches cut its root ball
//! loose, snow loads its lowest branch, and a drought hurts it before it
//! recovers. Shade kills needles, and the bed, full of the young trees grown
//! from its seeds, soon leaves it no room to grow them back. A second
//! drought kills it, and a gale blows against the dead tree. Each step is one
//! of the bed's commands. What follows is the conifer's own growth and the
//! bodies' physics.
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
    // tissue, until tick 186, when the hinge where its lowest branch away
    // from the grass meets the trunk carries half its safe load. The conifer
    // bids to thicken that segment that same tick, as the resting conifer,
    // which no load strains, does not, and from then on the beds differ. Its
    // most loaded hinge carries at most 0.57 of its safe load, and its most
    // loaded anchor under 0.15. By tick 480 it has grown as much wood as the
    // resting conifer, and 24 roots to its 28: the resting conifer grew its
    // last four at tick 477. Each segment of wood is a body hinged to what it
    // grew from, and each root anchors its tree's roots' body in the dirt.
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
    assert_eq!((strained, parted), (Some((186, [11, 10])), Some(186)));
    assert!(most.0 > 0.56 && most.0 < 0.57 && most.1 < 0.15, "{most:?}");
    let counts = |bed: &TreeBed| (living(bed, Role::Wood).len(), living(bed, Role::Root).len());
    assert_eq!((counts(&bed), counts(&resting)), ((54, 24), (54, 28)));
    let segments = bed.wood.living.len();
    assert_eq!(
        bed.world.body_count(),
        fresh + segments + bed.wood.plates.len()
    );
    assert_eq!(bed.world.joint_count(), segments + bed.anchors().len());
    let organism = conifer(&bed).unwrap();
    let seed = bed.wood.plates[&organism].seed;

    // A gale rises once it has grown its wood. It grows its next four roots
    // at tick 489, its most loaded anchor first carries half its safe load at
    // tick 502, and roots whose own anchors carry half their safe load grow
    // more beside them: by tick 608 it has 33 roots to the resting conifer's
    // 28. Its most loaded anchor carries at most 0.56 of its safe load, and
    // no wood breaks and no root pulls out, the young trees' either. By tick
    // 704 it has as many needles as the resting conifer.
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
    assert_eq!(strained, Some((502, 54)));
    assert!(anchor > 0.55 && anchor < 0.56, "{anchor}");
    assert_eq!((counts(&bed), counts(&resting)), ((54, 33), (54, 28)));
    assert_eq!(bodies(&bed), grown);
    assert_eq!(
        (bed.wood.breaks, bed.wood.pulls, bed.wood.uprooted),
        (0, 0, 0)
    );
    wind(&mut bed, "calm");
    run(&mut bed, 6.0);
    until(&mut resting, 704);
    assert_eq!(tick(&bed), 704);
    assert_eq!(living(&bed, Role::Wood).len(), 54);
    let needles = |bed: &TreeBed| living(bed, Role::Shoot).len();
    assert_eq!((needles(&bed), needles(&resting)), (36, 36));

    // Trenches beside its roots, to windward and then to lee, cut its root
    // ball loose, 56 cells of dirt holding all 33 of its anchors. The dirt
    // beyond the trench to windward holds the 12 roots of the young tree at
    // column 2 and the two of a seedling at column 8. In the calm the conifer
    // stands on the ball as it stood on fixed ground.
    for _ in 0..2 {
        bed.command(Command::Dig);
        run(&mut bed, 3.0);
    }
    let trenches: BTreeSet<i32> = bed.dirt.dug.keys().map(|c| c[0]).collect();
    assert_eq!(trenches, BTreeSet::from([9, 17]));
    let cut = |b: &Block| (b.cells, b.anchors);
    assert_eq!(
        bed.blocks().iter().map(cut).collect::<Vec<_>>(),
        [(72, 14), (56, 33)]
    );
    assert!(bed.leans()[&organism].abs() < 0.001, "{:?}", bed.leans());
    owned(&bed);

    // Light snow on the lowest branch's tip on the grass's side bends the
    // branch and loads its three segments nearest the trunk past half their
    // safe load, and no other hinge. The conifer thickens the two by the
    // trunk, and no other wood grows. Cleared, the thicker branch springs
    // back higher than it hung before the snow.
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
    assert_eq!(strained, BTreeSet::from([[13, 10], [14, 10], [15, 10]]));
    bed.command(Command::LightSnow);
    run(&mut bed, 5.0);
    assert!(droop(&bed) < hung - 0.01, "{hung} {}", droop(&bed));

    // Heavy snow in its place breaks the branch at tick 968 beyond its two
    // segments nearest the trunk, and its four outer segments fall, to live
    // on as fallen wood. At tick 970 the conifer drops the bare tip left at
    // [14, 10], dark above and with nowhere to reach, back to the stub beside
    // its trunk: three young trees have grown from its seeds, the most it may
    // have, so the tip has no cone to hang. Having grown it back, it drops it
    // again at tick 1008. It grows the tip back and drops it three more
    // times, the last at tick 1275. By tick 1040, 2 s after the snow is
    // cleared, it has grown none of the fallen segments back.
    let branch: BTreeSet<[i32; 2]> = (15..=18).map(|x| [x, 10]).collect();
    let o = bed.plants.observe();
    let fell: Vec<PhysicsId> = o
        .tissues
        .iter()
        .filter(|t| t.organism == organism && t.role == Role::Wood && branch.contains(&t.cell))
        .map(|t| bed.wood.living[&t.id].entity)
        .collect();
    assert_eq!(fell.len(), 4);
    bed.command(Command::HeavySnow);
    let mut lost = Vec::new();
    for _ in 0..frames(3.0) {
        let before = living(&bed, Role::Wood);
        frame(&mut bed);
        let after = living(&bed, Role::Wood);
        let gone: BTreeSet<[i32; 2]> = before
            .keys()
            .filter(|c| !after.contains_key(*c))
            .copied()
            .collect();
        if !gone.is_empty() {
            lost.push((tick(&bed), gone));
        }
    }
    let tip = BTreeSet::from([[14, 10]]);
    assert_eq!(
        lost,
        [(968, branch.clone()), (970, tip.clone()), (1008, tip)]
    );
    let dead = |body: &PhysicsId| bed.wood.dead.iter().any(|d| d.segment.entity == *body);
    assert!(fell.iter().all(dead));
    bed.command(Command::HeavySnow);
    run(&mut bed, 2.0);
    assert_eq!(tick(&bed), 1040);
    let wood = living(&bed, Role::Wood);
    assert_eq!(wood.len(), 49);
    assert!(wood.contains_key(&[13, 10]));
    assert!(branch.iter().all(|c| !wood.contains_key(c)));

    // A drought: 140 ticks without water. A tissue short of water for 60
    // ticks loses a point of health a tick, and the lowest falls to 37.
    // Watered, each recovers 10 points a tick: 7 ticks later all are whole
    // and none is short. The broken branch lives on what it took with it
    // until tick 1141, when the last of its tissue dies.
    bed.command(Command::Water);
    let start = tick(&bed);
    let mut lowest = u16::MAX;
    let mut withered = None;
    while tick(&bed) < start + 140 {
        frame(&mut bed);
        lowest = lowest.min(health(&bed).0);
        if withered.is_none() && bed.wood.fallen.is_empty() {
            withered = Some(tick(&bed));
        }
    }
    assert_eq!((lowest, withered), (37, Some(1141)));
    bed.command(Command::Water);
    let start = tick(&bed);
    while health(&bed) != (100, 0) {
        frame(&mut bed);
        assert!(tick(&bed) < start + 40, "{:?}", health(&bed));
    }
    assert_eq!(tick(&bed) - start, 7);
    until(&mut bed, start + 40);

    // Shade over the crown's grass side for 40 ticks kills the seven needles
    // under it, though the lit needles feed the tree. The conifer drops nine
    // segments of wood that they leave bare, back to the stubs beside its
    // trunk, and the one it grows from a stub in the shade it drops again: it
    // ends the shade with 40. The needles on the other side live, as do its
    // roots, which need no light. Unshaded, it wins four bids to grow before
    // the bed is full at tick 1277: two of the seven needles grow back, and
    // two segments of wood, one of them at [14, 10], which it drops again.
    // From then on the bed holds all the tissue it can, much of it the young
    // trees', and in the 40 ticks it refuses the 99 more bids the conifer
    // makes to grow.
    bed.command(Command::Shade);
    while bed.shade_x > 15 {
        bed.command(Command::Left);
    }
    let lit = living(&bed, Role::Shoot);
    let left = |n: &BTreeMap<[i32; 2], u16>| n.keys().filter(|c| c[0] < TREE_ORIGIN[0]).count();
    let start = tick(&bed);
    let (mut wood, mut sprouted, mut dropped) = (living(&bed, Role::Wood), 0, 0);
    while tick(&bed) < start + 40 {
        frame(&mut bed);
        let now = living(&bed, Role::Wood);
        sprouted += now.keys().filter(|c| !wood.contains_key(*c)).count();
        dropped += wood.keys().filter(|c| !now.contains_key(*c)).count();
        wood = now;
    }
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
            [14, 19],
            [15, 15],
            [15, 17],
            [16, 13],
            [16, 15],
            [17, 13]
        ]
    );
    assert_eq!((left(&lit), left(&shaded)), (20, 20));
    assert_eq!(living(&bed, Role::Root).len(), 33);
    assert_eq!((dropped, sprouted, wood.len()), (10, 1, 40));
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
    assert_eq!((full, won, refused, other), (Some(1277), 4, 99, 0));
    let needles = living(&bed, Role::Shoot);
    let regrown: Vec<_> = died.iter().filter(|c| needles.contains_key(*c)).collect();
    assert_eq!(regrown, [&[13, 21], &[15, 17]]);
    let wood = living(&bed, Role::Wood);
    assert_eq!(wood.len(), 41);
    assert!(wood.contains_key(&[15, 16]) && !wood.contains_key(&[14, 10]));
    assert_eq!(tick(&bed), 1300);

    // A second drought kills it. Its tissues start to lose health 78 ticks
    // after the water stops, and the last of them dies 100 ticks later. Six
    // ticks before, it drops the needle on the tip of its lowest branch away
    // from the grass, which lies in shade, and the next tick the bare tip,
    // which falls. The rest of it dies standing: its wood stays, as dead
    // bodies hinged where they grew, and its roots' body stays anchored in the
    // root ball at all 33 anchors. The bed then holds 121 segments of dead
    // wood, the young trees' with its own. The plants hold none of its tissue,
    // so it pays no upkeep.
    bed.command(Command::Water);
    let start = tick(&bed);
    let wood = wood_bodies(&bed);
    // A body of its wood, living or dead, still hinged where it grew.
    let hinged = |bed: &TreeBed, body: &PhysicsId| {
        let living = bed.wood.living.values().find(|s| s.entity == *body);
        let dead = bed.wood.dead.iter().find(|d| d.segment.entity == *body);
        let segment = living.or(dead.map(|d| &d.segment));
        segment.is_some_and(|s| bed.world.connection(s.hinge()).is_some())
    };
    let (mut hurt, mut fell) = (None, None);
    while conifer(&bed).is_some() {
        frame(&mut bed);
        assert!(tick(&bed) < TREE_MAX_TICKS, "it lives on");
        if hurt.is_none() && conifer(&bed).is_some() && health(&bed).0 < 100 {
            hurt = Some(tick(&bed) - start);
        }
        if fell.is_none() && !wood.iter().all(|b| hinged(&bed, b)) {
            fell = Some(tick(&bed) - start);
        }
    }
    assert_eq!((hurt, fell, tick(&bed) - start), (Some(78), Some(173), 178));
    let o = bed.plants.observe();
    assert!(o.tissues.iter().all(|t| t.organism != organism));
    assert!(
        dead_turn(&bed, seed).abs() < 0.002,
        "{}",
        dead_turn(&bed, seed)
    );
    let dead_wood = |body: &&PhysicsId| bed.wood.dead.iter().any(|d| d.segment.entity == **body);
    assert_eq!(
        (
            wood.len(),
            wood.iter().filter(dead_wood).count(),
            wood.iter().filter(|b| hinged(&bed, b)).count()
        ),
        (41, 41, 40)
    );
    assert_eq!(bed.wood.dead.len(), 121);
    assert_eq!(bed.blocks()[1].anchors, 33);
    owned(&bed);
    // Watered, it never grows again, nor do the young trees, which the
    // drought killed with it.
    bed.command(Command::Water);
    run(&mut bed, 4.0);
    assert!(bed.grove.trees.is_empty());
    let o = bed.plants.observe();
    assert!(o.tissues.iter().all(|t| t.organism != organism));

    // A gale against the dead tree. The root ball, seven cells across and
    // eight deep, stands: it turns less than a tenth of a degree. All 33 of
    // the dead roots' anchors hold it, and on them the dead tree leans just
    // over half a degree. Its wood stays hinged where it grew, and no dead
    // wood breaks.
    let breaks = bed.wood.breaks;
    wind(&mut bed, "gale");
    let mut tipped = 0.0f32;
    for _ in 0..frames(12.0) {
        frame(&mut bed);
        tipped = tipped.max(bed.blocks()[1].angle.abs());
    }
    assert!(tipped.to_degrees() < 0.1, "{}", tipped.to_degrees());
    assert_eq!((bed.wood.pulls, bed.blocks()[1].anchors), (0, 33));
    let leaned = dead_turn(&bed, seed).abs().to_degrees();
    assert!(leaned > 0.5 && leaned < 0.6, "{leaned}");
    assert_eq!(wood.iter().filter(|b| hinged(&bed, b)).count(), 40);
    assert_eq!(bed.wood.breaks - breaks, 0);
    assert_eq!(bed.wood.dead.len(), 121);
    owned(&bed);
    // In the calm the dead tree stands up again.
    wind(&mut bed, "calm");
    run(&mut bed, 8.0);
    assert!(
        dead_turn(&bed, seed).abs() < 0.002,
        "{}",
        dead_turn(&bed, seed)
    );
    assert!(bed.blocks()[1].angle.abs() < 0.002, "{:?}", bed.blocks());
    assert_eq!(bed.wood.dead.len(), 121);

    // Planting again clears every body and joint the trees held.
    bed.command(Command::PlantTree);
    assert!(bed.wood.dead.is_empty() && bed.wood.dead_plates.is_empty());
    assert_eq!(bed.world.body_count(), fresh);
    assert_eq!(bed.world.joint_count(), 0);
    assert_eq!(bed.world.identity_fault(), None);
}
