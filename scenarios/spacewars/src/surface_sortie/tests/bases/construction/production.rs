//! Paid production uses the same world, ledger, owner and support as the
//! explicit assembly fixture. The flat site shortens base construction.
use super::*;
use crate::{
    bases::stores::{BaseStores, Resource, Shortage, TankCost},
    tanks::{AssemblyStatus, TankPhase},
};
use assembly::{launch, physics_counts, shoot};
mod admission;
mod capture;
mod care;
mod destruction;
mod loss;
mod races;
mod wreckage;

fn recipe(minerals: u32, energy: u32, seconds: u64) -> TankRecipe {
    TankRecipe {
        cost: TankCost { minerals, energy },
        duration: Duration::from_secs(seconds),
    }
}

fn ready(recipe: TankRecipe) -> SurfaceSortieState {
    ready_for(recipe, P1)
}

fn ready_for(recipe: TankRecipe, owner: PlayerId) -> SurfaceSortieState {
    let mut s = setup(DT);
    // Run the same contested boundaries with both claimant orderings
    // and both orders of the pilot, ship and ground samples.
    s.surface_forces.reverse_samples = owner == P2;
    s.enable_tank_production(recipe);
    idle(&mut s, 1);
    stand(&mut s, owner, 6.3);
    wait_for(&mut s, |s| project(s).operational_for(owner));
    assert_eq!(stock(&s).minerals.credited, 0.);
    s
}

/// Stop before the last few eligible steps. Neither clock is set by the test.
fn due_in(s: &mut SurfaceSortieState, steps: u32) -> TankJob {
    wait_for(s, |s| {
        matches!(status(s), TankProduction::Building { job, elapsed, .. }
        if elapsed + DT * steps >= job.recipe.duration)
    });
    let job = status(s).occupant().unwrap();
    assert!(work(s, job.id) + DT * (steps - 1) < job.recipe.duration);
    job
}

fn stock(s: &SurfaceSortieState) -> BaseStores {
    project(s).stores.unwrap()
}

fn status(s: &SurfaceSortieState) -> TankProduction {
    s.tank_production(0).unwrap()
}

fn waiting(s: &SurfaceSortieState, reason: TankWait) {
    assert!(
        matches!(status(s), TankProduction::Waiting { reason: r, .. } if r == reason),
        "{:?} {:?}",
        status(s),
        stock(s)
    );
    assert!(status(s).occupant().is_none());
}

fn work(s: &SurfaceSortieState, id: TankId) -> Duration {
    match s.tank_snapshot(id).unwrap().phase {
        TankPhase::Assembling(b) => b.elapsed,
        TankPhase::Operational { .. } => panic!("already active"),
    }
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
}

fn accounted(stores: BaseStores, energy: f64, minerals: f64, healing: f64) {
    let costs = stores.expenses;
    close(costs.tank_energy, energy);
    close(costs.tank_minerals, minerals);
    close(costs.healing_energy, healing);
    close(stores.energy.spent, energy + healing);
    close(stores.minerals.spent, minerals);
    for store in [stores.minerals, stores.energy] {
        close(store.amount + store.spent, store.credited);
    }
}

#[test]
fn local_income_buys_one_physical_tank_and_only_eligible_work_arms_it() {
    let recipe = TankRecipe::default();
    assert_eq!(
        recipe.cost,
        TankCost {
            minerals: 50,
            energy: 25
        }
    );
    assert_eq!(recipe.duration, Duration::from_secs(20));
    let mut s = ready(recipe);
    let base = project(&s).id.unwrap();
    assert_eq!(
        s.try_assemble_tank(base, P1, DT),
        Err(TankAdmissionError::AutomaticProduction)
    );
    waiting(&s, TankWait::Resources(Shortage::Both));
    idle(&mut s, 2999);
    waiting(&s, TankWait::Resources(Shortage::Minerals));
    assert!(s.tank_search(0).is_none());
    assert_eq!(s.world.tank_ids().count(), 0);
    assert_eq!(
        s.player_hud(0).production.as_deref(),
        Some("Tank · 1 mineral short")
    );
    accounted(stock(&s), 0., 0., 0.);
    let before = physics_counts(&s);
    idle(&mut s, 1);
    let paid = stock(&s);
    let job = status(&s)
        .occupant()
        .unwrap_or_else(|| panic!("{:?} {paid:?}", status(&s)));
    let id = job.id;
    assert_eq!(
        job,
        TankJob {
            id,
            home: 0,
            base,
            payer: P1,
            started: s.tick(),
            recipe
        }
    );
    assert_eq!(s.world.tank_ids().collect::<Vec<_>>(), [id]);
    let count = (before.0 + 3, before.1 + 3, before.2 + 2);
    assert_eq!(physics_counts(&s), count);
    let bodies = s.world.tank_bodies(id);
    assert_eq!(work(&s, id), Duration::ZERO);
    accounted(paid, 25., 50., 0.);
    close(paid.minerals.credited, (DT * 3000).as_secs_f64());
    close(paid.energy.amount, paid.minerals.credited - 25.);
    close(paid.minerals.amount, paid.minerals.credited - 50.);
    let first_search = s.tank_search(0).unwrap().tick;
    assert_eq!(first_search, job.started);
    let mut replay = s.clone();
    for _ in 0..3 {
        s.update_construction(DT);
        s.advance_tank_assemblies(DT);
    }
    assert_eq!(work(&s, id), Duration::ZERO);
    assert_eq!(stock(&s), paid);
    assert_eq!(
        s.observation(0).planet_claims[0].production,
        Some(status(&s))
    );
    let obs: serde_json::Value =
        serde_json::from_slice(&SurfaceSortieScenario::observe(&s).payload).unwrap();
    let receipt = &obs["players"][0]["planet_claims"][0]["production"]["job"];
    assert_eq!(receipt["id"], id.number());
    assert_eq!(receipt["recipe"]["cost"]["energy"], 25);
    wait_for(&mut s, |s| {
        matches!(status(s), TankProduction::Building { .. })
    });
    let started_work = s.tick();
    assert!(work(&s, id) <= DT);
    assert!(started_work >= job.started + 30);
    let remaining = recipe.duration - work(&s, id);
    idle(
        &mut s,
        ((remaining.as_nanos() - 1) / DT.as_nanos()) as usize,
    );
    let elapsed = work(&s, id);
    assert!(
        elapsed < recipe.duration && elapsed + DT >= recipe.duration,
        "{elapsed:?}"
    );
    let balance = stock(&s);
    for _ in 0..3 {
        SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
        s.advance_tank_assemblies(DT);
        s.update_construction(DT);
    }
    assert_eq!(work(&s, id), elapsed);
    assert_eq!(stock(&s), balance);
    assert!(!s.world.activate_tank_assembly(id));
    idle(&mut s, 1);
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job,
            owner: job.payer
        }
    );
    assert_eq!(s.world.tank_bodies(id), bodies);
    assert_eq!(physics_counts(&s), count);
    assert!(!s.world.activate_tank_assembly(id));
    assert!(s.world.tank_guard(id).is_some());
    eprintln!(
        "tank {} paid at {}, first work at {started_work}, active at {} with {:?}",
        id.number(),
        job.started,
        s.tick(),
        stock(&s)
    );
    accounted(stock(&s), 25., 50., 0.);
    idle(&mut replay, (s.tick() - job.started) as usize);
    assert_eq!(status(&s), status(&replay));
    assert_eq!(stock(&s), stock(&replay));
    assert_eq!(s.tank_snapshot(id), replay.tank_snapshot(id));
    idle(&mut s, 3000);
    assert!(stock(&s).minerals.amount >= 50.);
    assert_eq!(s.tank_search(0).unwrap().tick, first_search);
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job,
            owner: job.payer
        }
    );
    assert_eq!(s.world.tank_ids().collect::<Vec<_>>(), [id]);
    accounted(stock(&s), 25., 50., 0.);
}

#[test]
fn two_normal_outposts_pay_for_their_own_guards() {
    use engine_common::DirtMode;
    let mut control = match_without_production(2);
    control.enable_dirt_mode(DirtMode::Angular);
    let mut paid = SurfaceSortieScenario::init_material_match(2);
    paid.enable_dirt_mode(DirtMode::Angular);
    let mut exited = false;
    let mut first = [None; 2];
    let mut finished = [None; 2];
    let mut eligible = [0; 2];
    let mut searches = [0; 2];
    for _ in 0..9000 {
        let exit = !exited && (0..2).all(|seat| control.vehicle_settled(seat));
        exited |= exit;
        let actions = [P1, P2].map(|p| {
            let seat = p.index();
            let home = [0, 2][seat];
            SurfaceSortieAction {
                interact_held: exit,
                claim_held: !exit
                    && control.location(seat) == PilotLocation::OnFoot
                    && control.pilots[seat].controls_armed
                    && control.world.planets[home].owner_id != Some(seat),
                ..Default::default()
            }
            .encode(p)
        });
        for state in [&mut control, &mut paid] {
            SurfaceSortieScenario::step(state, &actions, DT);
        }
        for (seat, home) in [0, 2].into_iter().enumerate() {
            let production = paid.tank_production(home).unwrap();
            if paid
                .tank_search(home)
                .is_some_and(|s| s.tick == paid.tick())
            {
                searches[seat] += 1;
            }
            if first[seat].is_none()
                && paid
                    .base_project(home)
                    .unwrap()
                    .stores
                    .is_some_and(|s| s.minerals.credited >= 50.)
            {
                eligible[seat] += 1;
            }
            if let Some(job) = production.occupant() {
                assert_eq!(*first[seat].get_or_insert(job), job);
            }
            if let TankProduction::Assigned { .. } = production {
                finished[seat].get_or_insert(paid.tick());
            }
        }
        if finished.iter().all(Option::is_some) {
            break;
        }
    }
    eprintln!(
        "two outposts {first:?}, activation {finished:?}, funded steps {eligible:?}, searches {searches:?}"
    );
    for (seat, home) in [0, 2].into_iter().enumerate() {
        assert_eq!(control.tank_production(home), None);
        let savings = control.base_project(home).unwrap().stores.unwrap();
        accounted(savings, 0., 0., 0.);
        assert!(savings.minerals.amount >= 50.);
        let job = first[seat].unwrap();
        assert_eq!(job.payer, [P1, P2][seat]);
        assert_eq!(job.home, home);
        assert!(searches[seat] > 0 && searches[seat] <= 1 + (eligible[seat] - 1) / 30);
        assert_eq!(
            paid.tank_production(home),
            Some(TankProduction::Assigned {
                job,
                owner: job.payer
            })
        );
        assert!(finished[seat].unwrap() >= job.started + 1200);
        accounted(
            paid.base_project(home).unwrap().stores.unwrap(),
            25.,
            50.,
            0.,
        );
        assert_eq!(
            paid.world.physics.tanks.allegiance(job.id),
            Some(Allegiance::Player(job.payer))
        );
    }
    assert_ne!(first[0].unwrap().id, first[1].unwrap().id);
    assert_eq!(
        paid.world.tank_ids().count(),
        control.world.tank_ids().count() + 2
    );
}
