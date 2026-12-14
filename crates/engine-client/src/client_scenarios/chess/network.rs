//! Bridge between the fixed-step board and the asynchronous Stations worker.
//! Only a local invitation, acceptance or resume can put a game on screen.
use super::{ChessState, color};
use crate::{
    match_world::fresh_seed,
    station_controls::Link,
    stations::{
        self,
        chess::{self, Command, Invitation, Offer},
    },
};
use engine_chess_save::station::{Match, Play};
use engine_common::ClockChessColor;
use scenario_chess::{
    menu::{StationChoice, StationGame, Stations},
    station::{Activity, Request},
};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone, serde::Serialize)]
pub(super) struct Status {
    opponent: String,
    local: ClockChessColor,
    apart: bool,
    peer_paused: bool,
    paused: bool,
    pending: bool,
    save_failed: bool,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct Network {
    pub link: Link,
    directory: Option<PathBuf>,
    view: chess::View,
    waiting: Cell<u64>,
    opening: Option<u64>,
    joined: bool,
    live: bool,
    error: Option<String>,
}

impl Network {
    pub fn new(path: Option<&Path>) -> Self {
        let mut net = Self {
            directory: path.map(Path::to_owned),
            ..Self::default()
        };
        net.read();
        net
    }

    pub fn set_opening(&mut self, game: Option<u64>) {
        if game.is_some() {
            self.opening = game;
        }
    }

    fn read(&mut self) {
        if let Some(path) = &self.directory {
            let file = Match::load(path);
            self.view = chess::View {
                unreadable: file.is_err(),
                saved: file.ok().flatten().map(Arc::new),
                ..Default::default()
            };
        }
    }

    fn send(&self, choice: Command) -> bool {
        let worker = self.link.0.borrow();
        if let Some(id) = worker
            .as_ref()
            .and_then(|w| w.submit(stations::Command::Chess(choice)))
        {
            self.waiting.set(id);
            true
        } else {
            false
        }
    }

    pub fn status(&self, state: &ChessState, paused: bool) -> Option<Status> {
        let m = self.view.saved.as_deref()?;
        Some(Status {
            opponent: m.opponent().into(),
            local: color(state.seat()?),
            apart: !self.view.connected,
            peer_paused: self.view.peer_paused,
            paused: paused || self.view.paused || state.menu().is_open(),
            pending: m.pending() || m.resigning() || self.waiting.get() != 0,
            save_failed: self.view.save_failed,
            error: self.error.clone().or_else(|| self.view.error.clone()),
        })
    }

    pub fn pause(&self, state: &ChessState, paused: bool) {
        if let Some(tip) = state.station_tip()
            && self.view.active
        {
            self.send(Command::Pause {
                tip,
                paused,
                partial_ms: state.partial_ms(),
            });
        }
    }

    pub fn leave(&self, state: &ChessState) {
        if let Some(tip) = state.station_tip()
            && self.view.active
        {
            self.send(Command::Close {
                tip,
                partial_ms: state.partial_ms(),
            });
        } else if let Some((_, _, Invitation::Sent)) = &self.view.invitation {
            self.send(Command::Decline {
                request: self.view.request,
            });
        }
    }

    /// Read the worker before each step. Waiting for our submitted command
    /// prevents a second input or computer decision against the old board.
    pub fn poll(&mut self, state: &mut ChessState) {
        let was_playing = self.view.playing();
        let snapshot = self
            .link
            .0
            .borrow()
            .as_ref()
            .filter(|w| !w.stopped())
            .map(|w| w.snapshot());
        let mut peers = Vec::new();
        if let Some(snapshot) = snapshot.filter(|s| !s.name.is_empty()) {
            self.live = true;
            peers = snapshot
                .members
                .into_iter()
                .filter(|p| p != &snapshot.name)
                .collect();
            if snapshot.processed >= self.waiting.get() {
                self.waiting.set(0);
            }
            self.view = snapshot.chess;
        } else if self.live {
            self.live = false;
            self.waiting.set(0);
            self.read();
        }
        // Only this seat knows the time actually used before a peer hold.
        // Persist it once at the transition, even after the worker has
        // closed its sockets. Rejoining then cannot refund the turn.
        let partial_ms = state.partial_ms();
        if was_playing
            && (!self.view.active || self.view.peer_paused)
            && let Some(m) = self.view.saved.as_deref()
            && state.station_tip() == Some(m.tip())
            && partial_ms > m.partial_ms()
        {
            if self.live {
                self.send(Command::SaveTime {
                    tip: m.tip(),
                    partial_ms,
                });
            } else if let Some(path) = &self.directory {
                let mut next = m.clone();
                if next.hold(partial_ms).is_ok() && next.save(path).is_ok() {
                    self.view.saved = Some(Arc::new(next));
                } else {
                    self.error = Some("Time not saved".into());
                }
            }
        }
        let v = &self.view;
        let m = v.saved.as_deref();
        self.joined = m.is_some_and(|m| peers.iter().any(|peer| peer == m.opponent()));
        if let Some(game) = m
            && v.active
            && self.opening == Some(game.tip().game)
        {
            self.opening = None;
            if state.station_tip().is_none() {
                state.open_station(game);
            }
        }
        let mut menu = Stations {
            peers,
            replace: v.needs_replacement(),
            saved: m.map(|m| StationGame {
                id: m.tip().game,
                opponent: m.opponent().into(),
                local: m.local().into(),
                turn: m.game().outcome().is_none().then(|| m.on_move().into()),
            }),
            apart: if state.station_tip().is_some() {
                !v.connected
            } else {
                !self.joined
            },
            failed: v.save_failed,
            error: self.error.clone().or_else(|| v.error.clone()),
            ..Stations::default()
        };
        if let Some((peer, offer, invitation)) = &v.invitation {
            if *invitation == Invitation::Received {
                menu.incoming = Some((
                    v.request,
                    peer.clone(),
                    offer.side.into(),
                    offer.time,
                    offer.player.into(),
                ));
            } else {
                menu.sent = Some((v.request, peer.clone()));
                menu.accepting = matches!(invitation, Invitation::Accepted(_));
            }
        }
        state.set_stations(menu);
        let Some(m) = m.filter(|m| state.station_tip().is_some_and(|t| t.game == m.tip().game))
        else {
            return;
        };
        let waiting = self.waiting.get() != 0;
        let offline = !self.joined
            && !v.active
            && !m.pending()
            && m.clocks().is_none()
            && m.local() == m.on_move();
        let enabled =
            (v.playing() || offline) && !waiting && !v.save_failed && m.game().outcome().is_none();
        let note = if v.save_failed {
            Some("Not saved")
        } else if !self.joined {
            Some("Apart")
        } else if v.peer_paused {
            Some("Peer paused")
        } else if !v.connected || m.pending() || waiting || m.resigning() {
            Some("Waiting")
        } else if m.game().outcome().is_some() {
            None
        } else if m.local() == m.on_move() {
            Some("Your station")
        } else {
            Some("Other station")
        };
        let activity = if enabled {
            Activity::Playing
        } else if v.connected {
            Activity::Held
        } else {
            Activity::Apart
        };
        state.update_station(m, activity, note);
        if enabled && v.peer_resigning && !state.menu().is_open() {
            state.return_resignation();
        }
    }

    pub fn handle(&mut self, state: &mut ChessState, was_menu: bool) {
        let Some(request) = state.take_station_request() else {
            if was_menu != state.menu().is_open() {
                self.pause(state, state.menu().is_open());
            }
            return;
        };
        self.error = None;
        let command = match request {
            Request::Menu(choice) => match choice {
                StationChoice::Invite {
                    opponent,
                    player,
                    side,
                    time,
                    replace,
                } => {
                    let Some(name) = state.menu().stations().peers.get(opponent) else {
                        return;
                    };
                    let game = fresh_seed(state.seed());
                    self.opening = Some(game);
                    Command::Invite {
                        opponent: name.clone(),
                        offer: Offer {
                            game,
                            seed: fresh_seed(game),
                            side: side.into(),
                            player: player.into(),
                            time,
                        },
                        replace,
                    }
                }
                StationChoice::Accept {
                    request,
                    player,
                    replace,
                } => {
                    self.opening = self.view.invitation.as_ref().map(|(_, o, _)| o.game);
                    Command::Accept {
                        request,
                        player: player.into(),
                        replace,
                    }
                }
                StationChoice::Decline(request) => {
                    self.opening = None;
                    Command::Decline { request }
                }
                StationChoice::Resume(game) => {
                    let Some(m) = self.view.saved.as_deref().filter(|m| m.tip().game == game)
                    else {
                        return;
                    };
                    if state.station_tip().is_none() {
                        state.open_station(m);
                    }
                    if !self.joined {
                        if state.menu().is_open() {
                            self.error = Some("Join in Stations".into());
                        }
                        return;
                    }
                    if state.menu().is_open() {
                        state.back_to_station();
                    }
                    Command::Resume { game }
                }
                StationChoice::Close => {
                    self.leave(state);
                    self.opening = None;
                    state.close_station();
                    return;
                }
                StationChoice::Retry => Command::Retry,
            },
            Request::Play(turn) if !self.view.active && !self.joined => {
                if !self.live {
                    if let Some(m) = self.view.saved.as_deref()
                        && let Some(path) = &self.directory
                    {
                        let mut next = m.clone();
                        if next.clocks().is_none()
                            && matches!(turn.entry.play, Play::Move { .. })
                            && next.commit(&turn).is_ok()
                            && next.save(path).is_ok()
                        {
                            self.view.saved = Some(Arc::new(next));
                        } else {
                            self.error = Some("Move not saved".into());
                        }
                    }
                    return;
                }
                Command::QueueWhileApart(turn)
            }
            Request::Play(turn) => Command::Play(turn),
            Request::Resign(tip) => Command::RequestResignation(tip),
        };
        if !self.send(command) {
            self.error = Some("Stations unavailable".into());
        }
    }
}
