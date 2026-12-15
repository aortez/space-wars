use crate::{
    MainWindow, NetworkRow, SharedNesRomCatalog,
    match_world::fresh_seed,
    stations::{
        Command, LobbySelection, Station, View, Worker,
        chess::{Command as ChessCommand, Invitation as ChessInvitation, Offer as ChessOffer},
    },
};
use engine_chess_save::station::{Preset as ChessPreset, Seat as ChessSeat, Side as ChessSide};
use engine_common::SpacewarsMatchMode;
use scenario_spacewars::MAX_SPACEWARS_SEATS;
use sha2::{Digest, Sha256};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use spacewars_control::{UiAction, UiControl};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

const SPACEWARS_BOT_CHOICES: &[&str] = &[
    "value v13",
    "recovery v1",
    "mission v12",
    "planner bot",
    "legacy bot",
];
const SPACEWARS_GUEST_PILOT_CHOICES: &[&str] = &[
    "human",
    "value v13",
    "recovery v1",
    "mission v12",
    "planner bot",
    "legacy bot",
];
const SPACEWARS_DEFAULT_EXTRA_BOT: &str = "value v13";
const SPACEWARS_TEAM_PAIRINGS: [(&str, [u8; MAX_SPACEWARS_SEATS]); 3] = [
    ("P1 & P2 vs P3 & P4", [1, 1, 2, 2]),
    ("P1 & P3 vs P2 & P4", [1, 2, 1, 2]),
    ("P1 & P4 vs P2 & P3", [1, 2, 2, 1]),
];

/// Typed launch payload handed from the Multiplayer Lobby into `Launcher::start_from_lobby`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LobbyLaunch {
    Spacewars {
        mode: SpacewarsMatchMode,
        seats: [String; MAX_SPACEWARS_SEATS],
        sides: [u8; MAX_SPACEWARS_SEATS],
    },
    ScorchedEarth {
        p2: String,
    },
    Pizza,
    Nes {
        rom_id: String,
    },
    Chess,
}

impl LobbyLaunch {
    pub(crate) fn scenario_id(&self) -> &'static str {
        match self {
            Self::Spacewars { .. } => "spacewars",
            Self::ScorchedEarth { .. } => "scorched-earth",
            Self::Pizza => "pizza",
            Self::Nes { .. } => "nes",
            Self::Chess => "chess",
        }
    }
}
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
    spacewars_mode: SpacewarsMatchMode,
    spacewars_mode_pinned: bool,
    spacewars_teams: usize,
    seats: [String; MAX_SPACEWARS_SEATS],
    spacewars_guest_pilot: String,
    last_sent_guest_pilot: Option<String>,
    scorched_p2: String,
    nes_rom_id: Option<String>,
    chess_side: ChessSide,
    chess_seat: ChessSeat,
    chess_guest_seat: ChessSeat,
    chess_clock: ChessPreset,
    chess_seed: u64,
    known_guest_count: usize,
    last_broadcast: Option<LobbySelection>,
}

impl Default for LobbyState {
    fn default() -> Self {
        Self {
            mode: LobbyMode::default(),
            spacewars_mode: SpacewarsMatchMode::OneVsOne,
            spacewars_mode_pinned: false,
            spacewars_teams: 0,
            seats: [
                "human".into(),
                "human".into(),
                SPACEWARS_DEFAULT_EXTRA_BOT.into(),
                SPACEWARS_DEFAULT_EXTRA_BOT.into(),
            ],
            spacewars_guest_pilot: "human".into(),
            last_sent_guest_pilot: None,
            scorched_p2: String::new(),
            nes_rom_id: None,
            chess_side: ChessSide::White,
            chess_seat: ChessSeat::Human,
            chess_guest_seat: ChessSeat::Human,
            chess_clock: ChessPreset::Off,
            chess_seed: 1,
            known_guest_count: 0,
            last_broadcast: None,
        }
    }
}

impl LobbyState {
    fn spacewars_seat_count(&self) -> usize {
        match self.spacewars_mode {
            SpacewarsMatchMode::OneVsOne => 2,
            SpacewarsMatchMode::ThreePlayerFfa => 3,
            SpacewarsMatchMode::TwoVsTwo | SpacewarsMatchMode::FourPlayerFfa => 4,
        }
    }

    fn spacewars_sides(&self) -> [u8; MAX_SPACEWARS_SEATS] {
        match self.spacewars_mode {
            SpacewarsMatchMode::TwoVsTwo => {
                SPACEWARS_TEAM_PAIRINGS[self.spacewars_teams % SPACEWARS_TEAM_PAIRINGS.len()].1
            }
            SpacewarsMatchMode::OneVsOne
            | SpacewarsMatchMode::ThreePlayerFfa
            | SpacewarsMatchMode::FourPlayerFfa => [1, 2, 3, 4],
        }
    }

    fn spacewars_teams_label(&self) -> &'static str {
        SPACEWARS_TEAM_PAIRINGS[self.spacewars_teams % SPACEWARS_TEAM_PAIRINGS.len()].0
    }

    fn normalize_spacewars_seats(&mut self, guests: &[String], guest_pilots: &[(String, String)]) {
        let active = self.spacewars_seat_count();
        for seat in 0..MAX_SPACEWARS_SEATS {
            let valid = spacewars_seat_choices_for(seat, guests, guest_pilots, &self.seats, active);
            if !valid.iter().any(|choice| choice == &self.seats[seat]) {
                self.seats[seat] = if seat == 0 {
                    "human".into()
                } else {
                    guests
                        .iter()
                        .map(|g| guest_primary_seat(g, guest_pilots))
                        .find(|candidate| {
                            valid.iter().any(|choice| choice == candidate)
                                && !self.seats[..seat].iter().any(|used| used == candidate)
                        })
                        .unwrap_or_else(|| {
                            if seat < 2 {
                                "human".into()
                            } else {
                                SPACEWARS_DEFAULT_EXTRA_BOT.into()
                            }
                        })
                };
            }
        }
    }

    fn sync_with_view(&mut self, view: &View, roms: &[LobbyRom]) {
        if view.members.is_empty() || view.is_host {
            self.spacewars_guest_pilot = "human".into();
            self.last_sent_guest_pilot = None;
        }
        let guests: Vec<String> = if view.is_host {
            view.connected_peers
                .iter()
                .map(|(name, _)| name.clone())
                .collect()
        } else {
            Vec::new()
        };
        if guests.is_empty() {
            self.known_guest_count = 0;
            self.spacewars_mode = SpacewarsMatchMode::OneVsOne;
            self.spacewars_mode_pinned = false;
            self.spacewars_teams = 0;
            self.seats = [
                "human".into(),
                "human".into(),
                SPACEWARS_DEFAULT_EXTRA_BOT.into(),
                SPACEWARS_DEFAULT_EXTRA_BOT.into(),
            ];
            self.scorched_p2.clear();
            self.last_broadcast = None;
            return;
        }
        let default_guest_seat = guest_primary_seat(&guests[0], &view.guest_pilots);
        if self.known_guest_count == 0 {
            self.seats[0] = "human".into();
            self.seats[1] = default_guest_seat.clone();
            self.seats[2] = guests
                .get(1)
                .map(|g| guest_primary_seat(g, &view.guest_pilots))
                .unwrap_or_else(|| SPACEWARS_DEFAULT_EXTRA_BOT.into());
            self.seats[3] = SPACEWARS_DEFAULT_EXTRA_BOT.into();
            if guests.len() >= 2 && !self.spacewars_mode_pinned {
                self.spacewars_mode = SpacewarsMatchMode::ThreePlayerFfa;
            }
            self.scorched_p2 = format!("{} · P1", guests[0]);
        } else if self.known_guest_count == 1 && guests.len() >= 2 {
            if !self.spacewars_mode_pinned && self.spacewars_mode == SpacewarsMatchMode::OneVsOne {
                self.spacewars_mode = SpacewarsMatchMode::ThreePlayerFfa;
            }
            let second_guest_seat = guest_primary_seat(&guests[1], &view.guest_pilots);
            if !self.seats[2].contains(" · ")
                && !self.seats[..2].iter().any(|s| s == &second_guest_seat)
            {
                self.seats[2] = second_guest_seat;
            }
        } else if self.known_guest_count >= 2 && guests.len() == 1 {
            if !self.spacewars_mode_pinned
                && self.spacewars_mode == SpacewarsMatchMode::ThreePlayerFfa
            {
                self.spacewars_mode = SpacewarsMatchMode::OneVsOne;
            }
        }
        self.known_guest_count = guests.len();
        // Follow each connected guest's chosen pilot (Human vs bot) automatically on its primary seat.
        for seat in &mut self.seats {
            if let Some((station, suffix)) = seat.split_once(" · ")
                && suffix != "P2"
                && guests.iter().any(|g| g == station)
            {
                *seat = guest_primary_seat(station, &view.guest_pilots);
            }
        }
        self.normalize_spacewars_seats(&guests, &view.guest_pilots);

        let scorched_choices: Vec<String> = guests.iter().map(|g| format!("{g} · P1")).collect();
        if !scorched_choices
            .iter()
            .any(|choice| choice == &self.scorched_p2)
        {
            self.scorched_p2 = format!("{} · P1", guests[0]);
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
            LobbyMode::Spacewars => match self.spacewars_mode {
                SpacewarsMatchMode::OneVsOne => format!(
                    "P1 {} · P2 {}",
                    seat_short_display(&self.seats[0], host),
                    seat_short_display(&self.seats[1], host),
                ),
                SpacewarsMatchMode::ThreePlayerFfa => format!(
                    "3P FFA · P1 {} · P2 {} · P3 {}",
                    seat_short_display(&self.seats[0], host),
                    seat_short_display(&self.seats[1], host),
                    seat_short_display(&self.seats[2], host),
                ),
                SpacewarsMatchMode::FourPlayerFfa => format!(
                    "4P FFA · P1 {} · P2 {} · P3 {} · P4 {}",
                    seat_short_display(&self.seats[0], host),
                    seat_short_display(&self.seats[1], host),
                    seat_short_display(&self.seats[2], host),
                    seat_short_display(&self.seats[3], host),
                ),
                SpacewarsMatchMode::TwoVsTwo => {
                    let sides = self.spacewars_sides();
                    let team = |side: u8| -> String {
                        (0..MAX_SPACEWARS_SEATS)
                            .filter(|&s| sides[s] == side)
                            .map(|s| seat_short_display(&self.seats[s], host))
                            .collect::<Vec<_>>()
                            .join(" + ")
                    };
                    format!("2v2 · T1 {} vs T2 {}", team(1), team(2))
                }
            },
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
        let summary = truncate_lobby_summary(summary);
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
        if id == "stations.lobby.guest-pilot" && !view.is_host && !view.members.is_empty() {
            let choices: Vec<String> = SPACEWARS_GUEST_PILOT_CHOICES
                .iter()
                .map(|&s| s.to_owned())
                .collect();
            self.spacewars_guest_pilot = cycle_value(&self.spacewars_guest_pilot, &choices, delta);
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
            "stations.lobby.spacewars-mode" => {
                self.spacewars_mode =
                    cycle_enum(self.spacewars_mode, &SpacewarsMatchMode::ALL, delta);
                self.spacewars_mode_pinned = true;
                self.normalize_spacewars_seats(&guests, &view.guest_pilots);
                true
            }
            "stations.lobby.spacewars-teams"
                if self.spacewars_mode == SpacewarsMatchMode::TwoVsTwo =>
            {
                let len = SPACEWARS_TEAM_PAIRINGS.len() as i32;
                self.spacewars_teams =
                    (self.spacewars_teams as i32 + delta).rem_euclid(len) as usize;
                true
            }
            "stations.lobby.p1" | "stations.lobby.p2" | "stations.lobby.p3"
            | "stations.lobby.p4" => {
                let seat = match id {
                    "stations.lobby.p1" => 0,
                    "stations.lobby.p2" => 1,
                    "stations.lobby.p3" => 2,
                    _ => 3,
                };
                let active = self.spacewars_seat_count();
                if seat >= active {
                    return false;
                }
                let choices = spacewars_seat_choices_for(
                    seat,
                    &guests,
                    &view.guest_pilots,
                    &self.seats,
                    active,
                );
                self.seats[seat] = cycle_value(&self.seats[seat], &choices, delta);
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

fn spacewars_bot_label(raw: &str) -> Option<&'static str> {
    match raw {
        "value v13" => Some("Value v13"),
        "recovery v1" => Some("Recovery v1"),
        "mission v12" => Some("Mission v12"),
        "planner bot" => Some("Planner bot"),
        "legacy bot" => Some("Legacy bot"),
        _ => None,
    }
}

fn guest_pilot_display(raw: &str) -> &'static str {
    if raw == "human" {
        "Human"
    } else {
        spacewars_bot_label(raw).unwrap_or("Human")
    }
}

fn guest_primary_seat(guest: &str, guest_pilots: &[(String, String)]) -> String {
    if let Some((_, pilot)) = guest_pilots.iter().find(|(name, _)| name == guest)
        && let Some(bot_label) = spacewars_bot_label(pilot)
    {
        format!("{guest} · {bot_label}")
    } else {
        format!("{guest} · P1")
    }
}

fn truncate_lobby_summary(summary: String) -> String {
    if summary.len() <= 160 {
        return summary;
    }
    let mut end = 0;
    for (idx, ch) in summary.char_indices() {
        let next = idx + ch.len_utf8();
        if next > 157 {
            break;
        }
        end = next;
    }
    format!("{}…", summary[..end].trim_end())
}

fn spacewars_seat_choices_for(
    seat: usize,
    guests: &[String],
    guest_pilots: &[(String, String)],
    current: &[String; MAX_SPACEWARS_SEATS],
    active_seats: usize,
) -> Vec<String> {
    let mut choices = Vec::with_capacity(1 + guests.len() * 2 + SPACEWARS_BOT_CHOICES.len());
    if seat < 2 {
        choices.push("human".into());
    }
    for guest in guests {
        for label in [
            guest_primary_seat(guest, guest_pilots),
            format!("{guest} · P2"),
        ] {
            let taken_elsewhere = (0..active_seats)
                .filter(|&other| other != seat)
                .any(|other| current[other] == label);
            if !taken_elsewhere {
                choices.push(label);
            }
        }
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
        "value v13" => "Value v13".into(),
        "recovery v1" => "Recovery v1".into(),
        "mission v12" => "Mission v12".into(),
        "planner bot" => "Planner bot".into(),
        "legacy bot" => "Legacy bot".into(),
        other => other.to_owned(),
    }
}

fn seat_short_display(raw: &str, host_name: &str) -> String {
    match raw {
        "human" => host_name.to_owned(),
        "value v13" => "Value v13".into(),
        "recovery v1" => "Recovery v1".into(),
        "mission v12" => "Mission v12".into(),
        "planner bot" => "Planner bot".into(),
        "legacy bot" => "Legacy bot".into(),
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
    pending_launch: Option<LobbyLaunch>,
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

    pub(crate) fn queue_lobby_launch(&self, request: LobbyLaunch) {
        self.1.borrow_mut().pending_launch = Some(request);
    }

    pub(crate) fn take_lobby_launch(&self) -> Option<LobbyLaunch> {
        self.1.borrow_mut().pending_launch.take()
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

#[cfg(test)]
pub(crate) fn publish_spacewars_lobby(
    window: &MainWindow,
    view: &View,
    mode: SpacewarsMatchMode,
    teams: usize,
) {
    let mut lobby = LobbyState::default();
    lobby.sync_with_view(view, &[]);
    lobby.spacewars_mode = mode;
    lobby.spacewars_mode_pinned = true;
    lobby.spacewars_teams = teams;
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
        if let Some((station, _)) = current.split_once(" · ")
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
    } else if !view.is_host
        && !view.members.is_empty()
        && lobby.last_sent_guest_pilot.as_deref() != Some(lobby.spacewars_guest_pilot.as_str())
    {
        if let Some(worker) = worker {
            worker.set_lobby_pilot(lobby.spacewars_guest_pilot.clone());
        }
        lobby.last_sent_guest_pilot = Some(lobby.spacewars_guest_pilot.clone());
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
                        "stations.lobby.spacewars-mode",
                        "Format",
                        lobby.spacewars_mode.label(),
                        true,
                    );
                    let team_mode = lobby.spacewars_mode == SpacewarsMatchMode::TwoVsTwo;
                    if team_mode {
                        push_choice(
                            &mut rows,
                            "stations.lobby.spacewars-teams",
                            "Teams",
                            lobby.spacewars_teams_label(),
                            true,
                        );
                    }
                    let seat_count = lobby.spacewars_seat_count();
                    let sides = lobby.spacewars_sides();
                    for seat in 0..seat_count {
                        let id = match seat {
                            0 => "stations.lobby.p1",
                            1 => "stations.lobby.p2",
                            2 => "stations.lobby.p3",
                            _ => "stations.lobby.p4",
                        };
                        let label = if team_mode {
                            format!("Player {} · T{}", seat + 1, sides[seat])
                        } else {
                            format!("Player {}", seat + 1)
                        };
                        push_choice(
                            &mut rows,
                            id,
                            &label,
                            &seat_display(&lobby.seats[seat], &view.name, (seat + 1) as u8),
                            true,
                        );
                    }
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
                let my_bot_seats = offer.bot_seats_for_station(&view.name);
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
                } else if !my_bot_seats.is_empty() {
                    let bot_text = my_bot_seats
                        .iter()
                        .map(|(s, bot)| format!("Player {} · {bot}", s + 1))
                        .collect::<Vec<_>>()
                        .join(" & ");
                    let verb = if dismissed { "Rejoin" } else { "Watch" };
                    (
                        format!("{verb} {}", offer.scenario_name),
                        format!("Hosted by {} · {bot_text}", offer.host_name),
                        format!(
                            "{} is running {} ({bot_text}). Open Multiplayer to watch.",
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
                    if selection.mode == "spacewars" {
                        push_choice(
                            &mut rows,
                            "stations.lobby.guest-pilot",
                            "Your pilot",
                            guest_pilot_display(&lobby.spacewars_guest_pilot),
                            true,
                        );
                    }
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
            || id == "stations.lobby.spacewars-mode"
            || id == "stations.lobby.spacewars-teams"
            || id == "stations.lobby.p1"
            || id == "stations.lobby.p2"
            || id == "stations.lobby.p3"
            || id == "stations.lobby.p4"
            || id == "stations.lobby.scorched-p2"
            || id == "stations.lobby.nes-rom"
            || id == "stations.lobby.chess-side"
            || id == "stations.lobby.chess-seat"
            || id == "stations.lobby.chess-clock"
            || id == "stations.lobby.chess-guest-seat"
            || id == "stations.lobby.guest-pilot"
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
                    let request = LobbyLaunch::Spacewars {
                        mode: lobby_ref.spacewars_mode,
                        seats: lobby_ref.seats.clone(),
                        sides: lobby_ref.spacewars_sides(),
                    };
                    drop(lobby_ref);
                    drop(session);
                    tracker.queue_lobby_launch(request);
                    w.invoke_stations_lobby_start();
                }
                LobbyMode::ScorchedEarth => {
                    let p2 = lobby_ref.scorched_p2.clone();
                    drop(lobby_ref);
                    drop(session);
                    tracker.queue_lobby_launch(LobbyLaunch::ScorchedEarth { p2 });
                    w.invoke_stations_lobby_start();
                }
                LobbyMode::Pizza => {
                    drop(lobby_ref);
                    drop(session);
                    tracker.queue_lobby_launch(LobbyLaunch::Pizza);
                    w.invoke_stations_lobby_start();
                }
                LobbyMode::Nes => {
                    if view.members.len() == 2
                        && let Some(rom) = lobby_ref.selected_rom(&roms)
                    {
                        let rom_id = rom.id.clone();
                        drop(lobby_ref);
                        drop(session);
                        tracker.queue_lobby_launch(LobbyLaunch::Nes { rom_id });
                        w.invoke_stations_lobby_start();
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
            tracker.queue_lobby_launch(LobbyLaunch::Nes { rom_id: matched });
            w.invoke_stations_lobby_start();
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
                    tracker.queue_lobby_launch(LobbyLaunch::Chess);
                    w.invoke_stations_lobby_start();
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
                    tracker_tick.queue_lobby_launch(LobbyLaunch::Chess);
                    w.invoke_stations_lobby_start();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    fn host_view(guests: &[&str]) -> View {
        let mut members = vec!["sw-picade-3".to_owned()];
        members.extend(guests.iter().map(|&g| g.to_owned()));
        View {
            name: "sw-picade-3".into(),
            members,
            is_host: true,
            connected_peers: guests
                .iter()
                .map(|&g| (g.to_owned(), IpAddr::V4(Ipv4Addr::LOCALHOST)))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn spacewars_lobby_supports_two_to_four_seats_teams_dedup_and_three_station_auto_mode() {
        let mut lobby = LobbyState::default();

        // 2 stations default to 1v1 with Host P1 vs Guest 1 P1.
        let two_station = host_view(&["sw-picade"]);
        lobby.sync_with_view(&two_station, &[]);
        assert_eq!(lobby.spacewars_mode, SpacewarsMatchMode::OneVsOne);
        assert_eq!(lobby.spacewars_seat_count(), 2);
        assert_eq!(lobby.seats[0], "human");
        assert_eq!(lobby.seats[1], "sw-picade · P1");
        assert_eq!(
            lobby.selection(&two_station, &[]).summary,
            "P1 sw-picade-3 · P2 sw-picade"
        );

        // A second guest joining auto-upgrades unpinned 1v1 -> 3P FFA and seats them in P3.
        let three_station = host_view(&["sw-picade", "sw-picade-2"]);
        lobby.sync_with_view(&three_station, &[]);
        assert_eq!(lobby.spacewars_mode, SpacewarsMatchMode::ThreePlayerFfa);
        assert_eq!(lobby.spacewars_seat_count(), 3);
        assert_eq!(lobby.seats[0], "human");
        assert_eq!(lobby.seats[1], "sw-picade · P1");
        assert_eq!(lobby.seats[2], "sw-picade-2 · P1");
        assert_eq!(
            lobby.selection(&three_station, &[]).summary,
            "3P FFA · P1 sw-picade-3 · P2 sw-picade · P3 sw-picade-2"
        );

        // P3/P4 exclude local "human" and any remote controller already taken by another active seat.
        let p3_choices = spacewars_seat_choices_for(
            2,
            &["sw-picade".into(), "sw-picade-2".into()],
            &[],
            &lobby.seats,
            3,
        );
        assert!(!p3_choices.contains(&"human".to_owned()));
        assert!(!p3_choices.contains(&"sw-picade · P1".to_owned()));
        assert!(p3_choices.contains(&"sw-picade · P2".to_owned()));
        assert!(p3_choices.contains(&"sw-picade-2 · P1".to_owned()));
        assert!(p3_choices.contains(&"value v13".to_owned()));

        // Explicitly switch Format to 2v2 Teams (pins format) and cycle Teams pairing.
        assert!(lobby.adjust("stations.lobby.spacewars-mode", -1, &three_station, &[]));
        assert_eq!(lobby.spacewars_mode, SpacewarsMatchMode::TwoVsTwo);
        assert_eq!(lobby.spacewars_seat_count(), 4);
        assert_eq!(lobby.spacewars_sides(), [1, 1, 2, 2]);
        assert_eq!(
            lobby.selection(&three_station, &[]).summary,
            "2v2 · T1 sw-picade-3 + sw-picade vs T2 sw-picade-2 + Value v13"
        );

        assert!(lobby.adjust("stations.lobby.spacewars-teams", 1, &three_station, &[]));
        assert_eq!(lobby.spacewars_sides(), [1, 2, 1, 2]);
        assert_eq!(
            lobby.selection(&three_station, &[]).summary,
            "2v2 · T1 sw-picade-3 + sw-picade-2 vs T2 sw-picade + Value v13"
        );

        // Dropping guest 2 while format is pinned keeps 2v2 Teams and hands P3 back to ValueBot.
        lobby.sync_with_view(&two_station, &[]);
        assert_eq!(lobby.spacewars_mode, SpacewarsMatchMode::TwoVsTwo);
        assert_eq!(lobby.seats[2], "value v13");
        assert_eq!(lobby.seats[1], "sw-picade · P1");

        // Unpinned 3P FFA reverts cleanly to 1v1 when guest 2 disconnects.
        let mut unpinned = LobbyState::default();
        unpinned.sync_with_view(&three_station, &[]);
        assert_eq!(unpinned.spacewars_mode, SpacewarsMatchMode::ThreePlayerFfa);
        unpinned.sync_with_view(&two_station, &[]);
        assert_eq!(unpinned.spacewars_mode, SpacewarsMatchMode::OneVsOne);
    }

    #[test]
    fn guest_chosen_spacewars_bot_updates_host_seat_summary_and_reverts_cleanly() {
        let mut guest_lobby = LobbyState::default();
        let guest_view = View {
            name: "sw-picade".into(),
            members: vec!["sw-picade-3".into(), "sw-picade".into()],
            is_host: false,
            lobby: Some(LobbySelection {
                mode: "spacewars".into(),
                summary: "P1 sw-picade-3 · P2 sw-picade".into(),
            }),
            ..Default::default()
        };
        guest_lobby.sync_with_view(&guest_view, &[]);
        assert_eq!(guest_lobby.spacewars_guest_pilot, "human");
        assert!(guest_lobby.adjust("stations.lobby.guest-pilot", 1, &guest_view, &[]));
        assert_eq!(guest_lobby.spacewars_guest_pilot, "value v13");
        assert!(guest_lobby.adjust("stations.lobby.guest-pilot", 1, &guest_view, &[]));
        assert_eq!(guest_lobby.spacewars_guest_pilot, "recovery v1");

        // Host automatically updates sw-picade's primary seat from P1 -> Recovery v1.
        let mut host_lobby = LobbyState::default();
        let mut host = host_view(&["sw-picade"]);
        host_lobby.sync_with_view(&host, &[]);
        assert_eq!(host_lobby.seats[1], "sw-picade · P1");

        host.guest_pilots = vec![("sw-picade".into(), "recovery v1".into())];
        host_lobby.sync_with_view(&host, &[]);
        assert_eq!(host_lobby.seats[1], "sw-picade · Recovery v1");
        assert_eq!(
            host_lobby.selection(&host, &[]).summary,
            "P1 sw-picade-3 · P2 sw-picade · Recovery v1"
        );

        // Switching guest back to Human reverts P2 to sw-picade · P1.
        host.guest_pilots.clear();
        host_lobby.sync_with_view(&host, &[]);
        assert_eq!(host_lobby.seats[1], "sw-picade · P1");
    }
}
