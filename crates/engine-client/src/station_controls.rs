use crate::{
    MainWindow, NetworkRow, SharedNesRomCatalog,
    match_world::fresh_seed,
    stations::{
        Command, LobbySelection, Station, View, Worker,
        chess::{Command as ChessCommand, Invitation as ChessInvitation, Offer as ChessOffer},
    },
};
use engine_chess_save::station::{Preset as ChessPreset, Seat as ChessSeat, Side as ChessSide};
use sha2::{Digest, Sha256};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use spacewars_control::{UiAction, UiControl};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

const SPACEWARS_BOT_CHOICES: &[&str] = &["legacy bot", "planner bot", "mission v12"];
const CHESS_SIDES: [ChessSide; 2] = [ChessSide::White, ChessSide::Black];
const CHESS_SEATS: [ChessSeat; 4] = [
    ChessSeat::Human,
    ChessSeat::EasyComputer,
    ChessSeat::NormalComputer,
    ChessSeat::HardComputer,
];
const CHESS_CLOCKS: [ChessPreset; 5] = [
    ChessPreset::Off,
    ChessPreset::ThreePlusTwo,
    ChessPreset::FivePlusThree,
    ChessPreset::TenPlusFive,
    ChessPreset::FifteenPlusTen,
];

fn chess_side_label(side: ChessSide) -> &'static str {
    match side {
        ChessSide::White => "White",
        ChessSide::Black => "Black",
    }
}

fn chess_opposite_side(side: ChessSide) -> ChessSide {
    match side {
        ChessSide::White => ChessSide::Black,
        ChessSide::Black => ChessSide::White,
    }
}

fn chess_seat_label(seat: ChessSeat) -> &'static str {
    match seat {
        ChessSeat::Human => "Human",
        ChessSeat::EasyComputer => "Easy AI",
        ChessSeat::NormalComputer => "Normal AI",
        ChessSeat::HardComputer => "Hard AI",
    }
}

fn chess_clock_label(clock: ChessPreset) -> &'static str {
    match clock {
        ChessPreset::Off => "Untimed",
        ChessPreset::ThreePlusTwo => "3+2",
        ChessPreset::FivePlusThree => "5+3",
        ChessPreset::TenPlusFive => "10+5",
        ChessPreset::FifteenPlusTen => "15+10",
    }
}

fn cycle_enum<T: Copy + PartialEq>(current: T, all: &[T], delta: i32) -> T {
    let index = all.iter().position(|&item| item == current).unwrap_or(0) as i32;
    all[(index + delta).rem_euclid(all.len() as i32) as usize]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LobbyMode {
    #[default]
    Spacewars,
    ScorchedEarth,
    Pizza,
    Nes,
    Chess,
}

impl LobbyMode {
    const ALL: [Self; 5] = [
        Self::Spacewars,
        Self::ScorchedEarth,
        Self::Pizza,
        Self::Nes,
        Self::Chess,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Spacewars => "spacewars",
            Self::ScorchedEarth => "scorched-earth",
            Self::Pizza => "pizza",
            Self::Nes => "nes",
            Self::Chess => "chess",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Spacewars => "Space-Wars",
            Self::ScorchedEarth => "Scorched Earth",
            Self::Pizza => "Pizza",
            Self::Nes => "NES",
            Self::Chess => "Chess",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.id() == id)
    }

    fn cycle(self, delta: i32) -> Self {
        let index = Self::ALL.iter().position(|&mode| mode == self).unwrap_or(0) as i32;
        Self::ALL[(index + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LobbyRom {
    id: String,
    name: String,
    identity: Option<(u32, u64)>,
}

fn supported_roms(catalog: &SharedNesRomCatalog) -> Vec<LobbyRom> {
    catalog
        .borrow()
        .entries()
        .iter()
        .filter(|entry| entry.is_supported())
        .map(|entry| LobbyRom {
            id: entry.id.clone(),
            name: entry.display_name.clone(),
            identity: entry.cart_identity.map(|id| (id.byte_len, id.fnv1a64)),
        })
        .collect()
}

#[derive(Clone, Debug)]
struct LobbyState {
    mode: LobbyMode,
    p1: String,
    p2: String,
    scorched_p2: String,
    nes_rom_id: Option<String>,
    chess_side: ChessSide,
    chess_seat: ChessSeat,
    chess_guest_seat: ChessSeat,
    chess_clock: ChessPreset,
    chess_seed: u64,
    had_guests: bool,
    last_broadcast: Option<LobbySelection>,
}

impl Default for LobbyState {
    fn default() -> Self {
        Self {
            mode: LobbyMode::default(),
            p1: String::new(),
            p2: String::new(),
            scorched_p2: String::new(),
            nes_rom_id: None,
            chess_side: ChessSide::White,
            chess_seat: ChessSeat::Human,
            chess_guest_seat: ChessSeat::Human,
            chess_clock: ChessPreset::Off,
            chess_seed: 1,
            had_guests: false,
            last_broadcast: None,
        }
    }
}

impl LobbyState {
    fn sync_with_view(&mut self, view: &View, roms: &[LobbyRom]) {
        let guests: Vec<String> = if view.is_host {
            view.connected_peers
                .iter()
                .map(|(name, _)| name.clone())
                .collect()
        } else {
            Vec::new()
        };
        if guests.is_empty() {
            self.had_guests = false;
            self.p1 = "human".into();
            self.p2 = "human".into();
            self.scorched_p2.clear();
            self.last_broadcast = None;
            return;
        }
        let default_guest_seat = format!("{} · P1", guests[0]);
        if !self.had_guests {
            self.had_guests = true;
            self.p1 = "human".into();
            self.p2 = default_guest_seat.clone();
            self.scorched_p2 = default_guest_seat.clone();
        }
        let seat_choices = spacewars_seat_choices(&guests);
        if !seat_choices.iter().any(|choice| choice == &self.p1) {
            self.p1 = "human".into();
        }
        if !seat_choices.iter().any(|choice| choice == &self.p2) {
            self.p2 = default_guest_seat.clone();
        }
        let scorched_choices: Vec<String> = guests.iter().map(|g| format!("{g} · P1")).collect();
        if !scorched_choices
            .iter()
            .any(|choice| choice == &self.scorched_p2)
        {
            self.scorched_p2 = default_guest_seat;
        }
        if self
            .nes_rom_id
            .as_ref()
            .is_none_or(|id| !roms.iter().any(|rom| &rom.id == id))
        {
            self.nes_rom_id = roms.first().map(|rom| rom.id.clone());
        }
    }

    fn selected_rom<'a>(&self, roms: &'a [LobbyRom]) -> Option<&'a LobbyRom> {
        self.nes_rom_id
            .as_ref()
            .and_then(|id| roms.iter().find(|rom| &rom.id == id))
            .or_else(|| roms.first())
    }

    fn selection(&self, view: &View, roms: &[LobbyRom]) -> LobbySelection {
        let host = if view.name.is_empty() {
            "Host"
        } else {
            view.name.as_str()
        };
        let summary = match self.mode {
            LobbyMode::Spacewars => format!(
                "P1 {} · P2 {}",
                seat_short_display(&self.p1, host),
                seat_short_display(&self.p2, host)
            ),
            LobbyMode::ScorchedEarth => {
                let tank2 = self
                    .scorched_p2
                    .split_once(" · ")
                    .map(|(station, _)| station)
                    .unwrap_or("Guest");
                format!("Tank 1 {host} · Tank 2 {tank2}")
            }
            LobbyMode::Pizza => "Shared sandbox · all stations".into(),
            LobbyMode::Nes => {
                if view.members.len() != 2 {
                    "Requires 2 stations".into()
                } else if let Some(rom) = self.selected_rom(roms) {
                    rom.name.clone()
                } else {
                    "Add .nes cartridges to library".into()
                }
            }
            LobbyMode::Chess => {
                if view.members.len() != 2 {
                    "Requires 2 stations".into()
                } else {
                    format!(
                        "{} · {} · {}",
                        chess_side_label(self.chess_side),
                        chess_seat_label(self.chess_seat),
                        chess_clock_label(self.chess_clock)
                    )
                }
            }
        };
        LobbySelection {
            mode: self.mode.id().into(),
            summary,
        }
    }

    fn next_chess_offer(&mut self, saved_game: Option<u64>) -> ChessOffer {
        let mut game = fresh_seed(self.chess_seed);
        if game == 0 || Some(game) == saved_game {
            game = fresh_seed(game.wrapping_add(1));
        }
        let seed = fresh_seed(game);
        self.chess_seed = seed;
        ChessOffer {
            game,
            seed,
            side: self.chess_side,
            player: self.chess_seat,
            time: self.chess_clock,
        }
    }

    fn adjust(&mut self, id: &str, delta: i32, view: &View, roms: &[LobbyRom]) -> bool {
        if id == "stations.lobby.chess-guest-seat" {
            self.chess_guest_seat = cycle_enum(self.chess_guest_seat, &CHESS_SEATS, delta);
            return true;
        }
        if !view.is_host || view.connected_peers.is_empty() {
            return false;
        }
        let guests: Vec<String> = view
            .connected_peers
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        match id {
            "stations.lobby.mode" => {
                self.mode = self.mode.cycle(delta);
                true
            }
            "stations.lobby.p1" => {
                let choices = spacewars_seat_choices(&guests);
                self.p1 = cycle_value(&self.p1, &choices, delta);
                true
            }
            "stations.lobby.p2" => {
                let choices = spacewars_seat_choices(&guests);
                self.p2 = cycle_value(&self.p2, &choices, delta);
                true
            }
            "stations.lobby.scorched-p2" => {
                let choices: Vec<String> = guests.iter().map(|g| format!("{g} · P1")).collect();
                self.scorched_p2 = cycle_value(&self.scorched_p2, &choices, delta);
                true
            }
            "stations.lobby.nes-rom" if !roms.is_empty() => {
                let ids: Vec<String> = roms.iter().map(|rom| rom.id.clone()).collect();
                let current = self.nes_rom_id.as_deref().unwrap_or("");
                self.nes_rom_id = Some(cycle_value(current, &ids, delta));
                true
            }
            "stations.lobby.chess-side" => {
                self.chess_side = cycle_enum(self.chess_side, &CHESS_SIDES, delta);
                true
            }
            "stations.lobby.chess-seat" => {
                self.chess_seat = cycle_enum(self.chess_seat, &CHESS_SEATS, delta);
                true
            }
            "stations.lobby.chess-clock" => {
                self.chess_clock = cycle_enum(self.chess_clock, &CHESS_CLOCKS, delta);
                true
            }
            _ => false,
        }
    }
}

fn spacewars_seat_choices(guests: &[String]) -> Vec<String> {
    let mut choices = Vec::with_capacity(1 + guests.len() * 2 + SPACEWARS_BOT_CHOICES.len());
    choices.push("human".into());
    for guest in guests {
        choices.push(format!("{guest} · P1"));
        choices.push(format!("{guest} · P2"));
    }
    for bot in SPACEWARS_BOT_CHOICES {
        choices.push((*bot).into());
    }
    choices
}

fn cycle_value(current: &str, values: &[String], delta: i32) -> String {
    if values.is_empty() {
        return current.to_owned();
    }
    let index = values.iter().position(|v| v == current).unwrap_or(0) as i32;
    values[(index + delta).rem_euclid(values.len() as i32) as usize].clone()
}

fn seat_display(raw: &str, host_name: &str, local_slot: u8) -> String {
    match raw {
        "human" => format!("{host_name} · P{local_slot}"),
        "legacy bot" => "Legacy bot".into(),
        "planner bot" => "Planner bot".into(),
        "mission v12" => "Mission v12".into(),
        other => other.to_owned(),
    }
}

fn seat_short_display(raw: &str, host_name: &str) -> String {
    match raw {
        "human" => host_name.to_owned(),
        "legacy bot" => "Legacy bot".into(),
        "planner bot" => "Planner bot".into(),
        "mission v12" => "Mission v12".into(),
        other => other.strip_suffix(" · P1").unwrap_or(other).to_owned(),
    }
}

fn join_id(station: &Station) -> String {
    let digest = Sha256::digest(format!("{}@{}", station.name, station.address));
    format!("stations.join.{}", &format!("{digest:x}")[..16])
}

#[derive(Default)]
struct RemoteSessionTracker {
    active_session_id: Option<u64>,
    dismissed_session_id: Option<u64>,
    pending_chess: Option<(u64, u64)>,
    launched_chess_game: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LobbyAutoAction {
    None,
    JoinRemote,
    OpenChess,
}

#[derive(Clone, Default)]
pub struct Link(
    pub Rc<RefCell<Option<Worker>>>,
    Rc<RefCell<RemoteSessionTracker>>,
);

impl Link {
    pub(crate) fn set_active_remote_session(&self, session_id: u64) {
        let mut tracker = self.1.borrow_mut();
        tracker.active_session_id = Some(session_id);
        if tracker.dismissed_session_id == Some(session_id) {
            tracker.dismissed_session_id = None;
        }
    }

    pub(crate) fn dismiss_active_remote_session(&self) {
        let mut tracker = self.1.borrow_mut();
        if let Some(session_id) = tracker.active_session_id.take() {
            tracker.dismissed_session_id = Some(session_id);
        }
    }

    pub(crate) fn clear_dismissed_remote_session(&self) {
        self.1.borrow_mut().dismissed_session_id = None;
    }

    pub(crate) fn set_pending_chess_game(&self, game: u64, submitted_id: u64) {
        let mut tracker = self.1.borrow_mut();
        tracker.pending_chess = Some((game, submitted_id));
        tracker.launched_chess_game = None;
    }

    pub(crate) fn take_pending_chess_game(&self) -> Option<u64> {
        let mut tracker = self.1.borrow_mut();
        tracker.launched_chess_game = None;
        tracker.pending_chess.take().map(|(game, _)| game)
    }

    fn clear_pending_chess(&self) {
        let mut tracker = self.1.borrow_mut();
        tracker.pending_chess = None;
        tracker.launched_chess_game = None;
    }

    fn sync_chess_pending(&self, view: &View) {
        let mut tracker = self.1.borrow_mut();
        let Some((game, submitted_id)) = tracker.pending_chess else {
            return;
        };
        if view.processed < submitted_id {
            return;
        }
        let still_invited = view
            .chess
            .invitation
            .as_ref()
            .is_some_and(|(_, offer, _)| offer.game == game);
        let active_match = view.chess.active
            && view
                .chess
                .saved
                .as_ref()
                .is_some_and(|m| m.tip().game == game);
        if !still_invited && !active_match {
            tracker.pending_chess = None;
            tracker.launched_chess_game = None;
        }
    }

    fn should_auto_open_chess(&self, view: &View) -> Option<u64> {
        let tracker = self.1.borrow();
        let (game, submitted_id) = tracker.pending_chess?;
        if view.processed < submitted_id || tracker.launched_chess_game == Some(game) {
            return None;
        }
        let active_match = view.chess.active
            && view
                .chess
                .saved
                .as_ref()
                .is_some_and(|m| m.tip().game == game);
        active_match.then_some(game)
    }

    fn mark_chess_launched(&self, game: u64) {
        self.1.borrow_mut().launched_chess_game = Some(game);
    }

    fn sync_offer(&self, current_offer_session: Option<u64>) {
        let mut tracker = self.1.borrow_mut();
        if tracker.dismissed_session_id.is_some()
            && tracker.dismissed_session_id != current_offer_session
        {
            tracker.dismissed_session_id = None;
        }
    }

    fn is_dismissed(&self, session_id: u64) -> bool {
        self.1.borrow().dismissed_session_id == Some(session_id)
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|worker| !worker.snapshot().members.is_empty())
    }
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stations")
    }
}

#[cfg(test)]
pub(crate) fn publish(window: &MainWindow, view: &View) {
    let mut lobby = LobbyState::default();
    publish_inner(window, view, &mut lobby, &[], None, None);
}

fn publish_inner(
    window: &MainWindow,
    view: &View,
    lobby: &mut LobbyState,
    roms: &[LobbyRom],
    tracker: Option<&Link>,
    worker: Option<&Worker>,
) -> LobbyAutoAction {
    let mut auto_action = LobbyAutoAction::None;
    let peer = view.nes.as_ref();
    let connection = peer.map(|p| p.connection.to_string()).unwrap_or_default();
    if window.get_nes_connection().as_str() != connection {
        window.set_nes_linked(false);
        window.set_nes_connection(connection.into());
    }
    window.set_nes_peer(peer.map(|p| p.name.as_str()).unwrap_or_default().into());
    let guest_names: Vec<slint::SharedString> = if view.is_host {
        view.connected_peers
            .iter()
            .map(|(name, _)| slint::SharedString::from(name.as_str()))
            .collect()
    } else {
        Vec::new()
    };
    window.set_stations_remote_guests(ModelRc::new(VecModel::from(guest_names.clone())));
    // Reset any stale remote seat choice in the launcher if its guest left.
    for (current, fallback, setter) in [
        (
            window.get_launcher_p1_controller().to_string(),
            "human",
            MainWindow::set_launcher_p1_controller as fn(&MainWindow, slint::SharedString),
        ),
        (
            window.get_launcher_p2_controller().to_string(),
            "human",
            MainWindow::set_launcher_p2_controller as fn(&MainWindow, slint::SharedString),
        ),
        (
            window.get_launcher_p3_controller().to_string(),
            "value v13",
            MainWindow::set_launcher_p3_controller as fn(&MainWindow, slint::SharedString),
        ),
        (
            window.get_launcher_p4_controller().to_string(),
            "value v13",
            MainWindow::set_launcher_p4_controller as fn(&MainWindow, slint::SharedString),
        ),
    ] {
        if let Some((station, _)) = current.split_once(" · P")
            && !guest_names.iter().any(|g| g.as_str() == station)
        {
            setter(window, fallback.into());
        }
    }

    lobby.sync_with_view(view, roms);
    if let Some(link) = tracker {
        link.sync_offer(view.remote_offer.as_ref().map(|offer| offer.session_id));
        link.sync_chess_pending(view);
        if window.get_stations_visible()
            && !window.get_launcher_busy()
            && !window.get_install_fenced()
            && let Some(game) = link.should_auto_open_chess(view)
        {
            link.mark_chess_launched(game);
            auto_action = LobbyAutoAction::OpenChess;
        }
    }

    if view.is_host && !view.connected_peers.is_empty() {
        let selection = lobby.selection(view, roms);
        if lobby.last_broadcast.as_ref() != Some(&selection) {
            if let Some(worker) = worker {
                worker.update_lobby(selection.clone());
            }
            lobby.last_broadcast = Some(selection);
        }
    }

    let mut rows = Vec::new();
    let push_button = |rows: &mut Vec<NetworkRow>,
                       id: String,
                       label: &str,
                       detail: &str,
                       primary: bool,
                       enabled: bool| {
        rows.push(NetworkRow {
            id: id.into(),
            label: label.into(),
            detail: detail.into(),
            enabled,
            primary,
            choice: false,
            ..NetworkRow::default()
        });
    };
    let push_choice =
        |rows: &mut Vec<NetworkRow>, id: &str, label: &str, value: &str, enabled: bool| {
            rows.push(NetworkRow {
                id: id.into(),
                label: label.into(),
                detail: value.into(),
                enabled,
                primary: false,
                choice: true,
                ..NetworkRow::default()
            });
        };

    let mut status = view.status.clone();
    let mut roster;
    let mut subtitle = if view.name.is_empty() {
        "Local network".to_owned()
    } else {
        format!("This station · {}", view.name)
    };
    let mut notice = String::new();
    let mut chess_notice = false;

    if let Some((id, name)) = &view.request {
        status = format!("{name} wants to join. Only accept a request you expect.");
        roster = status.clone();
        notice = format!("{name} wants to join. Open Multiplayer to reply.");
        // A newly arrived request must never put Accept under the cursor.
        push_button(
            &mut rows,
            format!("stations.decline.{id}"),
            "Decline",
            "",
            false,
            true,
        );
        push_button(
            &mut rows,
            format!("stations.accept.{id}"),
            "Accept",
            "",
            true,
            true,
        );
    } else if !view.members.is_empty() {
        status = format!("Connected · {}", view.members.join(" · "));
        if !view.status.is_empty() {
            status.push('\n');
            status.push_str(&view.status);
        }
        let host_name = view.members.first().map(String::as_str).unwrap_or("Host");
        subtitle = if view.is_host {
            format!(
                "Room Host · {} · {} stations",
                view.name,
                view.members.len()
            )
        } else {
            format!("Joined {} · {} stations", host_name, view.members.len())
        };
        let member_labels: Vec<String> = view
            .members
            .iter()
            .enumerate()
            .map(|(idx, member)| {
                if idx == 0 {
                    format!("{member} (Host)")
                } else if member == &view.name {
                    format!("{member} (You)")
                } else {
                    member.clone()
                }
            })
            .collect();
        roster = format!("Players: {}", member_labels.join(" · "));

        if let Some((peer_name, offer, invitation)) = &view.chess.invitation {
            match invitation {
                ChessInvitation::Received => {
                    chess_notice = true;
                    notice =
                        format!("{peer_name} invited you to Chess. Open Multiplayer to reply.");
                    status.push_str(&format!("\n{notice}"));
                    let your_side = chess_opposite_side(offer.side);
                    roster.push_str(&format!("\n{peer_name} invited you to Chess!"));
                    push_choice(
                        &mut rows,
                        "stations.lobby.chess-guest-seat",
                        "Your seat",
                        chess_seat_label(lobby.chess_guest_seat),
                        true,
                    );
                    let (accept_label, accept_detail) = if view.chess.needs_replacement() {
                        (
                            "Replace & Join Chess",
                            format!(
                                "Replaces saved game · {} · {}",
                                chess_side_label(your_side),
                                chess_clock_label(offer.time)
                            ),
                        )
                    } else {
                        (
                            "Join Chess",
                            format!(
                                "Play {} vs {} ({}) · {}",
                                chess_side_label(your_side),
                                peer_name,
                                chess_seat_label(offer.player),
                                chess_clock_label(offer.time)
                            ),
                        )
                    };
                    push_button(
                        &mut rows,
                        "stations.lobby.chess-accept".into(),
                        accept_label,
                        &accept_detail,
                        true,
                        true,
                    );
                    push_button(
                        &mut rows,
                        "stations.lobby.chess-decline".into(),
                        "Decline Chess",
                        "",
                        false,
                        true,
                    );
                }
                ChessInvitation::Sent => {
                    roster.push_str(&format!("\nWaiting for {peer_name} to accept Chess…"));
                    push_button(
                        &mut rows,
                        "stations.lobby.chess-waiting".into(),
                        "Chess invite sent",
                        &format!(
                            "{} · {} · {} vs {peer_name}",
                            chess_side_label(offer.side),
                            chess_seat_label(offer.player),
                            chess_clock_label(offer.time)
                        ),
                        false,
                        false,
                    );
                    push_button(
                        &mut rows,
                        "stations.lobby.chess-cancel".into(),
                        "Cancel Chess invite",
                        "",
                        false,
                        true,
                    );
                }
                ChessInvitation::Accepted(_) => {
                    roster.push_str(&format!("\nStarting Chess with {peer_name}…"));
                    push_button(
                        &mut rows,
                        "stations.lobby.chess-waiting".into(),
                        "Starting Chess…",
                        &format!("Connecting with {peer_name}"),
                        false,
                        false,
                    );
                }
            }
        } else if view.is_host {
            let selection = lobby.selection(view, roms);
            if !view.status.is_empty() {
                roster.push('\n');
                roster.push_str(&view.status);
            } else if let Some(err) = &view.chess.error
                && lobby.mode == LobbyMode::Chess
            {
                roster.push('\n');
                roster.push_str(err);
            } else {
                roster.push_str("\nPick a game below and press Start to launch together.");
            }
            push_choice(
                &mut rows,
                "stations.lobby.mode",
                "Game",
                lobby.mode.label(),
                true,
            );
            let mut chess_resumable = false;
            match lobby.mode {
                LobbyMode::Spacewars => {
                    push_choice(
                        &mut rows,
                        "stations.lobby.p1",
                        "Player 1",
                        &seat_display(&lobby.p1, &view.name, 1),
                        true,
                    );
                    push_choice(
                        &mut rows,
                        "stations.lobby.p2",
                        "Player 2",
                        &seat_display(&lobby.p2, &view.name, 2),
                        true,
                    );
                }
                LobbyMode::ScorchedEarth => {
                    if view.connected_peers.len() > 1 {
                        let tank2 = lobby
                            .scorched_p2
                            .split_once(" · ")
                            .map(|(station, _)| station)
                            .unwrap_or(&lobby.scorched_p2);
                        push_choice(
                            &mut rows,
                            "stations.lobby.scorched-p2",
                            "Tank 2",
                            tank2,
                            true,
                        );
                    }
                }
                LobbyMode::Pizza => {}
                LobbyMode::Nes => {
                    let rom_label = lobby
                        .selected_rom(roms)
                        .map(|rom| rom.name.as_str())
                        .unwrap_or("No cartridges found");
                    push_choice(
                        &mut rows,
                        "stations.lobby.nes-rom",
                        "Cartridge",
                        rom_label,
                        !roms.is_empty(),
                    );
                }
                LobbyMode::Chess => {
                    let two_station_peer = (view.members.len() == 2)
                        .then(|| view.connected_peers.first().map(|(name, _)| name.as_str()))
                        .flatten();
                    if let Some(peer_name) = two_station_peer
                        && let Some(saved) = view.chess.saved.as_deref()
                        && saved.opponent() == peer_name
                        && saved.game().outcome().is_none()
                    {
                        chess_resumable = true;
                        let turn_note = if saved.local() == saved.on_move() {
                            "Your move"
                        } else {
                            "Their move"
                        };
                        push_button(
                            &mut rows,
                            "stations.lobby.chess-resume".into(),
                            "Resume Chess",
                            &format!("Continue vs {peer_name} · {turn_note}"),
                            true,
                            true,
                        );
                    }
                    push_choice(
                        &mut rows,
                        "stations.lobby.chess-side",
                        "Side",
                        chess_side_label(lobby.chess_side),
                        view.members.len() == 2,
                    );
                    push_choice(
                        &mut rows,
                        "stations.lobby.chess-seat",
                        "Seat",
                        chess_seat_label(lobby.chess_seat),
                        view.members.len() == 2,
                    );
                    push_choice(
                        &mut rows,
                        "stations.lobby.chess-clock",
                        "Clock",
                        chess_clock_label(lobby.chess_clock),
                        view.members.len() == 2,
                    );
                }
            }
            let start_enabled = match lobby.mode {
                LobbyMode::Nes => view.members.len() == 2 && lobby.selected_rom(roms).is_some(),
                LobbyMode::Chess => view.members.len() == 2,
                LobbyMode::Spacewars | LobbyMode::ScorchedEarth | LobbyMode::Pizza => true,
            };
            let (start_label, start_detail, start_primary) = match lobby.mode {
                LobbyMode::Chess if view.chess.needs_replacement() => (
                    "Start New Chess".to_owned(),
                    if view.members.len() == 2 {
                        format!("Replaces saved game · {}", selection.summary)
                    } else {
                        selection.summary.clone()
                    },
                    !chess_resumable,
                ),
                _ => (
                    format!("Start {}", lobby.mode.label()),
                    selection.summary.clone(),
                    true,
                ),
            };
            push_button(
                &mut rows,
                "stations.lobby.start".into(),
                &start_label,
                &start_detail,
                start_primary,
                start_enabled,
            );
        } else {
            // Guest view: mirror host's live lobby selection and offer join/rejoin/resume actions.
            if let Some(offer) = &view.remote_offer
                && !window.get_remote_guest_active()
            {
                let dismissed = tracker.is_some_and(|link| link.is_dismissed(offer.session_id));
                if offer.auto_join
                    && window.get_stations_visible()
                    && !window.get_launcher_busy()
                    && !window.get_install_fenced()
                    && !dismissed
                {
                    auto_action = LobbyAutoAction::JoinRemote;
                }
                let my_seats = offer.seats_for_station(&view.name);
                let (action_label, detail, banner) = if !my_seats.is_empty() {
                    let seat_text = my_seats
                        .iter()
                        .map(|s| format!("Player {}", s + 1))
                        .collect::<Vec<_>>()
                        .join(" & ");
                    let screen_note = if my_seats.len() >= 2 {
                        " (shared screen)"
                    } else {
                        ""
                    };
                    let verb = if dismissed { "Rejoin" } else { "Play" };
                    (
                        format!("{verb} {}", offer.scenario_name),
                        format!("Hosted by {} · {seat_text}{screen_note}", offer.host_name),
                        format!(
                            "{} is running {} ({seat_text}{screen_note}). Open Multiplayer to join.",
                            offer.host_name, offer.scenario_name
                        ),
                    )
                } else if offer.scenario_id == "pizza" {
                    let verb = if dismissed { "Rejoin" } else { "Play" };
                    (
                        format!("{verb} {}", offer.scenario_name),
                        format!("Hosted by {} · Shared sandbox", offer.host_name),
                        format!(
                            "{} is running {} (shared sandbox). Open Multiplayer to join.",
                            offer.host_name, offer.scenario_name
                        ),
                    )
                } else {
                    let verb = if dismissed { "Rejoin" } else { "Watch" };
                    (
                        format!("{verb} {}", offer.scenario_name),
                        format!("Hosted by {}", offer.host_name),
                        format!(
                            "{} is running {}. Open Multiplayer to watch.",
                            offer.host_name, offer.scenario_name
                        ),
                    )
                };
                notice = banner;
                roster.push_str(&format!("\nLive game: {} ({detail})", offer.scenario_name));
                push_button(
                    &mut rows,
                    "stations.remote.join".into(),
                    &action_label,
                    &detail,
                    true,
                    true,
                );
            } else {
                let host_picking_chess = view
                    .lobby
                    .as_ref()
                    .is_some_and(|selection| selection.mode == "chess")
                    || view.chess.error.is_some();
                if host_picking_chess
                    && let Some(saved) = view.chess.saved.as_deref()
                    && saved.opponent() == host_name
                    && saved.game().outcome().is_none()
                {
                    let turn_note = if saved.local() == saved.on_move() {
                        "Your move"
                    } else {
                        "Their move"
                    };
                    push_button(
                        &mut rows,
                        "stations.lobby.chess-resume".into(),
                        "Resume Chess",
                        &format!("Continue vs {host_name} · {turn_note}"),
                        true,
                        true,
                    );
                }
                if let Some(selection) = &view.lobby {
                    let mode_name = LobbyMode::from_id(&selection.mode)
                        .map(LobbyMode::label)
                        .unwrap_or(selection.mode.as_str());
                    roster.push_str(&format!("\nWaiting for {host_name} to start {mode_name}…"));
                    push_button(
                        &mut rows,
                        "stations.lobby.waiting".into(),
                        &format!("Game: {mode_name}"),
                        &selection.summary,
                        false,
                        false,
                    );
                } else {
                    roster.push_str(&format!("\nWaiting for {host_name} to choose a game…"));
                    push_button(
                        &mut rows,
                        "stations.lobby.waiting".into(),
                        &format!("Waiting for {host_name}…"),
                        "Host picks the game",
                        false,
                        false,
                    );
                }
            }
        }

        if let Some(peer) = peer.filter(|p| p.invited) {
            notice = format!(
                "{} is waiting for NES. Open Multiplayer to join.",
                peer.name
            );
            status.push_str(&format!("\n{notice}"));
            let matched = peer
                .offered_cart
                .and_then(|offered| roms.iter().find(|rom| rom.identity == Some(offered)));
            let (label, detail) = match matched {
                Some(rom) => ("Join NES", format!("{} · Ready", rom.name)),
                None => (
                    "Open NES Library",
                    format!("Pick matching cartridge for {}", peer.name),
                ),
            };
            push_button(
                &mut rows,
                "stations.lobby.join-nes".into(),
                label,
                &detail,
                true,
                true,
            );
        }
        push_button(
            &mut rows,
            "stations.leave".into(),
            "Leave room",
            "",
            false,
            true,
        );
    } else if view.waiting {
        status = "Waiting for the other station…".into();
        roster = status.clone();
        push_button(
            &mut rows,
            "stations.cancel".into(),
            "Cancel request",
            "",
            false,
            true,
        );
    } else {
        roster = if view.stations.is_empty() {
            if status.is_empty() {
                "Open Multiplayer on another cabinet on this network to connect.".into()
            } else {
                status.clone()
            }
        } else {
            "Nearby stations · Select one to connect:".into()
        };
        for (station, saved) in &view.stations {
            push_button(
                &mut rows,
                join_id(station),
                &station.name,
                if *saved {
                    "Saved · Ask to join"
                } else {
                    "Nearby · Ask to join"
                },
                false,
                true,
            );
        }
    }
    push_button(&mut rows, "stations.back".into(), "Back", "", false, true);

    let launcher_label = if view.request.is_some() {
        "Multiplayer · !".to_owned()
    } else if !view.members.is_empty() {
        format!("Multiplayer · {}", view.members.len())
    } else {
        "Multiplayer".to_owned()
    };
    let launcher_highlight = view.request.is_some() || !view.members.is_empty();

    window.set_stations_active(window.get_stations_visible() || !view.members.is_empty());
    window.set_stations_notice(notice.into());
    window.set_stations_chess_notice(chess_notice);
    window.set_stations_name(view.name.clone().into());
    window.set_stations_subtitle(subtitle.into());
    window.set_stations_roster(roster.into());
    window.set_stations_status(status.into());
    window.set_stations_launcher_label(launcher_label.into());
    window.set_stations_launcher_highlight(launcher_highlight);

    let previous = window
        .get_stations_rows()
        .row_data(window.get_stations_focus_index() as usize);
    let focus = rows
        .iter()
        .position(|r| previous.as_ref().is_some_and(|p| p.id == r.id))
        .unwrap_or(0);
    window.set_stations_rows(ModelRc::new(VecModel::from(rows)));
    window.set_stations_focus_index(focus as i32);
    auto_action
}

pub(crate) fn install(
    window: &MainWindow,
    dir: PathBuf,
    link: Link,
    rom_catalog: SharedNesRomCatalog,
) {
    let lobby = Rc::new(RefCell::new(LobbyState::default()));

    let weak = window.as_weak();
    window.on_stations_open(move || {
        if let Some(w) = weak.upgrade() {
            w.set_sound_focus_index(10);
            w.set_stations_visible(true);
        }
    });

    let weak = window.as_weak();
    window.on_stations_open_from_launcher(move || {
        if let Some(w) = weak.upgrade() {
            w.set_launcher_focus_index(10);
            w.set_sound_visible(false);
            w.set_stations_visible(true);
        }
    });

    let worker = link.0.clone();
    let tracker = link.clone();
    let lobby_adjust = Rc::clone(&lobby);
    let roms_adjust = Rc::clone(&rom_catalog);
    let weak = window.as_weak();
    window.on_stations_adjust(move |id, delta| {
        let Some(w) = weak.upgrade() else { return };
        if !w.get_stations_visible() || w.get_install_fenced() {
            return;
        }
        let session = worker.borrow();
        let Some(worker_ref) = session.as_ref() else {
            return;
        };
        let view = worker_ref.snapshot();
        let roms = supported_roms(&roms_adjust);
        let mut lobby_mut = lobby_adjust.borrow_mut();
        if lobby_mut.adjust(id.as_str(), delta, &view, &roms) {
            let _ = publish_inner(
                &w,
                &view,
                &mut lobby_mut,
                &roms,
                Some(&tracker),
                Some(worker_ref),
            );
        }
    });

    let worker = link.0.clone();
    let tracker = link.clone();
    let lobby_cmd = Rc::clone(&lobby);
    let roms_cmd = Rc::clone(&rom_catalog);
    let weak = window.as_weak();
    window.on_stations_command(move |id| {
        let Some(w) = weak.upgrade() else { return };
        if !w.get_stations_visible() || w.get_install_fenced() {
            return;
        }
        if id == "stations.back" {
            w.set_stations_visible(false);
            return;
        }
        if id == "stations.remote.join" {
            tracker.clear_dismissed_remote_session();
            w.invoke_stations_watch_remote();
            return;
        }
        let session = worker.borrow();
        let Some(worker_ref) = session.as_ref() else {
            return;
        };
        let view = worker_ref.snapshot();
        let roms = supported_roms(&roms_cmd);
        if id == "stations.lobby.mode"
            || id == "stations.lobby.p1"
            || id == "stations.lobby.p2"
            || id == "stations.lobby.scorched-p2"
            || id == "stations.lobby.nes-rom"
            || id == "stations.lobby.chess-side"
            || id == "stations.lobby.chess-seat"
            || id == "stations.lobby.chess-clock"
            || id == "stations.lobby.chess-guest-seat"
        {
            let mut lobby_mut = lobby_cmd.borrow_mut();
            if lobby_mut.adjust(id.as_str(), 1, &view, &roms) {
                let _ = publish_inner(
                    &w,
                    &view,
                    &mut lobby_mut,
                    &roms,
                    Some(&tracker),
                    Some(worker_ref),
                );
            }
            return;
        }
        if id == "stations.lobby.start" && view.is_host && !view.members.is_empty() {
            let lobby_ref = lobby_cmd.borrow();
            match lobby_ref.mode {
                LobbyMode::Spacewars => {
                    let p1 = lobby_ref.p1.clone();
                    let p2 = lobby_ref.p2.clone();
                    drop(lobby_ref);
                    drop(session);
                    w.invoke_stations_lobby_start(
                        "spacewars".into(),
                        p1.into(),
                        p2.into(),
                        "".into(),
                    );
                }
                LobbyMode::ScorchedEarth => {
                    let p2 = lobby_ref.scorched_p2.clone();
                    drop(lobby_ref);
                    drop(session);
                    w.invoke_stations_lobby_start(
                        "scorched-earth".into(),
                        "".into(),
                        p2.into(),
                        "".into(),
                    );
                }
                LobbyMode::Pizza => {
                    drop(lobby_ref);
                    drop(session);
                    w.invoke_stations_lobby_start("pizza".into(), "".into(), "".into(), "".into());
                }
                LobbyMode::Nes => {
                    if view.members.len() == 2
                        && let Some(rom) = lobby_ref.selected_rom(&roms)
                    {
                        let rom_id = rom.id.clone();
                        drop(lobby_ref);
                        drop(session);
                        w.invoke_stations_lobby_start(
                            "nes".into(),
                            "".into(),
                            "".into(),
                            rom_id.into(),
                        );
                    }
                }
                LobbyMode::Chess => {
                    if view.members.len() == 2
                        && let Some((opponent, _)) = view.connected_peers.first()
                    {
                        let opponent = opponent.clone();
                        let saved_id = view.chess.saved.as_ref().map(|m| m.tip().game);
                        drop(lobby_ref);
                        let offer = lobby_cmd.borrow_mut().next_chess_offer(saved_id);
                        if let Some(cmd_id) =
                            worker_ref.submit(Command::Chess(ChessCommand::Invite {
                                opponent,
                                offer,
                                replace: true,
                            }))
                        {
                            tracker.set_pending_chess_game(offer.game, cmd_id);
                        }
                    }
                }
            }
            return;
        }
        if id == "stations.lobby.chess-accept"
            && let Some((_, offer, ChessInvitation::Received)) = &view.chess.invitation
        {
            let player = lobby_cmd.borrow().chess_guest_seat;
            if let Some(cmd_id) = worker_ref.submit(Command::Chess(ChessCommand::Accept {
                request: view.chess.request,
                player,
                replace: true,
            })) {
                tracker.set_pending_chess_game(offer.game, cmd_id);
            }
            return;
        }
        if (id == "stations.lobby.chess-decline" || id == "stations.lobby.chess-cancel")
            && view.chess.invitation.is_some()
        {
            tracker.clear_pending_chess();
            worker_ref.send(Command::Chess(ChessCommand::Decline {
                request: view.chess.request,
            }));
            return;
        }
        if id == "stations.lobby.chess-resume"
            && let Some(saved) = view.chess.saved.as_deref()
            && saved.game().outcome().is_none()
        {
            let game = saved.tip().game;
            if let Some(cmd_id) = worker_ref.submit(Command::Chess(ChessCommand::Resume { game })) {
                tracker.set_pending_chess_game(game, cmd_id);
            }
            return;
        }
        if id == "stations.lobby.join-nes"
            && let Some(peer) = view.nes.as_ref().filter(|p| p.invited)
        {
            let matched = peer
                .offered_cart
                .and_then(|offered| roms.iter().find(|rom| rom.identity == Some(offered)))
                .map(|rom| rom.id.clone())
                .unwrap_or_default();
            drop(session);
            w.invoke_stations_lobby_start("nes".into(), "".into(), "".into(), matched.into());
            return;
        }
        if let Some((request, _)) = view.request {
            if id.as_str() == format!("stations.accept.{request}")
                || id.as_str() == format!("stations.decline.{request}")
            {
                worker_ref.send(Command::Decide(request, id.starts_with("stations.accept.")));
            }
        } else if (id == "stations.leave" && !view.members.is_empty())
            || (id == "stations.cancel" && view.waiting)
        {
            worker_ref.send(Command::Leave);
        } else if let Some((station, _)) = view
            .stations
            .into_iter()
            .find(|(s, _)| id.as_str() == join_id(s))
        {
            worker_ref.send(Command::Join(station));
        }
    });

    let worker = link.0.clone();
    let tracker = link.clone();
    let lobby_poll = Rc::clone(&lobby);
    let roms_poll = Rc::clone(&rom_catalog);
    let weak = window.as_weak();
    let timer = Rc::new(Timer::default());
    window.on_stations_visibility_changed(move || {
        let Some(w) = weak.upgrade() else { return };
        let visible = w.get_stations_visible();
        if visible {
            let _ = roms_poll.borrow_mut().refresh();
            if w.get_launcher_visible() {
                w.set_remote_notice("".into());
            }
        }
        if visible && worker.borrow().as_ref().is_none_or(Worker::stopped) {
            *worker.borrow_mut() = Some(Worker::start(dir.clone()));
        }
        let view = {
            let session = worker.borrow();
            let Some(worker_ref) = session.as_ref() else {
                return;
            };
            worker_ref.show(visible);
            let view = worker_ref.snapshot();
            let roms = supported_roms(&roms_poll);
            let mut lobby_mut = lobby_poll.borrow_mut();
            let auto_action = publish_inner(
                &w,
                &view,
                &mut lobby_mut,
                &roms,
                Some(&tracker),
                Some(worker_ref),
            );
            drop(lobby_mut);
            drop(session);
            match auto_action {
                LobbyAutoAction::JoinRemote => {
                    w.set_lobby_return_active(true);
                    w.invoke_stations_watch_remote();
                }
                LobbyAutoAction::OpenChess => {
                    w.invoke_stations_lobby_start("chess".into(), "".into(), "".into(), "".into());
                }
                LobbyAutoAction::None => {}
            }
            view
        };
        let mut last = view;
        let mut last_remote_guest = w.get_remote_guest_active();
        let mut last_visible = w.get_stations_visible();
        let session = worker.clone();
        let tracker_tick = tracker.clone();
        let lobby_tick = Rc::clone(&lobby_poll);
        let roms_tick = Rc::clone(&roms_poll);
        let weak = w.as_weak();
        let stop = Rc::downgrade(&timer);
        timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
            let Some(w) = weak.upgrade() else { return };
            let auto_action = {
                let mut session_mut = session.borrow_mut();
                let Some(worker_ref) = session_mut.as_ref() else {
                    return;
                };
                let view = worker_ref.snapshot();
                let remote_guest = w.get_remote_guest_active();
                let now_visible = w.get_stations_visible();
                let mut trigger_auto_action = LobbyAutoAction::None;
                if view != last || remote_guest != last_remote_guest || now_visible != last_visible
                {
                    let roms = supported_roms(&roms_tick);
                    let mut lobby_mut = lobby_tick.borrow_mut();
                    trigger_auto_action = publish_inner(
                        &w,
                        &view,
                        &mut lobby_mut,
                        &roms,
                        Some(&tracker_tick),
                        Some(worker_ref),
                    );
                    last = view;
                    last_remote_guest = remote_guest;
                    last_visible = now_visible;
                }
                if worker_ref.stopped() && !w.get_stations_visible() {
                    session_mut.take();
                    if let Some(timer) = stop.upgrade() {
                        timer.stop();
                    }
                }
                trigger_auto_action
            };
            match auto_action {
                LobbyAutoAction::JoinRemote => {
                    w.set_lobby_return_active(true);
                    w.invoke_stations_watch_remote();
                }
                LobbyAutoAction::OpenChess => {
                    w.invoke_stations_lobby_start("chess".into(), "".into(), "".into(), "".into());
                }
                LobbyAutoAction::None => {}
            }
        });
    });
}

pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    if !window.get_stations_visible() {
        return Vec::new();
    }
    let mut controls: Vec<_> = window
        .get_stations_rows()
        .iter()
        .map(|row| {
            UiControl::new(row.id.to_string(), row.label.to_string(), row.enabled)
                .with_value(row.detail.to_string())
        })
        .collect();
    for row in window.get_stations_rows().iter() {
        if row.choice {
            controls.push(
                UiControl::new(format!("{}.previous", row.id), "‹", row.enabled)
                    .with_value(row.detail.to_string()),
            );
            controls.push(
                UiControl::new(format!("{}.next", row.id), "›", row.enabled)
                    .with_value(row.detail.to_string()),
            );
        }
    }
    controls.push(
        UiControl::new("stations.status", "Session", false)
            .with_value(window.get_stations_status().to_string()),
    );
    controls.push(
        UiControl::new("stations.name", "This station", false)
            .with_value(window.get_stations_name().to_string()),
    );
    controls.push(
        UiControl::new("stations.roster", "Players", false)
            .with_value(window.get_stations_roster().to_string()),
    );
    controls
}

pub(crate) fn handle_action(window: &MainWindow, action: UiAction) {
    let rows = window.get_stations_rows();
    let index = window.get_stations_focus_index();
    match action {
        UiAction::Up | UiAction::Down if rows.row_count() > 0 => {
            let delta = if action == UiAction::Up { -1 } else { 1 };
            window.set_stations_focus_index((index + delta).rem_euclid(rows.row_count() as i32));
        }
        UiAction::Left | UiAction::Right => {
            if let Some(row) = rows.row_data(index as usize)
                && row.choice
                && row.enabled
            {
                let delta = if action == UiAction::Left { -1 } else { 1 };
                window.invoke_stations_adjust(row.id, delta);
            }
        }
        UiAction::Confirm => {
            if let Some(row) = rows.row_data(index as usize)
                && row.enabled
            {
                window.invoke_stations_command(row.id);
            }
        }
        UiAction::Start => {
            for row in rows.iter() {
                if (row.id == "stations.lobby.start"
                    || row.id == "stations.remote.join"
                    || row.id == "stations.lobby.join-nes"
                    || row.id == "stations.lobby.chess-resume"
                    || (row.id == "stations.lobby.chess-accept" && row.label == "Join Chess"))
                    && row.enabled
                {
                    window.invoke_stations_command(row.id);
                    break;
                }
            }
        }
        UiAction::Back => window.set_stations_visible(false),
        _ => {}
    }
}
