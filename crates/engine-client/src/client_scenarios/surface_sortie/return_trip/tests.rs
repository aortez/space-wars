use super::*;

const DT: Duration = Duration::from_nanos(16_666_667);

#[test]
fn each_live_trial_departs_before_the_next_preview() {
    let mut host = HatchTour::start(42, 0, 0).unwrap();
    assert_eq!(host.registration().id, "spacewars-return");
    for (index, trial) in TRIALS.into_iter().enumerate() {
        let tour = host.tour.as_ref().unwrap();
        assert_eq!(tour.index, index);
        assert_eq!(tour.stage, Stage::Preview);
        let initial_tick = host.state.tick();
        for _ in 0..90 {
            host.step(&[], DT);
        }
        assert_eq!(host.state.tick(), initial_tick);
        let mut holds = Vec::new();
        let mut saw_work = false;
        for _ in 0..1500 {
            let tick = host.state.tick();
            let tour = host.tour.as_ref().unwrap();
            assert_eq!(tour.index, index, "{trial:?}");
            if tour.stage == Stage::Departed {
                break;
            }
            if let Some(SurfaceHand::Holding { object, .. }) = host.state.hand(0)
                && holds.last() != Some(&object)
            {
                holds.push(object);
            }
            let slow = tour.slow_motion();
            host.step(&[], DT);
            saw_work |= slow && tick == host.state.tick();
        }
        let tour = host.tour.as_ref().unwrap();
        assert_eq!(tour.stage, Stage::Departed, "{trial:?}");
        assert!(matches!(host.state.location(0), PilotLocation::Aboard(_)));
        assert_eq!(tour.boarded_far, trial == HatchTrial::Rock);
        assert_eq!(saw_work, trial != HatchTrial::Clear);
        match trial {
            HatchTrial::Clear => assert!(holds.is_empty()),
            HatchTrial::Jammed => assert!(matches!(holds.as_slice(), [a,b,c] if a == c && a != b)),
            _ => assert_eq!(holds.len(), 1),
        }
        let tick = host.state.tick();
        for _ in 0..120 {
            host.step(&[], DT);
        }
        assert_eq!(host.state.tick(), tick);
        host.step(&[], DT);
    }
    assert_eq!(host.tour.unwrap().index, 0);
}

#[test]
fn portrait_and_landscape_keep_the_short_log_in_view_during_the_shove() {
    let mut host = HatchTour::start(42, 0, 0).unwrap();
    let mut saw_log = false;
    for _ in 0..600 {
        host.step(&[], DT);
        let tour = host.tour.as_ref().unwrap();
        if tour.stage == Stage::Launch {
            break;
        }
        if let Some(SurfaceHand::Holding { object, point, .. }) = host.state.hand(0)
            && tour.first_hold.is_some_and(|first| first != object)
        {
            saw_log = true;
            for viewport in [Viewport::new(480., 800.), Viewport::new(800., 480.)] {
                let camera = host.frames_for_view(viewport, false)[0].camera;
                let bounds = camera.world_bounds(viewport.aspect_ratio());
                // The pilot grips the left end of the one-meter log.
                assert!(bounds.min.x < point.x && point.x + 1. <= bounds.max.x);
            }
        }
    }
    assert!(saw_log);
}

#[test]
fn change_and_replay_are_edges_and_pause_freezes_the_tour() {
    let mut host = HatchTour::start(42, 0, 0).unwrap();
    let button = |horizontal, primary_held| {
        [SurfaceSortieAction {
            horizontal,
            primary_held,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1)]
    };
    host.step(&button(1., false), Duration::ZERO);
    assert_eq!(host.tour.as_ref().unwrap().index, 0);
    for _ in 0..110 {
        host.step(&button(-1., false), DT);
    }
    assert_eq!(host.tour.as_ref().unwrap().index, 3);
    assert_eq!(host.tour.as_ref().unwrap().stage, Stage::Returning);
    host.step(&button(0., true), DT);
    let trial = host.tour.as_ref().unwrap();
    assert_eq!(trial.index, 3);
    assert_eq!(trial.stage, Stage::Preview);
    for _ in 0..90 {
        host.step(&[], Duration::ZERO);
    }
    assert_eq!(host.tour.as_ref().unwrap().elapsed, 0);
    host.step(&button(1., false), DT);
    assert_eq!(host.tour.as_ref().unwrap().index, 0);
}
