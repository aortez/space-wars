use super::*;

fn target(x: f32, y: f32, height: f32) -> CameraTarget {
    CameraTarget {
        camera: Camera2::new(RenderPoint::new(x, y), height),
        anchor: RenderPoint::ZERO,
        focus: CameraFocus::Vehicle,
        framed_opponent: false,
    }
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.002, "{a} != {b}");
}

#[test]
fn camera_zoom_and_focus_ease_without_overshoot_in_both_directions() {
    for (from, to) in [
        (target(0.0, 0.0, 260.0), target(3.0, 6.0, 44.0)),
        (target(3.0, 6.0, 44.0), target(0.0, 0.0, 260.0)),
    ] {
        let mut camera = PlayerCamera::new(from);
        let mut previous = camera.displayed(1.0);
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        camera.advance(to, dt);
        assert!(camera.height > 44.0 && camera.height < 260.0);
        assert!(camera.offset.y > 0.0 && camera.offset.y < 6.0);
        for _ in 0..180 {
            let next = camera.displayed(1.0);
            assert!(
                (next.height - to.camera.height).abs()
                    <= (previous.height - to.camera.height).abs()
            );
            assert!(
                (next.center.y - to.camera.center.y).abs()
                    <= (previous.center.y - to.camera.center.y).abs()
            );
            previous = next;
            camera.advance(to, dt);
        }
        near(camera.height, to.camera.height);
        near(camera.offset.y, to.camera.center.y);
    }
}

#[test]
fn camera_easing_is_time_based_at_30_60_and_120_updates() {
    let initial = target(0.0, 0.0, 260.0);
    let desired = target(16.0, 7.0, 44.0);
    let samples = [30, 60, 120].map(|hz| {
        let mut camera = PlayerCamera::new(initial);
        for _ in 0..hz {
            camera.advance(desired, Duration::from_secs_f64(1.0 / hz as f64));
        }
        camera.displayed(1.0)
    });
    for sample in &samples[1..] {
        near(sample.center.x, samples[0].center.x);
        near(sample.center.y, samples[0].center.y);
        near(sample.height, samples[0].height);
    }
}

#[test]
fn camera_carries_active_actor_motion_without_follow_lag() {
    let mut desired = target(20.0, -4.0, 260.0);
    let mut camera = PlayerCamera::new(desired);
    for _ in 0..600 {
        desired.anchor.x += 4.0;
        desired.anchor.y -= 2.0;
        desired.camera.center.x += 4.0;
        desired.camera.center.y -= 2.0;
        camera.advance(desired, Duration::from_secs_f64(1.0 / 60.0));
        assert_eq!(camera.displayed(1.0), desired.camera);
        assert_eq!(camera.sky_anchor(), desired.anchor);
    }
}

#[test]
fn framing_an_opponent_leaves_the_sky_anchor_on_the_ship() {
    let solo = target(0.0, 0.0, 260.0);
    let mut pair = target(100.0, 0.0, 200.0 / 0.6);
    pair.framed_opponent = true;
    let mut camera = PlayerCamera::new(solo);
    for (desired, halfway) in [(pair, 50.0), (solo, 25.0)] {
        camera.advance(desired, Duration::from_secs_f32(FOCUS_HALF_LIFE));
        near(camera.displayed(1.0).center.x, halfway);
        assert_eq!(camera.sky_anchor(), solo.anchor);
    }
}

#[test]
fn camera_boarding_changes_anchor_without_an_instant_focus_jump() {
    let aboard = target(0.0, 0.0, 44.0);
    let mut on_foot = target(8.0, 7.0, 44.0);
    on_foot.anchor = RenderPoint::new(8.0, 0.0);
    on_foot.focus = CameraFocus::Spaceling;
    let dt = Duration::from_secs_f64(1.0 / 60.0);
    let mut camera = PlayerCamera::new(aboard);
    camera.advance(on_foot, dt);
    let first = camera.displayed(1.0);
    assert!(first.center.x > 0.0 && first.center.x < 1.0, "{first:?}");
    assert!(first.center.y > 0.0 && first.center.y < 1.0);
    near(camera.sky_anchor().x, first.center.x);
    near(camera.sky_anchor().y, 0.0);
    for _ in 0..120 {
        camera.advance(on_foot, dt);
    }
    let before_board = camera.displayed(1.0);
    near(camera.sky_anchor().x, on_foot.anchor.x);
    camera.advance(aboard, dt);
    let after_board = camera.displayed(1.0);
    assert!(after_board.center.x < before_board.center.x);
    assert!(after_board.center.x > before_board.center.x - 1.0);
    near(camera.sky_anchor().x, after_board.center.x);
}

#[test]
fn camera_pause_freezes_and_restart_or_teleport_snaps() {
    let initial = target(10.0, 20.0, 100.0);
    let mut camera = PlayerCamera::new(initial);
    let mut distant = target(5010.0, 1020.0, 44.0);
    distant.anchor = RenderPoint::new(5000.0, 1000.0);
    camera.advance(distant, Duration::ZERO);
    assert_eq!(camera, PlayerCamera::new(initial));
    camera.advance(distant, Duration::from_secs_f64(1.0 / 60.0));
    assert_eq!(camera, PlayerCamera::new(distant));
    assert_eq!(PlayerCamera::new(initial).displayed(1.0), initial.camera);
}

#[test]
fn camera_keeps_active_actor_visible_while_zooming_in_on_narrow_panes() {
    let mut initial = target(125.0, -80.0, 440.0);
    initial.framed_opponent = true;
    let mut camera = PlayerCamera::new(initial);
    for _ in 0..120 {
        camera.advance(target(0.0, 0.0, 44.0), Duration::from_secs_f64(1.0 / 60.0));
        for aspect in [0.18, 512.0 / 768.0, 400.0 / 480.0, 1.0] {
            let view = camera.displayed(aspect);
            let subject = view.world_to_viewport(RenderPoint::ZERO, aspect);
            assert!((0.0999..=0.9001).contains(&subject.x), "{subject:?}");
            assert!((0.0999..=0.9001).contains(&subject.y), "{subject:?}");
        }
    }
}

#[test]
fn camera_rotation_eases_via_shortest_arc_and_wraps_cleanly_at_south_pole() {
    let mut from = target(0.0, 0.0, 44.0);
    from.camera.rotation = 3.05;
    let mut to = target(0.0, 0.0, 44.0);
    to.camera.rotation = -3.05;
    let dt = Duration::from_secs_f64(1.0 / 60.0);
    let mut camera = PlayerCamera::new(from);
    let mut prev_err = wrap_angle(to.camera.rotation - from.camera.rotation).abs();
    assert!(
        prev_err < 0.2,
        "should cross seam via short arc: {prev_err}"
    );
    for _ in 0..180 {
        camera.advance(to, dt);
        let cur = camera.displayed(1.0).rotation;
        let err = wrap_angle(to.camera.rotation - cur).abs();
        assert!(err <= prev_err + 1e-5, "overshot: {err} > {prev_err}");
        // Must stay near ±π rather than swinging through 0.
        assert!(cur.abs() > 2.9, "swung the long way around: {cur}");
        prev_err = err;
    }
    assert!(wrap_angle(to.camera.rotation - camera.displayed(1.0).rotation).abs() < 0.002);
}

#[test]
fn rotated_camera_keeps_active_actor_inside_narrow_pane_margins() {
    let mut initial = target(125.0, -80.0, 440.0);
    initial.camera.rotation = 0.0;
    let mut desired = target(0.0, 0.0, 10.0);
    desired.camera.rotation = -1.9;
    let mut camera = PlayerCamera::new(initial);
    for _ in 0..120 {
        camera.advance(desired, Duration::from_secs_f64(1.0 / 60.0));
        for aspect in [0.18, 512.0 / 768.0, 1.0, 16.0 / 9.0] {
            let view = camera.displayed(aspect);
            let subject = view.world_to_viewport(RenderPoint::ZERO, aspect);
            assert!(
                (0.0999..=0.9001).contains(&subject.x) && (0.0999..=0.9001).contains(&subject.y),
                "aspect={aspect} rot={} subject={subject:?}",
                view.rotation
            );
        }
    }
}
