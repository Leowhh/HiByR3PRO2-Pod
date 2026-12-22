//! Native PCM playback with per-source sample width and a single ALSA writer.

mod decoder;
pub(crate) mod dsp;
mod output;
pub mod wave;

use decoder::{ape, flac::*, mp3::*, wav::*};
pub(crate) use dsp::configure_eq_check;
use dsp::*;
#[cfg(target_arch = "mips")]
pub(crate) use dsp::{check_graphic_eq, check_tempo};
use output::*;
pub(crate) use output::{
    prepare_standby, probe, probe_params, reserve_flip, set_volume, set_wireless_volume, wireless,
    PcmStandby,
};

use crate::eq;
use crate::media::{ReadSeek, SeekRequest};
use std::ffi::{c_char, c_void, CString};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::raw::{c_int, c_long, c_uint, c_ulong};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PLAYING: u8 = 1;
pub const PAUSED: u8 = 0;

pub enum AudioError {
    Source(String),
    Output(String),
}
pub struct Shared {
    pub path_flags: AtomicU8,
    pub peaks: crate::media::Peaks,
    pub pos_frames: AtomicU32,
    pub total_frames: AtomicU32,
    pub playing: AtomicU8,
    pub finished: AtomicU8,
    pub closed: AtomicU8,
    pub rate: AtomicU32,
    /// 声道数与位深（歌曲信息面板用；MP3 没有位深，记 0）。
    pub channels: AtomicU32,
    pub bits: AtomicU32,
    seeks: SeekSlot,
    pub error: Mutex<Option<AudioError>>,
}

/// 单槽只保留最近一次请求。不拖动时，音频线程只需一次原子读取。
#[derive(Default)]
struct SeekSlot {
    pending: AtomicBool,
    next: Mutex<Option<Arc<SeekRequest>>>,
}

impl SeekSlot {
    fn replace(&self, request: Arc<SeekRequest>) {
        let mut slot = self.next.lock().unwrap();
        *slot = Some(request);
        self.pending.store(true, Ordering::Release);
    }

    fn take(&self) -> Option<Arc<SeekRequest>> {
        if !self.pending.load(Ordering::Acquire) {
            return None;
        }
        let mut slot = self.next.lock().unwrap();
        self.pending.store(false, Ordering::Relaxed);
        slot.take()
    }
}

impl Shared {
    fn set_error(&self, msg: String) {
        eprintln!("audio: {}", msg);
        let mut err = self.error.lock().unwrap();
        // A codec unwinding after a PCM write fault must not turn it into EOF.
        if !matches!(*err, Some(AudioError::Output(_))) {
            *err = Some(AudioError::Source(msg));
        }
    }

    fn output_error(&self, msg: String) {
        eprintln!("audio: {msg}");
        *self.error.lock().unwrap() = Some(AudioError::Output(msg));
    }

    /// Ask the decoder to jump to `sec` (applied on the next chunk).
    pub fn seek_sec(&self, sec: u32) {
        self.request_seek(SeekRequest::new(sec));
    }

    pub fn request_seek(&self, request: Arc<SeekRequest>) {
        self.seeks.replace(request);
    }
}

/// 解码器已成功定位。失败时只回报原位置，不能将其误记为成功。
fn ack_seek(st: &Shared, request: &SeekRequest, pos: u64) {
    let p = pos.min(u32::MAX as u64) as u32;
    st.pos_frames.store(p, Ordering::Relaxed);
    request.acknowledge(p, true);
}

fn reject_seek(st: &Shared, request: &SeekRequest) {
    request.acknowledge(st.pos_frames.load(Ordering::Relaxed), false);
}

/// The decoder starts at normal priority. Only a depleted local high-rate
/// stream can request a temporary boost, never a real-time scheduling class.
fn audio_priority() {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 0);
    }
}

pub fn start_playback(path: &str) -> Option<Arc<Shared>> {
    // The static alsa-lib was built with prefix /opt/alsa, but the device keeps
    // its ALSA config in /usr/share/alsa.
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".ape") {
        return ape::start(path);
    }
    if lower.ends_with(".flac") {
        return start_flac(path);
    }
    if lower.ends_with(".mp3") {
        return start_mp3(path);
    }
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("audio: cannot open {}: {}", path, e);
            return None;
        }
    };
    let info = match parse_wav(&mut f) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("audio: {}: {}", path, e);
            return None;
        }
    };
    let reader: Box<dyn ReadSeek + Send> = Box::new(f);
    Some(start_wav(reader, info, path))
}

/// 从任意可定位字节流播放（网络电台/外部管道的流式入口）。
/// 目前实现 WAV 容器；MP3/FLAC 流需要各自的流式索引，等对应 APP 接入时
/// 再在这个入口后面补，APP 侧不需要改。
pub fn start_stream(mut reader: Box<dyn ReadSeek + Send>, ext: &str) -> Option<Arc<Shared>> {
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    if !ext.is_empty() && ext != "wav" {
        eprintln!("audio: stream format not supported yet: {}", ext);
        return None;
    }
    let info = match parse_wav(&mut reader) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("audio: stream: {}", e);
            return None;
        }
    };
    Some(start_wav(reader, info, "stream"))
}

fn env_u64(name: &str, dflt: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(dflt)
}

fn peak16(data: &[u8]) -> u8 {
    data.chunks_exact(2)
        .step_by(31)
        .map(|s| (i16::from_le_bytes([s[0], s[1]]).unsigned_abs() >> 7).min(255) as u8)
        .max()
        .unwrap_or(0)
}

fn peak24(samples: &[i32]) -> u8 {
    samples
        .iter()
        .step_by(31)
        .map(|s| (s.unsigned_abs() >> 15).min(255) as u8)
        .max()
        .unwrap_or(0)
}

fn expand16(data: &[u8], out: &mut Vec<i32>) {
    out.clear();
    out.extend(
        data.chunks_exact(2)
            .map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])) << 8),
    );
}

fn gain24(samples: &mut [i32], volume: i32) {
    if volume == 100 {
        return;
    }
    for sample in samples {
        // The product fits in i32 even at full scale. Round symmetrically.
        let n = *sample * volume;
        *sample = (n + if n < 0 { -50 } else { 50 }) / 100;
    }
}

fn unpack24(bytes: &[u8]) -> i32 {
    i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) >> 8
}

#[cfg(test)]
#[test]
fn seek_slot_coalesces_queued_requests_and_isolates_late_acknowledgements() {
    let slot = SeekSlot::default();
    assert!(slot.take().is_none());
    let first = SeekRequest::new(50);
    slot.replace(first.clone());
    let working = slot.take().unwrap();
    let skipped = SeekRequest::new(25);
    slot.replace(skipped.clone());
    let last = SeekRequest::new(50);
    slot.replace(last.clone());
    working.acknowledge(2_205_000, true);
    assert_eq!(first.acknowledged(), Some((2_205_000, true)));
    assert_eq!(last.acknowledged(), None);
    let current = slot.take().unwrap();
    assert!(Arc::ptr_eq(&current, &last));
    current.acknowledge(0, false);
    assert_eq!(last.acknowledged(), Some((0, false)));
    assert_eq!(skipped.acknowledged(), None);
    assert!(slot.take().is_none());
}

#[cfg(test)]
mod id3_tests {
    use super::id3v2_tag_len;

    #[test]
    fn id3v2_syncsafe_size_and_footer() {
        let mut tag = *b"ID3\x04\x00\x00\x00\x00\x1f\x76";
        // 0x1f 0x76 是 syncsafe：31 * 128 + 118 = 4086。
        assert_eq!(id3v2_tag_len(&tag), Some(10 + 4086));
        tag[5] = 0x10;
        assert_eq!(id3v2_tag_len(&tag), Some(20 + 4086));
    }

    #[test]
    fn non_id3_header_is_not_skipped() {
        let tag = *b"\xff\xfb\x90\x44\x00\x00\x00\x00\x00\x00";
        assert_eq!(id3v2_tag_len(&tag), None);
    }
}

#[cfg(test)]
mod native_depth {
    use super::*;
    #[test]
    fn packed_sign_and_gain() {
        assert_eq!(unpack24(&[0, 0, 128]), -8388608);
        assert_eq!(unpack24(&[255, 255, 127]), 8388607);
        assert_eq!(unpack24(&[255, 255, 255]), -1);
        let mut x = [-8388608, 8388607, -257, 257, -1, 1, 0];
        let original = x;
        gain24(&mut x, 100);
        assert_eq!(x, original);
        gain24(&mut x, 50);
        assert_eq!(x, [-4194304, 4194304, -129, 129, -1, 1, 0]);
        gain24(&mut x, 0);
        assert_eq!(x, [0; 7]);
    }
}

#[test]
fn metering_keeps_sample_bits_and_saturates_negative_full_scale() {
    let pcm = [0_u8, 128, 255, 127];
    let high = [-8_388_608, 8_388_607, 0x123456, -1];
    let before = high;
    assert_eq!(peak16(&pcm), 255);
    assert_eq!(peak24(&high), 255);
    assert_eq!(peak24(&[0x400041]), 128);
    assert_eq!(peak16(&[0, 64]), 128);
    assert_eq!(peak24(&[]), 0);
    assert_eq!(high, before);
    assert_eq!(unpack24(&[0x56, 0x34, 0x12]), high[2]);
}

#[test]
fn processing_maps_bands_and_channel_layout_without_unrequested_gain() {
    let mut p = crate::services::preferences::Preferences::default();
    let flat = eq::Profile::new(|k| p.get(k));
    assert_eq!(flat.matrix, [32768, 0, 0, 32768]);
    assert_eq!(flat.speed, 100);
    for &(l, r) in &[(-8388608, 8388607), (21, 817), (-300, 2)] {
        assert_eq!(mix_pair(flat.matrix, l, r), (l, r));
    }
    p.set("swap", 1);
    let swapped = eq::Profile::new(|k| p.get(k));
    assert_eq!(mix_pair(swapped.matrix, 17, -3), (-3, 17));
    p.set("mono", 1);
    p.set("eqType", 1);
    p.set("g1", 3);
    let p1 = eq::Profile::new(|k| p.get(k));
    assert_eq!(mix_pair(p1.matrix, 17, -3), (7, 7));
    for rate in [44100, 48000, 88200, 96000, 176400, 192000] {
        let (a, n, cut) = p1.bands(rate, true, [0; 5], 0);
        assert_eq!((a[1], n, cut), ((62, 3000, 14), 10, -3000));
        let (a, n, cut) = flat.bands(rate, true, [12, 5, 6, -1, 12], -12);
        assert_eq!((a[2], n, cut), ((910, 6000, 0), 5, -12000));
        assert_eq!(p1.bands(rate, false, [0; 5], 0).1, 0);
        assert_eq!(flat.bands(rate, false, [12; 5], -12).2, 0);
    }
    for rate in [0, 192001, 352800, 384000] {
        assert_eq!(p1.bands(rate, true, [0; 5], 0).1, 0);
        assert_eq!(flat.bands(rate, true, [12; 5], -12).2, 0);
    }
    let (shape, n, cut) = p1.bands(44100, true, [0; 5], 0);
    assert_eq!((shape[1], n, cut), ((62, 3000, 14), 10, -3000));
    p.set("eqType", 2);
    p.set("q1", 17);
    p.set("tone", 1);
    p.set("tone0", 10);
    let peq = eq::Profile::new(|k| p.get(k));
    let (shape, n, cut) = peq.bands(96000, true, [0; 5], 0);
    assert_eq!((shape[1].2, n, cut), (17, 15, -2500));
    assert_eq!(replay_gain(None), 32768);
    assert_eq!(replay_gain(Some("nan")), 32768);
    assert!((16420..16430).contains(&replay_gain(Some("-6.0 dB"))));
}

#[cfg(test)]
mod hifi_tests {
    use super::*;

    // R3_PCM_VECTORS contains matching stereo <Hz>.wav and <Hz>.flac files.
    // Use a non-divisor of the codec block size and a non-aligned seek.
    #[test]
    fn flac_spans_match_source_pcm() {
        let Ok(root) = std::env::var("R3_PCM_VECTORS") else {
            return;
        };
        for rate in [44100, 48000, 96000, 192000] {
            let mut wav = File::open(format!("{root}/{rate}.wav")).unwrap();
            let info = parse_wav(&mut wav).unwrap();
            assert_eq!(info.channels, 2);
            assert_eq!(info.rate, rate);
            let bits = if rate == 44100 { 16 } else { 24 };
            assert_eq!(u32::from(info.bits), bits);
            let stride = bits as usize / 8 * 2;
            let mut pcm = vec![0; info.data_len as usize];
            wav.seek(SeekFrom::Start(info.data_off)).unwrap();
            wav.read_exact(&mut pcm).unwrap();
            let path = format!("{root}/{rate}.flac");
            let index = parse_flac_index(&path);
            let total = pcm.len() / stride;
            for start in [0, 5011] {
                let mut src = FlacSource::open(&path, start as u64, total as u64, &index).unwrap();
                let (mut narrow, mut wide) = (Vec::new(), Vec::new());
                let mut pos = start;
                loop {
                    let n = src.read_chunk(997, 2, bits, &mut narrow, &mut wide);
                    assert_eq!(n, (total - pos).min(997));
                    if n == 0 {
                        break;
                    }
                    let reference = &pcm[pos * stride..(pos + n) * stride];
                    if bits == 24 {
                        assert!(wide
                            .iter()
                            .copied()
                            .eq(reference.chunks_exact(3).map(unpack24)));
                    } else {
                        assert_eq!(narrow, reference);
                    }
                    pos += n;
                }
                assert_eq!(pos, total);
            }
        }
    }

    #[test]
    fn buffer_time_and_low_water_hysteresis() {
        assert_eq!(
            [44100, 48000, 96000, 192000, 384000].map(ring_frames),
            [16384, 16384, 32768, 32768, 32768]
        );
        assert_eq!(requested_ring(131072), MAX_RING);
        assert_eq!(requested_ring(u64::MAX), MAX_RING);
        assert_eq!(requested_ring(0), 4096);
        assert_eq!(refill_priority(44100, 16384, 100, 0), 0);
        let mut nice = 0;
        for (frames, want) in [
            (30000, 0),
            (24000, -12),
            (15000, -15),
            (4500, -15),
            (19500, -12),
            (25000, -12),
            (29000, 0),
        ] {
            nice = refill_priority(192000, 32768, frames, nice);
            assert_eq!(nice, want);
        }
        assert_eq!(refill_priority(192000, 16384, 15000, -12), 0);
        assert_eq!(refill_priority(96000, 32768, 15000, 0), -10);
        assert_eq!(refill_priority(96000, 32768, 4500, -10), -13);
    }

    #[test]
    fn expanded_volume_retains_sub_lsb_samples() {
        let data: Vec<_> = (i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
        let mut samples = Vec::new();
        for v in [0, 1, 10, 35, 100] {
            expand16(&data, &mut samples);
            gain24(&mut samples, v);
            for (x, y) in (i16::MIN..=i16::MAX).zip(&samples) {
                assert!((i32::from(x) * 256 * v - *y * 100).abs() <= 50);
            }
            if v == 1 {
                assert_eq!(&samples[32767..32770], &[-3, 0, 3]);
            }
        }
    }

    #[test]
    fn combined_headroom_depends_on_side_rate_and_attack() {
        let cut = |hz, side, rate, attack| unsafe {
            r3eq_auto_preamp(
                2,
                [hz, hz].as_ptr(),
                [6000, 6000].as_ptr(),
                [20100, side].as_ptr(),
                rate,
                2,
                attack,
            )
        };
        for rate in [44100, 48000, 96000, 192000] {
            assert!((-12100..=-11900).contains(&cut(31, 20100, rate, 0)));
            assert!((-6100..=-5900).contains(&cut(31, 30100, rate, 0)));
            assert_eq!(cut(31, 30100, rate, 510), cut(31, 30100, rate, 0) - 510);
        }
        assert_eq!(cut(21000, 20100, 44100, 0), 0);
        assert!(cut(21000, 20100, 96000, 0) <= -11900);
    }

    #[test]
    fn bass_tone_settles_but_attack_is_preserved() {
        let input: Vec<i32> = (0..48000)
            .map(|i| {
                (4000000. * (i as f64 * std::f64::consts::TAU * 31. / 48000.).sin()).round() as i32
            })
            .collect();
        let mut samples = input.clone();
        unsafe {
            let raw = r3eq_new();
            assert!(!raw.is_null());
            assert_eq!(r3eq_config(raw, 1, &31, &0, 0, 48000, 1, &10100), 0);
            r3eq_attack(raw, 510);
            r3eq_process24(raw, samples.as_mut_ptr(), 48000, 1);
            r3eq_free(raw);
        }
        assert!(samples[..1200]
            .iter()
            .zip(&input)
            .any(|(x, y)| x.abs() > y.abs() + 1000));
        assert_eq!(&samples[24000..], &input[24000..]);
    }

    #[test]
    fn symmetric_volume_and_peak_protection() {
        for v in [0, 1, 10, 35, 99, 100] {
            let mut b: Vec<_> = (i16::MIN..=i16::MAX).flat_map(i16::to_le_bytes).collect();
            apply_gain(&mut b, v);
            for (x, y) in (i16::MIN..=i16::MAX).zip(b.chunks_exact(2)) {
                let expected = (x as f64 * v as f64 / 100.).round() as i16;
                assert_eq!(i16::from_le_bytes([y[0], y[1]]), expected);
                assert_eq!(scale_pcm(x as i32, v, 32768), expected as i32);
            }
        }
        assert_eq!(peak_cap(Some("0.5")), 65536);
        for x in [None, Some("NaN"), Some("-1"), Some("0")] {
            assert_eq!(peak_cap(x), 32768);
        }
        assert_eq!(scale_pcm(4194303, 100, peak_cap(Some("0.5"))), 8388606);
    }

    #[test]
    fn full_scale_flat_and_unfiltered_channel_are_exact() {
        for hz in [44100, 48000, 96000, 192000] {
            let input: Vec<_> = [
                -8388608, -8388607, -8200000, -1, 0, 1, 8200000, 8388606, 8388607,
            ]
            .into_iter()
            .cycle()
            .take(2048)
            .collect();
            unsafe {
                let raw = r3eq_new();
                assert!(!raw.is_null());
                for gain in [0, -6000] {
                    assert_eq!(r3eq_config(raw, 1, &1000, &gain, 0, hz, 2, &20100), 0);
                    let mut actual = input.clone();
                    r3eq_process24(raw, actual.as_mut_ptr(), 1024, 2);
                    if gain == 0 {
                        assert_eq!(actual, input);
                    }
                    for i in (1..2048).step_by(2) {
                        assert_eq!(actual[i], input[i]);
                    }
                }
                r3eq_free(raw);
            }
        }
    }

    #[test]
    fn boost_can_use_volume_headroom_before_quantization() {
        unsafe {
            let raw = r3eq_new();
            assert!(!raw.is_null());
            r3eq_config(raw, 1, &1000, &6000, 0, 48000, 2, &20100);
            r3eq_output_gain(raw, 50, 32768);
            let mut data: Vec<i16> = (0..4800)
                .flat_map(|i| {
                    let x =
                        (30000.0 * (i as f64 * std::f64::consts::TAU / 48.).sin()).round() as i16;
                    [x, x]
                })
                .collect();
            r3eq_process(raw, data.as_mut_ptr(), 4800, 2);
            assert!((29920..29940).contains(&data[2 * (4800 - 36)]));
            assert_eq!(data[2 * (4800 - 36) + 1], 15000);
            r3eq_output_gain(raw, 0, 32768);
            r3eq_process(raw, data.as_mut_ptr(), 4800, 2);
            assert!(data.iter().all(|&v| v == 0));
            r3eq_free(raw);
        }
    }
}

#[cfg(test)]
mod standby_tests {
    use super::*;

    // No real ALSA or board calls. Only use this fixture with the injected
    // close/open callbacks, never send samples to it.
    fn paused(gate: &'static PcmGate) -> Output {
        Output::Local(LocalPcm {
            usage: gate.acquire().unwrap(),
            wide: true,
            hardware: None,
            check_volume: false,
            check_slider: false,
            handle: std::ptr::null_mut(),
            rate: 192000,
            capacity: 32768,
            start: 16384,
            mmap: true,
            nice: 0,
            can_boost: true,
            boosts: 0,
            min_queued: u32::MAX,
            xruns: 0,
            mute: true,
            last_write_us: 0,
            max_gap_us: 0,
        })
    }

    #[test]
    fn release_on_decoder_only_and_reopen_once_with_identical_format() {
        static GATE: PcmGate = PcmGate::new();
        let mut out = paused(&GATE);
        out.release_for_sleep(2, |_| panic!("normal pause must retain PCM"))
            .unwrap();
        assert!(out.restore_output(|_| panic!("ordinary play must not reopen")));
        for _ in 0..2 {
            let guard = GATE.request();
            assert!(!guard.try_suspend());
            out.release_for_sleep(2, |_| {
                assert!(!guard.try_suspend(), "close is still in progress");
                0
            })
            .unwrap();
            out.release_for_sleep(2, |_| panic!("double close"))
                .unwrap();
            assert!(guard.try_suspend());
            assert!(GATE.acquire().is_none());
            drop(guard);
            // A seek while asleep has no stale PCM to flush.
            pcm_flush(&mut out);
            assert!(out.restore_output(|saved| {
                assert_eq!(
                    saved,
                    SleepingPcm {
                        channels: 2,
                        rate: 192000,
                        wide: true,
                        buffer: 32768,
                        mmap: true,
                        mute: true
                    }
                );
                Some(paused(&GATE))
            }));
            assert!(out.restore_output(|_| panic!("double open")));
        }
    }

    #[test]
    fn cancelled_sleep_and_racing_opens_cannot_lose_live_pcm() {
        static GATE: PcmGate = PcmGate::new();
        let a = GATE.acquire().unwrap();
        let guard = GATE.request();
        let b = GATE.acquire().unwrap();
        drop(a);
        assert!(!guard.try_suspend());
        drop(guard);
        assert!(!b.release_requested());
        let retry = GATE.request();
        assert!(!retry.try_suspend());
        drop(b);
        assert!(retry.try_suspend());
        drop(retry);
        assert!(GATE.acquire().is_some());
    }

    #[test]
    fn failed_close_and_failed_reopen_cannot_reuse_the_old_handle() {
        static GATE: PcmGate = PcmGate::new();
        let mut out = paused(&GATE);
        let guard = GATE.request();
        assert_eq!(out.release_for_sleep(1, |_| -libc::EIO), Err(-libc::EIO));
        drop(guard);
        assert!(!out.restore_output(|_| None));
        assert!(matches!(out, Output::Sleeping(_)));
        unsafe {
            assert_eq!(out.finish(false), 0);
            assert_eq!(close_output(&mut out), 0);
        }
    }
}
