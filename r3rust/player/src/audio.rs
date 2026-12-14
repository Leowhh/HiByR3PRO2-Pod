//! Minimal 16-bit PCM WAV playback through a statically linked alsa-lib.
//! Decoding/format conversion is deliberately absent: the first milestone is
//! to get sound out of the device with a plain WAV.

use crate::eq;
use crate::media::ReadSeek;
use std::ffi::{c_char, c_void, CString};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::raw::{c_int, c_long, c_uint, c_ulong};
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_ACCESS_MMAP_INTERLEAVED: c_int = 0;

#[repr(C)]
struct ChannelArea {
    addr: *mut c_void,
    first: c_uint,
    step: c_uint,
}

static USE_MMAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

#[link(name = "asound")]
extern "C" {
    fn snd_pcm_open(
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
    fn snd_pcm_drop(pcm: *mut c_void) -> c_int;
    fn snd_pcm_start(pcm: *mut c_void) -> c_int;
    fn snd_pcm_prepare(pcm: *mut c_void) -> c_int;
    fn snd_pcm_state(pcm: *mut c_void) -> c_int;
    fn snd_pcm_mmap_begin(
        pcm: *mut c_void,
        areas: *mut *const ChannelArea,
        offset: *mut c_ulong,
        frames: *mut c_ulong,
    ) -> c_int;
    fn snd_pcm_mmap_commit(pcm: *mut c_void, offset: c_ulong, frames: c_ulong) -> c_long;
    fn snd_pcm_close(pcm: *mut c_void) -> c_int;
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
    fn snd_pcm_sw_params_set_start_threshold(
        pcm: *mut c_void,
        p: *mut c_void,
        v: c_ulong,
    ) -> c_int;
    fn snd_pcm_sw_params_set_stop_threshold(
        pcm: *mut c_void,
        p: *mut c_void,
        v: c_ulong,
    ) -> c_int;
    fn snd_pcm_sw_params_set_avail_min(pcm: *mut c_void, p: *mut c_void, v: c_ulong) -> c_int;
    fn snd_pcm_sw_params(pcm: *mut c_void, p: *mut c_void) -> c_int;
}

// minimp3（CC0）经 C 壳静态链入：解码器用 -mhard-float 编译走 FPU。
extern "C" {
    fn r3mp3_new() -> *mut c_void;
    fn r3mp3_reset(dec: *mut c_void);
    fn r3mp3_free(dec: *mut c_void);
    fn r3mp3_decode(
        dec: *mut c_void,
        buf: *const u8,
        len: c_int,
        pcm: *mut i16,
        used: *mut c_int,
        channels: *mut c_int,
        hz: *mut c_int,
    ) -> c_int;
}

// 均衡器同样是硬浮点 C（r3eq/r3_eq.c），接口只用指针与整数。
extern "C" {
    fn r3eq_new() -> *mut c_void;
    fn r3eq_free(eq: *mut c_void);
    fn r3eq_reset(eq: *mut c_void);
    fn r3eq_config(
        eq: *mut c_void,
        bands: c_int,
        hz: *const c_int,
        gain_mdb: *const c_int,
        pre_mdb: c_int,
        rate: c_int,
        channels: c_int,
    ) -> c_int;
    fn r3eq_process(eq: *mut c_void, pcm: *mut i16, frames: c_int, channels: c_int);
}

/// 一条输出流持有的滤波器实例。
///
/// 历史样本（biquad 状态）属于这条 PCM，不能跨流复用，所以每个解码线程
/// 各建一个。系数按**实际协商到的采样率**现算，96K/192K 的高采样率文件
/// 照样按自己的原生率处理，不需要重采样。
pub struct EqChain {
    raw: *mut c_void,
    version: u32,
    rate: u32,
    channels: usize,
    /// 关掉或被 seek 打断后历史样本已失效，下次启用要重新配置并清状态。
    stale: bool,
}

impl EqChain {
    fn new(rate: u32, channels: usize) -> EqChain {
        let mut c = EqChain {
            raw: unsafe { r3eq_new() },
            version: 0,
            rate,
            channels,
            stale: true,
        };
        c.sync();
        c
    }

    /// seek/换源后清掉滤波器历史，避免旧样本拖出爆音。
    fn reset(&mut self) {
        if !self.raw.is_null() {
            unsafe { r3eq_reset(self.raw) };
        }
        self.stale = false;
    }

    fn sync(&mut self) {
        if self.raw.is_null() || self.channels == 0 || self.channels > 2 {
            return;
        }
        let v = eq::version();
        if v == self.version && !self.stale {
            return;
        }
        self.version = v;
        self.stale = false;
        let mut hz = [0 as c_int; eq::BANDS];
        let mut mdb = [0 as c_int; eq::BANDS];
        let g = eq::gains();
        for i in 0..eq::BANDS {
            hz[i] = eq::BAND_HZ[i] as c_int;
            mdb[i] = g[i] as c_int * 1000;
        }
        unsafe {
            r3eq_config(
                self.raw,
                eq::BANDS as c_int,
                hz.as_ptr(),
                mdb.as_ptr(),
                eq::preamp() as c_int * 1000,
                self.rate as c_int,
                self.channels as c_int,
            );
        }
    }

    /// 原地处理一段交织 16 位 PCM。
    fn process(&mut self, data: &mut [u8], channels: usize) {
        if !eq::enabled() {
            self.stale = true;
            return;
        }
        if self.channels != channels {
            self.channels = channels;
            self.stale = true;
        }
        self.sync();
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

impl Drop for EqChain {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { r3eq_free(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

pub const PLAYING: u8 = 1;
pub const PAUSED: u8 = 0;

pub struct Shared {
    pub pos_frames: AtomicU32,
    pub total_frames: AtomicU32,
    pub playing: AtomicU8,
    pub finished: AtomicU8,
    pub closed: AtomicU8,
    pub rate: AtomicU32,
    /// 声道数与位深（歌曲信息面板用；MP3 没有位深，记 0）。
    pub channels: AtomicU32,
    pub bits: AtomicU32,
    /// Requested seek position in seconds; `SEEK_NONE` when idle.
    pub seek_to: AtomicU32,
    /// 解码线程处理完一次 seek 后写回的帧位置；`SEEK_NONE` 表示还没有
    /// 结果。UI 靠它判断“进度条还该不该按住目标位置”。
    pub seek_ack: AtomicU32,
    pub error: Mutex<Option<String>>,
}

pub const SEEK_NONE: u32 = u32::MAX;

impl Shared {
    fn set_error(&self, msg: String) {
        eprintln!("audio: {}", msg);
        *self.error.lock().unwrap() = Some(msg);
    }

    /// Ask the decoder to jump to `sec` (applied on the next chunk).
    pub fn seek_sec(&self, sec: u32) {
        self.seek_ack.store(SEEK_NONE, Ordering::Relaxed);
        self.seek_to.store(sec, Ordering::Relaxed);
    }
}

fn take_seek(st: &Shared) -> Option<u32> {
    let s = st.seek_to.swap(SEEK_NONE, Ordering::Relaxed);
    if s != SEEK_NONE { Some(s) } else { None }
}

/// 解码线程落位后调用：把进度搬到新位置，并告知 UI 这次 seek 已有结果。
/// `pos` 传实际生效的帧位置（seek 失败时传当前位置，让 UI 及时放手）。
fn ack_seek(st: &Shared, pos: u64) {
    let p = pos.min(u32::MAX as u64) as u32;
    st.pos_frames.store(p, Ordering::Relaxed);
    st.seek_ack.store(p, Ordering::Relaxed);
}

/// 解码线程优先级。
///
/// 单核 X1600 上 FLAC 解码要吃掉近一半 CPU，而 ALSA 有 370ms 缓冲可以吸收
/// 抖动。早先这里把解码抬到 -10，每次突发解码都把 UI 线程挤掉 20~30ms，
/// 播放中滑动列表就是一顿一顿的；改成普通优先级（同时也抵消从 UI 线程
/// 继承下来的 nice），让出核心给渲染。
fn audio_priority() {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 0);
    }
}

/// Drop queued audio and reset the stream (used for seeks).
fn pcm_flush(pcm: *mut c_void) {
    unsafe {
        snd_pcm_drop(pcm);
        snd_pcm_prepare(pcm);
    }
}

#[derive(Clone, Copy)]
struct WavInfo {
    channels: u16,
    rate: u32,
    bits: u16,
    data_off: u64,
    data_len: u64,
}

fn u16le(b: &[u8], o: usize) -> u16 {
    b[o] as u16 | ((b[o + 1] as u16) << 8)
}

fn u32le(b: &[u8], o: usize) -> u32 {
    b[o] as u32 | ((b[o + 1] as u32) << 8) | ((b[o + 2] as u32) << 16) | ((b[o + 3] as u32) << 24)
}

fn parse_wav(f: &mut dyn ReadSeek) -> Result<WavInfo, String> {
    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr).map_err(|e| e.to_string())?;
    if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut info = WavInfo {
        channels: 0,
        rate: 0,
        bits: 0,
        data_off: 0,
        data_len: 0,
    };
    let mut fmt_ok = false;
    loop {
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let size = u32le(&ch, 4) as u64;
        let id = &ch[0..4];
        if id == b"fmt " {
            let mut b = vec![0u8; size.min(64) as usize];
            f.read_exact(&mut b).map_err(|e| e.to_string())?;
            if size > b.len() as u64 {
                f.seek(SeekFrom::Current((size - b.len() as u64) as i64))
                    .map_err(|e| e.to_string())?;
            }
            let format = u16le(&b, 0);
            info.channels = u16le(&b, 2);
            info.rate = u32le(&b, 4);
            info.bits = u16le(&b, 14);
            if format != 1 {
                return Err(format!("unsupported WAV format tag {}", format));
            }
            if info.bits != 16 {
                return Err(format!("only 16-bit PCM is supported (got {})", info.bits));
            }
            fmt_ok = true;
        } else if id == b"data" {
            info.data_off = f.stream_position().map_err(|e| e.to_string())?;
            info.data_len = size;
            break;
        } else {
            f.seek(SeekFrom::Current(size as i64 + (size & 1) as i64))
                .map_err(|e| e.to_string())?;
        }
    }
    if !fmt_ok || info.data_off == 0 || info.channels == 0 || info.rate == 0 {
        return Err("missing fmt/data chunk".into());
    }
    Ok(info)
}

pub fn start_playback(path: &str) -> Option<Arc<Shared>> {
    // The static alsa-lib was built with prefix /opt/alsa, but the device keeps
    // its ALSA config in /usr/share/alsa.
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    let lower = path.to_ascii_lowercase();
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

/// 给已解析出格式的 WAV 源起一个解码线程。
fn start_wav(reader: Box<dyn ReadSeek + Send>, info: WavInfo, label: &str) -> Arc<Shared> {
    let block = info.channels as u64 * 2;
    let shared = Arc::new(Shared {
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new((info.data_len / block) as u32),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(info.rate),
        channels: AtomicU32::new(info.channels as u32),
        bits: AtomicU32::new(info.bits as u32),
        seek_to: AtomicU32::new(SEEK_NONE),
        seek_ack: AtomicU32::new(SEEK_NONE),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} ch={} rate={} bits={} frames={}",
        label,
        info.channels,
        info.rate,
        info.bits,
        info.data_len / block
    );
    let st = shared.clone();
    std::thread::spawn(move || run(reader, info, st));
    shared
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

/// 当前音量（0-100）。硬件音量控件在这台机器上写入不可靠，而且分左右
/// 两次调用 amixer 会让两声道一前一后变化，所以音量在输出前用软件增益完成。
static VOLUME: AtomicI32 = AtomicI32::new(45);
/// 输出样本字节数：2 = S16（默认），4 = S24/S32。
static SAMPLE_BYTES: AtomicU32 = AtomicU32::new(2);

pub fn set_volume(v: i32) {
    VOLUME.store(v.clamp(0, 100), Ordering::Relaxed);
}

/// 写出前乘增益：左右同步、0 即静音。
/// 百分比直接映射到幅度（v/100），低音量段每一档都能听出变化。
fn apply_gain(data: &mut [u8]) {
    let v = VOLUME.load(Ordering::Relaxed);
    if v >= 100 || SAMPLE_BYTES.load(Ordering::Relaxed) != 2 {
        return;
    }
    let gain = v * 1024 / 100;
    for ch in data.chunks_exact_mut(2) {
        let s = i16::from_le_bytes([ch[0], ch[1]]) as i32;
        let y = ((s * gain) >> 10).clamp(-32768, 32767) as i16;
        ch.copy_from_slice(&y.to_le_bytes());
    }
}

/// 打开 PCM 并按原厂参数配置。返回句柄和**实际协商到**的采样率——
/// 均衡器要按这个率算系数，而不是文件里的标称率。
fn open_pcm(channels: u32, rate: u32) -> Option<(*mut c_void, u32)> {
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
    // Env overrides for bisecting: R3_FMT=s16|s24|s32, R3_PERIOD, R3_BUFFER,
    // R3_START, R3_AUDIO_ACC=mmap.
    let use_mmap = std::env::var("R3_AUDIO_ACC").as_deref() == Ok("mmap");
    USE_MMAP.store(use_mmap, Ordering::Relaxed);
    let access = if use_mmap {
        SND_PCM_ACCESS_MMAP_INTERLEAVED
    } else {
        SND_PCM_ACCESS_RW_INTERLEAVED
    };
    let format: c_int = match std::env::var("R3_FMT").as_deref() {
        Ok("s24") => 6,
        Ok("s32") => 10,
        _ => SND_PCM_FORMAT_S16_LE,
    };
    SAMPLE_BYTES.store(if format == SND_PCM_FORMAT_S16_LE { 2 } else { 4 }, Ordering::Relaxed);
    let period: c_ulong = env_u64("R3_PERIOD", 4096) as c_ulong;
    let buffer: c_ulong = env_u64("R3_BUFFER", 16384) as c_ulong;
    let start_thr: c_ulong = env_u64("R3_START", 8192) as c_ulong;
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
                let mut gp: c_ulong = 0;
                let mut gb: c_ulong = 0;
                snd_pcm_hw_params_get_period_size(hwp, &mut gp, std::ptr::null_mut());
                snd_pcm_hw_params_get_buffer_size(hwp, &mut gb);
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
        let st = if start_thr > buffer { buffer } else { start_thr };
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
    }
    init_mixer();
    Some((pcm, got_rate))
}

/// 打开 PCM 后按原厂 UI 的顺序写一遍 mixer 控件。
///
/// 驱动在 PCM 打开后不会自动恢复模拟通路，不写这一遍会出现
/// “PCM 处于 RUNNING、进度在走，但耳机完全没有输出”。控件当前值写前写后
/// 读回一样，起作用的是 put 回调本身，所以必须真的写一次。
fn init_mixer() {
    static DONE: AtomicU8 = AtomicU8::new(0);
    if DONE.swap(1, Ordering::Relaxed) != 0 {
        return;
    }
    const WRITES: &[(&str, &str)] = &[
        ("numid=4", "2"),
        ("numid=9", "0"),
        ("numid=6", "0"),
        ("numid=7", "0"),
        ("numid=5", "0"),
        ("numid=3", "0"),
        ("numid=8", "3"),
        // 硬件音量：0 最大、数值越大越衰减。52 是实测下来和软件增益 45% 匹配的档位。
        ("numid=1", "52"),
        ("numid=2", "52"),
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
            eprintln!("audio: start rc={} state={}", rc, unsafe { snd_pcm_state(pcm) });
            *logged = true;
        }
    }
}

fn write_pcm_mmap(pcm: *mut c_void, data: &[u8], channels: u32, st: &Shared) -> bool {
    let bpf = channels as usize * 2;
    let total = data.len() / bpf;
    let mut done = 0usize;
    let mut started = false;
    let mut tries = 0u32;
    while done < total {
        let mut areas: *const ChannelArea = std::ptr::null();
        let mut off: c_ulong = 0;
        let mut avail: c_ulong = 0;
        let rc = unsafe { snd_pcm_mmap_begin(pcm, &mut areas, &mut off, &mut avail) };
        tries += 1;
        if tries <= 4 {
            eprintln!("mmap: begin rc={} off={} avail={}", rc, off, avail);
        }
        if rc < 0 {
            let r = unsafe { snd_pcm_recover(pcm, rc, 1) };
            if r < 0 {
                st.set_error(format!("mmap_begin failed: {}", r));
                return false;
            }
            continue;
        }
        if avail == 0 {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let n = ((total - done) as u64).min(avail as u64) as usize;
        let area = unsafe { &*areas };
        let byte_off =
            (area.first as u64 / 8 + off as u64 * (area.step as u64 / 8)) as usize;
        let dst = unsafe { (area.addr as *mut u8).add(byte_off) };
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr().add(done * bpf), dst, n * bpf);
        }
        let c = unsafe { snd_pcm_mmap_commit(pcm, off, n as c_ulong) };
        if c < 0 {
            let r = unsafe { snd_pcm_recover(pcm, c as c_int, 1) };
            if r < 0 {
                st.set_error(format!("mmap_commit failed: {}", r));
                return false;
            }
            continue;
        }
        done += c as usize;
        st.pos_frames.fetch_add(c as u32, Ordering::Relaxed);
        ensure_running(pcm, &mut started);
    }
    true
}

/// Write interleaved S16_LE data at the device's pace, recovering from
/// underruns. Returns false if the device failed unrecoverably.
fn write_pcm(
    pcm: *mut c_void,
    data: &mut [u8],
    channels: u32,
    st: &Shared,
    eqc: &mut EqChain,
) -> bool {
    // 先 EQ 后音量：抬升段会吃掉动态余量，交给软件音量留出的余量吸收，
    // 比先放大再滤波更不容易削顶。S24/S32 输出样本宽度不同，不做 EQ。
    if SAMPLE_BYTES.load(Ordering::Relaxed) == 2 {
        eqc.process(data, channels as usize);
    }
    apply_gain(data);
    if USE_MMAP.load(Ordering::Relaxed) {
        return write_pcm_mmap(pcm, data, channels, st);
    }
    let bpf = channels as usize * 2;
    if bpf == 0 {
        return false;
    }
    let total = data.len() / bpf;
    let mut done = 0usize;
    let mut started = false;
    while done < total {
        let n = unsafe {
            snd_pcm_writei(
                pcm,
                data.as_ptr().add(done * bpf) as *const c_void,
                (total - done) as c_ulong,
            )
        };
        if n < 0 {
            if n == -11 {
                // EAGAIN: non-blocking, the ring is full.
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let r = unsafe { snd_pcm_recover(pcm, n as c_int, 1) };
            if r < 0 {
                st.set_error(format!("write/recover failed: {}", r));
                return false;
            }
            continue;
        }
        done += n as usize;
        st.pos_frames.fetch_add(n as u32, Ordering::Relaxed);
        ensure_running(pcm, &mut started);
    }
    true
}

fn run(mut f: Box<dyn ReadSeek + Send>, info: WavInfo, st: Arc<Shared>) {
    audio_priority();
    if let Err(e) = f.seek(SeekFrom::Start(info.data_off)) {
        st.set_error(format!("seek failed: {}", e));
        return;
    }

    let (pcm, out_rate) = match open_pcm(info.channels as u32, info.rate) {
        Some(p) => p,
        None => {
            st.set_error("snd_pcm_open/set_params failed".into());
            return;
        }
    };
    let mut eqc = EqChain::new(out_rate, info.channels as usize);

    let frames_per_chunk = 2048u64;
    let block = info.channels as u64 * 2;
    let mut buf = vec![0u8; (frames_per_chunk * block) as usize];
    loop {
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        if let Some(sec) = take_seek(&st) {
            let frame = sec as u64 * info.rate as u64;
            if f.seek(SeekFrom::Start(info.data_off + frame * block)).is_ok() {
                ack_seek(&st, frame);
                pcm_flush(pcm);
                eqc.reset();
            } else {
                ack_seek(&st, st.pos_frames.load(Ordering::Relaxed) as u64);
            }
        }
        if st.playing.load(Ordering::Relaxed) == PAUSED {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let want = match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                st.set_error(format!("read failed: {}", e));
                break;
            }
        };
        let usable = want - want % block as usize;
        if usable == 0 {
            continue;
        }
        if !write_pcm(pcm, &mut buf[..usable], info.channels as u32, &st, &mut eqc) {
            unsafe { snd_pcm_close(pcm) };
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    }
    unsafe {
        snd_pcm_drop(pcm);
        snd_pcm_close(pcm);
    }
    st.finished.store(1, Ordering::Relaxed);
    st.closed.store(1, Ordering::Relaxed);
    eprintln!("audio: finished");
}

fn start_flac(path: &str) -> Option<Arc<Shared>> {
    let reader = match claxon::FlacReader::open(path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("audio: {}: {}", path, e);
            return None;
        }
    };
    let si = reader.streaminfo();
    let channels = si.channels.max(1);
    let total = si.samples.unwrap_or(0);
    let rate = si.sample_rate;
    let bits = si.bits_per_sample;
    drop(reader);
    let shared = Arc::new(Shared {
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new(total.min(u32::MAX as u64) as u32),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(rate),
        channels: AtomicU32::new(channels),
        bits: AtomicU32::new(bits),
        seek_to: AtomicU32::new(SEEK_NONE),
        seek_ack: AtomicU32::new(SEEK_NONE),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} flac ch={} rate={} bits={} frames={}",
        path, channels, rate, bits, total
    );
    let st = shared.clone();
    let path = path.to_string();
    std::thread::spawn(move || run_flac(&path, channels, rate, bits, st));
    Some(shared)
}

// ---- FLAC seeking --------------------------------------------------------

/// Metadata needed to jump into a FLAC stream: where the first frame starts
/// and the seek table (sample number, byte offset relative to that start).
struct FlacIndex {
    audio_start: u64,
    seek: Vec<(u64, u64)>,
}

fn u64be(b: &[u8], o: usize) -> u64 {
    let mut v = 0u64;
    for i in 0..8 {
        v = (v << 8) | b[o + i] as u64;
    }
    v
}

fn parse_flac_index(path: &str) -> Option<FlacIndex> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 4];
    f.read_exact(&mut hdr).ok()?;
    if &hdr != b"fLaC" {
        return None;
    }
    let mut seek = Vec::new();
    loop {
        let mut bh = [0u8; 4];
        f.read_exact(&mut bh).ok()?;
        let last = bh[0] & 0x80 != 0;
        let ty = bh[0] & 0x7f;
        let len = ((bh[1] as usize) << 16) | ((bh[2] as usize) << 8) | bh[3] as usize;
        if ty == 3 {
            let mut buf = vec![0u8; len];
            f.read_exact(&mut buf).ok()?;
            for e in buf.chunks_exact(18) {
                let s = u64be(e, 0);
                let o = u64be(e, 8);
                if s != u64::MAX {
                    seek.push((s, o));
                }
            }
        } else {
            f.seek(SeekFrom::Current(len as i64)).ok()?;
        }
        if last {
            break;
        }
    }
    let audio_start = f.stream_position().ok()?;
    Some(FlacIndex { audio_start, seek })
}

/// Scan forward for a FLAC frame sync (0xFF 0xF8/0xF9).
fn find_sync(path: &str, from: u64) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut pos = from;
    let mut buf = vec![0u8; 64 * 1024];
    while pos + 1 < len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let n = f.read(&mut buf).ok()?;
        if n < 2 {
            return None;
        }
        for i in 0..n - 1 {
            if buf[i] == 0xff && (buf[i + 1] & 0xfe) == 0xf8 {
                return Some(pos + i as u64);
            }
        }
        pos += (n - 1) as u64;
    }
    None
}

/// A FLAC frame stream that can start at an arbitrary sample position.
struct FlacSource {
    fr: claxon::frame::FrameReader<claxon::input::BufferedReader<File>>,
    block: Option<claxon::Block>,
    pos: u32,
    skip: u32,
    channels: usize,
}

impl FlacSource {
    fn open(path: &str, target: u64, total: u64, index: &Option<FlacIndex>) -> Option<FlacSource> {
        let f = File::open(path).ok()?;
        let flen = f.metadata().ok()?.len();
        drop(f);
        let (astart, table): (u64, &[(u64, u64)]) = match index {
            Some(ix) => (ix.audio_start, &ix.seek[..]),
            None => (0, &[]),
        };
        let mut start = astart;
        if !table.is_empty() {
            let mut off = 0u64;
            for &(s, o) in table {
                if s <= target {
                    off = o;
                } else {
                    break;
                }
            }
            start = astart.saturating_add(off);
        } else if total > 0 && flen > astart {
            // Bitrate is roughly constant: jump proportionally and keep a
            // margin so decoding starts before the target and skips ahead.
            let frac = (target.min(total) as u128 * (flen - astart) as u128 / total as u128) as u64;
            start = astart + frac.saturating_sub(160 * 1024);
        }
        let mut pos = start;
        for _ in 0..256 {
            if pos >= flen {
                break;
            }
            if let Some(src) = Self::try_at(path, pos, target, total) {
                return Some(src);
            }
            pos = find_sync(path, pos + 1)?;
        }
        None
    }

    fn try_at(path: &str, pos: u64, target: u64, total: u64) -> Option<FlacSource> {
        let mut f = File::open(path).ok()?;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut fr = claxon::frame::FrameReader::new(claxon::input::BufferedReader::new(f));
        let block = match fr.read_next_or_eof(Vec::new()) {
            Ok(Some(b)) => b,
            _ => return None,
        };
        let time = block.time();
        if block.duration() == 0 {
            return None;
        }
        if total > 0 && time > total {
            return None; // a false sync: frame number beyond the stream
        }
        let skip = if target > time {
            (target - time).min(u32::MAX as u64) as u32
        } else {
            0
        };
        let channels = block.channels().max(1) as usize;
        eprintln!(
            "flac seek: at byte {} -> sample {} (target {}), skip {}",
            pos, time, target, skip
        );
        Some(FlacSource {
            fr,
            block: Some(block),
            pos: 0,
            skip,
            channels,
        })
    }

    /// Fill `out` with the next interleaved frame (L, R; R copies L for mono).
    fn next_frame(&mut self, out: &mut [i32; 2]) -> Option<()> {
        loop {
            let dur = match &self.block {
                Some(b) => b.duration(),
                None => return None,
            };
            if self.pos >= dur {
                let b = self.block.take().unwrap();
                let buf = b.into_buffer();
                match self.fr.read_next_or_eof(buf) {
                    Ok(Some(nb)) => {
                        self.block = Some(nb);
                        self.pos = 0;
                    }
                    _ => {
                        self.block = None;
                        return None;
                    }
                }
                continue;
            }
            if self.skip > 0 {
                self.skip -= 1;
                self.pos += 1;
                continue;
            }
            let b = self.block.as_ref().unwrap();
            let i = self.pos;
            self.pos += 1;
            let l = b.sample(0, i);
            let r = if self.channels > 1 { b.sample(1, i) } else { l };
            out[0] = l;
            out[1] = r;
            return Some(());
        }
    }
}

fn run_flac(path: &str, channels: u32, rate: u32, bits: u32, st: Arc<Shared>) {
    audio_priority();
    let total = st.total_frames.load(Ordering::Relaxed) as u64;
    let index = parse_flac_index(path);
    let out_ch = channels.clamp(1, 2);
    let mut src = match FlacSource::open(path, 0, total, &index) {
        Some(s) => s,
        None => {
            st.set_error("flac: cannot locate audio frames".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let (pcm, out_rate) = match open_pcm(out_ch, rate) {
        Some(p) => p,
        None => {
            st.set_error("snd_pcm_open/set_params failed".into());
            return;
        }
    };
    let mut eqc = EqChain::new(out_rate, out_ch as usize);
    let shift = bits.saturating_sub(16);
    let bpf = out_ch as usize * 2;
    // 1024 帧（约 23ms）一写：分块小一点，解码和 UI 才好交替上核心。
    let chunk_frames = 1024usize;
    let chunk_bytes = chunk_frames * bpf;
    let mut out: Vec<u8> = Vec::with_capacity(chunk_bytes + 8);
    let mut fr = [0i32; 2];
    loop {
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        while st.playing.load(Ordering::Relaxed) == PAUSED {
            if st.finished.load(Ordering::Relaxed) != 0 {
                break;
            }
            if let Some(sec) = take_seek(&st) {
                let target = sec as u64 * rate as u64;
                match FlacSource::open(path, target, total, &index) {
                    Some(ns) => {
                        src = ns;
                        ack_seek(&st, target);
                        pcm_flush(pcm);
                        eqc.reset();
                    }
                    None => {
                        eprintln!("flac seek: cannot locate frame at {} (paused)", target);
                        ack_seek(&st, st.pos_frames.load(Ordering::Relaxed) as u64);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if st.finished.load(Ordering::Relaxed) != 0 {
            break;
        }
        if let Some(sec) = take_seek(&st) {
            let target = sec as u64 * rate as u64;
            match FlacSource::open(path, target, total, &index) {
                Some(ns) => {
                    src = ns;
                    ack_seek(&st, target);
                    pcm_flush(pcm);
                    eqc.reset();
                }
                None => {
                    eprintln!("flac seek: cannot locate frame at {}", target);
                    ack_seek(&st, st.pos_frames.load(Ordering::Relaxed) as u64);
                }
            }
        }
        out.clear();
        let mut eof = false;
        while out.len() < chunk_bytes {
            match src.next_frame(&mut fr) {
                Some(()) => {
                    let l = (fr[0] >> shift).clamp(-32768, 32767) as i16;
                    out.extend_from_slice(&l.to_le_bytes());
                    if out_ch > 1 {
                        let r = (fr[1] >> shift).clamp(-32768, 32767) as i16;
                        out.extend_from_slice(&r.to_le_bytes());
                    }
                }
                None => {
                    eof = true;
                    break;
                }
            }
        }
        if out.is_empty() {
            break;
        }
        if !write_pcm(pcm, &mut out, out_ch, &st, &mut eqc) {
            unsafe { snd_pcm_close(pcm) };
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
        if eof {
            break;
        }
    }
    unsafe {
        snd_pcm_drop(pcm);
        snd_pcm_close(pcm);
    }
    st.finished.store(1, Ordering::Relaxed);
    st.closed.store(1, Ordering::Relaxed);
    eprintln!("audio: finished");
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

// ---- MP3 -----------------------------------------------------------------

#[derive(Clone, Copy)]
struct Mp3Header {
    ver1: bool,
    rate: u32,
    spf: u32,
    frame_len: u64,
    side: usize,
    mono: bool,
}

/// Parse a Layer III frame header at the start of `b`.
fn mp3_parse(b: &[u8]) -> Option<Mp3Header> {
    if b.len() < 4 || b[0] != 0xff || (b[1] & 0xe0) != 0xe0 {
        return None;
    }
    let ver_bits = (b[1] >> 3) & 3;
    let layer = (b[1] >> 1) & 3;
    if layer != 1 || ver_bits == 1 {
        return None; // Layer III only; 01 is reserved
    }
    let br_idx = (b[2] >> 4) & 0x0f;
    let sr_idx = (b[2] >> 2) & 3;
    let pad = ((b[2] >> 1) & 1) as u64;
    let chan_mode = b[3] >> 6;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 {
        return None;
    }
    let ver1 = ver_bits == 3;
    let shift = if ver1 { 0 } else if ver_bits == 2 { 1 } else { 2 };
    let rate = [44100u32, 48000, 32000][sr_idx as usize] >> shift;
    let kbps = if ver1 {
        [0u32, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320][br_idx as usize]
    } else {
        [0u32, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160][br_idx as usize]
    };
    let mono = chan_mode == 3;
    let frame_len = (if ver1 { 144u64 } else { 72 }) * kbps as u64 * 1000 / rate as u64 + pad;
    let side = if ver1 {
        if mono { 17 } else { 32 }
    } else if mono {
        9
    } else {
        17
    };
    Some(Mp3Header {
        ver1,
        rate,
        spf: if ver1 { 1152 } else { 576 },
        frame_len,
        side,
        mono,
    })
}

struct Mp3Index {
    first: Mp3Header,
    total: u64,
    /// (sample number, byte offset) at each frame start.
    entries: Vec<(u64, u64)>,
}

/// Walk the frame headers once: exact duration and cheap seeking.
/// 顺序单遍扫描：旧实现每帧都 seek + 重读 8KB，相当于把文件重复读十几遍，
/// 大文件建索引要好几秒。
fn build_mp3_index(path: &str) -> Option<Mp3Index> {
    let mut f = File::open(path).ok()?;
    let flen = f.metadata().ok()?.len();
    let mut start = 0u64;
    let mut tag = [0u8; 10];
    if f.read(&mut tag).ok()? == 10 && &tag[0..3] == b"ID3" {
        let sz = ((tag[6] as u64 & 0x7f) << 21)
            | ((tag[7] as u64 & 0x7f) << 14)
            | ((tag[8] as u64 & 0x7f) << 7)
            | (tag[9] as u64 & 0x7f);
        start = 10 + sz + if tag[5] & 0x10 != 0 { 10 } else { 0 };
    }
    let mut pos = start;
    let mut samples = 0u64;
    let mut entries: Vec<(u64, u64)> = Vec::new();
    let mut first: Option<Mp3Header> = None;
    let mut buf = vec![0u8; 128 * 1024];
    while pos + 4 <= flen {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let n = f.read(&mut buf).ok()?;
        if n < 4 {
            break;
        }
        let mut i = 0usize;
        // 当前帧跨过缓冲区末尾时，直接跳到帧尾再重新读。
        let mut jump: Option<u64> = None;
        while i + 4 <= n {
            if buf[i] == 0xff && (buf[i + 1] & 0xe0) == 0xe0 {
                if let Some(h) = mp3_parse(&buf[i..]) {
                    let fpos = pos + i as u64;
                    if fpos + h.frame_len <= flen {
                        if first.is_none() {
                            first = Some(h);
                        }
                        entries.push((samples, fpos));
                        samples += h.spf as u64;
                        let ni = i + h.frame_len as usize;
                        // 留 3 字节，避免帧头被缓冲区边界切开。
                        if ni + 3 <= n {
                            i = ni;
                        } else {
                            jump = Some(fpos + h.frame_len);
                            break;
                        }
                        continue;
                    }
                }
            }
            i += 1;
        }
        pos = jump.unwrap_or(pos + (n as u64 - 3));
    }
    let first = first?;
    if entries.is_empty() {
        return None;
    }
    Some(Mp3Index {
        first,
        total: samples,
        entries,
    })
}

/// 返回 ID3v2 标签总长度（10 字节头 + 主体 + 可选 footer）；非 ID3 头返回 None。
fn id3v2_tag_len(tag: &[u8; 10]) -> Option<u64> {
    if &tag[0..3] != b"ID3" {
        return None;
    }
    let size = ((tag[6] as u64 & 0x7f) << 21)
        | ((tag[7] as u64 & 0x7f) << 14)
        | ((tag[8] as u64 & 0x7f) << 7)
        | (tag[9] as u64 & 0x7f);
    Some(10 + size + if tag[5] & 0x10 != 0 { 10 } else { 0 })
}

fn start_mp3(path: &str) -> Option<Arc<Shared>> {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("audio: cannot open mp3 {}: {}", path, e);
            return None;
        }
    };
    // 有些文件会连续拼接多个 ID3v2 标签（本批 soak 在“堆伤.mp3”上遇到
    // 两个标签，首帧位于 ~8.2KB）。必须逐个跳过，不能只看文件头一次。
    let mut start = 0u64;
    for _ in 0..8 {
        if f.seek(SeekFrom::Start(start)).is_err() {
            return None;
        }
        let mut tag = [0u8; 10];
        if f.read_exact(&mut tag).is_err() {
            break;
        }
        let Some(tag_len) = id3v2_tag_len(&tag) else {
            break;
        };
        start = start.saturating_add(tag_len);
    }
    if f.seek(SeekFrom::Start(start)).is_err() {
        return None;
    }
    // 标签之间可能还有少量填充/垃圾；给首帧搜索留出足够空间，但不要为
    // 异常文件无限扫描。真正的完整索引仍由 build_mp3_index 负责。
    let mut buf = [0u8; 65536];
    let n = match f.read(&mut buf) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("audio: cannot read mp3 {}: {}", path, e);
            return None;
        }
    };
    let mut hdr = None;
    for i in 0..n.saturating_sub(4) {
        if buf[i] == 0xff {
            if let Some(h) = mp3_parse(&buf[i..]) {
                hdr = Some(h);
                break;
            }
        }
    }
    let hdr = match hdr {
        Some(h) => h,
        None => {
            eprintln!("audio: {}: no MP3 frame header near offset {}", path, start);
            return None;
        }
    };
    let channels = if hdr.mono { 1 } else { 2 };
    let shared = Arc::new(Shared {
        pos_frames: AtomicU32::new(0),
        total_frames: AtomicU32::new(0),
        playing: AtomicU8::new(PLAYING),
        finished: AtomicU8::new(0),
        closed: AtomicU8::new(0),
        rate: AtomicU32::new(hdr.rate),
        channels: AtomicU32::new(channels),
        // MP3 是有损格式，位深记为 0（信息面板显示“有损”）。
        bits: AtomicU32::new(0),
        seek_to: AtomicU32::new(SEEK_NONE),
        seek_ack: AtomicU32::new(SEEK_NONE),
        error: Mutex::new(None),
    });
    eprintln!(
        "audio: {} mp3 ch={} rate={} vbr-index pending",
        path, channels, hdr.rate
    );
    let st = shared.clone();
    let path = path.to_string();
    std::thread::spawn(move || run_mp3(&path, st));
    Some(shared)
}

fn run_mp3(path: &str, st: Arc<Shared>) {
    audio_priority();
    let t_idx = std::time::Instant::now();
    let idx = match build_mp3_index(path) {
        Some(i) => i,
        None => {
            st.set_error("mp3: no Layer III frames found".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    eprintln!("audio: mp3 index built in {}ms", t_idx.elapsed().as_millis());
    let rate = idx.first.rate;
    let channels = if idx.first.mono { 1u32 } else { 2 };
    st.rate.store(rate, Ordering::Relaxed);
    st.total_frames.store(
        idx.total.min(u32::MAX as u64) as u32,
        Ordering::Relaxed,
    );
    eprintln!(
        "audio: mp3 index {} frames, {} samples, {}s",
        idx.entries.len(),
        idx.total,
        idx.total / rate.max(1) as u64
    );
    let (pcm, out_rate) = match open_pcm(channels, rate) {
        Some(p) => p,
        None => {
            st.set_error("mp3: snd_pcm_open failed".into());
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    let mut eqc = EqChain::new(out_rate, channels as usize);
    let dec = unsafe { r3mp3_new() };
    if dec.is_null() {
        unsafe { snd_pcm_close(pcm) };
        st.set_error("mp3: cannot allocate decoder".into());
        st.finished.store(1, Ordering::Relaxed);
        st.closed.store(1, Ordering::Relaxed);
        return;
    }
    let mut reader = match File::open(path) {
        Ok(f) => std::io::BufReader::with_capacity(256 * 1024, f),
        Err(e) => {
            unsafe {
                r3mp3_free(dec);
                snd_pcm_close(pcm);
            }
            st.set_error(format!("mp3 open: {}", e));
            st.finished.store(1, Ordering::Relaxed);
            st.closed.store(1, Ordering::Relaxed);
            return;
        }
    };
    // minimp3 一次调用解一帧；输入缓冲剩不到 4KB 就续读。
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0usize;
    let mut pos = 0usize;
    let mut at = 0usize; // 下一个待输出帧在索引里的序号
    let mut target = 0usize; // seek 预热：到这个序号才开始输出
    let mut out: Vec<u8> = Vec::with_capacity(1152 * 16 * channels as usize * 2);
    let mut pending = 0usize;
    let mut samples = vec![0i16; 2304];
    let prof = std::env::var_os("R3_AUDIOPROF").is_some();
    let mut prof_n = 0u32;
    let mut prof_us = 0u128;
    'restart: loop {
        if st.finished.load(Ordering::Relaxed) != 0 || at >= idx.entries.len() {
            break;
        }
        // 必须走 BufReader 自己的 seek：直接 get_mut().seek 只改底层文件
        // 位置，BufReader 里残留的旧数据（最多 256KB ≈ 7~8 秒音频）仍会被
        // 先读出来，表现为“seek 之后还要等好几秒才跳到目标位置”。
        if reader
            .seek(SeekFrom::Start(idx.entries[at].1))
            .is_err()
        {
            break;
        }
        unsafe { r3mp3_reset(dec) };
        len = 0;
        pos = 0;
        out.clear();
        pending = 0;
        loop {
            if st.finished.load(Ordering::Relaxed) != 0 {
                break 'restart;
            }
            if let Some(sec) = take_seek(&st) {
                let want = sec as u64 * rate as u64;
                let s = match idx.entries.binary_search_by(|e| e.0.cmp(&want)) {
                    Ok(i) => i,
                    Err(i) => i.saturating_sub(1),
                };
                // 多退 8 帧预热：MP3 的 bit reservoir 依赖前几帧的数据。
                target = s;
                at = s.saturating_sub(8);
                ack_seek(&st, idx.entries[s].0);
                pcm_flush(pcm);
                eqc.reset();
                continue 'restart;
            }
            if st.playing.load(Ordering::Relaxed) == PAUSED {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            if len - pos < 4096 {
                buf.copy_within(pos..len, 0);
                len -= pos;
                pos = 0;
                match reader.read(&mut buf[len..]) {
                    Ok(0) => {
                        if len == 0 {
                            break;
                        }
                    }
                    Ok(n) => len += n,
                    Err(_) => break,
                }
            }
            let t_dec = std::time::Instant::now();
            let mut used = 0i32;
            let mut ch = 0i32;
            let mut hz = 0i32;
            let n = unsafe {
                r3mp3_decode(
                    dec,
                    buf[pos..].as_ptr(),
                    (len - pos) as c_int,
                    samples.as_mut_ptr(),
                    &mut used,
                    &mut ch,
                    &mut hz,
                )
            };
            if prof {
                prof_us += t_dec.elapsed().as_micros();
                prof_n += 1;
                if prof_n >= 100 {
                    eprintln!(
                        "mp3 decode: {} us/frame ({} frames)",
                        prof_us / prof_n as u128,
                        prof_n
                    );
                    prof_n = 0;
                    prof_us = 0;
                }
            }
            if used <= 0 {
                // 没找到帧头：剩的数据不够一帧（EOF/坏流），跳一字节防死循环。
                if len - pos >= buf.len() || len - pos < 4 {
                    break;
                }
                pos += 1;
                continue;
            }
            pos += used as usize;
            // 只要解码器消耗了索引帧就必须前进。 Xing/LAME 头、尾部残帧或
            // 不产出样本的帧也会走到 n==0；若仍停在原索引项，EOF 后外层会
            // 反复 seek 回同一位置，finished 永远不会置位。
            let frame_at = at;
            at = at.saturating_add(1);
            let n = n.max(0) as usize;
            if n == 0 {
                continue;
            }
            if frame_at >= target {
                let ch = ch.clamp(1, 2) as usize;
                let bytes = n * ch * 2;
                // minimp3 输出交织的 s16，直接攒批写给 ALSA。
                out.extend_from_slice(unsafe {
                    std::slice::from_raw_parts(samples.as_ptr() as *const u8, bytes)
                });
                pending += 1;
                // 攒 4 帧（约 92ms 音频）就写给 ALSA：一次攒太多会让解码
                // 连续占住单核几十毫秒，UI 那边就是一次卡顿。
                if pending >= 4 || frame_at + 1 >= idx.entries.len() {
                    if !write_pcm(pcm, &mut out, channels, &st, &mut eqc) {
                        unsafe {
                            r3mp3_free(dec);
                            snd_pcm_close(pcm);
                        }
                        st.finished.store(1, Ordering::Relaxed);
                        st.closed.store(1, Ordering::Relaxed);
                        return;
                    }
                    out.clear();
                    pending = 0;
                }
            }
        }
        // 能走到这里说明内层因 EOF、坏数据或无法继续而自然退出。新 seek
        // 已在上面 `continue 'restart`；此处绝不能再从同一个 at 重新开始，
        // 否则尾部无法解码的残帧会形成“seek→读→EOF”的忙循环。
        break;
    }
    unsafe {
        r3mp3_free(dec);
        snd_pcm_drop(pcm);
        snd_pcm_close(pcm);
    }
    st.finished.store(1, Ordering::Relaxed);
    st.closed.store(1, Ordering::Relaxed);
    eprintln!("audio: mp3 finished");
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
