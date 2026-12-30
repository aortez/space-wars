//! Offline stage-play narration synthesis, audio mixing, output-path guards,
//! and atomic `ffmpeg` MP4 encoding shared with the `engine-client` binary.

pub mod audio;
pub mod bubbles;
pub mod encode;
pub mod sfx;
pub mod timeline;
