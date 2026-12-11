//! HD audio authoring suite: shared core plus three modules (Encoder, StreamPlayer, StreamTools).
// Feature-length audio needs more memory and larger files than 32 bits allow.
#[cfg(not(target_pointer_width = "64"))]
compile_error!("This program is 64-bit only.");

pub mod atmos;
pub mod audio;
pub mod autoimport;
pub mod codec;
pub mod container;
pub mod encode;
pub mod external;
pub mod folder;
pub mod formats;
pub mod import;
pub mod joc;
mod joc_tables;
pub mod pbr;
pub mod player;
pub mod props;
pub mod queue;
pub mod settings;
pub mod streamtools;
pub mod timecode;
pub mod ui;
pub mod xll;
