//! The armed checkpoint checker at $C0CC. The ROM supplies the predicates;
//! this state machine supplies no route, input sequence, or player-X trigger.

use crate::checkpoint::{Outcome, Round, Verdict, law_for_world};

/// $C08C subtracts four 256-pixel pages from the player and camera.
pub const REWIND_PIXELS: u16 = 4 * 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub entry: u8,
    pub verdict: Verdict,
    pub outcome: Outcome,
    pub resume: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub world: u8,
    pub armed: u8,
    pub round: Round,
    /// Rollout-local history, distinct from the cartridge's resettable counters.
    pub passed: u8,
    pub missed: u8,
    pub rewound: bool,
    pub last: Option<Decision>,
}

impl State {
    pub fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            world: peek(0x75f),
            armed: peek(0x745),
            round: Round {
                visits: peek(0x6da),
                passes: peek(0x6d9),
            },
            ..Self::default()
        }
    }

    /// Read the next mandatory predicate from the remaining layout program.
    /// This reads authored checkpoint data, not unseen terrain or future RAM.
    pub fn next_height(
        &self,
        mut layout: crate::layout::State,
        prg: &impl Fn(u16) -> u8,
    ) -> Option<u8> {
        for _ in 0..4096 {
            let armed = self.armed != 0
                || layout
                    .parse_column(prg)
                    .contains(&crate::layout::Event::MazeArm);
            if armed {
                return (0..11u16)
                    .filter(|&i| prg(0xc06b + i) == self.world)
                    .filter(|&i| {
                        let distance = prg(0xc076 + i).wrapping_sub(layout.page);
                        distance < 128 && (distance != 0 || layout.column == 0)
                    })
                    .min_by_key(|&i| prg(0xc076 + i).wrapping_sub(layout.page))
                    .map(|i| prg(0xc081 + i));
            }
            if prg(layout.base.wrapping_add(u16::from(layout.cursor))) == 0xfd
                && layout.remaining.iter().all(|b| b & 0x80 != 0)
            {
                return None;
            }
            layout.next_column();
        }
        None
    }

    /// Called at the ordinary loader's first available slot, before births.
    /// No matching table row leaves the arm intact, as $C0D9 does.
    pub fn check(
        &mut self,
        page: u8,
        column: u8,
        y: u8,
        float_state: u8,
        prg: &impl Fn(u16) -> u8,
    ) -> Option<Decision> {
        self.last = None;
        if self.armed == 0 || column != 0 {
            return None;
        }
        let entry = (0..11u8).rev().find(|&i| {
            prg(0xc06b + u16::from(i)) == self.world && prg(0xc076 + u16::from(i)) == page
        })?;
        let verdict = if y == prg(0xc081 + u16::from(entry)) && float_state == 0 {
            self.passed = self.passed.saturating_add(1);
            Verdict::Pass
        } else {
            self.missed = self.missed.saturating_add(1);
            Verdict::Miss
        };
        let (round, outcome) = self.round.record(law_for_world(self.world), verdict);
        self.round = round;
        self.armed = 0;
        self.rewound |= outcome == Outcome::Rewind;
        let decision = Decision {
            entry,
            verdict,
            outcome,
            resume: prg(0x9bf8 + u16::from(entry)),
        };
        self.last = Some(decision);
        Some(decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_predicate_changes_without_a_level_name_or_route() {
        for height in [48, 96, 176] {
            // An invented world/page pair deliberately absent from SMB's tables.
            let prg = |a| match a {
                0xc06b => 0x42,
                0xc076 => 6,
                0xc081 => height,
                0x9bf8 => 0x20,
                0xa000 => 0x0d,
                0xa001 => 0x4b,
                _ => 0xfd,
            };
            let mut state = State {
                world: 0x42,
                ..State::default()
            };
            let layout = crate::layout::State {
                base: 0xa000,
                page: 5,
                stream_page: 5,
                remaining: [255; 3],
                ..crate::layout::State::default()
            };
            assert_eq!(state.next_height(layout, &prg), Some(height));
            state.armed = 1;
            assert_eq!(
                state.check(6, 1, height, 0, &prg),
                None,
                "not a page boundary"
            );
            let mut airborne = state;
            assert_eq!(
                airborne.check(6, 0, height, 1, &prg).unwrap().outcome,
                Outcome::Rewind
            );
            assert_eq!(
                state.check(6, 0, height, 0, &prg).unwrap().outcome,
                Outcome::RoundCleared
            );
        }
    }
}
