//! Processing, ReplayGain, native EQ and tempo conversion.

use super::*;

pub(crate) mod eq;
mod rate;

// 均衡器同样是硬浮点 C（native/r3eq/r3_eq.c），接口只用指针与整数。
extern "C" {
    pub(in crate::audio) fn r3eq_new() -> *mut c_void;
    pub(in crate::audio) fn r3eq_output_gain(eq: *mut c_void, volume: c_int, replay_q15: c_int);
    pub(in crate::audio) fn r3eq_free(eq: *mut c_void);
    fn r3eq_reset(eq: *mut c_void);
    pub(in crate::audio) fn r3eq_attack(eq: *mut c_void, gain_mdb: c_int);
    pub(in crate::audio) fn r3eq_auto_preamp(
        n: c_int,
        hz: *const i32,
        g: *const i32,
        shape: *const i32,
        rate: c_int,
        channels: c_int,
        attack: c_int,
    ) -> c_int;
    pub(in crate::audio) fn r3eq_config(
        eq: *mut c_void,
        bands: c_int,
        hz: *const c_int,
        gain_mdb: *const c_int,
        pre_mdb: c_int,
        rate: c_int,
        channels: c_int,
        shape: *const c_int,
    ) -> c_int;
    pub(in crate::audio) fn r3eq_process24(
        eq: *mut c_void,
        pcm: *mut i32,
        frames: c_int,
        channels: c_int,
    );
    pub(in crate::audio) fn r3eq_process(
        eq: *mut c_void,
        pcm: *mut i16,
        frames: c_int,
        channels: c_int,
    );
}

// Offline measurement on the actual target executable, without opening ALSA.
#[cfg(target_arch = "mips")]
pub(crate) fn check_tempo() -> bool {
    let mut fx = rate::Rate::default();
    for (hz, size) in [(44100usize, 2usize), (192000, 4)] {
        let mut tone = Vec::with_capacity(hz * size * 2);
        // Reuse a periodic block so the soft-float target computes very few sines.
        for i in 0..hz / 20 {
            let x = ((std::f64::consts::TAU * 440. * i as f64 / hz as f64).sin()
                * if size == 4 { 7200001. } else { 30000. }) as i32;
            for v in [x, -x] {
                tone.extend_from_slice(&v.to_le_bytes()[..size]);
            }
        }
        for index in 0..8 {
            let speed = eq::Profile::new(|k| if k == "rate" { index } else { 0 }).speed;
            let mut count = 0usize;
            let mut last = 0;
            let mut crossings = 0;
            let mut start = 0;
            let mut stop = 0;
            let frames = (hz * 100).div_ceil(speed);
            let mut inspect = |out: &[u8]| {
                for frame in out.chunks_exact(size * 2) {
                    let x = if size == 2 {
                        i16::from_le_bytes([frame[0], frame[1]]) as i32
                    } else {
                        i32::from_le_bytes(frame[..4].try_into().unwrap())
                    };
                    if count >= hz / 20 && count < frames - hz / 20 && last <= 0 && x > 0 {
                        if crossings == 0 {
                            start = count;
                        }
                        stop = count;
                        crossings += 1;
                    }
                    count += 1;
                    last = x;
                }
            };
            for _ in 0..20 {
                for data in tone.chunks_mut(2 * size * 1024) {
                    inspect(fx.process(data, 2, size, hz as u32, speed, false));
                }
            }
            inspect(fx.finish().0);
            if stop <= start || frames != count {
                return false;
            }
            let mhz = (crossings - 1) as u64 * hz as u64 * 1000 / (stop - start) as u64;
            println!("tempo rate={hz} speed={speed}% frames={count} pitch={mhz}mHz");
            if !(438000..=442000).contains(&mhz) {
                return false;
            }
        }
    }
    true
}

pub(in crate::audio) fn replay_gain(tag: Option<&str>) -> i32 {
    let db = tag
        .and_then(|s| s.split_whitespace().next()?.parse::<f32>().ok())
        .filter(|x| x.is_finite())
        .unwrap_or(0.)
        .clamp(-36., 12.);
    (32768. * 10f32.powf(db / 20.)).round() as i32
}
// Q15 cap at unity output peak. With no trustworthy peak assume a full
// scale source. Account for listening volume before limiting ReplayGain.
pub(in crate::audio) fn peak_cap(tag: Option<&str>) -> i32 {
    let peak = tag
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|&v| v.is_finite() && v > 0.0)
        .unwrap_or(1.0);
    (32768.0 / peak).min(131072.0) as i32
}

/// 一条输出流持有的滤波器实例。
///
/// 历史样本（biquad 状态）属于这条 PCM，不能跨流复用，所以每个解码线程
/// 各建一个。系数按**实际协商到的采样率**现算，96K/192K 的高采样率文件
/// 照样按自己的原生率处理，不需要重采样。
pub struct EqChain {
    pub(in crate::audio) lifted: Vec<i32>,
    pub(in crate::audio) pure: bool,
    envelope: rate::Envelope,
    feeding: bool,
    pub(in crate::audio) matrix: [i32; 4],
    active: bool,
    rate_fx: rate::Rate,
    speed: usize,
    rg: [i32; 3],
    gain: i32,
    caps: [i32; 3],
    cap: i32,
    pub(in crate::audio) raw: *mut c_void,
    pub(in crate::audio) version: u32,
    pub(in crate::audio) rate: u32,
    pub(in crate::audio) channels: usize,
    /// 关掉或被 seek 打断后历史样本已失效，下次启用要重新配置并清状态。
    stale: bool,
}

pub(in crate::audio) fn mix_pair(m: [i32; 4], l: i32, r: i32) -> (i32, i32) {
    let dot = |a: i32, b: i32| ((a as i64 * l as i64 + b as i64 * r as i64) / 32768) as i32;
    (dot(m[0], m[1]), dot(m[2], m[3]))
}
impl EqChain {
    pub(super) fn set_channels(&mut self, channels: usize) {
        if self.channels != channels {
            self.channels = channels;
            self.stale = true;
        }
    }

    pub(in crate::audio) fn set_replay_gain(&mut self, gains: [i32; 3], caps: [i32; 3]) {
        self.rg = gains;
        self.caps = caps;
        self.stale = true;
    }

    pub(in crate::audio) fn new(rate: u32, channels: usize) -> EqChain {
        let mut c = EqChain {
            lifted: Vec::new(),
            pure: false,
            envelope: Default::default(),
            feeding: false,
            matrix: [32768, 0, 0, 32768],
            active: false,
            rate_fx: Default::default(),
            speed: 100,
            rg: [32768; 3],
            gain: 32768,
            caps: [32768; 3],
            cap: 32768,
            raw: unsafe { r3eq_new() },
            version: 0,
            rate,
            channels,
            stale: true,
        };
        c.sync();
        c
    }

    pub(in crate::audio) fn flush_rate(&mut self, pcm: &mut Output, st: &Shared) -> bool {
        let (output, size) = self.rate_fx.finish();
        if output.is_empty() {
            return true;
        }
        self.envelope.apply(
            output,
            size,
            self.channels,
            self.rate,
            st.playing.load(Ordering::Acquire) == PAUSED,
        );
        write_frames(pcm, output, size * self.channels, st, 0)
    }
    pub(in crate::audio) fn tempo_write(
        &mut self,
        pcm: &mut Output,
        data: &mut [u8],
        size: usize,
        st: &Shared,
        volume: i32,
    ) -> bool {
        let bpf = self.channels * size;
        if bpf == 0 {
            return false;
        }
        let frames = data.len() / bpf;
        let paused = st.playing.load(Ordering::Acquire) == PAUSED;
        let output = self
            .rate_fx
            .process(data, self.channels, size, self.rate, self.speed, paused);
        self.envelope
            .apply(output, size, self.channels, self.rate, paused);
        let ok = write_frames(pcm, output, bpf, st, frames);
        let mut flags = 0;
        if ok && !paused && !output.is_empty() {
            if self.pure {
                flags |= crate::media::PURE_ACTIVE;
            }
            if let Output::Local(p) = pcm {
                if !p.mute && p.hardware.is_some() {
                    flags |= crate::media::DAC_VOLUME;
                }
                if self.pure
                    && !p.mute
                    && volume == 100
                    && p.rate == st.rate.load(Ordering::Relaxed)
                    && self.channels as u32 == st.channels.load(Ordering::Relaxed)
                    && st.bits.load(Ordering::Relaxed) == (size * 8) as u32
                {
                    flags |= crate::media::PCM_EXACT;
                }
            }
        }
        st.path_flags.store(flags, Ordering::Release);
        ok
    }

    // Called between complete writes on the decoder thread only. Let the
    // optional fade finish, then drain exactly once. A long pause must not
    // leave a RUNNING DMA ring starving, nor skip frames already accounted for.
    pub(in crate::audio) fn waiting(&mut self, pcm: &mut Output, st: &Shared) -> bool {
        let wait = self
            .envelope
            .waiting(st.playing.load(Ordering::Acquire) == PAUSED);
        let mut fault = None;
        if wait && self.feeding {
            if !self.flush_rate(pcm, st) {
                st.finished.store(1, Ordering::Release);
                return true;
            }
            self.feeding = false;
            st.path_flags.store(0, Ordering::Release);
            let d = unsafe { pcm.finish(true) };
            let p = match pcm {
                Output::Local(p) => {
                    p.priority(0);
                    p.last_write_us = 0;
                    if d < 0 {
                        unsafe {
                            snd_pcm_drop(p.handle);
                        }
                    }
                    p.hardware = None; // retire the old ramp before releasing the DAC
                    crate::dac::parked();
                    unsafe { snd_pcm_prepare(p.handle) }
                }
                Output::Bt(_) | Output::Sleeping(_) => 0,
            };
            eprintln!(
                "audio: parked drain={d} prepare={p} at={}",
                st.pos_frames.load(Ordering::Relaxed)
            );
            if d < 0 || p < 0 {
                fault = Some(format!("pause failed drain={d} prepare={p}"));
            }
        } else if !wait && !self.feeding {
            // Rebuild only the output. The decoder, exact frame position, CUE
            // range and EQ history are still owned by this thread.
            if !pcm.restore_output(SleepingPcm::open) {
                fault = Some("唤醒后无法重新打开音频输出".into());
            } else if st.finished.load(Ordering::Acquire) != 0
                || st.playing.load(Ordering::Acquire) == PAUSED
            {
                // Stop, pause or unplug may have arrived during ALSA setup.
                return true;
            } else if matches!(pcm, Output::Bt(_)) || crate::dac::begin_audio() {
                if let Output::Local(p) = pcm {
                    p.hardware = if p.check_volume || (!p.mute && eq::profile().dac_volume) {
                        crate::dac::HeadphoneVolume::start()
                    } else {
                        None
                    };
                }
                self.feeding = true;
            } else {
                fault = Some(
                    if crate::dac::socket().0 == crate::platform::board::Jacks::Empty {
                        "请先连接耳机".into()
                    } else {
                        "输出校验失败，请检查接口".into()
                    },
                );
            }
        }
        if wait && !self.feeding && fault.is_none() {
            if let Err(rc) =
                pcm.release_for_sleep(self.channels as u32, |out| unsafe { close_output(out) })
            {
                fault = Some(format!("休眠前无法关闭音频输出 ({rc})"));
            }
        }
        if let Some(msg) = fault {
            st.output_error(msg);
            st.finished.store(1, Ordering::Release);
            return true;
        }
        wait
    }

    /// seek/换源后清掉滤波器历史，避免旧样本拖出爆音。
    pub(in crate::audio) fn reset(&mut self) {
        self.rate_fx.reset();
        if !self.raw.is_null() {
            unsafe { r3eq_reset(self.raw) };
        }
        self.stale = false;
    }

    pub(in crate::audio) fn sync(&mut self) {
        if self.raw.is_null() || self.channels == 0 || self.channels > 2 {
            return;
        }
        let v = eq::version();
        if v == self.version && !self.stale {
            return;
        }
        let first_config = self.version == 0;
        self.version = v;
        self.stale = false;
        let eq::Monitor(p, on, g, pre) = eq::active();
        if p.pure != self.pure {
            self.pure = p.pure;
            self.rate_fx.reset();
            self.envelope = Default::default();
        }
        self.envelope.enabled = p.fade;
        self.matrix = p.matrix;
        self.speed = p.speed;
        self.gain = self.rg[p.rg];
        self.cap = self.caps[p.rg];
        let (a, n, cut) = p.bands(self.rate, on, g, pre);
        let hz = a.map(|v| v.0);
        let mdb = a.map(|v| v.1);
        let shape = a.map(|v| v.2);
        let manual = on
            && ((p.kind == 0 && p.manual)
                || (p.kind == 2 && p.studio.is_some_and(|s| s.trim.is_some())));
        let attack = p.voice.map_or(0, |v| v.attack());
        let cut = if manual || n == 0 {
            cut
        } else {
            // All arrays contain the same n valid bands, including the voice filters.
            unsafe {
                r3eq_auto_preamp(
                    n as i32,
                    hz.as_ptr(),
                    mdb.as_ptr(),
                    shape.as_ptr(),
                    self.rate as i32,
                    self.channels as i32,
                    attack,
                )
            }
        };
        self.active = n > 0;
        if self.rate >= 176_400 && first_config {
            eprintln!(
                "audio: DSP rate={} type={} active_bands={n} preamp_mdb={cut}",
                self.rate, p.kind
            );
        }
        unsafe {
            r3eq_config(
                self.raw,
                n as c_int,
                hz.as_ptr(),
                mdb.as_ptr(),
                cut,
                self.rate as c_int,
                self.channels as c_int,
                shape.as_ptr(),
            );
            r3eq_attack(self.raw, p.voice.map_or(0, |v| v.attack()));
        }
    }

    // Returns the gain still to apply outside the filter. DSP uses the
    // hardware FPU before quantization, bypass uses integer arithmetic.
    pub(in crate::audio) fn output_gain(&mut self, volume: i32) -> (i32, i32) {
        self.sync();
        let rg = if volume > 0 {
            self.gain.min(self.cap * 100 / volume)
        } else {
            32768
        };
        if self.active && !self.raw.is_null() {
            unsafe { r3eq_output_gain(self.raw, volume, rg) };
            (100, 32768)
        } else {
            (volume, rg)
        }
    }

    fn process24(&mut self, data: &mut [i32]) {
        self.sync();
        self.filtered24(data);
    }
    pub(in crate::audio) fn filtered24(&mut self, data: &mut [i32]) {
        if self.channels == 2 && self.matrix != [32768, 0, 0, 32768] {
            for frame in data.chunks_exact_mut(2) {
                let (l, r) = mix_pair(self.matrix, frame[0], frame[1]);
                frame[0] = l;
                frame[1] = r
            }
        }
        if self.active && !self.raw.is_null() && self.channels != 0 {
            unsafe {
                r3eq_process24(
                    self.raw,
                    data.as_mut_ptr(),
                    (data.len() / self.channels) as c_int,
                    self.channels as c_int,
                );
            }
        }
    }

    /// 原地处理一段交织 16 位 PCM。
    pub(in crate::audio) fn process(&mut self, data: &mut [u8], channels: usize) {
        if self.channels != channels {
            self.channels = channels;
            self.stale = true;
        }
        self.sync();
        self.filtered16(data);
    }
    pub(in crate::audio) fn filtered16(&mut self, data: &mut [u8]) {
        if self.channels == 2 && self.matrix != [32768, 0, 0, 32768] {
            for frame in data.chunks_exact_mut(4) {
                let (l, r) = mix_pair(
                    self.matrix,
                    i16::from_le_bytes([frame[0], frame[1]]) as i32,
                    i16::from_le_bytes([frame[2], frame[3]]) as i32,
                );
                frame[..2].copy_from_slice(&(l as i16).to_le_bytes());
                frame[2..].copy_from_slice(&(r as i16).to_le_bytes());
            }
        }
        if !self.active {
            return;
        }
        let bpf = self.channels * 2;
        if self.raw.is_null() || bpf == 0 || data.len() < bpf {
            return;
        }
        let frames = data.len() / bpf;
        unsafe {
            r3eq_process(
                self.raw,
                data.as_mut_ptr() as *mut i16,
                frames as c_int,
                self.channels as c_int,
            );
        }
    }
}

// Separate, non-audible device check. Enter before ALSA, state and UI
// initialization. Exercise the same Profile -> EqChain -> native kernel
// as playback, including switching on and off in an existing stream.
#[cfg(target_arch = "mips")]
pub(crate) fn check_graphic_eq() -> bool {
    let mut pass = true;
    for rate in [88_200, 96_000, 176_400, 192_000] {
        for kind in [0, 1] {
            let mut p = crate::services::preferences::Preferences::default();
            p.set("eqType", kind);
            p.set("g5", -6);
            eq::publish(eq::Profile::new(|k| p.get(k)));
            eq::set_enabled(false);
            eq::set_gains([0, 0, -6, 0, 0]);
            eq::set_preamp(0);
            let hz = if kind == 0 { 910 } else { 1000 };
            let mut chain = EqChain::new(rate, 2);
            let src: Vec<i16> = (0..4096)
                .flat_map(|i| {
                    let phase = std::f64::consts::TAU * (i * hz) as f64 / rate as f64;
                    [(phase.sin() * 3000.) as i16, 0]
                })
                .collect();
            for enabled in [false, true, false] {
                eq::set_enabled(enabled);
                let mut small: Vec<u8> = src.iter().flat_map(|s| s.to_le_bytes()).collect();
                let mut wide: Vec<i32> = src.iter().map(|s| i32::from(*s) * 256).collect();
                chain.process(&mut small, 2);
                chain.reset();
                chain.process24(&mut wide);
                let (mut input, mut a, mut b) = (0i64, 0i64, 0i64);
                for i in (4096..8192).step_by(2) {
                    input += i64::from(src[i]).pow(2);
                    a += i64::from(i16::from_le_bytes([small[i * 2], small[i * 2 + 1]])).pow(2);
                    b += i64::from(wide[i]).pow(2);
                    pass &= wide[i + 1] == 0 && small[2 * i + 2..2 * i + 4] == [0, 0];
                }
                let ratios = [
                    (a as f64 / input as f64).sqrt(),
                    (b as f64 / input as f64).sqrt() / 256.,
                ];
                let expected = if enabled { 0.501187 } else { 1.0 };
                pass &=
                    chain.active == enabled && ratios.iter().all(|r| (r - expected).abs() < 0.01);
                println!(
                    "rate={rate} bands={} enabled={enabled} ratio16={:.5} ratio24={:.5}",
                    if kind == 0 { 5 } else { 10 },
                    ratios[0],
                    ratios[1]
                );
            }
        }
    }
    // Verify the last native PEQ slot on one channel, keeping the other
    // channel as a unity reference. No PCM device is opened by this path.
    for rate in [44_100, 192_000] {
        use eq::studio::{Band, Param, MAX};
        let mut p = eq::Profile::new(|key| match key {
            "eqType" => 2,
            "rate" => 3,
            _ => 0,
        });
        let mut studio = Param {
            count: MAX,
            ..Param::default()
        };
        studio.bands[MAX - 1] = Band {
            gain: -60,
            side: 1,
            ..Band::flat(1000)
        };
        p.studio = Some(studio);
        eq::monitor(Some(eq::Monitor(p, true, [0; 5], 0)));
        let mut chain = EqChain::new(rate, 2);
        let src: Vec<i16> = (0..4096)
            .flat_map(|i| {
                let phase = std::f64::consts::TAU * (i * 1000) as f64 / rate as f64;
                [(phase.sin() * 3000.) as i16; 2]
            })
            .collect();
        let mut small: Vec<u8> = src.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut wide: Vec<i32> = src.iter().map(|s| i32::from(*s) * 256).collect();
        chain.process(&mut small, 2);
        chain.reset();
        chain.process24(&mut wide);
        for side in 0..2 {
            let (mut input, mut a, mut b) = (0i64, 0i64, 0i64);
            for i in (4096 + side..8192).step_by(2) {
                input += i64::from(src[i]).pow(2);
                a += i64::from(i16::from_le_bytes([small[i * 2], small[i * 2 + 1]])).pow(2);
                b += i64::from(wide[i]).pow(2);
            }
            let ratios = [
                (a as f64 / input as f64).sqrt(),
                (b as f64 / input as f64).sqrt() / 256.,
            ];
            let expected = if side == 0 { 0.501187 } else { 1.0 };
            pass &= chain.active && ratios.iter().all(|r| (r - expected).abs() < 0.01);
            println!(
                "studio rate={rate} slot={MAX} side={side} ratio16={:.5} ratio24={:.5}",
                ratios[0], ratios[1]
            );
        }
        eq::monitor(None);
    }
    // Measure thread time separately from preemption. Use all bands,
    // not the single active band in the amplitude test above.
    for bands in [5, 10, 20, 30, 46] {
        configure_eq_check(bands);
        let mut chain = EqChain::new(192_000, 2);
        let mut pcm = [0i32; 2048];
        let src = std::array::from_fn::<_, 2048, _>(|i| (i as i32 * 7919) % 1_000_000 - 500_000);
        let mut elapsed = [0u64; 512];
        let start = crate::thread_cpu_us();
        for dt in &mut elapsed {
            pcm.copy_from_slice(&src);
            let t = crate::monotonic_us();
            chain.process24(&mut pcm);
            *dt = crate::monotonic_us().saturating_sub(t);
            pass &= chain.active && pcm.iter().all(|x| x.abs() < 8_388_607);
        }
        let cpu = crate::thread_cpu_us().saturating_sub(start);
        elapsed.sort_unstable();
        println!("rate=192000 bits=24 bands={bands} blocks=512 frames=1024 budget_us=5333 cpu_total_us={cpu} wall_median_us={} wall_p99_us={} wall_max_us={} over_budget={}",
            elapsed[256],elapsed[506],elapsed[511],elapsed.iter().filter(|&&t|t>5333).count());
    }
    pass
}

// Isolated diagnostic process only. The app's EQ and volume files are untouched.
pub(crate) fn configure_eq_check(bands: usize) {
    let mut p = crate::services::preferences::Preferences::default();
    p.set("eqType", i32::from(bands != 5));
    p.set("tone", i32::from(bands == 20));
    for i in 0..10 {
        p.set(&format!("g{i}"), if i % 2 == 0 { 3 } else { -4 });
        p.set(&format!("tone{i}"), if i % 2 == 0 { -3 } else { 4 });
    }
    if bands >= 30 {
        use eq::studio::{hz_at, Param, Voice, MAX};
        let mut studio = Param {
            count: MAX,
            trim: Some(-60),
            ..Param::default()
        };
        for (i, b) in studio.bands.iter_mut().enumerate() {
            b.hz = hz_at(i as i32, (MAX - 1) as i32);
            b.gain = if i % 2 == 0 { 20 } else { -30 };
        }
        p.set("eqType", 2);
        studio.save(|k, x| p.set(k, x));
        if bands == 46 {
            let v = Voice {
                axes: [12, -14, 10, 18, -13, 12, -10, 10, 13, 8],
                depth: 1,
            };
            p.set("tone", 1);
            v.save(|k, x| p.set(k, x));
            p.set("labCut", -80);
        }
    }
    let profile = eq::Profile::new(|k| p.get(k));
    let gains = [6, -3, 2, -4, 3];
    let pre = eq::auto_preamp(gains);
    assert_eq!(profile.bands(192_000, true, gains, pre).1, bands);
    eq::publish(profile);
    eq::set_gains(gains);
    eq::set_preamp(pre);
    eq::set_enabled(true);
}

impl Drop for EqChain {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { r3eq_free(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

pub(in crate::audio) fn apply_gain(data: &mut [u8], volume: i32) {
    if volume == 100 {
        return;
    }
    for ch in data.chunks_exact_mut(2) {
        let v = i16::from_le_bytes([ch[0], ch[1]]) as i32 * volume;
        let out = (v + if v < 0 { -50 } else { 50 }) / 100;
        ch.copy_from_slice(&(out as i16).to_le_bytes());
    }
}

// Only used on bypass with non-unity ReplayGain. One symmetric rounding.
pub(in crate::audio) fn scale_pcm(sample: i32, volume: i32, rg: i32) -> i32 {
    let x = sample as i64 * (volume * rg) as i64;
    ((x + if x < 0 { -1638400 } else { 1638400 }) / 3276800) as i32
}
