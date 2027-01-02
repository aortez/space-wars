use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, Timelike};
use engine_agent::creature_brains::LiveCreatureDriver;
use engine_common::{
    Action, CreatureTask, RenderFrame, Scenario, Settings, StepResult, TickModel,
    brain_controls::BodyProfile,
};
use engine_rapier::world::polar::{
    PolarSensor,
    policy::{CreatureContext, CreatureObservation},
};
use scenario_clock::chess::Bird as ChessBird;
use scenario_clock::{
    ClockAction, ClockChessNetEvent, ClockConfig, ClockDate, ClockOfflineNetwork, ClockReading,
    ClockScenario, ClockState, DuckDeparture, DuckTraveler, RemoteChessVisit,
};

use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::creature_brain_host::{LiveBrainRoster, TankHistory, resolve_tank_roster};
use crate::input::ClientInput;
use crate::render::{FrameLayout, Viewport};
use crate::stations::clock::{Packet as ClockPacket, scarf_for_station};

#[cfg(test)]
mod arena_tests;
pub(super) mod benchmark;
#[cfg(test)]
mod capture;
#[cfg(test)]
mod chess_tests;
#[cfg(test)]
mod digit_surface_tests;
#[cfg(test)]
mod floor_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod lightning_tests;
#[cfg(test)]
mod meridiem_tests;
#[cfg(test)]
mod player_tests;
#[cfg(test)]
mod rain_tests;
#[cfg(test)]
mod theme_tests;
mod time_source;
#[cfg(test)]
mod unknown_time_tests;

pub(crate) use time_source::{DeviceTime, TimeSource};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "clock",
    launcher_category: crate::client_scenarios::LauncherCategory::Main(0),
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: true,
        pointer_input: false,
        player_zoom: false,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Pause: tap / Start / P/Esc. Settings are in its menu.\nNext Event: N / R shoulder / Picade top-right blue.\nDuck join/dismiss: D / North / Picade bottom-right blue.\nMove/paddle: arrows / joystick. Run: Shift / South (bottom).\nJump/swim: Space/Z / East (right). Down: dive up to 4s; release at surface to recover.\nPicade 2: bottom-left pink runs; middle yellow jumps/swims.\nJoining pad owns duck; keys=P1. Neutral floats/drifts.\nHold Jump to swim/catch ledges; fresh press to jump on land.\nHanging: release Jump, press again to climb; Down drops. Grip: 4s, refills on land.\nOff stops automatic events only. Pause freezes motion.",
    create,
};

pub(super) const LAUNCH_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "clock-launch",
    launcher_category: crate::client_scenarios::LauncherCategory::Extra,
    capabilities: ScenarioCapabilities {
        headless_benchmark: false,
        ..REGISTRATION.capabilities
    },
    controls_help: "Clock Launch: watch the canonical stranded spaceling assemble its elevated timber launch trestle on the live Clock floor, press two 11.25 kg workshop floorboards into propellant, clamp the tank onto its salvaged pod thruster, retreat clear, and launch straight past the digits out the top of the Clock.\nPause / menu: P / Esc / Start (trigger Rain, Color Cycle, or other live Clock events mid-build to watch it pause and resume). Duck join/dismiss: D. Restart: R.",
    create: create_launch,
};

pub(super) const CREWED_LAUNCH_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "clock-crewed-launch",
    launcher_category: crate::client_scenarios::LauncherCategory::Extra,
    capabilities: ScenarioCapabilities {
        headless_benchmark: false,
        ..REGISTRATION.capabilities
    },
    controls_help: "Clock Crewed Launch: watch the canonical 250.7 kg armored spaceling anchor its Field Foundry on the elevated 2.20 m Clock trestle, smelt a 45 kg heavy tank from a 75 kg alloy ingot, roll the 135 kg heavy booster over the blast shaft, clamp and fuel the tank with two 75 kg timber blocks, smelt and bolt a 45 kg StarshipCore atop the rocket, launch through the digits on the 14.4 kN Stage-1 burn, separate at burnout, and rocket out the top of the Clock in its unfolded starship.\nPause / menu: P / Esc / Start (trigger live Clock events mid-build to watch it pause and resume). Duck join/dismiss: D. Restart: R.",
    create: create_crewed_launch,
};

const CHESS_INVITE_TIMEOUT: Duration = Duration::from_secs(2);

struct PendingDuckCrossing {
    visit_id: u64,
    target: String,
    remaining_peers: Vec<String>,
    exited_right: bool,
    profile: engine_common::ClockDuckJumpProfile,
    scarf: u8,
}

struct PendingChessInvite {
    match_id: u64,
    duck_white: bool,
    actions: u16,
    target: String,
    remaining_peers: Vec<String>,
    retried_fresh: bool,
    sent_at: Instant,
}

struct LastRemoteChessMatch {
    peer: String,
    match_id: u64,
    duck_white: bool,
}

#[derive(Default)]
struct ClockStationBridge {
    link: crate::station_controls::Link,
    local_name: String,
    peers: Vec<String>,
    next_visit_id: u64,
    next_peer_cursor: usize,
    pending_outbound: Option<PendingDuckCrossing>,
    away_duck: Option<(u64, String)>,
    sent: u64,
    received: u64,
    returned: u64,
    refused: u64,
    chess_invite_nonce: u64,
    pending_chess_invite: Option<PendingChessInvite>,
    last_remote_chess: Option<LastRemoteChessMatch>,
    chess_invites_sent: u64,
    chess_invites_accepted: u64,
    chess_invites_refused: u64,
    chess_moves_sent: u64,
    chess_moves_received: u64,
    announced_active: bool,
}

impl ClockStationBridge {
    fn bind(&mut self, link: crate::station_controls::Link, state: &mut ClockState) {
        self.link = link;
        self.announced_active = false;
        self.poll(state);
    }

    fn send_chess_invite(
        &mut self,
        worker: &crate::stations::Worker,
        state: &ClockState,
        target: String,
        remaining_peers: Vec<String>,
        allow_resume: bool,
    ) {
        let resume = allow_resume
            .then(|| {
                let last = self.last_remote_chess.as_ref()?;
                if last.peer != target {
                    return None;
                }
                let current = state.chess().current()?;
                if current.seed() != last.match_id || current.game().outcome().is_some() {
                    return None;
                }
                let actions = u16::try_from(current.game().revision().actions).ok()?;
                (actions <= 600).then_some((last.match_id, last.duck_white, actions))
            })
            .flatten();
        let (match_id, duck_white, actions) = match resume {
            Some(existing) => existing,
            None => {
                self.chess_invite_nonce = self.chess_invite_nonce.wrapping_add(1);
                let (id, white) = state.chess().next_remote_proposal(self.chess_invite_nonce);
                (id, white, 0)
            }
        };
        worker.send_clock(
            target.clone(),
            ClockPacket::ChessInvite {
                match_id,
                duck_white,
                peer_is_crow: true,
                actions,
            },
        );
        self.pending_chess_invite = Some(PendingChessInvite {
            match_id,
            duck_white,
            actions,
            target,
            remaining_peers,
            retried_fresh: !allow_resume,
            sent_at: Instant::now(),
        });
        self.chess_invites_sent += 1;
    }

    fn advance_or_fallback_chess_invite(
        &mut self,
        worker: &crate::stations::Worker,
        state: &mut ClockState,
        mut pending: PendingChessInvite,
    ) {
        while let Some(next_peer) = pending.remaining_peers.pop() {
            if self.peers.contains(&next_peer) {
                self.send_chess_invite(worker, state, next_peer, pending.remaining_peers, true);
                return;
            }
        }
        state.clear_pending_chess_invite();
        let _ = state.admit_chess_visit();
    }

    fn poll(&mut self, state: &mut ClockState) {
        let link = self.link.clone();
        let session = link.0.borrow();
        let Some(worker) = session.as_ref().filter(|w| !w.stopped()) else {
            self.announced_active = false;
            self.peers.clear();
            self.pending_outbound = None;
            self.away_duck = None;
            state.set_has_clock_peers(false);
            if state.chess_remote_role().is_some()
                && let Some(match_id) = state.chess_active_match_id()
            {
                state.pack_remote_chess(match_id);
            }
            if self.pending_chess_invite.take().is_some() {
                state.clear_pending_chess_invite();
                let _ = state.admit_chess_visit();
            }
            return;
        };
        if !self.announced_active {
            worker.set_clock_active(true);
            self.announced_active = true;
        }
        let view = worker.snapshot();
        self.local_name = view.name;
        self.peers = view.clock_peers;
        state.set_has_clock_peers(!self.peers.is_empty());
        if let Some((_, peer)) = &self.away_duck
            && !self.peers.contains(peer)
        {
            self.away_duck = None;
        }
        if let Some(pending) = &self.pending_outbound
            && !self.peers.contains(&pending.target)
        {
            self.pending_outbound = None;
        }
        if let Some(role) = state.chess_remote_role()
            && !self.peers.contains(&role.peer)
            && let Some(match_id) = state.chess_active_match_id()
        {
            state.pack_remote_chess(match_id);
        }
        if let Some(pending) = self.pending_chess_invite.take() {
            if !self.peers.contains(&pending.target)
                || pending.sent_at.elapsed() >= CHESS_INVITE_TIMEOUT
            {
                self.advance_or_fallback_chess_invite(worker, state, pending);
            } else {
                self.pending_chess_invite = Some(pending);
            }
        }

        // 1. Handle incoming Clock packets from connected Clock peers.
        for (from, packet) in worker.drain_clock_inbox() {
            match packet {
                ClockPacket::DuckCross {
                    visit_id,
                    home,
                    returning,
                    exited_right,
                    profile,
                    scarf,
                } => {
                    let valid_origin = if returning {
                        !self.local_name.is_empty() && home == self.local_name
                    } else {
                        home == from
                    };
                    let accepted = valid_origin
                        && state.admit_visiting_duck(DuckTraveler {
                            visit_id,
                            home,
                            from: from.clone(),
                            returning,
                            exited_right,
                            profile: profile.into(),
                            scarf,
                        });
                    worker.send_clock(from, ClockPacket::DuckReply { visit_id, accepted });
                    if accepted {
                        if returning {
                            self.returned += 1;
                            if self
                                .away_duck
                                .as_ref()
                                .is_some_and(|(id, _)| *id == visit_id)
                            {
                                self.away_duck = None;
                            }
                        } else {
                            self.received += 1;
                        }
                    }
                }
                ClockPacket::DuckReply { visit_id, accepted } => {
                    if let Some(mut pending) = self.pending_outbound.take() {
                        if pending.visit_id != visit_id {
                            self.pending_outbound = Some(pending);
                        } else if accepted {
                            self.away_duck = Some((visit_id, pending.target));
                        } else {
                            self.refused += 1;
                            // Try the next active Clock peer in a 3-station session if available.
                            while let Some(next_peer) = pending.remaining_peers.pop() {
                                if self.peers.contains(&next_peer) {
                                    worker.send_clock(
                                        next_peer.clone(),
                                        ClockPacket::DuckCross {
                                            visit_id,
                                            home: self.local_name.clone(),
                                            returning: false,
                                            exited_right: pending.exited_right,
                                            profile: pending.profile.into(),
                                            scarf: pending.scarf,
                                        },
                                    );
                                    pending.target = next_peer;
                                    self.pending_outbound = Some(pending);
                                    break;
                                }
                            }
                        }
                    }
                }
                ClockPacket::DuckDone { visit_id } => {
                    if self
                        .away_duck
                        .as_ref()
                        .is_some_and(|(id, _)| *id == visit_id)
                    {
                        self.away_duck = None;
                    }
                }
                ClockPacket::ChessInvite {
                    match_id,
                    duck_white,
                    peer_is_crow,
                    actions,
                } => {
                    let mut yield_to_peer = true;
                    if let Some(pending) = &self.pending_chess_invite {
                        if pending.target != from
                            || (!self.local_name.is_empty() && self.local_name < from)
                        {
                            yield_to_peer = false;
                        } else {
                            self.pending_chess_invite = None;
                            state.clear_pending_chess_invite();
                        }
                    }
                    let local_bird = if peer_is_crow {
                        ChessBird::Crow
                    } else {
                        ChessBird::Duck
                    };
                    let accepted = yield_to_peer
                        && state.admit_remote_chess_visit(RemoteChessVisit {
                            match_id,
                            duck_white,
                            expected_actions: u32::from(actions),
                            local_bird,
                            peer: from.clone(),
                            peer_scarf: scarf_for_station(&from),
                            require_enabled: true,
                        });
                    worker.send_clock(from.clone(), ClockPacket::ChessReply { match_id, accepted });
                    if accepted {
                        self.last_remote_chess = Some(LastRemoteChessMatch {
                            peer: from,
                            match_id,
                            duck_white,
                        });
                        self.chess_invites_accepted += 1;
                    } else {
                        self.chess_invites_refused += 1;
                    }
                }
                ClockPacket::ChessReply { match_id, accepted } => {
                    if let Some(pending) = self.pending_chess_invite.take() {
                        if pending.match_id != match_id || pending.target != from {
                            self.pending_chess_invite = Some(pending);
                        } else if accepted {
                            let admitted = state.admit_remote_chess_visit(RemoteChessVisit {
                                match_id,
                                duck_white: pending.duck_white,
                                expected_actions: u32::from(pending.actions),
                                local_bird: ChessBird::Duck,
                                peer: pending.target.clone(),
                                peer_scarf: scarf_for_station(&pending.target),
                                require_enabled: false,
                            });
                            if admitted {
                                self.last_remote_chess = Some(LastRemoteChessMatch {
                                    peer: pending.target,
                                    match_id,
                                    duck_white: pending.duck_white,
                                });
                                self.chess_invites_accepted += 1;
                            } else {
                                worker.send_clock(
                                    pending.target,
                                    ClockPacket::ChessPack { match_id },
                                );
                            }
                        } else {
                            self.chess_invites_refused += 1;
                            if pending.actions > 0
                                && !pending.retried_fresh
                                && self.peers.contains(&pending.target)
                            {
                                if self
                                    .last_remote_chess
                                    .as_ref()
                                    .is_some_and(|last| last.peer == pending.target)
                                {
                                    self.last_remote_chess = None;
                                }
                                self.send_chess_invite(
                                    worker,
                                    state,
                                    pending.target,
                                    pending.remaining_peers,
                                    false,
                                );
                            } else {
                                self.advance_or_fallback_chess_invite(worker, state, pending);
                            }
                        }
                    }
                }
                ClockPacket::ChessMove {
                    match_id,
                    actions,
                    action,
                } => {
                    if state
                        .chess_remote_role()
                        .is_some_and(|role| role.peer == from)
                        && state.deliver_remote_chess_move(match_id, actions, &action)
                    {
                        self.chess_moves_received += 1;
                    }
                }
                ClockPacket::ChessPack { match_id } => {
                    if state
                        .chess_remote_role()
                        .is_some_and(|role| role.peer == from)
                    {
                        state.pack_remote_chess(match_id);
                    }
                }
            }
        }

        // 2. Forward outbound duck crossings & early departures.
        for departure in state.take_duck_departures() {
            match departure {
                DuckDeparture::Exited {
                    exited_right,
                    profile,
                    visitor: None,
                } => {
                    if !self.peers.is_empty() && !self.local_name.is_empty() {
                        self.next_visit_id = self.next_visit_id.saturating_add(1).max(1);
                        let visit_id = self.next_visit_id;
                        let start = self.next_peer_cursor % self.peers.len();
                        self.next_peer_cursor = self.next_peer_cursor.wrapping_add(1);
                        let mut ordered: Vec<String> = (0..self.peers.len())
                            .map(|offset| self.peers[(start + offset) % self.peers.len()].clone())
                            .collect();
                        let target = ordered.remove(0);
                        ordered.reverse();
                        let scarf = scarf_for_station(&self.local_name);
                        worker.send_clock(
                            target.clone(),
                            ClockPacket::DuckCross {
                                visit_id,
                                home: self.local_name.clone(),
                                returning: false,
                                exited_right,
                                profile: profile.into(),
                                scarf,
                            },
                        );
                        self.pending_outbound = Some(PendingDuckCrossing {
                            visit_id,
                            target,
                            remaining_peers: ordered,
                            exited_right,
                            profile,
                            scarf,
                        });
                        self.sent += 1;
                    }
                }
                DuckDeparture::Exited {
                    exited_right,
                    profile,
                    visitor: Some(visitor),
                } => {
                    if !visitor.returning && self.peers.contains(&visitor.home) {
                        worker.send_clock(
                            visitor.home.clone(),
                            ClockPacket::DuckCross {
                                visit_id: visitor.visit_id,
                                home: visitor.home,
                                returning: true,
                                exited_right,
                                profile: profile.into(),
                                scarf: visitor.scarf,
                            },
                        );
                        self.sent += 1;
                    }
                }
                DuckDeparture::Ended { visitor } => {
                    if !visitor.returning && self.peers.contains(&visitor.home) {
                        worker.send_clock(
                            visitor.home,
                            ClockPacket::DuckDone {
                                visit_id: visitor.visit_id,
                            },
                        );
                    }
                }
            }
        }

        // 3. Forward outbound two-Clock birds' chess invites, moves and pack-ups.
        for event in state.take_chess_net_events() {
            match event {
                ClockChessNetEvent::InviteRequested => {
                    if self.pending_chess_invite.is_some() || state.chess_visit().is_some() {
                        continue;
                    }
                    if self.peers.is_empty() {
                        state.clear_pending_chess_invite();
                        let _ = state.admit_chess_visit();
                        continue;
                    }
                    let start = self.next_peer_cursor % self.peers.len();
                    self.next_peer_cursor = self.next_peer_cursor.wrapping_add(1);
                    let mut ordered: Vec<String> = (0..self.peers.len())
                        .map(|offset| self.peers[(start + offset) % self.peers.len()].clone())
                        .collect();
                    if let Some(last) = &self.last_remote_chess
                        && state.chess().current().is_some_and(|c| {
                            c.seed() == last.match_id && c.game().outcome().is_none()
                        })
                        && let Some(pos) = ordered.iter().position(|p| p == &last.peer)
                    {
                        let preferred = ordered.remove(pos);
                        ordered.insert(0, preferred);
                    }
                    let target = ordered.remove(0);
                    ordered.reverse();
                    self.send_chess_invite(worker, state, target, ordered, true);
                }
                ClockChessNetEvent::LocalMove {
                    peer,
                    match_id,
                    actions,
                    action,
                } => {
                    if self.peers.contains(&peer) {
                        worker.send_clock(
                            peer,
                            ClockPacket::ChessMove {
                                match_id,
                                actions,
                                action,
                            },
                        );
                        self.chess_moves_sent += 1;
                    }
                }
                ClockChessNetEvent::Pack { peer, match_id } => {
                    if self.peers.contains(&peer) {
                        worker.send_clock(peer, ClockPacket::ChessPack { match_id });
                    }
                }
            }
        }
    }

    fn shutdown(&mut self, state: &ClockState) {
        if let Some(worker) = self.link.0.borrow().as_ref() {
            if let Some(visitor) = state.duck_visitor()
                && !visitor.returning
                && self.peers.contains(&visitor.home)
            {
                worker.send_clock(
                    visitor.home.clone(),
                    ClockPacket::DuckDone {
                        visit_id: visitor.visit_id,
                    },
                );
            }
            if let Some(role) = state.chess_remote_role()
                && let Some(match_id) = state.chess_active_match_id()
                && self.peers.contains(&role.peer)
            {
                worker.send_clock(role.peer.clone(), ClockPacket::ChessPack { match_id });
            }
            if self.announced_active {
                worker.set_clock_active(false);
            }
        }
        self.announced_active = false;
    }

    fn diagnostics(&self, state: &ClockState) -> String {
        let visitor = state.duck_visitor();
        let chess_role = state.chess_remote_role();
        let chess_local_bird = match chess_role.map(|r| r.local_bird) {
            Some(ChessBird::Duck) => "duck",
            Some(ChessBird::Crow) => "crow",
            None => "none",
        };
        format!(
            concat!(
                "clock_peers={}\n",
                "clock_duck_visitor_home={}\n",
                "clock_duck_visitor_returning={}\n",
                "clock_duck_away={}\n",
                "clock_duck_sent={}\n",
                "clock_duck_received={}\n",
                "clock_duck_returned={}\n",
                "clock_duck_refused={}\n",
                "clock_chess_peer={}\n",
                "clock_chess_local_bird={}\n",
                "clock_chess_match_id={}\n",
                "clock_chess_invites_sent={}\n",
                "clock_chess_invites_accepted={}\n",
                "clock_chess_invites_refused={}\n",
                "clock_chess_moves_sent={}\n",
                "clock_chess_moves_received={}"
            ),
            self.peers.join(","),
            visitor.map_or("none", |v| v.home.as_str()),
            visitor.is_some_and(|v| v.returning),
            self.away_duck
                .as_ref()
                .map_or("none", |(_, peer)| peer.as_str()),
            self.sent,
            self.received,
            self.returned,
            self.refused,
            chess_role.map_or("none", |r| r.peer.as_str()),
            chess_local_bird,
            state.chess_active_match_id().unwrap_or(0),
            self.chess_invites_sent,
            self.chess_invites_accepted,
            self.chess_invites_refused,
            self.chess_moves_sent,
            self.chess_moves_received,
        )
    }
}

struct ClockDuckBrainHost {
    roster: Option<LiveBrainRoster>,
    override_spec: Option<String>,
    mode: engine_common::ClockDuckBrainMode,
    pending_mode: Option<engine_common::ClockDuckBrainMode>,
    library_dir_override: Option<std::path::PathBuf>,
    seed: u64,
    visit_index: u64,
    active: Option<usize>,
    sensor: Option<Arc<PolarSensor>>,
    obs: CreatureObservation,
    last_visit_tick: Option<u64>,
    decisions: u64,
}

impl ClockDuckBrainHost {
    #[cfg(test)]
    fn new(driver: LiveCreatureDriver) -> Self {
        Self::from_roster(LiveBrainRoster::single(driver), 0)
    }

    #[cfg(test)]
    fn from_roster(roster: LiveBrainRoster, seed: u64) -> Self {
        Self {
            roster: Some(roster),
            override_spec: None,
            mode: engine_common::ClockDuckBrainMode::Mix,
            pending_mode: None,
            library_dir_override: None,
            seed,
            visit_index: 0,
            active: None,
            sensor: None,
            obs: CreatureObservation::default(),
            last_visit_tick: None,
            decisions: 0,
        }
    }

    fn configured(
        override_spec: Option<String>,
        mode: engine_common::ClockDuckBrainMode,
        seed: u64,
        library_dir_override: Option<std::path::PathBuf>,
    ) -> Self {
        let roster = Self::resolve(
            library_dir_override.as_deref(),
            override_spec.as_deref(),
            mode,
        );
        Self {
            roster,
            override_spec,
            mode,
            pending_mode: None,
            library_dir_override,
            seed,
            visit_index: 0,
            active: None,
            sensor: None,
            obs: CreatureObservation::default(),
            last_visit_tick: None,
            decisions: 0,
        }
    }

    fn resolve(
        library_dir_override: Option<&std::path::Path>,
        override_spec: Option<&str>,
        mode: engine_common::ClockDuckBrainMode,
    ) -> Option<LiveBrainRoster> {
        let effective = override_spec.or_else(|| mode.roster_spec());
        if let Some(dir) = library_dir_override {
            crate::creature_brain_host::resolve_live_roster_with_dir(
                Some(dir),
                effective,
                None,
                CreatureTask::ClockDuck,
                BodyProfile::duck(),
            )
        } else {
            crate::creature_brain_host::resolve_live_roster(
                effective,
                crate::creature_brain_host::ENV_CLOCK_DUCK_BRAIN,
                CreatureTask::ClockDuck,
                BodyProfile::duck(),
            )
        }
    }

    fn set_mode(&mut self, mode: engine_common::ClockDuckBrainMode, visit_active: bool) {
        if mode == self.mode && self.pending_mode.is_none() {
            return;
        }
        if visit_active {
            self.pending_mode = Some(mode);
        } else {
            self.apply_mode(mode);
        }
    }

    fn apply_mode(&mut self, mode: engine_common::ClockDuckBrainMode) {
        self.pending_mode = None;
        self.mode = mode;
        self.active = None;
        self.sensor = None;
        self.roster = Self::resolve(
            self.library_dir_override.as_deref(),
            self.override_spec.as_deref(),
            mode,
        );
    }

    fn active_label(&self) -> &str {
        let Some(roster) = &self.roster else {
            return "scripted";
        };
        if let Some(idx) = self.active
            && let Some(driver) = roster.drivers().get(idx)
        {
            return driver.slug();
        }
        if self.last_visit_tick.is_some() {
            return "scripted";
        }
        roster
            .drivers()
            .first()
            .map_or("scripted", LiveCreatureDriver::slug)
    }

    fn configured_label(&self) -> String {
        if let Some(spec) = &self.override_spec {
            return spec.clone();
        }
        if self.roster.is_none() {
            return "scripted".into();
        }
        self.active_label().to_owned()
    }

    fn swap_brain(
        &mut self,
        state: &mut ClockState,
        spec: &str,
    ) -> Result<
        (
            spacewars_control::SceneActorController,
            Option<String>,
            Option<String>,
        ),
        super::SceneBrainError,
    > {
        let trimmed = spec.trim();
        let roster = if let Some(dir) = &self.library_dir_override {
            crate::creature_brain_host::resolve_explicit_roster_with_dir(
                Some(dir),
                trimmed,
                CreatureTask::ClockDuck,
                BodyProfile::duck(),
            )
            .map_err(super::SceneBrainError::InvalidRequest)?
        } else {
            crate::creature_brain_host::resolve_explicit_roster(
                trimmed,
                CreatureTask::ClockDuck,
                BodyProfile::duck(),
            )
            .map_err(super::SceneBrainError::InvalidRequest)?
        };
        // Clear any previous roster index before replacing `self.roster` so a
        // subsequent diagnostic read or human visit dismissal cannot index past
        // the new roster's bounds.
        self.active = None;
        self.last_visit_tick = None;
        self.override_spec = Some(trimmed.to_owned());
        self.pending_mode = None;
        self.sensor = None;
        self.roster = roster;

        if state.has_duck_visit() {
            if state.player_duck_session().is_some() {
                return Ok((
                    spacewars_control::SceneActorController::Human,
                    None,
                    Some(
                        "human currently controls clock.duck; new brain applies on next visit"
                            .into(),
                    ),
                ));
            }
            if let Some(roster) = &mut self.roster {
                roster.drivers_mut()[0].reset();
                let slug = roster.drivers()[0].slug().to_owned();
                self.active = Some(0);
                self.last_visit_tick = state.duck_visit_tick();
                state.claim_duck_for_brain();
                return Ok((
                    spacewars_control::SceneActorController::C3,
                    Some(slug),
                    Some("applied live to active duck visit".into()),
                ));
            }
            self.last_visit_tick = state.duck_visit_tick();
            state.release_duck_from_brain();
            return Ok((
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
                Some("released active duck visit to scripted controller".into()),
            ));
        }

        if let Some(roster) = &self.roster {
            let slug = roster.drivers()[0].slug().to_owned();
            Ok((
                spacewars_control::SceneActorController::C3,
                Some(slug),
                Some("configured for next duck visit".into()),
            ))
        } else {
            Ok((
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
                Some("configured scripted mode for next duck visit".into()),
            ))
        }
    }

    fn reconcile_visit_end(&mut self, state: &ClockState) {
        if state.has_duck_visit() {
            return;
        }
        if self.last_visit_tick.is_some() {
            if let Some(idx) = self.active.take()
                && let Some(roster) = &mut self.roster
                && let Some(driver) = roster.drivers_mut().get_mut(idx)
            {
                driver.reset();
            }
            self.last_visit_tick = None;
            self.sensor = None;
        }
        if let Some(pending) = self.pending_mode.take() {
            self.apply_mode(pending);
        }
    }

    fn update_with_goal(
        &mut self,
        state: &mut ClockState,
        goal_override: Option<engine_rapier::navigation::NavigationGoal>,
    ) -> bool {
        if !state.has_duck_visit() {
            self.reconcile_visit_end(state);
            return false;
        }
        if state.player_duck_session().is_some() {
            // Human took over this visit; stand aside cleanly.
            return false;
        }
        let Some(roster) = &mut self.roster else {
            return false;
        };
        let visit_tick = state.duck_visit_tick();
        let is_new_visit = self.last_visit_tick.is_none()
            || visit_tick
                .zip(self.last_visit_tick)
                .is_some_and(|(now, prev)| now < prev);
        if is_new_visit {
            if let Some(idx) = self.active.take()
                && let Some(driver) = roster.drivers_mut().get_mut(idx)
            {
                driver.reset();
            }
            self.sensor = None;
            self.active = roster.select_visit(self.seed, self.visit_index);
            self.visit_index = self.visit_index.wrapping_add(1);
            if let Some(idx) = self.active
                && let Some(driver) = roster.drivers_mut().get_mut(idx)
            {
                driver.reset();
            }
        }
        self.last_visit_tick = visit_tick;
        let Some(active_idx) = self.active else {
            // Scripted slot in `"mix"` mode: let the native Careful/Flowing duck run.
            return false;
        };
        if active_idx >= roster.drivers().len() {
            self.active = None;
            return false;
        }
        if !state.duck_brain_controls_active() {
            state.claim_duck_for_brain();
        }
        if !state.duck_brain_controls_active() {
            return false;
        }
        if self.sensor.is_none() {
            self.sensor = state.duck_polar_sensor_shared().ok();
        }
        let (Some(sensor), Some(goal)) = (
            &self.sensor,
            goal_override.or_else(|| state.duck_live_goal()),
        ) else {
            return true;
        };
        let driver = &mut roster.drivers_mut()[active_idx];
        let prev = driver.last_controls();
        let remaining_seconds = state.duck_remaining_seconds().unwrap_or_else(|| {
            scenario_clock::duck_training::VISIT_TICKS.saturating_sub(visit_tick.unwrap_or(0))
                as f32
                / 60.0
        });
        let context = CreatureContext {
            goal,
            remaining_seconds,
            previous_move: f32::from(prev.move_milli) / 1000.0,
            previous_jump: prev.jump,
            previous_run: prev.run,
            previous_dive: prev.dive,
        };
        if state
            .duck_polar_observation_into(sensor, context, &mut self.obs)
            .is_ok()
        {
            let controls = driver.decide(&self.obs);
            if state.set_brain_duck_controls(controls) {
                self.decisions += 1;
            }
        }
        true
    }
}

struct ClockCrowBrainHost {
    roster: Option<LiveBrainRoster>,
    override_spec: Option<String>,
    mode: engine_common::ClockCrowBrainMode,
    pending_mode: Option<engine_common::ClockCrowBrainMode>,
    library_dir_override: Option<std::path::PathBuf>,
    seed: u64,
    visit_index: u64,
    active_base: Option<usize>,
    /// Per-flock-member driver clones so multi-bird flocks run distinct island
    /// brains (or independent clones of one brain) with isolated C3 memory.
    member_drivers: [Option<LiveCreatureDriver>; engine_common::CLOCK_MAX_CROWS],
    /// Per-member overrides installed via indexed `scene brain clock.crow:<m>`.
    /// `None` defers to the shared roster; `Some(Some(d))` pins that member to
    /// `d`; `Some(None)` clears a member's C3 pin.
    member_overrides: [Option<Option<LiveCreatureDriver>>; engine_common::CLOCK_MAX_CROWS],
    sensor: Option<Arc<PolarSensor>>,
    obs: CreatureObservation,
    last_visit_id: Option<u64>,
    decisions: u64,
}

impl ClockCrowBrainHost {
    #[cfg(test)]
    fn new(driver: LiveCreatureDriver) -> Self {
        Self::from_roster(LiveBrainRoster::single(driver), 0)
    }

    #[cfg(test)]
    fn from_roster(roster: LiveBrainRoster, seed: u64) -> Self {
        Self {
            roster: Some(roster),
            override_spec: None,
            mode: engine_common::ClockCrowBrainMode::Mix,
            pending_mode: None,
            library_dir_override: None,
            seed,
            visit_index: 0,
            active_base: None,
            member_drivers: [const { None }; engine_common::CLOCK_MAX_CROWS],
            member_overrides: [const { None }; engine_common::CLOCK_MAX_CROWS],
            sensor: None,
            obs: CreatureObservation::default(),
            last_visit_id: None,
            decisions: 0,
        }
    }

    fn configured(
        override_spec: Option<String>,
        mode: engine_common::ClockCrowBrainMode,
        seed: u64,
        library_dir_override: Option<std::path::PathBuf>,
    ) -> Self {
        let roster = Self::resolve(
            library_dir_override.as_deref(),
            override_spec.as_deref(),
            mode,
        );
        Self {
            roster,
            override_spec,
            mode,
            pending_mode: None,
            library_dir_override,
            seed,
            visit_index: 0,
            active_base: None,
            member_drivers: [const { None }; engine_common::CLOCK_MAX_CROWS],
            member_overrides: [const { None }; engine_common::CLOCK_MAX_CROWS],
            sensor: None,
            obs: CreatureObservation::default(),
            last_visit_id: None,
            decisions: 0,
        }
    }

    fn resolve(
        library_dir_override: Option<&std::path::Path>,
        override_spec: Option<&str>,
        mode: engine_common::ClockCrowBrainMode,
    ) -> Option<LiveBrainRoster> {
        let effective = override_spec.or_else(|| mode.roster_spec());
        if let Some(dir) = library_dir_override {
            crate::creature_brain_host::resolve_live_roster_with_dir(
                Some(dir),
                effective,
                None,
                CreatureTask::ClockCrow,
                BodyProfile::crow(),
            )
        } else {
            crate::creature_brain_host::resolve_live_roster(
                effective,
                crate::creature_brain_host::ENV_CLOCK_CROW_BRAIN,
                CreatureTask::ClockCrow,
                BodyProfile::crow(),
            )
        }
    }

    fn set_mode(&mut self, mode: engine_common::ClockCrowBrainMode, visit_active: bool) {
        if mode == self.mode && self.pending_mode.is_none() {
            return;
        }
        if visit_active {
            self.pending_mode = Some(mode);
        } else {
            self.apply_mode(mode);
        }
    }

    fn apply_mode(&mut self, mode: engine_common::ClockCrowBrainMode) {
        self.pending_mode = None;
        self.mode = mode;
        self.active_base = None;
        self.member_drivers = [const { None }; engine_common::CLOCK_MAX_CROWS];
        self.sensor = None;
        self.roster = Self::resolve(
            self.library_dir_override.as_deref(),
            self.override_spec.as_deref(),
            mode,
        );
    }

    fn active_label(&self) -> String {
        let slugs: Vec<&str> = self
            .member_drivers
            .iter()
            .flatten()
            .map(LiveCreatureDriver::slug)
            .collect();
        if !slugs.is_empty() {
            return slugs.join(",");
        }
        let Some(roster) = &self.roster else {
            return "scripted".into();
        };
        if self.last_visit_id.is_some() {
            return "scripted".into();
        }
        roster
            .drivers()
            .first()
            .map_or_else(|| "scripted".into(), |d| d.slug().to_owned())
    }

    fn configured_label(&self) -> String {
        if let Some(spec) = &self.override_spec {
            return spec.clone();
        }
        if self.roster.is_none() {
            return "scripted".into();
        }
        self.active_label()
    }

    fn swap_brain(
        &mut self,
        state: &mut ClockState,
        member: Option<usize>,
        spec: &str,
    ) -> Result<
        (
            spacewars_control::SceneActorController,
            Option<String>,
            Option<String>,
        ),
        super::SceneBrainError,
    > {
        let trimmed = spec.trim();
        if let Some(member_idx) = member {
            if member_idx >= engine_common::CLOCK_MAX_CROWS {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "crow member {member_idx} out of range (max {})",
                    engine_common::CLOCK_MAX_CROWS - 1
                )));
            }
            let driver = if let Some(dir) = &self.library_dir_override {
                crate::creature_brain_host::resolve_explicit_driver_with_dir(
                    Some(dir),
                    trimmed,
                    Some(CreatureTask::ClockCrow),
                    BodyProfile::crow(),
                )
                .map_err(super::SceneBrainError::InvalidRequest)?
            } else {
                crate::creature_brain_host::resolve_explicit_driver(
                    trimmed,
                    Some(CreatureTask::ClockCrow),
                    BodyProfile::crow(),
                )
                .map_err(super::SceneBrainError::InvalidRequest)?
            };
            if state.has_crow_visit() && state.player_crow_session().is_none() {
                let active_members = state.crow_visit_members();
                if !active_members.contains(&member_idx) {
                    return Err(super::SceneBrainError::InvalidRequest(format!(
                        "clock.crow:{member_idx} is not currently active in this visit"
                    )));
                }
                if state.crow_brain_controls_active() {
                    let Some(mut driver) = driver else {
                        return Err(super::SceneBrainError::ActionUnavailable(
                            "cannot switch an individual crow to scripted mid-visit while the neural flock is active; use clock.crow scripted to schedule scripted mode for the next visit"
                                .into(),
                        ));
                    };
                    driver.reset();
                    let slug = driver.slug().to_owned();
                    self.pending_mode = None;
                    self.member_overrides[member_idx] = Some(Some(driver.clone()));
                    self.member_drivers[member_idx] = Some(driver);
                    return Ok((
                        spacewars_control::SceneActorController::C3,
                        Some(slug),
                        Some(format!("applied live in-place to clock.crow:{member_idx}")),
                    ));
                }
                if driver.is_some() {
                    return Err(super::SceneBrainError::ActionUnavailable(
                        "cannot switch an individual crow to C3 mid-visit while the flock is in scripted mode without respawning the flock; configure before the visit or target clock.crow"
                            .into(),
                    ));
                }
                self.pending_mode = None;
                self.member_overrides[member_idx] = Some(None);
                return Ok((
                    spacewars_control::SceneActorController::Scripted,
                    Some("scripted".into()),
                    Some(format!("clock.crow:{member_idx} remains scripted")),
                ));
            }
            // No active automatic crow visit (or human player crow owns it):
            // store a per-member override without clobbering the shared roster.
            self.pending_mode = None;
            let reply = if state.player_crow_session().is_some() {
                (
                    spacewars_control::SceneActorController::Human,
                    None,
                    Some(format!(
                        "human currently controls crow; configured clock.crow:{member_idx} for next visit"
                    )),
                )
            } else if let Some(ref d) = driver {
                (
                    spacewars_control::SceneActorController::C3,
                    Some(d.slug().to_owned()),
                    Some(format!("configured clock.crow:{member_idx} for next visit")),
                )
            } else {
                (
                    spacewars_control::SceneActorController::Scripted,
                    Some("scripted".into()),
                    Some(format!(
                        "configured clock.crow:{member_idx} as scripted for next visit"
                    )),
                )
            };
            self.member_overrides[member_idx] = Some(driver);
            return Ok(reply);
        }

        let roster = if let Some(dir) = &self.library_dir_override {
            crate::creature_brain_host::resolve_explicit_roster_with_dir(
                Some(dir),
                trimmed,
                CreatureTask::ClockCrow,
                BodyProfile::crow(),
            )
            .map_err(super::SceneBrainError::InvalidRequest)?
        } else {
            crate::creature_brain_host::resolve_explicit_roster(
                trimmed,
                CreatureTask::ClockCrow,
                BodyProfile::crow(),
            )
            .map_err(super::SceneBrainError::InvalidRequest)?
        };
        self.override_spec = Some(trimmed.to_owned());
        self.pending_mode = None;
        self.member_overrides = [const { None }; engine_common::CLOCK_MAX_CROWS];
        self.sensor = None;
        self.roster = roster;

        if state.has_crow_visit() {
            if state.player_crow_session().is_some() {
                return Ok((
                    spacewars_control::SceneActorController::Human,
                    None,
                    Some("human currently controls crow; configured flock for next visit".into()),
                ));
            }
            if state.crow_brain_controls_active() {
                if let Some(roster) = &self.roster {
                    let drivers = roster.drivers();
                    self.member_drivers = [const { None }; engine_common::CLOCK_MAX_CROWS];
                    for (slot_idx, m) in state.crow_visit_members().into_iter().enumerate() {
                        if m < self.member_drivers.len() {
                            let mut cloned = drivers[slot_idx % drivers.len()].clone();
                            cloned.reset();
                            self.member_drivers[m] = Some(cloned);
                        }
                    }
                    self.active_base = Some(0);
                    self.last_visit_id = state.crow_visit_id();
                    return Ok((
                        spacewars_control::SceneActorController::C3,
                        Some(self.active_label()),
                        Some("applied live in-place to active crow visit".into()),
                    ));
                }
                // Live neural flock stays driven until exit; report actual live controller.
                let live_slugs: Vec<&str> = self
                    .member_drivers
                    .iter()
                    .flatten()
                    .map(LiveCreatureDriver::slug)
                    .collect();
                let live_label = if live_slugs.is_empty() {
                    None
                } else {
                    Some(live_slugs.join(","))
                };
                return Ok((
                    spacewars_control::SceneActorController::C3,
                    live_label,
                    Some(
                        "scheduled scripted mode for next crow visit; active neural flock finishes current visit"
                            .into(),
                    ),
                ));
            }
            // Active scripted flock: do not respawn/teleport live birds mid-visit;
            // report actual current controller and apply on the next visit.
            self.active_base = None;
            self.member_drivers = [const { None }; engine_common::CLOCK_MAX_CROWS];
            let note = if self.roster.is_some() {
                "configured C3 roster for next crow visit; active scripted flock continues unchanged"
            } else {
                "configured scripted mode"
            };
            return Ok((
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
                Some(note.into()),
            ));
        }

        self.active_base = None;
        self.member_drivers = [const { None }; engine_common::CLOCK_MAX_CROWS];
        self.last_visit_id = None;
        if let Some(roster) = &self.roster {
            let slug = roster.drivers()[0].slug().to_owned();
            Ok((
                spacewars_control::SceneActorController::C3,
                Some(slug),
                Some("configured for next crow visit".into()),
            ))
        } else {
            Ok((
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
                Some("configured scripted mode for next crow visit".into()),
            ))
        }
    }

    fn reconcile_visit_end(&mut self, state: &ClockState) {
        if state.has_crow_visit() {
            return;
        }
        if self.last_visit_id.is_some() {
            self.active_base = None;
            self.member_drivers = [const { None }; engine_common::CLOCK_MAX_CROWS];
            self.last_visit_id = None;
            self.sensor = None;
        }
        if let Some(pending) = self.pending_mode.take() {
            self.apply_mode(pending);
        }
    }

    fn update_with_goals(
        &mut self,
        state: &mut ClockState,
        goal_overrides: &[Option<(scenario_clock::crow_training::StageKind, engine_core::Vec2)>;
             engine_common::CLOCK_MAX_CROWS],
    ) -> [bool; engine_common::CLOCK_MAX_CROWS] {
        let mut driven = [false; engine_common::CLOCK_MAX_CROWS];
        if !state.has_crow_visit() {
            self.reconcile_visit_end(state);
            return driven;
        }
        if state.player_crow_session().is_some() {
            return driven;
        }
        let visit_id = state.crow_visit_id();
        let is_new_visit = self.last_visit_id != visit_id;
        if is_new_visit {
            self.member_drivers = [const { None }; engine_common::CLOCK_MAX_CROWS];
            self.sensor = None;
            self.last_visit_id = visit_id;
            let active_members = state.crow_visit_members();
            let base = if let Some(roster) = &self.roster {
                let picked = roster.select_visit(self.seed, self.visit_index);
                self.visit_index = self.visit_index.wrapping_add(1);
                picked
            } else {
                None
            };
            self.active_base = base;
            if let Some(base) = base
                && let Some(roster) = &self.roster
            {
                let drivers = roster.drivers();
                for (slot_idx, member) in active_members.iter().copied().enumerate() {
                    if member < self.member_drivers.len() {
                        let mut chosen = self.member_overrides[member]
                            .as_ref()
                            .and_then(|opt| opt.as_ref())
                            .cloned()
                            .unwrap_or_else(|| drivers[(base + slot_idx) % drivers.len()].clone());
                        chosen.reset();
                        self.member_drivers[member] = Some(chosen);
                    }
                }
            } else if !active_members.is_empty()
                && active_members.iter().all(|&m| {
                    m < self.member_overrides.len()
                        && matches!(self.member_overrides[m], Some(Some(_)))
                })
            {
                // Only enter neural flock physics when every active member has
                // an explicit C3 override, so unaffected siblings are never
                // silently converted.
                for member in active_members {
                    if let Some(Some(driver)) = &self.member_overrides[member] {
                        let mut cloned = driver.clone();
                        cloned.reset();
                        self.member_drivers[member] = Some(cloned);
                    }
                }
            }
        }
        if self.active_base.is_none() && self.member_drivers.iter().all(Option::is_none) {
            // Scripted slot in `"mix"` mode: let the native scripted crow run.
            return driven;
        }
        if !state.crow_brain_controls_active() {
            state.claim_crow_visit_for_brain();
        }
        if !state.crow_brain_controls_active() {
            return driven;
        }
        if self.sensor.is_none() {
            self.sensor = state.crow_polar_sensor_shared().ok();
        }
        let Some(sensor) = &self.sensor else {
            return driven;
        };
        let active_members = state.crow_visit_members();
        for member in active_members {
            let Some(driver) = self.member_drivers.get_mut(member).and_then(Option::as_mut) else {
                continue;
            };
            driven[member] = true;
            let prev = driver.last_crow_controls();
            let goal_override = goal_overrides.get(member).copied().flatten();
            if state
                .crow_polar_observation_with_goal_into(
                    member,
                    sensor,
                    prev,
                    goal_override,
                    &mut self.obs,
                )
                .is_ok()
            {
                let controls = driver.decide_crow(&self.obs);
                if state.set_brain_crow_controls(member, controls) {
                    self.decisions += 1;
                }
            }
        }
        driven
    }
}

struct ClockTankBrainHost {
    roster: Option<LiveBrainRoster>,
    override_spec: Option<String>,
    mode: engine_common::ClockTankBrainMode,
    pending_mode: Option<engine_common::ClockTankBrainMode>,
    library_dir_override: Option<std::path::PathBuf>,
    seed: u64,
    visit_index: u64,
    seat_drivers: [Option<LiveCreatureDriver>; 2],
    /// Per-seat overrides installed via indexed `scene brain clock.tank:<slot>`.
    /// `None` defers to the shared roster; `Some(Some(d))` pins that seat to
    /// `d`; `Some(None)` pins that seat to scripted AI.
    seat_overrides: [Option<Option<LiveCreatureDriver>>; 2],
    history: [TankHistory; 2],
    event_tick: u64,
    sensor: Option<Arc<PolarSensor>>,
    obs: CreatureObservation,
    last_event_seed: Option<u64>,
    decisions: u64,
}

impl ClockTankBrainHost {
    #[cfg(test)]
    fn new(driver: LiveCreatureDriver) -> Self {
        Self::from_roster(LiveBrainRoster::single(driver), 0)
    }

    #[cfg(test)]
    fn from_roster(roster: LiveBrainRoster, seed: u64) -> Self {
        Self {
            roster: Some(roster),
            override_spec: None,
            mode: engine_common::ClockTankBrainMode::Mix,
            pending_mode: None,
            library_dir_override: None,
            seed,
            visit_index: 0,
            seat_drivers: [None, None],
            seat_overrides: [None, None],
            history: Default::default(),
            event_tick: 0,
            sensor: None,
            obs: CreatureObservation::default(),
            last_event_seed: None,
            decisions: 0,
        }
    }

    fn configured(
        override_spec: Option<String>,
        mode: engine_common::ClockTankBrainMode,
        seed: u64,
        library_dir_override: Option<std::path::PathBuf>,
    ) -> Self {
        let roster = resolve_tank_roster(
            library_dir_override.as_deref(),
            override_spec.as_deref(),
            mode,
        );
        Self {
            roster,
            override_spec,
            mode,
            pending_mode: None,
            library_dir_override,
            seed,
            visit_index: 0,
            seat_drivers: [None, None],
            seat_overrides: [None, None],
            history: Default::default(),
            event_tick: 0,
            sensor: None,
            obs: CreatureObservation::default(),
            last_event_seed: None,
            decisions: 0,
        }
    }

    fn set_mode(&mut self, mode: engine_common::ClockTankBrainMode, event_active: bool) {
        if mode == self.mode && self.pending_mode.is_none() {
            return;
        }
        if event_active {
            self.pending_mode = Some(mode);
        } else {
            self.apply_mode(mode);
        }
    }

    fn apply_mode(&mut self, mode: engine_common::ClockTankBrainMode) {
        self.pending_mode = None;
        self.mode = mode;
        self.seat_drivers = [None, None];
        self.history = Default::default();
        self.event_tick = 0;
        self.sensor = None;
        self.roster = resolve_tank_roster(
            self.library_dir_override.as_deref(),
            self.override_spec.as_deref(),
            mode,
        );
    }

    fn active_label(&self) -> String {
        if self.last_event_seed.is_some() {
            let labels: Vec<&str> = self
                .seat_drivers
                .iter()
                .map(|slot| slot.as_ref().map_or("scripted", LiveCreatureDriver::slug))
                .collect();
            return labels.join(",");
        }
        if self.seat_overrides.iter().any(Option::is_some) {
            let fallback = self
                .roster
                .as_ref()
                .and_then(|r| r.drivers().first())
                .map_or("scripted", LiveCreatureDriver::slug);
            let labels: Vec<&str> = self
                .seat_overrides
                .iter()
                .map(|ov| match ov {
                    Some(Some(d)) => d.slug(),
                    Some(None) => "scripted",
                    None => fallback,
                })
                .collect();
            return labels.join(",");
        }
        let Some(roster) = &self.roster else {
            return "scripted".into();
        };
        roster
            .drivers()
            .first()
            .map_or_else(|| "scripted".into(), |d| d.slug().to_owned())
    }

    fn configured_label(&self) -> String {
        if self.seat_overrides.iter().any(Option::is_some) {
            return self.active_label();
        }
        if let Some(spec) = &self.override_spec {
            return spec.clone();
        }
        if self.roster.is_none() {
            return "scripted".into();
        }
        self.active_label()
    }

    fn swap_brain(
        &mut self,
        state: &mut ClockState,
        slot: Option<usize>,
        spec: &str,
    ) -> Result<
        (
            spacewars_control::SceneActorController,
            Option<String>,
            Option<String>,
        ),
        super::SceneBrainError,
    > {
        let trimmed = spec.trim();
        if let Some(slot_idx) = slot {
            if slot_idx >= 2 {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "tank slot {slot_idx} out of range (expected 0 or 1)"
                )));
            }
            let driver = if let Some(dir) = &self.library_dir_override {
                crate::creature_brain_host::resolve_explicit_driver_with_dir(
                    Some(dir),
                    trimmed,
                    Some(CreatureTask::ClockTank),
                    BodyProfile::tank(),
                )
                .map_err(super::SceneBrainError::InvalidRequest)?
            } else {
                crate::creature_brain_host::resolve_explicit_driver(
                    trimmed,
                    Some(CreatureTask::ClockTank),
                    BodyProfile::tank(),
                )
                .map_err(super::SceneBrainError::InvalidRequest)?
            };
            self.pending_mode = None;
            self.seat_overrides[slot_idx] = Some(driver.clone());
            if state.has_tanks_event() {
                self.last_event_seed = state.tanks_event_seed();
                if let Some(mut driver) = driver {
                    driver.reset();
                    let slug = driver.slug().to_owned();
                    self.seat_drivers[slot_idx] = Some(driver);
                    state.set_brain_tank_controls(
                        slot_idx,
                        Some(engine_common::brain_controls::TankControls::default()),
                    );
                    return Ok((
                        spacewars_control::SceneActorController::C3,
                        Some(slug),
                        Some(format!("applied live to clock.tank:{slot_idx}")),
                    ));
                }
                self.seat_drivers[slot_idx] = None;
                state.set_brain_tank_controls(slot_idx, None);
                return Ok((
                    spacewars_control::SceneActorController::Scripted,
                    Some("scripted".into()),
                    Some(format!("released clock.tank:{slot_idx} to scripted AI")),
                ));
            }
            if let Some(driver) = driver {
                let slug = driver.slug().to_owned();
                return Ok((
                    spacewars_control::SceneActorController::C3,
                    Some(slug),
                    Some(format!(
                        "configured clock.tank:{slot_idx} for next tanks event"
                    )),
                ));
            }
            return Ok((
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
                Some(format!(
                    "configured clock.tank:{slot_idx} as scripted for next tanks event"
                )),
            ));
        }

        let roster = if let Some(dir) = &self.library_dir_override {
            crate::creature_brain_host::resolve_explicit_roster_with_dir(
                Some(dir),
                trimmed,
                CreatureTask::ClockTank,
                BodyProfile::tank(),
            )
            .map_err(super::SceneBrainError::InvalidRequest)?
        } else {
            crate::creature_brain_host::resolve_explicit_roster(
                trimmed,
                CreatureTask::ClockTank,
                BodyProfile::tank(),
            )
            .map_err(super::SceneBrainError::InvalidRequest)?
        };
        self.override_spec = Some(trimmed.to_owned());
        self.pending_mode = None;
        self.seat_overrides = [None, None];
        self.sensor = None;
        self.roster = roster;

        if state.has_tanks_event() {
            self.last_event_seed = state.tanks_event_seed();
            if let Some(roster) = &self.roster {
                let drivers = roster.drivers();
                for s in 0..2 {
                    let mut cloned = drivers[s % drivers.len()].clone();
                    cloned.reset();
                    self.seat_drivers[s] = Some(cloned);
                    state.set_brain_tank_controls(
                        s,
                        Some(engine_common::brain_controls::TankControls::default()),
                    );
                }
                return Ok((
                    spacewars_control::SceneActorController::C3,
                    Some(self.active_label()),
                    Some("applied live to active tanks event".into()),
                ));
            }
            self.seat_drivers = [None, None];
            for s in 0..2 {
                state.set_brain_tank_controls(s, None);
            }
            return Ok((
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
                Some("released active tanks to scripted AI".into()),
            ));
        }

        self.seat_drivers = [None, None];
        self.last_event_seed = None;
        if let Some(roster) = &self.roster {
            let slug = roster.drivers()[0].slug().to_owned();
            Ok((
                spacewars_control::SceneActorController::C3,
                Some(slug),
                Some("configured for next tanks event".into()),
            ))
        } else {
            Ok((
                spacewars_control::SceneActorController::Scripted,
                Some("scripted".into()),
                Some("configured scripted mode for next tanks event".into()),
            ))
        }
    }

    fn reconcile_visit_end(&mut self, state: &ClockState) {
        if state.has_tanks_event() {
            return;
        }
        if self.last_event_seed.is_some() {
            self.seat_drivers = [None, None];
            self.history = Default::default();
            self.event_tick = 0;
            self.last_event_seed = None;
            self.sensor = None;
        }
        if let Some(pending) = self.pending_mode.take() {
            self.apply_mode(pending);
        }
    }

    fn update_with_orders(
        &mut self,
        state: &mut ClockState,
        orders: &[Option<(Option<engine_core::Vec2>, bool, Option<engine_core::Vec2>)>; 2],
    ) -> [bool; 2] {
        let mut driven = [false; 2];
        if !state.has_tanks_event() {
            self.reconcile_visit_end(state);
            return driven;
        }
        let event_seed = state.tanks_event_seed();
        if self.last_event_seed != event_seed {
            self.seat_drivers = [None, None];
            self.history = Default::default();
            self.event_tick = 0;
            self.sensor = None;
            self.last_event_seed = event_seed;
            for slot in 0..2 {
                let chosen = match &self.seat_overrides[slot] {
                    Some(pinned) => pinned.clone(),
                    None => self.roster.as_ref().and_then(|roster| {
                        let pick = roster.select_visit(self.seed, self.visit_index);
                        self.visit_index = self.visit_index.wrapping_add(1);
                        let drivers = roster.drivers();
                        pick.map(|idx| drivers[idx % drivers.len()].clone())
                    }),
                };
                if let Some(mut cloned) = chosen {
                    cloned.reset();
                    self.seat_drivers[slot] = Some(cloned);
                    state.set_brain_tank_controls(
                        slot,
                        Some(engine_common::brain_controls::TankControls::default()),
                    );
                } else {
                    state.set_brain_tank_controls(slot, None);
                }
            }
        }
        if !state.tanks_combat_active() || self.seat_drivers.iter().all(Option::is_none) {
            return driven;
        }
        self.event_tick = self.event_tick.saturating_add(1);
        if self.sensor.is_none() {
            self.sensor = state.tank_polar_sensor_shared().ok();
        }
        let Some(sensor) = &self.sensor else {
            return driven;
        };
        for slot in 0..2 {
            let Some(driver) = self.seat_drivers[slot].as_mut() else {
                continue;
            };
            driven[slot] = true;
            let (last_shot_ago, took_hit_ago) =
                self.history[slot].sample(self.event_tick, state.tank_combat_telemetry(slot));
            let prev = driver.last_tank_controls();
            let (move_goal, weapons_free, fire_point) = orders[slot].unwrap_or((None, true, None));
            if state
                .tank_polar_observation_with_orders_into(
                    slot,
                    sensor,
                    prev,
                    last_shot_ago,
                    took_hit_ago,
                    move_goal,
                    weapons_free,
                    fire_point,
                    &mut self.obs,
                )
                .is_ok()
            {
                let mut controls = driver.decide_tank(&self.obs);
                if !weapons_free {
                    controls.fire = false;
                }
                if state.set_brain_tank_controls(slot, Some(controls)) {
                    self.decisions += 1;
                }
            }
        }
        driven
    }
}

#[derive(Debug, Clone)]
enum ScriptedCrowOrder {
    Point {
        point: engine_core::Vec2,
        peck: bool,
        lease_id: u64,
        moving_target: bool,
        arrival_radius: f32,
        face_right: Option<bool>,
        emote: Option<(String, scenario_clock::ClockCrowEmote)>,
    },
    Exit(bool),
}

#[derive(Debug, Clone, Copy)]
struct ScriptedTankOrder {
    pos: engine_core::Vec2,
    muzzle: engine_core::Vec2,
    carried_velocity: engine_core::Vec2,
    elevation: f32,
    facing: f32,
    speed: f32,
    min_power: f32,
    max_power: f32,
    reload_ready: bool,
    move_goal: Option<engine_core::Vec2>,
    aim_target: Option<engine_core::Vec2>,
    weapons_free: bool,
    arrival: f32,
}

pub(crate) struct ClockClientScenario {
    pub(crate) state: ClockState,
    /// Whether the host's time may be shown.
    time: TimeSource,
    last_emitted: Cell<Option<ClockTime>>,
    benchmark: Option<benchmark::Driver>,
    stations: ClockStationBridge,
    duck_brain: Option<ClockDuckBrainHost>,
    crow_brain: Option<ClockCrowBrainHost>,
    tank_brain: Option<ClockTankBrainHost>,
    leases: crate::director::LeaseTable,
    scripted_duck_lease_claimed: bool,
    scripted_crow_lease_claimed: [bool; engine_common::CLOCK_MAX_CROWS],
    scripted_tank_lease_claimed: [bool; 2],
}

impl Drop for ClockClientScenario {
    fn drop(&mut self) {
        self.stations.shutdown(&self.state);
    }
}

/// What the Clock is told of the time on one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClockTime {
    Reading(ClockReading),
    /// The time's source can't vouch for the host's time, alongside read-only
    /// link state for the offline setup marquee (#1284).
    Unknown(ClockOfflineNetwork),
}

impl ClockTime {
    /// The host's time (converted into the device service's active IANA time
    /// zone when present), if its source vouches for it.
    fn now(source: &TimeSource) -> Self {
        if let TimeSource::Scripted(reading) = source {
            let reading = *reading.lock().unwrap();
            return reading.map_or(Self::Unknown(ClockOfflineNetwork::Unknown), Self::Reading);
        }
        let (usable, timezone, network) = source.reading_context();
        if usable {
            if let Some(zone) = timezone
                && let Some(reading) = clock_reading_for_zone(jiff::Timestamp::now(), &zone)
            {
                return Self::Reading(reading);
            }
            Self::Reading(local_clock_reading())
        } else {
            Self::Unknown(network)
        }
    }

    fn actions(self, previous: Option<Self>) -> Vec<Action> {
        match self {
            Self::Reading(reading) => vec![ClockAction::set_reading(reading)],
            Self::Unknown(network) => match previous {
                Some(Self::Unknown(_)) => vec![ClockAction::set_offline_network(network)],
                _ if network == ClockOfflineNetwork::Unknown => {
                    vec![ClockAction::set_time_unknown()]
                }
                _ => vec![
                    ClockAction::set_offline_network(network),
                    ClockAction::set_time_unknown(),
                ],
            },
        }
    }
}

impl ClockClientScenario {
    /// Tells the Clock the time, unless it already has it.
    fn actions_for(&self, time: ClockTime) -> Vec<Action> {
        let previous = self.last_emitted.replace(Some(time));
        if previous == Some(time) {
            Vec::new()
        } else {
            time.actions(previous)
        }
    }

    fn actions_for_now(&self) -> Vec<Action> {
        self.actions_for(ClockTime::now(&self.time))
    }

    fn resolve_clock_target(
        &self,
        lease: &crate::director::ActiveLease,
        ground_exit: bool,
        member_hint: Option<usize>,
        require_perch_support: bool,
    ) -> Option<engine_core::Vec2> {
        self.resolve_clock_target_spec(
            &lease.goal.target,
            Some(lease),
            ground_exit,
            member_hint,
            require_perch_support,
        )
    }

    fn resolve_clock_target_spec(
        &self,
        target: &spacewars_control::DirectorTarget,
        lease: Option<&crate::director::ActiveLease>,
        ground_exit: bool,
        member_hint: Option<usize>,
        require_perch_support: bool,
    ) -> Option<engine_core::Vec2> {
        use engine_core::Vec2;
        use spacewars_control::{DirectorExitSide, DirectorTarget};
        match target {
            DirectorTarget::Point { pos } => Some(Vec2::new(pos[0], pos[1])),
            DirectorTarget::Floor { x } => {
                if ground_exit {
                    self.state
                        .scene_navigation_ground_y_at(*x)
                        .map(|y| Vec2::new(*x, y + self.state.duck_body_radius().unwrap_or(1.4)))
                } else if require_perch_support {
                    self.state.scene_ground_y_at(*x).map(|y| Vec2::new(*x, y))
                } else {
                    self.state
                        .scene_navigation_ground_y_at(*x)
                        .map(|y| Vec2::new(*x, y))
                }
            }
            DirectorTarget::SelfPos => lease.and_then(|l| {
                member_hint
                    .and_then(|m| l.per_member_self_pos.get(&m).copied())
                    .or(l.latched_self_pos)
                    .map(|p| Vec2::new(p[0], p[1]))
            }),
            DirectorTarget::Digit { slot } => {
                let perches = self.state.scene_digit_perches(*slot);
                if !perches.is_empty() {
                    let mid = perches.len() / 2;
                    let idx = match member_hint {
                        Some(m) => (mid + m) % perches.len(),
                        None => mid,
                    };
                    return Some(perches[idx]);
                }
                if require_perch_support {
                    return None;
                }
                let bounds = self.state.scene_digit_bounds();
                let b = bounds.get(*slot)?;
                Some(Vec2::new(0.5 * (b[0] + b[2]), b[3]))
            }
            DirectorTarget::Exit { side } => {
                let [min_x, min_y, max_x, max_y] = self.state.scene_arena_bounds();
                let exit_right = match side {
                    DirectorExitSide::Left => false,
                    DirectorExitSide::Right => true,
                    DirectorExitSide::Auto => {
                        if ground_exit {
                            self.state.duck_exit_side_right().unwrap_or(true)
                        } else if let Some(member) = member_hint
                            && let Some((p, _, _, _)) = self.state.crow_scene_kinematics(member)
                        {
                            p[0] >= 0.0
                        } else {
                            true
                        }
                    }
                };
                // Place exit targets well past the doorway threshold (`+2 * radius`) and
                // outside the default arrival radius so both C3 and scripted actors walk
                // cleanly through the open exit instead of braking on the doorframe.
                let x = if exit_right { max_x + 8.0 } else { min_x - 8.0 };
                let y = if ground_exit {
                    self.state
                        .duck_exit_door_y()
                        .map(|door_y| door_y + self.state.duck_body_radius().unwrap_or(1.4))
                        .unwrap_or(min_y + 1.0)
                } else {
                    0.5 * (min_y + max_y)
                };
                Some(Vec2::new(x, y))
            }
            DirectorTarget::Actor { id: actor } => {
                let actor = actor.trim();
                if actor == "clock.duck" {
                    self.state
                        .duck_scene_motion()
                        .map(|(p, _, _, _)| Vec2::new(p[0], p[1]))
                } else if actor == "clock.crow" {
                    self.state.crow_states().first().map(|c| {
                        Vec2::new(
                            c.position_milli[0] as f32 / 1000.0,
                            c.position_milli[1] as f32 / 1000.0,
                        )
                    })
                } else if let Some(rest) = actor.strip_prefix("clock.crow:") {
                    let member: usize = rest.parse().ok()?;
                    self.state
                        .crow_scene_kinematics(member)
                        .map(|(p, _, _, _)| Vec2::new(p[0], p[1]))
                } else if let Some(rest) = actor.strip_prefix("clock.tank:") {
                    let slot: usize = rest.parse().ok()?;
                    self.state.tank_scene_pose(slot).map(|(p, _, _)| p)
                } else if actor == "clock.spider" {
                    self.state.spider_state().map(|s| {
                        Vec2::new(
                            s.position_milli[0] as f32 / 1000.0,
                            s.position_milli[1] as f32 / 1000.0,
                        )
                    })
                } else if actor == "clock.lamp:left" {
                    Some(self.state.scene_lamp_state(0).0)
                } else if actor == "clock.lamp:right" {
                    Some(self.state.scene_lamp_state(1).0)
                } else if actor == "clock.spaceling" {
                    self.state
                        .stranded_state()
                        .and_then(|s| s.spaceling)
                        .map(|sp| {
                            Vec2::new(
                                sp.position_milli[0] as f32 / 1000.0,
                                sp.position_milli[1] as f32 / 1000.0,
                            )
                        })
                } else {
                    None
                }
            }
            DirectorTarget::Planet { .. } | DirectorTarget::NearestUnownedPlanet => None,
        }
    }

    /// Resolves the physical world-space target for a Clock Duck lease,
    /// shared across immediate evaluation, 60 Hz execution, and `scene state`.
    fn resolve_effective_duck_target(
        &self,
        lease: &crate::director::ActiveLease,
        duck_pos: Option<engine_core::Vec2>,
    ) -> Option<engine_core::Vec2> {
        let raw = self.resolve_clock_target(lease, true, None, false)?;
        if lease.goal.directive == spacewars_control::DirectorDirective::Follow
            && let Some(pos) = duck_pos
        {
            Some(crate::director::standoff_point(
                pos,
                raw,
                lease.stand_off(3.0),
            ))
        } else {
            Some(raw)
        }
    }

    /// Resolves the physical world-space target for a Clock Crow lease
    /// (including floor standoff when perching/pecking beside a ground actor),
    /// shared across immediate evaluation, 60 Hz execution, and `scene state`.
    fn resolve_effective_crow_target(
        &self,
        lease: &crate::director::ActiveLease,
        member: Option<usize>,
        crow_pos: Option<engine_core::Vec2>,
    ) -> Option<engine_core::Vec2> {
        use spacewars_control::{DirectorDirective, DirectorTarget};
        let raw = self.resolve_clock_target(lease, false, member, true)?;
        if lease.goal.directive == DirectorDirective::Follow
            && let Some(pos) = crow_pos
        {
            Some(crate::director::standoff_point(
                pos,
                raw,
                lease.stand_off(3.0),
            ))
        } else if matches!(
            lease.goal.directive,
            DirectorDirective::Perch | DirectorDirective::Peck
        ) && matches!(lease.goal.target, DirectorTarget::Actor { .. })
        {
            let floor_y = self.state.scene_floor_y();
            let [min_x, _, max_x, _] = self.state.scene_arena_bounds();
            let ground_at_actor = self
                .state
                .scene_navigation_ground_y_at(raw.x)
                .unwrap_or(floor_y);
            let all_perches: Vec<engine_core::Vec2> = (0..4)
                .flat_map(|slot| self.state.scene_digit_perches(slot))
                .collect();
            let nearest_perch = all_perches.iter().copied().min_by(|a, b| {
                (*a - raw)
                    .length_squared()
                    .total_cmp(&(*b - raw).length_squared())
            });
            let default_standoff = if lease.goal.directive == DirectorDirective::Peck {
                // Clear of Duck (1.4 m) + Crow (1.6 m) disc radii so Crow
                // lands cleanly nose-to-beak without collider overlap.
                3.6
            } else {
                5.0
            };
            let stand_off = lease.stand_off(default_standoff).max(0.0);
            if raw.y > ground_at_actor + 8.0
                && let Some(closest) = nearest_perch
                && (closest.y - raw.y).abs() < (raw.y - ground_at_actor).abs()
            {
                // Target actor is elevated near the clock digits (e.g. Spider
                // or Crow on/near a digit): choose a standing digit perch that
                // maintains physical body clearance (>= 2.5 m) and honors any
                // requested `stand_off`, never stacking onto the target actor.
                const MIN_ELEVATED_CLEARANCE: f32 = 2.5;
                let max_perch_dist = stand_off.max(16.0) + 20.0;
                let ranked = all_perches
                    .into_iter()
                    .filter(|p| {
                        let d = (*p - raw).length();
                        d >= MIN_ELEVATED_CLEARANCE && d <= max_perch_dist
                    })
                    .min_by(|a, b| {
                        let da = ((*a - raw).length() - stand_off).abs();
                        let db = ((*b - raw).length() - stand_off).abs();
                        da.total_cmp(&db).then_with(|| {
                            if let Some(cp) = crow_pos {
                                (*a - cp)
                                    .length_squared()
                                    .total_cmp(&(*b - cp).length_squared())
                            } else {
                                (*a - raw)
                                    .length_squared()
                                    .total_cmp(&(*b - raw).length_squared())
                            }
                        })
                    });
                ranked
            } else {
                let side = crow_pos.map_or(1.0, |pos| if pos.x >= raw.x { 1.0 } else { -1.0 });
                let primary_x = (raw.x + side * stand_off).clamp(min_x + 4.0, max_x - 4.0);
                let alt_x = (raw.x - side * stand_off).clamp(min_x + 4.0, max_x - 4.0);
                // Resolve onto the live ground/hill surface (not flat `floor_y`,
                // which lies underground beneath raised Tanks hills!).
                let (land_x, land_y) = if let Some(y) = self.state.scene_ground_y_at(primary_x) {
                    (primary_x, y)
                } else if let Some(y) = self.state.scene_ground_y_at(alt_x) {
                    (alt_x, y)
                } else {
                    (
                        primary_x,
                        self.state
                            .scene_navigation_ground_y_at(primary_x)
                            .unwrap_or(floor_y),
                    )
                };
                Some(engine_core::Vec2::new(land_x, land_y))
            }
        } else {
            Some(raw)
        }
    }

    /// Resolves the physical world-space target (and optional digit slot) for a
    /// Clock Spider lease, shared across immediate evaluation, 60 Hz execution,
    /// and `scene state`.
    fn resolve_effective_spider_target(
        &self,
        lease: &crate::director::ActiveLease,
        spider_pos: Option<engine_core::Vec2>,
    ) -> Option<(engine_core::Vec2, Option<u8>)> {
        use spacewars_control::{DirectorDirective, DirectorTarget};
        if lease.goal.directive == DirectorDirective::Exit
            || matches!(lease.goal.target, DirectorTarget::Exit { .. })
        {
            return Some((self.state.scene_spider_hatch_point(), None));
        }
        let slot = match &lease.goal.target {
            DirectorTarget::Digit { slot } => Some((*slot).min(3) as u8),
            _ => None,
        };
        let require_perch_support = lease.goal.directive == DirectorDirective::Perch;
        let raw = match &lease.goal.target {
            DirectorTarget::Floor { x } => {
                let ground_y = if require_perch_support {
                    self.state.scene_spider_ground_y_at(*x)?
                } else {
                    self.state.scene_navigation_ground_y_at(*x)?
                };
                // Offset by spider body radius so 2D distance checks align with
                // the spider's resting body center on the floor.
                engine_core::Vec2::new(*x, ground_y + self.state.spider_body_radius())
            }
            _ => self.resolve_clock_target(lease, false, None, require_perch_support)?,
        };
        let target = if lease.goal.directive == DirectorDirective::Follow {
            let floor_y = self.state.scene_floor_y();
            let digit_low_y = self
                .state
                .scene_digit_bounds()
                .iter()
                .map(|b| b[1])
                .min_by(f32::total_cmp)
                .unwrap_or(floor_y + 12.0);
            if raw.y < digit_low_y - 2.0 {
                let r = self.state.spider_body_radius();
                let max_hover_y = (digit_low_y - 1.5 * r).max(floor_y + 3.0 * r);
                let min_hover_y = (floor_y + 5.5 * r).min(max_hover_y);
                let hover_y = (raw.y + lease.stand_off(8.5)).clamp(min_hover_y, max_hover_y);
                engine_core::Vec2::new(raw.x, hover_y)
            } else if let Some(pos) = spider_pos {
                crate::director::standoff_point(pos, raw, lease.stand_off(3.0))
            } else {
                raw
            }
        } else {
            raw
        };
        Some((target, slot))
    }

    fn spider_effective_arrival_radius(
        lease: &crate::director::ActiveLease,
        slot: Option<u8>,
    ) -> f32 {
        let default_r = if slot.is_some() { 4.5 } else { 3.0 };
        lease.arrival_radius(default_r)
    }

    fn spider_directive_arrived(
        &self,
        lease: &crate::director::ActiveLease,
        spider: &engine_common::ClockSpiderState,
        goal_pos: engine_core::Vec2,
        slot: Option<u8>,
    ) -> bool {
        use engine_common::{ClockSpiderHold, ClockSpiderPhase};
        use spacewars_control::{DirectorDirective, DirectorEmote};
        let pos = engine_core::Vec2::new(
            spider.position_milli[0] as f32 / 1000.0,
            spider.position_milli[1] as f32 / 1000.0,
        );
        let speed = engine_core::Vec2::new(
            spider.velocity_milli[0] as f32 / 1000.0,
            spider.velocity_milli[1] as f32 / 1000.0,
        )
        .length();
        let spider_r = self.state.spider_body_radius();
        let floor_y = self.state.scene_floor_y();
        let arrival_r = Self::spider_effective_arrival_radius(lease, slot);
        let dist = (goal_pos - pos).length();
        let is_floor_goal = matches!(
            lease.goal.directive,
            DirectorDirective::GoTo | DirectorDirective::Perch
        ) && (matches!(
            lease.goal.target,
            spacewars_control::DirectorTarget::Floor { .. }
        ) || (slot.is_none() && goal_pos.y <= floor_y + 3.0 * spider_r));
        let on_upright_floor =
            matches!(spider.support, Some(ClockSpiderHold::Floor)) && spider.up_milli[1] > 250;
        match lease.goal.directive {
            DirectorDirective::Hold => {
                let visible_y = self.state.scene_spider_hatch_point().y - 4.0 * spider_r;
                pos.y <= visible_y
                    && speed <= 2.5 * spider_r
                    && (spider.support.is_some() || spider.line_length_milli.is_some())
            }
            DirectorDirective::Exit | DirectorDirective::Follow => false,
            DirectorDirective::Emote => {
                let dive = lease.goal.emote.unwrap_or(DirectorEmote::Dive) == DirectorEmote::Dive;
                if dive {
                    spider.phase == ClockSpiderPhase::Swinging
                        && spider.support.is_none()
                        && pos.y > floor_y + 2.0 * spider_r
                        && spider
                            .line_length_milli
                            .is_some_and(|len| len as f32 / 1000.0 >= 2.0 * spider_r)
                } else {
                    lease.emote_tick > 0
                        && spider.support.is_some()
                        && ((lease.emote_dispatched_mask & 1) != 0
                            || (matches!(spider.support, Some(ClockSpiderHold::Frame { .. }))
                                && lease.emote_tick >= 20))
                }
            }
            DirectorDirective::Perch => {
                if is_floor_goal {
                    on_upright_floor && dist <= arrival_r && speed <= 2.5 * spider_r
                } else {
                    spider.support.is_some() && dist <= arrival_r
                }
            }
            DirectorDirective::GoTo => {
                if is_floor_goal {
                    on_upright_floor && dist <= arrival_r && speed <= 2.5 * spider_r
                } else if slot.is_none() {
                    dist <= arrival_r && speed <= 4.0 * spider_r
                } else {
                    dist <= arrival_r
                }
            }
            _ => false,
        }
    }

    fn crow_phase(&self, member: usize) -> Option<engine_common::ClockCrowPhase> {
        self.state
            .crow_states()
            .into_iter()
            .find(|c| usize::from(c.member) == member)
            .map(|c| c.phase)
    }

    fn crow_directive_arrived(
        &self,
        lease: &crate::director::ActiveLease,
        member: usize,
        pos: engine_core::Vec2,
        goal_pos: engine_core::Vec2,
    ) -> bool {
        use engine_common::ClockCrowPhase;
        use spacewars_control::DirectorDirective;
        let in_radius = (goal_pos - pos).length() <= lease.arrival_radius(2.5);
        if !in_radius {
            return false;
        }
        match lease.goal.directive {
            DirectorDirective::Perch => self.crow_phase(member) == Some(ClockCrowPhase::Perched),
            DirectorDirective::Peck => self.crow_phase(member) == Some(ClockCrowPhase::Pecking),
            DirectorDirective::Emote => matches!(
                self.crow_phase(member),
                Some(ClockCrowPhase::Perched | ClockCrowPhase::Pecking)
            ),
            DirectorDirective::Exit => false,
            _ => true,
        }
    }

    fn is_duck_c3_active(&self) -> bool {
        if self.state.duck_brain_controls_active() && !self.scripted_duck_lease_claimed {
            return true;
        }
        self.duck_brain.as_ref().is_some_and(|b| {
            b.roster.is_some()
                && (b.active.is_some()
                    || (!self.state.has_duck_visit()
                        && b.mode == engine_common::ClockDuckBrainMode::Neural))
        })
    }

    fn is_crow_c3_active(&self, member: Option<usize>) -> bool {
        if self.state.crow_brain_controls_active() {
            return match member {
                Some(m) => self
                    .crow_brain
                    .as_ref()
                    .and_then(|b| b.member_drivers.get(m))
                    .is_some_and(Option::is_some),
                None => self
                    .crow_brain
                    .as_ref()
                    .is_some_and(|b| b.member_drivers.iter().any(Option::is_some)),
            };
        }
        !self.state.has_crow_visit()
            && self.crow_brain.as_ref().is_some_and(|b| {
                b.roster.is_some() && b.mode == engine_common::ClockCrowBrainMode::Neural
            })
    }

    fn release_expired_scripted_claims(&mut self, expired: &[crate::director::ExpiredLease]) {
        for entry in expired {
            let id = entry.actor.as_str();
            if id == "clock.duck" {
                if !entry.human_overridden {
                    self.state.set_duck_director_hold(false);
                    if self.scripted_duck_lease_claimed {
                        self.state.release_duck_from_brain();
                        self.scripted_duck_lease_claimed = false;
                    }
                }
            } else if id == "clock.spider" {
                self.state.direct_spider(None);
            } else if id == "clock.lamp:left" {
                self.state.clear_lamp_director_look(0);
            } else if id == "clock.lamp:right" {
                self.state.clear_lamp_director_look(1);
            } else if id == "clock.crow" {
                if !entry.human_overridden {
                    for member in 0..engine_common::CLOCK_MAX_CROWS {
                        if self.leases.get(&format!("clock.crow:{member}")).is_none() {
                            if self.scripted_crow_lease_claimed[member] {
                                self.state.clear_scripted_crow_direct(member);
                                self.scripted_crow_lease_claimed[member] = false;
                            }
                            self.state.set_neural_crow_directed_goal(member, None);
                        }
                    }
                }
            } else if let Some(rest) = id.strip_prefix("clock.crow:")
                && let Ok(member) = rest.parse::<usize>()
                && member < engine_common::CLOCK_MAX_CROWS
                && !entry.human_overridden
                && self.leases.get("clock.crow").is_none()
            {
                if self.scripted_crow_lease_claimed[member] {
                    self.state.clear_scripted_crow_direct(member);
                    self.scripted_crow_lease_claimed[member] = false;
                }
                self.state.set_neural_crow_directed_goal(member, None);
            } else if let Some(rest) = id.strip_prefix("clock.tank:")
                && let Ok(slot) = rest.parse::<usize>()
                && slot < 2
                && self.scripted_tank_lease_claimed[slot]
            {
                self.state.set_brain_tank_controls(slot, None);
                self.scripted_tank_lease_claimed[slot] = false;
            }
        }
        self.state
            .set_director_auto_events_hold(self.leases.has_executing());
    }

    fn evaluate_clock_lease_status_immediate(&mut self, canonical_actor: &str) {
        use crate::director::LeaseEvalStatus;
        use spacewars_control::DirectorDirective;
        let Some(lease) = self.leases.get(canonical_actor).cloned() else {
            return;
        };
        if canonical_actor == "clock.duck" {
            if self.state.player_duck_session().is_some() {
                self.leases.latch_human_override(canonical_actor);
                self.state
                    .set_director_auto_events_hold(self.leases.has_executing());
                return;
            }
            if !self.state.has_duck_visit() {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                return;
            }
            if lease.goal.directive == DirectorDirective::Exit {
                self.state.extend_duck_director_exit_window();
            }
            let Some((pos, _, _, _)) = self.state.duck_scene_motion() else {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                return;
            };
            let pos = engine_core::Vec2::new(pos[0], pos[1]);
            let Some(goal) = self.resolve_effective_duck_target(&lease, Some(pos)) else {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::TargetLost);
                return;
            };
            let arrived = !matches!(
                lease.goal.directive,
                DirectorDirective::Exit | DirectorDirective::Dwell
            ) && (goal - pos).length() <= lease.arrival_radius(2.0);
            self.leases.set_status(
                canonical_actor,
                if arrived {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Active
                },
            );
        } else if canonical_actor == "clock.crow" || canonical_actor.starts_with("clock.crow:") {
            if self.state.player_crow_session().is_some() {
                self.leases.latch_human_override(canonical_actor);
                self.state
                    .set_director_auto_events_hold(self.leases.has_executing());
                return;
            }
            if !self.state.has_crow_visit() {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                return;
            }
            let member = canonical_actor
                .strip_prefix("clock.crow:")
                .and_then(|s| s.parse::<usize>().ok());
            if let Some(visit_id) = self.state.crow_visit_id()
                && let Some(live) = self.leases.get_mut(canonical_actor)
            {
                live.visit_id = Some(visit_id);
                if let Some(m) = member {
                    if self.state.crow_scene_kinematics(m).is_some() {
                        live.seen_members_mask |= 1u8 << m;
                    }
                } else {
                    for m in self.state.crow_visit_members() {
                        if m < engine_common::CLOCK_MAX_CROWS {
                            live.seen_members_mask |= 1u8 << m;
                            if let Some((p, _, _, _)) = self.state.crow_scene_kinematics(m) {
                                live.per_member_self_pos.entry(m).or_insert(p);
                            }
                        }
                    }
                }
            }
            if lease.goal.directive == DirectorDirective::Exit {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Active);
                return;
            }
            let lease = self.leases.get(canonical_actor).cloned().unwrap_or(lease);
            if let Some(m) = member {
                let Some((pos, _, _, _)) = self.state.crow_scene_kinematics(m) else {
                    self.leases
                        .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                    return;
                };
                let pos = engine_core::Vec2::new(pos[0], pos[1]);
                let Some(goal) = self.resolve_effective_crow_target(&lease, Some(m), Some(pos))
                else {
                    self.leases
                        .set_status(canonical_actor, LeaseEvalStatus::TargetLost);
                    return;
                };
                let arrived = self.crow_directive_arrived(&lease, m, pos, goal);
                self.leases.set_status(
                    canonical_actor,
                    if arrived {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Active
                    },
                );
            } else {
                let active_members = self.state.crow_visit_members();
                if active_members.is_empty() {
                    self.leases
                        .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                    return;
                }
                let mut all_arrived = true;
                for m in active_members {
                    let pos = self
                        .state
                        .crow_scene_kinematics(m)
                        .map(|(p, _, _, _)| engine_core::Vec2::new(p[0], p[1]));
                    let Some(goal) = self.resolve_effective_crow_target(&lease, Some(m), pos)
                    else {
                        self.leases
                            .set_status(canonical_actor, LeaseEvalStatus::TargetLost);
                        return;
                    };
                    if let Some(pos) = pos
                        && !self.crow_directive_arrived(&lease, m, pos, goal)
                    {
                        all_arrived = false;
                    }
                }
                self.leases.set_status(
                    canonical_actor,
                    if all_arrived {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Active
                    },
                );
            }
        } else if let Some(rest) = canonical_actor.strip_prefix("clock.tank:")
            && let Ok(slot) = rest.parse::<usize>()
        {
            if !self.state.has_tanks_event() {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                return;
            }
            if matches!(
                self.state.event_phase(),
                Some(
                    scenario_clock::EventPhase::Raising
                        | scenario_clock::EventPhase::BeamDown
                        | scenario_clock::EventPhase::Settling
                )
            ) {
                // Tank lease queued during entry carries cleanly into Fighting
                // without reporting premature arrival while airborne.
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Active);
                return;
            }
            let Some((pos, _, _)) = self.state.tank_scene_pose(slot) else {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                return;
            };
            let Some(raw) = self.resolve_clock_target(&lease, true, None, false) else {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::TargetLost);
                return;
            };
            if lease.goal.directive == DirectorDirective::Engage {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Active);
                return;
            }
            let goal = if lease.goal.directive == DirectorDirective::Follow {
                crate::director::standoff_point(pos, raw, lease.stand_off(6.0))
            } else {
                raw
            };
            let arrived = (goal.x - pos.x).abs() <= lease.arrival_radius(2.5);
            self.leases.set_status(
                canonical_actor,
                if arrived {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Active
                },
            );
        } else if canonical_actor == "clock.spider" {
            let Some(spider) = self.state.spider_state() else {
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::Blocked);
                return;
            };
            let pos = engine_core::Vec2::new(
                spider.position_milli[0] as f32 / 1000.0,
                spider.position_milli[1] as f32 / 1000.0,
            );
            if let Some(live) = self.leases.get_mut(canonical_actor) {
                live.saw_actor_active = true;
                live.visit_id = Some(spider.visit_id);
                if lease.goal.directive == DirectorDirective::Emote
                    && live.latched_self_pos.is_none()
                {
                    live.latched_self_pos = Some([pos.x, pos.y]);
                }
            }
            let lease = self.leases.get(canonical_actor).cloned().unwrap_or(lease);
            match lease.goal.directive {
                DirectorDirective::Exit => {
                    self.state
                        .direct_spider(Some(scenario_clock::ClockSpiderGoal::Exit));
                    self.leases
                        .set_status(canonical_actor, LeaseEvalStatus::Active);
                }
                DirectorDirective::Hold => {
                    self.state
                        .direct_spider(Some(scenario_clock::ClockSpiderGoal::Hold));
                    let arrived = self.spider_directive_arrived(&lease, &spider, pos, None);
                    self.leases.set_status(
                        canonical_actor,
                        if arrived {
                            LeaseEvalStatus::Arrived
                        } else {
                            LeaseEvalStatus::Active
                        },
                    );
                }
                DirectorDirective::Emote => {
                    let dive = lease
                        .goal
                        .emote
                        .unwrap_or(spacewars_control::DirectorEmote::Dive)
                        == spacewars_control::DirectorEmote::Dive;
                    self.state
                        .direct_spider(Some(scenario_clock::ClockSpiderGoal::Emote { dive }));
                    let arrived = self.spider_directive_arrived(&lease, &spider, pos, None);
                    self.leases.set_status(
                        canonical_actor,
                        if arrived {
                            LeaseEvalStatus::Arrived
                        } else {
                            LeaseEvalStatus::Active
                        },
                    );
                }
                DirectorDirective::GoTo | DirectorDirective::Perch | DirectorDirective::Follow => {
                    let Some((goal_pos, slot)) =
                        self.resolve_effective_spider_target(&lease, Some(pos))
                    else {
                        self.state
                            .direct_spider(Some(scenario_clock::ClockSpiderGoal::Hold));
                        self.leases
                            .set_status(canonical_actor, LeaseEvalStatus::TargetLost);
                        return;
                    };
                    let arrival_radius = Self::spider_effective_arrival_radius(&lease, slot);
                    let floor_goal = matches!(
                        lease.goal.directive,
                        DirectorDirective::GoTo | DirectorDirective::Perch
                    ) && matches!(
                        lease.goal.target,
                        spacewars_control::DirectorTarget::Floor { .. }
                    );
                    let require_support =
                        lease.goal.directive == DirectorDirective::Perch || floor_goal;
                    self.state
                        .direct_spider(Some(scenario_clock::ClockSpiderGoal::MoveTo {
                            target: goal_pos,
                            slot,
                            arrival_radius,
                            require_support,
                            floor_goal,
                        }));
                    let arrived = self.spider_directive_arrived(&lease, &spider, goal_pos, slot);
                    self.leases.set_status(
                        canonical_actor,
                        if arrived {
                            LeaseEvalStatus::Arrived
                        } else {
                            LeaseEvalStatus::Active
                        },
                    );
                }
                _ => {}
            }
        } else if canonical_actor == "clock.lamp:left" || canonical_actor == "clock.lamp:right" {
            let lamp_idx = usize::from(canonical_actor == "clock.lamp:right");
            let Some(target) = self.resolve_clock_target(&lease, false, None, false) else {
                self.state.clear_lamp_director_look(lamp_idx);
                self.leases
                    .set_status(canonical_actor, LeaseEvalStatus::TargetLost);
                return;
            };
            let narrow = lease.goal.narrow.unwrap_or(0.88);
            let brightness = lease.goal.brightness.unwrap_or(1.05);
            self.state
                .set_lamp_director_look(lamp_idx, target, narrow, brightness);
            self.leases
                .set_status(canonical_actor, LeaseEvalStatus::Active);
        }
        self.state
            .set_director_auto_events_hold(self.leases.has_executing());
    }

    fn prepare_brains_and_leases(&mut self, actions: &[Action]) {
        use crate::director::LeaseEvalStatus;
        use engine_core::Vec2;
        use engine_rapier::navigation::{ArrivalCriteria, NavigationGoal};
        use spacewars_control::{DirectorDirective, DirectorExitSide, DirectorTarget};

        let human_duck_taking_over = self.state.player_duck_session().is_some()
            || actions
                .iter()
                .filter_map(ClockAction::decode)
                .any(|a| matches!(a, ClockAction::TogglePlayerDuck(_)));
        let human_crow_taking_over = self.state.player_crow_session().is_some()
            || actions
                .iter()
                .filter_map(ClockAction::decode)
                .any(|a| matches!(a, ClockAction::TogglePlayerCrow(_)));

        // Latch human takeover BEFORE evaluating stage holds or selecting orders
        // so overridden leases never execute or keep stage holds alive.
        if human_duck_taking_over {
            self.leases.latch_human_override("clock.duck");
            self.scripted_duck_lease_claimed = false;
        }
        if human_crow_taking_over {
            self.leases.latch_human_override("clock.crow");
            for m in 0..engine_common::CLOCK_MAX_CROWS {
                self.leases.latch_human_override(&format!("clock.crow:{m}"));
                self.state.set_neural_crow_directed_goal(m, None);
            }
            self.scripted_crow_lease_claimed = [false; engine_common::CLOCK_MAX_CROWS];
        }

        // Pause automatic background Clock events while any executing director
        // lease holds the stage, and keep the duck's timeout open while directed.
        self.state
            .set_director_auto_events_hold(self.leases.has_executing());
        let duck_executing_exit = self.leases.get("clock.duck").is_some_and(|lease| {
            lease.is_executing() && lease.goal.directive == DirectorDirective::Exit
        });
        let duck_held = self.leases.get("clock.duck").is_some_and(|lease| {
            lease.is_executing() && lease.goal.directive != DirectorDirective::Exit
        });
        self.state.set_duck_director_hold(duck_held);
        if duck_executing_exit {
            self.state.extend_duck_director_exit_window();
        }

        // 1. Duck: human > active lease (C3 or scripted) > autonomous fallback.
        let mut duck_goal_override: Option<NavigationGoal> = None;
        let mut scripted_duck_goal: Option<
            Option<(
                Vec2,
                f32,
                Option<f32>,
                Option<spacewars_control::DirectorEmote>,
                u32,
            )>,
        > = None;
        let duck_exited = self
            .state
            .duck_state()
            .is_some_and(|d| d.outcome == Some(engine_common::ClockDuckOutcome::Exited));
        if let Some(mut lease) = self
            .leases
            .get("clock.duck")
            .filter(|l| l.is_executing())
            .cloned()
        {
            if duck_exited
                && lease.goal.directive == DirectorDirective::Exit
                && lease.saw_actor_active
            {
                self.leases
                    .set_status("clock.duck", LeaseEvalStatus::Arrived);
                self.scripted_duck_lease_claimed = false;
            } else if !self.state.has_duck_visit() {
                self.leases
                    .set_status("clock.duck", LeaseEvalStatus::Blocked);
                self.scripted_duck_lease_claimed = false;
            } else if let Some((pos, vel, _, _)) = self.state.duck_scene_motion() {
                if !lease.saw_actor_active {
                    lease.saw_actor_active = true;
                    if let Some(live) = self.leases.get_mut("clock.duck") {
                        live.saw_actor_active = true;
                    }
                }
                // N3: Latch `self` position when an absent duck enters the room.
                if lease.goal.target == DirectorTarget::SelfPos && lease.latched_self_pos.is_none()
                {
                    lease.latched_self_pos = Some(pos);
                    if let Some(live) = self.leases.get_mut("clock.duck") {
                        live.latched_self_pos = Some(pos);
                    }
                }
                let pos_v = Vec2::new(pos[0], pos[1]);
                if let Some(goal_pos) = self.resolve_effective_duck_target(&lease, Some(pos_v)) {
                    let arrival = lease.arrival_radius(2.0);
                    let in_radius = (goal_pos - pos_v).length() <= arrival;
                    let arrived = match lease.goal.directive {
                        DirectorDirective::Exit => false,
                        DirectorDirective::Dwell => {
                            let grounded = self.state.duck_state().is_some_and(|d| d.grounded);
                            let settled = grounded
                                && vel[0].hypot(vel[1]) <= crate::director::DWELL_MAX_SPEED;
                            self.leases.get_mut("clock.duck").is_some_and(|live| {
                                live.update_dwell(
                                    in_radius,
                                    settled,
                                    crate::director::CREATURE_DWELL_TICKS,
                                )
                            })
                        }
                        _ => in_radius,
                    };
                    self.leases.set_status(
                        "clock.duck",
                        if arrived {
                            LeaseEvalStatus::Arrived
                        } else {
                            LeaseEvalStatus::Active
                        },
                    );
                    let face_dir = lease
                        .goal
                        .face
                        .as_ref()
                        .and_then(|target| {
                            self.resolve_clock_target_spec(target, Some(&lease), true, None, false)
                        })
                        .map(|fp| fp.x - pos_v.x);
                    let emote = (lease.goal.directive == DirectorDirective::Emote).then(|| {
                        lease
                            .goal
                            .emote
                            .unwrap_or(spacewars_control::DirectorEmote::Hop)
                    });
                    let emote_tick = if let Some(live) = self.leases.get_mut("clock.duck") {
                        let t = live.emote_tick;
                        if emote.is_some() {
                            live.emote_tick = live.emote_tick.saturating_add(1);
                        }
                        t
                    } else {
                        0
                    };
                    duck_goal_override = Some(NavigationGoal {
                        arrival: Some(ArrivalCriteria::within(arrival)),
                        ..NavigationGoal::target(1, goal_pos, Vec2::ZERO)
                    });
                    scripted_duck_goal =
                        Some(Some((goal_pos, arrival, face_dir, emote, emote_tick)));
                } else {
                    self.leases
                        .set_status("clock.duck", LeaseEvalStatus::TargetLost);
                    // Hold neutral rather than falling back to autonomous drift while target is lost.
                    scripted_duck_goal = Some(None);
                }
            } else {
                if !lease.saw_actor_active {
                    lease.saw_actor_active = true;
                    if let Some(live) = self.leases.get_mut("clock.duck") {
                        live.saw_actor_active = true;
                    }
                }
                self.leases
                    .set_status("clock.duck", LeaseEvalStatus::Blocked);
            }
        }
        let duck_c3_driven = if human_duck_taking_over {
            false
        } else {
            self.duck_brain
                .as_mut()
                .is_some_and(|brain| brain.update_with_goal(&mut self.state, duck_goal_override))
        };
        if duck_c3_driven {
            self.scripted_duck_lease_claimed = false;
        } else if let Some(maybe_goal) = scripted_duck_goal {
            if !self.state.duck_brain_controls_active() {
                self.state.claim_duck_for_brain();
            }
            if self.state.duck_brain_controls_active() {
                self.scripted_duck_lease_claimed = true;
                if let Some((goal_pos, arrival, face_dir, emote, emote_tick)) = maybe_goal
                    && let Some((pos, vel, energy, _)) = self.state.duck_scene_motion()
                {
                    let grounded = self.state.duck_state().is_some_and(|d| d.grounded);
                    let current_facing = if self.state.duck_facing_right().unwrap_or(true) {
                        1.0
                    } else {
                        -1.0
                    };
                    let prev_jump = self
                        .leases
                        .get("clock.duck")
                        .is_some_and(|l| l.prev_jump_held);
                    let controls = crate::director::scripted_duck_controls(
                        Vec2::new(pos[0], pos[1]),
                        Vec2::new(vel[0], vel[1]),
                        energy,
                        grounded,
                        current_facing,
                        prev_jump,
                        goal_pos,
                        arrival,
                        face_dir,
                        emote,
                        emote_tick,
                    );
                    if let Some(live) = self.leases.get_mut("clock.duck") {
                        live.prev_jump_held = controls.jump;
                    }
                    self.state.set_brain_duck_controls(controls);
                } else {
                    if let Some(live) = self.leases.get_mut("clock.duck") {
                        live.prev_jump_held = false;
                    }
                    self.state.set_brain_duck_controls(
                        engine_common::brain_controls::CreatureControls::default(),
                    );
                }
            }
        } else if self.scripted_duck_lease_claimed {
            self.state.release_duck_from_brain();
            self.scripted_duck_lease_claimed = false;
        }

        // 2. Crows: human > active lease (C3 or scripted) > autonomous fallback.
        let mut crow_goal_overrides = [None; engine_common::CLOCK_MAX_CROWS];
        let mut scripted_crow_orders: [Option<ScriptedCrowOrder>; engine_common::CLOCK_MAX_CROWS] =
            [const { None }; engine_common::CLOCK_MAX_CROWS];
        if !human_crow_taking_over && !self.state.has_crow_visit() {
            if let Some(live) = self.leases.get_mut("clock.crow")
                && live.is_executing()
            {
                let exited = live.goal.directive == DirectorDirective::Exit
                    && live.saw_actor_active
                    && live.visit_id.is_some_and(|vid| {
                        self.state
                            .crow_visit_departed_physically(vid, live.seen_members_mask)
                    });
                live.status = if exited {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Blocked
                };
            }
            for m in 0..engine_common::CLOCK_MAX_CROWS {
                if let Some(live) = self.leases.get_mut(&format!("clock.crow:{m}"))
                    && live.is_executing()
                {
                    let exited = live.goal.directive == DirectorDirective::Exit
                        && live.saw_actor_active
                        && live
                            .visit_id
                            .is_some_and(|vid| self.state.crow_member_departed_physically(vid, m));
                    live.status = if exited {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Blocked
                    };
                }
            }
            self.scripted_crow_lease_claimed = [false; engine_common::CLOCK_MAX_CROWS];
        } else if !human_crow_taking_over {
            let active_members = self.state.crow_visit_members();
            let visit_id = self.state.crow_visit_id();
            if !active_members.is_empty()
                && let Some(live) = self.leases.get_mut("clock.crow")
                && live.is_executing()
            {
                live.saw_actor_active = true;
                if let Some(vid) = visit_id {
                    live.visit_id.get_or_insert(vid);
                }
                for &m in &active_members {
                    if m < engine_common::CLOCK_MAX_CROWS {
                        live.seen_members_mask |= 1u8 << m;
                    }
                }
            }
            // Mark any targeted member lease not in the active flock as Arrived (only on
            // physical departure) or Blocked.
            for m in 0..engine_common::CLOCK_MAX_CROWS {
                let key = format!("clock.crow:{m}");
                if !active_members.contains(&m)
                    && let Some(live) = self.leases.get_mut(&key)
                    && live.is_executing()
                {
                    let exited = live.goal.directive == DirectorDirective::Exit
                        && live.saw_actor_active
                        && live
                            .visit_id
                            .is_some_and(|vid| self.state.crow_member_departed_physically(vid, m));
                    live.status = if exited {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Blocked
                    };
                }
            }
            let mut flock_status: Option<LeaseEvalStatus> = None;
            for member in active_members {
                if member >= engine_common::CLOCK_MAX_CROWS {
                    continue;
                }
                let member_key = format!("clock.crow:{member}");
                let (lease_key, mut lease) = if let Some(l) = self
                    .leases
                    .get(&member_key)
                    .filter(|l| l.is_executing())
                    .cloned()
                {
                    (member_key, l)
                } else if let Some(l) = self
                    .leases
                    .get("clock.crow")
                    .filter(|l| l.is_executing())
                    .cloned()
                {
                    ("clock.crow".to_owned(), l)
                } else {
                    continue;
                };
                if !lease.saw_actor_active || lease.visit_id.is_none() {
                    lease.saw_actor_active = true;
                    if let Some(vid) = visit_id {
                        lease.visit_id.get_or_insert(vid);
                    }
                    lease.seen_members_mask |= 1u8 << member;
                    if let Some(live) = self.leases.get_mut(&lease_key) {
                        live.saw_actor_active = true;
                        if let Some(vid) = visit_id {
                            live.visit_id.get_or_insert(vid);
                        }
                        live.seen_members_mask |= 1u8 << member;
                    }
                }
                let pos_arr = self
                    .state
                    .crow_scene_kinematics(member)
                    .map(|(p, _, _, _)| p);
                // N3: Latch `self` position per crow member on first availability.
                if lease.goal.target == DirectorTarget::SelfPos
                    && let Some(p) = pos_arr
                {
                    if lease_key == "clock.crow" {
                        if !lease.per_member_self_pos.contains_key(&member) {
                            lease.per_member_self_pos.insert(member, p);
                            if let Some(live) = self.leases.get_mut("clock.crow") {
                                live.per_member_self_pos.insert(member, p);
                            }
                        }
                    } else if lease.latched_self_pos.is_none() {
                        lease.latched_self_pos = Some(p);
                        if let Some(live) = self.leases.get_mut(&lease_key) {
                            live.latched_self_pos = Some(p);
                        }
                    }
                }
                if lease.goal.directive == DirectorDirective::Exit {
                    let right = match &lease.goal.target {
                        DirectorTarget::Exit {
                            side: DirectorExitSide::Left,
                        } => false,
                        DirectorTarget::Exit {
                            side: DirectorExitSide::Right,
                        } => true,
                        DirectorTarget::Exit {
                            side: DirectorExitSide::Auto,
                        } => pos_arr.is_none_or(|p| p[0] >= 0.0),
                        _ => self
                            .resolve_clock_target(&lease, false, Some(member), false)
                            .is_none_or(|p| p.x >= 0.0),
                    };
                    let exit_pt = self.state.scene_crow_exit_point(right);
                    crow_goal_overrides[member] =
                        Some((scenario_clock::crow_training::StageKind::Exit, exit_pt));
                    scripted_crow_orders[member] = Some(ScriptedCrowOrder::Exit(right));
                    if lease_key == "clock.crow" {
                        flock_status = Some(LeaseEvalStatus::Active);
                    } else {
                        self.leases.set_status(&lease_key, LeaseEvalStatus::Active);
                    }
                    continue;
                }
                let pos = pos_arr.map_or(Vec2::ZERO, |[x, y]| Vec2::new(x, y));
                let Some(goal_pos) =
                    self.resolve_effective_crow_target(&lease, Some(member), Some(pos))
                else {
                    if lease_key == "clock.crow" {
                        flock_status = Some(LeaseEvalStatus::TargetLost);
                    } else {
                        self.leases
                            .set_status(&lease_key, LeaseEvalStatus::TargetLost);
                    }
                    continue;
                };
                let peck = lease.goal.directive == DirectorDirective::Peck;
                let stage = if peck {
                    scenario_clock::crow_training::StageKind::Peck
                } else {
                    scenario_clock::crow_training::StageKind::Perch
                };
                let landed_now = matches!(
                    self.crow_phase(member),
                    Some(
                        engine_common::ClockCrowPhase::Perched
                            | engine_common::ClockCrowPhase::Pecking
                    )
                );
                let face_origin_x = if landed_now { pos.x } else { goal_pos.x };
                let face_right = lease
                    .goal
                    .face
                    .as_ref()
                    .and_then(|target| {
                        self.resolve_clock_target_spec(
                            target,
                            Some(&lease),
                            false,
                            Some(member),
                            false,
                        )
                    })
                    .or_else(|| {
                        (peck && matches!(lease.goal.target, DirectorTarget::Actor { .. }))
                            .then(|| self.resolve_clock_target(&lease, false, Some(member), true))
                            .flatten()
                    })
                    .map(|fp| fp.x >= face_origin_x);
                let member_bit = 1u8 << member;
                let emote = if lease.goal.directive == DirectorDirective::Emote
                    && (lease.emote_dispatched_mask & member_bit) == 0
                {
                    let crow_emote = match lease.goal.emote {
                        Some(spacewars_control::DirectorEmote::Flap) => {
                            scenario_clock::ClockCrowEmote::Flap
                        }
                        Some(spacewars_control::DirectorEmote::Look) => {
                            scenario_clock::ClockCrowEmote::Look
                        }
                        _ => scenario_clock::ClockCrowEmote::Hop,
                    };
                    Some((lease_key.clone(), crow_emote))
                } else {
                    None
                };
                let arrived = self.crow_directive_arrived(&lease, member, pos, goal_pos);
                let eval = if arrived {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Active
                };
                if lease_key == "clock.crow" {
                    flock_status = Some(match flock_status {
                        Some(LeaseEvalStatus::Active) => LeaseEvalStatus::Active,
                        _ => eval,
                    });
                } else {
                    self.leases.set_status(&lease_key, eval);
                }
                crow_goal_overrides[member] = Some((stage, goal_pos));
                scripted_crow_orders[member] = Some(ScriptedCrowOrder::Point {
                    point: goal_pos,
                    peck,
                    lease_id: lease.lease_id,
                    moving_target: matches!(lease.goal.target, DirectorTarget::Actor { .. }),
                    arrival_radius: lease.arrival_radius(2.5),
                    face_right,
                    emote,
                });
            }
            if let Some(status) = flock_status {
                self.leases.set_status("clock.crow", status);
            }
        }
        let crow_c3_driven = if human_crow_taking_over {
            [false; engine_common::CLOCK_MAX_CROWS]
        } else {
            for (member, goal) in crow_goal_overrides.iter().copied().enumerate() {
                self.state.set_neural_crow_directed_goal(member, goal);
            }
            self.crow_brain
                .as_mut()
                .map_or([false; engine_common::CLOCK_MAX_CROWS], |brain| {
                    brain.update_with_goals(&mut self.state, &crow_goal_overrides)
                })
        };
        for member in 0..engine_common::CLOCK_MAX_CROWS {
            if crow_c3_driven[member] {
                self.scripted_crow_lease_claimed[member] = false;
            } else if let Some(order) = scripted_crow_orders[member].take() {
                let applied = match order {
                    ScriptedCrowOrder::Point {
                        point,
                        peck,
                        lease_id,
                        moving_target,
                        arrival_radius,
                        face_right,
                        emote,
                    } => {
                        let ok = self.state.direct_scripted_crow_tracked(
                            member,
                            point,
                            peck,
                            Some(lease_id),
                            moving_target,
                            arrival_radius,
                        );
                        if ok {
                            self.state.direct_scripted_crow_face(member, face_right);
                            if let Some((lease_key, crow_emote)) = emote
                                && self.state.direct_scripted_crow_emote(member, crow_emote)
                                && let Some(live) = self.leases.get_mut(&lease_key)
                            {
                                live.emote_dispatched_mask |= 1u8 << member;
                            }
                        }
                        ok
                    }
                    ScriptedCrowOrder::Exit(right) => {
                        self.state.direct_scripted_crow_exit(member, right)
                    }
                };
                if applied {
                    self.scripted_crow_lease_claimed[member] = true;
                }
            } else if self.scripted_crow_lease_claimed[member] {
                self.state.clear_scripted_crow_direct(member);
                self.scripted_crow_lease_claimed[member] = false;
            }
        }

        // 2b. Ceiling lamps (`clock.lamp:left`, `clock.lamp:right`).
        for (lamp_idx, key) in [(0usize, "clock.lamp:left"), (1usize, "clock.lamp:right")] {
            let Some(mut lease) = self.leases.get(key).filter(|l| l.is_executing()).cloned() else {
                self.state.clear_lamp_director_look(lamp_idx);
                continue;
            };
            if lease.goal.target == DirectorTarget::SelfPos && lease.latched_self_pos.is_none() {
                let (_, cur_target, _, _, _) = self.state.scene_lamp_state(lamp_idx);
                let p = [cur_target.x, cur_target.y];
                lease.latched_self_pos = Some(p);
                if let Some(live) = self.leases.get_mut(key) {
                    live.latched_self_pos = Some(p);
                }
            }
            let Some(target) = self.resolve_clock_target(&lease, false, None, false) else {
                self.state.clear_lamp_director_look(lamp_idx);
                self.leases.set_status(key, LeaseEvalStatus::TargetLost);
                continue;
            };
            let narrow = lease.goal.narrow.unwrap_or(0.88);
            let brightness = lease.goal.brightness.unwrap_or(1.05);
            self.state
                .set_lamp_director_look(lamp_idx, target, narrow, brightness);
            let (_, cur_target, _, _, _) = self.state.scene_lamp_state(lamp_idx);
            let arrived = (cur_target - target).length() <= lease.arrival_radius(2.5);
            self.leases.set_status(
                key,
                if arrived && lease.goal.directive != DirectorDirective::Follow {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Active
                },
            );
        }

        // 2c. Spider (`clock.spider`): active lease > autonomous fallback.
        if let Some(mut lease) = self
            .leases
            .get("clock.spider")
            .filter(|l| l.is_executing())
            .cloned()
        {
            if let Some(spider) = self.state.spider_state() {
                if let Some(bound_id) = lease.visit_id
                    && bound_id != spider.visit_id
                {
                    // The spider visit this lease was bound to ended or was
                    // cancelled and replaced before a moving tick: finalize
                    // the stale lease without driving the new visit.
                    let sim_tick = self.state.simulation_tick();
                    if lease.goal.directive == DirectorDirective::Exit && lease.saw_actor_active {
                        let exited = self.state.spider_departed_physically(bound_id);
                        let final_status = if exited {
                            LeaseEvalStatus::Arrived
                        } else {
                            LeaseEvalStatus::Blocked
                        };
                        self.leases.set_status("clock.spider", final_status);
                        self.leases
                            .record_completed_lease("clock.spider", final_status, sim_tick);
                    } else {
                        self.leases
                            .set_status("clock.spider", LeaseEvalStatus::Blocked);
                        if let Some(live) = self.leases.get_mut("clock.spider") {
                            live.terminal_failed = true;
                        }
                    }
                    self.state.direct_spider(None);
                } else {
                    let pos = Vec2::new(
                        spider.position_milli[0] as f32 / 1000.0,
                        spider.position_milli[1] as f32 / 1000.0,
                    );
                    if let Some(live) = self.leases.get_mut("clock.spider") {
                        live.saw_actor_active = true;
                        live.visit_id.get_or_insert(spider.visit_id);
                        if (lease.goal.target == DirectorTarget::SelfPos
                            || lease.goal.directive == DirectorDirective::Emote)
                            && live.latched_self_pos.is_none()
                        {
                            let p = [pos.x, pos.y];
                            live.latched_self_pos = Some(p);
                            lease.latched_self_pos = Some(p);
                        }
                        if lease.goal.directive == DirectorDirective::Emote {
                            live.emote_tick = live.emote_tick.saturating_add(1);
                            let spider_r = self.state.spider_body_radius();
                            if spider.support.is_none()
                                || live
                                    .latched_self_pos
                                    .is_some_and(|start| pos.y - start[1] >= 1.2 * spider_r)
                            {
                                live.emote_dispatched_mask |= 1;
                            }
                            lease.emote_tick = live.emote_tick;
                            lease.emote_dispatched_mask = live.emote_dispatched_mask;
                        }
                    }
                    match lease.goal.directive {
                        DirectorDirective::Exit => {
                            self.state
                                .direct_spider(Some(scenario_clock::ClockSpiderGoal::Exit));
                            self.leases
                                .set_status("clock.spider", LeaseEvalStatus::Active);
                        }
                        DirectorDirective::Hold => {
                            self.state
                                .direct_spider(Some(scenario_clock::ClockSpiderGoal::Hold));
                            let arrived = self.spider_directive_arrived(&lease, &spider, pos, None);
                            self.leases.set_status(
                                "clock.spider",
                                if arrived {
                                    LeaseEvalStatus::Arrived
                                } else {
                                    LeaseEvalStatus::Active
                                },
                            );
                        }
                        DirectorDirective::Emote => {
                            let dive = lease
                                .goal
                                .emote
                                .unwrap_or(spacewars_control::DirectorEmote::Dive)
                                == spacewars_control::DirectorEmote::Dive;
                            self.state.direct_spider(Some(
                                scenario_clock::ClockSpiderGoal::Emote { dive },
                            ));
                            let arrived = self.spider_directive_arrived(&lease, &spider, pos, None);
                            self.leases.set_status(
                                "clock.spider",
                                if arrived {
                                    LeaseEvalStatus::Arrived
                                } else {
                                    LeaseEvalStatus::Active
                                },
                            );
                        }
                        DirectorDirective::GoTo
                        | DirectorDirective::Perch
                        | DirectorDirective::Follow => {
                            if let Some((goal_pos, slot)) =
                                self.resolve_effective_spider_target(&lease, Some(pos))
                            {
                                let arrival_radius =
                                    Self::spider_effective_arrival_radius(&lease, slot);
                                let floor_goal =
                                    matches!(
                                        lease.goal.directive,
                                        DirectorDirective::GoTo | DirectorDirective::Perch
                                    ) && matches!(lease.goal.target, DirectorTarget::Floor { .. });
                                let require_support =
                                    lease.goal.directive == DirectorDirective::Perch || floor_goal;
                                self.state.direct_spider(Some(
                                    scenario_clock::ClockSpiderGoal::MoveTo {
                                        target: goal_pos,
                                        slot,
                                        arrival_radius,
                                        require_support,
                                        floor_goal,
                                    },
                                ));
                                let arrived =
                                    self.spider_directive_arrived(&lease, &spider, goal_pos, slot);
                                self.leases.set_status(
                                    "clock.spider",
                                    if arrived {
                                        LeaseEvalStatus::Arrived
                                    } else {
                                        LeaseEvalStatus::Active
                                    },
                                );
                            } else {
                                self.state
                                    .direct_spider(Some(scenario_clock::ClockSpiderGoal::Hold));
                                self.leases
                                    .set_status("clock.spider", LeaseEvalStatus::TargetLost);
                            }
                        }
                        _ => {}
                    }
                }
            } else {
                let exited = lease.goal.directive == DirectorDirective::Exit
                    && lease.saw_actor_active
                    && lease
                        .visit_id
                        .is_some_and(|vid| self.state.spider_departed_physically(vid));
                let final_status = if exited {
                    LeaseEvalStatus::Arrived
                } else {
                    LeaseEvalStatus::Blocked
                };
                self.leases.set_status("clock.spider", final_status);
                if lease.goal.directive == DirectorDirective::Exit && lease.saw_actor_active {
                    self.leases.record_completed_lease(
                        "clock.spider",
                        final_status,
                        self.state.simulation_tick(),
                    );
                }
            }
        } else {
            self.state.direct_spider(None);
        }

        // 3. Tanks: active lease (C3 or scripted) > autonomous fallback.
        let mut tank_orders: [Option<(Option<Vec2>, bool, Option<Vec2>)>; 2] = [None, None];
        let mut scripted_tank_orders: [Option<ScriptedTankOrder>; 2] = [None, None];
        let [arena_min_x, _, arena_max_x, _] = self.state.scene_arena_bounds();
        let tank_aim_adjust = |target: &DirectorTarget, mut pt: Vec2| {
            // When aiming a tank cannon at a digit slot, target the top cell's
            // body (~1.5 m below the perch top edge) so ballistic arcs strike
            // the digit cells solidly instead of skimming just over the top.
            if matches!(target, DirectorTarget::Digit { .. }) {
                pt.y -= 1.5;
            }
            pt
        };
        let tanks_entering = matches!(
            self.state.event_phase(),
            Some(
                scenario_clock::EventPhase::Raising
                    | scenario_clock::EventPhase::BeamDown
                    | scenario_clock::EventPhase::Settling
            )
        );
        for slot in 0..2 {
            let key = format!("clock.tank:{slot}");
            let Some(mut lease) = self.leases.get(&key).filter(|l| l.is_executing()).cloned()
            else {
                continue;
            };
            let weapons_free = lease.weapons_free();
            if !self.state.has_tanks_event() {
                self.leases.set_status(&key, LeaseEvalStatus::Blocked);
                self.scripted_tank_lease_claimed[slot] = false;
                continue;
            }
            let Some(aim) = self.state.tank_scene_aim_state(slot) else {
                self.leases.set_status(&key, LeaseEvalStatus::Blocked);
                if !weapons_free {
                    tank_orders[slot] = Some((None, false, None));
                }
                continue;
            };
            let pos = aim.pos;
            let muzzle = aim.muzzle;
            let carried_velocity = aim.carried_velocity;
            let ctrl = aim.control;
            if tanks_entering {
                // Keep queued leases Active (deferring `self` latch until tanks
                // settle into Fighting) and hold neutral controls so autonomous
                // Tanks cannot ambush the opening beat on tick 0 of Fighting.
                self.leases.set_status(&key, LeaseEvalStatus::Active);
                tank_orders[slot] = Some((None, false, None));
                scripted_tank_orders[slot] = Some(ScriptedTankOrder {
                    pos,
                    muzzle,
                    carried_velocity,
                    elevation: ctrl.elevation,
                    facing: ctrl.facing,
                    speed: ctrl.speed,
                    min_power: ctrl.min_power,
                    max_power: ctrl.max_power,
                    reload_ready: ctrl.reload_ready,
                    move_goal: None,
                    aim_target: None,
                    weapons_free: false,
                    arrival: 2.5,
                });
                continue;
            }
            // Latch settled Fighting origin for any lease queued before
            // Fighting so both `target: "self"` and `face: "self"` resolve
            // identically to a Fighting-time directive.
            if lease.latched_self_pos.is_none() {
                let p = [pos.x, pos.y];
                lease.latched_self_pos = Some(p);
                if let Some(live) = self.leases.get_mut(&key) {
                    live.latched_self_pos = Some(p);
                }
            }
            let Some(raw_target) = self.resolve_clock_target(&lease, true, None, false) else {
                self.leases.set_status(&key, LeaseEvalStatus::TargetLost);
                // B6: Preserve weapons-hold / neutral controls even when target is lost so
                // neither C3 nor autonomous scripted CPU fires under an active lease.
                tank_orders[slot] = Some((None, false, None));
                scripted_tank_orders[slot] = Some(ScriptedTankOrder {
                    pos,
                    muzzle,
                    carried_velocity,
                    elevation: ctrl.elevation,
                    facing: ctrl.facing,
                    speed: ctrl.speed,
                    min_power: ctrl.min_power,
                    max_power: ctrl.max_power,
                    reload_ready: ctrl.reload_ready,
                    move_goal: None,
                    aim_target: None,
                    weapons_free: false,
                    arrival: 2.5,
                });
                continue;
            };
            if lease.goal.directive == DirectorDirective::Engage {
                self.leases.set_status(&key, LeaseEvalStatus::Active);
                let aim_pt = tank_aim_adjust(&lease.goal.target, raw_target);
                tank_orders[slot] = Some((None, weapons_free, weapons_free.then_some(aim_pt)));
                scripted_tank_orders[slot] = Some(ScriptedTankOrder {
                    pos,
                    muzzle,
                    carried_velocity,
                    elevation: ctrl.elevation,
                    facing: ctrl.facing,
                    speed: ctrl.speed,
                    min_power: ctrl.min_power,
                    max_power: ctrl.max_power,
                    reload_ready: ctrl.reload_ready,
                    move_goal: None,
                    aim_target: Some(aim_pt),
                    weapons_free,
                    arrival: 2.5,
                });
            } else {
                let goal_pos = if lease.goal.directive == DirectorDirective::Follow {
                    crate::director::standoff_point(pos, raw_target, lease.stand_off(6.0))
                } else {
                    raw_target
                };
                let arrival = lease.arrival_radius(2.5);
                let arrived = (goal_pos.x - pos.x).abs() <= arrival;
                self.leases.set_status(
                    &key,
                    if arrived {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Active
                    },
                );
                // N2: Only fall back to the opposing tank when `face` is omitted.
                // An explicit `face` that cannot resolve preserves the move goal
                // and inhibits fire on both scripted and C3 paths.
                let (aim_target, effective_weapons_free) = if let Some(face_target) =
                    lease.goal.face.as_ref()
                {
                    match self.resolve_clock_target_spec(
                        face_target,
                        Some(&lease),
                        true,
                        None,
                        false,
                    ) {
                        Some(pt) => (Some(tank_aim_adjust(face_target, pt)), weapons_free),
                        None => (None, false),
                    }
                } else if weapons_free {
                    let fallback_enemy = self.state.tank_scene_pose(1 - slot).map(|(p, _, _)| p);
                    (fallback_enemy, fallback_enemy.is_some())
                } else {
                    (None, false)
                };
                let c3_fire_target = effective_weapons_free.then_some(aim_target).flatten();
                tank_orders[slot] = Some((Some(goal_pos), effective_weapons_free, c3_fire_target));
                scripted_tank_orders[slot] = Some(ScriptedTankOrder {
                    pos,
                    muzzle,
                    carried_velocity,
                    elevation: ctrl.elevation,
                    facing: ctrl.facing,
                    speed: ctrl.speed,
                    min_power: ctrl.min_power,
                    max_power: ctrl.max_power,
                    reload_ready: ctrl.reload_ready,
                    move_goal: Some(goal_pos),
                    aim_target,
                    weapons_free: effective_weapons_free,
                    arrival,
                });
            }
        }
        let tank_c3_driven = self.tank_brain.as_mut().map_or([false, false], |brain| {
            brain.update_with_orders(&mut self.state, &tank_orders)
        });
        for slot in 0..2 {
            if tank_c3_driven[slot] {
                self.scripted_tank_lease_claimed[slot] = false;
            } else if self.state.tanks_combat_active()
                && let Some(order) = scripted_tank_orders[slot]
            {
                let mut controls = crate::director::scripted_tank_controls(
                    order.pos,
                    order.muzzle,
                    order.carried_velocity,
                    order.elevation,
                    order.facing,
                    order.speed,
                    order.min_power,
                    order.max_power,
                    order.reload_ready,
                    order.move_goal,
                    order.aim_target,
                    order.weapons_free,
                    order.arrival,
                    Some([arena_min_x, arena_max_x]),
                );
                if !order.weapons_free {
                    controls.fire = false;
                }
                if self.state.set_brain_tank_controls(slot, Some(controls)) {
                    self.scripted_tank_lease_claimed[slot] = true;
                }
            } else if self.scripted_tank_lease_claimed[slot] {
                self.state.set_brain_tank_controls(slot, None);
                self.scripted_tank_lease_claimed[slot] = false;
            }
        }
    }

    fn advance_leases_post_step(&mut self, spider_was_present: bool) {
        use crate::director::LeaseEvalStatus;
        use spacewars_control::DirectorDirective;
        // Immediately flush ended visits / pending brain mode switches right after
        // `ClockScenario::step` so back-to-back events triggered before the next
        // tick observe the updated mode cleanly.
        if let Some(brain) = &mut self.duck_brain {
            brain.reconcile_visit_end(&self.state);
        }
        if let Some(brain) = &mut self.crow_brain {
            brain.reconcile_visit_end(&self.state);
        }
        if let Some(brain) = &mut self.tank_brain {
            brain.reconcile_visit_end(&self.state);
        }
        // Mark `exit` leases as terminal `arrived` as soon as the visitor leaves the room.
        // For Clock Duck, `ClockDuckOutcome::Exited` fires immediately when the duck walks
        // out the open doorway even while `EventPhase::Resetting` holds the visit envelope.
        let duck_exited = self
            .state
            .duck_state()
            .is_some_and(|d| d.outcome == Some(engine_common::ClockDuckOutcome::Exited));
        let sim_tick = self.state.simulation_tick();
        if duck_exited {
            if let Some(live) = self.leases.get_mut("clock.duck")
                && live.is_executing()
                && live.goal.directive == DirectorDirective::Exit
                && live.saw_actor_active
            {
                live.status = LeaseEvalStatus::Arrived;
            }
            self.scripted_duck_lease_claimed = false;
        } else if !self.state.has_duck_visit() {
            let mut record_blocked = false;
            if let Some(live) = self.leases.get_mut("clock.duck")
                && live.is_executing()
                && live.goal.directive == DirectorDirective::Exit
            {
                live.status = LeaseEvalStatus::Blocked;
                record_blocked = live.saw_actor_active;
            }
            if record_blocked {
                self.leases.record_completed_lease(
                    "clock.duck",
                    LeaseEvalStatus::Blocked,
                    sim_tick,
                );
            }
            self.scripted_duck_lease_claimed = false;
        }
        if !self.state.has_crow_visit() {
            let mut record_flock_blocked = false;
            if let Some(live) = self.leases.get_mut("clock.crow")
                && live.is_executing()
                && live.goal.directive == DirectorDirective::Exit
                && live.saw_actor_active
            {
                let exited = live.visit_id.is_some_and(|vid| {
                    self.state
                        .crow_visit_departed_physically(vid, live.seen_members_mask)
                });
                live.status = if exited {
                    LeaseEvalStatus::Arrived
                } else {
                    record_flock_blocked = true;
                    LeaseEvalStatus::Blocked
                };
            }
            if record_flock_blocked {
                self.leases.record_completed_lease(
                    "clock.crow",
                    LeaseEvalStatus::Blocked,
                    sim_tick,
                );
            }
            for m in 0..engine_common::CLOCK_MAX_CROWS {
                let key = format!("clock.crow:{m}");
                let mut record_member_blocked = false;
                if let Some(live) = self.leases.get_mut(&key)
                    && live.is_executing()
                    && live.goal.directive == DirectorDirective::Exit
                    && live.saw_actor_active
                {
                    let exited = live
                        .visit_id
                        .is_some_and(|vid| self.state.crow_member_departed_physically(vid, m));
                    live.status = if exited {
                        LeaseEvalStatus::Arrived
                    } else {
                        record_member_blocked = true;
                        LeaseEvalStatus::Blocked
                    };
                }
                if record_member_blocked {
                    self.leases
                        .record_completed_lease(&key, LeaseEvalStatus::Blocked, sim_tick);
                }
            }
            self.scripted_crow_lease_claimed = [false; engine_common::CLOCK_MAX_CROWS];
        } else {
            let active_members = self.state.crow_visit_members();
            for m in 0..engine_common::CLOCK_MAX_CROWS {
                if !active_members.contains(&m) {
                    let key = format!("clock.crow:{m}");
                    let mut record_member_blocked = false;
                    if let Some(live) = self.leases.get_mut(&key)
                        && live.is_executing()
                        && live.goal.directive == DirectorDirective::Exit
                        && live.saw_actor_active
                    {
                        let exited = live
                            .visit_id
                            .is_some_and(|vid| self.state.crow_member_departed_physically(vid, m));
                        live.status = if exited {
                            LeaseEvalStatus::Arrived
                        } else {
                            record_member_blocked = true;
                            LeaseEvalStatus::Blocked
                        };
                    }
                    if record_member_blocked {
                        self.leases.record_completed_lease(
                            &key,
                            LeaseEvalStatus::Blocked,
                            sim_tick,
                        );
                    }
                    self.scripted_crow_lease_claimed[m] = false;
                }
            }
            // Refresh landed arrival posture right after the physics step so
            // `Perch`/`Peck` leases flip to `arrived` on the exact touchdown tick.
            let mut flock_post_status: Option<LeaseEvalStatus> = None;
            for &m in &active_members {
                let member_key = format!("clock.crow:{m}");
                let (lease_key, lease) = if let Some(l) = self
                    .leases
                    .get(&member_key)
                    .filter(|l| l.is_executing() && l.goal.directive != DirectorDirective::Exit)
                    .cloned()
                {
                    (member_key, l)
                } else if let Some(l) = self
                    .leases
                    .get("clock.crow")
                    .filter(|l| l.is_executing() && l.goal.directive != DirectorDirective::Exit)
                    .cloned()
                {
                    ("clock.crow".to_owned(), l)
                } else {
                    continue;
                };
                if let Some((pos_arr, _, _, _)) = self.state.crow_scene_kinematics(m) {
                    let pos = engine_core::Vec2::new(pos_arr[0], pos_arr[1]);
                    if let Some(goal_pos) =
                        self.resolve_effective_crow_target(&lease, Some(m), Some(pos))
                    {
                        let eval = if self.crow_directive_arrived(&lease, m, pos, goal_pos) {
                            LeaseEvalStatus::Arrived
                        } else {
                            LeaseEvalStatus::Active
                        };
                        if lease_key == "clock.crow" {
                            flock_post_status = Some(match flock_post_status {
                                Some(LeaseEvalStatus::Active) => LeaseEvalStatus::Active,
                                _ => eval,
                            });
                        } else {
                            self.leases.set_status(&lease_key, eval);
                        }
                    }
                }
            }
            if let Some(status) = flock_post_status {
                self.leases.set_status("clock.crow", status);
            }
        }
        if self.state.spider_state().is_none() {
            let mut record_spider_blocked = false;
            if let Some(live) = self.leases.get_mut("clock.spider")
                && live.is_executing()
                && live.goal.directive == DirectorDirective::Exit
                && live.saw_actor_active
            {
                let exited = live
                    .visit_id
                    .is_some_and(|vid| self.state.spider_departed_physically(vid));
                live.status = if exited {
                    LeaseEvalStatus::Arrived
                } else {
                    record_spider_blocked = true;
                    LeaseEvalStatus::Blocked
                };
            }
            if record_spider_blocked {
                self.leases.record_completed_lease(
                    "clock.spider",
                    LeaseEvalStatus::Blocked,
                    sim_tick,
                );
            }
            // Immediately refresh non-Exit leases targeting `actor(clock.spider)`
            // to `target_lost` on the exact present-to-absent departure tick
            // rather than lagging one tick or overwriting unrelated leases when
            // Spider was never present.
            if spider_was_present {
                for key in self.leases.actors_targeting("clock.spider") {
                    if key == "clock.lamp:left" {
                        self.state.clear_lamp_director_look(0);
                    } else if key == "clock.lamp:right" {
                        self.state.clear_lamp_director_look(1);
                    }
                    self.leases.set_status(&key, LeaseEvalStatus::TargetLost);
                }
            }
        } else if let Some(spider) = self.state.spider_state()
            && let Some(mut lease) = self
                .leases
                .get("clock.spider")
                .filter(|l| l.is_executing() && l.visit_id == Some(spider.visit_id))
                .cloned()
        {
            let pos = engine_core::Vec2::new(
                spider.position_milli[0] as f32 / 1000.0,
                spider.position_milli[1] as f32 / 1000.0,
            );
            if lease.goal.directive == DirectorDirective::Emote {
                let spider_r = self.state.spider_body_radius();
                if spider.support.is_none()
                    || lease
                        .latched_self_pos
                        .is_some_and(|start| pos.y - start[1] >= 1.2 * spider_r)
                {
                    if let Some(live) = self.leases.get_mut("clock.spider") {
                        live.emote_dispatched_mask |= 1;
                    }
                    lease.emote_dispatched_mask |= 1;
                }
            }
            let post_status = match lease.goal.directive {
                DirectorDirective::Exit => Some(LeaseEvalStatus::Active),
                DirectorDirective::Hold | DirectorDirective::Emote => Some(
                    if self.spider_directive_arrived(&lease, &spider, pos, None) {
                        LeaseEvalStatus::Arrived
                    } else {
                        LeaseEvalStatus::Active
                    },
                ),
                DirectorDirective::GoTo | DirectorDirective::Perch | DirectorDirective::Follow => {
                    match self.resolve_effective_spider_target(&lease, Some(pos)) {
                        Some((goal_pos, slot)) => Some(
                            if self.spider_directive_arrived(&lease, &spider, goal_pos, slot) {
                                LeaseEvalStatus::Arrived
                            } else {
                                LeaseEvalStatus::Active
                            },
                        ),
                        None => Some(LeaseEvalStatus::TargetLost),
                    }
                }
                _ => None,
            };
            if let Some(status) = post_status {
                self.leases.set_status("clock.spider", status);
            }
        }
        if self.state.player_duck_session().is_some() {
            self.leases.latch_human_override("clock.duck");
            self.scripted_duck_lease_claimed = false;
        }
        if self.state.player_crow_session().is_some() {
            self.leases.latch_human_override("clock.crow");
            for m in 0..engine_common::CLOCK_MAX_CROWS {
                self.leases.latch_human_override(&format!("clock.crow:{m}"));
            }
            self.scripted_crow_lease_claimed = [false; engine_common::CLOCK_MAX_CROWS];
        }
        // Snapshot completed terminal leases (e.g. `exit` -> `arrived`) BEFORE
        // TTL expiration so `SceneState::completed_leases` preserves them after
        // departing actors leave `SceneState::actors`.
        self.leases
            .sync_completed_leases(self.state.simulation_tick());
        // B7: Charge TTL AFTER the physics step has consumed this tick's controls,
        // and immediately release expired overrides back to native autonomy.
        let expired = self.leases.tick_all();
        if !expired.is_empty() {
            self.release_expired_scripted_claims(&expired);
        }
        self.state
            .set_director_auto_events_hold(self.leases.has_executing());
    }
}

fn create(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    if let ScenarioStartMode::Benchmark(config) = mode {
        let (state, driver) = benchmark::Driver::new(config.clock, seed, viewport.aspect_ratio());
        return Ok(Box::new(ClockClientScenario {
            state,
            time: TimeSource::Host,
            last_emitted: Cell::new(None),
            benchmark: Some(driver),
            stations: ClockStationBridge::default(),
            duck_brain: None,
            crow_brain: None,
            tank_brain: None,
            leases: crate::director::LeaseTable::default(),
            scripted_duck_lease_claimed: false,
            scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
            scripted_tank_lease_claimed: [false; 2],
        }));
    }
    let time = TimeSource::from_override(std::env::var("SPACEWARS_CLOCK_TIME").ok().as_deref());
    Ok(Box::new(live(seed, settings, viewport, mode, time)))
}

fn create_launch(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    if matches!(mode, ScenarioStartMode::Benchmark(_)) {
        return Err(ScenarioCreateError::BenchmarkUnsupported {
            name: "clock-launch",
        });
    }
    let time = TimeSource::from_override(std::env::var("SPACEWARS_CLOCK_TIME").ok().as_deref());
    // Launch previews are explicit interactive demos without Clock Bedtime touch-wake
    // handlers, so keep Bedtime disabled on them (#1283).
    let mut preview_settings = settings.clone();
    preview_settings.clock.bedtime = engine_common::ClockBedtimeSettings::default();
    // This preview builds its own launch pad on a fresh floor.
    let mut host = live(
        seed,
        &preview_settings,
        viewport,
        ScenarioStartMode::Normal,
        time,
    );
    let _ = host.state.admit_evergreen();
    if !host.state.start_spaceling_launch() {
        return Err(ScenarioCreateError::RuntimeInitialization {
            name: "clock-launch",
            detail: "Could not build the elevated timber launch trestle on the Clock floor".into(),
        });
    }
    Ok(Box::new(host))
}

fn create_crewed_launch(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    if matches!(mode, ScenarioStartMode::Benchmark(_)) {
        return Err(ScenarioCreateError::BenchmarkUnsupported {
            name: "clock-crewed-launch",
        });
    }
    let time = TimeSource::from_override(std::env::var("SPACEWARS_CLOCK_TIME").ok().as_deref());
    let mut preview_settings = settings.clone();
    preview_settings.clock.bedtime = engine_common::ClockBedtimeSettings::default();
    let mut host = live(
        seed,
        &preview_settings,
        viewport,
        ScenarioStartMode::Normal,
        time,
    );
    let _ = host.state.admit_evergreen();
    if !host.state.start_spaceling_crewed_launch() {
        return Err(ScenarioCreateError::RuntimeInitialization {
            name: "clock-crewed-launch",
            detail: "Could not build the elevated Tier-2 heavy launch complex on the Clock floor"
                .into(),
        });
    }
    Ok(Box::new(host))
}

/// Deterministic Clock constructor for offline stage filming (`engine-client --film`).
/// Isolates ambient `SPACEWARS_CLOCK_*` fixture env vars and uses a scripted
/// `TimeSource` instead of the host wall clock or device time service.
pub(crate) fn create_for_film(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    time: TimeSource,
) -> Box<dyn ClientScenario> {
    let mut state = ClockScenario::init(
        ClockConfig {
            ceiling_sunlight: true,
            lamp_plant_light: true,
            lightning: true,
            ceiling_optics: false,
            grass_inspection: false,
            favorable_grass_fixture: false,
            restore_presents: false,
            fonts: settings.clock.fonts,
            aspect_ratio: viewport.aspect_ratio(),
            water_lab: scenario_clock::ClockWaterLab::from_override(None),
            arena_fixture: scenario_clock::arena_fixture::FixtureStart::from_override(None),
            chess_fixture: scenario_clock::chess::Fixture::from_override(None),
            duck_debug_overlay: false,
            duck_direct_flap_landing: false,
            duck_jump_profile: None,
            time_format: settings.clock.time_format,
            show_date: settings.clock.show_date,
            week_start: settings.clock.week_start,
            duck_course_pattern: None,
            event_profile: settings.clock.event_profile,
            events: settings.clock.events,
            marquee_preset: settings.clock.marquee_preset,
            marquee_message: settings.clock.marquee_message,
            rain_amount: settings.clock.rain_amount,
            snow_amount: settings.clock.snow_amount,
            crow_water_tolerance: settings.clock.crow_water_tolerance,
            crow_brains: settings.clock.crow_brains,
            tank_brains: settings.clock.tank_brains,
            duck_brains: settings.clock.duck_brains,
            lamps: settings.clock.lamps,
            afterglow: settings.clock.afterglow,
            life_preset: settings.clock.life_preset,
            theme: settings.clock.theme,
            bedtime: settings.clock.bedtime.normalized(),
        },
        seed,
    );
    state.set_viewport(viewport.width, viewport.height);
    let now = ClockTime::now(&time);
    ClockScenario::step(&mut state, &now.actions(None), Duration::ZERO);
    let duck_brain = Some(ClockDuckBrainHost::configured(
        settings.creature_brains.clock_duck_brain.clone(),
        settings.clock.duck_brains,
        seed,
        None,
    ));
    let crow_brain = Some(ClockCrowBrainHost::configured(
        settings.creature_brains.clock_crow_brain.clone(),
        settings.clock.crow_brains,
        seed,
        None,
    ));
    let tank_brain = Some(ClockTankBrainHost::configured(
        settings.creature_brains.clock_tank_brain.clone(),
        settings.clock.tank_brains,
        seed,
        None,
    ));
    Box::new(ClockClientScenario {
        state,
        time,
        last_emitted: Cell::new(Some(now)),
        benchmark: None,
        stations: ClockStationBridge::default(),
        duck_brain,
        crow_brain,
        tank_brain,
        leases: crate::director::LeaseTable::default(),
        scripted_duck_lease_claimed: false,
        scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
        scripted_tank_lease_claimed: [false; 2],
    })
}

/// A Clock that shows only the time its source vouches for, from its first
/// frame on, so a kiosk without one never flashes the host's clock.
fn live(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    time: TimeSource,
) -> ClockClientScenario {
    let grass_fixture = std::env::var("SPACEWARS_CLOCK_GRASS_FIXTURE").unwrap_or_default();
    let mut state = ClockScenario::init(
        ClockConfig {
            ceiling_sunlight: grass_fixture != "shortage-v1",
            lamp_plant_light: grass_fixture != "shortage-v1"
                && !std::env::var("SPACEWARS_CLOCK_LAMP_PLANT_LIGHT").is_ok_and(|v| v == "0"),
            lightning: !std::env::var("SPACEWARS_CLOCK_LIGHTNING").is_ok_and(|v| v == "0"),
            ceiling_optics: std::env::var("SPACEWARS_CLOCK_CEILING_OPTICS").is_ok_and(|v| v == "1"),
            grass_inspection: std::env::var("SPACEWARS_CLOCK_GRASS_INSPECT")
                .is_ok_and(|v| v == "1"),
            favorable_grass_fixture: grass_fixture == "favorable-v1",
            restore_presents: mode == ScenarioStartMode::Live,
            fonts: settings.clock.fonts,
            aspect_ratio: viewport.aspect_ratio(),
            water_lab: scenario_clock::ClockWaterLab::from_override(
                std::env::var("SPACEWARS_CLOCK_WATER_LAB").ok().as_deref(),
            ),
            arena_fixture: scenario_clock::arena_fixture::FixtureStart::from_override(
                std::env::var("SPACEWARS_CLOCK_ARENA_FIXTURE")
                    .ok()
                    .as_deref(),
            ),
            chess_fixture: scenario_clock::chess::Fixture::from_override(
                std::env::var("SPACEWARS_CLOCK_CHESS_FIXTURE")
                    .ok()
                    .as_deref(),
            ),
            duck_debug_overlay: std::env::var("SPACEWARS_CLOCK_DUCK_DEBUG")
                .is_ok_and(|value| value == "1"),
            duck_direct_flap_landing: std::env::var("SPACEWARS_CLOCK_DUCK_FLAP_DETOUR")
                .is_ok_and(|value| value == "direct-landing"),
            duck_jump_profile: duck_jump_profile(
                std::env::var("SPACEWARS_CLOCK_DUCK_PROFILE")
                    .ok()
                    .as_deref(),
            ),
            time_format: settings.clock.time_format,
            show_date: settings.clock.show_date,
            week_start: settings.clock.week_start,
            duck_course_pattern: duck_course_pattern(
                std::env::var("SPACEWARS_CLOCK_DUCK_COURSE").ok().as_deref(),
            ),
            event_profile: settings.clock.event_profile,
            events: settings.clock.events,
            marquee_preset: settings.clock.marquee_preset,
            marquee_message: settings.clock.marquee_message,
            rain_amount: settings.clock.rain_amount,
            snow_amount: settings.clock.snow_amount,
            crow_water_tolerance: settings.clock.crow_water_tolerance,
            crow_brains: settings.clock.crow_brains,
            tank_brains: settings.clock.tank_brains,
            duck_brains: settings.clock.duck_brains,
            lamps: settings.clock.lamps,
            afterglow: settings.clock.afterglow,
            life_preset: settings.clock.life_preset,
            theme: settings.clock.theme,
            bedtime: settings.clock.bedtime.normalized(),
        },
        seed,
    );
    state.set_viewport(viewport.width, viewport.height);
    // Both reference sequences measure one plant step per second. The
    // ceiling fixture keeps the room light and water supply unchanged.
    if matches!(
        grass_fixture.as_str(),
        "shortage-v1" | "ceiling-v1" | "recovery-v1"
    ) {
        state.set_plant_playback(scenario_clock::grass::PlantPlayback::OnePerSecond);
    }
    if grass_fixture == "recovery-v1" {
        state.start_grass_recovery_trial();
    }
    if grass_fixture == "shortage-v1" {
        state.set_plant_conditions(0, [0; 2]);
    }
    let now = ClockTime::now(&time);
    ClockScenario::step(&mut state, &now.actions(None), Duration::ZERO);
    let duck_brain = Some(ClockDuckBrainHost::configured(
        settings.creature_brains.clock_duck_brain.clone(),
        settings.clock.duck_brains,
        seed,
        None,
    ));
    let crow_brain = Some(ClockCrowBrainHost::configured(
        settings.creature_brains.clock_crow_brain.clone(),
        settings.clock.crow_brains,
        seed,
        None,
    ));
    let tank_brain = Some(ClockTankBrainHost::configured(
        settings.creature_brains.clock_tank_brain.clone(),
        settings.clock.tank_brains,
        seed,
        None,
    ));
    ClockClientScenario {
        state,
        time,
        last_emitted: Cell::new(Some(now)),
        benchmark: None,
        stations: ClockStationBridge::default(),
        duck_brain,
        crow_brain,
        tank_brain,
        leases: crate::director::LeaseTable::default(),
        scripted_duck_lease_claimed: false,
        scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
        scripted_tank_lease_claimed: [false; 2],
    }
}

fn duck_jump_profile(value: Option<&str>) -> Option<engine_common::ClockDuckJumpProfile> {
    match value {
        Some("careful") => Some(engine_common::ClockDuckJumpProfile::Careful),
        Some("flowing") => Some(engine_common::ClockDuckJumpProfile::Flowing),
        _ => None,
    }
}

/// Parses `SPACEWARS_CLOCK_DUCK_COURSE` for live standalone Clock Duck visits.
/// `ClockDuckCoursePattern::Tanks` is excluded because it is a multi-event
/// training course (live Clock launches Duck + Tanks coexistence via `--event
/// tanks` alongside `--event duck` or player takeover).
fn duck_course_pattern(value: Option<&str>) -> Option<engine_common::ClockDuckCoursePattern> {
    value
        .and_then(engine_common::ClockDuckCoursePattern::parse_slug)
        .filter(|pattern| *pattern != engine_common::ClockDuckCoursePattern::Tanks)
}

impl ClientScenario for ClockClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        if self.state.is_crewed_launch_preview() {
            &CREWED_LAUNCH_REGISTRATION
        } else if self.state.is_launch_preview() {
            &LAUNCH_REGISTRATION
        } else {
            &REGISTRATION
        }
    }

    fn tick_model(&self) -> TickModel {
        ClockScenario::tick_model()
    }

    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        if let Some(driver) = &mut self.benchmark {
            let scripted = if dt.is_zero() {
                Vec::new()
            } else {
                driver.next_actions(&mut self.state)
            };
            return ClockScenario::step(&mut self.state, &scripted, dt);
        }
        let spider_was_present = self.state.spider_state().is_some();
        if !dt.is_zero() {
            self.prepare_brains_and_leases(actions);
        }
        let result = ClockScenario::step(&mut self.state, actions, dt);
        if !dt.is_zero() {
            self.advance_leases_post_step(spider_was_present);
        }
        self.stations.poll(&mut self.state);
        result
    }

    fn bind_stations(&mut self, link: crate::station_controls::Link) {
        if self.benchmark.is_none() {
            self.stations.bind(link, &mut self.state);
        }
    }

    fn runtime_diagnostics(&self) -> String {
        let mut diag = self.stations.diagnostics(&self.state);
        if let Some(brain) = &self.duck_brain
            && let Some(roster) = &brain.roster
        {
            diag.push_str(&format!(
                "\nclock_duck_brain={}\nclock_duck_roster={}\nclock_duck_brain_decisions={}",
                brain.active_label(),
                roster.drivers().len(),
                brain.decisions,
            ));
        }
        if let Some(brain) = &self.crow_brain
            && let Some(roster) = &brain.roster
        {
            diag.push_str(&format!(
                "\nclock_crow_brain={}\nclock_crow_roster={}\nclock_crow_brain_decisions={}",
                brain.active_label(),
                roster.drivers().len(),
                brain.decisions,
            ));
        }
        if let Some(brain) = &self.tank_brain
            && let Some(roster) = &brain.roster
        {
            diag.push_str(&format!(
                "\nclock_tank_brain={}\nclock_tank_roster={}\nclock_tank_brain_decisions={}",
                brain.active_label(),
                roster.drivers().len(),
                brain.decisions,
            ));
        }
        if let Some(state) = self.state.stranded_state() {
            if let Some(launch) = state.spaceling.and_then(|p| p.launch) {
                diag.push_str(&format!(
                    "\nclock_launch_stage={:?}\nclock_launch_fuel_grams={}\nclock_launch_departed={}",
                    launch.stage, launch.fuel_grams, launch.departed,
                ));
            }
            if let Some(crew) = state.spaceling.and_then(|p| p.crew_launch) {
                diag.push_str(&format!(
                    "\nclock_crew_launch_stage={:?}\nclock_crew_launch_foundry_anchored={}\nclock_crew_launch_canopy_mounted={}\nclock_crew_launch_casts={}\nclock_crew_launch_core_mounted={}\nclock_crew_launch_fuel_grams={}\nclock_crew_launch_harnessed={}\nclock_crew_launch_separated={}\nclock_crew_launch_escaped={}",
                    crew.stage,
                    crew.foundry_anchored,
                    crew.canopy_mounted,
                    crew.casts_completed,
                    crew.core_mounted,
                    crew.fuel_grams,
                    crew.harnessed,
                    crew.separated,
                    crew.escaped,
                ));
            }
            if let Some(monument) = state.monument {
                diag.push_str(&format!(
                    "\nclock_monument_launches={}\nclock_monument_intact={}\nclock_monument_repairable={}\nclock_monument_foundry_anchored={}\nclock_monument_canopy_intact={}\nclock_monument_sled_locked={}\nclock_monument_tank_salvageable={}\nclock_monument_tank_salvaged={}\nclock_monument_booster_salvageable={}\nclock_monument_ingot_salvaged={}\nclock_monument_timber_salvageable={}\nclock_monument_timber_salvaged={}",
                    monument.launches_completed,
                    monument.intact,
                    monument.repairable,
                    monument.foundry_anchored,
                    monument.canopy_intact,
                    monument.sled_locked,
                    monument.tank_salvageable,
                    monument.tank_salvaged,
                    monument.booster_salvageable,
                    monument.ingot_salvaged,
                    monument.timber_salvageable,
                    monument.timber_salvaged,
                ));
            }
            if state.accounting.escaped_by_rocket > 0 {
                diag.push_str(&format!(
                    "\nclock_escaped_by_rocket={}",
                    state.accounting.escaped_by_rocket
                ));
            }
        }
        diag
    }

    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        let next_event = input.take_clock_next_event_requested();
        let player_duck = input.take_clock_player_duck_requested();
        let player_crow = input.take_clock_player_crow_requested();
        if self.benchmark.is_some() {
            return Vec::new();
        }
        let mut actions = self.actions_for_now();
        if next_event {
            actions.push(ClockAction::next_event());
        } else if let Some(player) = player_duck {
            actions.push(ClockAction::toggle_player_duck(player));
        } else if let Some(player) = player_crow {
            actions.push(ClockAction::toggle_player_crow(player));
        }
        if let Some(controls) = input.clock_duck_input(self.state.player_duck_session()) {
            actions.push(ClockAction::player_duck_input(controls));
        }
        if let Some(controls) = input.clock_crow_input(self.state.player_crow_session()) {
            actions.push(ClockAction::player_crow_input(controls));
        }
        actions
    }

    fn benchmark_counts(&self) -> Option<super::BenchmarkCounts> {
        Some(super::BenchmarkCounts {
            bodies: self.state.body_count(),
            colliders: self.state.collider_count(),
            clock_event_active: self.state.event_kind().is_some()
                || self.state.has_duck_visit()
                || self.state.has_player_crow(),
            ..Default::default()
        })
    }

    /// The run's arena step, and a Tanks fight's contact charges. Clock's
    /// other work has no timers.
    fn benchmark_step_metrics(&self) -> Option<super::BenchmarkStepMetrics> {
        let arena = self.state.last_arena_step_metrics();
        let tanks = self.state.tanks_contact_times().unwrap_or_default();
        Some(super::BenchmarkStepMetrics {
            physics_time: arena.wall_time,
            rapier_step_time: arena.rapier_step_time,
            rapier_update_time: arena.update_time,
            rapier_user_changes_time: arena.user_changes_time,
            rapier_kinematic_interpolation_time: arena.kinematic_interpolation_time,
            rapier_collision_detection_time: arena.collision_detection_time,
            rapier_broad_phase_time: arena.broad_phase_time,
            rapier_final_broad_phase_time: arena.final_broad_phase_time,
            rapier_narrow_phase_time: arena.narrow_phase_time,
            rapier_island_time: arena.island_time,
            rapier_island_constraints_time: arena.island_constraints_time,
            rapier_solver_time: arena.solver_time,
            capture_time: arena.capture_time,
            contact_bind_time: tanks.bind,
            contact_price_time: tanks.price,
            ..Default::default()
        })
    }

    fn render_frames(&self, _viewport: Viewport) -> Vec<RenderFrame> {
        vec![ClockScenario::render_frame(&self.state)]
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }

    fn set_viewport(&mut self, viewport: Viewport) {
        self.state.set_viewport(viewport.width, viewport.height);
    }

    fn clock_state(&self) -> Option<spacewars_control::ClockState> {
        Some(spacewars_control::ClockState {
            schema_version: spacewars_control::CLOCK_STATE_SCHEMA_VERSION,
            scenario_revision: 0, // Stamped by the host, not the scenario.
            paused: false,
            settings: self.state.settings(),
            active_font: self.state.active_font(),
            profile: match self.state.event_profile() {
                engine_common::ClockEventProfile::Off => "off",
                engine_common::ClockEventProfile::Calm => "calm",
                engine_common::ClockEventProfile::Demo => "demo",
            }
            .into(),
            lifecycle: self.state.lifecycle().as_str().into(),
            event_kind: self.state.event_kind(),
            phase: self.state.event_phase().map(|phase| phase.as_str().into()),
            event_id: self.state.event_id(),
            phase_tick: self.state.phase_tick(),
            simulation_tick: self.state.simulation_tick(),
            next_event_tick: self.state.next_event_tick(),
            events: scenario_clock::EVENT_CATALOG
                .iter()
                .map(|event| spacewars_control::ClockEventInfo {
                    kind: event.kind,
                    label: event.kind.label().into(),
                    effect: event.effect.as_str().into(),
                    trigger: event.trigger,
                    duration_ticks: self.state.event_duration_ticks(event.kind),
                    cooldown_ticks: event.cooldown_ticks,
                    enabled: self.state.event_enabled(event.kind),
                    blocked_by_player: self.state.event_blocked_by_player(event.kind),
                    blocked_by_duck: self.state.event_blocked_by_duck(event.kind),
                    blocked_by_crow: self.state.event_blocked_by_crow(event.kind),
                    blocked_by_tanks: self.state.event_blocked_by_tanks(event.kind),
                    blocked_by_spider: self.state.event_blocked_by_spider(event.kind),
                    blocked_by_chess: self.state.events_blocked_by_chess(),
                    blocked_by_life: self.state.event_blocked_by_life(event.kind),
                    blocked_by_sheep: self.state.event_blocked_by_sheep(event.kind),
                    blocked_by_calendar: self.state.calendar_block(event.kind),
                    blocked_by_arena: self.state.event_blocked_by_arena(event.kind),
                    blocked_by_unknown_time: self.state.event_blocked_by_unknown_time(event.kind),
                    automatic_ready_at_tick: self.state.event_ready_at_tick(event.kind),
                })
                .collect(),
            palette_rgb: {
                let fill = self.state.palette().fill;
                [fill.r, fill.g, fill.b].map(|channel| (channel * 255.0).round() as u8)
            },
            body_count: self.state.body_count(),
            collider_count: self.state.collider_count(),
            floor: self.state.floor_mode(),
            arena: Some(self.state.arena_state()),
            digit_surfaces: Some(self.state.digit_surface_state()),
            meltdown: self.state.meltdown_state(),
            duck: self.state.duck_state(),
            crow: self.state.crow_state(),
            crows: self.state.crow_states(),
            stranded: self.state.stranded_state(),
            spider: self.state.spider_state(),
            chess: self.state.chess_state(),
            chess_run: Some(self.state.chess_run_state()),
            explosion: self.state.explosion_state(),
            coins: self.state.coins_state(),
            lamps: Some(self.state.lamps_state()),
            theme: Some(self.state.theme_state()),
            tanks: self.state.tanks_state(),
            player_duck: self.state.player_duck_state(),
            automatic_events_suspended: self.state.automatic_events_suspended(),
            marquee: self.state.marquee_state(),
            digit_slide: self.state.digit_slide_state(),
            cell_swap: self.state.cell_swap_state(),
            life: self.state.life_state(),
            counting_sheep: self.state.sheep_state(),
            calendar: self.state.calendar_state(),
            night_sky: self.state.night_sky_state(),
            grass: Some(self.state.grass_state()),
            snow: self.state.snow_state(),
            rain: self.state.rain_state(),
            aquarium: self.state.aquarium_state(),
            slot_machine: self.state.slot_machine_state(),
            presents: self.state.presents_state(),
            presents_blocked_by_arena: self.state.presents_blocked_by_arena(),
            presents_action_sequence: self.state.presents_action_sequence(),
            reading: self
                .state
                .reading()
                .map(|reading| [reading.hour(), reading.minute(), reading.second()]),
            // The dashes of an unknown time aren't digits.
            display_digits: self
                .state
                .display()
                .digits
                .map(|digit| digit.filter(|digit| *digit != scenario_clock::DASH)),
            time_unknown: self.state.time_unknown(),
            date: self
                .state
                .reading()
                .and_then(ClockReading::date)
                .map(ClockDate::parts),
            date_label: self.state.date_label().map(str::to_owned),
            can_trigger: self.state.can_trigger_event(),
            trigger_pending: false,
            presents_pending: false,
            settings_pending: false,
            settings_error: None,
        })
    }

    fn snapshot_leases(&self) -> Option<crate::director::LeaseTable> {
        Some(self.leases.clone())
    }

    fn restore_leases(&mut self, leases: crate::director::LeaseTable) {
        self.leases = leases;
    }

    fn preflight_scene_cue_op(
        &self,
        op: &super::WorkerSceneOp,
    ) -> Result<(), super::SceneBrainError> {
        use spacewars_control::{DirectorDirective, DirectorEmote};
        match op {
            super::WorkerSceneOp::Brain { request, .. } => {
                let actor = request.actor.trim();
                let spec = request.brain.trim();
                if actor == "clock.duck" {
                    let dir = self
                        .duck_brain
                        .as_ref()
                        .and_then(|b| b.library_dir_override.as_deref());
                    crate::creature_brain_host::resolve_explicit_roster_with_dir(
                        dir,
                        spec,
                        CreatureTask::ClockDuck,
                        BodyProfile::duck(),
                    )
                    .map_err(super::SceneBrainError::InvalidRequest)?;
                    Ok(())
                } else if actor == "clock.crow" {
                    let dir = self
                        .crow_brain
                        .as_ref()
                        .and_then(|b| b.library_dir_override.as_deref());
                    crate::creature_brain_host::resolve_explicit_roster_with_dir(
                        dir,
                        spec,
                        CreatureTask::ClockCrow,
                        BodyProfile::crow(),
                    )
                    .map_err(super::SceneBrainError::InvalidRequest)?;
                    Ok(())
                } else if let Some(rest) = actor.strip_prefix("clock.crow:") {
                    let member: usize = rest.parse().map_err(|_| {
                        super::SceneBrainError::InvalidRequest(format!(
                            "invalid crow member index in {actor:?}"
                        ))
                    })?;
                    if member >= engine_common::CLOCK_MAX_CROWS {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "crow member {member} out of range (max {})",
                            engine_common::CLOCK_MAX_CROWS - 1
                        )));
                    }
                    let dir = self
                        .crow_brain
                        .as_ref()
                        .and_then(|b| b.library_dir_override.as_deref());
                    crate::creature_brain_host::resolve_explicit_driver_with_dir(
                        dir,
                        spec,
                        Some(CreatureTask::ClockCrow),
                        BodyProfile::crow(),
                    )
                    .map_err(super::SceneBrainError::InvalidRequest)?;
                    Ok(())
                } else if actor == "clock.tank" {
                    let dir = self
                        .tank_brain
                        .as_ref()
                        .and_then(|b| b.library_dir_override.as_deref());
                    crate::creature_brain_host::resolve_explicit_roster_with_dir(
                        dir,
                        spec,
                        CreatureTask::ClockTank,
                        BodyProfile::tank(),
                    )
                    .map_err(super::SceneBrainError::InvalidRequest)?;
                    Ok(())
                } else if let Some(rest) = actor.strip_prefix("clock.tank:") {
                    let slot: usize = rest.parse().map_err(|_| {
                        super::SceneBrainError::InvalidRequest(format!(
                            "invalid tank slot index in {actor:?}"
                        ))
                    })?;
                    if slot >= 2 {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "tank slot {slot} out of range (expected 0 or 1)"
                        )));
                    }
                    let dir = self
                        .tank_brain
                        .as_ref()
                        .and_then(|b| b.library_dir_override.as_deref());
                    crate::creature_brain_host::resolve_explicit_driver_with_dir(
                        dir,
                        spec,
                        Some(CreatureTask::ClockTank),
                        BodyProfile::tank(),
                    )
                    .map_err(super::SceneBrainError::InvalidRequest)?;
                    Ok(())
                } else {
                    Err(super::SceneBrainError::InvalidRequest(format!(
                        "unknown Clock actor {actor:?}; expected clock.duck, clock.crow[:<member>], or clock.tank[:<slot>]"
                    )))
                }
            }
            super::WorkerSceneOp::Direct { request, .. } => {
                request
                    .goal
                    .validate()
                    .map_err(|e| super::SceneBrainError::InvalidRequest(e.to_string()))?;
                let actor = request.actor.trim();
                let directive = request.goal.directive;
                if actor == "clock.duck" {
                    if !matches!(
                        directive,
                        DirectorDirective::GoTo
                            | DirectorDirective::Follow
                            | DirectorDirective::Hold
                            | DirectorDirective::Dwell
                            | DirectorDirective::Exit
                            | DirectorDirective::Emote
                    ) {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "directive {:?} is not supported on clock.duck",
                            directive.as_str()
                        )));
                    }
                    if directive == DirectorDirective::Emote {
                        let emote = request.goal.emote.unwrap_or(DirectorEmote::Hop);
                        if !matches!(
                            emote,
                            DirectorEmote::Hop | DirectorEmote::Dive | DirectorEmote::Look
                        ) {
                            return Err(super::SceneBrainError::InvalidRequest(format!(
                                "emote {:?} is not supported on clock.duck; supported emotes: hop, dive, look",
                                emote.as_str()
                            )));
                        }
                    }
                } else if actor == "clock.crow"
                    || actor
                        .strip_prefix("clock.crow:")
                        .and_then(|s| s.parse::<usize>().ok())
                        .is_some_and(|m| m < engine_common::CLOCK_MAX_CROWS)
                {
                    if !matches!(
                        directive,
                        DirectorDirective::GoTo
                            | DirectorDirective::Follow
                            | DirectorDirective::Hold
                            | DirectorDirective::Perch
                            | DirectorDirective::Peck
                            | DirectorDirective::Exit
                            | DirectorDirective::Emote
                    ) {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "directive {:?} is not supported on clock.crow",
                            directive.as_str()
                        )));
                    }
                    if directive == DirectorDirective::Emote {
                        let emote = request.goal.emote.unwrap_or(DirectorEmote::Hop);
                        if !matches!(
                            emote,
                            DirectorEmote::Hop | DirectorEmote::Flap | DirectorEmote::Look
                        ) {
                            return Err(super::SceneBrainError::InvalidRequest(format!(
                                "emote {:?} is not supported on clock.crow; supported emotes: hop, flap, look",
                                emote.as_str()
                            )));
                        }
                    }
                } else if actor == "clock.spider" {
                    if !matches!(
                        directive,
                        DirectorDirective::GoTo
                            | DirectorDirective::Perch
                            | DirectorDirective::Follow
                            | DirectorDirective::Hold
                            | DirectorDirective::Emote
                            | DirectorDirective::Exit
                    ) {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "directive {:?} is not supported on clock.spider",
                            directive.as_str()
                        )));
                    }
                    if directive == DirectorDirective::Emote {
                        let emote = request.goal.emote.unwrap_or(DirectorEmote::Dive);
                        if !matches!(emote, DirectorEmote::Dive | DirectorEmote::Hop) {
                            return Err(super::SceneBrainError::InvalidRequest(format!(
                                "emote {:?} is not supported on clock.spider; supported emotes: dive, hop",
                                emote.as_str()
                            )));
                        }
                    }
                } else if actor == "clock.lamp:left" || actor == "clock.lamp:right" {
                    if !matches!(
                        directive,
                        DirectorDirective::GoTo
                            | DirectorDirective::Follow
                            | DirectorDirective::Hold
                    ) {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "directive {:?} is not supported on {actor}",
                            directive.as_str()
                        )));
                    }
                } else if actor
                    .strip_prefix("clock.tank:")
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_some_and(|s| s < 2)
                {
                    if !matches!(
                        directive,
                        DirectorDirective::GoTo
                            | DirectorDirective::Follow
                            | DirectorDirective::Hold
                            | DirectorDirective::Engage
                    ) {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "directive {:?} is not supported on clock.tank",
                            directive.as_str()
                        )));
                    }
                } else {
                    return Err(super::SceneBrainError::InvalidRequest(format!(
                        "unknown Clock actor {actor:?}; expected clock.duck, clock.crow[:<member>], clock.spider, clock.tank:<0|1>, or clock.lamp:<left|right>"
                    )));
                }
                Ok(())
            }
            super::WorkerSceneOp::Clear { request, .. } => {
                if let Some(raw) = request
                    .actor
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let valid = raw == "clock.duck"
                        || raw == "clock.crow"
                        || raw == "clock.spider"
                        || raw == "clock.tank"
                        || raw == "clock.lamp"
                        || raw == "clock.lamp:left"
                        || raw == "clock.lamp:right"
                        || raw
                            .strip_prefix("clock.crow:")
                            .and_then(|s| s.parse::<usize>().ok())
                            .is_some_and(|m| m < engine_common::CLOCK_MAX_CROWS)
                        || raw
                            .strip_prefix("clock.tank:")
                            .and_then(|s| s.parse::<usize>().ok())
                            .is_some_and(|s| s < 2);
                    if !valid {
                        return Err(super::SceneBrainError::InvalidRequest(format!(
                            "unknown Clock actor {raw:?}"
                        )));
                    }
                }
                Ok(())
            }
        }
    }

    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        let reading = self.state.reading();
        let time_label = reading.map(|r| r.time_label(self.state.time_format()));
        let display_digits = self
            .state
            .display()
            .digits
            .map(|digit| digit.filter(|digit| *digit != scenario_clock::DASH));
        let digit_bounds = self.state.scene_digit_bounds();
        let digits = (0..digit_bounds.len())
            .map(|slot| spacewars_control::SceneClockDigit {
                slot,
                value: display_digits[slot],
                bounds: digit_bounds[slot],
            })
            .collect();
        let configured_brains = spacewars_control::SceneClockBrainConfig {
            duck: self
                .duck_brain
                .as_ref()
                .map_or_else(|| "scripted".into(), ClockDuckBrainHost::configured_label),
            crow: self
                .crow_brain
                .as_ref()
                .map_or_else(|| "scripted".into(), ClockCrowBrainHost::configured_label),
            tank: self
                .tank_brain
                .as_ref()
                .map_or_else(|| "scripted".into(), ClockTankBrainHost::configured_label),
        };
        let theme = match self.state.theme() {
            engine_common::ClockTheme::Normal => "normal",
            engine_common::ClockTheme::Christmas => "christmas",
        };
        let mut actors = Vec::new();

        // Duck (player or automatic visit) — always reported in canonical world meters.
        if let Some(player_duck) = self.state.player_duck_state() {
            if let Some((pos, vel, energy, _)) = self.state.duck_scene_motion() {
                let posture = if player_duck.submerged_milli > 150 {
                    "swimming"
                } else if player_duck.duck.grounded {
                    "grounded"
                } else {
                    "airborne"
                };
                actors.push(spacewars_control::SceneActor {
                    id: "clock.duck".into(),
                    kind: spacewars_control::SceneActorKind::Duck,
                    seat: Some(usize::from(player_duck.player.saturating_sub(1))),
                    pos,
                    vel,
                    posture: posture.into(),
                    health: None,
                    energy: Some(energy),
                    controller: spacewars_control::SceneActorController::Human,
                    brain: None,
                    facing: self
                        .state
                        .duck_facing_right()
                        .map(|r| if r { "right" } else { "left" }.into()),
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: self.leases.status("clock.duck"),
                });
            }
        } else if let Some(duck) = self.state.duck_state()
            && let Some((pos, vel, energy, submerged)) = self.state.duck_scene_motion()
        {
            let posture = if submerged {
                "swimming"
            } else if duck.grounded {
                "grounded"
            } else {
                "airborne"
            };
            let is_c3 =
                self.state.duck_brain_controls_active() && !self.scripted_duck_lease_claimed;
            let (controller, brain) = if is_c3 {
                (
                    spacewars_control::SceneActorController::C3,
                    self.duck_brain
                        .as_ref()
                        .map(|b| b.active_label().to_owned()),
                )
            } else {
                (
                    spacewars_control::SceneActorController::Scripted,
                    Some("scripted".into()),
                )
            };
            let current_goal = self
                .leases
                .get("clock.duck")
                .filter(|lease| lease.is_executing())
                .and_then(|lease| {
                    self.resolve_effective_duck_target(
                        lease,
                        Some(engine_core::Vec2::new(pos[0], pos[1])),
                    )
                    .map(|p| spacewars_control::SceneGoalSummary {
                        kind: lease.goal.directive.as_str().into(),
                        pos: Some([p.x, p.y]),
                        label: Some(lease.goal.target.format_compact()),
                    })
                })
                .or_else(|| {
                    self.state
                        .duck_live_goal()
                        .map(|g| spacewars_control::SceneGoalSummary {
                            kind: "navigate".into(),
                            pos: Some([g.position.x, g.position.y]),
                            label: None,
                        })
                });
            actors.push(spacewars_control::SceneActor {
                id: "clock.duck".into(),
                kind: spacewars_control::SceneActorKind::Duck,
                seat: None,
                pos,
                vel,
                posture: posture.into(),
                health: None,
                energy: Some(energy),
                controller,
                brain,
                facing: self
                    .state
                    .duck_facing_right()
                    .map(|r| if r { "right" } else { "left" }.into()),
                saying: None,
                detail: None,
                current_goal,
                lease: self.leases.status("clock.duck"),
            });
        }

        // Crows (player crow or automatic/neural flock)
        if let Some(player_crow) = self.state.player_crow_state() {
            actors.push(spacewars_control::SceneActor {
                id: "clock.crow:0".into(),
                kind: spacewars_control::SceneActorKind::Crow,
                seat: Some(usize::from(player_crow.player.saturating_sub(1))),
                pos: [
                    player_crow.position_milli[0] as f32 / 1000.0,
                    player_crow.position_milli[1] as f32 / 1000.0,
                ],
                vel: [
                    player_crow.velocity_milli[0] as f32 / 1000.0,
                    player_crow.velocity_milli[1] as f32 / 1000.0,
                ],
                posture: player_crow.phase.as_str().into(),
                health: None,
                energy: Some((f32::from(player_crow.energy_milli) / 1000.0).clamp(0.0, 1.0)),
                controller: spacewars_control::SceneActorController::Human,
                brain: None,
                facing: Some(
                    if player_crow.facing_right {
                        "right"
                    } else {
                        "left"
                    }
                    .into(),
                ),
                saying: None,
                detail: None,
                current_goal: None,
                lease: self
                    .leases
                    .status("clock.crow:0")
                    .or_else(|| self.leases.status("clock.crow")),
            });
        } else {
            let is_c3_flock = self.state.crow_brain_controls_active();
            for crow in self.state.crow_states() {
                let member = usize::from(crow.member);
                let member_id = format!("clock.crow:{member}");
                let kin = self.state.crow_scene_kinematics(member);
                let pos = kin.map_or(
                    [
                        crow.position_milli[0] as f32 / 1000.0,
                        crow.position_milli[1] as f32 / 1000.0,
                    ],
                    |(p, _, _, _)| p,
                );
                let vel = kin.map_or([0.0, 0.0], |(_, v, _, _)| v);
                let energy = kin.and_then(|(_, _, e, _)| e);
                let active_lease = self
                    .leases
                    .get(&member_id)
                    .filter(|l| l.is_executing())
                    .or_else(|| self.leases.get("clock.crow").filter(|l| l.is_executing()));
                let current_goal = active_lease
                    .and_then(|lease| {
                        self.resolve_effective_crow_target(
                            lease,
                            Some(member),
                            Some(engine_core::Vec2::new(pos[0], pos[1])),
                        )
                        .map(|p| spacewars_control::SceneGoalSummary {
                            kind: lease.goal.directive.as_str().into(),
                            pos: Some([p.x, p.y]),
                            label: Some(lease.goal.target.format_compact()),
                        })
                    })
                    .or_else(|| {
                        kin.and_then(|(_, _, _, g)| {
                            g.map(|(kind, p)| spacewars_control::SceneGoalSummary {
                                kind: kind.into(),
                                pos: Some(p),
                                label: None,
                            })
                        })
                    });
                let (controller, brain) = if is_c3_flock
                    && let Some(slug) = self
                        .crow_brain
                        .as_ref()
                        .and_then(|b| b.member_drivers.get(member))
                        .and_then(Option::as_ref)
                        .map(|d| d.slug().to_owned())
                {
                    (spacewars_control::SceneActorController::C3, Some(slug))
                } else {
                    (
                        spacewars_control::SceneActorController::Scripted,
                        Some("scripted".into()),
                    )
                };
                let active_lease = self
                    .leases
                    .get(&member_id)
                    .or_else(|| self.leases.get("clock.crow"))
                    .filter(|l| l.is_executing());
                let lease = self
                    .leases
                    .status(&member_id)
                    .or_else(|| self.leases.status("clock.crow"));
                let floor_y = self.state.scene_floor_y();
                let digit_bounds = self.state.scene_digit_bounds();
                let digit_band_bottom = digit_bounds
                    .iter()
                    .map(|b| b[1])
                    .fold(f32::INFINITY, f32::min);
                let digit_slot_for_point = |pt: [f32; 2]| -> Option<usize> {
                    (pt[1] > floor_y + 12.0).then(|| {
                        digit_bounds.iter().enumerate().find_map(|(slot, b)| {
                            (pt[0] >= b[0] - 2.5
                                && pt[0] <= b[2] + 2.5
                                && pt[1] >= b[1] - 2.5
                                && pt[1] <= b[3] + 3.0)
                                .then_some(slot)
                        })
                    })?
                };
                // N5: Only emit confirmed physical support (`digit={s}` / `ground`)
                // when the crow is actually perched or pecking. While airborne,
                // report an unambiguous `to=...` destination from the active lease
                // or autonomous target and omit the location when ambiguous.
                let crow_location = match crow.phase {
                    engine_common::ClockCrowPhase::Perched
                    | engine_common::ClockCrowPhase::Pecking => digit_slot_for_point(pos)
                        .or_else(|| {
                            (pos[1] > floor_y + 12.0)
                                .then(|| crow.target.map(|t| usize::from(t[0])))
                                .flatten()
                        })
                        .map(|slot| format!("digit={slot}"))
                        .or_else(|| (pos[1] < digit_band_bottom - 1.0).then(|| "ground".into())),
                    _ => {
                        if let Some(l) = active_lease {
                            match &l.goal.target {
                                spacewars_control::DirectorTarget::Digit { slot } => {
                                    Some(format!("to=digit({slot})"))
                                }
                                spacewars_control::DirectorTarget::Floor { .. } => {
                                    Some("to=ground".into())
                                }
                                spacewars_control::DirectorTarget::Exit { .. } => {
                                    Some(format!("to={}", l.goal.target.format_compact()))
                                }
                                _ => current_goal
                                    .as_ref()
                                    .and_then(|g| g.pos)
                                    .and_then(digit_slot_for_point)
                                    .map(|slot| format!("to=digit({slot})")),
                            }
                        } else if crow.phase == engine_common::ClockCrowPhase::Leaving {
                            None
                        } else if let Some(t) = crow.target {
                            Some(format!("to=digit({})", t[0]))
                        } else if let Some(gt) = crow.ground_target_milli {
                            let pt = [gt[0] as f32 / 1000.0, gt[1] as f32 / 1000.0];
                            digit_slot_for_point(pt)
                                .map(|slot| format!("to=digit({slot})"))
                                .or_else(|| {
                                    (pt[1] < digit_band_bottom - 1.0).then(|| "to=ground".into())
                                })
                        } else {
                            None
                        }
                    }
                };
                let crow_detail = match crow_location {
                    Some(loc) => format!("{loc} pecks={}", crow.pecks),
                    None => format!("pecks={}", crow.pecks),
                };
                actors.push(spacewars_control::SceneActor {
                    id: member_id,
                    kind: spacewars_control::SceneActorKind::Crow,
                    seat: None,
                    pos,
                    vel,
                    posture: crow.phase.as_str().into(),
                    health: None,
                    energy,
                    controller,
                    brain,
                    facing: Some(if crow.facing_right { "right" } else { "left" }.into()),
                    saying: None,
                    detail: Some(crow_detail),
                    current_goal,
                    lease,
                });
            }
        }

        // Tanks
        if let Some(tanks) = self.state.tanks_state() {
            let velocities = self.state.tank_scene_velocities();
            for slot in 0..2 {
                if !tanks.present[slot] {
                    continue;
                }
                let tank_id = format!("clock.tank:{slot}");
                let pos = [
                    tanks.positions_milli[slot][0] as f32 / 1000.0,
                    tanks.positions_milli[slot][1] as f32 / 1000.0,
                ];
                let health = (tanks.health_milli[slot] as f32
                    / (1000.0 * engine_rapier::tank::FULL_HEALTH))
                    .clamp(0.0, 1.0);
                let posture = if health <= 0.0 {
                    "destroyed"
                } else if tanks.dodging[slot] {
                    "dodging"
                } else if tanks.supported[slot] {
                    "grounded"
                } else {
                    "airborne"
                };
                let (controller, brain) = if let Some(driver) = self
                    .tank_brain
                    .as_ref()
                    .and_then(|b| b.seat_drivers[slot].as_ref())
                {
                    (
                        spacewars_control::SceneActorController::C3,
                        Some(driver.slug().to_owned()),
                    )
                } else {
                    let label = if tanks.cpu[slot].is_empty() {
                        "scripted".into()
                    } else {
                        tanks.cpu[slot].clone()
                    };
                    (
                        spacewars_control::SceneActorController::Scripted,
                        Some(label),
                    )
                };
                let current_goal = self
                    .leases
                    .get(&tank_id)
                    .filter(|l| l.is_executing())
                    .and_then(|lease| {
                        self.resolve_clock_target(lease, true, None, false)
                            .map(|p| spacewars_control::SceneGoalSummary {
                                kind: lease.goal.directive.as_str().into(),
                                pos: Some([p.x, p.y]),
                                label: Some(lease.goal.target.format_compact()),
                            })
                    });
                let aim_state = self.state.tank_scene_aim_state(slot).map(|aim| aim.control);
                let tank_facing =
                    aim_state.map(|ctrl| if ctrl.facing >= 0.0 { "right" } else { "left" }.into());
                let tank_detail = aim_state.map(|ctrl| {
                    let elev_deg = ctrl.elevation.to_degrees().round() as i32;
                    let pwr_pct = (ctrl.power_fraction * 100.0).round() as i32;
                    let reload_str = if ctrl.reload_ready {
                        "ready".to_owned()
                    } else {
                        format!("reload={}%", (ctrl.reload_progress * 100.0).round() as i32)
                    };
                    if ctrl.own_shells_in_flight > 0 {
                        format!(
                            "elev={elev_deg}deg power={pwr_pct}% {reload_str} shots={} shells={}",
                            ctrl.shots, ctrl.own_shells_in_flight
                        )
                    } else {
                        format!(
                            "elev={elev_deg}deg power={pwr_pct}% {reload_str} shots={}",
                            ctrl.shots
                        )
                    }
                });
                actors.push(spacewars_control::SceneActor {
                    id: tank_id.clone(),
                    kind: spacewars_control::SceneActorKind::Tank,
                    seat: Some(slot),
                    pos,
                    vel: velocities[slot],
                    posture: posture.into(),
                    health: Some(health),
                    energy: None,
                    controller,
                    brain,
                    facing: tank_facing,
                    saying: None,
                    detail: tank_detail,
                    current_goal,
                    lease: self.leases.status(&tank_id),
                });
            }
        }

        // Stranded spaceling
        if let Some(stranded) = self.state.stranded_state().and_then(|s| s.spaceling) {
            actors.push(spacewars_control::SceneActor {
                id: "clock.spaceling".into(),
                kind: spacewars_control::SceneActorKind::Spaceling,
                seat: Some(usize::from(stranded.slot)),
                pos: [
                    stranded.position_milli[0] as f32 / 1000.0,
                    stranded.position_milli[1] as f32 / 1000.0,
                ],
                vel: self.state.stranded_scene_velocity().unwrap_or([0.0, 0.0]),
                posture: stranded.phase.as_str().into(),
                health: None,
                energy: Some((f32::from(stranded.energy_milli) / 1000.0).clamp(0.0, 1.0)),
                controller: spacewars_control::SceneActorController::Scripted,
                brain: Some("stranded".into()),
                facing: None,
                saying: None,
                detail: None,
                current_goal: None,
                lease: None,
            });
        }

        // Visiting spider (`clock.spider`).
        if let Some(spider) = self.state.spider_state() {
            let pos = [
                spider.position_milli[0] as f32 / 1000.0,
                spider.position_milli[1] as f32 / 1000.0,
            ];
            let vel = [
                spider.velocity_milli[0] as f32 / 1000.0,
                spider.velocity_milli[1] as f32 / 1000.0,
            ];
            let live_lease = self.leases.get("clock.spider").filter(|l| {
                l.is_executing() && l.visit_id.is_none_or(|vid| vid == spider.visit_id)
            });
            let current_goal = live_lease.map(|lease| {
                let resolved = self
                    .resolve_effective_spider_target(
                        lease,
                        Some(engine_core::Vec2::new(pos[0], pos[1])),
                    )
                    .map(|(p, _)| [p.x, p.y]);
                spacewars_control::SceneGoalSummary {
                    kind: lease.goal.directive.as_str().into(),
                    pos: resolved,
                    label: Some(lease.goal.target.format_compact()),
                }
            });
            let hold_label = |hold: Option<engine_common::ClockSpiderHold>| match hold {
                None => "none",
                Some(engine_common::ClockSpiderHold::Floor) => "floor",
                Some(engine_common::ClockSpiderHold::Surface { .. }) => "digit",
                Some(engine_common::ClockSpiderHold::Frame { .. }) => "frame",
                Some(engine_common::ClockSpiderHold::Rigid { .. }) => "body",
            };
            let silk_desc = if let Some(len_mm) = spider.line_length_milli {
                format!(
                    "{:.1}m->{}",
                    len_mm as f32 / 1000.0,
                    hold_label(spider.anchor)
                )
            } else if spider.shooting {
                "shooting".to_owned()
            } else {
                "none".to_owned()
            };
            let spider_detail = format!("support={} silk={silk_desc}", hold_label(spider.support));
            actors.push(spacewars_control::SceneActor {
                id: "clock.spider".into(),
                kind: spacewars_control::SceneActorKind::Spider,
                seat: None,
                pos,
                vel,
                posture: spider.phase.as_str().into(),
                health: None,
                energy: None,
                controller: spacewars_control::SceneActorController::Scripted,
                brain: Some("spider-visit".into()),
                facing: None,
                saying: None,
                detail: Some(spider_detail),
                current_goal,
                lease: live_lease.map(crate::director::ActiveLease::to_status),
            });
        }

        // Ceiling spotlight lamps (`clock.lamp:left`, `clock.lamp:right`).
        for (lamp_idx, lamp_id) in [(0usize, "clock.lamp:left"), (1usize, "clock.lamp:right")] {
            let (head, target, narrow, brightness, directed) =
                self.state.scene_lamp_state(lamp_idx);
            let posture = if narrow > 0.25 { "spotlight" } else { "steady" };
            let goal = Some(spacewars_control::SceneGoalSummary {
                kind: if directed { "direct" } else { "track" }.into(),
                pos: Some([target.x, target.y]),
                label: Some(format!("narrow={narrow:.2}")),
            });
            actors.push(spacewars_control::SceneActor {
                id: lamp_id.into(),
                kind: spacewars_control::SceneActorKind::Lamp,
                seat: Some(lamp_idx),
                pos: [head.x, head.y],
                vel: [0.0, 0.0],
                posture: posture.into(),
                health: None,
                energy: Some((brightness / 1.2).clamp(0.0, 1.0)),
                controller: spacewars_control::SceneActorController::Scripted,
                brain: Some(if directed { "director" } else { "lamp-brain" }.into()),
                facing: None,
                saying: None,
                detail: None,
                current_goal: goal,
                lease: self.leases.status(lamp_id),
            });
        }

        let mut active_visitors = Vec::new();
        if self.state.has_duck_visit() || self.state.player_duck_state().is_some() {
            active_visitors.push("duck".into());
        }
        if self.state.has_crow_visit() || self.state.player_crow_state().is_some() {
            active_visitors.push("crow".into());
        }
        if self.state.spider_state().is_some() {
            active_visitors.push("spider".into());
        }
        if self.state.has_tanks_event() {
            active_visitors.push("tanks".into());
        }

        let digit_perches: Vec<Option<[f32; 2]>> = (0..4)
            .map(|slot| {
                let perches = self.state.scene_digit_perches(slot);
                perches.get(perches.len() / 2).map(|p| [p.x, p.y])
            })
            .collect();
        let has_any_perch = digit_perches.iter().any(Option::is_some);

        Some(spacewars_control::SceneState {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            scenario: self.registration().id.into(),
            scenario_revision: 0,
            tick: self.state.simulation_tick(),
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: Some(spacewars_control::SceneClockSummary {
                time_label,
                theme: theme.into(),
                lifecycle: self.state.lifecycle().as_str().into(),
                event_kind: self.state.event_kind().map(|k| k.as_str().into()),
                phase: self.state.event_phase().map(|p| p.as_str().into()),
                arena_bounds: self.state.scene_arena_bounds(),
                floor_y: Some(self.state.scene_floor_y()),
                duck_exit_side: self
                    .state
                    .duck_exit_side_right()
                    .map(|r| if r { "right" } else { "left" }.into()),
                digit_perches: has_any_perch.then_some(digit_perches),
                digits,
                active_visitors,
                configured_brains,
            }),
            spacewars: None,
            actors,
            completed_leases: self.leases.completed_leases(),
        })
    }

    fn swap_scene_brain(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
    ) -> Result<spacewars_control::SceneBrainResult, super::SceneBrainError> {
        let actor = request.actor.trim();
        let (canonical_actor, controller, brain, note) = if actor == "clock.duck" {
            let host = self.duck_brain.get_or_insert_with(|| {
                ClockDuckBrainHost::configured(
                    None,
                    engine_common::ClockDuckBrainMode::Scripted,
                    0,
                    None,
                )
            });
            let (controller, brain, note) = host.swap_brain(&mut self.state, &request.brain)?;
            // N2: Only clear scripted lease bookkeeping after swap_brain succeeds.
            self.scripted_duck_lease_claimed = false;
            ("clock.duck".to_owned(), controller, brain, note)
        } else if actor == "clock.crow" {
            let host = self.crow_brain.get_or_insert_with(|| {
                ClockCrowBrainHost::configured(
                    None,
                    engine_common::ClockCrowBrainMode::Scripted,
                    0,
                    None,
                )
            });
            let (controller, brain, note) =
                host.swap_brain(&mut self.state, None, &request.brain)?;
            ("clock.crow".to_owned(), controller, brain, note)
        } else if let Some(rest) = actor.strip_prefix("clock.crow:") {
            let member: usize = rest.parse().map_err(|_| {
                super::SceneBrainError::InvalidRequest(format!(
                    "invalid crow member index in {actor:?}"
                ))
            })?;
            let host = self.crow_brain.get_or_insert_with(|| {
                ClockCrowBrainHost::configured(
                    None,
                    engine_common::ClockCrowBrainMode::Scripted,
                    0,
                    None,
                )
            });
            let (controller, brain, note) =
                host.swap_brain(&mut self.state, Some(member), &request.brain)?;
            (format!("clock.crow:{member}"), controller, brain, note)
        } else if actor == "clock.tank" {
            let host = self.tank_brain.get_or_insert_with(|| {
                ClockTankBrainHost::configured(
                    None,
                    engine_common::ClockTankBrainMode::Scripted,
                    0,
                    None,
                )
            });
            let (controller, brain, note) =
                host.swap_brain(&mut self.state, None, &request.brain)?;
            ("clock.tank".to_owned(), controller, brain, note)
        } else if let Some(rest) = actor.strip_prefix("clock.tank:") {
            let slot: usize = rest.parse().map_err(|_| {
                super::SceneBrainError::InvalidRequest(format!(
                    "invalid tank slot index in {actor:?}"
                ))
            })?;
            let host = self.tank_brain.get_or_insert_with(|| {
                ClockTankBrainHost::configured(
                    None,
                    engine_common::ClockTankBrainMode::Scripted,
                    0,
                    None,
                )
            });
            let (controller, brain, note) =
                host.swap_brain(&mut self.state, Some(slot), &request.brain)?;
            (format!("clock.tank:{slot}"), controller, brain, note)
        } else {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "unknown Clock actor {actor:?}; expected clock.duck, clock.crow[:<member>], or clock.tank[:<slot>]"
            )));
        };
        Ok(spacewars_control::SceneBrainResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor: canonical_actor,
            controller,
            brain,
            note,
            state: self.scene_state().expect("clock scene state"),
        })
    }

    fn direct_scene(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
    ) -> Result<spacewars_control::SceneDirectResult, super::SceneBrainError> {
        use spacewars_control::DirectorDirective;
        request
            .goal
            .validate()
            .map_err(|e| super::SceneBrainError::InvalidRequest(e.to_string()))?;
        let actor = request.actor.trim();
        let directive = request.goal.directive;
        let (canonical_actor, self_pos) = if actor == "clock.duck" {
            if !matches!(
                directive,
                DirectorDirective::GoTo
                    | DirectorDirective::Follow
                    | DirectorDirective::Hold
                    | DirectorDirective::Dwell
                    | DirectorDirective::Exit
                    | DirectorDirective::Emote
            ) {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "directive {:?} is not supported on clock.duck",
                    directive.as_str()
                )));
            }
            if directive == DirectorDirective::Emote {
                if self.is_duck_c3_active() {
                    return Err(super::SceneBrainError::InvalidRequest(
                        "expressive emote directives on clock.duck require the scripted controller"
                            .into(),
                    ));
                }
                let emote = request
                    .goal
                    .emote
                    .unwrap_or(spacewars_control::DirectorEmote::Hop);
                if !matches!(
                    emote,
                    spacewars_control::DirectorEmote::Hop
                        | spacewars_control::DirectorEmote::Dive
                        | spacewars_control::DirectorEmote::Look
                ) {
                    return Err(super::SceneBrainError::InvalidRequest(format!(
                        "emote {:?} is not supported on clock.duck; supported emotes: hop, dive, look",
                        emote.as_str()
                    )));
                }
            }
            let pos = self.state.duck_scene_motion().map(|(p, _, _, _)| p);
            ("clock.duck".to_owned(), pos)
        } else if actor == "clock.crow" {
            if !matches!(
                directive,
                DirectorDirective::GoTo
                    | DirectorDirective::Follow
                    | DirectorDirective::Hold
                    | DirectorDirective::Perch
                    | DirectorDirective::Peck
                    | DirectorDirective::Exit
                    | DirectorDirective::Emote
            ) {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "directive {:?} is not supported on clock.crow",
                    directive.as_str()
                )));
            }
            if directive == DirectorDirective::Emote {
                if self.is_crow_c3_active(None) {
                    return Err(super::SceneBrainError::InvalidRequest(
                        "expressive emote directives on clock.crow require the scripted controller"
                            .into(),
                    ));
                }
                let emote = request
                    .goal
                    .emote
                    .unwrap_or(spacewars_control::DirectorEmote::Hop);
                if !matches!(
                    emote,
                    spacewars_control::DirectorEmote::Hop
                        | spacewars_control::DirectorEmote::Flap
                        | spacewars_control::DirectorEmote::Look
                ) {
                    return Err(super::SceneBrainError::InvalidRequest(format!(
                        "emote {:?} is not supported on clock.crow; supported emotes: hop, flap, look",
                        emote.as_str()
                    )));
                }
            }
            // Atomically supersede lingering per-member leases in the table
            // without clearing physical scripted claims so perched birds stay
            // perched when transferring ownership to a flock-wide lease.
            let _ = self.leases.clear(Some("clock.crow"));
            let pos = self.state.crow_states().first().map(|c| {
                [
                    c.position_milli[0] as f32 / 1000.0,
                    c.position_milli[1] as f32 / 1000.0,
                ]
            });
            ("clock.crow".to_owned(), pos)
        } else if let Some(rest) = actor.strip_prefix("clock.crow:") {
            let member: usize = rest.parse().map_err(|_| {
                super::SceneBrainError::InvalidRequest(format!(
                    "invalid crow member index in {actor:?}"
                ))
            })?;
            if member >= engine_common::CLOCK_MAX_CROWS {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "crow member {member} out of range (max {})",
                    engine_common::CLOCK_MAX_CROWS - 1
                )));
            }
            if !matches!(
                directive,
                DirectorDirective::GoTo
                    | DirectorDirective::Follow
                    | DirectorDirective::Hold
                    | DirectorDirective::Perch
                    | DirectorDirective::Peck
                    | DirectorDirective::Exit
                    | DirectorDirective::Emote
            ) {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "directive {:?} is not supported on clock.crow",
                    directive.as_str()
                )));
            }
            if directive == DirectorDirective::Emote {
                if self.is_crow_c3_active(Some(member)) {
                    return Err(super::SceneBrainError::InvalidRequest(
                        "expressive emote directives on clock.crow require the scripted controller"
                            .into(),
                    ));
                }
                let emote = request
                    .goal
                    .emote
                    .unwrap_or(spacewars_control::DirectorEmote::Hop);
                if !matches!(
                    emote,
                    spacewars_control::DirectorEmote::Hop
                        | spacewars_control::DirectorEmote::Flap
                        | spacewars_control::DirectorEmote::Look
                ) {
                    return Err(super::SceneBrainError::InvalidRequest(format!(
                        "emote {:?} is not supported on clock.crow; supported emotes: hop, flap, look",
                        emote.as_str()
                    )));
                }
            }
            let pos = self
                .state
                .crow_scene_kinematics(member)
                .map(|(p, _, _, _)| p);
            (format!("clock.crow:{member}"), pos)
        } else if actor == "clock.spider" {
            if !matches!(
                directive,
                DirectorDirective::GoTo
                    | DirectorDirective::Perch
                    | DirectorDirective::Follow
                    | DirectorDirective::Hold
                    | DirectorDirective::Emote
                    | DirectorDirective::Exit
            ) {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "directive {:?} is not supported on clock.spider",
                    directive.as_str()
                )));
            }
            if directive == DirectorDirective::Emote {
                let emote = request
                    .goal
                    .emote
                    .unwrap_or(spacewars_control::DirectorEmote::Dive);
                if !matches!(
                    emote,
                    spacewars_control::DirectorEmote::Dive | spacewars_control::DirectorEmote::Hop
                ) {
                    return Err(super::SceneBrainError::InvalidRequest(format!(
                        "emote {:?} is not supported on clock.spider; supported emotes: dive, hop",
                        emote.as_str()
                    )));
                }
            }
            let pos = self.state.spider_state().map(|s| {
                [
                    s.position_milli[0] as f32 / 1000.0,
                    s.position_milli[1] as f32 / 1000.0,
                ]
            });
            ("clock.spider".to_owned(), pos)
        } else if actor == "clock.lamp:left" || actor == "clock.lamp:right" {
            if !matches!(
                directive,
                DirectorDirective::GoTo | DirectorDirective::Follow | DirectorDirective::Hold
            ) {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "directive {:?} is not supported on {actor}",
                    directive.as_str()
                )));
            }
            let lamp_idx = usize::from(actor == "clock.lamp:right");
            let (_, target, _, _, _) = self.state.scene_lamp_state(lamp_idx);
            (actor.to_owned(), Some([target.x, target.y]))
        } else if let Some(rest) = actor.strip_prefix("clock.tank:") {
            let slot: usize = rest.parse().map_err(|_| {
                super::SceneBrainError::InvalidRequest(format!(
                    "invalid tank slot index in {actor:?}"
                ))
            })?;
            if slot >= 2 {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "tank slot {slot} out of range (expected 0 or 1)"
                )));
            }
            if !matches!(
                directive,
                DirectorDirective::GoTo
                    | DirectorDirective::Follow
                    | DirectorDirective::Hold
                    | DirectorDirective::Engage
            ) {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "directive {:?} is not supported on clock.tank",
                    directive.as_str()
                )));
            }
            // Defer latching `self` until Tanks has settled into Fighting so a
            // Hold lease queued during Raising/BeamDown anchors on the ground.
            let pos = (self.state.event_phase() == Some(scenario_clock::EventPhase::Fighting))
                .then(|| self.state.tank_scene_pose(slot).map(|(p, _, _)| [p.x, p.y]))
                .flatten();
            (format!("clock.tank:{slot}"), pos)
        } else {
            return Err(super::SceneBrainError::InvalidRequest(format!(
                "unknown Clock actor {actor:?}; expected clock.duck, clock.crow[:<member>], clock.spider, clock.tank:<0|1>, or clock.lamp:<left|right>"
            )));
        };

        let lease = self
            .leases
            .set(canonical_actor.clone(), request.goal.clone(), self_pos);
        self.evaluate_clock_lease_status_immediate(&canonical_actor);
        let status = self.leases.status(&canonical_actor).unwrap_or(lease);
        let note = match status.status.as_str() {
            "arrived" => Some("goal already satisfied".into()),
            "blocked" => Some("actor is not currently present in Clock scene".into()),
            "target_lost" => Some("target not currently present in scene".into()),
            "human_override" => Some("human currently controls this actor".into()),
            _ => None,
        };
        Ok(spacewars_control::SceneDirectResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor: canonical_actor,
            lease: status,
            note,
            state: self.scene_state().expect("clock scene state"),
        })
    }

    fn clear_scene_leases(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
    ) -> Result<spacewars_control::SceneClearResult, super::SceneBrainError> {
        let actor = request
            .actor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(raw) = actor {
            let valid = raw == "clock.duck"
                || raw == "clock.crow"
                || raw == "clock.spider"
                || raw == "clock.tank"
                || raw == "clock.lamp"
                || raw == "clock.lamp:left"
                || raw == "clock.lamp:right"
                || raw
                    .strip_prefix("clock.crow:")
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_some_and(|m| m < engine_common::CLOCK_MAX_CROWS)
                || raw
                    .strip_prefix("clock.tank:")
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_some_and(|s| s < 2);
            if !valid {
                return Err(super::SceneBrainError::InvalidRequest(format!(
                    "unknown Clock actor {raw:?}; expected clock.duck, clock.crow[:<member>], clock.spider, clock.tank[:<slot>], or clock.lamp[:<left|right>]"
                )));
            }
        }
        let cleared = self.leases.clear(actor);
        if !cleared.is_empty() {
            self.release_expired_scripted_claims(&cleared);
        }
        Ok(spacewars_control::SceneClearResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            cleared: cleared.into_iter().map(|e| e.actor).collect(),
            state: self.scene_state().expect("clock scene state"),
        })
    }

    fn refresh_paused_calendar(&mut self) {
        if self.state.event_kind() == Some(engine_common::ClockEventKind::Calendar) {
            let actions = self.actions_for_now();
            if !actions.is_empty() {
                ClockScenario::step(&mut self.state, &actions, Duration::ZERO);
            }
        }
    }

    fn trigger_clock_event(&mut self, event: engine_common::ClockEventKind) {
        // Synchronize wall time at the client edge, including immediately after
        // a pause, before choosing which lit bars to release.
        let mut actions = self.actions_for_now();
        actions.push(ClockAction::trigger_event(event));
        ClockScenario::step(&mut self.state, &actions, Duration::ZERO);
    }

    fn trigger_clock_event_staged(
        &mut self,
        request: &spacewars_control::ClockTriggerRequest,
    ) -> bool {
        let actions = self.actions_for_now();
        if !actions.is_empty() {
            ClockScenario::step(&mut self.state, &actions, Duration::ZERO);
        }
        let entry_right = request
            .entry_side
            .map(|side| side == spacewars_control::DirectorExitSide::Right);
        let admitted = self.state.trigger_staged_event(
            request.event,
            request.crow_count,
            request.flat_stage.unwrap_or(false),
            entry_right,
        );
        // Run the same zero-duration post-admission synchronization as
        // `ClockAction::trigger_event` so surfaces and arena fixtures publish
        // immediately rather than waiting for the next tick.
        ClockScenario::step(&mut self.state, &[], Duration::ZERO);
        admitted
    }

    fn apply_clock_presents(&mut self, action: engine_common::ClockPresentsAction) {
        let mut actions = self.actions_for_now();
        actions.push(ClockAction::presents(action));
        ClockScenario::step(&mut self.state, &actions, Duration::ZERO);
    }

    fn configure_clock(&mut self, settings: engine_common::ClockSettings) {
        let mut actions = self.actions_for_now();
        actions.push(ClockAction::configure(settings));
        ClockScenario::step(&mut self.state, &actions, Duration::ZERO);
        if let Some(brain) = &mut self.duck_brain {
            brain.set_mode(settings.duck_brains, self.state.has_duck_visit());
        }
        if let Some(brain) = &mut self.crow_brain {
            brain.set_mode(settings.crow_brains, self.state.has_crow_visit());
        }
        if let Some(brain) = &mut self.tank_brain {
            brain.set_mode(settings.tank_brains, self.state.has_tanks_event());
        }
    }

    fn clock_activities(&self) -> Vec<scenario_clock::ActivityChoice> {
        self.state.activities()
    }

    fn clock_menu_time(&self) -> Option<String> {
        Some(match ClockTime::now(&self.time) {
            ClockTime::Reading(reading) => reading.time_label(self.state.time_format()),
            ClockTime::Unknown(_) => "--:--".into(),
        })
    }

    fn clock_bedtime_state(&self) -> Option<super::ClockBedtimeDisplayState> {
        Some(super::ClockBedtimeDisplayState {
            mode: self.state.bedtime_mode(),
            active: self.state.bedtime_active(),
            player_active: self.state.has_player_session(),
        })
    }

    fn clock_activity(
        &mut self,
        request: scenario_clock::ActivityRequest,
    ) -> Option<scenario_clock::ActivityResult> {
        let mut actions = self.actions_for_now();
        actions.push(ClockAction::activity(request));
        ClockScenario::step(&mut self.state, &actions, Duration::ZERO);
        self.state.activity_result(request.serial)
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

fn local_clock_reading() -> ClockReading {
    clock_reading_from_local(Local::now())
}

pub(crate) fn clock_reading_for_zone(now: jiff::Timestamp, zone: &str) -> Option<ClockReading> {
    let tz = jiff::tz::TimeZone::get(zone).ok()?;
    let zoned = now.to_zoned(tz);
    let reading = ClockReading::new(
        zoned.hour() as u8,
        zoned.minute() as u8,
        zoned.second() as u8,
    )?;
    let date = u16::try_from(zoned.year())
        .ok()
        .and_then(|year| ClockDate::new(year, zoned.month() as u8, zoned.day() as u8));
    Some(date.map_or(reading, |date| reading.with_date(date)))
}

fn clock_reading_from_local<T: chrono::TimeZone>(now: chrono::DateTime<T>) -> ClockReading {
    let reading = ClockReading::new(now.hour() as u8, now.minute() as u8, now.second() as u8)
        .expect("chrono always returns a valid local clock reading");
    // One local sample supplies both halves. An out-of-range civil year hides
    // the date rather than crashing an otherwise useful time display.
    let date = u16::try_from(now.year())
        .ok()
        .and_then(|year| ClockDate::new(year, now.month() as u8, now.day() as u8));
    date.map_or(reading, |date| reading.with_date(date))
}

#[cfg(test)]
mod tests {
    use engine_common::ClockTimeFormat;

    use super::*;

    #[test]
    fn clock_reading_for_zone_applies_dst_non_dst_and_date_boundaries() {
        // 2026-07-04 02:30:45 UTC:
        // - America/Los_Angeles (PDT, UTC-7) -> 2026-07-03 19:30:45
        // - America/Phoenix (MST, UTC-7, no DST) -> 2026-07-03 19:30:45
        // - America/Denver (MDT, UTC-6) -> 2026-07-03 20:30:45
        // - America/New_York (EDT, UTC-4) -> 2026-07-03 22:30:45
        // - Asia/Tokyo (JST, UTC+9) -> 2026-07-04 11:30:45
        let summer: jiff::Timestamp = "2026-07-04T02:30:45Z".parse().unwrap();
        let la = clock_reading_for_zone(summer, "America/Los_Angeles").unwrap();
        assert_eq!(
            la,
            ClockReading::new(19, 30, 45)
                .unwrap()
                .with_date(ClockDate::new(2026, 7, 3).unwrap())
        );
        let phx = clock_reading_for_zone(summer, "America/Phoenix").unwrap();
        assert_eq!(
            phx,
            ClockReading::new(19, 30, 45)
                .unwrap()
                .with_date(ClockDate::new(2026, 7, 3).unwrap())
        );
        let den = clock_reading_for_zone(summer, "America/Denver").unwrap();
        assert_eq!(
            den,
            ClockReading::new(20, 30, 45)
                .unwrap()
                .with_date(ClockDate::new(2026, 7, 3).unwrap())
        );
        let ny = clock_reading_for_zone(summer, "America/New_York").unwrap();
        assert_eq!(
            ny,
            ClockReading::new(22, 30, 45)
                .unwrap()
                .with_date(ClockDate::new(2026, 7, 3).unwrap())
        );
        let tokyo = clock_reading_for_zone(summer, "Asia/Tokyo").unwrap();
        assert_eq!(
            tokyo,
            ClockReading::new(11, 30, 45)
                .unwrap()
                .with_date(ClockDate::new(2026, 7, 4).unwrap())
        );

        // In winter (2026-01-15 02:30:45 UTC):
        // - America/Los_Angeles (PST, UTC-8) -> 2026-01-14 18:30:45
        // - America/Phoenix (MST, UTC-7) -> 2026-01-14 19:30:45
        let winter: jiff::Timestamp = "2026-01-15T02:30:45Z".parse().unwrap();
        let la_w = clock_reading_for_zone(winter, "America/Los_Angeles").unwrap();
        assert_eq!(
            la_w,
            ClockReading::new(18, 30, 45)
                .unwrap()
                .with_date(ClockDate::new(2026, 1, 14).unwrap())
        );
        let phx_w = clock_reading_for_zone(winter, "America/Phoenix").unwrap();
        assert_eq!(
            phx_w,
            ClockReading::new(19, 30, 45)
                .unwrap()
                .with_date(ClockDate::new(2026, 1, 14).unwrap())
        );

        assert_eq!(clock_reading_for_zone(summer, "Mars/Phobos"), None);
    }

    #[test]
    fn local_date_and_time_share_one_sample_across_offsets_and_dst_corrections() {
        use chrono::{FixedOffset, TimeZone, Utc};
        let utc = Utc.with_ymd_and_hms(2026, 1, 1, 0, 30, 0).unwrap();
        for (offset, date, time) in [
            (-8 * 3600, [2025, 12, 31], [16, 30, 0]),
            (0, [2026, 1, 1], [0, 30, 0]),
            (14 * 3600, [2026, 1, 1], [14, 30, 0]),
        ] {
            let reading = clock_reading_from_local(
                utc.with_timezone(&FixedOffset::east_opt(offset).unwrap()),
            );
            assert_eq!(reading.date().unwrap().parts(), date);
            assert_eq!([reading.hour(), reading.minute(), reading.second()], time);
        }
        for offset in [-7 * 3600, -8 * 3600] {
            let local = FixedOffset::east_opt(offset)
                .unwrap()
                .with_ymd_and_hms(2026, 11, 1, 1, 30, 0)
                .unwrap();
            let reading = clock_reading_from_local(local);
            assert_eq!(reading.date().unwrap().parts(), [2026, 11, 1]);
            assert_eq!(reading.hour(), 1);
        }
    }

    #[test]
    fn calendar_weekdays_match_chrono_through_a_full_gregorian_cycle() {
        let mut day = chrono::NaiveDate::from_ymd_opt(2000, 1, 1).unwrap();
        let end = chrono::NaiveDate::from_ymd_opt(2400, 1, 1).unwrap();
        while day < end {
            let date =
                ClockDate::new(day.year() as u16, day.month() as u8, day.day() as u8).unwrap();
            assert_eq!(
                date.label(),
                day.format("%A · %B %-d").to_string().to_uppercase()
            );
            day = day.succ_opt().unwrap();
        }
    }

    #[test]
    fn christmas_morning_restores_gifts_for_live_play_and_keeps_art_trials_clear() {
        use engine_common::ClockEventKind;
        use scenario_clock::{ActivityOutlook, ActivityRefusal, ClockActivity};
        use std::sync::{Arc, Mutex};

        let reading = ClockReading::new(8, 30, 0)
            .unwrap()
            .with_date(ClockDate::new(2026, 12, 25).unwrap());
        let time = TimeSource::Scripted(Arc::new(Mutex::new(Some(reading))));
        let viewport = Viewport::new(800.0, 480.0);
        let settings = Settings::default();
        let sheep = ClockEventKind::CountingSheep;
        let mut room = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Live,
            time.clone(),
        );
        let mut trial = live(42, &settings, viewport, ScenarioStartMode::Normal, time);
        // A time sync has no physical effects. Only the live room should
        // restore gifts once five seconds of simulation have elapsed.
        let tick = Duration::from_nanos(16_666_667);
        for _ in 0..5 * 60 {
            assert_eq!(room.state.presents_count(), 0);
            assert_eq!(trial.state.presents_count(), 0);
            room.step(&[], tick);
            trial.step(&[], tick);
        }
        assert!((3..=4).contains(&room.state.presents_count()));
        assert_eq!(
            room.state.activity_outlook(ClockActivity::Event(sheep)),
            ActivityOutlook::Refused(ActivityRefusal::SheepCourse)
        );
        let gifts = room.state.presents_state();
        room.step(&[ClockAction::configure(settings.clock)], Duration::ZERO);
        assert_eq!(room.state.presents_state(), gifts);

        room.step(&[ClockAction::preview_event(sheep)], Duration::ZERO);
        assert_eq!(room.state.event_kind(), None);
        assert_eq!(room.state.presents_state(), gifts);

        assert_eq!(trial.state.presents_count(), 0);
        trial.step(&[ClockAction::preview_event(sheep)], Duration::ZERO);
        trial.step(&[ClockAction::configure(settings.clock)], Duration::ZERO);
        assert_eq!(trial.state.event_kind(), Some(sheep));
        trial.step(&[ClockAction::next_event()], Duration::ZERO);
        let aquarium = ClockEventKind::Aquarium;
        trial.step(&[ClockAction::preview_event(aquarium)], Duration::ZERO);
        trial.step(&[ClockAction::configure(settings.clock)], Duration::ZERO);
        assert_eq!(trial.state.event_kind(), Some(aquarium));
        assert_eq!(trial.state.presents_count(), 0);
        assert_eq!(trial.state.settings(), settings.clock);
    }

    #[test]
    fn factory_applies_a_valid_initial_local_reading_and_settings() {
        let mut settings = Settings::default();
        settings.clock.time_format = ClockTimeFormat::TwelveHour;
        settings.clock.show_date = true;
        let scenario = create(
            17,
            &settings,
            Viewport::new(800.0, 480.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let scenario = scenario
            .as_any()
            .downcast_ref::<ClockClientScenario>()
            .unwrap();

        assert!(scenario.state.reading().is_some());
        assert!(scenario.state.reading().unwrap().date().is_some());
        assert!(scenario.state.settings().show_date);
        assert_eq!(scenario.state.time_format(), ClockTimeFormat::TwelveHour);
        assert_eq!(scenario.state.aspect_ratio(), 800.0 / 480.0);
    }

    #[test]
    fn adapter_suppresses_duplicate_readings() {
        let scenario = create(
            0,
            &Settings::default(),
            Viewport::new(800.0, 480.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let scenario = scenario
            .as_any()
            .downcast_ref::<ClockClientScenario>()
            .unwrap();
        let first = ClockReading::new(10, 20, 30).unwrap();
        let second = ClockReading::new(10, 20, 31).unwrap();
        scenario.last_emitted.set(Some(ClockTime::Reading(first)));
        assert!(scenario.actions_for(ClockTime::Reading(first)).is_empty());

        let actions = scenario.actions_for(ClockTime::Reading(second));
        assert_eq!(actions.len(), 1);
        assert_eq!(
            ClockAction::decode(&actions[0]),
            Some(ClockAction::SetReading(second))
        );
        let today = second.with_date(ClockDate::new(2026, 9, 25).unwrap());
        let tomorrow = second.with_date(ClockDate::new(2026, 9, 26).unwrap());
        assert_eq!(scenario.actions_for(ClockTime::Reading(today)).len(), 1);
        assert!(scenario.actions_for(ClockTime::Reading(today)).is_empty());
        assert_eq!(scenario.actions_for(ClockTime::Reading(tomorrow)).len(), 1);
    }

    #[test]
    fn next_event_input_is_consumed_once_and_cleared_before_menu_handoffs() {
        let scenario = create(
            0,
            &Settings::default(),
            Viewport::new(800.0, 480.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let mut input = ClientInput::default();
        let requested = |actions: Vec<Action>| {
            actions
                .iter()
                .filter(|action| ClockAction::decode(action) == Some(ClockAction::NextEvent))
                .count()
        };
        input.request_clock_next_event();
        assert_eq!(requested(scenario.map_input(&mut input, false)), 1);
        for _ in 0..120 {
            assert_eq!(requested(scenario.map_input(&mut input, false)), 0);
        }
        input.request_clock_next_event();
        input.clear();
        assert_eq!(requested(scenario.map_input(&mut input, false)), 0);
        input.request_clock_next_event();
        assert_eq!(requested(scenario.map_input(&mut input, false)), 1);
    }

    #[test]
    fn next_event_notice_is_readable_on_vector_and_raster_overlays() {
        for viewport in [
            Viewport::new(1024.0, 768.0),
            Viewport::new(800.0, 480.0),
            Viewport::new(480.0, 800.0),
        ] {
            let mut scenario = create(
                0,
                &Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
                &ScenarioAsset::None,
            )
            .unwrap();
            scenario.step(&[ClockAction::next_event()], Duration::ZERO);
            let frames = scenario.render_frames(viewport);
            let raster =
                crate::render::raster_text_overlay(&frames, viewport, scenario.frame_layout());
            assert_eq!(raster.len(), 1);
            assert_eq!(raster[0].text, "Falling");
            assert_eq!(raster[0].font_size, 18.0);
            assert!(raster[0].text_x >= 0.0 && raster[0].text_y >= 0.0);
            for _ in 0..120 {
                scenario.step(&[], Duration::from_nanos(16_666_667));
            }
            let frames = scenario.render_frames(viewport);
            assert!(
                crate::render::raster_text_overlay(&frames, viewport, scenario.frame_layout())
                    .is_empty()
            );
        }
    }

    #[test]
    fn digit_slide_clips_and_recovers_on_both_render_paths() {
        for viewport in [
            Viewport::new(800.0, 480.0),
            Viewport::new(480.0, 800.0),
            Viewport::new(1280.0, 720.0),
        ] {
            let from = ClockReading::new(12, 34, 59).unwrap();
            let to = ClockReading::new(12, 35, 0).unwrap();
            let config = ClockConfig {
                aspect_ratio: viewport.aspect_ratio(),
                ..ClockConfig::default()
            };
            let mut state = ClockScenario::init(config, 42);
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(from)],
                Duration::ZERO,
            );
            let mut reference = ClockScenario::init(config, 42);
            ClockScenario::step(
                &mut reference,
                &[ClockAction::set_reading(to)],
                Duration::ZERO,
            );
            let normal = ClockScenario::render_frame(&reference);
            let mut scenario = ClockClientScenario {
                state,
                time: TimeSource::Host,
                last_emitted: Cell::new(Some(ClockTime::Reading(from))),
                benchmark: None,
                stations: ClockStationBridge::default(),
                duck_brain: None,
                crow_brain: None,
                tank_brain: None,
                leases: crate::director::LeaseTable::default(),
                scripted_duck_lease_claimed: false,
                scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
                scripted_tank_lease_claimed: [false; 2],
            };
            let actions = scenario.actions_for(ClockTime::Reading(to));
            scenario.step(&actions, Duration::from_nanos(16_666_667));
            assert_eq!(
                scenario
                    .clock_state()
                    .unwrap()
                    .digit_slide
                    .unwrap()
                    .changed_slots,
                [false, false, false, true]
            );
            let mut renderer = crate::raster::RasterRenderer::new();
            let normal_image = renderer
                .image_from_frames_with_layout(
                    std::slice::from_ref(&normal),
                    viewport,
                    scenario.frame_layout(),
                    crate::raster::RasterOptions::default(),
                )
                .to_rgb8()
                .unwrap();
            // The slide's length at the display's pace.
            let slide = scenario_clock::room_ticks(
                viewport.aspect_ratio(),
                scenario_clock::DIGIT_SLIDE_TICKS,
            );
            for tick in 1..=slide {
                if tick > 1 {
                    scenario.step(&[], Duration::from_nanos(16_666_667));
                }
                if ![1, 12, 24, 36, 48].contains(&tick) {
                    continue;
                }
                let frames = scenario.render_frames(viewport);
                assert!(crate::raster::primitive_count(&frames) > 0);
                let pixels = renderer
                    .image_from_frames_with_layout(
                        &frames,
                        viewport,
                        scenario.frame_layout(),
                        crate::raster::RasterOptions::default(),
                    )
                    .to_rgb8()
                    .unwrap();
                // Only the rightmost slot moves. The colon uses the new reading
                // immediately; everything outside the last slot matches it.
                for (index, pixel) in pixels.as_slice().iter().enumerate() {
                    if index % (pixels.width() as usize) < pixels.width() as usize / 2 {
                        assert_eq!(pixel, &normal_image.as_slice()[index]);
                    }
                }
                if tick == slide {
                    assert_eq!(frames[0], normal);
                    assert_eq!(pixels.as_bytes(), normal_image.as_bytes());
                    assert!(scenario.clock_state().unwrap().digit_slide.is_none());
                } else {
                    assert_ne!(pixels.as_bytes(), normal_image.as_bytes());
                }
                if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                    let directory = std::path::PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let file = std::fs::File::create(directory.join(format!(
                        "digit-slide-{tick}-{}x{}.png",
                        viewport.width, viewport.height
                    )))
                    .unwrap();
                    let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                    encoder.set_color(png::ColorType::Rgb);
                    encoder.set_depth(png::BitDepth::Eight);
                    encoder
                        .write_header()
                        .unwrap()
                        .write_image_data(pixels.as_bytes())
                        .unwrap();
                }
            }
        }
    }

    #[test]
    fn marquee_recipes_render_on_both_backends_at_landscape_and_portrait_sizes() {
        for viewport in [
            Viewport::new(800.0, 480.0),
            Viewport::new(480.0, 800.0),
            Viewport::new(1280.0, 720.0),
        ] {
            for preset in engine_common::ClockMarqueePreset::CONCRETE {
                let mut state = ClockScenario::init(
                    ClockConfig {
                        aspect_ratio: viewport.aspect_ratio(),
                        marquee_preset: preset,
                        event_profile: engine_common::ClockEventProfile::Off,
                        ..ClockConfig::default()
                    },
                    42,
                );
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::set_reading(
                        ClockReading::new(8, 24, 0).unwrap(),
                    )],
                    Duration::ZERO,
                );
                let normal = ClockScenario::render_frame(&state);
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::preview_event(
                        engine_common::ClockEventKind::Marquee,
                    )],
                    Duration::ZERO,
                );
                let mut scenario = ClockClientScenario {
                    state,
                    time: TimeSource::Host,
                    last_emitted: Cell::new(None),
                    benchmark: None,
                    stations: ClockStationBridge::default(),
                    duck_brain: None,
                    crow_brain: None,
                    tank_brain: None,
                    leases: crate::director::LeaseTable::default(),
                    scripted_duck_lease_claimed: false,
                    scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
                    scripted_tank_lease_claimed: [false; 2],
                };
                let mut renderer = crate::raster::RasterRenderer::new();
                let mut previous_frame = None;
                for tick in 0..=scenario_clock::MARQUEE_TICKS {
                    if tick > 0 {
                        scenario.step(&[], Duration::from_nanos(16_666_667));
                    }
                    if ![0, 180, 360, 600, scenario_clock::MARQUEE_TICKS].contains(&tick) {
                        continue;
                    }
                    let frames = scenario.render_frames(viewport);
                    assert!(crate::raster::primitive_count(&frames) > 0);
                    let image = renderer.image_from_frames_with_layout(
                        &frames,
                        viewport,
                        scenario.frame_layout(),
                        crate::raster::RasterOptions::default(),
                    );
                    let pixels = image.to_rgb8().unwrap();
                    if tick == 0 || tick == scenario_clock::MARQUEE_TICKS {
                        assert_eq!(frames[0], normal);
                    } else {
                        let lit = pixels
                            .as_slice()
                            .iter()
                            .filter(|p| p.r > 140 || p.g > 140)
                            .count();
                        assert!(
                            lit > 100,
                            "missing content: {preset:?}, tick={tick}, {viewport:?}"
                        );
                        assert_ne!(frames[0], normal);
                        if let Some(previous) = &previous_frame {
                            assert_ne!(&frames[0], previous);
                        }
                        previous_frame = Some(frames[0].clone());
                    }
                    if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                        let directory = std::path::PathBuf::from(directory);
                        std::fs::create_dir_all(&directory).unwrap();
                        let file = std::fs::File::create(directory.join(format!(
                            "marquee-{}-{tick}-{}x{}.png",
                            preset as u8, viewport.width, viewport.height
                        )))
                        .unwrap();
                        let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                        encoder.set_color(png::ColorType::Rgb);
                        encoder.set_depth(png::BitDepth::Eight);
                        encoder
                            .write_header()
                            .unwrap()
                            .write_image_data(pixels.as_bytes())
                            .unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn duck_course_reaches_both_render_paths_and_resets_to_the_normal_arena() {
        let door_output =
            std::env::var_os("SPACEWARS_CLOCK_DOOR_ARTIFACTS").map(std::path::PathBuf::from);
        if let Some(directory) = &door_output {
            std::fs::create_dir_all(directory).unwrap();
        }
        for (profile, pattern) in [
            engine_common::ClockDuckJumpProfile::Careful,
            engine_common::ClockDuckJumpProfile::Flowing,
        ]
        .into_iter()
        .flat_map(|profile| {
            [
                engine_common::ClockDuckCoursePattern::Platforms,
                engine_common::ClockDuckCoursePattern::Terraces,
                engine_common::ClockDuckCoursePattern::TwoJump,
                engine_common::ClockDuckCoursePattern::Shortcut,
                engine_common::ClockDuckCoursePattern::Parkour,
            ]
            .map(|pattern| (profile, pattern))
        }) {
            for viewport in [
                Viewport::new(800.0, 480.0),
                Viewport::new(1024.0, 768.0),
                Viewport::new(480.0, 800.0),
                Viewport::new(1280.0, 720.0),
            ] {
                let mut state = ClockScenario::init(
                    ClockConfig {
                        // Steady lamps, which never change a frame on their own.
                        lamps: engine_common::ClockLampMode::Steady,
                        aspect_ratio: viewport.aspect_ratio(),
                        duck_jump_profile: Some(profile),
                        duck_course_pattern: Some(pattern),
                        event_profile: engine_common::ClockEventProfile::Off,
                        ..ClockConfig::default()
                    },
                    42,
                );
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::set_reading(
                        ClockReading::new(8, 8, 0).unwrap(),
                    )],
                    Duration::ZERO,
                );
                let normal = ClockScenario::render_frame(&state);
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::trigger_event(
                        engine_common::ClockEventKind::Duck,
                    )],
                    Duration::ZERO,
                );
                let mut scenario = ClockClientScenario {
                    state,
                    time: TimeSource::Host,
                    last_emitted: Cell::new(None),
                    benchmark: None,
                    stations: ClockStationBridge::default(),
                    duck_brain: None,
                    crow_brain: None,
                    tank_brain: None,
                    leases: crate::director::LeaseTable::default(),
                    scripted_duck_lease_claimed: false,
                    scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
                    scripted_tank_lease_claimed: [false; 2],
                };
                let mut renderer = crate::raster::RasterRenderer::new();
                let (mut appeared, mut raised) = (false, false);
                for tick in 0..=scenario_clock::DUCK_TICKS {
                    if tick > 0 {
                        scenario.step(&[], Duration::from_nanos(16_666_667));
                    }
                    // While the course is active, the exit is checked as it
                    // appears and once it is fully open, at the duck's pace:
                    // `Some` of whether it should stand raised.
                    let exit = scenario
                        .state
                        .duck_state()
                        .filter(|duck| duck.outcome.is_none())
                        .filter(|duck| {
                            duck.visit.is_some_and(|visit| {
                                visit.phase == engine_common::ClockDuckPhase::Exiting
                            })
                        })
                        .and_then(|duck| {
                            if !appeared {
                                Some(false)
                            } else if !raised && duck.exit_open_milli == 1000 {
                                Some(true)
                            } else {
                                None
                            }
                        });
                    appeared |= exit == Some(false);
                    raised |= exit == Some(true);
                    let capture_door = door_output.is_some()
                        && profile == engine_common::ClockDuckJumpProfile::Careful
                        && pattern == engine_common::ClockDuckCoursePattern::Platforms
                        && tick <= 90
                        && tick % 2 == 0;
                    if !capture_door
                        && exit.is_none()
                        && ![
                            0,
                            18,
                            60,
                            170,
                            395,
                            600,
                            900,
                            1650,
                            1800,
                            scenario_clock::DUCK_TICKS,
                        ]
                        .contains(&tick)
                    {
                        continue;
                    }
                    let frames = scenario.render_frames(viewport);
                    assert_eq!(frames, scenario.render_frames(viewport));
                    assert!(
                        frames[0]
                            .layers
                            .iter()
                            .map(|l| l.primitives.len())
                            .sum::<usize>()
                            // Includes the wooden surround and cell halos.
                            < 900
                    );
                    assert!(crate::raster::primitive_count(&frames) > 0);
                    let image = renderer.image_from_frames_with_layout(
                        &frames,
                        viewport,
                        scenario.frame_layout(),
                        crate::raster::RasterOptions::default(),
                    );
                    let pixels = image.to_rgb8().unwrap();
                    // Shorter patterns may already be fading after a successful
                    // exit at this timestamp. Only inspect an active course.
                    let active_duck = scenario
                        .state
                        .duck_state()
                        .is_some_and(|duck| duck.outcome.is_none());
                    if let Some(raised) = exit {
                        // The raised flap must be visible inside the scene;
                        // its wood stays flush with the wall before opening.
                        let duck = scenario.state.duck_state().unwrap();
                        let height = scenario_clock::room_height(viewport.aspect_ratio());
                        let world_width = height * viewport.aspect_ratio();
                        let radius = duck.navigation.unwrap().body_radius_milli as f32 / 1000.0;
                        let side = if duck.left_to_right { 1.0 } else { -1.0 };
                        let scale = viewport.height / height;
                        let panel_height = radius * 4.25;
                        let rail_width = 2.25;
                        let x = (viewport.width * 0.5
                            + (world_width * 0.5 - panel_height * 0.6) * side * scale)
                            as usize;
                        let y = (viewport.height * 0.92 - (panel_height + rail_width * 0.5) * scale)
                            as usize;
                        let frame_pixel = pixels.as_slice()[y * pixels.width() as usize + x];
                        let visible = frame_pixel.r > 40
                            && frame_pixel.r > frame_pixel.g
                            && frame_pixel.g > frame_pixel.b;
                        assert_eq!(
                            visible, raised,
                            "raised wooden exit at {tick} in {viewport:?} {pattern:?} {profile:?}"
                        );
                    }
                    let yellow = pixels
                        .as_slice()
                        .iter()
                        .filter(|p| p.r > 240 && p.g > 200 && p.b < 50)
                        .count();
                    if ([60, 170, 395, 600, 900].contains(&tick) || exit == Some(true))
                        && active_duck
                    {
                        assert!(yellow > 25, "duck missing at {tick} in {viewport:?}");
                    }
                    if tick == 0 || tick == scenario_clock::DUCK_TICKS {
                        assert_eq!(yellow, 0);
                        assert_eq!(frames[0], normal);
                    }
                    if capture_door {
                        let directory = door_output.as_ref().unwrap();
                        let stem =
                            format!("hinge-{}x{}-{tick:03}", viewport.width, viewport.height);
                        crate::thruster_visual_tests::write_png(
                            &directory.join(format!("{stem}.png")),
                            &pixels,
                        );
                        let side = if scenario.state.duck_state().unwrap().left_to_right {
                            -1.0
                        } else {
                            1.0
                        };
                        let mut detail = frames[0].clone();
                        detail.camera = engine_common::Camera2::new(
                            engine_common::RenderPoint::new(
                                (240.0 * viewport.aspect_ratio() - 72.0) * side,
                                -181.6,
                            ),
                            96.0,
                        );
                        crate::thruster_visual_tests::write_png(
                            &directory.join(format!("{stem}-detail.png")),
                            &crate::thruster_visual_tests::raster(
                                &detail,
                                Viewport::new(480.0, 320.0),
                            ),
                        );
                    }
                    if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                        let directory = std::path::PathBuf::from(directory);
                        std::fs::create_dir_all(&directory).unwrap();
                        let file = std::fs::File::create(directory.join(format!(
                            "duck-{pattern:?}-{profile:?}-{tick}-{}x{}.png",
                            viewport.width, viewport.height
                        )))
                        .unwrap();
                        let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                        encoder.set_color(png::ColorType::Rgb);
                        encoder.set_depth(png::BitDepth::Eight);
                        encoder
                            .write_header()
                            .unwrap()
                            .write_image_data(pixels.as_bytes())
                            .unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn duck_planning_overlay_is_visible_without_changing_the_physics() {
        for profile in [
            engine_common::ClockDuckJumpProfile::Careful,
            engine_common::ClockDuckJumpProfile::Flowing,
        ] {
            let viewport = Viewport::new(800.0, 480.0);
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: viewport.aspect_ratio(),
                    duck_debug_overlay: true,
                    duck_jump_profile: Some(profile),
                    event_profile: engine_common::ClockEventProfile::Off,
                    ..ClockConfig::default()
                },
                42,
            );
            ClockScenario::step(
                &mut state,
                &[
                    ClockAction::set_reading(ClockReading::new(8, 8, 0).unwrap()),
                    ClockAction::preview_event(engine_common::ClockEventKind::Duck),
                ],
                Duration::ZERO,
            );
            // Until the duck, warmed up, plans its first jump.
            for _ in 0..scenario_clock::DUCK_TICKS {
                if state
                    .duck_state()
                    .and_then(|duck| duck.navigation?.planning?.plan)
                    .is_some()
                {
                    break;
                }
                ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
            }
            if profile == engine_common::ClockDuckJumpProfile::Flowing {
                // Capture the running arc, not an earlier careful fallback.
                for _ in 0..scenario_clock::DUCK_TICKS {
                    let duck = state.duck_state().unwrap();
                    if !duck.grounded
                        && duck.navigation.unwrap().behavior
                            == engine_common::ClockDuckBehavior::Jumping
                        && duck
                            .navigation
                            .unwrap()
                            .planning
                            .unwrap()
                            .plan
                            .is_some_and(|plan| plan.running_takeoff)
                    {
                        break;
                    }
                    ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
                }
                assert!(
                    state
                        .duck_state()
                        .unwrap()
                        .navigation
                        .unwrap()
                        .planning
                        .unwrap()
                        .plan
                        .unwrap()
                        .running_takeoff
                );
            }
            assert!(
                state
                    .duck_state()
                    .unwrap()
                    .navigation
                    .unwrap()
                    .planning
                    .unwrap()
                    .plan
                    .is_some()
            );
            let scenario = ClockClientScenario {
                state,
                time: TimeSource::Host,
                last_emitted: Cell::new(None),
                benchmark: None,
                stations: ClockStationBridge::default(),
                duck_brain: None,
                crow_brain: None,
                tank_brain: None,
                leases: crate::director::LeaseTable::default(),
                scripted_duck_lease_claimed: false,
                scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
                scripted_tank_lease_claimed: [false; 2],
            };
            let frames = scenario.render_frames(viewport);
            assert_eq!(frames, scenario.render_frames(viewport));
            let mut renderer = crate::raster::RasterRenderer::new();
            let image = renderer.image_from_frames_with_layout(
                &frames,
                viewport,
                scenario.frame_layout(),
                crate::raster::RasterOptions::default(),
            );
            let pixels = image.to_rgb8().unwrap();
            let purple = pixels
                .as_slice()
                .iter()
                .filter(|pixel| {
                    pixel.r > 180 && pixel.r < 240 && pixel.g > 70 && pixel.g < 140 && pixel.b > 230
                })
                .count();
            assert!(purple > 20, "planned arc should be visible");
            if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                let file = std::fs::File::create(
                    directory.join(format!("duck-planner-{profile:?}-overlay.png")),
                )
                .unwrap();
                let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                encoder.set_color(png::ColorType::Rgb);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(pixels.as_bytes())
                    .unwrap();
            }
        }
    }

    #[test]
    fn duck_profile_override_preserves_both_choices_and_defaults_to_a_seeded_mix() {
        use engine_common::ClockDuckJumpProfile;
        assert_eq!(
            duck_jump_profile(Some("flowing")),
            Some(ClockDuckJumpProfile::Flowing)
        );
        assert_eq!(
            duck_jump_profile(Some("careful")),
            Some(ClockDuckJumpProfile::Careful)
        );
        for value in [None, Some("mixed"), Some(""), Some("unknown")] {
            assert_eq!(duck_jump_profile(value), None);
        }
    }

    #[test]
    fn duck_course_override_preserves_authored_choices_and_defaults_to_a_seeded_mix() {
        use engine_common::ClockDuckCoursePattern;
        for (value, pattern) in [
            ("platforms", ClockDuckCoursePattern::Platforms),
            ("terraces", ClockDuckCoursePattern::Terraces),
            ("two-jump", ClockDuckCoursePattern::TwoJump),
            ("shortcut", ClockDuckCoursePattern::Shortcut),
            ("parkour", ClockDuckCoursePattern::Parkour),
            ("steps", ClockDuckCoursePattern::Steps),
            ("overhangs", ClockDuckCoursePattern::Overhangs),
            ("forks", ClockDuckCoursePattern::Forks),
            ("parkour-2d", ClockDuckCoursePattern::Parkour2d),
            ("dense-2d", ClockDuckCoursePattern::Dense2d),
        ] {
            assert_eq!(duck_course_pattern(Some(value)), Some(pattern));
        }
        assert_eq!(
            ClockDuckCoursePattern::parse_slug("tanks"),
            Some(ClockDuckCoursePattern::Tanks)
        );
        for value in [None, Some("mixed"), Some("unknown"), Some("tanks")] {
            assert_eq!(duck_course_pattern(value), None);
        }
    }

    #[test]
    fn meltdown_reaches_both_render_paths_and_raster_water_is_visible() {
        check_meltdown_rendering(scenario_clock::ClockWaterLab::Off);
    }

    #[test]
    fn meltdown_collecting_pool_reaches_both_render_paths() {
        check_meltdown_rendering(scenario_clock::ClockWaterLab::Cascade);
    }

    #[test]
    fn meltdown_displacement_reaches_both_render_paths() {
        check_meltdown_rendering(scenario_clock::ClockWaterLab::Displacement);
    }

    #[test]
    fn meltdown_displacement_control_reaches_both_render_paths() {
        check_meltdown_rendering(scenario_clock::ClockWaterLab::DisplacementControl);
    }

    #[test]
    fn meltdown_dynamic_tanks_reach_both_render_paths() {
        for mode in [
            scenario_clock::ClockWaterLab::Floating,
            scenario_clock::ClockWaterLab::FloatingControl,
            scenario_clock::ClockWaterLab::Sinking,
            scenario_clock::ClockWaterLab::Rotating,
            scenario_clock::ClockWaterLab::RotatingControl,
            scenario_clock::ClockWaterLab::Multiple,
            scenario_clock::ClockWaterLab::MultipleControl,
            scenario_clock::ClockWaterLab::Spilling,
            scenario_clock::ClockWaterLab::SpillingControl,
        ] {
            check_meltdown_rendering(mode);
        }
    }

    fn check_meltdown_rendering(water_lab: scenario_clock::ClockWaterLab) {
        for viewport in [
            Viewport::new(800.0, 480.0),
            Viewport::new(480.0, 800.0),
            Viewport::new(1280.0, 720.0),
            Viewport::new(1024.0, 768.0),
        ] {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: viewport.aspect_ratio(),
                    event_profile: engine_common::ClockEventProfile::Off,
                    water_lab,
                    ..ClockConfig::default()
                },
                42,
            );
            ClockScenario::step(
                &mut state,
                &[
                    ClockAction::set_reading(ClockReading::new(8, 8, 0).unwrap()),
                    ClockAction::trigger_event(engine_common::ClockEventKind::Meltdown),
                ],
                Duration::ZERO,
            );
            let mut scenario = ClockClientScenario {
                state,
                time: TimeSource::Host,
                last_emitted: Cell::new(None),
                benchmark: None,
                stations: ClockStationBridge::default(),
                duck_brain: None,
                crow_brain: None,
                tank_brain: None,
                leases: crate::director::LeaseTable::default(),
                scripted_duck_lease_claimed: false,
                scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
                scripted_tank_lease_claimed: [false; 2],
            };
            let mut renderer = crate::raster::RasterRenderer::new();
            let mut final_reforming_pixels = None;
            // The moments of the event on the cabinet, as far in at the
            // display's pace.
            let at = |ticks| scenario.state.room_ticks(ticks);
            let end = scenario
                .state
                .event_duration_ticks(engine_common::ClockEventKind::Meltdown);
            let wet = [at(271), at(456)];
            let moments = [0, at(65), at(163), wet[0], wet[1], at(781), at(977), end];
            let reforming = [26, 98, 195, 326, 651, 912, 944, 1009, 1042, 1074].map(at);
            for tick in 0..=end {
                if tick > 0 {
                    scenario.step(&[], Duration::from_nanos(16_666_667));
                }
                let capture_tick = moments.contains(&tick)
                    || (water_lab == scenario_clock::ClockWaterLab::Off
                        && (reforming.contains(&tick) || tick == end - 1));
                if !capture_tick {
                    continue;
                }
                let frames = scenario.render_frames(viewport);
                assert_eq!(frames, scenario.render_frames(viewport));
                assert!(
                    frames[0]
                        .layers
                        .iter()
                        .map(|l| l.primitives.len())
                        .sum::<usize>()
                        // Inclined columns need two area-preserving pieces,
                        // each with a highlight: 256 more than flat columns.
                        // The surround and bounded cell halos add up to 600.
                        // A spill parcel falls 2.17 times as long at the
                        // world's pull as at the room's old one on the
                        // cabinet, and 3.24 times in portrait, so more share
                        // a frame: at most 1910, in portrait late in the
                        // refill.
                        <= if water_lab == scenario_clock::ClockWaterLab::Off { 2000 } else { 1400 },
                    "bounded cells, columns, spill parcels and reforming face at tick {tick} {viewport:?}"
                );
                assert!(crate::raster::primitive_count(&frames) > 0);
                let image = renderer.image_from_frames_with_layout(
                    &frames,
                    viewport,
                    scenario.frame_layout(),
                    crate::raster::RasterOptions::default(),
                );
                let pixels = image.to_rgb8().unwrap();
                if water_lab == scenario_clock::ClockWaterLab::Off {
                    if tick == end - 1 {
                        final_reforming_pixels = Some(pixels.as_bytes().to_vec());
                    } else if tick == end {
                        assert!(
                            pixels.as_bytes() == final_reforming_pixels.as_deref().unwrap(),
                            "cleanup must not pop to a different face or floor at {viewport:?}"
                        );
                    }
                }
                let blue = pixels
                    .as_slice()
                    .iter()
                    .filter(|p| p.r < 50 && p.g > 100 && p.b > 180)
                    .count();
                if wet.contains(&tick) {
                    assert!(blue > 100, "missing water at tick {tick} {viewport:?}");
                }
                if (tick == 0 && water_lab == scenario_clock::ClockWaterLab::Off) || tick == end {
                    assert_eq!(blue, 0);
                }
                if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                    let directory = std::path::PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let file = std::fs::File::create(directory.join(format!(
                        "meltdown-{}-{tick}-{}x{}.png",
                        water_lab.as_str(),
                        viewport.width,
                        viewport.height
                    )))
                    .unwrap();
                    let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                    encoder.set_color(png::ColorType::Rgb);
                    encoder.set_depth(png::BitDepth::Eight);
                    encoder
                        .write_header()
                        .unwrap()
                        .write_image_data(pixels.as_bytes())
                        .unwrap();
                }
            }
        }
    }

    #[test]
    fn neural_duck_brain_drives_live_clock_visit_and_yields_to_human_takeover() {
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let mut scenario = live(
            19,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        let genome = Arc::new(spacewars_ai::c3::C3Genome::random(7, 0));
        let driver =
            LiveCreatureDriver::from_genome("duck-test", "Duck Test", genome, BodyProfile::duck())
                .unwrap();
        scenario.duck_brain = Some(ClockDuckBrainHost::new(driver));
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..180 {
            scenario.step(&[], dt);
        }
        let diag = scenario.runtime_diagnostics();
        assert!(diag.contains("clock_duck_brain=duck-test"), "{diag}");
        assert!(
            scenario.duck_brain.as_ref().unwrap().decisions > 0,
            "expected live C3 duck brain to emit decisions during Running phase"
        );
        assert!(scenario.state.player_duck_session().is_none());

        // Human takeover (D / North) seamlessly takes control without disrupting the duck.
        let decisions_before = scenario.duck_brain.as_ref().unwrap().decisions;
        scenario.step(&[ClockAction::toggle_player_duck(1)], dt);
        assert!(scenario.state.player_duck_session().is_some());
        for _ in 0..20 {
            scenario.step(&[], dt);
        }
        assert_eq!(
            scenario.duck_brain.as_ref().unwrap().decisions,
            decisions_before,
            "brain must stand aside while human owns the duck"
        );
    }

    #[test]
    fn clock_duck_mix_roster_rotates_between_neural_brains_and_scripted_ducks() {
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let mut scenario = live(
            23,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        let d1 = LiveCreatureDriver::from_genome(
            "duck-alpha",
            "Duck Alpha",
            Arc::new(spacewars_ai::c3::C3Genome::random(11, 0)),
            BodyProfile::duck(),
        )
        .unwrap();
        let d2 = LiveCreatureDriver::from_genome(
            "duck-beta",
            "Duck Beta",
            Arc::new(spacewars_ai::c3::C3Genome::random(12, 0)),
            BodyProfile::duck(),
        )
        .unwrap();
        let roster = LiveBrainRoster::from_drivers(vec![d1, d2], true).unwrap();
        scenario.duck_brain = Some(ClockDuckBrainHost::from_roster(roster, 0));
        let dt = Duration::from_secs_f64(1.0 / 60.0);

        let end_visit = |scenario: &mut ClockClientScenario| {
            // Take over and dismiss to end the visit cleanly through normal reset.
            if scenario.state.player_duck_session().is_none() {
                scenario.step(&[ClockAction::toggle_player_duck(1)], dt);
            }
            scenario.step(&[ClockAction::toggle_player_duck(1)], dt);
            for _ in 0..300 {
                scenario.step(&[], dt);
                if !scenario.state.has_duck_visit() {
                    break;
                }
            }
            assert!(!scenario.state.has_duck_visit(), "duck visit should finish");
        };

        // Visit 0 -> duck-alpha
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_duck_brain=duck-alpha")
        );
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_duck_roster=2")
        );
        assert!(scenario.state.duck_brain_controls_active());
        let decisions_v0 = scenario.duck_brain.as_ref().unwrap().decisions;
        assert!(decisions_v0 > 0);
        end_visit(&mut scenario);

        // Visit 1 -> duck-beta
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_duck_brain=duck-beta"),
            "{}",
            scenario.runtime_diagnostics()
        );
        assert!(scenario.state.duck_brain_controls_active());
        let decisions_v1 = scenario.duck_brain.as_ref().unwrap().decisions;
        assert!(decisions_v1 > decisions_v0);
        end_visit(&mut scenario);

        // Visit 2 -> scripted slot (Careful / Flowing), brain does NOT claim the duck
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_duck_brain=scripted"),
            "{}",
            scenario.runtime_diagnostics()
        );
        assert!(!scenario.state.duck_brain_controls_active());
        assert_eq!(
            scenario.duck_brain.as_ref().unwrap().decisions,
            decisions_v1
        );
    }

    #[test]
    fn clock_duck_brain_setting_reloads_live_on_next_visit_without_disrupting_active_duck() {
        use engine_agent::creature_brains::{
            CreatureBrainEntry, CreatureBrainOrigin, save_compressed,
        };
        use engine_common::ClockDuckBrainMode;

        let dir = tempfile::tempdir().unwrap();
        let entry = CreatureBrainEntry::new(
            "duck-live",
            CreatureBrainOrigin {
                name: "Duck Live".into(),
                task: CreatureTask::ClockDuck,
                source_run_id: None,
                generation: Some(10),
                recipe: None,
                notes: None,
            },
            spacewars_ai::c3::C3Genome::random(31, 0),
        )
        .unwrap();
        save_compressed(dir.path(), &entry, false).unwrap();

        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.duck_brains = ClockDuckBrainMode::Scripted;
        let mut scenario = live(
            0,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        scenario.duck_brain = Some(ClockDuckBrainHost::configured(
            None,
            ClockDuckBrainMode::Scripted,
            0,
            Some(dir.path().to_path_buf()),
        ));
        let dt = Duration::from_secs_f64(1.0 / 60.0);

        let end_visit = |scenario: &mut ClockClientScenario| {
            if scenario.state.player_duck_session().is_none() {
                scenario.step(&[ClockAction::toggle_player_duck(1)], dt);
            }
            scenario.step(&[ClockAction::toggle_player_duck(1)], dt);
            for _ in 0..300 {
                scenario.step(&[], dt);
                if !scenario.state.has_duck_visit() {
                    break;
                }
            }
            assert!(!scenario.state.has_duck_visit());
        };

        // Start in Scripted mode: visit 0 runs scripted.
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        assert!(!scenario.state.duck_brain_controls_active());

        // Switching to Neural mid-visit does not yank control from the running duck.
        let mut next = scenario.state.settings();
        next.duck_brains = ClockDuckBrainMode::Neural;
        scenario.configure_clock(next);
        for _ in 0..30 {
            scenario.step(&[], dt);
        }
        assert!(!scenario.state.duck_brain_controls_active());
        assert_eq!(scenario.duck_brain.as_ref().unwrap().decisions, 0);

        // Once the visit finishes, the pending Neural mode applies for the next visit.
        end_visit(&mut scenario);
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        assert!(scenario.state.duck_brain_controls_active());
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_duck_brain=duck-live")
        );
        assert!(scenario.duck_brain.as_ref().unwrap().decisions > 0);
    }

    #[test]
    fn neural_crow_brain_drives_live_clock_visit_and_yields_to_human_takeover() {
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let mut scenario = live(
            19,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        let genome = Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
            7,
            0,
            engine_common::brain_controls::BrainBinding::crow(),
        ));
        let driver =
            LiveCreatureDriver::from_genome("crow-test", "Crow Test", genome, BodyProfile::crow())
                .unwrap();
        scenario.crow_brain = Some(ClockCrowBrainHost::new(driver));
        scenario.trigger_clock_event(engine_common::ClockEventKind::Crow);
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        let diag = scenario.runtime_diagnostics();
        assert!(diag.contains("clock_crow_brain=crow-test"), "{diag}");
        assert!(scenario.state.crow_brain_controls_active());
        assert!(
            scenario.crow_brain.as_ref().unwrap().decisions > 0,
            "expected live C3 crow brain to emit decisions during neural crow visit"
        );
        assert!(scenario.state.player_crow_session().is_none());

        // Human takeover (`K`) dismisses the ambient neural visit and hands
        // the arena cleanly to the player crow.
        let decisions_before = scenario.crow_brain.as_ref().unwrap().decisions;
        scenario.step(&[ClockAction::toggle_player_crow(1)], dt);
        assert!(scenario.state.player_crow_session().is_some());
        assert!(!scenario.state.crow_brain_controls_active());
        for _ in 0..20 {
            scenario.step(&[], dt);
        }
        assert_eq!(
            scenario.crow_brain.as_ref().unwrap().decisions,
            decisions_before,
            "crow brain must stand aside while human owns the crow"
        );
    }

    #[test]
    fn clock_crow_mix_roster_rotates_between_neural_brains_and_scripted_crows() {
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let mut scenario = live(
            23,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        let d1 = LiveCreatureDriver::from_genome(
            "crow-alpha",
            "Crow Alpha",
            Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
                11,
                0,
                engine_common::brain_controls::BrainBinding::crow(),
            )),
            BodyProfile::crow(),
        )
        .unwrap();
        let d2 = LiveCreatureDriver::from_genome(
            "crow-beta",
            "Crow Beta",
            Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
                12,
                0,
                engine_common::brain_controls::BrainBinding::crow(),
            )),
            BodyProfile::crow(),
        )
        .unwrap();
        let roster = LiveBrainRoster::from_drivers(vec![d1, d2], true).unwrap();
        scenario.crow_brain = Some(ClockCrowBrainHost::from_roster(roster, 0));
        let dt = Duration::from_secs_f64(1.0 / 60.0);

        let end_visit = |scenario: &mut ClockClientScenario| {
            // Toggle player crow on and off to cleanly end the ambient visit.
            scenario.step(&[ClockAction::toggle_player_crow(1)], dt);
            scenario.step(&[ClockAction::toggle_player_crow(1)], dt);
            assert!(!scenario.state.has_crow_visit());
            assert!(scenario.state.player_crow_session().is_none());
            scenario.step(&[], dt);
        };

        // Visit 0 -> crow-alpha
        assert!(scenario.state.preview_crows(1));
        for _ in 0..40 {
            scenario.step(&[], dt);
        }
        let diag0 = scenario.runtime_diagnostics();
        assert!(diag0.contains("clock_crow_brain=crow-alpha"), "{diag0}");
        assert!(diag0.contains("clock_crow_roster=2"), "{diag0}");
        assert!(scenario.state.crow_brain_controls_active());
        let decisions_v0 = scenario.crow_brain.as_ref().unwrap().decisions;
        assert!(decisions_v0 > 0);
        end_visit(&mut scenario);

        // Visit 1 -> crow-beta
        assert!(scenario.state.preview_crows(1));
        for _ in 0..40 {
            scenario.step(&[], dt);
        }
        let diag1 = scenario.runtime_diagnostics();
        assert!(diag1.contains("clock_crow_brain=crow-beta"), "{diag1}");
        assert!(scenario.state.crow_brain_controls_active());
        let decisions_v1 = scenario.crow_brain.as_ref().unwrap().decisions;
        assert!(decisions_v1 > decisions_v0);
        end_visit(&mut scenario);

        // Visit 2 -> scripted slot in Mix mode
        assert!(scenario.state.preview_crows(1));
        for _ in 0..40 {
            scenario.step(&[], dt);
        }
        let diag2 = scenario.runtime_diagnostics();
        assert!(diag2.contains("clock_crow_brain=scripted"), "{diag2}");
        assert!(!scenario.state.crow_brain_controls_active());
        assert_eq!(
            scenario.crow_brain.as_ref().unwrap().decisions,
            decisions_v1
        );
    }

    #[test]
    fn clock_crow_brain_setting_reloads_live_on_next_visit_without_disrupting_active_crow() {
        use engine_agent::creature_brains::{
            CreatureBrainEntry, CreatureBrainOrigin, save_compressed,
        };
        use engine_common::ClockCrowBrainMode;

        let dir = tempfile::tempdir().unwrap();
        let entry = CreatureBrainEntry::new(
            "crow-live",
            CreatureBrainOrigin {
                name: "Crow Live".into(),
                task: CreatureTask::ClockCrow,
                source_run_id: None,
                generation: Some(10),
                recipe: None,
                notes: None,
            },
            spacewars_ai::c3::C3Genome::random_for_binding(
                31,
                0,
                engine_common::brain_controls::BrainBinding::crow(),
            ),
        )
        .unwrap();
        save_compressed(dir.path(), &entry, false).unwrap();

        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.crow_brains = ClockCrowBrainMode::Scripted;
        let mut scenario = live(
            0,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        scenario.crow_brain = Some(ClockCrowBrainHost::configured(
            None,
            ClockCrowBrainMode::Scripted,
            0,
            Some(dir.path().to_path_buf()),
        ));
        let dt = Duration::from_secs_f64(1.0 / 60.0);

        let end_visit = |scenario: &mut ClockClientScenario| {
            scenario.step(&[ClockAction::toggle_player_crow(1)], dt);
            scenario.step(&[ClockAction::toggle_player_crow(1)], dt);
            assert!(!scenario.state.has_crow_visit());
            scenario.step(&[], dt);
        };

        // Start in Scripted mode: visit 0 runs scripted.
        assert!(scenario.state.preview_crows(1));
        for _ in 0..40 {
            scenario.step(&[], dt);
        }
        assert!(!scenario.state.crow_brain_controls_active());

        // Switching to Neural mid-visit does not yank control from the running crow.
        let mut next = scenario.state.settings();
        next.crow_brains = ClockCrowBrainMode::Neural;
        scenario.configure_clock(next);
        for _ in 0..20 {
            scenario.step(&[], dt);
        }
        assert!(!scenario.state.crow_brain_controls_active());
        assert_eq!(scenario.crow_brain.as_ref().unwrap().decisions, 0);

        // Once the visit finishes, the pending Neural mode applies for the next visit.
        end_visit(&mut scenario);
        assert!(scenario.state.preview_crows(1));
        for _ in 0..40 {
            scenario.step(&[], dt);
        }
        assert!(scenario.state.crow_brain_controls_active());
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_crow_brain=crow-live")
        );
        assert!(scenario.crow_brain.as_ref().unwrap().decisions > 0);
    }

    #[test]
    fn neural_crow_flock_assigns_distinct_island_brains_per_member() {
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let mut scenario = live(
            29,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        let d0 = LiveCreatureDriver::from_genome(
            "crow-i0",
            "Crow Island 0",
            Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
                41,
                0,
                engine_common::brain_controls::BrainBinding::crow(),
            )),
            BodyProfile::crow(),
        )
        .unwrap();
        let d1 = LiveCreatureDriver::from_genome(
            "crow-i1",
            "Crow Island 1",
            Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
                42,
                0,
                engine_common::brain_controls::BrainBinding::crow(),
            )),
            BodyProfile::crow(),
        )
        .unwrap();
        let d2 = LiveCreatureDriver::from_genome(
            "crow-i2",
            "Crow Island 2",
            Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
                43,
                0,
                engine_common::brain_controls::BrainBinding::crow(),
            )),
            BodyProfile::crow(),
        )
        .unwrap();
        let roster = LiveBrainRoster::from_drivers(vec![d0, d1, d2], false).unwrap();
        scenario.crow_brain = Some(ClockCrowBrainHost::from_roster(roster, 0));
        assert!(scenario.state.preview_crows(3));
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..30 {
            scenario.step(&[], dt);
        }
        assert!(scenario.state.crow_brain_controls_active());
        assert_eq!(scenario.state.crow_visit_members(), vec![0, 1, 2]);
        let diag = scenario.runtime_diagnostics();
        assert!(
            diag.contains("clock_crow_brain=crow-i0,crow-i1,crow-i2"),
            "{diag}"
        );
        assert!(
            scenario.crow_brain.as_ref().unwrap().decisions >= 60,
            "expected all 3 flockmates to step their independent C3 drivers"
        );
    }

    #[test]
    fn neural_tank_brain_drives_live_clock_tanks_event_and_reloads_between_events() {
        use engine_agent::creature_brains::{
            CreatureBrainEntry, CreatureBrainOrigin, LiveCreatureDriver, save_compressed,
        };
        use engine_common::{ClockEventKind, ClockEventProfile, ClockTankBrainMode};
        use spacewars_ai::c3::C3Genome;

        let dir = tempfile::tempdir().unwrap();
        let genome = Arc::new(C3Genome::random_for_binding(
            41,
            0,
            engine_common::brain_controls::BrainBinding::tank(),
        ));
        let entry = CreatureBrainEntry::new(
            "tank-live",
            CreatureBrainOrigin {
                name: "Tank Live".into(),
                task: CreatureTask::ClockTank,
                source_run_id: None,
                generation: Some(10),
                recipe: None,
                notes: None,
            },
            (*genome).clone(),
        )
        .unwrap();
        save_compressed(dir.path(), &entry, false).unwrap();

        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = ClockEventProfile::Off;
        settings.clock.tank_brains = ClockTankBrainMode::Scripted;
        let mut scenario = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        scenario.tank_brain = Some(ClockTankBrainHost::configured(
            None,
            ClockTankBrainMode::Scripted,
            0,
            Some(dir.path().to_path_buf()),
        ));

        let dt = Duration::from_nanos(16_666_667);
        // Trigger a live Tanks event in Scripted mode; switching to Neural mid-event
        // must defer until the next Tanks event instead of disrupting the active duel.
        scenario.step(&[ClockAction::trigger_event(ClockEventKind::Tanks)], dt);
        assert!(scenario.state.has_tanks_event());
        let mut next = scenario.state.settings();
        next.tank_brains = ClockTankBrainMode::Neural;
        scenario.configure_clock(next);
        for _ in 0..240 {
            scenario.step(&[], dt);
        }
        assert_eq!(scenario.tank_brain.as_ref().unwrap().decisions, 0);

        // Fresh scenario in Neural mode drives both seats once Tanks enters combat.
        let driver =
            LiveCreatureDriver::from_genome("tank-test", "Tank Test", genome, BodyProfile::tank())
                .unwrap();
        let mut live_scenario = live(
            99,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Host,
        );
        live_scenario.tank_brain = Some(ClockTankBrainHost::new(driver));
        live_scenario.step(&[ClockAction::trigger_event(ClockEventKind::Tanks)], dt);
        assert!(live_scenario.state.has_tanks_event());
        for _ in 0..420 {
            live_scenario.step(&[], dt);
            if live_scenario.tank_brain.as_ref().unwrap().decisions >= 20 {
                break;
            }
        }
        let diag = live_scenario.runtime_diagnostics();
        assert!(
            diag.contains("clock_tank_brain=tank-test,tank-test"),
            "{diag}"
        );
        assert!(
            live_scenario.tank_brain.as_ref().unwrap().decisions >= 20,
            "expected neural tank brain decisions during live Clock Tanks combat: {diag}"
        );
    }

    #[test]
    fn clock_launch_registers_runs_autonomous_launch_and_renders() {
        let viewport = Viewport::new(1024.0, 768.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let mut scenario = LAUNCH_REGISTRATION
            .create(42, &settings, viewport, ScenarioStartMode::Normal)
            .unwrap();
        assert_eq!(scenario.registration().id, "clock-launch");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_launch_stage=PegStop")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..120 {
            scenario.step(&[], dt);
        }
        let diag = scenario.runtime_diagnostics();
        assert!(
            !diag.contains("clock_launch_stage=PegStop"),
            "clock-launch should peg STOP and advance autonomously: {diag}"
        );
        assert!(!diag.contains("clock_launch_stage=Stopped"));
        let later = scenario.render_frames(viewport);
        assert!(!later.is_empty());
    }

    #[test]
    fn clock_crewed_launch_registers_runs_and_renders() {
        let viewport = Viewport::new(1024.0, 768.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let mut scenario = CREWED_LAUNCH_REGISTRATION
            .create(42, &settings, viewport, ScenarioStartMode::Normal)
            .unwrap();
        assert_eq!(scenario.registration().id, "clock-crewed-launch");
        assert!(
            scenario
                .runtime_diagnostics()
                .contains("clock_crew_launch_stage=AnchorFoundry")
        );
        let initial = scenario.render_frames(viewport);
        assert!(!initial.is_empty());

        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..180 {
            scenario.step(&[], dt);
        }
        let diag = scenario.runtime_diagnostics();
        assert!(
            diag.contains("clock_crew_launch_foundry_anchored=true"),
            "clock-crewed-launch should anchor its Field Foundry autonomously: {diag}"
        );
        assert!(
            !diag.contains("clock_crew_launch_stage=AnchorFoundry"),
            "clock-crewed-launch should advance past AnchorFoundry autonomously: {diag}"
        );
        assert!(!diag.contains("clock_crew_launch_stage=Stopped"));
        let later = scenario.render_frames(viewport);
        assert!(!later.is_empty());
    }

    #[test]
    fn scene_state_and_live_brain_hot_swap_work_across_clock_visitors() {
        use engine_agent::creature_brains::{self, CreatureBrainEntry, CreatureBrainOrigin};
        use engine_common::brain_controls::BrainBinding;
        use spacewars_control::{SceneActorController, SceneBrainRequest};

        let dir = tempfile::tempdir().unwrap();
        let write_brain = |slug: &str, task: CreatureTask, binding: BrainBinding, seed: u64| {
            let entry = CreatureBrainEntry::new(
                slug,
                CreatureBrainOrigin {
                    name: slug.into(),
                    task,
                    source_run_id: None,
                    generation: Some(5),
                    recipe: None,
                    notes: None,
                },
                spacewars_ai::c3::C3Genome::random_for_binding(seed, 0, binding),
            )
            .unwrap();
            creature_brains::save_compressed(dir.path(), &entry, false).unwrap()
        };
        let duck_path = write_brain(
            "duck-swap",
            CreatureTask::ClockDuck,
            BrainBinding::creature(),
            11,
        );
        let crow_path = write_brain(
            "crow-swap",
            CreatureTask::ClockCrow,
            BrainBinding::crow(),
            12,
        );
        let tank_path = write_brain(
            "tank-swap",
            CreatureTask::ClockTank,
            BrainBinding::tank(),
            13,
        );

        let mut settings = Settings::default();
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;
        settings.clock.tank_brains = engine_common::ClockTankBrainMode::Scripted;
        let viewport = Viewport::new(1024.0, 768.0);
        let mut scenario = create(
            7,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let dt = Duration::from_nanos(16_666_667);

        // Initial scene state exposes Clock metadata and arena/digit bounds in meters.
        let initial = scenario.scene_state().expect("clock scene state");
        assert_eq!(initial.scenario, "clock");
        let clock_summary = initial.clock.as_ref().expect("clock summary");
        assert_eq!(clock_summary.digits.len(), 4);
        assert!(clock_summary.arena_bounds[2] > clock_summary.arena_bounds[0]);
        assert!(clock_summary.arena_bounds[3] > clock_summary.arena_bounds[1]);

        // Reject invalid actor or missing brain spec loudly.
        assert!(
            scenario
                .swap_scene_brain(&SceneBrainRequest::new("clock.unknown", "scripted"))
                .is_err()
        );
        assert!(
            scenario
                .swap_scene_brain(&SceneBrainRequest::new("clock.duck", "does-not-exist-xyz"))
                .is_err()
        );

        // Trigger a live Duck visit and hot-swap it to C3 mid-visit, then back to scripted.
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        let before_swap = scenario.scene_state().unwrap();
        let duck_before = before_swap
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .expect("active clock.duck actor");
        assert_eq!(duck_before.controller, SceneActorController::Scripted);

        let swap = scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "clock.duck",
                duck_path.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(swap.controller, SceneActorController::C3);
        assert_eq!(swap.brain.as_deref(), Some("duck-swap"));
        for _ in 0..10 {
            scenario.step(&[], dt);
        }
        let during_c3 = scenario.scene_state().unwrap();
        let duck_c3 = during_c3
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap();
        assert_eq!(duck_c3.controller, SceneActorController::C3);
        assert_eq!(duck_c3.brain.as_deref(), Some("duck-swap"));

        let release = scenario
            .swap_scene_brain(&SceneBrainRequest::new("clock.duck", "scripted"))
            .unwrap();
        assert_eq!(release.controller, SceneActorController::Scripted);
        scenario.step(&[], dt);
        let after_release = scenario.scene_state().unwrap();
        let duck_scripted = after_release
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap();
        assert_eq!(duck_scripted.controller, SceneActorController::Scripted);

        // Configure Crow & Tank brains ahead of visits and verify `configured_brains`.
        let crow_swap = scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "clock.crow",
                crow_path.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(crow_swap.controller, SceneActorController::C3);
        assert_eq!(crow_swap.brain.as_deref(), Some("crow-swap"));

        let tank_swap = scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "clock.tank:0",
                tank_path.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(tank_swap.controller, SceneActorController::C3);
        assert_eq!(tank_swap.brain.as_deref(), Some("tank-swap"));
    }

    #[test]
    fn duck_swap_during_human_takeover_and_world_coords_and_visitors_are_consistent() {
        use engine_agent::creature_brains::{self, CreatureBrainEntry, CreatureBrainOrigin};
        use engine_common::brain_controls::BrainBinding;
        use spacewars_control::{SceneActorController, SceneBrainRequest, SceneStatePredicate};

        let dir = tempfile::tempdir().unwrap();
        let make_duck = |slug: &str, seed: u64| {
            let entry = CreatureBrainEntry::new(
                slug,
                CreatureBrainOrigin {
                    name: slug.into(),
                    task: CreatureTask::ClockDuck,
                    source_run_id: None,
                    generation: Some(5),
                    recipe: None,
                    notes: None,
                },
                spacewars_ai::c3::C3Genome::random_for_binding(seed, 0, BrainBinding::creature()),
            )
            .unwrap();
            let path = creature_brains::save_compressed(dir.path(), &entry, false).unwrap();
            let driver = LiveCreatureDriver::from_entry(&entry, BodyProfile::duck()).unwrap();
            (path, driver)
        };
        let (path_a, drv_a) = make_duck("duck-a", 101);
        let (_path_b, drv_b) = make_duck("duck-b", 102);

        let viewport = Viewport::new(1024.0, 768.0);
        let mut settings = Settings::default();
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        let mut boxed = create(
            19,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let scenario = boxed
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        // Install a 2-brain roster and force active index = 1 (B1 reproducer).
        let mut host = ClockDuckBrainHost::from_roster(
            LiveBrainRoster::from_drivers(vec![drv_a, drv_b], false).unwrap(),
            1,
        );
        host.visit_index = 0;
        scenario.duck_brain = Some(host);

        let dt = Duration::from_nanos(16_666_667);
        scenario.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
        assert_eq!(scenario.duck_brain.as_ref().unwrap().active, Some(1));

        // B8 + B9: automatic duck world X matches world_position (within room bounds)
        // and `SceneStatePredicate { event_kind: Some("duck") }` matches live visit.
        let auto_scene = scenario.scene_state().unwrap();
        let auto_duck = auto_scene
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap();
        let bounds = auto_scene.clock.as_ref().unwrap().arena_bounds;
        assert!(
            auto_duck.pos[0] >= bounds[0] && auto_duck.pos[0] <= bounds[2],
            "duck pos {:?} outside arena bounds {:?}",
            auto_duck.pos,
            bounds
        );
        assert!(
            SceneStatePredicate {
                event_kind: Some("duck".into()),
                ..Default::default()
            }
            .matches(&auto_scene),
            "scene wait --event duck must match active duck visit"
        );

        // Human takes over the active duck (active index was 1).
        scenario.step(&[ClockAction::toggle_player_duck(1)], dt);
        assert!(scenario.state.player_duck_session().is_some());
        let human_scene = scenario.scene_state().unwrap();
        let human_duck = human_scene
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap();
        assert_eq!(human_duck.controller, SceneActorController::Human);
        // Continuity across takeover: world X should stay close (not jump 60+ m).
        assert!(
            (human_duck.pos[0] - auto_duck.pos[0]).abs() < 5.0,
            "duck X jumped across takeover: auto={} human={}",
            auto_duck.pos[0],
            human_duck.pos[0]
        );

        // Swap to a 1-brain roster while human owns the duck; neither diagnostics
        // nor dismissing the human duck may panic (B1).
        let swapped = scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "clock.duck",
                path_a.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(swapped.controller, SceneActorController::Human);
        let _diag = scenario.runtime_diagnostics();
        scenario.step(&[ClockAction::toggle_player_duck(1)], dt);
        for _ in 0..90 {
            scenario.step(&[], dt);
        }
    }

    #[test]
    fn crow_and_tank_indexed_swaps_isolate_siblings_and_preserve_pending_mode() {
        use engine_agent::creature_brains::{self, CreatureBrainEntry, CreatureBrainOrigin};
        use engine_common::brain_controls::BrainBinding;
        use spacewars_control::{SceneActorController, SceneBrainRequest, SceneStatePredicate};

        let dir = tempfile::tempdir().unwrap();
        let save = |slug: &str, task: CreatureTask, binding: BrainBinding, seed: u64| {
            let entry = CreatureBrainEntry::new(
                slug,
                CreatureBrainOrigin {
                    name: slug.into(),
                    task,
                    source_run_id: None,
                    generation: Some(5),
                    recipe: None,
                    notes: None,
                },
                spacewars_ai::c3::C3Genome::random_for_binding(seed, 0, binding),
            )
            .unwrap();
            creature_brains::save_compressed(dir.path(), &entry, false).unwrap()
        };
        let crow_path = save(
            "crow-one",
            CreatureTask::ClockCrow,
            BrainBinding::crow(),
            41,
        );
        let tank_path = save(
            "tank-zero",
            CreatureTask::ClockTank,
            BrainBinding::tank(),
            42,
        );

        let viewport = Viewport::new(1024.0, 768.0);
        let mut settings = Settings::default();
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;
        settings.clock.tank_brains = engine_common::ClockTankBrainMode::Scripted;
        let mut boxed = create(
            7,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let scenario = boxed
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        let dt = Duration::from_nanos(16_666_667);

        // Start a 3-bird scripted crow visit and schedule a pending Neural mode (N2).
        scenario.step(
            &[ClockAction::set_reading(
                ClockReading::new(12, 34, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        assert!(scenario.state.preview_crows(3));
        for _ in 0..30 {
            scenario.step(&[], dt);
        }
        scenario
            .crow_brain
            .as_mut()
            .unwrap()
            .set_mode(engine_common::ClockCrowBrainMode::Neural, true);
        assert_eq!(
            scenario.crow_brain.as_ref().unwrap().pending_mode,
            Some(engine_common::ClockCrowBrainMode::Neural)
        );

        let before = scenario.scene_state().unwrap();
        assert!(
            SceneStatePredicate {
                event_kind: Some("crow".into()),
                ..Default::default()
            }
            .matches(&before),
            "scene wait --event crow must match live crow visit (B9)"
        );
        let crow0_before = before
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .unwrap()
            .pos;

        // B2: Indexed swap on live scripted flock rejects without respawning/converting siblings.
        let err = scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "clock.crow:1",
                crow_path.to_str().unwrap(),
            ))
            .unwrap_err();
        assert_eq!(
            err.code(),
            spacewars_control::ControlFailureCode::ActionUnavailable
        );
        // N2: Rejected request must not cancel pending_mode.
        assert_eq!(
            scenario.crow_brain.as_ref().unwrap().pending_mode,
            Some(engine_common::ClockCrowBrainMode::Neural)
        );
        let after = scenario.scene_state().unwrap();
        let crow0_after = after
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .unwrap();
        assert_eq!(crow0_after.pos, crow0_before);
        assert_eq!(crow0_after.controller, SceneActorController::Scripted);

        // B3: Pre-visit indexed tank swap only binds clock.tank:0, leaving clock.tank:1 scripted.
        let mut tank_boxed = create(
            13,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let tank_scenario = tank_boxed
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        let pre = tank_scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "clock.tank:0",
                tank_path.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(pre.controller, SceneActorController::C3);
        tank_scenario.trigger_clock_event(engine_common::ClockEventKind::Tanks);
        for _ in 0..180 {
            tank_scenario.step(&[], dt);
            if tank_scenario
                .state
                .tanks_state()
                .is_some_and(|t| t.present[0] && t.present[1])
            {
                break;
            }
        }
        let duel = tank_scenario.scene_state().unwrap();
        let tank0 = duel
            .actors
            .iter()
            .find(|a| a.id == "clock.tank:0")
            .expect("tank 0");
        let tank1 = duel
            .actors
            .iter()
            .find(|a| a.id == "clock.tank:1")
            .expect("tank 1");
        assert_eq!(tank0.controller, SceneActorController::C3);
        assert_eq!(tank0.brain.as_deref(), Some("tank-zero"));
        assert_eq!(tank1.controller, SceneActorController::Scripted);
        // N1: Tank health is normalized by FULL_HEALTH (<= 1.0, and full starts near 1.0).
        let hp0 = tank0.health.unwrap();
        assert!(hp0 > 0.0 && hp0 <= 1.0);
    }

    #[test]
    fn director_leases_steer_clock_duck_crow_and_tank_in_scripted_and_c3_modes() {
        use spacewars_control::{
            DirectorDirective, DirectorExitSide, DirectorGoal, DirectorTarget,
            SceneActorController, SceneClearRequest, SceneDirectRequest,
        };

        let dt = Duration::from_nanos(16_666_667);
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;
        settings.clock.tank_brains = engine_common::ClockTankBrainMode::Scripted;

        // 1. Scripted Duck: lease keeps controller == Scripted, steers, respects
        // human takeover, and releases back to native scripted AI on expiry.
        let mut duck_box = create(
            11,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let duck = duck_box
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        duck.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..120 {
            duck.step(&[], dt);
            if duck.state.duck_scene_motion().is_some() {
                break;
            }
        }
        assert!(duck.state.has_duck_visit());
        assert!(duck.state.duck_scene_motion().is_some());
        let directed = duck
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point { pos: [18.0, -34.0] },
                    100, // 6 ticks
                ),
            ))
            .unwrap();
        assert_eq!(directed.actor, "clock.duck");
        assert_eq!(directed.lease.status, "active");
        for _ in 0..3 {
            duck.step(&[], dt);
        }
        assert!(duck.scripted_duck_lease_claimed);
        let duck_scene = duck.scene_state().unwrap();
        let duck_actor = duck_scene
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .expect("duck actor");
        // Must still report Scripted (not C3) even though brain control channel is claimed!
        assert_eq!(duck_actor.controller, SceneActorController::Scripted);
        assert!(duck_actor.lease.is_some());
        for _ in 0..4 {
            duck.step(&[], dt);
        }
        assert!(duck.leases.get("clock.duck").is_none());
        assert!(!duck.scripted_duck_lease_claimed);
        assert!(!duck.state.duck_brain_controls_active());

        // Human takeover sets lease status to human_override.
        duck.direct_scene(&SceneDirectRequest::new(
            "clock.duck",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Point {
                    pos: [-15.0, -34.0],
                },
                2_000,
            ),
        ))
        .unwrap();
        duck.step(&[ClockAction::toggle_player_duck(1)], dt);
        let overridden = duck.scene_state().unwrap();
        let duck_human = overridden
            .actors
            .iter()
            .find(|a| a.id == "clock.duck")
            .unwrap();
        assert_eq!(duck_human.controller, SceneActorController::Human);
        assert_eq!(duck_human.lease.as_ref().unwrap().status, "human_override");

        // 2. Scripted Crow: perch digit(0), exit(right), and prefix clear.
        let mut crow_box = create(
            19,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let crow = crow_box
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        crow.step(
            &[ClockAction::set_reading(
                ClockReading::new(12, 34, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        assert!(crow.state.preview_crows(2));
        for _ in 0..20 {
            crow.step(&[], dt);
        }
        let perch = crow
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 0 },
                    3_000,
                ),
            ))
            .unwrap();
        assert_eq!(perch.actor, "clock.crow:0");
        assert!(matches!(perch.lease.status.as_str(), "active" | "arrived"));
        for _ in 0..10 {
            crow.step(&[], dt);
        }
        assert!(crow.scripted_crow_lease_claimed[0]);
        assert!(!crow.scripted_crow_lease_claimed[1]);

        let exit_res = crow
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Exit {
                        side: DirectorExitSide::Right,
                    },
                    2_000,
                ),
            ))
            .unwrap();
        assert_eq!(exit_res.lease.directive, "exit");
        crow.step(&[], dt);
        let crow_scene = crow.scene_state().unwrap();
        let crow0 = crow_scene
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .unwrap();
        assert_eq!(crow0.posture, "leaving");
        let cleared = crow
            .clear_scene_leases(&SceneClearRequest::new(Some("clock.crow".into())))
            .unwrap();
        assert_eq!(cleared.cleared, vec!["clock.crow:0".to_owned()]);
        assert!(!crow.scripted_crow_lease_claimed[0]);

        // 3. Tanks: scripted go_to with weapons_hold drives without firing, then
        // releases cleanly; C3 tank with weapons_hold also respects weapons_hold.
        let mut tank_box = create(
            23,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let tanks = tank_box
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        tanks.trigger_clock_event(engine_common::ClockEventKind::Tanks);
        for _ in 0..240 {
            tanks.step(&[], dt);
            if tanks.state.tanks_combat_active() {
                break;
            }
        }
        assert!(tanks.state.tanks_combat_active());
        let shots_before = tanks
            .state
            .tank_combat_telemetry(0)
            .map_or(0, |(shots, _)| shots);
        let mut hold_fire = DirectorGoal::new(
            DirectorDirective::GoTo,
            DirectorTarget::Point { pos: [0.0, -34.0] },
            1_000,
        );
        hold_fire.weapons_free = Some(false);
        tanks
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", hold_fire))
            .unwrap();
        for _ in 0..30 {
            tanks.step(&[], dt);
        }
        assert!(tanks.scripted_tank_lease_claimed[0]);
        let shots_after = tanks
            .state
            .tank_combat_telemetry(0)
            .map_or(0, |(shots, _)| shots);
        assert_eq!(
            shots_after, shots_before,
            "weapons_hold scripted tank must not fire"
        );
        let cleared = tanks
            .clear_scene_leases(&SceneClearRequest::new(Some("clock.tank:0".into())))
            .unwrap();
        assert_eq!(cleared.cleared, vec!["clock.tank:0".to_owned()]);
        assert!(!tanks.scripted_tank_lease_claimed[0]);

        // C3 tank with weapons_hold must also hold fire even with a random genome.
        let tank_genome = Arc::new(spacewars_ai::c3::C3Genome::random_for_binding(
            77,
            0,
            engine_common::brain_controls::BrainBinding::tank(),
        ));
        let tank_driver = LiveCreatureDriver::from_genome(
            "tank-hold",
            "Tank Hold",
            tank_genome,
            BodyProfile::tank(),
        )
        .unwrap();
        let mut c3_host = ClockTankBrainHost::new(tank_driver.clone());
        c3_host.seat_drivers[0] = Some(tank_driver);
        c3_host.last_event_seed = tanks.state.tanks_event_seed();
        tanks.tank_brain = Some(c3_host);
        let shots_c3_before = tanks
            .state
            .tank_combat_telemetry(0)
            .map_or(0, |(shots, _)| shots);
        let mut c3_hold =
            DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 1_000);
        c3_hold.weapons_free = Some(false);
        tanks
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", c3_hold))
            .unwrap();
        for _ in 0..30 {
            tanks.step(&[], dt);
        }
        let shots_c3_after = tanks
            .state
            .tank_combat_telemetry(0)
            .map_or(0, |(shots, _)| shots);
        assert_eq!(
            shots_c3_after, shots_c3_before,
            "weapons_hold C3 tank must not fire"
        );
        assert!(tanks.tank_brain.as_ref().unwrap().decisions >= 30);
    }

    #[test]
    fn director_clock_regressions_ttl_timing_crow_clear_tank_weapons_hold_and_self_latch() {
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneBrainRequest, SceneClearRequest,
            SceneDirectRequest,
        };

        let dt = Duration::from_nanos(16_666_667);
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;
        settings.clock.tank_brains = engine_common::ClockTankBrainMode::Scripted;

        // N3 + N2 + B7: Pre-visit `hold self` latches position when duck arrives,
        // rejected brain swap preserves cleanup, and 6-tick TTL applies on ticks 1..=6.
        let mut duck_box = create(
            31,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let duck = duck_box
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        let pre_visit = duck
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        assert_eq!(pre_visit.lease.status, "blocked");
        duck.trigger_clock_event(engine_common::ClockEventKind::Duck);
        for _ in 0..120 {
            duck.step(&[], dt);
            if duck.state.duck_scene_motion().is_some() {
                break;
            }
        }
        assert!(duck.state.duck_scene_motion().is_some());
        duck.step(&[], dt);
        let latched_status = duck.leases.status("clock.duck").unwrap().status;
        assert!(
            matches!(latched_status.as_str(), "active" | "arrived"),
            "pre-visit hold self must latch on arrival, got {latched_status}"
        );
        // N2: Rejected brain swap during scripted lease must not break cleanup on clear.
        assert!(
            duck.swap_scene_brain(&SceneBrainRequest::new("clock.duck", "no-such-brain-xyz"))
                .is_err()
        );
        assert!(duck.scripted_duck_lease_claimed);
        duck.clear_scene_leases(&SceneClearRequest::new(Some("clock.duck".into())))
            .unwrap();
        assert!(!duck.scripted_duck_lease_claimed);
        assert!(!duck.state.duck_brain_controls_active());

        // B7: 100ms (6-tick) lease claims & drives on tick 1 and releases right after tick 6.
        duck.direct_scene(&SceneDirectRequest::new(
            "clock.duck",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Point { pos: [20.0, -34.0] },
                100,
            ),
        ))
        .unwrap();
        duck.step(&[], dt);
        assert!(
            duck.scripted_duck_lease_claimed && duck.state.duck_brain_controls_active(),
            "duck lease controls must take effect on tick 1 (B7)"
        );
        assert_eq!(duck.leases.get("clock.duck").unwrap().remaining_ticks, 5);
        for _ in 0..5 {
            duck.step(&[], dt);
        }
        assert!(duck.leases.get("clock.duck").is_none());
        assert!(!duck.scripted_duck_lease_claimed);
        assert!(!duck.state.duck_brain_controls_active());

        // B8: Clearing a scripted crow lease replans immediately instead of pursuing cleared waypoint.
        let mut crow_box = create(
            37,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let crow = crow_box
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        crow.step(
            &[ClockAction::set_reading(
                ClockReading::new(12, 34, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        assert!(crow.state.preview_crows(1));
        for _ in 0..20 {
            crow.step(&[], dt);
        }
        let directed_pt = [13.0_f32, 10.0_f32];
        crow.direct_scene(&SceneDirectRequest::new(
            "clock.crow:0",
            DirectorGoal::new(
                DirectorDirective::Perch,
                DirectorTarget::Point { pos: directed_pt },
                3_000,
            ),
        ))
        .unwrap();
        crow.step(&[], dt);
        crow.clear_scene_leases(&SceneClearRequest::new(Some("clock.crow:0".into())))
            .unwrap();
        crow.step(&[], dt);
        let (_, _, _, post_clear_goal) = crow.state.crow_scene_kinematics(0).unwrap();
        if let Some((_, gpos)) = post_clear_goal {
            let d = (gpos[0] - directed_pt[0]).hypot(gpos[1] - directed_pt[1]);
            assert!(
                d > 1.0,
                "cleared scripted crow must replan autonomously instead of keeping cleared waypoint {gpos:?}"
            );
        }

        // B6 + B9: Scripted tanks under weapons_hold with absent target NEVER fire,
        // and right-facing tank (slot 1) can engage and fire at left tank (slot 0).
        let mut tank_box = create(
            41,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let tanks = tank_box
            .as_any_mut()
            .downcast_mut::<ClockClientScenario>()
            .unwrap();
        tanks.trigger_clock_event(engine_common::ClockEventKind::Tanks);
        for _ in 0..240 {
            tanks.step(&[], dt);
            if tanks.state.tanks_combat_active() {
                break;
            }
        }
        assert!(tanks.state.tanks_combat_active());
        let shots0 = tanks
            .state
            .tank_combat_telemetry(0)
            .map_or(0, |(shots, _)| shots);
        let mut hold_absent = DirectorGoal::new(
            DirectorDirective::Engage,
            DirectorTarget::Actor {
                id: "clock.duck".into(),
            },
            5_000,
        );
        hold_absent.weapons_free = Some(false);
        tanks
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", hold_absent))
            .unwrap();
        for _ in 0..180 {
            tanks.step(&[], dt);
        }
        assert_eq!(
            tanks
                .state
                .tank_combat_telemetry(0)
                .map_or(0, |(shots, _)| shots),
            shots0,
            "weapons_hold tank must not fire even while target is lost (B6)"
        );

        // B9: Left-facing tank (slot 1) engaging slot 0 aligns and fires.
        let shots1_before = tanks
            .state
            .tank_combat_telemetry(1)
            .map_or(0, |(shots, _)| shots);
        tanks
            .direct_scene(&SceneDirectRequest::new(
                "clock.tank:1",
                DirectorGoal::new(
                    DirectorDirective::Engage,
                    DirectorTarget::Actor {
                        id: "clock.tank:0".into(),
                    },
                    6_000,
                ),
            ))
            .unwrap();
        for _ in 0..240 {
            tanks.step(&[], dt);
            if tanks
                .state
                .tank_combat_telemetry(1)
                .is_some_and(|(shots, _)| shots > shots1_before)
            {
                break;
            }
        }
        assert!(
            tanks
                .state
                .tank_combat_telemetry(1)
                .is_some_and(|(shots, _)| shots > shots1_before),
            "left-facing scripted tank (slot 1) must align and fire in engage directive (B9)"
        );
    }

    #[test]
    fn clock_duck_exit_marks_terminal_arrived_and_dwell_requires_settled_ticks() {
        use spacewars_control::{
            DirectorDirective, DirectorExitSide, DirectorGoal, DirectorTarget, SceneDirectRequest,
        };

        let viewport = Viewport::new(800.0, 480.0);
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        let state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: viewport.aspect_ratio(),
                duck_course_pattern: Some(engine_common::ClockDuckCoursePattern::Terraces),
                event_profile: engine_common::ClockEventProfile::Off,
                ..ClockConfig::default()
            },
            51,
        );
        let mut clock = ClockClientScenario {
            state,
            time: TimeSource::Host,
            last_emitted: Cell::new(None),
            benchmark: None,
            stations: ClockStationBridge::default(),
            duck_brain: None,
            crow_brain: None,
            tank_brain: None,
            leases: crate::director::LeaseTable::default(),
            scripted_duck_lease_claimed: false,
            scripted_crow_lease_claimed: [false; engine_common::CLOCK_MAX_CROWS],
            scripted_tank_lease_claimed: [false; 2],
        };
        clock.trigger_clock_event(engine_common::ClockEventKind::Duck);
        // Let the native duck traverse the course onto the far landing near its exit doorway.
        for _ in 0..2400 {
            clock.step(&[], dt);
            if let Some((pos, _, _, _)) = clock.state.duck_scene_motion()
                && let Some(ds) = clock.state.duck_state()
                && ds.grounded
            {
                let near_far = if ds.left_to_right {
                    pos[0] > 42.0
                } else {
                    pos[0] < -42.0
                };
                if near_far {
                    break;
                }
            }
        }
        assert!(clock.state.duck_scene_motion().is_some());

        // 1. `dwell self` starts `active`, stays `active` before CREATURE_DWELL_TICKS,
        // and becomes `arrived` once the duck settles for a full second.
        let dwell_res = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(DirectorDirective::Dwell, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        assert_eq!(dwell_res.lease.lease_id, 1);
        assert_eq!(dwell_res.lease.status, "active");
        for _ in 0..30 {
            clock.step(&[], dt);
        }
        assert_eq!(
            clock.leases.status("clock.duck").unwrap().status,
            "active",
            "dwell must not report arrived before CREATURE_DWELL_TICKS"
        );
        for _ in 0..120 {
            clock.step(&[], dt);
            if clock
                .leases
                .status("clock.duck")
                .is_some_and(|l| l.status == "arrived")
            {
                break;
            }
        }
        assert_eq!(clock.leases.status("clock.duck").unwrap().status, "arrived");

        // 2. `exit` through the duck's open far doorway gets lease_id 2; once the duck
        // walks out (`ClockDuckOutcome::Exited`), status flips immediately to terminal
        // `arrived` (even while `EventPhase::Resetting` holds the visit envelope) and
        // never forces a subsequent visit out.
        let exit_side = if clock.state.duck_state().is_none_or(|d| d.left_to_right) {
            DirectorExitSide::Right
        } else {
            DirectorExitSide::Left
        };
        let exit_res = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Exit { side: exit_side },
                    20_000,
                ),
            ))
            .unwrap();
        assert_eq!(exit_res.lease.lease_id, 2);
        assert_eq!(exit_res.lease.status, "active");
        for _ in 0..600 {
            clock.step(&[], dt);
            if clock
                .state
                .duck_state()
                .is_some_and(|d| d.outcome == Some(engine_common::ClockDuckOutcome::Exited))
            {
                break;
            }
        }
        assert_eq!(
            clock.state.duck_state().and_then(|d| d.outcome),
            Some(engine_common::ClockDuckOutcome::Exited),
            "directed exit near the far doorway should walk the duck out"
        );
        assert_eq!(
            clock.leases.status("clock.duck").unwrap().status,
            "arrived",
            "completed exit lease must immediately report `arrived` rather than `blocked`"
        );
        // Advancing while `Resetting` keeps the completed exit lease terminal `arrived`.
        for _ in 0..45 {
            clock.step(&[], dt);
        }
        assert!(!clock.scripted_duck_lease_claimed);
        assert_eq!(clock.leases.status("clock.duck").unwrap().status, "arrived");

        // 3. Crow `exit left` also transitions to terminal `arrived` once the flock departs.
        clock.trigger_clock_event(engine_common::ClockEventKind::Crow);
        for _ in 0..90 {
            clock.step(&[], dt);
            if !clock.state.crow_states().is_empty() {
                break;
            }
        }
        assert!(clock.state.has_crow_visit());
        let crow_exit = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow",
                DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Exit {
                        side: DirectorExitSide::Left,
                    },
                    15_000,
                ),
            ))
            .unwrap();
        assert_eq!(crow_exit.lease.lease_id, 3);
        for _ in 0..900 {
            clock.step(&[], dt);
            if !clock.state.has_crow_visit() {
                break;
            }
        }
        assert!(!clock.state.has_crow_visit());
        assert_eq!(
            clock.leases.status("clock.crow").unwrap().status,
            "arrived",
            "completed crow exit lease must report `arrived` rather than `blocked`"
        );
    }

    #[test]
    fn clock_stage_director_co_stages_duck_and_crow_with_lit_perch_lamps_emotes_and_auto_exit() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorEmote,
            DirectorExitSide, DirectorGoal, DirectorTarget, SceneClearRequest, SceneDirectRequest,
        };

        let dt = Duration::from_nanos(16_666_667);
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;

        // B6: Use deterministic scripted time (never host wall clock).
        let reading = Arc::new(std::sync::Mutex::new(Some(
            ClockReading::new(12, 34, 0).unwrap(),
        )));
        let mut clock = live(
            101,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::clone(&reading)),
        );
        clock.step(&[], dt);

        // 1. Co-stage a flat-stage Duck (entering left -> exiting right) AND a 2-crow flock.
        let duck_req = ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Duck,
            expected_scenario_revision: 1,
            expected_event_id: 0,
            crow_count: None,
            flat_stage: Some(true),
            entry_side: Some(DirectorExitSide::Left),
        };
        clock.trigger_clock_event_staged(&duck_req);
        let crow_req = ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: 1,
            crow_count: Some(2),
            flat_stage: None,
            entry_side: None,
        };
        clock.trigger_clock_event_staged(&crow_req);

        for _ in 0..90 {
            clock.step(&[], dt);
            if clock.state.duck_scene_motion().is_some() && clock.state.crow_states().len() == 2 {
                break;
            }
        }
        assert!(
            clock.state.duck_scene_motion().is_some(),
            "flat-stage duck should spawn"
        );
        assert_eq!(
            clock.state.crow_states().len(),
            2,
            "crow_count=2 should co-stage 2 crows alongside duck"
        );

        let snap = clock.scene_state().unwrap();
        let clock_summary = snap.clock.as_ref().unwrap();
        assert!(clock_summary.floor_y.is_some());
        assert_eq!(clock_summary.duck_exit_side.as_deref(), Some("right"));
        assert!(
            clock_summary
                .digit_perches
                .as_ref()
                .is_some_and(|p| p.len() == 4 && p.iter().all(Option::is_some))
        );
        assert!(snap.actors.iter().any(|a| a.id == "clock.lamp:left"));
        assert!(snap.actors.iter().any(|a| a.id == "clock.lamp:right"));

        // 2. Direct crow:0 to perch on digit(0): wait for touchdown, then verify
        // >= 2 seconds of consecutive perched stability without pogo-bouncing.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 0 },
                    30_000,
                ),
            ))
            .unwrap();
        let mut landed = false;
        for _ in 0..420 {
            clock.step(&[], dt);
            if clock
                .state
                .crow_states()
                .iter()
                .any(|c| c.member == 0 && c.phase == engine_common::ClockCrowPhase::Perched)
            {
                landed = true;
                break;
            }
        }
        assert!(landed, "directed crow must land on digit(0)");
        assert_eq!(
            clock.leases.status("clock.crow:0").unwrap().status,
            "arrived"
        );
        let mut consecutive_perched = 0u32;
        for _ in 0..150 {
            clock.step(&[], dt);
            assert!(
                clock
                    .state
                    .crow_states()
                    .iter()
                    .any(|c| c.member == 0 && c.phase == engine_common::ClockCrowPhase::Perched),
                "directed crow must not pogo-bounce off digit(0) at hold tick {consecutive_perched}"
            );
            consecutive_perched += 1;
        }
        assert!(consecutive_perched >= 150);

        // 3. Flock-wide `scene direct clock.crow` supersedes lingering per-member leases.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 1 },
                    20_000,
                ),
            ))
            .unwrap();
        assert!(
            clock.leases.get("clock.crow:0").is_none(),
            "flock-wide direct must supersede per-member crow:0 lease"
        );
        assert!(clock.leases.get("clock.crow").is_some());

        // 3b. Hold the duck center-left on the flat stage and direct crow:0 to land on
        // the stage floor beside the duck (passing cleanly beneath upper digit perches).
        let floor_y = clock.state.scene_floor_y();
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point {
                        pos: [-14.0, floor_y + 1.5],
                    },
                    25_000,
                ),
            ))
            .unwrap();
        for _ in 0..180 {
            clock.step(&[], dt);
            if clock
                .leases
                .status("clock.duck")
                .is_some_and(|l| l.status == "arrived")
            {
                break;
            }
        }
        let mut beside_duck = DirectorGoal::new(
            DirectorDirective::Perch,
            DirectorTarget::Actor {
                id: "clock.duck".into(),
            },
            20_000,
        );
        beside_duck.stand_off = Some(9.0);
        beside_duck.face = Some(DirectorTarget::Actor {
            id: "clock.duck".into(),
        });
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                beside_duck.clone(),
            ))
            .unwrap();
        let mut landed_on_floor = false;
        let mut final_crow_x = 0.0f32;
        for _ in 0..600 {
            clock.step(&[], dt);
            if let Some(c0) = clock.state.crow_states().iter().find(|c| c.member == 0)
                && c0.phase == engine_common::ClockCrowPhase::Perched
                && (c0.position_milli[1] as f32 / 1000.0) < floor_y + 3.0
            {
                landed_on_floor = true;
                final_crow_x = c0.position_milli[0] as f32 / 1000.0;
                break;
            }
        }
        assert!(
            landed_on_floor,
            "directed crow must descend past digit perches and land on the stage floor beside the duck"
        );
        let duck_x = clock.state.duck_scene_motion().unwrap().0[0];
        assert!(
            ((final_crow_x - duck_x).abs() - 9.0).abs() <= 3.0,
            "crow should land ~9m beside duck (crow_x={final_crow_x:.1}, duck_x={duck_x:.1})"
        );
        // N6: Effective goal matches physical floor standoff and renewing immediately reports arrived.
        let snap_beside = clock.scene_state().unwrap();
        let c0_goal = snap_beside
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .unwrap()
            .current_goal
            .as_ref()
            .unwrap()
            .pos
            .unwrap();
        assert!((c0_goal[1] - floor_y).abs() < 1.0);
        assert!(((c0_goal[0] - duck_x).abs() - 9.0).abs() < 1.0);
        let renewed = clock
            .direct_scene(&SceneDirectRequest::new("clock.crow:0", beside_duck))
            .unwrap();
        assert_eq!(renewed.lease.status, "arrived");

        // 4. Direct both ceiling lamps to spotlight the duck and crow:0, and emote on duck.
        let mut left_lamp = DirectorGoal::new(
            DirectorDirective::Follow,
            DirectorTarget::Actor {
                id: "clock.duck".into(),
            },
            15_000,
        );
        left_lamp.narrow = Some(0.95);
        left_lamp.brightness = Some(1.1);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.lamp:left", left_lamp))
            .unwrap();

        let mut duck_emote =
            DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 15_000);
        duck_emote.emote = Some(DirectorEmote::Hop);
        duck_emote.face = Some(DirectorTarget::Actor {
            id: "clock.crow:0".into(),
        });
        clock
            .direct_scene(&SceneDirectRequest::new("clock.duck", duck_emote))
            .unwrap();

        for _ in 0..45 {
            clock.step(&[], dt);
        }
        let (_, _, narrow, brightness, directed) = clock.state.scene_lamp_state(0);
        assert!(directed && narrow > 0.7 && brightness > 0.8);

        // 5. Release and re-claim the duck while already `Exiting`, then issue bare `exit`
        // (`DirectorExitSide::Auto`): the physical doorway must reopen with the visual flap
        // and let the duck walk cleanly out the open right door.
        clock
            .clear_scene_leases(&SceneClearRequest::new(Some("clock.duck".into())))
            .unwrap();
        for _ in 0..10 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Exit {
                        side: DirectorExitSide::Auto,
                    },
                    25_000,
                ),
            ))
            .unwrap();
        for _ in 0..700 {
            clock.step(&[], dt);
            if clock
                .state
                .duck_state()
                .is_some_and(|d| d.outcome == Some(engine_common::ClockDuckOutcome::Exited))
            {
                break;
            }
        }
        assert_eq!(
            clock.state.duck_state().and_then(|d| d.outcome),
            Some(engine_common::ClockDuckOutcome::Exited),
            "auto-exit on a left-entry flat-stage duck must walk cleanly out the open right door"
        );
        assert_eq!(clock.leases.status("clock.duck").unwrap().status, "arrived");

        // Clearing releases lamps back to autonomous brain.
        clock
            .clear_scene_leases(&SceneClearRequest::new(None))
            .unwrap();
        assert!(!clock.state.scene_lamp_state(0).4);
    }

    #[test]
    fn clock_stage_director_long_holds_preserve_monotonic_age_and_exit_cleanly() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorExitSide,
            DirectorGoal, DirectorTarget, SceneDirectRequest,
        };
        let dt = Duration::from_nanos(16_666_667);
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;

        let reading = Arc::new(std::sync::Mutex::new(Some(
            ClockReading::new(12, 34, 0).unwrap(),
        )));
        let mut clock = live(
            202,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::clone(&reading)),
        );
        clock.step(&[], dt);

        // Co-stage flat-stage Duck + 1 scripted Crow.
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Duck,
            expected_scenario_revision: 1,
            expected_event_id: 0,
            crow_count: None,
            flat_stage: Some(true),
            entry_side: Some(DirectorExitSide::Left),
        });
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: 1,
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        });
        for _ in 0..90 {
            clock.step(&[], dt);
            if clock.state.duck_scene_motion().is_some() && !clock.state.crow_states().is_empty() {
                break;
            }
        }

        // Hold Duck and scripted Crow well past both DUCK_TICKS (4080) and CROW_TICKS (~1320).
        let floor_y = clock.state.scene_floor_y();
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point {
                        pos: [-20.0, floor_y + 1.5],
                    },
                    120_000,
                ),
            ))
            .unwrap();
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 0 },
                    120_000,
                ),
            ))
            .unwrap();

        let mut prev_duck_tick = 0u64;
        let mut prev_crow_age = 0u64;
        for _ in 0..4_200 {
            clock.step(&[], dt);
            let duck_tick = clock
                .state
                .duck_visit_tick()
                .expect("duck held past DUCK_TICKS");
            assert!(
                duck_tick >= prev_duck_tick,
                "duck visit tick must stay monotonic ({duck_tick} < {prev_duck_tick})"
            );
            prev_duck_tick = duck_tick;
            let crow_age = clock.state.crow_states()[0].age_ticks;
            assert!(
                crow_age >= prev_crow_age,
                "crow age must stay monotonic ({crow_age} < {prev_crow_age})"
            );
            prev_crow_age = crow_age;
        }
        assert!(prev_duck_tick >= 4_200);
        assert!(prev_crow_age >= 4_200);

        // Command member-specific Crow exit: must NOT vanish on the next tick on its perch!
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Exit {
                        side: DirectorExitSide::Right,
                    },
                    30_000,
                ),
            ))
            .unwrap();
        clock.step(&[], dt);
        assert!(
            clock.state.has_crow_visit(),
            "long-held crow must fly off physically rather than disappearing on the first exit tick"
        );
        let mut crow_departed = false;
        for _ in 0..700 {
            clock.step(&[], dt);
            if !clock.state.has_crow_visit() {
                crow_departed = true;
                break;
            }
        }
        assert!(crow_departed, "long-held crow should finish physical exit");
        assert_eq!(
            clock.leases.status("clock.crow:0").unwrap().status,
            "arrived"
        );

        // Command Duck exit(auto): tick must never rewind, and duck must physically exit.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Exit {
                        side: DirectorExitSide::Auto,
                    },
                    30_000,
                ),
            ))
            .unwrap();
        let mut duck_exited = false;
        for _ in 0..700 {
            clock.step(&[], dt);
            if let Some(t) = clock.state.duck_visit_tick() {
                assert!(
                    t >= prev_duck_tick,
                    "duck tick must never rewind during exit ({t} < {prev_duck_tick})"
                );
                prev_duck_tick = t;
            }
            if clock
                .state
                .duck_state()
                .is_some_and(|d| d.outcome == Some(engine_common::ClockDuckOutcome::Exited))
            {
                duck_exited = true;
                break;
            }
        }
        assert!(
            duck_exited,
            "long-held duck must physically walk out the exit"
        );
        assert_eq!(clock.leases.status("clock.duck").unwrap().status, "arrived");

        // Neural crow visit also honors long perch hold past CROW_TICKS (2100 ticks).
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        });
        clock.step(&[], dt);
        assert!(clock.state.claim_crow_visit_for_brain());
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 1 },
                    60_000,
                ),
            ))
            .unwrap();
        for _ in 0..2_100 {
            clock.step(&[], dt);
        }
        assert!(
            clock.state.has_crow_visit(),
            "neural crow under active 60s perch lease must stay alive past CROW_TICKS"
        );
    }

    #[test]
    fn clock_director_human_takeover_latches_and_blocks_fresh_visit_hijack() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorExitSide,
            DirectorGoal, DirectorTarget, SceneClearRequest, SceneDirectRequest,
        };
        let dt = Duration::from_nanos(16_666_667);
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;

        let reading = Arc::new(std::sync::Mutex::new(Some(
            ClockReading::new(12, 34, 0).unwrap(),
        )));
        let mut clock = live(
            303,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(reading),
        );
        clock.step(&[], dt);

        // 1. Duck lease -> human takeover latches human_overridden && !is_executing().
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Duck,
            expected_scenario_revision: 1,
            expected_event_id: 0,
            crow_count: None,
            flat_stage: Some(true),
            entry_side: Some(DirectorExitSide::Left),
        });
        for _ in 0..60 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 30_000),
            ))
            .unwrap();
        clock.step(&[ClockAction::toggle_player_duck(1)], dt);
        assert!(clock.state.player_duck_session().is_some());
        let duck_lease = clock.leases.get("clock.duck").unwrap();
        assert!(duck_lease.human_overridden);
        assert!(!duck_lease.is_executing());
        let tick_before_clear = clock.state.duck_visit_tick().unwrap();
        clock
            .clear_scene_leases(&SceneClearRequest::new(Some("clock.duck".into())))
            .unwrap();
        assert_eq!(clock.state.duck_visit_tick().unwrap(), tick_before_clear);

        // 2. Crow flock lease -> human takeover -> dismiss player crow -> fresh 2-crow visit
        // must NOT be hijacked by the previously overridden flock lease.
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        });
        clock.step(&[], dt);
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 0 },
                    30_000,
                ),
            ))
            .unwrap();
        clock.step(&[ClockAction::toggle_player_crow(1)], dt);
        assert!(clock.state.player_crow_session().is_some());
        assert!(clock.leases.get("clock.crow").unwrap().human_overridden);
        assert!(!clock.leases.get("clock.crow").unwrap().is_executing());

        // Dismiss player crow and admit a fresh 2-crow visit.
        clock.step(&[ClockAction::toggle_player_crow(1)], dt);
        assert!(clock.state.player_crow_session().is_none());
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(2),
            flat_stage: None,
            entry_side: None,
        });
        for _ in 0..30 {
            clock.step(&[], dt);
        }
        assert!(clock.leases.get("clock.crow").unwrap().human_overridden);
        assert!(!clock.scripted_crow_lease_claimed[0]);
        assert!(!clock.scripted_crow_lease_claimed[1]);
    }

    #[test]
    fn clock_stage_director_edge_cases_sync_flock_emote_facing_blank_slot_and_lamps() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorEmote,
            DirectorExitSide, DirectorGoal, DirectorTarget, SceneDirectRequest,
        };
        let dt = Duration::from_nanos(16_666_667);
        let viewport = Viewport::new(800.0, 480.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.time_format = engine_common::ClockTimeFormat::TwelveHour;
        settings.clock.duck_brains = engine_common::ClockDuckBrainMode::Scripted;
        settings.clock.crow_brains = engine_common::ClockCrowBrainMode::Scripted;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;

        // 5:15 in 12-hour mode leaves slot 0 blank (N6).
        let reading = Arc::new(std::sync::Mutex::new(Some(
            ClockReading::new(5, 15, 0).unwrap(),
        )));
        let mut clock = live(
            404,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(reading),
        );
        clock.step(&[], dt);

        // N6: digit_perches preserves slot indices (`[None, Some, Some, Some]`).
        let snap = clock.scene_state().unwrap();
        let perches = snap.clock.as_ref().unwrap().digit_perches.as_ref().unwrap();
        assert_eq!(perches.len(), 4);
        assert!(perches[0].is_none(), "blank slot 0 must stay None");
        assert!(perches[1].is_some() && perches[2].is_some() && perches[3].is_some());

        // N9: Lamp reports physical head as actor.pos and beam target as current_goal.pos.
        let (left_head, _, _, _, _) = clock.state.scene_lamp_state(0);
        let left_actor = snap
            .actors
            .iter()
            .find(|a| a.id == "clock.lamp:left")
            .unwrap();
        assert!((left_actor.pos[0] - left_head.x).abs() < 1e-3);
        assert!((left_actor.pos[1] - left_head.y).abs() < 1e-3);
        assert!(
            left_actor
                .current_goal
                .as_ref()
                .and_then(|g| g.pos)
                .is_some()
        );

        // N9: Replacing a point spotlight with a follow on an absent duck clears the old setpoint.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.lamp:left",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point { pos: [61.0, 0.0] },
                    15_000,
                ),
            ))
            .unwrap();
        assert!(clock.state.scene_lamp_state(0).4);
        let lost = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.lamp:left",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Actor {
                        id: "clock.duck".into(),
                    },
                    15_000,
                ),
            ))
            .unwrap();
        assert_eq!(lost.lease.status, "target_lost");
        assert!(
            !clock.state.scene_lamp_state(0).4,
            "target_lost on lamp must clear any superseded director setpoint"
        );

        // N5: Right-entry flat-stage duck reports world-space facing `left` on entry.
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Duck,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: Some(true),
            entry_side: Some(DirectorExitSide::Right),
        });
        for _ in 0..75 {
            clock.step(&[], dt);
            if clock.state.duck_scene_motion().is_some() {
                break;
            }
        }
        assert_eq!(clock.state.duck_facing_right(), Some(false));
        let duck_snap = clock.scene_state().unwrap();
        assert_eq!(
            duck_snap
                .actors
                .iter()
                .find(|a| a.id == "clock.duck")
                .and_then(|a| a.facing.as_deref()),
            Some("left")
        );

        // N4: Reject unsupported actor+emote combinations explicitly.
        let mut bad_duck =
            DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 5_000);
        bad_duck.emote = Some(DirectorEmote::Flap);
        assert!(
            clock
                .direct_scene(&SceneDirectRequest::new("clock.duck", bad_duck))
                .is_err()
        );
        let mut bad_crow =
            DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 5_000);
        bad_crow.emote = Some(DirectorEmote::Dive);
        assert!(
            clock
                .direct_scene(&SceneDirectRequest::new("clock.crow", bad_crow))
                .is_err()
        );

        // N6 + N3 + N5: Co-stage 2 crows, verify blank digit(0) returns target_lost,
        // perch both on lit slots 1 and 2, verify facing is published, then supersede
        // with flock-wide Hop and confirm BOTH birds stay perched and BOTH hop!
        clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(2),
            flat_stage: None,
            entry_side: None,
        });
        clock.step(&[], dt);
        let blank_res = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 0 },
                    10_000,
                ),
            ))
            .unwrap();
        assert_eq!(blank_res.lease.status, "target_lost");

        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 1 },
                    20_000,
                ),
            ))
            .unwrap();
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:1",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 2 },
                    20_000,
                ),
            ))
            .unwrap();
        let mut both_perched = false;
        for _ in 0..480 {
            clock.step(&[], dt);
            let states = clock.state.crow_states();
            if states.len() == 2
                && states
                    .iter()
                    .all(|c| c.phase == engine_common::ClockCrowPhase::Perched)
            {
                both_perched = true;
                break;
            }
        }
        assert!(both_perched, "both crows should perch on lit slots 1 and 2");
        let crow_snap = clock.scene_state().unwrap();
        for id in ["clock.crow:0", "clock.crow:1"] {
            assert!(
                crow_snap
                    .actors
                    .iter()
                    .find(|a| a.id == id)
                    .and_then(|a| a.facing.as_deref())
                    .is_some(),
                "{id} must publish facing"
            );
        }

        let hops_before: [u32; 2] = [
            clock.state.crow_states()[0].hops,
            clock.state.crow_states()[1].hops,
        ];
        let mut flock_hop =
            DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 10_000);
        flock_hop.emote = Some(DirectorEmote::Hop);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.crow", flock_hop))
            .unwrap();
        // N3: Superseding per-member leases must NOT knock perched birds into Flying!
        assert!(
            clock
                .state
                .crow_states()
                .iter()
                .all(|c| c.phase == engine_common::ClockCrowPhase::Perched),
            "atomic flock supersede must keep perched birds grounded before hopping"
        );
        for _ in 0..60 {
            clock.step(&[], dt);
        }
        let hops_after: [u32; 2] = [
            clock.state.crow_states()[0].hops,
            clock.state.crow_states()[1].hops,
        ];
        assert_eq!(hops_after[0], hops_before[0] + 1);
        assert_eq!(hops_after[1], hops_before[1] + 1);

        // N1: Ordinary trigger through trigger_clock_event_staged synchronizes surfaces immediately.
        let mut fresh = live(
            505,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 34, 0).unwrap(),
            )))),
        );
        fresh.step(&[], dt);
        fresh.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Falling,
            expected_scenario_revision: 1,
            expected_event_id: fresh.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        });
        assert!(
            fresh
                .state
                .digit_surfaces()
                .iter()
                .any(|s| s.source == engine_common::ClockSurfaceSource::Rigid),
            "trigger_clock_event_staged must synchronize Falling surfaces immediately"
        );
    }

    #[test]
    fn clock_spider_scene_state_targeting_and_lease_validation() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorEmote,
            DirectorGoal, DirectorTarget, SceneActorController, SceneActorKind, SceneClearRequest,
            SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 480.0,
        };
        let mut clock = live(
            606,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 34, 0).unwrap(),
            )))),
        );
        let dt = Duration::from_nanos(16_666_667);
        clock.step(&[], dt);

        // Trigger Spider + Crow together via staged trigger.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Spider,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        }));
        for _ in 0..10 {
            clock.step(&[], dt);
        }

        // `clock.spider` is emitted in SceneState with Spider kind and scripted controller.
        let snap = clock.scene_state().expect("clock scene state");
        let spider_actor = snap
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("clock.spider in SceneState::actors");
        assert_eq!(spider_actor.kind, SceneActorKind::Spider);
        assert_eq!(spider_actor.controller, SceneActorController::Scripted);
        assert_eq!(spider_actor.brain.as_deref(), Some("spider-visit"));

        // Unsupported directive / emote fail with InvalidRequest.
        assert!(
            clock
                .direct_scene(&SceneDirectRequest::new(
                    "clock.spider",
                    DirectorGoal::new(
                        DirectorDirective::Peck,
                        DirectorTarget::Digit { slot: 1 },
                        5_000
                    ),
                ))
                .is_err()
        );
        let mut bad_emote =
            DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 5_000);
        bad_emote.emote = Some(DirectorEmote::Flap);
        assert!(
            clock
                .direct_scene(&SceneDirectRequest::new("clock.spider", bad_emote))
                .is_err()
        );

        // Supported Hold lease + spotlight tracking `actor(clock.spider)` + clear.
        let hold_res = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 10_000),
            ))
            .expect("clock.spider hold succeeds");
        assert!(matches!(
            hold_res.lease.status.as_str(),
            "active" | "arrived"
        ));

        let lamp_res = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.lamp:left",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Actor {
                        id: "clock.spider".into(),
                    },
                    10_000,
                ),
            ))
            .expect("lamp follow actor(clock.spider) succeeds");
        assert_eq!(lamp_res.lease.status, "active");

        let cleared = clock
            .clear_scene_leases(&SceneClearRequest::new(Some("clock.spider".into())))
            .expect("clear clock.spider lease");
        assert_eq!(cleared.cleared, vec!["clock.spider".to_owned()]);
    }

    #[test]
    fn clock_spider_lease_lifecycle_arrival_tolerances_and_hatch_exit() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorEmote,
            DirectorGoal, DirectorTarget, SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        };
        let mut clock = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 34, 0).unwrap(),
            )))),
        );
        let dt = Duration::from_nanos(16_666_667);
        clock.step(&[], dt);

        let trigger_spider = |c: &mut ClockClientScenario| {
            assert!(c.trigger_clock_event_staged(&ClockTriggerRequest {
                schema_version: CLOCK_STATE_SCHEMA_VERSION,
                event: engine_common::ClockEventKind::Spider,
                expected_scenario_revision: 1,
                expected_event_id: c.state.event_id(),
                crow_count: None,
                flat_stage: None,
                entry_side: None,
            }));
        };

        // B5 + N4: Bind Exit to visit 1, verify hatch goal pos, cancel visit 1
        // via resize, immediately invite visit 2 before another moving tick,
        // and verify visit 2 stays autonomous while visit 1 finalizes `blocked`.
        trigger_spider(&mut clock);
        for _ in 0..120 {
            clock.step(&[], dt);
        }
        let exit_v1 = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(DirectorDirective::Exit, DirectorTarget::SelfPos, 60_000),
            ))
            .expect("exit visit 1");
        let snap_exit = clock.scene_state().expect("scene state during exit");
        let spider_exit = snap_exit
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("spider actor during exit");
        let hatch = clock.state.scene_spider_hatch_point();
        assert_eq!(
            spider_exit.current_goal.as_ref().and_then(|g| g.pos),
            Some([hatch.x, hatch.y]),
            "N4: Exit goal pos should point to the spider ceiling hatch"
        );

        // Cancel visit 1 via viewport resize and immediately re-admit visit 2
        // without an intervening moving tick.
        clock.set_viewport(Viewport {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 480.0,
        });
        assert!(clock.state.spider_state().is_none());
        trigger_spider(&mut clock);
        assert!(clock.state.spider_state().is_some());
        for _ in 0..60 {
            clock.step(&[], dt);
        }
        let snap_v2 = clock.scene_state().expect("scene state on visit 2");
        let spider_v2 = snap_v2
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("B5: replacement visit 2 must remain present");
        assert_ne!(
            spider_v2.posture, "leaving",
            "B5: stale cancelled Exit must not drive visit 2 into Leaving"
        );
        assert!(
            spider_v2.lease.is_none(),
            "B5/B6: replacement visit 2 must not inherit visit 1's lease: {:?}",
            spider_v2.lease
        );
        assert!(
            snap_v2
                .completed_leases
                .iter()
                .any(|c| c.lease_id == exit_v1.lease.lease_id && c.status == "blocked"),
            "B5: cancelled visit 1 Exit lease should record blocked in completed_leases: {:?}",
            snap_v2.completed_leases
        );

        // B6: Complete an Exit on visit 2 (`arrived`), immediately trigger
        // visit 3, and confirm visit 3 publishes `lease: None` while
        // `completed_leases` preserves visit 2's `arrived`.
        let exit_v2 = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(DirectorDirective::Exit, DirectorTarget::SelfPos, 60_000),
            ))
            .expect("exit visit 2");
        for _ in 0..3600 {
            clock.step(&[], dt);
            if clock.state.spider_state().is_none() {
                break;
            }
        }
        assert!(clock.state.spider_state().is_none());
        trigger_spider(&mut clock);
        let snap_v3 = clock.scene_state().expect("scene state on visit 3");
        let spider_v3 = snap_v3
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("visit 3 present");
        assert!(
            spider_v3.lease.is_none(),
            "B6: completed Exit from visit 2 must not appear as live lease on visit 3: {:?}",
            spider_v3.lease
        );
        assert!(
            snap_v3
                .completed_leases
                .iter()
                .any(|c| c.lease_id == exit_v2.lease.lease_id && c.status == "arrived"),
            "B6: completed Exit should remain in completed_leases"
        );

        // N3 (perch support) + N2 (tight arrival_radius) + N3 (hop no tick-0 arrival):
        // 1. `perch floor(15)` must never report arrived without physical support.
        for _ in 0..120 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Floor { x: 15.0 },
                    60_000,
                ),
            ))
            .expect("perch floor(15)");
        let mut perched_15 = false;
        for _ in 0..3600 {
            clock.step(&[], dt);
            let status = clock.leases.status("clock.spider").map(|s| s.status);
            let spider = clock.state.spider_state().expect("spider present");
            if status.as_deref() == Some("arrived") {
                assert!(
                    spider.support.is_some(),
                    "N3: perch must not report arrived while unsupported: {spider:?}"
                );
                perched_15 = true;
                break;
            }
        }
        assert!(perched_15, "N3: perch floor(15) should arrive supported");

        // 2. N2: `go_to floor(0)` with tight `arrival_radius: 1.5` arrives within 1.5 m.
        let mut tight_floor = DirectorGoal::new(
            DirectorDirective::GoTo,
            DirectorTarget::Floor { x: 0.0 },
            60_000,
        );
        tight_floor.arrival_radius = Some(1.5);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.spider", tight_floor))
            .expect("go_to floor(0) tight radius");
        let mut reached_tight = false;
        for _ in 0..1800 {
            clock.step(&[], dt);
            if clock
                .leases
                .status("clock.spider")
                .is_some_and(|s| s.status == "arrived")
            {
                let spider = clock.state.spider_state().expect("spider present");
                let px = spider.position_milli[0] as f32 / 1000.0;
                assert!(
                    px.abs() <= 1.5,
                    "N2: spider stopped too far from floor(0): x={px:.3}"
                );
                reached_tight = true;
                break;
            }
        }
        assert!(
            reached_tight,
            "N2: go_to floor(0) with arrival_radius=1.5 should arrive cleanly"
        );

        // 3. N3: `emote hop` while gripping floor must NOT report tick-0 arrived.
        let mut hop = DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 30_000);
        hop.emote = Some(DirectorEmote::Hop);
        let hop_res = clock
            .direct_scene(&SceneDirectRequest::new("clock.spider", hop))
            .expect("hop from floor");
        assert_eq!(
            hop_res.lease.status, "active",
            "N3: hop from floor must not report tick-0 arrived"
        );

        // 4. N3: Empty 12-hour `digit(0)` at 05:15:00 returns `target_lost` for `perch`.
        let mut settings_12h = Settings::default();
        settings_12h.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings_12h.clock.time_format = engine_common::ClockTimeFormat::TwelveHour;
        let mut clock_12h = live(
            42,
            &settings_12h,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(5, 15, 0).unwrap(),
            )))),
        );
        clock_12h.step(&[], dt);
        trigger_spider(&mut clock_12h);
        for _ in 0..30 {
            clock_12h.step(&[], dt);
        }
        let empty_perch = clock_12h
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 0 },
                    10_000,
                ),
            ))
            .expect("perch digit(0) request");
        assert_eq!(
            empty_perch.lease.status, "target_lost",
            "N3: perch digit(0) on empty 12-hour leading digit must return target_lost"
        );
    }

    #[test]
    fn clock_spider_hold_descends_into_view_floor_dive_climbs_and_follow_hovers() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorEmote,
            DirectorGoal, DirectorTarget, SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        };
        let mut clock = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 34, 0).unwrap(),
            )))),
        );
        let dt = Duration::from_nanos(16_666_667);
        clock.step(&[], dt);

        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Spider,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));

        // 1. Issuing Hold right after trigger must NOT pin Spider out of frame
        // above the ceiling hatch; it stays `active` while descending into view,
        // then arrives visibly below canopy_y - 3.5*r.
        let hold_res = clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 20_000),
            ))
            .expect("hold freshly triggered spider");
        assert_eq!(
            hold_res.lease.status, "active",
            "hold above ceiling hatch must wait until spider descends into view"
        );
        let hatch_y = clock.state.scene_spider_hatch_point().y;
        let spider_r = clock.state.spider_body_radius();
        let mut held_in_view = false;
        for _ in 0..600 {
            clock.step(&[], dt);
            if clock
                .leases
                .status("clock.spider")
                .is_some_and(|s| s.status == "arrived")
            {
                let spider = clock.state.spider_state().expect("spider present");
                let py = spider.position_milli[1] as f32 / 1000.0;
                assert!(
                    py <= hatch_y - 3.5 * spider_r,
                    "hold arrived must be visibly inside the room (py={py:.2}, hatch={hatch_y:.2})"
                );
                held_in_view = true;
                break;
            }
        }
        assert!(held_in_view, "hold should descend into view and arrive");

        // 2. `go_to floor(0)` must only report `arrived` once supported and settled.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Floor { x: 0.0 },
                    30_000,
                ),
            ))
            .expect("go_to floor(0)");
        let mut settled_floor = false;
        for _ in 0..1800 {
            clock.step(&[], dt);
            if clock
                .leases
                .status("clock.spider")
                .is_some_and(|s| s.status == "arrived")
            {
                let spider = clock.state.spider_state().expect("spider present");
                let speed = engine_core::Vec2::new(
                    spider.velocity_milli[0] as f32 / 1000.0,
                    spider.velocity_milli[1] as f32 / 1000.0,
                )
                .length();
                assert!(
                    spider.support.is_some() && speed <= 2.5 * spider_r,
                    "floor go_to must arrive supported and settled: {spider:?}"
                );
                settled_floor = true;
                break;
            }
        }
        assert!(settled_floor, "spider should settle on floor(0)");

        // 3. `emote dive` from the floor climbs onto a digit first and only
        // arrives once genuinely swinging off the floor (`y > floor_y + 2*r`).
        let mut dive = DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 30_000);
        dive.emote = Some(DirectorEmote::Dive);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.spider", dive))
            .expect("dive from floor");
        let floor_y = clock.state.scene_floor_y();
        let mut real_dive = false;
        for _ in 0..1800 {
            clock.step(&[], dt);
            if clock
                .leases
                .status("clock.spider")
                .is_some_and(|s| s.status == "arrived")
            {
                let spider = clock.state.spider_state().expect("spider present");
                let py = spider.position_milli[1] as f32 / 1000.0;
                let line_len = spider.line_length_milli.unwrap_or(0) as f32 / 1000.0;
                assert!(
                    spider.support.is_none()
                        && py > floor_y + 2.0 * spider_r
                        && line_len >= 2.0 * spider_r,
                    "floor dive must climb first and arrive genuinely swinging off ground: {spider:?}"
                );
                real_dive = true;
                break;
            }
        }
        assert!(real_dive, "dive from floor should climb and swing cleanly");

        // 4. `follow actor(clock.duck)` targets a clear overhead hover band
        // (>= floor_y + 5.5*r), and `duck follow actor(clock.spider)` flips to
        // `target_lost` on the exact tick Spider departs on `exit`.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Duck,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: Some(true),
            entry_side: None,
        }));
        for _ in 0..40 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Actor {
                        id: "clock.duck".into(),
                    },
                    30_000,
                ),
            ))
            .expect("spider follow duck");
        clock.step(&[], dt);
        let snap = clock.scene_state().expect("scene state");
        let spider_actor = snap
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("spider present");
        let hover_y = spider_actor
            .current_goal
            .as_ref()
            .and_then(|g| g.pos)
            .expect("spider follow goal pos")[1];
        assert!(
            hover_y >= floor_y + 5.4 * spider_r,
            "spider follow duck should hover cleanly above floor (hover_y={hover_y:.2}, floor_y={floor_y:.2})"
        );

        // B4: Stationary Duck at floor(20) — Spider following from spawn must
        // achieve sustained Swinging overhead rather than getting stuck crawling.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Floor { x: 20.0 },
                    60_000,
                ),
            ))
            .expect("duck to floor(20)");
        let mut swinging_ticks = 0u32;
        for _ in 0..1800 {
            clock.step(&[], dt);
            if let Some(s) = clock.state.spider_state()
                && s.phase == engine_common::ClockSpiderPhase::Swinging
                && s.support.is_none()
            {
                swinging_ticks += 1;
            }
        }
        assert!(
            swinging_ticks >= 300,
            "B4: spider follow over stationary Duck at floor(20) should sustain Swinging (got {swinging_ticks} ticks)"
        );

        // B5: Explicit low `go_to point(0, -27.416)` with tight `arrival_radius: 0.5`
        // on a freshly spawned spider descending on beam silk remains reachable
        // (not blocked by Follow's overhead clamp).
        let mut clock_pt = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 34, 0).unwrap(),
            )))),
        );
        clock_pt.step(&[], dt);
        assert!(clock_pt.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Spider,
            expected_scenario_revision: 1,
            expected_event_id: clock_pt.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        let mut low_pt = DirectorGoal::new(
            DirectorDirective::GoTo,
            DirectorTarget::Point {
                pos: [0.0, -27.416],
            },
            60_000,
        );
        low_pt.arrival_radius = Some(0.5);
        clock_pt
            .direct_scene(&SceneDirectRequest::new("clock.spider", low_pt))
            .expect("go_to low point");
        let mut reached_low_pt = false;
        for _ in 0..1800 {
            clock_pt.step(&[], dt);
            if clock_pt
                .leases
                .status("clock.spider")
                .is_some_and(|s| s.status == "arrived")
            {
                reached_low_pt = true;
                break;
            }
        }
        assert!(
            reached_low_pt,
            "B5: explicit low go_to point(0, -27.416) with arrival_radius=0.5 should arrive cleanly: {:?}",
            clock_pt.state.spider_state()
        );

        // N1: Both trimmed `actor(clock.spider)` and whitespace-padded tagged
        // `{"kind":"actor","id":" clock.spider "}` lamps flip to `target_lost`
        // on the exact Spider departure tick.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.lamp:left",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Actor {
                        id: "clock.spider".into(),
                    },
                    30_000,
                ),
            ))
            .expect("left lamp follow spider");
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.lamp:right",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Actor {
                        id: " clock.spider ".into(),
                    },
                    30_000,
                ),
            ))
            .expect("right lamp follow padded spider id");
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Actor {
                        id: "clock.spider".into(),
                    },
                    30_000,
                ),
            ))
            .expect("duck follow spider");
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(DirectorDirective::Exit, DirectorTarget::SelfPos, 30_000),
            ))
            .expect("spider exit");
        let mut departed = false;
        for _ in 0..3600 {
            clock.step(&[], dt);
            if clock.state.spider_state().is_none() {
                assert_eq!(
                    clock
                        .leases
                        .status("clock.duck")
                        .map(|s| s.status)
                        .as_deref(),
                    Some("target_lost"),
                    "duck follow actor(clock.spider) must flip to target_lost on exact departure tick"
                );
                assert_eq!(
                    clock
                        .leases
                        .status("clock.lamp:left")
                        .map(|s| s.status)
                        .as_deref(),
                    Some("target_lost"),
                    "N1: trimmed lamp follow must flip to target_lost on exact departure tick"
                );
                assert_eq!(
                    clock
                        .leases
                        .status("clock.lamp:right")
                        .map(|s| s.status)
                        .as_deref(),
                    Some("target_lost"),
                    "N1: whitespace-padded lamp follow must flip to target_lost on exact departure tick"
                );
                departed = true;
                break;
            }
        }
        assert!(departed, "spider should depart on Exit");

        // N2: With Spider absent (no transition), a Crow Exit targeting
        // `actor(clock.spider)` uses its fallback exit direction and stays
        // `active` instead of being overwritten to `target_lost`.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        }));
        for _ in 0..30 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Exit,
                    DirectorTarget::Actor {
                        id: "clock.spider".into(),
                    },
                    30_000,
                ),
            ))
            .expect("crow exit targeting absent spider");
        clock.step(&[], dt);
        assert_eq!(
            clock
                .leases
                .status("clock.crow:0")
                .map(|s| s.status)
                .as_deref(),
            Some("active"),
            "N2: Crow Exit while Spider is absent must keep fallback active status"
        );
    }

    #[test]
    fn launch_previews_keep_bedtime_disabled_while_clock_sleeps_during_bedtime() {
        let mut settings = Settings::default();
        settings.clock.bedtime = engine_common::ClockBedtimeSettings {
            mode: engine_common::ClockBedtimeMode::ScreenOff,
            start_minute: 20 * 60,
            end_minute: 7 * 60,
            quiet_nights: true,
        };
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 480.0,
        };
        let clock = live(
            7,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(22, 30, 0).unwrap(),
            )))),
        );
        assert_eq!(
            clock.clock_bedtime_state(),
            Some(crate::client_scenarios::ClockBedtimeDisplayState {
                mode: engine_common::ClockBedtimeMode::ScreenOff,
                active: true,
                player_active: false,
            })
        );

        let launch = create_launch(
            7,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .expect("clock-launch scenario");
        assert_eq!(
            launch.clock_bedtime_state(),
            Some(crate::client_scenarios::ClockBedtimeDisplayState {
                mode: engine_common::ClockBedtimeMode::Off,
                active: false,
                player_active: false,
            })
        );

        let crewed = create_crewed_launch(
            7,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .expect("clock-crewed-launch scenario");
        assert_eq!(
            crewed.clock_bedtime_state(),
            Some(crate::client_scenarios::ClockBedtimeDisplayState {
                mode: engine_common::ClockBedtimeMode::Off,
                active: false,
                player_active: false,
            })
        );
    }

    #[test]
    fn clock_stage_session_co_stages_all_four_actors_with_tanks_and_spider_directing() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorGoal,
            DirectorTarget, SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        };
        let mut clock = live(
            19,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 34, 56).unwrap(),
            )))),
        );
        let dt = Duration::from_nanos(16_666_667);
        clock.step(&[], dt);

        // Stage Tanks first so raised hills are active, then join Duck, Crow, and Spider!
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Tanks,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        // Wait for actual Fighting phase (not Raising/BeamDown/Settling).
        for _ in 0..420 {
            clock.step(&[], dt);
            if clock.state.event_phase() == Some(scenario_clock::EventPhase::Fighting) {
                break;
            }
        }
        assert_eq!(
            clock.state.event_phase(),
            Some(scenario_clock::EventPhase::Fighting),
            "Tanks must reach Fighting before visitors join"
        );
        for (event, crow_count) in [
            (engine_common::ClockEventKind::Duck, None),
            (engine_common::ClockEventKind::Crow, Some(1)),
            (engine_common::ClockEventKind::Spider, None),
        ] {
            assert!(
                clock.trigger_clock_event_staged(&ClockTriggerRequest {
                    schema_version: CLOCK_STATE_SCHEMA_VERSION,
                    event,
                    expected_scenario_revision: 1,
                    expected_event_id: clock.state.event_id(),
                    crow_count,
                    flat_stage: None,
                    entry_side: None,
                }),
                "co-staging {event:?} beside Tanks must succeed"
            );
        }

        // Direct Tank 0 to hold weapons while targeting Spider, Tank 1 to hold,
        // and Spider to follow Tank 0 overhead on silk.
        let mut tank0_goal = DirectorGoal::new(
            DirectorDirective::Engage,
            DirectorTarget::Actor {
                id: "clock.spider".into(),
            },
            90_000,
        );
        tank0_goal.weapons_free = Some(false);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", tank0_goal))
            .expect("direct tank 0 toward spider");
        let mut tank1_goal =
            DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 90_000);
        tank1_goal.weapons_free = Some(false);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:1", tank1_goal))
            .expect("direct tank 1 hold");
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 3 },
                    90_000,
                ),
            ))
            .expect("direct crow perch digit 3");
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 90_000),
            ))
            .expect("direct duck hold");
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Actor {
                        id: "clock.tank:0".into(),
                    },
                    90_000,
                ),
            ))
            .expect("direct spider follow tank 0");

        let mut min_dx_to_tank0 = f32::INFINITY;
        for _ in 0..2400 {
            clock.step(&[], dt);
            if let (Some(sp), Some((tank_pos, _, _))) =
                (clock.state.spider_state(), clock.state.tank_scene_pose(0))
            {
                let sx = sp.position_milli[0] as f32 / 1000.0;
                let dx = (sx - tank_pos.x).abs();
                min_dx_to_tank0 = min_dx_to_tank0.min(dx);
                if dx < 8.0 {
                    break;
                }
            }
        }
        assert!(
            min_dx_to_tank0 < 10.0,
            "Spider following Tank 0 during Fighting must cross over and approach Tank 0 (min_dx={min_dx_to_tank0:.2}m)"
        );
        let state = clock.scene_state().expect("clock scene state");
        for id in [
            "clock.duck",
            "clock.crow:0",
            "clock.spider",
            "clock.tank:0",
            "clock.tank:1",
        ] {
            assert!(
                state.actors.iter().any(|a| a.id == id),
                "expected {id} in co-staged 4-actor Clock scene: {:?}",
                state.actors.iter().map(|a| &a.id).collect::<Vec<_>>()
            );
        }
        assert_eq!(
            clock
                .leases
                .status("clock.tank:0")
                .map(|s| s.status)
                .as_deref(),
            Some("active"),
            "tank 0 engage actor(clock.spider) lease must stay active"
        );

        // Verify Spider Perch floor(0) resolves raised Tanks hills, does NOT
        // self-occlude to target_lost, and arrives upright on ClockSpiderHold::Floor.
        let flat_floor_y = clock.state.scene_floor_y();
        let hill_y = clock
            .state
            .scene_spider_ground_y_at(0.0)
            .expect("Tanks hill ground at x=0");
        assert!(hill_y > flat_floor_y + 1.0);
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Floor { x: 0.0 },
                    60_000,
                ),
            ))
            .expect("direct spider perch on Tanks hill floor(0)");
        let lease = clock.leases.get("clock.spider").expect("spider lease");
        let (goal_pos, slot) = clock
            .resolve_effective_spider_target(lease, None)
            .expect("resolved spider hill floor target");
        assert_eq!(slot, None);
        assert!(
            (goal_pos.y - (hill_y + clock.state.spider_body_radius())).abs() < 0.05,
            "Spider floor(0) target must resolve Tanks hill height + radius (got {}, expected {})",
            goal_pos.y,
            hill_y + clock.state.spider_body_radius()
        );
        let mut arrived_hill = false;
        let mut lost_target = false;
        for _ in 0..3000 {
            clock.step(&[], dt);
            if let Some(st) = clock.leases.status("clock.spider") {
                if st.status == "target_lost" {
                    lost_target = true;
                }
                if st.status == "arrived" {
                    let sp = clock.state.spider_state().expect("spider present");
                    assert_eq!(
                        sp.support,
                        Some(engine_common::ClockSpiderHold::Floor),
                        "floor(0) arrival must hold Floor, not a digit: {sp:?}"
                    );
                    assert!(
                        sp.up_milli[1] > 250,
                        "floor(0) arrival must be upright on hill: {sp:?}"
                    );
                    assert!(
                        sp.position_milli[1] as f32 / 1000.0 > flat_floor_y + 1.0,
                        "floor(0) arrival must stand on the raised Tanks hill above flat floor {flat_floor_y}: {sp:?}"
                    );
                    arrived_hill = true;
                    break;
                }
            }
        }
        assert!(
            !lost_target,
            "Spider must not self-occlude its own Perch floor(0) query"
        );
        assert!(
            arrived_hill,
            "Spider perch floor(0) on raised Tanks hills must arrive cleanly: {:?}",
            clock.state.spider_state()
        );

        // Regression for off-center higher hill GoTo + upright Floor arrival:
        // seed 2 at 4:3, GoTo floor(-12) where destination hill is higher than x=0.
        let viewport_43 = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 480.0,
        };
        let mut hill_clock = live(
            2,
            &settings,
            viewport_43,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(23, 59, 58).unwrap(),
            )))),
        );
        hill_clock.step(&[], dt);
        assert!(hill_clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Tanks,
            expected_scenario_revision: 1,
            expected_event_id: hill_clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        for _ in 0..420 {
            hill_clock.step(&[], dt);
            if hill_clock.state.event_phase() == Some(scenario_clock::EventPhase::Fighting) {
                break;
            }
        }
        assert!(hill_clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Spider,
            expected_scenario_revision: 1,
            expected_event_id: hill_clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        for slot_i in 0..2 {
            let mut hold_t =
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 90_000);
            hold_t.weapons_free = Some(false);
            hill_clock
                .direct_scene(&SceneDirectRequest::new(
                    format!("clock.tank:{slot_i}"),
                    hold_t,
                ))
                .expect("hold tank");
        }
        hill_clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Floor { x: -12.0 },
                    90_000,
                ),
            ))
            .expect("go_to off-center hill floor(-12)");
        let mut arrived_offcenter = false;
        for _ in 0..1800 {
            hill_clock.step(&[], dt);
            if hill_clock
                .leases
                .status("clock.spider")
                .is_some_and(|s| s.status == "arrived")
            {
                let sp = hill_clock.state.spider_state().expect("spider present");
                assert_eq!(sp.support, Some(engine_common::ClockSpiderHold::Floor));
                assert!(sp.up_milli[1] > 250);
                arrived_offcenter = true;
                break;
            }
        }
        assert!(
            arrived_offcenter,
            "GoTo off-center higher hill floor(-12) must reach ground and crawl there: {:?}",
            hill_clock.state.spider_state()
        );

        // Regression for solo Follow floor(-24): Follow must stay an overhead
        // hover target (NOT require ground support) and traverse laterally.
        let mut solo_clock = live(
            5,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(23, 59, 58).unwrap(),
            )))),
        );
        solo_clock.step(&[], dt);
        assert!(solo_clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Spider,
            expected_scenario_revision: 1,
            expected_event_id: solo_clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        solo_clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::Follow,
                    DirectorTarget::Floor { x: -24.0 },
                    60_000,
                ),
            ))
            .expect("solo follow floor(-24)");
        let mut min_x = 0.0f32;
        for _ in 0..1800 {
            solo_clock.step(&[], dt);
            if let Some(sp) = solo_clock.state.spider_state() {
                min_x = min_x.min(sp.position_milli[0] as f32 / 1000.0);
            }
        }
        assert!(
            min_x < -16.0,
            "solo Follow floor(-24) must traverse laterally toward x=-24 (min_x={min_x:.2}m)"
        );
    }

    #[test]
    fn clock_tank_ballistic_engage_digit_aim_only_face_and_actor_detail_telemetry() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorGoal,
            DirectorTarget, SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        };
        let mut clock = live(
            19,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 34, 56).unwrap(),
            )))),
        );
        let dt = Duration::from_nanos(16_666_667);
        clock.step(&[], dt);

        // Stage Tanks to Fighting, then join Duck, Crow, and Spider.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Tanks,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        for _ in 0..420 {
            clock.step(&[], dt);
            if clock.state.event_phase() == Some(scenario_clock::EventPhase::Fighting) {
                break;
            }
        }
        for (event, crow_count) in [
            (engine_common::ClockEventKind::Duck, None),
            (engine_common::ClockEventKind::Crow, Some(1)),
            (engine_common::ClockEventKind::Spider, None),
        ] {
            assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
                schema_version: CLOCK_STATE_SCHEMA_VERSION,
                event,
                expected_scenario_revision: 1,
                expected_event_id: clock.state.event_id(),
                crow_count,
                flat_stage: None,
                entry_side: None,
            }));
        }
        for _ in 0..60 {
            clock.step(&[], dt);
        }

        // 1. Verify compact `detail` & tank `facing` telemetry on `scene_state()`.
        let scene = clock.scene_state().expect("clock scene state");
        let tank0 = scene
            .actors
            .iter()
            .find(|a| a.id == "clock.tank:0")
            .expect("tank 0 actor");
        let tank1 = scene
            .actors
            .iter()
            .find(|a| a.id == "clock.tank:1")
            .expect("tank 1 actor");
        let spider = scene
            .actors
            .iter()
            .find(|a| a.id == "clock.spider")
            .expect("spider actor");
        let crow0 = scene
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .expect("crow 0 actor");
        assert_eq!(tank0.facing.as_deref(), Some("right"));
        assert_eq!(tank1.facing.as_deref(), Some("left"));
        assert!(
            tank0.detail.as_deref().is_some_and(|d| d.contains("elev=")
                && d.contains("power=")
                && d.contains("shots=")),
            "tank 0 detail should report aim/power/shots, got {:?}",
            tank0.detail
        );
        assert!(
            spider
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("support=") && d.contains("silk=")),
            "spider detail should report support/silk, got {:?}",
            spider.detail
        );
        assert!(
            crow0
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("pecks=")),
            "crow 0 detail should report pecks, got {:?}",
            crow0.detail
        );

        // Hold both tanks first so autonomous shots never pollute the face.
        for slot in 0..2 {
            let mut hold =
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 60_000);
            hold.weapons_free = Some(false);
            clock
                .direct_scene(&SceneDirectRequest::new(format!("clock.tank:{slot}"), hold))
                .expect("hold tank");
        }
        // N5: Direct crow toward digit(2) and verify airborne detail never claims
        // confirmed `ground` while flying toward an elevated digit.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 2 },
                    60_000,
                ),
            ))
            .expect("crow perch digit(2)");
        for _ in 0..10 {
            clock.step(&[], dt);
        }
        let airborne_scene = clock.scene_state().expect("airborne crow scene");
        let airborne_crow = airborne_scene
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .expect("crow 0");
        if airborne_crow.posture != "perched" && airborne_crow.posture != "pecking" {
            let detail = airborne_crow.detail.as_deref().unwrap_or("");
            assert!(
                detail.contains("to=digit(2)") && !detail.contains("ground"),
                "N5: airborne crow flying to digit(2) must report to=digit(2), not ground: {detail:?}"
            );
        }

        // 2. Aim-only Engage (`weapons_free: false`) on unobstructed `digit(0)`:
        // Tank 0 spawns to the left of all four digits, so `digit(0)` ('1') has
        // a clean line of fire with no intervening digits or colon. Verify it
        // converges to the exact ballistic solution without firing.
        let shots_before = clock
            .state
            .tank_scene_aim_state(0)
            .expect("tank 0 aim state")
            .control
            .shots;
        let damaged_before = clock
            .state
            .tanks_damaged_digit_counts()
            .expect("damaged digit counts");
        assert_eq!(
            damaged_before,
            [0, 0, 0, 0],
            "precondition: clock face undamaged before ballistic digit test"
        );
        let mut aim_only = DirectorGoal::new(
            DirectorDirective::Engage,
            DirectorTarget::Digit { slot: 0 },
            60_000,
        );
        aim_only.weapons_free = Some(false);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", aim_only))
            .expect("aim-only engage digit(0)");
        for _ in 0..240 {
            clock.step(&[], dt);
        }
        let aim_after = clock
            .state
            .tank_scene_aim_state(0)
            .expect("tank 0 after aim");
        assert_eq!(
            aim_after.control.shots, shots_before,
            "weapons_free=false must not fire"
        );
        let digit0_perches = clock.state.scene_digit_perches(0);
        let mut digit0_target = digit0_perches[digit0_perches.len() / 2];
        digit0_target.y -= 1.5;
        let (expected_elev, expected_speed, expected_reach) =
            crate::director::solve_tank_ballistic_aim(
                aim_after.muzzle,
                aim_after.control.facing,
                aim_after.carried_velocity,
                digit0_target,
                aim_after.control.min_power,
                aim_after.control.max_power,
            )
            .expect("digit(0) ballistic solution");
        assert_eq!(expected_reach, crate::director::BallisticReach::InRange);
        assert!(
            (aim_after.control.elevation - expected_elev).abs() < 0.03
                && (aim_after.control.speed - expected_speed).abs() < 0.8,
            "N7: aim-only Engage digit(0) must converge to ballistic solution (got elev={:.3} speed={:.2}, expected elev={expected_elev:.3} speed={expected_speed:.2})",
            aim_after.control.elevation,
            aim_after.control.speed
        );

        // 3. Flip `weapons_free: true` on `Engage digit(0)`: Tank 0 fires and
        // specifically knocks cells off digit slot 0 (not any other digit).
        let mut fire_digit = DirectorGoal::new(
            DirectorDirective::Engage,
            DirectorTarget::Digit { slot: 0 },
            60_000,
        );
        fire_digit.weapons_free = Some(true);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", fire_digit))
            .expect("fire engage digit(0)");
        let mut hit_digit_0 = false;
        for _ in 0..420 {
            clock.step(&[], dt);
            let fired = clock
                .state
                .tank_scene_aim_state(0)
                .is_some_and(|a| a.control.shots > shots_before);
            let counts = clock
                .state
                .tanks_damaged_digit_counts()
                .expect("damaged digit counts");
            if fired && counts[0] > damaged_before[0] {
                assert_eq!(
                    [counts[1], counts[2], counts[3]],
                    [damaged_before[1], damaged_before[2], damaged_before[3]],
                    "N7: shot aimed at digit(0) must not damage other slots first: {counts:?}"
                );
                hit_digit_0 = true;
                break;
            }
        }
        assert!(
            hit_digit_0,
            "N7: ballistic Engage digit(0) must specifically damage digit slot 0 (before={damaged_before:?}, after={:?}, aim={:?}, tanks={:?})",
            clock.state.tanks_damaged_digit_counts(),
            clock.state.tank_scene_aim_state(0),
            clock.state.tanks_state()
        );

        // 4. Verify GoTo, Follow, and Hold with distinct `face` targets produce
        // measurably different turret elevations without firing when held.
        let tank1_before = clock.state.tank_scene_aim_state(1).expect("tank 1 before");
        let mut goto_face_high = DirectorGoal::new(
            DirectorDirective::GoTo,
            DirectorTarget::Floor { x: 20.0 },
            60_000,
        );
        goto_face_high.weapons_free = Some(false);
        goto_face_high.face = Some(DirectorTarget::Digit { slot: 2 });
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:1", goto_face_high))
            .expect("tank 1 go_to floor(20) face digit(2)");
        for _ in 0..240 {
            clock.step(&[], dt);
        }
        let tank1_high = clock
            .state
            .tank_scene_aim_state(1)
            .expect("tank 1 high face");
        assert_eq!(
            tank1_high.control.shots, tank1_before.control.shots,
            "GoTo with weapons_free=false must not fire"
        );
        assert!(
            (tank1_high.pos.x - 20.0).abs() + 1.0 < (tank1_before.pos.x - 20.0).abs(),
            "Tank 1 must physically roll toward floor(20) (before_x={:.2}, after_x={:.2})",
            tank1_before.pos.x,
            tank1_high.pos.x
        );

        let mut follow_face_low = DirectorGoal::new(
            DirectorDirective::Follow,
            DirectorTarget::Actor {
                id: "clock.duck".into(),
            },
            60_000,
        );
        follow_face_low.weapons_free = Some(false);
        follow_face_low.face = Some(DirectorTarget::Floor { x: -30.0 });
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:1", follow_face_low))
            .expect("tank 1 follow duck face floor(-30)");
        for _ in 0..180 {
            clock.step(&[], dt);
        }
        let tank1_low = clock
            .state
            .tank_scene_aim_state(1)
            .expect("tank 1 low face");
        assert_eq!(tank1_low.control.shots, tank1_before.control.shots);
        assert!(
            tank1_high.control.elevation > tank1_low.control.elevation + 0.15,
            "N7: face digit(2) must aim noticeably higher than face floor(-30) (high={:.3}, low={:.3})",
            tank1_high.control.elevation,
            tank1_low.control.elevation
        );

        let mut hold_face_high =
            DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 60_000);
        hold_face_high.weapons_free = Some(false);
        hold_face_high.face = Some(DirectorTarget::Digit { slot: 2 });
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:1", hold_face_high))
            .expect("tank 1 hold face digit(2)");
        for _ in 0..180 {
            clock.step(&[], dt);
        }
        let tank1_hold_high = clock
            .state
            .tank_scene_aim_state(1)
            .expect("tank 1 hold high face");
        assert_eq!(tank1_hold_high.control.shots, tank1_before.control.shots);
        assert!(
            tank1_hold_high.control.elevation > tank1_low.control.elevation + 0.15,
            "N7: Hold with face digit(2) must elevate back above low floor aim (hold_high={:.3}, low={:.3})",
            tank1_hold_high.control.elevation,
            tank1_low.control.elevation
        );
    }

    #[test]
    fn clock_tank_close_engage_backs_up_unresolved_face_holds_fire_and_moving_shot_hits() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorExitSide,
            DirectorGoal, DirectorTarget, SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        };
        let mut clock = live(
            19,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(12, 35, 0).unwrap(),
            )))),
        );
        let dt = Duration::from_nanos(16_666_667);
        clock.step(&[], dt);

        // Stage flat-stage Duck first so Tanks fights on an unobstructed flat floor.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Duck,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: Some(true),
            entry_side: Some(DirectorExitSide::Left),
        }));
        for _ in 0..90 {
            clock.step(&[], dt);
        }
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Tanks,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        for _ in 0..360 {
            clock.step(&[], dt);
            if clock.state.event_phase() == Some(scenario_clock::EventPhase::Fighting) {
                break;
            }
        }
        for slot in 0..2 {
            let mut hold =
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 60_000);
            hold.weapons_free = Some(false);
            clock
                .direct_scene(&SceneDirectRequest::new(format!("clock.tank:{slot}"), hold))
                .expect("hold tank");
        }
        for _ in 0..90 {
            clock.step(&[], dt);
        }

        // N2 (missing target): Hold with explicit `face: actor(clock.spider)` and
        // `weapons_free: true` when no Spider exists must fire ZERO shots.
        let shots_n2 = clock.state.tank_scene_aim_state(0).unwrap().control.shots;
        let mut hold_missing_face =
            DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 60_000);
        hold_missing_face.weapons_free = Some(true);
        hold_missing_face.face = Some(DirectorTarget::Actor {
            id: "clock.spider".into(),
        });
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", hold_missing_face))
            .expect("hold with missing spider face");
        for _ in 0..240 {
            clock.step(&[], dt);
        }
        assert_eq!(
            clock.state.tank_scene_aim_state(0).unwrap().control.shots,
            shots_n2,
            "N2: unresolved explicit face must inhibit fire instead of targeting opposing tank"
        );

        // N2 (disappearing target): Once Spider joins, Hold+face+weapons_free may
        // fire at Spider; as soon as Spider leaves, Tank 0 must immediately stop
        // firing rather than switching fire to Tank 1.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Spider,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        for _ in 0..90 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(DirectorDirective::Exit, DirectorTarget::SelfPos, 60_000),
            ))
            .expect("spider exit");
        let mut spider_departed = false;
        for _ in 0..900 {
            clock.step(&[], dt);
            if clock.state.spider_state().is_none() {
                spider_departed = true;
                break;
            }
        }
        assert!(spider_departed, "spider should exit cleanly");
        let shots_after_depart = clock.state.tank_scene_aim_state(0).unwrap().control.shots;
        for _ in 0..240 {
            clock.step(&[], dt);
        }
        assert_eq!(
            clock.state.tank_scene_aim_state(0).unwrap().control.shots,
            shots_after_depart,
            "N2: once explicit face actor departs, Tank 0 must stop firing"
        );

        // B1: Close-range `Engage floor(-36)` from Tank 0 (~ -40 m) must back up
        // out of TooClose and fire instead of oscillating with zero shots.
        let t0_before_close = clock.state.tank_scene_aim_state(0).unwrap();
        let close_x = t0_before_close.pos.x + 4.0;
        let mut close_engage = DirectorGoal::new(
            DirectorDirective::Engage,
            DirectorTarget::Floor { x: close_x },
            60_000,
        );
        close_engage.weapons_free = Some(true);
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", close_engage))
            .expect("close engage");
        let mut min_x = t0_before_close.pos.x;
        let mut fired_close = false;
        for _ in 0..420 {
            clock.step(&[], dt);
            let a = clock.state.tank_scene_aim_state(0).unwrap();
            min_x = min_x.min(a.pos.x);
            if a.control.shots > t0_before_close.control.shots {
                fired_close = true;
                break;
            }
        }
        assert!(
            min_x < t0_before_close.pos.x - 1.5 && fired_close,
            "B1: close Engage must back up (start_x={:.2}, min_x={min_x:.2}) and fire (fired={fired_close})",
            t0_before_close.pos.x
        );

        // N3: Moving tank firing on flat unobstructed floor (`GoTo floor(0)` +
        // `face: actor(clock.tank:1)` + `weapons_free: true`) compensates for
        // carried hull velocity and lands a shell on Tank 1 while driving!
        // Keep Duck parked off to the far left so the firing lane is clear.
        let _ = clock.direct_scene(&SceneDirectRequest::new(
            "clock.duck",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Floor { x: -58.0 },
                60_000,
            ),
        ));
        let tank1_health_before = clock.state.tanks_state().unwrap().health_milli[1];
        let mut drive_and_shoot = DirectorGoal::new(
            DirectorDirective::GoTo,
            DirectorTarget::Floor { x: 0.0 },
            60_000,
        );
        drive_and_shoot.weapons_free = Some(true);
        drive_and_shoot.face = Some(DirectorTarget::Actor {
            id: "clock.tank:1".into(),
        });
        clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", drive_and_shoot))
            .expect("moving drive and shoot");
        let mut fired_while_moving = false;
        let mut hit_tank1 = false;
        let mut prev_shots = clock.state.tank_scene_aim_state(0).unwrap().control.shots;
        for _ in 0..600 {
            clock.step(&[], dt);
            let Some(aim) = clock.state.tank_scene_aim_state(0) else {
                break;
            };
            if aim.control.shots > prev_shots {
                if aim.carried_velocity.x > 1.0 {
                    fired_while_moving = true;
                }
                prev_shots = aim.control.shots;
            }
            if clock
                .state
                .tanks_state()
                .is_some_and(|t| t.health_milli[1] < tank1_health_before)
            {
                hit_tank1 = true;
                if fired_while_moving {
                    break;
                }
            }
        }
        assert!(
            fired_while_moving && hit_tank1,
            "N3: moving Tank 0 must fire while driving (fired_while_moving={fired_while_moving}) and hit Tank 1 (hit={hit_tank1}, t0={:?}, t1={:?}, tanks={:?})",
            clock.state.tank_scene_aim_state(0),
            clock.state.tank_scene_aim_state(1),
            clock.state.tanks_state()
        );
    }

    #[test]
    fn clock_pre_fighting_tank_hold_prevents_opening_shots_and_crow_pecks_duck_on_hills() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorExitSide,
            DirectorGoal, DirectorTarget, SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        };
        let mut clock = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(11, 59, 0).unwrap(),
            )))),
        );
        let dt = Duration::from_nanos(16_666_667);
        clock.step(&[], dt);

        // 1. Trigger Tanks and immediately queue `Hold` + `weapons_free: false`
        // during Raising (before BeamDown/Settling/Fighting).
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Tanks,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        assert_eq!(
            clock.state.event_phase(),
            Some(scenario_clock::EventPhase::Raising)
        );
        for slot in 0..2 {
            let mut hold =
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 120_000);
            hold.weapons_free = Some(false);
            let res = clock
                .direct_scene(&SceneDirectRequest::new(format!("clock.tank:{slot}"), hold))
                .expect("queue pre-fighting tank hold");
            assert_eq!(
                res.lease.status, "active",
                "tank {slot} hold during Raising must stay active (not premature arrived)"
            );
            assert!(
                clock
                    .leases
                    .get(&format!("clock.tank:{slot}"))
                    .unwrap()
                    .latched_self_pos
                    .is_none(),
                "tank {slot} must not latch airborne spawn pose during Raising"
            );
        }

        // Step all the way through Raising -> BeamDown -> Settling -> Fighting
        // plus 240 ticks of Fighting: zero autonomous shots may be fired, and
        // both tanks must latch their real settled hill poses and reach Arrived.
        let mut reached_fighting = false;
        for _ in 0..420 {
            clock.step(&[], dt);
            if clock.state.event_phase() == Some(scenario_clock::EventPhase::Fighting) {
                reached_fighting = true;
                break;
            }
        }
        assert!(reached_fighting, "Tanks must reach Fighting cleanly");
        for _ in 0..240 {
            clock.step(&[], dt);
        }
        let tanks_after = clock.state.tanks_state().expect("tanks active");
        assert_eq!(
            tanks_after.shots, 0,
            "pre-Fighting weapons_free=false holds must prevent any opening autonomous shots"
        );
        for slot in 0..2 {
            let key = format!("clock.tank:{slot}");
            let lease = clock.leases.get(&key).expect("tank lease active");
            assert_eq!(
                lease.status,
                crate::director::LeaseEvalStatus::Arrived,
                "tank {slot} hold must settle to Arrived in Fighting"
            );
            let latched = lease.latched_self_pos.expect("latched settled pose");
            assert!(
                latched[1] < -15.0,
                "tank {slot} latched self pose must be on settled hills, not sky spawn: {latched:?}"
            );
        }

        // 2. Join Duck and Crow onto Tanks' raised hills and direct Crow to
        // `Peck actor(clock.duck)`: Crow must resolve onto the live raised hill
        // surface (not underground `floor_y`), land beside Duck, face Duck, and
        // increment `pecks >= 1`.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Duck,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: Some(DirectorExitSide::Left),
        }));
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        }));
        for _ in 0..90 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.duck",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Floor { x: 8.0 },
                    120_000,
                ),
            ))
            .expect("duck go_to floor(8)");
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Peck,
                    DirectorTarget::Actor {
                        id: "clock.duck".into(),
                    },
                    120_000,
                ),
            ))
            .expect("crow peck duck");
        let floor_y = clock.state.scene_floor_y();
        let mut pecked_on_hill = false;
        let mut facing_duck = false;
        for _ in 0..900 {
            clock.step(&[], dt);
            if let Some(c) = clock.state.crow_state()
                && c.phase == engine_common::ClockCrowPhase::Pecking
                && c.pecks >= 1
            {
                let cy = c.position_milli[1] as f32 / 1000.0;
                let cx = c.position_milli[0] as f32 / 1000.0;
                if cy > floor_y + 1.0 {
                    pecked_on_hill = true;
                }
                if let Some(pos) = clock.state.duck_state().and_then(|d| d.position_milli) {
                    let duck_x = pos[0] as f32 / 1000.0;
                    facing_duck = c.facing_right == (duck_x >= cx);
                }
                break;
            }
        }
        assert!(
            pecked_on_hill && facing_duck,
            "Crow `peck actor(clock.duck)` on raised Tanks hills must land on hill, face Duck, and increment pecks (pecked_on_hill={pecked_on_hill}, facing_duck={facing_duck}, crow={:?}, duck={:?})",
            clock.state.crow_state(),
            clock.state.duck_state()
        );

        // 3. Elevated actor target: join Spider on digit(2) and direct Crow to
        // `Peck actor(clock.spider)` — resolved crow target must stay on the
        // clock digits rather than dropping to the floor.
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Spider,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }));
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.spider",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 2 },
                    60_000,
                ),
            ))
            .expect("spider perch digit(2)");
        let mut spider_arrived = false;
        for _ in 0..1800 {
            clock.step(&[], dt);
            if clock
                .leases
                .get("clock.spider")
                .is_some_and(|l| l.status == crate::director::LeaseEvalStatus::Arrived)
            {
                spider_arrived = true;
                break;
            }
        }
        assert!(
            spider_arrived,
            "precondition: Spider must reach digit(2) before testing elevated Peck (spider={:?})",
            clock.state.spider_state()
        );
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Peck,
                    DirectorTarget::Actor {
                        id: "clock.spider".into(),
                    },
                    60_000,
                ),
            ))
            .expect("crow peck elevated spider");
        let crow_lease = clock.leases.get("clock.crow:0").unwrap().clone();
        let resolved = clock
            .resolve_effective_crow_target(&crow_lease, Some(0), None)
            .expect("resolved elevated peck target");
        assert!(
            resolved.y > floor_y + 20.0,
            "Peck against elevated Spider on digit must resolve onto digit perch, not floor (resolved={resolved:?}, floor_y={floor_y:.1})"
        );
    }

    #[test]
    fn clock_crow_peck_retargeting_elevated_clearance_arrival_facing_and_tank_face_self() {
        use spacewars_control::{
            CLOCK_STATE_SCHEMA_VERSION, ClockTriggerRequest, DirectorDirective, DirectorGoal,
            DirectorTarget, SceneDirectRequest,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.clock.lamps = engine_common::ClockLampMode::Lively;
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 360.0,
        };
        let dt = Duration::from_nanos(16_666_667);

        // B3: Replacing `peck floor(0)` with `peck floor(3.5)` must reposition
        // and arrive at floor(3.5) rather than staying stuck pecking x=0.
        let mut clock = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(20, 0, 0).unwrap(),
            )))),
        );
        clock.step(&[], dt);
        assert!(clock.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock.state.event_id(),
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        }));
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Peck,
                    DirectorTarget::Floor { x: 0.0 },
                    60_000,
                ),
            ))
            .expect("peck floor(0)");
        let mut arrived0 = false;
        for _ in 0..900 {
            clock.step(&[], dt);
            if clock
                .leases
                .get("clock.crow:0")
                .is_some_and(|l| l.status == crate::director::LeaseEvalStatus::Arrived)
            {
                arrived0 = true;
                break;
            }
        }
        assert!(arrived0, "precondition: crow must arrive at floor(0)");
        for _ in 0..70 {
            clock.step(&[], dt);
        }
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Peck,
                    DirectorTarget::Floor { x: 3.5 },
                    60_000,
                ),
            ))
            .expect("replace with peck floor(3.5)");
        let mut arrived35 = false;
        for _ in 0..600 {
            clock.step(&[], dt);
            if clock
                .leases
                .get("clock.crow:0")
                .is_some_and(|l| l.status == crate::director::LeaseEvalStatus::Arrived)
            {
                arrived35 = true;
                break;
            }
        }
        assert!(
            arrived35,
            "B3: replacement peck floor(3.5) must reposition and arrive (crow={:?})",
            clock.state.crow_states()
        );
        let crow_x = clock.state.crow_scene_kinematics(0).unwrap().0[0];
        assert!(
            (crow_x - 3.5).abs() <= 2.5,
            "crow must actually stand near x=3.5, got x={crow_x:.2}"
        );

        // B4 (stand_off on 20:00:00): elevated Peck honors explicit stand_off=8.
        clock
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 2 },
                    60_000,
                ),
            ))
            .expect("crow0 perch digit(2)");
        for _ in 0..720 {
            clock.step(&[], dt);
            if clock
                .leases
                .get("clock.crow:0")
                .is_some_and(|l| l.status == crate::director::LeaseEvalStatus::Arrived)
            {
                break;
            }
        }
        let crow0_pos = clock.state.crow_scene_kinematics(0).unwrap().0;
        let mut wide_standoff_goal = DirectorGoal::new(
            DirectorDirective::Peck,
            DirectorTarget::Actor {
                id: "clock.crow:0".into(),
            },
            60_000,
        );
        wide_standoff_goal.stand_off = Some(8.0);
        let synthetic_lease = crate::director::ActiveLease::new(99, wide_standoff_goal, None);
        let chosen = clock
            .resolve_effective_crow_target(&synthetic_lease, None, None)
            .expect("elevated stand_off=8 perch");
        let chosen_dist = (chosen - engine_core::Vec2::new(crow0_pos[0], crow0_pos[1])).length();
        assert!(
            chosen_dist >= 6.0 && chosen_dist <= 11.5,
            "B4: stand_off=8 on 20:00:00 should pick perch ~8 m away, got dist={chosen_dist:.2} (chosen={chosen:?}, crow0={crow0_pos:?})"
        );

        // B4 + N2 on 11:11:00 (single-perch '1' digits): Peck against perched
        // crow:0 never stacks on crow:0 and faces crow:0 on the exact arrival tick.
        let mut clock11 = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(11, 11, 0).unwrap(),
            )))),
        );
        clock11.step(&[], dt);
        assert!(clock11.trigger_clock_event_staged(&ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: engine_common::ClockEventKind::Crow,
            expected_scenario_revision: 1,
            expected_event_id: clock11.state.event_id(),
            crow_count: Some(2),
            flat_stage: None,
            entry_side: None,
        }));
        clock11
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:0",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 0 },
                    60_000,
                ),
            ))
            .expect("crow0 perch digit(0)");
        clock11
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:1",
                DirectorGoal::new(
                    DirectorDirective::Perch,
                    DirectorTarget::Digit { slot: 2 },
                    60_000,
                ),
            ))
            .expect("crow1 perch digit(2)");
        for _ in 0..900 {
            clock11.step(&[], dt);
            let a0 = clock11
                .leases
                .get("clock.crow:0")
                .is_some_and(|l| l.status == crate::director::LeaseEvalStatus::Arrived);
            let a1 = clock11
                .leases
                .get("clock.crow:1")
                .is_some_and(|l| l.status == crate::director::LeaseEvalStatus::Arrived);
            if a0 && a1 {
                break;
            }
        }
        clock11
            .direct_scene(&SceneDirectRequest::new(
                "clock.crow:1",
                DirectorGoal::new(
                    DirectorDirective::Peck,
                    DirectorTarget::Actor {
                        id: "clock.crow:0".into(),
                    },
                    60_000,
                ),
            ))
            .expect("crow1 peck crow0 on 11:11");
        let mut arrived11 = false;
        for _ in 0..900 {
            clock11.step(&[], dt);
            if clock11
                .leases
                .get("clock.crow:1")
                .is_some_and(|l| l.status == crate::director::LeaseEvalStatus::Arrived)
            {
                let c0 = clock11.state.crow_scene_kinematics(0).unwrap().0;
                let c1 = clock11.state.crow_scene_kinematics(1).unwrap().0;
                let sep = ((c0[0] - c1[0]).powi(2) + (c0[1] - c1[1]).powi(2)).sqrt();
                assert!(
                    sep >= 2.5,
                    "B4: crow:1 must maintain >=2.5m clearance on single-perch digit, got sep={sep:.2} (c0={c0:?}, c1={c1:?})"
                );
                let c1_state = clock11
                    .state
                    .crow_states()
                    .into_iter()
                    .find(|c| c.member == 1)
                    .unwrap();
                let expect_right = c0[0] >= c1[0];
                assert_eq!(
                    c1_state.facing_right, expect_right,
                    "N2: crow:1 must already face crow:0 on exact arrival tick (c0={c0:?}, c1={c1:?})"
                );
                arrived11 = true;
                break;
            }
        }
        assert!(
            arrived11,
            "crow:1 must reach cleared adjacent perch on 11:11"
        );

        // N1: Pre-Fighting Tank `go_to floor(-58)` + `face: "self"` + `weapons_free: true`
        // latches its settled origin at Fighting and fires.
        let mut tanks_clock = live(
            42,
            &settings,
            viewport,
            ScenarioStartMode::Normal,
            TimeSource::Scripted(Arc::new(std::sync::Mutex::new(Some(
                ClockReading::new(20, 0, 0).unwrap(),
            )))),
        );
        tanks_clock.step(&[], dt);
        assert!(
            tanks_clock.trigger_clock_event_staged(&ClockTriggerRequest {
                schema_version: CLOCK_STATE_SCHEMA_VERSION,
                event: engine_common::ClockEventKind::Tanks,
                expected_scenario_revision: 1,
                expected_event_id: tanks_clock.state.event_id(),
                crow_count: None,
                flat_stage: None,
                entry_side: None,
            })
        );
        let mut go_face_self = DirectorGoal::new(
            DirectorDirective::GoTo,
            DirectorTarget::Floor { x: -58.0 },
            60_000,
        );
        go_face_self.face = Some(DirectorTarget::SelfPos);
        go_face_self.weapons_free = Some(true);
        tanks_clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:0", go_face_self))
            .expect("queue go_to + face:self during Raising");
        let mut hold1 = DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 60_000);
        hold1.weapons_free = Some(false);
        tanks_clock
            .direct_scene(&SceneDirectRequest::new("clock.tank:1", hold1))
            .expect("hold tank 1");
        for _ in 0..720 {
            tanks_clock.step(&[], dt);
        }
        let latched0 = tanks_clock
            .leases
            .get("clock.tank:0")
            .unwrap()
            .latched_self_pos;
        assert!(
            latched0.is_some(),
            "N1: go_to + face:self queued during Raising must latch settled Fighting origin"
        );
        let aim0 = tanks_clock
            .state
            .tank_scene_aim_state(0)
            .expect("tank 0 aim state");
        assert!(
            aim0.control.shots >= 1,
            "N1: go_to + face:self + weapons_free=true queued during Raising must aim and fire (shots={})",
            aim0.control.shots
        );
    }
}
