//! Outpost visits through the launcher. The human visits use only P1's
//! keyboard. The scripted match runs both seats without outside input.
use super::*;
use crate::input::{ClientInput, GameKey};
use scenario_spacewars::surface_sortie::{
    BASE_BUILD_TIME, BasePhase, CareStatus, LandingPhase, PlanetClaimPhase,
};

pub(crate) fn start(seed: u64, settings: &Settings) -> Box<dyn ClientScenario> {
    (MATCH_REGISTRATION.create)(
        seed,
        settings,
        Viewport::new(1024., 768.),
        ScenarioStartMode::Normal,
        &ScenarioAsset::None,
    )
    .unwrap()
}

pub(crate) fn state(client: &dyn ClientScenario) -> &SurfaceSortieState {
    &client
        .as_any()
        .downcast_ref::<MaterialMissionClientScenario>()
        .unwrap()
        .sortie
        .state
}

fn outside_on(client: &dyn ClientScenario, side: f32) {
    let s = state(client);
    let frame = s.base(0).unwrap().motion;
    let pilot = s.spaceling_snapshot(0).unwrap().motion;
    let local = (pilot.position - frame.position).rotate_radians(-frame.angle);
    assert!(
        side * local.x > scenario_spacewars::bases::WIDTH / 2.,
        "{local:?}"
    );
}

pub(crate) fn pause(client: &mut dyn ClientScenario) {
    let before = SurfaceSortieScenario::observe(state(client)).payload;
    client.step(&[], Duration::ZERO);
    assert_eq!(
        SurfaceSortieScenario::observe(state(client)).payload,
        before
    );
}

pub(crate) fn keyboard() -> impl FnMut(&mut dyn ClientScenario, usize, &[GameKey]) {
    let mut input = ClientInput::default();
    move |client, ticks, keys| {
        for &key in keys {
            input.press(key);
        }
        for _ in 0..ticks {
            let actions = client.map_input(&mut input, false);
            client.step(&actions, Duration::from_nanos(16_666_667));
        }
        for &key in keys {
            input.release(key);
        }
    }
}

/// Keep the visual checks and the playable route on the same inputs.
pub(crate) fn visit(mut picture: impl FnMut(&str, &dyn ClientScenario)) {
    use GameKey::{
        P1Laser as Jump, P1Reverse as Transfer, P1TurnLeft as Left, P1TurnRight as Right,
        SurfaceClaim as Claim,
    };
    // The recorded jetpack flight and walk to the healing bay were timed
    // in vacuum. Replay that world for these outpost HUD snapshots.
    let mut settings = Settings::default();
    settings.spacewars_match.atmospheres = false;
    let game = &mut *start(2, &settings);
    let mut hold = keyboard();
    let ship = state(game).location(0);
    assert!(matches!(ship, PilotLocation::Aboard(_)));
    let pilot = state(game).observation(0).spaceling;
    let base = |client: &dyn ClientScenario| state(client).base_project(0).unwrap();
    let care = |client: &dyn ClientScenario| {
        state(client)
            .observation(0)
            .planet_claim
            .unwrap()
            .service
            .unwrap()
    };
    let health =
        |client: &dyn ClientScenario| state(client).match_observation().unwrap().pilots[0].health;

    assert_eq!(base(game).phase, BasePhase::WaitingForClaim);
    assert!(base(game).stores.is_none());
    hold(game, 31, &[]);
    assert_eq!(
        state(game).observation(0).landing.phase,
        LandingPhase::Landed
    );
    hold(game, 1, &[Transfer]);
    hold(game, 1, &[]);
    hold(game, 89, &[Claim]);
    assert_eq!(state(game).location(0), PilotLocation::OnFoot);
    assert_eq!(
        state(game).observation(0).planet_claim.unwrap().phase,
        PlanetClaimPhase::Raising
    );
    assert!(base(game).id.is_none());
    hold(game, 150, &[Claim]);
    hold(game, 660, &[]);
    let scaffold = base(game);
    assert_eq!(scaffold.phase, BasePhase::Building);
    assert_eq!(scaffold.owner, Some(PlayerId::PLAYER_1));
    let hud = state(game).player_hud(0);
    assert!(hud.base.unwrap().contains("building"));
    assert_eq!(hud.base_integrity, scaffold.integrity);
    assert_eq!(hud.stores, scaffold.stores);
    assert_eq!(scaffold.stores.unwrap().energy.amount, 0.);
    assert_eq!(scaffold.stores.unwrap().minerals.amount, 0.);
    assert!(!care(game).can_enter);
    picture("base-construction", game);
    pause(game);

    // Wait out the actual 30-second clock. No shortened construction,
    // initial energy grant or manual completion in this match.
    for _ in 0..1400 {
        if base(game).complete {
            break;
        }
        hold(game, 1, &[]);
    }
    let ready = base(game);
    assert!(ready.operational_for(PlayerId::PLAYER_1), "{ready:?}");
    assert_eq!(ready.id, scaffold.id);
    assert_eq!(ready.elapsed_seconds, BASE_BUILD_TIME.as_secs_f64());
    assert_eq!(ready.stores.unwrap().energy.amount, 0.);
    assert_eq!(ready.stores.unwrap().minerals.amount, 0.);
    hold(game, 120, &[]);
    let stock = base(game).stores.unwrap();
    assert_eq!(state(game).player_hud(0).stores, Some(stock));
    for store in [stock.energy, stock.minerals] {
        assert!((store.amount - 2.).abs() < 1e-6);
        assert_eq!(store.income_per_second, 1.);
    }
    assert!(care(game).can_enter);
    picture("base-ready", game);

    // A short jetpack flight ends in a hard landing near the right ramp.
    hold(game, 32, &[Jump, Left]);
    hold(game, 4, &[Jump]);
    hold(game, 165, &[]);
    hold(game, 1, &[Jump]);
    hold(game, 101, &[]);
    let wounded = health(game);
    assert!(wounded > 0. && wounded < 100., "{wounded}");
    assert_eq!(base(game).stores.unwrap().energy.spent, 0.);
    assert_eq!(care(game).status, CareStatus::Outside);
    outside_on(game, 1.);
    picture("base-approach", game);

    hold(game, 26, &[Left]);
    hold(game, 24, &[]);
    assert_eq!(care(game).status, CareStatus::Healing);
    assert!(health(game) > wounded && health(game) < 100.);
    assert!(state(game).player_hud(0).base.unwrap().contains("healing"));
    pause(game);
    picture("base-healing", game);
    hold(game, 91, &[]);
    assert_eq!(care(game).status, CareStatus::FullHealth);
    let paid = base(game).stores.unwrap().energy.spent;
    assert!(
        (paid - f64::from(100. - wounded)).abs() < 1e-5,
        "{paid} for {wounded}"
    );

    // Leave to the left, turn around on the ground and cross both doors
    // again to reach the original ship.
    hold(game, 50, &[Left]);
    hold(game, 45, &[]);
    assert!(!care(game).inside);
    outside_on(game, -1.);
    hold(game, 26, &[Right]);
    hold(game, 20, &[]);
    assert!(care(game).inside);
    hold(game, 36, &[Right]);
    hold(game, 60, &[]);
    assert!(!care(game).inside);
    outside_on(game, 1.);
    hold(game, 1, &[Transfer]);
    assert_eq!(state(game).location(0), ship);
    assert_eq!(state(game).observation(0).spaceling, pilot);
    assert_eq!(base(game).id, scaffold.id);
    assert_eq!(health(game), 100.);
    let end = base(game).stores.unwrap();
    assert_eq!(end.energy.spent, paid);
    assert_eq!(end.minerals.spent, 0.);
    assert!((end.energy.amount + paid - end.minerals.amount).abs() < 1e-8);
    assert_eq!(state(game).match_outcome(), None);
    picture("base-return", game);

    let fresh = start(2, &settings);
    assert_eq!(base(&*fresh).phase, BasePhase::WaitingForClaim);
    assert!(base(&*fresh).stores.is_none());
    assert!(state(&*fresh).base_events().is_empty());
}

// This visit depends on the current bots' choice of destinations. Keep it
// reproducible without making their route a requirement on every policy.
#[test]
#[ignore = "two scripted players through a capture, replacement and round end"]
fn scripted_outposts_change_hands_in_a_normal_match() {
    use engine_common::SpacewarsController::RuleBot;
    use scenario_spacewars::surface_sortie::{TankLossReason, TankProduction::*};
    let mut settings = Settings::default();
    settings.spacewars.player_1_controller = RuleBot;
    settings.spacewars.player_2_controller = RuleBot;
    let game = &mut *start(7, &settings);
    let p1 = PlayerId::PLAYER_1;
    let p2 = PlayerId::PLAYER_2;
    let mut lost = None;
    let mut neutral = None;
    let mut captured = None;
    let mut confirmed = false;
    for _ in 0..36_000 {
        game.step(&[], Duration::from_nanos(16_666_667));
        let s = state(game);
        if let Some(Lost {
            job,
            reason: TankLossReason::TankDestroyed,
        }) = s.tank_production(0)
        {
            eprintln!("lost on {} {job:?}", s.tick());
            lost = Some(job);
        }
        // The government planet is first claimed by P1. P2 later takes
        // the outpost before its own build has finished.
        match s.tank_production(1).unwrap() {
            Paused {
                job,
                owner: None,
                elapsed,
                ..
            } => {
                assert_eq!(job.payer, p1);
                assert!(elapsed > Duration::ZERO && elapsed < job.recipe.duration);
                assert_eq!(*neutral.get_or_insert((job, elapsed)), (job, elapsed));
            }
            Paused {
                job,
                owner: Some(owner),
                elapsed,
                ..
            } if owner == p2 && captured.is_none() => {
                assert_eq!(neutral, Some((job, elapsed)));
                eprintln!("captured on {} with {elapsed:?} {job:?}", s.tick());
                captured = Some(job);
            }
            Assigned { job, owner } if owner == p2 && !confirmed => {
                assert_eq!(Some(job), captured);
                let Some(Assigned {
                    job: replacement,
                    owner,
                }) = s.tank_production(0)
                else {
                    continue;
                };
                let previous = lost.unwrap();
                assert_eq!(owner, p2);
                assert_ne!(replacement.id, previous.id);
                assert_eq!(replacement.base, previous.base);
                assert_eq!(replacement.payer, p2);
                for (home, count) in [(0, 2.), (1, 1.)] {
                    let spent = s.base_project(home).unwrap().stores.unwrap().expenses;
                    assert_eq!(spent.tank_minerals, 50. * count);
                    assert_eq!(spent.tank_energy, 25. * count);
                }
                eprintln!("both guards active on {} {replacement:?}", s.tick());
                confirmed = true;
            }
            _ => {}
        }
        if game.is_game_over() {
            break;
        }
    }
    assert!(confirmed);
    let round = state(game).match_observation().unwrap();
    eprintln!(
        "round ended on {:?} with {:?} planets, {:?}",
        round.finished_tick, round.owned_planets, round.reason
    );
    assert!(round.outcome.is_some());
}
