//! The ordinary generated match. Both seats disembark once, then neither
//! gives another command. Only claims, physics and local income decide play.
use super::*;
use crate::tanks::{
    CONTACT_BUDGET as WHEEL_BUDGET, GUARD_PLANS_PER_STEP, MAX_OPPONENTS, ShotBody, TankLease,
    TankPhase,
};
use engine_common::DirtMode;

mod boarding;

const HOMES: [usize; 2] = [0, 2];

#[derive(Default, Debug)]
struct Peaks {
    tanks: usize,
    jobs: usize,
    assembling: usize,
    wrecks: usize,
    debris: usize,
    bodies: usize,
    colliders: usize,
    joints: usize,
    passes: usize,
    candidates: usize,
    rays: usize,
    clearance: usize,
    contacts: usize,
    plans: usize,
    sights: usize,
    route_queries: usize,
    spatial_traversal: usize,
    contact_traversal: usize,
    barrel_casts: usize,
}

impl Peaks {
    fn sample(&mut self, s: &SurfaceSortieState) {
        let mut jobs = 0;
        let mut assembling = 0;
        let mut passes = 0;
        for home in 0..s.world.planets.len() {
            if let Some(p) = s.tank_search(home).filter(|p| p.tick == s.tick()) {
                passes += 1;
                self.candidates = self.candidates.max(p.candidates);
                self.rays = self.rays.max(p.ground_rays);
                self.clearance = self.clearance.max(p.clearance_work);
                assert!(p.candidates <= TANK_CANDIDATES);
                assert!(p.ground_rays <= p.candidates * 17);
                assert!(p.clearance_work <= TANK_SEARCH_WORK);
            }
            let Some(job) = s.tank_production(home).unwrap().occupant() else {
                continue;
            };
            jobs += 1;
            assert_eq!(job.home, home);
            let phase = s.world.physics.tanks.phase(job.id).unwrap();
            assert_eq!(phase.site().unwrap().home, home);
            if let TankPhase::Assembling(b) = phase {
                assert_eq!(b.site.base, job.base);
                assert!(b.contact_work <= WHEEL_BUDGET);
                self.contacts = self.contacts.max(b.contact_work);
                assembling += 1;
            }
        }
        let tanks = s.world.tank_ids().count();
        assert!((jobs..=jobs + 1).contains(&tanks));
        let work = s.world.tank_work();
        assert!(work.guard_plans <= GUARD_PLANS_PER_STEP);
        assert!(work.sight_casts <= GUARD_PLANS_PER_STEP * MAX_OPPONENTS);
        let wrecks = s.world.physics.bases.wreck_count();
        assert!(wrecks <= asteroids::MAX_LIVE);
        let (bodies, colliders) = counts(s);
        self.tanks = self.tanks.max(tanks);
        self.jobs = self.jobs.max(jobs);
        self.assembling = self.assembling.max(assembling);
        self.wrecks = self.wrecks.max(wrecks);
        self.debris = self.debris.max(s.world.debris.len());
        self.bodies = self.bodies.max(bodies);
        self.colliders = self.colliders.max(colliders);
        self.joints = self.joints.max(s.world.physics.world.joint_count());
        self.passes = self.passes.max(passes);
        self.plans = self.plans.max(work.guard_plans);
        self.sights = self.sights.max(work.sight_casts);
        self.route_queries = self.route_queries.max(work.queries);
        self.spatial_traversal = self.spatial_traversal.max(work.spatial_traversal);
        self.contact_traversal = self.contact_traversal.max(work.contact_traversal);
        self.barrel_casts = self.barrel_casts.max(work.barrel_casts);
    }
}

#[test]
fn only_normal_match_rules_start_the_outpost_economy() {
    let layout = mission::ArenaLayout::STANDARD;
    for s in [
        SurfaceSortieScenario::init_material_match(7),
        SurfaceSortieScenario::init_material_match_layout(7, layout),
    ] {
        assert_eq!(s.world.tank_ids().count(), 0);
        assert!(s.garrison().is_some());
        for home in 0..s.world.planets.len() {
            assert_eq!(
                s.tank_production(home),
                Some(TankProduction::Waiting {
                    recipe: TankRecipe::default(),
                    reason: TankWait::Base
                })
            );
        }
    }
    for s in [
        SurfaceSortieScenario::init_material_match_without_garrison(7),
        SurfaceSortieScenario::init_material_match_layout_without_garrison(7, layout),
    ] {
        assert!(s.garrison().is_none());
        assert!(s.tank_production(0).is_none());
        assert!(s.base_project(0).is_none());
    }
}

#[test]
fn two_simultaneous_builds_become_friendly_guards_before_the_time_limit() {
    use match_rules::{MatchEndReason, MatchOutcome};
    for mode in [DirtMode::Round, DirtMode::Angular] {
        let mut s = SurfaceSortieScenario::init_material_match(7);
        s.enable_dirt_mode(mode);
        s.set_match_time_limit(Some(Duration::from_secs(120)));
        let pilots = [0, 1].map(|seat| s.observation(seat).spaceling);
        let start = HOMES.map(|home| s.world.planets[home].position);
        let mut exited = false;
        let mut peaks = Peaks::default();
        let mut pair = None;
        for _ in 0..7200 {
            let input = controls(&s, &mut exited);
            SurfaceSortieScenario::step(&mut s, &input, DT);
            peaks.sample(&s);
            if pair.is_none() && peaks.assembling == 2 {
                pair = Some(HOMES.map(|home| s.tank_production(home).unwrap().occupant().unwrap()));
                for seat in 0..2 {
                    // Both chassis are physical but neither is a defender yet.
                    assert_eq!(s.mission_observation(seat, None).tanks.len(), 1);
                    assert_eq!(s.tank_target(seat), None);
                    assert_eq!(
                        s.claim_observation(HOMES[1 - seat], seat)
                            .unwrap()
                            .opposition
                            .ground_units,
                        0
                    );
                }
                let before = SurfaceSortieScenario::observe(&s);
                SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
                assert_eq!(before.payload, SurfaceSortieScenario::observe(&s).payload);
            }
        }
        let round = s.match_observation().unwrap();
        assert_eq!(round.reason, Some(MatchEndReason::TimeLimit));
        assert_eq!(round.outcome, Some(MatchOutcome::Draw));
        assert_eq!(round.owned_planets, [1, 1]);
        assert!(round.pilots.iter().all(|p| p.alive()));
        let pair = pair.unwrap();
        assert_eq!((peaks.jobs, peaks.tanks), (2, 3));
        let garrison::GarrisonStatus::Admitted { tank, .. } = s.garrison().unwrap().status else {
            panic!("missing government tank");
        };
        assert!(s.tank_snapshot(tank).unwrap().phase.site().is_none());
        assert!(s.tank_production(1).unwrap().occupant().is_none());
        for (seat, job) in pair.into_iter().enumerate() {
            assert_eq!(s.observation(seat).spaceling, pilots[seat]);
            let planet = &s.world.planets[job.home];
            assert_ne!(planet.wrapper_omega, 0.);
            assert_ne!(planet.position, start[seat]);
            assert_eq!(
                s.tank_production(job.home),
                Some(TankProduction::Assigned {
                    job,
                    owner: PLAYERS[seat]
                })
            );
            assert!(s.world.tank_guard(job.id).unwrap().plans > 0);
            let enemies = s.world.tank_opponents(job.id, f32::INFINITY);
            let sees = |body| enemies.iter().any(|o| o.body == body);
            assert!(!sees(ShotBody::Ship(seat)) && !sees(ShotBody::Spaceling(seat)));
            assert!(sees(ShotBody::Tank(tank)) && sees(ShotBody::Tank(pair[1 - seat].id)));
            let observed = s.mission_observation(seat, None);
            assert_eq!(observed.tanks.len(), 3);
            for guard in observed.tanks {
                let friendly = guard.id == job.id;
                if !friendly {
                    assert_eq!(
                        s.tank_boarding_readiness(seat, guard.id),
                        TransferResult::VehicleUnavailable
                    );
                }
                assert_eq!(guard.lease, TankLease::Ai);
                assert_eq!(guard.hostile, !friendly);
                assert_eq!(guard.station.is_some(), friendly);
                let claim = s.claim_observation(guard.planet.unwrap(), seat).unwrap();
                assert_eq!(claim.opposition.ground_units, u16::from(!friendly));
            }
        }
    }
}

#[test]
#[ignore = "three minutes of ordinary play per terrain shape on eight seeds"]
fn normal_tank_rollout_survey() {
    for seed in [2, 7, 13, 31, 11, 42, 1, 17] {
        for mode in [DirtMode::Round, DirtMode::Angular] {
            let mut s = SurfaceSortieScenario::init_material_match(seed);
            s.enable_dirt_mode(mode);
            let mut exited = false;
            let mut peaks = Peaks::default();
            let mut paid = [None; 2];
            let mut active = [None; 2];
            let mut lost = 0;
            for _ in 0..10_800 {
                let input = controls(&s, &mut exited);
                SurfaceSortieScenario::step(&mut s, &input, DT);
                peaks.sample(&s);
                for (seat, home) in HOMES.into_iter().enumerate() {
                    let production = s.tank_production(home).unwrap();
                    if let Some(job) = production.occupant() {
                        paid[seat].get_or_insert(job.started);
                    }
                    if matches!(production, TankProduction::Assigned { .. }) {
                        active[seat].get_or_insert(s.tick());
                    }
                    if matches!(production, TankProduction::Lost { .. }) {
                        lost += 1;
                    }
                }
                if s.match_outcome().is_some() {
                    break;
                }
            }
            eprintln!(
                "survey {seed} {mode:?} tick {} paid {paid:?} active {active:?} lost {lost} {peaks:?}",
                s.tick()
            );
            for home in HOMES {
                eprintln!(
                    "end {seed} {mode:?} {home} {:?} {:?}",
                    s.base_project(home).unwrap().phase,
                    s.tank_production(home).unwrap()
                );
            }
        }
    }
}

#[test]
#[ignore = "paired headless cost of normal-match tank production"]
fn paired_tank_rollout_cost() {
    let mut games = [
        match_without_production(7),
        SurfaceSortieScenario::init_material_match(7),
    ];
    for game in &mut games {
        game.enable_dirt_mode(DirtMode::Round);
    }
    let mut exited = false;
    let mut samples = Vec::with_capacity(600);
    let mut purchases = 0;
    for tick in 1..=7500 {
        let times = measure(&mut games, tick, &mut exited);
        let [before, after] = &games;
        let sample = matches!(tick, 3901..=4500 | 5401..=6000 | 6901..=7500);
        for home in HOMES {
            let production = after.tank_production(home).unwrap();
            if production
                .occupant()
                .is_some_and(|job| job.started == after.tick())
            {
                purchases += 1;
                eprintln!(
                    "purchase {tick} home {home} step us {:.2} {:.2}",
                    times[0][0], times[1][0]
                );
            }
            if sample {
                assert!(before.tank_production(home).is_none());
                let base = before.base_project(home).unwrap();
                assert!(base.operational_for(PLAYERS[home / 2]));
                assert_eq!(base.id, after.base_project(home).unwrap().id);
                assert!(
                    match tick {
                        3901..=4500 => matches!(
                            production,
                            TankProduction::Waiting {
                                reason: TankWait::Resources(_),
                                ..
                            }
                        ),
                        5401..=6000 => matches!(production, TankProduction::Building { .. }),
                        _ => matches!(production, TankProduction::Assigned { .. }),
                    },
                    "{tick} {home} {production:?}"
                );
            }
        }
        if sample {
            samples.push(times);
        }
        if matches!(tick, 4500 | 6000 | 7500) {
            assert_eq!(before.world.tank_ids().count(), 1);
            assert_eq!(
                after.world.tank_ids().count(),
                if tick == 4500 { 1 } else { 3 }
            );
            report(&games, &mut samples);
        }
    }
    assert_eq!(purchases, 2);
}
