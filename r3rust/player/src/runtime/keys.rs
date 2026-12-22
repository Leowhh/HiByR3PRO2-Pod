//! Physical key policy, wired controls and guarded volume repeat.

use crate::platform::dac;
use crate::platform::evdev::{
    KEY_NEXTSONG, KEY_PLAYPAUSE, KEY_PREVIOUSSONG, KEY_VOLUMEDOWN, KEY_VOLUMEUP,
};
use crate::shell::Shell;
use crate::{audio, shell};
use std::os::raw::c_int;

pub(super) fn remote_allowed(code: u16, enabled: bool, jacks: shell::Jacks) -> bool {
    enabled
        && matches!(jacks, shell::Jacks::Phones | shell::Jacks::Both)
        && matches!(
            code,
            KEY_PLAYPAUSE | KEY_NEXTSONG | KEY_PREVIOUSSONG | KEY_VOLUMEUP | KEY_VOLUMEDOWN
        )
}
// The ADC keyboard sends edges, not a reliable autorepeat stream. Drain
// input first and confirm EVIOCGKEY before each repeat, including after a
// stall. A lost release must never turn into a run up to the volume limit.
pub(super) struct VolumeButton {
    pub(super) fd: c_int,
    pub(super) code: u16,
    pub(super) next: u64,
    pub(super) repeated: bool,
    pub(super) lit: bool,
    pub(super) epoch: u32,
    pub(super) wireless: Option<String>,
}

impl VolumeButton {
    pub(super) fn new(fd: c_int, code: u16, now: u64, lit: bool, h: &Shell) -> Self {
        Self {
            fd,
            code,
            next: now + 400,
            repeated: false,
            lit,
            epoch: dac::socket().3,
            wireless: h.device.wireless.as_ref().map(|w| w.mac.clone()),
        }
    }

    pub(super) fn valid(&self, lit: bool, h: &Shell) -> bool {
        self.lit == lit
            && self.epoch == dac::socket().3
            && self.wireless.as_deref() == h.device.wireless.as_ref().map(|w| w.mac.as_str())
    }

    pub(super) fn held(&self) -> bool {
        // EVIOCGKEY(16) covers key codes 0..127. MIPS uses _IOC_READ=2
        // and a 13-bit size field, unlike the host's 14-bit field.
        #[cfg(target_arch = "mips")]
        const QUERY: u32 = 0x4010_4518;
        #[cfg(not(target_arch = "mips"))]
        const QUERY: u32 = 0x8010_4518;
        let mut map = [0u8; 16];
        let n = unsafe { libc::ioctl(self.fd, QUERY as _, map.as_mut_ptr()) };
        let key = self.code as usize;
        n > (key / 8) as i32 && map[key / 8] & (1 << (key % 8)) != 0
    }

    pub(super) fn tick(&mut self, now: u64, held: impl FnOnce(&Self) -> bool) -> Option<bool> {
        if now < self.next {
            return Some(false);
        }
        if !held(self) {
            return None;
        }
        self.next = now + 100; // never replay missed ticks in a burst
        self.repeated = true;
        Some(true)
    }
}

pub(super) fn volume_permitted(
    guarded: &mut Option<(c_int, u16, u64)>,
    fd: c_int,
    code: u16,
    now: u64,
    protected: bool,
) -> bool {
    let ok = !protected
        || guarded.is_some_and(|(source, key, t)| {
            source == fd && key == code && now.saturating_sub(t) < 700
        });
    *guarded = protected.then_some((fd, code, now));
    ok
}

pub(super) fn volume_key(
    h: &mut Shell,
    code: u16,
    repeat: bool,
    now: u64,
    lit: bool,
    trace: bool,
) -> bool {
    if h.device.line || (h.device.wireless.is_none() && dac::socket().2) {
        if lit && !repeat {
            h.show_toast("LO · 固定电平".into());
        }
        return false;
    }
    let step = if repeat {
        1
    } else {
        [1, 2, 5][h.prefs.get("step").clamp(0, 2) as usize]
    };
    let v = (h.vol + if code == KEY_VOLUMEUP { step } else { -step }).clamp(0, h.cap());
    h.hud_volume(v, now);
    if h.device.wireless.is_none() {
        audio::set_volume(v);
    }
    if trace {
        eprintln!("volume-key ms={now} code={code} repeat={repeat} level={v}");
    }
    v > 0 && v < h.cap()
}
