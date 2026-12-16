//! Standalone chess through the control API: the controls that `ui state`
//! lists on chess's screen, and `ui activate` doing what a tap on each one
//! does.

use super::*;

/// The gameplay screen can appear one update before Chess publishes its
/// controls and status. Wait for the first snapshot at startup only.
fn snapshot(h: &mut FunctionalHarness) -> Option<Value> {
    let text = h
        .client
        .request_before("status\n", request_deadline())
        .unwrap();
    let json = text.lines().find_map(|line| line.strip_prefix("chess="))?;
    Some(serde_json::from_str(json).unwrap())
}

fn status(h: &mut FunctionalHarness) -> Value {
    snapshot(h).expect("chess's line of status")
}

/// Activates chess's control `name` on the screen and revision that `state`
/// shows.
fn chess(h: &mut FunctionalHarness, name: &str, state: &UiState) -> UiState {
    h.activate_guarded(&format!("gameplay.chess.{name}"), state)
}

/// Waits until chess's line of `status` gives `field` as `value`, and returns
/// `ui state` from then.
fn until(h: &mut FunctionalHarness, field: &str, value: Value) -> UiState {
    let deadline = Instant::now() + TRANSITION_TIMEOUT;
    while status(h)[field] != value {
        assert!(
            Instant::now() < deadline,
            "chess's {field} did not become {value}"
        );
        thread::sleep(POLL_INTERVAL);
    }
    h.state()
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn chess_starts_plays_and_resigns_through_its_controls_smoke() {
    run_functional_test("chess-controls", |h| {
        let page = h.wait_until_ready();
        let page = h.activate_until_scenario("chess", page);
        let started = h.activate_guarded("launcher.start", &page);
        h.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("chess".into()),
                revision_after: Some(started.revision),
            },
            TRANSITION_TIMEOUT,
        );

        // Chess opens on its menu, which sets up a game against the computer
        // at Easy.
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        let menu = loop {
            if let Some(first) = snapshot(h) {
                assert_eq!(first["menu"], "entry");
                break h.state();
            }
            assert!(Instant::now() < deadline, "Chess did not publish status");
            thread::sleep(POLL_INTERVAL);
        };
        assert_eq!(
            control_ids(&menu),
            ["gameplay.chess.new-game", "gameplay.chess.watch"]
        );
        assert_eq!(selected_control(&menu), "gameplay.chess.new-game");
        let setup = chess(h, "new-game", &menu);
        assert_eq!(selected_control(&setup), "gameplay.chess.mode");
        let setup = chess(h, "level.previous", &setup);
        assert_eq!(selected_control(&setup), "gameplay.chess.level");
        assert_eq!(
            control_value(&setup, "gameplay.chess.level.next"),
            Some("Computer: Easy")
        );
        let board = chess(h, "start", &setup);
        assert_eq!(board.controls.len(), 66);
        assert_eq!(
            control_value(&board, "gameplay.chess.square.e2"),
            Some("White pawn")
        );

        // The squares play e2e4, and the computer answers.
        let picked = chess(h, "square.e2", &board);
        assert_eq!(
            control_value(&picked, "gameplay.chess.square.e2"),
            Some("White pawn, picked up")
        );
        let played = chess(h, "square.e4", &picked);
        assert_eq!(control_value(&played, "gameplay.chess.square.e2"), None);
        assert_eq!(
            control_value(&played, "gameplay.chess.square.e4"),
            Some("White pawn")
        );
        let moved = status(h);
        assert_eq!(moved["last_move"], "e2e4");
        assert_eq!(
            moved["black"],
            json!({"player": "computer", "level": "easy", "bird": "crow"})
        );
        let answered = until(h, "actions", json!(2));

        // Resigning asks first.
        let asked = chess(h, "resign", &answered);
        assert_eq!(
            control_ids(&asked),
            [
                "gameplay.chess.dialog.resign",
                "gameplay.chess.dialog.cancel"
            ]
        );
        assert_eq!(selected_control(&asked), "gameplay.chess.dialog.cancel");
        let over = chess(h, "dialog.resign", &asked);
        assert_eq!(
            status(h)["result"],
            json!({"winner": "black", "by": "resignation"})
        );

        // A pause takes chess's controls away.
        let pause_requested = h.pause_guarded(&over);
        h.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                scenario: Some("chess".into()),
                revision_after: Some(pause_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        let refused = h.expect_activate_failure("gameplay.chess.menu", None, None);
        assert_eq!(refused.code, ControlFailureCode::ControlUnavailable);
    });
}
