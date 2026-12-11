//! Blu-ray authoring engine (ChimeraCraftHD).
//!
//! Layered so each piece is usable on its own:
//! - `config`: typed, serde-friendly project settings with a legacy adapter
//! - `lacing`: native TrueHD + AC-3 frame lacer / paired-stream sync map
//! - `chapters`: chapter formats and IDR alignment
//! - `subtitles`: SRT/ASS parsing
//! - `pgs`: Blu-ray PGS (.sup) encoder
//! - `audio`: WAV decoding, resampling, LPCM big-endian output
//! - `x264` / `ffmpeg`: runtime-loaded codec libraries (no build-time deps)
//! - `manifest`: serde manifest and tsMuxeR `.meta`
//! - `pipeline`: end-to-end authoring run
//! - `disccraft`: hand-off to DiscCraft, which burns the disc
//! - `ui`: the in-app Blu-ray Authoring window

pub mod audio;
pub mod chapters;
pub mod config;
pub mod disccraft;
pub mod ffmpeg;
pub mod lacing;
pub mod manifest;
pub mod pgs;
pub mod pipeline;
pub mod subtitles;
pub mod ui;
pub mod x264;
