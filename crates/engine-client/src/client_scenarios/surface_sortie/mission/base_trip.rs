//! A two-human launcher match. All changes after creating the world come
//! from P1's keyboard controls, including the damage that needs treatment.
use super::*;
use crate::input::{ClientInput, GameKey};
use scenario_spacewars::surface_sortie::{
    BASE_BUILD_TIME, BasePhase, CareStatus, LandingPhase, PlanetClaimPhase,
};

fn start() -> Box<dyn ClientScenario> {
    (MATCH_REGISTRATION.create)(
        2,
        &Settings::default(),
        Viewport::new(1024., 768.),
        ScenarioStartMode::Normal,
        &ScenarioAsset::None,
    )
    .unwrap()
}

fn state(client: &dyn ClientScenario) -> &SurfaceSortieState {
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

fn pause(client: &mut dyn ClientScenario) {
    let before = SurfaceSortieScenario::observe(state(client)).payload;
    client.step(&[], Duration::ZERO);
    assert_eq!(
        SurfaceSortieScenario::observe(state(client)).payload,
        before
    );
}

/// Keep the visual checks and the playable route on the same inputs.
pub(crate) fn visit(mut picture: impl FnMut(&str, &dyn ClientScenario)) {
    use GameKey::{
        P1Laser as Jump, P1Reverse as Transfer, P1TurnLeft as Left, P1TurnRight as Right,
    };
    let game = &mut *start();
    let mut input = ClientInput::default();
    let mut hold = |client: &mut dyn ClientScenario, ticks: usize, keys: &[GameKey]| {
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
    };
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
    hold(game, 90, &[]);
    assert_eq!(state(game).location(0), PilotLocation::OnFoot);
    assert_eq!(
        state(game).observation(0).planet_claim.unwrap().phase,
        PlanetClaimPhase::Raising
    );
    assert!(base(game).id.is_none());
    hold(game, 810, &[]);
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

    let fresh = start();
    assert_eq!(base(&*fresh).phase, BasePhase::WaitingForClaim);
    assert!(base(&*fresh).stores.is_none());
    assert!(state(&*fresh).base_events().is_empty());
}
