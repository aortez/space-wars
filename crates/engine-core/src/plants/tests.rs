use super::*;

#[derive(Clone)]
struct Env {
    nutrients: u16,
    water: u16,
    light: u16,
    shade: Option<[i32; 2]>,
    /// A cell with no dirt in it.
    bare: Option<[i32; 2]>,
    space: bool,
    support: bool,
}
impl Default for Env {
    fn default() -> Self {
        Self {
            nutrients: 1000,
            water: 1000,
            light: 1000,
            shade: None,
            bare: None,
            space: true,
            support: true,
        }
    }
}
impl Environment for Env {
    fn exposure(&self, t: &Tissue) -> Exposure {
        Exposure {
            dirt_contact: self.bare != Some(t.cell),
            surface_contact: true,
            nutrients: self.nutrients,
            water: self.water,
            light: if self.shade == Some(t.cell) {
                0
            } else {
                self.light
            },
        }
    }
    fn space_available(&self, _: [i32; 2], _: Role, _: u16) -> bool {
        self.space
    }
    fn support_valid(&self, _: Option<Support>, _: [i32; 2]) -> bool {
        self.support
    }
}
fn plant() -> Plants {
    Plants::new(Config::default(), 123).unwrap()
}
fn seed(p: &mut Plants, role: Role, cell: [i32; 2], stores: Resources) -> u64 {
    p.seed(42, role, 1, cell, None, stores, &Env::default())
        .unwrap()
}
fn step(p: &mut Plants, env: &Env, intents: &[Intent]) {
    p.tick(p.tick, false, 1, intents, env).unwrap();
}
fn grow(parent: u64, role: Role, cell: [i32; 2]) -> Intent {
    Intent::Grow {
        parent,
        role,
        size: 1,
        cell,
        support: None,
    }
}
fn sum(p: &Plants) -> Resources {
    let mut total = [0; 3];
    for t in p.tissues.values() {
        add(&mut total, t.stores);
    }
    total
}
fn pair() -> Plants {
    let mut p = plant();
    let id = seed(&mut p, Role::Root, [0, 0], [20; 3]);
    step(&mut p, &Env::default(), &[grow(id, Role::Shoot, [1, 0])]);
    assert_eq!(p.ledger.results, vec![Ok(())]);
    p
}

#[test]
fn maintenance_without_growth_and_sustainable_paid_growth() {
    let mut p = pair();
    let env = Env::default();
    for _ in 0..100 {
        step(&mut p, &env, &[]);
        assert!(p.tissues.values().all(|t| t.health == 100));
        assert_eq!(p.ledger.maintenance, [2, 3, 3]);
        assert_eq!(p.ledger.unmet, [0; 3]);
    }
    let before = sum(&p);
    step(&mut p, &env, &[grow(1, Role::Runner, [0, 1])]);
    assert_eq!(p.ledger.growth, [2; 3]);
    assert_eq!(p.ledger.maintenance, [2, 3, 3]); // new runner first pays next tick
    for i in 0..3 {
        assert_eq!(
            sum(&p)[i] + p.ledger.maintenance[i] + p.ledger.growth[i] + p.ledger.loss[i],
            before[i] + p.ledger.intake[i]
        );
    }
    step(&mut p, &env, &[]);
    assert_eq!(p.ledger.maintenance, [3, 4, 4]);
    assert_eq!(p.observe().seed, 123);
    assert_eq!(p.observe().config.identity, 1);
}

#[test]
fn each_resource_independently_limits_and_recovers_before_death() {
    for resource in 0..3 {
        let mut p = pair();
        let mut env = Env::default();
        // Energy shortage without local shade: lower photosynthesis yield.
        match resource {
            0 => env.nutrients = 0,
            1 => env.water = 0,
            _ => p.config.shoot_energy_per_size = 0,
        }
        let mut damaged = false;
        for _ in 0..80 {
            step(&mut p, &env, &[]);
            if p.tissues.values().any(|t| t.health < 100) {
                damaged = true;
                break;
            }
        }
        assert!(damaged);
        assert!(p.ledger.unmet[resource] > 0);
        for i in 0..3 {
            if i != resource {
                assert_eq!(p.ledger.unmet[i], 0);
            }
        }
        assert!(p.tissues.values().all(|t| t.shade_ticks == 0));
        p.config.shoot_energy_per_size = 8;
        for _ in 0..12 {
            step(&mut p, &Env::default(), &[]);
        }
        assert!(p.tissues.values().all(|t| t.health == 100));
    }
}

#[test]
fn a_root_out_of_the_dirt_counts_its_bare_ticks_and_takes_no_damage_from_them() {
    // A root that loses its dirt takes nothing up and counts the ticks it
    // goes without, which, unlike shade, do no damage past the grace. The
    // shoot counts none. Back in the dirt, the root counts from zero again.
    let mut p = pair();
    let bare = Env {
        bare: Some([0, 0]),
        ..Env::default()
    };
    for ticks in 1..=p.config.grace_ticks + 2 {
        step(&mut p, &bare, &[]);
        assert_eq!(p.ledger.roots[&1].zero, [Some(UptakeZero::NoContact); 2]);
        assert_eq!(
            (p.tissues[&1].bare_ticks, p.tissues[&2].bare_ticks),
            (ticks, 0)
        );
        assert_eq!((p.tissues[&1].health, p.ledger.unmet), (100, [0; 3]));
    }
    step(&mut p, &Env::default(), &[]);
    assert_eq!(p.ledger.roots[&1].zero, [None; 2]);
    assert_eq!(p.tissues[&1].bare_ticks, 0);
}

#[test]
fn underground_roots_survive_but_attached_local_shade_dies_and_can_recover() {
    let mut p = pair();
    step(&mut p, &Env::default(), &[grow(2, Role::Shoot, [2, 0])]);
    let shade = Env {
        shade: Some([2, 0]),
        ..Env::default()
    };
    for _ in 0..4 {
        step(&mut p, &shade, &[]);
    }
    assert_eq!(p.tissues[&3].health, 80);
    assert_eq!(p.tissues[&1].health, 100);
    step(&mut p, &Env::default(), &[]);
    assert_eq!(p.tissues[&3].health, 90);
    for _ in 0..9 {
        step(&mut p, &shade, &[]);
    }
    assert_eq!(p.tissues[&3].health, 0);
    assert_eq!(p.tissues[&2].health, 100);
    // Roots have no local light requirement, despite their own zero exposure.
    let roots_dark = Env {
        shade: Some([0, 0]),
        ..Env::default()
    };
    for _ in 0..30 {
        step(&mut p, &roots_dark, &[]);
    }
    assert_eq!(p.tissues[&1].health, 100);
    assert_eq!(p.tissues[&3].health, 0);
    assert_eq!(p.tissues[&3].stores, [0; 3]);
}

#[test]
fn shade_extension_is_allowed_and_whole_darkness_has_bounded_survival() {
    let mut p = pair();
    let env = Env {
        light: 0,
        ..Env::default()
    };
    step(&mut p, &env, &[grow(2, Role::Shoot, [2, 0])]);
    assert_eq!(p.ledger.results, vec![Ok(())]);
    for _ in 0..100 {
        step(&mut p, &env, &[]);
    }
    assert!(p.tissues.values().all(|t| t.health == 0));
    step(&mut p, &Env::default(), &[grow(1, Role::Root, [0, 1])]);
    assert_eq!(p.ledger.intake, [0; 3]);
    assert_eq!(p.ledger.results, vec![Err(Rejection::Dead)]);
    assert!(p.tissues.values().all(|t| t.health == 0));
    assert_eq!(sum(&p), [0; 3]);
}

#[test]
fn rejection_is_atomic_for_space_support_cost_size_distance_and_dead_parent() {
    let cases = [
        (
            grow(1, Role::Root, [0, 1]),
            Env {
                space: false,
                ..Env::default()
            },
            Rejection::Space,
        ),
        (
            grow(1, Role::Root, [0, 1]),
            Env {
                support: false,
                ..Env::default()
            },
            Rejection::Support,
        ),
        (
            Intent::Grow {
                parent: 1,
                role: Role::Root,
                size: 0,
                cell: [0, 1],
                support: None,
            },
            Env::default(),
            Rejection::Invalid,
        ),
        (
            grow(1, Role::Root, [0, 2]),
            Env::default(),
            Rejection::Invalid,
        ),
        (
            grow(1, Role::Root, [0, 0]),
            Env::default(),
            Rejection::Invalid,
        ),
    ];
    for (intent, env, reason) in cases {
        let mut p = pair();
        let before = p.clone();
        assert_eq!(p.apply(&intent, &env), Err(reason));
        assert_eq!(p, before);
    }
    let mut p = plant();
    seed(&mut p, Role::Root, [0, 0], [0; 3]);
    let before = p.clone();
    assert_eq!(
        p.apply(&grow(1, Role::Root, [0, 1]), &Env::default()),
        Err(Rejection::Unaffordable)
    );
    assert_eq!(p, before);
    p.tissues.get_mut(&1).unwrap().health = 0;
    let before = p.clone();
    assert_eq!(
        p.apply(&grow(1, Role::Root, [0, 1]), &Env::default()),
        Err(Rejection::Dead)
    );
    assert_eq!(p, before);
}

#[test]
fn severing_partitions_by_capacity_and_disconnects_intake_without_identity_change() {
    let mut p = pair();
    p.normalize();
    let before = p.clone();
    let stores = sum(&p);
    p.sever(1, 2).unwrap();
    assert_eq!(sum(&p), stores);
    for id in [1, 2] {
        assert_eq!(p.tissues[&id].stores, before.tissues[&id].stores);
        assert_eq!(p.tissues[&id].policy, 42);
        assert_eq!(p.tissues[&id].organism, 1);
    }
    // Equal capacities: each resource differs by at most one unit.
    for i in 0..3 {
        assert!(p.tissues[&1].stores[i].abs_diff(p.tissues[&2].stores[i]) <= 1);
    }
    for _ in 0..100 {
        step(&mut p, &Env::default(), &[]);
    }
    assert_eq!(p.tissues[&1].health, 0); // no shoot energy
    assert_eq!(p.tissues[&2].health, 0); // no root water/nutrients
}

/// A root, wood grown from it and a shoot grown from the wood, whose wood and
/// shoot are then detached from the root.
#[test]
fn a_detached_fragment_is_an_organism_of_its_own_that_lives_on_its_share() {
    let env = Env::default();
    let grown = |config: Config| {
        let mut p = Plants::new(config, 123).unwrap();
        let root = seed(&mut p, Role::Root, [0, 0], [20; 3]);
        step(&mut p, &env, &[grow(root, Role::Wood, [0, 1])]);
        step(&mut p, &env, &[grow(2, Role::Shoot, [0, 2])]);
        assert_eq!(p.ledger.results, vec![Ok(())]);
        p
    };
    let mut p = grown(Config::default());
    let before = p.clone();
    let stores = sum(&p);
    let organism = p.detach(1, 2).unwrap();
    assert_ne!(organism, 1);
    assert_eq!(sum(&p), stores);
    assert_eq!(p.ledger.loss, before.ledger.loss);
    assert_eq!(p.tissues[&1].organism, 1);
    for id in [2, 3] {
        let (t, was) = (&p.tissues[&id], &before.tissues[&id]);
        assert_eq!((t.organism, t.policy, t.stores), (organism, 42, was.stores));
    }
    assert!(p.observe().parents.is_empty());
    assert_eq!(p.observe().connections, vec![(2, 3)]);
    let again = p.clone();
    assert_eq!(p.detach(1, 2), Err(Rejection::Invalid));
    assert_eq!(p, again);
    // The fragment pays its upkeep from its own share, with no root to take
    // in water and nutrients, and the root from its own, with no shoot to
    // take in energy, so both die.
    for _ in 0..100 {
        step(&mut p, &env, &[]);
    }
    assert!(p.tissues.values().all(|t| t.health == 0));
    // A fragment needs room for another organism.
    let mut p = grown(Config {
        max_organisms: 1,
        ..Config::default()
    });
    let before = p.clone();
    assert_eq!(p.detach(1, 2), Err(Rejection::OrganismLimit));
    assert_eq!(p, before);
}

#[test]
fn unequal_capacity_partition_removal_and_capacity_loss_are_conservative() {
    let mut p = pair();
    step(&mut p, &Env::default(), &[grow(1, Role::Runner, [0, 1])]);
    let group = vec![1, 2, 3];
    p.distribute(&group, [45; 3]);
    assert_eq!(p.tissues[&1].stores, [18; 3]);
    assert_eq!(p.tissues[&2].stores, [18; 3]);
    assert_eq!(p.tissues[&3].stores, [9; 3]);
    let before = sum(&p);
    let lost = p.tissues[&3].stores;
    let previous = p.ledger.loss;
    p.remove(3).unwrap();
    for i in 0..3 {
        assert_eq!(sum(&p)[i] + lost[i], before[i]);
        assert_eq!(p.ledger.loss[i] - previous[i], lost[i]);
    }
    let mut p = plant();
    p.seed(42, Role::Root, 2, [0, 0], None, [40; 3], &Env::default())
        .unwrap();
    p.resize_storage(1, 1).unwrap();
    assert_eq!(sum(&p), [20; 3]);
    assert_eq!(p.ledger.loss, [20; 3]);
    let before = p.clone();
    assert_eq!(p.resize_storage(1, 2), Err(Rejection::Invalid));
    assert_eq!(p, before);
}

#[test]
fn simultaneous_damage_validates_before_charging_each_tissue_once() {
    let mut p = pair();
    step(&mut p, &Env::default(), &[grow(2, Role::Root, [2, 0])]);
    let before = p.clone();
    assert_eq!(p.damage_many(&[2, 1, 99], 100), Err(Rejection::Invalid));
    assert_eq!(p, before);
    p.damage_many(&[2, 1, 2], 10).unwrap();
    assert_eq!(p.tissues[&2].health, before.tissues[&2].health - 10);
    let loss = p.ledger.loss;
    let survivor = p.tissues[&3].stores;
    let mut reversed = p.clone();
    p.damage_many(&[1, 2], 100).unwrap();
    reversed.damage_many(&[2, 1], 100).unwrap();
    assert_eq!(p, reversed);
    assert_eq!(sum(&p), survivor);
    for i in 0..3 {
        assert_eq!(p.ledger.loss[i] - loss[i], sum(&before)[i] - survivor[i]);
    }
}

#[test]
fn death_of_bridge_loses_its_share_and_stops_resource_transfer() {
    let mut p = pair();
    step(&mut p, &Env::default(), &[grow(2, Role::Root, [2, 0])]);
    let env = Env {
        shade: Some([1, 0]),
        ..Env::default()
    };
    for _ in 0..8 {
        let before = sum(&p);
        step(&mut p, &env, &[]);
        for i in 0..3 {
            assert_eq!(
                before[i] + p.ledger.intake[i],
                sum(&p)[i] + p.ledger.maintenance[i] + p.ledger.loss[i]
            );
        }
    }
    assert_eq!(p.tissues[&2].health, 0);
    assert_eq!(p.components(), vec![vec![1], vec![3]]);
    assert_eq!(p.tissues[&2].stores, [0; 3]);
    for _ in 0..100 {
        step(&mut p, &Env::default(), &[]);
    }
    assert!(p.tissues.values().all(|t| t.health == 0));
}

#[test]
fn work_counts_organisms_allocation_and_invalid_inputs_are_bounded() {
    let mut c = Config::default();
    c.max_tissues = 2;
    c.max_organisms = 1;
    c.max_intents = 1;
    let mut p = Plants::new(c, 0).unwrap();
    seed(&mut p, Role::Root, [0, 0], [20; 3]);
    assert_eq!(
        p.seed(42, Role::Root, 1, [5, 0], None, [0; 3], &Env::default()),
        Err(Rejection::OrganismLimit)
    );
    let before = p.clone();
    assert_eq!(
        p.tick(
            0,
            false,
            1,
            &[grow(1, Role::Root, [0, 1]), grow(1, Role::Root, [0, 1])],
            &Env::default()
        ),
        Err(Rejection::WorkLimit)
    );
    assert_eq!(p, before);
    step(&mut p, &Env::default(), &[grow(1, Role::Shoot, [1, 0])]);
    assert_eq!(
        p.apply(&grow(1, Role::Runner, [0, 1]), &Env::default()),
        Err(Rejection::TissueLimit)
    );
    p.apply(
        &Intent::Allocate {
            tissue: 2,
            priority: 10,
        },
        &Env::default(),
    )
    .unwrap();
    assert_eq!(p.observe().tissues[1].allocation, 10);
    let before = p.clone();
    assert_eq!(
        p.tick(
            p.tick,
            false,
            1,
            &[],
            &Env {
                light: 1001,
                ..Env::default()
            }
        ),
        Err(Rejection::Invalid)
    );
    assert_eq!(p, before);
    let mut c = Config::default();
    c.max_tissues = 1025;
    assert_eq!(Plants::new(c, 0), Err(Rejection::Invalid));
}

#[test]
fn paused_zero_duplicate_and_seeded_replay_ignore_render_schedule() {
    use crate::rng::{random_unit_f32, seeded_rng};
    fn replay(batch: usize) -> Vec<Observation> {
        let mut p = pair();
        let mut rng = seeded_rng(p.seed);
        let mut history = Vec::new();
        for _ in 0..(60 / batch) {
            for _ in 0..batch {
                let env = Env {
                    light: if random_unit_f32(&mut rng) < 0.5 {
                        0
                    } else {
                        1000
                    },
                    ..Env::default()
                };
                let before = p.clone();
                p.tick(p.tick, true, 1, &[grow(1, Role::Root, [0, 1])], &env)
                    .unwrap();
                p.tick(p.tick, false, 0, &[], &env).unwrap();
                assert_eq!(p, before);
                step(&mut p, &env, &[]);
                let before = p.clone();
                assert_eq!(
                    p.tick(p.tick - 1, false, 1, &[], &env),
                    Err(Rejection::Stale)
                );
                assert_eq!(p, before);
                history.push(p.observe());
            }
        }
        history
    }
    assert_eq!(replay(1), replay(10));
}

#[test]
fn tick_rejections_do_not_spend_and_conflicting_growth_commits_only_once() {
    let mut rejected = pair();
    let mut control = rejected.clone();
    step(&mut control, &Env::default(), &[]);
    step(
        &mut rejected,
        &Env::default(),
        &[grow(1, Role::Shoot, [9, 9])],
    );
    assert_eq!(rejected.ledger.results, vec![Err(Rejection::Invalid)]);
    rejected.ledger.results.clear();
    assert_eq!(rejected, control);
    let before = sum(&control);
    step(
        &mut control,
        &Env::default(),
        &[grow(1, Role::Runner, [0, 1]), grow(1, Role::Runner, [0, 1])],
    );
    assert_eq!(control.ledger.results, vec![Ok(()), Err(Rejection::Space)]);
    assert_eq!(control.tissues.len(), 3);
    assert_eq!(control.ledger.growth, [2; 3]);
    for i in 0..3 {
        assert_eq!(
            before[i] + control.ledger.intake[i],
            sum(&control)[i]
                + control.ledger.maintenance[i]
                + control.ledger.growth[i]
                + control.ledger.loss[i]
        );
    }
}

#[test]
fn role_size_upkeep_and_allocation_cannot_waive_maintenance() {
    let mut p = plant();
    p.seed(42, Role::Root, 2, [0, 0], None, [40; 3], &Env::default())
        .unwrap();
    step(&mut p, &Env::default(), &[]);
    assert_eq!(p.ledger.maintenance, [2; 3]);
    let mut p = pair();
    p.apply(
        &Intent::Allocate {
            tissue: 2,
            priority: 100,
        },
        &Env::default(),
    )
    .unwrap();
    // Drain the shared pool. Higher priority is paid first, but every tissue's
    // complete bill remains in maintenance + unmet.
    for t in p.tissues.values_mut() {
        t.stores = [0; 3];
    }
    let env = Env {
        nutrients: 0,
        water: 0,
        light: 0,
        ..Env::default()
    };
    step(&mut p, &env, &[]);
    assert_eq!(p.ledger.unmet, [2, 3, 3]);
    assert_eq!(p.ledger.maintenance, [0; 3]);
}

#[test]
fn brain_observation_is_owned_and_host_queries_are_bounded() {
    use std::cell::Cell;
    struct Counting {
        samples: Cell<usize>,
        sites: Cell<usize>,
        supports: Cell<usize>,
    }
    impl Environment for Counting {
        fn exposure(&self, t: &Tissue) -> Exposure {
            self.samples.set(self.samples.get() + 1);
            Env::default().exposure(t)
        }
        fn space_available(&self, _: [i32; 2], _: Role, _: u16) -> bool {
            self.sites.set(self.sites.get() + 1);
            true
        }
        fn support_valid(&self, _: Option<Support>, _: [i32; 2]) -> bool {
            self.supports.set(self.supports.get() + 1);
            true
        }
    }
    struct Brain;
    impl PlantBrain for Brain {
        fn decide(&mut self, observation: &Observation) -> Vec<Intent> {
            vec![grow(observation.tissues[0].id, Role::Runner, [0, 1])]
        }
    }
    let mut p = pair();
    let before = p.clone();
    let mut observation = p.observe();
    observation.tissues[0].health = 0;
    assert_eq!(p, before);
    let intents = Brain.decide(&p.observe());
    let env = Counting {
        samples: Cell::new(0),
        sites: Cell::new(0),
        supports: Cell::new(0),
    };
    p.tick(p.tick, false, 1, &intents, &env).unwrap();
    assert_eq!(env.samples.get(), 2);
    assert_eq!(env.sites.get(), 1);
    assert_eq!(env.supports.get(), 1);
}

#[test]
fn paid_development_conserves_resources_and_preserves_identity_at_cap() {
    let mut p = pair();
    p.config.max_tissues = 2;
    // Isolate runtime accounting from the separately tuned grass profile.
    p.config.root_intake_per_size = [10, 10, 0];
    let id = 2;
    let original = p.tissues[&id].clone();
    let edges = p.edges.clone();
    for n in 1..=8 {
        let before = sum(&p);
        step(&mut p, &Env::default(), &[Intent::Develop { tissue: id }]);
        assert_eq!(p.ledger.results, vec![Ok(())]);
        for i in 0..3 {
            assert_eq!(
                before[i] + p.ledger.intake[i],
                sum(&p)[i] + p.ledger.maintenance[i] + p.ledger.growth[i] + p.ledger.loss[i]
            );
        }
        let t = &p.tissues[&id];
        assert_eq!(t.size, 1 + n / 4);
        assert_eq!(t.development, [u64::from(n % 4); 3]);
        assert_eq!(t.invested, [u64::from(n); 3]);
        assert_eq!(
            (t.id, t.organism, t.policy, t.cell, t.support),
            (
                original.id,
                original.organism,
                original.policy,
                original.cell,
                original.support
            )
        );
        assert_eq!(p.edges, edges);
        // This tick used the old size even when enlargement committed.
        assert_eq!(
            p.ledger.maintenance,
            [
                1 + u64::from(1 + (n - 1) / 4),
                1 + 2 * u64::from(1 + (n - 1) / 4),
                1 + 2 * u64::from(1 + (n - 1) / 4)
            ]
        );
    }
    let before = p.clone();
    assert_eq!(
        p.apply(&Intent::Develop { tissue: id }, &Env::default()),
        Err(Rejection::Invalid)
    );
    assert_eq!(p, before);
}

#[test]
fn development_refusals_are_atomic_and_shade_retains_paid_work() {
    let mut p = pair();
    let intent = Intent::Develop { tissue: 2 };
    step(&mut p, &Env::default(), &[intent.clone()]);
    let progress = p.tissues[&2].development;
    for (env, expected) in [
        (
            Env {
                support: false,
                ..Env::default()
            },
            Rejection::Support,
        ),
        (
            Env {
                space: false,
                ..Env::default()
            },
            Rejection::Space,
        ),
    ] {
        let before = p.clone();
        assert_eq!(p.apply(&intent, &env), Err(expected));
        assert_eq!(p, before);
    }
    step(
        &mut p,
        &Env {
            shade: Some([1, 0]),
            ..Env::default()
        },
        &[intent.clone()],
    );
    assert_eq!(p.ledger.results, vec![Err(Rejection::Shade)]);
    assert_eq!(p.tissues[&2].development, progress);
    step(&mut p, &Env::default(), &[intent.clone()]);
    assert_eq!(p.tissues[&2].development, [2; 3]);
    p.sever(1, 2).unwrap();
    p.tissues.get_mut(&2).unwrap().stores = [0; 3];
    let before = p.clone();
    assert_eq!(
        p.apply(&intent, &Env::default()),
        Err(Rejection::Unaffordable)
    );
    assert_eq!(p, before);
    p.damage(2, 100).unwrap();
    let before = p.clone();
    assert_eq!(p.apply(&intent, &Env::default()), Err(Rejection::Dead));
    assert_eq!(p, before);
}

#[test]
fn wood_gathers_nothing_needs_no_light_and_pays_upkeep_on_its_sapwood() {
    let mut p = plant();
    let dark = Env {
        light: 0,
        ..Env::default()
    };
    let thin = seed(&mut p, Role::Wood, [0, 0], [20; 3]);
    // Of size 16, a beam four widths across, it has heartwood three across
    // inside sapwood half a width deep: 7 of its sizes pay upkeep.
    let thick = p
        .seed(42, Role::Wood, 16, [5, 0], None, [320; 3], &dark)
        .unwrap();
    for tick in 1..=45u64 {
        step(&mut p, &dark, &[]);
        // Contact and light are offered to every tissue here; wood takes neither.
        assert_eq!(p.ledger.intake, [0; 3]);
        assert!(p.ledger.roots.is_empty() && p.ledger.surfaces.is_empty());
        assert_eq!(p.tissues[&thick].stores, [320 - 7 * tick; 3]);
        assert_eq!(p.tissues[&thick].shade_ticks, 0);
        assert_eq!(p.ledger.waiting[&thick], WaitReason::Idle);
        if tick <= 20 {
            assert_eq!(p.ledger.maintenance, [1 + 7; 3]);
            assert_eq!(p.tissues[&thin].stores, [20 - tick; 3]);
            assert_eq!(p.tissues[&thin].shade_ticks, 0);
            assert_eq!(p.ledger.waiting[&thin], WaitReason::Idle);
        } else if tick == 21 {
            // Capacity scales with the whole size, so full reserves last
            // longer in the thicker wood.
            assert_eq!(p.ledger.waiting[&thin], WaitReason::Shortage);
        }
    }
    step(&mut p, &dark, &[]);
    assert_eq!(p.ledger.waiting[&thick], WaitReason::Shortage);
}

#[test]
fn only_woods_sapwood_is_alive_and_pays_upkeep() {
    let mut config = Config::default();
    let living = |config: &Config| -> Vec<u16> {
        (1..=16)
            .map(|n| config.living_size(Role::Wood, n))
            .collect()
    };
    // Sapwood half a width deep: 2√n − 1 of size n, rounded up.
    assert_eq!(
        living(&config),
        [1, 2, 3, 3, 4, 4, 5, 5, 5, 6, 6, 6, 7, 7, 7, 7]
    );
    assert_eq!(config.maintenance(Role::Wood, 16), [7; 3]);
    for role in [
        Role::Root,
        Role::Runner,
        Role::Shoot,
        Role::Moss,
        Role::Cone,
    ] {
        assert_eq!(config.living_size(role, 16), 16, "{role:?}");
        assert_eq!(
            config.maintenance(role, 16),
            config.maintenance_per_size[role.index()].map(|v| v * 16),
            "{role:?}"
        );
    }
    // A quarter of a width deep: √n − 1/4, rounded up.
    config.sapwood = 250;
    assert_eq!(
        living(&config),
        [1, 2, 2, 2, 2, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4]
    );
    config.sapwood = u16::MAX;
    assert_eq!(living(&config), (1..=16).collect::<Vec<u16>>());
    assert!(Plants::new(config.clone(), 0).is_ok());
    // Wood with no sapwood would cost nothing to keep.
    config.sapwood = 0;
    assert_eq!(Plants::new(config, 0), Err(Rejection::Invalid));
}

#[test]
fn wood_thickens_toward_its_construction_rate_to_the_size_limit() {
    let mut p = plant();
    p.config.max_size = 3;
    let env = Env::default();
    let root = p
        .seed(42, Role::Root, 3, [0, 0], None, [60; 3], &env)
        .unwrap();
    step(&mut p, &env, &[grow(root, Role::Wood, [0, 1])]);
    let rate = p.config.growth_per_size[Role::Wood.index()];
    assert_eq!(
        (p.ledger.results.clone(), p.ledger.growth),
        (vec![Ok(())], rate)
    );
    let wood = 2;
    let develop = Intent::Develop { tissue: wood };
    // Nutrients and water complete their part of a step before energy does.
    let paid = [
        [1, 1, 1],
        [1, 1, 1],
        [0, 0, 1],
        [0, 0, 1],
        [0, 0, 1],
        [0, 0, 1],
    ];
    for size in 2..=3u16 {
        for (n, cost) in paid.iter().enumerate() {
            let (before, growth) = (sum(&p), p.ledger.growth);
            assert_eq!(p.apply(&develop, &env), Ok(()));
            for i in 0..3 {
                assert_eq!(p.ledger.growth[i], growth[i] + cost[i]);
                assert_eq!(sum(&p)[i], before[i] - cost[i]);
            }
            let t = &p.tissues[&wood];
            let complete = n + 1 == paid.len();
            assert_eq!(t.size, if complete { size } else { size - 1 });
            if complete {
                assert_eq!(t.development, [0; 3]);
            }
        }
        // Thickened to `size`, the segment has cost what building it there would.
        let t = &p.tissues[&wood];
        assert_eq!(t.invested, rate.map(|v| v * u64::from(size - 1)));
        assert_eq!(p.capacity(wood), [20 * u64::from(size); 3]);
    }
    let before = p.clone();
    assert_eq!(p.apply(&develop, &env), Err(Rejection::Invalid));
    assert_eq!(p, before);
    // New size takes effect in the next tick's upkeep.
    step(&mut p, &env, &[]);
    assert_eq!(p.ledger.maintenance, [3 + 3; 3]);
}

#[test]
fn development_targets_by_role_and_size() {
    let config = Config::default();
    let wood = config.growth_per_size[Role::Wood.index()];
    for (role, size, target) in [
        (Role::Shoot, 1, Some(config.development_per_size)),
        (Role::Shoot, 2, Some(config.development_per_size)),
        (Role::Shoot, 3, None),
        (Role::Wood, 1, Some(wood)),
        (Role::Wood, 15, Some(wood)),
        (Role::Wood, 16, None),
        (Role::Cone, 1, Some(config.development_per_size)),
        (Role::Cone, 2, Some(config.development_per_size)),
        (Role::Cone, 3, None),
        (Role::Root, 1, None),
        (Role::Runner, 1, None),
        (Role::Moss, 1, None),
    ] {
        assert_eq!(
            config.development_target(role, size),
            target,
            "{role:?} {size}"
        );
    }
    let mut p = plant();
    for (role, cell) in [
        (Role::Root, [0, 0]),
        (Role::Runner, [1, 0]),
        (Role::Moss, [2, 0]),
    ] {
        let id = seed(&mut p, role, cell, [10; 3]);
        let before = p.clone();
        assert_eq!(
            p.apply(&Intent::Develop { tissue: id }, &Env::default()),
            Err(Rejection::Invalid)
        );
        assert_eq!(p, before);
    }
}

#[test]
fn shedding_drops_a_tissue_and_what_grew_from_it_and_loses_their_shares() {
    let mut p = plant();
    let env = Env::default();
    let root = p
        .seed(42, Role::Root, 3, [0, 0], None, [60; 3], &env)
        .unwrap();
    // A trunk of two wood cells, a branch of one with a needle at its end, and
    // a needle on the trunk.
    for intent in [
        grow(root, Role::Wood, [0, 1]),
        grow(2, Role::Wood, [0, 2]),
        grow(3, Role::Wood, [1, 2]),
        grow(4, Role::Shoot, [2, 2]),
        grow(3, Role::Shoot, [-1, 2]),
    ] {
        step(&mut p, &env, &[intent]);
        assert_eq!(p.ledger.results, vec![Ok(())]);
    }
    p.damage(5, 100).unwrap();
    // Neither a seed nor unknown tissue can be shed.
    for tissue in [root, 99] {
        let before = p.clone();
        assert_eq!(
            p.apply(&Intent::Shed { tissue }, &env),
            Err(Rejection::Invalid)
        );
        assert_eq!(p, before);
    }
    // The branch goes with its dead needle, and its share is lost.
    let (before, loss, share) = (sum(&p), p.ledger.loss, p.tissues[&4].stores);
    assert_ne!(share, [0; 3]);
    assert_eq!(p.apply(&Intent::Shed { tissue: 4 }, &env), Ok(()));
    assert_eq!(
        p.tissues.keys().copied().collect::<Vec<_>>(),
        vec![1, 2, 3, 6]
    );
    assert_eq!(p.edges, BTreeSet::from([(1, 2), (2, 3), (3, 6)]));
    for i in 0..3 {
        assert_eq!(p.ledger.loss[i], loss[i] + share[i]);
        assert_eq!(sum(&p)[i], before[i] - share[i]);
    }
    // Dead tissue can be shed on its own, in a tick, with the ledger balanced.
    p.damage(6, 100).unwrap();
    let before = sum(&p);
    step(&mut p, &env, &[Intent::Shed { tissue: 6 }]);
    assert_eq!(p.ledger.results, vec![Ok(())]);
    assert_eq!(p.tissues.keys().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
    let (after, l) = (sum(&p), &p.ledger);
    let spent: Resources =
        std::array::from_fn(|i| after[i] + l.maintenance[i] + l.growth[i] + l.loss[i]);
    assert_eq!(spent, std::array::from_fn(|i| before[i] + l.intake[i]));
}

#[test]
fn a_ripe_cone_drops_with_a_seed_that_its_stores_pay_for() {
    let mut p = plant();
    let env = Env::default();
    let root = p
        .seed(42, Role::Root, 3, [0, 0], None, [60; 3], &env)
        .unwrap();
    // A trunk with a needle above it and a cone beside it.
    for intent in [
        grow(root, Role::Wood, [0, 1]),
        grow(2, Role::Shoot, [0, 2]),
        grow(2, Role::Cone, [1, 1]),
    ] {
        step(&mut p, &env, &[intent]);
        assert_eq!(p.ledger.results, vec![Ok(())]);
    }
    let release = |tissue, cell, stores| Intent::Release {
        cone: tissue,
        role: Role::Root,
        size: 1,
        cell,
        support: None,
        stores,
    };
    let refused = |p: &mut Plants, intent: Intent, rejection| {
        let before = p.clone();
        assert_eq!(p.apply(&intent, &env), Err(rejection), "{intent:?}");
        assert_eq!(*p, before);
    };
    // An unripe cone does not drop, nor does anything but a cone.
    refused(&mut p, release(4, [5, 0], [5; 3]), Rejection::Invalid);
    refused(&mut p, release(3, [5, 0], [5; 3]), Rejection::Invalid);
    while p.tissues[&4].size < 3 {
        step(&mut p, &env, &[Intent::Develop { tissue: 4 }]);
        assert_eq!(p.ledger.results, vec![Ok(())]);
    }
    // A ripe cone's seed must fit a free cell, hold no more than its tissue
    // can, cost no more than the stores hold, and fit the organism limit.
    let pool = sum(&p);
    refused(&mut p, release(4, [0, 1], [5; 3]), Rejection::Space);
    refused(&mut p, release(4, [5, 0], [21; 3]), Rejection::Invalid);
    let mut short = p.clone();
    for t in short.tissues.values_mut() {
        t.stores[1] = 0;
    }
    refused(
        &mut short,
        release(4, [5, 0], [5; 3]),
        Rejection::Unaffordable,
    );
    let mut full = p.clone();
    full.config.max_organisms = 1;
    refused(
        &mut full,
        release(4, [5, 0], [5; 3]),
        Rejection::OrganismLimit,
    );
    // The cone leaves with its edge, and its seed is a new organism holding
    // exactly the stores it was given. Nothing is created: every unit the
    // seed holds left the tree's stores.
    let (loss, cone_share) = (p.ledger.loss, p.tissues[&4].stores);
    assert_ne!(cone_share, [0; 3]);
    assert_eq!(p.apply(&release(4, [5, 0], [5, 6, 7]), &env), Ok(()));
    assert_eq!(
        p.tissues.keys().copied().collect::<Vec<_>>(),
        vec![1, 2, 3, 5]
    );
    assert_eq!(p.edges, BTreeSet::from([(1, 2), (2, 3)]));
    let seed = &p.tissues[&5];
    assert_eq!(
        (
            seed.organism,
            seed.policy,
            seed.role,
            seed.cell,
            seed.stores
        ),
        (2, 42, Role::Root, [5, 0], [5, 6, 7])
    );
    assert_eq!(p.ledger.loss, loss);
    assert_eq!(sum(&p), pool);
    let tree: Resources = std::array::from_fn(|i| {
        p.tissues
            .values()
            .filter(|t| t.organism == 1)
            .map(|t| t.stores[i])
            .sum()
    });
    assert_eq!(tree, [pool[0] - 5, pool[1] - 6, pool[2] - 7]);
    assert_eq!(p.observe().parents, BTreeMap::from([(2, 1)]));
    // The seed grew from nothing, so it cannot be shed, and its lineage goes
    // when its tissue does.
    refused(&mut p, Intent::Shed { tissue: 5 }, Rejection::Invalid);
    p.remove(5).unwrap();
    assert!(p.observe().parents.is_empty());
}

#[test]
fn a_cone_with_tissue_grown_from_it_does_not_drop_and_drops_balance_a_tick() {
    let mut p = plant();
    let env = Env::default();
    let root = p
        .seed(42, Role::Root, 3, [0, 0], None, [60; 3], &env)
        .unwrap();
    for intent in [
        grow(root, Role::Wood, [0, 1]),
        grow(2, Role::Shoot, [0, 2]),
        grow(2, Role::Cone, [1, 1]),
        grow(2, Role::Cone, [-1, 1]),
    ] {
        step(&mut p, &env, &[intent]);
    }
    while p.tissues[&4].size < 3 || p.tissues[&5].size < 3 {
        step(
            &mut p,
            &env,
            &[Intent::Develop { tissue: 4 }, Intent::Develop { tissue: 5 }],
        );
    }
    // Something grown from a cone keeps it on the tree.
    step(&mut p, &env, &[grow(5, Role::Shoot, [-1, 2])]);
    assert_eq!(p.ledger.results, vec![Ok(())]);
    let release = |cone, cell| Intent::Release {
        cone,
        role: Role::Root,
        size: 1,
        cell,
        support: None,
        stores: [5; 3],
    };
    let before = sum(&p);
    step(&mut p, &env, &[release(5, [-5, 0]), release(4, [5, 0])]);
    assert_eq!(p.ledger.results, vec![Err(Rejection::Invalid), Ok(())]);
    // The tick's ledger balances with the drop in it.
    let (after, l) = (sum(&p), &p.ledger);
    let spent: Resources =
        std::array::from_fn(|i| after[i] + l.maintenance[i] + l.growth[i] + l.loss[i]);
    assert_eq!(spent, std::array::from_fn(|i| before[i] + l.intake[i]));
}

#[test]
fn an_established_organism_is_admitted_whole_where_it_fits_and_lives_on_its_reserves() {
    // A root with a shoot grown from it, and a runner from the root, grown
    // here and then taken.
    let mut grown = pair();
    let env = Env::default();
    step(&mut grown, &env, &[grow(1, Role::Runner, [0, -1])]);
    step(&mut grown, &env, &[]);
    let o = grown.observe();
    let established = Established::of(&o, 1).unwrap();
    assert_eq!(established.age, o.tick);
    assert_eq!(
        established
            .tissues
            .iter()
            .map(|t| (t.role, t.cell))
            .collect::<Vec<_>>(),
        [
            (Role::Root, [0, 0]),
            (Role::Shoot, [1, 0]),
            (Role::Runner, [0, -1])
        ]
    );
    assert_eq!(established.connections, [[1, 0], [2, 0]]);

    // Another runtime, with a tissue of its own beside where it lands.
    let mut p = plant();
    seed(&mut p, Role::Root, [10, 1], [5; 3]);
    let before = p.observe();
    // A cell it would take is held, or the host has no room or support
    // there: nothing is admitted.
    for (origin, env) in [
        ([10, 1], Env::default()),
        ([10, 2], Env::default()),
        (
            [20, 0],
            Env {
                space: false,
                ..Env::default()
            },
        ),
        (
            [20, 0],
            Env {
                support: false,
                ..Env::default()
            },
        ),
    ] {
        let refused = p.admit(&established, origin, None, &env).unwrap_err();
        assert!(matches!(refused, Rejection::Space | Rejection::Support));
        assert_eq!(p.observe(), before);
    }
    // Stores beyond capacity, development past the next size, tissue not
    // grown from one before it, tissue grown from two, and a seed away from
    // the cell the others are placed from are invalid.
    let mut over = established.clone();
    over.tissues[1].stores[2] = 1_000_000;
    let mut developed = established.clone();
    developed.tissues[0].development = [1; 3];
    let mut orphan = established.clone();
    orphan.connections = vec![[2, 0]];
    let mut twice = established.clone();
    twice.connections = vec![[1, 0], [2, 0], [2, 1]];
    let mut moved = established.clone();
    for t in &mut moved.tissues {
        t.cell[0] += 1;
    }
    for bad in [over, developed, orphan, twice, moved] {
        assert_eq!(p.admit(&bad, [20, 0], None, &env), Err(Rejection::Invalid));
        assert_eq!(p.observe(), before);
    }

    let admitted = p.admit(&established, [20, 0], None, &env).unwrap();
    assert_eq!(admitted.organism, 2);
    assert_eq!(admitted.tissues, [2, 3, 4]);
    let reserves = established.tissues.iter().fold([0; 3], |mut sum, t| {
        add(&mut sum, t.stores);
        sum
    });
    assert_eq!(admitted.reserves, reserves);
    assert_eq!(admitted.sizes, [1, 1, 1, 0, 0, 0]);
    // It is the organism it was, at its new cells, with new IDs and no
    // lineage, and nothing was taken in or paid for it.
    let o = p.observe();
    assert_eq!(
        Established::of(&o, 2).unwrap(),
        Established {
            age: o.tick,
            ..established.clone()
        }
    );
    assert_eq!(o.connections, [(2, 3), (2, 4)]);
    assert!(o.parents.is_empty());
    assert_eq!(o.ledger, before.ledger);
    // It lives on as it did where it grew.
    let mut there = grown;
    for _ in 0..20 {
        step(&mut p, &env, &[]);
        step(&mut there, &env, &[]);
    }
    let (here, there) = (p.observe(), there.observe());
    for (a, b) in here.tissues[1..].iter().zip(&there.tissues) {
        assert_eq!((a.health, a.stores), (b.health, b.stores));
    }
    // A full runtime refuses it.
    let mut full = Plants::new(
        Config {
            max_tissues: 2,
            max_organisms: 2,
            ..Config::default()
        },
        1,
    )
    .unwrap();
    assert_eq!(
        full.admit(&established, [0, 0], None, &env),
        Err(Rejection::TissueLimit)
    );
    let mut one = Plants::new(
        Config {
            max_organisms: 1,
            ..Config::default()
        },
        1,
    )
    .unwrap();
    seed(&mut one, Role::Root, [10, 1], [5; 3]);
    assert_eq!(
        one.admit(&established, [0, 0], None, &env),
        Err(Rejection::OrganismLimit)
    );
}

fn flowering_grass() -> (Plants, grass::Grass) {
    let mut p = Plants::new(grass::physiology(), 218).unwrap();
    let g = grass::Grass::new(
        grass::Traits::default(),
        [0, 0],
        [1, 0],
        Support {
            body: 4,
            generation: 7,
        },
    )
    .unwrap();
    let env = Env::default();
    let root = g.plant(&mut p, &env).unwrap();
    step(
        &mut p,
        &env,
        &[Intent::Grow {
            parent: root,
            role: Role::Shoot,
            size: 2,
            cell: g.up,
            support: Some(g.support),
        }],
    );
    for _ in 1..6 {
        p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
        step(&mut p, &env, &[]);
    }
    assert_eq!(p.tissues.len(), 2);
    (p, g)
}

#[test]
fn grass_seed_has_one_paid_endowment_and_retains_lineage_after_the_parent_is_gone() {
    let (mut p, g) = flowering_grass();
    let env = Env::default();
    let before = sum(&p);
    let parent = p.tissues[&1].organism;
    p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
    let seed = p.grass_seeds.pending.clone().unwrap();
    assert_eq!(seed.parent, parent);
    assert_eq!(seed.grass.origin[0], 0);
    assert_eq!(seed.grass.origin[1].abs(), 3);
    assert_eq!(p.ledger.growth, [6; 3]);
    assert_eq!(sum(&p), before.map(|x| x - 24));
    assert_eq!(seed.grass.traits.starting_reserves, [18; 3]);
    let paid = p.clone();
    p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
    assert_eq!(p, paid);
    p.remove_many(&[1, 2]).unwrap();
    for _ in 0..3 {
        step(&mut p, &env, &[]);
        assert_eq!(p.reproduce_grass(&env, 32, |_| None), None);
    }
    assert!(p.grass_seed_ready(&env, 32));
    step(&mut p, &env, &[]);
    let (child, patch) = p.reproduce_grass(&env, 32, |_| None).unwrap();
    assert_eq!(patch, seed.grass);
    assert_ne!(child, parent);
    assert_eq!(p.parents[&child], parent);
    let root = p.tissues.values().next().unwrap().clone();
    assert_eq!(
        (root.organism, root.role, root.cell, root.policy),
        (child, Role::Root, patch.origin, grass::POLICY)
    );
    assert_eq!(sum(&p), [18; 3]);
    assert_eq!(p.ledger.intake, [0; 3]);
    assert!(p.grass_seeds.pending.is_none());
    assert!(g.plan_for(parent, &p.observe(), &env).intents.is_empty());
    assert_eq!(patch.plan_for(child, &p.observe(), &env).intents.len(), 1);
    p.remove(root.id).unwrap();
    assert!(p.parents.is_empty());
    assert!(p.reproduce_grass(&env, 32, |_| None).is_none());
    assert!(p.tissues.is_empty());
}

#[test]
fn collecting_a_grass_seed_moves_its_reserves_once_and_stops_germination() {
    let (mut p, g) = flowering_grass();
    let env = Env::default();
    assert!(p.take_grass_seed().is_none());
    p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
    // Pick it up just before it would have taken root.
    for _ in 0..3 {
        step(&mut p, &env, &[]);
        p.reproduce_grass(&env, 32, |_| None);
    }
    assert!(p.grass_seed_ready(&env, 32));
    let (seed, tick) = p.loose_grass_seed().unwrap();
    assert_eq!(tick, p.tick);
    let seed = seed.clone();
    let before = p.observe();
    assert_eq!(p.take_grass_seed(), Some(seed));
    assert!(p.take_grass_seed().is_none());
    assert_eq!(p.observe().tissues, before.tissues);
    assert_eq!(p.observe().ledger, before.ledger);
    assert!(!p.grass_seed_ready(&env, 32));
    for _ in 0..100 {
        step(&mut p, &env, &[]);
        assert!(p.reproduce_grass(&env, 32, |_| None).is_none());
    }
    assert_eq!((p.grass_seeds.sprouted, p.grass_seeds.expired), (0, 0));
}

#[test]
fn grass_seed_cannot_spend_detached_or_insufficient_stores() {
    let (mut p, g) = flowering_grass();
    let env = Env::default();
    for i in 0..3 {
        let mut short = p.clone();
        let mut pool = [40; 3];
        pool[i] = 23;
        short.distribute(&[1, 2], pool);
        short.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
        assert_eq!(sum(&short), pool);
        assert_eq!(short.ledger.growth, [0; 3]);
        assert!(short.grass_seeds.pending.is_none());
    }
    p.sever(1, 2).unwrap();
    let before = sum(&p);
    p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
    assert_eq!(sum(&p), before);
    assert!(p.grass_seeds.pending.is_none());
}

#[test]
fn grass_seed_rechecks_the_site_until_its_single_loss_on_expiry() {
    let (mut p, g) = flowering_grass();
    let env = Env::default();
    p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
    let site = p.grass_seeds.pending.as_ref().unwrap().grass.origin;
    p.remove_many(&[1, 2]).unwrap();
    for _ in 0..3 {
        step(&mut p, &env, &[]);
        p.reproduce_grass(&env, 32, |_| None);
    }
    assert!(p.grass_seed_ready(&env, 32));
    for obstacle in [
        Env {
            water: 0,
            ..env.clone()
        },
        Env {
            bare: Some(site),
            ..env.clone()
        },
        Env {
            support: false,
            ..env.clone()
        },
        Env {
            space: false,
            ..env.clone()
        },
    ] {
        assert!(!p.grass_seed_ready(&obstacle, 32));
        step(&mut p, &obstacle, &[]);
        assert!(p.reproduce_grass(&obstacle, 32, |_| None).is_none());
        assert!(p.tissues.is_empty());
        assert_eq!(p.ledger.loss, [0; 3]);
    }
    assert_eq!(p.grass_seeds.pending.as_ref().unwrap().moist_ticks, 0);
    let mut recovered = p.clone();
    let shade = Env {
        light: 0,
        nutrients: 0,
        ..env.clone()
    };
    for _ in 0..2 {
        assert!(!recovered.grass_seed_ready(&shade, 32));
        step(&mut recovered, &shade, &[]);
        assert!(recovered.reproduce_grass(&shade, 32, |_| None).is_none());
    }
    assert!(!recovered.grass_seed_ready(&shade, 0));
    assert!(recovered.grass_seed_ready(&shade, 32));
    step(&mut recovered, &shade, &[]);
    assert!(recovered.reproduce_grass(&shade, 32, |_| None).is_some());
    let dry = Env { water: 0, ..env };
    for age in 8..=97 {
        step(&mut p, &dry, &[]);
        p.reproduce_grass(&dry, 32, |_| None);
        assert_eq!(p.ledger.loss, if age == 96 { [18; 3] } else { [0; 3] });
    }
    assert!(p.grass_seeds.pending.is_none());
    assert_eq!(p.grass_seeds.expired, 1);
    assert!(p.tissues.is_empty());
}

#[test]
fn grass_seed_head_can_be_cut_before_shedding_without_charging_for_a_seed() {
    let (mut p, g) = flowering_grass();
    let head = p.grass_seeds.head.as_ref().unwrap();
    assert_eq!(head.started, 1);
    assert_eq!(head.stage(5), "flowering");
    assert!(p.grass_seeds.pending.is_none());
    p.remove(head.shoot).unwrap();
    assert!(p.grass_seeds.head.is_none());
    let before = sum(&p);
    p.reproduce_grass(&Env::default(), 32, |_| Some((g.clone(), 0.)));
    assert_eq!(sum(&p), before);
    assert!(p.grass_seeds.pending.is_none());
    assert_eq!(p.ledger.growth, [0; 3]);
}

#[test]
fn grass_seed_wind_shifts_a_falling_seed_along_the_support_only() {
    let (p, g) = flowering_grass();
    let launch = |wind| {
        let mut bed = p.clone();
        bed.reproduce_grass(&Env::default(), 32, |_| Some((g.clone(), wind)));
        bed.grass_seeds.pending.unwrap()
    };
    let calm = launch(0.);
    for wind in [-1., 1.] {
        let blown = launch(wind);
        assert_eq!(blown.grass.support, calm.grass.support);
        assert_eq!(
            blown.grass.origin,
            [0, calm.grass.origin[1] - (3. * wind) as i32]
        );
        assert_eq!(blown, launch(wind * 10.));
    }
}
#[test]
fn hand_sown_and_falling_grass_seeds_share_one_germination_turn() {
    let (mut p, g) = flowering_grass();
    let env = Env::default();
    p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
    for _ in 0..3 {
        step(&mut p, &env, &[]);
        p.reproduce_grass(&env, 32, |_| None);
    }
    let seed = p.take_grass_seed().unwrap();
    assert_eq!(seed.moist_ticks, 2);
    // The same head sheds again while the first seed is in transit.
    while p.tick < 13 {
        step(&mut p, &env, &[]);
        p.reproduce_grass(&env, 32, |_| Some((g.clone(), 0.)));
    }
    let wild = p.loose_grass_seed().unwrap().0.clone();
    let mut patch = seed.grass;
    patch.support.body += 1;
    assert!(!p.sow_grass(seed.parent, wild.grass.clone(), &env, 32));
    assert!(!p.sow_grass(seed.parent, patch.clone(), &env, 0));
    assert!(p.sow_grass(seed.parent, patch.clone(), &env, 32));
    assert!(!p.sow_grass(seed.parent, patch.clone(), &env, 32));
    assert_eq!(p.loose_grass_seed().unwrap().0, &wild);
    assert_eq!(p.grass_seeds.sown[0].moist_ticks, 0);
    p.remove_many(&[1, 2]).unwrap();

    let mut dry = p.clone();
    for _ in 0..2 {
        assert!(!p.grass_seed_ready(&env, 32));
        step(&mut p, &env, &[]);
        assert!(p.reproduce_grass(&env, 32, |_| None).is_none());
    }
    for (i, expected) in [patch.clone(), wild.grass].into_iter().enumerate() {
        assert!(p.grass_seed_ready(&env, 32));
        step(&mut p, &env, &[]);
        let (child, grass) = p.reproduce_grass(&env, 32, |_| None).unwrap();
        assert_eq!(grass, expected);
        assert_eq!(p.parents[&child], seed.parent);
        assert_eq!(p.tissues.len(), i + 1);
        assert_eq!(
            p.tissues
                .values()
                .find(|t| t.organism == child)
                .unwrap()
                .stores,
            [18; 3]
        );
        assert_eq!(p.ledger.growth, [0; 3]);
        assert!(p.reproduce_grass(&env, 32, |_| None).is_none());
    }
    assert_eq!(p.grass_seeds.sprouted, 2);
    assert_eq!(p.grass_seeds.deliveries(), 0);

    // The same two sites with only the destination dry. The wind seed
    // remains independent and the new planet loses its endowment once.
    let landing = |g: &grass::Grass| Env {
        water: if g.support == patch.support { 0 } else { 1000 },
        ..Env::default()
    };
    for age in 1..=97 {
        assert_eq!(dry.grass_seed_ready_at(landing, 32), age == 3);
        step(&mut dry, &env, &[]);
        let upkeep_loss = dry.ledger.loss;
        let child = dry.reproduce_grass_at(landing, 32, |_| None);
        assert_eq!(child.is_some(), age == 3);
        assert_eq!(
            dry.ledger.loss,
            upkeep_loss.map(|lost| lost + if age == 96 { 18 } else { 0 })
        );
    }
    assert_eq!((dry.grass_seeds.sprouted, dry.grass_seeds.expired), (1, 1));
    assert_eq!(dry.grass_seeds.deliveries(), 0);
}
