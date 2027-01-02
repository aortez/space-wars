use super::*;
use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState};
use engine_common::{ClockEventProfile, Scenario};

use crate::{
    floor::responsive::{FloorShape, ResponsiveFloor},
    layout::Layout,
};
use engine_common::ClockEventKind;
use plants::grass::rooting::Phase;

fn room(aspect: f32) -> ClockState {
    let mut s = ClockScenario::init(
        ClockConfig {
            aspect_ratio: aspect,
            event_profile: ClockEventProfile::Off,
            grass_inspection: true,
            lamp_plant_light: false,
            ..Default::default()
        },
        351,
    );
    ClockScenario::step(
        &mut s,
        &[ClockAction::set_reading(
            ClockReading::new(12, 34, 56).unwrap(),
        )],
        Duration::ZERO,
    );
    s.set_plant_playback(PlantPlayback::OnePerSecond);
    s
}
fn trial(aspect: f32) -> ClockState {
    let mut s = room(aspect);
    s.start_grass_recovery_trial();
    s
}
fn step(s: &mut ClockState, n: usize) {
    for _ in 0..n {
        ClockScenario::step(s, &[], Duration::from_nanos(16_666_667));
    }
}

#[test]
fn a_paid_clipping_uses_the_same_clock_in_three_layouts() {
    for aspect in [16. / 9., 4. / 3., 0.6] {
        let mut s = trial(aspect);
        let old = s.plants.plants.observe().tissues[0].clone();
        let identity = s.plants.admitted_at.clone();
        step(&mut s, 60);
        let flying = s.plants.plants.observe();
        assert_eq!(flying.tissues.len(), 2);
        assert!(flying.tissues.iter().all(|t| t.support.is_none()));
        assert_eq!(s.grass_state().active_contacts, 0);
        step(&mut s, 60);
        let landed = s.plants.plants.observe();
        assert_eq!(landed.ledger.roots[&old.id].offered, [6, 6, 0]);
        assert_eq!(s.grass_state().active_contacts, 1);
        let attempt = *s.plants.clips.attempt(old.id).unwrap();
        assert_eq!(attempt.phase, Phase::Settling);
        assert!(attempt.settled < rooting::SETTLE);
        step(&mut s, 30);
        let growing = s.grass_state();
        let view = growing.inspection.as_ref().unwrap();
        assert_eq!(view.rooting[0].settled_ms, 500);
        assert!((300..450).contains(&view.rooting[0].growth_ms));
        let target = [old.cell[0] + 3, old.cell[1] - 1];
        assert_eq!(view.rooting[0].tip, target);
        let mut settings = s.settings();
        settings.events.grass = false;
        ClockScenario::step(
            &mut s,
            &[
                ClockAction::configure(settings),
                ClockAction::set_reading(ClockReading::new(12, 35, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::ColorCycle),
            ],
            Duration::ZERO,
        );
        for _ in 0..3 {
            ClockScenario::step(&mut s, &[], Duration::ZERO);
            assert_eq!(s.grass_state().inspection, growing.inspection);
            assert_eq!(s.plants.plants.observe(), landed);
        }
        step(&mut s, 89);
        let before = s.plants.plants.observe();
        assert_eq!(before.tick, 3);
        assert_eq!(before.tissues.len(), 2);
        assert_eq!(
            s.plants.clips.attempt(old.id).unwrap().growth,
            Duration::from_secs(1)
        );
        step(&mut s, 1);
        let paid = s.plants.plants.observe();
        assert_eq!(s.grass_state().recovered, 1);
        assert_eq!(s.grass_state().loose_tissues, 0);
        assert_eq!(paid.ledger.growth, [6; 3]);
        assert_eq!(paid.tissues.len(), 3);
        assert_eq!(paid.tissues[0].id, old.id);
        assert_eq!(paid.tissues[2].cell, target);
        assert_eq!(paid.tissues[2].role, Role::Root);
        assert!(
            paid.tissues
                .iter()
                .all(|t| t.support == old.support && t.organism == old.organism)
        );
        assert!(!paid.ledger.roots.contains_key(&paid.tissues[2].id));
        assert_eq!(s.plants.admitted_at, identity);
        for i in 0..3 {
            let total =
                |o: &plants::Observation| o.tissues.iter().map(|t| t.stores[i]).sum::<u64>();
            assert_eq!(
                total(&before) + paid.ledger.intake[i],
                total(&paid)
                    + paid.ledger.growth[i]
                    + paid.ledger.maintenance[i]
                    + paid.ledger.loss[i]
            );
        }
        step(&mut s, 300);
        assert_eq!(s.event_kind(), None);
        assert!(!s.settings().events.grass);
        assert_eq!(s.grass_state().seeded, 0);
        assert_eq!(s.grass_state().recovered, 1);
        assert!(
            s.plants
                .plants
                .observe()
                .ledger
                .roots
                .contains_key(&paid.tissues[2].id)
        );
    }
}

#[test]
fn an_older_cut_runs_out_of_energy_before_the_root_is_paid() {
    let mut dim = room(4. / 3.);
    let mut lit = room(4. / 3.);
    lit.set_plant_conditions(1000, [1000; 2]);
    for s in [&mut dim, &mut lit] {
        // Keep both on the same bank, clear of the digits' shadow.
        s.admit_soil();
        s.plant_grass(10).unwrap();
        s.plants.trial_at = Some(2);
        step(s, 300);
    }
    assert_eq!(lit.plants.exposure[&2].light, 1000);
    assert_eq!(lit.grass_state().recovered, 1, "{:?}", lit.grass_state());
    assert_eq!(dim.grass_state().recovered, 0);
    assert_eq!(dim.grass_state().growth, [0; 3]);
    assert!(dim.grass_state().reserves[2] < 6);
    assert!(
        dim.plants
            .plants
            .observe()
            .ledger
            .results
            .contains(&Err(plants::Rejection::Unaffordable))
    );
    dim.set_plant_playback(PlantPlayback::Preview16);
    step(&mut dim, 800);
    assert_eq!(dim.grass_state().recovered, 0);
    assert_eq!(dim.grass_state().loose_tissues, 0);
}

#[test]
fn opening_and_reclosing_under_a_growing_tip_never_restores_it() {
    for frame in [110, 165] {
        let mut s = trial(4. / 3.);
        step(&mut s, frame);
        assert!(s.plants.clips.attempt(1).is_some());
        s.floor.acquire(ClockEventKind::Falling);
        s.synchronize_soil();
        assert!(s.plants.clips.attempt(1).is_none());
        assert_eq!(s.grass_state().active_contacts, 0);
        s.floor.release(ClockEventKind::Falling);
        s.synchronize_soil();
        step(&mut s, 200);
        assert_eq!(s.grass_state().loose_tissues, 0);
        assert!(s.plants.plants.observe().tissues.is_empty());
        assert_eq!(s.grass_state().recovered, 0);
        s.admit_soil();
        step(&mut s, 60);
        assert!(s.plants.plants.observe().tissues.is_empty());
        assert!(s.plants.clips.points.is_empty());
    }
}

#[test]
fn a_moving_panel_carries_the_attempt_in_material_coordinates() {
    let mut s = trial(4. / 3.);
    step(&mut s, 125);
    let layout = Layout::new(s.aspect_ratio());
    let soil = s.soil.as_mut().unwrap();
    let site = s.plants.clips.attempt(1).unwrap().site;
    let old = soil.world_point(site.cell).unwrap();
    let mut floor = ResponsiveFloor::new(FloorShape::clock(layout), 0.);
    for i in 1..=120 {
        floor.opening = 0.5 * i as f64 / 120.;
        soil.set_surfaces(
            surfaces::responsive(layout, &floor),
            SoilSupportState::Responsive,
        );
        s.plants.revalidate(soil);
        s.plants
            .advance(Duration::from_nanos(16_666_667), soil, None, &[], vec![]);
        if i == 60 {
            let a = s.plants.clips.attempt(1).unwrap();
            assert_eq!(a.site, site);
            assert!(a.growth > Duration::from_millis(800));
        }
    }
    let moved = soil.world_point(site.cell).unwrap();
    assert!((moved - old).length() > 0.1);
    assert_eq!(s.plants.clips.recovered, 1);
    let o = s.plants.plants.observe();
    assert_eq!(o.tissues[0].support, Some(soil.material_support()));
    assert_eq!(o.tissues[2].cell, site.below().unwrap());
    assert_eq!(o.ledger.growth, [6; 3]);
}

#[test]
fn occupied_earth_does_not_get_a_second_plant() {
    let mut s = trial(4. / 3.);
    let target = s.plants.plants.observe().tissues[0].cell[0] + 3;
    step(&mut s, 66);
    let resident = s.plant_grass(target).unwrap();
    step(&mut s, 184);
    assert_eq!(s.grass_state().recovered, 0);
    let o = s.plants.plants.observe();
    assert!(
        o.tissues
            .iter()
            .any(|t| t.id == resident && t.support.is_some())
    );
    assert!(
        o.tissues
            .iter()
            .find(|t| t.id == 1)
            .unwrap()
            .support
            .is_none()
    );
    assert_eq!(
        s.plants.clips.attempt(1).unwrap().phase,
        Phase::Refused(plants::Rejection::Space)
    );
}

#[test]
fn losing_the_only_root_leaves_a_shoot_that_cannot_attach() {
    let mut s = trial(4. / 3.);
    step(&mut s, 149);
    let soil = s.soil.as_ref().unwrap();
    let p = s.plants.clips.pose(1).unwrap().0;
    let h = soil.cell() * 0.2;
    let square = vec![
        p + Vec2::new(h, h),
        p + Vec2::new(-h, h),
        p + Vec2::new(-h, -h),
        p + Vec2::new(h, -h),
    ];
    s.plants
        .crush_polygons(soil, &[square], Duration::from_secs(1));
    assert!(s.plants.clips.attempt(1).is_none());
    step(&mut s, 122);
    assert_eq!(s.grass_state().recovered, 0);
    assert_eq!(s.grass_state().loose_tissues, 1);
    assert_eq!(s.plants.plants.observe().tissues[0].role, Role::Shoot);
    assert!(s.plants.plants.observe().ledger.roots.is_empty());
}

#[test]
fn deterministic_normal_playback_and_restart() {
    let run = || {
        let mut s = trial(4. / 3.);
        s.set_plant_playback(PlantPlayback::Normal);
        step(&mut s, 446);
        let before = s.grass_state();
        assert_eq!(before.biology_tick, 1);
        let a = s.plants.clips.attempt(1).unwrap();
        assert_eq!(a.settled, rooting::SETTLE);
        assert!(a.growth > Duration::ZERO && a.growth < Duration::from_millis(100));
        step(&mut s, 634);
        assert_eq!(s.grass_state().recovered, 1);
        (before, s.grass_state(), s.plants.plants.observe())
    };
    assert_eq!(run(), run());
    let fresh = ClockScenario::init(ClockConfig::default(), 351);
    assert_eq!(fresh.grass_state().loose_tissues, 0);
    assert_eq!(fresh.grass_state().recovered, 0);
    assert!(fresh.soil().is_none());
}

#[test]
fn a_runner_must_buy_its_root_before_drinking_on_a_side_bank() {
    let mut s = trial(4. / 3.);
    s.floor.acquire(ClockEventKind::Falling);
    s.synchronize_soil();
    let soil = s.soil.as_ref().unwrap();
    assert_eq!(soil.support_state(), SoilSupportState::Drain);
    let env = HostEnvironment::new(
        soil,
        [1000; 2],
        BTreeMap::new(),
        None,
        None,
        BTreeSet::new(),
    );
    for (stores, success) in [([10; 3], true), ([10, 7, 10], false), ([10, 10, 7], false)] {
        let mut bed = ClockPlants::new(351);
        bed.playback = PlantPlayback::OnePerSecond;
        let id = bed
            .plants
            .seed(
                plants::grass::POLICY,
                Role::Runner,
                1,
                [10, ROW],
                Some(soil.material_support()),
                stores,
                &env,
            )
            .unwrap();
        bed.release(soil, &[], Vec2::ZERO, 0);
        assert_eq!(bed.clips.len(), 1);
        for i in 1..=2 {
            bed.advance(Duration::from_secs(1), soil, None, &[], vec![]);
            let o = bed.plants.observe();
            assert_eq!(o.ledger.intake, [0; 3]);
            assert!(o.ledger.roots.is_empty());
            assert_eq!(
                o.ledger.growth,
                if success && i == 2 { [6; 3] } else { [0; 3] }
            );
        }
        if success {
            let paid = bed.plants.observe();
            assert_eq!(paid.tissues[0].id, id);
            assert_eq!(paid.tissues[1].cell, [10, ROW - 1]);
            assert_eq!(paid.tissues[1].organism, paid.tissues[0].organism);
            bed.advance(Duration::from_secs(1), soil, None, &[], vec![]);
            assert!(bed.plants.observe().ledger.roots[&paid.tissues[1].id].accepted[0] > 0);
        } else {
            assert_eq!(
                bed.clips.attempt(id).unwrap().phase,
                Phase::Refused(plants::Rejection::Unaffordable)
            );
            assert_eq!(bed.clips.len(), 1);
        }
    }
}

#[test]
fn separating_soil_strands_the_runner_on_the_remaining_bank() {
    let mut s = trial(4. / 3.);
    s.plants.trial_at = None;
    step(&mut s, 120);
    let o = s.plants.plants.observe();
    let runner = o.tissues.iter().find(|t| t.role == Role::Runner).unwrap();
    let soil = s.soil.as_mut().unwrap();
    let left = soil.world_point(runner.cell).unwrap().x - 0.5 * soil.cell();
    let mut bank = soil.surfaces[0];
    bank.left = left;
    soil.set_surfaces(vec![bank], SoilSupportState::Drain);
    soil.advance_loss(Duration::from_millis(200));
    s.plants.revalidate(soil);
    let after = s.plants.plants.observe();
    let r = after.tissues.iter().find(|t| t.id == runner.id).unwrap();
    assert_eq!(r.support, None);
    assert_eq!(r.stores, runner.stores);
    assert_eq!(r.organism, runner.organism);
    assert_eq!(s.plants.clips.len(), 1);
    assert_eq!(after.tissues[0].support, o.tissues[0].support);
    s.plants
        .advance(Duration::from_millis(300), soil, None, &[], vec![]);
    assert_eq!(s.plants.clips.attempt(r.id).unwrap().phase, Phase::Settling);
}

#[test]
fn acceleration_cannot_buy_settling_time_and_a_fast_pass_cannot_attach() {
    let mut s = trial(4. / 3.);
    step(&mut s, 102);
    let old = s.plants.clips.attempt(1).unwrap().settled;
    s.set_plant_playback(PlantPlayback::Preview16);
    step(&mut s, 6);
    let a = s.plants.clips.attempt(1).unwrap();
    assert_eq!(a.settled - old, Duration::from_nanos(6 * 16_666_667));
    assert_eq!(a.growth, Duration::ZERO);

    let mut flight = trial(4. / 3.);
    step(&mut flight, 65);
    flight.plants.clips.pieces[0].velocity.x = 25.;
    step(&mut flight, 39);
    assert!(flight.plants.clips.attempt(1).is_none());
    assert!(flight.plants.clips.pieces[0].velocity.x > 10.);
}

#[test]
fn capacity_debits_upkeep_but_no_root_or_fresh_reserves() {
    let mut s = trial(4. / 3.);
    step(&mut s, 210);
    let env = HostEnvironment::new(
        s.soil.as_ref().unwrap(),
        [1000; 2],
        BTreeMap::new(),
        None,
        None,
        BTreeSet::new(),
    );
    // Use the exact last-slot calculation as for a full bed with ordinary
    // growth already scheduled. The global table still has room for moss.
    let p = &mut s.plants;
    let soil = s.soil.as_ref().unwrap();
    let remaining = Duration::from_nanos(1_000_000_000 - p.pending_ns() as u64);
    p.advance_clips(soil, remaining, remaining);
    let before = p.plants.observe();
    p.clips.tick(&mut p.plants, &env, &[], 0, before.tick);
    assert_eq!(
        p.clips.attempt(1).unwrap().phase,
        Phase::Refused(plants::Rejection::TissueLimit)
    );
    let after = p.plants.observe();
    assert_eq!(after.ledger.growth, [0; 3]);
    assert!(after.ledger.maintenance[2] > 0);
    assert_eq!(after.tissues.len(), before.tissues.len());
    assert_eq!(p.clips.len(), 2);
}
