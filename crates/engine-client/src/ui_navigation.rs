//! Backend-neutral menu actions shared by keyboards and gamepads.

use spacewars_control::UiAction;

pub(crate) fn moved_selection(current: i32, item_count: i32, delta: i32) -> i32 {
    if item_count <= 0 {
        return 0;
    }
    (current.clamp(0, item_count - 1) + delta).rem_euclid(item_count)
}

#[cfg(test)]
pub(crate) fn moved_launcher_selection(current: i32, action: UiAction) -> i32 {
    moved_launcher_selection_with_quit(current, action, true)
}

pub(crate) fn moved_launcher_selection_with_quit(
    current: i32,
    action: UiAction,
    quit_available: bool,
) -> i32 {
    if let Some(next) = show_all_selection(current, action) {
        return next;
    }
    if let Some(next) = multiplayer_row_selection(current, action, false) {
        return next;
    }
    if let Some(next) = launcher_footer_selection(current, action, quit_available) {
        return next;
    }
    // Scenario, Play, [Options, Controls, Multiplayer (10), System], Quit footer.
    // Keep old control indices stable even though their layout has changed.
    let current = current.clamp(0, 5);
    let next = match action {
        UiAction::Up => [4, 0, 1, 1, 2, 1][current as usize],
        UiAction::Down => [1, 2, 4, 4, 0, 4][current as usize],
        UiAction::Left => [0, 1, 5, 2, 4, 10][current as usize],
        UiAction::Right => [0, 1, 3, 10, 4, 2][current as usize],
        _ => current,
    };
    if !quit_available && next == 4 {
        if current == 5 { 11 } else { 7 }
    } else {
        next
    }
}

/// The same layout adds Play New World beside Play; Quit stays in the footer.
#[cfg(test)]
pub(crate) fn moved_match_launcher_selection(current: i32, action: UiAction) -> i32 {
    moved_match_launcher_selection_with_quit(current, action, true)
}

pub(crate) fn moved_match_launcher_selection_with_quit(
    current: i32,
    action: UiAction,
    quit_available: bool,
) -> i32 {
    if let Some(next) = show_all_selection(current, action) {
        return next;
    }
    if let Some(next) = multiplayer_row_selection(current, action, true) {
        return next;
    }
    if let Some(next) = launcher_footer_selection(current, action, quit_available) {
        return next;
    }
    let current = current.clamp(0, 6) as usize;
    let next = match action {
        UiAction::Up => [4, 0, 1, 1, 2, 6, 0][current],
        UiAction::Down => [1, 2, 4, 4, 0, 4, 5][current],
        UiAction::Left => [0, 6, 5, 2, 4, 10, 1][current],
        UiAction::Right => [0, 6, 3, 10, 4, 2, 1][current],
        _ => current as i32,
    };
    if !quit_available && next == 4 {
        if current == 5 { 11 } else { 7 }
    } else {
        next
    }
}

fn multiplayer_row_selection(current: i32, action: UiAction, material_match: bool) -> Option<i32> {
    if current != 10 {
        return None;
    }
    Some(match action {
        UiAction::Up => {
            if material_match {
                6
            } else {
                1
            }
        }
        UiAction::Down => 7,
        UiAction::Left => 3,
        UiAction::Right => 5,
        _ => 10,
    })
}

// The new control keeps its own index so existing API focus meanings stay stable.
fn show_all_selection(current: i32, action: UiAction) -> Option<i32> {
    match (current, action) {
        (0, UiAction::Down) | (1 | 6, UiAction::Up) => Some(9),
        (9, UiAction::Up) => Some(0),
        (9, UiAction::Down) => Some(1),
        (9, _) => Some(9),
        _ => None,
    }
}

fn launcher_footer_selection(current: i32, action: UiAction, quit_available: bool) -> Option<i32> {
    if !quit_available {
        const KIOSK_FOOTER: [i32; 2] = [7, 11];
        if current == 4 {
            return Some(match action {
                UiAction::Up => 2,
                UiAction::Down => 0,
                UiAction::Left => 11,
                _ => 7,
            });
        }
        let i = KIOSK_FOOTER.iter().position(|&item| item == current)?;
        return Some(match action {
            UiAction::Left => KIOSK_FOOTER[(i + KIOSK_FOOTER.len() - 1) % KIOSK_FOOTER.len()],
            UiAction::Right => KIOSK_FOOTER[(i + 1) % KIOSK_FOOTER.len()],
            UiAction::Up => 5,
            UiAction::Down => 0,
            _ => current,
        });
    }
    const FOOTER: [i32; 3] = [4, 7, 11];
    let i = FOOTER.iter().position(|&item| item == current)?;
    match action {
        UiAction::Left => Some(FOOTER[(i + FOOTER.len() - 1) % FOOTER.len()]),
        UiAction::Right => Some(FOOTER[(i + 1) % FOOTER.len()]),
        _ if current == 4 => None,
        UiAction::Up => Some(5),
        UiAction::Down => Some(0),
        _ => Some(current),
    }
}

pub(crate) fn moved_launcher_controls_selection(current: i32, action: UiAction) -> i32 {
    match action {
        UiAction::Up | UiAction::Left => moved_selection(current, 3, -1),
        UiAction::Down | UiAction::Right => moved_selection(current, 3, 1),
        _ => current.clamp(0, 2),
    }
}

pub(crate) fn moved_pizza_selection(current: i32, action: UiAction) -> i32 {
    match (current, action) {
        (0 | 1, UiAction::Up) | (4 | 5, UiAction::Down) => 6,
        (6, UiAction::Up) => 4,
        (6, UiAction::Down) => 0,
        (6, _) => 6,
        _ => moved_ingame_selection(current, true, action),
    }
}

/// Two columns, ending with Sound (paired with Benchmark/Clock's extra item).
pub(crate) fn moved_ingame_selection(current: i32, extra_row_item: bool, action: UiAction) -> i32 {
    if extra_row_item {
        let current = current.clamp(0, 5);
        match action {
            UiAction::Up => [4, 5, 0, 1, 2, 3][current as usize],
            UiAction::Down => [2, 3, 4, 5, 0, 1][current as usize],
            UiAction::Left | UiAction::Right => [1, 0, 3, 2, 5, 4][current as usize],
            _ => current,
        }
    } else {
        let current = current.clamp(0, 4);
        match action {
            UiAction::Up => [4, 4, 0, 1, 2][current as usize],
            UiAction::Down => [2, 3, 4, 4, 0][current as usize],
            UiAction::Left | UiAction::Right => [1, 0, 3, 2, 4][current as usize],
            _ => current,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_wraps_in_both_directions() {
        assert_eq!(moved_selection(0, 5, -1), 4);
        assert_eq!(moved_selection(4, 5, 1), 0);
        assert_eq!(moved_selection(2, 5, 1), 3);
    }

    #[test]
    fn action_codes_round_trip() {
        for action in UiAction::ALL {
            assert_eq!(UiAction::from_code(action.code()), Some(action));
        }
        assert_eq!(UiAction::from_code(99), None);
    }

    #[test]
    fn launcher_navigation_matches_the_visible_grid() {
        for navigate in [moved_launcher_selection, moved_match_launcher_selection] {
            assert_eq!(navigate(4, UiAction::Right), 7);
            assert_eq!(navigate(7, UiAction::Left), 4);
            assert_eq!(navigate(7, UiAction::Right), 11);
            assert_eq!(navigate(11, UiAction::Right), 4);
            assert_eq!(navigate(4, UiAction::Left), 11);
            assert_eq!(navigate(11, UiAction::Left), 7);
            assert_eq!(navigate(7, UiAction::Up), 5);
            assert_eq!(navigate(7, UiAction::Down), 0);
        }
        assert_eq!(moved_launcher_selection(0, UiAction::Down), 9);
        assert_eq!(moved_launcher_selection(9, UiAction::Down), 1);
        assert_eq!(moved_launcher_selection(1, UiAction::Down), 2);
        assert_eq!(moved_launcher_selection(2, UiAction::Right), 3);
        assert_eq!(moved_launcher_selection(3, UiAction::Right), 10);
        assert_eq!(moved_launcher_selection(10, UiAction::Right), 5);
        assert_eq!(moved_launcher_selection(5, UiAction::Right), 2);
        assert_eq!(moved_launcher_selection(2, UiAction::Down), 4);
        assert_eq!(moved_launcher_selection(10, UiAction::Down), 7);
        assert_eq!(moved_launcher_selection(4, UiAction::Down), 0);
        assert_eq!(moved_launcher_selection(5, UiAction::Left), 10);
        assert_eq!(moved_launcher_selection(10, UiAction::Left), 3);
        assert_eq!(moved_match_launcher_selection(1, UiAction::Right), 6);
        assert_eq!(moved_match_launcher_selection(6, UiAction::Down), 5);
        assert_eq!(moved_match_launcher_selection(5, UiAction::Down), 4);
        assert_eq!(moved_match_launcher_selection(4, UiAction::Up), 2);
        assert_eq!(moved_match_launcher_selection(6, UiAction::Left), 1);
    }

    #[test]
    fn kiosk_launcher_navigation_never_focuses_hidden_quit() {
        for navigate in [
            moved_launcher_selection_with_quit,
            moved_match_launcher_selection_with_quit,
        ] {
            for start in [0, 1, 2, 3, 4, 5, 6, 7, 9, 10, 11] {
                for action in [
                    UiAction::Up,
                    UiAction::Down,
                    UiAction::Left,
                    UiAction::Right,
                ] {
                    assert_ne!(
                        navigate(start, action, false),
                        4,
                        "start={start} action={action:?}"
                    );
                }
            }
            assert_eq!(navigate(7, UiAction::Left, false), 11);
            assert_eq!(navigate(11, UiAction::Right, false), 7);
            assert_eq!(navigate(0, UiAction::Up, false), 7);
            assert_eq!(navigate(5, UiAction::Down, false), 11);
        }
    }

    #[test]
    fn launcher_controls_navigation_reaches_touch_test() {
        assert_eq!(moved_launcher_controls_selection(0, UiAction::Right), 1);
        assert_eq!(moved_launcher_controls_selection(0, UiAction::Down), 1);
        assert_eq!(moved_launcher_controls_selection(1, UiAction::Right), 2);
        assert_eq!(moved_launcher_controls_selection(2, UiAction::Right), 0);
        assert_eq!(moved_launcher_controls_selection(0, UiAction::Left), 2);
    }

    #[test]
    fn pause_navigation_accounts_for_optional_benchmark() {
        assert_eq!(moved_ingame_selection(0, true, UiAction::Down), 2);
        assert_eq!(moved_ingame_selection(2, true, UiAction::Down), 4);
        assert_eq!(moved_ingame_selection(4, true, UiAction::Down), 0);
        assert_eq!(moved_ingame_selection(0, false, UiAction::Down), 2);
        assert_eq!(moved_ingame_selection(2, false, UiAction::Right), 3);
    }
}
