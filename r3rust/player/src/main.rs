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
use shell::{Action, BtDevice, Shell, Track, WifiAp};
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

fn scan_tracks(root: &str) -> Vec<Track> {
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
    out
}

const DB_PATH: &str = "/usr/data/r3dev/library.txt";

/// Path list from the last scan. Returns empty when the file is missing or
/// was written for another root.
fn load_cached(root: &str) -> Vec<Track> {
    let s = match std::fs::read_to_string(DB_PATH) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let mut lines = s.lines();
    let head = lines.next().unwrap_or("");
    if !head.starts_with("#r3lib ") || &head[7..] != root {
        return Vec::new();
    }
    lines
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
        .collect()
}

fn save_cached(root: &str, tracks: &[Track]) {
    let mut s = String::with_capacity(tracks.len() * 72 + 64);
    s.push_str("#r3lib ");
    s.push_str(root);
    s.push('\n');
    for t in tracks {
        if t.start_ms > 0 || t.end_ms > 0 {
            // CUE 分轨需要把标题、艺术家与起止时间一起存下来。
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
}

struct ScanResult {
    root: String,
    mounted: bool,
    tracks: Vec<Track>,
}

/// Scan the card off the UI thread. Waits for the card at boot and retries
/// while it is still empty, so the UI never blocks on the filesystem.
fn spawn_scan(root: String, tx: std::sync::mpsc::Sender<ScanResult>) {
    std::thread::spawn(move || {
        background_priority();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut mounted = mounted_at(MOUNT_POINT) || try_mount_card();
        let mut tracks = if mounted { scan_tracks(&root) } else { Vec::new() };
        while tracks.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(600));
            mounted = mounted_at(MOUNT_POINT) || try_mount_card();
            if mounted {
                tracks = scan_tracks(&root);
            }
        }
        mounted = mounted_at(MOUNT_POINT);
        let _ = tx.send(ScanResult {
            root,
            mounted,
            tracks,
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
    let out = cmd_out("/bin/date", &["+%H:%M|%m|%d|%u"])?;
    let out = out.trim();
    let mut it = out.split('|');
    let hm = it.next()?.to_string();
    let mo: u32 = it.next()?.parse().ok()?;
    let day: u32 = it.next()?.parse().ok()?;
    let wd: usize = it.next()?.parse().ok()?;
    let names = ["一", "二", "三", "四", "五", "六", "日"];
    let date_line = format!(
        "{}月{}日 星期{}",
        mo,
        day,
        names.get(wd.saturating_sub(1)).copied().unwrap_or("一")
    );
    Some((hm, date_line))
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

struct Poller {
    t_fast: Instant,
    t_clock: Instant,
    t_slow: Instant,
    net: Arc<Mutex<NetState>>,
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
        let mut p = Poller {
            t_fast: now - Duration::from_secs(10),
            t_clock: now - Duration::from_secs(100),
            t_slow: now - Duration::from_secs(100),
            net,
            busy_until: None,
        };
        p.refresh(sh, true);
        p
    }

    /// Returns true when a displayed value changed.
    fn refresh(&mut self, sh: &mut Shell, force: bool) -> bool {
        let before = sh.device.clone();
        let now = Instant::now();
        if let Some(t) = self.busy_until {
            if now >= t {
                sh.device.wifi_busy = false;
                sh.device.bt_busy = false;
                self.busy_until = None;
            }
        }
        if force || now >= self.t_fast {
            self.t_fast = now + Duration::from_secs(2);
            if let Some(v) = read_i64("/sys/class/power_supply/battery/capacity") {
                sh.device.battery = v.clamp(0, 100) as i32;
            }
            if let Some(s) = read_trim("/sys/class/power_supply/battery/status") {
                sh.device.charging = s == "Charging" || s == "Full";
            }
            if let Some(v) = read_i64("/sys/class/power_supply/battery/voltage_now") {
                sh.device.voltage_mv = (v / 1000) as i32;
            }
            if let Some(v) = read_i64("/sys/class/power_supply/axp_battery/temp") {
                sh.device.temp_c = v as i32;
            }
            sh.device.card_ok = mounted_at(MOUNT_POINT);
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
        if force || now >= self.t_slow {
            self.t_slow = now + Duration::from_secs(5);
            if let Some(out) = cmd_out("/usr/bin/hciconfig", &["hci0"]) {
                sh.device.bt_up = out.contains("UP RUNNING");
                if let Some(pos) = out.find("BD Address: ") {
                    let rest = &out[pos + 12..];
                    sh.device.bt_addr = rest.split_whitespace().next().unwrap_or("").to_string();
                }
            }
        }
        if force || now >= self.t_clock {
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
        "fb {}x{} virtual {}x{} bpp {} stride {}",
        fb.var.xres,
        fb.var.yres,
        fb.var.xres_virtual,
        fb.var.yres_virtual,
        fb.var.bits_per_pixel,
        fb.fix.line_length
    );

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
    spawn_scan(root.clone(), scan_tx.clone());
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
    let mut script = std::env::var("R3_SCRIPT").ok().map(|v| Script::parse(&v));
    let prof = std::env::var_os("R3_PROF").is_some();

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
    let mut pending_down = false;
    let mut touch_down = false;
    let mut cx = 0i32;
    let mut cy = 0i32;
    let mut last_x = 0i32;
    let mut last_y = 0i32;
    let mut backlight_on = true;
    // 电源键长按：按住超过 800ms 弹滑动关机页，短按仍然是息屏/亮屏。
    let mut power_down: Option<u64> = None;
    let mut power_fired = false;
    let mut next_card_check = Instant::now() + CARD_CHECK;
    let mut last_rescan = Instant::now();
    let mut dirty = true;
    let mut auto_ended = false;
    let mut first_flip = true;
    let mut dump_ticks = 0u32;
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    let mut last_progress = Instant::now() - Duration::from_secs(1);
    let mut pending_vol: Option<i32> = None;
    let mut last_vol_apply = Instant::now() - Duration::from_secs(1);
    let mut hw_vol = shell.vol;
    let mut hw_bright = shell.brightness;
    let touch_log = std::env::var_os("R3_TOUCH_LOG").is_some();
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

    let mut tp = Instant::now();
    loop {
        let now = t0.elapsed().as_millis() as u64;
        if let Some(sc) = script.as_mut() {
            if sc.active() {
                sc.tick(now, &mut shell, &mut dirty);
            }
        }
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
        shell.persist_tick();
        let animating = shell.needs_frame(now) || pending_vol.is_some();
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
        let mut tv = libc::timeval {
            tv_sec: 0,
            // 画一帧 7~9ms，62Hz 面板每帧只有 16ms，这里的等待要短一点才
            // 留得出余量；空闲时仍用长超时，不空转。
            tv_usec: if dirty || animating || script_live || power_down.is_some() {
                2_000
            } else {
                200_000
            },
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
            continue;
        }
        if prof && tp.elapsed().as_millis() > 40 {
            eprintln!("phase select+script {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();

        for &fd in &fds {
            if unsafe { libc::FD_ISSET(fd, &set) } == false {
                continue;
            }
            loop {
                let mut ev: InputEvent = unsafe { std::mem::zeroed() };
                let n = unsafe {
                    libc::read(
                        fd,
                        &mut ev as *mut InputEvent as *mut c_void,
                        size_of::<InputEvent>(),
                    )
                };
                if n != size_of::<InputEvent>() as isize {
                    break;
                }
                if ev.type_ == EV_ABS {
                    match ev.code {
                        ABS_MT_POSITION_X => cx = ev.value,
                        ABS_MT_POSITION_Y => cy = ev.value,
                        ABS_MT_TRACKING_ID => {
                            if ev.value >= 0 {
                                if !touch_down && !pending_down {
                                    pending_down = true;
                                }
                            } else if touch_down {
                                touch_down = false;
                                let n2 = t0.elapsed().as_millis() as u64;
                                shell.up(cx, cy, n2);
                                dirty = true;
                            } else {
                                pending_down = false;
                            }
                        }
                        _ => {}
                    }
                } else if ev.type_ == EV_KEY && ev.code == BTN_TOUCH {
                    if ev.value != 0 {
                        if !touch_down && !pending_down {
                            pending_down = true;
                        }
                    } else if touch_down {
                        touch_down = false;
                        let n2 = t0.elapsed().as_millis() as u64;
                        if trace {
                            eprintln!("touch up ({},{})", cx, cy);
                        }
                        shell.up(cx, cy, n2);
                        dirty = true;
                    } else {
                        pending_down = false;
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
                    let n2 = t0.elapsed().as_millis() as u64;
                    if pending_down {
                        pending_down = false;
                        touch_down = true;
                        last_x = cx;
                        last_y = cy;
                        if trace {
                            eprintln!("touch down ({},{})", cx, cy);
                        }
                        if !backlight_on {
                            backlight_on = true;
                            set_backlight_percent(hw_bright);
                        } else {
                            shell.down(cx, cy, n2);
                        }
                        dirty = true;
                    } else if touch_down {
                        let dx = (cx - last_x).clamp(-80, 80);
                        let dy = (cy - last_y).clamp(-80, 80);
                        if dx != 0 || dy != 0 {
                            last_x += dx;
                            last_y += dy;
                            shell.mv(last_x, last_y, n2);
                            dirty = true;
                        }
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

        if prof && tp.elapsed().as_millis() > 40 {
            eprintln!("phase input {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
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
        if let Ok(res) = scan_rx.try_recv() {
            shell.scanning = false;
            shell.device.card_ok = res.mounted;
            let changed = res.tracks.len() != shell.tracks.len()
                || res
                    .tracks
                    .iter()
                    .zip(shell.tracks.iter())
                    .any(|(a, b)| a.path != b.path);
            let n = res.tracks.len();
            if !res.tracks.is_empty() || shell.tracks.is_empty() {
                shell.set_tracks(res.tracks);
                // 曲库就绪后恢复上次的播放状态（只需一次；缓存曲库阶段不恢复，
                // 以免扫描后下标整体变化把队列指错）。
                if let Some(txt) = saved_state.take() {
                    shell.apply_saved(&txt);
                    // 恢复的音量要重新下发到硬件，否则 UI 与出声不一致。
                    pending_vol = Some(shell.vol);
                }
                if changed {
                    save_cached(&res.root, &shell.tracks);
                }
            }
            eprintln!(
                "scan done at {}ms: {} tracks under {} (mounted: {}, changed: {})",
                t_app.elapsed().as_millis(),
                n, res.root, res.mounted, changed
            );
            dirty = true;
        }

        if prof && tp.elapsed().as_millis() > 40 {
            eprintln!("phase actions+cover {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        // Device data every couple of seconds.
        if poller.refresh(&mut shell, false) {
            dirty = true;
        }

        // Card insert / removal.
        if Instant::now() >= next_card_check {
            next_card_check = Instant::now() + CARD_CHECK;
            let mounted = mounted_at(MOUNT_POINT);
            let present = card_present();
            if mounted && !present {
                unmount_card();
                shell.stop_playback();
                shell.device.card_ok = false;
                shell.set_tracks(Vec::new());
                eprintln!("card removed");
                dirty = true;
            } else if !mounted && present {
                if try_mount_card() {
                    shell.stop_playback();
                    shell.device.card_ok = true;
                    shell.scanning = true;
                    eprintln!("card inserted: scanning");
                    spawn_scan(root.clone(), scan_tx.clone());
                    dirty = true;
                }
            } else {
                if mounted != shell.device.card_ok {
                    shell.device.card_ok = mounted;
                    dirty = true;
                }
                if mounted
                    && shell.tracks.is_empty()
                    && !shell.scanning
                    && last_rescan.elapsed() >= Duration::from_secs(3)
                {
                    last_rescan = Instant::now();
                    shell.scanning = true;
                    spawn_scan(root.clone(), scan_tx.clone());
                }
            }
        }

        // Redraw when something changed, when animating, or ~4 fps while
        // playing so the progress bar stays honest.
        let playing = shell.playback.playing && shell.playback.total > 0;
        let draw_due = dirty
            || shell.needs_frame(now)
            || (playing && last_progress.elapsed() >= Duration::from_millis(250))
            || (last_draw.elapsed() >= Duration::from_millis(500) && first_flip);
        if prof && tp.elapsed().as_millis() > 40 {
            eprintln!("phase poller+card {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        if draw_due && last_draw.elapsed() >= Duration::from_millis(12) {
            last_draw = Instant::now();
            last_progress = Instant::now();
            // Animations are time-based, so the frame has to be drawn for the
            // moment it is actually drawn at. `now` was sampled before
            // `select`, so it is up to one timeout old; using it made the last
            // tick of a transition land short of its target.
            let now = t0.elapsed().as_millis() as u64;
            let back = 1 - fb.front;
            let t_draw = Instant::now();
            match text.as_mut() {
                Some(t) => {
                    let stride = fb.stride();
                    {
                        let mut cv = Canvas::new(fb.buf_mut(back), stride, W, H);
                        shell.draw(&mut cv, t, now);
                    }
                    // Freeze what the user is looking at: the next launch or
                    // close transition reuses this exact page as its image.
                    // 只在画面停稳的那一帧拷贝：滚动/补间中的帧是过渡状态，
                    // 每帧再复制 691KB 会和音频解码抢内存带宽（单核 SoC）。
                    if !shell.needs_frame(now) {
                        shell.capture_last_frame(fb.buf_mut(back));
                    }
                }
                None => {
                    let mut cv = Canvas::new(fb.buf_mut(back), fb.stride(), W, H);
                    cv.fill(shell.th.bg);
                }
            }
            let du = t_draw.elapsed().as_micros() as u64;
            draw_us_sum += du;
            draw_us_max = draw_us_max.max(du);
            draw_us_n += 1;
            dump_ticks += 1;
            if std::env::var_os("R3_DUMP").is_some() && (first_flip || dump_ticks % 30 == 0) {
                dump_frame(&fb, back);
            }
            if prof && tp.elapsed().as_millis() > 40 {
                eprintln!("phase draw {}ms", tp.elapsed().as_millis());
            }
            tp = Instant::now();
            let ok = fb.flip(back);
            if prof {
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
                    "first flip ok={} yoffset={} at {}ms",
                    ok,
                    fb.var.yoffset,
                    t_app.elapsed().as_millis()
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
            dirty = false;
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
