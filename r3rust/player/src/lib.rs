//! Shared player implementation. Only the device entry starts workers and opens hardware.

mod audio;
mod cover;
mod cue;
pub(crate) use audio::dsp::eq;
mod gbk;
mod media;
pub mod metadata;
mod shell;
// The host lends native applications the API. Its window manager stays private.
pub use shell::music;
mod system;
mod text_codec;
mod ui_sync;

mod platform;
pub(crate) use platform::dac;

mod graphics;
pub(crate) use graphics::{canvas, font, motion, theme};

mod services;

mod runtime;
pub(crate) use platform::io::{read_i64, read_trim};
#[cfg(target_arch = "mips")]
pub(crate) use runtime::diagnostics::thread_cpu_us;
pub(crate) use runtime::diagnostics::{monotonic_us, ui_diag};
pub use runtime::run;

// The scene driver uses the same private UI contracts as the device, without
// exporting Shell internals or compiling the renderer into the MIPS player.
#[cfg(not(target_arch = "mips"))]
pub mod preview;

#[cfg(all(test, not(target_arch = "mips")))]
mod offline_replay;
