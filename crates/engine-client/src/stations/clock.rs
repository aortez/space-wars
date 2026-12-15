//! Bounded, validated Clock-to-Clock station packets (#889):
//! visiting ducks crossing through hinged side doors, and birds' chess
//! played between one Clock's duck and another Clock's crow.

use engine_common::ClockDuckJumpProfile;
use serde::{Deserialize, Serialize};

use super::wire::valid_name;

/// Maximum queued incoming Clock packets before oldest unread packets drop.
pub(super) const MAX_INBOX: usize = 64;

/// Duck jump personality carried across Clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuckProfileWire {
    Careful,
    Flowing,
}

impl From<ClockDuckJumpProfile> for DuckProfileWire {
    fn from(profile: ClockDuckJumpProfile) -> Self {
        match profile {
            ClockDuckJumpProfile::Careful => Self::Careful,
            ClockDuckJumpProfile::Flowing => Self::Flowing,
        }
    }
}

impl From<DuckProfileWire> for ClockDuckJumpProfile {
    fn from(profile: DuckProfileWire) -> Self {
        match profile {
            DuckProfileWire::Careful => Self::Careful,
            DuckProfileWire::Flowing => Self::Flowing,
        }
    }
}

/// Deterministic traveler scarf palette index (`0..8`) for a home station name.
pub fn scarf_for_station(name: &str) -> u8 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in name.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash % 8) as u8
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "clock", rename_all = "snake_case", deny_unknown_fields)]
pub enum Packet {
    /// A duck walked out through a hinged side door on `from` and asks to
    /// arrive through the matching side door on `to`.
    DuckCross {
        visit_id: u64,
        home: String,
        returning: bool,
        exited_right: bool,
        profile: DuckProfileWire,
        scarf: u8,
    },
    /// `to` answers whether it admitted the arriving duck.
    DuckReply { visit_id: u64, accepted: bool },
    /// Sent when a visiting duck ended on `from` without walking back out a
    /// side door (resize, dismissal, fall, timeout, or Clock closing).
    DuckDone { visit_id: u64 },
    /// One Clock invites another Clock to a birds' chess visit (one Clock's
    /// duck vs the other Clock's crow).
    ChessInvite {
        match_id: u64,
        duck_white: bool,
        peer_is_crow: bool,
        actions: u16,
    },
    /// Reply to `ChessInvite` indicating whether the peer admitted the visit.
    ChessReply { match_id: u64, accepted: bool },
    /// One move or draw claim made by `from`'s bird for `match_id` at `actions`.
    ChessMove {
        match_id: u64,
        actions: u16,
        action: String,
    },
    /// Sent when either Clock packs up its birds' chess visit early.
    ChessPack { match_id: u64 },
}

pub(super) fn valid_packet(packet: &Packet) -> bool {
    match packet {
        Packet::DuckCross {
            visit_id,
            home,
            scarf,
            ..
        } => *visit_id != 0 && valid_name(home) && *scarf < 8,
        Packet::DuckReply { visit_id, .. } | Packet::DuckDone { visit_id } => *visit_id != 0,
        Packet::ChessInvite {
            match_id, actions, ..
        } => *match_id != 0 && *actions <= 600,
        Packet::ChessReply { match_id, .. } | Packet::ChessPack { match_id } => *match_id != 0,
        Packet::ChessMove {
            match_id,
            actions,
            action,
        } => {
            *match_id != 0
                && *actions <= 600
                && !action.is_empty()
                && action.len() <= 24
                && action
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b':')
        }
    }
}
