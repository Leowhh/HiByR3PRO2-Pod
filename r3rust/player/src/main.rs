//! Rust frontend for the HiBy R3 PRO II.
//!
//! The device is a 480x720 RGB565 framebuffer, evdev touch + keys, a TF card,
//! WiFi/Bluetooth radios and a battery gauge — essentially a pocket computer
//! without a modem. The UI is the gesture-driven shell in `shell`, rendered
//! with integer-only drawing into the framebuffer; audio is decoded in a
//! worker thread and played through alsa.

mod audio;
mod canvas;
mod cover;
mod cue;
mod eq;
mod font;
mod gbk;
mod media;
mod motion;
mod playback;
mod shell;
mod theme;

use canvas::Canvas;
use font::Text;
use media::PlaybackApi;
use shell::{Action, BtDevice, Route, Shell, Track, WifiAp};
use std::ffi::CString;
use std::fs::write as fs_write;
use std::mem::size_of;
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 排查内存用的全局分配器：未启用时直接转发 System，不做计数；设了
/// `R3_ALLOC_LOG` 时把每次 ≥256KB 的分配/释放连同存活字节和线程 id 写进 stderr。
mod memlog {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
    use std::time::Instant;

    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static ON: AtomicBool = AtomicBool::new(false);
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    const MIN: usize = 256 * 1024;
    const MAX_LINES: usize = 800;

    pub struct LogAlloc;

    unsafe impl GlobalAlloc for LogAlloc {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            if !ON.load(Relaxed) {
                return System.alloc(l);
            }
            let p = System.alloc(l);
            if !p.is_null() {
                let live = LIVE.fetch_add(l.size(), Relaxed) + l.size();
                if l.size() >= MIN {
                    log('+', l.size(), live);
                }
            }
            p
        }

        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            if !ON.load(Relaxed) {
                return System.dealloc(p, l);
            }
            System.dealloc(p, l);
            let live = live_sub(l.size());
            if l.size() >= MIN {
                log('-', l.size(), live);
            }
        }

        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            if !ON.load(Relaxed) {
                return System.realloc(p, l, n);
            }
            let q = System.realloc(p, l, n);
            if !q.is_null() {
                let live = if n >= l.size() {
                    LIVE.fetch_add(n - l.size(), Relaxed) + (n - l.size())
                } else {
                    live_sub(l.size() - n)
                };
                if l.size() >= MIN || n >= MIN {
                    log(if n >= l.size() { '+' } else { '~' }, n.max(l.size()), live);
                }
            }
            q
        }
    }

    /// 统计开启前分配的内存可能在开启后释放；饱和到 0，避免日志出现
    /// usize 回绕。只影响 R3_ALLOC_LOG 诊断，不参与实际分配决策。
    fn live_sub(n: usize) -> usize {
        let mut cur = LIVE.load(Relaxed);
        loop {
            let next = cur.saturating_sub(n);
            match LIVE.compare_exchange_weak(cur, next, Relaxed, Relaxed) {
                Ok(_) => return next,
                Err(seen) => cur = seen,
            }
        }
    }

    fn log(kind: char, size: usize, live: usize) {
        if !ON.load(Relaxed) || COUNT.fetch_add(1, Relaxed) >= MAX_LINES {
            return;
        }
        let t0 = T0.get_or_init(Instant::now);
        eprintln!(
            "alloc {kind} {size} live={live} thread={:?} t={}ms",
            std::thread::current().id(),
            t0.elapsed().as_millis()
        );
    }

    pub fn init() {
        ON.store(std::env::var_os("R3_ALLOC_LOG").is_some(), Relaxed);
    }
}

#[global_allocator]
static ALLOC: memlog::LogAlloc = memlog::LogAlloc;

const W: i32 = shell::W;
const H: i32 = shell::H;

const FBIOGET_VSCREENINFO: c_int = 0x4600;
const FBIOGET_FSCREENINFO: c_int = 0x4602;
const FBIOPAN_DISPLAY: c_int = 0x4606;
const FBIOBLANK: c_int = 0x4611;
const FB_BLANK_UNBLANK: c_int = 0;

const BL_PATH: &str = "/sys/class/backlight/backlight_pwm0/brightness";
const BL_MAX: &str = "/sys/class/backlight/backlight_pwm0/max_brightness";
const MUSIC_ROOT: &str = "/data/mnt/sd_0/MUSIC";
const MOUNT_POINT: &str = "/data/mnt/sd_0";
const CARD_BLOCKS: [&str; 4] = ["mmcblk0p1", "mmcblk1p1", "mmcblk0", "mmcblk1"];
const CARD_CHECK: Duration = Duration::from_secs(2);
const BUILD: &str = "0.2.0 shell";
static UX_EXPORT_REQUESTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

extern "C" fn request_ux_export(_sig: c_int) {
    UX_EXPORT_REQUESTED.store(true, Ordering::Relaxed);
}

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const BTN_TOUCH: u16 = 0x14a;
const KEY_POWER: u16 = 116;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
const KEY_NEXTSONG: u16 = 163;
const KEY_PLAYPAUSE: u16 = 164;
const KEY_PREVIOUSSONG: u16 = 165;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FbVarScreeninfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

impl Default for FbVarScreeninfo {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FbFixScreeninfo {
    id: [u8; 16],
    smem_start: u32,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: u32,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

impl Default for FbFixScreeninfo {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    tv_sec: i32,
    tv_usec: i32,
    type_: u16,
    code: u16,
    value: i32,
}

fn monotonic_us() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec.max(0) as u64 * 1_000_000 + ts.tv_nsec.max(0) as u64 / 1_000
}

fn thread_cpu_us() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec.max(0) as u64 * 1_000_000 + ts.tv_nsec.max(0) as u64 / 1_000
}

fn realtime_us() -> u64 {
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
    if event_us + 60_000_000 >= mono_now && event_us <= mono_now + 50_000 {
        return Some(event_us);
    }
    let real_now = realtime_us();
    if event_us.abs_diff(real_now) > 60_000_000 {
        return None;
    }
    let offset = real_now as i128 - mono_now as i128;
    let mapped = event_us as i128 - offset;
    (mapped >= 0 && mapped <= mono_now as i128 + 50_000)
        .then_some(mapped as u64)
}

// 高频探针只写定长内存记录。逐帧 eprintln 会在串口/慢速 stderr 上直接
// 改变被测量的帧率；测试结束后由文件触发器一次性导出 CSV。
const UX_FRAME_CAP: usize = 4096;
#[derive(Clone, Copy)]
struct UxFrame {
    v: [i64; 48],
}

impl Default for UxFrame {
    fn default() -> Self {
        Self { v: [0; 48] }
    }
}

const UX_FRAME_HEADER: &str = "seq,now_ms,since_present_us,prior_to_loop_us,frame_gate_ms,loops_since_present,wake_code,input_events,input_readable_at_wake,input_age_at_read_us,input_to_draw_us,input_to_flip_return_us,select_us,input_stage_us,actions_us,poller_us,draw_us,present_us,total_to_flip_return_us,dirty,animating,playing,route_code,event_time_valid,idle_loops_since_frame,select_errors,script_us,persist_us,trim_us,prev_prefetch_us,scan_us,flip_mono_us,first_event_mono_us,gesture_id,gesture_phase,lib_sync_us,lib_art_poll_us,lib_chrome_us,lib_list_us,draw_cpu_us,flip_cpu_us,rows_written,rows_hit,lib_index_us,capture_us,capture_count,album_art_us,album_text_us";
// wake_code: 0=input,1=animation,2=dirty,3=progress,4=idle。
// route_code 与 Route 声明顺序一致：Home=0,Library=1,NowPlaying=2,
// Settings=3,Connect=4,Battery=5,Clock=6,Storage=7,About=8。

fn export_ux_frames(path: &Path, frames: &std::collections::VecDeque<UxFrame>, dropped: u64) {
    let mut out = String::with_capacity(frames.len() * 220 + UX_FRAME_HEADER.len() + 1);
    out.push_str(UX_FRAME_HEADER);
    out.push('\n');
    for rec in frames {
        for (i, value) in rec.v.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&value.to_string());
        }
        out.push('\n');
    }
    if std::fs::write(path, out.as_bytes()).is_err() {
        eprintln!("uxframes export failed path={}", path.display());
        return;
    }
    eprintln!(
        "uxframes exported path={} rows={} dropped_after_cap={dropped}",
        path.display(),
        frames.len()
    );
}

struct Fb {
    fd: c_int,
    var: FbVarScreeninfo,
    fix: FbFixScreeninfo,
    map: *mut u8,
    front: usize,
}

impl Fb {
    fn open() -> Option<Fb> {
        let path = CString::new("/dev/fb0").ok()?;
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR) };
        if fd < 0 {
            return None;
        }
        let mut var = FbVarScreeninfo::default();
        let mut fix = FbFixScreeninfo::default();
        unsafe {
            if libc::ioctl(fd, FBIOGET_VSCREENINFO, &mut var) < 0
                || libc::ioctl(fd, FBIOGET_FSCREENINFO, &mut fix) < 0
            {
                libc::close(fd);
                return None;
            }
            let map = libc::mmap(
                ptr::null_mut(),
                fix.smem_len as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            );
            if map == libc::MAP_FAILED {
                libc::close(fd);
                return None;
            }
            libc::ioctl(fd, FBIOBLANK, FB_BLANK_UNBLANK);
            Some(Fb {
                fd,
                var,
                fix,
                map: map as *mut u8,
                front: 0,
            })
        }
    }

    fn frame(&self, buf: usize) -> *mut u16 {
        unsafe {
            self.map
                .add(buf * self.fix.line_length as usize * self.var.yres as usize)
                as *mut u16
        }
    }

    fn flip(&mut self, buf: usize) -> bool {
        self.var.yoffset = buf as u32 * self.var.yres;
        let ok = unsafe { libc::ioctl(self.fd, FBIOPAN_DISPLAY, &mut self.var) >= 0 };
        if ok {
            self.front = buf;
        }
        ok
    }

    fn stride(&self) -> usize {
        self.fix.line_length as usize / 2
    }

    // 双缓冲由 `front` 索引保证同一时刻只有 UI 线程写 back 缓冲；fb0 的
    // mmap 生命周期覆盖整个 Fb，调用方不会跨 flip 持有这个切片。
    #[allow(clippy::mut_from_ref)]
    fn buf_mut(&self, buf: usize) -> &mut [u16] {
        let n = self.stride() * H as usize;
        unsafe { std::slice::from_raw_parts_mut(self.frame(buf), n) }
    }
}

fn dump_frame(fb: &Fb, buf: usize) {
    if std::env::var_os("R3_DUMP").is_none() {
        return;
    }
    let p = fb.frame(buf) as *const u8;
    let n = fb.fix.line_length as usize * fb.var.yres as usize;
    let data = unsafe { std::slice::from_raw_parts(p, n) };
    match std::fs::write("/usr/data/r3dev/frame.raw", data) {
        Ok(()) => eprintln!("dumped frame.raw {} bytes", n),
        Err(e) => eprintln!("dump failed: {}", e),
    }
}

fn splash(fb: &mut Fb, text: &mut Text, msg: &str) {
    let th = theme::Theme::dark();
    let back = 1 - fb.front;
    {
        let mut cv = Canvas::new(fb.buf_mut(back), fb.stride(), W, H);
        cv.fill(th.bg);
        text.draw_center(&mut cv, 0, W, H / 2, msg, 22.0, th.text2, 255);
    }
    fb.flip(back);
}

// ---- library -------------------------------------------------------------

fn scan_tracks(root: &str) -> (Vec<Track>, bool) {
    let root_readable = std::fs::read_dir(root).is_ok();
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, bool)>, seen: &mut usize) {
        let rd = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(_) => return,
        };
        for e in rd.flatten() {
            // Yield the card between bursts of directory reads so the UI
            // never waits on filesystem work.
            *seen += 1;
            if *seen % 128 == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            let p = e.path();
            if p.is_dir() {
                walk(&p, out, seen);
            } else {
                let ext = p
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "flac" || ext == "wav" || ext == "mp3" {
                    out.push((p, false));
                } else if ext == "cue" {
                    out.push((p, true));
                }
            }
        }
    }
    let mut files = Vec::new();
    let mut seen = 0usize;
    walk(Path::new(root), &mut files, &mut seen);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    // 先展开 CUE：一个整轨文件按时间拆成多条虚拟曲目，原整轨不再单独出现。
    let mut consumed: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut out: Vec<Track> = Vec::new();
    for (p, is_cue) in &files {
        if !*is_cue {
            continue;
        }
        let Some(sheet) = crate::cue::parse(p) else {
            continue;
        };
        let Some(audio) = sheet.resolve_audio(p) else {
            continue;
        };
        consumed.insert(audio.clone());
        let path = audio.to_string_lossy().to_string();
        for (k, t) in sheet.tracks.into_iter().enumerate() {
            // 有些 CUE 不写 TITLE，退化成“第 N 轨”，避免整张专辑一堆同名文件。
            let title = if t.title.trim().is_empty() {
                format!("第{}轨", k + 1)
            } else {
                t.title
            };
            out.push(Track::from_cue(
                &path,
                &title,
                &t.artist,
                t.start_ms,
                t.end_ms,
            ));
        }
    }
    for (p, is_cue) in files {
        if is_cue || consumed.contains(&p) {
            continue;
        }
        out.push(Track::from_path(&p.to_string_lossy()));
    }
    // 同一文件的多个分轨按起点排列，整体再按路径排序，保持列表稳定。
    out.sort_by(|a, b| a.path.cmp(&b.path).then(a.start_ms.cmp(&b.start_ms)));
    (out, root_readable)
}

const DB_PATH: &str = "/usr/data/r3dev/library.txt";

/// Path list from the last scan. Returns empty when the file is missing or
/// was written for another root.
fn load_cached(root: &str) -> Vec<Track> {
    let t0 = Instant::now();
    let s = match std::fs::read_to_string(DB_PATH) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let mut lines = s.lines();
    let head = lines.next().unwrap_or("");
    if !head.starts_with("#r3lib ") || &head[7..] != root {
        return Vec::new();
    }
    let tracks: Vec<Track> = lines
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut it = l.splitn(5, '\t');
            let p = it.next().unwrap_or("");
            match (it.next(), it.next(), it.next(), it.next()) {
                (Some(t), Some(a), Some(s), Some(e)) => Track::from_cue(
                    p,
                    t,
                    a,
                    s.parse().unwrap_or(0),
                    e.parse().unwrap_or(0),
                ),
                _ => Track::from_path(p),
            }
        })
        .collect();
    if std::env::var_os("R3_PROF").is_some() {
        eprintln!(
            "load_cached: {} tracks in {}ms ({} bytes)",
            tracks.len(),
            t0.elapsed().as_millis(),
            s.len()
        );
    }
    tracks
}

fn track_needs_cached_metadata(t: &Track) -> bool {
    let from_path = Track::from_path(&t.path);
    t.start_ms > 0
        || t.end_ms > 0
        || t.title != from_path.title
        || t.artist != from_path.artist
}

fn save_cached(root: &str, tracks: &[Track]) {
    let t0 = Instant::now();
    let mut s = String::with_capacity(tracks.len() * 72 + 64);
    s.push_str("#r3lib ");
    s.push_str(root);
    s.push('\n');
    for t in tracks {
        // start=end=0 也可能是 CUE 的第一轨或未知终点轨；仅按时间判断会
        // 丢掉其标题/艺术家，导致下次扫描判 changed 并清空全部行/封面缓存。
        // 普通整轨仍写兼容的一行路径，只有路径推导无法还原的元数据才写五列。
        if track_needs_cached_metadata(t) {
            // CUE/特殊命名元数据需要把标题、艺术家与起止时间一起存下来。
            s.push_str(&t.path);
            s.push('\t');
            s.push_str(&t.title);
            s.push('\t');
            s.push_str(&t.artist);
            s.push('\t');
            s.push_str(&t.start_ms.to_string());
            s.push('\t');
            s.push_str(&t.end_ms.to_string());
            s.push('\n');
        } else {
            s.push_str(&t.path);
            s.push('\n');
        }
    }
    let tmp = format!("{}.tmp", DB_PATH);
    if std::fs::write(&tmp, s.as_bytes()).is_ok() {
        let _ = std::fs::rename(&tmp, DB_PATH);
    }
    if std::env::var_os("R3_UXPROBE").is_some() {
        eprintln!(
            "uxlib stage=save_cached us={} tracks={} bytes={}",
            t0.elapsed().as_micros(),
            tracks.len(),
            s.len()
        );
    }
}

/// 全库缓存只保留一个待写快照。扫描/拔插卡连续发生时，后台线程始终写最新
/// 版本，避免多个写线程竞争同一个 `.tmp`，也避免 UI 同步序列化几百 KB 文本。
struct CacheWriter {
    slot: std::sync::Mutex<Option<(String, Arc<Vec<Track>>)>>,
    wake: std::sync::Condvar,
}

impl CacheWriter {
    fn new() -> Arc<Self> {
        let writer = Arc::new(Self {
            slot: std::sync::Mutex::new(None),
            wake: std::sync::Condvar::new(),
        });
        let worker = writer.clone();
        let _ = std::thread::Builder::new()
            .name("r3-cache".to_string())
            .spawn(move || {
                background_priority();
                loop {
                    let job = {
                        let mut slot = worker
                            .slot
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        while slot.is_none() {
                            slot = worker
                                .wake
                                .wait(slot)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                        slot.take()
                    };
                    if let Some((root, tracks)) = job {
                        save_cached(&root, &tracks);
                    }
                }
            });
        writer
    }

    fn submit(&self, root: String, tracks: Arc<Vec<Track>>) {
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((root, tracks));
        self.wake.notify_one();
    }
}

struct ScanResult {
    root: String,
    mounted: bool,
    root_readable: bool,
    tracks: Vec<Track>,
    epoch: u64,
}

#[derive(Clone, Copy)]
struct CardState {
    mounted: bool,
    present: bool,
    mount_attempt: bool,
}

/// Scan the card off the UI thread. Waits for the card at boot and retries
/// while it is still empty, so the UI never blocks on the filesystem.
fn spawn_scan(root: String, tx: std::sync::mpsc::Sender<ScanResult>, epoch: u64) {
    std::thread::spawn(move || {
        background_priority();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut mounted = mounted_at(MOUNT_POINT) || try_mount_card();
        let (mut tracks, mut root_readable) = if mounted {
            scan_tracks(&root)
        } else {
            (Vec::new(), false)
        };
        while tracks.is_empty() && !root_readable && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(600));
            mounted = mounted_at(MOUNT_POINT) || try_mount_card();
            if mounted {
                (tracks, root_readable) = scan_tracks(&root);
            }
        }
        mounted = mounted_at(MOUNT_POINT);
        let _ = tx.send(ScanResult {
            root,
            mounted,
            root_readable,
            tracks,
            epoch,
        });
    });
}

fn mounted_at(mp: &str) -> bool {
    let want = std::fs::canonicalize(mp).unwrap_or_else(|_| PathBuf::from(mp));
    std::fs::read_to_string("/proc/mounts")
        .map(|s| {
            s.lines().any(|l| {
                l.split_whitespace()
                    .nth(1)
                    .map(|m| Path::new(m) == want.as_path())
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn block_present(name: &str) -> bool {
    Path::new(&format!("/sys/class/block/{}", name)).exists()
}

fn card_present() -> bool {
    CARD_BLOCKS.iter().any(|n| block_present(n))
}

fn try_mount_card() -> bool {
    if std::env::var_os("R3_NO_MOUNT").is_some() {
        return mounted_at(MOUNT_POINT);
    }
    if mounted_at(MOUNT_POINT) {
        return true;
    }
    let _ = std::fs::create_dir_all(MOUNT_POINT);
    for name in CARD_BLOCKS {
        if !block_present(name) {
            continue;
        }
        let dev = format!("/dev/{}", name);
        if !Path::new(&dev).exists() {
            continue;
        }
        for fstype in ["vfat", "exfat"] {
            let ok = std::process::Command::new("/bin/mount")
                .args(["-t", fstype, &dev, MOUNT_POINT])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok && mounted_at(MOUNT_POINT) {
                eprintln!("mounted {} ({}) at {}", dev, fstype, MOUNT_POINT);
                return true;
            }
        }
    }
    false
}

fn unmount_card() {
    if !mounted_at(MOUNT_POINT) {
        return;
    }
    let ok = std::process::Command::new("/bin/umount")
        .args(["-l", MOUNT_POINT])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        let _ = std::process::Command::new("/bin/umount")
            .arg(MOUNT_POINT)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    eprintln!("unmounted {}", MOUNT_POINT);
}

// ---- device data ---------------------------------------------------------

fn read_trim(p: &str) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
}

fn read_i64(p: &str) -> Option<i64> {
    read_trim(p)?.parse().ok()
}

fn cmd_out(prog: &str, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new(prog).args(args).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn fs_usage(path: &str) -> Option<(u64, u64)> {
    let c = CString::new(path).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let fr = if st.f_frsize > 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    let total = st.f_blocks as u64 * fr;
    let free = st.f_bfree as u64 * fr;
    Some((total.saturating_sub(free), total))
}

fn wifi_ip() -> Option<String> {
    let out = cmd_out("/sbin/ifconfig", &["wlan0"])?;
    let mut toks = out.split_whitespace();
    while let Some(t) = toks.next() {
        if let Some(rest) = t.strip_prefix("addr:") {
            return Some(rest.trim_end_matches(',').to_string());
        }
        if t == "inet" {
            if let Some(ip) = toks.next() {
                let ip = ip.split('/').next().unwrap_or(ip);
                return Some(ip.to_string());
            }
        }
    }
    None
}

fn local_date() -> Option<(String, String)> {
    // 每 20 秒 fork 一次 /bin/date 曾在设备上造成数十毫秒 UI 停顿。
    // 直接走 libc，保持 localtime 的时区/TZ 语义。
    let t = unsafe { libc::time(ptr::null_mut()) };
    if t < 0 {
        return None;
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    let wd = if tm.tm_wday == 0 { 7 } else { tm.tm_wday as usize };
    let names = ["一", "二", "三", "四", "五", "六", "日"];
    let date_line = format!(
        "{}月{}日 星期{}",
        tm.tm_mon + 1,
        tm.tm_mday,
        names.get(wd.saturating_sub(1)).copied().unwrap_or("一")
    );
    Some((format!("{:02}:{:02}", tm.tm_hour, tm.tm_min), date_line))
}

fn fmt_uptime(sec: u64) -> String {
    let d = sec / 86400;
    let h = (sec % 86400) / 3600;
    let m = (sec % 3600) / 60;
    if d > 0 {
        format!("{} 天 {} 小时", d, h)
    } else if h > 0 {
        format!("{} 小时 {} 分钟", h, m)
    } else {
        format!("{} 分钟", m.max(1))
    }
}

#[derive(Clone, Copy, Default)]
struct BatterySample {
    capacity: i32,
    charging: bool,
    voltage_mv: i32,
    temp_c: i32,
}

struct Poller {
    t_fast: Instant,
    t_clock: Instant,
    t_slow: Instant,
    detailed: bool,
    net: Arc<Mutex<NetState>>,
    battery_rx: std::sync::mpsc::Receiver<BatterySample>,
    /// 连接/配对这类长操作的忙碌提示过期时间。
    busy_until: Option<Instant>,
}

impl Poller {
    fn new(sh: &mut Shell, net: Arc<Mutex<NetState>>) -> Poller {
        let serial = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("Serial"))
                    .and_then(|l| l.split(':').nth(1))
                    .map(|v| v.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into());
        sh.device.serial = serial;
        sh.device.build = BUILD.to_string();
        let now = Instant::now();
        let (battery_tx, battery_rx) = std::sync::mpsc::sync_channel(1);
        let mut p = Poller {
            t_fast: now - Duration::from_secs(10),
            t_clock: now - Duration::from_secs(100),
            t_slow: now - Duration::from_secs(100),
            detailed: true,
            net,
            battery_rx,
            busy_until: None,
        };
        std::thread::spawn(move || {
            background_priority();
            loop {
                let sample = BatterySample {
                    capacity: read_i64("/sys/class/power_supply/battery/capacity")
                        .map(|v| v.clamp(0, 100) as i32).unwrap_or(-1),
                    charging: read_trim("/sys/class/power_supply/battery/status")
                        .is_some_and(|s| s == "Charging" || s == "Full"),
                    voltage_mv: read_i64("/sys/class/power_supply/battery/voltage_now")
                        .map(|v| (v / 1000) as i32).unwrap_or(-1),
                    temp_c: read_i64("/sys/class/power_supply/axp_battery/temp")
                        .map(|v| v as i32).unwrap_or(i32::MIN),
                };
                // 通道满时跳过本次发布；下一轮 2 秒采样会覆盖。
                if battery_tx.try_send(sample).is_err() {
                    let _ = battery_tx.try_send(sample);
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        p.refresh(sh, true);
        p
    }

    /// Returns true when a displayed value changed.
    fn refresh(&mut self, sh: &mut Shell, force: bool) -> bool {
        let now = Instant::now();
        let detailed = matches!(
            sh.route,
            Route::Home | Route::Settings | Route::Connect | Route::Storage | Route::About
        );
        if detailed != self.detailed {
            self.t_fast = now - Duration::from_secs(10);
            self.t_slow = now - Duration::from_secs(10);
            self.detailed = detailed;
        }
        while let Ok(sample) = self.battery_rx.try_recv() {
            if sample.capacity >= 0 {
                sh.device.battery = sample.capacity;
            }
            if sample.voltage_mv >= 0 {
                sh.device.voltage_mv = sample.voltage_mv;
            }
            if sample.temp_c != i32::MIN {
                sh.device.temp_c = sample.temp_c;
            }
            sh.device.charging = sample.charging;
        }
        let busy_expired = self.busy_until.is_some_and(|t| now >= t);
        let fast_due = force || now >= self.t_fast;
        let slow_due = detailed && (force || now >= self.t_slow);
        let clock_due = force || now >= self.t_clock;
        if !busy_expired && !fast_due && !slow_due && !clock_due {
            return false;
        }
        let before = sh.device.clone();
        if let Some(t) = self.busy_until {
            if now >= t {
                sh.device.wifi_busy = false;
                sh.device.bt_busy = false;
                self.busy_until = None;
            }
        }
        if fast_due {
            self.t_fast = now + Duration::from_secs(2);
            // 挂载状态由独立低频卡片检测任务发布，不能在 UI 线程重读
            // /proc/mounts；此处只消费主循环维护的状态。
            if detailed {
                if let Some((u, t)) = fs_usage(MOUNT_POINT) {
                    if t > 0 {
                        sh.device.card_used = u;
                        sh.device.card_total = t;
                    }
                }
                if let Some((u, t)) = fs_usage("/usr/data") {
                    if t > 0 {
                        sh.device.data_used = u;
                        sh.device.data_total = t;
                    }
                }
                let op = read_trim("/sys/class/net/wlan0/operstate").unwrap_or_default();
                // 刚打开还没连上时 operstate 是 dormant，那也算「Wi-Fi 已打开」，
                // 否则开关会立刻弹回去、看着像打不开。
                sh.device.wifi_up = op == "up" || op == "unknown" || op == "dormant";
                if sh.device.wifi_up {
                    sh.device.wifi_ip = wifi_ip().unwrap_or_default();
                } else {
                    sh.device.wifi_ip.clear();
                    sh.device.wifi_ssid.clear();
                }
                // 后台采集的热点/蓝牙列表；已保存标记按当前 supplicant 配置合并。
                // 音乐库/播放页不展示这些列表，避免每 2 秒克隆和排序整份设备数据。
                if let Ok(n) = self.net.lock() {
                    let mut aps = n.wifi_aps.clone();
                    for ap in aps.iter_mut() {
                        if let Some((id, _)) = n.wifi_saved.iter().find(|(_, s)| *s == ap.ssid) {
                            ap.saved = true;
                            ap.saved_id = id.clone();
                        }
                    }
                    aps.sort_by(|a, b| b.signal.cmp(&a.signal));
                    sh.device.wifi_aps = aps;
                    sh.device.wifi_scanning = n.wifi_scanning;
                    if !n.wifi_ssid.is_empty() {
                        sh.device.wifi_ssid = n.wifi_ssid.clone();
                    }
                    sh.device.bt_devices = n.bt_devices.clone();
                    sh.device.bt_scanning = n.bt_scanning;
                }
            }
        }
        if slow_due {
            self.t_slow = now + Duration::from_secs(5);
            if let Some(out) = cmd_out("/usr/bin/hciconfig", &["hci0"]) {
                sh.device.bt_up = out.contains("UP RUNNING");
                if let Some(pos) = out.find("BD Address: ") {
                    let rest = &out[pos + 12..];
                    sh.device.bt_addr = rest.split_whitespace().next().unwrap_or("").to_string();
                }
            }
        }
        if clock_due {
            self.t_clock = now + Duration::from_secs(20);
            if let Some((hm, md)) = local_date() {
                sh.device.time = hm;
                sh.device.date_line = md;
            }
            if let Ok(s) = std::fs::read_to_string("/proc/uptime") {
                if let Some(secs) = s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()) {
                    sh.device.uptime = fmt_uptime(secs as u64);
                }
            }
        }
        sh.device != before
    }
}

// ---- system settings -----------------------------------------------------

fn amixer(args: &[&str]) {
    // 用绝对路径：设备上 setsid 启动的进程 PATH 不一定含 /usr/bin。
    match std::process::Command::new("/usr/bin/amixer")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    {
        Ok(s) if s.success() => {}
        Ok(s) => eprintln!("amixer {:?} exit {:?}", args, s.code()),
        Err(e) => eprintln!("amixer {:?} failed: {}", args, e),
    }
}

fn set_hw_volume(v: i32) {
    // 音量归音频层持有：打开 PCM 时驱动会重置控件，那边会自动重放。
    audio::set_volume(v);
}

fn init_mixer(volume: i32) {
    amixer(&["-c", "0", "cset", "numid=8", "3"]);
    amixer(&["-c", "0", "cset", "numid=9", "0"]);
    set_hw_volume(volume);
}

/// Slow system commands (amixer, ifconfig, hciconfig) run on a worker
/// thread so touch handling never waits on a process spawn. Bursts are
/// coalesced: only the newest queued job runs.
#[derive(Clone)]
enum SysJob {
    Volume(i32),
    Wifi(bool),
    Bt(bool),
    WifiScan,
    WifiSelect(String),
    WifiConnect { ssid: String, psk: String, open: bool },
    BtScan,
    BtPair(String),
    BtLink { mac: String, connect: bool },
}

/// 后台线程采集、Poller 每 2 秒取一次的网络状态。
#[derive(Default)]
struct NetState {
    wifi_aps: Vec<WifiAp>,
    wifi_saved: Vec<(String, String)>,
    wifi_ssid: String,
    wifi_scanning: bool,
    bt_devices: Vec<BtDevice>,
    bt_scanning: bool,
}

/// Background helpers must never outrank the UI on this single-core SoC.
fn background_priority() {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
    }
}

fn spawn_sys_worker(net: Arc<Mutex<NetState>>) -> std::sync::mpsc::Sender<SysJob> {
    let (tx, rx) = std::sync::mpsc::channel::<SysJob>();
    std::thread::spawn(move || {
        background_priority();
        while let Ok(mut job) = rx.recv() {
            loop {
                match rx.try_recv() {
                    Ok(j) => job = j,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            }
            let n = net.clone();
            match job {
                SysJob::Volume(v) => set_hw_volume(v),
                SysJob::Wifi(on) => spawn_net(move || set_wifi(on)),
                SysJob::Bt(on) => spawn_net(move || set_bt(on)),
                SysJob::WifiScan => spawn_net(move || wifi_scan(&n)),
                SysJob::WifiSelect(id) => spawn_net(move || {
                    wifi_apply(&id);
                    wifi_scan(&n);
                }),
                SysJob::WifiConnect { ssid, psk, open } => spawn_net(move || {
                    wifi_connect(&ssid, &psk, open);
                    wifi_scan(&n);
                }),
                SysJob::BtScan => spawn_net(move || bt_scan(&n)),
                SysJob::BtPair(mac) => spawn_net(move || {
                    bt_pair(&mac);
                    refresh_bt(&n);
                }),
                SysJob::BtLink { mac, connect } => spawn_net(move || {
                    bt_link(&mac, connect);
                    refresh_bt(&n);
                }),
            }
        }
    });
    tx
}

/// 网络与蓝牙命令可能耗时数秒，放到独立低优先级线程，避免堵住音量等快命令。
fn spawn_net(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        background_priority();
        f();
    });
}

fn bl_max() -> i32 {
    static MAX: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| read_i64(BL_MAX).unwrap_or(101).clamp(2, 255) as i32)
}

fn set_backlight_percent(v: i32) {
    let max = bl_max();
    // 这块屏在占空比写满（max_brightness=101）时背光会直接熄灭，所以
    // 永远留一级：100% 对应 raw 100，而不是 101。
    let raw = (v.clamp(5, 100) * (max - 1) / 100).clamp(1, max - 1);
    let _ = fs_write(BL_PATH, format!("{}\n", raw));
}

/// The UI mode lives in a tiny config file so it survives reboots.
fn load_dark() -> bool {
    match std::fs::read_to_string("/usr/data/r3dev/ui.conf") {
        Ok(s) => !s.contains("dark=0"),
        Err(_) => true,
    }
}

fn save_dark(dark: bool) {
    let _ = fs_write(
        "/usr/data/r3dev/ui.conf",
        if dark { "dark=1\n" } else { "dark=0\n" },
    );
}

const EQ_PATH: &str = "/usr/data/r3dev/eq.conf";

fn load_eq() -> (bool, [i8; eq::BANDS], usize) {
    let mut on = false;
    let mut gains = [0i8; eq::BANDS];
    let mut preamp = 0usize;
    if let Ok(s) = std::fs::read_to_string(EQ_PATH) {
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("on=") {
                on = v.trim() == "1";
            } else if let Some(v) = line.strip_prefix("pre=") {
                preamp = v.trim().parse().unwrap_or(0);
                if preamp >= eq::PREAMP_MODES.len() {
                    preamp = 0;
                }
            } else if let Some(v) = line.strip_prefix("g=") {
                for (i, tok) in v.trim().split(',').enumerate() {
                    if i < eq::BANDS {
                        gains[i] = eq::clamp_db(tok.trim().parse().unwrap_or(0));
                    }
                }
            }
        }
    }
    (on, gains, preamp)
}

fn save_eq(on: bool, gains: &[i8; eq::BANDS], preamp: usize) {
    let mut s = if on { "on=1\n".to_string() } else { "on=0\n".to_string() };
    s.push_str(&format!("pre={}\n", preamp));
    s.push_str("g=");
    for (i, v) in gains.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&v.to_string());
    }
    s.push('\n');
    let _ = fs_write(EQ_PATH, s);
}

/// 桌面布局（小组件在上/在下、四个格子的顺序）也放在小配置里，重启后保留。
const HOME_CONF: &str = "/usr/data/r3dev/home.conf";

fn load_home_layout() -> Option<(bool, [usize; 4])> {
    let s = std::fs::read_to_string(HOME_CONF).ok()?;
    let mut bottom = false;
    let mut order: Option<[usize; 4]> = None;
    for line in s.lines() {
        if let Some(v) = line.strip_prefix("widget=") {
            bottom = v.trim() == "bottom";
        } else if let Some(v) = line.strip_prefix("order=") {
            let mut o = [0usize; 4];
            let mut seen = [false; 4];
            let mut ok = true;
            for (i, p) in v.split(',').take(4).enumerate() {
                match p.trim().parse::<usize>() {
                    Ok(n) if n < 4 && !seen[n] => {
                        o[i] = n;
                        seen[n] = true;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            // 必须是 0..4 的一个排列，否则整份配置当没写过。
            if ok && seen.iter().all(|v| *v) {
                order = Some(o);
            }
        }
    }
    order.map(|o| (bottom, o))
}

fn save_home_layout(bottom: bool, order: [usize; 4]) {
    let _ = fs_write(
        HOME_CONF,
        format!(
            "#r3home v1\nwidget={}\norder={},{},{},{}\n",
            if bottom { "bottom" } else { "top" },
            order[0],
            order[1],
            order[2],
            order[3]
        ),
    );
}

fn backlight_off() {
    let _ = fs_write(BL_PATH, "0\n");
}

fn run_cmd(prog: &str, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new(prog).args(args).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn quiet_cmd(prog: &str, args: &[&str]) {
    let _ = std::process::Command::new(prog)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn wpa(args: &[&str]) -> Option<String> {
    let mut v = vec!["-i", "wlan0"];
    v.extend_from_slice(args);
    run_cmd("/usr/sbin/wpa_cli", &v)
}

fn supplicant_alive() -> bool {
    wpa(&["ping"]).map(|s| s.contains("PONG")).unwrap_or(false)
}

fn set_wifi(on: bool) {
    if on {
        quiet_cmd("/usr/sbin/rfkill", &["unblock", "wifi"]);
        if !supplicant_alive() {
            // 原厂脚本会选对驱动路径（bcm / 组合芯片），并拉起 supplicant 与 udhcpc。
            quiet_cmd("/usr/bin/wifi_on.sh", &[]);
            for _ in 0..40 {
                if supplicant_alive() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        quiet_cmd("/sbin/ifconfig", &["wlan0", "up"]);
        // 配置里可能有被 select_network 连带禁用的旧网络，先全部放开再重连。
        let _ = wpa(&["enable_network", "all"]);
        let _ = wpa(&["reconnect"]);
    } else {
        quiet_cmd("/usr/bin/wifi_off.sh", &[]);
        quiet_cmd("/sbin/ifconfig", &["wlan0", "down"]);
    }
    eprintln!("wifi {}", if on { "up" } else { "down" });
}

fn set_bt(on: bool) {
    // BlueZ 在跑时用 bluetoothctl 管适配器电源；没有 dbus 时退回 hciconfig。
    let ok = std::process::Command::new("/usr/bin/bluetoothctl")
        .args(["power", if on { "on" } else { "off" }])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        quiet_cmd("/usr/bin/hciconfig", &["hci0", if on { "up" } else { "down" }]);
    }
    eprintln!("bt {}", if on { "on" } else { "off" });
}

fn parse_scan_results(s: &str) -> Vec<WifiAp> {
    let mut out: Vec<WifiAp> = Vec::new();
    for line in s.lines().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 5 {
            continue;
        }
        let ssid = f[4].trim();
        if ssid.is_empty() {
            continue;
        }
        let signal = f[2].trim().parse::<i32>().unwrap_or(-99);
        let flags = f[3];
        let secure = flags.contains("WPA")
            || flags.contains("WEP")
            || flags.contains("EAP")
            || flags.contains("IEEE8021X");
        if let Some(ap) = out.iter_mut().find(|a| a.ssid == ssid) {
            if signal > ap.signal {
                ap.signal = signal;
            }
        } else {
            out.push(WifiAp {
                ssid: ssid.to_string(),
                signal,
                secure,
                saved: false,
                saved_id: String::new(),
            });
        }
    }
    out.sort_by(|a, b| b.signal.cmp(&a.signal));
    out
}

fn parse_networks(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in s.lines().skip(1) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 2 && !f[1].trim().is_empty() {
            out.push((f[0].trim().to_string(), f[1].trim().to_string()));
        }
    }
    out
}

fn connected_ssid(status: &str) -> String {
    let done = status.lines().any(|l| l.trim() == "wpa_state=COMPLETED");
    if !done {
        return String::new();
    }
    status
        .lines()
        .find_map(|l| l.trim().strip_prefix("ssid="))
        .unwrap_or("")
        .to_string()
}

fn wifi_scan(net: &Mutex<NetState>) {
    if let Ok(mut n) = net.lock() {
        if n.wifi_scanning {
            return;
        }
        n.wifi_scanning = true;
    }
    let _ = wpa(&["scan"]);
    std::thread::sleep(Duration::from_millis(1800));
    let res = wpa(&["scan_results"]).unwrap_or_default();
    let saved = wpa(&["list_network"])
        .map(|s| parse_networks(&s))
        .unwrap_or_default();
    let status = wpa(&["status"]).unwrap_or_default();
    let aps = parse_scan_results(&res);
    let ssid = connected_ssid(&status);
    if let Ok(mut n) = net.lock() {
        n.wifi_aps = aps;
        n.wifi_saved = saved;
        n.wifi_ssid = ssid;
        n.wifi_scanning = false;
    }
}

/// 选中一条网络并重新要地址（udhcpc 常驻，-b 会在后台等租约）。
fn wifi_apply(id: &str) {
    let _ = wpa(&["enable_network", id]);
    let _ = wpa(&["select_network", id]);
    // select_network 会把其它网络一并禁用，而 save_config 会把这个状态写进配置；
    // 再放开一次，避免换过一次网之后旧网络永久变成 DISABLED。
    let _ = wpa(&["enable_network", "all"]);
    let _ = wpa(&["save_config"]);
    quiet_cmd("/usr/bin/killall", &["udhcpc"]);
    let _ = std::process::Command::new("/sbin/udhcpc")
        .args(["-b", "-i", "wlan0"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn wifi_connect(ssid: &str, psk: &str, open: bool) {
    if !supplicant_alive() {
        set_wifi(true);
        for _ in 0..40 {
            if supplicant_alive() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    // 已保存的同名网络直接选中，避免重复建条目。
    let list = wpa(&["list_network"]).unwrap_or_default();
    if let Some((id, _)) = parse_networks(&list).into_iter().find(|(_, s)| s == ssid) {
        wifi_apply(&id);
        return;
    }
    let id = match wpa(&["add_network"]).map(|s| s.trim().to_string()) {
        Some(v) if !v.is_empty() => v,
        _ => return,
    };
    let quoted = format!("\"{}\"", ssid);
    let _ = wpa(&["set_network", &id, "ssid", &quoted]);
    if open {
        let _ = wpa(&["set_network", &id, "key_mgmt", "NONE"]);
    } else {
        let quoted = format!("\"{}\"", psk);
        let _ = wpa(&["set_network", &id, "psk", &quoted]);
    }
    wifi_apply(&id);
}

fn parse_bt(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in s.lines() {
        if let Some(rest) = line.trim().strip_prefix("Device ") {
            let mut it = rest.splitn(2, ' ');
            if let (Some(mac), Some(name)) = (it.next(), it.next()) {
                out.push((mac.to_string(), name.trim().to_string()));
            }
        }
    }
    out
}

fn refresh_bt(net: &Mutex<NetState>) {
    let all = parse_bt(&run_cmd("/usr/bin/bluetoothctl", &["devices"]).unwrap_or_default());
    let paired: Vec<(String, String)> = run_cmd("/usr/bin/bluetoothctl", &["devices", "Paired"])
        .map(|s| parse_bt(&s))
        .unwrap_or_default();
    let conn: Vec<(String, String)> = run_cmd("/usr/bin/bluetoothctl", &["devices", "Connected"])
        .map(|s| parse_bt(&s))
        .unwrap_or_default();
    let mut list: Vec<BtDevice> = all
        .into_iter()
        .map(|(mac, name)| BtDevice {
            paired: paired.iter().any(|(m, _)| *m == mac),
            connected: conn.iter().any(|(m, _)| *m == mac),
            mac,
            name,
        })
        .collect();
    list.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(b.paired.cmp(&a.paired))
            .then(a.name.cmp(&b.name))
    });
    if let Ok(mut n) = net.lock() {
        n.bt_devices = list;
        n.bt_scanning = false;
    }
}

fn bt_scan(net: &Mutex<NetState>) {
    if let Ok(mut n) = net.lock() {
        if n.bt_scanning {
            return;
        }
        n.bt_scanning = true;
    }
    quiet_cmd(
        "/usr/bin/bluetoothctl",
        &["--timeout", "8", "scan", "on"],
    );
    refresh_bt(net);
}

fn bt_pair(mac: &str) {
    quiet_cmd("/usr/bin/bluetoothctl", &["pair", mac]);
    quiet_cmd("/usr/bin/bluetoothctl", &["trust", mac]);
    quiet_cmd("/usr/bin/bluetoothctl", &["connect", mac]);
}

fn bt_link(mac: &str, connect: bool) {
    quiet_cmd(
        "/usr/bin/bluetoothctl",
        &[if connect { "connect" } else { "disconnect" }, mac],
    );
}

// ---- scripted input (debug aid) ------------------------------------------

#[derive(Clone, Copy)]
enum ScriptAct {
    Tap(i32, i32),
    Drag(i32, i32, i32, i32),
}

/// Drives synthetic touches so transitions can be measured without hands.
/// Format: `tap:x,y@ms;drag:x0,y0,x1,y1@ms`.
struct Script {
    steps: Vec<(u64, ScriptAct)>,
    next: usize,
    drag: Option<(i32, i32, i32, i32, u64)>,
}

impl Script {
    fn parse(spec: &str) -> Script {
        let mut steps = Vec::new();
        for part in spec.split(';') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (body, at) = match part.rsplit_once('@') {
                Some((b, a)) => (
                    b,
                    a.parse::<u64>().unwrap_or(0),
                ),
                None => (part, 0),
            };
            let (kind, args) = match body.split_once(':') {
                Some(v) => v,
                None => continue,
            };
            let nums: Vec<i32> = args
                .split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            match kind {
                "tap" if nums.len() == 2 => steps.push((at, ScriptAct::Tap(nums[0], nums[1]))),
                "drag" if nums.len() == 4 => {
                    steps.push((at, ScriptAct::Drag(nums[0], nums[1], nums[2], nums[3])))
                }
                _ => {}
            }
        }
        steps.sort_by_key(|s| s.0);
        Script {
            steps,
            next: 0,
            drag: None,
        }
    }

    fn active(&self) -> bool {
        self.next < self.steps.len() || self.drag.is_some()
    }

    fn tick(&mut self, now: u64, sh: &mut Shell, dirty: &mut bool) {
        if let Some((x0, y0, x1, y1, t0)) = self.drag {
            let el = now.saturating_sub(t0);
            if el >= 280 {
                sh.up(x1, y1, now);
                self.drag = None;
            } else {
                let t = (el as i32 * 1024 / 280).min(1024);
                sh.mv(x0 + (x1 - x0) * t / 1024, y0 + (y1 - y0) * t / 1024, now);
            }
            *dirty = true;
            return;
        }
        while self.next < self.steps.len() && now >= self.steps[self.next].0 {
            let act = self.steps[self.next].1;
            self.next += 1;
            match act {
                ScriptAct::Tap(x, y) => {
                    eprintln!("script: tap {},{} at {}ms", x, y, now);
                    sh.down(x, y, now);
                    sh.up(x, y, now + 60);
                }
                ScriptAct::Drag(x0, y0, x1, y1) => {
                    eprintln!("script: drag {},{} -> {},{} at {}ms", x0, y0, x1, y1, now);
                    sh.down(x0, y0, now);
                    self.drag = Some((x0, y0, x1, y1, now));
                }
            }
            *dirty = true;
        }
    }
}

// ---- main ----------------------------------------------------------------

fn main() {
    memlog::init();
    let t_app = Instant::now();
    // 拼音简拼索引在后台建好，避免第一次打开输入法时卡一下。
    std::thread::spawn(crate::shell::input::warm_up);
    if std::env::var_os("R3_AUDIO_PROBE").is_some() {
        match std::env::var("R3_AUDIO_PROBE").as_deref() {
            Ok("params") => audio::probe_params(),
            _ => audio::probe(),
        }
        return;
    }

    if let Ok(p) = std::env::var("R3_COVER_TEST") {
        let t = Instant::now();
        match cover::load(&p, 336) {
            Some(c) => eprintln!(
                "cover ok: pal {:04x}/{:04x} in {}ms",
                c.pal.0,
                c.pal.1,
                t.elapsed().as_millis()
            ),
            None => eprintln!("cover: none ({}ms)", t.elapsed().as_millis()),
        }
        return;
    }

    if std::env::var_os("R3_AUDIO_ONLY").is_some() {
        let path = std::env::args().nth(1).unwrap_or_default();
        let seek_test: Option<u32> = std::env::var("R3_SEEK_TEST")
            .ok()
            .and_then(|v| v.parse().ok());
        match audio::start_playback(&path) {
            Some(st) => {
                let mut ticks = 0;
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    ticks += 1;
                    if ticks % 2 == 0 {
                        eprintln!(
                            "pos={}/{} ({}s)",
                            st.pos_frames.load(Ordering::Relaxed),
                            st.total_frames.load(Ordering::Relaxed),
                            st.pos_frames.load(Ordering::Relaxed)
                                / st.rate.load(Ordering::Relaxed).max(1)
                        );
                    }
                    if ticks == 4 {
                        if let Some(s) = seek_test {
                            eprintln!("seek test -> {}s", s);
                            st.seek_sec(s);
                        }
                    }
                    if st.finished.load(Ordering::Relaxed) != 0 {
                        break;
                    }
                }
            }
            None => eprintln!("audio-only: playback did not start"),
        }
        return;
    }

    let mut fb = match Fb::open() {
        Some(fb) => fb,
        None => {
            eprintln!("cannot open framebuffer");
            std::process::exit(1);
        }
    };
    eprintln!(
        "fb {}x{} virtual {}x{} bpp {} stride {} pixclock {} margins {}/{}/{}/{} sync {} vmode {}",
        fb.var.xres,
        fb.var.yres,
        fb.var.xres_virtual,
        fb.var.yres_virtual,
        fb.var.bits_per_pixel,
        fb.fix.line_length,
        fb.var.pixclock,
        fb.var.left_margin,
        fb.var.right_margin,
        fb.var.upper_margin,
        fb.var.lower_margin,
        fb.var.sync,
        fb.var.vmode
    );
    let htotal = fb.var.xres
        + fb.var.left_margin
        + fb.var.right_margin
        + fb.var.hsync_len;
    let vtotal = fb.var.yres
        + fb.var.upper_margin
        + fb.var.lower_margin
        + fb.var.vsync_len;
    if fb.var.pixclock > 0 && htotal > 0 && vtotal > 0 {
        // 标准 fbdev 的 pixclock 是皮秒周期；JZFB 在本机直接填像素频率
        // 30,634,200（恰好 62*610*810）。按数量级兼容，避免把同一数值
        // 误当成皮秒后得到 0.066Hz。这里只推导控制器时序，不测量光子扫描。
        let denom = htotal as f64 * vtotal as f64;
        let (hz, source) = if fb.var.pixclock >= 1_000_000 {
            (fb.var.pixclock as f64 / denom, "pixel_clock_hz")
        } else {
            (1_000_000_000_000.0 / (fb.var.pixclock as f64 * denom), "pixclock_ps")
        };
        eprintln!(
            "fb timing htotal={htotal} vtotal={vtotal} refresh_hz={hz:.6} frame_period_us={:.1} source={source}",
            1_000_000.0 / hz.max(f64::EPSILON)
        );
    } else {
        eprintln!("fb timing refresh_hz=unknown source=pixclock_unavailable");
    }

    eprintln!("fb open at {}ms", t_app.elapsed().as_millis());

    // First light as soon as the framebuffer exists: no font needed yet.
    {
        let back = 1 - fb.front;
        let th = theme::Theme::dark();
        let mut cv = Canvas::new(fb.buf_mut(back), fb.stride(), W, H);
        cv.fill(th.bg);
        cv.circle_aa(W / 2, H / 2, 26, th.accent);
        fb.flip(back);
        eprintln!("first frame at {}ms", t_app.elapsed().as_millis());
    }

    let mut text = Text::load();
    eprintln!("font at {}ms", t_app.elapsed().as_millis());
    let mut shell = Shell::new();
    // 播放状态持久化：队列、当前曲目、断点、模式与音量（Sprint 1 FR-1.1）。
    const STATE_PATH: &str = "/usr/data/r3dev/state.txt";
    shell.set_persist_path(STATE_PATH);
    let mut saved_state = std::fs::read_to_string(STATE_PATH).ok();
    if let Some(txt) = saved_state.as_deref() {
        shell.apply_saved_prefs(txt);
    }
    if std::env::var_os("R3_NOLOCK").is_some() {
        shell.lock = 0;
    }
    if let Some((widget_bottom, order)) = load_home_layout() {
        shell.set_home_layout(widget_bottom, order);
    }
    if !load_dark() {
        shell.set_dark(false);
    }
    if let Some(v) = read_i64(BL_PATH) {
        let max = bl_max() as i64;
        shell.brightness = (((v + 1) * 100 / max) as i32).clamp(0, 100);
    }
    set_backlight_percent(shell.brightness.max(30));

    // 系统播放服务：独立线程持有解码与输出，UI 只发指令、只读快照。
    let service = playback::PlaybackService::new();
    let pb_state = service.state();
    let pb_api: Arc<dyn PlaybackApi> = Arc::new(service);
    shell.attach_playback(pb_api, pb_state);

    // Start from last scan's list so the UI comes up immediately; the card is
    // mounted and rescanned on a worker thread.
    let root = std::env::var("R3_MUSIC_DIR").unwrap_or_else(|_| MUSIC_ROOT.to_string());
    let cached = load_cached(&root);
    let cached_n = cached.len();
    shell.set_tracks(cached);
    shell.device.card_ok = mounted_at(MOUNT_POINT);
    shell.scanning = true;
    let (scan_tx, scan_rx) = std::sync::mpsc::channel();
    let cache_writer = CacheWriter::new();
    let (card_tx, card_rx) = std::sync::mpsc::channel::<CardState>();
    let mut card_check_inflight = false;
    let mut card_unmount_inflight = false;
    let mut scan_epoch = 1u64;
    let mut scan_inflight = true;
    let mut scan_pending = false;
    let mut card_removal_observed = false;
    spawn_scan(root.clone(), scan_tx.clone(), scan_epoch);
    eprintln!(
        "library: {} cached tracks under {} (card mounted: {}), scanning",
        cached_n, root, shell.device.card_ok
    );

    if cached_n == 0 {
        if let Some(t) = text.as_mut() {
            splash(&mut fb, t, "正在启动…");
        }
    }

    let card_mounted = shell.device.card_ok;
    // 长稳定性脚本走设备文件，避免 adb shell 单命令长度限制；默认仍只读
    // R3_SCRIPT，未设置这些环境变量时不存在额外行为。
    let script_text = std::env::var("R3_SCRIPT_FILE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .or_else(|| std::env::var("R3_SCRIPT").ok());
    let mut script = script_text.map(|v| Script::parse(&v));
    let prof = std::env::var_os("R3_PROF").is_some();
    // 旧 R3_PROF 每帧向 stderr/串口写一行，在本机实测足以把连续交互从
    // ~60fps 打到 ~30fps。计数仍归 prof，但逐帧文本必须显式打开；CSV 探针
    // 也只在内存环形缓冲记录，导出时才写文件。
    let prof_verbose = std::env::var_os("R3_PROF_VERBOSE").is_some();
    // uxprobe 输出逐帧 CSV；它比旧 phase 行更高频，单独开关以免改变
    // 正式轻量性能轮的 I/O 时序。
    let uxprobe = std::env::var_os("R3_UXPROBE").is_some();
    let ux_stall = std::env::var_os("R3_UX_STALL").is_some();
    let ux_heap_back = std::env::var_os("R3_UX_HEAPBACK").is_some();
    let mut heap_back = if ux_heap_back {
        vec![0u16; W as usize * H as usize]
    } else {
        Vec::new()
    };
    let uxinput = std::env::var_os("R3_UXINPUT").is_some();
    let ux_dump_path = std::env::var("R3_UX_DUMP")
        .unwrap_or_else(|_| "/usr/data/r3dev/uxframes.csv".to_string());
    let ux_dump_at_ms: u64 = std::env::var("R3_UX_DUMP_AT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(35_000);
    let mut ux_frames: std::collections::VecDeque<UxFrame> =
        std::collections::VecDeque::with_capacity(UX_FRAME_CAP);
    let mut ux_dropped: u64 = 0;
    let mut ux_exported = false;
    if uxprobe {
        eprintln!(
            "uxprobe memory_cap={UX_FRAME_CAP} dump_at_ms={ux_dump_at_ms} path={ux_dump_path}"
        );
        unsafe {
            libc::signal(libc::SIGUSR1, request_ux_export as usize);
        }
    }

    // Rasterize the CJK glyphs the app pages need before anyone opens them:
    // on this CPU a cold glyph is what makes the first launch animation stutter.
    if let Some(t) = text.as_mut() {
        for (s, px) in [
            ("设置连接电池时钟存储关于音乐库设备", 52.0f32),
            ("外观显示声音深色模式亮度音量", 24.0),
            ("Wi-Fi蓝牙已连接未连接关闭开启", 24.0),
            ("电量网络运行电压温度健康", 24.0),
            ("固件版本系统序列号容量已用剩余格式", 24.0),
            ("0123456789:%.·- ", 22.0),
        ] {
            let _ = t.width(s, px);
        }
    }

    init_mixer(shell.vol);
    let (eq_on, eq_gains, eq_pre) = load_eq();
    shell.eq_on = eq_on;
    shell.eq_gains = eq_gains;
    shell.eq_preamp = eq_pre;
    eq::set_enabled(eq_on);
    eq::set_gains(eq_gains);
    eq::set_preamp(eq::preamp_db(eq_pre, eq_gains));
    let net = Arc::new(Mutex::new(NetState::default()));
    let sys_tx = spawn_sys_worker(net.clone());

    // Artwork worker: decoding a cover takes a while on the X1600, so it never
    // runs on the UI thread. Only the newest request is kept.
    let (cover_req_tx, cover_req_rx) = std::sync::mpsc::channel::<String>();
    let (cover_tx, cover_rx) = std::sync::mpsc::channel::<(String, Option<cover::Cover>)>();
    std::thread::spawn(move || {
        background_priority();
        while let Ok(mut path) = cover_req_rx.recv() {
            loop {
                match cover_req_rx.try_recv() {
                    Ok(p) => path = p,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            }
            let cov = cover::load(&path, 336);
            let _ = cover_tx.send((path, cov));
        }
    });
    let mut cover_key = String::new();
    let mut warm_pending = true;
    let mut poller = Poller::new(&mut shell, net.clone());
    shell.device.card_ok = card_mounted;

    // Optional: start a track from argv[1].
    if let Some(p) = std::env::args().nth(1) {
        if let Some(i) = shell.tracks.iter().position(|t| t.path == p) {
            shell.play_track(i);
        }
    }

    let ev_names = ["/dev/input/event1", "/dev/input/event0", "/dev/input/event2"];
    let mut fds: Vec<c_int> = Vec::new();
    for name in ev_names {
        if let Ok(c) = CString::new(name) {
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
            if fd >= 0 {
                fds.push(fd);
            }
        }
    }
    eprintln!("input fds: {:?}", fds);

    let t0 = Instant::now();
    let t0_mono_us = monotonic_us();
    // 默认启用生产输入路径；R3_UX_INPUT=0 仅用于 A/B 回退到旧的
    // 截断累加坐标与读取时刻。
    let ux_input = std::env::var_os("R3_UX_INPUT")
        .map(|v| v != "0")
        .unwrap_or(true);
    eprintln!("ux input absolute+event_time={ux_input}");
    let mut pending_down = false;
    let mut pending_up = false;
    let mut touch_down = false;
    // 息屏后的第一整个触摸序列只负责点亮屏幕；若把 up 继续交给 Shell，
    // 会在没有对应 down 的情况下误触发图标或按钮。
    let mut wake_only = false;
    let mut cx = 0i32;
    let mut cy = 0i32;
    let mut have_x = false;
    let mut have_y = false;
    let mut last_x = 0i32;
    let mut last_y = 0i32;
    let mut backlight_on = true;
    // 电源键长按：按住超过 800ms 弹滑动关机页，短按仍然是息屏/亮屏。
    let mut power_down: Option<u64> = None;
    let mut power_fired = false;
    let mut next_card_check = Instant::now() + CARD_CHECK;
    let mut dirty = true;
    let mut assets_dirty = false;
    let mut auto_ended = false;
    let mut first_flip = true;
    let mut dump_ticks = 0u32;
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    // 实验开关：默认保留旧 12ms 门槛；R3_UX_FRAME=1 时不在 select 之后
    // 额外等待，仅由 dirty/动画与显示驱动的实际节拍决定提交频率。
    let ux_frame = std::env::var_os("R3_UX_FRAME")
        .map(|v| v != "0")
        .unwrap_or(false);
    let frame_gate_ms = if ux_frame { 0 } else { 12 };
    eprintln!("ux frame gate={frame_gate_ms}ms experimental={ux_frame}");
    let mut last_progress = Instant::now() - Duration::from_secs(1);
    let mut pending_vol: Option<i32> = None;
    let mut last_vol_apply = Instant::now() - Duration::from_secs(1);
    let mut hw_vol = shell.vol;
    let mut hw_bright = shell.brightness;
    let touch_log = std::env::var_os("R3_TOUCH_LOG").is_some();
    let memprof = std::env::var_os("R3_MEMPROF").is_some();
    let mut next_memprof = Instant::now();
    let trace = std::env::var_os("R3_TRACE").is_some() || Path::new("/usr/data/r3dev/trace").exists();
    let mut frames_drawn: u64 = 0;
    let mut last_fps = Instant::now();
    let mut fps_frames: u64 = 0;
    let mut draw_us_sum: u64 = 0;
    let mut draw_us_max: u64 = 0;
    let mut draw_us_n: u64 = 0;
    // 上一轮 select 的等待时长：配合 draw/flip 一起看，才知道帧率是被
    // 画得慢、翻页慢还是等事件拖住的。
    let mut sel_us: u64 = 0;
    // UX 诊断计数：只在 R3_UXPROBE 下输出，不参与交互状态机。
    let mut input_batch_events: u64 = 0;
    let mut input_backlog_events: u64 = 0;
    let mut input_last_age_us: Option<u64> = None;
    let mut input_first_event_us: Option<u64> = None;
    let mut gesture_id: u64 = 0;
    let mut gesture_phase: i64 = 0; // 0=idle,1=down,2=move,3=up,4=fling
    let mut last_touch_up_mono_us: Option<u64> = None;
    let mut input_stage_us: u64 = 0;
    let mut input_read_stage_us: u64 = 0;
    let mut input_dispatch_stage_us: u64 = 0;
    let mut actions_stage_us: u64 = 0;
    let mut poller_stage_us: u64 = 0;
    let mut script_stage_us: u64 = 0;
    let mut persist_stage_us: u64 = 0;
    let mut trim_stage_us: u64 = 0;
    let mut scan_stage_us: u64 = 0;
    let mut prev_prefetch_us: u64 = 0;
    let mut last_present = Instant::now();
    let mut loops_since_present: u64 = 0;
    let mut ux_rc_errors: u64 = 0;
    let mut ux_idle_loops: u64 = 0;
    let mut ux_gate_waits: u64 = 0;

    let mut tp = Instant::now();
    loop {
        let t_loop = Instant::now();
        let loop_now_ms = t0.elapsed().as_millis() as u64;
        if uxprobe
            && (!ux_exported && loop_now_ms >= ux_dump_at_ms
                || UX_EXPORT_REQUESTED.swap(false, Ordering::Relaxed))
        {
            export_ux_frames(Path::new(&ux_dump_path), &ux_frames, ux_dropped);
            ux_exported = true;
        }
        let prior_to_loop_us = last_present.elapsed().as_micros() as u64;
        loops_since_present = loops_since_present.saturating_add(1);
        let now = t0.elapsed().as_millis() as u64;
        let t_script_stage = Instant::now();
        if let Some(sc) = script.as_mut() {
            if sc.active() {
                sc.tick(now, &mut shell, &mut dirty);
            }
        }
        script_stage_us = t_script_stage.elapsed().as_micros() as u64;
        let mut set: libc::fd_set = unsafe { std::mem::zeroed() };
        unsafe { libc::FD_ZERO(&mut set) };
        let mut maxfd = -1;
        for &fd in &fds {
            unsafe { libc::FD_SET(fd, &mut set) };
            if fd > maxfd {
                maxfd = fd;
            }
        }
        // 播放状态落盘：关键状态变化立刻写，其余最多 5 秒一次。
        let t_persist = Instant::now();
        shell.persist_tick();
        persist_stage_us = t_persist.elapsed().as_micros() as u64;
        let t_trim = Instant::now();
        shell.maybe_trim_memory(now);
        trim_stage_us = t_trim.elapsed().as_micros() as u64;
        if memprof && Instant::now() >= next_memprof {
            eprintln!("{}", shell.debug_mem_line(now));
            next_memprof = Instant::now() + Duration::from_millis(1000);
        }
        let animating = shell.needs_frame(now) || pending_vol.is_some();
        let assets_pending = shell.assets_pending();
        // 电源键按住到 800ms 就立刻弹关机页，不等松手。
        if let Some(t) = power_down {
            if !power_fired && (t0.elapsed().as_millis() as u64).saturating_sub(t) >= 800 {
                power_fired = true;
                shell.open_power();
                dirty = true;
            }
        }
        // The scripted-input harness has no fds to wake select, so keep the
        // loop ticking while it is replaying a gesture.
        let script_live = script.as_ref().map(|s| s.active()).unwrap_or(false);
        let glyph_waiting = text.as_ref().is_some_and(|t| t.async_waiting());
        let refresh_pending = dirty || animating || script_live || power_down.is_some();
        // 上一轮 poll_assets 已收到封面/字形并置 dirty；不能在绘制前再
        // 按 assets_pending 睡 8ms。该标志只跳过一次等待。
        let immediate_assets = assets_dirty;
        assets_dirty = false;
        // 旧路径在动画期固定 select(2ms)，即使 12ms 绘制门槛早已过去，也会
        // 白丢 2ms，把 14ms 的一帧推过 16.1ms 周期。无输入时直接睡到门槛
        // 到期；门槛已过则立即返回。脚本仍保持 2ms 粒度以准确执行时间点。
        let gate_elapsed = last_draw.elapsed();
        let gate_remaining =
            Duration::from_millis(frame_gate_ms).saturating_sub(gate_elapsed);
        let refresh_timeout_us = if immediate_assets {
            0
        } else if refresh_pending {
            if script_live || power_down.is_some() {
                2_000
            } else {
                gate_remaining.as_micros().min(16_000) as i64
            }
        } else if assets_pending || glyph_waiting {
            8_000
        } else {
            200_000
        };
        let mut tv = libc::timeval {
            tv_sec: 0,
            tv_usec: refresh_timeout_us as _,
        };
        let t_sel = Instant::now();
        let rc = unsafe {
            libc::select(
                maxfd + 1,
                &mut set,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut tv,
            )
        };
        sel_us = t_sel.elapsed().as_micros() as u64;
        if rc < 0 {
            ux_rc_errors = ux_rc_errors.saturating_add(1);
            continue;
        }
        if shell.poll_assets() {
            dirty = true;
            assets_dirty = true;
        }
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase select+script {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();

        let t_input_stage = Instant::now();
        let mut input_read_us = 0u64;
        let mut input_dispatch_us = 0u64;
        let mut input_dispatch_cpu_us = 0u64;
        input_batch_events = 0;
        input_backlog_events = 0;
        input_last_age_us = None;
        input_first_event_us = None;
        for &fd in &fds {
            if uxprobe {
                let mut readable: libc::c_int = 0;
                if unsafe { libc::ioctl(fd, libc::FIONREAD, &mut readable) } == 0 && readable > 0 {
                    input_backlog_events = input_backlog_events.saturating_add(
                        (readable as u64).div_ceil(size_of::<InputEvent>() as u64),
                    );
                }
            }
            if unsafe { libc::FD_ISSET(fd, &set) } == false {
                continue;
            }
            let mut reads = 0u32;
            loop {
                reads += 1;
                if ux_input && reads > 256 {
                    // 本轮已处理足够多输入，让绘制和后台动作有机会运行；
                    // fd 保持可读，下一轮 select 会立即继续读取。
                    break;
                }
                let mut ev: InputEvent = unsafe { std::mem::zeroed() };
                let t_read = ux_stall.then(Instant::now);
                let n = unsafe {
                    libc::read(
                        fd,
                        &mut ev as *mut InputEvent as *mut c_void,
                        size_of::<InputEvent>(),
                    )
                };
                if let Some(t_read) = t_read {
                    input_read_us = input_read_us.saturating_add(t_read.elapsed().as_micros() as u64);
                }
                if n != size_of::<InputEvent>() as isize {
                    break;
                }
                if ev.type_ != EV_SYN {
                    // 是否有新输入参与绘制调度不能依赖诊断开关。
                    input_batch_events = input_batch_events.saturating_add(1);
                }
                if uxprobe && ev.type_ != EV_SYN {
                    let event_us = ev.tv_sec.max(0) as u64 * 1_000_000
                        + ev.tv_usec.clamp(0, 999_999) as u64;
                    let now_us = monotonic_us();
                    // 未来时间戳说明时钟域不一致或事件损坏；不能把
                    // saturating_sub 得到的 0 当成有效零延迟。
                    if let Some(event_us) = event_time_to_mono_us(event_us, now_us) {
                        let age = now_us.saturating_sub(event_us);
                        // 一批事件取最早时间，度量最坏排队等待；后续 move
                        // 不能把同批第一个事件的延迟“刷新”掉。
                        if input_first_event_us.is_none() {
                            input_last_age_us = Some(age);
                            input_first_event_us = Some(event_us);
                        }
                    }
                }
                if uxinput {
                    let event_us = ev.tv_sec.max(0) as u64 * 1_000_000
                        + ev.tv_usec.clamp(0, 999_999) as u64;
                    let age = monotonic_us().saturating_sub(event_us);
                    eprintln!(
                        "uxinput {},{},{},{},{},{},evdev{}",
                        t0.elapsed().as_millis(),
                        event_us,
                        if age <= 60_000_000 { age as i64 } else { -1 },
                        ev.type_,
                        ev.code,
                        ev.value,
                        fds.iter().position(|x| *x == fd).unwrap_or(9)
                    );
                }
                if ev.type_ == EV_ABS {
                    match ev.code {
                        ABS_MT_POSITION_X => { cx = ev.value; have_x = true; }
                        ABS_MT_POSITION_Y => { cy = ev.value; have_y = true; }
                        ABS_MT_TRACKING_ID => {
                            if ev.value >= 0 {
                                if !touch_down && !pending_down {
                                    pending_down = true;
                                    pending_up = false;
                                    have_x = false;
                                    have_y = false;
                                }
                            } else if touch_down || pending_down {
                                // 等 SYN 后用本批次最终坐标抬手。
                                pending_up = true;
                            }
                        }
                        _ => {}
                    }
                } else if ev.type_ == EV_KEY && ev.code == BTN_TOUCH {
                    if ev.value != 0 {
                        if !touch_down && !pending_down {
                            pending_down = true;
                            pending_up = false;
                            have_x = false;
                            have_y = false;
                        }
                    } else if touch_down || pending_down {
                        pending_up = true;
                    }
                } else if ev.type_ == EV_KEY && ev.value == 1 {
                    // 记下电源键按下的时刻，主循环据此判定长按。
                    if ev.code == KEY_POWER {
                        power_down = Some(t0.elapsed().as_millis() as u64);
                        power_fired = false;
                    }
                } else if ev.type_ == EV_KEY && ev.value == 0 {
                    // 只在松开时响应：按下即触发会让“按一下”变成连按，
                    // 而且电源键长按关机时屏幕会先闪一下。
                    let n2 = t0.elapsed().as_millis() as u64;
                    if trace {
                        eprintln!("key code={} value={}", ev.code, ev.value);
                    }
                    match ev.code {
                        KEY_PLAYPAUSE => {
                            shell.toggle_play();
                            dirty = true;
                        }
                        KEY_NEXTSONG => {
                            shell.next_track();
                            dirty = true;
                        }
                        KEY_PREVIOUSSONG => {
                            shell.prev_track();
                            dirty = true;
                        }
                        KEY_VOLUMEUP | KEY_VOLUMEDOWN => {
                            let d = if ev.code == KEY_VOLUMEUP { 5 } else { -5 };
                            let v = (shell.vol + d).clamp(0, 100);
                            shell.hud_volume(v, n2);
                            pending_vol = Some(v);
                            dirty = true;
                        }
                        KEY_POWER => {
                            let held = power_down
                                .take()
                                .map(|t| n2.saturating_sub(t))
                                .unwrap_or(0);
                            if power_fired {
                                // 长按已经弹过关机页，松手不再切背光。
                            } else if held >= 800 {
                                shell.open_power();
                                dirty = true;
                            } else {
                                backlight_on = !backlight_on;
                                if backlight_on {
                                    set_backlight_percent(hw_bright);
                                } else {
                                    backlight_off();
                                    shell.lock_now(n2);
                                    dirty = true;
                                }
                            }
                        }
                        _ => {}
                    }
                } else if ev.type_ == EV_SYN && ev.code == 0 {
                    let t_dispatch = ux_stall.then(|| (Instant::now(), thread_cpu_us()));
                    let fallback_now = t0.elapsed().as_millis() as u64;
                    let syn_us = if ux_input && ev.tv_sec > 0 {
                        let us = ev.tv_sec.max(0) as u64 * 1_000_000
                            + ev.tv_usec.clamp(0, 999_999) as u64;
                        event_time_to_mono_us(us, monotonic_us())
                    } else {
                        None
                    };
                    let n2 = syn_us
                        .filter(|us| *us >= t0_mono_us)
                        .map(|us| (us - t0_mono_us) / 1000)
                        // 同批最早事件可能略早于 t0，但 SYN 不应早于启动；
                        // 为 0 时保留读取时刻，避免所有手势挤在 t=0。
                        .filter(|ms| *ms > 0)
                        .unwrap_or(fallback_now);
                    let up_now = pending_up;
                    // 某些驱动先报 tracking id 再报坐标；没有 XY 的 SYN
                    // 不能用上一次触摸的坐标启动点击或边缘手势。保留
                    // pending_down，等同一序列后续批次补齐另一个轴。
                    if pending_down && have_x && have_y {
                        pending_down = false;
                        gesture_id = gesture_id.wrapping_add(1);
                        if gesture_id == 0 { gesture_id = 1; }
                        gesture_phase = 1;
                        touch_down = true;
                        last_x = cx;
                        last_y = cy;
                        if trace {
                            eprintln!("touch down ({},{}) t={n2}", cx, cy);
                        }
                        if !backlight_on {
                            backlight_on = true;
                            wake_only = true;
                            set_backlight_percent(hw_bright);
                        } else {
                            wake_only = false;
                            shell.down(cx, cy, n2);
                        }
                        dirty = true;
                    } else if touch_down && !wake_only {
                        let (nx, ny) = if ux_input {
                            (cx, cy)
                        } else {
                            let dx = (cx - last_x).clamp(-80, 80);
                            let dy = (cy - last_y).clamp(-80, 80);
                            last_x += dx;
                            last_y += dy;
                            (last_x, last_y)
                        };
                        if nx != last_x || ny != last_y {
                            last_x = nx;
                            last_y = ny;
                            gesture_phase = 2;
                            shell.mv(nx, ny, n2);
                            dirty = true;
                        }
                    }
                    if up_now {
                        // 即使 DOWN 因缺少 XY 尚未建立 touch_down，也必须
                        // 取消等待中的 DOWN，否则下一次序列的 MOVE 会误用。
                        pending_up = false;
                        pending_down = false;
                    }
                    if up_now && touch_down {
                        touch_down = false;
                        gesture_phase = 3;
                        last_touch_up_mono_us = Some(monotonic_us());
                        if trace {
                            eprintln!("touch up ({},{}) t={n2}", cx, cy);
                        }
                        if !wake_only {
                            shell.up(cx, cy, n2);
                        }
                        wake_only = false;
                        last_x = cx;
                        last_y = cy;
                        dirty = true;
                    }
                    if let Some((t_dispatch, cpu0)) = t_dispatch {
                        input_dispatch_us = input_dispatch_us
                            .saturating_add(t_dispatch.elapsed().as_micros() as u64);
                        input_dispatch_cpu_us = input_dispatch_cpu_us
                            .saturating_add(thread_cpu_us().saturating_sub(cpu0));
                    }
                    if touch_log {
                        eprintln!("touch down={} x={} y={}", touch_down, cx, cy);
                    }
                }
            }
        }

        // Artwork for the current media（流媒体的 art_key 就是它的地址）。
        if let Some(key) = shell.playback.art_key() {
            if key != cover_key {
                cover_key = key.to_string();
                let _ = cover_req_tx.send(cover_key.clone());
            }
        }
        while let Ok((key, cov)) = cover_rx.try_recv() {
            if key == cover_key {
                if let Some(c) = cov {
                    shell.set_cover(key, c.px, c.pal);
                    dirty = true;
                }
            }
        }

        input_stage_us = t_input_stage.elapsed().as_micros() as u64;
        input_read_stage_us = input_read_us;
        input_dispatch_stage_us = input_dispatch_us;
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase input {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        let t_actions_stage = Instant::now();
        // 播放状态由服务维护；这里只做“播完自动下一首”的内容策略。
        shell.poll_playback();
        if shell.playback.ended {
            if !auto_ended {
                auto_ended = true;
                shell.track_ended();
                dirty = true;
            }
        } else {
            auto_ended = false;
        }

        // Actions from the UI.
        for a in shell.actions() {
            match a {
                Action::Volume(v) => {
                    pending_vol = Some(v);
                }
                Action::Eq { on, gains, preamp } => {
                    // 音频层从 eq 模块的原子量取值，下一次写 PCM 就会生效。
                    eq::set_enabled(on);
                    eq::set_gains(gains);
                    eq::set_preamp(preamp);
                    save_eq(on, &gains, shell.eq_preamp);
                    dirty = true;
                }
                Action::Brightness(v) => {
                    hw_bright = v;
                    if backlight_on {
                        set_backlight_percent(v);
                    }
                    dirty = true;
                }
                Action::Wifi(on) => {
                    let _ = sys_tx.send(SysJob::Wifi(on));
                    shell.device.wifi_up = on;
                    shell.device.wifi_busy = on;
                    if !on {
                        shell.device.wifi_ip.clear();
                        shell.device.wifi_ssid.clear();
                        shell.device.wifi_aps.clear();
                        shell.device.wifi_scanning = false;
                    }
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(8));
                    dirty = true;
                }
                Action::Bt(on) => {
                    let _ = sys_tx.send(SysJob::Bt(on));
                    shell.device.bt_up = on;
                    shell.device.bt_busy = on;
                    if !on {
                        shell.device.bt_scanning = false;
                    }
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(8));
                    dirty = true;
                }
                Action::Theme(on) => {
                    shell.set_dark(on);
                    save_dark(on);
                    dirty = true;
                }
                Action::WifiScan => {
                    let _ = sys_tx.send(SysJob::WifiScan);
                    shell.device.wifi_scanning = true;
                    dirty = true;
                }
                Action::WifiSelect { id } => {
                    let _ = sys_tx.send(SysJob::WifiSelect(id));
                    shell.device.wifi_busy = true;
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(12));
                    dirty = true;
                }
                Action::WifiConnect { ssid, psk, open } => {
                    let _ = sys_tx.send(SysJob::WifiConnect {
                        ssid: ssid.clone(),
                        psk,
                        open,
                    });
                    shell.device.wifi_up = true;
                    shell.device.wifi_busy = true;
                    shell.device.wifi_ssid = ssid;
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(12));
                    dirty = true;
                }
                Action::BtScan => {
                    let _ = sys_tx.send(SysJob::BtScan);
                    shell.device.bt_scanning = true;
                    dirty = true;
                }
                Action::BtPair { mac } => {
                    let _ = sys_tx.send(SysJob::BtPair(mac));
                    shell.device.bt_busy = true;
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(20));
                    dirty = true;
                }
                Action::BtLink { mac, connect } => {
                    let _ = sys_tx.send(SysJob::BtLink { mac, connect });
                    shell.device.bt_busy = true;
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(12));
                    dirty = true;
                }
                Action::HomeLayout {
                    widget_bottom,
                    order,
                } => save_home_layout(widget_bottom, order),
            }
        }

        // Coalesce volume changes: one amixer round trip every ~90 ms.
        if let Some(v) = pending_vol {
            if v == hw_vol {
                pending_vol = None;
            } else if last_vol_apply.elapsed() >= Duration::from_millis(90) {
                let _ = sys_tx.send(SysJob::Volume(v));
                hw_vol = v;
                last_vol_apply = Instant::now();
                pending_vol = None;
            }
        }

        // Library scan finished?
        let t_scan_stage = Instant::now();
        if let Ok(res) = scan_rx.try_recv() {
            scan_inflight = false;
            if res.epoch != scan_epoch {
                eprintln!("scan discarded: epoch={} current={}", res.epoch, scan_epoch);
            } else {
                shell.scanning = false;
                shell.device.card_ok = res.mounted;
                let changed = res.tracks != *shell.tracks.as_slice();
                if changed && std::env::var_os("R3_UXPROBE").is_some() {
                    let mut first = None;
                    if res.tracks.len() == shell.tracks.len() {
                        for (i, (a, b)) in res.tracks.iter().zip(shell.tracks.iter()).enumerate() {
                            if a != b {
                                first = Some((i, a, b));
                                break;
                            }
                        }
                    }
                    if let Some((i, scanned, cached)) = first {
                        eprintln!(
                            "uxlib scan_first_diff i={i} path={} title_scanned={:?} title_cached={:?} artist_scanned={:?} artist_cached={:?} ext={}/{} start={}/{} end={}/{}",
                            scanned.path == cached.path,
                            scanned.title,
                            cached.title,
                            scanned.artist,
                            cached.artist,
                            scanned.ext,
                            cached.ext,
                            scanned.start_ms,
                            cached.start_ms,
                            scanned.end_ms,
                            cached.end_ms
                        );
                    } else {
                        eprintln!(
                            "uxlib scan_diff_len scanned={} cached={}",
                            res.tracks.len(),
                            shell.tracks.len()
                        );
                    }
                }
                let n = res.tracks.len();
                let publish = !res.tracks.is_empty() || res.root_readable || shell.tracks.is_empty();
                if publish {
                    if changed {
                        let t_publish = Instant::now();
                        shell.set_tracks(res.tracks);
                        let set_us = t_publish.elapsed().as_micros();
                        cache_writer.submit(res.root.clone(), shell.tracks.clone());
                        if std::env::var_os("R3_UXPROBE").is_some() {
                            eprintln!(
                                "uxlib stage=scan_publish set_tracks_us={} tracks={}",
                                set_us,
                                shell.tracks.len()
                            );
                        }
                    }
                    // 曲库就绪后恢复上次的播放状态（只需一次；缓存曲库阶段不恢复，
                    // 以免扫描后下标整体变化把队列指错）。
                    if let Some(txt) = saved_state.take() {
                        let t_restore = Instant::now();
                        shell.apply_saved(&txt);
                        if std::env::var_os("R3_UXPROBE").is_some() {
                            eprintln!(
                                "uxlib stage=restore_saved us={}",
                                t_restore.elapsed().as_micros()
                            );
                        }
                        // 恢复的音量要重新下发到硬件，否则 UI 与出声不一致。
                        pending_vol = Some(shell.vol);
                    }
                }
                eprintln!(
                    "scan done at {}ms: {} tracks under {} (mounted: {}, readable: {}, changed: {}, published: {})",
                    t_app.elapsed().as_millis(),
                    n, res.root, res.mounted, res.root_readable, changed, publish
                );
                dirty = true;
            }
        }
        if scan_pending && !scan_inflight {
            scan_pending = false;
            scan_epoch = scan_epoch.wrapping_add(1);
            scan_inflight = true;
            shell.scanning = true;
            eprintln!("scan restart: epoch={}", scan_epoch);
            spawn_scan(root.clone(), scan_tx.clone(), scan_epoch);
        }
        scan_stage_us = t_scan_stage.elapsed().as_micros() as u64;

        actions_stage_us = t_actions_stage.elapsed().as_micros() as u64;
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase actions+cover {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        let t_poller_stage = Instant::now();
        // Device data every couple of seconds.
        if poller.refresh(&mut shell, false) {
            dirty = true;
        }

        // Card insert / removal: /proc/mounts and mount/umount may block on
        // storage, so never perform them between input and presentation.
        if Instant::now() >= next_card_check && !card_check_inflight {
            next_card_check = Instant::now() + CARD_CHECK;
            card_check_inflight = true;
            let tx = card_tx.clone();
            std::thread::spawn(move || {
                background_priority();
                let state = CardState {
                    mounted: mounted_at(MOUNT_POINT),
                    present: card_present(),
                    mount_attempt: false,
                };
                let _ = tx.send(state);
            });
        }
        if let Ok(state) = card_rx.try_recv() {
            card_check_inflight = false;
            let mounted = state.mounted;
            let present = state.present;
            let was_card_ok = shell.device.card_ok;
            if !mounted && !present {
                card_unmount_inflight = false;
            }
            if !mounted && present && !state.mount_attempt {
                let tx = card_tx.clone();
                card_check_inflight = true;
                std::thread::spawn(move || {
                    background_priority();
                    let ok = try_mount_card();
                    let _ = tx.send(CardState { mounted: ok, present: true, mount_attempt: true });
                });
            } else if !mounted || !present {
                if was_card_ok || !shell.tracks.is_empty() || scan_pending {
                    // 立即作废旧扫描；即使它稍后完成，也不能把已移除卡的
                    // 曲目重新发布到当前曲库。
                    scan_epoch = scan_epoch.wrapping_add(1);
                    scan_pending = false;
                    shell.scanning = false;
                    card_removal_observed = true;
                    shell.stop_playback();
                    shell.set_tracks(Vec::new());
                    eprintln!("card removed: scan epoch={}", scan_epoch);
                    dirty = true;
                }
                shell.device.card_ok = false;
                if !present && !card_unmount_inflight {
                    card_unmount_inflight = true;
                    std::thread::spawn(|| {
                        background_priority();
                        unmount_card();
                    });
                }
            } else {
                if !was_card_ok {
                    let is_reinsert = card_removal_observed || !scan_inflight;
                    shell.device.card_ok = true;
                    if is_reinsert {
                        shell.stop_playback();
                        shell.scanning = true;
                        card_removal_observed = false;
                    }
                    if is_reinsert {
                        if scan_inflight {
                            // 旧线程仍在读已失效的挂载；等它退出后只补扫一次。
                            scan_pending = true;
                            scan_epoch = scan_epoch.wrapping_add(1);
                        } else {
                            scan_epoch = scan_epoch.wrapping_add(1);
                            scan_inflight = true;
                            eprintln!("card inserted: scanning epoch={}", scan_epoch);
                            spawn_scan(root.clone(), scan_tx.clone(), scan_epoch);
                        }
                        eprintln!("card inserted: scan requested");
                    }
                    dirty = true;
                } else if mounted != was_card_ok {
                    shell.device.card_ok = true;
                    dirty = true;
                }
            }
        }

        // Redraw when something changed, when animating, or ~4 fps while
        // playing so the progress bar stays honest.
        let playing = shell.playback.playing && shell.playback.total > 0;
        let glyph_completed = text.as_mut().map(|t| t.pump_async()).unwrap_or(0);
        if glyph_completed > 0 {
            dirty = true;
        }
        let draw_due = dirty
            || animating
            || shell.needs_frame(now)
            || (playing && last_progress.elapsed() >= Duration::from_millis(250))
            || (last_draw.elapsed() >= Duration::from_millis(500) && first_flip);
        if !draw_due {
            ux_idle_loops = ux_idle_loops.saturating_add(1);
        } else if gate_elapsed < Duration::from_millis(frame_gate_ms) {
            ux_gate_waits = ux_gate_waits.saturating_add(1);
        }
        poller_stage_us = t_poller_stage.elapsed().as_micros() as u64;
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase poller+card {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        // 新输入不能因为纯动画/省电帧门槛再等一个周期。触摸 down/move 本身
        // 就是采样节奏；这里只放行已经到达的事件，不制造额外轮询或重复帧。
        let input_draw_now = input_batch_events > 0;
        if draw_due
            && (input_draw_now || gate_elapsed >= Duration::from_millis(frame_gate_ms))
        {
            last_draw = Instant::now();
            last_progress = Instant::now();
            // Animations are time-based, so the frame has to be drawn for the
            // moment it is actually drawn at. `now` was sampled before
            // `select`, so it is up to one timeout old; using it made the last
            // tick of a transition land short of its target.
            let now = t0.elapsed().as_millis() as u64;
            let input_to_draw_us = input_first_event_us
                .map(|event_us| monotonic_us().saturating_sub(event_us));
            let back = 1 - fb.front;
            let t_draw = Instant::now();
            let draw_cpu0 = uxprobe.then(thread_cpu_us);
            let mut glyphs_pending = false;
            let draw_stride = if ux_heap_back { W as usize } else { fb.stride() };
            match text.as_mut() {
                Some(t) => {
                    t.take_pending_touched();
                    {
                        let target = if ux_heap_back {
                            heap_back.as_mut_slice()
                        } else {
                            fb.buf_mut(back)
                        };
                        let mut cv = Canvas::new(target, draw_stride, W, H);
                        shell.draw(&mut cv, t, now);
                    }
                    glyphs_pending = t.take_pending_touched();
                    // Freeze what the user is looking at: the next launch or
                    // close transition reuses this exact page as its image.
                    // 只在画面停稳且文字补齐的那一帧拷贝：滚动/补间中的帧是
                    // 过渡状态，每帧再复制 691KB 会和音频解码抢内存带宽。
                    if !shell.needs_frame(now) && !glyphs_pending {
                        if ux_heap_back {
                            shell.capture_last_frame(&heap_back);
                        } else {
                            shell.capture_last_frame(fb.buf_mut(back));
                        }
                    }
                }
                None => {
                    let target = if ux_heap_back {
                        heap_back.as_mut_slice()
                    } else {
                        fb.buf_mut(back)
                    };
                    let mut cv = Canvas::new(target, draw_stride, W, H);
                    cv.fill(shell.th.bg);
                }
            }
            if ux_heap_back {
                let stride = fb.stride();
                let dst = fb.buf_mut(back);
                for y in 0..H as usize {
                    dst[y * stride..y * stride + W as usize]
                        .copy_from_slice(&heap_back[y * W as usize..(y + 1) * W as usize]);
                }
            }
            let du = t_draw.elapsed().as_micros() as u64;
            let draw_cpu_us = draw_cpu0.map(|cpu0| thread_cpu_us().saturating_sub(cpu0)).unwrap_or(0);
            if ux_stall && prof_verbose && (du > 18_000 || poller_stage_us > 18_000 || input_stage_us > 10_000) {
                let (sync, art, chrome, list, rows_w, rows_hits, index_us, _, _) =
                    shell.diag_library_draw().unwrap_or((0, 0, 0, 0, 0, 0, 0, 0, 0));
                eprintln!(
                    "uxstall seq={} now={} draw={} cpu={} poll={} input={} iread={} idispatch={} icpu={} sync={} art={} chrome={} list={} rows_w={} rows_hit={} index={} capture_pending={}",
                    frames_drawn, now, du, draw_cpu_us, poller_stage_us, input_stage_us,
                    input_read_stage_us, input_dispatch_stage_us, input_dispatch_cpu_us,
                    sync, art, chrome, list, rows_w, rows_hits, index_us, glyphs_pending
                );
            }
            draw_us_sum += du;
            draw_us_max = draw_us_max.max(du);
            draw_us_n += 1;
            dump_ticks += 1;
            // 每 30 帧存一张，另外画面停稳的那一帧也存，方便截到最终状态。
            if std::env::var_os("R3_DUMP").is_some()
                && (first_flip || dump_ticks % 30 == 0 || !shell.needs_frame(now))
            {
                dump_frame(&fb, back);
            }
            if prof_verbose && tp.elapsed().as_millis() > 40 {
                eprintln!("phase draw {}ms", tp.elapsed().as_millis());
            }
            tp = Instant::now();
            let flip_cpu0 = uxprobe.then(thread_cpu_us);
            let ok = fb.flip(back);
            let flip_cpu_us = flip_cpu0.map(|cpu0| thread_cpu_us().saturating_sub(cpu0)).unwrap_or(0);
            let flip_mono_us = monotonic_us();
            let input_to_flip_return_us = input_first_event_us
                .map(|event_us| flip_mono_us.saturating_sub(event_us));
            if gesture_phase == 3 {
                gesture_phase = 4;
            } else if gesture_phase == 4
                && (last_touch_up_mono_us.is_none_or(|up| flip_mono_us.saturating_sub(up) > 1_500_000)
                    || !shell.needs_frame(now))
            {
                gesture_phase = 0;
            }
            let (
                lib_sync_us,
                lib_art_us,
                lib_chrome_us,
                lib_list_us,
                rows_written,
                rows_hit,
                lib_index_us,
                album_art_us,
                album_text_us,
            ) = shell
                .diag_library_draw()
                .unwrap_or((0, 0, 0, 0, 0, 0, 0, 0, 0));
            let (capture_us, capture_count) = shell.diag_capture();
            let present_us = tp.elapsed().as_micros() as u64;
            let total_us = t_loop.elapsed().as_micros() as u64;
            let since_present_us = last_present.elapsed().as_micros() as u64;
            last_present = Instant::now();
            if uxprobe {
                let wake_code = if input_batch_events > 0 {
                    0
                } else if shell.needs_frame(now) {
                    1
                } else if dirty {
                    2
                } else if playing {
                    3
                } else {
                    4
                };
                let route_code = match shell.route {
                    Route::Home => 0,
                    Route::Library => 1,
                    Route::NowPlaying => 2,
                    Route::Settings => 3,
                    Route::Connect => 4,
                    Route::Battery => 5,
                    Route::Clock => 6,
                    Route::Storage => 7,
                    Route::About => 8,
                };
                let mut rec = UxFrame::default();
                rec.v = [
                    frames_drawn as i64,
                    now as i64,
                    since_present_us as i64,
                    prior_to_loop_us as i64,
                    frame_gate_ms as i64,
                    loops_since_present as i64,
                    wake_code,
                    input_batch_events as i64,
                    input_backlog_events as i64,
                    input_last_age_us.map(|v| v as i64).unwrap_or(-1),
                    input_to_draw_us.map(|v| v as i64).unwrap_or(-1),
                    input_to_flip_return_us.map(|v| v as i64).unwrap_or(-1),
                    sel_us as i64,
                    input_stage_us as i64,
                    actions_stage_us as i64,
                    poller_stage_us as i64,
                    du as i64,
                    present_us as i64,
                    total_us as i64,
                    dirty as i64,
                    animating as i64,
                    playing as i64,
                    route_code,
                    input_first_event_us.is_some() as i64,
                    ux_idle_loops as i64 + ux_gate_waits as i64,
                    ux_rc_errors as i64,
                    script_stage_us as i64,
                    persist_stage_us as i64,
                    trim_stage_us as i64,
                    prev_prefetch_us as i64,
                    scan_stage_us as i64,
                    flip_mono_us as i64,
                    input_first_event_us.map(|v| v as i64).unwrap_or(-1),
                    gesture_id as i64,
                    gesture_phase,
                    lib_sync_us as i64,
                    lib_art_us as i64,
                    lib_chrome_us as i64,
                    lib_list_us as i64,
                    draw_cpu_us as i64,
                    flip_cpu_us as i64,
                    rows_written as i64,
                    rows_hit as i64,
                    lib_index_us as i64,
                    capture_us as i64,
                    capture_count as i64,
                    album_art_us as i64,
                    album_text_us as i64,
                ];
                if ux_frames.len() < UX_FRAME_CAP {
                    ux_frames.push_back(rec);
                } else {
                    // 固定内存环形：保留最近窗口，不能在长时间运行后让导出
                    // 只剩启动阶段的前几十秒。
                    ux_frames.pop_front();
                    ux_frames.push_back(rec);
                    ux_dropped = ux_dropped.saturating_add(1);
                }
            }
            if prof_verbose {
                // 翻页要等显示控制器换帧，单独计时：它常常比画一帧还贵，
                // 帧率上不去时能一眼看出是画得慢还是等得久。
                eprintln!(
                    "frame {} t={}ms dur {}ms flip {}ms sel {}ms dirty={} route={:?}",
                    frames_drawn,
                    now,
                    du / 1000,
                    tp.elapsed().as_millis(),
                    sel_us / 1000,
                    dirty,
                    shell.route
                );
            }
            if ok && warm_pending {
                warm_pending = false;
                if let Some(t) = text.as_mut() {
                    shell.precompute_home(t);
                }
            }
            if ok {
                if let Some(route) = shell.take_prefetch() {
                    if let Some(t) = text.as_mut() {
                        let prefetch_now = t0.elapsed().as_millis() as u64;
                        shell.prefetch(route, t, prefetch_now);
                    }
                }
            }
            if first_flip {
                eprintln!(
                    "first flip ok={} yoffset={} at {}ms pixclock={} htotal={} vtotal={}",
                    ok,
                    fb.var.yoffset,
                    t_app.elapsed().as_millis(),
                    fb.var.pixclock,
                    fb.var.left_margin + fb.var.right_margin + fb.var.hsync_len + fb.var.xres,
                    fb.var.upper_margin + fb.var.lower_margin + fb.var.vsync_len + fb.var.yres
                );
                first_flip = false;
            }
            if trace && frames_drawn % 30 == 0 {
                eprintln!(
                    "draw #{} t={}ms dirty={} anim={} playing={} route={:?}",
                    frames_drawn,
                    now,
                    dirty,
                    animating,
                    playing,
                    shell.route
                );
            }
            // 同步路径仍需为占位字形连续补帧；异步路径在途时等待完成事件，
            // 不做无意义的 62Hz 重绘。当前可视文本若未入队（队列满），仍需
            // 下一帧重试。
            let glyph_waiting = text.as_ref().is_some_and(|t| t.async_waiting());
            dirty = glyphs_pending && (!glyph_waiting || glyph_completed > 0);
            loops_since_present = 0;
            ux_idle_loops = 0;
            ux_gate_waits = 0;
            frames_drawn += 1;
            fps_frames += 1;
            if last_fps.elapsed() >= Duration::from_secs(5) {
                let fps = fps_frames as f64 / last_fps.elapsed().as_secs_f64();
                if trace {
                    eprintln!(
                        "fps {:.1} draw avg {:.1}ms max {:.1}ms",
                        fps,
                        draw_us_sum as f64 / 1000.0 / draw_us_n.max(1) as f64,
                        draw_us_max as f64 / 1000.0
                    );
                }
                last_fps = Instant::now();
                fps_frames = 0;
                draw_us_sum = 0;
                draw_us_max = 0;
                draw_us_n = 0;
            }
        }
    }
}

#[cfg(test)]
mod library_cache_tests {
    use super::{track_needs_cached_metadata, Track};

    #[test]
    fn cue_zero_times_keep_metadata_but_plain_path_stays_compact() {
        let path = "/music/孙燕姿.-.[RADIO](2015)[WAV].wav";
        let cue = Track::from_cue(path, "RADIO", "孙燕姿", 0, 0);
        assert!(track_needs_cached_metadata(&cue));

        let plain = Track::from_path(path);
        assert!(!track_needs_cached_metadata(&plain));

        let timed = Track::from_cue(path, "", "", 0, 248_000);
        assert!(track_needs_cached_metadata(&timed));
    }
}
