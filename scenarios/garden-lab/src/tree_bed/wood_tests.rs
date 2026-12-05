//! The tree bed's physical wood. Held as it stood, the grown conifer sags
//! under its own weight and settles, snow bends a branch that springs back
//! when it clears, and heavy snow breaks the branch away to fall onto the
//! dirt. Growing on under light snow, the conifer thickens that branch near
//! the trunk, and heavy snow then breaks only what lies beyond. Growing on
//! in the calm once the wood has settled, the trees grow as they would at
//! rest while new wood is hinged where its parent hangs and old wood is
//! reshaped where it hangs;
//! wood they shed comes away with the motion it had, a tree that dies stands
//! as dead wood and holds the dead wood on it, the oldest dead wood is cleared
//! past the cap, and nothing of the bodies outlives replanting. A branch cut
//! away lives on its share of the stores where it lies until it dies. Cut
//! branches land on one another on the dirt. A bare tip under another plant
//! waits for it to give way, and drops no dead wood.
use super::*;

/// The grown conifer, its wood made physical.
fn grown() -> TreeBed {
    let mut bed = TreeBed::new(42);
    while bed.plants.observe().tick < 600 {
        bed.tick();
    }
    bed
}

/// Let the bed run for `seconds` of displayed updates, its trees growing at
/// its speed.
fn run(bed: &mut TreeBed, seconds: f32) {
    for _ in 0..(seconds / WOOD_DT).round() as u32 {
        bed.advance(Duration::from_secs_f32(WOOD_DT));
    }
}

/// Move the bodies alone for `seconds`, the trees' clock held, so that the
/// wood is measured as it stood.
fn hold(bed: &mut TreeBed, seconds: f32) {
    for _ in 0..(seconds / WOOD_DT).round() as u32 {
        bed.step_wood(WOOD_DT);
    }
}

/// Cut the wood at `cell` away, with all beyond it.
fn cut(bed: &mut TreeBed, cell: [i32; 2]) {
    let o = bed.plants.observe();
    bed.selected = o
        .tissues
        .iter()
        .position(|t| t.cell == cell && t.role == Role::Wood)
        .unwrap();
    bed.command(Command::CutBranch);
}

/// How far above the dirt each segment of dead wood lies, at its middle.
fn heights(bed: &TreeBed) -> Vec<f32> {
    let surface = bed.at([0, TOP_DIRT]).y + 0.5;
    bed.wood
        .dead
        .iter()
        .map(|d| bed.world.motion(d.segment.body()).unwrap().position.y - surface)
        .collect()
}

/// Which segments of dead wood pass through wood.
fn parting(bed: &TreeBed) -> Vec<bool> {
    bed.wood.dead.iter().map(|d| d.parting).collect()
}

/// The fastest any dead wood moves.
fn fastest(bed: &TreeBed) -> f32 {
    bed.wood
        .dead
        .iter()
        .map(|d| {
            bed.world
                .motion(d.segment.body())
                .unwrap()
                .linear_velocity
                .length()
        })
        .fold(0.0, f32::max)
}

/// The dead wood's tangles, each with its pieces.
pub(super) fn tangles(bed: &TreeBed) -> Vec<Vec<u64>> {
    bed.tangles().into_iter().map(|t| t.pieces).collect()
}

/// Whether any dead wood lies in the dead wood of another tangle.
pub(super) fn crossed(bed: &TreeBed) -> bool {
    let dead = &bed.wood.dead;
    let lying: Vec<wood::Lying> = dead
        .iter()
        .map(|d| bed.lying(&d.segment).unwrap())
        .collect();
    (0..dead.len()).any(|i| {
        (i + 1..dead.len())
            .any(|j| dead[i].tangle != dead[j].tangle && lying[i].overlaps(&lying[j]))
    })
}

fn hinge(bed: &TreeBed, cell: [i32; 2]) -> Hinge {
    *bed.hinges()
        .iter()
        .find(|h| h.cell == cell)
        .unwrap_or_else(|| panic!("no living wood at {cell:?}"))
}

/// The lowest branch toward the grass reaches from the trunk at x 12 out to
/// x 18 along row 10; the one away from it, thicker near the trunk, out to x 6.
const RIGHT_ROOT: [i32; 2] = [13, 10];
const RIGHT_TIP: [i32; 2] = [18, 10];
const LEFT_TIP: [i32; 2] = [6, 10];

/// The droop of a branch's tip over the last second of `seconds`: its least
/// and its most.
fn settle(bed: &mut TreeBed, seconds: f32, tip: [i32; 2]) -> (f32, f32) {
    hold(bed, seconds - 1.0);
    let (mut least, mut most) = (f32::MAX, f32::MIN);
    for _ in 0..(1.0 / WOOD_DT).round() as u32 {
        hold(bed, WOOD_DT);
        let droop = hinge(bed, tip).droop;
        least = least.min(droop);
        most = most.max(droop);
    }
    (least, most)
}

/// The bed's longest line of text, in characters.
fn longest_line(bed: &TreeBed) -> usize {
    bed.render_frame()
        .layers
        .into_iter()
        .flat_map(|l| l.primitives)
        .filter_map(|p| match p {
            RenderPrimitive::Text(t) => Some(t.text.chars().count()),
            _ => None,
        })
        .max()
        .unwrap()
}

/// Every point of the bed's drawing but its text.
fn shapes(bed: &TreeBed) -> Vec<RenderPoint> {
    bed.render_frame()
        .layers
        .into_iter()
        .flat_map(|l| l.primitives)
        .flat_map(|p| match p {
            RenderPrimitive::Circle(c) => vec![c.center],
            RenderPrimitive::Line(l) => vec![l.start, l.end],
            RenderPrimitive::Polygon(p) => p.points,
            RenderPrimitive::Text(_) => vec![],
        })
        .collect()
}

#[test]
fn physical_wood_sags_under_its_own_weight_and_settles() {
    let mut bed = grown();
    let o = bed.plants.observe();
    let wood = o
        .tissues
        .iter()
        .filter(|t| t.policy == tree::POLICY && t.role == Role::Wood)
        .count();
    let at_rest = shapes(&bed);
    bed.command(Command::PhysicalWood);
    assert!(bed.wood.physical);
    assert_eq!(bed.wood.living.len(), wood);
    assert_eq!(bed.hinges().len(), wood);
    // Built where it is drawn, it has not moved yet.
    let built = shapes(&bed);
    assert_eq!(built.len(), at_rest.len());
    for (a, b) in at_rest.iter().zip(&built) {
        assert!(
            (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4,
            "{a:?} drawn at {b:?}"
        );
    }

    let (least, most) = settle(&mut bed, 8.0, RIGHT_TIP);
    assert!(
        (0.15..0.3).contains(&least) && most - least < 0.01,
        "the lowest branch's tip droops {least}..{most}"
    );
    let root = hinge(&bed, RIGHT_ROOT);
    assert!(
        (0.25..0.4).contains(&root.utilization),
        "the lowest branch's root carries {}",
        root.utilization
    );
    let worst = bed
        .hinges()
        .iter()
        .map(|h| h.utilization)
        .fold(0.0, f32::max);
    assert!(worst < 0.5, "a hinge carries {worst} of its safe load");
    assert_eq!((bed.wood.breaks, bed.wood.dead.len()), (0, 0));
    assert!(
        bed.wood_summary()
            .starts_with(&format!("Wood on {wood} hinges, most loaded 0."))
    );
}

#[test]
fn light_snow_bends_a_branch_that_springs_back_when_it_clears() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    let (bare, _) = settle(&mut bed, 8.0, RIGHT_TIP);
    // With nothing selected but the first tissue, a root, snow lands on the
    // lowest branch's tip and builds up over a second.
    bed.command(Command::LightSnow);
    let snow = bed.wood.snow.unwrap();
    assert_eq!(hinge(&bed, RIGHT_TIP).tissue, snow.on);
    assert_eq!(snow.share(), 0.0);
    hold(&mut bed, SNOW_SECONDS);
    assert!(bed.wood.snow.unwrap().share() > 0.999);
    let (least, most) = settle(&mut bed, 6.0, RIGHT_TIP);
    assert!(
        (1.8 * bare..2.4 * bare).contains(&least) && most - least < 0.01,
        "under light snow the tip droops {least}..{most}, bare {bare}"
    );
    let root = hinge(&bed, RIGHT_ROOT).utilization;
    assert!((0.5..0.8).contains(&root), "the root carries {root}");
    assert!(bed.wood_summary().contains("snow light at [18, 10] |"));
    // Again clears it, and the branch springs back. Bodies sleep once they
    // have moved slower than 0.4 cells a second for 2 s, and the branch, its
    // swing all but spent, falls asleep at the end of one: it hangs within
    // 0.03 cells of where it hung bare.
    bed.command(Command::LightSnow);
    assert!(bed.wood.snow.is_none());
    let (least, most) = settle(&mut bed, 10.0, RIGHT_TIP);
    assert!(
        (least - bare).abs() < 0.03 && (most - bare).abs() < 0.03,
        "cleared, the tip droops {least}..{most}, bare {bare}"
    );
    assert_eq!(bed.wood.breaks, 0);
}

#[test]
fn the_same_snow_bends_a_thicker_branch_and_one_nearer_the_trunk_less() {
    // How far light snow on `on` adds to `tip`'s droop, settled.
    let added = |on: [i32; 2], tip: [i32; 2]| {
        let mut bed = grown();
        bed.command(Command::PhysicalWood);
        let (bare, _) = settle(&mut bed, 8.0, tip);
        let o = bed.plants.observe();
        bed.selected = o.tissues.iter().position(|t| t.cell == on).unwrap();
        bed.command(Command::LightSnow);
        assert_eq!(hinge(&bed, on).tissue, bed.wood.snow.unwrap().on);
        let (least, _) = settle(&mut bed, 8.0, tip);
        least - bare
    };
    let right = added(RIGHT_TIP, RIGHT_TIP);
    let left = added(LEFT_TIP, LEFT_TIP);
    let near = added(RIGHT_ROOT, RIGHT_TIP);
    assert!(left < 0.6 * right, "thicker {left}, thinner {right}");
    assert!(
        near < 0.1 * right,
        "near the trunk {near}, at the tip {right}"
    );
}

#[test]
fn heavy_snow_breaks_a_branch_that_falls_to_the_dirt() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 8.0);
    let living = bed.wood.living.len();
    let branch: Vec<[i32; 2]> = (13..=18).map(|x| [x, 10]).collect();
    let frame = |bed: &TreeBed| {
        bed.render_frame()
            .layers
            .into_iter()
            .flat_map(|l| l.primitives)
            .collect::<Vec<_>>()
    };
    let grey = |primitives: &[RenderPrimitive]| {
        primitives
            .iter()
            .filter(|p| matches!(p, RenderPrimitive::Polygon(p) if p.fill.as_ref().is_some_and(|f| f.color == DEAD)))
            .count()
    };
    let dead = grey(&frame(&bed));
    bed.command(Command::HeavySnow);
    let mut seconds = 0.0;
    let mut longest = 0;
    while bed.wood.breaks == 0 {
        hold(&mut bed, WOOD_DT);
        seconds += WOOD_DT;
        assert!(seconds < 2.0, "heavy snow broke nothing in 2 s");
        longest = longest.max(longest_line(&bed));
    }
    // The wood's summary is longest while snow builds up, and it shares the
    // light's line. A window 1280 pixels wide fits about 208 characters of
    // the bed's text, and later in a run that line's numbers have up to 16
    // more digits.
    assert!(longest <= 192, "a line of {longest} characters");
    // The branch's root broke, and all of it left the tree to live on as
    // fallen wood.
    assert_eq!(bed.wood.breaks, 1);
    assert_eq!(bed.wood.dead.len(), branch.len());
    assert_eq!(bed.wood.living.len(), living - branch.len());
    let o = bed.plants.observe();
    let tree = bed.grove.trees[0].organism(&o).unwrap();
    let own = o.tissues.iter().filter(|t| t.organism == tree);
    assert!(!own.into_iter().any(|t| branch.contains(&t.cell)));
    let fallen = bed.fallen();
    assert_eq!((fallen.len(), fallen[0].segments), (1, branch.len()));
    assert!(!bed.wood.snow.unwrap().fastened);
    assert!(bed.wood_summary().contains("snow heavy slid off |"));

    // It lands on the dirt, and the snow beside it, and they come to rest.
    hold(&mut bed, 4.0);
    let surface = bed.at([0, TOP_DIRT]).y + 0.5;
    for dead in &bed.wood.dead {
        let m = bed.world.motion(dead.segment.body()).unwrap();
        assert!(
            m.position.y > surface && m.position.y < surface + 1.0,
            "dead wood at {:?} above the dirt at {surface}",
            m.position
        );
        assert!(m.linear_velocity.length() < 0.05, "still moving: {m:?}");
    }
    let snow = bed.world.motion(bed.wood.snow.unwrap().body()).unwrap();
    assert!(
        snow.position.y > surface && snow.position.y < surface + 0.5,
        "the snow at {:?}",
        snow.position
    );
    assert!(
        snow.linear_velocity.length() < 0.05,
        "the snow moves: {snow:?}"
    );
    // Fallen, it lives on while the trees' clock is held, so none of it is
    // drawn grey.
    assert_eq!(grey(&frame(&bed)), dead);
    assert_eq!(bed.wood.breaks, 1);
}

#[test]
fn under_light_snow_the_branch_thickens_near_the_trunk_and_heavy_snow_breaks_it_beyond() {
    // Light snow on the lowest branch's tip, with the trees growing on at the
    // bed's speed for five seconds, the conifer strained from `strain`.
    let snowed = |strain: u16| {
        let mut bed = grown();
        bed.brain.strain = strain;
        bed.command(Command::PhysicalWood);
        hold(&mut bed, 8.0);
        bed.command(Command::LightSnow);
        hold(&mut bed, SNOW_SECONDS + 4.0);
        let root = hinge(&bed, RIGHT_ROOT).utilization;
        assert!((0.5..0.8).contains(&root), "the root carries {root}");
        run(&mut bed, 5.0);
        bed
    };
    let size = |bed: &TreeBed, cell: [i32; 2]| {
        let o = bed.plants.observe();
        let t = o
            .tissues
            .iter()
            .find(|t| t.cell == cell && t.role == Role::Wood);
        t.unwrap().size
    };
    let most = |bed: &TreeBed| {
        bed.hinges()
            .iter()
            .map(|h| h.utilization)
            .fold(0.0, f32::max)
    };
    // Its root's hinge carries more than half its safe load. A conifer that
    // no load strains leaves it as it grew.
    let unstrained = snowed(u16::MAX);
    assert_eq!(size(&unstrained, RIGHT_ROOT), 2);
    assert!(hinge(&unstrained, RIGHT_ROOT).utilization > 0.5);
    // From half its safe load, the default, it is strained, and the branch
    // thickens near the trunk until no hinge carries half its safe load.
    let mut bed = snowed(Conifer::default().strain);
    assert_eq!([size(&bed, RIGHT_ROOT), size(&bed, [14, 10])], [3, 3]);
    assert!(most(&bed) < 0.5, "a hinge carries {}", most(&bed));

    // The light snow cleared and heavy snow laid on the tip, the branch
    // breaks within two seconds beyond the wood that thickened, which stays.
    bed.command(Command::LightSnow);
    hold(&mut bed, 6.0);
    bed.command(Command::HeavySnow);
    let mut seconds = 0.0;
    while bed.wood.breaks == 0 {
        hold(&mut bed, WOOD_DT);
        seconds += WOOD_DT;
        assert!(seconds < 2.0, "heavy snow broke nothing in 2 s");
    }
    let o = bed.plants.observe();
    let tree = bed.grove.trees[0].organism(&o).unwrap();
    let standing: Vec<[i32; 2]> = (13..=18)
        .map(|x| [x, 10])
        .filter(|&c| {
            o.tissues
                .iter()
                .any(|t| t.organism == tree && t.cell == c && t.role == Role::Wood)
        })
        .collect();
    assert_eq!(standing, [RIGHT_ROOT, [14, 10]]);
    assert_eq!((bed.wood.breaks, bed.wood.dead.len()), (1, 4));
}

#[test]
fn a_cut_drops_physical_wood_and_resting_wood_grows_again_without_leftovers() {
    let mut bed = grown();
    let bodies = bed.world.body_count();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 2.0);
    let living = bed.wood.living.len();
    bed.command(Command::CutBranch);
    assert_eq!((bed.cuts, bed.wood.breaks), (1, 0));
    assert_eq!(bed.wood.dead.len(), 6);
    assert_eq!(bed.wood.living.len(), living - 6);
    hold(&mut bed, 3.0);
    let lying: Vec<Vec2> = bed
        .wood
        .dead
        .iter()
        .map(|f| bed.world.motion(f.segment.body()).unwrap().position)
        .collect();
    assert!(lying.iter().all(|p| p.y < bed.at([0, TOP_DIRT]).y + 1.5));

    // Resting the wood takes its living bodies away, and the tree grows on
    // as its cells stand. The dead wood stays where it lies.
    let tick = bed.plants.observe().tick;
    bed.command(Command::PhysicalWood);
    assert!(!bed.wood.physical && bed.wood.living.is_empty());
    assert_eq!(bed.world.body_count(), bodies + 6);
    run(&mut bed, 1.0);
    assert!(bed.plants.observe().tick > tick);
    assert_eq!(bed.wood.dead.len(), 6);
    assert!(bed.wood_summary().starts_with("Wood at rest"));

    // Replanted, the bed keeps none of it.
    bed.command(Command::LightSnow);
    assert!(bed.wood.physical && bed.wood.snow.is_some());
    bed.command(Command::PlantTree);
    assert!(!bed.wood.physical && bed.wood.snow.is_none());
    assert!(bed.wood.living.is_empty() && bed.wood.dead.is_empty());
    assert_eq!(bed.world.body_count(), bodies);
}

/// Every tissue's stores together, or the stores of one organism's.
fn stores(o: &plants::Observation, organism: Option<u64>) -> [u64; 3] {
    let mut total = [0; 3];
    for t in (o.tissues.iter()).filter(|t| organism.is_none_or(|o| t.organism == o)) {
        for (sum, store) in total.iter_mut().zip(t.stores) {
            *sum += store;
        }
    }
    total
}

#[test]
fn a_branch_cut_away_lives_on_its_share_of_the_stores_until_it_dies() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 2.0);
    let o = bed.plants.observe();
    let (total, loss) = (stores(&o, None), o.ledger.loss);
    // The branch's two needles, and the light they take in on it.
    let needles = [[17, 11], [18, 11]];
    let light = |bed: &TreeBed| {
        let o = bed.plants.observe();
        needles.map(|cell| {
            let t = o.tissues.iter().find(|t| t.cell == cell).unwrap();
            bed.exposure[&t.id].light
        })
    };
    assert_eq!(light(&bed), [450, 1000]);
    let grey_before = grey(&bed);

    // Cut, it leaves the tree as an organism of its own, with its share of
    // the stores: none is lost or made.
    bed.command(Command::CutBranch);
    let o = bed.plants.observe();
    assert_eq!((stores(&o, None), o.ledger.loss), (total, loss));
    let fallen = bed.fallen();
    assert_eq!(fallen.len(), 1);
    let f = fallen[0].clone();
    assert_eq!((f.segments, f.tissues, f.living), (6, 9, 9));
    assert_eq!(f.stores, [332, 324, 324]);
    assert!(!bed.grove.owners(&o).contains_key(&f.organism));
    assert!(!o.parents.contains_key(&f.organism));
    // It lands, and each of its tissues lies where its body lies.
    hold(&mut bed, 3.0);
    let surface = bed.at([0, TOP_DIRT]).y + 0.5;
    let places = bed.fallen_places(&bed.plants.observe());
    assert_eq!(places.len(), 9);
    assert!(places.values().all(|p| p.y < surface + 1.5), "{places:?}");
    assert_eq!(grey(&bed), grey_before);

    // With the clock running, it pays its upkeep from its share, and no
    // brain grows it. With no roots, it runs out of water in 14 ticks, its
    // needles take in less light where they lie, and 160 ticks later, short
    // all that time, it has all died.
    let start = bed.plants.observe().tick;
    let (mut dry, mut lying) = (None, None);
    let died = loop {
        run(&mut bed, WOOD_DT);
        let tick = bed.plants.observe().tick - start;
        let Some(f) = bed.fallen().first().cloned() else {
            break tick;
        };
        assert!(tick < 174, "it lives past tick {tick}");
        assert!(f.tissues == 9 && f.segments == 6, "{f:?}");
        if dry.is_none() && f.stores[1] == 0 {
            dry = Some(tick);
        }
        if tick == 20 {
            lying.get_or_insert_with(|| light(&bed));
        }
    };
    assert_eq!((dry, lying, died), (Some(14), Some([72, 270]), 174));
    // Dead, its tissue leaves the plants, and it is dead wood where it lies,
    // drawn grey.
    let o = bed.plants.observe();
    assert!(!o.tissues.iter().any(|t| t.organism == f.organism));
    assert_eq!(bed.wood.dead.len(), 6);
    assert!(bed.wood.dead.iter().all(|d| d.fallen.is_none()));
    assert!(bed.wood.fallen.is_empty());
    assert!(grey(&bed) > grey_before + 6);
}

/// Where a segment's ends are, as its body now lies: the end it grew from,
/// and its own.
fn ends(bed: &TreeBed, segment: &Segment) -> (Vec2, Vec2) {
    let m = bed.world.motion(segment.body()).unwrap();
    let half = Vec2::new(0.0, 0.5 * segment.length).rotate_radians(m.angle);
    (m.position - half, m.position + half)
}

/// Where living wood should start: the end of the wood it is hinged to, or
/// for a trunk's foot where its tree's roots have carried the cell it grew
/// from.
fn anchor(bed: &TreeBed, o: &plants::Observation, id: u64) -> Vec2 {
    match bed.wood.living[&id].parent {
        Some(p) => ends(bed, &bed.wood.living[&p]).1,
        None => {
            let p = o.connections.iter().find(|&&(_, c)| c == id).unwrap().0;
            let seed = o.tissues.iter().find(|t| t.id == p).unwrap();
            let at = bed.at(seed.cell);
            bed.plate_moved(&bed.wood.plates[&seed.organism])
                .map_or(at, |m| m.apply(at))
        }
    }
}

/// What a wood tissue's segment weighs: a square beam of wood as wide as it
/// and as long, with the needles and cones that grow on it.
fn weight(o: &plants::Observation, id: u64, segment: &Segment) -> f32 {
    let own = engine_material::WOOD.density * segment.width * segment.width * segment.length;
    let on: f32 = o
        .connections
        .iter()
        .filter(|&&(p, _)| p == id)
        .map(|&(_, c)| o.tissues.iter().find(|t| t.id == c).unwrap())
        .map(|c| match c.role {
            Role::Shoot => NEEDLE_MASS * f32::from(c.size),
            Role::Cone => CONE_MASS * f32::from(c.size),
            _ => 0.0,
        })
        .sum();
    own + on
}

fn grey(bed: &TreeBed) -> usize {
    bed.render_frame()
        .layers
        .into_iter()
        .flat_map(|l| l.primitives)
        .filter(|p| matches!(p, RenderPrimitive::Polygon(p) if p.fill.as_ref().is_some_and(|f| f.color == DEAD)))
        .count()
}

#[test]
fn the_trees_grow_on_while_their_wood_hangs_as_they_would_at_rest() {
    let mut bed = grown();
    let mut twin = grown();
    bed.command(Command::PhysicalWood);
    // Its first swing strains the lowest branch's root, which the conifer
    // would thicken. Settled, no hinge or anchor in the calm is strained.
    hold(&mut bed, 8.0);
    let mut grown_so_far = 0;
    for _ in 0..(30.0 / WOOD_DT).round() as u32 {
        bed.advance(Duration::from_secs_f32(WOOD_DT));
        if bed.wood.work.grown == grown_so_far {
            continue;
        }
        grown_so_far = bed.wood.work.grown;
        // Before the next step, new wood starts where the wood it grew on
        // now ends, at rest on its hinge, moving as that wood moves there.
        let o = bed.plants.observe();
        for (&id, segment) in &bed.wood.living {
            let state = bed.world.connection(segment.hinge()).unwrap();
            if state.load != Default::default() {
                continue;
            }
            let (start, _) = ends(&bed, segment);
            let gap = (start - anchor(&bed, &o, id)).length();
            assert!(gap < 1e-4, "new wood {id} starts {gap} from its anchor");
            let turn = state.deflection.unwrap();
            assert!(turn.abs() < 1e-6, "new wood {id} turned {turn}");
            if let Some(p) = segment.parent {
                let carrier = bed.wood.living[&p].body();
                let at = bed.world.motion(segment.body()).unwrap().position;
                let (own, parent) = (
                    bed.world.velocity_at_point(segment.body(), at).unwrap(),
                    bed.world.velocity_at_point(carrier, at).unwrap(),
                );
                assert!((own - parent).length() < 1e-4, "{own:?} on {parent:?}");
            }
        }
    }
    let o = bed.plants.observe();
    assert!(o.tick > 1050, "{}", o.tick);
    let work = bed.wood.work;
    assert!(work.grown > 20 && work.reshaped > 100, "{work:?}");
    assert_eq!((work.died, work.refused, bed.wood.breaks), (0, 0, 0));

    // Its bodies keep step with its tissues: one segment for each piece of
    // wood, as wide as its wood and as heavy as it and what grows on it, on
    // a hinge of its own width, holding together where they join.
    let wood: BTreeSet<u64> = o
        .tissues
        .iter()
        .filter(|t| t.policy == tree::POLICY && t.role == Role::Wood)
        .map(|t| t.id)
        .collect();
    assert_eq!(
        bed.wood.living.keys().copied().collect::<BTreeSet<_>>(),
        wood
    );
    for (&id, segment) in &bed.wood.living {
        let t = o.tissues.iter().find(|t| t.id == id).unwrap();
        assert_eq!(segment.width, 0.5 * f32::from(t.size).sqrt());
        let mass = bed.world.body_mass(segment.body()).unwrap();
        let expected = weight(&o, id, segment);
        assert!(
            (mass - expected).abs() < 1e-4 * expected,
            "{id}: {mass} for {expected}"
        );
        let state = bed.world.connection(segment.hinge()).unwrap();
        let beam = state.connection.beam();
        assert_eq!(
            [beam.thickness, beam.height, beam.length],
            [segment.width, segment.width, segment.length]
        );
        assert!(state.load.utilization < 1.0, "{id}: {state:?}");
        let gap = (ends(&bed, segment).0 - anchor(&bed, &o, id)).length();
        assert!(gap < 0.02, "wood {id} parted {gap} from its anchor");
    }
    // A hinge for each piece of wood, and an anchor for each root of a tree
    // that has wood: a seed that has not sprouted holds nothing up.
    let sprouted: BTreeSet<u64> = o
        .tissues
        .iter()
        .filter(|t| wood.contains(&t.id))
        .map(|t| t.organism)
        .collect();
    let roots = o
        .tissues
        .iter()
        .filter(|t| t.role == Role::Root && sprouted.contains(&t.organism))
        .count();
    assert_eq!(bed.anchors().len(), roots);
    assert_eq!(bed.world.joint_count(), wood.len() + roots);
    assert_eq!(bed.world.identity_fault(), None);
    // Its lowest branch still hangs: nothing set it back upright.
    let droop = hinge(&bed, RIGHT_TIP).droop;
    assert!(droop > 0.15, "the lowest branch's tip droops {droop}");

    // Light passes living wood, whose tissues shade at their cells, and no
    // hinge or anchor was strained, so the trees grew as they would have at
    // rest.
    while twin.plants.observe().tick < o.tick {
        twin.tick();
    }
    assert_eq!(twin.plants.observe(), o);
}

#[test]
fn thickened_wood_keeps_the_rest_its_hinge_was_joined_at() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 8.0);
    // The trees' clock alone, so that only growth moves anything.
    let turns = |bed: &TreeBed| -> BTreeMap<u64, f32> {
        bed.wood
            .living
            .iter()
            .map(|(&id, s)| {
                (
                    id,
                    bed.world.connection(s.hinge()).unwrap().deflection.unwrap(),
                )
            })
            .collect()
    };
    let mut thickened = Vec::new();
    while thickened.is_empty() {
        let (widths, before) = (
            bed.wood
                .living
                .iter()
                .map(|(&id, s)| (id, s.width))
                .collect::<BTreeMap<_, _>>(),
            turns(&bed),
        );
        bed.tick();
        let after = turns(&bed);
        for (id, width) in widths {
            let segment = bed.wood.living[&id];
            if segment.width == width {
                continue;
            }
            thickened.push(id);
            // The same turn from the same rest, on a wider beam.
            assert_eq!(after[&id], before[&id], "wood {id}");
            let beam = bed
                .world
                .connection(segment.hinge())
                .unwrap()
                .connection
                .beam();
            assert_eq!(beam.thickness, segment.width);
            assert!(segment.width > width);
        }
        assert!(bed.plants.observe().tick < 650, "nothing thickened");
    }
    // Settled again, the thicker wood hangs no lower than before: it springs
    // up toward the rest it was joined at, not from where it hung.
    let droops = |bed: &TreeBed| -> BTreeMap<u64, f32> {
        bed.hinges().iter().map(|h| (h.tissue, h.droop)).collect()
    };
    let hung = droops(&bed);
    hold(&mut bed, 8.0);
    let settled = droops(&bed);
    for id in &thickened {
        assert!(
            settled[id] < hung[id] + 0.01,
            "wood {id} dropped from {} to {}",
            hung[id],
            settled[id]
        );
    }
}

#[test]
fn wood_the_tree_sheds_comes_away_with_the_motion_it_had() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 0.3);
    // The runtime drops the branch above the lowest on the grass's side at a
    // boundary, as a tree's shed does, while the branches swing down.
    let before = bed.plants.observe();
    let base = before
        .tissues
        .iter()
        .find(|t| t.cell == [13, 12])
        .unwrap()
        .id;
    let branch = beyond(&before, base);
    let wood: Vec<u64> = branch
        .iter()
        .copied()
        .filter(|id| bed.wood.living.contains_key(id))
        .collect();
    assert_eq!(wood.len(), 5);
    let motions: BTreeMap<PhysicsId, BodyMotion> = wood
        .iter()
        .map(|id| {
            let segment = bed.wood.living[id];
            (segment.entity, bed.world.motion(segment.body()).unwrap())
        })
        .collect();
    let falling = motions
        .values()
        .map(|m| m.linear_velocity.length())
        .fold(0.0, f32::max);
    assert!(falling > 0.1, "the branch is still: {falling}");
    let (grey_before, bodies) = (grey(&bed), bed.world.body_count());
    bed.plants.remove_many(&branch).unwrap();
    bed.sync_wood(&before);

    // The same bodies, as they moved, come away from the trunk and hold
    // together, drawn grey; the tree keeps none of its tissue or stores.
    assert_eq!(bed.wood.work.died, 5);
    assert_eq!(bed.world.body_count(), bodies);
    let dead: Vec<Segment> = bed.wood.dead.iter().map(|d| d.segment).collect();
    for segment in &dead {
        assert_eq!(
            bed.world.motion(segment.body()).unwrap(),
            motions[&segment.entity]
        );
    }
    let parted: Vec<bool> = dead
        .iter()
        .map(|s| bed.world.connection(s.hinge()).is_none())
        .collect();
    assert_eq!(parted, [true, false, false, false, false]);
    // Its wood and the needles on it.
    assert!(
        grey(&bed) > grey_before + 10,
        "{} after {grey_before}",
        grey(&bed)
    );
    let o = bed.plants.observe();
    assert!(!o.tissues.iter().any(|t| branch.contains(&t.id)));

    // It lands on the lowest branch, two cells below, which holds it.
    hold(&mut bed, 8.0);
    assert_eq!(bed.wood.breaks, 0);
    for (segment, height) in dead.iter().zip(heights(&bed)) {
        assert!((2.5..3.6).contains(&height), "shed wood {height} up");
        let m = bed.world.motion(segment.body()).unwrap();
        assert!(m.linear_velocity.length() < 0.1, "still moving: {m:?}");
    }
}

#[test]
fn a_tree_that_dies_stands_as_dead_wood_until_its_wood_is_cleared() {
    let mut bed = grown();
    let bodies = bed.world.body_count();
    bed.command(Command::PhysicalWood);
    // Without water the grove dies, and its trees are cleared away. Each
    // segment of wood that lived as it died, the young trees' with the
    // conifer's.
    let mut grove: BTreeMap<u64, Segment> = bed.wood.living.clone();
    bed.command(Command::Water);
    bed.speed = MAX_SPEED;
    while bed.grove.trees.iter().any(|t| t.origin == TREE_ORIGIN) {
        run(&mut bed, 1.0);
        grove.extend(bed.wood.living.iter().map(|(&id, &s)| (id, s)));
        assert!(
            bed.plants.observe().tick < 1200,
            "the conifer outlived the drought"
        );
    }
    let o = bed.plants.observe();
    assert!(!o.tissues.iter().any(|t| grove.contains_key(&t.id)));

    // Its wood stands where it died: the same bodies, on their hinges, the
    // trunk's foot still on the dirt, drawn grey.
    let dead: BTreeMap<PhysicsId, Segment> = bed
        .wood
        .dead
        .iter()
        .map(|d| (d.segment.entity, d.segment))
        .collect();
    assert_eq!(
        dead.keys().copied().collect::<BTreeSet<_>>(),
        grove.values().map(|s| s.entity).collect::<BTreeSet<_>>()
    );
    assert!(
        dead.values()
            .all(|s| bed.world.connection(s.hinge()).is_some())
    );
    assert_eq!(bed.world.identity_fault(), None);
    let standing: Vec<Vec2> = dead
        .values()
        .map(|s| bed.world.motion(s.body()).unwrap().position)
        .collect();
    assert!(grey(&bed) >= dead.len());
    hold(&mut bed, 5.0);
    assert_eq!(bed.wood.breaks, 0);
    for (s, at) in dead.values().zip(&standing) {
        let now = bed.world.motion(s.body()).unwrap().position;
        assert!(
            (now - *at).length() < 0.05,
            "dead wood moved from {at:?} to {now:?}"
        );
    }
    assert!(bed.wood.living.is_empty());
    assert_eq!(
        bed.wood_summary(),
        format!(
            "Wood physical, none living | snow none | dead {}/{MAX_DEAD} | breaks 0",
            dead.len()
        )
    );

    // Replanted, the bed keeps none of it.
    bed.command(Command::PlantTree);
    assert!(bed.wood.dead.is_empty());
    assert_eq!(bed.world.body_count(), bodies);
}

#[test]
fn a_tree_that_dies_holds_the_dead_wood_on_it() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 6.0);
    // The second tier's branch toward the grass, cut away beyond its first
    // two segments, lands on the lowest branch, two cells below, clear of
    // all living wood.
    cut(&mut bed, [15, 12]);
    hold(&mut bed, 8.0);
    assert_eq!(parting(&bed), [false; 3]);
    let held = heights(&bed);
    assert!(held.iter().all(|h| (2.5..3.6).contains(h)), "{held:?}");
    // Without water the grove dies standing. The cut wood lies on the dead
    // branch as it lay on the living one, since dead wood is solid to dead
    // wood it does not lie in.
    bed.command(Command::Water);
    bed.speed = MAX_SPEED;
    while bed.grove.trees.iter().any(|t| t.origin == TREE_ORIGIN) {
        run(&mut bed, 1.0);
    }
    hold(&mut bed, 5.0);
    assert!(bed.wood.living.is_empty());
    for (now, was) in heights(&bed).into_iter().zip(held) {
        assert!((now - was).abs() < 0.1, "cut wood {was} up moved to {now}");
    }
    assert!(tangles(&bed).iter().all(|pieces| pieces.len() == 1));
    assert!(!crossed(&bed));
}

#[test]
fn past_the_cap_the_wood_that_died_first_is_cleared() {
    let mut bed = grown();
    let bodies = bed.world.body_count();
    bed.wood.max_dead = 10;
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 1.0);
    let living = bed.wood.living.len();
    let joints = bed.world.joint_count();
    // The lowest branch toward the grass, then the one across from it, six
    // segments each.
    bed.command(Command::CutBranch);
    let first: Vec<PhysicsId> = bed.wood.dead.iter().map(|d| d.segment.entity).collect();
    assert_eq!(first.len(), 6);
    let fell = bed.fallen()[0].organism;
    let o = bed.plants.observe();
    bed.selected = o.tissues.iter().position(|t| t.cell == [11, 10]).unwrap();
    bed.command(Command::CutBranch);
    assert_eq!(bed.wood.dead.len(), 6);
    assert!(
        bed.wood
            .dead
            .iter()
            .all(|d| !first.contains(&d.segment.entity))
    );
    assert_eq!((bed.wood.work.died, bed.wood.work.cleared), (12, 6));
    // The living wood and the trees' roots, less the cleared branch.
    assert_eq!(
        bed.world.body_count(),
        bodies + living + bed.wood.plates.len() - 6
    );
    // Each cut took a branch's root hinge, and the cleared branch took the
    // five within it, with nothing it named left behind.
    assert_eq!(bed.world.joint_count(), joints - 7);
    assert_eq!(bed.world.identity_fault(), None);
    // The cleared branch's tissues left the plants with it, and the second
    // branch lives on.
    let o = bed.plants.observe();
    assert!(!o.tissues.iter().any(|t| t.organism == fell));
    let fallen = bed.fallen();
    assert_eq!((fallen.len(), fallen[0].segments), (1, 6));
    assert!(bed.wood_summary().contains("| dead 6/10 (6 living) |"));
}

#[test]
fn living_wood_stops_what_falls_on_it_and_holds_it_or_breaks() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 6.0);
    let (joints, living) = (bed.world.joint_count(), bed.wood.living.len());
    let second = hinge(&bed, [13, 12]).utilization;
    let lowest = hinge(&bed, [13, 10]).utilization;

    // The third tier's branch, cut away, lands on the second's, two cells
    // below it, which holds it and carries more for it.
    cut(&mut bed, [13, 14]);
    assert_eq!(bed.wood.dead.len(), 4);
    hold(&mut bed, 8.0);
    assert_eq!(bed.wood.breaks, 0);
    for height in heights(&bed) {
        assert!((4.6..5.8).contains(&height), "cut wood {height} up");
    }
    assert!(fastest(&bed) < 0.1);
    let carrying = hinge(&bed, [13, 12]).utilization;
    assert!(
        carrying > 1.3 * second && carrying < 0.5,
        "{carrying} after {second}"
    );
    assert!((hinge(&bed, [13, 10]).utilization - lowest).abs() < 0.02);

    // Cut away in turn, the second tier's branch drops with what it carried
    // onto the lowest, which breaks under them, and all of it lies on the
    // dirt. The third tier's first segment hangs in the trunk, where it lies
    // in the second tier's first two, and the two pieces lie in the lowest
    // where it breaks, so the three pass through one another as one tangle.
    cut(&mut bed, [13, 12]);
    assert_eq!(bed.wood.dead.len(), 9);
    assert_eq!(tangles(&bed), [[0, 1]]);
    let mut peak: f32 = 0.0;
    for _ in 0..(10.0 / WOOD_DT) as u32 {
        bed.step_wood(WOOD_DT);
        if let Some(h) = bed.hinges().iter().find(|h| h.cell == [13, 10]) {
            peak = peak.max(h.utilization);
        }
    }
    assert!(peak > 1.0, "the lowest branch carried {peak}");
    assert_eq!(bed.wood.breaks, 1);
    assert_eq!(bed.wood.dead.len(), 15);
    assert_eq!(bed.wood.living.len(), living - 15);
    assert_eq!(tangles(&bed), [[0, 1, 2]]);
    for height in heights(&bed) {
        assert!(height < 0.7, "dead wood {height} up");
    }
    assert!(fastest(&bed) < 0.05);
    // Each cut and the break took one hinge, with nothing left behind.
    assert_eq!(bed.world.joint_count(), joints - 3);
    assert_eq!(bed.world.identity_fault(), None);
}

#[test]
fn cut_branches_land_on_one_another_on_the_dirt() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 6.0);
    // The three lowest branches toward the grass, cut away from the lowest
    // up. The lowest lands on the dirt, and each after it on the one before,
    // which it does not lie in, a segment's width higher. Each is a piece and
    // a tangle of its own, and none lies in another.
    for (cell, segments) in [([13, 10], 6), ([13, 12], 5), ([13, 14], 4)] {
        let first = bed.wood.dead.len();
        cut(&mut bed, cell);
        assert_eq!(bed.wood.dead.len() - first, segments);
        hold(&mut bed, 8.0);
    }
    let tangles = bed.tangles();
    let pieces: Vec<_> = tangles
        .iter()
        .map(|t| (t.pieces.clone(), t.segments))
        .collect();
    assert_eq!(pieces, [(vec![0], 6), (vec![1], 5), (vec![2], 4)]);
    let lowest: Vec<f32> = tangles.iter().map(|t| t.lowest).collect();
    assert!(lowest[0] < 0.4, "{lowest:?}");
    assert!(lowest.windows(2).all(|w| w[1] > w[0] + 0.6), "{lowest:?}");
    assert!(!crossed(&bed));
    // The pile rests: in 20 s none of its segments moves at all.
    let lying = |bed: &TreeBed| -> Vec<Vec2> {
        let dead = bed.wood.dead.iter();
        dead.map(|d| bed.world.motion(d.segment.body()).unwrap().position)
            .collect()
    };
    let settled = lying(&bed);
    hold(&mut bed, 20.0);
    assert_eq!(lying(&bed), settled);
    assert_eq!(bed.wood.breaks, 0);
}

#[test]
fn dead_wood_passes_through_the_living_wood_it_lies_in_until_it_is_clear() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 6.0);

    // A cut branch lies in the trunk it grew from. The next step finds all
    // but its first segment clear of living wood, and none is thrown: they
    // start to fall, none faster than twice what a step of falling gives it.
    cut(&mut bed, [13, 12]);
    assert_eq!(parting(&bed), [true; 5]);
    bed.step_wood(WOOD_DT);
    assert_eq!(parting(&bed), [true, false, false, false, false]);
    let falling = engine_rapier::SURFACE_GRAVITY * WOOD_DT;
    assert!(fastest(&bed) < 2.0 * falling, "thrown at {}", fastest(&bed));
    // The lowest branch catches the rest, and the first hangs on in the
    // trunk.
    hold(&mut bed, 8.0);
    assert_eq!(parting(&bed), [true, false, false, false, false]);
    assert!(heights(&bed).iter().all(|h| *h > 2.5));

    // At rest the living wood leaves the world. Nothing holds the dead wood
    // up or lies in its way, and it falls to the dirt.
    bed.command(Command::PhysicalWood);
    bed.step_wood(WOOD_DT);
    assert_eq!(parting(&bed), [false; 5]);
    hold(&mut bed, 6.0);
    assert!(heights(&bed).iter().all(|h| *h < 0.7));
    assert!(fastest(&bed) < 0.01);
    let lying: Vec<Vec2> = bed
        .wood
        .dead
        .iter()
        .map(|d| bed.world.motion(d.segment.body()).unwrap().position)
        .collect();

    // Physical again, the trunk is built where the first segment lies. That
    // segment passes through wood again, with at most the one beside it, and
    // is not thrown from the trunk.
    bed.command(Command::PhysicalWood);
    let rebuilt = parting(&bed);
    assert!(rebuilt[0] && !rebuilt[2..].contains(&true), "{rebuilt:?}");
    hold(&mut bed, 2.0);
    assert_eq!(bed.wood.breaks, 0);
    for (dead, was) in bed.wood.dead.iter().zip(&lying) {
        let m = bed.world.motion(dead.segment.body()).unwrap();
        assert!(
            (m.position - *was).length() < 0.05,
            "moved to {:?}",
            m.position
        );
    }
    assert_eq!(bed.world.identity_fault(), None);
}

#[test]
fn snow_that_slides_off_cut_wood_lands_on_the_branch_below() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 6.0);
    let second = hinge(&bed, [11, 12]).utilization;
    // Light snow on the tip of the third tier's branch away from the grass.
    let o = bed.plants.observe();
    bed.selected = o.tissues.iter().position(|t| t.cell == [8, 14]).unwrap();
    bed.command(Command::LightSnow);
    hold(&mut bed, 6.0);
    assert!(bed.wood.snow.is_some_and(|s| s.fastened && !s.parting));

    // The branch is cut away. Its snow slides off, passing through wood
    // until it is clear, and comes to rest on the branch's tip, which lies on
    // the second tier's branch. That holds both.
    cut(&mut bed, [11, 14]);
    assert!(bed.wood.snow.is_some_and(|s| !s.fastened && s.parting));
    hold(&mut bed, 8.0);
    let snow = bed.wood.snow.unwrap();
    assert!(!snow.fastened && !snow.parting);
    let m = bed.world.motion(snow.body()).unwrap();
    let up = m.position.y - (bed.at([0, TOP_DIRT]).y + 0.5);
    assert!((5.2..5.8).contains(&up), "snow {up} up");
    assert!(m.linear_velocity.length() < 0.1, "still moving: {m:?}");
    assert_eq!(bed.wood.breaks, 0);
    let carrying = hinge(&bed, [11, 12]).utilization;
    assert!(
        carrying > 2.0 * second && carrying < 0.5,
        "{carrying} after {second}"
    );
    assert!(bed.wood_summary().contains("snow light slid off |"));
}

#[test]
fn living_wood_that_comes_loose_lands_on_the_dirt() {
    let mut bed = grown();
    bed.command(Command::PhysicalWood);
    hold(&mut bed, 6.0);
    // The lowest branch's root hinge is taken away by hand, as nothing in
    // the bed yet does: its wood lives on and falls.
    let o = bed.plants.observe();
    let root = o.tissues.iter().find(|t| t.cell == [13, 10]).unwrap().id;
    let branch: Vec<Segment> = beyond(&o, root)
        .iter()
        .filter_map(|id| bed.wood.living.get(id).copied())
        .collect();
    assert_eq!(branch.len(), 6);
    assert!(bed.world.remove_connection(branch[0].hinge()));
    hold(&mut bed, 6.0);
    // It lies on the dirt, not under it, and its first segment in the trunk
    // it passes through.
    let surface = bed.at([0, TOP_DIRT]).y + 0.5;
    for segment in &branch {
        let m = bed.world.motion(segment.body()).unwrap();
        let up = m.position.y - surface;
        assert!((0.1..0.7).contains(&up), "living wood {up} up");
        assert!(m.linear_velocity.length() < 0.05, "still moving: {m:?}");
    }
    assert_eq!((bed.wood.breaks, bed.wood.dead.len()), (0, 0));
}

/// The bed with a young tree planted at x 26 at tick 550, then cut at tick
/// 650 and with a seed planted in the grass, its wood physical or at rest.
fn seeded(physical: bool) -> TreeBed {
    let mut bed = TreeBed::new(42);
    while bed.plants.observe().tick < 550 {
        bed.tick();
    }
    bed.plant_at([26, 7]);
    while bed.plants.observe().tick < 650 {
        bed.tick();
    }
    bed.command(Command::CutBranch);
    bed.command(Command::PlantSeedling);
    if physical {
        bed.command(Command::PhysicalWood);
    }
    bed
}

#[test]
fn a_bare_tip_under_the_seedling_waits_for_it_to_give_way() {
    for physical in [false, true] {
        // The young tree at x 26 grows a branch tip into [23, 10], where the
        // seedling's needles lie above and below it and its trunk beyond:
        // bare, with nowhere to reach. It grows there once, and waits.
        let mut bed = seeded(physical);
        let mut tips = BTreeSet::new();
        while bed.plants.observe().tick < 860 {
            if physical {
                bed.advance(Duration::from_secs_f32(WOOD_DT));
            } else {
                bed.tick();
            }
            let o = bed.plants.observe();
            tips.extend(
                o.tissues
                    .iter()
                    .filter(|t| t.cell == [23, 10])
                    .map(|t| (t.organism, t.id)),
            );
        }
        assert_eq!(tips.len(), 1, "physical {physical}: {tips:?}");
        let (young, tip) = tips.pop_first().unwrap();
        let o = bed.plants.observe();
        assert!(o.tissues.iter().any(|t| t.id == tip && t.health > 0));
        // Once the seedling's top has died back and been shed, the tip grows
        // a needle above it.
        assert!(
            o.tissues.iter().any(|t| t.organism == young
                && t.cell == [23, 11]
                && t.role == Role::Shoot
                && t.health > 0),
            "physical {physical}"
        );
        // Physical, no tip has fallen: the only dead wood is the seedling's
        // top, two segments.
        if physical {
            assert_eq!(bed.wood.dead.len(), 2);
        }
    }
}
