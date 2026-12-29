use super::*;
use crate::bases::stores::{
    BaseStores,
    Resource::{Energy, Minerals},
    Store,
};

fn stock(s: &SurfaceSortieState) -> BaseStores {
    project(s).stores.unwrap()
}

fn ready() -> SurfaceSortieState {
    let mut s = building(Duration::from_secs(1));
    wait_for(&mut s, |s| project(s).operational_for(P1));
    s
}

fn accounted(store: Store) {
    assert!((0.0..=store.capacity).contains(&store.amount));
    assert!((store.credited - store.spent - store.amount).abs() < 1e-8);
}

#[test]
fn a_dark_base_produces_both_resources_without_extracting_terrain() {
    let mut s = building(Duration::from_secs(1));
    let id = project(&s).id.unwrap();
    assert!(s.world.sun.is_none());
    assert_eq!(stock(&s).energy.income_per_second, 0.);
    assert_eq!(stock(&s).minerals.income_per_second, 0.);
    assert_eq!(s.spend_base_resource(id, P1, Energy, 1.), None);
    wait_for(&mut s, |s| project(s).operational_for(P1));
    let empty = stock(&s);
    assert_eq!(empty.energy.amount, 0.);
    assert_eq!(empty.minerals.amount, 0.);
    assert_eq!(empty.energy.capacity, 100.);
    assert_eq!(empty.minerals.capacity, 100.);
    assert_eq!(s.spend_base_resource(id, P1, Energy, 4.), Some(0.));
    let field = s.planet_terrain(0).unwrap();
    let cells = field.cells().to_vec();
    let revision = field.revision();
    let before = s.terrain_diagnostics();
    idle(&mut s, 600);
    let ten = stock(&s);
    for store in [ten.energy, ten.minerals] {
        assert!((store.amount - 10.).abs() < 1e-6, "{store:?}");
        assert_eq!(store.income_per_second, 1.);
        accounted(store);
    }
    assert_eq!(
        s.spend_base_resource(id, P1, Energy, f64::MAX),
        Some(ten.energy.amount)
    );
    assert_eq!(stock(&s).energy.amount, 0.);
    idle(&mut s, 60);
    let now = stock(&s);
    assert!((now.energy.amount - 1.).abs() < 1e-6);
    assert!((now.minerals.amount - 11.).abs() < 1e-6);
    assert_eq!(s.planet_terrain(0).unwrap().revision(), revision);
    assert!(s.planet_terrain(0).unwrap().cells() == cells);
    let after = s.terrain_diagnostics();
    assert_eq!(before.removed_cells, after.removed_cells);
    assert_eq!(before.loose_cells, after.loose_cells);
    assert_eq!(before.fragments, after.fragments);
    assert_eq!(before.pending_edits, after.pending_edits);
}

#[test]
fn independent_caps_discard_full_time_and_spending_resumes_at_normal_rate() {
    let mut s = ready();
    let id = project(&s).id.unwrap();
    idle(&mut s, 6000);
    let full = stock(&s);
    assert_eq!(
        full.energy.amount,
        100.,
        "{:?} {:?}",
        project(&s),
        s.match_outcome()
    );
    assert_eq!(full.minerals.amount, 100.);
    assert_eq!(full.energy.income_per_second, 0.);
    assert_eq!(full.minerals.income_per_second, 0.);
    idle(&mut s, 240);
    assert_eq!(stock(&s), full);
    for invalid in [-1., f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(s.spend_base_resource(id, P1, Minerals, invalid), None);
    }
    assert_eq!(stock(&s), full);
    assert_eq!(s.spend_base_resource(id, P1, Minerals, 5.25), Some(5.25));
    idle(&mut s, 1);
    let after = stock(&s);
    assert_eq!(after.energy, full.energy);
    assert!((after.minerals.amount - 94.75 - DT.as_secs_f64()).abs() < 1e-9);
    assert_eq!(after.minerals.spent, 5.25);
    assert_eq!(after.minerals.income_per_second, 1.);
    s.update_construction(DT);
    SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
    assert_eq!(stock(&s), after);
    idle(&mut s, 315);
    let filled = stock(&s);
    assert_eq!(filled.minerals.credited, 105.25);
    assert_eq!(filled.minerals.amount, 100.);
    accounted(filled.minerals);
}

#[test]
fn the_new_owner_gets_the_existing_balances_after_a_neutral_interval() {
    let mut s = ready();
    let id = project(&s).id.unwrap();
    idle(&mut s, 120);
    assert_eq!(s.spend_base_resource(id, P1, Minerals, 1.25), Some(1.25));
    assert_eq!(s.spend_base_resource(id, P2, Energy, 1.), None);
    depart(&mut s, P1);
    stand(&mut s, P2, 6.3);
    wait_for(&mut s, |s| project(s).owner.is_none());
    let neutral = stock(&s);
    assert!(neutral.energy.amount > neutral.minerals.amount && neutral.minerals.amount > 0.);
    assert_eq!(neutral.energy.income_per_second, 0.);
    for player in [P1, P2] {
        assert_eq!(s.spend_base_resource(id, player, Energy, 2.), None);
    }
    idle(&mut s, 120);
    assert_eq!(stock(&s), neutral);
    wait_for(&mut s, |s| project(s).owner == Some(P2));
    assert_eq!(project(&s).id, Some(id));
    assert_eq!(stock(&s).energy.amount, neutral.energy.amount);
    assert_eq!(stock(&s).minerals.amount, neutral.minerals.amount);
    assert_eq!(s.spend_base_resource(id, P1, Energy, 1.), None);
    assert_eq!(s.spend_base_resource(id, P2, Energy, 1.), Some(1.));
    idle(&mut s, 1);
    let now = stock(&s);
    assert!((now.energy.amount - (neutral.energy.amount - 1. + DT.as_secs_f64())).abs() < 1e-9);
    accounted(now.energy);
    accounted(now.minerals);
}

#[test]
fn loss_accounts_for_only_unspent_stock_and_a_fresh_base_is_empty() {
    let mut s = building(BASE_BUILD_TIME);
    idle(&mut s, 1799);
    assert!(project(&s).operational_for(P1));
    let id = project(&s).id.unwrap();
    idle(&mut s, 180);
    assert_eq!(s.spend_base_resource(id, P1, Energy, 0.125), Some(0.125));
    assert_eq!(s.spend_base_resource(id, P1, Minerals, 2.), Some(2.));
    damage::shot(&mut s, 300., false);
    idle(&mut s, 2);
    let last = stock(&s);
    idle(&mut s, 1);
    assert!(project(&s).stores.is_none());
    assert_eq!(s.spend_base_resource(id, P1, Energy, 1.), None);
    assert_eq!(s.base_losses().len(), 1);
    let loss = s.base_losses()[0];
    assert!(loss.pieces > 0);
    assert_eq!(s.world.physics.bases.wreck_count(), loss.pieces);
    let lost = loss.lost;
    assert_eq!(lost.energy.amount, last.energy.amount);
    assert_eq!(lost.minerals.amount, last.minerals.amount);
    assert_eq!(lost.energy.income_per_second, 0.);
    accounted(lost.energy);
    accounted(lost.minerals);
    s.update_construction(DT);
    assert_eq!(s.base_losses(), &[loss]);
    wait_for(&mut s, |s| project(s).id.is_some());
    let replacement = project(&s);
    assert!(s.base_losses().is_empty());
    assert_ne!(replacement.id, Some(id));
    assert_eq!(replacement.elapsed_seconds, 0.);
    assert!(s.world.physics.bases.wreck_count() > 0);
    assert!(s.pilots[0].on_foot());
    let hud = s.player_hud(0);
    assert!(!hud.base.unwrap().contains("destroyed"));
    assert_eq!(hud.base_integrity, replacement.integrity);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
    idle(&mut s, 1798);
    assert_eq!(s.base(0).unwrap().elapsed, DT * 1799);
    assert!(!project(&s).complete);
    idle(&mut s, 1);
    assert_eq!(project(&s).id, replacement.id);
    assert!(project(&s).operational_for(P1));
    assert_eq!(stock(&s).energy.credited, 0.);
    assert_eq!(stock(&s).minerals.credited, 0.);
    idle(&mut s, 60);
    assert_eq!(s.spend_base_resource(id, P1, Minerals, 0.25), None);
    assert_eq!(stock(&s).minerals.spent, 0.);
    assert!((stock(&s).minerals.amount - (DT * 60).as_secs_f64()).abs() < 1e-9);
    assert!(project(&fixture(BASE_BUILD_TIME)).stores.is_none());
}

#[test]
fn undermining_pauses_income_and_access_until_damaged_pads_settle() {
    let mut s = fixture_at(Duration::from_secs(1), 7.3);
    wait_for(&mut s, |s| project(s).operational_for(P1));
    let id = project(&s).id.unwrap();
    idle(&mut s, 60);
    let paid = stock(&s);
    remove_strip(&mut s, 8., 16.);
    idle(&mut s, 1);
    assert_eq!(project(&s).phase, BasePhase::Unsupported);
    let paused = stock(&s);
    assert_eq!(paused.energy.amount, paid.energy.amount);
    assert_eq!(paused.minerals.amount, paid.minerals.amount);
    assert_eq!(paused.energy.income_per_second, 0.);
    assert_eq!(paused.minerals.income_per_second, 0.);
    assert_eq!(s.spend_base_resource(id, P1, Energy, 1.), None);
    wait_for(&mut s, |s| project(s).phase == BasePhase::Settling);
    assert_eq!(stock(&s), paused);
    wait_for(&mut s, |s| project(s).operational_for(P1));
    assert!(project(&s).integrity.unwrap() < 100.);
    assert_eq!(project(&s).id, Some(id));
    for balance in [stock(&s).energy, stock(&s).minerals] {
        assert!((balance.amount - paid.energy.amount - DT.as_secs_f64()).abs() < 1e-9);
        accounted(balance);
    }
}

#[test]
fn tilt_on_a_moving_planet_freezes_a_completed_store() {
    let mut s = SurfaceSortieScenario::init_material_match(42);
    s.enable_base_construction(Duration::from_secs(1));
    wait_for(&mut s, |s| s.vehicle_settled(0));
    tick(
        &mut s,
        SurfaceSortieAction {
            interact_held: true,
            ..Default::default()
        },
    );
    wait_for(&mut s, |s| project(s).operational_for(P1));
    for _ in 0..1400 {
        if project(&s).support == Some(Support::Tilted) {
            break;
        }
        idle(&mut s, 1);
    }
    assert_eq!(project(&s).support, Some(Support::Tilted));
    let held = stock(&s);
    assert!(held.energy.amount > 0.);
    assert_eq!(held.energy.income_per_second, 0.);
    idle(&mut s, 180);
    assert_eq!(stock(&s), held);
    let id = project(&s).id.unwrap();
    assert_eq!(s.spend_base_resource(id, P1, Minerals, 1.), None);
}

#[test]
fn two_planets_run_independent_stores_and_replay_from_a_clone() {
    let mut s = SurfaceSortieScenario::init_material_match(2);
    s.enable_base_construction(Duration::from_secs(1));
    wait_for(&mut s, |s| s.vehicle_settled(0) && s.vehicle_settled(1));
    let exit = SurfaceSortieAction {
        interact_held: true,
        ..Default::default()
    };
    SurfaceSortieScenario::step(&mut s, &[exit.encode(P1), exit.encode(P2)], DT);
    let claim = [P1, P2].map(|p| {
        SurfaceSortieAction {
            claim_held: true,
            ..Default::default()
        }
        .encode(p)
    });
    let controls = [
        SurfaceSortieAction::default().encode(P1),
        SurfaceSortieAction::default().encode(P2),
    ];
    SurfaceSortieScenario::step(&mut s, &controls, DT);
    for _ in 0..240 {
        SurfaceSortieScenario::step(&mut s, &claim, DT);
    }
    for _ in 0..240 {
        SurfaceSortieScenario::step(&mut s, &controls, DT);
    }
    let a = project(&s);
    let b = s.base_project(2).unwrap();
    assert!(
        a.operational_for(P1) && b.operational_for(P2),
        "{a:?} {b:?}"
    );
    let first = a.id.unwrap();
    let second = b.id.unwrap();
    assert_ne!(first, second);
    let mut replay = s.clone();
    for state in [&mut s, &mut replay] {
        assert_eq!(state.spend_base_resource(first, P2, Energy, 1.), None);
        assert_eq!(state.spend_base_resource(first, P1, Energy, 1.), Some(1.));
        assert_eq!(state.base_project(2).unwrap(), b);
        assert_eq!(
            state.spend_base_resource(second, P2, Minerals, 0.5),
            Some(0.5)
        );
        assert_eq!(stock(state).minerals, a.stores.unwrap().minerals);
        idle(state, 60);
    }
    for home in [0, 2] {
        assert_eq!(s.base_project(home), replay.base_project(home));
    }
    let observed: serde_json::Value =
        serde_json::from_slice(&SurfaceSortieScenario::observe(&s).payload).unwrap();
    let entry = &observed["players"][1]["planet_claims"][0]["base"]["stores"];
    assert_eq!(entry["energy"]["spent"], 1.);
    assert_eq!(entry["minerals"]["income_per_second"], 1.);
    assert_eq!(s.player_hud(0).stores, Some(stock(&s)));
}

#[test]
fn a_frozen_round_accepts_neither_steps_nor_service_debits() {
    let mut s = SurfaceSortieScenario::init_material_match(2);
    s.enable_base_construction(Duration::from_secs(1));
    s.set_match_time_limit(Some(Duration::from_secs(8)));
    wait_for(&mut s, |s| s.vehicle_settled(0));
    tick(
        &mut s,
        SurfaceSortieAction {
            interact_held: true,
            ..Default::default()
        },
    );
    wait_for(&mut s, |s| s.match_outcome().is_some());
    let frozen = stock(&s);
    assert!(frozen.energy.amount > 0.);
    assert_eq!(frozen.energy.income_per_second, 0.);
    assert_eq!(frozen.minerals.income_per_second, 0.);
    let id = project(&s).id.unwrap();
    assert_eq!(s.spend_base_resource(id, P1, Energy, 1.), None);
    idle(&mut s, 60);
    assert_eq!(stock(&s), frozen);
}

#[test]
fn a_fall_while_neutral_needs_both_a_new_claim_and_settled_pads() {
    for complete in [false, true] {
        let mut s = fixture_at(BASE_BUILD_TIME, 7.3);
        wait_for(&mut s, |s| project(s).phase == BasePhase::Building);
        idle(&mut s, if complete { 1920 } else { 120 });
        let before = project(&s);
        assert_eq!(before.complete, complete);
        let origin = local(&s);
        let saved = stock(&s);
        assert_eq!(saved.energy.amount > 0., complete);
        // Take one layer from under the flag and both pads in one edit.
        remove_strip(&mut s, 6., 16.);
        idle(&mut s, 1);
        assert_eq!(project(&s).phase, BasePhase::Neutral);
        assert_eq!(project(&s).support, Some(Support::Unsupported));
        let mut settling = false;
        let mut resting = false;
        for _ in 0..600 {
            let now = project(&s);
            assert_eq!(now.id, before.id);
            assert_eq!(now.elapsed_seconds, before.elapsed_seconds);
            assert_eq!(stock(&s).energy.amount, saved.energy.amount);
            assert_eq!(stock(&s).minerals.amount, saved.minerals.amount);
            if now.owner.is_some() {
                break;
            }
            assert_eq!(now.phase, BasePhase::Neutral);
            settling |= now.support == Some(Support::Settling);
            resting |= now.support == Some(Support::Usable);
            claim_step(&mut s);
        }
        assert!(settling && resting);
        assert!((local(&s) - origin).length() > 0.75);
        let reclaimed = project(&s);
        assert_eq!(reclaimed.owner, Some(P1), "{reclaimed:?}");
        assert_eq!(s.claim_observation(0, 0).unwrap().captures, 2);
        assert!(reclaimed.integrity.unwrap() < before.integrity.unwrap());
        assert_eq!(reclaimed.support, Some(Support::Usable));
        idle(&mut s, 1);
        let next = project(&s);
        assert_eq!(next.integrity, reclaimed.integrity);
        if complete {
            assert!(next.operational_for(P1));
            assert!(
                (stock(&s).minerals.amount - saved.minerals.amount - DT.as_secs_f64()).abs() < 1e-9
            );
        } else {
            assert_eq!(next.phase, BasePhase::Building);
            assert!(
                (next.elapsed_seconds - before.elapsed_seconds - DT.as_secs_f64()).abs() < 1e-9
            );
        }
    }
}
