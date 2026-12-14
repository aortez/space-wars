use super::*;

fn one_step_short() -> SurfaceSortieState {
    let mut s = ready(TankRecipe::default());
    idle(&mut s, 2960);
    service::place(&mut s, P1, 0., 0., 0.);
    idle(&mut s, 39);
    assert_eq!(service::care(&s, P1).status, CareStatus::FullHealth);
    waiting(&s, TankWait::Resources(Shortage::Minerals));
    s
}

fn injure(s: &mut SurfaceSortieState, health: f32) {
    s.pilots[0].vitals.as_mut().unwrap().health = health;
}

fn leave_energy(s: &mut SurfaceSortieState, amount: f64) {
    let draw = stock(s).energy.amount - amount;
    let id = project(s).id.unwrap();
    close(
        s.spend_base_resource(id, P1, Resource::Energy, draw)
            .unwrap(),
        draw,
    );
}

#[test]
fn the_last_heal_and_new_income_decide_on_the_same_step() {
    let mut rich = one_step_short();
    injure(&mut rich, 99.9375);
    let mut tight = rich.clone();
    // Income will bring energy up to exactly the price before care.
    leave_energy(&mut tight, 25. - DT.as_secs_f64());
    for s in [&mut tight, &mut rich] {
        idle(s, 1);
        let care = service::care(s, P1);
        assert_eq!(care.status, CareStatus::FullHealth);
        close(care.restored_health, 0.0625);
        close(stock(s).expenses.healing_energy, 0.0625);
    }
    let job = status(&rich).occupant().unwrap();
    assert_eq!(job.started, rich.tick());
    accounted(stock(&rich), 25., 50., 0.0625);
    waiting(&tight, TankWait::Resources(Shortage::Energy));
    close(stock(&tight).energy.amount, 25. - 0.0625);
    assert!(stock(&tight).minerals.amount >= 50.);
    assert_eq!(stock(&tight).minerals.spent, 0.);
    assert_eq!(stock(&tight).expenses.tank_energy, 0.);
    assert!(tight.tank_search(0).is_none());
    assert_eq!(tight.world.tank_ids().count(), 0);
    assert_eq!(
        tight.player_hud(0).production.as_deref(),
        Some("Tank · 1 energy short")
    );
    idle(&mut tight, 3);
    waiting(&tight, TankWait::Resources(Shortage::Energy));
    idle(&mut tight, 1);
    assert_eq!(status(&tight).occupant().unwrap().started, tight.tick());
    close(stock(&tight).energy.amount, (DT * 4).as_secs_f64() - 0.0625);
    assert_eq!(stock(&tight).expenses.tank_minerals, 50.);
}

#[test]
fn an_injured_owner_blocks_a_funded_start_until_physically_outside() {
    let mut s = one_step_short();
    injure(&mut s, 60.);
    idle(&mut s, 60);
    waiting(&s, TankWait::Healing);
    assert!(stock(&s).energy.amount >= 25. && stock(&s).minerals.amount >= 50.);
    assert_eq!(
        s.player_hud(0).production.as_deref(),
        Some("Tank · healing first")
    );
    assert!(s.tank_search(0).is_none());
    accounted(
        stock(&s),
        0.,
        0.,
        (DT * 60).as_secs_f64() * HEALING_PER_SECOND,
    );
    let mut empty = s.clone();
    leave_energy(&mut empty, 0.);
    idle(&mut empty, 60);
    assert_eq!(stock(&empty).energy.amount, 0.);
    assert_eq!(stock(&empty).minerals.spent, 0.);
    waiting(&empty, TankWait::Healing);
    for _ in 0..90 {
        service::walk(&mut s, -1., 1);
        if !service::care(&s, P1).inside {
            break;
        }
        waiting(&s, TankWait::Healing);
        assert_eq!(s.world.tank_ids().count(), 0);
    }
    assert_eq!(service::care(&s, P1).status, CareStatus::Outside);
    assert!(s.pilots[0].vitals.unwrap().health < match_rules::PILOT_HEALTH);
    assert_eq!(status(&s).occupant().unwrap().started, s.tick());
    accounted(stock(&s), 25., 50., stock(&s).expenses.healing_energy);
}

#[test]
fn a_paid_tank_keeps_building_as_care_drains_the_battery() {
    let mut s = one_step_short();
    idle(&mut s, 1);
    let job = status(&s).occupant().unwrap();
    injure(&mut s, 10.);
    wait_for(&mut s, |s| stock(s).energy.amount == 0.);
    let start = work(&s, job.id);
    assert!(start > Duration::from_secs(4));
    idle(&mut s, 120);
    assert_eq!(work(&s, job.id), start + DT * 120);
    assert_eq!(stock(&s).energy.amount, 0.);
    assert_eq!(service::care(&s, P1).status, CareStatus::Healing);
    for _ in 0..900 {
        if status(&s)
            == (TankProduction::Assigned {
                job,
                owner: job.payer,
            })
        {
            break;
        }
        idle(&mut s, 1);
    }
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job,
            owner: job.payer
        }
    );
    assert!(s.world.tank_guard(job.id).is_some());
    assert_eq!(service::care(&s, P1).status, CareStatus::Healing);
    let stores = stock(&s);
    assert_eq!(stores.energy.amount, 0.);
    accounted(stores, 25., 50., stores.energy.credited - 25.);
    let health = s.pilots[0].vitals.unwrap().health;
    assert_eq!(health, (10. + stores.expenses.healing_energy) as f32);
}
