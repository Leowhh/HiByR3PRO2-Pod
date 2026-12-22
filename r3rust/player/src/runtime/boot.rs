//! Installed path policy and non-interactive device diagnostics.

use crate::platform::io::background_priority;
use crate::platform::io::read_i64;
use crate::platform::peripherals;
use crate::runtime::sampling::local_date;
use crate::runtime::BUILD;
use crate::services::library::{inspect_card, mounted_at, MOUNT_POINT};
use crate::shell;
#[cfg(target_arch = "mips")]
use crate::{audio, platform::dac};
use std::path::Path;

pub(super) fn installed_player(path: &Path) -> bool {
    path == Path::new("/usr/lib/lyra666/r3player.bin")
        || path == Path::new("/usr/data/lyra666/r3player.bin")
}

#[test]
fn only_installed_players_may_sync_boot_theme() {
    assert!(installed_player(Path::new("/usr/lib/lyra666/r3player.bin")));
    assert!(installed_player(Path::new(
        "/usr/data/lyra666/r3player.bin"
    )));
    assert!(!installed_player(Path::new("/usr/data/r3dev/r3player.bin")));
    assert!(!installed_player(Path::new(
        "/usr/data/lyra666/r3player.new"
    )));
    assert!(!installed_player(Path::new("/tmp/r3player.bin")));
}

pub(super) fn preflight() -> bool {
    // Also used by the host and device to reject incompatible MIPS builds.
    eprintln!("LYRA_R3PROII_XRGB8888_V1");
    if std::env::var_os("R3_CARD_CHECK").is_some() {
        // Enumeration only. Do not mount, publish, read tags, or touch the running UI.
        background_priority();
        if !mounted_at(MOUNT_POINT) {
            std::process::exit(2);
        }
        let Some(items) = inspect_card(Path::new(MOUNT_POINT)) else {
            std::process::exit(3)
        };
        eprintln!("card check {BUILD}: {} audio and cue files", items.len());
        return true;
    }
    if std::env::var_os("R3_BOARD_INFO").is_some() {
        let plugged =
            read_i64("/sys/class/power_supply/fusb302-typec-source-power/online") == Some(1);
        eprintln!(
            "board: {:?} Shanghai={:?} UTC={:?} LED={:?} temp={:?}",
            peripherals::bus(plugged),
            local_date(31),
            local_date(15),
            read_i64(shell::board::LED_PATH),
            read_i64("/sys/class/power_supply/mp2731-charger/temp")
        );
        return true;
    }
    #[cfg(target_arch = "mips")]
    if std::env::var_os("R3_DAC_SELFTEST").is_some() {
        std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
        std::process::exit(if dac::selftest() { 0 } else { 1 });
    }
    #[cfg(target_arch = "mips")]
    if let Ok(path) = std::env::var("R3_WAVE_CHECK") {
        std::process::exit(if audio::wave::probe(path) { 0 } else { 1 })
    }
    #[cfg(target_arch = "mips")]
    if std::env::var_os("R3_TEMPO_SELFTEST").is_some() {
        std::process::exit(if audio::check_tempo() { 0 } else { 1 });
    }
    #[cfg(target_arch = "mips")]
    if std::env::var_os("R3_EQ_SELFTEST").is_some() {
        std::process::exit(if audio::check_graphic_eq() { 0 } else { 1 });
    }
    false
}
