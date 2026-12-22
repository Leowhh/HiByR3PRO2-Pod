//! Rust frontend for the HiBy R3 PRO II.
//!
//! The device is a 480x720 double-buffered framebuffer, evdev touch + keys, a TF card,
//! WiFi/Bluetooth radios and a battery gauge — essentially a pocket computer
//! without a modem. The UI is the gesture-driven shell in `shell`, rendered
//! with integer-only drawing into the framebuffer; audio is decoded in a
//! worker thread and played through alsa.

use crate::canvas::Pixel;
mod audio;
mod bluetooth;
mod dac;
mod peripherals;
mod phase;
mod canvas;
mod cover;
mod metadata;
mod cue;
mod current_cover;
mod display_policy;
mod eq;
mod font;
mod gbk;
mod text_codec;
mod media;
mod motion;
mod playback;
mod shell;
mod theme;
mod ui_sync;
mod touch;
mod panel_power;
mod system;
use touch::Touch;
use display_policy::TouchRoute;

use canvas::Canvas;
use font::Text;
use media::PlaybackApi;
use shell::{Action, Route, Shell, Track, WifiAp};
use std::ffi::CString;
use std::fs::write as fs_write;
use std::mem::size_of;
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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

// ioctl 请求码在 libc 里的形参类型随目标变化：mipsel 上是 i32，x86_64 宿主
// 测试上是 c_ulong。这里统一保持 i32，调用处用 `as _` 让目标决定宽度。
const FBIOGET_VSCREENINFO: c_int = 0x4600;
const FBIOGET_FSCREENINFO: c_int = 0x4602;
const FBIOPAN_DISPLAY: c_int = 0x4606;
const FBIOBLANK: c_int = 0x4611;
const FB_BLANK_UNBLANK: c_int = 0;

const BL_PATH: &str = "/sys/class/backlight/backlight_pwm0/brightness";
const BL_MAX: &str = "/sys/class/backlight/backlight_pwm0/max_brightness";
const MUSIC_ROOT: &str = MOUNT_POINT;
const LEGACY_MUSIC_ROOT: &str = "/data/mnt/sd_0/MUSIC";
/// 卡的挂载点取自 `system::mounts`，历史路径只在那一处维护。
const MOUNT_POINT: &str = system::mounts::CARD_POINTS[0];
const CARD_BLOCKS: [&str; 4] = ["mmcblk0p1", "mmcblk1p1", "mmcblk0", "mmcblk1"];
const CARD_CHECK: Duration = Duration::from_secs(2);
const BUILD: &str = env!("R3_SYSTEM_VERSION");
// Short-lived hint. A stalled touch or a wrap cannot suppress housekeeping.
static LAST_MOTION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn ui_busy() -> bool {
    let last = LAST_MOTION.load(Ordering::Relaxed);
    last != 0 && (monotonic_us() as u32).wrapping_sub(last) < 120_000
}
// Only the card worker waits. Input handling, playback and card removal
// checks never block on metadata work. The hint expires even on a lost UP.
static LAST_PAGE_MS: std::sync::atomic::AtomicU32=std::sync::atomic::AtomicU32::new(0);
fn recently_swiping(last:u32, now:u32)->bool {
    last!=0 && now.wrapping_sub(last)<100
}
fn defer_card_work()->bool {
    let last=LAST_PAGE_MS.load(Ordering::Relaxed);
    last!=0 && recently_swiping(last,(monotonic_us()/1000)as u32)
}
fn scan_yield(job:&shell::selection::Scan) {
    while defer_card_work() && !job.cancelled() {
        std::thread::sleep(Duration::from_millis(16));
    }
}
#[test]
fn scan_pause_expires_across_wrap_and_never_delays_startup() {
    assert!(!recently_swiping(0,10));
    assert!(recently_swiping(10,109));
    assert!(!recently_swiping(10,110));
    assert!(recently_swiping(u32::MAX-20,12));
    assert!(!recently_swiping(u32::MAX-20,80));
}
static EXIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn request_exit(_sig: c_int) {
    EXIT_REQUESTED.store(true, Ordering::Relaxed);
}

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

/// 亮/暗屏与输入链路的诊断日志。放在持久化的 `/usr/data/r3dev` 下，
/// 重启后仍可回看“触摸到底有没有到达播放器/被哪一层拦掉”。只在状态
/// 转换和每次触点按下时各写一行。后台轮转，保留跨重启的现场。
const UI_DIAG_PATH: &str = "/usr/data/r3dev/ui-diag.log";
const UI_DIAG_LIMIT: u64 = 256 * 1024;

// Keep the previous boot separate from in-session rotation. Never truncate
// the source on a failed rename, or copy a whole log through RAM on boot.
fn open_ui_diag(path: &str, startup: bool) -> std::io::Result<(std::fs::File, u64)> {
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    if startup && size > UI_DIAG_LIMIT / 2 {
        std::fs::rename(path, format!("{path}.prev"))?;
    } else if !startup && size >= UI_DIAG_LIMIT {
        std::fs::rename(path, format!("{path}.part"))?;
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

fn ui_diag(line: &str) {
    ui_diag_fmt(format_args!("{}", line));
}

/// /usr/data 是同步挂载的闪存文件系统；界面线程只做一次 try_lock 并直接写入
/// 预分配的缓冲区（不产生堆分配：低优先级工作线程持有分配器锁时，界面线程的
/// malloc 会被反向拖住），由后台线程交换缓冲区后批量落盘。不用 std mpsc：
/// 它在槽位竞争时会忙等。
fn ui_diag_fmt(args: std::fmt::Arguments) {
    use std::fmt::Write as _;
    use std::sync::OnceLock;
    static SINK: OnceLock<std::sync::Mutex<String>> = OnceLock::new();
    static STARTED: OnceLock<()> = OnceLock::new();
    let sink = SINK.get_or_init(|| {
        std::sync::Mutex::new(String::with_capacity(16 * 1024))
    });
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("ui-diag".to_string())
            .spawn(move || {
                use std::io::Write as _;
                unsafe {
                    let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15);
                }
                let mut file = open_ui_diag(UI_DIAG_PATH, true).ok();
                let sink = SINK.get().expect("sink");
                let mut out = String::with_capacity(16 * 1024);
                loop {
                    std::thread::sleep(Duration::from_millis(25));
                    {
                        let mut g = match sink.lock() {
                            Ok(g) => g,
                            Err(e) => e.into_inner(),
                        };
                        if g.is_empty() {
                            continue;
                        }
                        std::mem::swap(&mut *g, &mut out);
                    }
                    // UP often starts a 340–420 ms animation. Avoid competing
                    // with asset reads on synchronous flash. Never hold the
                    // producer lock while waiting, and bound continuous input.
                    for _ in 0..24 {
                        if !ui_busy() { break; }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    if file.as_ref().is_some_and(|(_, n)| *n >= UI_DIAG_LIMIT) {
                        file = open_ui_diag(UI_DIAG_PATH, false).ok();
                    }
                    if let Some((f, n)) = file.as_mut() {
                        if f.write_all(out.as_bytes()).is_ok() {
                            *n += out.len() as u64;
                        } else {
                            file = None;
                        }
                    }
                    out.clear();
                }
            })
            .ok();
    });
    if let Ok(mut g) = sink.try_lock() {
        if g.len() < 24 * 1024 {
            let _ = write!(g, "{} {}\n", realtime_us() / 1000, args);
        }
    }
}

/// 本线程累计次缺页、主缺页、主动与被动上下文切换次数。
fn thread_faults() -> (u64, u64, u64, u64) {
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::getrusage(1, &mut ru) } == 0;
    if ok {
        (ru.ru_minflt as u64, ru.ru_majflt as u64, ru.ru_nvcsw as u64, ru.ru_nivcsw as u64)
    } else {
        (0, 0, 0, 0)
    }
}

/// 读 Goodix 触摸中断计数，只在长帧/卡顿诊断时调用，用于区分“界面画得慢”
/// 与“触摸中断根本没进来”。
fn goodix_irqs() -> u32 {
    std::fs::read_to_string("/proc/interrupts")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.contains("Goodix"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

const GOODIX_DRV: &str = "/sys/bus/i2c/drivers/Goodix-TS";
const GOODIX_DEV: &str = "1-0014";
const TOUCH_LOW_CONFIRM: Duration = Duration::from_millis(350);
const TOUCH_PROBE_PERIOD: Duration = Duration::from_secs(15);

#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

#[repr(C)]
struct I2cRdwrIoctlData {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}

/// 只读 Goodix 产品 ID (0x8140..0x8143)；实测返回 ASCII "967\0"。
/// 仅当亮屏空闲且无触摸中断一段时间后调用，不参与热路径。
fn goodix_product_id() -> Option<[u8; 4]> {
    const I2C_RDWR: libc::c_ulong = 0x0707;
    let fd = unsafe {
        libc::open(b"/dev/i2c-1\0".as_ptr() as _, libc::O_RDWR)
    };
    if fd < 0 { return None; }
    let mut addr = [0x81u8, 0x40];
    let mut out = [0u8; 4];
    let mut msgs = [
        I2cMsg { addr: 0x14, flags: 0, len: 2, buf: addr.as_mut_ptr() },
        I2cMsg { addr: 0x14, flags: 1, len: 4, buf: out.as_mut_ptr() },
    ];
    let mut data = I2cRdwrIoctlData { msgs: msgs.as_mut_ptr(), nmsgs: 2 };
    let r = unsafe { libc::ioctl(fd, I2C_RDWR as _, &mut data) };
    unsafe { libc::close(fd); }
    if r < 0 { return None; }
    Some(out)
}

/// Goodix TS 挂在 i2c-1，驱动把中断脚 PA16 配成 IRQ。驱动异常时会把中断
/// 屏蔽但保留 INT 低电平，仅靠 /proc/interrupts 只能看到“计数不动”。
fn ensure_gpio_debugfs() -> bool {
    let gpio = "/sys/kernel/debug/gpio";
    if Path::new(gpio).exists() { return true; }
    let _ = std::fs::create_dir_all("/sys/kernel/debug");
    unsafe {
        libc::mount(
            b"none\0".as_ptr() as _,
            b"/sys/kernel/debug\0".as_ptr() as _,
            b"debugfs\0".as_ptr() as _,
            0,
            ptr::null(),
        );
    }
    Path::new(gpio).exists()
}

/// Some(true)=INT 持续拉低未被驱动取走；Some(false)=空闲高电平；None=不可读。
fn goodix_int_low() -> Option<bool> {
    let s = std::fs::read_to_string("/sys/kernel/debug/gpio").ok()?;
    let l = s.lines().find(|l| l.contains("GTP INT"))?;
    let mut it = l.split_whitespace();
    while let Some(w) = it.next() {
        if w == "in" { return Some(it.next() == Some("lo")); }
    }
    None
}

fn open_input_path(name: &str) -> c_int {
    match CString::new(name) {
        Ok(c) => unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) },
        Err(_) => -1,
    }
}

struct TouchReset {
    step: u8,
    at: Instant,
    retries: u32,
}

const TOUCH_REQ_NONE: u8 = 0;
const TOUCH_REQ_LOW: u8 = 1;
const TOUCH_REQ_DEAD: u8 = 2;
static TOUCH_MON_ACTIVE: AtomicBool = AtomicBool::new(false);
static TOUCH_REQ: AtomicU8 = AtomicU8::new(TOUCH_REQ_NONE);

/// 在后台低优先级线程读 /proc/interrupts、debugfs GPIO 与 I2C 产品 ID，
/// 避免界面热路径反复分配和做系统调用。只在亮屏、面板运行且触摸节点有效时
/// 工作；发现 INT 低电平卡住或控制器不应答就通知界面线程复位。
fn spawn_touch_monitor(gpio_debug: bool) {
    let _ = std::thread::Builder::new().name("touch-mon".into()).spawn(move || {
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 15); }
        let mut baseline = true;
        let mut last_count = 0u32;
        let mut last_irq = Instant::now();
        let mut alive_next = Instant::now();
        loop {
            if !TOUCH_MON_ACTIVE.load(Ordering::Relaxed) {
                baseline = true;
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            if baseline {
                last_count = goodix_irqs();
                last_irq = Instant::now();
                alive_next = last_irq + TOUCH_PROBE_PERIOD;
                baseline = false;
            }
            std::thread::sleep(Duration::from_millis(250));
            if !TOUCH_MON_ACTIVE.load(Ordering::Relaxed) {
                baseline = true;
                continue;
            }
            let count = goodix_irqs();
            if count != last_count {
                last_count = count;
                last_irq = Instant::now();
                alive_next = last_irq + TOUCH_PROBE_PERIOD;
                continue;
            }
            let idle = last_irq.elapsed();
            if gpio_debug && idle >= TOUCH_LOW_CONFIRM && goodix_int_low() == Some(true) {
                TOUCH_REQ.store(TOUCH_REQ_LOW, Ordering::Relaxed);
                baseline = true;
                continue;
            }
            if idle >= TOUCH_PROBE_PERIOD && Instant::now() >= alive_next {
                alive_next = Instant::now() + TOUCH_PROBE_PERIOD;
                let alive = goodix_product_id()
                    .is_some_and(|id| id != [0; 4] && id != [0xff; 4]);
                if !alive {
                    TOUCH_REQ.store(TOUCH_REQ_DEAD, Ordering::Relaxed);
                    baseline = true;
                }
            }
        }
    });
}

/// evdev 时间戳在不同内核/驱动上可能来自 monotonic 或 realtime。只接受
/// 与其中一个当前时钟相近的样本；realtime 先换算到 monotonic，随后输入
/// 延迟、手势速度和 CSV 都使用同一时钟域。
fn event_time_to_mono_us(event_us: u64, mono_now: u64) -> Option<u64> {
    map_event_time(event_us, mono_now, realtime_us)
}

fn map_event_time(event_us: u64, mono_now: u64, real: impl FnOnce() -> u64) -> Option<u64> {
    if event_us == 0 { return None; }
    if let Some(age) = mono_now.checked_sub(event_us) {
        if age <= 60_000_000 { return Some(event_us); }
    }
    let age = real().checked_sub(event_us)?;
    if age > 60_000_000 { return None; }
    mono_now.checked_sub(age)
}

impl InputEvent {
    fn mono_time(&self, now: u64) -> Option<u64> {
        if self.tv_sec < 0 || !(0..1_000_000).contains(&self.tv_usec) { return None; }
        event_time_to_mono_us(self.tv_sec as u64 * 1_000_000 + self.tv_usec as u64, now)
    }
}

// 高频探针只写定长内存记录。逐帧 eprintln 会在串口/慢速 stderr 上直接
// 改变被测量的帧率；测试结束后由文件触发器一次性导出 CSV。
const UX_FIELDS: usize = 105;
const UX_FRAME_CAP: usize = 4096;
// Keep each ring slot within 192 bytes including its tag. Most fields are
// counters, flags or -1, so signed ZigZag + base-128 fits without allocating.
// Frames are independent: dropping the oldest never changes the next row.
const UX_PACKED_BYTES: usize = 191;
#[derive(Clone)]
enum UxFrame {
    Packed([u8; UX_PACKED_BYTES]),
    Wide(Box<[i64; UX_FIELDS]>),
}

impl UxFrame {
    fn pack(values: [i64; UX_FIELDS]) -> Self {
        let mut bytes = [0; UX_PACKED_BYTES];
        let mut cursor = 0;
        for &value in &values {
            let mut bits = ((value << 1) ^ (value >> 63)) as u64;
            loop {
                let Some(byte) = bytes.get_mut(cursor) else {
                    return Self::Wide(Box::new(values));
                };
                cursor += 1;
                *byte = (bits & 127) as u8;
                bits >>= 7;
                if bits == 0 { break; }
                *byte |= 128;
            }
        }
        Self::Packed(bytes)
    }

    fn unpack(&self) -> [i64; UX_FIELDS] {
        let bytes = match self {
            Self::Wide(values) => return **values,
            Self::Packed(bytes) => bytes,
        };
        let mut cursor = 0;
        std::array::from_fn(|_| {
            let mut bits = 0u64;
            let mut shift = 0;
            loop {
                let byte = bytes[cursor];
                cursor += 1;
                bits |= u64::from(byte & 127) << shift;
                if byte < 128 { break; }
                shift += 7;
            }
            (bits >> 1) as i64 ^ -((bits & 1) as i64)
        })
    }
}

const UX_FRAME_HEADER: &str = "seq,now_ms,since_present_us,prior_to_loop_us,frame_gate_ms,loops_since_present,wake_code,input_events,input_readable_at_wake,input_age_at_read_us,input_to_draw_us,input_to_flip_return_us,select_us,input_stage_us,actions_us,poller_us,draw_us,present_us,total_to_flip_return_us,dirty,animating,playing,route_code,event_time_valid,idle_loops_since_frame,select_errors,script_us,persist_us,trim_us,prev_prefetch_us,scan_us,flip_mono_us,first_event_mono_us,gesture_id,gesture_phase,lib_sync_us,lib_art_poll_us,lib_chrome_us,lib_list_us,draw_cpu_us,flip_cpu_us,rows_written,rows_hit,lib_index_us,capture_us,capture_count,album_art_us,album_text_us,pan_start_us,flip_ok,touch_x,touch_y,read_cap_hits,invalid_times,keyboard,lib_tab,scroll_px,max_scroll_px,view_count,search_generation,search_pending,query_dzq,group_pending,art_pending,lib_pixels_bytes,scoped,chrome_rebuilt,album_request_us,album_lookup_us,album_blit_us,album_measure_us,album_draw_us,glyph_count,glyph_jobs,glyph_completed,glyph_pending,input_still_readable,gesture_moves,play_pos_frames,play_rate,search_compute_us,search_order_hit,search_cache_bytes,home_left_px,back_dx_px,page_latch,home_wait_us,select_timeout_us,scan_remaining_us,gap_minflt,gap_majflt,draw_minflt,draw_majflt,draw_nvcsw,draw_nivcsw,window_idle_us,poller_refresh_us,poller_beat_us,poller_card_us,pump_async_us,idle_prep_us,gap_nvcsw,gap_nivcsw,visible_art_pending,rack_caption_pending";
// wake_code: 0=input,1=animation,2=dirty,3=progress,4=idle。
// route_code 与 Route 声明顺序一致：Home=0,Library=1,NowPlaying=2,
// Settings=3,Connect=4,Battery=5,Clock=6,Storage=7,About=8。

fn write_ux_frames(out: &mut impl std::io::Write, frames: &std::collections::VecDeque<UxFrame>) -> std::io::Result<()> {
    writeln!(out, "{UX_FRAME_HEADER}")?;
    for rec in frames {
        for (i, value) in rec.unpack().iter().enumerate() {
            if i > 0 {
                out.write_all(b",")?;
            }
            write!(out, "{value}")?;
        }
        out.write_all(b"\n")?;
    }
    out.flush()
}

fn export_ux_frames(path: &Path, frames: &std::collections::VecDeque<UxFrame>, dropped: u64) {
    let result = std::fs::File::create(path).and_then(|file| {
        write_ux_frames(&mut std::io::BufWriter::with_capacity(16 * 1024, file), frames)
    });
    if result.is_err() {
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
    panel: panel_power::Panel,
    fd: c_int,
    var: FbVarScreeninfo,
    fix: FbFixScreeninfo,
    map: *mut u8,
    front: usize,
}

// The RGB666 panel is fed by a 32-bit XRGB8888 framebuffer.
fn front_page(v:&FbVarScreeninfo, f:&FbFixScreeninfo)->Option<usize> {
    let bytes = canvas::PIXEL_BYTES as u32;
    if (v.xres,v.yres)!=(W as u32,H as u32) || v.xres_virtual!=v.xres ||
        v.yres_virtual!=2*v.yres || v.xoffset!=0 || ![0,v.yres].contains(&v.yoffset) ||
        v.bits_per_pixel!=32 || (v.red.offset,v.green.offset,v.blue.offset)!=(16,8,0) ||
        (v.red.length,v.green.length,v.blue.length)!=(8,8,8) ||
        (v.red.msb_right | v.green.msb_right | v.blue.msb_right) != 0 || v.transp.length != 0 ||
        f.line_length!=bytes*v.xres ||
        f.line_length.checked_mul(2*v.yres)?>f.smem_len { return None; }
    Some((v.yoffset/v.yres) as usize)
}

#[test]
fn real_front_and_invalid_geometry(){
    let mut v=FbVarScreeninfo::default();
    let mut f=FbFixScreeninfo::default();
    v.xres=480;v.yres=720;v.xres_virtual=480;v.yres_virtual=1440;
    v.bits_per_pixel=32;v.red.offset=16;v.green.offset=8;
    v.red.length=8;v.green.length=8;v.blue.length=8;
    f.line_length=1920;f.smem_len=f.line_length*1440;
    let mut wrong=v;
    wrong.bits_per_pixel=16;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.xres_virtual+=1;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.yres_virtual+=1;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.green.length=7;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;wrong.transp.length=8;
    assert_eq!(front_page(&wrong,&f),None);
    wrong=v;
    std::mem::swap(&mut wrong.red,&mut wrong.blue);
    assert_eq!(front_page(&wrong,&f),None);
    let mut bad=f;
    bad.line_length+=4;bad.smem_len=bad.line_length*1440;
    assert_eq!(front_page(&v,&bad),None);
    assert_eq!(front_page(&v,&f),Some(0));
    v.yoffset=720;assert_eq!(front_page(&v,&f),Some(1));
    v.yoffset=719;assert_eq!(front_page(&v,&f),None);
    v.yoffset=0;f.smem_len-=1;assert_eq!(front_page(&v,&f),None);
    f.line_length=u32::MAX-3;assert_eq!(front_page(&v,&f),None);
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
            if libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut var) < 0
                || libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut fix) < 0
            {
                libc::close(fd);
                return None;
            }
            let Some(front)=front_page(&var,&fix) else {libc::close(fd);return None;};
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
            libc::ioctl(fd, FBIOBLANK as _, FB_BLANK_UNBLANK);
            Some(Fb {
                panel: panel_power::Panel::default(),
                fd,
                var,
                fix,
                map: map as *mut u8,
                front,
            })
        }
    }

    fn wake_display(&mut self, display: &mut display_policy::Display, brightness: i32) {
        let ok = self.panel.resume(self.fd);
        if ok {
            self.sync_front();
            display.wake();
            set_backlight_percent(brightness);
        }
        ui_diag(&format!(
            "wake ok={ok} lit={} panel={}",
            display.lit,
            self.panel.mode_name()
        ));
    }

    fn frame(&self, buf: usize) -> *mut Pixel {
        unsafe {
            self.map
                .add(buf * self.fix.line_length as usize * self.var.yres as usize)
                as *mut Pixel
        }
    }

    fn flip(&mut self, buf: usize) -> bool {
        let mut request=self.var;
        request.yoffset = buf as u32 * request.yres;
        let ok = unsafe { libc::ioctl(self.fd, FBIOPAN_DISPLAY as _, &mut request) >= 0 };
        if ok {
            self.front = buf;
            self.var.yoffset = buf as u32 * self.var.yres;
        } else {
            self.sync_front();
        }
        ok
    }

    fn sync_front(&mut self) {
        let mut current=self.var;
        if unsafe{libc::ioctl(self.fd,FBIOGET_VSCREENINFO as _,&mut current)}>=0 {
            if let Some(front)=front_page(&current,&self.fix){
                self.var=current;
                self.front=front;
            }
        }
    }

    fn stride(&self) -> usize {
        self.fix.line_length as usize / canvas::PIXEL_BYTES
    }

    // 双缓冲由 `front` 索引保证同一时刻只有 UI 线程写 back 缓冲；fb0 的
    // mmap 生命周期覆盖整个 Fb，调用方不会跨 flip 持有这个切片。
    #[allow(clippy::mut_from_ref)]
    fn buf_mut(&self, buf: usize) -> &mut [Pixel] {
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

mod startup;
mod boot_logo;

// ---- library -------------------------------------------------------------

mod card_scan;

// Temporary per scan/load. Limit the directory even for cards with mostly
// unique metadata. Clearing only affects future sharing, never a live label.
#[derive(Default)]
struct TrackLabels(std::collections::HashSet<Arc<str>>);

impl TrackLabels {
    fn share(&mut self, track: &mut Track) {
        for value in [&mut track.ext, &mut track.artist, &mut track.album, &mut track.album_artist] {
            if let Some(shared) = self.0.get(value.as_ref()) {
                *value = Arc::clone(shared);
            } else {
                // At most 4096 hash buckets (about 36 KiB on the device).
                if self.0.len() >= 3584 {
                    self.0.clear();
                }
                self.0.insert(Arc::clone(value));
            }
        }
    }
}

fn scan_tracks(root: &str) -> (Vec<Track>, bool) {
    scan_with(root,&shell::selection::Scan::default())
}
fn scan_with(root:&str,job:&shell::selection::Scan)->(Vec<Track>,bool){
    let Some(mut files) = card_scan::collect_in(Path::new(root),job) else {return (Vec::new(),false)};
    job.total.store(files.iter().filter(|(_,cue,_)|!*cue).count(),Ordering::Relaxed);
    let root_readable = true;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    // 先展开 CUE：一个整轨文件按时间拆成多条虚拟曲目，原整轨不再单独出现。
    let mut consumed: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut out: Vec<Track> = Vec::new();
    for (p, is_cue,_) in &files {
        if job.cancelled(){return (Vec::new(),false)}
        if !*is_cue {
            continue;
        }
        let Some(sheet) = crate::cue::parse(p) else {
            continue;
        };
        let Some(audio) = sheet.resolve_audio(p) else {
            continue;
        };
        // Resolve the spelling actually returned by the card (FAT ignores case).
        // A cue must refer to an audio file in this scan, including ignore rules.
        let Some(audio)=card_scan::indexed_path(Path::new(root), &files, &audio) else {continue};
        if !consumed.insert(audio.clone()){continue}
        let path = audio.to_string_lossy().to_string();
        for (k, t) in sheet.tracks.into_iter().enumerate() {
            // 有些 CUE 不写 TITLE，退化成“第 N 轨”，避免整张专辑一堆同名文件。
            let title = if t.title.trim().is_empty() {
                format!("第{}轨", k + 1)
            } else {
                t.title
            };
            let mut tr=Track::from_cue(
                &path,
                &title,
                &t.artist,
                t.start_ms,
                t.end_ms,
            );
            tr.album=sheet.album.as_str().into();tr.album_artist=sheet.album_artist.as_str().into();tr.number=(k+1)as u16;
            out.push(tr);
        }
    }
    scan_yield(job);
    let mut tags=metadata::load_with_yield(metadata::CACHE,||scan_yield(job));
    let mut misses=0;
    let mut keys=std::collections::HashSet::new();
    for (idx,(p,is_cue,stamp)) in files.into_iter().enumerate() {
        if idx%32==0 {scan_yield(job);}
        if job.cancelled(){return (Vec::new(),false)}
        if is_cue{continue}
        let path=p.to_string_lossy();
        let key=metadata::hash(&path);
        keys.insert(key);
        if job.full || tags.get(&key).is_none_or(|v|v.0!=stamp){
            tags.remove(&key);
            if let Some(t)=metadata::read(&path){tags.insert(key,(stamp,t));}
            misses+=1;
            job.refreshed.store(misses,Ordering::Relaxed);
            if misses%64==0 {std::thread::sleep(Duration::from_millis(4))}
        }
        if !consumed.contains(&p){out.push(Track::from_path(&path));}
        job.done.fetch_add(1,Ordering::Relaxed);
    }
    scan_yield(job);
    let old=tags.len();
    if job.cancelled(){return (Vec::new(),false)}
    if job.folders.is_empty(){tags.retain(|k,_|keys.contains(k));}
    if root_readable && !keys.is_empty() && (misses!=0||old!=tags.len()) && root==MUSIC_ROOT && mounted_at(MOUNT_POINT){
        if let Err(e)=metadata::save(metadata::CACHE,&tags){eprintln!("tag cache: {e}")}
    }
    drop(keys);
    drop(consumed);
    let mut tagged=0;
    let mut labels = TrackLabels::default();
    for (idx,tr) in out.iter_mut().enumerate() {
        if idx%64==0 {scan_yield(job);}
        if job.cancelled(){return (Vec::new(),false)}
        if let Some((_,t))=tags.get(&metadata::hash(&tr.path)){tr.apply_tags(t)}
        labels.share(tr);
        if !tr.album.is_empty(){tagged+=1}
    }
    drop(labels);
    drop(tags);
    eprintln!("tags: {} tracks, {} with album, {} refreshed",out.len(),tagged,misses);
    // 同一文件的多个分轨按起点排列，整体再按路径排序，保持列表稳定。
    out.sort_by(|a, b| a.path.cmp(&b.path).then(a.start_ms.cmp(&b.start_ms)));
    (out, root_readable)
}

// Old compact queues store positions in library.txt. Match both path and
// CUE offset before publishing a new ordering, so removing sidecars cannot
// move resume/queue entries onto unrelated tracks.
fn remap_snapshot(text:&mut String, old:&[Track], new:&[Track]){
    if old.is_empty() || new.is_empty() || (old.len()==new.len() &&
        old.iter().zip(new).all(|(a,b)|a.path==b.path && a.start_ms==b.start_ms)){return}
    let idx=|s:&str|->Option<usize>{
        let t=old.get(s.parse::<usize>().ok()?)?;
        new.binary_search_by(|v|v.path.cmp(&t.path).then(v.start_ms.cmp(&t.start_ms))).ok()
    };
    let mut out=String::with_capacity(text.len());
    for line in text.lines(){
        match line.split_once('='){
            Some((key @ ("cur"|"sel"),s))=>{
                if let Some(i)=idx(s){out.push_str(&format!("{key}={i}\n"))}
            }
            Some(("qidx",s))=>{
                out.push_str("qidx=");
                let mut first=true;
                for n in s.split(',').filter_map(idx){
                    if !first{out.push(',')}
                    first=false;
                    out.push_str(&n.to_string());
                }
                out.push('\n');
            }
            _=>{out.push_str(line);out.push('\n')}
        }
    }
    *text=out;
}

#[test]
fn sidecars_never_shift_resume_or_cue_queue(){
    let old=[Track::from_path("/._one.flac"),Track::from_cue("/one.flac","one","",0,3000),
        Track::from_cue("/one.flac","two","",3000,0)];
    let mut s="v1\ncur=2\nsel=1\npos=6\nqidx=2,0,1\n".to_owned();
    remap_snapshot(&mut s,&old,&old[1..]);
    assert_eq!(s,"v1\ncur=1\nsel=0\npos=6\nqidx=1,0\n");
}

const DB_PATH: &str = "/usr/data/r3dev/library.txt";
const CARD_HEAD: &str = "#r3card ";

/// 卡片指纹：已用字节。FAT 根目录 mtime 在本机恒为 0，退出比对；驱动返回的
/// 空闲簇会有一个簇的抖动，所以比较时容忍 64 KB。抓不到就返回 None（按未知
/// 处理，照旧扫描）。
fn card_fingerprint(root: &str) -> Option<u64> {
    let path = CString::new(root).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(path.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let used = (st.f_blocks as u64).saturating_sub(st.f_bfree as u64)
        .saturating_mul(st.f_bsize as u64);
    // Cache writes must not trigger a full library walk on every boot.
    let covers = if root == MUSIC_ROOT { cover::cache::allocated() } else { 0 };
    Some(used.saturating_sub(covers))
}

fn fingerprint_same(saved: u64, now: u64) -> bool {
    saved.abs_diff(now) <= 64 * 1024
}

fn cached_fingerprint(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with(CARD_HEAD))?;
    line[CARD_HEAD.len()..].split_whitespace().next()?.parse().ok()
}

/// Path list from the last scan. Returns empty when the file is missing or
/// was written for another root.
fn parse_cached(root: &str, s: &str, t0: Instant) -> Vec<Track> {
    let mut lines = s.lines();
    let head = lines.next().unwrap_or("");
    let Some(saved_root)=head.strip_prefix("#r3lib ") else{return Vec::new()};
    // A MUSIC-only cache is still the identity map for the old queue. It is
    // never used as a scan boundary. Other custom roots remain isolated.
    if saved_root != root && !(root==MUSIC_ROOT && saved_root==LEGACY_MUSIC_ROOT) {
        return Vec::new();
    }
    let mut labels = TrackLabels::default();
    let tracks: Vec<Track> = lines
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.split('\t');
            let p = it.next().unwrap_or("");
            let mut tr=match (it.next(), it.next(), it.next(), it.next()) {
                (Some(t), Some(a), Some(s), Some(e)) => Track::from_cue(
                    p,
                    t,
                    a,
                    s.parse().unwrap_or(0),
                    e.parse().unwrap_or(0),
                ),
                _ => Track::from_path(p),
            };
            if let Some(album)=it.next(){
                tr.album=album.into();tr.album_artist=it.next().unwrap_or("").into();
                tr.number=it.next().and_then(|s|s.parse().ok()).unwrap_or(0);
                tr.disc=it.next().and_then(|s|s.parse().ok()).unwrap_or(0);
                tr.seconds=it.next().and_then(|s|s.parse().ok()).unwrap_or(0);
            }
            labels.share(&mut tr);
            tr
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

// Only the device binary owns the TF database parser. The preview renderer
// compiles the same LibraryApp tests without that device-specific entry point.
#[test]
#[ignore = "requires the 5015-track stable fixture"]
fn view_cache_matches_uncached_fixture_across_queries_orders_and_scopes() {
    let data = std::fs::read_to_string("../out/qa-ux-20261213/fixtures/library.r85-stable.txt").unwrap();
    shell::check_fixture_views(Arc::new(parse_cached(MUSIC_ROOT, &data, Instant::now())));
}

#[test]
fn cached_tracks_share_labels_without_merging_cue_identity_or_altering_text() {
    let library = concat!(
        "#r3lib /sd\n",
        "/sd/disc.flac\t 一 \t 歌手 \t0\t4200\t专辑\t歌手\t1\t2\t4\n",
        "/sd/disc.flac\t二\t歌手\t4200\t0\t专辑\t歌手\t2\t2\t5\n",
        "/sd/歌手 - 三.FlAc\n",
    );
    let tracks = parse_cached("/sd", library, Instant::now());
    assert_eq!(tracks.len(), 3);
    let (a, b, c) = (&tracks[0], &tracks[1], &tracks[2]);
    assert_eq!(a.path, b.path);
    assert_eq!((a.start_ms, a.end_ms, b.start_ms, b.end_ms), (0, 4200, 4200, 0));
    assert_eq!((&*a.title, &*b.title, &*c.title), ("一", "二", "三"));
    assert_eq!((&*a.artist, &*a.ext, &*a.album), ("歌手", "FLAC", "专辑"));
    assert!(Arc::ptr_eq(&a.ext, &c.ext));
    assert!(Arc::ptr_eq(&a.album, &b.album));
    assert!(Arc::ptr_eq(&a.artist, &b.album_artist));
    assert!(Arc::ptr_eq(&a.artist, &c.artist));
    assert_eq!(Arc::strong_count(&a.ext), 3); // No retained interning table.
    assert!(c == &Track::from_path(&c.path));
}

fn track_needs_cached_metadata(t: &Track) -> bool {
    let from_path = Track::from_path(&t.path);
    t.start_ms > 0
        || t.end_ms > 0
        || !t.album.is_empty() || !t.album_artist.is_empty() || t.seconds!=0 || t.number!=0 || t.disc!=0
        || t.title != from_path.title
        || t.artist != from_path.artist
}

fn save_cached(root: &str, tracks: &[Track]) {
    let t0 = Instant::now();
    let mut s = String::with_capacity(tracks.len() * 72 + 64);
    s.push_str("#r3lib ");
    s.push_str(root);
    s.push('\n');
    if let Some(used) = card_fingerprint(root) {
        s.push_str(&format!("{CARD_HEAD}{used}\n"));
    }
    for t in tracks {
        // start=end=0 也可能是 CUE 的第一轨或未知终点轨；仅按时间判断会
        // 丢掉其标题/艺术家，导致下次扫描判 changed 并清空全部行/封面缓存。
        // 普通整轨仍写兼容的一行路径，附加标签列兼容旧版路径与五列读取。
        if track_needs_cached_metadata(t) {
            // CUE/特殊命名元数据需要把标题、艺术家与起止时间一起存下来。
            s.push_str(&t.path);
            s.push('\t');
            s.push_str(&t.title.replace(['\t','\r','\n']," "));
            s.push('\t');
            s.push_str(&t.artist.replace(['\t','\r','\n']," "));
            s.push('\t');
            s.push_str(&t.start_ms.to_string());
            s.push('\t');
            s.push_str(&t.end_ms.to_string());
            // CUE 引号内的制表符/换行会破坏 TSV 列对齐，和标题、艺术家一样
            // 在写入缓存前替换成空格，否则重启后编号/时长/专辑字段错位。
            let album = t.album.replace(['\t', '\r', '\n'], " ");
            let album_artist = t.album_artist.replace(['\t', '\r', '\n'], " ");
            s.push_str(&format!("\t{}\t{}\t{}\t{}\t{}", album, album_artist, t.number, t.disc, t.seconds));
            s.push('\n');
        } else {
            s.push_str(&t.path);
            s.push('\n');
        }
    }
    if let Err(e) = shell::writer::replace(DB_PATH, &s) {
        eprintln!("library write failed: {e}");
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

struct ScanResult {
    root: String,
    mounted: bool,
    root_readable: bool,
    tracks: Arc<Vec<Track>>,
    epoch: u64,
}

// Reconcile with the exact immutable library used when the worker started.
// A typical boot rescan finds no edits. Compare and drop its thousands of
// duplicate strings on that worker, never in the first frame after a swipe.
fn share_scan(fresh: Vec<Track>, baseline: &Arc<Vec<Track>>) -> Arc<Vec<Track>> {
    if fresh.as_slice() == baseline.as_slice() {
        Arc::clone(baseline)
    } else {
        Arc::new(fresh)
    }
}

fn scan_changed(result: &Arc<Vec<Track>>, live: &Arc<Vec<Track>>) -> bool {
    // A different library can have been installed while the worker was
    // running. Never rely only on equality with the old baseline.
    !Arc::ptr_eq(result, live) && result.as_slice() != live.as_slice()
}

#[test]
fn unchanged_scan_shares_storage_but_a_new_live_library_is_compared_again() {
    let original = Arc::new(vec![Track::from_path("/aa.flac"), Track::from_path("/bb.flac")]);
    let same = share_scan(original.as_ref().clone(), &original);
    assert!(Arc::ptr_eq(&original, &same));
    assert!(!scan_changed(&same, &original));
    let mut edited = original.as_ref().clone();
    edited[1].album = "新专辑".into();
    let changed = share_scan(edited, &original);
    assert!(!Arc::ptr_eq(&changed, &original));
    assert!(scan_changed(&changed, &original));
    assert!(scan_changed(&same, &changed));
    let again = share_scan(changed.as_ref().clone(), &original);
    assert!(!scan_changed(&again, &changed));
    let empty = share_scan(Vec::new(), &original);
    assert!(scan_changed(&empty, &same));
}

#[derive(Clone, Copy)]
struct CardState {
    mounted: bool,
    present: bool,
    mount_attempt: bool,
    /// 挂载后的只读原因，未挂载为 None。
    ro: Option<system::mounts::ReadOnly>,
}

/// Periodic card checks must not create a new thread in the middle of a
/// gesture. A single bounded request slot keeps the UI non-blocking, even
/// when checking /proc/mounts or the SD slot takes seconds. Actual card
/// changes still go through the existing epoch, mount and removal logic.
fn monitor_card(states: Arc<crate::ui_sync::UiSlot<CardState>>, probe: fn() -> CardState)
    -> crate::ui_sync::UiSender<()> {
    let (request, rx) = crate::ui_sync::channel(1);
    let worker = std::thread::Builder::new().name("r3-card".into()).spawn(move || {
        background_priority();
        while rx.recv().is_ok() {
            states.put(probe());
        }
    });
    if let Err(err)=worker { eprintln!("card monitor unavailable: {err}"); }
    request
}
fn card_sample() -> CardState {
    // 这个函数只跑在 r3-card 线程上：一次读取同时得到挂载、在位与只读原因，
    // 状态变化在后台线程里落盘，UI 线程只消费结果。
    let table = read_mounts();
    let mut present = card_present();
    // The kernel can retain the old vfat mount after the block device
    // disappears. Retry on the same worker until it is gone. A latch reset
    // by a later sample misses unplug -> remount -> unplug between checks.
    if let Some(entry) = table.card() {
        if !present || same_card_device(entry) != Some(true) {
            // Deliver a removal even if the new card was inserted before
            // this poll. The next sample can mount it with a fresh epoch.
            present = false;
            unmount_removed_card(entry);
        }
    }
    let state = CardState {
        mounted: present && table.card().is_some(),
        present,
        mount_attempt: false,
        ro: if present { card_ro(&table) } else { None },
    };
    report_card(state.mounted, state.present, state.ro);
    state
}
#[test]
fn idle_card_monitor_reuses_the_same_worker_without_polling() {
    use std::sync::atomic::{AtomicUsize,Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    fn sample()->CardState {
        let n=COUNT.fetch_add(1,Ordering::Relaxed);
        CardState{mounted:n>0,present:true,mount_attempt:false,ro:None}
    }
    let states = Arc::new(crate::ui_sync::UiSlot::<CardState>::new());
    let request=monitor_card(Arc::clone(&states),sample);
    assert!(states.try_take().is_none());
    for mounted in [false,true,true] {
        request.try_send(()).unwrap();
        let mut got = None;
        for _ in 0..200 {
            if let Some(state) = states.try_take() { got = Some(state); break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        let state = got.expect("card state");
        assert!(state.present && !state.mount_attempt);
        assert_eq!(state.mounted,mounted);
    }
    drop(request);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(COUNT.load(Ordering::Relaxed),3);
}

/// Scan the card off the UI thread. Waits for the card at boot and retries
/// while it is still empty, so the UI never blocks on the filesystem.
// Leave untouched folders (and root-level songs) in the library. This merge
// runs off the UI thread and retains the exact CUE offsets used for remapping.
fn merge_scoped(root:&Path,job:&shell::selection::Scan,tracks:&mut Vec<Track>,previous:&[Track]) {
    if job.folders.is_empty(){return}
    tracks.extend(previous.iter().filter(|t|{
        Path::new(&t.path).strip_prefix(root).is_ok_and(|r|!job.within(r))
    }).cloned());
    tracks.sort_by(|a,b|a.path.cmp(&b.path).then(a.start_ms.cmp(&b.start_ms)));
}
fn spawn_scan(root: String, tx: std::sync::mpsc::Sender<ScanResult>, epoch: u64,
              job:Arc<shell::selection::Scan>,previous:Arc<Vec<Track>>,
              cache_fingerprint:Option<u64>) {
    std::thread::spawn(move || {
        background_priority();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut mounted = mounted_at(MOUNT_POINT) || try_mount_card();
        // 卡片没变就不走全卡：用上次的路径列表直接发布。只在开机首次扫描、
        // 且没有目录选择/强制重建时生效；指纹缺失或抓不到一律照旧扫描。
        let unchanged=|root:&str|->bool{
            cache_fingerprint.is_some()
                && job.folders.is_empty() && !job.full
                && !job.cancelled()
                && card_fingerprint(root).zip(cache_fingerprint)
                    .is_some_and(|(now, saved)| fingerprint_same(saved, now))
        };
        let mut skipped = mounted && unchanged(&root);
        let (mut tracks, mut root_readable) = if skipped {
            (Vec::new(), true)
        } else if mounted {
            scan_with(&root,&job)
        } else {
            (Vec::new(), false)
        };
        while !job.cancelled() && !mounted && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(600));
            mounted = mounted_at(MOUNT_POINT) || try_mount_card();
            if mounted {
                skipped = unchanged(&root);
                if skipped {
                    root_readable = true;
                } else {
                    (tracks, root_readable) = scan_with(&root, &job);
                }
            }
        }
        if root_readable && !skipped && !job.cancelled(){
            merge_scoped(Path::new(&root),&job,&mut tracks,&previous);
        }
        mounted = mounted_at(MOUNT_POINT);
        if !mounted || job.cancelled(){tracks.clear();root_readable=false;skipped=false;}
        let tracks = if skipped { previous.clone() } else { share_scan(tracks, &previous) };
        if skipped {
            eprintln!("library scan skipped: card fingerprint unchanged ({} tracks)", tracks.len());
        }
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
    table_mounted(&read_mounts(), mp)
}

/// 一次 `/proc/mounts` 读取。解析与角色判定都在 `system::mounts`，这里只做 I/O。
fn read_mounts() -> system::mounts::Table {
    system::mounts::parse(&std::fs::read_to_string("/proc/mounts").unwrap_or_default())
}

fn table_mounted(table: &system::mounts::Table, point: &str) -> bool {
    if point == MOUNT_POINT {
        return table.card().is_some_and(|entry| same_card_device(entry) == Some(true));
    }
    let want = std::fs::canonicalize(point).unwrap_or_else(|_| PathBuf::from(point));
    table.entries.iter().any(|e| Path::new(&e.point) == want.as_path())
}

/// 卡的只读原因。`guarded` 来自本机卡标识，必须与内核只读分开说：前者是
/// 我们主动保护，后者多半是文件系统自己出错，两者对用户的含义完全不同。
fn card_ro(table: &system::mounts::Table) -> Option<system::mounts::ReadOnly> {
    let dev = table.card()?.dev.rsplit('/').next().unwrap_or_default().to_string();
    table.ro_reason(system::mounts::Role::Card, shell::card_guard::read_only(&dev))
}

/// 上一次上报过的卡状态。2 秒采样一次，只有状态变化才写事件和日志。
static CARD_EDGE: std::sync::Mutex<Option<(bool, bool, u8)>> = std::sync::Mutex::new(None);

fn ro_code(ro: Option<system::mounts::ReadOnly>) -> u8 {
    use system::mounts::ReadOnly;
    match ro {
        None => 0,
        Some(ReadOnly::Writable) => 1,
        Some(ReadOnly::Guarded) => 2,
        Some(ReadOnly::Kernel) => 3,
    }
}

fn report_card(mounted: bool, present: bool, ro: Option<system::mounts::ReadOnly>) {
    if !card_edge(mounted, present, ro) { return; }
    use system::event::{report, Kind};
    use system::mounts::ReadOnly;
    let at = monotonic_us() / 1000;
    match (mounted, ro) {
        (true, Some(ReadOnly::Guarded)) =>
            { report(at, Kind::Mount, "card_ro_guarded", "TF 卡只读 · 已主动保护"); }
        (true, Some(ReadOnly::Kernel)) =>
            { report(at, Kind::Mount, "card_ro_kernel", "TF 卡只读 · 内核报告"); }
        (true, _) => { report(at, Kind::Mount, "card_ok", "TF 卡已挂载"); }
        // 卡在位却没挂上，是很短的开机窗口，不能当故障报：真正的挂载失败由
        // 那次挂载尝试自己上报（见 attempt_mount_card）。
        (false, _) if present => {}
        (false, _) => { report(at, Kind::Mount, "card_absent", "未检测到 TF 卡"); }
    }
}

/// 采样是 2 秒一次，只有状态真的变了才让它变成一条事件。
fn card_edge(mounted: bool, present: bool, ro: Option<system::mounts::ReadOnly>) -> bool {
    let state = (mounted, present, ro_code(ro));
    let mut last = CARD_EDGE.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(state) { return false; }
    *last = Some(state);
    true
}

#[test]
fn repeated_card_samples_do_not_repeat_the_event() {
    assert!(card_edge(true, true, None));
    assert!(!card_edge(true, true, None));
    // 只读原因变了就是新事件：主动保护与内核只读必须分开。
    assert!(card_edge(true, true, Some(system::mounts::ReadOnly::Kernel)));
    assert!(!card_edge(true, true, Some(system::mounts::ReadOnly::Kernel)));
    assert!(card_edge(true, true, Some(system::mounts::ReadOnly::Guarded)));
    // 卡在位但掉挂载也是一次变化。
    assert!(card_edge(false, true, None));
    assert!(!card_edge(false, true, None));
}

#[test]
fn card_read_only_reason_comes_from_the_mount_table() {
    // 宿主上没有 card-guard-v1，没被主动保护时只读就只能来自内核。
    let ro = system::mounts::parse("/dev/mmcblk0p1 /data/mnt/sd_0 vfat ro 0 0\n");
    assert_eq!(card_ro(&ro), Some(system::mounts::ReadOnly::Kernel));
    let rw = system::mounts::parse("/dev/mmcblk0p1 /data/mnt/sd_0 vfat rw 0 0\n");
    assert_eq!(card_ro(&rw), Some(system::mounts::ReadOnly::Writable));
    assert_eq!(card_ro(&system::mounts::parse("")), None);
}

/// 扫描失败只在首次出现时报一次：卡停在坏状态时重扫很频繁。
static SCAN_ERROR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 挂载成功但读不出曲库，通常是文件系统或目录枚举出错，必须让用户看到。
fn report_scan_error(mounted: bool, root_readable: bool, root: &str) {
    if !(mounted && !root_readable) {
        SCAN_ERROR.store(false, Ordering::Relaxed);
        return;
    }
    if SCAN_ERROR.swap(true, Ordering::Relaxed) { return; }
    system::event::report(
        monotonic_us() / 1000,
        system::event::Kind::Mount,
        "fs_error",
        format!("曲库无法读取 · {root}"),
    );
}

#[test]
fn only_a_mounted_but_unreadable_card_is_a_filesystem_error() {
    report_scan_error(true, true, MOUNT_POINT);
    assert!(!SCAN_ERROR.load(Ordering::Relaxed));
    report_scan_error(false, false, MOUNT_POINT);
    assert!(!SCAN_ERROR.load(Ordering::Relaxed));
    report_scan_error(true, false, MOUNT_POINT);
    assert!(SCAN_ERROR.load(Ordering::Relaxed));
    // 同一次故障里重扫不重复上报。
    report_scan_error(true, false, MOUNT_POINT);
    assert!(SCAN_ERROR.load(Ordering::Relaxed));
    // 恢复之后再次出错仍要报。
    report_scan_error(true, true, MOUNT_POINT);
    assert!(!SCAN_ERROR.load(Ordering::Relaxed));
}

fn block_present(name: &str) -> bool {
    Path::new(&format!("/sys/class/block/{}", name)).exists()
}

fn card_present() -> bool {
    CARD_BLOCKS.iter().any(|n| block_present(n))
}

// Device names are reused immediately. A stale mount may still say
// mmcblk0p1 while it points to 179:1 and the new partition is 179:17.
fn same_card_device(entry: &system::mounts::Entry) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    let name = entry.dev.rsplit('/').next()?;
    if !CARD_BLOCKS.contains(&name) || !block_present(name) { return None }
    let node = std::fs::metadata(&entry.dev).ok()?.rdev();
    let mounted = std::fs::metadata(&entry.point).ok()?.dev();
    if node == 0 || mounted == 0 { return None }
    Some(node == mounted)
}

fn try_mount_card() -> bool {
    let table = read_mounts();
    if table.entries.iter().any(|e| system::mounts::CARD_POINTS.contains(&e.point.as_str()))
        || std::env::var_os("R3_NO_MOUNT").is_some() {
        return table_mounted(&table, MOUNT_POINT);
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
            let mut mount=std::process::Command::new("/bin/mount");
            if shell::card_guard::read_only(name){
                eprintln!("card guard: mounting {dev} read-only");
                mount.args(["-o","ro"]);
            }
            let ok = mount.args(["-t", fstype, &dev, MOUNT_POINT])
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

/// UI 发现卡在位却没挂上时发起的那次尝试。只有这里失败才算“挂载失败”，
/// 开机时卡还没挂上的那一小段窗口不算。
fn attempt_mount_card() -> CardState {
    let ok = try_mount_card();
    let ro = if ok { card_ro(&read_mounts()) } else { None };
    if !ok {
        system::event::report(
            monotonic_us() / 1000,
            system::event::Kind::Mount,
            "mount_fail",
            "TF 卡挂载失败",
        );
    }
    CardState { mounted: ok, present: true, mount_attempt: true, ro }
}

fn removed_tf(entry: &system::mounts::Entry, partitions: &str) -> bool {
    let name = entry.dev.rsplit('/').next().unwrap_or_default();
    entry.role == system::mounts::Role::Card && CARD_BLOCKS.contains(&name)
        && partitions.split_whitespace().next() == Some("major")
        && !partitions.lines().any(|s| s.split_whitespace().nth(3)
            .is_some_and(|n| CARD_BLOCKS.contains(&n)))
}

fn unmount_removed_card(entry: &system::mounts::Entry) {
    if std::env::var_os("R3_NO_MOUNT").is_some() { return }
    let Ok(parts) = std::fs::read_to_string("/proc/partitions") else { return };
    let stale = || match same_card_device(entry) {
        Some(same) => !same,
        None => removed_tf(entry, &parts) && !card_present(),
    };
    if !stale() { return }
    // Use the actual mount point, not the /data symlink. Never detach
    // another filesystem that has since appeared at the same location.
    let table = read_mounts();
    let mut at = table.entries.iter().filter(|e| e.point == entry.point);
    if at.next() != Some(entry) || at.next().is_some() || !stale() { return }
    let Ok(point) = CString::new(entry.point.as_str()) else { return };
    if unsafe { libc::umount2(point.as_ptr(), libc::MNT_DETACH | libc::UMOUNT_NOFOLLOW) } != 0 {
        eprintln!("TF detach: {}", std::io::Error::last_os_error());
    }
}

#[test]
fn remove_only_stale_tf_mounts_and_retry_each_absent_sample() {
    let parts = "major minor  #blocks  name\n 31 0 4096 mtdblock0\n";
    for path in system::mounts::CARD_POINTS {
        let table = system::mounts::parse(&format!("/dev/mmcblk0p1 {path} vfat rw 0 0\n"));
        let entry = table.card().unwrap();
        assert!(removed_tf(entry, parts));
        assert!(!removed_tf(entry, ""));
        assert!(!removed_tf(entry, &format!("{parts}179 0 8192 mmcblk0\n")));
        assert!(!removed_tf(entry, &format!("{parts}179 9 8192 mmcblk1p1\n")));
        assert!(removed_tf(entry, parts));
    }
    for dev in ["/dev/sda1", "/dev/mmcblk0p2"] {
        let table = system::mounts::parse(&format!("{dev} /usr/data/mnt/sd_0 vfat rw 0 0\n"));
        assert!(!removed_tf(&table.entries[0], parts));
    }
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

fn local_date(zone:i32) -> Option<(String, String)> {
    let utc=shell::timepiece::unix();
    (utc>=0).then(||shell::timepiece::labels(zone,utc))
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

#[derive(Clone, Default)]
struct BatterySample {
    bus:shell::board::Bus,
    plugged: bool,
    capacity: i32,
    charging: bool,
    usb_dac: bool,
    voltage_mv: i32,
    temp_c: i32,
    /// 这一轮之后充电上限是否在生效。由 `system::charge` 判定，UI 只读结论。
    limited: bool,
    /// Type-C 协商读数。电池页展示用，事件里也带这一行。
    pd_line: String,
    pd_ok: bool,
}

// Only one outstanding sample. The UI never waits for statfs, network commands
// or a lock held by a network operation.
#[derive(Default)]
struct DetailSample {
    card: Option<(u64, u64)>,
    data: Option<(u64, u64)>,
    wifi_up: bool,
    ip: String,
    ssid: String,
    aps: Vec<WifiAp>,
    wifi_scanning: bool,
    uptime: Option<String>,
}

impl DetailSample {
    fn read(net: &Mutex<NetState>, slow: bool) -> Self {
        let op = read_trim("/sys/class/net/wlan0/operstate").unwrap_or_default();
        let wifi_up = matches!(op.as_str(), "up" | "unknown" | "dormant");
        let mut sample = Self {
            card: fs_usage(MOUNT_POINT).filter(|&(_, total)| total > 0),
            data: fs_usage("/usr/data").filter(|&(_, total)| total > 0),
            wifi_up,
            ip: if wifi_up { wifi_ip().unwrap_or_default() } else { String::new() },
            ..Self::default()
        };
        if slow {
            sample.uptime = std::fs::read_to_string("/proc/uptime").ok()
                .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
                .map(|sec| fmt_uptime(sec as u64));
        }
        let n = net.lock().unwrap_or_else(|e| e.into_inner());
        sample.aps = n.wifi_aps.clone();
        for ap in &mut sample.aps {
            if let Some((id, _)) = n.wifi_saved.iter().find(|(_, s)| *s == ap.ssid) {
                ap.saved = true;
                ap.saved_id = id.clone();
            }
        }
        sample.wifi_scanning = n.wifi_scanning;
        sample.ssid = n.wifi_ssid.clone();
        drop(n);
        sample.aps.sort_by(|a, b| b.signal.cmp(&a.signal));
        sample
    }

    fn apply(self, d: &mut shell::Device) -> bool {
        let mut changed = false;
        if let Some((used, total)) = self.card {
            changed |= update_sample(&mut d.card_used, used);
            changed |= update_sample(&mut d.card_total, total);
        }
        if let Some((used, total)) = self.data {
            changed |= update_sample(&mut d.data_used, used);
            changed |= update_sample(&mut d.data_total, total);
        }
        if let Some(uptime) = self.uptime {
            changed |= update_sample(&mut d.uptime, uptime);
        }
        if !d.wifi_busy {
            changed |= update_sample(&mut d.wifi_up, self.wifi_up);
            changed |= update_sample(&mut d.wifi_ip, self.ip);
            let ssid = if self.wifi_up { self.ssid } else { String::new() };
            changed |= update_sample(&mut d.wifi_ssid, ssid);
        }
        changed |= update_sample(&mut d.wifi_aps, self.aps);
        changed |= update_sample(&mut d.wifi_scanning, self.wifi_scanning);
        changed
    }
}

// Polling a battery reading must not clone every Wi-Fi/BT device and
// string on the UI thread. Always apply all fields even after a change.
fn update_sample<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value { return false; }
    *slot = value;
    true
}

#[test]
fn detail_sample_reports_only_display_changes_and_preserves_busy_wifi() {
    let mut sh = Shell::new();
    let d = &mut sh.device;
    d.wifi_busy = true;
    d.wifi_ssid = "pending".into();
    let update = || DetailSample {
        card: Some((17, 31)), data: Some((41, 62)), wifi_scanning: true,
        wifi_up: true, ssid: "connected".into(), ip: "local".into(),
        ..DetailSample::default()
    };
    assert!(update().apply(d));
    assert_eq!((d.card_used, d.card_total, d.data_used, d.data_total), (17, 31, 41, 62));
    assert_eq!(d.wifi_ssid, "pending");
    assert!(d.wifi_scanning);
    assert!(!update().apply(d));
    d.wifi_busy = false;
    assert!(update().apply(d));
    assert_eq!(d.wifi_ssid, "connected");
    assert_eq!(d.wifi_ip, "local");
    assert!(!update().apply(d));
    assert!(DetailSample::default().apply(d));
    assert!(d.wifi_ssid.is_empty() && !d.wifi_scanning);
    assert_eq!(d.card_used, 17);
}

struct Poller {
    request: crate::ui_sync::UiSender<bool>,
    results: crate::ui_sync::UiReceiver<DetailSample>,
    sampling: bool,
    t_fast: Instant,
    t_clock: Instant,
    t_slow: Instant,
    detailed: bool,
    battery_rx: crate::ui_sync::UiReceiver<BatterySample>,
    /// 连接/配对这类长操作的忙碌提示过期时间。
    busy_until: Option<Instant>,
    /// 最近一次 refresh 的分段耗时（us）：收消息、应用电池、应用详情、刷新时钟。
    diag: [u64; 4],
}

impl Poller {
    fn new(sh: &mut Shell, net: Arc<Mutex<NetState>>, charge_pct: Arc<std::sync::atomic::AtomicI32>) -> Poller {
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
        let (battery_tx, battery_rx) = crate::ui_sync::channel(1);
        let (request, work) = crate::ui_sync::channel(1);
        let (publish, results) = crate::ui_sync::channel(1);
        std::thread::spawn(move || {
            background_priority();
            while let Ok(slow) = work.recv() {
                let t = shell::telemetry::start();
                let sample = DetailSample::read(&net, slow);
                shell::telemetry::finish(t, "worker", "poll_detail", 0, 1, 0, true);
                if publish.send(sample).is_err() { break; }
            }
        });
        let mut p = Poller {
            request, results, sampling: false,
            t_fast: now - Duration::from_secs(10),
            t_clock: now - Duration::from_secs(100),
            t_slow: now - Duration::from_secs(100),
            detailed: true,
            battery_rx,
            busy_until: None,
            diag: [0; 4],
        };
        std::thread::spawn(move || {
            background_priority();
            let mut history=shell::board::InputHistory::default();
            let origin=Instant::now();
            // 充电上限：启动时读一次节点基线，之后每 2 秒只按结论写。
            let baseline = system::charge::read();
            let release_ua = system::charge::release_value(baseline);
            let mut limiter = system::power::Limiter::new(system::charge::percent(
                charge_pct.load(std::sync::atomic::Ordering::Relaxed)));
            let mut pct = charge_pct.load(std::sync::atomic::Ordering::Relaxed);
            // 真实停充状态看 step_charging_enabled（0 为已停充）。旧版本曾把
            // charge_control_limit 写成 0，那不是停充；发现遗留 0 时置 None，
            // 让第一轮按实际配置重新写一遍并把电流上限恢复。
            let mut applied = if baseline == Some(0) {
                None
            } else {
                system::charge::limited_now()
            };
            let mut pd_sig: Option<(bool, Option<u16>, Option<u16>, Option<u16>)> = None;
            loop {
                let t = shell::telemetry::start();
                // Sysfs may initiate synchronous I2C transfers. Prefer a quiet
                // window, but continue reporting battery on long drags.
                for _ in 0..12 {
                    if !ui_busy() { break; }
                    std::thread::sleep(Duration::from_millis(175));
                }
                let plugged=read_i64("/sys/class/power_supply/fusb302-typec-source-power/online")==Some(1);
                let mut bus=peripherals::bus(plugged);
                let dac_active = plugged && bus.dac;
                history.observe(&mut bus,origin.elapsed().as_secs());
                let capacity=read_i64("/sys/class/power_supply/battery/capacity")
                    .map(|v| v.clamp(0, 100) as i32).unwrap_or(-1);
                let temp_c=read_i64("/sys/class/power_supply/mp2731-charger/temp")
                    .filter(|v|(-50..=150).contains(v)).map(|v|v as i32*10).unwrap_or(i32::MIN);
                let pd = system::pd::read();
                let now_pct = charge_pct.load(std::sync::atomic::Ordering::Relaxed);
                if now_pct != pct {
                    // 改档从“未限流”重新判断，避免沿用上一档的 armed。
                    pct = now_pct;
                    limiter = system::power::Limiter::new(system::charge::percent(pct));
                    applied = None;
                }
                // 每轮读回真实节点，外部或驱动改动后能重新收敛，不只信内存状态。
                if applied.is_some() {
                    if let Some(actual) = system::charge::limited_now() {
                        if applied != Some(actual) {
                            applied = Some(actual);
                        }
                    }
                }
                let mut want = if dac_active {
                    // USB DAC 已枚举：不按充电上限停充，若之前已限充则恢复。
                    limiter.release();
                    (applied != Some(false)).then_some(false)
                } else {
                    system::charge::decide(
                        system::charge::Sample { plugged, capacity, temp_c }, &mut limiter, applied)
                };
                // 限流档与真实 ENABLE 已一致时 decide 返回 None；但如果
                // charge_control_limit 因旧版遗留或恢复失败留在错误值（尤其 0
                // 会把输入压到 100mA），必须按当前目标补一轮恢复，直到读回
                // 等于基线值。停充状态下同样要修，避免插线时系统被低输入拖垮。
                if want.is_none() {
                    if let Some(limit) = applied {
                        if matches!(system::charge::read(), Some(v) if v != release_ua) {
                            want = Some(limit);
                        }
                    }
                }
                if let Some(limit) = want {
                    let at = monotonic_us() / 1000;
                    match system::charge::set(limit, release_ua) {
                        Ok(()) => {
                            applied = Some(limit);
                            system::event::report(
                                at,
                                system::event::Kind::Power,
                                if limit { "charge_limit" } else { "charge_release" },
                                system::charge::line(system::charge::percent(pct),
                                    system::charge::Sample { plugged, capacity, temp_c }, limit),
                            );
                        }
                        // 写失败不改 applied，下一轮重试；事件里带读回的实测值。
                        Err(e) => {
                            system::event::report(at, system::event::Kind::Power,
                                "charge_fail", e);
                        }
                    }
                }
                // 供电协商：只在结论变化时记一条。电压在 4.92/4.98 V 之间
                // 每 2 秒跳一次，直接比摘要会把日志刷爆，所以比稳定签名。
                if Some(pd.signature()) != pd_sig {
                    system::event::report(monotonic_us() / 1000,
                        system::event::Kind::Power, "pd_change", pd.summary());
                    pd_sig = Some(pd.signature());
                }
                // 联动：只有建立 PD 契约时才按对端声明的电流设输入限流。
                // 没有契约就不动内核已经固定好的 2 A。
                if let Err(e) = pd.apply_input_limit() {
                    system::event::report(monotonic_us() / 1000,
                        system::event::Kind::Power, "pd_limit_fail", e);
                }
                let sample = BatterySample {
                    plugged, bus, capacity, limited: !dac_active && applied == Some(true),
                    usb_dac: dac_active, pd_line: pd.summary(), pd_ok: pd.pd(),
                    charging: read_trim("/sys/class/power_supply/battery/status")
                        .is_some_and(|s| s == "Charging"),
                    voltage_mv: read_i64("/sys/class/power_supply/battery/voltage_now")
                        .map(|v| (v / 1000) as i32).unwrap_or(-1),
                    temp_c,
                };
                shell::telemetry::finish(t, "worker", "poll_battery", 0, 1, 0, true);
                // 通道满时跳过本次发布；下一轮 2 秒采样会覆盖。
                if let Err(crate::ui_sync::TrySendError::Disconnected(_)) = battery_tx.try_send(sample) {
                    break;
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
            // Do not start network/storage probes during the first frame
            // of every return to Home. Existing samples remain usable.
            self.t_fast = now + Duration::from_millis(160);
            self.t_slow = self.t_fast;
            self.detailed = detailed;
        }
        let t_recv = Instant::now();
        let battery = self.battery_rx.try_recv().ok();
        let result = self.results.try_recv().ok();
        if result.is_some() { self.sampling = false; }
        let busy_expired = self.busy_until.is_some_and(|t| now >= t);
        let slow_due = force || now >= self.t_slow;
        if detailed && !self.sampling && (slow_due || now >= self.t_fast)
            && (force || !ui_busy() || now.saturating_duration_since(self.t_fast) >= Duration::from_secs(3)) {
            self.sampling = self.request.try_send(slow_due).is_ok();
            self.t_fast = now + Duration::from_secs(2);
            if slow_due { self.t_slow = now + Duration::from_secs(5); }
        }
        let clock_due = force || now >= self.t_clock;
        let recv_us = t_recv.elapsed().as_micros() as u64;
        if !busy_expired && battery.is_none() && result.is_none() && !clock_due {
            self.diag = [recv_us, 0, 0, 0];
            return false;
        }
        let mut changed = false;
        let t_batt = Instant::now();
        if let Some(sample) = battery {
            changed |= update_sample(&mut sh.device.bus, sample.bus);
            if sample.capacity >= 0 {
                changed |= update_sample(&mut sh.device.battery, sample.capacity);
                let unix=sh.wall();
                if unix>0{
                    let hour=(unix as i64+shell::zones::offset(sh.prefs.get("zone4"),unix as i64) as i64).div_euclid(3600);
                    if sh.prefs.sample(hour,sample.capacity,sample.charging){sh.save_prefs()}
                }
            }
            let d = &mut sh.device;
            changed |= update_sample(&mut d.voltage_mv, sample.voltage_mv);
            changed |= update_sample(&mut d.temp_c, sample.temp_c);
            changed |= update_sample(&mut d.charging, sample.charging);
            changed |= update_sample(&mut d.plugged, sample.plugged || sample.charging);
            changed |= update_sample(&mut d.charge_limited, sample.limited);
            changed |= update_sample(&mut d.usb_dac, sample.usb_dac);
            changed |= update_sample(&mut d.pd_line, sample.pd_line);
            changed |= update_sample(&mut d.pd_ok, sample.pd_ok);
        }
        let batt_us = t_batt.elapsed().as_micros() as u64;
        let t_res = Instant::now();
        if let Some(sample) = result {
            if detailed { changed |= sample.apply(&mut sh.device); }
        }
        if let Some(t) = self.busy_until {
            if now >= t {
                changed |= update_sample(&mut sh.device.wifi_busy, false);
                self.busy_until = None;
            }
        }
        let res_us = t_res.elapsed().as_micros() as u64;
        let t_clk = Instant::now();
        if clock_due {
            self.t_clock = now + Duration::from_secs(60-sh.wall().rem_euclid(60) as u64);
            let time = std::mem::take(&mut sh.device.time);
            let date = std::mem::take(&mut sh.device.date_line);
            sh.refresh_clock();
            changed |= sh.device.time != time || sh.device.date_line != date;
        }
        let clk_us = t_clk.elapsed().as_micros() as u64;
        self.diag = [recv_us, batt_us, res_us, clk_us];
        changed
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
    dac::poll_socket();
    amixer(&["-c", "0", "cset", "numid=9", "0"]);
    set_hw_volume(volume);
}

/// Slow system commands (amixer, ifconfig, hciconfig) run on a worker
/// thread so touch handling never waits on a process spawn. Bursts are
/// coalesced: only the newest queued job runs.
#[derive(Clone)]
enum SysJob {
    Dac,
    Line(bool,u32),
    Lamp(u8),
    /// 界面心跳。界面线程只发序号和状态，读 /proc/uptime 与写盘都在工作线程。
    Beat { seq: u32, route: Route, playing: bool },
    Wifi(bool),
    WifiScan,
    WifiSelect(String),
    WifiConnect { ssid: String, psk: String, open: bool },
    /// 系统时钟已经由界面线程设好，这里只回写 RTC 并留证据。
    Clock,
    /// 按需网络校时。失败只记事件，不改时间。
    Ntp,
}

/// 后台线程采集、Poller 每 2 秒取一次的网络状态。
#[derive(Default)]
struct NetState {
    wifi_aps: Vec<WifiAp>,
    wifi_saved: Vec<(String, String)>,
    wifi_ssid: String,
    wifi_scanning: bool,
}

/// Background helpers must never outrank the UI on this single-core SoC.
fn background_priority() {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
    }
}

fn spawn_sys_worker(net: Arc<Mutex<NetState>>,state:Arc<media::SharedState>) -> std::sync::mpsc::Sender<SysJob> {
    let (tx, rx) = std::sync::mpsc::channel::<SysJob>();
    std::thread::spawn(move || {
        background_priority();
        // Never drop an unrelated
        // operation (e.g. a DAC change immediately followed by volume).
        // The switch driver already debounces its ADC/GPIO for 200 ms.
        // Only read its cached states here, without polling the DAC bus.
        let mut probe = Instant::now();
        loop {
            if Instant::now()>=probe {
                dac::poll_socket();
                probe=Instant::now()+Duration::from_millis(if dac::socket().1{1000}else{125});
            }
            let job=match rx.recv_timeout(probe.saturating_duration_since(Instant::now())){
                Ok(job)=>job,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)=>break,
            };
            let n = net.clone();
            match job {
                SysJob::Line(on,key)=>dac::choose_line(on,key,&state),
                SysJob::Dac => dac::apply(false),
                SysJob::Lamp(v) => peripherals::lamp(v),
                SysJob::Beat { seq, route, playing } => {
                    let state = format!("{route:?}{}", if playing { "+play" } else { "" });
                    let uptime = std::fs::read_to_string("/proc/uptime").unwrap_or_default();
                    let beat = system::watchdog::Beat {
                        pid: std::process::id() as i32,
                        seq,
                        uptime_s: system::watchdog::uptime_s(&uptime).unwrap_or(0),
                        state,
                    };
                    if let Err(e) = system::watchdog::write(system::watchdog::BEAT, &beat) {
                        eprintln!("heartbeat: {e}");
                    }
                }
                SysJob::Wifi(on) => spawn_net(move || set_wifi(on)),
                SysJob::WifiScan => spawn_net(move || wifi_scan(&n)),
                SysJob::WifiSelect(id) => spawn_net(move || {
                    wifi_apply(&id);
                    wifi_scan(&n);
                }),
                SysJob::WifiConnect { ssid, psk, open } => spawn_net(move || {
                    wifi_connect(&ssid, &psk, open);
                    wifi_scan(&n);
                }),
                SysJob::Clock => {
                    // 系统时钟已在界面线程设好，这里只做 RTC 回写这一件慢事。
                    let now = system::clock::system_epoch();
                    let at = monotonic_us() / 1000;
                    match system::clock::to_rtc() {
                        Ok(()) => {
                            system::event::report(at, system::event::Kind::Clock,
                                "clock_set",
                                format!("{} · RTC 已回写", system::clock::stamp(now)));
                        }
                        Err(e) => {
                            system::event::report(at, system::event::Kind::Clock,
                                "clock_rtc_fail", e);
                        }
                    }
                }
                SysJob::Ntp => spawn_net(move || {
                    let at = monotonic_us() / 1000;
                    let result = system::clock::ntp();
                    // ntpdate 可能已经改了系统时钟（即使后续 RTC 回写失败），
                    // 事件时间偏移要立刻跟新墙钟对齐。
                    system::event::resync(monotonic_us() / 1000, realtime_us() / 1000);
                    match result {
                        Ok(epoch) => {
                            system::event::report(at, system::event::Kind::Clock,
                                "clock_ntp",
                                format!("{} · RTC 已回写", system::clock::stamp(epoch)));
                        }
                        Err(system::clock::NtpError::RtcFailed { epoch, msg }) => {
                            system::event::report(at, system::event::Kind::Clock,
                                "clock_ntp_rtc_fail",
                                format!("{} · {msg}", system::clock::stamp(epoch)));
                        }
                        Err(system::clock::NtpError::Failed(e)) => {
                            system::event::report(at, system::event::Kind::Clock,
                                "clock_ntp_fail", e);
                        }
                    }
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

fn boot_brightness(saved:Option<i32>,raw:Option<i64>,max:i32)->i32 {
    saved.filter(|v|(5..=100).contains(v)).or_else(||raw.filter(|v|*v>0)
        .map(|v|(v.min(max as i64)*100/(max-1).max(1) as i64).clamp(5,100) as i32)).unwrap_or(60)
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

const DARK_PATH:&str="/usr/data/r3dev/ui.conf";
const BACKUP:&str="/usr/data/r3dev/backup-v1.txt";
const PREFS:&str="/usr/data/r3dev/preferences-v1.txt";
const LYRIC_OFFSETS:&str="/usr/data/r3dev/lyric-offsets-v1.txt";
const LISTS:&str="/usr/data/r3dev/playlists-v1.txt";
const LIKES_PATH:&str="/usr/data/r3dev/favorites.tsv";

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

fn eq_text(on: bool, gains: &[i8; eq::BANDS], preamp: usize) -> String {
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
    s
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

const GRID_CONF:&str = "/usr/data/r3dev/home-v2.conf";

fn backlight_off() {
    let _ = fs_write(BL_PATH, "0\n");
}

// One transition for the power key, screen timeout and sleep timer. A
// finger already on the display must not finish its action on the next wake.
fn blank_display(display: &mut display_policy::Display, shell: &mut Shell, now: u64) {
    shell.saver_since = None;
    if display.lit {
        backlight_off();
        if display.asleep() { shell.cancel_touch(); }
    }
    if shell.prefs.get("lock") == 1 { shell.lock_now(now); }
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

fn remote_allowed(code:u16,enabled:bool,jacks:shell::Jacks)->bool {
    enabled && matches!(jacks,shell::Jacks::Phones|shell::Jacks::Both) &&
        matches!(code,KEY_PLAYPAUSE|KEY_NEXTSONG|KEY_PREVIOUSSONG|KEY_VOLUMEUP|KEY_VOLUMEDOWN)
}
// The ADC keyboard sends edges, not a reliable autorepeat stream. Drain
// input first and confirm EVIOCGKEY before each repeat, including after a
// stall. A lost release must never turn into a run up to the volume limit.
struct VolumeButton {
    fd: c_int,
    code: u16,
    next: u64,
    repeated: bool,
    lit: bool,
    epoch: u32,
    wireless: Option<String>,
}

impl VolumeButton {
    fn new(fd: c_int, code: u16, now: u64, lit: bool, h: &Shell) -> Self {
        Self { fd, code, next: now + 400, repeated: false, lit,
            epoch: dac::socket().3, wireless: h.device.wireless.as_ref().map(|w| w.mac.clone()) }
    }

    fn valid(&self, lit: bool, h: &Shell) -> bool {
        self.lit == lit && self.epoch == dac::socket().3
            && self.wireless.as_deref() == h.device.wireless.as_ref().map(|w| w.mac.as_str())
    }

    fn held(&self) -> bool {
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

    fn tick(&mut self, now: u64, held: impl FnOnce(&Self) -> bool) -> Option<bool> {
        if now < self.next { return Some(false); }
        if !held(self) { return None; }
        self.next = now + 100; // never replay missed ticks in a burst
        self.repeated = true;
        Some(true)
    }
}

fn volume_permitted(guarded: &mut Option<(c_int,u16,u64)>, fd: c_int, code: u16,
                    now: u64, protected: bool) -> bool {
    let ok = !protected || guarded.is_some_and(|(source, key, t)|
        source == fd && key == code && now.saturating_sub(t) < 700);
    *guarded = protected.then_some((fd, code, now));
    ok
}

fn volume_key(h: &mut Shell, code: u16, repeat: bool, now: u64, lit: bool, trace: bool) -> bool {
    if h.device.line || (h.device.wireless.is_none() && dac::socket().2) {
        if lit && !repeat { h.show_toast("LO · 固定电平".into()); }
        return false;
    }
    let step = if repeat { 1 } else { [1,2,5][h.prefs.get("step").clamp(0,2) as usize] };
    let v = (h.vol + if code == KEY_VOLUMEUP { step } else { -step }).clamp(0, h.cap());
    h.hud_volume(v, now);
    if h.device.wireless.is_none() { audio::set_volume(v); }
    if trace { eprintln!("volume-key ms={now} code={code} repeat={repeat} level={v}"); }
    v > 0 && v < h.cap()
}

fn installed_player(path: &Path) -> bool {
    path == Path::new("/usr/lib/lyra666/r3player.bin")
        || path == Path::new("/usr/data/lyra666/r3player.bin")
}

#[test]
fn only_installed_players_may_sync_boot_theme() {
    assert!(installed_player(Path::new("/usr/lib/lyra666/r3player.bin")));
    assert!(installed_player(Path::new("/usr/data/lyra666/r3player.bin")));
    assert!(!installed_player(Path::new("/usr/data/r3dev/r3player.bin")));
    assert!(!installed_player(Path::new("/usr/data/lyra666/r3player.new")));
    assert!(!installed_player(Path::new("/tmp/r3player.bin")));
}

fn main() {
    // Also used by the host and device to reject incompatible MIPS builds.
    eprintln!("LYRA_R3PROII_XRGB8888_V1");
    if std::env::var_os("R3_CARD_CHECK").is_some() {
        // Enumeration only. Do not mount, publish, read tags, or touch the running UI.
        background_priority();
        if !mounted_at(MOUNT_POINT) { std::process::exit(2); }
        let Some(items) = card_scan::collect(Path::new(MOUNT_POINT)) else { std::process::exit(3) };
        eprintln!("card check {BUILD}: {} audio and cue files", items.len());
        return;
    }
    if std::env::var_os("R3_BOARD_INFO").is_some(){
        let plugged=read_i64("/sys/class/power_supply/fusb302-typec-source-power/online")==Some(1);
        eprintln!("board: {:?} Shanghai={:?} UTC={:?} LED={:?} temp={:?}",peripherals::bus(plugged),
            local_date(31),local_date(15),read_i64(shell::board::LED_PATH),read_i64("/sys/class/power_supply/mp2731-charger/temp"));
        return;
    }
    #[cfg(target_arch="mips")]
    if std::env::var_os("R3_DAC_SELFTEST").is_some(){
        std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
        std::process::exit(if dac::selftest(){0}else{1});
    }
    #[cfg(target_arch="mips")]
    if let Ok(path)=std::env::var("R3_WAVE_CHECK"){
        std::process::exit(if audio::wave::probe(path){0}else{1})
    }
    #[cfg(target_arch="mips")]
    if std::env::var_os("R3_TEMPO_SELFTEST").is_some() {
        std::process::exit(if audio::check_tempo(){0}else{1});
    }
    #[cfg(target_arch="mips")]
    if std::env::var_os("R3_EQ_SELFTEST").is_some() {
        std::process::exit(if audio::check_graphic_eq(){0}else{1});
    }
    memlog::init();
    let mut task_path = std::env::var("R3_UX_TASKS").ok().filter(|p| !p.is_empty()
        && std::env::var_os("R3_UXPROBE").is_some() && std::env::var_os("R3_PROF").is_some());
    if task_path.is_some() {
        shell::telemetry::enable(monotonic_us, std::env::var_os("R3_UX_STRESS").is_some());
    }
    let mut next_cache_sample = 0;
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
        if std::env::var_os("R3_COVER_STATS").is_some() {
            cover::cache::check(&p);
            return;
        }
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
        if let Some(mode)=std::env::var_os("R3_MUTED_EQ_CHECK") {
            audio::set_volume(0);
            let bands=match mode.to_str() {
                Some("5")=>5, Some("10")=>10, Some("20")=>20, _=>std::process::exit(2),
            };
            audio::configure_eq_check(bands);
        }
        let path = std::env::args().nth(1).unwrap_or_default();
        let check_pause=std::env::var_os("R3_CHECK_PAUSE").is_some();
        if check_pause {
            audio::set_volume(0);
            if dac::socket().2 { std::process::exit(2); }
        }
        let seek_test: Option<u32> = std::env::var("R3_SEEK_TEST")
            .ok()
            .and_then(|v| v.parse().ok());
        match audio::start_playback(&path) {
            Some(st) => {
                if check_pause {
                    use std::sync::atomic::Ordering::{Acquire, Release};
                    let sleep=|n|std::thread::sleep(Duration::from_millis(n));
                    let pos=||st.pos_frames.load(Acquire);
                    let mut start=0;
                    for i in 1..=5 {
                        sleep(850);
                        let running=pos();
                        st.playing.store(audio::PAUSED,Release);
                        sleep(650);
                        let p=pos();
                        sleep(450);
                        let end=pos();
                        eprintln!("pause-test cycle={i} from={start} playing={running} parked={p} end={end}");
                        if p!=end || running<=start || st.finished.load(Acquire)!=0 || st.error.lock().unwrap().is_some(){std::process::exit(3)}
                        start=end;
                        st.playing.store(audio::PLAYING,Release);
                    }
                    sleep(750);
                    let end=pos();
                    st.finished.store(1,Release);
                    for _ in 0..100 {if st.closed.load(Acquire)!=0 {break} sleep(20);}
                    if end<=start || st.closed.load(Acquire)==0 || st.error.lock().unwrap().is_some(){std::process::exit(4)}
                    eprintln!("pause-test PASS final={end}");
                    return;
                }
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

    let prefs = std::fs::read_to_string(PREFS).ok()
        .and_then(|t| shell::preferences::Preferences::decode(&t)).unwrap_or_default();
    let boot_dark = startup::dark(&prefs, load_dark(), shell::timepiece::unix());
    let mut text = startup::load(&mut fb, boot_dark, t_app);
    eprintln!("font at {}ms", t_app.elapsed().as_millis());
    shell::start_memory_watch();
    let mut shell = Shell::new();
    let mut waves=audio::wave::Worker::new();
    // 播放状态持久化：队列、当前曲目、断点、模式与音量（Sprint 1 FR-1.1）。
    const STATE_PATH: &str = "/usr/data/r3dev/state.txt";
    let mut qa_track = std::env::var("R3_QA_TRACK").ok()
        .filter(|_| std::env::var_os("R3_UXPROBE").is_some());
    if qa_track.is_none() { shell.set_persist_path(STATE_PATH); }
    shell.backup=std::fs::read_to_string(BACKUP).ok();
    shell.prefs = prefs;
    if let Some(c)=std::fs::read_to_string(LISTS).ok().and_then(|t|shell::preferences::Collection::decode(&t)){shell.collection=c;}
    if let Ok(text)=std::fs::read_to_string(LYRIC_OFFSETS){
        if !shell.collection.load_offsets(&text){eprintln!("ignoring malformed lyric offsets");}
    }
    if let Ok(text)=std::fs::read_to_string(LIKES_PATH){shell.restore_favorites(&text);}
    let config=shell::writer::SettingsWriter::new().map_err(|e|eprintln!("settings writer: {e}")).ok();
    let preview_only=qa_track.is_some();
    let store=|path:&'static str,text:String|{
        if preview_only{return}
        if let Some(w)=&config{w.save(path,text)}
        else if let Err(e)=shell::writer::replace(path,&text){eprintln!("save {path}: {e}");}
    };
    let mut saved_state = std::fs::read_to_string(STATE_PATH).ok();
    if let Some(txt) = saved_state.as_deref() {
        shell.apply_saved_prefs(txt);
    }
    if shell.prefs.get("fixed")==1{shell.vol=shell.prefs.get("boot").clamp(0,shell.cap())}
    shell.vol=shell.vol.min(shell.cap());
    if let Some(txt)=saved_state.as_mut(){
        if shell.migrate_volume(txt) {
            *txt=txt.replacen("\nactive=1\n","\nactive=0\n",1);
            eprintln!("audio: legacy shared volume limited once to {}",shell.vol);
        }
    }
    if std::env::var_os("R3_NOLOCK").is_some() {
        shell.lock = 0;
    }
    if !std::fs::read_to_string(GRID_CONF).is_ok_and(|s| shell.restore_grid(&s)) {
        if let Some((widget_bottom, order)) = load_home_layout() {
            shell.set_home_layout(widget_bottom, order);
        }
    }
    // Apply a probe layout only to the non-persisting playback fixture.
    if preview_only {
        if let Ok(grid)=std::env::var("R3_QA_GRID"){assert!(shell.restore_grid(&grid));}
    }
    shell.set_dark(boot_dark);
    shell.brightness = boot_brightness(shell.prefs.data.get("brightness").copied(),read_i64(BL_PATH),bl_max());
    set_backlight_percent(shell.brightness);

    // 系统播放服务：独立线程持有解码与输出，UI 只发指令、只读快照。
    let service = playback::PlaybackService::new();
    let pb_state = service.state();
    let pb_api: Arc<dyn PlaybackApi> = Arc::new(service);
    dac::attach(Arc::downgrade(&pb_api));
    shell.attach_playback(pb_api, pb_state.clone());

    // Start from last scan's list so the UI comes up immediately; the card is
    // mounted and rescanned on a worker thread.
    let root = std::env::var("R3_MUSIC_DIR").unwrap_or_else(|_| MUSIC_ROOT.to_string());
    shell.library_root=Some(root.clone());
    let cache_text = std::fs::read_to_string(DB_PATH).unwrap_or_default();
    let cached = parse_cached(&root, &cache_text, Instant::now());
    let mut cache_fingerprint = cached_fingerprint(&cache_text);
    // The parsed tracks own their strings. Do not retain the TSV throughout
    // the event loop (or during the first rescan).
    drop(cache_text);
    let cached_n = cached.len();
    shell.set_tracks(cached);
    // 事件流先建立：挂载、电源这些生产者都在后台线程，第一条记录应当来自这次启动。
    system::event::init(system::event::LOG, monotonic_us() / 1000, realtime_us() / 1000);
    let boot_mounts = read_mounts();
    shell.device.card_ok = table_mounted(&boot_mounts, MOUNT_POINT);
    shell.device.card_ro = card_ro(&boot_mounts);
    report_card(shell.device.card_ok, card_present(), shell.device.card_ro);
    // 启动健康检查：上一条心跳还在，就说明上次没走正常退出（被 kill、panic
    // 或界面卡死）。这条记录是看门狗唯一的“事后证据”。
    if let Some(old) = system::watchdog::read(system::watchdog::BEAT) {
        system::event::report(
            monotonic_us() / 1000,
            system::event::Kind::Watchdog,
            "beat_stale",
            format!(
                "上次运行未正常退出 · pid={} uptime={}s seq={} state={}",
                old.pid, old.uptime_s, old.seq, old.state
            ),
        );
    }
    // 心跳只在这次运行期间有效，正常退出时由 Guard 删掉。
    let _beat_guard = system::watchdog::Guard::new(system::watchdog::BEAT);
    // 上次异常退出可能留下深度待机的睡眠标记，启动即清掉别让守护一直不判死。
    system::standby::clear_marker();
    // P3 唤醒源矩阵：把这次开机实测到的能力记一条。缺必需源时更要留证据，
    // 否则“按电源键没反应”只能靠人猜。
    {
        let matrix = system::standby::Matrix::read();
        let missing = matrix.missing_required();
        system::event::report(
            monotonic_us() / 1000,
            system::event::Kind::Power,
            if missing.is_empty() { "wake_ready" } else { "wake_missing" },
            matrix.summary(),
        );
    }
    // P4 校时：记下这次开机 RTC 与系统时钟的差。断电重启误差的验收就靠这条，
    // 没有它只能靠人对着表数秒。
    {
        let (code, detail) = system::clock::boot_line();
        system::event::report(monotonic_us() / 1000, system::event::Kind::Clock, code, detail);
    }
    // 缓存曲库就是上次扫描的结果：先恢复上次播放状态，不等卡片挂载和走查。
    // 如果之后扫描发现曲库变了，publish_scan 会按路径重映射当前曲与队列。
    if !shell.tracks.is_empty() {
        if let Some(txt) = saved_state.take() {
            let t_restore = Instant::now();
            shell.apply_saved(&txt);
            audio::set_volume(shell.wired_volume());
            eprintln!(
                "library: restored saved state from cache in {}us",
                t_restore.elapsed().as_micros()
            );
        }
    }
    shell.scanning = true;
    let (scan_tx, scan_rx) = std::sync::mpsc::channel();
    let cache_writer = shell::writer::LatestWriter::new("r3-cache", |(root, tracks): (String, Arc<Vec<Track>>)| {
        save_cached(&root, &tracks);
    }).map_err(|e| eprintln!("library writer unavailable: {e}")).ok();
    unsafe { libc::signal(libc::SIGTERM, request_exit as *const () as usize); }
    let card_states = Arc::new(crate::ui_sync::UiSlot::<CardState>::new());
    let mut card_request = monitor_card(Arc::clone(&card_states), card_sample);
    let mut card_check_inflight = false;
    // 已经提示过的新事件数，避免同一条记录重复弹提示。
    let mut shown_events: u32 = 0;
    // 界面心跳。发送在界面线程，读 uptime 与写盘在系统工作线程。
    let mut last_beat = Instant::now();
    let mut beat_seq: u32 = 0;
    let mut scan_epoch = 1u64;
    let mut scan_inflight = true;
    let mut scan_pending = false;
    let mut card_removal_observed = false;
    spawn_scan(root.clone(), scan_tx.clone(), scan_epoch,shell.scan_job.clone(),shell.tracks.clone(),cache_fingerprint);
    eprintln!(
        "library: {} cached tracks under {} (card mounted: {}), scanning",
        cached_n, root, shell.device.card_ok
    );

    let card_mounted = shell.device.card_ok;
    // 长稳定性脚本走设备文件，避免 adb shell 单命令长度限制；默认仍只读
    // R3_SCRIPT，未设置这些环境变量时不存在额外行为。
    let script_text = std::env::var("R3_SCRIPT_FILE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .or_else(|| std::env::var("R3_SCRIPT").ok());
    let mut script = script_text.map(|v| Script::parse(&v));
    // 旧 R3_PROF 每帧向 stderr/串口写一行，在本机实测足以把连续交互从
    // ~60fps 打到 ~30fps。计数仍归 prof，但逐帧文本必须显式打开；CSV 探针
    // 也只在内存环形缓冲记录，导出时才写文件。
    let prof_verbose = std::env::var_os("R3_PROF").is_some() && std::env::var_os("R3_PROF_VERBOSE").is_some();
    // uxprobe 输出逐帧 CSV；它比旧 phase 行更高频，单独开关以免改变
    // 正式轻量性能轮的 I/O 时序。
    let uxprobe = std::env::var_os("R3_UXPROBE").is_some();
    let ux_stall = prof_verbose && std::env::var_os("R3_UX_STALL").is_some();
    let ux_heap_back = std::env::var_os("R3_UX_HEAPBACK").is_some();
    let mut heap_back = if ux_heap_back {
        vec![Pixel::default(); W as usize * H as usize]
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
    let stress = uxprobe && std::env::var_os("R3_UX_STRESS").is_some();
    let frame_cap = if stress { 8192 } else { UX_FRAME_CAP };
    let mut ux_frames = std::collections::VecDeque::with_capacity(if uxprobe { frame_cap } else { 0 });
    if stress {
        // Touch the fixed allocation before RSS sampling, not progressively over 20 rounds.
        ux_frames.resize(frame_cap, UxFrame::pack([-1; UX_FIELDS]));
        ux_frames.clear();
    }
    let mut ux_dropped: u64 = 0;
    let mut ux_exported = false;
    let mut ux_writer: Option<std::thread::JoinHandle<()>> = None;
    let mut window_idle_us = 0u64;
    if uxprobe {
        eprintln!(
            "uxprobe memory_cap={frame_cap} dump_at_ms={ux_dump_at_ms} path={ux_dump_path}"
        );
        unsafe {
            libc::signal(libc::SIGUSR1, request_ux_export as *const () as usize);
        }
    }

    // Queue actual bitmaps while the rest of startup runs. width() only
    // caches advances, so measuring here would still leave a cold snapshot.
    if let Some(t) = text.as_mut() {
        shell.prepare_first_labels(t);
    }

    if qa_track.is_some() {
        saved_state = None;
        shell.vol = shell.vol.min(4);
    }
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    dac::publish(&shell.prefs,shell.device.wireless.is_some());
    init_mixer(shell.vol);
    let (eq_on, eq_gains, eq_pre) = load_eq();
    shell.eq_on = eq_on;
    shell.eq_gains = eq_gains;
    shell.eq_preamp = eq_pre;
    eq::publish(eq::Profile::new(|k|shell.prefs.get(k)));
    eq::set_enabled(eq_on);
    eq::set_gains(eq_gains);
    eq::set_manual(eq_pre!=0);
    eq::set_preamp(eq::preamp_db(eq_pre, eq_gains));
    let net = Arc::new(Mutex::new(NetState::default()));
    shell.device.bt_addr=std::fs::read_to_string("/sys/class/bluetooth/hci0/address").unwrap_or_default().trim().to_ascii_uppercase();
    let (bt_tx,bt_events)=bluetooth::start(shell.prefs.get("autoBT")==1);
    let mut bt_save=None;
    let sys_tx = spawn_sys_worker(net.clone(),pb_state.clone());
    let _ = sys_tx.send(SysJob::Dac);

    let mut current_cover = current_cover::CurrentCover::new()
        .map_err(|e| eprintln!("cover worker failed: {e}")).ok();
    let mut warm_pending = true;
    // 设置页与电池线程共享的充电上限档位。后台线程读不到 prefs，所以档位
    // 用原子量传递，界面线程每次偏好落盘时同步一次。
    let charge_pct = Arc::new(std::sync::atomic::AtomicI32::new(shell.prefs.get("chargeLimit")));
    let mut poller = Poller::new(&mut shell, net.clone(), charge_pct.clone());
    shell.device.card_ok = card_mounted;

    // Optional: start a track from argv[1].
    if let Some(p) = std::env::args().nth(1) {
        if let Some(i) = shell.tracks.iter().position(|t| t.path == p) {
            shell.play_track(i);
        }
    }

    let mut remote_fd=None;
    let ev_names = ["/dev/input/event1", "/dev/input/event0", "/dev/input/event2", "/dev/input/event3"];
    let mut fds: Vec<c_int> = Vec::new();
    let mut input_paths: Vec<&'static str> = Vec::new();
    let mut panel_fd = None;
    let mut panel_slot: Option<usize> = None;
    for name in ev_names {
        let remote=name=="/dev/input/event3";
        if remote && read_trim("/sys/class/input/event3/device/name").as_deref()!=Some("earpods_adc"){continue}
        if let Ok(c) = CString::new(name) {
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
            if fd >= 0 {
                // Goodix has its own KEY_POWER source, separate from GPIO.
                let input = name.trim_start_matches("/dev/input/");
                if read_trim(&format!("/sys/class/input/{input}/device/name")).as_deref() == Some("goodix-ts") {
                    panel_fd = Some(fd);
                    panel_slot = Some(fds.len());
                }
                if remote { remote_fd=Some(fd); shell.device.wired_keys=true; }
                fds.push(fd);
                input_paths.push(name);
            }
        }
    }
    eprintln!("input fds: {:?}", fds);

    let t0 = Instant::now();
    let t0_mono_us = monotonic_us();
    // Legacy control keeps the coherent SYN parser but uses the original
    // movement limit and the time at which the input was read.
    let ux_input = std::env::var_os("R3_UX_LEGACY").is_none_or(|v| v != "1")
        && std::env::var_os("R3_UX_INPUT").is_none_or(|v| v != "0");
    eprintln!("ux input absolute+event_time={ux_input}");
    let mut touches: Vec<_> = fds.iter().map(|_| touch::Stream::default()).collect();
    let gpio_debug = ensure_gpio_debugfs();
    spawn_touch_monitor(gpio_debug);
    let mut touch_reset: Option<TouchReset> = None;
    let mut touch_retry_at = Instant::now();
    let mut touch_pos = (0, 0);
    let mut gesture_moves: i64 = 0;
    let mut display = display_policy::Display::new();
    // 电源键长按：按住超过 800ms 弹滑动关机页，短按仍然是息屏/亮屏。
    let mut activity=0u64;
    let mut guarded=None;
    let mut volume_button: Option<VolumeButton> = None;
    let mut held_play=None;
    let mut saver_frame=0;
    let mut sleeping=false;
    let mut idle_since=0u64;
    let mut power_down: Option<u64> = None;
    let mut power_fired = false;
    let mut next_card_check = Instant::now() + CARD_CHECK;
    let mut dirty = true;
    let mut seek_pages=shell::seek_pages::SeekPages::default();
    let use_damage = !ux_heap_back && std::env::var_os("R3_UX_SEEK_ROWS").is_none_or(|v| v!="0");
    let mut auto_ended = false;
    // Diagnostic launches and binaries outside the two installation paths
    // must never publish a cold-boot theme.
    let interactive_boot = !preview_only && !stress && script.is_none();
    let tf_covers = root == MUSIC_ROOT
        && std::env::current_exe().is_ok_and(|path| installed_player(&path));
    let mut boot_logo = boot_logo::Monitor::new(
        boot_dark, interactive_boot
            && std::env::var_os("R3_PROF").is_none()
            && std::env::current_exe().is_ok_and(|path| installed_player(&path)),
    );
    let mut first_flip = true;
    let mut departure: Option<startup::Departure> = None;
    let mut boot_needs_glyphs = false;
    let mut boot_glyph_wait = None;
    let mut dump_ticks = 0u32;
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    // The pan ioctl already waits for the controller. Keep the old 12 ms
    // draw gate available for displays where this is not the case.
    let ux_frame = std::env::var_os("R3_UX_FRAME").is_none_or(|v| v != "0");
    let frame_gate_ms = if ux_frame { 0 } else { 12 };
    eprintln!("ux frame gate={frame_gate_ms}ms");
    let mut last_progress = Instant::now() - Duration::from_secs(1);
    let mut panel_guard_next = Instant::now();
    let mut flip_fail_next = Instant::now();
    let mut lamp_sent=0u8;
    let mut lamp_retry=Instant::now();
    let mut zone=shell.prefs.get("zone4");
    let mut correction=shell.prefs.get("clockOffset");
    let mut listen_sample=None;
    let mut hw_bright = shell.brightness;
    let mut save_bright_at:Option<Instant>=None;
    // 深度待机（硬件级内核 suspend）：门限与原来的应用级浅待机一致，
    // 满足后先熄电源灯再按原厂顺序写 /sys/power/state 的 mem。
    // suspend_at 是给灯效/事件这些工作线程留的落盘时间。
    let mut standby_since: Option<(u64, audio::PcmStandby)> = None;
    let mut suspend_at: Option<Instant> = None;
    let mut clear_marker_at: Option<Instant> = None;
    let mut standby_wake: Option<system::standby::Wake> = None;
    let mut standby_block: Option<system::standby::Gate> = None;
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
    let mut input_first_event_us: Option<u64> = None;
    let mut input_last_age_us: Option<u64> = None;
    let mut invalid_times = 0;
    let mut pending_events = 0u64;
    let mut read_cap_hits = 0;
    let mut still_readable = 0;
    let mut gesture_id: u64 = 0;
    let mut gesture_phase: i64 = 0; // 0=idle,1=down,2=move,3=up,4=fling
    let mut previous_flip = None;
    let mut input_stage_us: u64 = 0;
    let mut input_read_stage_us: u64 = 0;
    let mut input_dispatch_stage_us: u64 = 0;
    let mut assets_stage_us: u64 = 0;
    let mut cover_stage_us: u64 = 0;
    let mut tail_mark0: u64 = 0;
    let mut tail_mark1: u64 = 0;
    let mut actions_stage_us: u64 = 0;
    let mut poller_stage_us: u64 = 0;
    let mut poller_cpu_us: u64 = 0;
    let mut poller_refresh_us: u64 = 0;
    let mut poller_beat_us: u64 = 0;
    let mut poller_card_us: u64 = 0;
    let mut pump_async_us: u64 = 0;
    let mut idle_prep_us: u64 = 0;
    let mut prev_present_in_motion = false;
    let mut script_stage_us: u64 = 0;
    let mut persist_stage_us: u64 = 0;
    let mut trim_stage_us: u64 = 0;
    let mut scan_stage_us: u64 = 0;
    let mut prev_prefetch_us: u64 = 0;
    // A blocking pan is not proof of idle CPU time. Under load the LCD
    // driver can keep the CPU occupied. Never run the next draw, input
    // dispatch, persistence or a worker at realtime priority.
    let nice_rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -12) };
    eprintln!("{BUILD}: normal scheduler, UI nice -12 rc={nice_rc}");
    ui_diag(&format!("start nice={nice_rc} pid={} build={}", std::process::id(), env!("CARGO_PKG_VERSION")));
    let mut scan_clock = phase::Phase::default();
    let mut last_present = Instant::now();
    let mut loops_since_present: u64 = 0;
    let mut ux_rc_errors: u64 = 0;
    let mut ux_idle_loops: u64 = 0;
    let mut ux_gate_waits: u64 = 0;
    // 列表滑动/动画期间的帧间隔与阶段耗时，窗口结束后汇总写入 ui-diag.log；
    // 期间单帧超过 45ms 写 stall 明细，用于定位偶发“卡屏”是画得慢、翻页慢、
    // 轮询慢还是输入链路慢。
    let mut prev_present_mono: Option<u64> = None;
    let mut motion_started_mono: Option<u64> = None;
    let mut motion_frames: u64 = 0;
    let mut motion_gap_sum: u64 = 0;
    let mut motion_max_gap: u64 = 0;
    let mut motion_max_draw: u64 = 0;
    let mut motion_max_flip: u64 = 0;
    let mut motion_max_sel: u64 = 0;
    let mut motion_max_poll: u64 = 0;
    let mut motion_max_input: u64 = 0;
    let mut motion_rows_w_max: u64 = 0;
    let mut motion_glyphs_max: u64 = 0;
    let mut stall_log_at = Instant::now() - Duration::from_secs(1);
    let mut prev_present_faults = thread_faults();

    let mut tp = Instant::now();
    loop {
        let mut presented_this = false;
        if EXIT_REQUESTED.load(Ordering::Relaxed) {
            if !shell.tracks.is_empty() { shell.persist_now(); }
            if let Some(writer) = ux_writer.take() { let _ = writer.join(); }
            return; // Drop joins both writers outside the signal handler.
        }
        while let Ok(status)=bt_events.try_recv(){
            shell.device.bt_up=status.on;
            shell.device.bt_devices=status.devices;
            shell.device.bt_busy=status.busy;
            shell.device.bt_native=status.level;
            shell.device.bt_scanning=status.scanning;
            if shell.device.wireless!=status.output {
                shell.change_output(status.output);
                if dac::publish(&shell.prefs,shell.device.wireless.is_some()){let _=sys_tx.send(SysJob::Dac);}
                audio::set_volume(shell.wired_volume());
                audio::set_wireless_volume(if shell.device.wireless.is_some(){shell.vol}else{0});
                eprintln!("bt: output {}",shell.bt_format());
            }
            if let Some(mac)=status.forgotten{
                shell.prefs.data.remove(&shell::bt_key(&mac));
                shell.save_prefs();
            }
            if !status.message.is_empty(){shell.show_toast(status.message);}
            dirty=true;
        }
        let t_loop = Instant::now();
        let loop_now_ms = t0.elapsed().as_millis() as u64;
        // Keep the one-shot automatic snapshot off the touch path. A manual
        // export still takes a snapshot immediately, even during a long fling.
        if uxprobe && ux_writer.as_ref().is_none_or(|job| job.is_finished())
            && (UX_EXPORT_REQUESTED.swap(false, Ordering::Relaxed)
                || (!ux_exported && loop_now_ms >= ux_dump_at_ms && !shell.needs_frame(loop_now_ms)
                    && !matches!(gesture_phase, 1 | 2)))
        {
            let frames = ux_frames.clone();
            let path = ux_dump_path.clone();
            let tasks = task_path.clone();
            let dropped = ux_dropped;
            ux_writer = std::thread::Builder::new().name("frame-export".into())
                .stack_size(128 * 1024).spawn(move || {
                    background_priority();
                    if let Some(file) = tasks {
                        match shell::telemetry::export(&file) {
                            Ok((rows, dropped)) => eprintln!("uxtasks exported rows={rows} dropped={dropped}"),
                            Err(err) => eprintln!("uxtasks export failed: {err}"),
                        }
                    }
                    export_ux_frames(Path::new(&path), &frames, dropped);
                }).map_err(|err| eprintln!("uxframes worker failed: {err}")).ok();
            if ux_writer.is_some() {
                task_path = None;
            }
            ux_exported = true;
        }
        let prior_to_loop_us = last_present.elapsed().as_micros() as u64;
        loops_since_present = loops_since_present.saturating_add(1);
        let now = t0.elapsed().as_millis() as u64;
        let motion_now = shell.in_motion();
        if motion_now && motion_started_mono.is_none() {
            motion_started_mono = Some(monotonic_us());
            motion_frames = 0;
            motion_gap_sum = 0;
            motion_max_gap = 0;
            motion_max_draw = 0;
            motion_max_flip = 0;
            motion_max_sel = 0;
            motion_max_poll = 0;
            motion_max_input = 0;
            motion_rows_w_max = 0;
            motion_glyphs_max = 0;
        } else if !motion_now {
            if let Some(start) = motion_started_mono.take() {
                prev_present_in_motion = false;
                if motion_frames >= 3 {
                    let dur_ms = monotonic_us().saturating_sub(start) / 1000;
                    let avg_ms = motion_gap_sum / motion_frames / 1000;
                    ui_diag_fmt(format_args!(
                        "motion frames={} dur_ms={} gap_avg_ms={} gap_max_ms={} draw_max_ms={} flip_max_ms={} sel_max_ms={} poll_max_ms={} input_max_ms={} rows_w_max={} glyphs_max={} route={:?} playing={} lit={}",
                        motion_frames, dur_ms, avg_ms,
                        motion_max_gap / 1000, motion_max_draw / 1000,
                        motion_max_flip / 1000, motion_max_sel / 1000,
                        motion_max_poll / 1000, motion_max_input / 1000,
                        motion_rows_w_max, motion_glyphs_max,
                        shell.route, shell.playback.playing, display.lit
                    ));
                }
            }
        }
        let t_script_stage = Instant::now();
        if let Some(sc) = script.as_mut() {
            if sc.active() {
                sc.tick(now, &mut shell, &mut dirty);
            }
        }
        script_stage_us = t_script_stage.elapsed().as_micros() as u64;
        // Goodix 驱动异常时可能屏蔽中断却把 INT 留在低电平，或控制器不应答；
        // 后台 touch-mon 线程发现后置请求位，界面线程在这里完成解绑/重绑
        // Goodix-TS（触发驱动完整复位与重新配置）并重开 event 节点。
        let mut touch_timer_us: Option<u64> = None;
        let touch_now = Instant::now();
        let mut touch_start: Option<&'static str> = None;
        if let Some(mut rs) = touch_reset.take() {
            TOUCH_MON_ACTIVE.store(false, Ordering::Relaxed);
            if touch_now >= rs.at {
                match rs.step {
                    1 => {
                        if let Err(e) = std::fs::write(format!("{GOODIX_DRV}/bind"), GOODIX_DEV) {
                            ui_diag(&format!("touch_recover bind_err={e}"));
                        }
                        rs.step = 2;
                        rs.at = touch_now + Duration::from_millis(80);
                        rs.retries = 0;
                        touch_reset = Some(rs);
                    }
                    _ => {
                        let newfd = panel_slot.map(|slot| open_input_path(input_paths[slot])).unwrap_or(-1);
                        if newfd >= 0 {
                            if let Some(slot) = panel_slot {
                                fds[slot] = newfd;
                                touches[slot] = touch::Stream::default();
                                panel_fd = Some(newfd);
                                TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                                ui_diag(&format!("touch_recover ok fd={newfd} retries={}", rs.retries));
                                touch_reset = None;
                            } else {
                                unsafe { libc::close(newfd); }
                                touch_reset = None;
                            }
                        } else {
                            rs.retries += 1;
                            if rs.retries % 20 == 0 {
                                let _ = std::fs::write(format!("{GOODIX_DRV}/bind"), GOODIX_DEV);
                                ui_diag(&format!("touch_recover reopen_wait retries={}", rs.retries));
                            }
                            rs.at = touch_now + Duration::from_millis(50);
                            touch_reset = Some(rs);
                        }
                    }
                }
            } else {
                touch_reset = Some(rs);
            }
            if let Some(rs) = touch_reset.as_ref() {
                touch_timer_us = Some(rs.at.saturating_duration_since(touch_now).as_micros() as u64 + 500);
            } else {
                touch_timer_us = Some(1_000);
            }
        } else if display.lit && !fb.panel.suspended() && panel_slot.is_some() {
            if panel_fd.is_none() {
                if touch_now >= touch_retry_at { touch_start = Some("fd_lost"); }
            } else {
                TOUCH_MON_ACTIVE.store(true, Ordering::Relaxed);
                if touch_now >= touch_retry_at {
                    match TOUCH_REQ.swap(TOUCH_REQ_NONE, Ordering::Relaxed) {
                        TOUCH_REQ_LOW => touch_start = Some("gpio_low"),
                        TOUCH_REQ_DEAD => touch_start = Some("i2c_dead"),
                        _ => {}
                    }
                } else {
                    TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                    touch_timer_us = Some(3_000_000);
                }
            }
        } else {
            TOUCH_MON_ACTIVE.store(false, Ordering::Relaxed);
            TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
        }
        if let Some(reason) = touch_start {
            let low_before = if gpio_debug { goodix_int_low() } else { None };
            match std::fs::write(format!("{GOODIX_DRV}/unbind"), GOODIX_DEV) {
                Ok(_) => {
                    TOUCH_MON_ACTIVE.store(false, Ordering::Relaxed);
                    TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                    if let Some(slot) = panel_slot {
                        let old = fds[slot];
                        if old >= 0 { unsafe { libc::close(old); } }
                        fds[slot] = -1;
                        touches[slot] = touch::Stream::default();
                    }
                    panel_fd = None;
                    touch_reset = Some(TouchReset {
                        step: 1,
                        at: touch_now + Duration::from_millis(50),
                        retries: 0,
                    });
                    ui_diag(&format!(
                        "touch_recover start reason={reason} low={low_before:?}"
                    ));
                    touch_timer_us = Some(50_500);
                }
                Err(e) => {
                    ui_diag(&format!("touch_recover unbind_err={e} reason={reason}"));
                    touch_retry_at = touch_now + Duration::from_secs(3);
                    TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                    touch_timer_us = Some(3_000_000);
                }
            }
        }
        let mut set: libc::fd_set = unsafe { std::mem::zeroed() };
        unsafe { libc::FD_ZERO(&mut set) };
        let mut maxfd = -1;
        for &fd in &fds {
            if fd < 0 { continue; }
            unsafe { libc::FD_SET(fd, &mut set) };
            if fd > maxfd {
                maxfd = fd;
            }
        }
        // 播放状态落盘：关键状态变化立刻写，其余最多 5 秒一次。
        let t_persist = Instant::now();
        if saved_state.is_none(){shell.persist_tick();}
        persist_stage_us = t_persist.elapsed().as_micros() as u64;
        let t_trim = Instant::now();
        shell.refresh_mem_available();
        shell.maybe_trim_memory(now);
        trim_stage_us = t_trim.elapsed().as_micros() as u64;
        if memprof && Instant::now() >= next_memprof {
            eprintln!("{}", shell.debug_mem_line(now));
            next_memprof = Instant::now() + Duration::from_millis(1000);
        }
        let mut animating = display.may_draw() && shell.frame_due(now);
        // 手指按下或移动时按面板节拍重绘，而不是等下一个触摸事件。锁屏滑动、
        // 桌面拖拽、列表跟手都靠这一条保持一帧一个扫描周期：事件通常 20ms 一个，
        // 只按事件画会把间隔量化成 16.2ms / 32.4ms 交替。
        let parked = gesture_phase == 2 && shell.stationary_window(now);
        let touch_live = matches!(gesture_phase, 1 | 2) && !parked;
        let assets_pending = shell.assets_pending();
        // 电源键按住到 800ms 就立刻弹关机页，不等松手。
        if let Some(t) = power_down {
            if !power_fired && (t0.elapsed().as_millis() as u64).saturating_sub(t) >= 800 {
                power_fired = true;
                if !display.lit {
                    fb.wake_display(&mut display, hw_bright);
                }
                shell.open_power();
                dirty = true;
            }
        }
        // The scripted-input harness has no fds to wake select, so keep the
        // loop ticking while it is replaying a gesture.
        let script_live = script.as_ref().map(|s| s.active()).unwrap_or(false);
        let glyph_waiting = text.as_ref().is_some_and(|t| t.async_waiting());
        let gate_remaining = Duration::from_millis(frame_gate_ms).saturating_sub(last_draw.elapsed());
        let power_us = power_down.filter(|_| !power_fired)
            .map(|start| (start + 800).saturating_sub(now) * 1000);
        let volume_us = volume_button.as_ref().map(|b| b.next.saturating_sub(now) * 1000);
        let progress_us = shell.progress_visible()
            .then(|| Duration::from_millis(250).saturating_sub(last_progress.elapsed()).as_micros() as u64);
        let timer_us = [shell.quiet_wait_us(now), progress_us, touch_timer_us].into_iter().flatten().min();
        // The cached desktop draws in one scan. Keep evdev in select and
        // collect contacts for that scan instead of painting an old point
        // immediately after the previous pan. Initial touch, release and
        // every other route retain the normal immediate input path.
        // Under concurrent cover/SD work the main thread can lose several
        // milliseconds between select and the blocking pan. Give a moving
        // desk more time to reach that scan, without polling or raising its
        // priority. The initial contact, re-grab and other screens bypass it.
        const HOME_LEAD_US:u64 = phase::HOME_LEAD_US;
        let page_latch = ux_frame && display.lit && !script_live
            && shell.tracking_home_page(now);
        let home_wait = if page_latch {
            scan_clock.wait_us(monotonic_us(),HOME_LEAD_US,false)
        } else {0};
        let refresh_timeout_us = display_policy::Wait {
            display: display.may_draw(),
            refresh: dirty || animating || touch_live,
            script: script_live,
            assets: assets_pending || glyph_waiting,
            gate_us: (gate_remaining.as_micros() as u64).max(home_wait),
            timer_us,
            volume_us,
            power_us,
        }.micros();
        let mut tv = libc::timeval {
            tv_sec: 0,
            tv_usec: refresh_timeout_us as _,
        };
        let parked_at = if parked { monotonic_us() } else { 0 };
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
        // Count at most the requested sleep. Stop at the first evdev
        // timestamp so a late wakeup after release stays visible.
        let mut parked_us = if parked { sel_us.min(refresh_timeout_us) } else { 0 };
        if rc < 0 {
            ux_rc_errors = ux_rc_errors.saturating_add(1);
            continue;
        }
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase select+script {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();

        let t_input_stage = Instant::now();
        let mut input_read_us = 0u64;
        assets_stage_us = 0;
        cover_stage_us = 0;
        let mut input_dispatch_us = 0u64;
        let mut input_dispatch_cpu_us = 0u64;
        let mut input_batch_events = 0u64;
        let mut input_backlog_events = 0u64;
        let mut backlog_known = true;
        for idx in 0..fds.len() {
            let fd = fds[idx];
            if fd < 0 { continue; }
            let panel = panel_slot == Some(idx);
            let stream = &mut touches[idx];
            if uxprobe {
                let mut readable: libc::c_int = 0;
                if unsafe { libc::ioctl(fd, libc::FIONREAD, &mut readable) } != 0 {
                    backlog_known = false;
                } else if readable > 0 {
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
                if reads > 256 {
                    read_cap_hits += 1;
                    // 本轮已处理足够多输入，让绘制和后台动作有机会运行；
                    // fd 保持可读，下一轮 select 会立即继续读取。生产环境
                    // 不设 R3_UXINPUT 也要限制，防止输入洪峰饿死绘制。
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
                if n < 0 {
                    let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                    if err == libc::ENODEV || err == libc::EIO || err == libc::EBADF {
                        unsafe { libc::close(fd); }
                        fds[idx] = -1;
                        if volume_button.as_ref().is_some_and(|b| b.fd == fd) { volume_button = None; }
                        if panel_slot == Some(idx) {
                            panel_fd = None;
                            ui_diag(&format!("touch_fd_lost err={err}"));
                        }
                    }
                    break;
                }
                if n != size_of::<InputEvent>() as isize {
                    break;
                }
                if ev.type_ == EV_SYN && ev.code == 3 && volume_button.as_ref().is_some_and(|b| b.fd == fd) {
                    volume_button = None;
                }
                if remote_fd==Some(fd) && (ev.type_!=EV_KEY || !remote_allowed(ev.code,
                    shell.prefs.get("remote")==1,shell.device.jacks)){ continue; }
                if panel && ev.type_ == EV_KEY && ev.code == KEY_POWER {
                    let allowed = !display.lit && power_down.is_none()
                        && shell.prefs.get("wakeDouble") == 1;
                    if fb.panel.gesture_key(ev.value, allowed) {
                        fb.wake_display(&mut display, hw_bright);
                        standby_wake = Some(system::standby::Wake::Touch);
                        input_batch_events += 1;
                        dirty = true;
                    }
                    continue;
                }
                // Native doze produces a completed gesture key, not taps.
                // Suppress raw coordinates while powered down. Keep the old
                // double tap path only if the driver could not be armed.
                if panel && fb.panel.suspended() {
                    if ev.type_ == EV_ABS && ev.code == ABS_MT_TRACKING_ID && ev.value >= 0 {
                        ui_diag(&format!(
                            "touch_blocked lit={} panel={} lock={} route={:?}",
                            display.lit,
                            fb.panel.mode_name(),
                            shell.lock,
                            shell.route
                        ));
                    }
                    if ev.type_ == EV_SYN && ev.code == 3 { fb.panel.cancel_key(); }
                    continue;
                }
                if panel && !display.lit {
                    // Neither an ignored touch nor the first tap extends the
                    // idle shutdown deadline or schedules a render.
                    display.observe_dark(ev.type_, ev.code, ev.value);
                } else if ev.type_ != EV_SYN {
                    // 是否有新输入参与绘制调度不能依赖诊断开关。
                    input_batch_events = input_batch_events.saturating_add(1);
                }
                let report = ev.type_ == EV_SYN && ev.code == 0;
                let timed = uxinput || ((parked_us > 0 || uxprobe) && ev.type_ != EV_SYN) || (ux_input && report);
                let now_us = if timed { monotonic_us() } else { 0 };
                let event_us = if timed { ev.mono_time(now_us) } else { None };
                if parked_us > 0 && ev.type_ != EV_SYN {
                    parked_us = parked_us.min(event_us.unwrap_or(0).saturating_sub(parked_at));
                }
                if uxprobe && ev.type_ != EV_SYN {
                    pending_events += 1;
                    if let Some(us) = event_us {
                        if input_first_event_us.is_none_or(|first| us < first) {
                            input_last_age_us = Some(now_us - us);
                            input_first_event_us = Some(us);
                        }
                    } else { invalid_times += 1; }
                }
                if uxinput {
                    eprintln!("uxinput {},{},{},{},{},{},evdev{}",
                        t0.elapsed().as_millis(), event_us.map_or(-1, |us| us as i64),
                        event_us.map_or(-1, |us| (now_us - us) as i64),
                        ev.type_, ev.code, ev.value, fds.iter().position(|x| *x == fd).unwrap_or(9));
                }
                if ev.type_ == EV_KEY && ev.code != BTN_TOUCH && ev.value == 1 {
                    if matches!(ev.code, KEY_VOLUMEUP | KEY_VOLUMEDOWN) && remote_fd != Some(fd) {
                        if volume_button.as_ref().is_some_and(|b| b.fd == fd && b.code == ev.code) { continue; }
                        let at = t0.elapsed().as_millis() as u64;
                        volume_button = volume_permitted(&mut guarded, fd, ev.code, at,
                            !display.lit && shell.prefs.get("guard")==1)
                            .then(|| VolumeButton::new(fd, ev.code, at, display.lit, &shell));
                    } else { volume_button = None; }
                    // 记下电源键按下的时刻，主循环据此判定长按。
                    if ev.code==KEY_PLAYPAUSE && remote_fd!=Some(fd){held_play=Some(t0.elapsed().as_millis() as u64);}
                    if ev.code == KEY_POWER {
                        power_down = Some(t0.elapsed().as_millis() as u64);
                        power_fired = false;
                    }
                } else if ev.type_ == EV_KEY && ev.code != BTN_TOUCH && ev.value == 0 {
                    // 短按在松开时执行，已经连续步进的按键不补发。
                    let n2 = t0.elapsed().as_millis() as u64;
                    if trace {
                        eprintln!("key code={} value={}", ev.code, ev.value);
                    }
                    if matches!(ev.code, KEY_VOLUMEUP | KEY_VOLUMEDOWN) {
                        if remote_fd == Some(fd) {
                            if !volume_permitted(&mut guarded, fd, ev.code, n2,
                                !display.lit && shell.prefs.get("guard")==1) { continue; }
                        } else {
                            if !volume_button.as_ref().is_some_and(|b| b.fd == fd && b.code == ev.code) { continue; }
                            let b = volume_button.take().unwrap();
                            if b.repeated || !b.valid(display.lit, &shell) { continue; }
                        }
                    }
                    let long_play=ev.code==KEY_PLAYPAUSE && remote_fd!=Some(fd) && held_play.take().is_some_and(|t|n2.saturating_sub(t)>=700);
                    if matches!(ev.code,KEY_PLAYPAUSE|KEY_NEXTSONG|KEY_PREVIOUSSONG)&&shell.prefs.get("keylock")==1&&(!display.lit||shell.lock>0){continue}
                    if display.lit && remote_fd!=Some(fd) && shell.clock_key(ev.code) {dirty=true;continue}
                    match ev.code {
                        KEY_PLAYPAUSE => {
                            if long_play {
                                if !display.lit {fb.wake_display(&mut display, hw_bright);}
                                shell.saver_since=None;
                                shell.play_key_held(n2);
                            }else{shell.toggle_play();}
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
                            volume_key(&mut shell, ev.code, false, n2, display.lit, uxinput);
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
                                if !display.lit {
                                    fb.wake_display(&mut display, hw_bright);
                                    standby_wake = Some(system::standby::Wake::Key);
                                }
                                shell.open_power();
                                dirty = true;
                            } else {
                                if display.lit {
                                    blank_display(&mut display, &mut shell, n2);
                                } else {
                                    fb.wake_display(&mut display, hw_bright);
                                    standby_wake = Some(system::standby::Wake::Key);
                                }
                                dirty = true;
                            }
                        }
                        _ => {}
                    }
                } else {
                    let t_dispatch = (ux_stall && report).then(|| (Instant::now(), thread_cpu_us()));
                    stream.feed(&ev, ux_input, |action| {
                        let n2 = event_us.filter(|_| ux_input)
                            .and_then(|us| us.checked_sub(t0_mono_us))
                            .map(|us| us / 1000)
                            .unwrap_or_else(|| t0.elapsed().as_millis() as u64);
                        if trace || touch_log { eprintln!("touch {action:?} t={n2}"); }
                        let enabled = !display.lit && panel && power_down.is_none()
                            && shell.prefs.get("wakeDouble") == 1;
                        match display.route_touch(&action, n2, enabled, shell.saver_since.is_some()) {
                            TouchRoute::Ignore => {
                                if let Touch::Down(x, y) = action {
                                    ui_diag(&format!(
                                        "touch_ignored {x},{y} lit={} panel={} lock={} route={:?} saver={}",
                                        display.lit, fb.panel.mode_name(), shell.lock,
                                        shell.route, shell.saver_since.is_some()
                                    ));
                                }
                                return;
                            }
                            TouchRoute::Wake => {
                                set_backlight_percent(hw_bright);
                                standby_wake = Some(system::standby::Wake::Touch);
                                input_batch_events += 1;
                                dirty = true;
                                return;
                            }
                            TouchRoute::DismissSaver => {
                                shell.saver_since = None;
                                dirty = true;
                                return;
                            }
                            TouchRoute::Forward => {}
                        }
                        match action {
                            Touch::Down(x,y) => {
                                touch_pos = (x,y);
                                gesture_id = gesture_id.wrapping_add(1).max(1);
                                gesture_phase = 1;
                                gesture_moves = 0;
                                let handled = shell.contact_down(x,y,n2);
                                ui_diag_fmt(format_args!(
                                    "down {x},{y} handled={handled} lit={} panel={} lock={} route={:?} {}",
                                    display.lit, fb.panel.mode_name(), shell.lock, shell.route,
                                    shell.diag_flags_display()
                                ));
                                if !handled {
                                    // DOWN caught a stationary frame or cancelled
                                    // the active page slide. Drop only the stale
                                    // pre-select animation hint. Never clear dirty.
                                    animating = false;
                                    // Leave the first moving frame a quiet slot
                                    // even if the card is still being indexed.
                                    LAST_PAGE_MS.store((monotonic_us()/1000) as u32,Ordering::Relaxed);
                                    return;
                                }
                            }
                            Touch::Move(x,y) => {
                                touch_pos = (x,y);
                                gesture_phase = 2;
                                gesture_moves += 1;
                                shell.mv(x, y, n2);
                            }
                            Touch::Up(x,y) => {
                                touch_pos = (x,y);
                                gesture_phase = 3;
                                shell.up(x, y, n2);
                                ui_diag_fmt(format_args!(
                                    "up {x},{y} lock={} route={:?} {}",
                                    shell.lock, shell.route, shell.diag_flags_display()
                                ));
                            }
                            Touch::Cancel => {
                                gesture_phase = 5;
                                shell.cancel_touch();
                            }
                        }
                        dirty = true;
                    });
                    if let Some((t_dispatch, cpu0)) = t_dispatch {
                        input_dispatch_us = input_dispatch_us
                            .saturating_add(t_dispatch.elapsed().as_micros() as u64);
                        input_dispatch_cpu_us = input_dispatch_cpu_us
                            .saturating_add(thread_cpu_us().saturating_sub(cpu0));
                    }
                }
            }
            if uxprobe {
                // evdev often lacks FIONREAD. poll(0) independently detects an undrained fd.
                let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                if unsafe { libc::poll(&mut pfd, 1, 0) } < 0 {
                    still_readable = -1;
                } else if still_readable >= 0 && pfd.revents & libc::POLLIN != 0 {
                    still_readable += 1;
                }
            }
        }

        if let Some(mut b) = volume_button.take() {
            let at = t0.elapsed().as_millis() as u64;
            if b.valid(display.lit, &shell) {
                match b.tick(at, VolumeButton::held) {
                    Some(false) => volume_button = Some(b),
                    Some(true) => {
                        if !(display.lit && shell.clock_key(b.code))
                            && volume_key(&mut shell, b.code, true, at, display.lit, uxinput) {
                            volume_button = Some(b);
                        }
                        input_batch_events += 1;
                        dirty = true;
                    }
                    None => {}
                }
            }
        }
        if input_batch_events > 0 || animating {
            let at=monotonic_us();
            LAST_MOTION.store(at as u32, Ordering::Relaxed);
            if shell.tracking_home_page(t0.elapsed().as_millis() as u64) {
                LAST_PAGE_MS.store((at/1000)as u32,Ordering::Relaxed);
            }
        }
        input_read_stage_us = t_input_stage.elapsed().as_micros() as u64;
        // Complete evdev batches first. Defer background image delivery while dark.
        let t_assets = Instant::now();
        if display.lit && shell.poll_assets() {
            dirty = true;
        }
        assets_stage_us = t_assets.elapsed().as_micros() as u64;
        // The player can promote full-size neighbours during a swipe.
        // The worker still isolates unrelated window transitions.
        let t_cover = Instant::now();
        if let Some(worker) = current_cover.as_mut() {
            dirty |= worker.poll_shell(&mut shell, display.lit);
        }
        cover_stage_us = t_cover.elapsed().as_micros() as u64;

        input_stage_us = t_input_stage.elapsed().as_micros() as u64;
        input_read_stage_us = input_read_stage_us;
        input_dispatch_stage_us = input_dispatch_us;
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase input {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        let t_actions_stage = Instant::now();
        // 播放状态由服务维护；这里只做“播完自动下一首”的内容策略。
        dirty |= shell.poll_playback();
        if let Some(w)=waves.as_mut(){dirty|=w.poll(&mut shell);}
        if shell.playback.ended {
            if !auto_ended {
                auto_ended = true;
                if shell.prefs.sleep_until>0 && t0.elapsed().as_millis() as u64 >= shell.prefs.sleep_until {
                    shell.finish_sleep();
                } else {shell.track_ended();}
                dirty = true;
            }
        } else {
            auto_ended = false;
        }

        let clock=t0.elapsed().as_millis()as u64;
        // 设计上亮屏与面板 Running 同步；若任何遗漏路径让两者失配，
        // 触摸会被面板电源闸门全部吞掉。这里兜底恢复并留下诊断记录。
        if display.lit && fb.panel.suspended() && Instant::now() >= panel_guard_next {
            panel_guard_next = Instant::now() + Duration::from_secs(2);
            ui_diag(&format!("guard_lit_suspended panel={}", fb.panel.mode_name()));
            fb.wake_display(&mut display, hw_bright);
            dirty = true;
        }
        if input_batch_events>0{activity=clock;idle_since=clock;sleeping=false}
        if shell.playback.playing||shell.device.plugged{idle_since=clock;}
        let limit=[0,15,30,60,180,300][shell.prefs.get("screen").clamp(0,5)as usize]*1000;
        let idle=clock.saturating_sub(activity);
        let stay_awake=preview_only || shell.prefs.get("smartAwake")==1 && shell.route==Route::NowPlaying && shell.lock==0 && shell.playback.playing;
        if stay_awake{activity=clock;}
        if display.lit&&!stay_awake&&!shell.power_open()&&limit>0&&idle>=limit{
            blank_display(&mut display, &mut shell, clock);
            dirty = true;
        }else if display.lit&&!stay_awake&&!sleeping&&shell.saver_since.is_none()&&!shell.power_open()&&shell.lock==0&&shell.prefs.get("saver")>0&&idle>=if limit>0{limit/2}else{30_000}{
            sleeping=true;shell.start_saver(clock);dirty=true;
        }
        if let Some(t)=shell.saver_since{
            let frame=clock.saturating_sub(t)/10000;
            if shell.prefs.get("saver")==3 && saver_frame!=frame{dirty=true;saver_frame=frame;}
        }
        let off=[0,5,10,15,30,60][shell.prefs.get("off").clamp(0,5)as usize]*60_000;
        if off>0&&clock.saturating_sub(idle_since)>=off&&!shell.power_open(){
            idle_since=clock;if !display.lit{fb.wake_display(&mut display, hw_bright)}
            shell.open_power();dirty=true;
        }
        let active=shell.playback.playing;
        if listen_sample.is_none_or(|(t,was,lit)|lit!=display.lit || was!=active || clock.saturating_sub(t)>=1000){
            listen_sample=Some((clock,active,display.lit));
            let unix=shell.wall();
            let local=unix+shell::zones::offset(zone,unix) as i64;
            let day=local.div_euclid(86400);
            let save_activity=shell.prefs.activity.tick(clock,local,display.lit,active);
            if shell.prefs.listen_tick(clock,day,active)||save_activity{shell.save_prefs();dirty=true;}
        }
        if shell.preference_tick(t0.elapsed().as_millis() as u64){dirty=true;}
        if let Some(shutdown)=shell.prefs.sleep_effect.take(){
            shell.persist_now();
            blank_display(&mut display, &mut shell, clock);
            if shutdown && !shell.device.plugged && !shell.device.charging &&
                read_i64("/sys/class/power_supply/fusb302-typec-source-power/online")==Some(0) {
                shell::power_off();
            }
            dirty=true;
        }
        // 深度待机（硬件级内核 suspend）。门限沿用原来的浅待机；满足后：
        // 屏幕此前已由暗帧路径 FBIOBLANK(4) 下电（jzfb 的“已点亮”标志清零，
        // 醒来 UNBLANK 才会重新初始化 LCDC 与面板）→ 熄电源灯 → 关射频 →
        // 写 /sys/power/state 的 mem。醒来恢复 USB/Wi-Fi/蓝牙，屏幕保持熄灭，
        // 等下一次电源键/触摸 UNBLANK 点亮。
        match &standby_since {
            None => {
                let on = shell.prefs.get("standby") == 1;
                let info = system::standby::Idle {
                    lit: display.lit,
                    playing: active,
                    card_busy: card_check_inflight || shell.scanning,
                    wireless_out: shell.device.wireless.is_some(),
                    idle_ms: clock.saturating_sub(activity),
                };
                let verdict = system::standby::gate(&info);
                // 省电关机与睡眠定时都基于不退的单调时钟，mem 睡眠期间
                // CLOCK_MONOTONIC 停走且没有 RTC 唤醒源；有定时挂起时
                // 必须留在应用级休眠，否则到期提示/关机永远不会触发。
                let timer_pending = off > 0 || shell.prefs.sleeping();
                if !on {
                    // 设置里关掉后不再进待机，也不留被挡记录。
                    standby_block = None;
                } else if timer_pending {
                    standby_block = None;
                } else if verdict.ready() {
                    // The paused decoder gets the same grace period as the LED
                    // and event workers. No ALSA calls or joins on the UI thread.
                    standby_since = Some((clock, audio::prepare_standby()));
                    // 给灯效与事件写入这些工作线程留一点时间再睡。
                    suspend_at = Some(Instant::now() + Duration::from_millis(500));
                    standby_block = None;
                    let d = system::standby::read_drain();
                    // 插着线时读到的电流是充电器侧的数，不能拿来推 8 小时掉电。
                    let wired = shell.device.plugged || shell.device.charging;
                    let projected = system::standby::percent_8h(d.current_ua, 1600)
                        .map_or_else(|| "na".to_string(), |p| format!("{p}%"));
                    let extra = if wired {
                        "充电中，基线需放电测量".to_string()
                    } else {
                        format!("8h≈{projected}")
                    };
                    system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                        "standby_enter", format!("{} · {extra}", system::standby::drain_line(&d)));
                    dirty = true;
                } else if !info.lit && info.idle_ms >= system::standby::STANDBY_IDLE_MS {
                    // 熄屏够久却没进待机时说明原因，否则“灯不灭”只能靠猜。
                    // 只在原因变化时记一条，避免日志刷屏。
                    if standby_block != Some(verdict) {
                        standby_block = Some(verdict);
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", format!("{} play={} card={} scan={} wl={} idle={}s",
                                verdict.reason(), info.playing, info.card_busy,
                                shell.scanning, info.wireless_out, info.idle_ms / 1000));
                    }
                }
            }
            Some((since, pcm)) => {
                if display.lit || active {
                    let source = standby_wake.take().unwrap_or(system::standby::Wake::None);
                    system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                        "standby_exit", format!("{} 待机{}s", source.label(),
                            clock.saturating_sub(*since) / 1000));
                    standby_since = None;
                    suspend_at = None;
                    dirty = true;
                } else if suspend_at.is_some_and(|at| Instant::now() >= at) {
                    suspend_at = None;
                    // 暗帧之后面板应已下电；若没有（例如没经过暗帧路径），
                    // 这里补一次 POWERDOWN，否则睡醒后 UNBLANK 不会重建画面。
                    if !fb.panel.suspended() {
                        fb.panel.sleep(fb.fd, shell.prefs.get("wakeDouble") == 1);
                    }
                    if !fb.panel.suspended() {
                        // 面板没下电就不睡：睡了 UNBLANK 也不会重新初始化画面。
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", "panel_on".to_string());
                        standby_since = None;
                        activity = clock;
                        dirty = true;
                    } else if !pcm.try_suspend() {
                        // Never suspend with a live, opening or closing PCM.
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", "pcm_busy".to_string());
                        standby_since = None;
                        activity = clock;
                        dirty = true;
                    } else if !system::standby::suspend_radios() {
                        // wlan0 仍 IFF_UP 时进入 mem 会触发 SDIO 风暴，
                        // 取消本次睡眠并把 Wi-Fi 恢复回可用状态。
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", "wlan_down_failed".to_string());
                        system::standby::spawn_wifi_up();
                        standby_since = None;
                        activity = clock;
                        dirty = true;
                    } else {
                        volume_button = None;
                        guarded = None;
                        match system::standby::suspend() {
                            Ok(slept) => {
                                pcm.resumed();
                                // 内核 mem 睡眠期间 CLOCK_MONOTONIC 不累加，醒来后
                                // 事件墙钟偏移要重新对齐，否则后续日志会落后一个睡眠时长。
                                system::event::resync(monotonic_us() / 1000, realtime_us() / 1000);
                                ui_diag_fmt(format_args!("resume mem_s={slept} panel={} lit={} playing={} {}",
                                    fb.panel.mode_name(), display.lit, active, shell.diag_flags_display()));
                                // 醒来：外设恢复放后台，播放器继续跑，屏幕仍熄灭。
                                system::standby::spawn_recovery();
                                standby_since = None;
                                standby_wake = None;
                                activity = clock;
                                idle_since = clock;
                                last_beat = Instant::now()
                                    - Duration::from_secs(system::watchdog::INTERVAL_S);
                                // 先让新心跳写下去，再删睡眠标记：守护醒来后
                                // 要么还看到标记，要么看到新心跳，不会误杀。
                                clear_marker_at = Some(Instant::now() + Duration::from_secs(1));
                                system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                                    "standby_exit", format!("mem 待机{slept}s"));
                                dirty = true;
                            }
                            Err(e) => {
                                system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                                    "standby_fail", e);
                                // suspend_radios() 已按睡前状态关了 Wi-Fi/蓝牙；
                                // 写 mem 失败不睡眠，必须把外设恢复回来。
                                system::standby::spawn_recovery();
                                standby_since = None;
                                activity = clock;
                                dirty = true;
                            }
                        }
                    }
                }
            }
        }
        // 醒来后延迟删睡眠标记：新心跳已由工作线程写下去（见 last_beat 重置），
        // 给守护留出“看到标记或看到新心跳”的确定顺序。
        if clear_marker_at.is_some_and(|at| Instant::now() >= at) {
            clear_marker_at = None;
            system::standby::clear_marker();
        }
        // Actions from the UI.
        let previous_brightness = hw_bright;
        for a in shell.actions() {
            match a {
                Action::Line(on,key)=>{if !on||shell.device.wireless.is_none(){let _=sys_tx.send(SysJob::Line(on,key));}}
                Action::Volume(v) => {
                    if shell.device.wireless.is_none(){audio::set_volume(v);}
                }
                Action::Eq { on, gains, preamp } => {
                    // 音频层从 eq 模块的原子量取值，下一次写 PCM 就会生效。
                    eq::set_enabled(on);
                    eq::set_gains(gains);
                    eq::set_manual(shell.eq_preamp!=0);
                    eq::set_preamp(preamp);
                    store(EQ_PATH, eq_text(on, &gains, shell.eq_preamp));
                    dirty = true;
                }
                Action::Brightness(v) => {
                    hw_bright = v.clamp(5, 100);
                    shell.prefs.set("brightness", hw_bright);
                    save_bright_at=Some(Instant::now()+Duration::from_millis(450));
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
                    let _=bt_tx.send(bluetooth::Job::Power(on));
                    shell.device.bt_busy=true;
                    dirty=true;
                }
                Action::Theme(on) => {
                    shell.set_dark(on);
                    store(DARK_PATH, format!("dark={}\n",u8::from(on)));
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
                Action::BtScan => {let _=bt_tx.send(bluetooth::Job::Find);}
                Action::BtPair{mac}|Action::BtLink{mac,connect:true}=>{
                    let _=bt_tx.send(bluetooth::Job::Connect(mac));
                    shell.device.bt_busy=true;dirty=true;
                }
                Action::BtLink{mac,connect:false}=>{
                    let _=bt_tx.send(bluetooth::Job::Disconnect(mac));
                    shell.device.bt_busy=true;dirty=true;
                }
                Action::BtForget(mac)=>{let _=bt_tx.send(bluetooth::Job::Forget(mac));}
                Action::BtLevel(mac,delta)=>{let _=bt_tx.send(bluetooth::Job::Level(mac,delta));}
                Action::BtAuto(on)=>{let _=bt_tx.send(bluetooth::Job::Auto(on));}
                Action::HomeLayout(text) => store(GRID_CONF,text),
                Action::Favorites(text) => store(LIKES_PATH,text),
                Action::Backup(text)=>store(BACKUP,text),
                Action::Preferences(text)=>{
                    if zone!=shell.prefs.get("zone4")||correction!=shell.prefs.get("clockOffset"){
                        correction=shell.prefs.get("clockOffset");
                        zone=shell.prefs.get("zone4");
                        poller.t_clock=Instant::now();
                    }
                    charge_pct.store(shell.prefs.get("chargeLimit"),std::sync::atomic::Ordering::Relaxed);
                    if dac::publish(&shell.prefs,shell.device.wireless.is_some()){let _=sys_tx.send(SysJob::Dac);}
                    eq::publish(eq::Profile::new(|k|shell.prefs.get(k)));store(PREFS,text)},
                Action::SetClock(epoch) => {
                    // clock_settime 是一次系统调用，界面线程直接设；RTC 回写
                    // 走系统工作线程。设完立刻刷新一次墙钟显示。
                    match system::clock::set_epoch(epoch) {
                        Ok(()) => {
                            correction=0;
                            if shell.prefs.get("clockOffset") != 0 {
                                shell.prefs.set("clockOffset", 0);
                                shell.save_prefs();
                            }
                            system::event::resync(monotonic_us()/1000, realtime_us()/1000);
                            poller.t_clock=Instant::now();
                            shell.refresh_clock();
                            dirty=true;
                            let _=sys_tx.send(SysJob::Clock);
                        }
                        Err(e) => {
                            system::event::report(monotonic_us()/1000,
                                system::event::Kind::Clock,"clock_set_fail",e);
                            shell.show_toast("时间写入失败".into());
                        }
                    }
                }
                Action::NtpSync => {let _=sys_tx.send(SysJob::Ntp);}
                Action::Collections(text)=>store(LISTS,text),
                Action::LyricOffsets(text)=>store(LYRIC_OFFSETS,text),
                Action::Rescan=>{scan_pending=true;shell.scanning=true;},
            }
        }

        // Multiple evdev reports can arrive in one frame. Apply only the
        // displayed value. A dark panel gets hw_bright on the next wake.
        if display.lit && hw_bright != previous_brightness {
            set_backlight_percent(hw_bright);
        }
        if save_bright_at.is_some_and(|at|Instant::now()>=at){
            save_bright_at=None;
            shell.save_prefs();
        }
        if shell.device.wireless.is_some(){
            shell.vol=shell.vol.clamp(0,shell.cap());
            audio::set_wireless_volume(shell.vol);
            if shell.remember_bt_level(){bt_save=Some(Instant::now()+Duration::from_millis(900));}
        }
        if bt_save.is_some_and(|t| Instant::now()>=t){bt_save=None;shell.save_prefs();}
        let (jacks,failed,line,serial)=dac::socket();
        let line=line && shell.device.wireless.is_none();
        if (shell.device.jacks,shell.device.route_failed,shell.device.line,shell.device.plug_epoch)!=(jacks,failed,line,serial){
            shell.device.line=line;
            shell.device.plug_epoch=serial;
            shell.device.jacks=jacks;
            shell.device.route_failed=failed;
            dirty=true;
        }
        if shell.sync_effects_output(){dirty=true;}
        let dac_status=dac::status();
        if shell.device.dac!=dac_status {shell.device.dac=dac_status; dirty=true;}

        // Commit the reduced digital volume before arming either physical jack.
        if shell.revoke_gain(){dirty=true;}
        dac::request_gain(if shell.prefs.get("gain")==1 {shell.gain_epoch}else{None});
        let applied=dac::applied_gain();
        if shell.device.applied_gain!=applied {shell.device.applied_gain=applied;dirty=true;}
        if let Some(logo) = &mut boot_logo {
            logo.tick(shell.th.dark, clock);
        }
        let (lamp,cancelled)=shell.lamp_tick(clock,display.lit);
        // 待机期间电源键灯必须灭：常亮指示灯是待机时最不该留的负载之一。
        // 只覆盖下发给驱动的值，灯效状态机本身照常推进，退出待机立刻恢复。
        let lamp = if standby_since.is_some() { shell::board::OFF } else { lamp };
        let read=peripherals::lamp_read();
        if read!=shell.device.lamp_read || cancelled {shell.device.lamp_read=read;dirty=true;}
        if !preview_only && (lamp_sent!=lamp || (read==shell::board::FAULT && Instant::now()>=lamp_retry)){
            lamp_sent=lamp;lamp_retry=Instant::now()+Duration::from_secs(10);
            let _=sys_tx.send(SysJob::Lamp(lamp));
        }

        let t_scan_stage=Instant::now();
        if let Some(res) = (!defer_card_work()).then(||scan_rx.try_recv().ok()).flatten() {
            scan_inflight = false;
            if res.epoch != scan_epoch {
                eprintln!("scan discarded: epoch={} current={}", res.epoch, scan_epoch);
            } else {
                let cancelled=shell.scan_job.cancelled();
                shell.scan_complete(res.root_readable && res.mounted);
                shell.device.card_ok = res.mounted;
                // 被取消的扫描也会返回“不可读”，那不是文件系统出错。
                if !cancelled {
                    report_scan_error(res.mounted, res.root_readable, &res.root);
                }
                let changed = scan_changed(&res.tracks, &shell.tracks);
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
                let publish = !cancelled && res.root_readable && res.mounted;
                if publish {
                    if changed {
                        let t_publish = Instant::now();
                        if shell.collection.scan_delta(&shell.tracks, &res.tracks) {
                            shell.save_lists();
                        }
                        if let Some(saved)=saved_state.as_mut(){remap_snapshot(saved,&shell.tracks,&res.tracks)}
                        shell.publish_scan(Arc::unwrap_or_clone(res.tracks));
                        let set_us = t_publish.elapsed().as_micros();
                        if let Some(writer) = &cache_writer {
                            writer.submit((res.root.clone(), shell.tracks.clone()));
                        } else {
                            save_cached(&res.root, &shell.tracks);
                        }
                        cache_fingerprint = card_fingerprint(&res.root);
                        if std::env::var_os("R3_UXPROBE").is_some() {
                            eprintln!(
                                "uxlib stage=scan_publish set_tracks_us={} tracks={}",
                                set_us,
                                shell.tracks.len()
                            );
                        }
                    } else if let Some(fp)=card_fingerprint(&res.root) {
                        // 曲库没变化时也必须把卡片指纹补进缓存，否则下次开机仍然
                        // 全卡走查。只在指纹缺失或过期时写一次。
                        if !cache_fingerprint.is_some_and(|saved| fingerprint_same(saved, fp)) {
                            if let Some(writer) = &cache_writer {
                                writer.submit((res.root.clone(), shell.tracks.clone()));
                            } else {
                                save_cached(&res.root, &shell.tracks);
                            }
                            cache_fingerprint = Some(fp);
                            eprintln!("library: card fingerprint recorded");
                        }
                    }
                    // 曲库就绪后恢复上次的播放状态（只需一次；缓存曲库阶段不恢复，
                    // 以免扫描后下标整体变化把队列指错）。卡片未变时这一步在开机
                    // 后一两秒内就会执行，不必等全卡走查。
                    if let Some(track) = qa_track.take() {
                        if let Some(i) = shell.tracks.iter().position(|tr| tr.path == track) {
                            shell.play_track(i);
                            eprintln!("{BUILD}: selected track index={i}");
                        } else { eprintln!("{BUILD}: no matching QA track"); }
                    }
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
                        audio::set_volume(shell.wired_volume());
                    }
                    if tf_covers && !scan_pending {
                        let state = pb_state.clone();
                        cover::cache::start(shell.tracks.clone(), shell.player_warm_order(), move || {
                            let last = LAST_MOTION.load(Ordering::Relaxed);
                            state.is_playing()
                                || (last != 0 && (monotonic_us() as u32).wrapping_sub(last) < 3_000_000)
                                || shell::cached_mem_available_kb().is_none_or(|kb| kb < 18 * 1024)
                        });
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
            cover::cache::stop();
            scan_pending = false;
            scan_epoch = scan_epoch.wrapping_add(1);
            scan_inflight = true;
            shell.scanning = true;
            eprintln!("scan restart: epoch={}", scan_epoch);
            spawn_scan(root.clone(), scan_tx.clone(), scan_epoch,shell.scan_job.clone(),shell.tracks.clone(),None);
        }
        scan_stage_us = t_scan_stage.elapsed().as_micros() as u64;

        actions_stage_us = t_actions_stage.elapsed().as_micros() as u64;
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase actions+cover {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        let t_poller_stage = Instant::now();
        let poller_cpu0 = thread_cpu_us();
        let t_pr = Instant::now();
        // Device data every couple of seconds.
        if poller.refresh(&mut shell, false) {
            dirty = true;
        }
        // 事件流只读：真有新记录才提示一次。独立于 poller 是否有显示值变化，
        // 否则校时/充电失败等后台事件会一直等不到提示。
        if let Some(sink) = system::event::sink() {
            let fresh = sink.fresh();
            if fresh != shown_events {
                let events = sink.events_since(shown_events);
                shown_events = fresh;
                // 校时/NTP 成功才说明系统时间变了：清掉旧偏移并刷新界面时钟。
                // ntpdate 失败（clock_ntp_fail）时间没变，不能清掉用户的手动偏移。
                if events.iter().any(|ev| matches!(
                    ev.code,
                    "clock_set" | "clock_ntp" | "clock_ntp_rtc_fail"
                )) {
                    if shell.prefs.get("clockOffset") != 0 {
                        shell.prefs.set("clockOffset", 0);
                        shell.save_prefs();
                    }
                    correction = 0;
                    poller.t_clock = Instant::now();
                    shell.refresh_clock();
                    dirty = true;
                }
                // 一次轮询可能跨过多条新记录。以前只取 latest，启动阶段
                // 故障后面紧跟安静事件就会被吞掉；现在只跳过安静项，仍把
                // 最新的一条非安静事件提示给用户。
                let quiet = |code: &str| matches!(
                    code,
                    "card_ok"
                        | "card_absent"
                        | "wake_ready"
                        | "pd_change"
                        | "clock_boot"
                        | "standby_enter"
                        | "standby_exit"
                        | "standby_blocked"
                );
                if let Some(ev) = events.iter().find(|ev| !quiet(ev.code)) {
                    shell.show_toast(ev.detail.clone());
                    dirty = true;
                }
            }
        }

        poller_refresh_us = t_pr.elapsed().as_micros() as u64;
        let t_beat = Instant::now();
        // 界面心跳：守间隔而不是每轮都发。它是“界面还在转”的唯一外部信号，
        // 停跳由进程外的守护脚本处理，进程不重启自己。
        if last_beat.elapsed() >= Duration::from_secs(system::watchdog::INTERVAL_S) {
            last_beat = Instant::now();
            beat_seq = beat_seq.wrapping_add(1);
            let _ = sys_tx.send(SysJob::Beat {
                seq: beat_seq, route: shell.route, playing: shell.playback.playing,
            });
        }

        poller_beat_us = t_beat.elapsed().as_micros() as u64;
        let t_card = Instant::now();
        let mut card_send_us: u64 = 0;
        let mut card_recv_us: u64 = 0;
        let mut card_evt = false;
        let mut card_evt_mounted = false;
        let mut card_evt_present = false;
        let card_was_ok = shell.device.card_ok;
        // Card insert / removal: /proc/mounts and mount/umount may block on
        // storage, so never perform them between input and presentation.
        if Instant::now() >= next_card_check && !card_check_inflight
            && (!ui_busy() || next_card_check.elapsed() >= Duration::from_millis(800)) {
            let t_send = Instant::now();
            next_card_check = Instant::now() + CARD_CHECK;
            card_check_inflight = match card_request.try_send(()) {
                Ok(()) | Err(crate::ui_sync::TrySendError::Full(_)) => true,
                Err(crate::ui_sync::TrySendError::Disconnected(_)) => {
                    card_request=monitor_card(Arc::clone(&card_states),card_sample);
                    card_request.try_send(()).is_ok()
                }
            };
            card_send_us = t_send.elapsed().as_micros() as u64;
        }
        let t_recv = Instant::now();
        let card_state = card_states.try_take();
        card_recv_us = t_recv.elapsed().as_micros() as u64;
        if let Some(state) = card_state {
            card_check_inflight = false;
            card_evt = true;
            let mounted = state.mounted;
            let present = state.present;
            card_evt_mounted = mounted;
            card_evt_present = present;
            if shell.device.card_ro != state.ro {
                shell.device.card_ro = state.ro;
                dirty = true;
            }
            let was_card_ok = shell.device.card_ok;
            if !mounted && present && !state.mount_attempt {
                let states = Arc::clone(&card_states);
                card_check_inflight = true;
                std::thread::spawn(move || {
                    background_priority();
                    states.put(attempt_mount_card());
                });
            } else if !mounted || !present {
                cover::cache::stop();
                if was_card_ok || !shell.tracks.is_empty() || scan_pending {
                    // 立即作废旧扫描；即使它稍后完成，也不能把已移除卡的
                    // 曲目重新发布到当前曲库。
                    scan_epoch = scan_epoch.wrapping_add(1);
                    scan_pending = false;
                    shell.scan_job.stop();
                    shell.scan_complete(false);
                    shell.scan_summary.clear();
                    shell.slideshow=Default::default();
                    card_removal_observed = true;
                    shell.stop_playback();
                    shell.set_tracks(Vec::new());
                    eprintln!("card removed: scan epoch={}", scan_epoch);
                    dirty = true;
                }
                shell.device.card_ok = false;
            } else {
                if !was_card_ok {
                    let is_reinsert = card_removal_observed || !scan_inflight;
                    shell.device.card_ok = true;
                    if is_reinsert {
                        shell.stop_playback();
                        shell.scanning = true;
                        card_removal_observed = false;
                    }
                    if is_reinsert&&shell.prefs.get("scan")==1{shell.scanning=false;}else if is_reinsert {
                        if scan_inflight {
                            // 旧线程仍在读已失效的挂载；等它退出后只补扫一次。
                            scan_pending = true;
                            scan_epoch = scan_epoch.wrapping_add(1);
                        } else {
                            scan_epoch = scan_epoch.wrapping_add(1);
                            scan_inflight = true;
                            eprintln!("card inserted: scanning epoch={}", scan_epoch);
                            spawn_scan(root.clone(), scan_tx.clone(), scan_epoch,shell.scan_job.clone(),shell.tracks.clone(),None);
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

        poller_card_us = t_card.elapsed().as_micros() as u64;
        if poller_card_us > 5_000 {
            ui_diag(&format!(
                "cardslow total_ms={:.1} send_ms={:.1} recv_ms={:.1} evt={} mounted={} present={} was_ok={} tracks={}",
                poller_card_us as f64 / 1000.0, card_send_us as f64 / 1000.0,
                card_recv_us as f64 / 1000.0, card_evt as u8, card_evt_mounted as u8,
                card_evt_present as u8, card_was_ok as u8, shell.tracks.len()
            ));
        }
        // Redraw when something changed, when animating, or ~4 fps while
        // playing so the progress bar stays honest.
        let playing = shell.playback.playing && shell.playback.total > 0;
        let t_pump = Instant::now();
        let glyph_completed = text.as_mut().map_or(0, Text::pump_async);
        if text.as_mut().is_some_and(Text::take_sync_retry) || glyph_completed > 0 {
            dirty = true;
        }
        // Never let stale pre-select time postpone a timeout by another pass.
        let gate_elapsed = last_draw.elapsed();
        window_idle_us = window_idle_us.saturating_add(parked_us);
        if !display.lit && matches!(gesture_phase, 1 | 2) {
            // The display cancelled forwarding. A lift in the dark won't
            // be delivered, so it cannot end our active refresh request.
            gesture_phase = 5;
        }
        let draw_due = display.may_draw() && (dirty
            || animating
            || touch_live
            || shell.frame_due(t0.elapsed().as_millis() as u64)
            || (shell.progress_visible() && last_progress.elapsed() >= Duration::from_millis(250))
            || (gate_elapsed >= Duration::from_millis(500) && first_flip));
        pump_async_us = t_pump.elapsed().as_micros() as u64;
        let t_prep = Instant::now();
        if !draw_due {
            if rc == 0 && input_batch_events == 0 && !script_live {
                if display.lit {
                    if let Some(font) = text.as_mut() { shell.prepare_idle(font, t0.elapsed().as_millis() as u64); }
                }
            }
            ux_idle_loops = ux_idle_loops.saturating_add(1);
        } else if gate_elapsed < Duration::from_millis(frame_gate_ms) {
            ux_gate_waits = ux_gate_waits.saturating_add(1);
        }
        idle_prep_us = t_prep.elapsed().as_micros() as u64;
        poller_stage_us = t_poller_stage.elapsed().as_micros() as u64;
        poller_cpu_us = thread_cpu_us().saturating_sub(poller_cpu0);
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase poller+card {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        // 新输入不能因为纯动画/省电帧门槛再等一个周期。触摸 down/move 本身
        // 就是采样节奏；这里只放行已经到达的事件，不制造额外轮询或重复帧。
        let input_draw_now = input_batch_events > 0;
        if input_draw_now {
            shell.note_activity(t0.elapsed().as_millis() as u64);
        }
        let mut draw_minflt: u64 = 0;
        let mut draw_majflt: u64 = 0;
        let waiting_for_page = page_latch && home_wait > 0 &&
            shell.tracking_home_page(t0.elapsed().as_millis() as u64) &&
            scan_clock.wait_us(monotonic_us(),HOME_LEAD_US,false) > 0;
        if draw_due && !waiting_for_page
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
            let draw_faults0 = thread_faults();
            let draw_cpu0 = (uxprobe || shell.in_motion()).then(thread_cpu_us);
            let mut glyphs_pending = false;
            let draw_stride = if ux_heap_back { W as usize } else { fb.stride() };
            // Keep the boot blend out of both page-damage and app caches.
            // The first real input always paints the live shell immediately.
            if !startup::can_blend(shell.route == Route::Home, shell.lock, input_draw_now || touch_live) {
                departure = None;
            } else if first_flip && interactive_boot {
                if let Some(t) = text.as_mut() {
                    departure = startup::Departure::new(boot_dark, |cv| {
                        t.take_pending_touched();
                        shell.draw_frame(cv, t, now, None);
                        t.keep_pending_jobs();
                        boot_needs_glyphs = t.take_pending_touched();
                    });
                }
            } else if departure.as_ref().is_some_and(startup::Departure::finished) {
                if let Some(done) = departure.take() {
                    eprintln!("lyra desktop frames={} lock={} at {}ms", done.drawn(), shell.lock, t_app.elapsed().as_millis());
                }
            }
            match (&mut departure, text.as_mut()) {
                (Some(transition), Some(t)) => {
                    if !first_flip {
                        // Prewarming other apps may have evicted deferred glyphs
                        // for this page. Requeue once, then drain through the
                        // normal event loop while the wordmark is still solid.
                        if boot_needs_glyphs {
                            let first_pass = boot_glyph_wait.is_none();
                            let since = boot_glyph_wait.get_or_insert_with(Instant::now);
                            if first_pass || !t.async_waiting() || since.elapsed() >= Duration::from_millis(180) {
                                t.take_pending_touched();
                                transition.refresh(|cv| shell.draw_frame(cv, t, now, None));
                                t.keep_pending_jobs();
                                boot_needs_glyphs = t.take_pending_touched() && first_pass;
                            }
                        }
                        if !boot_needs_glyphs {
                            transition.begin();
                        }
                    }
                    let target = if ux_heap_back { heap_back.as_mut_slice() } else { fb.buf_mut(back) };
                    transition.paint(&mut Canvas::new(target, draw_stride, W, H));
                }
                (None, Some(t)) => {
                    t.take_pending_touched();
                    {
                        let target = if ux_heap_back {
                            heap_back.as_mut_slice()
                        } else {
                            fb.buf_mut(back)
                        };
                        let mut cv = Canvas::new(target, draw_stride, W, H);
                        shell.draw_frame(&mut cv, t, now, use_damage.then_some((back,&mut seek_pages)));
                    }
                    // 只保留当前帧仍可见的排队字形，快速滑动留下的旧行任务直接丢弃。
                    t.keep_pending_jobs();
                    glyphs_pending = t.take_pending_touched();
                    // Freeze what the user is looking at: the next launch or
                    // close transition reuses this exact page as its image.
                    // 只在画面停稳且文字补齐的那一帧拷贝：滚动/补间中的帧是
                    // 过渡状态，每帧再复制一整屏会和音频解码抢内存带宽。
                    if glyphs_pending {seek_pages.clear();}
                    if !shell.needs_frame(now) && !glyphs_pending {
                        if ux_heap_back {
                            shell.capture_last_frame(&heap_back);
                        } else {
                            seek_pages.capture(&mut shell,fb.buf_mut(back),draw_stride);
                        }
                    }
                }
                (_, None) => {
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
            let draw_faults1 = thread_faults();
            draw_minflt = draw_faults1.0.saturating_sub(draw_faults0.0);
            draw_majflt = draw_faults1.1.saturating_sub(draw_faults0.1);
            let du = t_draw.elapsed().as_micros() as u64;
            let draw_cpu_us = draw_cpu0.map(|cpu0| thread_cpu_us().saturating_sub(cpu0)).unwrap_or(0);
            if ux_stall && prof_verbose && (du > 18_000 || poller_stage_us > 18_000 || input_stage_us > 10_000) {
                let (sync, art, chrome, list, rows_w, rows_hits, index_us) =
                    shell.drawn_library().map(|l| (l.diag_sync_us, l.diag_poll_art_us,
                        l.diag_chrome_us, l.diag_list_us, l.diag_rows_written, l.diag_rows_hit,
                        l.diag_index_us)).unwrap_or_default();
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
            let pan_start = monotonic_us();
            let ok = fb.flip(back);
            if !ok {seek_pages.clear();}
            if !ok && Instant::now() >= flip_fail_next {
                flip_fail_next = Instant::now() + Duration::from_secs(2);
                ui_diag(&format!(
                    "flip_fail front={} lit={} panel={}",
                    fb.front, display.lit, fb.panel.mode_name()
                ));
            }
            // At most one dark-screen lock frame. A failed flip must not busy-loop.
            display.submitted();
            // Commit the private lock frame BEFORE blanking. The Goodix
            // driver is a framebuffer notifier. Only blank a live panel.
            if ok && !display.lit {
                if let Some(i) = fds.iter().position(|&fd| Some(fd) == panel_fd) {
                    let gesture = shell.prefs.get("wakeDouble") == 1;
                    fb.panel.sleep(fb.fd, gesture);
                    if fb.panel.suspended() { touches[i].interrupt(); }
                    ui_diag(&format!(
                        "sleep gesture={gesture} panel={}",
                        fb.panel.mode_name()
                    ));
                }
            }
            let flip_mono_us = monotonic_us();
            let present_wall_us = flip_mono_us.saturating_sub(pan_start);
            let present_gap_us = prev_present_mono
                .map_or(0, |prev| flip_mono_us.saturating_sub(prev));
            prev_present_mono = Some(flip_mono_us);
            let present_faults = thread_faults();
            let gap_minflt = present_faults.0.saturating_sub(prev_present_faults.0);
            let gap_majflt = present_faults.1.saturating_sub(prev_present_faults.1);
            let gap_nvcsw = present_faults.2.saturating_sub(prev_present_faults.2);
            let gap_nivcsw = present_faults.3.saturating_sub(prev_present_faults.3);
            prev_present_faults = present_faults;
            if ok && display.lit {
                let next = scan_clock.presented(flip_mono_us);
                audio::reserve_flip(if shell.in_motion() { next } else { 0 });
            } else {
                scan_clock.reset();
                audio::reserve_flip(0);
            }
            last_present = Instant::now();
            presented_this = true;
            let in_motion_present = shell.in_motion();
            if ok && display.lit && in_motion_present {
                if motion_started_mono.is_none() {
                    motion_started_mono = Some(flip_mono_us);
                    motion_frames = 0;
                    motion_gap_sum = 0;
                    motion_max_gap = 0;
                    motion_max_draw = 0;
                    motion_max_flip = 0;
                    motion_max_sel = 0;
                    motion_max_poll = 0;
                    motion_max_input = 0;
                    motion_rows_w_max = 0;
                    motion_glyphs_max = 0;
                    prev_present_in_motion = false;
                }
                // 第一帧与上一次静止帧之间的间隔是空闲时间，不算掉帧。
                let gap = if prev_present_in_motion { present_gap_us } else { 0 };
                prev_present_in_motion = true;
                motion_frames = motion_frames.saturating_add(1);
                motion_gap_sum = motion_gap_sum.saturating_add(gap);
                motion_max_gap = motion_max_gap.max(gap);
                motion_max_draw = motion_max_draw.max(du);
                motion_max_flip = motion_max_flip.max(present_wall_us);
                motion_max_sel = motion_max_sel.max(sel_us);
                motion_max_poll = motion_max_poll.max(poller_stage_us);
                motion_max_input = motion_max_input.max(input_stage_us);
                let rows_w = shell.drawn_library().map_or(0, |l| l.diag_rows_written) as u64;
                motion_rows_w_max = motion_rows_w_max.max(rows_w);
                let glyphs_now = text.as_ref().map(|t| t.probe_counts().0 as u64).unwrap_or(0);
                motion_glyphs_max = motion_glyphs_max.max(glyphs_now);
                // A parked hand can sleep across several scans. Preserve the
                // raw interval, but don't run expensive stall diagnostics for
                // intentional select time on the first release frame.
                if gap.saturating_sub(window_idle_us) > 45_000 && stall_log_at.elapsed() >= Duration::from_millis(250) {
                    stall_log_at = Instant::now();
                    let (rows_w, rows_hit, list_us, idx_us, sync_us, art_us, chrome_us) =
                        shell.drawn_library().map_or((0, 0, 0, 0, 0, 0, 0), |l| {
                            (l.diag_rows_written, l.diag_rows_hit, l.diag_list_us,
                             l.diag_index_us, l.diag_sync_us, l.diag_poll_art_us, l.diag_chrome_us)
                        });
                    let (gc, gj) = text.as_ref().map(Text::probe_counts).unwrap_or_default();
                    ui_diag_fmt(format_args!(
                        "stall gap_ms={:.1} draw_ms={:.1} hold_select_us={} drawcpu_ms={:.1} flip_ms={:.1} sel_ms={:.1} input_ms={:.1} inputread_ms={:.1} inputdisp_ms={:.1} inputcpu_ms={:.1} assets_ms={:.1} cover_ms={:.1} poll_ms={:.1} pollcpu_ms={:.1} pr_ms={:.1} beat_ms={:.1} card_ms={:.1} pump_ms={:.1} idle_ms={:.1} prior_ms={:.1} tail0_ms={:.1} tail1_ms={:.1} trim_ms={:.1} script_ms={:.1} loops={} pdiag={}/{}/{}/{} act_ms={:.1} scan_ms={:.1} persist_ms={:.1} list_ms={:.1} index_ms={:.1} art_ms={:.1} chrome_ms={:.1} sync_ms={:.1} rows_w={} rows_hit={} glyphs={}/{} pending={} gapflt={}/{} drawflt={}/{} gapcsw={gap_nvcsw}/{gap_nivcsw} drawcsw={}/{} route={:?} playing={} lit={} panel={} irq={}",
                        gap as f64 / 1000.0, du as f64 / 1000.0, window_idle_us,
                        draw_cpu_us as f64 / 1000.0,
                        present_wall_us as f64 / 1000.0, sel_us as f64 / 1000.0,
                        input_stage_us as f64 / 1000.0,
                        input_read_stage_us as f64 / 1000.0,
                        input_dispatch_stage_us as f64 / 1000.0,
                        input_dispatch_cpu_us as f64 / 1000.0,
                        assets_stage_us as f64 / 1000.0,
                        cover_stage_us as f64 / 1000.0,
                        poller_stage_us as f64 / 1000.0,
                        poller_cpu_us as f64 / 1000.0, poller_refresh_us as f64 / 1000.0,
                        poller_beat_us as f64 / 1000.0, poller_card_us as f64 / 1000.0,
                        pump_async_us as f64 / 1000.0, idle_prep_us as f64 / 1000.0,
                        prior_to_loop_us as f64 / 1000.0,
                        tail_mark0 as f64 / 1000.0, tail_mark1 as f64 / 1000.0,
                        trim_stage_us as f64 / 1000.0,
                        script_stage_us as f64 / 1000.0, loops_since_present,
                        poller.diag[0], poller.diag[1], poller.diag[2], poller.diag[3],
                        actions_stage_us as f64 / 1000.0, scan_stage_us as f64 / 1000.0,
                        persist_stage_us as f64 / 1000.0, list_us as f64 / 1000.0,
                        idx_us as f64 / 1000.0, art_us as f64 / 1000.0,
                        chrome_us as f64 / 1000.0, sync_us as f64 / 1000.0,
                        rows_w, rows_hit, gc, gj, glyphs_pending as u8,
                        gap_minflt, gap_majflt, draw_minflt, draw_majflt,
                        draw_faults1.2.saturating_sub(draw_faults0.2),
                        draw_faults1.3.saturating_sub(draw_faults0.3),
                        shell.route,
                        playing, display.lit, fb.panel.mode_name(), goodix_irqs()
                    ));
                    ui_diag(&shell.debug_mem_line(now));
                }
            } else {
                prev_present_in_motion = false;
            }
            if presented_this {
                tail_mark0 = last_present.elapsed().as_micros() as u64;
            }
            if uxprobe {
                let flip_cpu_us = thread_cpu_us().saturating_sub(flip_cpu0.unwrap());
                let total_us = t_loop.elapsed().as_micros() as u64;
                let present_us = flip_mono_us.saturating_sub(pan_start);
                let since_present_us = previous_flip.replace(flip_mono_us)
                    .map_or(0, |last| flip_mono_us.saturating_sub(last));
                let input_to_flip_return_us = input_first_event_us
                    .map(|event_us| flip_mono_us.saturating_sub(event_us));
                let (capture_us, capture_count) = shell.diag_capture();
                if task_path.is_some() {
                    if loop_now_ms >= next_cache_sample {
                        shell.record_cache_sizes();
                        if let Some(worker) = &current_cover { worker.record_sizes(); }
                        shell::telemetry::count("queue", "library_writer", shell.tracks_revision,
                            usize::from(cache_writer.as_ref().is_some_and(|w| w.pending())), 0);
                        if let Some(text) = &text { text.record_cache_sizes(); }
                        next_cache_sample = loop_now_ms + if stress { 2_000 } else { 1_000 };
                    }
                }
                let lib = shell.drawn_library();
                let album = lib.map(|l| l.album_stages).unwrap_or_default();
                let state = lib.map(|l| l.frame_state()).unwrap_or([-1; 11]);
                let (glyph_count, glyph_jobs) = text.as_ref().map(Text::probe_counts).unwrap_or_default();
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
                    Route::Books => 9,
                    Route::Files => 10,
                };
                let values = [
                    frames_drawn as i64,
                    now as i64,
                    since_present_us as i64,
                    prior_to_loop_us as i64,
                    frame_gate_ms as i64,
                    loops_since_present as i64,
                    wake_code,
                    pending_events as i64,
                    if backlog_known { input_backlog_events as i64 } else { -1 },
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
                    (input_first_event_us.is_some() && invalid_times == 0) as i64,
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
                    lib.map_or(0, |l| l.diag_sync_us as i64),
                    lib.map_or(0, |l| l.diag_poll_art_us as i64),
                    lib.map_or(0, |l| l.diag_chrome_us as i64),
                    lib.map_or(0, |l| l.diag_list_us as i64),
                    draw_cpu_us as i64,
                    flip_cpu_us as i64,
                    lib.map_or(0, |l| l.diag_rows_written as i64),
                    lib.map_or(0, |l| l.diag_rows_hit as i64),
                    lib.map_or(0, |l| l.diag_index_us as i64),
                    capture_us as i64,
                    capture_count as i64,
                    lib.map_or(0, |l| l.diag_art_us as i64),
                    lib.map_or(0, |l| l.diag_text_us as i64),
                    pan_start as i64, ok as i64, touch_pos.0 as i64, touch_pos.1 as i64,
                    read_cap_hits, invalid_times, shell.input_visible() as i64,
                    state[0], state[1], state[2], state[3], state[4], state[5], state[6],
                    state[7], state[8], state[9], state[10],
                    lib.is_some_and(|l| l.chrome_rebuilt) as i64,
                    album[0] as i64, album[1] as i64, album[2] as i64,
                    album[3] as i64, album[4] as i64,
                    glyph_count as i64, glyph_jobs as i64, glyph_completed as i64, glyphs_pending as i64,
                    still_readable, gesture_moves, shell.playback.pos as i64, shell.playback.rate as i64,
                    lib.map_or(-1, |l| l.search_us), lib.map_or(-1, |l| l.search_order_hit as i64),
                    lib.map_or(-1, |l| l.search_cache_bytes() as i64),
                    shell.home_left() as i64, shell.back_dx() as i64,
                    page_latch as i64, home_wait as i64, refresh_timeout_us as i64,
                    scan_clock.next().map_or(-1, |v| v.saturating_sub(monotonic_us()) as i64),
                    gap_minflt as i64, gap_majflt as i64, draw_minflt as i64, draw_majflt as i64,
                    draw_faults1.2.saturating_sub(draw_faults0.2) as i64,
                    draw_faults1.3.saturating_sub(draw_faults0.3) as i64,
                    window_idle_us as i64,
                    poller_refresh_us as i64, poller_beat_us as i64, poller_card_us as i64,
                    pump_async_us as i64, idle_prep_us as i64, gap_nvcsw as i64, gap_nivcsw as i64,
                    lib.map_or(-1, |l| l.visible_art_pending as i64),
                    lib.map_or(-1, |l| l.rack_caption_pending as i64),
                ];
                let rec = UxFrame::pack(values);
                input_last_age_us = None;
                input_first_event_us = None;
                invalid_times = 0;
                pending_events = 0;
                read_cap_hits = 0;
                still_readable = 0;
                // Preserve UP on the actual submission. Do not end long flings on a timer.
                if gesture_phase == 3 || gesture_phase == 4 {
                    gesture_phase = if shell.needs_frame(now) { 4 } else { 0 };
                } else if gesture_phase == 5 { gesture_phase = 0; }
                if ux_frames.len() < frame_cap {
                    ux_frames.push_back(rec);
                } else {
                    // 固定内存环形：保留最近窗口，不能在长时间运行后让导出
                    // 只剩启动阶段的前几十秒。
                    ux_frames.pop_front();
                    ux_frames.push_back(rec);
                    ux_dropped = ux_dropped.saturating_add(1);
                }
            }
            window_idle_us = 0;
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
            if presented_this {
                tail_mark1 = last_present.elapsed().as_micros() as u64;
            }
            prev_prefetch_us = 0;
            if ok {
                if let Some(route) = shell.take_prefetch() {
                    if let Some(t) = text.as_mut() {
                        let prefetch_now = t0.elapsed().as_millis() as u64;
                        let start = uxprobe.then(Instant::now);
                        shell.prefetch(route, t, prefetch_now);
                        if let Some(start) = start {
                            prev_prefetch_us = start.elapsed().as_micros() as u64;
                        }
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
            dirty = departure.is_some() || (glyphs_pending && (!glyph_waiting || glyph_completed > 0));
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
    fn probe_schema_matches_fixed_record_and_preserves_original_prefix() {
        let names: Vec<_> = super::UX_FRAME_HEADER.split(',').collect();
        assert_eq!(names.len(), super::UX_FIELDS);
        assert_eq!(names[47], "album_text_us");
        assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len());
    }

    #[test]
    fn probe_records_are_compact_and_lossless_even_on_overflow() {
        use super::{UxFrame, UX_FIELDS};
        assert!(std::mem::size_of::<UxFrame>() <= 192);
        let mut ordinary = [-1; UX_FIELDS];
        ordinary[..12].copy_from_slice(&[
            i64::MIN, i64::MAX, 0, 1, -1, 63, -64, 64, -65, 8192, -8193, 1_700_000_000_000_000,
        ]);
        let compact = UxFrame::pack(ordinary);
        assert!(matches!(compact, UxFrame::Packed(_)));
        assert_eq!(compact.unpack(), ordinary);
        let large = std::array::from_fn(|i| i64::MIN + i as i64);
        let wide = UxFrame::pack(large);
        assert!(matches!(wide, UxFrame::Wide(_)));
        assert_eq!(wide.unpack(), large);

        let frames = std::collections::VecDeque::from([compact, wide]);
        let mut csv = Vec::new();
        super::write_ux_frames(&mut csv, &frames).unwrap();
        let mut rows = std::str::from_utf8(&csv).unwrap().lines();
        assert_eq!(rows.next(), Some(super::UX_FRAME_HEADER));
        for expected in [ordinary, large] {
            let row: Vec<i64> = rows.next().unwrap().split(',').map(|s| s.parse().unwrap()).collect();
            assert_eq!(row.as_slice(), expected.as_slice());
        }
        assert!(rows.next().is_none());
    }

    #[test]
    fn both_clocks_agree_and_bad_timestamps_are_unknown() {
        let real = || 1_700_000_000_000_000;
        for stamp in [995_000, real()-5000] {
            assert_eq!(super::map_event_time(stamp, 1_000_000, real), Some(995_000));
        }
        for stamp in [0, 1_000_001, real()+1, real()-2_000_000, u64::MAX] {
            assert_eq!(super::map_event_time(stamp, 1_000_000, real), None);
        }
    }

    #[test]
    fn card_fingerprint_line_is_not_a_track_and_missing_one_means_unknown() {
        use std::time::Instant;
        let root = super::MUSIC_ROOT;
        let text = format!("#r3lib {root}\n#r3card 123456789 1700000000\n{root}/a.mp3\n");
        assert_eq!(super::parse_cached(root, &text, Instant::now()).len(), 1);
        assert_eq!(super::cached_fingerprint(&text), Some(123456789));
        assert!(super::fingerprint_same(123456789, 123456789));
        assert!(super::fingerprint_same(123456789, 123456789 + 32 * 1024));
        assert!(!super::fingerprint_same(123456789, 123456789 + 65 * 1024));
        let old = format!("#r3lib {root}\n{root}/a.mp3\n");
        assert_eq!(super::parse_cached(root, &old, Instant::now()).len(), 1);
        assert_eq!(super::cached_fingerprint(&old), None);
        assert_eq!(super::cached_fingerprint("#r3card broken"), None);
    }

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

#[cfg(all(test, not(target_arch = "mips")))]
#[path = "offline_replay.rs"]
mod offline_replay;

#[cfg(test)]
mod board_tests {
    use super::*;
    use shell::Jacks::*;
    #[test]
    fn held_volume_uses_deadlines_not_kernel_repeat_or_catch_up() {
        let h = Shell::new();
        let mut b = VolumeButton::new(8, KEY_VOLUMEUP, 30, true, &h);
        assert_eq!(b.tick(429, |_| panic!()), Some(false));
        assert!(!b.repeated);
        assert_eq!(b.tick(430, |_| true), Some(true));
        assert!(b.repeated);
        assert_eq!(b.tick(529, |_| panic!()), Some(false));
        assert_eq!(b.tick(950, |_| true), Some(true));
        assert_eq!(b.next, 1050);
        assert_eq!(b.tick(1050, |_| false), None);
        assert!(!b.valid(false, &h));
    }

    #[test]
    fn volume_guard_requires_two_physical_presses_on_same_input() {
        let mut last = None;
        assert!(!volume_permitted(&mut last, 1, KEY_VOLUMEUP, 0, true));
        assert!(!volume_permitted(&mut last, 1, KEY_VOLUMEUP, 710, true));
        assert!(!volume_permitted(&mut last, 2, KEY_VOLUMEUP, 810, true));
        assert!(!volume_permitted(&mut last, 2, KEY_VOLUMEDOWN, 820, true));
        assert!(volume_permitted(&mut last, 2, KEY_VOLUMEDOWN, 1080, true));
        assert!(volume_permitted(&mut last, 2, KEY_VOLUMEUP, 1280, false));
        assert!(last.is_none());
    }

    #[test]
    fn volume_short_step_repeat_caps_and_line_output() {
        let mut h = Shell::new();
        h.prefs.set("step", 2);
        h.prefs.set("limit", 17);
        h.vol = 10;
        assert!(volume_key(&mut h, KEY_VOLUMEUP, false, 0, true, false));
        assert_eq!(h.vol, 15);
        assert!(volume_key(&mut h, KEY_VOLUMEUP, true, 400, true, false));
        assert_eq!(h.vol, 16);
        assert!(!volume_key(&mut h, KEY_VOLUMEUP, true, 500, true, false));
        assert_eq!(h.vol, 17);
        h.device.line = true;
        assert!(!volume_key(&mut h, KEY_VOLUMEDOWN, true, 650, true, false));
        assert_eq!(h.vol, 17);
        h.device.line = false;
        h.vol = 1;
        assert!(!volume_key(&mut h, KEY_VOLUMEDOWN, true, 850, true, false));
        assert_eq!(h.vol, 0);
        audio::set_volume(45);
    }

    #[test]
    fn sockets_and_remote_keys_are_fail_closed(){
        assert_eq!(shell::Jacks::detect(None,Some(1)),Unknown);
        assert_eq!(shell::Jacks::detect(Some(0),Some(0)),Empty);
        assert_eq!(shell::Jacks::detect(Some(0),Some(1)),Balanced);
        assert_eq!(shell::Jacks::detect(Some(1),Some(0)),Phones);
        assert_eq!(shell::Jacks::detect(Some(2),Some(1)),Both);
        for code in [114,115,163,164,165] {
            assert!(remote_allowed(code,true,Phones));
            assert!(remote_allowed(code,true,Both));
            assert!(!remote_allowed(code,false,Phones));
            for jack in [Unknown,Empty,Balanced]{assert!(!remote_allowed(code,true,jack))}
        }
        for code in [116,168,208,BTN_TOUCH]{assert!(!remote_allowed(code,true,Phones))}
    }
    #[test]
    fn ui_diag_preserves_previous_run_across_live_rotation() {
        let dir = std::env::temp_dir().join(format!("r3-diag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ui.log");
        let name = path.to_str().unwrap();
        std::fs::write(&path, b"short").unwrap();
        assert_eq!(open_ui_diag(name, true).unwrap().1, 5);
        let old = vec![b'a'; UI_DIAG_LIMIT as usize / 2 + 1];
        std::fs::write(&path, &old).unwrap();
        assert_eq!(open_ui_diag(name, true).unwrap().1, 0);
        let session = vec![b'b'; UI_DIAG_LIMIT as usize];
        std::fs::write(&path, &session).unwrap();
        assert_eq!(open_ui_diag(name, false).unwrap().1, 0);
        assert_eq!(std::fs::read(dir.join("ui.log.part")).unwrap(), session);
        assert_eq!(std::fs::read(dir.join("ui.log.prev")).unwrap(), old);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn saved_backlight_overrides_boot_default_and_skips_blank(){
        assert_eq!(boot_brightness(Some(26),Some(60),101),26);
        assert_eq!(boot_brightness(None,Some(0),101),60);
        assert_eq!(boot_brightness(None,Some(100),101),100);
        assert_eq!(boot_brightness(Some(-10),Some(60),101),60);
    }
}
