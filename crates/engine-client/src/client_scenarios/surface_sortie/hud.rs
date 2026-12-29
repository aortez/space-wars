//! Compact logical-pixel overlay shared by raster and vector presentation.

use engine_common::{
    Camera2, Fill, RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive,
    RenderText, TextAnchor,
};
use scenario_spacewars::{
    bases::stores::Store,
    surface_sortie::{
        CrewLaunchStage, LaunchStage, RendezvousStage, SurfaceSortieState,
        hud::{HudPrompt, PlayerHud},
    },
};

use crate::render::{Viewport, player_hud_layout};

const LIGHT: RenderColor = RenderColor::rgb(0.86, 0.93, 0.97);
const CYAN: RenderColor = RenderColor::rgb(0.25, 0.93, 0.8);
const AMBER: RenderColor = RenderColor::rgb(1.0, 0.82, 0.25);
const SHADOW: RenderColor = RenderColor::rgb(0.02, 0.025, 0.045);
const CONTROLLER_OFFSET: f32 = 18.;
const ROW_HEIGHT: f32 = 17.;

#[derive(Clone, Copy)]
pub(super) enum AutoLaunchOverlay {
    Small(LaunchStage),
    Crew(CrewLaunchStage),
    Rendezvous(RendezvousStage),
}

pub(super) fn frame_for_seats(
    state: &SurfaceSortieState,
    viewport: Viewport,
    seats: &[usize],
    tour: Option<&super::return_trip::HatchTour>,
    auto_launch: Option<AutoLaunchOverlay>,
) -> RenderFrame {
    let players: Vec<_> = seats
        .iter()
        .copied()
        .filter(|&seat| seat < state.player_count())
        .map(|seat| {
            let mut hud = state.player_hud_for_viewer(seat);
            if seat == 0 {
                if let Some(tour) = tour {
                    tour.describe(&mut hud);
                } else if let Some(overlay) = auto_launch {
                    match overlay {
                        AutoLaunchOverlay::Small(stage) => {
                            describe_auto_launch(state, stage, &mut hud);
                        }
                        AutoLaunchOverlay::Crew(stage) => {
                            describe_auto_crew_launch(state, stage, &mut hud);
                        }
                        AutoLaunchOverlay::Rendezvous(stage) => {
                            describe_auto_rendezvous(state, stage, &mut hud);
                        }
                    }
                }
            }
            hud
        })
        .collect();
    compose(&players, state.hud_title().as_deref(), viewport)
}

fn describe_auto_launch(state: &SurfaceSortieState, stage: LaunchStage, hud: &mut PlayerHud) {
    let pad = state.launch(0);
    hud.mode = "AUTO LAUNCH";
    hud.note = match stage {
        LaunchStage::Launched => "Autonomous flight · R restarts".into(),
        LaunchStage::Stopped => "Autopilot halted · Take over or R restarts".into(),
        _ => format!("{} · Any key takes over", auto_launch_label(stage)),
    };
    if pad.is_some_and(|p| p.airborne) {
        return;
    }
    if stage == LaunchStage::Stopped {
        hud.prompt = Some(HudPrompt {
            title: "Autopilot halted".into(),
            detail: "Pad blocked or broken · Manual control or R restarts".into(),
            progress: None,
            warning: true,
        });
        return;
    }
    if let Some(prompt) = hud.prompt.as_mut()
        && pad.is_some_and(|p| p.hand.is_some())
    {
        prompt.detail = "Autonomous work · Any control takes over".into();
        return;
    }
    hud.prompt = Some(HudPrompt {
        title: format!("Auto · {}", auto_launch_label(stage)),
        detail: "Any control takes manual command · R restarts".into(),
        progress: None,
        warning: false,
    });
}

fn describe_auto_crew_launch(
    state: &SurfaceSortieState,
    stage: CrewLaunchStage,
    hud: &mut PlayerHud,
) {
    let pad = state.heavy_launch(0);
    hud.mode = "AUTO LAUNCH";
    hud.note = match stage {
        CrewLaunchStage::Launched => "Autonomous crewed flight · R restarts".into(),
        CrewLaunchStage::Stopped => "Autopilot halted · Take over or R restarts".into(),
        _ => format!("{} · Any key takes over", auto_crew_launch_label(stage)),
    };
    if pad.is_some_and(|p| p.airborne) {
        return;
    }
    if stage == CrewLaunchStage::Stopped {
        hud.prompt = Some(HudPrompt {
            title: "Autopilot halted".into(),
            detail: "Pad blocked or broken · Manual control or R restarts".into(),
            progress: None,
            warning: true,
        });
        return;
    }
    if let Some(prompt) = hud.prompt.as_mut()
        && pad.is_some_and(|p| p.hand.is_some())
    {
        prompt.detail = "Autonomous work · Any control takes over".into();
        return;
    }
    hud.prompt = Some(HudPrompt {
        title: format!("Auto · {}", auto_crew_launch_label(stage)),
        detail: "Any control takes manual command · R restarts".into(),
        progress: None,
        warning: false,
    });
}

fn describe_auto_rendezvous(
    state: &SurfaceSortieState,
    stage: RendezvousStage,
    hud: &mut PlayerHud,
) {
    let pad = state.heavy_launch(0);
    hud.mode = "AUTO RENDEZVOUS";
    hud.note = match stage {
        RendezvousStage::Complete => "Starship boarded · Any key takes helm · R restarts".into(),
        RendezvousStage::Stopped => "Autopilot halted · Take over or R restarts".into(),
        _ => format!("{} · Any key takes over", auto_rendezvous_label(stage)),
    };
    if pad.is_some_and(|p| p.airborne || p.boarded) {
        return;
    }
    if stage == RendezvousStage::Stopped {
        hud.prompt = Some(HudPrompt {
            title: "Autopilot halted".into(),
            detail: "Pad blocked or broken · Manual control or R restarts".into(),
            progress: None,
            warning: true,
        });
        return;
    }
    if let Some(prompt) = hud.prompt.as_mut()
        && pad.is_some_and(|p| p.hand.is_some())
    {
        prompt.detail = "Autonomous work · Any control takes over".into();
        return;
    }
    let detail = if stage == RendezvousStage::WaitWindow
        && let Some(pad) = pad
    {
        format!(
            "Ship {:.0} m · Waiting for overhead launch window · Any key takes over",
            pad.target_distance
        )
    } else {
        "Any control takes manual command · R restarts".into()
    };
    hud.prompt = Some(HudPrompt {
        title: format!("Auto · {}", auto_rendezvous_label(stage)),
        detail,
        progress: None,
        warning: false,
    });
}

fn auto_rendezvous_label(stage: RendezvousStage) -> &'static str {
    match stage {
        RendezvousStage::Assemble(crew) => auto_crew_launch_label(crew),
        RendezvousStage::WaitWindow => "Waiting for launch window",
        RendezvousStage::GravityTurn => "Firing orbital gravity turn",
        RendezvousStage::Coast => "Coasting to starship orbit",
        RendezvousStage::Separate => "Separating spent booster",
        RendezvousStage::EvaApproach => "Microgravity EVA to airlock",
        RendezvousStage::BoardShip => "Boarding orbiting starship",
        RendezvousStage::AboardFlight => "Flying starship away",
        RendezvousStage::Complete => "Orbital rendezvous complete",
        RendezvousStage::Stopped => "Halted",
    }
}

fn auto_crew_launch_label(stage: CrewLaunchStage) -> &'static str {
    match stage {
        CrewLaunchStage::ApproachSled => "Approaching crawler sled",
        CrewLaunchStage::GripSled => "Gripping sled handle",
        CrewLaunchStage::RollSled => "Rolling booster over pit",
        CrewLaunchStage::LockSled => "Locking crawler sled",
        CrewLaunchStage::ClimbGantry => "Climbing gantry deck",
        CrewLaunchStage::GripTank => "Gripping dry heavy tank",
        CrewLaunchStage::SeatTank => "Seating tank on booster",
        CrewLaunchStage::ClampTank => "Clamping tank to booster",
        CrewLaunchStage::FetchBlock => "Fetching 75 kg block",
        CrewLaunchStage::CarryBlock => "Hauling block to tank",
        CrewLaunchStage::PressBlock => "Pressing 75 kg propellant",
        CrewLaunchStage::BoardTank => "Boarding crew deck",
        CrewLaunchStage::LatchHarness => "Latching crew harness",
        CrewLaunchStage::Ignite => "Firing crewed escape burn",
        CrewLaunchStage::Launched => "Burn complete",
        CrewLaunchStage::Stopped => "Halted",
    }
}

fn auto_launch_label(stage: LaunchStage) -> &'static str {
    match stage {
        LaunchStage::PegStop => "Pegging stop",
        LaunchStage::CrossToTable => "Crossing exhaust vent",
        LaunchStage::PegTable => "Pegging loading table",
        LaunchStage::FetchFuel => "Fetching workshop board",
        LaunchStage::CarryFuel => "Carrying board to press",
        LaunchStage::PressFuel => "Pressing propellant",
        LaunchStage::GripPayload => "Gripping fueled tank",
        LaunchStage::SeatPayload => "Seating tank on nose",
        LaunchStage::ClampPayload => "Clamping tank to motor",
        LaunchStage::UnpinProof => "Pulling proof pin",
        LaunchStage::Retreat => "Retreating to safe bank",
        LaunchStage::Ignite => "Firing escape burn",
        LaunchStage::Launched => "Burn complete",
        LaunchStage::Stopped => "Halted",
    }
}

fn compose(players: &[PlayerHud], clock: Option<&str>, viewport: Viewport) -> RenderFrame {
    let mut frame = RenderFrame::new(Camera2::new(
        RenderPoint::new(viewport.width * 0.5, -viewport.height * 0.5),
        viewport.height,
    ));
    let panes = Viewport::new(viewport.width, viewport.height).split_horizontally(players.len());
    if players.len() == 2 {
        rect(
            &mut frame,
            Viewport::with_origin(
                viewport.width * 0.5 - 0.5,
                38.0,
                1.0,
                viewport.height - 38.0,
            ),
            RenderColor::rgba(0.35, 0.4, 0.5, 0.6),
        );
    }
    if let Some(clock) = clock {
        label(
            &mut frame,
            (viewport.width * 0.5, 17.0),
            clock,
            LIGHT,
            14.0,
            true,
            150.0,
        );
    }
    for (pane_index, (hud, pane)) in players.iter().zip(panes).enumerate() {
        let layout = player_hud_layout(pane, pane_index);
        let v = layout.vitals;
        // Six rows can cover the tank on a short display. If that stack
        // would enter the middle quarter, put the stores and integrity
        // beside the base and tank. Keep the controller above the meters.
        let bottom = v.y - CONTROLLER_OFFSET;
        let split = bottom - 6. * ROW_HEIGHT < pane.y + 0.625 * pane.height
            && pane.width * 0.5 >= v.width + 16.;
        let mut y = [bottom; 2];
        let mut row = |column: usize, text: &str, color| {
            let x = if split {
                pane.x + (column as f32 + 0.5) * pane.width * 0.5 - v.width * 0.5
            } else {
                v.x
            };
            y[column] -= ROW_HEIGHT;
            label(&mut frame, (x, y[column]), text, color, 12., false, v.width);
        };
        if let Some(detail) = &hud.production_detail {
            row(0, detail, LIGHT);
        }
        if let Some(status) = &hud.production {
            row(0, status, LIGHT);
        }
        let stores_column = usize::from(split);
        if let Some(stores) = hud.stores {
            row(
                stores_column,
                &store_line("Minerals", stores.minerals),
                AMBER,
            );
            row(stores_column, &store_line("Energy", stores.energy), CYAN);
        }
        if let Some(health) = hud.base_integrity {
            row(
                stores_column,
                &format!("Integrity {:.0}%", health.ceil()),
                LIGHT,
            );
        }
        if let Some(base) = &hud.base {
            row(0, base, LIGHT);
        }
        // Deliberately no panel/backing here: just labels and meter tracks.
        let header = match (hud.spectating_for, hud.side) {
            (Some(viewer), Some(side)) => format!(
                "P{} out · Watching P{} (T{}) · {}",
                viewer + 1,
                hud.player + 1,
                side,
                hud.mode
            ),
            (Some(viewer), None) => format!(
                "P{} out · Watching P{} · {}",
                viewer + 1,
                hud.player + 1,
                hud.mode
            ),
            (None, Some(side)) => format!("P{} · T{} · {}", hud.player + 1, side, hud.mode),
            (None, None) => format!("P{} · {}", hud.player + 1, hud.mode),
        };
        label(
            &mut frame,
            (v.x, v.y),
            &header,
            hud.color,
            14.0,
            false,
            v.width,
        );
        meter(
            &mut frame,
            v.x,
            v.y + 25.0,
            v.width,
            hud.health.label,
            hud.health.fraction,
            hud.color,
        );
        if let Some(resource) = &hud.resource {
            meter(
                &mut frame,
                v.x,
                v.y + 52.0,
                v.width,
                resource.label,
                resource.fraction,
                CYAN,
            );
        }
        let note_width = v.width
            - if hud.rounds_loaded.is_some() {
                30.0
            } else {
                0.0
            };
        label(
            &mut frame,
            (v.x, v.y + 80.0),
            &hud.note,
            LIGHT,
            12.0,
            false,
            note_width,
        );
        if let Some(rounds) = hud.rounds_loaded {
            for index in 0..2 {
                rect(
                    &mut frame,
                    Viewport::with_origin(
                        v.x + v.width - 23.0 + index as f32 * 13.0,
                        v.y + 83.0,
                        8.0,
                        4.0,
                    ),
                    if index < rounds {
                        AMBER
                    } else {
                        RenderColor::rgb(0.2, 0.25, 0.3)
                    },
                );
            }
        }
        if let Some(prompt) = &hud.prompt {
            let p = layout.prompt;
            let details = wrap(&prompt.detail, 32);
            let height = 32.0
                + details.len() as f32 * 15.0
                + if prompt.progress.is_some() { 12.0 } else { 0.0 };
            rect(
                &mut frame,
                Viewport { height, ..p },
                RenderColor::rgba(0.025, 0.04, 0.07, 0.88),
            );
            let color = if prompt.warning { AMBER } else { CYAN };
            label(
                &mut frame,
                (p.x + p.width * 0.5, p.y + 13.0),
                &prompt.title,
                color,
                14.0,
                true,
                p.width - 18.0,
            );
            for (index, detail) in details.iter().enumerate() {
                label(
                    &mut frame,
                    (p.x + p.width * 0.5, p.y + 33.0 + index as f32 * 15.0),
                    detail,
                    LIGHT,
                    12.0,
                    true,
                    p.width - 18.0,
                );
            }
            if let Some(progress) = prompt.progress {
                bar(
                    &mut frame,
                    p.x + 10.0,
                    p.y + height - 9.0,
                    p.width - 62.0,
                    progress,
                    color,
                );
                label(
                    &mut frame,
                    (p.x + p.width - 43.0, p.y + height - 16.0),
                    &format!("{:.0}%", progress * 100.0),
                    color,
                    11.0,
                    false,
                    36.0,
                );
            }
        }
    }
    frame
}

fn meter(
    frame: &mut RenderFrame,
    x: f32,
    y: f32,
    width: f32,
    name: &str,
    fraction: f32,
    color: RenderColor,
) {
    label(
        frame,
        (x, y),
        &format!("{name} {:.0}%", fraction.clamp(0.0, 1.0) * 100.0),
        LIGHT,
        12.0,
        false,
        width,
    );
    bar(frame, x, y + 17.0, width, fraction, color);
}

fn bar(frame: &mut RenderFrame, x: f32, y: f32, width: f32, fraction: f32, color: RenderColor) {
    rect(
        frame,
        Viewport::with_origin(x - 1.0, y - 1.0, width + 2.0, 6.0),
        SHADOW,
    );
    rect(
        frame,
        Viewport::with_origin(x, y, width, 4.0),
        RenderColor::rgb(0.18, 0.22, 0.27),
    );
    if fraction > 0.0 {
        rect(
            frame,
            Viewport::with_origin(x, y, width * fraction.clamp(0.0, 1.0), 4.0),
            color,
        );
    }
}

fn store_line(name: &str, store: Store) -> String {
    let mut line = format!("{name} {:.0}/{:.0}", store.amount.floor(), store.capacity);
    if store.amount >= store.capacity {
        line.push_str(" full");
    } else if store.income_per_second > 0. {
        line.push_str(&format!(" +{}/s", store.income_per_second));
    }
    line
}

fn rect(frame: &mut RenderFrame, r: Viewport, color: RenderColor) {
    frame.push_primitive(
        15,
        RenderPrimitive::Polygon(RenderPolygon {
            points: [
                (r.x, r.y),
                (r.x + r.width, r.y),
                (r.x + r.width, r.y + r.height),
                (r.x, r.y + r.height),
            ]
            .map(|(x, y)| RenderPoint::new(x, -y))
            .to_vec(),
            fill: Some(Fill::new(color)),
            stroke: None,
        }),
    );
}

fn label(
    frame: &mut RenderFrame,
    (x, y): (f32, f32),
    text: &str,
    color: RenderColor,
    size: f32,
    centered: bool,
    width: f32,
) {
    if text.is_empty() {
        return;
    }
    let size = size.min(width / (text.chars().count() as f32 * 0.63).max(1.0));
    // Crisp 1 px outline + drop shadow in SHADOW keeps HUD labels sharp over
    // bright planetary terrain and glowing atmospheres without adding panels.
    for (dx, dy, color) in [
        (-1.0, 0.0, SHADOW),
        (1.0, 0.0, SHADOW),
        (0.0, -1.0, SHADOW),
        (0.0, 1.0, SHADOW),
        (1.0, 1.0, SHADOW),
        (0.0, 0.0, color),
    ] {
        frame.push_primitive(
            20,
            RenderPrimitive::Text(RenderText {
                position: RenderPoint::new(x + dx, -y - dy),
                text: text.into(),
                color,
                size,
                anchor: if centered {
                    TextAnchor::Center
                } else {
                    TextAnchor::TopLeft
                },
            }),
        );
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().unwrap();
        if !line.is_empty() && line.chars().count() + word.chars().count() + 1 > width {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

pub(super) fn bot_diagnostics_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("SPACEWARS_BOT_HUD").is_ok_and(|v| v == "1"))
}

pub(super) fn append_controller_identity(
    frames: &mut [RenderFrame],
    viewport: Viewport,
    player: usize,
    text: &str,
) {
    let players = frames.len() / 2;
    let Some(overlay) = frames.last_mut() else {
        return;
    };
    let pane = viewport.split_horizontally(players)[player];
    let vitals = player_hud_layout(pane, player).vitals;
    // Identity stays visible above the instruments, independently of optional
    // planner diagnostics and the pilot's ship/on-foot/recovery state.
    label(
        overlay,
        (vitals.x, vitals.y - CONTROLLER_OFFSET),
        text,
        LIGHT,
        12.0,
        false,
        vitals.width,
    );
}

pub(super) fn append_bot_diagnostic(frames: &mut [RenderFrame], player: usize, text: &str) {
    let players = frames.len() / 2;
    let Some(overlay) = frames.last_mut() else {
        return;
    };
    let width = overlay.camera.center.x * 2.0 / players as f32;
    // Separate, opt-in row below any gameplay prompt. Limit long planner labels
    // to this pane; full diagnostics remain in the status/trace endpoint.
    let mut text: String = format!("AI: {text}").chars().take(55).collect();
    if text.chars().count() == 55 {
        text.push('…');
    }
    label(
        overlay,
        (width * (player as f32 + 0.5), 144.0),
        &text,
        AMBER,
        11.0,
        true,
        width - 24.0,
    );
}

#[cfg(test)]
pub(super) fn has_bot_diagnostic(frames: &[RenderFrame], player: usize) -> bool {
    let overlay = frames.last().unwrap();
    let pane_width = overlay.camera.center.x * 2.0 / (frames.len() / 2) as f32;
    overlay.layers.iter().flat_map(|l| &l.primitives).any(|p| matches!(p, RenderPrimitive::Text(t)
        if t.text.starts_with("AI: ") && t.position.x >= player as f32 * pane_width && t.position.x < (player + 1) as f32 * pane_width))
}

#[cfg(test)]
mod tests;
