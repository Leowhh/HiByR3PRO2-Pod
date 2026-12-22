//! Linux input ABI and event timestamps in the presentation clock domain.

pub(crate) const EV_SYN: u16 = 0;
pub(crate) const EV_KEY: u16 = 1;
pub(crate) const EV_ABS: u16 = 3;
pub(crate) const ABS_MT_POSITION_X: u16 = 0x35;
pub(crate) const ABS_MT_POSITION_Y: u16 = 0x36;
pub(crate) const ABS_MT_TRACKING_ID: u16 = 0x39;
pub(crate) const BTN_TOUCH: u16 = 0x14a;
pub(crate) const KEY_POWER: u16 = 116;
pub(crate) const KEY_VOLUMEDOWN: u16 = 114;
pub(crate) const KEY_VOLUMEUP: u16 = 115;
pub(crate) const KEY_NEXTSONG: u16 = 163;
pub(crate) const KEY_PLAYPAUSE: u16 = 164;
pub(crate) const KEY_PREVIOUSSONG: u16 = 165;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct InputEvent {
    pub(crate) tv_sec: i32,
    pub(crate) tv_usec: i32,
    pub(crate) type_: u16,
    pub(crate) code: u16,
    pub(crate) value: i32,
}

pub(crate) fn realtime_us() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &mut ts) };
    ts.tv_sec.max(0) as u64 * 1_000_000 + ts.tv_nsec.max(0) as u64 / 1_000
}

/// evdev 时间戳在不同内核/驱动上可能来自 monotonic 或 realtime。只接受
/// 与其中一个当前时钟相近的样本；realtime 先换算到 monotonic，随后输入
/// 延迟、手势速度和 CSV 都使用同一时钟域。
fn event_time_to_mono_us(event_us: u64, mono_now: u64) -> Option<u64> {
    map_event_time(event_us, mono_now, realtime_us)
}

pub(crate) fn map_event_time(
    event_us: u64,
    mono_now: u64,
    real: impl FnOnce() -> u64,
) -> Option<u64> {
    if event_us == 0 {
        return None;
    }
    if let Some(age) = mono_now.checked_sub(event_us) {
        if age <= 60_000_000 {
            return Some(event_us);
        }
    }
    let age = real().checked_sub(event_us)?;
    if age > 60_000_000 {
        return None;
    }
    mono_now.checked_sub(age)
}

impl InputEvent {
    pub(crate) fn mono_time(&self, now: u64) -> Option<u64> {
        if self.tv_sec < 0 || !(0..1_000_000).contains(&self.tv_usec) {
            return None;
        }
        event_time_to_mono_us(self.tv_sec as u64 * 1_000_000 + self.tv_usec as u64, now)
    }
}
