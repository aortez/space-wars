use super::transfer::Destination;
use super::*;
struct Soil;
impl Environment for Soil {
    fn exposure(&self, t: &Tissue) -> Exposure {
        Exposure {
            dirt_contact: t.support.is_some(),
            nutrients: 1000,
            water: 1000,
            light: 1000,
            ..Exposure::default()
        }
    }
    fn support_valid(&self, support: Option<Support>, _: [i32; 2]) -> bool {
        support.is_some()
    }
    fn space_available(&self, _: [i32; 2], _: Role, _: u16) -> bool {
        true
    }
}
const GROUND: Support = Support {
    body: 13,
    generation: 1,
};

#[derive(Clone, Debug, PartialEq)]
struct Trial {
    plants: Plants,
    recovery: Recovery,
    points: Points,
    traits: Traits,
}
impl Trial {
    fn new(role: Role, stores: Resources) -> Self {
        let mut plants = Plants::new(physiology(), 42).unwrap();
        let id = plants
            .seed(POLICY, role, 1, [8, 1], Some(GROUND), stores, &Soil)
            .unwrap();
        assert_eq!(
            plants
                .transfer_ground_plants(|_| Destination::Free)
                .released,
            [vec![id]]
        );
        let p = Point {
            site: Site {
                support: GROUND,
                cell: [4, 3],
                up: [0, 1],
            },
            offset: Vec2::ZERO,
            relative_speed: 0.,
            soil: Some([1000; 2]),
        };
        Self {
            plants,
            recovery: Recovery::default(),
            points: Points::from([(id, p)]),
            traits: Traits::default(),
        }
    }
    fn advance(&mut self, ms: u64, speed: u64) {
        self.recovery
            .advance(
                &self.plants,
                &self.traits,
                &Soil,
                &self.points,
                Duration::from_millis(ms),
                Duration::from_millis(ms * speed),
            )
            .unwrap();
    }
    fn tick(&mut self) -> Vec<Vec<u64>> {
        self.recovery
            .tick(&mut self.plants, &self.traits, &[], &Soil, &self.points)
            .unwrap()
    }
    fn second(&mut self) -> Vec<Vec<u64>> {
        self.advance(1000, 1);
        self.tick()
    }
    fn point(&mut self) -> &mut Point {
        self.points.get_mut(&1).unwrap()
    }
    fn attempt(&self) -> Attempt {
        *self.recovery.attempt(1).unwrap()
    }
}

#[test]
fn a_runner_pays_once_then_only_the_new_root_feeds() {
    let mut s = Trial::new(Role::Runner, [10; 3]);
    s.advance(500, 1);
    assert_eq!(s.attempt().growth, Duration::ZERO);
    s.advance(500, 1);
    assert_eq!(s.attempt().growth, Duration::from_millis(500));
    assert!(s.tick().is_empty());
    assert_eq!(s.plants.ledger.intake, [0; 3]);
    assert_eq!(s.plants.total(&[1]), [9; 3]);
    let mut replay = s.clone();
    assert_eq!(s.second(), [vec![1]]);
    replay.second();
    assert_eq!(s, replay);
    assert_eq!(s.plants.ledger.growth, [6; 3]);
    assert!(s.plants.ledger.roots.is_empty());
    assert_eq!(s.plants.total(&[1, 2]), [2; 3]);
    assert_eq!(s.plants.tissues[&1].cell, [4, 3]);
    assert_eq!(s.plants.tissues[&2].cell, [4, 2]);
    assert_eq!(s.plants.edges, BTreeSet::from([(1, 2)]));
    assert!(
        s.plants
            .tissues
            .values()
            .all(|t| t.organism == 1 && t.policy == POLICY && t.support == Some(GROUND))
    );
    assert!(s.second().is_empty());
    assert_eq!(s.plants.ledger.growth, [0; 3]);
    assert_eq!(s.plants.ledger.roots[&2].accepted, [16, 16, 0]);
    assert!(s.recovery.attempts.is_empty());
}

#[test]
fn intake_integrates_actual_time_even_during_sliding_and_is_never_renewed_by_queries() {
    let mut s = Trial::new(Role::Root, [4, 2, 15]);
    s.point().relative_speed = 1.;
    s.advance(125, 2);
    for _ in 0..10 {
        let t = &s.plants.tissues[&1];
        assert_eq!(s.recovery.exposure(t, Soil.exposure(t)).nutrients, 250);
    }
    s.point().soil = None;
    s.advance(375, 2);
    assert_eq!(s.attempt().phase, Phase::NoDirt);
    assert!(s.tick().is_empty());
    assert_eq!(s.plants.ledger.roots[&1].accepted, [2, 2, 0]);
    let after = s.clone();
    assert_eq!(
        s.recovery
            .tick(&mut s.plants, &s.traits, &[], &Soil, &s.points),
        Err(Rejection::Stale)
    );
    assert_eq!(s, after);
    s.point().soil = Some([1000; 2]);
    s.point().relative_speed = 0.;
    s.second();
    assert_eq!(s.second(), [vec![1]]);
    assert_eq!(s.plants.ledger.growth, [6; 3]);
}

#[test]
fn each_shortage_and_each_limit_keeps_the_old_fragment_and_charges_only_upkeep() {
    for i in 0..6 {
        let mut stores = [10; 3];
        let refusal = match i {
            0..=2 => {
                stores[i] = 7;
                Rejection::Unaffordable
            }
            3 | 4 => Rejection::TissueLimit,
            _ => Rejection::WorkLimit,
        };
        let mut s = Trial::new(Role::Runner, stores);
        match i {
            3 => s.traits.max_tissues = 1,
            4 => s.plants.config.max_tissues = 1,
            5 => s.plants.config.max_intents = 0,
            _ => {}
        }
        s.second();
        assert!(s.second().is_empty());
        assert_eq!(s.attempt().phase, Phase::Refused(refusal));
        assert_eq!(s.plants.ledger.growth, [0; 3]);
        assert_eq!(s.plants.total(&[1]), stores.map(|v| v - 2));
        assert!(s.plants.tissues[&1].support.is_none());
        assert_eq!(s.plants.next_tissue, 2);
    }
}

#[test]
fn an_unrelated_loose_piece_uses_a_bed_slot_but_no_slot_on_a_landing_site() {
    let mut bed = Trial::new(Role::Runner, [10; 3]);
    let other = bed
        .plants
        .seed(POLICY, Role::Shoot, 1, [9, 1], Some(GROUND), [5; 3], &Soil)
        .unwrap();
    bed.plants.transfer_ground_plants(|_| Destination::Free);
    bed.traits.max_tissues = 2;
    bed.second();
    bed.advance(1000, 1);
    let mut world = bed.clone();
    assert!(bed.tick().is_empty());
    assert_eq!(bed.attempt().phase, Phase::Refused(Rejection::TissueLimit));
    assert_eq!(bed.plants.ledger.growth, [0; 3]);

    let attached = world
        .recovery
        .tick_on(
            &mut world.plants,
            &world.traits,
            &[],
            &Soil,
            &world.points,
            Some(1),
        )
        .unwrap();
    assert_eq!(attached, [vec![1]]);
    assert_eq!(world.plants.ledger.growth, [6; 3]);
    assert!(world.plants.tissues[&other].support.is_none());
}

#[test]
fn accelerated_time_never_buys_settling_or_carries_an_attempt_across_a_gap() {
    let mut s = Trial::new(Role::Root, [18; 3]);
    s.advance(250, 4);
    let paused = s.clone();
    s.advance(0, 4);
    assert_eq!(s, paused);
    s.tick();
    assert_eq!(s.attempt().settled, Duration::from_millis(250));
    s.advance(250, 4);
    s.tick();
    assert_eq!(s.attempt().growth, Duration::ZERO);
    for i in 0..4 {
        s.advance(100, 1);
        match i {
            0 => s.point().relative_speed = MAX_SPEED + 0.01,
            1 => s.point().offset.x = MAX_DRIFT + 0.01,
            2 => s.point().soil = None,
            _ => s.point().site.support.generation += 1,
        }
        s.advance(100, 1);
        assert_eq!(s.attempt().growth, Duration::ZERO);
        s.point().soil = Some([1000; 2]);
        s.point().relative_speed = 0.;
        s.advance(800, 1);
        assert!(s.tick().is_empty());
    }
    let old = s.point().site;
    s.point().site.support.body += 1;
    s.point().site.cell[0] += 5;
    let new = s.point().site;
    s.recovery.remap(1, old, new);
    assert_eq!(s.second(), [vec![1]]);
    assert_eq!(s.plants.tissues[&2].cell, [9, 2]);
    assert_eq!(s.plants.tissues[&2].support, Some(new.support));
}

#[test]
fn last_instant_occupation_loss_and_death_win_over_a_pending_purchase() {
    for i in 0..5 {
        let mut s = Trial::new(Role::Root, [15; 3]);
        s.second();
        s.advance(1000, 1);
        match i {
            0 => {
                s.plants
                    .seed(POLICY, Role::Root, 1, [4, 2], Some(GROUND), [2; 3], &Soil)
                    .unwrap();
            }
            1 => s.point().soil = None,
            2 => s.plants.damage(1, 100).unwrap(),
            3 => {
                s.plants.remove(1).unwrap();
            }
            _ => {
                let t = s.plants.tissues.get_mut(&1).unwrap();
                t.health = 1;
                t.shortage_ticks = 60;
                t.stores[2] = 0;
            }
        }
        assert!(s.tick().is_empty());
        assert_eq!(s.plants.ledger.growth, [0; 3]);
        assert!(s.plants.tissues.get(&1).is_none_or(|t| t.support.is_none()));
        assert!(s.plants.edges.is_empty());
        assert!(s.recovery.attempt(1).is_none_or(|a| a.growth.is_zero()));
    }
}

#[test]
fn root_rate_and_size_follow_the_trait_and_live_components_compete_for_one_site() {
    let mut s = Trial::new(Role::Root, [18; 3]);
    s.traits.growth_interval_ticks = 2;
    s.traits.root_size = 1;
    let other = s
        .plants
        .seed(POLICY, Role::Root, 1, [3, 1], Some(GROUND), [18; 3], &Soil)
        .unwrap();
    s.plants.transfer_ground_plants(|_| Destination::Free);
    s.points.insert(other, s.points[&1]);
    for _ in 0..2 {
        assert!(s.second().is_empty());
    }
    assert_eq!(s.second(), [vec![1]]);
    assert_eq!(s.plants.ledger.results, [Ok(()), Err(Rejection::Space)]);
    assert_eq!(s.plants.ledger.growth, [3; 3]);
    assert_eq!(s.plants.tissues[&other].support, None);
    assert_eq!(s.plants.tissues[&other].stores, [19, 19, 15]);
    assert_eq!(s.plants.tissues[&3].size, 1);
    assert_eq!(s.plants.edges, BTreeSet::from([(1, 3)]));
}

#[test]
fn uproot_partway_through_a_tick_does_not_renew_or_forget_root_supply() {
    let mut s = Trial::new(Role::Root, [2, 2, 12]);
    s.plants.tissues.get_mut(&1).unwrap().support = Some(GROUND);
    s.points.clear();
    s.advance(250, 1);
    s.plants.transfer_ground_plants(|_| Destination::Free);
    s.advance(750, 1);
    assert!(s.tick().is_empty());
    assert_eq!(s.plants.ledger.roots[&1].accepted, [2, 2, 0]);
    assert_eq!(s.plants.total(&[1]), [3, 3, 11]);
}

#[test]
fn loose_intake_and_ordinary_growth_use_the_specified_soil_frame() {
    struct Island;
    impl Environment for Island {
        fn exposure(&self, t: &Tissue) -> Exposure {
            Soil.exposure(t)
        }
        fn support_valid(&self, support: Option<Support>, _: [i32; 2]) -> bool {
            support == Some(GROUND)
        }
        fn space_available(&self, _: [i32; 2], _: Role, _: u16) -> bool {
            false
        }
        fn space_available_on(
            &self,
            support: Option<Support>,
            _: [i32; 2],
            _: Role,
            _: u16,
        ) -> bool {
            support == Some(GROUND)
        }
    }

    let mut s = Trial::new(Role::Root, [2, 2, 10]);
    let parent = s
        .plants
        .seed(POLICY, Role::Root, 1, [0, 0], Some(GROUND), [10; 3], &Soil)
        .unwrap();
    let second = Duration::from_secs(1);
    s.recovery
        .advance_on(&s.plants, &s.traits, |_| Island, &s.points, second, second)
        .unwrap();
    let intent = Intent::Grow {
        parent,
        role: Role::Shoot,
        size: 1,
        cell: [0, 1],
        support: Some(GROUND),
    };
    s.recovery
        .tick_on(
            &mut s.plants,
            &s.traits,
            &[intent],
            &Island,
            &s.points,
            None,
        )
        .unwrap();
    assert_eq!(s.plants.ledger.roots[&1].accepted, [8, 8, 0]);
    assert_eq!(s.plants.tissues[&3].support, Some(GROUND));
}
