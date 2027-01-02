//! Players for the Super Mario Bros. world model, and the places they train.
//!
//! `smb-model` says what a cartridge means; this crate decides what to do about it.
//! The split is the one this repository already uses for its own game, where the
//! world lives in a scenario and the players in an AI crate, with the cartridge
//! standing in for the scenario. Nothing here is reachable from `engine-nes`, and
//! the model never sees any of it: a bot borrows the machine and reads it, which is
//! the same thing a person looking at the screen does.
//!
//! | Module | What it is |
//! | --- | --- |
//! | [`policy`] | the base policy, and the frame-by-frame envelope it acts through |
//! | [`gym`] | a start state, an objective, a frame budget and a verdict |
//! | [`gyms`] | the gyms this project has actually needed |
//! | [`skills`] | measured behaviours, and the scripted bot that strings them together |
//! | [`search`] | macro-actions on an exact rewind, and the A* that spends them |
//! | [`live_map`] | the collision array read every frame, and the front that says where it stops |
//! | [`plan`] | a route searched for in the sketch alone, and the button tape it leaves |
//! | [`planner`] | the same macro-actions, replanned at every boundary |
//! | [`sketch`] | a world the search can run in before an emulator is spent on it |
//!
//! A gym stores a tape rather than a savestate, so a core change that moves the game
//! fails loudly at the tape instead of quietly moving the goalposts. See
//! `docs/smb-execution-plan.md` for why that is the opinionated call, and
//! `docs/smb-mission.md` for what all of it is for.

#![forbid(unsafe_code)]

#[cfg(test)]
mod corpus;

pub mod cadence;
pub mod cannons;
pub mod enemy_pairs;
pub mod gym;
pub mod gyms;
pub mod head_contact;
pub mod lava_bubbles;
pub mod live_map;
pub mod objects;
pub mod piranhas;
pub mod plan;
pub mod planner;
pub mod policy;
pub mod program;
pub mod projectiles;
pub mod ring_ground;
pub mod search;
pub mod sketch;
pub mod skills;
pub mod springboards;

pub mod lakitu;

pub mod transitions;

pub mod firebars;

pub mod bloopers;
pub mod bowser;

pub mod navigation;
