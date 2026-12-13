use super::*;

const SUPPORT: Support = Support {
    body: 3,
    generation: 1,
};
const WIDTH: i32 = 25;
const HEIGHT: i32 = 20;
const DEPTH: i32 = 8;
const ORIGIN: [i32; 2] = [12, -1];
const FULL: (u16, [u16; 2]) = (1000, [1000; 2]);

/// A flat bed WIDTH cells wide: dirt from y = -DEPTH to -1, air from 0 up to
/// HEIGHT, and light straight down. A cell is dark when any wood, blade or
/// runner lies above it in its column, as the light adapter's disks make it
/// under an overhead sun.
#[derive(Clone)]
struct Bed {
    above_ground: BTreeSet<[i32; 2]>,
    light: u16,
    soil: [u16; 2],
}
impl Bed {
    fn new(o: &Observation, (light, soil): (u16, [u16; 2])) -> Self {
        Self {
            above_ground: o
                .tissues
                .iter()
                .filter(|t| matches!(t.role, Role::Runner | Role::Shoot | Role::Wood))
                .map(|t| t.cell)
                .collect(),
            light,
            soil,
        }
    }
    fn inside(cell: [i32; 2]) -> bool {
        (0..WIDTH).contains(&cell[0]) && (-DEPTH..HEIGHT).contains(&cell[1])
    }
    fn lit(&self, cell: [i32; 2]) -> u16 {
        if self
            .above_ground
            .iter()
            .any(|c| c[0] == cell[0] && c[1] > cell[1])
        {
            0
        } else {
            self.light
        }
    }
}
impl Environment for Bed {
    fn exposure(&self, t: &Tissue) -> Exposure {
        Exposure {
            dirt_contact: t.role == Role::Root && t.cell[1] < 0,
            surface_contact: false,
            nutrients: self.soil[0],
            water: self.soil[1],
            light: if t.role == Role::Shoot {
                self.lit(t.cell)
            } else {
                0
            },
        }
    }
    fn space_available(&self, cell: [i32; 2], role: Role, _: u16) -> bool {
        Self::inside(cell)
            && match role {
                Role::Root | Role::Runner => cell[1] < 0,
                Role::Shoot | Role::Wood | Role::Cone => cell[1] >= 0,
                Role::Moss => false,
            }
    }
    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        support == Some(SUPPORT) && Self::inside(cell)
    }
}
impl Senses for Bed {
    fn light(&self, cell: [i32; 2]) -> Option<u16> {
        (Self::inside(cell) && cell[1] >= 0).then(|| self.lit(cell))
    }
    fn soil(&self, cell: [i32; 2]) -> Option<[u16; 2]> {
        (Self::inside(cell) && cell[1] < 0).then_some(self.soil)
    }
}

fn tree(traits: Traits) -> Tree {
    Tree::new(traits, ORIGIN, [0, 1], SUPPORT).unwrap()
}

fn planted(traits: Traits) -> (Plants, Tree) {
    let mut plants = Plants::new(grass::physiology(), 7).unwrap();
    let tree = tree(traits);
    let bed = Bed::new(&plants.observe(), FULL);
    tree.plant(&mut plants, &bed).unwrap();
    (plants, tree)
}

/// Rows from the top. The trees' wood is `#`, their needles `*`, cones `o`
/// and roots `r`; grass blades are `,`, runners `~` and grass roots `;`; dead
/// tissue is `x` and empty dirt `:`.
fn draw(o: &Observation) -> String {
    let at: BTreeMap<[i32; 2], &Tissue> = o.tissues.iter().map(|t| (t.cell, t)).collect();
    let mut rows = Vec::new();
    for y in (-DEPTH..HEIGHT).rev() {
        rows.push(
            (0..WIDTH)
                .map(|x| match at.get(&[x, y]) {
                    Some(t) if t.health == 0 => 'x',
                    Some(t) => match (t.policy == POLICY, t.role) {
                        (true, Role::Wood) => '#',
                        (true, Role::Shoot) => '*',
                        (true, Role::Cone) => 'o',
                        (true, _) => 'r',
                        (false, Role::Shoot) => ',',
                        (false, Role::Runner) => '~',
                        (false, _) => ';',
                    },
                    None if y < 0 => ':',
                    None => '.',
                })
                .collect::<String>(),
        );
    }
    rows.join("\n")
}

/// The conifer alone, with the bed's light and soil set before each tick.
fn grow_under(
    ticks: u64,
    conditions: impl Fn(u64) -> (u16, [u16; 2]),
) -> (Vec<Observation>, Vec<Round>) {
    let (mut plants, tree) = planted(Traits::default());
    let mut brain = Conifer::default();
    let (mut history, mut rounds) = (Vec::new(), Vec::new());
    for _ in 0..ticks {
        let o = plants.observe();
        let bed = Bed::new(&o, conditions(o.tick));
        let round = tree.plan(&o, &bed, &bed, &mut brain);
        plants.tick(o.tick, false, 1, &round.intents, &bed).unwrap();
        history.push(o);
        rounds.push(round);
    }
    history.push(plants.observe());
    (history, rounds)
}

/// The conifer and the trees grown from its seeds, with the bed's light and
/// soil set before each tick: the bed before each tick and after the last,
/// and each tick's decisions.
fn grow_grove(
    ticks: u64,
    conditions: impl Fn(u64) -> (u16, [u16; 2]),
) -> (Vec<Observation>, Vec<Vec<Round>>) {
    let (mut plants, tree) = planted(Traits::default());
    let mut grove = Grove { trees: vec![tree] };
    let mut brain = Conifer::default();
    let (mut history, mut rounds) = (Vec::new(), Vec::new());
    for _ in 0..ticks {
        let o = plants.observe();
        let bed = Bed::new(&o, conditions(o.tick));
        let decisions = grove.plan(&o, &bed, &bed, &mut brain, o.config.max_intents);
        let intents: Vec<Intent> = decisions
            .iter()
            .flat_map(|r| r.intents.iter().cloned())
            .collect();
        plants.tick(o.tick, false, 1, &intents, &bed).unwrap();
        grove.tend(&mut plants).unwrap();
        history.push(o);
        rounds.push(decisions);
    }
    history.push(plants.observe());
    (history, rounds)
}

fn total(o: &Observation) -> Resources {
    std::array::from_fn(|i| o.tissues.iter().map(|t| t.stores[i]).sum())
}

fn living(o: &Observation, role: Role) -> impl Iterator<Item = &Tissue> {
    o.tissues
        .iter()
        .filter(move |t| t.policy == POLICY && t.role == role && t.health > 0)
}

#[test]
fn conifer_grows_from_a_seed_into_a_conical_crown_and_replays() {
    let (history, rounds) = grow_under(600, |_| FULL);
    let o = history.last().unwrap();
    let picture = draw(o);
    let brain = Conifer::default();
    let wood: BTreeMap<[i32; 2], u16> = living(o, Role::Wood).map(|t| (t.cell, t.size)).collect();
    let trunk: Vec<u16> = (0..)
        .map_while(|y| wood.get(&[ORIGIN[0], y]).copied())
        .collect();
    assert_eq!(trunk.len() as i32, brain.max_height, "{trunk:?}\n{picture}");
    // The trunk tapers from a thickened base.
    assert!(trunk[0] >= 4, "{trunk:?}\n{picture}");
    assert!(
        trunk.windows(2).all(|w| w[0] >= w[1]),
        "{trunk:?}\n{picture}"
    );
    // A tier every two cells from the third up to a tier below the top, each
    // reaching one cell further than the tier above it, on both sides.
    for side in [-1, 1] {
        let reach: Vec<usize> = (brain.first_tier..=brain.max_height - brain.tier_spacing)
            .step_by(brain.tier_spacing as usize)
            .map(|tier| {
                (1..WIDTH)
                    .take_while(|d| wood.contains_key(&[ORIGIN[0] + side * d, ORIGIN[1] + tier]))
                    .count()
            })
            .collect();
        assert_eq!(reach, [6, 5, 4, 3, 2], "{picture}");
    }
    // As the tiers above extended over them, the needles inside the crown fell
    // into shade and were shed. Every needle left is lit, and nothing dead is
    // left.
    let bed = Bed::new(o, FULL);
    let needles: Vec<&Tissue> = living(o, Role::Shoot).collect();
    assert!(needles.len() >= 12, "{} needles\n{picture}", needles.len());
    assert!(needles.iter().all(|t| bed.lit(t.cell) > 0), "{picture}");
    assert!(o.tissues.iter().all(|t| t.health > 0), "{picture}");
    let shaded = rounds
        .iter()
        .flat_map(|r| &r.records)
        .filter(|r| r.bid.action == Action::Shed && matches!(r.outcome, Outcome::Won(_)))
        .filter(|r| r.view.point.kind == Kind::Needle && r.view.point.shade_ticks > 0)
        .count();
    assert!(shaded >= 20, "{shaded} shaded needles shed\n{picture}");
    // Roots stay within the depth the brain allows.
    let roots: Vec<&Tissue> = living(o, Role::Root).collect();
    assert!(roots.len() >= 3, "{picture}");
    assert!(
        roots
            .iter()
            .all(|t| t.cell[1] >= ORIGIN[1] - brain.max_depth)
    );
    // Every decision kept to its budget, and wood never fed more foliage than
    // its size supplies.
    let traits = Traits::default();
    assert!(
        rounds
            .iter()
            .all(|r| r.intents.len() <= traits.bids_per_decision)
    );
    for record in rounds.iter().flat_map(|r| &r.records) {
        let p = &record.view.point;
        if let Some(carry) = p.carry {
            assert!(p.foliage_beyond <= carry, "{p:?}");
        }
    }
    let own = o.tissues.iter().filter(|t| t.policy == POLICY).count();
    assert!(own <= traits.max_tissues);
    assert_eq!((history, rounds), grow_under(600, |_| FULL));
}

#[test]
fn a_branch_cut_in_the_light_regrows_and_one_under_the_crown_leaves_a_stub() {
    let (mut plants, tree) = planted(Traits::default());
    let mut brain = Conifer::default();
    let mut run = |plants: &mut Plants, ticks: u64| -> Vec<Round> {
        (0..ticks)
            .map(|_| {
                let o = plants.observe();
                let bed = Bed::new(&o, FULL);
                let round = tree.plan(&o, &bed, &bed, &mut brain);
                plants.tick(o.tick, false, 1, &round.intents, &bed).unwrap();
                round
            })
            .collect()
    };
    run(&mut plants, 600);
    let x = ORIGIN[0];
    let reach = |o: &Observation, tier: i32| {
        (1..WIDTH)
            .take_while(|d| living(o, Role::Wood).any(|t| t.cell == [x + d, ORIGIN[1] + tier]))
            .count()
    };
    // Cut a tier's right branch at the trunk, with all that grew beyond it.
    let cut = |plants: &mut Plants, tier: i32| {
        let o = plants.observe();
        let base = living(&o, Role::Wood)
            .find(|t| t.cell == [x + 1, ORIGIN[1] + tier])
            .unwrap()
            .id;
        let mut gone = vec![base];
        let mut i = 0;
        while i < gone.len() {
            let id = gone[i];
            i += 1;
            gone.extend(
                o.connections
                    .iter()
                    .filter(|&&(parent, _)| parent == id)
                    .map(|&(_, child)| child),
            );
        }
        plants.remove_many(&gone).unwrap();
    };
    let shape = Conifer::default();
    let lowest = shape.first_tier;
    let top = (lowest..=shape.max_height - shape.tier_spacing)
        .step_by(shape.tier_spacing as usize)
        .last()
        .unwrap();

    // Nothing lies above the top tier's tip, so its branch grows back.
    assert_eq!(reach(&plants.observe(), top), 2);
    cut(&mut plants, top);
    assert_eq!(reach(&plants.observe(), top), 0);
    run(&mut plants, 200);
    let o = plants.observe();
    assert_eq!(reach(&o, top), 2, "{}", draw(&o));

    // The tiers above shade the lowest one's whole length. The trunk sprouts
    // one stub there and keeps it, rather than growing and shedding it again
    // and again.
    cut(&mut plants, lowest);
    let rounds = run(&mut plants, 300);
    let o = plants.observe();
    assert_eq!(reach(&o, lowest), 1, "{}", draw(&o));
    let churn: Vec<_> = rounds
        .iter()
        .flat_map(|r| &r.records)
        .filter(|r| matches!(r.outcome, Outcome::Won(_)))
        .filter(|r| matches!(r.bid.action, Action::Grow(Role::Wood) | Action::Shed))
        .map(|r| (r.view.point.kind, r.bid.action))
        .collect();
    assert_eq!(churn, [(Kind::Trunk, Action::Grow(Role::Wood))]);
}

/// A living tip at full reach with no needles left. Initially every
/// neighbour is occupied, so it can neither extend nor hang a cone.
fn bare_tip() -> View {
    let (_, rounds) = grow_under(600, |_| FULL);
    let mut view = rounds
        .last()
        .unwrap()
        .records
        .iter()
        .map(|r| &r.view)
        .find(|v| {
            v.point.kind == Kind::BranchTip
                && v.point.alive
                && v.point.across.abs() > 1
                && v.point.across.abs()
                    == 1 + (v.whole.height - v.point.height) / Conifer::default().tier_spacing
        })
        .unwrap()
        .clone();
    view.point.needles_beyond = 0;
    view.point.foliage_beyond = 0;
    view.point.dead_beyond = 0;
    for c in &mut view.candidates {
        c.holder = Some(Holder::Other);
        c.open = [false; 4];
        c.light = None;
    }
    view
}

#[test]
fn a_bare_tip_under_another_plant_waits_where_one_in_shade_is_shed() {
    let mut view = bare_tip();
    let mut brain = Conifer::default();
    // Under another plant it waits for the plant to give way. Shed, it would
    // grow back at once into its cell, as open and lit as when it grew there.
    assert_eq!(brain.bid(&view).action, Action::Wait);
    // Under the tree's own tissue, or an open cell too dark for a needle, it
    // is shed.
    view.candidates[UP_].holder = Some(Holder::Needle);
    assert_eq!(brain.bid(&view).action, Action::Shed);
    view.candidates[UP_].holder = None;
    view.candidates[UP_].open = [true; 4];
    view.candidates[UP_].light = Some(brain.needle_light - 1);
    assert_eq!(brain.bid(&view).action, Action::Shed);
}

#[test]
fn a_bare_tip_waits_at_the_trunks_limit_but_can_grow_while_wood_thickens() {
    let mut tip = bare_tip();
    let mut brain = Conifer::default();
    // One tier lower, the tip can reach past the shade to a lit site.
    tip.point.height -= brain.tier_spacing;
    tip.candidates[UP_].holder = Some(Holder::Wood);
    let out = if tip.point.across > 0 { RIGHT } else { LEFT };
    tip.candidates[out].holder = None;
    tip.candidates[out].open = [true, true, false, true];
    tip.candidates[out].light = Some(1000);
    tip.point.extension_light = Some(1000);

    // No room, even after thickening. Keep the tip for later.
    tip.point.headroom = Some(0);
    tip.whole.foliage = tip.whole.max_foliage;
    assert_eq!(brain.bid(&tip).action, Action::Wait);

    // A thinner segment still limits the path today, but now the
    // trunk can eventually supply a fan on the extension.
    tip.whole.foliage -= 1;
    assert_eq!(brain.bid(&tip).action, Action::Grow(Role::Wood));
}

#[test]
fn a_healthy_tip_at_full_reach_can_ride_out_a_dim_spell_on_reserves() {
    let mut brain = Conifer::default();
    let mut tip = bare_tip();
    tip.whole.capacity = [100; 3];
    tip.whole.stores = [50; 3];
    tip.whole.needles = 3;
    tip.whole.shaded = 2;
    tip.whole.intake = [5, 5, 2];
    tip.whole.upkeep = [2, 2, 8];
    tip.candidates[UP_].holder = None;
    tip.candidates[UP_].open = [true; 4];
    tip.candidates[UP_].light = Some(50);
    assert_eq!(brain.bid(&tip).action, Action::Wait);
    for resource in 0..3 {
        let mut short = tip.clone();
        short.whole.stores[resource] -= 1;
        assert_eq!(brain.bid(&short).action, Action::Shed);
    }
    let mut hurt = tip.clone();
    hurt.point.health -= 1;
    assert_eq!(brain.bid(&hurt).action, Action::Shed);

    // In daylight the tip either grows needles or gives way to local shade.
    tip.whole.shaded = 0;
    tip.whole.intake[2] = 16;
    assert_eq!(brain.bid(&tip).action, Action::Shed);
    tip.candidates[UP_].light = Some(brain.needle_light);
    assert_eq!(brain.bid(&tip).action, Action::Grow(Role::Shoot));
}

#[test]
fn light_water_and_nutrients_each_hold_the_tree_back_until_they_return() {
    let wood = |o: &Observation| living(o, Role::Wood).count();
    let (full, _) = grow_under(300, |_| FULL);
    let grown = wood(&full[300]);
    for (limit, conditions) in [
        ("light", (400, [1000; 2])),
        ("water", (1000, [1000, 300])),
        ("nutrients", (1000, [300, 1000])),
    ] {
        let (run, _) = grow_under(600, |tick| if tick < 300 { conditions } else { FULL });
        let (held, after) = (&run[300], &run[600]);
        // Short of one, the seedling lives on but builds at most a quarter
        // of the wood a tree in full supply has by then.
        assert!(
            wood(held) * 4 <= grown && living(held, Role::Root).count() > 0,
            "{limit}: {} wood\n{}",
            wood(held),
            draw(held)
        );
        // In as many ticks after supply returns, it builds at least three
        // quarters of that wood.
        assert!(
            wood(after) * 4 >= grown * 3,
            "{limit}: {} wood\n{}",
            wood(after),
            draw(after)
        );
    }
}

#[test]
fn the_crown_shades_out_grass_beneath_it_while_grass_beyond_it_grows() {
    let (mut plants, tree) = planted(Traits::default());
    let grass = grass::Grass::new(grass::Traits::default(), [19, -1], [0, 1], SUPPORT).unwrap();
    let bed = Bed::new(&plants.observe(), FULL);
    grass.plant(&mut plants, &bed).unwrap();
    let blades = |o: &Observation, alive: bool| -> Vec<Tissue> {
        o.tissues
            .iter()
            .filter(|t| {
                t.policy == grass::POLICY && t.role == Role::Shoot && (t.health > 0) == alive
            })
            .cloned()
            .collect()
    };
    let mut brain = Conifer::default();
    let mut history = Vec::new();
    for _ in 0..600 {
        let o = plants.observe();
        let bed = Bed::new(&o, FULL);
        let mut intents = tree.plan(&o, &bed, &bed, &mut brain).intents;
        intents.extend(grass.plan(&o, &bed).intents);
        plants.tick(o.tick, false, 1, &intents, &bed).unwrap();
        history.push(o);
    }
    let o = plants.observe();
    let picture = draw(&o);
    // The tree grew its full crown beside the grass.
    let crown: Vec<i32> = living(&o, Role::Wood).map(|t| t.cell[0]).collect();
    let (left, right) = (*crown.iter().min().unwrap(), *crown.iter().max().unwrap());
    assert_eq!((left, right), (ORIGIN[0] - 6, ORIGIN[0] + 6), "{picture}");
    let under = |t: &Tissue| (left..=right).contains(&t.cell[0]);
    // Grass under the crown grew in the light before the crown closed over
    // it, and died back in its shade.
    let lit_under = history
        .iter()
        .map(|o| {
            let bed = Bed::new(o, FULL);
            blades(o, true)
                .iter()
                .filter(|t| under(t) && bed.lit(t.cell) > 0)
                .count()
        })
        .max()
        .unwrap();
    assert!(lit_under >= 2, "{picture}");
    assert!(blades(&o, true).iter().all(|t| !under(t)), "{picture}");
    assert!(
        blades(&o, false).iter().filter(|t| under(t)).count() >= 2,
        "{picture}"
    );
    // Beyond the crown, grass lives in full light.
    let bed = Bed::new(&o, FULL);
    let open = blades(&o, true);
    assert!(open.len() >= 3, "{picture}");
    assert!(open.iter().all(|t| bed.lit(t.cell) == 1000), "{picture}");
}

#[derive(Default)]
struct Script {
    bids: BTreeMap<TissueId, Bid>,
    asked: Vec<TissueId>,
}
impl TreeBrain for Script {
    fn bid(&mut self, view: &View) -> Bid {
        self.asked.push(view.point.tissue);
        self.bids
            .get(&view.point.tissue)
            .cloned()
            .unwrap_or_else(Bid::wait)
    }
}
/// A brain that bids as listed, one bid per tissue, and waits elsewhere.
fn scripted(bids: &[(TissueId, Action, i16, &[usize])]) -> Script {
    Script {
        bids: bids
            .iter()
            .map(|&(id, action, priority, ranking)| {
                let bid = Bid {
                    action,
                    priority,
                    ranking: ranking.to_vec(),
                };
                (id, bid)
            })
            .collect(),
        asked: Vec::new(),
    }
}
fn outcome(round: &Round, tissue: TissueId) -> Outcome {
    round
        .records
        .iter()
        .find(|r| r.view.point.tissue == tissue)
        .unwrap()
        .outcome
}

/// Candidate indices: up, down, and the sides in the bed's +x and -x.
const UP_: usize = 0;
const DOWN_: usize = 1;
const RIGHT: usize = 2;
const LEFT: usize = 3;

/// Seed 1 at the origin, trunk 2 and 3 above it, needle 4 left of 2, and a
/// branch 5 right of 3 with needle 6 on top.
fn sapling(traits: Traits) -> (Plants, Tree) {
    let (mut plants, tree) = planted(traits);
    let x = ORIGIN[0];
    for (parent, role, cell) in [
        (1, Role::Wood, [x, 0]),
        (2, Role::Wood, [x, 1]),
        (2, Role::Shoot, [x - 1, 0]),
        (3, Role::Wood, [x + 1, 1]),
        (5, Role::Shoot, [x + 1, 2]),
    ] {
        let o = plants.observe();
        let bed = Bed::new(&o, FULL);
        let intent = Intent::Grow {
            parent,
            role,
            size: tree.traits.size(role),
            cell,
            support: Some(SUPPORT),
        };
        plants.tick(o.tick, false, 1, &[intent], &bed).unwrap();
        assert_eq!(plants.observe().ledger.results, vec![Ok(())]);
    }
    (plants, tree)
}

fn plan(plants: &Plants, tree: &Tree, brain: &mut impl TreeBrain) -> Round {
    let o = plants.observe();
    let bed = Bed::new(&o, FULL);
    tree.plan(&o, &bed, &bed, brain)
}

#[test]
fn every_point_bids_at_every_decision_even_when_it_cannot_pay() {
    let (plants, tree) = sapling(Traits::default());
    let mut brain = Script::default();
    let round = plan(&plants, &tree, &mut brain);
    assert_eq!(brain.asked, vec![1, 2, 3, 4, 5, 6]);
    let kinds: Vec<Kind> = round.records.iter().map(|r| r.view.point.kind).collect();
    use Kind::*;
    assert_eq!(kinds, [RootTip, Trunk, Leader, Needle, BranchTip, Needle]);
    assert!(round.records.iter().all(|r| r.outcome == Outcome::Waited));

    // A broke seed is still asked, and the world refuses what it cannot pay.
    let (mut broke, tree) = planted(Traits {
        starting_reserves: [0; 3],
        ..Traits::default()
    });
    let round = plan(&broke, &tree, &mut Conifer::default());
    assert_eq!(round.records.len(), 1);
    assert_eq!(round.records[0].bid.action, Action::Grow(Role::Wood));
    assert_eq!(
        round.records[0].outcome,
        Outcome::Refused(Refusal::Resource)
    );
    assert!(round.intents.is_empty());
    let o = broke.observe();
    broke
        .tick(o.tick, false, 1, &round.intents, &Bed::new(&o, FULL))
        .unwrap();

    // Between decisions no one is asked, and physiology still runs.
    let slow = Tree::new(
        Traits {
            decision_interval_ticks: 3,
            ..Traits::default()
        },
        ORIGIN,
        [0, 1],
        SUPPORT,
    )
    .unwrap();
    let mut brain = Script::default();
    let round = plan(&broke, &slow, &mut brain);
    assert_eq!(round.waiting, Some(Limit::Cadence));
    assert!(brain.asked.is_empty() && round.records.is_empty());
}

#[test]
fn the_world_takes_bids_highest_first_and_checks_each() {
    let (plants, tree) = sapling(Traits {
        bids_per_decision: 2,
        ..Traits::default()
    });
    let x = ORIGIN[0];
    // Trunk 2 and branch 5 both want the cell right of 2, below 5, and the
    // higher bid gets it. The seed cannot be shed, the trunk's right is held
    // by the branch, and the needle cannot grow.
    let mut brain = scripted(&[
        (1, Action::Shed, 90, &[]),
        (2, Action::Grow(Role::Shoot), 80, &[LEFT, RIGHT]),
        (3, Action::Grow(Role::Wood), 70, &[RIGHT]),
        (4, Action::Grow(Role::Shoot), 60, &[UP_]),
        (5, Action::Grow(Role::Shoot), 50, &[DOWN_, RIGHT]),
        (6, Action::Thicken, 40, &[]),
    ]);
    let round = plan(&plants, &tree, &mut brain);
    assert_eq!(outcome(&round, 1), Outcome::Refused(Refusal::Seed));
    assert_eq!(outcome(&round, 2), Outcome::Won(Some(RIGHT)));
    assert_eq!(outcome(&round, 3), Outcome::Refused(Refusal::Space));
    assert_eq!(outcome(&round, 4), Outcome::Refused(Refusal::Role));
    // Its first choice is taken by now, so 5 grows to its right instead, and
    // that spends the decision's two winning bids.
    assert_eq!(outcome(&round, 5), Outcome::Won(Some(RIGHT)));
    assert_eq!(outcome(&round, 6), Outcome::Outbid);
    let needle = |parent, cell| Intent::Grow {
        parent,
        role: Role::Shoot,
        size: 1,
        cell,
        support: Some(SUPPORT),
    };
    assert_eq!(
        round.intents,
        [needle(2, [x + 1, 0]), needle(5, [x + 2, 1])]
    );

    // A bid the stores cannot pay is refused and cheaper bids after it still
    // go. Shedding costs nothing and takes what grew beyond the shed tissue.
    let (mut poor, tree) = sapling(Traits::default());
    for t in poor.tissues.values_mut() {
        t.stores = if t.id == 1 { [4; 3] } else { [0; 3] };
    }
    let mut brain = scripted(&[
        (1, Action::Grow(Role::Root), 80, &[DOWN_]),
        (3, Action::Shed, 75, &[]),
        (5, Action::Grow(Role::Shoot), 70, &[RIGHT]),
        (2, Action::Grow(Role::Shoot), 60, &[RIGHT]),
        (4, Action::Thicken, 50, &[]),
        (6, Action::Shed, 40, &[]),
    ]);
    let round = plan(&poor, &tree, &mut brain);
    assert_eq!(outcome(&round, 1), Outcome::Refused(Refusal::Resource));
    assert_eq!(outcome(&round, 3), Outcome::Won(None));
    assert_eq!(outcome(&round, 5), Outcome::Refused(Refusal::Shed));
    assert_eq!(outcome(&round, 2), Outcome::Won(Some(RIGHT)));
    assert_eq!(outcome(&round, 4), Outcome::Refused(Refusal::Resource));
    assert_eq!(outcome(&round, 6), Outcome::Refused(Refusal::Shed));
    assert_eq!(
        round.intents,
        [Intent::Shed { tissue: 3 }, needle(2, [x + 1, 0])]
    );

    // Nothing to thicken toward, shade, a shortage and death all refuse.
    let (mut worn, tree) = sapling(Traits::default());
    for (id, shade, shortage, health) in [(4, 5, 0, 50), (6, 0, 2, 100), (2, 0, 0, 0)] {
        let t = worn.tissues.get_mut(&id).unwrap();
        (t.shade_ticks, t.shortage_ticks, t.health) = (shade, shortage, health);
    }
    let mut brain = scripted(&[
        (1, Action::Thicken, 90, &[]),
        (4, Action::Thicken, 80, &[]),
        (6, Action::Thicken, 70, &[]),
        (2, Action::Grow(Role::Shoot), 60, &[RIGHT, LEFT]),
    ]);
    let round = plan(&worn, &tree, &mut brain);
    assert_eq!(outcome(&round, 1), Outcome::Refused(Refusal::Size));
    assert_eq!(outcome(&round, 4), Outcome::Refused(Refusal::Shade));
    assert_eq!(outcome(&round, 6), Outcome::Refused(Refusal::Shortage));
    assert_eq!(outcome(&round, 2), Outcome::Refused(Refusal::Dead));
    assert!(round.intents.is_empty());

    // At its population limit the tree grows nothing more, but its needles
    // still mature.
    let (crowded, tree) = sapling(Traits {
        max_tissues: 6,
        ..Traits::default()
    });
    let mut brain = scripted(&[
        (2, Action::Grow(Role::Shoot), 60, &[RIGHT]),
        (6, Action::Thicken, 50, &[]),
    ]);
    let round = plan(&crowded, &tree, &mut brain);
    assert_eq!(outcome(&round, 2), Outcome::Refused(Refusal::Population));
    assert_eq!(outcome(&round, 6), Outcome::Won(None));
}

#[test]
fn roots_grow_roots_wood_grows_the_rest_and_thickens_to_carry_it() {
    // Each size of wood supplies one size of foliage here, so the wood under
    // the two needles is already full.
    let (mut plants, tree) = sapling(Traits {
        foliage_per_wood_size: 1,
        ..Traits::default()
    });
    let o = plants.observe();
    let root = Intent::Grow {
        parent: 1,
        role: Role::Root,
        size: 2,
        cell: [ORIGIN[0], ORIGIN[1] - 1],
        support: Some(SUPPORT),
    };
    plants
        .tick(o.tick, false, 1, &[root], &Bed::new(&o, FULL))
        .unwrap();
    let mut brain = scripted(&[
        (1, Action::Grow(Role::Shoot), 90, &[UP_]),
        (7, Action::Grow(Role::Wood), 80, &[RIGHT]),
        (2, Action::Grow(Role::Root), 70, &[DOWN_]),
        (3, Action::Grow(Role::Shoot), 60, &[UP_]),
        (6, Action::Thicken, 50, &[]),
        (5, Action::Grow(Role::Wood), 40, &[RIGHT]),
        (4, Action::Shed, 35, &[]),
    ]);
    brain.bids.insert(
        2,
        Bid {
            action: Action::Thicken,
            priority: 30,
            ranking: Vec::new(),
        },
    );
    let round = plan(&plants, &tree, &mut brain);
    let point = |id: TissueId| {
        &round
            .records
            .iter()
            .find(|r| r.view.point.tissue == id)
            .unwrap()
            .view
            .point
    };
    assert_eq!(round.records[0].view.whole.max_foliage, o.config.max_size);
    assert_eq!((point(2).carry, point(2).foliage_beyond), (Some(1), 2));
    assert_eq!((point(5).headroom, point(7).headroom), (Some(0), None));
    // The seed starts a trunk but no needle, other roots grow only roots, and
    // wood grows no roots.
    assert_eq!(outcome(&round, 1), Outcome::Refused(Refusal::Role));
    assert_eq!(outcome(&round, 7), Outcome::Refused(Refusal::Role));
    // Wood full of foliage takes no new needle, and no needle beyond it
    // matures, but wood still grows from it and thickens.
    assert_eq!(outcome(&round, 3), Outcome::Refused(Refusal::Load));
    assert_eq!(outcome(&round, 6), Outcome::Refused(Refusal::Load));
    assert_eq!(outcome(&round, 5), Outcome::Won(Some(RIGHT)));
    assert_eq!(outcome(&round, 4), Outcome::Won(None));
    assert_eq!(outcome(&round, 2), Outcome::Won(None));
}

#[test]
fn views_measure_neighbors_in_the_trees_frame() {
    let (plants, tree) = sapling(Traits::default());
    let o = plants.observe();
    let bed = Bed::new(&o, FULL);
    let views = tree.views(&o, &bed, &bed);
    let x = ORIGIN[0];
    // Branch 5, right of trunk 3: its needle is above, the cell below is open
    // and dark under the branch, its right is open and lit, and its left is
    // the trunk.
    let branch = &views[4];
    assert_eq!((branch.point.height, branch.point.across), (2, 1));
    let [up, down, right, left] = &branch.candidates;
    assert_eq!(up.holder, Some(Holder::Needle));
    assert_eq!((down.cell, down.along, down.outward), ([x + 1, 0], -1, 0));
    assert_eq!(down.light, Some(0));
    assert_eq!(down.open, [true, true, false, true]);
    assert_eq!(
        (right.cell, right.outward, right.light),
        ([x + 2, 1], 1, Some(1000))
    );
    assert_eq!(
        (left.holder, left.outward, left.light),
        (Some(Holder::Wood), -1, None)
    );
    // The seed's down is dirt a root could take.
    let seed = &views[0];
    assert_eq!(seed.candidates[DOWN_].soil, Some([1000; 2]));
    assert_eq!(seed.candidates[DOWN_].open, [false, false, true, false]);
    assert_eq!(seed.candidates[UP_].holder, Some(Holder::Wood));
    // Needle 6 counts toward everything it grew from, back to the seed. Wood
    // of size one supplies six sizes of foliage, and the trunk's base already
    // feeds two.
    let beyond: Vec<(u16, u16)> = views
        .iter()
        .map(|v| (v.point.needles_beyond, v.point.foliage_beyond))
        .collect();
    assert_eq!(beyond, [(2, 2), (2, 2), (1, 1), (1, 1), (1, 1), (1, 1)]);
    let headroom: Vec<Option<u16>> = views.iter().map(|v| v.point.headroom).collect();
    assert_eq!(
        headroom,
        [None, Some(4), Some(4), Some(4), Some(4), Some(4)]
    );
    let w = &views[0].whole;
    assert_eq!(
        (
            w.needles, w.foliage, w.wood, w.roots, w.dead, w.height, w.depth
        ),
        (2, 2, 3, 1, 0, 2, 0)
    );
    // Both needles are lit: one beside the trunk's base, one on the branch.
    assert_eq!(w.intake[2], 16);
    // The last probe is above the next outward step of the right tip.
    assert_eq!(
        tree.probes(&o, &bed),
        vec![[x - 1, 1], [x, 2], [x + 1, 0], [x + 2, 1], [x + 2, 2]]
    );
    assert_eq!(branch.point.extension_light, Some(1000));
}

#[test]
fn a_branch_skips_the_extra_probe_if_either_growth_site_is_occupied() {
    let wood = [ORIGIN[0] + 2, 1];
    let needle = [ORIGIN[0] + 2, 2];
    for blocked in [wood, needle] {
        let (mut plants, tree) = sapling(Traits::default());
        let bed = Bed::new(&plants.observe(), FULL);
        plants
            .seed(
                grass::POLICY,
                Role::Shoot,
                1,
                blocked,
                Some(SUPPORT),
                [0; 3],
                &bed,
            )
            .unwrap();
        let o = plants.observe();
        let bed = Bed::new(&o, FULL);
        assert!(!tree.probes(&o, &bed).contains(&needle));
        let tip = tree
            .views(&o, &bed, &bed)
            .into_iter()
            .find(|v| v.point.kind == Kind::BranchTip)
            .unwrap();
        assert_eq!(tip.point.extension_light, None);
    }
}

#[test]
fn the_last_branch_segment_waits_for_light_where_its_needle_will_grow() {
    let (plants, tree) = sapling(Traits::default());
    let o = plants.observe();
    let bed = Bed::new(&o, FULL);
    let mut brain = Conifer::default();
    let mut tip = tree
        .views(&o, &bed, &bed)
        .into_iter()
        .find(|v| v.point.kind == Kind::BranchTip)
        .unwrap();
    // One more cell of reach. There is light for wood, even when
    // the empty cell above that wood is too dark for a needle.
    tip.whole.height = tip.point.height + brain.tier_spacing;
    for light in [None, Some(brain.needle_light - 1)] {
        tip.point.extension_light = light;
        assert_eq!(brain.bid(&tip).action, Action::Wait);
    }
    tip.point.extension_light = Some(brain.needle_light);
    assert_eq!(brain.bid(&tip).action, Action::Grow(Role::Wood));

    // A taller leader gives the same branch room to cross that shade.
    tip.whole.height += brain.tier_spacing;
    tip.point.extension_light = Some(0);
    assert_eq!(brain.bid(&tip).action, Action::Grow(Role::Wood));
    // Rotating the light probes can leave even the wood unmeasured.
    tip.candidates[RIGHT].light = None;
    assert_eq!(brain.bid(&tip).action, Action::Wait);
}

#[test]
fn the_encoder_keeps_its_layout_ranges_and_unknowns() {
    let (_, rounds) = grow_grove(500, |_| FULL);
    let mut seen = BTreeSet::new();
    for record in rounds.iter().flatten().flat_map(|r| &r.records) {
        let x = encode(&record.view);
        assert!(x.iter().all(|v| (-1.0..=1.0).contains(v)), "{x:?}");
        // One kind, and one holder state per candidate.
        assert_eq!(x[18..26].iter().sum::<f32>(), 1.0);
        let light = record.view.point.extension_light;
        assert_eq!(x[45], f32::from(light.is_some()));
        assert_eq!(x[46], f32::from(light.unwrap_or(0)) / 1000.);
        for (i, c) in record.view.candidates.iter().enumerate() {
            let f = &x[COMMON + i * PER_CANDIDATE..COMMON + (i + 1) * PER_CANDIDATE];
            assert_eq!(f[..6].iter().sum::<f32>(), 1.0);
            // An unmeasured reading is zero beside a zero flag.
            if c.light.is_none() {
                assert_eq!((f[12], f[13]), (0.0, 0.0));
            }
            if c.soil.is_none() {
                assert_eq!((f[14], f[15], f[16]), (0.0, 0.0, 0.0));
            }
        }
        // This bed holds no tree as a body, so the balance is all unknown.
        assert!(x[COMMON + 4 * PER_CANDIDATE..].iter().all(|v| *v == 0.0));
        seen.insert(record.view.point.kind);
    }
    assert_eq!(seen.len(), 8, "{seen:?}");
    assert_eq!(
        (ENCODER, COMMON, PER_CANDIDATE, BALANCE, INPUTS),
        (4, 47, 17, 16, 131)
    );
}

/// The bed's senses, with a host's measure of the tree's body.
struct Measured<'a> {
    bed: &'a Bed,
    mechanics: Mechanics,
}
impl Senses for Measured<'_> {
    fn light(&self, cell: [i32; 2]) -> Option<u16> {
        self.bed.light(cell)
    }
    fn soil(&self, cell: [i32; 2]) -> Option<[u16; 2]> {
        self.bed.soil(cell)
    }
    fn balance(&self, organism: OrganismId) -> Option<Balance> {
        self.mechanics.balance.get(&organism).copied()
    }
    fn hold(&self, tissue: TissueId) -> Option<Hold> {
        self.mechanics.holds.get(&tissue).copied()
    }
}

#[test]
fn views_carry_the_hosts_measure_of_the_body_read_toward_each_points_side() {
    let (plants, tree) = sapling(Traits::default());
    let o = plants.observe();
    let bed = Bed::new(&o, FULL);
    let block = COMMON + 4 * PER_CANDIDATE;
    // A host that holds no body measures none: the balance and every hold
    // are unknown, and encode as zeros.
    for view in tree.views(&o, &bed, &bed) {
        assert_eq!((view.whole.balance, view.point.hold), (None, None));
        assert!(encode(&view)[block..].iter().all(|v| *v == 0.0));
    }
    // The tree leans a tenth of a radian toward its side, the right, with
    // the center of its weight 0.4 cells that way and 2 cells up. Its one
    // anchor carries 1.5 times its safe load, with half its capacity left,
    // and the branch's hinge 0.8 of its own.
    let balance = Balance {
        lean: Some(100),
        center: Some([2000, 400]),
        mass: 2500,
        anchors: 1,
        anchor_load: 1500,
        hinge_load: 800,
        capacity: 500,
        failing: 1,
        lost: 0,
    };
    let (anchor, hinge) = (
        Hold {
            load: 1500,
            integrity: 500,
        },
        Hold {
            load: 800,
            integrity: 1000,
        },
    );
    let measured = Measured {
        bed: &bed,
        mechanics: Mechanics {
            balance: BTreeMap::from([(tree.organism(&o).unwrap(), balance)]),
            holds: BTreeMap::from([(1, anchor), (5, hinge)]),
        },
    };
    let views = tree.views(&o, &bed, &measured);
    assert!(views.iter().all(|v| v.whole.balance == Some(balance)));
    let holds: Vec<Option<Hold>> = views.iter().map(|v| v.point.hold).collect();
    assert_eq!(holds, [Some(anchor), None, None, None, Some(hinge), None]);
    // Seed 1 on the axis, needle 4 on the left and branch 5 on the right all
    // read the same lean and offset. The branch reads them toward its side,
    // the needle away from its own, and the seed neither way.
    let x: Vec<[f32; INPUTS]> = views.iter().map(encode).collect();
    let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
    let lean = 0.1 / (std::f32::consts::PI / 16.0);
    for (i, toward) in [(0, 0.0), (3, -1.0), (4, 1.0)] {
        let f = &x[i][block..];
        assert_eq!((f[0], f[1]), (1.0, 1.0));
        assert!(near(f[2], lean) && near(f[3], toward * lean), "{f:?}");
        assert!(near(f[4], 2.0 / 16.0), "{f:?}");
        assert!(near(f[5], 0.4) && near(f[6], toward * 0.4), "{f:?}");
        // One anchor of one root, at three quarters of twice its safe load,
        // and past it; the hinge at 0.4; none lost and half the capacity
        // left.
        assert_eq!(f[7..13], [1.0, 0.75, 0.4, 1.0, 0.0, 0.5]);
    }
    assert_eq!(x[0][block + 13..], [1.0, 0.75, 0.5]);
    assert_eq!(x[3][block + 13..], [0.0, 0.0, 0.0]);
    assert_eq!(x[4][block + 13..], [1.0, 0.4, 1.0]);
}

#[test]
fn wood_whose_hinge_is_strained_thickens_first_and_the_canopy_waits_until_none_is() {
    let (_, rounds) = grow_under(300, |_| FULL);
    let records: Vec<&Record> = rounds.iter().flat_map(|r| &r.records).collect();
    let mut brain = Conifer::default();
    let strain = brain.strain;
    // The view with the tree's most loaded hinge carrying `load`, and the
    // point's own hinge `own`.
    let measured = |view: &View, load: u16, own: Option<u16>| {
        let mut view = view.clone();
        view.whole.balance = Some(Balance {
            hinge_load: load,
            ..Balance::default()
        });
        view.point.hold = own.map(|load| Hold {
            load,
            integrity: 1000,
        });
        view
    };
    // The leader climbing, a tier's first branch and a tip reaching out
    // grow as they would at rest until a hinge somewhere in the tree is
    // strained, and then wait for none to be.
    for kind in [Kind::Leader, Kind::Trunk, Kind::BranchTip] {
        let record = records
            .iter()
            .find(|r| r.view.point.kind == kind && r.bid.action == Action::Grow(Role::Wood))
            .unwrap_or_else(|| panic!("no {kind:?} grew wood"));
        assert_eq!(
            brain.bid(&measured(&record.view, strain - 1, None)),
            record.bid
        );
        let held = brain.bid(&measured(&record.view, strain, None));
        assert_ne!(held.action, Action::Grow(Role::Wood), "{kind:?}");
    }
    // Wood whose own hinge is strained thickens, ahead of every needle,
    // branch and cone the tree grew.
    let growth = records
        .iter()
        .filter(|r| {
            matches!(
                r.bid.action,
                Action::Grow(Role::Wood | Role::Shoot | Role::Cone)
            )
        })
        .map(|r| r.bid.priority)
        .filter(|&p| p < 1000)
        .max()
        .unwrap();
    let wood = records
        .iter()
        .find(|r| {
            r.view.point.kind == Kind::Trunk
                && r.view.point.target.is_some()
                && r.bid.action != Action::Thicken
        })
        .unwrap();
    let bid = brain.bid(&measured(&wood.view, strain, Some(strain)));
    assert_eq!(bid.action, Action::Thicken);
    assert!(
        bid.priority > growth,
        "{} for growth at {growth}",
        bid.priority
    );
    // Wood that can grow no thicker does not try.
    let mut thickest = measured(&wood.view, strain, Some(strain));
    thickest.point.target = None;
    assert_ne!(brain.bid(&thickest).action, Action::Thicken);
}

#[test]
fn a_strained_anchor_holds_the_canopy_and_keeps_every_root() {
    let (_, rounds) = grow_under(300, |_| FULL);
    let records: Vec<&Record> = rounds.iter().flat_map(|r| &r.records).collect();
    let mut brain = Conifer::default();
    let strain = brain.strain;
    // The view with the tree's most loaded anchor carrying `load`.
    let anchored = |view: &View, load: u16| {
        let mut view = view.clone();
        view.whole.balance = Some(Balance {
            anchor_load: load,
            ..Balance::default()
        });
        view
    };
    // The leader climbing, a tier's first branch and a tip reaching out
    // grow as they would at rest until an anchor is strained, and then wait
    // for none to be.
    for kind in [Kind::Leader, Kind::Trunk, Kind::BranchTip] {
        let record = records
            .iter()
            .find(|r| r.view.point.kind == kind && r.bid.action == Action::Grow(Role::Wood))
            .unwrap_or_else(|| panic!("no {kind:?} grew wood"));
        assert_eq!(brain.bid(&anchored(&record.view, strain - 1)), record.bid);
        let held = brain.bid(&anchored(&record.view, strain));
        assert_ne!(held.action, Action::Grow(Role::Wood), "{kind:?}");
    }
    // A root tip dropped with water and nutrients to spare and energy tight
    // is kept while an anchor is strained.
    let tip = records
        .iter()
        .find(|r| r.view.point.kind == Kind::RootTip && r.bid.action == Action::Shed)
        .expect("no root tip was dropped");
    assert_eq!(brain.bid(&anchored(&tip.view, strain - 1)), tip.bid);
    assert_ne!(brain.bid(&anchored(&tip.view, strain)).action, Action::Shed);
    // Dead tissue is dropped, but a dead root can still anchor the tree, so
    // it is kept while an anchor is strained. Dead wood is dropped either way.
    for kind in [Kind::Root, Kind::RootTip, Kind::Trunk] {
        let record = records
            .iter()
            .find(|r| r.view.point.kind == kind && r.view.point.attached)
            .unwrap_or_else(|| panic!("no attached {kind:?}"));
        let mut dead = record.view.clone();
        dead.point.alive = false;
        let mut shed = |load| brain.bid(&anchored(&dead, load)).action == Action::Shed;
        assert!(shed(strain - 1), "{kind:?}");
        assert_eq!(shed(strain), kind == Kind::Trunk, "{kind:?}");
    }
}

#[test]
fn a_root_whose_anchor_is_strained_grows_another_beside_it_after_strained_wood_thickens() {
    let (_, rounds) = grow_under(300, |_| FULL);
    let records: Vec<&Record> = rounds.iter().flat_map(|r| &r.records).collect();
    let mut brain = Conifer::default();
    let (brace, strain) = (brain.brace, brain.strain);
    // The view with the tree's most loaded anchor carrying `most`, and the
    // point's own hinge or anchor `own`.
    let measured = |view: &View, most: u16, own: u16| {
        let mut view = view.clone();
        view.whole.balance = Some(Balance {
            anchor_load: most,
            ..Balance::default()
        });
        view.point.hold = Some(Hold {
            load: own,
            integrity: 1000,
        });
        view
    };
    // A root with the water and nutrients it needs waits while its own anchor
    // carries less than `brace`, though another anchor carries more. From
    // `brace`, it grows another root, into the richest soil first, as a root
    // short of water would.
    let root = records
        .iter()
        .find(|r| {
            matches!(r.view.point.kind, Kind::Root | Kind::RootTip)
                && r.view.point.attached
                && r.bid.action == Action::Wait
                && r.view.candidates.iter().any(|c| c.open[2])
        })
        .expect("no root waited beside open dirt");
    assert_eq!(brain.bid(&measured(&root.view, brace, brace - 1)), root.bid);
    let bid = brain.bid(&measured(&root.view, brace, brace));
    assert_eq!(bid.action, Action::Grow(Role::Root));
    let mut thirsty = measured(&root.view, brace, brace);
    thirsty.whole.intake[1] = 0;
    assert_eq!(bid.ranking, brain.bid(&thirsty).ranking);
    // Short of water, with less to spare than a root short of water grows
    // from, it grows another all the same from `brace`, and waits below it:
    // a tree that has lost roots can be short without the margin.
    let short = |own: u16| {
        let mut view = measured(&root.view, brace, own);
        view.whole.intake[1] = 0;
        view.whole.intake[2] = view.whole.upkeep[2] + 3;
        view
    };
    assert_eq!(brain.bid(&short(brace)), bid);
    assert_eq!(brain.bid(&short(brace - 1)).action, Action::Wait);
    // It bids ahead of every needle, branch and cone the tree grew, and after
    // wood whose own hinge is strained thickens.
    let growth = records
        .iter()
        .filter(|r| {
            matches!(
                r.bid.action,
                Action::Grow(Role::Wood | Role::Shoot | Role::Cone)
            )
        })
        .map(|r| r.bid.priority)
        .filter(|&p| p < 1000)
        .max()
        .unwrap();
    let wood = records
        .iter()
        .find(|r| r.view.point.kind == Kind::Trunk && r.view.point.target.is_some())
        .unwrap();
    let thicken = brain.bid(&measured(&wood.view, 0, strain));
    assert_eq!(thicken.action, Action::Thicken);
    assert!(
        growth < bid.priority && bid.priority < thicken.priority,
        "{} between {growth} and {}",
        bid.priority,
        thicken.priority
    );
    // It pays for the root from the surplus a branch grows from: with less,
    // it waits.
    let mut poor = measured(&root.view, brace, brace);
    poor.whole.intake[2] = poor.whole.upkeep[2] + 2;
    assert_eq!(brain.bid(&poor).action, Action::Wait);
    // With `brace` at `u16::MAX`, no load has a root grow another.
    let mut unbraced = Conifer {
        brace: u16::MAX,
        ..Conifer::default()
    };
    assert_eq!(
        unbraced
            .bid(&measured(&root.view, MAX_LOAD, MAX_LOAD))
            .action,
        Action::Wait
    );
}

#[test]
fn a_root_tip_kept_out_of_the_dirt_is_dropped_even_while_an_anchor_is_strained() {
    let (_, rounds) = grow_under(300, |_| FULL);
    let records: Vec<&Record> = rounds.iter().flat_map(|r| &r.records).collect();
    let mut brain = Conifer::default();
    let (bare, strain) = (brain.root_bare_ticks, brain.strain);
    // The view with the point out of the dirt for `ticks` and the tree's most
    // loaded anchor strained.
    let out = |view: &View, ticks: u32| {
        let mut view = view.clone();
        view.point.bare_ticks = ticks;
        view.whole.balance = Some(Balance {
            anchor_load: strain,
            ..Balance::default()
        });
        view
    };
    // A living root tip kept out of the dirt for `root_bare_ticks` bids as it
    // would in the dirt. After them it is dropped, as a needle kept in shade
    // is, though an anchor is strained.
    let find = |kind: Kind| {
        records
            .iter()
            .find(|r| r.view.point.kind == kind && r.view.point.attached && r.view.point.alive)
            .unwrap_or_else(|| panic!("no attached {kind:?}"))
    };
    let tip = find(Kind::RootTip);
    assert_eq!(
        brain.bid(&out(&tip.view, bare)),
        brain.bid(&out(&tip.view, 0))
    );
    let dropped = brain.bid(&out(&tip.view, bare + 1));
    assert_eq!(dropped.action, Action::Shed);
    let mut shaded = find(Kind::Needle).view.clone();
    shaded.point.shade_ticks = brain.needle_shade_ticks + 1;
    assert_eq!(brain.bid(&shaded), dropped);
    // A root that another grew from stays however long it is out, since the
    // other would go with it. A dead root stays while an anchor is strained,
    // as ever.
    let root = find(Kind::Root);
    assert_ne!(brain.bid(&out(&root.view, u32::MAX)).action, Action::Shed);
    let mut dead = out(&tip.view, u32::MAX);
    dead.point.alive = false;
    assert_eq!(brain.bid(&dead).action, Action::Wait);
}

/// The view of a root that waited beside open dirt as the seed grew in full
/// light.
fn waiting_root() -> View {
    let (_, rounds) = grow_under(300, |_| FULL);
    rounds
        .into_iter()
        .flat_map(|r| r.records)
        .find(|r| {
            matches!(r.view.point.kind, Kind::Root | Kind::RootTip)
                && r.view.point.attached
                && r.bid.action == Action::Wait
                && r.view.candidates.iter().any(|c| c.open[2])
        })
        .expect("no root waited beside open dirt")
        .view
}

/// The view taking up no water, with `spare` energy beyond its upkeep and
/// `store` water in store.
fn short_of_water(view: &View, spare: u64, store: u64) -> View {
    let mut view = view.clone();
    view.whole.intake[1] = 0;
    view.whole.intake[2] = view.whole.upkeep[2] + spare;
    view.whole.stores[1] = store;
    view
}

/// The view with every candidate's dirt supplying `water`.
fn watered(mut view: View, water: u16) -> View {
    for c in &mut view.candidates {
        if let Some(soil) = &mut c.soil {
            soil[1] = water;
        }
    }
    view
}

#[test]
fn a_tree_short_of_water_grows_roots_from_less_than_the_margin_once_its_store_is_under_half() {
    let root = waiting_root();
    let mut brain = Conifer::default();
    let capacity = root.whole.capacity[1];
    let (full, low) = (capacity.div_ceil(2), (capacity - 1) / 2);
    let margin = Conifer::margin(&root.whole) as u64;
    let short = |spare: u64, store: u64| short_of_water(&root, spare, store);
    // From the margin, a root short of water grows another, into the richest
    // soil first.
    let thirst = brain.bid(&short(margin, full));
    assert_eq!(thirst.action, Action::Grow(Role::Root));
    // With less to spare, it waits while the tree's store of water is at
    // least half full. Under half, it grows another from the surplus a branch
    // grows from, as it would from the margin, and with less than that waits.
    assert_eq!(brain.bid(&short(3, full)).action, Action::Wait);
    assert_eq!(brain.bid(&short(3, low)), thirst);
    assert_eq!(brain.bid(&short(2, low)).action, Action::Wait);
    // It grows only into dirt that supplies at least `root_soil` of the
    // water, where a new root takes up more than it costs. From the margin,
    // it grows into poorer dirt all the same.
    let least = brain.root_soil;
    let poor = |view: View| watered(view, least - 1);
    assert_eq!(brain.bid(&poor(short(3, low))).action, Action::Wait);
    assert_eq!(
        brain.bid(&poor(short(margin, full))).action,
        Action::Grow(Role::Root)
    );
    // With `root_soil` at `u16::MAX`, no root grows from less than the margin.
    let mut never = Conifer {
        root_soil: u16::MAX,
        ..Conifer::default()
    };
    assert_eq!(never.bid(&short(3, low)).action, Action::Wait);
}

#[test]
fn a_tree_short_of_water_grows_no_roots_into_dirt_that_supplies_none() {
    let root = waiting_root();
    let mut brain = Conifer::default();
    let margin = Conifer::margin(&root.whole) as u64;
    let short = short_of_water(&root, margin, root.whole.capacity[1]);
    // From the margin, a root short of water grows another into dirt that
    // supplies any water at all.
    assert_eq!(
        brain.bid(&watered(short.clone(), 1)).action,
        Action::Grow(Role::Root)
    );
    // Where the dirt supplies none, as in a drought, it waits: a new root
    // there would take up nothing.
    let dry = watered(short, 0);
    assert_eq!(brain.bid(&dry).action, Action::Wait);
    // Short of nutrients rather than water, it grows one into that dirt,
    // which supplies them.
    let mut hungry = dry;
    hungry.whole.intake[0] = 0;
    hungry.whole.intake[1] = 2 * (hungry.whole.upkeep[1] + 2);
    assert_eq!(brain.bid(&hungry).action, Action::Grow(Role::Root));
}

#[test]
fn a_grown_conifer_hangs_cones_and_drops_seeds_that_its_stores_pay_for() {
    let traits = Traits::default();
    let brain = Conifer::default();
    let (history, rounds) = grow_grove(1000, |_| FULL);
    let mut released = 0;
    for (tick, decisions) in rounds.iter().enumerate() {
        let (before, after) = (&history[tick], &history[tick + 1]);
        // Dropping a seed moves stores; the bed's ledger balances every tick.
        let (b, a, l) = (total(before), total(after), &after.ledger);
        for i in 0..3 {
            assert_eq!(
                a[i] + l.maintenance[i] + l.growth[i] + l.loss[i],
                b[i] + l.intake[i],
                "tick {tick}"
            );
        }
        let records = || decisions.iter().flat_map(|r| &r.records);
        // Cones hang below the tips of a grown tree's branches.
        for r in records().filter(|r| r.bid.action == Action::Grow(Role::Cone)) {
            assert!(r.view.whole.height >= brain.max_height, "tick {tick}");
            assert_eq!(r.view.point.kind, Kind::BranchTip);
            if let Outcome::Won(chosen) = r.outcome {
                assert_eq!(chosen, Some(DOWN_));
            }
        }
        // No tree carries more cones, or has more offspring, than its traits allow.
        let mut cones: BTreeMap<OrganismId, u16> = BTreeMap::new();
        for t in living(after, Role::Cone) {
            *cones.entry(t.organism).or_default() += 1;
        }
        assert!(cones.values().all(|n| *n <= traits.max_cones), "{cones:?}");
        let mut offspring: BTreeMap<OrganismId, u16> = BTreeMap::new();
        for parent in after.parents.values() {
            *offspring.entry(*parent).or_default() += 1;
        }
        assert!(offspring.values().all(|n| *n <= traits.max_offspring));
        // Each drop is a new organism: one root in the top row of dirt,
        // holding the seed's reserves, within the wind's reach of its cone.
        let drops: Vec<[i32; 2]> = records()
            .filter(|r| r.bid.action == Action::Release && r.outcome == Outcome::Won(None))
            .map(|r| {
                before
                    .tissues
                    .iter()
                    .find(|t| t.id == r.view.point.tissue)
                    .unwrap()
                    .cell
            })
            .collect();
        let seeds: Vec<&Tissue> = after
            .tissues
            .iter()
            .filter(|t| {
                after.parents.contains_key(&t.organism) && !before.parents.contains_key(&t.organism)
            })
            .collect();
        assert_eq!(seeds.len(), drops.len(), "tick {tick}");
        for seed in seeds {
            assert_eq!(
                (seed.role, seed.cell[1], seed.stores),
                (Role::Root, -1, traits.starting_reserves)
            );
            assert!(
                drops
                    .iter()
                    .any(|cone| (cone[0] - seed.cell[0]).abs() <= i32::from(traits.seed_drift))
            );
        }
        released += drops.len();
    }
    assert!(released >= 6, "{released}");
}

#[test]
fn seeds_sprout_only_into_light_and_otherwise_die_and_are_cleared() {
    let traits = Traits::default();
    let (history, rounds) = grow_grove(1200, |_| FULL);
    let (mut sprouted, mut cleared) = (0, 0);
    for (tick, decisions) in rounds.iter().enumerate() {
        for r in decisions.iter().flat_map(|r| &r.records) {
            let p = &r.view.point;
            if p.attached || r.view.whole.wood > 0 || r.bid.action != Action::Grow(Role::Wood) {
                continue;
            }
            // Every seed, planted or dropped, bids to sprout straight up. It
            // sprouts in light enough, and waits in the shade.
            let light = r.view.candidates[UP_].light;
            match r.outcome {
                Outcome::Won(Some(UP_)) => {
                    assert!(light.unwrap() >= traits.sprout_light);
                    sprouted += 1;
                }
                Outcome::Refused(Refusal::Shade) => {
                    assert!(light.is_none_or(|l| l < traits.sprout_light))
                }
                other => panic!("tick {tick}: {other:?}"),
            }
        }
        // A seed that never sprouts dies, and the grove clears it away.
        let gone = history[tick]
            .parents
            .keys()
            .filter(|o| !history[tick + 1].parents.contains_key(o))
            .count();
        cleared += gone;
    }
    assert!(sprouted >= 3 && cleared >= 3, "{sprouted} {cleared}");
}

#[test]
fn a_seed_in_dry_or_dark_dirt_never_sprouts_and_is_cleared() {
    for (limit, conditions) in [("dry", (1000, [1000, 0])), ("dark", (300, [1000; 2]))] {
        let (history, rounds) = grow_grove(300, |_| conditions);
        let refusal = if limit == "dry" {
            Refusal::Dry
        } else {
            Refusal::Shade
        };
        for r in rounds.iter().flatten().flat_map(|r| &r.records) {
            assert_eq!(r.outcome, Outcome::Refused(refusal), "{limit}");
        }
        assert!(history.last().unwrap().tissues.is_empty(), "{limit}");
    }
}

#[test]
fn a_grove_from_one_seed_replays_exactly() {
    let (a, _) = grow_grove(900, |_| FULL);
    let (b, _) = grow_grove(900, |_| FULL);
    assert!(a.last().unwrap().parents.len() >= 2);
    assert_eq!(a, b);
}

#[test]
fn even_a_watered_tree_exhausts_its_last_charge_in_darkness() {
    let config = grass::physiology();
    let mut saved = grown_conifer();
    for t in &mut saved.tissues {
        t.stores[2] = config.maintenance(t.role, t.size)[2];
    }
    let mut plants = Plants::new(config, GROWN_SEED).unwrap();
    let dark = Bed::new(&plants.observe(), (0, [1000; 2]));
    plants.admit(&saved, ORIGIN, Some(SUPPORT), &dark).unwrap();
    let full = total(&plants.observe())[2];
    for i in 0..511 {
        plants.tick(i, false, 1, &[], &dark).unwrap();
    }
    assert_eq!(total(&plants.observe())[2], full);
    plants.tick(511, false, 1, &[], &dark).unwrap();
    let depleted = plants.observe();
    assert_eq!(depleted.ledger.maintenance[2], full);
    assert_eq!(total(&depleted)[2], 0);
    plants.tick(512, false, 1, &[], &dark).unwrap();
    assert_eq!(plants.observe().ledger.unmet[2], full);
    for i in 513..720 {
        plants.tick(i, false, 1, &[], &dark).unwrap();
    }
    assert!(plants.observe().tissues.iter().all(|t| t.health == 0));
}
