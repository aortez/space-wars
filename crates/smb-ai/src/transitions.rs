//! Live-runner handoff around native animation and area travel.
//! These frames belong to the game, not to a forecast of ordinary movement.

use smb_model::profile::SmbState;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Active,
    Wait,
    Resume { new_area: bool },
    Stop,
    TimedOut,
}

#[derive(Clone, Debug, Default)]
pub struct Gate {
    area: Option<[u8; 6]>,
    waiting: bool,
    elapsed: u16,
}

impl Gate {
    pub fn observe(&mut self, state: &SmbState, paused: bool, area: [u8; 6]) -> Decision {
        if !state.is_playing() || state.is_dying() || matches!(state.player_state, 4 | 5) {
            return Decision::Stop;
        }
        let previous = *self.area.get_or_insert(area);
        if state.is_in_control() && !paused {
            let resumed = self.waiting || area != previous;
            self.waiting = false;
            self.elapsed = 0;
            self.area = Some(area);
            return if resumed {
                Decision::Resume {
                    new_area: area != previous,
                }
            } else {
                Decision::Active
            };
        }
        if !paused && !matches!(state.player_state, 0 | 1 | 2 | 3 | 7 | 9 | 10 | 12) {
            return Decision::Stop;
        }
        self.waiting = true;
        self.elapsed = self.elapsed.saturating_add(1);
        if self.elapsed > 600 {
            Decision::TimedOut
        } else {
            Decision::Wait
        }
    }
}

/// Identify the loaded room from its level and terrain/enemy data addresses.
/// `$0750` is unsuitable: ordinary enemy parsing changes the next pipe destination
/// before Mario enters it. Using that byte would discard the current room's map.
pub fn area_key(peek: &impl Fn(u16) -> u8) -> [u8; 6] {
    [
        peek(0x75f),
        peek(0x75c),
        peek(0xe7),
        peek(0xe8),
        peek(0xe9),
        peek(0xea),
    ]
}

/// The two native foot probes must see the enterable pipe's left/right tiles.
pub fn pipe_below<G: crate::sketch::Ground>(ground: &G, x: u16, y: i16, grounded: bool) -> bool {
    if !grounded {
        return false;
    }
    let row = (y + 32 - 8).div_euclid(8);
    let [left, right] = smb_model::ring::FEET_X_OFFS
        .map(|off| ground.probe_byte((x.wrapping_add(off) / 8) as i16, row));
    left == Some(0x10) && right == Some(0x11)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pipe {
    pub x: u16,
    pub y: i16,
}

/// Candidate mouths in the observed map, with enough room for the player body.
pub fn visible_pipes(ground: &impl crate::sketch::Ground, left: u16, front: u16) -> Vec<Pipe> {
    let mut pipes = Vec::new();
    for col in (left / 16)..(front / 16) {
        let x = col * 16 + 8;
        for y in (0..=192).step_by(16) {
            if pipe_below(ground, x, y, true) && crate::navigation::clear(ground, x, y) {
                pipes.push(Pipe { x, y });
            }
        }
    }
    pipes
}

/// An observed right-facing side mouth and the standing pose that reaches it.
/// The clearance check stops one pixel short of the contact probe; the rollout
/// still has to land and enter through the ordinary native side-contact law.
pub fn side_pipe_goal<G: crate::sketch::Ground + Clone>(
    seed: &crate::sketch::Sketch<G>,
    left: u16,
    front: u16,
) -> Option<Pipe> {
    if seed.player_box_row != 1 || !seed.side_pipes {
        return None;
    }
    let mut pose = seed.clone();
    pose.grounded = true;
    let mut mouths = Vec::new();
    for column in (left / 16)..(front / 16) {
        let wall = column * 16;
        let Some(x) = wall.checked_sub(smb_model::ring::SIDE_X_OFF) else {
            continue;
        };
        let Some(approach) = x.checked_sub(1) else {
            continue;
        };
        pose.x = approach;
        for y in (0..=192).step_by(16) {
            pose.y = y;
            if matches!(
                seed.ground.probe_byte((wall / 8) as i16, pose.side_row()),
                Some(0x1f | 0x6c)
            ) && crate::navigation::clear(&seed.ground, approach, y)
                && pose.stands_on() == crate::sketch::Support::Solid
            {
                mouths.push(Pipe { x, y });
            }
        }
    }
    mouths
        .into_iter()
        .min_by_key(|mouth| seed.x.abs_diff(mouth.x))
}

/// A room can be entered at different pages of the same layout program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Room {
    pub area: [u8; 6],
    pub entry_page: u8,
}

/// Remember tested edges, not a numbered-pipe route. A return to a room does
/// not make the same already-tried pipe an unexplored option again.
#[derive(Debug, Default)]
pub struct Journey {
    pub active: bool,
    /// Explore the corridor until an observed rewind establishes its boundary.
    pub forward_first: bool,
    pub room: Option<Room>,
    pub pending: Option<(Room, u16)>,
    pub edges: Vec<(Room, u16, Room)>,
    pub mouths: BTreeMap<Room, BTreeSet<u16>>,
    pub boundaries: BTreeSet<Room>,
    pub sources: BTreeMap<Pipe, u16>,
}

impl Journey {
    pub fn target(
        &mut self,
        ground: &impl crate::sketch::Ground,
        left: u16,
        front: u16,
        x: u16,
    ) -> Option<Pipe> {
        let room = self.room?;
        let visible = visible_pipes(ground, left, front);
        let observed: Vec<_> = visible
            .iter()
            .filter_map(|pipe| self.sources.get(pipe).copied())
            .collect();
        self.mouths.entry(room).or_default().extend(observed);
        if self.forward_first && !self.boundaries.contains(&room) {
            return None;
        }
        let untried = visible
            .iter()
            .copied()
            .filter(|pipe| {
                self.sources.get(pipe).is_some_and(|source| {
                    !self
                        .edges
                        .iter()
                        .any(|(from, tried, _)| *from == room && tried == source)
                })
            })
            .min_by_key(|pipe| x.abs_diff(pipe.x));
        if untried.is_some() || !self.boundaries.contains(&room) {
            return untried;
        }
        // When this corridor is exhausted, reuse a known edge toward a room
        // that still has an unexplored corridor or an untried observed mouth.
        let mut queue = VecDeque::from([(room, None)]);
        let mut seen = BTreeSet::from([room]);
        while let Some((at, first)) = queue.pop_front() {
            if at != room && self.has_frontier(at) {
                let chosen = first.unwrap();
                return visible
                    .into_iter()
                    .find(|pipe| self.sources.get(pipe) == Some(&chosen));
            }
            for (from, pipe, to) in &self.edges {
                if *from == at && seen.insert(*to) {
                    queue.push_back((*to, first.or(Some(*pipe))));
                }
            }
        }
        None
    }

    fn has_frontier(&self, room: Room) -> bool {
        !self.boundaries.contains(&room)
            || self.mouths.get(&room).is_some_and(|mouths| {
                mouths.iter().any(|pipe| {
                    !self
                        .edges
                        .iter()
                        .any(|(from, tried, _)| *from == room && tried == pipe)
                })
            })
    }

    /// Initial area backloading uses the authored page coordinates. Only bind
    /// identities to mouths whose tiles and standing space have been observed.
    pub fn seed_sources(
        &mut self,
        layout: &smb_model::layout::State,
        prg: &impl Fn(u16) -> u8,
        ground: &impl crate::sketch::Ground,
        left: u16,
        front: u16,
    ) {
        self.sources.clear();
        let visible = visible_pipes(ground, left, front);
        for record in layout.pipe_records(prg) {
            let pipe = Pipe {
                x: record.x,
                y: record.y,
            };
            if visible.contains(&pipe) {
                self.sources.insert(pipe, record.address);
            }
        }
    }

    pub fn observe_sources(&mut self, layout: &smb_model::layout::State, prg: &impl Fn(u16) -> u8) {
        for record in layout.painted_pipes(prg) {
            self.sources.insert(
                Pipe {
                    x: record.x,
                    y: record.y,
                },
                record.address,
            );
        }
    }

    pub fn rewind(&mut self, pixels: u16) {
        self.sources = self
            .sources
            .iter()
            .map(|(pipe, source)| {
                (
                    Pipe {
                        x: pipe.x.wrapping_sub(pixels),
                        y: pipe.y,
                    },
                    *source,
                )
            })
            .collect();
        if let Some(room) = self.room {
            self.boundaries.insert(room);
        }
    }

    pub fn arrived(&mut self, room: Room) -> Option<(Room, u16, Room)> {
        self.room = Some(room);
        let (from, pipe) = self.pending.take()?;
        let edge = (from, pipe, room);
        self.edges.push(edge);
        Some(edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::{Ground, Support};

    struct Mouth {
        x: u16,
        enterable: bool,
    }

    impl Ground for Mouth {
        fn support(&self, column: i16, row: i16) -> Support {
            if self.probe_byte(column, row) == Some(0) {
                Support::Air
            } else {
                Support::Solid
            }
        }

        fn probe_byte(&self, column: i16, row: i16) -> Option<u8> {
            let left = (self.x / 8) as i16;
            if (17..=18).contains(&row) && (left..left + 4).contains(&column) {
                Some((if self.enterable { 0x10 } else { 0x12 }) + u8::from(column >= left + 2))
            } else {
                Some(0)
            }
        }
    }

    #[test]
    fn observed_mouths_require_the_native_tile_pair_and_clear_body_space() {
        let ground = Mouth {
            x: 96,
            enterable: true,
        };
        assert_eq!(
            visible_pipes(&ground, 0, 256),
            vec![Pipe { x: 104, y: 112 }]
        );
        assert!(!pipe_below(&ground, 104, 112, false));
        assert!(!pipe_below(&ground, 96, 112, true));
        assert!(
            visible_pipes(
                &Mouth {
                    x: 96,
                    enterable: false
                },
                0,
                256
            )
            .is_empty()
        );
    }

    #[test]
    fn a_repainted_record_is_still_tried_after_a_rewind_and_room_return() {
        let room = Room {
            area: [42, 3, 7, 8, 9, 10],
            entry_page: 2,
        };
        let ground = Mouth {
            x: 1120,
            enterable: true,
        };
        let mut journey = Journey {
            active: true,
            room: Some(room),
            ..Journey::default()
        };
        let pipe = Pipe { x: 1128, y: 112 };
        let source = 0xa042;
        journey.sources.insert(pipe, source);
        assert_eq!(journey.target(&ground, 1000, 1300, 1100), Some(pipe));
        journey.rewind(1024);
        let shifted = Pipe {
            x: pipe.x - 1024,
            y: pipe.y,
        };
        assert_eq!(journey.sources[&shifted], source);
        journey.pending = Some((room, source));
        assert_eq!(journey.arrived(room), Some((room, source, room)));
        // The parser later paints the same record at its original coordinate.
        journey.sources.insert(pipe, source);
        assert_eq!(journey.target(&ground, 1000, 1300, 1100), None);
        journey.room = Some(Room {
            entry_page: 3,
            ..room
        });
        assert_eq!(journey.target(&ground, 1000, 1300, 1100), Some(pipe));
    }

    #[test]
    fn an_untracked_area_exit_updates_the_room_without_inventing_an_edge() {
        let a = Room {
            area: [42, 3, 7, 8, 9, 10],
            entry_page: 2,
        };
        let b = Room {
            area: [42, 3, 11, 12, 13, 14],
            entry_page: 0,
        };
        let mut journey = Journey {
            active: true,
            room: Some(a),
            ..Journey::default()
        };
        assert_eq!(journey.arrived(b), None);
        assert_eq!(journey.room, Some(b));
        assert!(journey.edges.is_empty());
    }

    #[test]
    fn forward_exploration_yields_to_pipes_only_after_a_room_rewinds() {
        let first = Room {
            area: [42, 3, 7, 8, 9, 10],
            entry_page: 1,
        };
        let next = Room {
            entry_page: 7,
            ..first
        };
        let ground = Mouth {
            x: 96,
            enterable: true,
        };
        let mouth = Pipe { x: 104, y: 112 };
        let mut journey = Journey {
            active: true,
            forward_first: true,
            room: Some(first),
            ..Default::default()
        };
        journey.sources.insert(mouth, 0xa042);
        assert_eq!(journey.target(&ground, 0, 256, 80), None);
        assert!(journey.mouths[&first].contains(&0xa042));
        journey.rewind(0);
        assert_eq!(journey.target(&ground, 0, 256, 80), Some(mouth));
        journey.pending = Some((first, 0xa042));
        journey.arrived(next);
        assert_eq!(journey.target(&ground, 0, 256, 80), None);
        journey.rewind(0);
        assert_eq!(journey.target(&ground, 0, 256, 80), Some(mouth));
    }

    #[test]
    fn a_known_forward_edge_can_be_reused_after_a_wrong_turn_returns_home() {
        let a = Room {
            area: [42, 3, 7, 8, 9, 10],
            entry_page: 1,
        };
        let b = Room { entry_page: 7, ..a };
        let pipe = Pipe { x: 104, y: 112 };
        let ground = Mouth {
            x: 96,
            enterable: true,
        };
        let mut journey = Journey {
            active: true,
            room: Some(a),
            ..Journey::default()
        };
        let source = 0xa042;
        journey.sources.insert(pipe, source);
        journey.edges.push((a, source, b));
        journey.edges.push((b, source, a));
        journey.boundaries.insert(a);
        assert_eq!(journey.target(&ground, 0, 256, 80), Some(pipe));
        journey.room = Some(b);
        // B still has unexplored terrain; its known return pipe is not the goal.
        assert_eq!(journey.target(&ground, 0, 256, 80), None);
        journey.boundaries.insert(b);
        // A closed cycle has no unexplored destination and does not loop in BFS.
        assert_eq!(journey.target(&ground, 0, 256, 80), None);
    }
}
