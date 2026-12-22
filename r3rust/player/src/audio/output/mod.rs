//! ALSA negotiation, output ownership, standby, gain and PCM delivery.

use super::*;

pub(crate) mod wireless;

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_ACCESS_MMAP_INTERLEAVED: c_int = 0;

#[repr(C)]
struct ChannelArea {
    addr: *mut c_void,
    first: c_uint,
    step: c_uint,
}

const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

#[link(name = "asound")]
extern "C" {
    pub(in crate::audio) fn snd_pcm_open(
        pcm: *mut *mut c_void,
        name: *const c_char,
        stream: c_int,
        mode: c_int,
    ) -> c_int;
    fn snd_pcm_set_params(
        pcm: *mut c_void,
        format: c_int,
        access: c_int,
        channels: c_uint,
        rate: c_uint,
        soft_resample: c_int,
        latency: c_uint,
    ) -> c_int;
    fn snd_pcm_writei(pcm: *mut c_void, buf: *const c_void, frames: c_ulong) -> c_long;
    fn snd_pcm_recover(pcm: *mut c_void, err: c_int, silent: c_int) -> c_int;
    fn snd_pcm_drain(pcm: *mut c_void) -> c_int;
    pub(in crate::audio) fn snd_pcm_drop(pcm: *mut c_void) -> c_int;
    fn snd_pcm_start(pcm: *mut c_void) -> c_int;
    pub(in crate::audio) fn snd_pcm_prepare(pcm: *mut c_void) -> c_int;
    fn snd_pcm_delay(pcm: *mut c_void, delay: *mut c_long) -> c_int;
    fn snd_pcm_state(pcm: *mut c_void) -> c_int;
    fn snd_pcm_avail_update(pcm: *mut c_void) -> c_long;
    fn snd_pcm_wait(pcm: *mut c_void, timeout: c_int) -> c_int;
    fn snd_pcm_mmap_begin(
        pcm: *mut c_void,
        areas: *mut *const ChannelArea,
        offset: *mut c_ulong,
        frames: *mut c_ulong,
    ) -> c_int;
    fn snd_pcm_mmap_commit(pcm: *mut c_void, offset: c_ulong, frames: c_ulong) -> c_long;
    fn snd_pcm_close(pcm: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_get_format(p: *const c_void, format: *mut c_int) -> c_int;
    fn snd_pcm_hw_params_malloc(p: *mut *mut c_void) -> c_int;
    fn snd_pcm_hw_params_free(p: *mut c_void);
    fn snd_pcm_hw_params_any(pcm: *mut c_void, p: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_set_access(pcm: *mut c_void, p: *mut c_void, acc: c_int) -> c_int;
    fn snd_pcm_hw_params_set_format(pcm: *mut c_void, p: *mut c_void, fmt: c_int) -> c_int;
    fn snd_pcm_hw_params_set_channels(pcm: *mut c_void, p: *mut c_void, ch: c_uint) -> c_int;
    fn snd_pcm_hw_params_set_rate_near(
        pcm: *mut c_void,
        p: *mut c_void,
        rate: *mut c_uint,
        dir: *mut c_int,
    ) -> c_int;
    fn snd_pcm_hw_params_set_period_size_near(
        pcm: *mut c_void,
        p: *mut c_void,
        v: *mut c_ulong,
        dir: *mut c_int,
    ) -> c_int;
    fn snd_pcm_hw_params_set_buffer_size_near(
        pcm: *mut c_void,
        p: *mut c_void,
        v: *mut c_ulong,
    ) -> c_int;
    fn snd_pcm_hw_params(pcm: *mut c_void, p: *mut c_void) -> c_int;
    fn snd_pcm_hw_params_get_period_size(
        p: *const c_void,
        v: *mut c_ulong,
        dir: *mut c_int,
    ) -> c_int;
    fn snd_pcm_hw_params_get_buffer_size(p: *const c_void, v: *mut c_ulong) -> c_int;
    fn snd_pcm_sw_params_malloc(p: *mut *mut c_void) -> c_int;
    fn snd_pcm_sw_params_free(p: *mut c_void);
    fn snd_pcm_sw_params_current(pcm: *mut c_void, p: *mut c_void) -> c_int;
    fn snd_pcm_sw_params_set_start_threshold(pcm: *mut c_void, p: *mut c_void, v: c_ulong)
        -> c_int;
    fn snd_pcm_sw_params_set_stop_threshold(pcm: *mut c_void, p: *mut c_void, v: c_ulong) -> c_int;
    fn snd_pcm_sw_params_set_avail_min(pcm: *mut c_void, p: *mut c_void, v: c_ulong) -> c_int;
    fn snd_pcm_sw_params(pcm: *mut c_void, p: *mut c_void) -> c_int;
}

/// Drop queued audio and reset the stream (used for seeks).
pub(in crate::audio) fn pcm_flush(pcm: &mut Output) {
    let pcm = match pcm {
        Output::Local(p) => p.handle,
        Output::Bt(b) => {
            b.seek();
            return;
        }
        Output::Sleeping(_) => return,
    };
    unsafe {
        snd_pcm_drop(pcm);
        snd_pcm_prepare(pcm);
    }
}

/// 当前有线目标音量。仅已验证的 DAC 会话接管，其余使用软件增益。
static VOLUME: AtomicI32 = AtomicI32::new(45);
pub fn set_volume(v: i32) {
    VOLUME.store(v.clamp(0, 100), Ordering::Relaxed);
}

/// 写出前乘增益：左右同步、0 即静音。
/// 百分比直接映射到幅度（v/100），低音量段每一档都能听出变化。

// R3 Pro II accepts larger rings at hw_params time, but 192k stereo
// S24_LE showed startup EPIPE at 512 KiB and AIC DMA errors at 1 MiB.
// Cap both the request (including overrides) and the negotiated value.
pub(in crate::audio) const MAX_RING: c_ulong = 32_768;

pub(in crate::audio) fn ring_frames(rate: u32) -> c_ulong {
    if rate > 48_000 {
        MAX_RING
    } else {
        16_384
    }
}

pub(in crate::audio) fn requested_ring(frames: u64) -> c_ulong {
    frames.clamp(4096, MAX_RING as u64) as c_ulong
}

pub(in crate::audio) fn refill_priority(
    rate: u32,
    capacity: u32,
    queued: u32,
    current: i32,
) -> i32 {
    if rate <= 48000 || capacity == 0 {
        return 0;
    }
    // Hysteresis avoids setpriority on every write. Scale down thresholds
    // too if the driver could not grant the requested ring.
    let reserve = capacity.min(rate / 3);
    if rate >= 176_400 {
        // At 192 kHz even a full ring lasts only 171 ms. Compete with
        // UI nice -12 before the next FLAC block has to be decoded. Hold
        // the boost until the backlog clears, never spin or change policy.
        if queued < reserve / 2 {
            return -15;
        }
        if queued < reserve * 3 / 4 || (current < 0 && queued < reserve * 7 / 8) {
            return -12;
        }
        return 0;
    }
    if queued < reserve / 4 {
        -13
    } else if queued < reserve / 2 || (current < 0 && queued < reserve * 3 / 4) {
        -10
    } else {
        0
    }
}

// Kernel mem loses the codec/ALSA setup even when the jack GPIO stays the
// same. The UI requests a release during the existing standby grace period.
// Only the decoder touches ALSA. Count opens through close, including failures
// and overlapping shutdown, then atomically exclude new opens during mem.
pub(in crate::audio) struct PcmGate {
    state: AtomicU32,
}
const RELEASE_PCM: u32 = 1 << 30;
const IN_MEM: u32 = 1 << 31;
static LOCAL_PCM: PcmGate = PcmGate::new();
static MIXER_READY: AtomicBool = AtomicBool::new(false);

pub(in crate::audio) struct PcmUse(&'static PcmGate);
pub(crate) struct PcmStandby(&'static PcmGate);

impl PcmGate {
    pub(in crate::audio) const fn new() -> Self {
        Self {
            state: AtomicU32::new(0),
        }
    }
    pub(in crate::audio) fn acquire(&'static self) -> Option<PcmUse> {
        self.state
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |s| {
                (s & IN_MEM == 0).then_some(s + 1)
            })
            .ok()?;
        Some(PcmUse(self))
    }
    pub(in crate::audio) fn request(&'static self) -> PcmStandby {
        self.state.fetch_or(RELEASE_PCM, Ordering::AcqRel);
        PcmStandby(self)
    }
}
impl PcmUse {
    pub(in crate::audio) fn release_requested(&self) -> bool {
        self.0.state.load(Ordering::Acquire) & RELEASE_PCM != 0
    }
}
impl Drop for PcmUse {
    fn drop(&mut self) {
        self.0.state.fetch_sub(1, Ordering::AcqRel);
    }
}
impl PcmStandby {
    pub(crate) fn try_suspend(&self) -> bool {
        self.0
            .state
            .compare_exchange(RELEASE_PCM, IN_MEM, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    pub(crate) fn resumed(&self) {
        // The next successful prepare must run the board mixer setup once,
        // even if the user selected a different song after waking.
        MIXER_READY.store(false, Ordering::Release);
    }
}
impl Drop for PcmStandby {
    fn drop(&mut self) {
        self.0
            .state
            .fetch_and(!(RELEASE_PCM | IN_MEM), Ordering::AcqRel);
    }
}
pub(crate) fn prepare_standby() -> PcmStandby {
    LOCAL_PCM.request()
}

pub(in crate::audio) struct LocalPcm {
    pub(in crate::audio) usage: PcmUse,
    pub(in crate::audio) wide: bool,
    pub(in crate::audio) hardware: Option<crate::dac::HeadphoneVolume>,
    pub(in crate::audio) check_volume: bool,
    pub(in crate::audio) check_slider: bool,
    pub(in crate::audio) handle: *mut c_void,
    pub(in crate::audio) rate: u32,
    pub(in crate::audio) capacity: u32,
    pub(in crate::audio) start: c_long,
    pub(in crate::audio) mmap: bool,
    pub(in crate::audio) nice: i32,
    pub(in crate::audio) can_boost: bool,
    pub(in crate::audio) boosts: u32,
    pub(in crate::audio) min_queued: u32,
    pub(in crate::audio) xruns: u32,
    pub(in crate::audio) mute: bool,
    pub(in crate::audio) last_write_us: u64,
    pub(in crate::audio) max_gap_us: u64,
}

impl LocalPcm {
    pub(in crate::audio) fn priority(&mut self, next: i32) {
        if self.nice == next || !self.can_boost {
            return;
        }
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, next) } == 0 {
            if self.nice == 0 && next < 0 {
                self.boosts += 1;
            }
            self.nice = next;
        } else {
            self.can_boost = false;
            eprintln!(
                "audio: priority {next} failed: {}",
                std::io::Error::last_os_error()
            );
        }
    }
    fn observe(&mut self) {
        if self.rate <= 48000 {
            return;
        }
        if self.mute {
            let now = crate::monotonic_us();
            if self.last_write_us != 0 {
                self.max_gap_us = self.max_gap_us.max(now.saturating_sub(self.last_write_us));
            }
            self.last_write_us = now;
        }
        let mut frames: c_long = 0;
        if unsafe { snd_pcm_delay(self.handle, &mut frames) } == 0 {
            let queued = frames.max(0) as u32;
            if unsafe { snd_pcm_state(self.handle) } == 3 {
                self.min_queued = self.min_queued.min(queued);
            }
            let next = refill_priority(self.rate, self.capacity, queued, self.nice);
            if next < 0 && self.nice == 0 {
                wave::defer_reads();
            }
            self.priority(next);
        }
    }
    fn recover(&mut self, err: c_int, st: &Shared) -> bool {
        if err == -libc::EPIPE {
            self.xruns += 1;
        }
        eprintln!(
            "audio: recover err={err} at={}",
            st.pos_frames.load(Ordering::Relaxed)
        );
        let r = unsafe { snd_pcm_recover(self.handle, err, 1) };
        if r < 0 {
            st.output_error(format!("write/recover failed: {r}"));
            return false;
        }
        true
    }
}

pub(in crate::audio) enum Output {
    Local(LocalPcm),
    Bt(Box<wireless::Stream>),
    Sleeping(SleepingPcm),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio) struct SleepingPcm {
    pub(in crate::audio) channels: u32,
    pub(in crate::audio) rate: u32,
    pub(in crate::audio) wide: bool,
    pub(in crate::audio) buffer: c_ulong,
    pub(in crate::audio) mmap: bool,
    pub(in crate::audio) mute: bool,
}
impl SleepingPcm {
    pub(in crate::audio) fn open(self) -> Option<Output> {
        if wireless::endpoint().is_some() || !crate::dac::available() {
            return None;
        }
        eprintln!("audio: reopening paused PCM after standby");
        let (mut out, actual) = open_local(
            self.channels,
            self.rate,
            self.wide,
            self.buffer,
            self.mmap,
            self.mute,
        )?;
        // The paused decoder and filters still use the old negotiated rate.
        if actual != self.rate {
            eprintln!("audio: standby rate changed {} -> {actual}", self.rate);
            unsafe {
                close_output(&mut out);
            }
            return None;
        }
        Some(out)
    }
}

impl Output {
    pub(in crate::audio) fn release_for_sleep(
        &mut self,
        channels: u32,
        close: impl FnOnce(&mut Self) -> i32,
    ) -> Result<(), i32> {
        let Self::Local(p) = self else {
            return Ok(());
        };
        if !p.usage.release_requested() {
            return Ok(());
        }
        let saved = SleepingPcm {
            channels,
            rate: p.rate,
            wide: p.wide,
            buffer: p.capacity as c_ulong,
            mmap: p.mmap,
            mute: p.mute,
        };
        let rc = close(self);
        // snd_pcm_close consumes the handle even on error. Drop the lease
        // only after closing; all later seeks and teardown are handle-free.
        *self = Self::Sleeping(saved);
        eprintln!("audio: standby PCM released rc={rc}");
        if rc < 0 {
            Err(rc)
        } else {
            Ok(())
        }
    }
    pub(in crate::audio) fn restore_output(
        &mut self,
        open: impl FnOnce(SleepingPcm) -> Option<Self>,
    ) -> bool {
        if let Self::Sleeping(saved) = self {
            let Some(output) = open(*saved) else {
                return false;
            };
            *self = output;
        }
        true
    }

    pub(in crate::audio) fn gain(&mut self, st: &Shared) -> Option<i32> {
        let p = match self {
            Self::Local(p) => p,
            Self::Bt(_) => return Some(BT_VOLUME.load(Ordering::Relaxed)),
            Self::Sleeping(_) => return None,
        };
        let requested = VOLUME.load(Ordering::Relaxed);
        let value = if let Some(hw) = &mut p.hardware {
            // Silent QA alone exercises a small downward and upward step.
            let setting = if p.check_slider {
                // Exercise the actual touch path at a capped DAC setting.
                // Test mode always forces and checks zero PCM before write.
                (requested.clamp(0, 100) * 6 + 99) / 100
            } else if p.check_volume {
                let pos = st.pos_frames.load(Ordering::Relaxed);
                requested.min(if (p.rate..2 * p.rate).contains(&pos) {
                    3
                } else {
                    4
                })
            } else {
                requested
            };
            let Some(v) = hw.apply(setting) else {
                st.output_error("DAC 音量校验失败，已停止播放".into());
                st.finished.store(1, Ordering::Release);
                return None;
            };
            v
        } else {
            crate::dac::gain(requested)
        };
        Some(if p.mute { 0 } else { value })
    }
    pub(in crate::audio) unsafe fn finish(&mut self, drain: bool) -> i32 {
        match self {
            Output::Local(p) => {
                if drain {
                    snd_pcm_drain(p.handle)
                } else {
                    snd_pcm_drop(p.handle)
                }
            }
            Output::Bt(b) => b.stop(drain),
            Output::Sleeping(_) => 0,
        }
    }
}
static BT_VOLUME: AtomicI32 = AtomicI32::new(0);
pub fn set_wireless_volume(n: i32) {
    BT_VOLUME.store(n.clamp(0, 100), Ordering::Relaxed);
}
pub(in crate::audio) unsafe fn close_output(pcm: &mut Output) -> c_int {
    let pcm = match pcm {
        Output::Local(p) => {
            p.priority(0);
            p.hardware = None;
            if p.mute {
                eprintln!("audio: longest writer gap {}us", p.max_gap_us);
            }
            eprintln!(
                "audio: summary rate={} buffer={} min_queued={:?} boosts={} xruns={}",
                p.rate,
                p.capacity,
                (p.min_queued != u32::MAX).then_some(p.min_queued),
                p.boosts,
                p.xruns
            );
            p.handle
        }
        Output::Bt(b) => return b.stop(false),
        Output::Sleeping(_) => return 0,
    };
    crate::dac::closing();
    snd_pcm_close(pcm)
}

/// 打开 PCM 并按原厂参数配置。返回句柄和**实际协商到**的采样率——
/// 均衡器要按这个率算系数，而不是文件里的标称率。
pub(in crate::audio) fn open_pcm(channels: u32, rate: u32, wide: bool) -> Option<(Output, u32)> {
    let mute = std::env::var_os("R3_PCM_SILENT_TEST").is_some();
    if let Some(e) = wireless::endpoint() {
        if mute {
            return None;
        }
        let b = wireless::Stream::new(e, channels, rate, true)?;
        return Some((Output::Bt(Box::new(b)), rate));
    }
    // Lock the carrier for this PCM session, including seeks and pause/resume.
    let profile = eq::profile();
    let wide = wide
        || !profile.pure
        || (!profile.dac_volume
            && VOLUME.load(Ordering::Relaxed) != 100
            && !crate::dac::socket().2);
    if rate > 48000 {
        wave::defer_reads();
    }
    let requested = requested_ring(env_u64("R3_BUFFER", ring_frames(rate) as u64));
    let mmap = std::env::var("R3_AUDIO_ACC").as_deref() == Ok("mmap");
    open_local(channels, rate, wide, requested, mmap, mute).or_else(|| {
        if !mmap && requested <= 16384 {
            return None;
        }
        eprintln!("audio: retry stock ring / writei");
        open_local(channels, rate, wide, 16384, false, mute)
    })
}

fn open_local(
    channels: u32,
    rate: u32,
    wide: bool,
    requested: c_ulong,
    use_mmap: bool,
    mute: bool,
) -> Option<(Output, u32)> {
    let usage = LOCAL_PCM.acquire()?;
    // Board power must precede hw_params, which programs the audio clock.
    // Probe only the first local open at startup or after kernel mem.
    if !MIXER_READY.load(Ordering::Acquire) && !crate::dac::prepare_board() {
        return None;
    }
    let mut pcm: *mut c_void = std::ptr::null_mut();
    let dev = std::env::var("R3_AUDIO_DEV").unwrap_or_else(|_| "hw:0,0".to_string());
    eprintln!("audio: opening pcm {} (ch={} rate={})", dev, channels, rate);
    let nonblock = std::env::var_os("R3_AUDIO_NONBLOCK").is_some();
    let mode = if nonblock { 1 } else { 0 };
    eprintln!("audio: nonblock={}", nonblock);
    let mut rc = unsafe {
        snd_pcm_open(
            &mut pcm,
            CString::new(dev.as_str()).unwrap().as_ptr(),
            SND_PCM_STREAM_PLAYBACK,
            mode,
        )
    };
    eprintln!("audio: open {} rc={}", dev, rc);
    if rc < 0 {
        let alt = if dev == "hw:0,0" { "default" } else { "hw:0,0" };
        eprintln!("audio: opening pcm {}", alt);
        rc = unsafe {
            snd_pcm_open(
                &mut pcm,
                CString::new(alt).unwrap().as_ptr(),
                SND_PCM_STREAM_PLAYBACK,
                mode,
            )
        };
    }
    if rc < 0 {
        eprintln!("audio: snd_pcm_open failed: {}", rc);
        return None;
    }

    // Mirror the stock player's ALSA ioctls captured on 2026-12-10:
    // access RW_INTERLEAVED, format S24_LE (mask bit 6), file rate,
    // period 4096, buffer 16384, avail_min 1, start_threshold 8192.
    // Env overrides for bisecting: R3_PERIOD, R3_BUFFER,
    // R3_START, R3_AUDIO_ACC=mmap.
    let access = if use_mmap {
        SND_PCM_ACCESS_MMAP_INTERLEAVED
    } else {
        SND_PCM_ACCESS_RW_INTERLEAVED
    };
    // S24_LE is signed, right justified in a 32-bit slot. Never allow a
    // process-wide format override to reinterpret a decoder's buffer.
    let format: c_int = if wide { 6 } else { SND_PCM_FORMAT_S16_LE };
    let period: c_ulong = env_u64("R3_PERIOD", 4096) as c_ulong;
    let mut buffer = requested;
    let start_thr =
        env_u64("R3_START", (requested / 2) as u64).clamp(1, requested as u64) as c_ulong;
    eprintln!(
        "audio: access={} format={} period={} buffer={} start={}",
        access, format, period, buffer, start_thr
    );
    let mut got_rate: u32 = rate;

    unsafe {
        let mut hwp: *mut c_void = std::ptr::null_mut();
        if snd_pcm_hw_params_malloc(&mut hwp) < 0 || hwp.is_null() {
            eprintln!("audio: hw_params_malloc failed");
            snd_pcm_close(pcm);
            return None;
        }
        let mut bad = false;
        let mut r = snd_pcm_hw_params_any(pcm, hwp);
        eprintln!("audio: hw_params_any rc={}", r);
        bad |= r < 0;
        if !bad {
            r = snd_pcm_hw_params_set_access(pcm, hwp, access);
            eprintln!("audio: set_access({}) rc={}", access, r);
            bad |= r < 0;
        }
        if !bad {
            r = snd_pcm_hw_params_set_format(pcm, hwp, format);
            eprintln!("audio: set_format({}) rc={}", format, r);
            bad |= r < 0;
        }
        if !bad {
            r = snd_pcm_hw_params_set_channels(pcm, hwp, channels as c_uint);
            eprintln!("audio: set_channels({}) rc={}", channels, r);
            bad |= r < 0;
        }
        if !bad {
            let mut got: c_uint = rate;
            let mut dir: c_int = 0;
            r = snd_pcm_hw_params_set_rate_near(pcm, hwp, &mut got, &mut dir);
            eprintln!("audio: set_rate_near({}) rc={} -> {}", rate, r, got);
            got_rate = got;
            bad |= r < 0;
        }
        if !bad {
            let mut v = period;
            let mut dir: c_int = 0;
            r = snd_pcm_hw_params_set_period_size_near(pcm, hwp, &mut v, &mut dir);
            eprintln!("audio: set_period_near({}) rc={} -> {}", period, r, v);
            bad |= r < 0;
        }
        if !bad {
            let mut v = buffer;
            r = snd_pcm_hw_params_set_buffer_size_near(pcm, hwp, &mut v);
            eprintln!("audio: set_buffer_near({}) rc={} -> {}", buffer, r, v);
            bad |= r < 0;
        }
        if !bad {
            r = snd_pcm_hw_params(pcm, hwp);
            eprintln!("audio: hw_params rc={}", r);
            if r == 0 {
                let mut actual = -1;
                bad |= snd_pcm_hw_params_get_format(hwp, &mut actual) < 0 || actual != format;
                eprintln!("audio: negotiated format={actual} rate={got_rate} channels={channels}");
                let mut gp: c_ulong = 0;
                let mut gb: c_ulong = 0;
                snd_pcm_hw_params_get_period_size(hwp, &mut gp, std::ptr::null_mut());
                snd_pcm_hw_params_get_buffer_size(hwp, &mut gb);
                bad |= got_rate != rate || gp == 0 || gb < gp || gb > MAX_RING;
                buffer = gb;
                eprintln!("audio: negotiated period={} buffer={}", gp, gb);
            }
            bad |= r < 0;
        }
        snd_pcm_hw_params_free(hwp);
        if bad {
            eprintln!("audio: hw_params setup failed");
            snd_pcm_close(pcm);
            return None;
        }

        let mut swp: *mut c_void = std::ptr::null_mut();
        if snd_pcm_sw_params_malloc(&mut swp) < 0 || swp.is_null() {
            eprintln!("audio: sw_params_malloc failed");
            snd_pcm_close(pcm);
            return None;
        }
        let mut r2 = snd_pcm_sw_params_current(pcm, swp);
        eprintln!("audio: sw_params_current rc={}", r2);
        let st = start_thr.min(buffer);
        if r2 == 0 {
            r2 = snd_pcm_sw_params_set_avail_min(pcm, swp, 1);
            eprintln!("audio: set_avail_min(1) rc={}", r2);
        }
        if r2 == 0 {
            r2 = snd_pcm_sw_params_set_start_threshold(pcm, swp, st);
            eprintln!("audio: set_start_threshold({}) rc={}", st, r2);
        }
        if r2 == 0 {
            r2 = snd_pcm_sw_params_set_stop_threshold(pcm, swp, buffer);
            eprintln!("audio: set_stop_threshold({}) rc={}", buffer, r2);
        }
        if r2 == 0 {
            r2 = snd_pcm_sw_params(pcm, swp);
            eprintln!("audio: sw_params rc={}", r2);
        }
        snd_pcm_sw_params_free(swp);
        if r2 < 0 {
            eprintln!("audio: sw_params setup failed");
            snd_pcm_close(pcm);
            return None;
        }

        let pr = snd_pcm_prepare(pcm);
        eprintln!("audio: prepare rc={} state={}", pr, snd_pcm_state(pcm));
        if pr < 0 {
            snd_pcm_close(pcm);
            return None;
        }
    }
    init_mixer();
    crate::dac::apply(true);
    Some((
        Output::Local(LocalPcm {
            usage,
            handle: pcm,
            rate: got_rate,
            capacity: buffer as u32,
            start: start_thr.min(buffer) as c_long,
            wide,
            hardware: None,
            check_volume: mute && std::env::var_os("R3_TEST_DAC").is_some(),
            check_slider: mute && std::env::var("R3_TEST_DAC").as_deref() == Ok("slider"),
            mmap: use_mmap,
            nice: 0,
            can_boost: true,
            boosts: 0,
            min_queued: u32::MAX,
            xruns: 0,
            mute,
            last_write_us: 0,
            max_gap_us: 0,
        }),
        got_rate,
    ))
}

/// 打开 PCM 后按原厂 UI 的顺序写一遍 mixer 控件。
///
/// 驱动在 PCM 打开后不会自动恢复模拟通路，不写这一遍会出现
/// “PCM 处于 RUNNING、进度在走，但耳机完全没有输出”。控件当前值写前写后
/// 读回一样，起作用的是 put 回调本身，所以必须真的写一次。
fn init_mixer() {
    if MIXER_READY.swap(true, Ordering::AcqRel) {
        return;
    }
    const WRITES: &[(&str, &str)] = &[
        ("numid=9", "0"),
        ("numid=7", "0"),
        ("numid=5", "0"),
        ("numid=3", "0"),
        // DAC levels are programmed and checked as a pair at each prefill.
    ];
    for (id, value) in WRITES {
        let _ = std::process::Command::new("amixer")
            .args(["-c", "0", "cset", id, value])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    eprintln!("audio: mixer initialized");
}

/// 驱动首次写入后可能仍停在 PREPARED（不会自动 start），underrun 恢复后也会回到
/// PREPARED；两种情况都必须显式 start，否则 PCM 在"正在播放"的假象下永久静音。
fn ensure_running(pcm: *mut c_void, logged: &mut bool) {
    // SND_PCM_STATE_PREPARED = 2
    if unsafe { snd_pcm_state(pcm) } == 2 {
        let rc = unsafe { snd_pcm_start(pcm) };
        if !*logged {
            eprintln!("audio: start rc={} state={}", rc, unsafe {
                snd_pcm_state(pcm)
            });
            *logged = true;
        }
    }
}

// One contiguous span per call. Refresh the hardware pointer before
// *every* begin, including wraps and retries. Never advance past commit.
fn mmap_span(pcm: *mut c_void, data: &[u8], bpf: usize) -> c_long {
    unsafe {
        let ready = snd_pcm_avail_update(pcm);
        if ready <= 0 {
            return ready;
        }
        let mut areas = std::ptr::null();
        let mut off = 0;
        let mut n = (data.len() / bpf).min(ready as usize) as c_ulong;
        let rc = snd_pcm_mmap_begin(pcm, &mut areas, &mut off, &mut n);
        if rc < 0 {
            return rc as c_long;
        }
        if n == 0 {
            return 0;
        }
        let Some(area) = areas.as_ref() else {
            return -libc::EINVAL as c_long;
        };
        if area.addr.is_null()
            || area.step as usize != bpf * 8
            || area.first % 8 != 0
            || n as usize > data.len() / bpf
        {
            return -libc::EINVAL as c_long;
        }
        let dst = area
            .addr
            .cast::<u8>()
            .add((area.first / 8) as usize + off as usize * bpf);
        std::ptr::copy_nonoverlapping(data.as_ptr(), dst, n as usize * bpf);
        let committed = snd_pcm_mmap_commit(pcm, off, n);
        if committed > n as c_long {
            return -libc::EIO as c_long;
        }
        committed
    }
}

pub(in crate::audio) fn write_pcm(
    pcm: &mut Output,
    data: &mut [u8],
    channels: u32,
    st: &Shared,
    eqc: &mut EqChain,
) -> bool {
    eqc.set_channels(channels as usize);
    if !matches!(pcm,Output::Local(p) if !p.wide) {
        let mut lifted = std::mem::take(&mut eqc.lifted);
        expand16(data, &mut lifted);
        let ok = write24(pcm, &mut lifted, st, eqc);
        eqc.lifted = lifted;
        return ok;
    }
    // Sample the decoded signal before EQ/gain. No allocation, second read or PCM mutation.
    let level = peak16(data);
    st.peaks.record(
        st.pos_frames.load(Ordering::Relaxed),
        st.total_frames.load(Ordering::Relaxed),
        level,
    );
    let Some(level) = pcm.gain(st) else {
        return false;
    };
    let (volume, rg) = eqc.output_gain(level);
    eqc.filtered16(data);
    if rg == 32768 {
        apply_gain(data, volume);
    } else {
        for b in data.chunks_exact_mut(2) {
            let x = i16::from_le_bytes([b[0], b[1]]);
            let v = scale_pcm(x as i32, volume, rg).clamp(-32768, 32767) as i16;
            b.copy_from_slice(&v.to_le_bytes());
        }
    }
    eqc.tempo_write(pcm, data, 2, st, level)
}

pub(in crate::audio) fn write24(
    pcm: &mut Output,
    samples: &mut [i32],
    st: &Shared,
    eqc: &mut EqChain,
) -> bool {
    let first = st.pos_frames.load(Ordering::Relaxed) == 0;
    let Some(volume) = pcm.gain(st) else {
        return false;
    };
    let low = |buf: &[i32]| buf.iter().filter(|&&x| x & 255 != 0).count();
    let input = if first { low(samples) } else { 0 };
    let level = peak24(samples);
    st.peaks.record(
        st.pos_frames.load(Ordering::Relaxed),
        st.total_frames.load(Ordering::Relaxed),
        level,
    );
    let (v, rg) = eqc.output_gain(volume);
    eqc.filtered24(samples);
    if rg == 32768 {
        gain24(samples, v);
    } else {
        for x in samples.iter_mut() {
            *x = scale_pcm(*x, v, rg).clamp(-8388608, 8388607);
        }
    }
    if first {
        eprintln!(
            "audio: S24_LE samples={} low8_in={} low8_out={} volume={} eq={}",
            samples.len(),
            input,
            low(samples),
            volume,
            eq::enabled()
        );
    }
    // Target is little endian. Keep allocation and alignment in the i32 owner.
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(
            samples.as_mut_ptr().cast::<u8>(),
            std::mem::size_of_val(samples),
        )
    };
    eqc.tempo_write(pcm, bytes, 4, st, volume)
}

pub(in crate::audio) fn write_frames(
    pcm: &mut Output,
    data: &[u8],
    bpf: usize,
    st: &Shared,
    src: usize,
) -> bool {
    if bpf == 0 || data.len() % bpf != 0 {
        return false;
    }
    if data.is_empty() {
        st.pos_frames.fetch_add(src as u32, Ordering::Relaxed);
        return true;
    }
    let pcm = match pcm {
        Output::Local(p) => p,
        Output::Sleeping(_) => return false,
        Output::Bt(b) => {
            if !b.send(data, st) {
                if st.finished.load(Ordering::Acquire) == 0 {
                    st.output_error("蓝牙音频已断开".into());
                    st.finished.store(1, Ordering::Release);
                }
                return false;
            }
            st.pos_frames.fetch_add(src as u32, Ordering::Relaxed);
            return true;
        }
    };
    let local = pcm;
    if local.mute && data.iter().any(|&b| b != 0) {
        st.output_error("nonzero PCM during silent test".into());
        return false;
    }
    let pcm = local.handle;
    let total = data.len() / bpf;
    let mut done = 0usize;
    let mut retries = 0;
    while done < total {
        local.observe();
        let rest = &data[done * bpf..];
        let mut n = if local.mmap {
            mmap_span(pcm, rest, bpf)
        } else {
            unsafe { snd_pcm_writei(pcm, rest.as_ptr().cast(), (total - done) as c_ulong) }
        };
        if n <= 0 {
            retries += 1;
            if retries > 32 || st.finished.load(Ordering::Acquire) != 0 {
                return false;
            }
            if n == 0 || n == -libc::EAGAIN as c_long {
                n = unsafe { snd_pcm_wait(pcm, 50) } as c_long;
                if n >= 0 {
                    continue;
                }
            }
            if !local.recover(n as c_int, st) {
                return false;
            }
            continue;
        }
        retries = 0;
        done += n as usize;
        let advance = (((done as u64 * src as u64) / total as u64)
            - ((done - n as usize) as u64 * src as u64 / total as u64))
            as u32;
        st.pos_frames.fetch_add(advance, Ordering::Relaxed);
        let pos = st.pos_frames.load(Ordering::Relaxed);
        if pos >= 16384 && pos.saturating_sub(advance) < 16384 {
            let mut delay: c_long = 0;
            let rc = unsafe { snd_pcm_delay(pcm, &mut delay) };
            eprintln!(
                "audio: state={} delay={delay} rc={rc} written={pos}",
                unsafe { snd_pcm_state(pcm) }
            );
        }
        // Confirm RUNNING after a complete prefill. Do not force start after
        // just one small write, which can starve on a cold decoder/cache.
        if unsafe { snd_pcm_state(pcm) } == 2 {
            let mut delay: c_long = 0;
            if unsafe { snd_pcm_delay(pcm, &mut delay) } == 0 && delay >= local.start {
                ensure_running(pcm, &mut false);
            }
        }
        if done == total && st.pos_frames.load(Ordering::Relaxed) == n as u32 {
            eprintln!("audio: write ok frames={n} state={}", unsafe {
                snd_pcm_state(pcm)
            });
        }
    }
    true
}

// Publish just the low word of monotonic microseconds on MIPS32. Signed
// wrapping distance is valid for this short window. A stale slot can never
// defer a low-water buffer or loop indefinitely.
static NEXT_FLIP: AtomicU32 = AtomicU32::new(0);
pub(crate) fn reserve_flip(us: u64) {
    NEXT_FLIP.store(us as u32, Ordering::Relaxed);
}

fn budget(remaining: i32, queued: i64, rate: u32, boundary: bool) -> u64 {
    // A 4096-sample FLAC block may occupy almost half a refresh on X1600.
    // Defer this burst only with >100 ms queued. Keep the low-water escape.
    let headroom = if boundary && queued * 10 > rate as i64 {
        8500
    } else if boundary {
        4800
    } else if queued * 10 > rate as i64 {
        3200
    } else {
        1300
    };
    if remaining < 0 || remaining > headroom || queued * 1000 < rate as i64 * 50 {
        return 0;
    }
    remaining as u64 + 500
}

#[test]
fn ample_audio_reserve_only() {
    assert_eq!(budget(7800, 12000, 44100, true), 8300);
    assert_eq!(budget(7800, 12000, 192000, true), 0);
    assert_eq!(budget(7800, 12000, 44100, false), 0);
    assert_eq!(budget(3000, 12000, 44100, false), 3500);
    assert_eq!(budget(3000, 2400, 44100, false), 0);
    assert_eq!(budget(400, 1200, 44100, true), 0);
    assert_eq!(budget(-10, 12000, 44100, true), 0);
}

pub(in crate::audio) fn yield_to_flip(pcm: &mut Output, rate: u32, boundary: bool) {
    // At high rates the decoder has much less slack per FLAC block.
    // Let the normal scheduler prioritize UI without an extra sleep.
    if rate > 48000 {
        return;
    }
    let pcm = match pcm {
        Output::Local(p) => p.handle,
        Output::Bt(_) | Output::Sleeping(_) => return,
    };
    let target = NEXT_FLIP.load(Ordering::Relaxed);
    if target == 0 {
        return;
    }
    let left = || target.wrapping_sub(crate::monotonic_us() as u32) as i32;
    let window = if boundary { 8500 } else { 3200 };
    if !(0..=window).contains(&left()) {
        return;
    }
    let mut frames: c_long = 0;
    if unsafe { snd_pcm_delay(pcm, &mut frames) } == 0 {
        let pause = budget(left(), frames as i64, rate, boundary);
        if pause > 0 {
            std::thread::sleep(Duration::from_micros(pause));
        }
    }
}

/// Open and close both PCM names without configuring anything, printing the
/// return codes. Used to find out which call wedges the audio driver.
pub fn probe() {
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    for name in ["default", "hw:0,0"] {
        let mut pcm: *mut c_void = std::ptr::null_mut();
        eprintln!("probe: open {} ...", name);
        let rc = unsafe {
            snd_pcm_open(
                &mut pcm,
                CString::new(name).unwrap().as_ptr(),
                SND_PCM_STREAM_PLAYBACK,
                0,
            )
        };
        eprintln!("probe: open {} rc={}", name, rc);
        if rc >= 0 {
            unsafe { snd_pcm_close(pcm) };
            eprintln!("probe: closed {}", name);
        }
    }
    eprintln!("probe: done");
}

/// Step-by-step PCM bring-up on "default": open, configure 48 kHz S16 stereo,
/// write ~100 ms of silence, drain, close. Logs every step so a hang can be
/// located after the next boot.
pub fn probe_params() {
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    let mut pcm: *mut c_void = std::ptr::null_mut();
    eprintln!("probe2: open default");
    let mut rc = unsafe {
        snd_pcm_open(
            &mut pcm,
            CString::new("default").unwrap().as_ptr(),
            SND_PCM_STREAM_PLAYBACK,
            0,
        )
    };
    eprintln!("probe2: open rc={}", rc);
    if rc < 0 {
        return;
    }
    let rate: u32 = std::env::var("R3_AUDIO_RATE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(48_000);
    let ch: c_uint = std::env::var("R3_AUDIO_CH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    eprintln!("probe2: set_params {} S16_LE {}ch", rate, ch);
    rc = unsafe {
        snd_pcm_set_params(
            pcm,
            SND_PCM_FORMAT_S16_LE,
            SND_PCM_ACCESS_RW_INTERLEAVED,
            ch,
            rate,
            1,
            200_000,
        )
    };
    eprintln!("probe2: set_params rc={}", rc);
    if rc >= 0 {
        let silence = vec![0u8; 4096 * 4];
        eprintln!("probe2: writei 4096 frames");
        let n = unsafe { snd_pcm_writei(pcm, silence.as_ptr() as *const c_void, 4096) };
        eprintln!("probe2: writei rc={}", n);
        eprintln!("probe2: drop");
        let d = unsafe { snd_pcm_drop(pcm) };
        eprintln!("probe2: drop rc={}", d);
    }
    eprintln!("probe2: close");
    unsafe { snd_pcm_close(pcm) };
    eprintln!("probe2: done");
}
