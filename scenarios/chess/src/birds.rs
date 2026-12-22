//! Duck and Crow chess avatars and match-strength assignment for standalone
//! Chess (Watch / Auto-start Duck vs Crow, and 1-Player vs Computer).

use std::time::Duration;

use engine_chess::{Color, Outcome};
pub use engine_chess_board::birds::Bird;
use engine_chess_save::{Player, Players};
use engine_common::ChessStrengthStop;

use crate::{Level, computer};

/// Duration of the excited jump when a bird plays a move.
pub const MOVE_HOP_DURATION: Duration = Duration::from_millis(360);
/// Peak height of a move hop, in art pixels.
const MOVE_HOP_HEIGHT: f32 = 2.5;
/// Duration of one celebratory hop after winning.
const WIN_HOP_DURATION: Duration = Duration::from_millis(300);
/// Number of celebratory hops after winning.
const WIN_HOPS: u32 = 3;
/// Peak height of a victory hop, in art pixels.
const WIN_HOP_HEIGHT: f32 = 2.2;
/// Duration of the polite nod after a draw.
const DRAW_NOD_DURATION: Duration = Duration::from_millis(500);
/// How quickly a bird's lean approaches its target (per second).
const LEAN_SPEED: f32 = 6.0;

/// One bird standing beside the standalone Chess board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BirdSlot {
    pub bird: Bird,
    pub color: Color,
    /// Configured search-budget stop for Watch / Auto-start games, if drawn
    /// from a strength range.
    pub stop: Option<ChessStrengthStop>,
    /// Coarse level fallback (used in 1-Player vs Computer and save metadata).
    pub level: Level,
    /// Current forward head lean (`0.0..=1.0`).
    pub lean: f32,
    /// Current vertical hop height, in art pixels.
    pub hop: f32,
    /// Head bowed down (Crow defeated pose).
    pub pecking: bool,
    /// Optional spread wing flap for the Crow (`-1.0..=1.0`).
    pub wing: Option<f32>,
}

impl BirdSlot {
    fn new(bird: Bird, color: Color, stop: Option<ChessStrengthStop>, level: Level) -> Self {
        Self {
            bird,
            color,
            stop,
            level,
            lean: 0.0,
            hop: 0.0,
            pecking: false,
            wing: None,
        }
    }

    /// Short display tag for this bird and its strength (e.g. `"Duck 10k"` or
    /// `"Crow Normal"`).
    pub fn label(&self) -> String {
        match self.stop {
            Some(stop) => format!("{} {}", self.bird.name(), stop.label()),
            None => format!("{} {}", self.bird.name(), level_label(self.level)),
        }
    }
}

fn level_label(level: Level) -> &'static str {
    match level {
        Level::Easy => "Easy",
        Level::Normal => "Normal",
        Level::Hard => "Hard",
    }
}

/// Active bird avatars and their animation state for the current Chess match.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatchBirds {
    slots: Vec<BirdSlot>,
    move_hop: [Option<Duration>; 2],
    result_time: Duration,
}

impl MatchBirds {
    /// Two-bird Watch / Auto-start matchup with randomly drawn strengths.
    /// Keeps Duck in slot 0 and Crow in slot 1 so Duck always stands on the
    /// left and Crow on the right while their White/Black colors alternate.
    pub fn watch(
        white_bird: Bird,
        duck_stop: ChessStrengthStop,
        crow_stop: ChessStrengthStop,
    ) -> Self {
        let (duck_color, crow_color) = match white_bird {
            Bird::Duck => (Color::White, Color::Black),
            Bird::Crow => (Color::Black, Color::White),
        };
        Self {
            slots: vec![
                BirdSlot::new(
                    Bird::Duck,
                    duck_color,
                    Some(duck_stop),
                    computer::level_for_stop(duck_stop),
                ),
                BirdSlot::new(
                    Bird::Crow,
                    crow_color,
                    Some(crow_stop),
                    computer::level_for_stop(crow_stop),
                ),
            ],
            move_hop: [None, None],
            result_time: Duration::ZERO,
        }
    }

    /// Derives avatars from a general `Players` pairing:
    /// - Computer vs Computer: Duck (White) vs Crow (Black).
    /// - 1-Player vs Computer: Duck when computer plays White, Crow when
    ///   computer plays Black.
    /// - Human vs Human: no avatars.
    pub fn for_players(players: Players) -> Self {
        let slots = match (players.white, players.black) {
            (Player::Computer(white), Player::Computer(black)) => vec![
                BirdSlot::new(Bird::Duck, Color::White, None, white),
                BirdSlot::new(Bird::Crow, Color::Black, None, black),
            ],
            (Player::Computer(white), Player::Human) => {
                vec![BirdSlot::new(Bird::Duck, Color::White, None, white)]
            }
            (Player::Human, Player::Computer(black)) => {
                vec![BirdSlot::new(Bird::Crow, Color::Black, None, black)]
            }
            (Player::Human, Player::Human) => Vec::new(),
        };
        Self {
            slots,
            move_hop: [None, None],
            result_time: Duration::ZERO,
        }
    }

    pub fn slots(&self) -> &[BirdSlot] {
        &self.slots
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The bird playing `color`, if a bird avatar represents that side.
    pub fn of(&self, color: Color) -> Option<&BirdSlot> {
        self.slots.iter().find(|slot| slot.color == color)
    }

    /// Exact search settings for `color` when backed by a drawn watch stop.
    pub fn search_settings(&self, color: Color) -> Option<engine_chess::search::Settings> {
        self.of(color)
            .and_then(|slot| slot.stop)
            .map(computer::search_settings)
    }

    /// Triggers the move jump for the bird playing `mover`, if any.
    pub fn on_move(&mut self, mover: Color) {
        if let Some(index) = self.slots.iter().position(|slot| slot.color == mover) {
            self.move_hop[index] = Some(Duration::ZERO);
        }
    }

    /// Advances all avatar animations deterministically by `elapsed`.
    pub fn tick(
        &mut self,
        elapsed: Duration,
        side_to_move: Color,
        outcome: Option<Outcome>,
        thinking: bool,
    ) {
        if self.slots.is_empty() {
            return;
        }
        let dt = elapsed.as_secs_f32();
        if outcome.is_some() {
            self.result_time += elapsed;
        } else {
            self.result_time = Duration::ZERO;
        }

        for (index, slot) in self.slots.iter_mut().enumerate() {
            let mut move_hop_progress = None;
            if let Some(time) = self.move_hop[index].as_mut() {
                *time += elapsed;
                if *time >= MOVE_HOP_DURATION {
                    self.move_hop[index] = None;
                } else {
                    move_hop_progress = Some(time.as_secs_f32() / MOVE_HOP_DURATION.as_secs_f32());
                }
            }

            let mut target_lean = 0.0_f32;
            let mut hop = 0.0_f32;
            let mut pecking = false;
            let mut wing = None;

            if let Some(outcome) = outcome {
                match outcome_winner(outcome) {
                    Some(winner) if winner == slot.color => {
                        let total = WIN_HOP_DURATION * WIN_HOPS;
                        if self.result_time < total {
                            let phase = (self.result_time.as_secs_f32()
                                % WIN_HOP_DURATION.as_secs_f32())
                                / WIN_HOP_DURATION.as_secs_f32();
                            hop = libm::sinf(phase * std::f32::consts::PI) * WIN_HOP_HEIGHT;
                            if slot.bird == Bird::Crow {
                                wing = Some(0.2 + 0.8 * libm::sinf(phase * std::f32::consts::PI));
                            }
                        }
                    }
                    Some(_) => {
                        if slot.bird == Bird::Crow {
                            pecking = true;
                        } else {
                            target_lean = 1.0;
                        }
                    }
                    None => {
                        // Draw: one gentle nod.
                        if self.result_time < DRAW_NOD_DURATION {
                            let phase =
                                self.result_time.as_secs_f32() / DRAW_NOD_DURATION.as_secs_f32();
                            target_lean = libm::sinf(phase * std::f32::consts::PI);
                        }
                    }
                }
            } else if let Some(progress) = move_hop_progress {
                let arc = libm::sinf(progress * std::f32::consts::PI);
                hop = arc * MOVE_HOP_HEIGHT;
                target_lean = 1.0;
                if slot.bird == Bird::Crow {
                    wing = Some(arc);
                }
            } else if side_to_move == slot.color && thinking {
                target_lean = 0.55;
            }

            let max_delta = LEAN_SPEED * dt;
            slot.lean += (target_lean - slot.lean).clamp(-max_delta, max_delta);
            slot.hop = hop;
            slot.pecking = pecking;
            slot.wing = wing;
        }
    }
}

pub(crate) fn outcome_winner(outcome: Outcome) -> Option<Color> {
    match outcome {
        Outcome::Checkmate { winner }
        | Outcome::Resignation { winner }
        | Outcome::Timeout { winner } => Some(winner),
        Outcome::Draw(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_chess::DrawReason;

    #[test]
    fn for_players_assigns_duck_white_and_crow_black() {
        let two_humans = MatchBirds::for_players(Players::HOT_SEAT);
        assert!(two_humans.is_empty());

        let vs_black = MatchBirds::for_players(Players {
            white: Player::Human,
            black: Player::Computer(Level::Hard),
        });
        assert_eq!(vs_black.slots().len(), 1);
        assert_eq!(vs_black.slots()[0].bird, Bird::Crow);
        assert_eq!(vs_black.slots()[0].color, Color::Black);
        assert_eq!(vs_black.slots()[0].label(), "Crow Hard");

        let vs_white = MatchBirds::for_players(Players {
            white: Player::Computer(Level::Easy),
            black: Player::Human,
        });
        assert_eq!(vs_white.slots().len(), 1);
        assert_eq!(vs_white.slots()[0].bird, Bird::Duck);
        assert_eq!(vs_white.slots()[0].color, Color::White);
        assert_eq!(vs_white.slots()[0].label(), "Duck Easy");
    }

    #[test]
    fn watch_keeps_duck_left_crow_right_while_colors_alternate() {
        let a = MatchBirds::watch(
            Bird::Duck,
            ChessStrengthStop::Nodes3k,
            ChessStrengthStop::Nodes100k,
        );
        assert_eq!(a.slots()[0].bird, Bird::Duck);
        assert_eq!(a.slots()[0].color, Color::White);
        assert_eq!(a.slots()[0].label(), "Duck 3k");
        assert_eq!(a.slots()[1].bird, Bird::Crow);
        assert_eq!(a.slots()[1].color, Color::Black);
        assert_eq!(a.slots()[1].label(), "Crow 100k");

        let b = MatchBirds::watch(
            Bird::Crow,
            ChessStrengthStop::Nodes10k,
            ChessStrengthStop::Nodes300k,
        );
        assert_eq!(b.slots()[0].bird, Bird::Duck);
        assert_eq!(b.slots()[0].color, Color::Black);
        assert_eq!(b.slots()[1].bird, Bird::Crow);
        assert_eq!(b.slots()[1].color, Color::White);
        assert_eq!(b.search_settings(Color::White).unwrap().nodes, 300_000);
        assert_eq!(b.search_settings(Color::Black).unwrap().nodes, 10_000);
    }

    #[test]
    fn animations_cover_thinking_move_hop_win_loss_and_draw() {
        let mut birds = MatchBirds::watch(
            Bird::Duck,
            ChessStrengthStop::Nodes1k,
            ChessStrengthStop::Nodes10k,
        );
        // Thinking makes the side to move lean forward.
        birds.tick(Duration::from_millis(200), Color::White, None, true);
        assert!(birds.slots()[0].lean > 0.3);
        assert_eq!(birds.slots()[1].lean, 0.0);

        // Move hop lifts the mover and decays after MOVE_HOP_DURATION.
        birds.on_move(Color::Black);
        birds.tick(Duration::from_millis(180), Color::White, None, false);
        assert!(birds.slots()[1].hop > 1.5);
        assert!(birds.slots()[1].wing.unwrap() > 0.5);
        birds.tick(Duration::from_millis(250), Color::White, None, false);
        assert_eq!(birds.slots()[1].hop, 0.0);
        assert_eq!(birds.slots()[1].wing, None);

        // Victory makes Duck hop while Crow bows (pecking).
        let duck_wins = Some(Outcome::Checkmate {
            winner: Color::White,
        });
        birds.tick(Duration::from_millis(150), Color::Black, duck_wins, false);
        assert!(birds.slots()[0].hop > 1.5);
        assert!(birds.slots()[1].pecking);

        // Draw resets result_time when cleared and nods politely.
        birds.tick(Duration::from_millis(16), Color::White, None, false);
        let draw = Some(Outcome::Draw(DrawReason::Stalemate));
        birds.tick(Duration::from_millis(250), Color::White, draw, false);
        assert!(birds.slots()[0].lean > 0.2);
        assert!(birds.slots()[1].lean > 0.2);
        assert!(!birds.slots()[1].pecking);
    }
}
