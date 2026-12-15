//! Host-side bridge between the live `ClientScenario` loop and
//! `stations::remote::RemoteHostHandle`.

use std::time::{Duration, Instant};

use engine_common::{RenderFrame, Settings, SpacewarsController};
use scenario_spacewars::{MAX_SPACEWARS_SEATS, surface_sortie::match_rules::MatchOutcome};

use crate::MainWindow;
use crate::client_scenarios::{CenterPanelState, PlayerPanelState, RenderBackend};
use crate::input::{ClientInput, SharedInput};
use crate::render::FrameLayout;
use crate::scoreboard::RoundResult;
use crate::station_controls::Link;
use crate::stations::remote::{
    CenterPanelWire, FrameLayoutWire, HostAnnouncement, HostFrameSubmission, HostRemoteEvent,
    PlayerPanelWire, RemoteHostConfig, RemoteHostHandle, RemoteSeatBinding, RoundResultWire,
    SeatRoundResultWire, SeatSummary, SessionStateWire,
};

use super::{HostedScenario, PerformanceStats};

/// Brief pause duration when a seated remote guest disconnects before handing
/// its seat to a bot.
pub(crate) const REMOTE_DISCONNECT_PAUSE: Duration = Duration::from_secs(2);

/// Human-friendly short label for a Spacewars bot controller.
pub(crate) fn spacewars_bot_display_label(bot: SpacewarsController) -> &'static str {
    match bot {
        SpacewarsController::Human => "Human",
        SpacewarsController::RuleBot => "Legacy bot",
        SpacewarsController::PlannerBot => "Planner bot",
        SpacewarsController::ValueBot => "Value v13",
        SpacewarsController::DestinationBot => "Mission v12",
        SpacewarsController::LearnedFlightBot => "Learned flight v1",
        SpacewarsController::RecoveryBot => "Recovery v1",
    }
}

/// Ephemeral remote-seat assignment chosen in the launcher or Multiplayer Lobby.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSeatSpec {
    pub station: String,
    pub controller: u8,
    pub bot: Option<SpacewarsController>,
}

impl RemoteSeatSpec {
    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    pub fn display_label(&self) -> String {
        match self.bot {
            Some(bot) => format!("{} · {}", self.station, spacewars_bot_display_label(bot)),
            None => format!("{} · P{}", self.station, self.controller + 1),
        }
    }
}

struct DisconnectHandoff {
    deadline: Instant,
    station: String,
    seats: Vec<usize>,
}

pub(crate) struct RemoteHostBridge {
    stations: Link,
    input: SharedInput,
    eligible: bool,
    scenario_id: String,
    scenario_name: String,
    controls_help: String,
    local_human_seats: [bool; MAX_SPACEWARS_SEATS],
    remote_seats: [Option<RemoteSeatSpec>; MAX_SPACEWARS_SEATS],
    taken_over_seats: [bool; MAX_SPACEWARS_SEATS],
    seat_summaries: Vec<SeatSummary>,
    auto_join: bool,
    broadcaster: Option<RemoteHostHandle>,
    handoffs: Vec<DisconnectHandoff>,
    last_state_sent: Instant,
    last_reported_host_frame_ms_x10: u16,
    shared_sandbox_active: bool,
    pizza_frame_toggle: bool,
}

impl RemoteHostBridge {
    pub(crate) fn new(
        scenario: &mut HostedScenario,
        scenario_id: &str,
        settings: &Settings,
        remote_seats: [Option<RemoteSeatSpec>; MAX_SPACEWARS_SEATS],
        auto_join: bool,
        stations: Link,
        input: SharedInput,
    ) -> Self {
        let reg = scenario.registration();
        let eligible =
            !matches!(scenario_id, "remote" | "chess" | "clock") && !reg.capabilities.native_video;
        let (host_name, first_peer) = stations
            .0
            .borrow()
            .as_ref()
            .map(|w| {
                let snap = w.snapshot();
                let peer = snap
                    .is_host
                    .then(|| snap.connected_peers.first().map(|(name, _)| name.clone()))
                    .flatten();
                (snap.name, peer)
            })
            .unwrap_or_else(|| ("Host".into(), None));
        let host_name = if host_name.is_empty() {
            "Host".into()
        } else {
            host_name
        };
        let mut remote_seats = remote_seats;
        if scenario_id == "scorched-earth"
            && remote_seats[0].is_none()
            && remote_seats[1].is_none()
            && let Some(guest_name) = first_peer
        {
            remote_seats[1] = Some(RemoteSeatSpec {
                station: guest_name,
                controller: 0,
                bot: None,
            });
        }
        let setup = settings.spacewars.normalized();
        let active_seats = if scenario_id == "spacewars" {
            setup.active_seat_count()
        } else {
            2
        };
        let local_human_seats = if scenario_id == "scorched-earth" {
            [remote_seats[0].is_none(), false, false, false]
        } else {
            std::array::from_fn(|seat| {
                seat < active_seats
                    && seat < 2
                    && remote_seats[seat].is_none()
                    && setup.controller(seat) == SpacewarsController::Human
            })
        };
        let seat_summaries = build_seat_summaries(scenario_id, settings, &host_name, &remote_seats);

        let bridge = Self {
            stations,
            input,
            eligible,
            scenario_id: scenario_id.to_owned(),
            scenario_name: reg.display_name(),
            controls_help: reg.controls_help.to_owned(),
            local_human_seats,
            remote_seats,
            taken_over_seats: [false; MAX_SPACEWARS_SEATS],
            seat_summaries,
            auto_join,
            broadcaster: None,
            handoffs: Vec::new(),
            last_state_sent: Instant::now() - Duration::from_secs(1),
            last_reported_host_frame_ms_x10: 0,
            shared_sandbox_active: false,
            pizza_frame_toggle: false,
        };
        let mut input = bridge.input.borrow_mut();
        bridge.apply_to_scenario(scenario, &mut input);
        drop(input);
        bridge
    }

    pub(crate) fn apply_to_scenario(&self, scenario: &mut HostedScenario, input: &mut ClientInput) {
        let any_remote = self.remote_seats.iter().any(Option::is_some);
        let local_views = if self.scenario_id == "spacewars" && any_remote {
            let locals: Vec<usize> = (0..MAX_SPACEWARS_SEATS)
                .filter(|&s| self.local_human_seats[s])
                .collect();
            // 1 local human -> 1 full-screen pane; 2 local humans -> their 2 panes;
            // 0 local humans (spectator host) -> default 2-pane match view.
            locals
        } else {
            Vec::new()
        };
        let labels = std::array::from_fn(|seat| {
            self.remote_seats[seat]
                .as_ref()
                .map(RemoteSeatSpec::display_label)
        });
        scenario.inner.configure_remote_seats(local_views, labels);
        for seat in 0..MAX_SPACEWARS_SEATS {
            if self.taken_over_seats[seat] {
                let _ = scenario.inner.hand_seat_to_bot(seat);
            }
            if self.remote_seats[seat]
                .as_ref()
                .is_some_and(|spec| !spec.is_bot())
            {
                input.set_remote_seat_pad(seat, Some(Default::default()));
            } else {
                input.set_remote_seat_pad(seat, None);
            }
        }
    }

    pub(crate) fn has_attached_guests(&self) -> bool {
        self.broadcaster
            .as_ref()
            .is_some_and(|b| b.attached_guest_count() > 0)
    }

    pub(crate) fn active_seat_buttons(&self) -> [u16; MAX_SPACEWARS_SEATS] {
        let Some(host) = &self.broadcaster else {
            return [0; MAX_SPACEWARS_SEATS];
        };
        std::array::from_fn(|seat| host.remote_seat_pad(seat).buttons)
    }

    pub(crate) fn sync_and_poll(
        &mut self,
        scenario: &mut HostedScenario,
        paused: &mut bool,
        accumulator: &mut Duration,
        input: &mut ClientInput,
        window: &MainWindow,
    ) {
        if !self.eligible {
            return;
        }
        let view = self
            .stations
            .0
            .borrow()
            .as_ref()
            .map(crate::stations::Worker::snapshot);
        let connected_peers = view
            .as_ref()
            .filter(|v| v.is_host)
            .map(|v| v.connected_peers.as_slice())
            .unwrap_or(&[]);

        // Detect any seated remote station that vanished from the Stations
        // membership (including when the last guest disconnects and closes the room).
        let mut vanished_by_station: Vec<(String, Vec<usize>)> = Vec::new();
        for seat in 0..MAX_SPACEWARS_SEATS {
            if let Some(spec) = &self.remote_seats[seat]
                && !spec.is_bot()
            {
                let already_pending = self.handoffs.iter().any(|h| h.seats.contains(&seat));
                let present = connected_peers
                    .iter()
                    .any(|(name, _)| *name == spec.station);
                if !present && !already_pending {
                    if let Some((_, seats)) = vanished_by_station
                        .iter_mut()
                        .find(|(st, _)| *st == spec.station)
                    {
                        seats.push(seat);
                    } else {
                        vanished_by_station.push((spec.station.clone(), vec![seat]));
                    }
                }
            }
        }
        for (station, seats) in vanished_by_station {
            self.begin_disconnect_handoff(
                scenario,
                paused,
                accumulator,
                input,
                window,
                station,
                seats,
            );
        }

        if let Some(view) = view.filter(|v| v.is_host && !v.connected_peers.is_empty()) {
            // Start broadcaster lazily as soon as we have an active host station session.
            if self.broadcaster.is_none()
                && let Some(bind_ip) = view.local_ip
            {
                let remote_bindings: Vec<RemoteSeatBinding> = self
                    .remote_seats
                    .iter()
                    .enumerate()
                    .filter_map(|(seat, spec)| {
                        spec.as_ref().map(|s| RemoteSeatBinding {
                            seat: seat as u8,
                            station: s.station.clone(),
                            controller: s.controller,
                            is_bot: s.is_bot(),
                        })
                    })
                    .collect();
                let config = RemoteHostConfig {
                    bind_ip,
                    host_name: view.name.clone(),
                    scenario_id: self.scenario_id.clone(),
                    scenario_name: self.scenario_name.clone(),
                    controls_help: self.controls_help.clone(),
                    seats: self.seat_summaries.clone(),
                    remote_bindings,
                    allowed_peers: view.connected_peers.clone(),
                };
                if let Ok(handle) = RemoteHostHandle::start(config) {
                    let announcement = HostAnnouncement {
                        session_id: handle.session_id(),
                        tcp_port: handle.tcp_port(),
                        scenario_id: self.scenario_id.clone(),
                        scenario_name: self.scenario_name.clone(),
                        seats: self.seat_summaries.clone(),
                        auto_join: self.auto_join,
                    };
                    if let Some(worker) = self.stations.0.borrow().as_ref() {
                        worker.announce_remote(Some(announcement));
                    }
                    self.broadcaster = Some(handle);
                }
            }

            if let Some(host) = &self.broadcaster {
                host.update_allowed_peers(view.connected_peers.clone());

                // Feed fresh held-state pads into ClientInput (stale > 300ms clears automatically).
                for seat in 0..MAX_SPACEWARS_SEATS {
                    if self.remote_seats[seat]
                        .as_ref()
                        .is_some_and(|spec| !spec.is_bot())
                    {
                        input.set_remote_seat_pad(seat, Some(host.remote_seat_pad(seat)));
                    }
                }
                if self.scenario_id == "pizza" {
                    input.set_extra_station_hands(host.station_inputs());
                    let shared = host.attached_guest_count() > 0;
                    if shared != self.shared_sandbox_active {
                        self.shared_sandbox_active = shared;
                        scenario.inner.set_shared_sandbox(shared);
                    }
                }

                // Process guest connection / disconnect events.
                for event in host.drain_events() {
                    match event {
                        HostRemoteEvent::GuestConnected { station, .. } => {
                            let before = self.handoffs.len();
                            self.handoffs.retain(|h| h.station != station);
                            if self.handoffs.len() != before {
                                if self.handoffs.is_empty() {
                                    *paused = false;
                                    *accumulator = Duration::ZERO;
                                }
                                self.refresh_handoff_notice(window);
                            }
                        }
                        HostRemoteEvent::SeatedGuestLost { station, seats } => {
                            let active_seats: Vec<usize> = seats
                                .into_iter()
                                .filter(|&s| {
                                    s < MAX_SPACEWARS_SEATS
                                        && self.remote_seats[s]
                                            .as_ref()
                                            .is_some_and(|spec| !spec.is_bot())
                                        && !self.handoffs.iter().any(|h| h.seats.contains(&s))
                                })
                                .collect();
                            if !active_seats.is_empty() {
                                self.begin_disconnect_handoff(
                                    scenario,
                                    paused,
                                    accumulator,
                                    input,
                                    window,
                                    station,
                                    active_seats,
                                );
                            }
                        }
                    }
                }
            }
        } else {
            self.stop_broadcaster("Station session closed");
            if self.scenario_id == "pizza" {
                input.clear_extra_station_hands();
                if self.shared_sandbox_active {
                    self.shared_sandbox_active = false;
                    scenario.inner.set_shared_sandbox(false);
                }
            }
        }

        // Complete pending bot takeovers once the brief disconnect pause expires,
        // even if the broadcaster stopped when the last guest disconnected.
        if !self.handoffs.is_empty() {
            if !*paused {
                let pending = std::mem::take(&mut self.handoffs);
                for handoff in pending {
                    self.complete_bot_takeover(scenario, input, handoff);
                }
                self.refresh_handoff_notice(window);
            } else {
                let now = Instant::now();
                let mut due = Vec::new();
                let mut remaining = Vec::new();
                for handoff in std::mem::take(&mut self.handoffs) {
                    if now >= handoff.deadline {
                        due.push(handoff);
                    } else {
                        remaining.push(handoff);
                    }
                }
                self.handoffs = remaining;
                let completed_any = !due.is_empty();
                for handoff in due {
                    self.complete_bot_takeover(scenario, input, handoff);
                }
                if completed_any {
                    self.refresh_handoff_notice(window);
                    if self.handoffs.is_empty() {
                        *paused = false;
                        *accumulator = Duration::ZERO;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_disconnect_handoff(
        &mut self,
        scenario: &mut HostedScenario,
        paused: &mut bool,
        accumulator: &mut Duration,
        input: &mut ClientInput,
        window: &MainWindow,
        station: String,
        seats: Vec<usize>,
    ) {
        if scenario.is_game_over() || seats.is_empty() {
            return;
        }
        *paused = true;
        *accumulator = Duration::ZERO;
        input.clear();
        for &seat in &seats {
            input.set_remote_seat_pad(seat, Some(Default::default()));
        }
        if let Some(existing) = self.handoffs.iter_mut().find(|h| h.station == station) {
            for seat in seats {
                if !existing.seats.contains(&seat) {
                    existing.seats.push(seat);
                }
            }
            existing.seats.sort_unstable();
        } else {
            self.handoffs.push(DisconnectHandoff {
                deadline: Instant::now() + REMOTE_DISCONNECT_PAUSE,
                station,
                seats,
            });
        }
        self.refresh_handoff_notice(window);
    }

    fn refresh_handoff_notice(&self, window: &MainWindow) {
        if self.handoffs.is_empty() {
            window.set_remote_notice("".into());
            return;
        }
        let summary: Vec<String> = self
            .handoffs
            .iter()
            .map(|h| {
                let seat_list = h
                    .seats
                    .iter()
                    .map(|s| format!("Player {}", s + 1))
                    .collect::<Vec<_>>()
                    .join(" & ");
                format!(
                    "{} disconnected · pausing briefly before bot takes {seat_list}",
                    h.station
                )
            })
            .collect();
        window.set_remote_notice(summary.join("  ·  ").into());
    }

    fn complete_bot_takeover(
        &mut self,
        scenario: &mut HostedScenario,
        input: &mut ClientInput,
        handoff: DisconnectHandoff,
    ) {
        let host_name = self
            .stations
            .0
            .borrow()
            .as_ref()
            .map(|w| w.snapshot().name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Host".into());
        let mut changed = false;
        for seat in handoff.seats {
            let _ = scenario.inner.hand_seat_to_bot(seat);
            self.remote_seats[seat] = None;
            self.taken_over_seats[seat] = true;
            input.set_remote_seat_pad(seat, None);
            if let Some(host) = &self.broadcaster {
                host.release_seat_binding(seat);
            }
            if let Some(summary) = self
                .seat_summaries
                .iter_mut()
                .find(|s| usize::from(s.seat) == seat)
            {
                summary.station = host_name.clone();
                summary.is_bot = true;
                summary.controller = "Bot".into();
                changed = true;
            }
        }
        if changed
            && let Some(host) = &self.broadcaster
            && let Some(worker) = self.stations.0.borrow().as_ref()
        {
            worker.announce_remote(Some(HostAnnouncement {
                session_id: host.session_id(),
                tcp_port: host.tcp_port(),
                scenario_id: self.scenario_id.clone(),
                scenario_name: self.scenario_name.clone(),
                seats: self.seat_summaries.clone(),
                auto_join: false,
            }));
        }
    }

    fn stop_broadcaster(&mut self, reason: &str) {
        if let Some(mut host) = self.broadcaster.take() {
            host.shutdown(reason);
            if let Some(worker) = self.stations.0.borrow().as_ref() {
                worker.announce_remote(None);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn publish_state(
        &mut self,
        scenario: &HostedScenario,
        revision: u64,
        paused: bool,
        benchmark_active: bool,
        performance: &PerformanceStats,
        host_frame_ms: f32,
        window: &MainWindow,
    ) {
        let Some(host) = &self.broadcaster else {
            return;
        };
        let performance_text = performance.display_text();
        let center_panel = scenario
            .center_panel_state(paused, benchmark_active, &performance_text)
            .map(center_panel_to_wire);
        let round_result = scenario.inner.round_result().map(round_result_to_wire);
        let notice_str = window.get_remote_notice().to_string();
        let notice = (!notice_str.is_empty()).then_some(notice_str);
        // Throttle purely-diagnostic frame-ms churn while sending any state transition immediately.
        if self.last_state_sent.elapsed() >= Duration::from_millis(250) {
            self.last_state_sent = Instant::now();
            self.last_reported_host_frame_ms_x10 =
                (host_frame_ms * 10.0).round().clamp(0.0, 65535.0) as u16;
        }
        let state = SessionStateWire {
            scenario_revision: revision,
            layout: layout_to_wire(scenario.frame_layout()),
            paused,
            is_game_over: scenario.is_game_over(),
            game_over_message: scenario.inner.game_over_message(),
            center_panel,
            round_result,
            host_frame_ms_x10: self.last_reported_host_frame_ms_x10,
            host_encode_ms_x10: 0,
            seats: self.seat_summaries.clone(),
            notice,
        };
        host.update_session_state(state);
    }

    pub(crate) fn publish_frames(
        &mut self,
        scenario: &mut HostedScenario,
        renderer: RenderBackend,
        host_frames: &[RenderFrame],
    ) {
        let Some(host) = &self.broadcaster else {
            return;
        };
        if host.attached_guest_count() == 0 {
            return;
        }
        // #879 fallback: cap high-ball-count Pizza streaming (>1,000 balls) to
        // 30 Hz pictures while keeping 60 Hz controls responsive.
        if self.scenario_id == "pizza" && crate::raster::primitive_count(host_frames) > 1_000 {
            self.pizza_frame_toggle = !self.pizza_frame_toggle;
            if self.pizza_frame_toggle {
                return;
            }
        }
        let targets = host.view_targets();
        if let Some(per_guest) = scenario.inner.render_guest_views(renderer, &targets) {
            if !per_guest.is_empty() {
                host.submit_frames(HostFrameSubmission::PerGuest(per_guest));
            }
        } else {
            host.submit_frames(HostFrameSubmission::Shared(host_frames.to_vec()));
        }
    }

    /// Polls worker-backed scenarios for newly built guest views when the host
    /// screen itself did not redraw this tick (e.g. guest joined while paused).
    pub(crate) fn poll_worker_guest_views(
        &self,
        scenario: &mut HostedScenario,
        renderer: RenderBackend,
    ) {
        let Some(host) = &self.broadcaster else {
            return;
        };
        if host.attached_guest_count() == 0 {
            return;
        }
        let targets = host.view_targets();
        if let Some(per_guest) = scenario.inner.render_guest_views(renderer, &targets)
            && !per_guest.is_empty()
        {
            host.submit_frames(HostFrameSubmission::PerGuest(per_guest));
        }
    }

    pub(crate) fn diagnostics(&self) -> String {
        let Some(host) = &self.broadcaster else {
            return String::new();
        };
        let d = host.diagnostics();
        format!(
            concat!(
                "remote_role=host\n",
                "remote_session_id={}\n",
                "remote_guests={}\n",
                "remote_guest_names={}\n",
                "remote_frames_encoded={}\n",
                "remote_frames_sent={}\n",
                "remote_host_encode_ms={:.2}\n",
                "remote_host_encode_max_ms={:.2}\n",
                "remote_tx_kib_s={:.1}\n",
                "remote_geom_defs_sent={}\n",
                "remote_rx_inputs={}\n",
                "remote_seat_buttons={:#x},{:#x},{:#x},{:#x}"
            ),
            d.session_id,
            d.attached_guests,
            d.guest_names.join(","),
            d.frames_encoded,
            d.frames_sent,
            d.encode_ms_avg,
            d.encode_ms_max,
            d.tx_kib_s,
            d.geom_defs_sent,
            d.rx_input_packets,
            d.active_seat_buttons[0],
            d.active_seat_buttons[1],
            d.active_seat_buttons[2],
            d.active_seat_buttons[3],
        )
    }
}

impl Drop for RemoteHostBridge {
    fn drop(&mut self) {
        if let Some(mut host) = self.broadcaster.take() {
            host.shutdown("Host ended the scenario");
        }
        if let Some(worker) = self.stations.0.borrow().as_ref() {
            worker.announce_remote(None);
        }
        if let Ok(mut input) = self.input.try_borrow_mut() {
            input.clear_remote_seats();
            input.clear_extra_station_hands();
        }
    }
}

fn build_seat_summaries(
    scenario_id: &str,
    settings: &Settings,
    host_name: &str,
    remote_seats: &[Option<RemoteSeatSpec>; MAX_SPACEWARS_SEATS],
) -> Vec<SeatSummary> {
    if !matches!(
        scenario_id,
        "spacewars" | "spacewars-classic" | "scorched-earth"
    ) {
        return Vec::new();
    }
    let setup = settings.spacewars.normalized();
    let seat_count = if scenario_id == "spacewars" {
        setup.active_seat_count()
    } else {
        2
    };
    let has_teams = seat_count > 2
        && (0..seat_count).any(|i| ((i + 1)..seat_count).any(|j| setup.side(i) == setup.side(j)));
    (0..seat_count)
        .map(|seat| {
            let side = if has_teams {
                format!("Side {}", setup.side(seat))
            } else {
                format!("Player {}", seat + 1)
            };
            if let Some(remote) = &remote_seats[seat] {
                let (controller, is_bot) = match remote.bot {
                    Some(bot) => (spacewars_bot_display_label(bot).to_owned(), true),
                    None => (format!("P{}", remote.controller + 1), false),
                };
                SeatSummary {
                    seat: seat as u8,
                    station: remote.station.clone(),
                    controller,
                    side,
                    is_bot,
                }
            } else if scenario_id == "scorched-earth" {
                let is_bot = seat == 1;
                SeatSummary {
                    seat: seat as u8,
                    station: host_name.to_owned(),
                    controller: if is_bot { "CPU".into() } else { "Human".into() },
                    side,
                    is_bot,
                }
            } else {
                let controller = setup.controller(seat);
                let is_bot = controller != SpacewarsController::Human;
                SeatSummary {
                    seat: seat as u8,
                    station: host_name.to_owned(),
                    controller: if is_bot {
                        format!("{controller:?}")
                    } else {
                        "Human".into()
                    },
                    side,
                    is_bot,
                }
            }
        })
        .collect()
}

fn layout_to_wire(layout: FrameLayout) -> FrameLayoutWire {
    match layout {
        FrameLayout::EqualHorizontal => FrameLayoutWire::EqualHorizontal,
        FrameLayout::SpacewarsLocalPlay => FrameLayoutWire::SpacewarsLocalPlay,
        FrameLayout::PlayerViewsWithMinimaps => FrameLayoutWire::PlayerViewsWithMinimaps,
    }
}

fn player_panel_to_wire(panel: PlayerPanelState) -> PlayerPanelWire {
    PlayerPanelWire {
        name: panel.name,
        status: panel.status,
        status_fraction: panel.status_fraction,
        rgba: [panel.color.r, panel.color.g, panel.color.b, panel.color.a],
    }
}

fn center_panel_to_wire(panel: CenterPanelState) -> CenterPanelWire {
    CenterPanelWire {
        player_1: player_panel_to_wire(panel.player_1),
        player_2: player_panel_to_wire(panel.player_2),
        planet_score_label: panel.planet_score_label,
        player_1_planet_fraction: panel.player_1_planet_fraction,
        player_2_planet_fraction: panel.player_2_planet_fraction,
        player_1_planet_score: panel.player_1_planet_score,
        free_planet_score: panel.free_planet_score,
        player_2_planet_score: panel.player_2_planet_score,
        message_text: panel.message_text,
        performance_text: panel.performance_text,
    }
}

fn round_result_to_wire(result: RoundResult) -> RoundResultWire {
    let (winner, winner_side) = match result.outcome {
        MatchOutcome::Winner(player) => (Some(player.index() as u8), None),
        MatchOutcome::SideWinner(side) => (None, Some(side.index() as u8)),
        MatchOutcome::Draw => (None, None),
    };
    let seats = result
        .seats
        .into_iter()
        .map(|seat| SeatRoundResultWire {
            seat: seat.seat as u8,
            side: seat.side.index() as u8,
            controller: seat.controller,
            planets: seat.planets as u32,
            alive: seat.alive,
            rgba: [seat.color.r, seat.color.g, seat.color.b, seat.color.a],
        })
        .collect();
    RoundResultWire {
        winner,
        winner_side,
        elapsed_ms: result.elapsed.as_millis() as u64,
        planets: [result.planets[0] as u32, result.planets[1] as u32],
        controllers: result.controllers,
        seats,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoreboard::SeatRoundResult;
    use engine_common::{RenderColor, SpacewarsMatchMode};
    use scenario_spacewars::{PlayerId, SideId};

    #[test]
    fn seat_summaries_cover_four_seat_team_and_three_seat_ffa_across_stations() {
        let mut settings = Settings::default();
        settings
            .spacewars
            .apply_match_mode(SpacewarsMatchMode::TwoVsTwo);
        settings.spacewars.player_1_controller = SpacewarsController::Human;
        settings.spacewars.player_2_controller = SpacewarsController::Human;
        settings.spacewars.player_3_controller = SpacewarsController::Human;
        settings.spacewars.player_4_controller = SpacewarsController::ValueBot;
        let remote = [
            None,
            Some(RemoteSeatSpec {
                station: "Picade3".into(),
                controller: 0,
                bot: None,
            }),
            Some(RemoteSeatSpec {
                station: "Clock".into(),
                controller: 0,
                bot: Some(SpacewarsController::RecoveryBot),
            }),
            None,
        ];
        let summaries = build_seat_summaries("spacewars", &settings, "Picade1", &remote);
        assert_eq!(summaries.len(), 4);
        assert_eq!(summaries[0].station, "Picade1");
        assert_eq!(summaries[0].side, "Side 1");
        assert!(!summaries[0].is_bot);
        assert_eq!(summaries[1].station, "Picade3");
        assert_eq!(summaries[1].controller, "P1");
        assert!(!summaries[1].is_bot);
        assert_eq!(summaries[1].side, "Side 1");
        assert_eq!(summaries[2].station, "Clock");
        assert_eq!(summaries[2].controller, "Recovery v1");
        assert!(summaries[2].is_bot);
        assert_eq!(summaries[2].side, "Side 2");
        assert_eq!(
            remote[2].as_ref().unwrap().display_label(),
            "Clock · Recovery v1"
        );
        assert_eq!(summaries[3].station, "Picade1");
        assert!(summaries[3].is_bot);
        assert_eq!(summaries[3].side, "Side 2");

        settings
            .spacewars
            .apply_match_mode(SpacewarsMatchMode::ThreePlayerFfa);
        let ffa = build_seat_summaries("spacewars", &settings, "Picade1", &remote);
        assert_eq!(ffa.len(), 3);
        assert_eq!(ffa[0].side, "Player 1");
        assert_eq!(ffa[1].side, "Player 2");
        assert_eq!(ffa[2].side, "Player 3");
    }

    #[test]
    fn round_result_wire_preserves_team_and_four_player_outcomes() {
        let team = RoundResult {
            outcome: MatchOutcome::SideWinner(SideId::SIDE_2),
            elapsed: Duration::from_secs(125),
            planets: [1, 3],
            controllers: ["Human".into(), "Picade3 · P1".into()],
            seats: vec![
                SeatRoundResult {
                    seat: 0,
                    side: SideId::SIDE_1,
                    controller: "Human".into(),
                    planets: 1,
                    alive: false,
                    color: RenderColor::rgb(0.96, 0.27, 0.27),
                },
                SeatRoundResult {
                    seat: 2,
                    side: SideId::SIDE_2,
                    controller: "Clock · P1".into(),
                    planets: 3,
                    alive: true,
                    color: RenderColor::rgb(0.22, 0.88, 0.44),
                },
            ],
        };
        let wire = round_result_to_wire(team.clone());
        assert_eq!(wire.winner, None);
        assert_eq!(wire.winner_side, Some(1));
        assert_eq!(wire.seats.len(), 2);

        let ffa = RoundResult {
            outcome: MatchOutcome::Winner(PlayerId::PLAYER_4),
            elapsed: Duration::from_secs(90),
            planets: [0, 0],
            controllers: ["Human".into(), "Value bot v13".into()],
            seats: Vec::new(),
        };
        let ffa_wire = round_result_to_wire(ffa);
        assert_eq!(ffa_wire.winner, Some(3));
        assert_eq!(ffa_wire.winner_side, None);
    }
}
