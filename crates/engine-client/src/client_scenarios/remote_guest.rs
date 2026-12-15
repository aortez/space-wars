//! Remote guest scenario adapter: presents decoded `RenderFrame`s and panels
//! from an authoritative host station, sends held controller state back over
//! UDP, and never runs local simulation.

use std::cell::Cell;
use std::time::Duration;

use engine_common::{
    Action, Camera2, PointerPhase, RenderColor, RenderFrame, RenderLayer, RenderPoint,
    RenderPrimitive, RenderText, Settings, StepResult, TextAnchor, TickModel,
};
use engine_core::Color;
use scenario_spacewars::{PlayerId, SideId, surface_sortie::match_rules::MatchOutcome};

use crate::input::ClientInput;
use crate::render::{FrameLayout, Viewport};
use crate::scoreboard::{RoundResult, SeatRoundResult};
use crate::stations::remote::{
    CenterPanelWire, FrameLayoutWire, PlayerPanelWire, RemoteGuestHandle, RemoteOffer,
    RemotePointerState, RoundResultWire,
};

use super::{
    CenterPanelState, ClientScenario, LauncherCategory, PlayerPanelState, RenderBackend,
    ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "remote",
    launcher_category: LauncherCategory::Hidden,
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: true,
        player_zoom: false,
        game_over: true,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Watching or playing a game hosted on another station.\nStart / Esc opens the guest menu to resume or leave.",
    create,
};

struct RemoteGuestClientScenario {
    handle: RemoteGuestHandle,
    offer: RemoteOffer,
    viewport: Viewport,
    presented_frames: Cell<u64>,
    last_presented_seq: Cell<u64>,
}

fn create(
    _seed: u64,
    _settings: &Settings,
    viewport: Viewport,
    _mode: ScenarioStartMode,
    asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let ScenarioAsset::Remote {
        offer,
        local_station,
    } = asset
    else {
        return Err(ScenarioCreateError::RuntimeInitialization {
            name: "remote",
            detail: "No remote station session is active.".into(),
        });
    };
    let vp = (
        viewport.width.round().clamp(160.0, u16::MAX as f32) as u16,
        viewport.height.round().clamp(120.0, u16::MAX as f32) as u16,
    );
    let handle = RemoteGuestHandle::connect(offer, local_station.clone(), vp).map_err(|error| {
        ScenarioCreateError::RuntimeInitialization {
            name: "remote",
            detail: format!("Could not connect to {}: {error}", offer.host_name),
        }
    })?;
    Ok(Box::new(RemoteGuestClientScenario {
        handle,
        offer: offer.clone(),
        viewport,
        presented_frames: Cell::new(0),
        last_presented_seq: Cell::new(0),
    }))
}

fn layout_from_wire(wire: FrameLayoutWire) -> FrameLayout {
    match wire {
        FrameLayoutWire::EqualHorizontal => FrameLayout::EqualHorizontal,
        FrameLayoutWire::SpacewarsLocalPlay => FrameLayout::SpacewarsLocalPlay,
        FrameLayoutWire::PlayerViewsWithMinimaps => FrameLayout::PlayerViewsWithMinimaps,
    }
}

fn layout_label(layout: FrameLayoutWire) -> &'static str {
    match layout {
        FrameLayoutWire::EqualHorizontal => "EqualHorizontal",
        FrameLayoutWire::SpacewarsLocalPlay => "SpacewarsLocalPlay",
        FrameLayoutWire::PlayerViewsWithMinimaps => "PlayerViewsWithMinimaps",
    }
}

fn player_panel_from_wire(wire: &PlayerPanelWire) -> PlayerPanelState {
    PlayerPanelState {
        name: wire.name.clone(),
        status: wire.status.clone(),
        status_fraction: wire.status_fraction,
        color: Color::rgba(wire.rgba[0], wire.rgba[1], wire.rgba[2], wire.rgba[3]),
    }
}

fn center_panel_from_wire(wire: &CenterPanelWire) -> CenterPanelState {
    CenterPanelState {
        player_1: player_panel_from_wire(&wire.player_1),
        player_2: player_panel_from_wire(&wire.player_2),
        planet_score_label: wire.planet_score_label.clone(),
        player_1_planet_fraction: wire.player_1_planet_fraction,
        player_2_planet_fraction: wire.player_2_planet_fraction,
        player_1_planet_score: wire.player_1_planet_score.clone(),
        free_planet_score: wire.free_planet_score.clone(),
        player_2_planet_score: wire.player_2_planet_score.clone(),
        message_text: wire.message_text.clone(),
        performance_text: wire.performance_text.clone(),
    }
}

fn round_result_from_wire(wire: &RoundResultWire) -> RoundResult {
    let outcome = if let Some(side) = wire
        .winner_side
        .and_then(|s| SideId::from_index(usize::from(s)))
    {
        MatchOutcome::SideWinner(side)
    } else if let Some(player) = wire
        .winner
        .and_then(|p| PlayerId::from_index(usize::from(p)))
    {
        MatchOutcome::Winner(player)
    } else {
        MatchOutcome::Draw
    };
    let seats = wire
        .seats
        .iter()
        .map(|s| SeatRoundResult {
            seat: usize::from(s.seat),
            side: SideId::from_index(usize::from(s.side)).unwrap_or(SideId::SIDE_1),
            controller: s.controller.clone(),
            planets: s.planets as usize,
            alive: s.alive,
            color: RenderColor::rgba(s.rgba[0], s.rgba[1], s.rgba[2], s.rgba[3]),
        })
        .collect();
    RoundResult {
        outcome,
        elapsed: Duration::from_millis(wire.elapsed_ms),
        planets: [wire.planets[0] as usize, wire.planets[1] as usize],
        controllers: wire.controllers.clone(),
        seats,
    }
}

fn waiting_frame(host_name: &str, scenario_name: &str, viewport: Viewport) -> Vec<RenderFrame> {
    let mut frame = RenderFrame::new(Camera2::new(
        RenderPoint::new(viewport.width * 0.5, -viewport.height * 0.5),
        viewport.height.max(120.0),
    ));
    frame.layers.push(RenderLayer {
        z: 0,
        primitives: vec![RenderPrimitive::Text(RenderText {
            position: RenderPoint::new(viewport.width * 0.5, -viewport.height * 0.5),
            text: format!("Connecting to {scenario_name} on {host_name}…"),
            color: RenderColor::rgb(0.84, 0.92, 1.0),
            size: 18.0,
            anchor: TextAnchor::Center,
        })],
    });
    vec![frame]
}

impl ClientScenario for RemoteGuestClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }

    fn tick_model(&self) -> TickModel {
        TickModel::FixedTimestep { hz: 60 }
    }

    /// A remote guest never simulates; it only presents received host frames
    /// and forwards unprojected world-space pointer state to the host.
    fn step(&mut self, actions: &[Action], _dt: Duration) -> StepResult {
        for action in actions {
            if let Action::Pointer(pointer) = action {
                let state = match pointer.phase {
                    PointerPhase::Press | PointerPhase::Drag => RemotePointerState {
                        pressed: true,
                        x: pointer.position.x,
                        y: pointer.position.y,
                    },
                    PointerPhase::Release | PointerPhase::Cancel => RemotePointerState::default(),
                };
                self.handle.set_held_pointer(state);
            }
        }
        StepResult::default()
    }

    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        let pads = input.remote_held_pads();
        self.handle.set_held_pads(pads);
        Vec::new()
    }

    fn render_frames(&self, _renderer: RenderBackend, viewport: Viewport) -> Vec<RenderFrame> {
        self.handle.with_snapshot(|snap| {
            if snap.frames.is_empty() {
                return waiting_frame(&self.offer.host_name, &self.offer.scenario_name, viewport);
            }
            if snap.frame_seq > self.last_presented_seq.get() {
                self.last_presented_seq.set(snap.frame_seq);
                self.presented_frames
                    .set(self.presented_frames.get().saturating_add(1));
            }
            snap.frames.clone()
        })
    }

    fn frame_layout(&self) -> FrameLayout {
        self.handle.with_snapshot(|snap| {
            if snap.frames.is_empty() {
                FrameLayout::EqualHorizontal
            } else {
                layout_from_wire(snap.state.layout)
            }
        })
    }

    fn set_viewport(&mut self, viewport: Viewport) {
        if viewport != self.viewport {
            self.viewport = viewport;
            self.handle.set_viewport(
                viewport.width.round().clamp(160.0, u16::MAX as f32) as u16,
                viewport.height.round().clamp(120.0, u16::MAX as f32) as u16,
            );
        }
    }

    fn shutdown_realtime(&mut self) {
        self.handle.leave();
    }

    fn center_panel_state(
        &self,
        _paused: bool,
        _benchmark_active: bool,
        _performance_text: &str,
    ) -> Option<CenterPanelState> {
        self.handle
            .with_snapshot(|snap| snap.state.center_panel.as_ref().map(center_panel_from_wire))
    }

    fn is_game_over(&self) -> bool {
        self.handle.with_snapshot(|snap| snap.state.is_game_over)
    }

    fn game_over_message(&self) -> Option<String> {
        self.handle
            .with_snapshot(|snap| snap.state.game_over_message.clone())
    }

    fn round_result(&self) -> Option<RoundResult> {
        self.handle
            .with_snapshot(|snap| snap.state.round_result.as_ref().map(round_result_from_wire))
    }

    fn remote_guest_ended(&self) -> Option<String> {
        self.handle.with_snapshot(|snap| snap.ended_reason.clone())
    }

    fn remote_host_revision(&self) -> Option<u64> {
        self.handle
            .with_snapshot(|snap| Some(snap.state.scenario_revision))
    }

    fn remote_guest_notice(&self) -> Option<String> {
        self.handle.with_snapshot(|snap| {
            if let Some(notice) = &snap.state.notice {
                Some(notice.clone())
            } else if snap.state.paused && !snap.state.is_game_over {
                Some(format!("Paused on {}", self.offer.host_name))
            } else {
                None
            }
        })
    }

    fn runtime_diagnostics(&self) -> String {
        self.handle.with_snapshot(|snap| {
            let d = &snap.diagnostics;
            let seats = if d.assigned_seats.is_empty() {
                "spectator".to_owned()
            } else {
                d.assigned_seats
                    .iter()
                    .map(|s| format!("p{}", s + 1))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            format!(
                concat!(
                    "remote_role=guest\n",
                    "remote_host={}\n",
                    "remote_scenario={}\n",
                    "remote_seats={}\n",
                    "remote_connected={}\n",
                    "remote_frames_completed={}\n",
                    "remote_frames_decoded={}\n",
                    "remote_frames_presented={}\n",
                    "remote_frames_dropped_stale={}\n",
                    "remote_frames_dropped_incomplete={}\n",
                    "remote_last_frame_seq={}\n",
                    "remote_guest_fps={:.1}\n",
                    "remote_control_delay_ms={:.1}\n",
                    "remote_host_frame_ms={:.1}\n",
                    "remote_host_encode_ms={:.1}\n",
                    "remote_geom_defs={}\n",
                    "remote_rx_kib_s={:.1}\n",
                    "remote_decode_errors={}\n",
                    "remote_layout={}\n",
                    "remote_has_center_panel={}\n",
                    "remote_host_paused={}"
                ),
                d.host_name,
                d.scenario_id,
                seats,
                d.connected,
                d.frames_completed,
                d.frames_decoded,
                self.presented_frames.get(),
                d.frames_dropped_stale,
                d.frames_dropped_incomplete,
                d.last_frame_seq,
                d.guest_fps,
                d.control_delay_ms,
                d.host_frame_ms,
                d.host_encode_ms,
                d.geom_defs_applied,
                d.rx_kib_s,
                d.decode_errors,
                layout_label(snap.state.layout),
                snap.state.center_panel.is_some(),
                snap.state.paused,
            )
        })
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
