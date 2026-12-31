use super::FIELDS;
use crate::MainWindow;
use slint::Model;
use spacewars_control::{UiAction, UiControl};
use std::borrow::Cow;

const MANAGER_ROW_FOCUS_BASE: i32 = 1000;
const MANAGER_ROW_FOCUS_STRIDE: i32 = 10;

const ACTIONS: [&str; 12] = [
    "training.pause",
    "training.duck.stop_button",
    "training.new",
    "training.back",
    "training.preview.current",
    "training.preview.best",
    "training.duck.term",
    "training.duck.steer",
    "training.preview.speed",
    "training.preview.follow",
    "training.duck.brain.current",
    "training.duck.brain.best",
];

/// The focus of Steer's first settings row. The rail keeps its own focus
/// numbers while Steer shows. Row 6 (`generations`) uses focus 68 because 26 is Insights.
pub(super) const SETTINGS_FOCUS: i32 = 20;
pub(super) const GENERATIONS_FOCUS: i32 = 68;
const SETTINGS_FOCUS_IDS: [i32; 7] = [20, 21, 22, 23, 24, 25, GENERATIONS_FOCUS];

fn settings_row_for_focus(focus: i32) -> Option<usize> {
    SETTINGS_FOCUS_IDS.iter().position(|&id| id == focus)
}

const BRAIN_ACTIONS: [(&str, &str); 17] = [
    ("training.duck.brain.move", "Inspect move output"),
    ("training.duck.brain.jump", "Inspect jump output"),
    ("training.duck.brain.run", "Inspect run output"),
    ("training.duck.brain.dive", "Inspect dive output"),
    ("training.duck.brain.pause", "Play or pause replay"),
    ("training.duck.brain.step", "Advance one decision"),
    (
        "training.duck.brain.compare",
        "Compare champion from both entrances",
    ),
    ("training.duck.brain.close", "Close brain inspector"),
    ("training.duck.brain.step_back", "Step back 10 ticks"),
    ("training.duck.brain.next_event", "Jump to next event"),
    (
        "training.duck.brain.vs_scripted",
        "Compare champion vs scripted",
    ),
    ("training.duck.brain.archive", "Compare archived champion"),
    (
        "training.duck.brain.archive_prev",
        "Previous archived champion",
    ),
    ("training.duck.brain.archive_next", "Next archived champion"),
    ("training.duck.brain.lesion", "Cycle live brain lesion"),
    (
        "training.duck.brain.save",
        "Save inspected brain to C3 library",
    ),
    (
        "training.duck.brain.polar_scale",
        "Toggle polar radial scale",
    ),
];

fn enabled(w: &MainWindow, id: &str) -> bool {
    let runs_open = w.get_duck_runs_open();
    let scores =
        !w.get_duck_steering() && !w.get_duck_insights() && !runs_open && w.get_duck_inspect() < 0;
    let has_points = w.get_training_points().row_count() > 0;
    let vs_scripted = w.get_duck_compare_mode() == 2;
    match id {
        "training.pause" => w.get_training_can_pause(),
        "training.resume" => w.get_training_can_resume(),
        "training.stop" | "training.duck.stop_button" => w.get_training_can_stop(),
        "training.new" => w.get_training_can_start(),
        "training.preview.follow" => w.get_duck_can_follow(),
        "training.preview.goals" => scores,
        "training.preview.best" => !(w.get_duck_inspect() >= 0 && vs_scripted),
        "training.preview.split" => {
            w.get_duck_wide() && !w.get_duck_compare() && w.get_duck_inspect() < 0
        }
        "training.preview.speed"
        | "training.duck.term"
        | "training.duck.chart_view"
        | "training.duck.chart_scope" => scores,
        id if id.starts_with("training.duck.term.") => scores,
        "training.duck.best_source" => {
            scores && !w.get_duck_compare() && !w.get_duck_best_source_label().is_empty()
        }
        "training.duck.lens" => scores && !w.get_duck_compare() && has_points,
        "training.duck.random_next" => {
            scores && !w.get_duck_compare() && has_points && w.get_duck_best_can_next()
        }
        "training.duck.insights" => true,
        "training.duck.runs" => {
            w.get_duck_runs_count() > 1
                || w.get_duck_queue_available()
                || w.get_duck_queue_count() > 0
                || runs_open
        }
        "training.duck.runs.race_chart" => runs_open,
        "training.duck.runs.filter" => runs_open,
        "training.duck.runs.metric" | "training.duck.runs.race_reset" => {
            runs_open && w.get_duck_runs_race_chart_open()
        }
        "training.duck.runs.clear_compare" => runs_open && !w.get_duck_runs_compare_a().is_empty(),
        "training.duck.queue.recipe"
        | "training.duck.queue.gens"
        | "training.duck.queue.budget"
        | "training.duck.queue.analyze"
        | "training.duck.queue.add"
        | "training.duck.queue.pause_after"
        | "training.duck.queue.slots" => {
            runs_open && w.get_duck_queue_available() && w.get_duck_queue_can_edit()
        }
        "training.duck.queue.slice" | "training.duck.queue.mode" => {
            runs_open
                && w.get_duck_queue_available()
                && w.get_duck_queue_can_edit()
                && w.get_duck_queue_active_slots() > 1
        }
        "training.duck.queue.skip" => {
            runs_open
                && w.get_duck_queue_available()
                && w.get_duck_queue_can_edit()
                && w.get_duck_queue_has_active()
        }
        "training.duck.queue.cancel_yield" | "training.duck.queue.switch_now" => {
            runs_open
                && w.get_duck_queue_available()
                && w.get_duck_queue_can_edit()
                && w.get_duck_queue_yielding()
        }
        "training.duck.queue.clear" => {
            runs_open
                && w.get_duck_queue_available()
                && w.get_duck_queue_can_edit()
                && w.get_duck_queue_count() > 0
        }
        "training.duck.queue.prune" => {
            runs_open
                && w.get_duck_queue_available()
                && w.get_duck_queue_can_edit()
                && w.get_duck_queue_history_count() > 0
        }
        id if id.starts_with("training.duck.queue.up.") => {
            runs_open
                && w.get_duck_queue_can_edit()
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_move_up)
        }
        id if id.starts_with("training.duck.queue.down.") => {
            runs_open
                && w.get_duck_queue_can_edit()
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_move_down)
        }
        id if id.starts_with("training.duck.queue.remove.") => {
            runs_open
                && w.get_duck_queue_can_edit()
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_remove)
        }
        id if id.starts_with("training.duck.queue.pause.") => {
            runs_open
                && w.get_duck_queue_can_edit()
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_pause_toggle && !row.is_yielding)
        }
        id if id.starts_with("training.duck.queue.resume.") => {
            runs_open
                && w.get_duck_queue_can_edit()
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_resume)
        }
        id if id.starts_with("training.duck.active_chip.") => id
            .rsplit('.')
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .is_some_and(|idx| idx < w.get_duck_active_chips().row_count()),
        id if id.starts_with("training.duck.runs.open.")
            || id.starts_with("training.duck.queue.open.") =>
        {
            runs_open
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_open)
        }
        id if id.starts_with("training.duck.runs.pin_best.") => {
            runs_open
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_pin_best)
        }
        id if id.starts_with("training.duck.runs.race.") => {
            runs_open
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_race)
        }
        id if id.starts_with("training.duck.runs.compare.") => {
            runs_open
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_queue_items().row_data(idx))
                    .is_some_and(|row| row.can_compare)
        }
        "training.duck.insights.refresh" | "training.duck.insights.scope" => {
            w.get_duck_insights() && !w.get_duck_insights_loading()
        }
        "training.duck.insights.watch_pair" => {
            w.get_duck_insights()
                && w.get_duck_insights_has_distinct()
                && w.get_duck_insights_distinct_watch_enabled()
        }
        id if id.starts_with("training.duck.insights.watch.") => {
            w.get_duck_insights()
                && id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|idx| w.get_duck_insights_archetypes().row_data(idx))
                    .is_some_and(|row| row.watch_enabled)
        }
        "training.duck.brain.current" => {
            !w.get_duck_steering() && !w.get_duck_insights() && !runs_open
        }
        "training.duck.brain.best" => {
            !w.get_duck_steering() && !w.get_duck_insights() && !runs_open && !vs_scripted
        }
        "training.duck.replay.toggle" => scores && has_points,
        "training.duck.brain.compare"
        | "training.duck.brain.vs_scripted"
        | "training.duck.brain.archive" => {
            !w.get_duck_steering()
                && !w.get_duck_insights()
                && !runs_open
                && (w.get_duck_compare() || has_points)
        }
        "training.duck.brain.archive_prev" | "training.duck.brain.archive_next" => {
            !w.get_duck_steering()
                && !w.get_duck_insights()
                && !runs_open
                && w.get_duck_compare_mode() == 3
        }
        "training.duck.brain.cannon" | "training.duck.brain.laser" => {
            !w.get_duck_steering()
                && !w.get_duck_insights()
                && !runs_open
                && w.get_duck_inspect() >= 0
                && w.get_duck_action_labels().row_count() > 4
        }
        "training.duck.brain.step_back"
        | "training.duck.brain.next_event"
        | "training.duck.brain.lesion"
        | "training.duck.brain.save"
        | "training.duck.brain.polar_scale" => {
            !w.get_duck_steering()
                && !w.get_duck_insights()
                && !runs_open
                && w.get_duck_inspect() >= 0
        }
        "training.host.next" | "training.host.previous" => {
            w.get_duck_remote_active() || w.get_duck_remote_available()
        }
        "training.duck.remote_read_only" => {
            w.get_duck_remote_active() && !w.get_duck_remote_server_locked()
        }
        "training.duck.remote_run.next" | "training.duck.remote_run.previous" => {
            w.get_duck_remote_active() && w.get_duck_remote_has_runs()
        }
        "training.duck.workers.next" | "training.duck.workers.previous" => {
            w.get_duck_can_edit_workers()
        }
        "training.duck.generations.next" | "training.duck.generations.previous" => {
            w.get_duck_can_edit_generations()
        }
        id if id.starts_with("training.duck.")
            && (id.ends_with(".next") || id.ends_with(".previous")) =>
        {
            w.get_duck_can_edit()
        }
        _ => true,
    }
}

pub(crate) fn inventory(w: &MainWindow) -> Vec<UiControl> {
    let (first, second) = if w.get_duck_compare() {
        ("Left door", "Right door")
    } else {
        ("Latest replay", "Best replay")
    };
    let active_view = if w.get_duck_split_view() {
        "split"
    } else if w.get_training_preview_mode() == 2 {
        "best"
    } else {
        "current"
    };
    let active_panel = match w.get_duck_inspect() {
        0 => "brain-current",
        1 => "brain-best",
        _ if w.get_duck_insights() => "insights",
        _ if w.get_duck_runs_open() => "runs",
        _ if w.get_duck_steering() => "steer",
        _ => "replay",
    };
    let watched_run = w.get_duck_remote_run_label().to_string();
    let mut controls = vec![
        UiControl::new("training.snapshot", "Training job", false)
            .with_value(w.get_training_snapshot().to_string()),
        UiControl::new("training.status", "Run state", false)
            .with_value(w.get_training_status_code().to_string()),
        UiControl::new("training.view", "Replay view", false).with_value(active_view),
        UiControl::new("training.panel", "Training panel", false).with_value(active_panel),
        UiControl::new("training.watched_run", "Watched run", false).with_value(
            if watched_run.is_empty() {
                "local".to_owned()
            } else {
                watched_run
            },
        ),
        UiControl::new("training.duck.current", first, false).with_value(format!(
            "{} · {}",
            w.get_duck_current_id(),
            w.get_duck_current_details()
        )),
        UiControl::new("training.duck.best", second, false).with_value(format!(
            "{} · {}",
            w.get_duck_best_id(),
            w.get_duck_best_details()
        )),
        UiControl::new("training.duck.pending", "Generation settings", false)
            .with_value(w.get_duck_edit_status().to_string()),
    ];
    for (id, label) in [
        ("training.pause", "Pause"),
        ("training.resume", "Resume"),
        ("training.stop", "Save and stop"),
        (
            "training.duck.stop_button",
            if w.get_duck_stop_armed() {
                "Confirm stop"
            } else {
                "Save & stop"
            },
        ),
        ("training.new", "New run"),
        ("training.back", "Back"),
        ("training.host.next", "Next training host"),
        ("training.host.previous", "Previous training host"),
        ("training.duck.remote_read_only", "Toggle remote view-only"),
        ("training.duck.remote_run.next", "Next watched run"),
        ("training.duck.remote_run.previous", "Previous watched run"),
        ("training.preview.current", first),
        ("training.preview.best", second),
        ("training.preview.split", "Split Latest and Best"),
        ("training.duck.best_source", "Best pane training source"),
        ("training.duck.chart_view", "Chart view"),
        ("training.duck.term", "Chart term or group"),
        ("training.duck.term.0", "Plot score term 1"),
        ("training.duck.term.1", "Plot score term 2"),
        ("training.duck.term.2", "Plot score term 3"),
        ("training.duck.term.3", "Plot score term 4"),
        ("training.duck.term.4", "Plot score term 5"),
        ("training.duck.term.5", "Plot score term 6"),
        ("training.duck.chart_scope", "Chart scope"),
        ("training.duck.lens", "Best replay lens"),
        ("training.duck.random_next", "Next random course"),
        ("training.duck.steer", "Generation settings"),
        ("training.duck.insights", "Population and brain insights"),
        ("training.duck.insights.refresh", "Refresh insights"),
        ("training.duck.insights.scope", "Insights scope"),
        ("training.duck.runs", "Training Manager"),
        ("training.duck.runs.race_chart", "Toggle Overlay Race chart"),
        ("training.duck.queue.recipe", "Queue job recipe"),
        ("training.duck.queue.gens", "Queue job generations"),
        ("training.duck.queue.budget", "Queue job time cap"),
        ("training.duck.queue.analyze", "Toggle queue auto-analyze"),
        ("training.duck.queue.add", "Enqueue training job"),
        ("training.duck.queue.slots", "Queue active slots"),
        ("training.duck.queue.mode", "Queue weighting mode"),
        ("training.duck.queue.slice", "Queue slice duration"),
        (
            "training.duck.queue.pause_after",
            if !w.get_duck_queue_has_active() && w.get_duck_queue_count() > 0 {
                "Start queue"
            } else if w.get_duck_queue_pause_after() {
                "Auto-next: Hold"
            } else {
                "Auto-next: ON"
            },
        ),
        (
            "training.duck.queue.cancel_yield",
            "Cancel pending queue switch",
        ),
        (
            "training.duck.queue.switch_now",
            "Abort current generation and switch now",
        ),
        ("training.duck.queue.clear", "Clear pending queue jobs"),
        ("training.duck.queue.prune", "Prune finished queue history"),
        ("training.duck.runs.metric", "Overlay race metric"),
        ("training.duck.runs.filter", "Filter runs list"),
        (
            "training.duck.runs.race_reset",
            "Clear or fill overlay race",
        ),
        ("training.duck.runs.clear_compare", "Clear compare A"),
        (
            "training.duck.brain.compare",
            "Compare entrances or end compare",
        ),
        ("training.duck.brain.vs_scripted", "Compare vs scripted"),
        ("training.duck.brain.archive", "Compare archive champion"),
        (
            "training.duck.brain.archive_prev",
            "Previous archive champion",
        ),
        ("training.duck.brain.archive_next", "Next archive champion"),
        ("training.preview.speed", "Replay speed"),
        (
            "training.preview.follow",
            if w.get_training_preview_follow() {
                "Pin replay"
            } else {
                "Follow new"
            },
        ),
        (
            "training.preview.goals",
            if w.get_training_preview_goals() {
                "Goals on"
            } else {
                "Goals off"
            },
        ),
        (
            "training.duck.brain.current",
            if w.get_duck_compare() {
                "Inspect left-door replay"
            } else {
                "Inspect latest brain"
            },
        ),
        (
            "training.duck.brain.best",
            if w.get_duck_compare() {
                "Inspect right-door replay"
            } else {
                "Inspect best brain"
            },
        ),
    ] {
        controls.push(UiControl::new(id, label, enabled(w, id)));
    }
    controls.push(UiControl::new(
        "training.duck.replay.toggle",
        if w.get_duck_replay_paused() {
            "Play replay"
        } else {
            "Pause replay"
        },
        enabled(w, "training.duck.replay.toggle"),
    ));
    if !w.get_duck_steering() && !w.get_duck_insights() && w.get_duck_inspect() >= 0 {
        for (id, label) in BRAIN_ACTIONS {
            if !controls.iter().any(|c| c.id == id) {
                controls.push(UiControl::new(id, label, enabled(w, id)));
            }
        }
        if w.get_duck_action_labels().row_count() > 4 {
            for (id, label) in [
                ("training.duck.brain.cannon", "Inspect cannon output"),
                ("training.duck.brain.laser", "Inspect laser output"),
            ] {
                controls.push(UiControl::new(id, label, enabled(w, id)));
            }
        }
        controls.push(
            UiControl::new("training.duck.brain.status", "Brain inspection", false)
                .with_value(w.get_duck_inspect_status().to_string()),
        );
    }
    if w.get_duck_insights() {
        for (idx, id) in [
            "training.duck.insights.watch.0",
            "training.duck.insights.watch.1",
            "training.duck.insights.watch.2",
            "training.duck.insights.watch.3",
        ]
        .into_iter()
        .enumerate()
        {
            if idx < w.get_duck_insights_archetypes().row_count() {
                controls.push(UiControl::new(
                    id,
                    format!("Watch archetype {}", idx + 1),
                    enabled(w, id),
                ));
            }
        }
        if w.get_duck_insights_has_distinct() {
            controls.push(UiControl::new(
                "training.duck.insights.watch_pair",
                "Watch distinct pair",
                enabled(w, "training.duck.insights.watch_pair"),
            ));
        }
    }
    for idx in 0..w.get_duck_active_chips().row_count().min(4) {
        let id = format!("training.duck.active_chip.{idx}");
        let is_enabled = enabled(w, &id);
        controls.push(UiControl::new(
            id,
            format!("Active training chip {}", idx + 1),
            is_enabled,
        ));
    }
    if w.get_duck_runs_open() {
        let count = w.get_duck_queue_items().row_count();
        for idx in 0..count {
            for (prefix, label) in [
                ("training.duck.runs.open.", "Watch run"),
                ("training.duck.runs.pin_best.", "Pin run to Best pane"),
                ("training.duck.runs.race.", "Toggle run in overlay race"),
                ("training.duck.runs.compare.", "Compare run champion"),
                ("training.duck.queue.resume.", "Resume or extend run"),
                ("training.duck.queue.pause.", "Pause or resume queue item"),
                ("training.duck.queue.up.", "Move queue item up"),
                ("training.duck.queue.down.", "Move queue item down"),
                ("training.duck.queue.remove.", "Remove or end queue item"),
            ] {
                let id = format!("{prefix}{idx}");
                let is_enabled = enabled(w, &id);
                controls.push(UiControl::new(
                    id,
                    format!("{label} {}", idx + 1),
                    is_enabled,
                ));
            }
        }
    }
    if w.get_duck_steering() {
        for field in FIELDS {
            let field_enabled = if field == "workers" {
                w.get_duck_can_edit_workers()
            } else if field == "generations" {
                w.get_duck_can_edit_generations()
            } else {
                w.get_duck_can_edit()
            };
            for direction in ["next", "previous"] {
                controls.push(UiControl::new(
                    format!("training.duck.{field}.{direction}"),
                    field,
                    field_enabled,
                ));
            }
        }
    }
    controls
}

pub(crate) fn selected_id(w: &MainWindow) -> Cow<'static, str> {
    focus_id(w, w.get_training_focus())
}

fn focus_id(w: &MainWindow, focus: i32) -> Cow<'static, str> {
    if focus >= MANAGER_ROW_FOCUS_BASE {
        let offset = focus - MANAGER_ROW_FOCUS_BASE;
        let row = offset / MANAGER_ROW_FOCUS_STRIDE;
        let col = offset % MANAGER_ROW_FOCUS_STRIDE;
        let prefix = match col {
            0 => "training.duck.runs.open.",
            1 => "training.duck.runs.pin_best.",
            2 => "training.duck.runs.race.",
            3 => "training.duck.runs.compare.",
            4 => "training.duck.queue.resume.",
            5 => "training.duck.queue.pause.",
            6 => "training.duck.queue.up.",
            7 => "training.duck.queue.down.",
            8 => "training.duck.queue.remove.",
            _ => "",
        };
        if !prefix.is_empty() {
            return Cow::Owned(format!("{prefix}{row}"));
        }
    }
    Cow::Borrowed(focus_id_static(w, focus))
}

fn focus_id_static(w: &MainWindow, focus: i32) -> &'static str {
    match focus {
        26 | 33 => return "training.duck.insights",
        27 => return "training.duck.brain.compare",
        28 => {
            return if w.get_duck_compare_mode() == 3 {
                "training.duck.brain.archive_next"
            } else {
                "training.duck.brain.vs_scripted"
            };
        }
        29 => return "training.duck.lens",
        30 => return "training.duck.chart_scope",
        31 => return "training.duck.insights.scope",
        32 => return "training.duck.insights.refresh",
        34 => return "training.duck.insights.watch.0",
        35 => return "training.duck.insights.watch.1",
        36 => return "training.duck.insights.watch.2",
        37 => return "training.duck.insights.watch.3",
        38 => return "training.duck.insights.watch_pair",
        39 => return "training.duck.chart_view",
        40 => return "training.host.next",
        41 => return "training.duck.remote_read_only",
        42 => return "training.duck.runs",
        43 | 46 => return "training.duck.runs",
        44 => return "training.duck.runs.metric",
        45 => return "training.duck.runs.race_reset",
        47 => return "training.duck.runs.clear_compare",
        48 => return "training.duck.queue.resume.0",
        49 => return "training.duck.queue.resume.1",
        50 => return "training.duck.queue.resume.2",
        51 => return "training.duck.queue.resume.3",
        52 => return "training.duck.queue.resume.4",
        53 => return "training.duck.queue.resume.5",
        54 => return "training.duck.runs.race.0",
        55 => return "training.duck.runs.race.1",
        56 => return "training.duck.runs.race.2",
        57 => return "training.duck.runs.race.3",
        58 => return "training.duck.runs.race.4",
        59 => return "training.duck.runs.race.5",
        60 => return "training.duck.runs.compare.0",
        61 => return "training.duck.runs.compare.1",
        62 => return "training.duck.runs.compare.2",
        63 => return "training.duck.runs.compare.3",
        64 => return "training.duck.runs.compare.4",
        65 => return "training.duck.runs.compare.5",
        66 => return "training.duck.brain.lesion",
        67 => return "training.duck.brain.save",
        68 => return "training.duck.generations.next",
        69 => return "training.duck.random_next",
        70 => return "training.duck.replay.toggle",
        71 => return "training.duck.runs.race_chart",
        72 => return "training.duck.queue.pause_after",
        73 => return "training.duck.queue.clear",
        74 => return "training.duck.queue.recipe",
        75 => return "training.duck.queue.gens",
        76 => return "training.duck.queue.budget",
        77 => return "training.duck.queue.analyze",
        78 => return "training.duck.queue.add",
        79 => return "training.duck.queue.up.0",
        80 => return "training.duck.queue.up.1",
        81 => return "training.duck.queue.up.2",
        82 => return "training.duck.queue.up.3",
        83 => return "training.duck.queue.up.4",
        84 => return "training.duck.queue.up.5",
        85 => return "training.duck.queue.down.0",
        86 => return "training.duck.queue.down.1",
        87 => return "training.duck.queue.down.2",
        88 => return "training.duck.queue.down.3",
        89 => return "training.duck.queue.down.4",
        90 => return "training.duck.queue.down.5",
        91 => return "training.duck.queue.remove.0",
        92 => return "training.duck.queue.remove.1",
        93 => return "training.duck.queue.remove.2",
        94 => return "training.duck.queue.remove.3",
        95 => return "training.duck.queue.remove.4",
        96 => return "training.duck.queue.remove.5",
        97 => return "training.duck.queue.cancel_yield",
        98 => return "training.duck.queue.switch_now",
        99 => return "training.duck.runs.open.0",
        100 => return "training.duck.runs.open.1",
        101 => return "training.duck.runs.open.2",
        102 => return "training.duck.runs.open.3",
        103 => return "training.duck.runs.open.4",
        104 => return "training.duck.runs.open.5",
        105 => return "training.new",
        106 => return "training.duck.queue.slots",
        107 => return "training.duck.queue.slice",
        108 => return "training.duck.queue.pause.0",
        109 => return "training.duck.queue.pause.1",
        110 => return "training.duck.queue.pause.2",
        111 => return "training.duck.queue.pause.3",
        112 => return "training.duck.queue.pause.4",
        113 => return "training.duck.queue.pause.5",
        114 => return "training.preview.split",
        115 => return "training.duck.best_source",
        116 => return "training.duck.runs.filter",
        117 => return "training.duck.active_chip.0",
        118 => return "training.duck.active_chip.1",
        119 => return "training.duck.active_chip.2",
        120 => return "training.duck.active_chip.3",
        121 => return "training.duck.runs.pin_best.0",
        122 => return "training.duck.runs.pin_best.1",
        123 => return "training.duck.runs.pin_best.2",
        124 => return "training.duck.runs.pin_best.3",
        125 => return "training.duck.runs.pin_best.4",
        126 => return "training.duck.runs.pin_best.5",
        127 => return "training.duck.brain.cannon",
        128 => return "training.duck.brain.laser",
        129 => return "training.duck.queue.mode",
        130 => return "training.duck.queue.prune",
        131 => return "training.duck.brain.polar_scale",
        132 => return "training.preview.goals",
        _ => {}
    }
    let focus = focus as usize;
    if !w.get_duck_steering()
        && !w.get_duck_insights()
        && w.get_duck_inspect() >= 0
        && focus >= ACTIONS.len()
    {
        return BRAIN_ACTIONS
            .get(focus - ACTIONS.len())
            .map_or("training.duck.brain.close", |action| action.0);
    }
    if w.get_duck_steering()
        && let Some(row) = settings_row_for_focus(focus as i32)
    {
        return [
            "training.duck.population.next",
            "training.duck.perturbations.next",
            "training.duck.sigma.next",
            "training.duck.tournament.next",
            "training.duck.mix.next",
            "training.duck.workers.next",
            "training.duck.generations.next",
        ][row];
    }
    if focus == 0 && w.get_training_can_resume() {
        "training.resume"
    } else if focus == 1 && w.get_duck_result() {
        "training.duck.replay.toggle"
    } else {
        ACTIONS.get(focus).copied().unwrap_or("training.back")
    }
}

pub(crate) fn handle_action(w: &MainWindow, action: UiAction) {
    let focus = w.get_training_focus();
    let steer = w.get_duck_steering();
    match action {
        UiAction::Left | UiAction::Right if steer && settings_row_for_focus(focus).is_some() => {
            let row = settings_row_for_focus(focus).unwrap();
            let direction = if action == UiAction::Left {
                "previous"
            } else {
                "next"
            };
            w.invoke_training_command(format!("training.duck.{}.{direction}", FIELDS[row]).into());
        }
        UiAction::Left | UiAction::Right | UiAction::Up | UiAction::Down => {
            let delta = if matches!(action, UiAction::Left | UiAction::Up) {
                -1
            } else {
                1
            };
            let selected_best = w.get_training_preview_mode() == 2;
            let mut replay_rail: Vec<i32> = if w.get_duck_result() {
                vec![4, 5, 8, 132, 1, 9, 7, 26, 0, 2, 3]
            } else {
                vec![4, 5, 8, 132, 9, 7, 26, 0, 1, 2, 3]
            };
            if w.get_duck_compare() {
                // Dedicated End compare button sits directly under the two Compare pane buttons.
                replay_rail.insert(2, 27);
            } else if w.get_duck_wide() {
                replay_rail.insert(2, 114);
            }
            if (w.get_duck_runs_count() > 1
                || w.get_duck_queue_available()
                || w.get_duck_queue_count() > 0)
                && let Some(pos) = replay_rail.iter().position(|&id| id == 26)
            {
                replay_rail.insert(pos + 1, 43);
            }
            if let Some(back_pos) = replay_rail.iter().position(|&id| id == 3) {
                let mut sys_idx = back_pos;
                if w.get_duck_remote_active() || w.get_duck_remote_available() {
                    replay_rail.insert(sys_idx, 40);
                    sys_idx += 1;
                }
                if w.get_duck_remote_active() && !w.get_duck_remote_server_locked() {
                    replay_rail.insert(sys_idx, 41);
                }
            }
            let runs_content = {
                let mut content = vec![116, 71, 47, 46];
                if w.get_duck_runs_race_chart_open() {
                    content.extend_from_slice(&[44, 45]);
                }
                if w.get_duck_queue_available() {
                    content
                        .extend_from_slice(&[106, 129, 107, 72, 73, 130, 74, 75, 76, 77, 78, 105]);
                }
                let q_rows = w.get_duck_queue_items();
                let count = q_rows.row_count();
                for i in 0..count {
                    let row = q_rows.row_data(i);
                    let base = MANAGER_ROW_FOCUS_BASE + (i as i32) * MANAGER_ROW_FOCUS_STRIDE;
                    content.push(base);
                    content.push(base + 1);
                    content.push(base + 2);
                    content.push(base + 3);
                    content.push(base + 4);
                    if row.as_ref().is_some_and(|r| r.is_yielding) {
                        content.push(98);
                        content.push(97);
                    } else {
                        content.push(base + 5);
                    }
                    content.push(base + 6);
                    content.push(base + 7);
                    content.push(base + 8);
                }
                content
            };
            let mut settings_rows: Vec<i32> = Vec::new();
            if w.get_duck_can_edit() {
                settings_rows.extend_from_slice(&SETTINGS_FOCUS_IDS[..5]);
            }
            if w.get_duck_can_edit_workers() {
                settings_rows.push(SETTINGS_FOCUS_IDS[5]);
            }
            if w.get_duck_can_edit_generations() {
                settings_rows.push(SETTINGS_FOCUS_IDS[6]);
            }
            let mut score_content = Vec::new();
            if w.get_duck_compare() {
                let paired = w.get_duck_wide();
                if paired || !selected_best {
                    if w.get_duck_compare_mode() == 3 {
                        score_content.push(28);
                    }
                    score_content.push(10);
                }
                if paired || selected_best {
                    score_content.push(70);
                    score_content.push(11);
                }
            } else if w.get_duck_split_view() && w.get_duck_wide() {
                score_content.push(28);
                if !w.get_duck_best_source_label().is_empty() {
                    score_content.push(115);
                }
                score_content.push(29);
                if w.get_duck_best_can_next() {
                    score_content.push(69);
                }
                score_content.push(70);
                score_content.push(10);
                score_content.push(11);
            } else if selected_best {
                if w.get_duck_best_source_label().is_empty() {
                    score_content.push(28);
                } else {
                    score_content.push(115);
                }
                score_content.push(29);
                if w.get_duck_best_can_next() {
                    score_content.push(69);
                }
                score_content.push(70);
                score_content.push(11);
            } else {
                score_content.push(28);
                score_content.push(70);
                score_content.push(10);
            }
            score_content.push(39);
            if !w.get_duck_chart_sub_label().is_empty() {
                score_content.push(6);
            }
            score_content.push(30);
            for idx in 0..w.get_duck_active_chips().row_count().min(4) {
                score_content.push(117 + idx as i32);
            }
            if w.get_duck_remote_active() && w.get_duck_show_run_picker() {
                score_content.push(42);
            }

            let (rail, content): (&[i32], &[i32]) = if steer {
                (&replay_rail, &settings_rows)
            } else if w.get_duck_insights() {
                (&replay_rail, &[31, 32, 33, 34, 35, 36, 37, 38])
            } else if w.get_duck_runs_open() {
                (&replay_rail, &runs_content)
            } else if w.get_duck_inspect() >= 0 {
                if w.get_duck_action_labels().row_count() > 4 {
                    (
                        &[10, 11, 12, 13, 14, 15, 127, 128, 16, 17, 18, 19],
                        &[131, 20, 21, 66, 22, 23, 24, 25, 67],
                    )
                } else {
                    (
                        &[10, 11, 12, 13, 14, 15, 16, 17, 18, 19],
                        &[131, 20, 21, 66, 22, 23, 24, 25, 67],
                    )
                }
            } else {
                (&replay_rail, &score_content)
            };

            let enabled_rail: Vec<i32> = rail
                .iter()
                .copied()
                .filter(|&index| enabled(w, &focus_id(w, index)))
                .collect();
            let enabled_content: Vec<i32> = content
                .iter()
                .copied()
                .filter(|&index| enabled(w, &focus_id(w, index)))
                .collect();
            let available: Vec<i32> = enabled_rail
                .iter()
                .chain(&enabled_content)
                .copied()
                .collect();
            if available.is_empty() {
                return;
            }

            let next = if action == UiAction::Right
                && enabled_rail.contains(&focus)
                && !enabled_content.is_empty()
            {
                enabled_content[0]
            } else if action == UiAction::Left
                && enabled_content.first().copied() == Some(focus)
                && !enabled_rail.is_empty()
            {
                let anchor = if w.get_duck_insights() {
                    26
                } else if w.get_duck_runs_open() {
                    43
                } else if w.get_duck_inspect() >= 0 {
                    match w.get_duck_action() {
                        4 => 127,
                        5 => 128,
                        a => 12 + a.clamp(0, 3),
                    }
                } else if focus == 6 || focus == 30 || focus == 39 {
                    8
                } else if selected_best {
                    5
                } else {
                    4
                };
                if enabled_rail.contains(&anchor) {
                    anchor
                } else {
                    enabled_rail[0]
                }
            } else {
                let index = available.iter().position(|&index| index == focus);
                let next = index.map_or(0, |i| {
                    crate::ui_navigation::moved_selection(i as i32, available.len() as i32, delta)
                        as usize
                });
                available[next]
            };
            w.set_training_focus(next);
            sync_focus_tip(w);
        }
        UiAction::Confirm => w.invoke_training_command(selected_id(w).as_ref().into()),
        UiAction::Back | UiAction::Controls if steer => {
            w.invoke_training_command("training.duck.steer".into())
        }
        UiAction::Back | UiAction::Controls if w.get_duck_insights() => {
            w.invoke_training_command("training.duck.insights".into())
        }
        UiAction::Back | UiAction::Controls if w.get_duck_runs_open() => {
            w.invoke_training_command("training.duck.runs".into())
        }
        UiAction::Back | UiAction::Controls if w.get_duck_inspect() >= 0 => {
            w.invoke_training_command("training.duck.brain.close".into())
        }
        UiAction::Back | UiAction::Controls => w.invoke_training_command("training.back".into()),
        UiAction::Start => {}
    }
}

pub(crate) fn sync_focus_tip(w: &MainWindow) {
    w.set_duck_focus_tip(focus_tip(w, &selected_id(w)).into());
}

fn focus_tip(w: &MainWindow, id: &str) -> &'static str {
    match id {
        "training.preview.current" => {
            if w.get_duck_compare() {
                "Focus the left-door comparison replay"
            } else {
                "Show single-pane replay of the latest generation"
            }
        }
        "training.preview.best" => {
            if w.get_duck_compare() {
                "Focus the right-door comparison replay"
            } else {
                "Show single-pane replay of the champion"
            }
        }
        "training.preview.split" => "Watch Latest on the left and Best on the right side by side",
        "training.preview.speed" => "Cycle replay playback speed (1x, 2x, 4x)",
        "training.preview.follow" => {
            "Pin the current replay or automatically jump to each new generation"
        }
        "training.preview.goals" => {
            "Show or hide viewer-side goal markers on the training replay viewport"
        }
        "training.duck.steer" => "Adjust population, mutation, workers, or target generations",
        "training.duck.insights" => "Open population diversity, archetypes, and brain diagnostics",
        "training.duck.runs" => {
            "Open Training Manager (queue, active rotation, history, and race chart)"
        }
        "training.pause" => "Pause the active training run after the current batch",
        "training.resume" => "Resume the paused training run",
        "training.stop" | "training.duck.stop_button" => {
            "Save and stop the active run (press twice to confirm)"
        }
        "training.new" => {
            if w.get_duck_queue_can_edit() && w.get_duck_queue_has_active() {
                "Configure a custom training run and append it to the queue"
            } else {
                "Configure and start a new training run"
            }
        }
        "training.back" => "Return to the launcher menu",
        "training.host.next" | "training.host.previous" => {
            "Switch between Local and remote training hosts on the LAN"
        }
        "training.duck.remote_read_only" => "Toggle remote Control vs read-only View mode",
        "training.duck.best_source" => {
            "Cycle which training feeds the Best pane (This run, All active, or pinned)"
        }
        "training.duck.lens" => "Cycle the Best replay course mode (Best, Challenge, Random, Swim)",
        "training.duck.random_next" => {
            "Load the next course or rotate to the next active training's champion"
        }
        "training.duck.replay.toggle" => "Play or pause the active replay",
        "training.duck.brain.current" | "training.duck.brain.best" => {
            "Open the live neural network inspector for this replay"
        }
        "training.duck.brain.polar_scale" => {
            "Toggle Polar senses radial scale between Log (equal per-band CNN view) and Lin (true world distance)"
        }
        "training.duck.brain.compare" => {
            "Compare champion from both doors or end active comparison"
        }
        "training.duck.brain.vs_scripted" => {
            "Race the champion side by side against the scripted bot"
        }
        "training.duck.chart_view" => {
            "Cycle Progress, Doors, Behavior, Mutation and Terms. Review shows the champion’s progress on earlier tiers."
        }
        "training.duck.term" => "Cycle the highlighted metric group on the training chart",
        "training.duck.chart_scope" => "Show the full run, current tier or last 100 generations",
        "training.duck.runs.filter" => {
            "Filter trainings by status or organism (All, Active, Duck, Crow, Tank)"
        }
        "training.duck.runs.race_chart" => {
            "Expand or collapse the 4-run learning-curve comparison chart"
        }
        "training.duck.runs.metric" => "Cycle the plotted Overlay Race metric",
        "training.duck.runs.race_reset" => "Clear or auto-fill the top 4 runs in the Overlay Race",
        "training.duck.runs.clear_compare" => "Cancel the pending Champion A vs B comparison",
        "training.duck.queue.slots" => "Set how many top queue slots time-slice together",
        "training.duck.queue.mode" => {
            "Toggle Equal vs Priority time-slice weighting (100%, 75/25, or 50/25/rest)"
        }
        "training.duck.queue.slice" => "Cycle average wall-clock slice duration per active turn",
        "training.duck.queue.pause_after" => "Start the queue or toggle Auto-next vs Hold",
        "training.duck.queue.clear" => {
            "Remove all pending queued jobs without stopping the live run"
        }
        "training.duck.queue.recipe" => "Choose which organism recipe to enqueue",
        "training.duck.queue.gens" => "Set target generations for new jobs and extended Done runs",
        "training.duck.queue.budget" => "Set optional wall-clock time cap for new jobs",
        "training.duck.queue.analyze" => "Toggle automatic post-run analysis report on completion",
        "training.duck.queue.add" => "Append a new training job to the queue",
        "training.duck.queue.cancel_yield" => "Cancel the pending switch and keep this job running",
        "training.duck.queue.switch_now" => "Abort the current generation and switch immediately",
        id if id.starts_with("training.duck.active_chip.") => {
            "Switch main view to this active training (or open Manager if unstarted)"
        }
        id if id.starts_with("training.duck.runs.open.") => {
            "Watch this run on the main screen with its replay and charts"
        }
        id if id.starts_with("training.duck.runs.pin_best.") => {
            "Pin this run's champion to the Right (Best) replay pane"
        }
        id if id.starts_with("training.duck.runs.race.") => {
            "Add or remove this run from the Overlay Race chart"
        }
        id if id.starts_with("training.duck.runs.compare.") => {
            "Pick Champion A or B to race side by side on the same course"
        }
        id if id.starts_with("training.duck.queue.resume.") => {
            "Re-queue this run from its saved checkpoint (resumes unfinished runs or extends completed runs by the top-bar gens)"
        }
        id if id.starts_with("training.duck.queue.pause.") => {
            "Pause or resume this job in its rotation slot"
        }
        id if id.starts_with("training.duck.queue.up.") => "Move this job one slot earlier",
        id if id.starts_with("training.duck.queue.down.") => "Move this job one slot later",
        id if id.starts_with("training.duck.queue.remove.") => {
            "Remove this job from the queue (click twice to end a live job)"
        }
        _ => "",
    }
}
