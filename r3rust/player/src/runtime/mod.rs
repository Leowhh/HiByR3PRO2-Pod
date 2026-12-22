//! Rust frontend for the HiBy R3 PRO II.
//!
//! The device is a 480x720 double-buffered framebuffer, evdev touch + keys, a TF card,
//! WiFi/Bluetooth radios and a battery gauge — essentially a pocket computer
//! without a modem. The UI is the gesture-driven shell in `shell`, rendered
//! with integer-only drawing into the framebuffer; audio is decoded in a
//! worker thread and played through alsa.

mod boot;
pub(crate) mod diagnostics;
pub(crate) mod display_policy;
mod event_loop;
mod keys;
mod memlog;
mod phase;
mod sampling;
mod script;
mod startup;
mod waveform;
mod workers;

pub use event_loop::run;

const BUILD: &str = env!("R3_SYSTEM_VERSION");
