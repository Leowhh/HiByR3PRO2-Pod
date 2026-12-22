//! Shared player implementation. Only the device entry starts workers and opens hardware.

mod audio;
mod bluetooth;
mod boot_logo;
mod canvas;
mod cover;
mod cue;
mod current_cover;
mod dac;
mod eq;
mod font;
mod gbk;
mod media;
pub mod metadata;
mod motion;
mod peripherals;
mod phase;
mod playback;
mod shell;
mod system;
mod text_codec;
mod theme;
mod ui_sync;

mod runtime;
pub use runtime::run;
pub(crate) use runtime::{
    monotonic_us, read_i64, read_trim, ui_diag,
};

#[cfg(target_arch = "mips")]
pub(crate) use runtime::thread_cpu_us;

// The scene driver uses the same private UI contracts as the device, without
// exporting Shell internals or compiling the renderer into the MIPS player.
#[cfg(not(target_arch = "mips"))]
pub mod preview;

#[cfg(all(test, not(target_arch = "mips")))]
mod offline_replay;
