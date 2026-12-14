//! Session scores live outside the simulation and survive world replacement.

use std::collections::BTreeMap;
use std::time::Duration;

use engine_common::RenderColor;
use scenario_spacewars::{
    MAX_SPACEWARS_SEATS, SideId, side_color, surface_sortie::match_rules::MatchOutcome,
};
use slint::{Color as SlintColor, Model, ModelRc, VecModel};
use spacewars_control::UiControl;

use crate::{MainWindow, ScoreboardRow};

/// Per-seat snapshot for 3- and 4-seat scoreboard display.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SeatRoundResult {
    pub seat: usize,
    pub side: SideId,
    pub controller: String,
    pub planets: usize,
    pub alive: bool,
    pub color: RenderColor,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RoundResult {
    pub outcome: MatchOutcome,
    pub elapsed: Duration,
    pub planets: [usize; 2],
    pub controllers: [String; 2],
    /// Populated for matches of more than two seats (empty for standard 1v1).
    pub seats: Vec<SeatRoundResult>,
}

#[derive(Debug, Default)]
pub(crate) struct Scoreboard {
    wins: [u64; MAX_SPACEWARS_SEATS],
    draws: u64,
    rounds: u64,
    recorded_revision: Option<u64>,
}

fn to_slint_color(color: RenderColor) -> SlintColor {
    SlintColor::from_rgb_u8(
        (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn default_two_seat_accent(seat: usize) -> SlintColor {
    if seat == 0 {
        SlintColor::from_rgb_u8(0x80, 0xd8, 0xff)
    } else {
        SlintColor::from_rgb_u8(0xff, 0xb8, 0x8a)
    }
}

fn side_accent(side: SideId) -> SlintColor {
    let c = side_color(side);
    SlintColor::from_rgb_u8(
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

impl Scoreboard {
    pub fn has_recorded(&self, revision: u64) -> bool {
        self.recorded_revision == Some(revision)
    }

    pub fn record(&mut self, revision: u64, result: &RoundResult) -> bool {
        if self.has_recorded(revision) {
            return false;
        }
        match result.outcome {
            MatchOutcome::Winner(player) => {
                let slot = result
                    .seats
                    .iter()
                    .find(|s| s.seat == player.index())
                    .map_or(player.index(), |s| s.side.index());
                if slot < self.wins.len() {
                    self.wins[slot] = self.wins[slot].saturating_add(1);
                }
            }
            MatchOutcome::SideWinner(side) => {
                let slot = side.index();
                if slot < self.wins.len() {
                    self.wins[slot] = self.wins[slot].saturating_add(1);
                }
            }
            MatchOutcome::Draw => self.draws = self.draws.saturating_add(1),
        }
        self.rounds = self.rounds.saturating_add(1);
        self.recorded_revision = Some(revision);
        true
    }

    fn losses_for(&self, slot: usize) -> u64 {
        self.rounds
            .saturating_sub(self.draws)
            .saturating_sub(self.wins.get(slot).copied().unwrap_or(0))
    }

    pub fn publish(&self, window: &MainWindow, result: &RoundResult) {
        let (rows, planets_line) = if result.seats.len() <= 2 {
            let rows = (0..2)
                .map(|seat| ScoreboardRow {
                    player: format!("Player {}", seat + 1).into(),
                    controller: result.controllers[seat].clone().into(),
                    wins: self.wins[seat].to_string().into(),
                    losses: self.losses_for(seat).to_string().into(),
                    draws: self.draws.to_string().into(),
                    won: matches!(result.outcome, MatchOutcome::Winner(p) if p.index() == seat),
                    accent: default_two_seat_accent(seat),
                })
                .collect::<Vec<_>>();
            let planets_line = format!(
                "Planets at finish   ·   P1 {}   /   P2 {}",
                result.planets[0], result.planets[1]
            );
            (rows, planets_line)
        } else {
            self.multi_seat_rows_and_summary(result)
        };
        window.set_scoreboard_rows(ModelRc::new(VecModel::from(rows)));
        let seconds = result.elapsed.as_secs();
        window.set_scoreboard_round(
            format!(
                "Round {} · {:02}:{:02}",
                self.rounds,
                seconds / 60,
                seconds % 60
            )
            .into(),
        );
        window.set_scoreboard_planets(planets_line.into());
        window.set_scoreboard_visible(true);
    }

    fn multi_seat_rows_and_summary(&self, result: &RoundResult) -> (Vec<ScoreboardRow>, String) {
        let mut by_side: BTreeMap<SideId, Vec<&SeatRoundResult>> = BTreeMap::new();
        for seat in &result.seats {
            by_side.entry(seat.side).or_default().push(seat);
        }
        let has_teams = by_side.values().any(|members| members.len() > 1);
        let winning_side = match result.outcome {
            MatchOutcome::SideWinner(side) => Some(side),
            MatchOutcome::Winner(player) => result
                .seats
                .iter()
                .find(|s| s.seat == player.index())
                .map(|s| s.side),
            MatchOutcome::Draw => None,
        };

        if has_teams {
            let mut rows = Vec::with_capacity(by_side.len());
            let mut planet_parts = Vec::with_capacity(by_side.len());
            for (side, members) in &by_side {
                let slot = side.index();
                let alive = members.iter().filter(|m| m.alive).count();
                let total_planets: usize = members.iter().map(|m| m.planets).sum();
                let status = if alive == 0 {
                    "eliminated".to_owned()
                } else {
                    format!("{alive}/{} alive", members.len())
                };
                let roster_line = members
                    .iter()
                    .map(|m| format!("P{} {}", m.seat + 1, m.controller))
                    .collect::<Vec<_>>()
                    .join(", ");
                rows.push(ScoreboardRow {
                    player: format!("Side {}  ·  {status}", slot + 1).into(),
                    controller: roster_line.into(),
                    wins: self.wins[slot].to_string().into(),
                    losses: self.losses_for(slot).to_string().into(),
                    draws: self.draws.to_string().into(),
                    won: winning_side == Some(*side),
                    accent: side_accent(*side),
                });
                planet_parts.push(format!("Side {} {}", slot + 1, total_planets));
            }
            let summary = format!("Planets at finish   ·   {}", planet_parts.join("   /   "));
            (rows, summary)
        } else {
            let mut rows = Vec::with_capacity(result.seats.len());
            let mut planet_parts = Vec::with_capacity(result.seats.len());
            for seat in &result.seats {
                let slot = seat.side.index();
                let status = if seat.alive { "alive" } else { "out" };
                rows.push(ScoreboardRow {
                    player: format!("Player {}  ·  {status}", seat.seat + 1).into(),
                    controller: seat.controller.clone().into(),
                    wins: self.wins[slot].to_string().into(),
                    losses: self.losses_for(slot).to_string().into(),
                    draws: self.draws.to_string().into(),
                    won: winning_side == Some(seat.side),
                    accent: to_slint_color(seat.color),
                });
                planet_parts.push(format!("P{} {}", seat.seat + 1, seat.planets));
            }
            let summary = format!("Planets at finish  ·  {}", planet_parts.join("  ·  "));
            (rows, summary)
        }
    }
}

/// The result table is observable without adding focus stops to the menu.
pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    if !window.get_scoreboard_visible() {
        return Vec::new();
    }
    let mut controls = vec![
        UiControl::new("game-over.scoreboard.round", "Round", false)
            .with_value(window.get_scoreboard_round().to_string()),
        UiControl::new("game-over.scoreboard.planets", "Planets at finish", false)
            .with_value(window.get_scoreboard_planets().to_string()),
    ];
    for (seat, row) in window.get_scoreboard_rows().iter().enumerate() {
        for (field, label, value) in [
            ("controller", "Controller", row.controller),
            ("wins", "Wins", row.wins),
            ("losses", "Losses", row.losses),
            ("draws", "Draws", row.draws),
        ] {
            controls.push(
                UiControl::new(
                    format!("game-over.scoreboard.p{}.{}", seat + 1, field),
                    format!("Player {} {label}", seat + 1),
                    false,
                )
                .with_value(value.to_string()),
            );
        }
    }
    controls
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_spacewars::PlayerId;

    #[test]
    fn completed_rounds_count_once_across_worlds_and_draws() {
        let mut scores = Scoreboard::default();
        let mut result = RoundResult {
            outcome: MatchOutcome::Winner(PlayerId::PLAYER_1),
            elapsed: Duration::from_secs(93),
            planets: [0, 2], // Pilot survival, not planet count, decides this win.
            controllers: ["Human".into(), "Legacy bot".into()],
            seats: Vec::new(),
        };
        assert!(scores.record(12, &result));
        for _ in 0..100 {
            assert!(!scores.record(12, &result));
        }
        result.outcome = MatchOutcome::Draw;
        assert!(scores.record(13, &result));
        result.outcome = MatchOutcome::Winner(PlayerId::PLAYER_2);
        assert!(scores.record(15, &result)); // An abandoned round earned no score.
        assert_eq!(&scores.wins[..2], &[1, 1]);
        assert_eq!(scores.draws, 1);
        assert_eq!(scores.rounds, 3);
        assert!(!Scoreboard::default().has_recorded(15));
    }

    #[test]
    fn side_wins_and_multi_seat_results_track_by_side() {
        let mut scores = Scoreboard::default();
        let seats = vec![
            SeatRoundResult {
                seat: 0,
                side: SideId::SIDE_1,
                controller: "Human".into(),
                planets: 2,
                alive: true,
                color: RenderColor::rgb(0.96, 0.27, 0.27),
            },
            SeatRoundResult {
                seat: 1,
                side: SideId::SIDE_1,
                controller: "Value bot v13".into(),
                planets: 1,
                alive: false,
                color: RenderColor::rgb(1.0, 0.74, 0.22),
            },
            SeatRoundResult {
                seat: 2,
                side: SideId::SIDE_2,
                controller: "Value bot v13".into(),
                planets: 1,
                alive: false,
                color: RenderColor::rgb(0.22, 0.88, 0.44),
            },
            SeatRoundResult {
                seat: 3,
                side: SideId::SIDE_2,
                controller: "Value bot v13".into(),
                planets: 0,
                alive: false,
                color: RenderColor::rgb(0.25, 0.72, 1.0),
            },
        ];
        let result = RoundResult {
            outcome: MatchOutcome::SideWinner(SideId::SIDE_1),
            elapsed: Duration::from_secs(120),
            planets: [2, 1],
            controllers: ["Human".into(), "Value bot v13".into()],
            seats,
        };
        assert!(scores.record(1, &result));
        assert_eq!(scores.wins[0], 1);
        assert_eq!(scores.losses_for(0), 0);
        assert_eq!(scores.wins[1], 0);
        assert_eq!(scores.losses_for(1), 1);

        let (rows, summary) = scores.multi_seat_rows_and_summary(&result);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].won);
        assert_eq!(rows[0].player.as_str(), "Side 1  ·  1/2 alive");
        assert_eq!(rows[1].player.as_str(), "Side 2  ·  eliminated");
        assert_eq!(summary, "Planets at finish   ·   Side 1 3   /   Side 2 1");
    }
}
