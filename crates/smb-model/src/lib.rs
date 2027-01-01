//! What a Super Mario Bros. cartridge says about itself, above the core and
//! below the bots.
//!
//! The core in `engine-nes` emulates hardware and deliberately knows nothing
//! about this game: it has no word for a pipe, a goomba or a level. Everything
//! that does lives here, on the host side of that boundary, and it is arranged in
//! seven layers because they fail for different reasons and a failure has to be
//! attributable to one of them.
//!
//! | Layer | Asks | Cannot say |
//! | --- | --- | --- |
//! | [`profile`] | what does this byte of RAM mean | what is on screen |
//! | [`frame`] | what is drawn, and where in the level | whether it can be stood on |
//! | [`ring`] | what the game kept, not what it drew | what the cell was meant to be |
//! | [`resistance`] | what the game refused to let him through | what to do about it |
//! | [`affordances`] | what a body can act on right now | how to act |
//! | [`motion`] | what the object engine will do to a car on the next frame | whether the car matters to him, or he to it |
//! | [`ir`] | what the world is right now, in one language | what happens next |
//!
//! Each layer may use the ones above it and never a lower one, which is what makes
//! "the reader saw it and was wrong" a question with an answer. There is no
//! re-export at the crate root on purpose: a consumer's `use` line names the layer
//! it is asking, so a skill that has reached down for a tile number or a PPU
//! register says so in its own imports.
//!
//! Two modules are not layers either. [`cartridge`] is the check that the image under
//! the reader is the image this map was written for, which every layer depends on and
//! none of them can perform. [`checkpoint`] is a law over level data rather than a way
//! of reading a frame: the eleven maze checkpoints, the branch that judges a round of
//! three, and the rewind they issue, in the vocabulary [`loader`] already uses for the
//! loader head they key on.

#![forbid(unsafe_code)]

pub mod affordances;
pub mod blocks;
pub mod cannon;
pub mod cartridge;
pub mod checkpoint;
pub mod death;
pub mod frame;
pub mod hammer_bro;
pub mod ir;
pub mod lava_bubble;
pub mod layout;
pub mod loader;
pub mod motion;
pub mod paint;
pub mod piranha;
pub mod profile;
pub mod projectile;
pub mod resistance;
pub mod ring;
pub mod terrain;

pub mod spring;

pub mod lakitu;

pub mod firebar;

pub mod blooper;
pub mod bowser;

pub mod maze;

pub mod current;
pub mod swim;
pub mod swimming_fish;
