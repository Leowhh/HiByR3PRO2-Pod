//! 口袋系统 Shell：一个 APP 宿主（AppHost）。宿主负责导航、转场动画和各类
//! 覆盖层（播放器抽屉、快捷面板、锁屏、HUD、状态栏），以及所有 APP 共享的
//! 服务（主题、设备信息、播放状态、曲目、封面）。每个屏幕都是一个 `App`
//! （见 `shell/app.rs`），由 `Shell::build_app` 按需创建；APP 之间互相不可见，
//! 各自的状态不会串。
//! 绘制全部是整数运算并只经由 `canvas`/`font`；副作用以 `Action` 返回，
//! 因此同一份代码既能跑在电脑预览工具里，也能跑在设备上。

use crate::canvas::Pixel;
use crate::canvas::{blend_pixel, mix, rgb, shade, Canvas};
use crate::eq;
use crate::font::Text;
use crate::media::{
    Command, FileSource, MediaId, MediaKind, MediaMeta, MediaSource, PlaybackApi, SharedState,
    SeekRequest, Snapshot,
};
use crate::motion::*;
use crate::theme::{icon, Icon, Theme, MARGIN, PILL_H, PILL_W, STATUS_H};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// 内存余量由后台线程每秒读取一次。界面线程读 `/proc/meminfo` 单次约
/// 13–33ms，会在滚动时周期性丢帧，因此只读这里缓存的原子值。
const MEM_UNKNOWN: u32 = u32::MAX;
static MEM_AVAILABLE_KB: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(MEM_UNKNOWN);
static MEM_WATCH: std::sync::OnceLock<()> = std::sync::OnceLock::new();

fn read_mem_available_kb() -> Option<u64> {
    // 后台线程不能分配堆内存：若它被抢占时正持有分配器锁，界面线程的
    // malloc 会被反向拖住；用栈缓冲直接读 /proc/meminfo。
    let mut buf = [0u8; 2048];
    let n = unsafe {
        let fd = libc::open(
            b"/proc/meminfo\0".as_ptr() as *const libc::c_char,
            libc::O_RDONLY,
        );
        if fd < 0 {
            return None;
        }
        let n = libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len());
        libc::close(fd);
        n
    };
    if n <= 0 {
        return None;
    }
    let text = std::str::from_utf8(&buf[..n as usize]).ok()?;
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

pub fn cached_mem_available_kb() -> Option<u64> {
    let v = MEM_AVAILABLE_KB.load(Ordering::Relaxed);
    (v != MEM_UNKNOWN).then_some(v as u64)
}

pub fn start_memory_watch() {
    MEM_WATCH.get_or_init(|| {
        let _ = std::thread::Builder::new().name("r3-mem".into()).spawn(|| {
            #[cfg(target_os = "linux")]
            unsafe {
                let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            }
            loop {
                let value = read_mem_available_kb()
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(MEM_UNKNOWN);
                MEM_AVAILABLE_KB.store(value, Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
    });
}

// 本文件同时被主程序和预览工具（src/bin/render.rs 用 #[path] 引入）当作模块编译，
// 所以子模块路径写死成相对 src/ 的形式，两边解析结果才一致。
#[path = "shell/card_guard.rs"]
pub(crate) mod card_guard;
#[path = "shell/board.rs"]
pub(crate) mod board;
#[path="shell/selection.rs"]
pub(crate) mod selection;
#[path="shell/energy.rs"]
pub(crate) mod energy;
#[path = "shell/zones.rs"]
pub(crate) mod zones;
#[path="shell/timepiece.rs"]
pub(crate) mod timepiece;
#[path = "shell/writer.rs"]
pub(crate) mod writer;
#[path = "shell/telemetry.rs"]
pub(crate) mod telemetry;
#[path="shell/seek_pages.rs"]
pub(crate) mod seek_pages;
#[cfg(test)]
#[path = "shell/resume_tests.rs"]
mod resume_tests;
#[path = "shell/artwork.rs"]
mod artwork;
#[path = "shell/app.rs"]
mod app;
#[path = "shell/switcher.rs"]
mod switcher;
#[path = "shell/thumbnails.rs"]
mod thumbnails;
#[path = "shell/backdrop.rs"]
mod backdrop;
#[path="shell/preferences.rs"]
pub(crate) mod preferences;
#[path = "shell/apps/mod.rs"]
mod apps;
#[path = "shell/input/mod.rs"]
pub(crate) mod input;

include!("shell/chrome.rs");
include!("shell/apps/lock.rs");
include!("shell/apps/sheet.rs");

use app::App;
use input::{InputRequest, InputService, Outcome};
use apps::home::HomeApp;
use apps::library::LibraryApp;
#[cfg(test)]
pub(crate) use apps::library::check_fixture_views;
use apps::player::PlayerApp;
use apps::settings::SettingsApp;
use apps::clock::ClockApp;
use apps::tools::{AboutApp, BatteryApp, ConnectApp, StorageApp};

pub const W: i32 = 480;
pub const H: i32 = 720;
pub(crate) const ROOT_TITLE_SIZE: u8 = 44;

/// 主页指示条（home indicator）的 y。
/// 关机：优先用系统的 poweroff（会走 PMU 断电），失败再退回 reboot 系统调用。
pub(crate) fn power_off() {
    let _ = std::process::Command::new("/sbin/poweroff").status();
    unsafe {
        libc::sync();
        libc::reboot(libc::RB_POWER_OFF);
    }
}

/// 关机页滑块：宽 360、高 72，垂直居中偏上。
const POW_W: i32 = 360;
const POW_H: i32 = 72;
const POW_KNOB: i32 = 64;
const POW_Y: i32 = 320;
const HOME_PILL_Y: i32 = H - 12;

#[derive(Clone, PartialEq, Eq)]
pub struct Track {
    pub path: String,
    pub title: String,
    // Shared within a library generation. These always compare by content.
    pub artist: Arc<str>,
    pub ext: Arc<str>,
    pub album: Arc<str>,
    pub album_artist: Arc<str>,
    pub number:u16,
    pub disc:u16,
    pub seconds:u32,
    /// CUE 分轨起点（毫秒）；0 表示普通整轨。
    pub start_ms: u32,
    /// CUE 分轨终点（毫秒）；0 表示到文件结尾。
    pub end_ms: u32,
}

impl Track {
    pub fn from_path(p: &str) -> Track {
        Self::from_cue(p, "", "", 0, 0)
    }

    /// CUE 分轨：同一个音频文件，按时间切段。未填写的标签沿用文件名。
    pub fn from_cue(p: &str, title: &str, artist: &str, start_ms: u32, end_ms: u32) -> Track {
        let path = std::path::Path::new(p);
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_uppercase();
        let (title, artist) = (title.trim(), artist.trim());
        let (fallback_artist, fallback_title) = if title.is_empty() || artist.is_empty() {
            split_name(path.file_stem().and_then(|s| s.to_str()).unwrap_or("?"))
        } else {
            (String::new(), String::new())
        };
        Track {
            path: p.to_string(),
            title: if title.is_empty() { fallback_title } else { title.to_owned() },
            artist: if artist.is_empty() { fallback_artist.into() } else { artist.into() },
            ext: ext.into(),
            album: Arc::default(), album_artist: Arc::default(), number:0, disc:0, seconds:0,
            start_ms,
            end_ms,
        }
    }

    pub fn apply_tags(&mut self,t:&crate::metadata::Tags){
        let cue=self.start_ms!=0 || self.end_ms!=0 || self.number!=0;
        if !cue {
            if !t.title.is_empty(){self.title=t.title.clone()}
            if !t.artist.is_empty(){self.artist=Arc::from(t.artist.as_str())}
            self.number=t.number;
        }else if self.artist.is_empty(){self.artist=Arc::from(t.artist.as_str())}
        if self.album.is_empty(){self.album=Arc::from(t.album.as_str())}
        if self.album_artist.is_empty(){self.album_artist=Arc::from(t.owner.as_str())}
        self.disc=t.disc;
        self.seconds=if self.end_ms>self.start_ms {(self.end_ms-self.start_ms)/1000}
        else{t.seconds.saturating_sub(self.start_ms/1000)};
    }
    pub fn album_label(&self)->&str {if self.album.is_empty(){"未标注"}else{&self.album}}
    pub fn owner(&self)->&str {if self.album_artist.is_empty(){&self.artist}else{&self.album_artist}}
    pub fn album_id(&self)->String {
        if self.album.is_empty(){return String::new()}
        format!("{}\u{1f}{}",self.album,self.owner())
    }
    pub fn in_album(&self,key:&str)->bool {
        if self.album.is_empty(){key.is_empty()}else{key.split_once('\u{1f}')==Some((self.album.as_ref(),self.owner()))}
    }
}

/// 循环模式：关 / 列表循环 / 单曲循环。
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// 0..n 的随机数（排除 `not`），用线性同余发生器，不引第三方 crate。
fn random_below(n: usize, not: Option<usize>) -> usize {
    use std::sync::atomic::AtomicU32;
    static SEED: AtomicU32 = AtomicU32::new(0);
    let mut s = SEED.load(Ordering::Relaxed);
    if s == 0 {
        // 首次用系统时间做种子；取不到就退回固定值，仍能轮转出不同曲目。
        s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_micros() | 1)
            .unwrap_or(0x9e37_79b9);
    }
    for _ in 0..8 {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let i = (s >> 8) as usize % n;
        if Some(i) != not || n == 1 {
            SEED.store(s, Ordering::Relaxed);
            return i;
        }
    }
    SEED.store(s, Ordering::Relaxed);
    (not.unwrap_or(0) + 1) % n
}

fn split_name(stem: &str) -> (String, String) {
    let mut s = stem.replace(".-.", " - ").replace('_', " ");
    // 去掉开头的曲目序号，如 "01 "、"01. " 或 "01 - "。
    let t = s.trim_start();
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits <= 3 {
        let rest = &t[digits..];
        let rest = rest.trim_start_matches(['.', ' ', '-', '_']).trim_start();
        if !rest.is_empty() {
            s = rest.to_string();
        }
    }
    if let Some(pos) = s.find(" - ") {
        let a = s[..pos].trim();
        let ti = s[pos + 3..].trim();
        if !a.is_empty() && !ti.is_empty() {
            return (a.to_string(), ti.to_string());
        }
    }
    (String::new(), s.trim().to_string())
}

/// 扫描到的一个 Wi-Fi 热点。`saved_id` 是 wpa_supplicant 里的网络编号。
#[derive(Clone, PartialEq)]
pub struct WifiAp {
    pub ssid: String,
    pub signal: i32,
    pub secure: bool,
    pub saved: bool,
    pub saved_id: String,
}

/// 蓝牙设备（已配对或扫描发现）。
#[derive(Clone, PartialEq)]
pub struct BtDevice {
    pub mac: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DacState { Idle, Waiting, Matched, Sent, Failed, Unreadable, External }
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Jacks { #[default] Unknown, Empty, Phones, Balanced, Both }
impl Jacks {
    pub fn detect(phones:Option<i64>, bal:Option<i64>)->Self{
        match (phones,bal) {
            (Some(0),Some(0))=>Self::Empty,
            (Some(1|2),Some(0))=>Self::Phones,
            (Some(0),Some(1))=>Self::Balanced,
            (Some(1|2),Some(1))=>Self::Both,
            _=>Self::Unknown
        }
    }
    pub fn label(self)->&'static str {
        match self {
            Self::Unknown=>"检测中", Self::Empty=>"未插入耳机",
            Self::Phones=>"3.5 mm · PO", Self::Balanced=>"4.4 mm · BAL", Self::Both=>"4.4 mm · BAL"
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Device {
    pub bus:board::Bus,
    pub lamp_read:u8,
    pub applied_gain:Option<bool>,
    pub dac: DacState,
    pub jacks: Jacks,
    pub route_failed: bool,
    pub line: bool,
    pub plug_epoch: u32,
    pub wired_keys: bool,
    pub plugged: bool,
    pub battery: i32,
    pub charging: bool,
    /// 充电上限正在生效（已停充），由 `system::charge` 的写入结果决定。
    pub charge_limited: bool,
    /// USB DAC 已枚举，按“不充电”供电状态处理并禁用充电上限。
    pub usb_dac: bool,
    /// Type-C 协商一行摘要与是否建立了 PD 契约。
    pub pd_line: String,
    pub pd_ok: bool,
    pub voltage_mv: i32,
    pub temp_c: i32,
    pub wifi_up: bool,
    pub wifi_ip: String,
    pub wifi_ssid: String,
    pub wifi_busy: bool,
    pub wifi_scanning: bool,
    pub wifi_aps: Vec<WifiAp>,
    pub wireless:Option<crate::media::Wireless>,
    pub bt_up: bool,
    pub bt_addr: String,
    pub bt_busy: bool,
    pub bt_native: Option<i32>,
    pub bt_scanning: bool,
    pub bt_devices: Vec<BtDevice>,
    pub time: String,
    pub date_line: String,
    pub uptime: String,
    pub card_used: u64,
    pub card_total: u64,
    pub card_ok: bool,
    /// TF 卡的只读原因；未挂载为 None。用来在存储页解释为什么写不进去。
    pub card_ro: Option<crate::system::mounts::ReadOnly>,
    pub data_used: u64,
    pub data_total: u64,
    pub serial: String,
    pub build: String,
}

impl Default for Device {
    fn default() -> Self {
        Device {
            bus:Default::default(),lamp_read:0,applied_gain:None,
            dac: DacState::Idle,
            jacks: Jacks::Unknown,
            route_failed: false,
            line: false,
            plug_epoch: 0,
            wired_keys: false,
            plugged: false,
            battery: 100,
            charging: false,
            charge_limited: false,
            usb_dac: false,
            pd_line: "未接入".into(),
            pd_ok: false,
            voltage_mv: -1,
            temp_c: i32::MIN,
            wifi_up: false,
            wifi_ip: String::new(),
            wifi_ssid: String::new(),
            wifi_busy: false,
            wifi_scanning: false,
            wifi_aps: Vec::new(),
            wireless:None,
            bt_up: false,
            bt_addr: String::new(),
            bt_busy: false,
            bt_native: None,
            bt_scanning: false,
            bt_devices: Vec::new(),
            time: "17:54".into(),
            date_line: "12月10日 星期四".into(),
            uptime: "2 分钟".into(),
            card_used: 139_400_000_000,
            card_total: 255_800_000_000,
            card_ok: true,
            card_ro: None,
            data_used: 0,
            data_total: 0,
            serial: "8bae2bfe8496c40".into(),
            build: env!("R3_SYSTEM_VERSION").into(),
        }
    }
}

pub struct DiagFlags<'a>(&'a Shell);

impl std::fmt::Display for DiagFlags<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.0;
        let drag = match s.drag {
            Drag::None => "none",
            Drag::Pending => "pending",
            Drag::App => "app",
            Drag::Window => "window",
            Drag::Detail { .. } => "detail",
            Drag::SheetOpen { .. } => "sheet_open",
            Drag::SheetClose { .. } => "sheet_close",
            Drag::Modal { .. } => "modal",
            Drag::Unlock { .. } => "unlock",
            Drag::Chip { .. } => "chip",
            Drag::Slide { .. } => "slide",
        };
        write!(f,
            "surf={} detail={} modal={} sheet={} input={} drag={drag}",
            s.surface.is_some() as u8,
            s.detail.is_some() as u8,
            s.modal_p,
            s.sheet_p,
            s.input.active() as u8)
    }
}

/// 所有屏幕。新增 APP 时在末尾追加一个变体。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Home,
    Library,
    NowPlaying,
    Settings,
    Connect,
    Battery,
    Clock,
    Storage,
    About,
    Books,
    Files,
}

#[derive(Clone, Debug)]
pub enum Action {
    Line(bool,u32),
    Volume(i32),
    Brightness(i32),
    /// 均衡器开关、各段增益（dB）与生效的预放大（dB）。
    Eq {
        on: bool,
        gains: [i8; eq::BANDS],
        preamp: i8,
    },
    Wifi(bool),
    Bt(bool),
    Theme(bool),
    /// 重新扫描附近热点。
    WifiScan,
    /// 连接已保存的网络（按 wpa_supplicant 的网络编号）。
    WifiSelect { id: String },
    /// 连接新网络：`open` 为开放热点，不需要密码。
    WifiConnect { ssid: String, psk: String, open: bool },
    /// 重新扫描蓝牙设备。
    BtScan,
    BtAuto(bool),
    BtLevel(String,i32),
    BtForget(String),
    /// 配对并连接一个蓝牙设备。
    BtPair { mac: String },
    /// 连接或断开一个已配对设备。
    BtLink { mac: String, connect: bool },
    HomeLayout(String),
    Favorites(String),
    Preferences(String), Collections(String),LyricOffsets(String),Backup(String),Rescan,
    /// 用户确认了一个新的本地时间。宿主写系统时钟并回写 RTC。
    SetClock(i64),
    /// 按需网络校时。失败只记事件，不改时间。
    NtpSync,
}

/// 宿主自己拥有的可点区域（页面返回键、快捷面板里的两行）。
#[derive(Clone, Copy, PartialEq)]
enum IconId {
    Back,
    Mini,
    PlayPause,
    Quick(usize),
}

#[derive(Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// 四周各外扩 d 像素：手指稍微滑出控件仍算按住。
    pub fn inflated(&self, d: i32) -> Rect {
        Rect {
            x: self.x - d,
            y: self.y - d,
            w: self.w + 2 * d,
            h: self.h + 2 * d,
        }
    }
}

pub(crate) fn lerp_rect(a: Rect, b: Rect, t: i32) -> Rect {
    Rect {
        x: lerp(a.x, b.x, t),
        y: lerp(a.y, b.y, t),
        w: lerp(a.w, b.w, t),
        h: lerp(a.h, b.h, t),
    }
}

#[derive(Clone, Copy)]
struct Surface {
    route: Route,
    rect: Rect,
    p: i32,
    anim: Option<Spring>,
}

use crate::motion::{pixels, follow, finish};
const SHEET_H: i32 = 658;

// One transient detail-page frame. Never pop navigation while a
// finger can still reverse, and never put an intermediate frame in the cache.
struct DetailSlide {
    route: Route,
    dx: i32,
    release: Option<Release>,
    frame: Vec<Pixel>,
}

/// 当前触摸由谁持有。
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    /// 去向未定的触摸：可能是点按、系统手势，或稍后转交给 APP。
    Pending,
    /// APP 接管了这次触摸（`App::touch_down` / `App::drag_begin` 返回 true）。
    App,
    /// 底边跟手或最近应用卡片。
    Window,
    Detail { x0:i32 },
    /// 下拉状态栏打开快捷面板。
    SheetOpen { y0: i32 },
    /// 下滑收起快捷面板。
    SheetClose { y0: i32, p0: i32 },
    /// 下拉播放器抽屉。
    Modal { y0: i32, p0: i32, moved: bool },
    /// Returning to the starting point after a swipe is not a transport tap.
    Unlock { y0: i32, p0: i32, moved: bool },
    /// 快捷面板里的开关。
    Chip { rect: Rect, id: IconId },
    /// 快捷面板里的亮度/音量条拖动。
    Slide { vol: bool, rect: Rect, active: bool },
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    None,
    Left,
    Bottom,
}

#[derive(Clone, Copy, PartialEq)]
enum HudKind {
    Volume,
    Brightness,
}

/// 只有缺封面时，缓存才随主屏壁纸变化。
pub(crate) struct Art {
    key: String,
    fallback: Option<i32>,
    big: Arc<Vec<Pixel>>,
    player: std::sync::OnceLock<Vec<Pixel>>,
}

/// 解码后封面的边长，像素按 XRGB8888 存储。
pub(crate) const ART_B: i32 = 336;

pub(crate) struct AdjacentCover {
    pub path: String,
    pub image: Option<crate::cover::Cover>,
    pub probe_only: bool,
}

pub struct Shell {
    pub(crate) prefs:preferences::Preferences,
    pub(crate) backup:Option<String>,
    pub(crate) collection:preferences::Collection,
    pub route: Route,
    switcher: switcher::Switcher,
    pub home_page: i32,
    pub page_off: i32,
    page_anim: Option<Tween>,
    pub sel: usize,
    pub vol: i32,
    po_volume:Option<i32>,
    bt_level:Option<i32>,
    pub brightness: i32,
    /// 均衡器开关与各段增益（dB），声卡线程读的是 `eq` 模块里的同一份值。
    last_lab:bool,
    pub effects_route:i32,
    pub eq_on: bool,
    pub eq_gains: [i8; eq::BANDS],
    /// 预放大档位（索引进 `eq::PREAMP_MODES`，0 = 自动）。
    pub eq_preamp: usize,
    /// 随机播放与循环模式：由播放页控制，续播策略也在宿主里。
    pub shuffle: bool,
    pub repeat: Repeat,
    /// 音乐库排序方式（索引进音乐库的 `SORT_LABELS`），随状态文件持久化。
    pub lib_sort: u8,
    /// 搜索历史，最新的在前，最多 10 条，随状态文件持久化。
    pub search_hist: Vec<String>,
    /// 当前播放队列（`tracks` 的全局下标）。从专辑/歌手/搜索结果点歌时
    /// 由音乐库传入，“下一首”只在这个队列里走；播放页的列表展示的也是它。
    pub queue: Vec<usize>,
    play_next: Option<usize>,
    thumbnail_revision:u64,
    favorites:std::collections::BTreeMap<String,std::collections::BTreeSet<u32>>,
    favorites_rev:u64,
    /// 播放状态快照：每帧从播放服务同步，APP 只读不写。
    pub playback: Snapshot,
    pub waveform: Option<[u8;crate::media::BINS]>,
    /// 播放服务句柄（独立线程）。预览工具不注入，只展示 fixture 快照。
    pb_api: Option<Arc<dyn PlaybackApi>>,
    pb_state: Option<Arc<SharedState>>,
    pb_gen: u32,
    /// seek 之后的一小段时间里进度条要停在目标位置：解码线程还没落位，
    /// 直接读 `state.pos` 会闪回旧值（暂停时甚至一直停在旧值）。
    /// 记单调时钟而不是 `now`：`now` 只在绘制帧更新，暂停久了就严重滞后。
    seek_hold: Option<(u32, std::time::Instant, Arc<SeekRequest>)>,
    sync_seek: bool,
    /// 最新媒体命令预期的代次。连续点歌、划掉播放卡、重播可能同时排队。
    await_gen: Option<u32>,
    /// 已经提示过的播放错误序号，用来避免同一条错误反复弹。
    err_seq_seen: u32,
    /// 底部文本提示（内容, 出现时刻）。用单调时钟，暂停时也能正常计时。
    toast: Option<(String, std::time::Instant)>,
    /// 连续多少首没能正常打开（几乎全是 0 时长），用来防止坏文件无限跳。
    fail_streak: u32,
    /// 播放状态的持久化文件；为空表示不持久化（预览工具）。
    persist_path: Option<String>,
    state_writer: Option<writer::LatestWriter<(String, String)>>,
    last_snapshot: Option<String>,
    write_failed: Arc<std::sync::atomic::AtomicBool>,
    /// 恢复态：UI 上有曲目信息，但解码器还没真正加载。
    restored: bool,
    /// 本次运行已经起点播/切歌。启动扫描完成时不得再用旧 state 接管播放。
    session_started: bool,
    /// 恢复的断点秒数，用户点播放后从这里继续。
    resume_sec: u32,
    /// 加载完成后要补的一次 seek（曲目刚加载时 total 还是 0，不能立刻 seek）。
    pending_seek: Option<(u32, std::time::Instant)>,
    /// 上次写盘时的关键状态，用来判断要不要立即落盘。
    last_key: (usize, bool, u8, bool, i32, u8),
    last_write: std::time::Instant,
    pub device: Device,
    lamp:board::Lamp,
    pub gain_epoch:Option<u32>,
    /// 不可变曲目快照。曲库发布时整体替换，后台搜索可安全持有同一 Arc，
    /// 不需要在 UI 线程复制 5000 条路径和标题。
    pub tracks: Arc<Vec<Track>>,
    /// Physical scan boundary. Synthetic libraries may instead infer a common base.
    pub library_root: Option<String>,
    /// 每次 `set_tracks` 发布递增；用于丢弃旧曲库上的搜索结果。
    pub tracks_revision: u64,
    pub scanning: bool,
    pub scan_job:Arc<selection::Scan>,
    pub scan_summary:String,
    pub slideshow:selection::Slideshow,
    pub th: Theme,
    now: u64,
    surface: Option<Surface>,
    modal_p: i32,
    // Resolve after the source app returns its borrowed slot, then keep
    // the route fixed across redraws, direction changes and re-grabs.
    shared_track: Option<bool>,
    shared_label: Vec<Pixel>,
    /// 播放器抽屉是从哪个页面拉起来的（收起时画在底下）。
    player_link:Option<(Route,Route)>,
    modal_from: Route,
    modal_anim: Option<Release>,
    sheet_p: i32,
    sheet_bottom: bool,
    detail: Option<DetailSlide>,
    parent_frame: Option<(Route,usize,Vec<Pixel>)>,
    sheet_anim: Option<Release>,
    /// 宿主自己的按压状态：页面返回键、快捷面板里的行。
    pressed: Option<(IconId, Rect, u64)>,
    drag: Drag,
    /// 本次触摸起点落在哪条屏幕边缘（系统手势的方向意图）。
    edge: Edge,
    /// 触摸起点与按下时刻，系统边缘手势和点按判定都用它。
    tx0: i32,
    ty0: i32,
    t_down: u64,
    /// 触摸速度（px/ms * 16，已平滑），用于判定甩动。
    gvx: i32,
    gvy: i32,
    gx: i32,
    gy: i32,
    gt: u64,
    /// 最近约 100ms 的真实输入样本（event-time ms, x, y），仅新手势路径使用。
    touch_velocity: crate::motion::TouchVelocity,
    gesture_window: bool,
    hud: Option<(HudKind, u64)>,
    art: Option<Art>,
    cover_revision: u64,
    /// 当前曲目的内嵌封面（路径 key、ART_B² 像素、主色）。
    pub cover: Option<(String, Arc<Vec<Pixel>>, (Pixel, Pixel))>,
    /// Playback window only. An empty result suppresses repeated speculative
    /// reads while visible, never an actual playback request.
    pub(crate) adjacent_covers: Vec<AdjacentCover>,
    pub(crate) player_cover_pending: bool,
    /// 下一帧显示后要预渲染快照的 APP，这样点按启动动画一开始就有热快照。
    prefetch: Option<Route>,
    /// 锁屏进度：1024 = 完全锁住，0 = 已解锁。
    pub saver_since:Option<u64>,
    pub lock: i32,
    lock_anim: Option<Release>,
    /// 系统输入浮层（软键盘 + 拼音输入法），所有 APP 共用。
    input: InputService,
    /// 关机页：`Some(pos)` 表示正在显示，`pos` 是滑块位置 0..1024。
    power: Option<i32>,
    power_drag: bool,

    home_snap: Option<Vec<Pixel>>,
    home_dim_snap: Option<Vec<Pixel>>,
    // Filtered rows belonging to the full-size dim buffer, including when
    // that buffer is parked in home_spares for the next snapshot.
    home_filter: Vec<Pixel>,
    // The soft copy is stored as a small grid under memory pressure.
    // Park invalid images for reuse, never for presentation.
    home_spares: [Option<Vec<Pixel>>; 2],
    /// 用户实际看到的上一个画面（按 APP 存），再次打开时显示离开时的
    /// 那一帧（类似 iOS 的冻结画面）。
    last_frames: Vec<(Route, crate::canvas::WindowPreview)>,
    draw_serial: u64,
    rendering_snapshot: bool,
    // Temporarily lend a settled frame to the window compositor. Only
    // the painted system strips need a backup, not another entire frame.
    window_loan: Option<(Route, usize)>,
    window_strips: Vec<Pixel>,
    last_library_capture: Option<(u64,usize)>,
    pub(crate) diag_capture_us: u64,
    pub(crate) diag_capture_count: u32,
    /// R3_PROF 下打印慢帧的二级拆分；默认关闭，不影响正常绘制。
    pub(crate) diag_prof: bool,
    /// 仅含占位字形的快照需要补画，正常快照不轮询。
    home_retry: Option<SnapshotRetry>,
    last_input: u64,
    snap: Option<Vec<Pixel>>,
    snap_route: Option<Route>,
    snap_cache: Vec<(Route, Vec<Pixel>)>,
    /// 因含占位字形而跳过的 APP 快照及其字形代次。
    snap_retry: Vec<(Route, SnapshotRetry)>,
    /// 压力回收节流：避免后台预热与封面解码反复创建/释放同一份快照。
    last_mem_trim: Option<std::time::Instant>,
    /// /proc/meminfo 最多每秒读取一次，避免空闲主循环反复打开文件。
    next_mem_check: Option<std::time::Instant>,
    mem_available_kb: Option<u64>,
    /// 最近一次触摸/输入活动时间；内存回收只在停手 1.5s 后触发，避免滚动中
    /// 释放桌面大缓冲造成丢帧。
    last_activity_ms: Option<u64>,
    actions: Vec<Action>,
    // Only the launcher is permanent. A temporarily borrowed slot must not
    // be mistaken for an unopened app during a nested callback.
    apps: [Option<Box<dyn App>>; APP_ROUTES.len()],
    borrowed: [bool; APP_ROUTES.len()],
    retired: Vec<Box<dyn App>>,
    thumbnails: thumbnails::Thumbnails,
}

const APP_ROUTES: [Route; 11] = [
    Route::Home, Route::Library, Route::NowPlaying, Route::Settings, Route::Connect,
    Route::Battery, Route::Clock, Route::Storage, Route::About, Route::Books, Route::Files,
];

impl Shell {
    fn build_app(route: Route) -> Box<dyn App> {
        match route {
            Route::Home => Box::new(HomeApp::new()),
            Route::Library => Box::new(LibraryApp::new()),
            Route::NowPlaying => Box::new(PlayerApp::new()),
            Route::Settings => Box::new(SettingsApp::new()),
            Route::Connect => Box::new(ConnectApp::new()),
            Route::Battery => Box::new(BatteryApp::new()),
            Route::Clock => Box::new(ClockApp::new()),
            Route::Storage => Box::new(StorageApp::new()),
            Route::About => Box::new(AboutApp::new()),
            Route::Books | Route::Files => Box::new(apps::shelf::Shelf::new(route)),
        }
    }

    fn slot(&self, route: Route) -> Option<usize> {
        APP_ROUTES.iter().position(|&r| r == route)
    }

    fn resident(&self, route: Route) -> bool {
        self.slot(route).is_some_and(|i| self.apps[i].is_some())
    }

    pub(crate) fn diag_capture(&self) -> (u64, u32) {
        (self.diag_capture_us, self.diag_capture_count)
    }

    pub(crate) fn drawn_library(&self) -> Option<&LibraryApp> {
        let app = self.apps[self.slot(Route::Library)?].as_ref()?;
        let lib = app.as_any()?.downcast_ref::<LibraryApp>()?;
        (lib.draw_serial == self.draw_serial && self.draw_serial != 0).then_some(lib)
    }

    pub(crate) fn input_visible(&self) -> bool { self.input.active() }

    /// Charge a shared full-size image to current_cover only. While waiting for a
    /// different track, its placeholder and the previous cover can both be live.
    fn cover_cache_bytes(&self) -> (usize, usize, usize) {
        let current = self.cover.as_ref().map(|(_, px, _)| px);
        let art = self.art.as_ref();
        let other = art.filter(|a| !current.is_some_and(|px| Arc::ptr_eq(px, &a.big)));
        let bytes = crate::canvas::PIXEL_BYTES;
        (current.map_or(0, |px| px.len() * bytes),
         other.map_or(0, |a| a.big.len() * bytes),
         art.and_then(|a| a.player.get()).map_or(0, |p| p.len() * bytes))
    }

    fn adjacent_bytes(&self) -> usize {
        self.adjacent_covers.iter().filter_map(|a| a.image.as_ref())
            .map(|c| c.px.len() * crate::canvas::PIXEL_BYTES).sum()
    }

    pub(crate) fn record_cache_sizes(&self) {
        let generation = self.tracks_revision;
        let buffers = [&self.home_snap, &self.home_dim_snap, &self.snap,
                       &self.home_spares[0], &self.home_spares[1]];
        let bytes = buffers.iter().map(|s| s.as_ref().map_or(0, |p| p.len() * crate::canvas::PIXEL_BYTES)).sum::<usize>()
            + self.home_filter.capacity() * crate::canvas::PIXEL_BYTES
            + self.last_frames.iter().map(|(_, p)| p.bytes()).sum::<usize>()
            + self.snap_cache.iter().map(|(_,p)| p.len() * crate::canvas::PIXEL_BYTES).sum::<usize>();
        let count = buffers.iter().filter(|s| s.is_some()).count() + self.last_frames.len() + self.snap_cache.len();
        telemetry::count("cache", "snapshots", generation, count, bytes);
        telemetry::count("cache", "window_strips", generation, usize::from(self.window_loan.is_some()),
                         self.window_strips.capacity() * crate::canvas::PIXEL_BYTES);
        let (cards, pixels) = self.switcher.thumbnail_usage();
        telemetry::count("cache", "recent_cards", generation, cards, pixels);
        telemetry::count("queue", "state_writer", generation,
                         usize::from(self.state_writer.as_ref().is_some_and(|w| w.pending())), 0);
        let (cover, art, scaled) = self.cover_cache_bytes();
        telemetry::count("cache", "current_cover", self.cover_revision, usize::from(cover != 0), cover);
        telemetry::count("cache", "adjacent_covers", generation, self.adjacent_covers.len(), self.adjacent_bytes());
        telemetry::count("cache", "player_art", self.cover_revision, usize::from(art != 0), art);
        telemetry::count("cache", "scaled_player_art", generation, usize::from(scaled != 0), scaled);
        if let Some(lib) = self.slot(Route::Library).and_then(|i| self.apps[i].as_ref())
            .and_then(|app| app.as_any()).and_then(|a| a.downcast_ref::<LibraryApp>()) {
            lib.record_cache_sizes();
        }
    }

    /// Explicit use (rendering an app, navigation or input) can start it.
    fn with_app<R>(&mut self, route: Route, f: impl FnOnce(&mut dyn App, &mut Shell) -> R) -> Option<R> {
        let i = self.slot(route)?;
        if self.borrowed[i] { return None; }
        if self.apps[i].is_none() {
            self.retired.retain(|app| app.id() != route);
            if route == Route::Library {
                self.thumbnails = Default::default();
            }
            let mut app = Self::build_app(route);
            // An evicted shelf restored from a recent card bypasses Home::open.
            if matches!(route, Route::Files | Route::Books) && self.recent_contains(route) {
                app.shortcut(self, 0, self.now);
            }
            self.apps[i] = Some(app);
        }
        self.with_live_app(route, f)
    }

    /// Polling, cleanup and shared services must never relaunch a closed page.
    fn with_live_app<R>(&mut self, route: Route, f: impl FnOnce(&mut dyn App, &mut Shell) -> R) -> Option<R> {
        let i = self.slot(route)?;
        let mut app = self.apps[i].take()?;
        self.borrowed[i] = true;
        if route == Route::Library { app.set_art_paper(self.prefs.get("paper")); }
        let r = f(app.as_mut(), self);
        self.borrowed[i] = false;
        self.apps[i] = Some(app);
        Some(r)
    }

    fn each_app(&mut self, mut f: impl FnMut(&mut dyn App, &mut Shell)) {
        for route in APP_ROUTES {
            self.with_live_app(route, &mut f);
        }
    }

    fn retire_app(&mut self, route: Route) {
        if route == Route::Home { return; }
        let Some(i) = self.slot(route) else { return };
        if let Some(app) = self.apps[i].take() {
            // The departure still draws its own preview. Free large lists
            // and shut down workers at rest, outside the release frame.
            self.retired.push(app);
        }
        if self.prefetch == Some(route) { self.prefetch = None; }
        if self.window_loan.is_some_and(|(r, _)| r == route) {
            self.window_strips.clear();
        } else if self.snap_route == Some(route) {
            self.snap_route = None;
            self.snap = None;
        }
        self.snap_retry.retain(|(r, _)| *r != route);
        self.snap_cache.retain(|(r, _)| *r != route);
        self.last_frames.retain(|(r, _)| *r != route);
        if route == Route::Library { self.last_library_capture = None; }
        if route == Route::NowPlaying {
            if let Some(art) = &mut self.art { art.player.take(); }
            self.adjacent_covers.clear();
            self.player_cover_pending = false;
        }
        if route == Route::Settings {
            self.prefs.audition = None;
            self.lamp_clear();
            if self.last_lab { eq::monitor(None); self.last_lab = false; }
        }
    }

    fn collect_retired(&mut self) {
        if self.drag == Drag::None && !self.switcher.animating() && self.surface.is_none()
            && self.detail.is_none() && self.modal_anim.is_none() {
            self.retired.clear();
        }
    }

    pub fn new() -> Shell {
        Shell {
            route: Route::Home,
            home_page: 0,
            page_off: 0,
            page_anim: None,
            sel: 0,
            vol: 5,
            po_volume:None,bt_level:None,
            brightness: 84,
            last_lab:false,
            effects_route:0,
            eq_on: false,
            eq_gains: [0; eq::BANDS],
            eq_preamp: 0,
            shuffle: false,
            // 默认列表循环：播到队列末尾继续从头放，避免“放完这首就停住”。
            repeat: Repeat::All,
            // 默认按标题拼音序：字母索引只在有序列表里才有意义。
            lib_sort: 1,
            search_hist: Vec::new(),
            queue: Vec::new(),
            play_next: None,
            thumbnail_revision:0,
            backup:None,prefs:Default::default(),collection:Default::default(),
            favorites:Default::default(),
            favorites_rev:0,
            playback: Snapshot::default(),
            waveform: None,
            pb_api: None,
            pb_state: None,
            pb_gen: 0,
            seek_hold: None,
            sync_seek: std::env::var_os("R3_UX_SEEK_SYNC").is_none_or(|v| v != "0"),
            await_gen: None,
            err_seq_seen: 0,
            toast: None,
            fail_streak: 0,
            persist_path: None,
            state_writer: None,
            last_snapshot: None,
            write_failed: Arc::default(),
            restored: false,
            session_started: false,
            resume_sec: 0,
            pending_seek: None,
            last_key: (usize::MAX, false, 0, false, -1, 0),
            last_write: std::time::Instant::now(),
            device: Device::default(),
            lamp:Default::default(),gain_epoch:None,
            tracks: Arc::new(Vec::new()),
            library_root: None,
            tracks_revision: 0,
            scanning: false,
            scan_job:Default::default(),scan_summary:String::new(),slideshow:Default::default(),
            th: Theme::dark(),
            now: 0,
            surface: None,
            modal_p: 0,
            shared_track: None,
            shared_label: Vec::new(),
            player_link:None,
            modal_from: Route::Library,
            saver_since:None,
            lock: 1024,
            lock_anim: None,
            power: None,
            power_drag: false,
            input: InputService::new(),
            modal_anim: None,
            sheet_p: 0,
            sheet_bottom: false,
            detail: None,
            parent_frame: None,
            sheet_anim: None,
            pressed: None,
            drag: Drag::None,
            edge: Edge::None,
            tx0: 0,
            ty0: 0,
            t_down: 0,
            gvx: 0,
            gvy: 0,
            gx: 0,
            gy: 0,
            gt: 0,
            touch_velocity: crate::motion::TouchVelocity::new(),
            gesture_window: std::env::var_os("R3_UX_LEGACY").map(|v| v != "1").unwrap_or(true)
                && std::env::var_os("R3_UX_GESTURE").map(|v| v != "0").unwrap_or(true),
            hud: None,
            art: None,
            cover_revision: 0,
            cover: None,
            adjacent_covers: Vec::new(),
            player_cover_pending: false,
            prefetch: None,
            home_snap: None,
            home_dim_snap: None,
            home_filter: Vec::new(),
            home_spares: [None, None],
            switcher: Default::default(),
            last_frames: Vec::new(),
            draw_serial: 0,
            rendering_snapshot: false,
            window_loan: None,
            window_strips: Vec::new(),
            last_library_capture:None,
            diag_capture_us: 0,
            diag_capture_count: 0,
            diag_prof: std::env::var_os("R3_PROF").is_some(),
            home_retry: None,
            last_input: 0,
            snap: None,
            snap_route: None,
            snap_cache: Vec::new(),
            snap_retry: Vec::new(),
            last_mem_trim: None,
            next_mem_check: None,
            mem_available_kb: None,
            last_activity_ms: None,
            actions: Vec::new(),
            apps: APP_ROUTES.map(|r| (r == Route::Home).then(|| Self::build_app(r))),
            borrowed: [false; APP_ROUTES.len()],
            retired: Vec::new(),
            thumbnails: Default::default(),
        }
    }

    pub fn restore_favorites(&mut self,text:&str){
        self.favorites.clear();
        for line in text.lines(){
            if let Some((stamp,path))=line.split_once('\t'){
                if let Ok(ms)=stamp.parse::<u32>(){self.favorites.entry(path.to_owned()).or_default().insert(ms);}
            }
        }
        self.favorites_rev=self.favorites_rev.wrapping_add(1);
    }
    fn is_favorite(&self,t:&Track)->bool{
        self.favorites.get(&t.path).is_some_and(|v|v.contains(&t.start_ms))
    }
    fn liked(&self)->bool{
        self.playback.track_index().and_then(|i|self.tracks.get(i)).is_some_and(|t|self.is_favorite(t))
    }
    fn toggle_like(&mut self){
        let Some(i)=self.playback.track_index() else{
            self.show_toast("请先将歌曲加入曲库".into());return;
        };
        self.toggle_track_like(i);
    }
    fn toggle_track_like(&mut self,i:usize){
        let Some(t)=self.tracks.get(i) else{
            self.show_toast("请先将歌曲加入曲库".into());return;
        };
        if t.path.contains(['\n','\r']) {self.show_toast("文件名含换行，无法收藏".into());return;}
        let set=self.favorites.entry(t.path.clone()).or_default();
        if !set.insert(t.start_ms){set.remove(&t.start_ms);}
        if set.is_empty(){self.favorites.remove(&t.path);}
        self.favorites_rev=self.favorites_rev.wrapping_add(1);
        let mut text=String::new();
        for (path,times) in &self.favorites{
            for ms in times{use std::fmt::Write;let _=writeln!(text,"{ms}\t{path}");}
        }
        self.push_action(Action::Favorites(text));
        self.invalidate_player_frame();
    }

    fn invalidate_player_frame(&mut self) {
        if self.window_loan.is_some_and(|(r,_)| r == Route::NowPlaying) {
            // The frozen window may finish its animation, but no longer
            // has a valid original frame to restore into the cache.
            self.window_strips.clear();
        } else if self.snap_route == Some(Route::NowPlaying) {
            self.snap_route = None;
        }
        self.last_frames.retain(|(r,_)|*r!=Route::NowPlaying);
        self.snap_cache.retain(|(r,_)|*r!=Route::NowPlaying);
    }

    pub fn actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// 归档即将显示的那一帧。之后的打开/关闭转场复用它，缩放的那一页
    /// 就是用户最后看到的画面，而不是过期的启动快照。
    pub fn capture_last_frame(&mut self, buf: &[Pixel]) {
        self.capture_rows(buf,W as usize,0);
    }

    fn capture_rows(&mut self, buf:&[Pixel], stride:usize, first_row:i32)->bool {
        if std::env::var_os("R3_UX_CAPTURE").is_some_and(|v| v == "0") {
            return false;
        }
        if self.switcher.active() || self.surface.is_some() || self.detail.is_some()
            || self.sheet_p > 0
            || (self.modal_p > 0 && self.modal_p < 1024)
            || self.lock > 0
            || self.input.active()
            || self.route == Route::Home
        {
            return false;
        }
        if stride<W as usize || buf.len()<stride.saturating_mul(H as usize) {
            return false;
        }
        self.return_window();
        let t = std::time::Instant::now();
        let measure = telemetry::start();
        let route = self.route;
        let n = (W * H) as usize;
        let copy_into = |dst:&mut [Pixel],start:usize| {
            if stride==W as usize {
                dst[start..n].copy_from_slice(&buf[start..n]);
            } else {
                for (d,s) in dst[start..n].chunks_exact_mut(W as usize)
                    .zip(buf.chunks_exact(stride).skip(start/W as usize)) {
                    d.copy_from_slice(&s[..W as usize]);
                }
            }
        };
        if route==Route::Library {
            self.last_library_capture=self.with_app(route,|app,_|app.depth()).map(|n|(self.draw_serial,n));
        } else {
            self.last_library_capture=None;
        }
        self.diag_capture_count = self.diag_capture_count.wrapping_add(1);
        // A live capture supersedes both the preheated page and any window
        // used to open it. Keep at most one untagged working buffer.
        let warm = self.take_cached_snapshot(route);
        if self.snap_route == Some(route) {
            self.snap_route = None;
        }
        let bytes = crate::canvas::PIXEL_BYTES;
        if let Some(i) = self.last_frames.iter().position(|(r, _)| *r == route) {
            self.last_frames[i..].rotate_left(1);
            let (_, dst) = self.last_frames.last_mut().unwrap();
            if let Some(raw) = dst.raw_mut() {
                let start = first_row.clamp(0, H) as usize * W as usize;
                copy_into(raw, start);
                self.diag_capture_us = t.elapsed().as_micros() as u64;
                telemetry::finish(measure, "ui", "snapshot_copy", self.tracks_revision, 1, (n-start)*bytes, true);
                return true;
            }
            // A switch from the deck can bypass icon prefetch. Replace the
            // packed frame in full, including rows above the dirty region.
            self.last_frames.pop();
        }
        let recycled = if self.last_frames.len() >= 2 {
            let (_, old) = self.last_frames.remove(0);
            telemetry::count("evict", "last_frame", self.tracks_revision, 1, old.bytes());
            old.into_raw()
        } else {
            None
        };
        let reuse = recycled.or(warm).or_else(|| {
            if self.snap_route.is_none() { self.snap.take() } else { None }
        });
        let frame = if let Some(mut frame) = reuse {
            copy_into(&mut frame, 0);
            frame
        } else if stride == W as usize {
            buf[..n].to_vec()
        } else {
            let mut frame = vec![0; n];
            copy_into(&mut frame,0);
            frame
        };
        self.last_frames.push((route, frame.into()));
        self.diag_capture_us = t.elapsed().as_micros() as u64;
        telemetry::finish(measure, "ui", "snapshot_copy", self.tracks_revision, 1, n*bytes, true);
        true
    }

    fn has_frame(&self, route: Route) -> bool {
        self.last_frames.iter().any(|(r, _)| *r == route)
    }

    fn last_frame_for(&self, route: Route) -> Option<&Vec<Pixel>> {
        let frame = self.last_frames
            .iter()
            .find(|(r, _)| *r == route)
            .and_then(|(_, b)| b.raw());
        telemetry::Cache::LastFrames.lookup(frame.is_some());
        frame
    }

    pub fn refresh_mem_available(&mut self) {
        if let Some(kb) = crate::shell::cached_mem_available_kb() {
            self.mem_available_kb = Some(kb);
        }
    }

    pub fn note_activity(&mut self, now: u64) {
        self.last_activity_ms = Some(now);
    }

    /// 系统内存吃紧时回收可重建的路由冻结帧和非活跃快照。
    /// 默认开启；R3_MEM_TRIM=0 仅供 A/B 回归关闭。
    /// 当前 APP 状态、home_snap、播放队列和封面均保留，转场期间不清理。
    pub fn maybe_trim_memory(&mut self, now: u64) {
        self.collect_retired();
        if std::env::var_os("R3_MEM_TRIM").map(|v| v == "0").unwrap_or(false) {
            return;
        }
        // Pressure can arrive while parked on the lock screen or player.
        // Release off-screen previews independently of the active surface.
        if !self.switcher.active() && (self.lock == 1024 || self.modal_p == 1024)
            && self.mem_available_kb.is_some_and(|kb| kb < 9 * 1024)
            && self.last_activity_ms.is_none_or(|t| now.saturating_sub(t) >= 1500)
        {
            self.switcher.trim_pressure(self.mem_available_kb.unwrap());
            // These are disposable startup images, never the current
            // window. Keep the launcher ready for the next unlock.
            if self.lock == 1024 && !self.snap_cache.is_empty() {
                let released = self.snap_cache.iter()
                    .map(|(_, b)| b.capacity() * crate::canvas::PIXEL_BYTES).sum();
                telemetry::count("evict", "locked_warm_pages", self.tracks_revision,
                    self.snap_cache.len(), released);
                self.snap_cache.clear();
            }
        }
        if !self.shell_in_motion() && !self.input.active() && self.sheet_p == 0
            && self.last_activity_ms.is_none_or(|t| now.saturating_sub(t) >= 1500)
            && self.mem_available_kb.is_some_and(|kb| kb < 9 * 1024)
            && self.last_mem_trim.is_none_or(|t| t.elapsed().as_secs() >= 5)
        {
            self.reclaim_inactive_apps(self.mem_available_kb.unwrap() < 7 * 1024);
        }
        if self.switcher.active() || self.page_anim.is_some()
            || self.modal_anim.is_some()
            || self.sheet_anim.is_some()
            || self.surface.is_some()
            || self.sheet_p > 0
            || self.modal_p > 0
            || self.lock > 0
            || self.input.active()
            || self.last_activity_ms.is_some_and(|t| now.saturating_sub(t) < 1_500)
        {
            return;
        }
        // Throttle eviction, not measurement. The memory peak while
        // loading a cover or scanning the SD card can be very short.
        if self.last_mem_trim.is_some_and(|t| t.elapsed().as_secs() < 5)
            || self.mem_available_kb.map_or(true, |kb| kb >= 9 * 1024) {
            return;
        }
        let t_discard = std::time::Instant::now();
        self.with_app(Route::Home, |app,_|app.discard_transient());
        let discard_us = t_discard.elapsed().as_micros() as u64;
        let previews = self.switcher.trim_pressure(self.mem_available_kb.unwrap());
        let released = previews + self.snap_cache.iter().map(|(_, b)| b.len() * crate::canvas::PIXEL_BYTES).sum::<usize>()
            + self.home_dim_snap.as_ref().map_or(0, |b| b.len() * crate::canvas::PIXEL_BYTES)
            + self.home_filter.capacity() * crate::canvas::PIXEL_BYTES
            + self.home_spares.iter().flatten().map(|b| b.len() * crate::canvas::PIXEL_BYTES).sum::<usize>()
            + self.last_frames.iter().map(|(_, b)| b.bytes()).sum::<usize>()
            + self.snap.as_ref().map_or(0, |b| b.len() * crate::canvas::PIXEL_BYTES);
        telemetry::count("evict", "pressure_trim", self.tracks_revision,
                         self.snap_cache.len() + self.last_frames.len(), released);
        self.snap_cache.clear();
        self.snap_retry.clear();
        self.home_spares = [None, None];
        self.home_dim_snap = None;
        self.home_filter = Vec::new();
        // last_frames/snap 只用于再次进入 APP 的冻结画面，丢掉后可走实时绘制。
        // home_snap 保留：它是桌面转场背景，重建会带来明显长帧。
        self.parent_frame=None;
        self.window_loan = None;
        self.last_frames.clear();
        self.snap = None;
        self.snap_route = None;
        self.last_mem_trim = Some(std::time::Instant::now());
        // next_mem_check 保留字段兼容旧测试；内存采样改由后台线程完成。
        self.next_mem_check = Some(std::time::Instant::now() + std::time::Duration::from_millis(160));
        if discard_us > 5_000 {
            crate::ui_diag(&format!(
                "memdiscard discard_ms={:.1} released={}",
                discard_us as f64 / 1000.0, released
            ));
        }
        if std::env::var_os("R3_MEMTRIM_LOG").is_some() {
            eprintln!("memtrim released_estimate={released} route={:?}", self.route);
        }
    }

    /// QA 低频资源账目，仅在 R3_MEMPROF 开启时由主循环调用。
    pub fn debug_mem_line(&self, now: u64) -> String {
        let pixels = |v: &Option<Vec<Pixel>>| v.as_ref().map_or(0, |b| b.len() * crate::canvas::PIXEL_BYTES);
        let home = pixels(&self.home_snap) + pixels(&self.home_spares[0]);
        let dim = pixels(&self.home_dim_snap) + pixels(&self.home_spares[1])
            + self.home_filter.capacity() * crate::canvas::PIXEL_BYTES;
        let last = self.last_frames.iter().map(|(_, b)| b.bytes()).sum::<usize>();
        let snap = pixels(&self.snap);
        let strips = self.window_strips.capacity() * crate::canvas::PIXEL_BYTES;
        let snap_cache = self.snap_cache.iter().map(|(_, b)| b.len() * crate::canvas::PIXEL_BYTES).sum::<usize>();
        let (cover, big, scaled) = self.cover_cache_bytes();
        let art = big + scaled + self.adjacent_bytes();
        let (cards, previews) = self.switcher.thumbnail_usage();
        let mut app_bytes = self.thumbnails.bytes();
        for app in self.apps.iter().flatten().chain(&self.retired) {
            app_bytes += app.debug_mem_bytes();
        }
        format!(
            "memprof t={now} route={:?} home={home} dim={dim} last={}@{last} snap={snap} snapcache={}@{snap_cache} cover={cover} art={art} app={app_bytes} previews={cards}@{previews} strips={strips}",
            self.route,
            self.last_frames.len(),
            self.snap_cache.len(),
        )
    }

    /// 强制显示某个屏幕（预览/调试用，无动画）。
    pub fn preview_route(&mut self, route: Route) {
        self.detail=None;
        self.route = route;
        // A direct preview skips the usual first draw but is still an open
        // application, including when used as another page's return target.
        self.with_app(route, |_, _| ());
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.modal_p = if route == Route::NowPlaying { 1024 } else { 0 };
        self.modal_anim = None;
        self.sheet_p = 0;
        self.sheet_anim = None;
        self.surface = None;
        self.home_retry = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.drag = Drag::None;
    }

    pub fn preview_page(&mut self, page: i32) {
        self.home_page = page;
        self.page_off = -page * W;
    }

    pub fn preview_settings_scroll(&mut self, v: i32) {
        self.with_app(Route::Settings, |app, _host| app.debug_scroll(v));
    }

    /// 预览工具用：直接进设置的某个二级页（0 根页 / 1 Wi-Fi / 2 蓝牙 /
    /// 3 显示 / 4 声音 / 5 电量 / 6 存储 / 7 关于）。
    pub fn preview_settings_page(&mut self, v: i32) {
        self.with_app(Route::Settings, |app, _host| app.debug_page(v));
    }

    /// 预览工具用：切到音乐库的某个分类（0 歌曲 / 1 专辑 / 2 歌手 / 3 文件夹）。
    pub fn preview_library_tab(&mut self, v: i32) {
        self.with_app(Route::Library, |app, _host| app.debug_tab(v));
    }

    /// 预览工具用：给音乐库塞一个搜索关键字。
    pub fn preview_library_query(&mut self, q: &str) {
        let q = q.to_string();
        self.with_app(Route::Library, move |app, host| {
            app.on_input(host, Some(q))
        });
    }

    /// 预览工具用：直接进入音乐库的搜索历史视图。
    pub fn preview_library_history(&mut self, hist: Vec<String>) {
        self.search_hist = hist.clone();
        self.with_app(Route::Library, move |app, _host| {
            app.debug_history(hist)
        });
    }

    /// 预览工具用：直接拉起系统输入浮层，可选预敲一串按键。
    pub fn preview_input(&mut self, req: InputRequest, typed: &str) {
        let now = self.now;
        self.input.open(self.route, req, now);
        self.input.debug_type(typed);
    }

    /// 预览工具用：直接摆出“正在播放第 i 首”的快照（不经过播放服务）。
    pub fn preview_playback(&mut self, i: usize, pos: u32, total: u32, rate: u32) {
        if let Some(tr) = self.tracks.get(i) {
            self.playback.media = Some(Arc::new(MediaMeta {
                id: MediaId::Track(i),
                title: tr.title.clone(),
                artist: tr.artist.to_string(),
                art_key: tr.path.clone(),
                ext: tr.ext.to_string(),
                kind: MediaKind::Local,
            }));
        }
        self.playback.playing = true;
        self.playback.pos = pos;
        self.playback.total = total;
        self.playback.rate = rate;
    }

    pub fn preview_sheet(&mut self, p: i32) {
        self.sheet_anim=None;
        self.sheet_bottom=false;
        self.sheet_p = p;
    }

    pub fn preview_modal(&mut self, p: i32) {
        self.preview_route(Route::Library);
        self.modal_from = Route::Library;
        self.shared_track = None;
        self.modal_p = p;
        self.route = if p >= 1024 {
            Route::NowPlaying
        } else {
            Route::Library
        };
    }

    pub fn preview_launch(&mut self, route: Route, p: i32) {
        self.route = Route::Home;
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.snap_route = None;
        self.home_retry = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.surface = Some(Surface {
            route,
            rect: self.app_origin(route),
            p,
            anim: None,
        });
    }

    pub fn preview_close(&mut self, p: i32) {
        let route = self.route;
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.snap_route = None;
        self.home_retry = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.surface = Some(Surface {
            route,
            rect: self.app_origin(route),
            p,
            anim: None,
        });
        self.route = Route::Home;
    }

    /// 是否正在显示关机页。
    pub fn power_open(&self) -> bool {
        self.power.is_some()
    }

    /// 长按电源键后打开滑动关机页。
    pub fn open_power(&mut self) {
        self.cancel_touch();
        self.finish_preview();
        self.switcher.reset();
        self.power = Some(0);
        self.power_drag = false;
    }

    /// 立即锁屏（开机与电源键用），并清掉进行中的触摸。
    pub fn lock_now(&mut self, _now: u64) {
        self.finish_preview();
        self.switcher.reset();
        self.saver_since=None;
        self.detail=None;
        self.lock = 1024;
        self.lock_anim = None;
        self.input.close();
        self.sheet_p = 0;
        self.sheet_anim = None;
        self.modal_p = 0;
        self.modal_anim = None;
        self.surface = None;
        self.cancel_app_touch();
        self.pressed = None;
        self.drag = Drag::None;
        self.route = Route::Home;
        self.home_page = 0;
        self.page_off = 0;
    }


    /// 在空闲时刻把桌面需要的缓存（背景、图标、快照）建好，这样第一次解锁
    /// 或启动 APP 时已经够快。背景和图标缓存现在由桌面 APP 自己持有，画一遍
    /// 快照就会触发构建。
    pub fn precompute_home(&mut self, font: &mut Text) {
        // The first trim pass is gated by the lock. Use the background
        // sampler instead of blocking the UI thread on /proc/meminfo.
        if let Some(kb) = crate::shell::cached_mem_available_kb() {
            self.mem_available_kb = Some(kb);
        }
        if self.home_snap.is_none() {
            self.render_home_snapshot(font);
        }
        // The sampler cannot see allocations between successive warmups.
        // Budget each retained screen at its real depth, leaving headroom
        // above the eviction threshold. Settings and Library can warm at idle.
        let mut available = self.mem_available_kb.unwrap_or(u64::MAX);
        let frame_kb = (W * H) as u64 * crate::canvas::PIXEL_BYTES as u64 / 1024;
        for route in [Route::Clock, Route::Settings, Route::Library] {
            if available < 10 * 1024 + frame_kb {
                break;
            }
            if !self.resident(route) { continue; }
            let count = self.snap_cache.len();
            self.cache_snapshot(route, font);
            if self.snap_cache.len() > count {
                available -= frame_kb;
            }
        }
    }

    pub fn take_prefetch(&mut self) -> Option<Route> {
        self.prefetch.take()
    }

    /// Prepare actual first-screen masks without creating either application.
    /// The startup worker is bounded. Idle passes resume with smaller batches.
    pub(crate) fn prepare_first_labels(&self, font: &mut Text) {
        LibraryApp::prepare_header(self, font, true);
        SettingsApp::prepare_root(self, font, true);
    }

    /// 帧已翻转：渲染手指按着的那个 APP 的快照，不会拖慢用户正看到的画面。
    pub fn prefetch(&mut self, route: Route, font: &mut Text, now: u64) {
        // A press can become a page swipe, or invalidate the saved frame
        // before the flip. Only an actual launch may render a missing page.
        if let Some((_, frame)) = self.last_frames.iter_mut().find(|(r, _)| *r == route) {
            frame.restore();
        }
        // A press may precede the first idle timeout. Start the letters
        // after the flip, but don't instantiate Settings on a cancelled tap.
        if route == Route::Settings && !self.resident(route) && self.surface.is_none() {
            SettingsApp::prepare_root(self, font, true);
        }
        if route == Route::Library && !self.resident(route) && self.surface.is_none() {
            LibraryApp::prepare_header(self, font, true);
        }
        if self.surface.is_none_or(|s| s.route != route) { return; }
        if self.last_frame_for(route).is_some() || self.activate_snapshot(route) {
            if let Some(mut s) = self.surface {
                if s.route == route && s.anim.is_none() && s.p == 0 {
                    s.anim = Some(Spring::new(0, 1024, 0, now));
                    self.surface = Some(s);
                }
            }
            return;
        }
        let started = std::time::Instant::now();
        self.render_snapshot(route, font);
        let render_ms = started.elapsed().as_millis() as u64;
        if let Some(mut s) = self.surface {
            if s.route == route && s.anim.is_none() && s.p == 0 {
                s.anim = Some(Spring::new(0, 1024, 0, now.saturating_add(render_ms)));
                self.surface = Some(s);
            }
        }
    }

    /// 封面线程送来了新封面。
    pub fn set_cover(&mut self, key: String, px: impl Into<Arc<Vec<Pixel>>>, pal: (Pixel, Pixel)) {
        self.return_window();
        // A drawer can consume the new cover before the library is visible.
        // Then the key and even art.is_some() match the old placeholder.
        self.cover_revision = self.cover_revision.wrapping_add(1);
        self.cover = Some((key, px.into(), pal));
        self.art = None;
        self.invalidate_home();
        self.snap = None;
        self.snap_route = None;
        self.last_frames.retain(|(r, _)| *r != Route::Library && *r != Route::NowPlaying);
        self.snap_retry.retain(|(r, _)| *r != Route::Library && *r != Route::NowPlaying);
        self.snap_cache
            .retain(|(r, _)| *r != Route::Library && *r != Route::NowPlaying);
    }

    /// 桌面布局变了：转场复用的桌面快照已经过期。
    pub(crate) fn invalidate_home(&mut self) {
        self.home_retry = None;
        // A second invalidation at the end of a slide must not drop spares
        // already parked on release. Never consult these as a screenshot.
        let keep = self.mem_available_kb.is_some_and(|kb| kb>=9*1024);
        if keep {
            if let Some(buf)=self.home_snap.take() { self.home_spares[0]=Some(buf); }
            if let Some(dim)=self.home_dim_snap.take() { self.home_spares[1]=Some(dim); }
        } else {
            self.home_snap=None;
            self.home_dim_snap=None;
            self.home_spares=[None,None];
            self.home_filter = Vec::new();
        }
    }

    fn take_home_buffer(&mut self, dim: bool) -> Vec<Pixel> {
        let valid=if dim { &mut self.home_dim_snap } else { &mut self.home_snap };
        let mut buf=valid.take().or_else(||self.home_spares[dim as usize].take())
            .unwrap_or_default();
        let compact = dim && self.mem_available_kb.is_some_and(|kb| kb < 9 * 1024);
        if dim && buf.len() != (W * H) as usize {
            self.home_filter.clear();
        }
        if compact && buf.capacity() > backdrop::GRID_LEN { buf = Vec::new(); }
        buf.resize(if compact { backdrop::GRID_LEN } else { (W * H) as usize }, 0);
        buf
    }

    pub fn restore_grid(&mut self, text:&str)->bool {
        let ok=self.with_app(Route::Home, |app,_|app.restore_grid(text)).unwrap_or(false);
        if ok {self.invalidate_home();}
        ok
    }

    /// 恢复桌面布局（主程序读配置文件后调用）。
    pub fn set_home_layout(&mut self, widget_bottom: bool, order: [usize; 4]) {
        self.with_app(Route::Home, |app, _host| {
            app.set_home_layout(widget_bottom, order)
        });
        self.invalidate_home();
    }

    /// 预览工具用：直接显示桌面编辑态。
    pub fn preview_home_edit(&mut self) {
        self.with_app(Route::Home, |app, _host| app.debug_home_edit());
    }

    // The scanner emits (path, cue start) order. A song can already be playing
    // from the warm cache while the background scan discovers sibling folders.
    pub(crate) fn publish_scan(&mut self, tracks: Vec<Track>) {
        if self.tracks.is_empty() {
            self.set_tracks(tracks);
            return;
        }
        let find = |i:usize| {
            let old=self.tracks.get(i)?;
            tracks.binary_search_by(|t| t.path.cmp(&old.path).then(t.start_ms.cmp(&old.start_ms))).ok()
        };
        let current=self.playback.track_index();
        let updated=current.and_then(find);
        let selected=find(self.sel).unwrap_or(0);
        let next=self.play_next.and_then(find);
        let queue=if self.queue.len()==self.tracks.len() && self.queue.iter().copied().eq(0..self.tracks.len()) {
            (0..tracks.len()).collect()
        } else {
            self.queue.iter().copied().filter_map(find).collect()
        };
        if let Some(i)=updated {
            if let Some(meta)=self.playback.media.as_mut(){
                let m=Arc::make_mut(meta);
                m.id=MediaId::Track(i);
                // 同路径文件重扫后标签/CUE 起止或扩展名可能已变化，
                // 不能只改 id，否则正在播放页与断点快照一直显示旧元数据。
                if let Some(tr)=tracks.get(i){
                    m.title=tr.title.clone();
                    m.artist=tr.artist.to_string();
                    m.ext=tr.ext.to_string();
                    m.art_key=tr.path.clone();
                }
            }
        }else if current.is_some(){
            self.pending_seek=None;
            self.stop_playback();
        }
        self.sel=selected;
        self.set_tracks(tracks);
        self.queue=queue;
        self.play_next=next;
    }

    pub fn set_tracks(&mut self, tracks: Vec<Track>) {
        self.return_window();
        self.play_next = None;
        // 曲库重新扫描后下标可能整体变化，旧队列作废，下次播放时重建。
        if tracks.len() != self.tracks.len()
            || tracks.iter().zip(self.tracks.iter()).any(|(a, b)| a.path != b.path || a.start_ms != b.start_ms)
        {
            self.queue.clear();
        }
        self.thumbnails = Default::default();
        if !self.tracks.is_empty() && !self.resident(Route::Library) {
            crate::shell::input::replace_user_words(Vec::new);
        }
        self.tracks = Arc::new(tracks);
        self.tracks_revision = self.tracks_revision.wrapping_add(1);
        self.adjacent_covers.clear();
        // A rescan may replace an embedded image at the same path. Do not
        // recycle that image into either side of a new carousel.
        if self.cover.take().is_some() {
            self.art = None;
            self.cover_revision = self.cover_revision.wrapping_add(1);
            self.invalidate_home();
        }
        // 让各 APP 修正自己的状态（例如音乐库把滚动位置钳回列表范围）。
        self.each_app(|app, host| app.on_tracks_changed(host));
        self.snap = None;
        self.snap_route = None;
        self.switcher.trim();
        self.last_frames.retain(|(r, _)| *r != Route::Library && *r != Route::NowPlaying);
        self.snap_retry.retain(|(r, _)| *r != Route::Library && *r != Route::NowPlaying);
        self.snap_cache
            .retain(|(r, _)| *r != Route::Library && *r != Route::NowPlaying);
    }

    /// 显示一次音量/亮度浮层。
    fn show_hud(&mut self, kind: HudKind, now: u64) {
        self.hud = Some((kind, now + 1400));
    }

    // ---- 播放状态持久化（Sprint 1 FR-1.1） ---------------------------------

    /// 指定状态文件；为空表示不持久化（预览工具）。
    /// 这里不立刻写盘：启动阶段曲库还没就绪，写了会用空状态覆盖上次的记录。
    pub fn set_persist_path(&mut self, path: &str) {
        self.persist_path = Some(path.to_string());
        self.last_snapshot = None;
        self.state_writer = if std::env::var_os("R3_UX_SAVE").is_none_or(|v| v != "0") {
            let failed = self.write_failed.clone();
            writer::LatestWriter::new("r3-state", move |(path, text): (String, String)| {
                if let Err(e) = writer::replace(&path, &text) {
                    failed.store(true, Ordering::Release);
                    eprintln!("state write failed: {e}");
                }
            }).map_err(|e| eprintln!("state writer unavailable: {e}")).ok()
        } else { None };
        self.last_write = std::time::Instant::now();
    }

    /// 生成状态文本。队列等于整个曲库时只存标记，不存几千条路径。
    fn persist_text(&self) -> String {
        let cur = self.playback.track_index().unwrap_or(self.sel);
        // 分轨的 pos 是"本轨内"位置，落盘要还原成文件绝对秒数。
        let pos = self.playback.pos / self.playback.rate.max(1) + self.cue_offset_sec();
        let rep = match self.repeat {
            Repeat::Off => 0u8,
            Repeat::All => 1,
            Repeat::One => 2,
        };
        let all = self.queue.len() == self.tracks.len()
            && self.queue.iter().enumerate().all(|(i, q)| *q == i);
        let mut s = String::with_capacity(256);
        s.push_str("v1\n");
        s.push_str(&format!("active={}\n",u8::from(self.playback.playing && !self.device.line && self.device.wireless.is_none())));
        s.push_str(&format!("cur={}\n", cur));
        s.push_str(&format!("sel={}\n", self.sel));
        s.push_str(&format!("pos={}\n", pos));
        s.push_str(&format!("shuffle={}\n", u8::from(self.shuffle)));
        s.push_str(&format!("repeat={}\n", rep));
        s.push_str(&format!("sort={}\n", self.lib_sort));
        for h in &self.search_hist {
            s.push_str("sh=");
            s.push_str(h);
            s.push('\n');
        }
        s.push_str(&format!("vol={}\nvolume_role=po\n", self.wired_volume()));
        s.push_str(&format!("queue_all={}\n", u8::from(all)));
        if !all {
            // 大队列按曲目下标存：排序后的“全部歌曲”动辄几千条，
            // 一条路径一行会把状态文件写到几百 KB，每次切歌都落盘太伤卡。
            // 同一份音频可包含多条 CUE 分轨。只保存路径会把它们全都恢复为
            // 第一轨。复用现有的下标格式，普通短队列仍按路径跨扫描恢复。
            if self.queue.len() >= 64 || self.queue.iter().any(|&i| {
                self.tracks.get(i).is_some_and(|t| t.start_ms > 0 || t.end_ms > 0)
            }) {
                s.push_str("qidx=");
                for (i, q) in self.queue.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    s.push_str(&q.to_string());
                }
                s.push('\n');
            } else {
                for q in &self.queue {
                    if let Some(tr) = self.tracks.get(*q) {
                        s.push_str("q=");
                        s.push_str(&tr.path);
                        s.push('\n');
                    }
                }
            }
        }
        s
    }

    /// 原子落盘：先写 .tmp 再 rename，避免断电留下半个文件。
    fn persist_write(&mut self) {
        // A temporary file must never overwrite the indexed track's resume point.
        if self.direct_file().is_some() {return;}
        let Some(path) = self.persist_path.clone() else {
            return;
        };
        let text = self.persist_text();
        if self.write_failed.swap(false, Ordering::AcqRel) || self.last_snapshot.as_ref() != Some(&text) {
            if let Some(writer) = &self.state_writer {
                writer.submit((path, text.clone()));
            } else if let Err(e) = writer::replace(&path, &text) {
                eprintln!("state write failed: {e}");
                return;
            }
            self.last_snapshot = Some(text);
        }
        self.last_key = self.persist_key();
        self.last_write = std::time::Instant::now();
    }

    fn persist_key(&self) -> (usize, bool, u8, bool, i32, u8) {
        let rep = match self.repeat {
            Repeat::Off => 0u8,
            Repeat::All => 1,
            Repeat::One => 2,
        };
        (self.sel, self.playback.playing, rep, self.shuffle, self.vol, self.lib_sort)
    }

    /// 每帧调用：切歌/暂停/切模式立即写，其余最多 5 秒一次。
    pub fn persist_tick(&mut self) {
        // 曲库还没就绪时不要写：否则会用空状态覆盖上次的断点记录。
        if self.persist_path.is_none() || self.tracks.is_empty() {
            return;
        }
        if self.persist_key() == self.last_key
            && (self.last_write.elapsed().as_secs() < 5 || self.drag != Drag::None || self.needs_frame(self.now)) {
            return;
        }
        self.persist_write();
    }

    /// 立即提交最新快照，退出时由 writer 排空。
    pub fn persist_now(&mut self) {
        self.persist_write();
    }

    /// 启动时先恢复不依赖曲库下标 的偏好；队列与断点等扫描完成后再恢复。
    /// 这些字段只在启动阶段写入，避免扫描完成时覆盖用户已经进行的操作。
    pub fn apply_saved_prefs(&mut self, text: &str) {
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "shuffle" => self.shuffle = v == "1",
                "repeat" => {
                    self.repeat = match v.parse().unwrap_or(0u8) {
                        1 => Repeat::All,
                        2 => Repeat::One,
                        _ => Repeat::Off,
                    }
                }
                "vol" => {
                    if let Ok(v) = v.parse::<i32>() {
                        self.vol = v.clamp(0, self.cap());
                    }
                }
                "sort" => {
                    if let Ok(v) = v.parse::<u8>() {
                        self.lib_sort = v.min(3);
                    }
                }
                "sh" => self.search_hist.push(v.to_string()),
                _ => {}
            }
        }
    }

    /// 曲库就绪后恢复上次的队列、曲目与断点（只执行一次）。
    /// `session_started` 表示用户已在扫描完成前点歌或切模式；此时旧快照
    /// 不能再接管当前播放，否则会把进度/曲目重置，并重新进入未加载的恢复态。
    pub fn apply_saved(&mut self, text: &str) {
        if self.prefs.get("resume")==0||self.restored || self.session_started || self.tracks.is_empty() {
            return;
        }
        let mut cur: Option<usize> = None;
        let mut sel: Option<usize> = None;
        let mut pos = 0u32;
        let mut queue_all = false;
        let mut paths: Vec<String> = Vec::new();
        let mut idxs: Option<Vec<usize>> = None;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "cur" => cur = v.parse().ok(),
                "sel" => sel = v.parse().ok(),
                "pos" => pos = v.parse().unwrap_or(0),
                "queue_all" => queue_all = v == "1",
                "q" => paths.push(v.to_string()),
                "qidx" => {
                    idxs = Some(v.split(',').filter_map(|x| x.parse().ok()).collect());
                }
                _ => {}
            }
        }
        if queue_all {
            self.queue = (0..self.tracks.len()).collect();
        } else if let Some(ix) = idxs {
            // 下标队列：曲库被重新扫描后越界项直接丢弃。
            self.queue = ix
                .into_iter()
                .filter(|i| *i < self.tracks.len())
                .collect();
        } else {
            let mut q = Vec::with_capacity(paths.len());
            for p in &paths {
                if let Some(i) = self.tracks.iter().position(|t| &t.path == p) {
                    q.push(i);
                }
            }
            self.queue = q;
        }
        let cur_idx = cur.filter(|i| *i < self.tracks.len());
        if let Some(i) = cur_idx {
            let tr = &self.tracks[i];
            self.sel = i;
            self.playback.media = Some(Arc::new(MediaMeta {
                id: MediaId::Track(i),
                title: tr.title.clone(),
                artist: tr.artist.to_string(),
                art_key: tr.path.clone(),
                ext: tr.ext.to_string(),
                kind: MediaKind::Local,
            }));
            self.playback.playing = false;
            self.playback.ended = false;
            if self.prefs.get("resume")==1{pos=tr.start_ms/1000;}
            // 时长要等真正加载才知道；先用 44.1k 把断点秒数显示出来。
            self.playback.rate = 44_100;
            // 快照按文件绝对秒保存。解码器未加载时 UI 也要使用轨内相对位置，
            // 否则 persist_tick 每次重启都会再叠加一次分轨起点。
            self.playback.pos = pos.saturating_sub(tr.start_ms / 1000).saturating_mul(44_100);
            self.playback.total = 0;
            self.resume_sec = pos;
            self.restored = true;
            if self.prefs.get("auto")==1&&text.lines().any(|l|l=="active=1"){self.toggle_play()}
        } else if let Some(i) = sel.filter(|i| *i < self.tracks.len()) {
            self.sel = i;
        }
        self.last_key = (usize::MAX, false, 0, false, -1, 0);
    }

    // Legacy snapshots mixed LO and PO. Never reuse a loud LO setting on
    // the first PO boot. A user-set PO value is independent thereafter.
    pub(crate) fn migrate_volume(&mut self,text:&str)->bool {
        if text.lines().any(|l|l=="volume_role=po") {return false;}
        self.vol=self.vol.min(15).min(self.cap());
        true
    }

    pub fn hud_volume(&mut self, v: i32, now: u64) {
        if self.device.line {return;}
        self.vol = v.clamp(0, self.cap());
        self.show_hud(HudKind::Volume, now);
    }

    pub fn hud_brightness(&mut self, v: i32, now: u64) {
        self.brightness = v.clamp(0, 100);
        self.show_hud(HudKind::Brightness, now);
    }

    /// 底部文本提示（播放错误等），2.4 秒后自动消失。
    pub(crate) fn show_toast(&mut self, text: String) {
        self.toast = Some((text, std::time::Instant::now()));
    }

    /// 某个 APP 是否还欠帧（自己的滚动惯性、补间）。
    fn hidden_clock(&self,route:Route)->bool{
        matches!(route, Route::Clock|Route::Home) && (self.route!=route || self.saver_since.is_some()
            || self.detail.is_some() || self.surface.is_some() || self.sheet_p > 0 || self.modal_p > 0)
    }
    pub(crate) fn home_left(&self)->i32{
        self.apps.iter().flatten().find_map(|app|app.home_left()).unwrap_or(-999)
    }
    pub(crate) fn back_dx(&self)->i32{
        if let Some(d)=&self.detail{return d.dx}
        -1
    }
    pub(crate) fn tracking_home_page(&self, now: u64) -> bool {
        self.route==Route::Home && matches!(self.drag,Drag::App|Drag::None) && self.lock==0
            && self.sheet_p==0 && self.modal_p==0 && self.surface.is_none()
            && self.apps.iter().flatten().any(|a|a.id()==Route::Home && a.tracking_page(now))
    }
    fn home_deck_ready(&self)->bool{
        self.apps.iter().flatten().any(|a|a.id()==Route::Home && a.deck_ready())
    }
    fn app_animating(&self, route: Route, now: u64) -> bool {
        if self.switcher.active() || self.hidden_clock(route) {return false}
        self.apps
            .iter()
            .flatten()
            .any(|a| a.id() == route && a.animating(now))
    }

    /// True while the shell still owes the screen a frame.
    ///
    /// Tweens are only finalized (route switch, `surface` release, HUD clear)
    /// inside `draw` -> `tick_anims`. So a live tween has to keep the loop
    /// awake even after its time is up: testing `!done(now)` here made the
    /// driver stop one frame early, leaving the player mid-transition — a
    /// scaled snapshot on screen, `surface` still set, and every touch
    /// ignored — until some unrelated redraw (battery poll, progress tick)
    /// happened to finalize it.
    pub(crate) fn frame_due(&self, now: u64) -> bool {
        self.switcher.animating() || self.detail.as_ref().is_some_and(|d| d.release.is_some()) || self.page_anim.is_some()
            || self.modal_anim.is_some()
            || self.sheet_anim.is_some()
            || self.surface.map(|s| s.anim.is_some()).unwrap_or(false)
            || (self.surface.is_some() && self.drag!=Drag::None &&
                now.saturating_sub(self.last_input)>1200)
            || self.lock_anim.is_some()
            || self.prefetch.is_some()
            || self.input.animating()
            || self.hud.is_some_and(|(_, until)| now >= until)
            || self.toast.as_ref().is_some_and(|(_, start)| start.elapsed().as_millis() >= 2_400)
            || (self.lock < 1024 && self.power.is_none() && self.app_animating(self.route, now))
            || (self.modal_p > 0 && self.modal_p < 1024 && self.lock < 1024 &&
                self.power.is_none() && self.app_animating(self.modal_from, now))
    }

    // Window poses change only on input. Keep the display cadence through
    // short touch sampling gaps, but let evdev wake a truly parked preview.
    pub(crate) fn stationary_window(&self, now: u64) -> bool {
        self.drag == Drag::Window && !self.switcher.animating()
            && now.saturating_sub(self.last_input) >= 64
    }

    pub fn needs_frame(&self, now: u64) -> bool {
        // A stationary finger must still inhibit snapshot capture. It does
        // not need another display interrupt until a real move or a timer.
        self.drag != Drag::None || self.frame_due(now)
    }

    /// Deadlines for static overlays. A pending seek wakes the controller to
    /// collect an acknowledgement, but does not require drawing the same pixels.
    pub(crate) fn quiet_wait_us(&self, now: u64) -> Option<u64> {
        let hud = self.hud.map(|(_, end)| end.saturating_sub(now).saturating_mul(1000));
        let toast = self.toast.as_ref().map(|(_, start)|
            2_400_000u64.saturating_sub(start.elapsed().as_micros() as u64));
        let seek = self.seek_hold.as_ref().map(|_| 16_000u64);
        let stalled = (self.surface.is_some() && self.drag!=Drag::None).then(||
            self.last_input.saturating_add(1201).saturating_sub(now).saturating_mul(1000));
        let page = if self.lock < 1024 && self.power.is_none() && !self.switcher.active() && !self.hidden_clock(self.route) {
            self.apps.iter().flatten().find(|a| a.id() == self.route)
                .and_then(|a| a.wake_after_ms(now)).map(|ms| ms.saturating_mul(1000))
        } else {None};
        // Give a settled Home screen one early idle pass. The usual 200 ms
        // timeout can coincide with a clock tick and defer reclaim past the
        // next launch. Input still wakes select and prevents idle work.
        let compact = (self.route == Route::Home && self.lock == 0 && self.modal_p == 0
            && self.sheet_p == 0 && !self.shell_in_motion() && !self.app_animating(self.route, now)
            && self.last_frames.iter().any(|(r, f)| {
                matches!(r, Route::Library | Route::Settings) && f.can_compact()
            })).then_some(80_000);
        [hud, toast, seek, page, stalled, compact, self.lamp_wait(now)].into_iter().flatten().min()
    }

    pub fn assets_pending(&self) -> bool {
        if self.player_cover_pending && self.live_player_cover() { return true; }
        if self.saver_since.is_some() && self.slideshow.waiting() { return true; }
        if (self.saver_since.is_some() || matches!(self.route, Route::NowPlaying | Route::Home))
            && self.thumbnails.pending() { return true; }
        self.apps
            .iter()
            .flatten()
            .any(|app| (app.id() == self.route && app.assets_pending()) ||
                ((self.saver_since.is_some()||matches!(self.route,Route::NowPlaying|Route::Home)) && app.id()==Route::Library && app.thumbnails_pending()))
    }

    fn shell_in_motion(&self) -> bool {
        self.switcher.active() || self.surface.is_some() || self.detail.is_some() || self.drag != Drag::None || self.sheet_anim.is_some()
            || self.modal_anim.is_some() || self.lock_anim.is_some()
            || self.page_anim.is_some()
    }

    pub(crate) fn in_motion(&self) -> bool {
        self.shell_in_motion() || self.app_animating(self.route, self.now)
    }

    pub fn prepare_idle(&mut self, text: &mut Text, now: u64) {
        // 没有触摸或前台绘制时，重试期限也必须按单调时钟推进。
        self.now = now;
        self.collect_retired();
        // Snapshot and dimming cost two full frames. A swipe invalidates
        // the old desktop on release and at rest. Do this work only after
        // idle, never on a moving frame or on its final presentation.
        // draw_surface still has an on-demand fallback for a fast launch.
        // 停在锁屏时也要预热：桌面第一次绘制要 40ms 以上，放到解锁跟手动画里
        // 会直接吞掉三个扫描周期。锁屏期间画的是不可见缓存，不影响用户画面。
        // A complete backdrop can outlive its card values during a long lock.
        // Refresh it before the first live desktop frame, without bypassing
        // the missing-glyph retry deadline or rebuilding a trimmed deck.
        // A hidden dial's expired deadline cannot be consumed until unlock.
        // Keep all shell gesture gates, just as frame_due does under full lock.
        let hidden_home = self.route == Route::Home && self.lock == 1024;
        if self.shell_in_motion() || (!hidden_home && self.app_animating(self.route, now)) {
            return;
        }
        // Settings owns a separate slide source while visible. The shell's
        // settled capture already covers relaunch. Reclaim only after the
        // destination has settled, off the gesture and final flip paths.
        if self.route != Route::Settings && self.modal_p == 0 && self.sheet_p == 0
        {
            self.with_live_app(Route::Settings, |app, _| app.discard_transient());
            if self.route == Route::Home && self.lock == 0 {
                self.with_live_app(Route::Library, |app, _| app.discard_transient());
                self.switcher.compact_settings();
                for (route, frame) in &mut self.last_frames {
                    if matches!(route, Route::Settings | Route::Library) {
                        frame.compact();
                    }
                }
            }
        }
        let locked_home = hidden_home
            && self.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024);
        let warm_due = self.home_snap.is_none()
            || (locked_home && self.home_retry.is_none()
                && self.apps.iter().flatten().any(|app| app.deck_stale(self)))
            || self.home_retry.is_some_and(|retry| retry.due(text, now))
            // 压力回收保留亮底图。内存恢复后再补暗底图和桌面图层。
            || (self.home_dim_snap.is_none() && self.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024));
        if warm_due
            && self.sheet_p == 0 && self.modal_p == 0 && !self.input.active()
            && self.power.is_none() && self.saver_since.is_none()
            && self.mem_available_kb.is_none_or(|kb| kb >= 9 * 1024)
        {
            self.render_home_snapshot(text);
        }
        // Cold Settings has no page to snapshot. Its first frozen window
        // still needs the actual menu glyphs, even below the frame budget.
        if self.route == Route::Home
            && self.sheet_p == 0 && self.modal_p == 0 && !self.input.active()
            && self.power.is_none() && self.saver_since.is_none() && text.can_prepare()
        {
            if !self.resident(Route::Settings) {
                SettingsApp::prepare_root(self, text, false);
            }
            if !self.resident(Route::Library) && text.can_prepare() {
                LibraryApp::prepare_header(self, text, false);
            }
        }
        // Startup snapshots with missing glyphs are rejected. Retry Settings
        // on a separate idle pass so launch need not prefetch after a flip.
        if locked_home && self.resident(Route::Settings) && !warm_due && self.sheet_p == 0
            && self.modal_p == 0 && !self.input.active() && self.power.is_none()
            && self.saver_since.is_none() && !self.scanning && self.home_retry.is_none()
            && self.snap_route != Some(Route::Settings)
            && !self.has_frame(Route::Settings)
        {
            if self.snap_cache.iter().any(|(r, _)| *r == Route::Settings) {
                self.with_app(Route::Settings, |app, host| app.prepare_idle(host, text));
            } else {
                self.cache_snapshot(Route::Settings, text);
            }
        }
        if hidden_home && self.resident(Route::Clock) && !warm_due && !self.scanning && self.home_retry.is_none()
            && self.mem_available_kb.is_some_and(|kb| kb >= 11 * 1024)
            && self.snap_retry.iter().any(|(r, retry)| *r == Route::Clock && retry.due(text, now))
        {
            self.cache_snapshot(Route::Clock, text);
        }
        // Cover replacement invalidates the library image. Warm it once while
        // parked on Home, with memory hysteresis above the trim threshold.
        if self.route == Route::Home && self.lock == 0 && self.modal_p == 0
            && self.sheet_p == 0 && !self.scanning
            && !self.input.active() && self.power.is_none()
            && self.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024)
            && self.resident(Route::Library) && self.snap_route != Some(Route::Library)
            && !self.has_frame(Route::Library)
        {
            self.cache_snapshot(Route::Library, text);
        }
        if matches!(self.route, Route::Library | Route::Settings) && self.lock == 0 && self.sheet_p == 0
            && self.modal_p == 0 && !self.input.active() {
            self.with_live_app(self.route, |app, host| app.prepare_idle(host,text));
        }
    }

    /// 非阻塞接收当前页面的后台资源；返回是否需要一次重绘。
    pub fn poll_assets(&mut self) -> bool {
        if self.saver_since.is_some(){if self.slideshow.poll(){return true}}
        else if self.slideshow.pixels.is_some()||self.slideshow.waiting(){self.slideshow=Default::default()}
        let route = self.route;
        let changed=self.with_live_app(route, |app, _host| app.poll_assets()).unwrap_or(false);
        // Hold the library's incoming row art for its first live frame.
        // Draining it as widget art would rebuild the moving Home backdrop.
        if self.opening_library() { return changed; }
        if (self.saver_since.is_some() || matches!(route, Route::NowPlaying | Route::Home))
            && (self.thumbnails.poll() || self.with_live_app(Route::Library, |a, _| a.poll_thumbnails()).unwrap_or(false))
        {
            if route==Route::Home {self.invalidate_home();}
            self.thumbnail_revision=self.thumbnail_revision.wrapping_add(1);
            return true;
        }
        changed
    }

    fn opening_library(&self) -> bool {
        self.surface.is_some_and(|s| s.route == Route::Library
            && s.anim.is_some_and(|a| a.target() == 1024))
    }

    // ---- 提供给 APP 的服务 ------------------------------------------------
    //
    // APP 只能通过这些入口影响宿主：请求动作、打开/关闭页面、改音量亮度。
    // 导航与转场的状态机始终只属于宿主。

    /// 请求执行一个动作（播放、设备开关…），由主循环取出执行。
    pub(crate) fn push_action(&mut self, a: Action) {
        self.actions.push(a);
    }

    /// 唤起系统输入浮层。结果会回到发起者（当前路由）的 `App::on_input`。
    pub(crate) fn request_input(&mut self, req: InputRequest) {
        let owner = self.route;
        let now = self.now;
        self.input.open(owner, req, now);
    }

    /// 输入浮层结束：先关面板，再把结果交给发起它的 APP。
    fn finish_input(&mut self, out: Outcome) {
        let Some(owner) = self.input.owner() else {
            return;
        };
        self.input.close();
        let text = match out {
            Outcome::Accept(t) => Some(t),
            Outcome::Cancel => None,
        };
        if self.route == owner {
            self.with_app(owner, |app, host| app.on_input(host, text));
        }
    }

    /// 从桌面图标展开一个 APP。
    pub(crate) fn launch(&mut self, route: Route, now: u64) {
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.page_anim = None;
        self.start_surface_open(route, now);
        self.switcher.remember(route,self.modal_from,self.player_link,true);
    }

    /// 手指按在桌面图标上时预约：下一帧翻转后预渲染该 APP 的快照。
    pub(crate) fn set_prefetch(&mut self, route: Route) {
        if (matches!(route, Route::Settings | Route::Library) && !self.resident(route))
            || self.last_frames.iter().any(|(r, frame)| *r == route && frame.raw().is_none())
        {
            self.prefetch = Some(route);
        }
    }

    /// 拉起播放器抽屉（快捷面板若开着先收起）。
    pub(crate) fn open_player(&mut self, now: u64) {
        self.sheet_anim = None;
        self.sheet_p = 0;
        self.modal_p = 0;
        self.open_modal(now);
    }

    /// 收起播放器抽屉。
    pub(crate) fn close_player(&mut self, now: u64) {
        if self.player_can_collapse() { self.close_modal(now); }
    }

    /// 选中并播放第 i 首，同时拉起播放器抽屉。
    /// `queue` 是点歌时所在列表的全局曲目下标；空则退化为整个曲库。
    pub(crate) fn play_row(&mut self, i: usize, now: u64, queue: Vec<usize>) {
        if i < self.tracks.len() {
            self.queue = if queue.is_empty() {
                (0..self.tracks.len()).collect()
            } else {
                queue
            };
            self.play_track(i);
            if self.prefs.get("after")==1{return}
            if self.prefs.get("after")==2{self.with_app(Route::NowPlaying,|a,h|a.shortcut(h,13,now));}
            self.modal_p = 0;
            self.open_modal(now);
        }
    }

    /// 确保队列可用（老入口/预览工具没有显式传队列时用整个曲库）。
    pub(crate) fn ensure_queue(&mut self) {
        if self.queue.is_empty() && !self.tracks.is_empty() {
            self.queue = (0..self.tracks.len()).collect();
        }
    }

    /// 当前曲目在队列中的位置；找不到时退化为 `sel`。
    fn queue_pos(&self, cur: usize) -> usize {
        self.queue.iter().position(|&g| g == cur).unwrap_or_else(|| {
            self.queue
                .iter()
                .position(|&g| g == self.sel)
                .unwrap_or(0)
        })
    }

    /// 按队列位置取全局曲目下标。
    fn queue_get(&self, pos: usize) -> Option<usize> {
        if self.queue.is_empty() {
            self.tracks.get(pos).map(|_| pos)
        } else {
            self.queue.get(pos).copied()
        }
    }

    /// APP 里的按压变成了下拉：交给宿主按抽屉手势处理。
    pub(crate) fn begin_player_drag(&mut self, y0: i32, _now: u64) {
        if !self.player_can_collapse() { return; }
        self.drag = Drag::Modal {
            y0,
            p0: self.modal_p,
            moved: true,
        };
    }

    // ---- 播放服务（所有 APP 共用） ---------------------------------------

    /// 注入系统播放服务。预览工具不调用，只展示 fixture 里的快照。
    pub fn attach_playback(&mut self, api: Arc<dyn PlaybackApi>, state: Arc<SharedState>) {
        self.pb_api = Some(api);
        self.pb_state = Some(state);
        self.pb_gen = 0;
        self.await_gen = None;
        self.poll_playback();
    }

    /// 把服务状态搬进 UI 快照：进度每帧读原子，元数据只在切歌时取一次。
    /// 主循环和 draw 都会调用，保证不重绘时状态也是新的。
    /// 返回值表示当前媒体换了（用于开播后重新下发硬件音量）。
    pub(crate) fn poll_playback(&mut self) -> bool {
        let Some(state) = self.pb_state.clone() else {
            return false;
        };
        let was_pending = self.seek_hold.is_some();
        let old_flags=self.playback.path_flags;
        let old_playing = self.playback.playing;
        let old_error = self.err_seq_seen;
        let gen = state.generation();
        // 刚提交新的 Play：worker 还没切过去，state 里剩的是上一首的状态。
        // 照抄会把"上一首已播完"的 ended 立刻当成新曲结束，触发自动续播把
        // 用户刚点的歌顶掉，进度也会瞬间跳回旧值。等 generation 变了再采信。
        let stale = self.await_gen.is_some_and(|target| gen != target);
        // 恢复态还没有向解码服务提交 Play，服务里的 0 不是“上次进度归零”。
        // 在用户按播放前保留 apply_saved 写入的断点，否则 poll_playback 会
        // 在扫描完成后的第一帧把 pos 覆盖成 0，并由 persist_tick 写回磁盘。
        let keep_resume = self.restored;
        self.playback.path_flags=if stale || keep_resume || !state.is_playing() {0}
            else {state.path_flags.load(Ordering::Acquire)};
        if !stale {
            // 在读取 state.pos 之前取得回执。对应的 Release 在播放服务提交
            // 新进度之后，因而不会有一帧先读到旧位置、再读到新回执而回跳。
            if self.seek_hold.as_ref().is_some_and(|(_, t0, request)|
                (self.sync_seek && request.published()) || t0.elapsed().as_millis() >= 2_000)
            {
                self.seek_hold = None;
            }
            self.await_gen = None;
            self.playback.playing = state.is_playing();
            self.playback.ended = state.is_ended();
            if keep_resume {
                // 解码器尚未加载恢复曲目：rate/total 也仍是空状态，必须和
                // pos 一起保留 apply_saved 的值，否则落盘时会除到 rate=1。
            } else {
                self.playback.pos = state.pos.load(Ordering::Relaxed);
                self.playback.total = state.total.load(Ordering::Relaxed);
                self.playback.rate = state.rate.load(Ordering::Relaxed);
                self.playback.channels = state.channels.load(Ordering::Relaxed);
                self.playback.bits = state.bits.load(Ordering::Relaxed);
                // CUE 分轨：绝对位置换成"本轨内位置"，总长换成"本轨长度"。
                // 每次都从服务重新读，所以不会叠加；相对化之后外部一律按相对值处理。
                if let Some(tr) = self.playback.track_index().and_then(|i| self.tracks.get(i)) {
                    if tr.start_ms > 0 || tr.end_ms > 0 {
                        let rate = self.playback.rate.max(1) as u64;
                        let start = tr.start_ms as u64 * rate / 1000;
                        let end = if tr.end_ms > 0 {
                            tr.end_ms as u64 * rate / 1000
                        } else {
                            self.playback.total as u64
                        };
                        self.playback.pos = (self.playback.pos as u64)
                            .saturating_sub(start)
                            .min(u32::MAX as u64) as u32;
                        self.playback.total =
                            end.saturating_sub(start).min(u32::MAX as u64) as u32;
                    }
                }
            }
            // seek 刚发出时解码线程还没落位，`state.pos` 还是旧值；这时若照抄
            // 就会让进度条回弹，暂停状态下更会一直停在旧位置（桌面小组件尤其明显）。
            // target 已经是"本轨内"位置，和上面的相对化一致。
            if let Some((target, _, _)) = &self.seek_hold {
                self.playback.pos = *target;
            }
        }
        // 新错误只提示一次：坏文件被跳过时用户能看见原因，而不是莫名其妙换歌。
        let seq = state.error_seq();
        if seq != self.err_seq_seen {
            self.err_seq_seen = seq;
            let msg = state.error();
            if !msg.is_empty() {
                let text = if msg.chars().count() > 28 {
                    format!("{}…", msg.chars().take(28).collect::<String>())
                } else {
                    msg
                };
                self.show_toast(format!("无法播放：{}", text));
            }
        }
        let changed = if !stale && gen != self.pb_gen {
            self.pb_gen = gen;
            let mut media=state.media();
            // An in-flight decoder can report the pre-scan index. The optimistic
            // selection already contains the correct CUE identity after remapping.
            if let (Some(old),Some(new))=(self.playback.media.as_ref(),media.as_mut()){
                if let (Some(i),Some(j))=(old.track_index(),new.track_index()){
                    if i!=j && old.art_key==new.art_key && self.tracks.get(i).is_some_and(|t|t.path==old.art_key){
                        Arc::make_mut(new).id=MediaId::Track(i);
                    }
                }
            }
            self.playback.media = media;
            true
        } else {
            false
        };
        if !stale && state.needs_reopen() && !self.restored {
            self.keep_playback_position();
        }
        // 恢复断点：曲目刚加载时 total 还是 0，等元数据到位再 seek。
        // MP3 要单遍建索引，大文件/慢卡可能超过 3 秒；只有加载明确失败、
        // 已结束或超长兜底才放弃，不能把合法的 CUE 起点/断点 seek 丢掉。
        if let Some((sec, t0)) = self.pending_seek.filter(|_| !stale) {
            if state.total.load(Ordering::Relaxed) > 0 {
                self.pending_seek = None;
                self.seek_sec(sec);
            } else if state.is_ended() || !state.error().is_empty()
                || t0.elapsed().as_millis() > 30_000
            {
                self.pending_seek = None;
            }
        }
        // CUE 分轨：播到本轨终点就按"播完"处理，交给自动续播切下一首。
        // 提前 200ms 判定，避免把下一轨的开头也放出来。
        if self.playback.playing && !stale {
            if let Some(tr) = self
                .playback
                .track_index()
                .and_then(|i| self.tracks.get(i))
            {
                if tr.end_ms > 0 {
                    let rate = self.playback.rate.max(1) as u64;
                    // playback.pos 已相对本轨，加上起点还原成文件内的绝对毫秒。
                    let ms = self.playback.pos as u64 * 1000 / rate + tr.start_ms as u64;
                    if ms + 200 >= tr.end_ms as u64 {
                        self.playback.ended = true;
                    }
                }
            }
        }
        changed || (was_pending && self.seek_hold.is_none())
            || old_flags!=self.playback.path_flags || old_playing != self.playback.playing || old_error != self.err_seq_seen
    }
    fn submit(&mut self, cmd: Command) {
        if let Some(api) = &self.pb_api {
            // The playback worker publishes set_media exactly once for each
            // of these commands. Ignore intermediate EOF and seek state.
            if matches!(cmd, Command::Play { .. } | Command::Select(_) | Command::Stop) {
                self.await_gen = Some(self.await_gen.unwrap_or(self.pb_gen).wrapping_add(1));
            }
            api.submit(cmd);
        }
    }

    fn output_blocked(&self) -> bool {
        self.device.wireless.is_none() && (self.device.jacks == Jacks::Empty || self.device.route_failed)
    }

    fn output_hint(&mut self) {
        let message = if self.device.jacks == Jacks::Empty {
            "请先连接耳机"
        } else {
            "请检查输出接口"
        };
        self.show_toast(message.into());
    }

    // Keep the selected title and queue, but don't start PCM, count a play
    // or manufacture a zero-length track end. Replugging alone is silent.
    fn select_paused(&mut self, meta: MediaMeta) {
        self.playback.media = Some(Arc::new(meta.clone()));
        self.playback.playing = false;
        self.playback.ended = false;
        self.playback.pos = 0;
        self.playback.total = 0;
        self.playback.rate = 0;
        self.playback.path_flags=0;
        self.playback.bits = 0;
        self.playback.channels = 0;
        self.pending_seek = None;
        self.seek_hold = None;
        self.restored = true;
        self.resume_sec = self.cue_offset_sec();
        self.submit(Command::Select(meta));
        self.output_hint();
    }

    /// 播放本地曲库第 i 首。
    pub(crate) fn play_track(&mut self, i: usize) {
        self.start_track(i, false);
    }

    fn start_track(&mut self, i: usize, resuming: bool) {
        if self.output_blocked() && self.playback.track_index() == Some(i) {
            self.output_hint();
            return;
        }
        if !resuming { self.reset_track_options(); }
        self.session_started = true;
        // 换曲后旧的 seek 目标失效，别让进度条钉在上一首的位置。
        self.seek_hold = None;
        let (title, artist, path, ext) = match self.tracks.get(i) {
            Some(tr) => (
                tr.title.clone(),
                tr.artist.to_string(),
                tr.path.clone(),
                tr.ext.to_string(),
            ),
            None => return,
        };
        // 直接选歌/切歌已经取代启动恢复快照。否则 poll_playback 会继续
        // 保留旧 pos/total，之后按播放还可能走 toggle_play 的恢复分支，
        // 把用户刚选的歌切回旧曲目并套用旧 resume_sec。
        let was_restored = self.restored;
        self.restored = false;
        self.resume_sec = 0;
        // 普通切歌不能继承上一首尚未执行的 seek；恢复播放则由 toggle_play
        // 在本函数返回后写入新的断点，CUE 分轨也在下面设置相对起点。
        if !was_restored {
            self.pending_seek = None;
        }
        // 从队列之外的入口点歌（例如桌面小部件）时，退化为整个曲库。
        if self.queue.is_empty() || !self.queue.contains(&i) {
            self.queue = (0..self.tracks.len()).collect();
        }
        let meta = MediaMeta {
            id: MediaId::Track(i),
            title,
            artist,
            art_key: path.clone(),
            ext,
            kind: MediaKind::Local,
        };
        self.sel = i;
        if self.output_blocked() {
            self.select_paused(meta);
            return;
        }
        self.collection.record(&self.tracks[i]);
        self.save_lists();
        self.playback.media = Some(Arc::new(meta.clone()));
        self.playback.playing = true;
        self.playback.ended = false;
        self.playback.pos = 0;
        self.playback.total = 0;
        self.submit(Command::Play {
            source: Box::new(FileSource::new(&path)),
            meta,
        });
        // CUE 分轨：加载完成后跳到本轨起点（相对 0 秒，seek_sec 会加回起点）。
        if let Some(tr) = self.tracks.get(i) {
            if tr.start_ms > 0 {
                self.pending_seek = Some((0, std::time::Instant::now()));
            }
        }
    }

    /// 播放任意媒体源：网络电台、在线音乐等 APP 的入口。
    /// 这些 APP 自己维护内容目录，只需要把源和元数据交给服务。
    #[allow(dead_code)]
    pub fn play_source(&mut self, source: Box<dyn MediaSource>, meta: MediaMeta) {
        self.reset_track_options();
        self.start_source(source, meta);
    }

    fn reset_track_options(&mut self) {
        self.prefs.sleep_end = false;
        self.play_next = None;
        self.prefs.ab=None;self.prefs.audition=None;
    }

    fn start_source(&mut self, source: Box<dyn MediaSource>, meta: MediaMeta) {
        self.session_started=true;
        self.restored=false;
        self.resume_sec=0;
        self.pending_seek=None;
        self.seek_hold=None;
        if self.output_blocked() && matches!(meta.id,MediaId::Uri(_)) && matches!(meta.kind,MediaKind::Local) {
            self.select_paused(meta);
            return;
        }
        self.playback.media = Some(Arc::new(meta.clone()));
        self.playback.playing = true;
        self.playback.ended = false;
        self.playback.pos = 0;
        self.playback.total = 0;
        self.submit(Command::Play { source, meta });
    }

    fn direct_file(&self)->Option<&str> {
        let m=self.playback.media.as_ref()?;
        match (&m.id,&m.kind) {
            (MediaId::Uri(path),MediaKind::Local)=>Some(path.as_str()),
            _=>None,
        }
    }

    pub(crate) fn toggle_play(&mut self) {
        if !self.playback.playing && self.output_blocked() {
            self.output_hint();
            return;
        }
        if self.playback.ended || self.restored {
            if let Some(path)=self.direct_file() {
                let source=Box::new(FileSource::new(path));
                if let Some(meta)=self.playback.media.as_deref().cloned(){
                    let sec = self.resume_sec;
                    if !self.restored { self.reset_track_options(); }
                    self.start_source(source,meta);
                    if sec > 0 { self.pending_seek=Some((sec, std::time::Instant::now())); }
                }
                return;
            }
        }
        // 恢复态：UI 上有上次的曲目，但解码器还没加载。用户点播放才真正开播，
        // 并从断点继续，避免开机就自动出声。
        if self.restored {
            self.restored = false;
            let i = self.playback.track_index().unwrap_or(self.sel);
            let sec = self.resume_sec;
            self.resume_sec = 0;
            if i < self.tracks.len() {
                // Reopening the same decoder must preserve an explicit
                // next track and any controls set while it was stopped.
                self.start_track(i, true);
                if sec > 0 {
                    // 持久化的是文件绝对秒数；分轨要换算回本轨内秒数。
                    let off = self.cue_offset_sec();
                    self.pending_seek =
                        Some((sec.saturating_sub(off), std::time::Instant::now()));
                }
            }
            return;
        }
        if !self.playback.is_loaded() {
            if !self.tracks.is_empty() {
                let i = self.sel.min(self.tracks.len() - 1);
                self.play_track(i);
            }
            return;
        }
        // 已经播完（解码线程已退出）时，Toggle 落到空处什么也不做，直接重放本曲。
        if self.playback.ended {
            let i = self
                .playback
                .track_index()
                .unwrap_or(self.sel)
                .min(self.tracks.len().saturating_sub(1));
            if !self.tracks.is_empty() {
                self.play_track(i);
            }
            return;
        }
        self.submit(Command::Toggle);
    }

    // Restore the timeline without opening PCM. Once playback starts only
    // the actual decoder may update these values.
    pub(crate) fn restore_wave_timing(&mut self, rate:u32, bits:u32, channels:u32, frames:u64) {
        if !self.restored || rate == 0 || frames == 0 {return}
        let sec = self.resume_sec.saturating_sub(self.cue_offset_sec());
        let pb = &mut self.playback;
        pb.total = frames.min(u32::MAX as u64) as u32;
        pb.rate = rate;
        pb.bits = bits;
        pb.channels = channels;
        pb.pos = sec.saturating_mul(rate).min(pb.total);
    }

    pub(crate) fn seek_sec(&mut self, sec: u32) {
        if self.playback.is_loaded() {
            let rate = self.playback.rate.max(1);
            // 拖到最末尾时留最后 1 秒：正好落在 EOF 上解码器找不到帧，
            // 反而会变成一次“无效 seek”。
            let end = self.playback.total / rate;
            let sec = if end > 1 { sec.min(end - 1) } else { sec };
            self.playback.pos = sec.saturating_mul(rate);
            // CUE 分轨：对外是"本轨内秒数"，提交给解码器要加回本轨起点。
            if self.restored {
                self.resume_sec = sec.saturating_add(self.cue_offset_sec());
                return;
            }
            let request = SeekRequest::new_ms(
                sec.saturating_mul(1000).saturating_add(self.cue_offset_ms())
            );
            self.seek_hold = Some((self.playback.pos, std::time::Instant::now(), request.clone()));
            self.submit(Command::Seek(request));
        }
    }

    /// 当前曲目的 CUE 起点（毫秒）；普通整轨为 0。
    fn cue_offset_ms(&self) -> u32 {
        self.playback
            .track_index()
            .and_then(|i| self.tracks.get(i))
            .map(|t| t.start_ms)
            .unwrap_or(0)
    }
    /// 当前曲目的 CUE 起点（秒）；普通整轨为 0。用于按秒持久化的断点。
    fn cue_offset_sec(&self) -> u32 {
        self.cue_offset_ms() / 1000
    }

    /// 本地曲库的上一首/下一首（流媒体 APP 自己管理播放列表）。
    /// 随机播放时跳到队列里另一首随机曲目。
    fn enqueue(&mut self, i:usize, next:bool) {
        let Some(cur)=self.playback.track_index().filter(|n|*n<self.tracks.len()) else {
            self.show_toast("请先播放曲库中的歌曲".into());return;
        };
        if i>=self.tracks.len() || i==cur {self.show_toast("已是当前歌曲".into());return}
        self.ensure_queue();
        self.queue.retain(|&id|id!=i);
        if !self.queue.contains(&cur){self.queue.insert(0,cur);}
        if next {
            let at=self.queue_pos(cur)+1;
            self.queue.insert(at,i);
            self.play_next=Some(i);
        } else {
            if self.play_next==Some(i){self.play_next=None;}
            self.queue.push(i);
        }
        self.persist_now();
        self.show_toast(if next{"已设为下一首"}else{"已移至队尾"}.into());
    }

    pub(crate) fn next_track(&mut self) {
        if self.direct_file().is_some() {self.show_toast("当前为单文件播放".into());return;}
        self.ensure_queue();
        if self.queue.is_empty() {
            return;
        }
        if let Some(i)=self.play_next.take().filter(|i|self.queue.contains(i)){
            self.play_track(i);
            return;
        }
        let cur = self.playback.track_index().unwrap_or(self.sel);
        let pos = self.queue_pos(cur);
        let n = self.queue.len();
        let next = if self.shuffle && n > 1 {
            // 随机选一个不同于当前位置的队列条目。
            let mut p = random_below(n, Some(pos));
            if p == pos {
                p = (pos + 1) % n;
            }
            p
        } else {
            (pos + 1) % n
        };
        if let Some(gi) = self.queue_get(next) {
            self.play_track(gi);
        }
    }

    pub(crate) fn prev_track(&mut self) {
        if self.direct_file().is_some() {self.show_toast("当前为单文件播放".into());return;}
        self.ensure_queue();
        if self.queue.is_empty() {
            return;
        }
        let cur = self.playback.track_index().unwrap_or(self.sel);
        let pos = self.queue_pos(cur);
        let n = self.queue.len();
        let prev = if self.shuffle && n > 1 {
            let mut p = random_below(n, Some(pos));
            if p == pos {
                p = (pos + n - 1) % n;
            }
            p
        } else {
            (pos + n - 1) % n
        };
        if let Some(gi) = self.queue_get(prev) {
            self.play_track(gi);
        }
    }

    /// 一首播完：单曲循环重放本曲，否则按队列续播。
    pub(crate) fn track_ended(&mut self) {
        if self.output_blocked() {
            // A disconnect racing the last buffer must not consume "play next".
            self.playback.playing=false;
            return;
        }
        if self.prefs.sleep_end {
            self.finish_sleep();
            return;
        }
        if self.direct_file().is_some() {
            if self.repeat==Repeat::One && self.playback.total>0 {self.toggle_play();}
            return;
        }
        eprintln!(
            "ui: track ended pos={}/{} queue={} repeat={:?}",
            self.playback.pos,
            self.playback.total,
            self.queue.len(),
            self.repeat
        );
        self.ensure_queue();
        // 连续多首 0 时长（坏文件、不支持的编码）就别一直往下跳了，停下来提示。
        if self.playback.total == 0 {
            self.fail_streak += 1;
        } else {
            self.fail_streak = 0;
        }
        if self.fail_streak >= 5 {
            self.fail_streak = 0;
            self.submit(Command::Stop);
            self.playback.playing = false;
            self.playback.ended = false;
            self.playback.pos = 0;
            self.show_toast("连续多首无法播放，已停止".into());
            return;
        }
        if self.queue.is_empty() {
            return;
        }
        if let Some(i)=self.play_next.take().filter(|i|self.queue.contains(i)){
            self.play_track(i);
            return;
        }
        let cur = self.playback.track_index().unwrap_or(self.sel);
        let pos = self.queue_pos(cur);
        let n = self.queue.len();
        if self.repeat == Repeat::One {
            self.play_track(cur);
            return;
        }
        // 顺序播放到队列最后一首：列表循环回到第一首，否则停下。
        if !self.shuffle && self.repeat == Repeat::Off && pos + 1 >= n {
            self.submit(Command::Stop);
            self.playback.playing = false;
            self.playback.ended = false;
            self.playback.pos = 0;
            return;
        }
        let next = if self.shuffle && n > 1 {
            let mut p = random_below(n, Some(pos));
            if p == pos {
                p = (pos + 1) % n;
            }
            p
        } else {
            (pos + 1) % n
        };
        if let Some(gi) = self.queue_get(next) {
            self.play_track(gi);
        }
    }

    /// 切换随机播放；打开时保持当前曲目不变。
    pub(crate) fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
    }

    /// 循环：关 → 列表 → 单曲 → 关。
    pub(crate) fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
    }

    fn keep_playback_position(&mut self) {
        let rate = self.playback.rate.max(1);
        let rel = self.pending_seek.take().map(|p| p.0).unwrap_or(self.playback.pos / rate);
        self.resume_sec = rel.saturating_add(self.cue_offset_sec());
        self.playback.pos = rel.saturating_mul(rate);
        self.seek_hold = None;
        self.restored = true;
        self.playback.playing = false;
        self.playback.ended = false;
        self.playback.path_flags = 0;
    }

    /// 仅在后台明确划掉「正在播放」时调用。Select 在播放线程关闭解码和
    /// 输出，保留曲目供桌面、锁屏和实体键手动续播，界面不等待音频收尾。
    fn stop_from_player_card(&mut self) {
        if self.restored { return; }
        let Some(meta) = self.playback.media.as_deref().cloned() else {
            if self.playback.playing { self.stop_playback(); }
            return;
        };
        self.prefs.sleep_end = false;
        self.prefs.ab = None;
        self.prefs.audition = None;
        self.fail_streak = 0;
        self.keep_playback_position();
        self.submit(Command::Select(meta));
    }

    /// 停止播放并清空快照（拔卡时用）。
    pub(crate) fn stop_playback(&mut self) {
        self.prefs.sleep_end = false;
        self.prefs.ab=None;self.prefs.audition=None;
        self.submit(Command::Stop);
        self.playback = Snapshot::default();
        // 曲目被删除/拔卡后，旧的恢复态与断点秒数已失效；否则下次点
        // 播放会把已删除曲目的 resume_sec 套到当前选中的曲目上。
        self.restored = false;
        self.resume_sec = 0;
        self.pending_seek = None;
        self.seek_hold = None;
    }

    pub(crate) fn set_vol(&mut self, v: i32) {
        if self.device.line && (self.vol<=self.cap() || v!=self.cap()) {return;}
        self.vol = v.clamp(0, self.cap());
        self.actions.push(Action::Volume(self.vol));
    }

    pub(crate) fn set_bright(&mut self, v: i32) {
        self.brightness = v.clamp(0, 100);
        self.actions.push(Action::Brightness(self.brightness));
    }

    /// 提交均衡器设置。只在抬手/点按时调用一次，避免拖动过程中反复落盘。
    pub(crate) fn set_eq(&mut self, on: bool, gains: [i8; eq::BANDS], preamp: usize) {
        self.eq_on = on;
        self.eq_gains = gains;
        self.eq_preamp = preamp;
        self.actions.push(Action::Eq {
            on,
            gains,
            preamp: eq::preamp_db(preamp, gains),
        });
    }

    /// 当前帧时间；APP 在点击/返回回调里启动自持动画时用它当 t0。
    pub(crate) fn frame_now(&self) -> u64 {
        self.now
    }

    /// 通知当前 APP：宿主收走了这次触摸（边缘手势、锁屏）。
    pub fn cancel_touch(&mut self) {
        self.cancel_app_touch();
        self.input.cancel_press();
        self.pressed = None;
        self.edge = Edge::None;
        self.power_drag = false;
        if self.power.is_some() { self.power = Some(0); }
        match self.drag {
            Drag::Detail{..} => self.detail=None,
            Drag::Unlock { .. } => self.lock = 1024,
            Drag::SheetOpen { .. } => self.sheet_p = 0,
            // 取消关闭手势只是恢复打开状态，必须保留面板原本的顶部/底部锚点；
            // 否则之后的下滑/上滑方向和惯性符号会反过来。
            Drag::SheetClose { .. } => self.sheet_p=1024,
            Drag::Modal { .. } => { self.modal_p=1024; self.route=Route::NowPlaying; },
            Drag::Window => self.cancel_switch(self.now),
            _ => {}
        }
        self.drag = Drag::None;
    }

    /// 触摸诊断日志用的紧凑状态：出现卡死时能看出是否被残留的转场层、
    /// 输入浮层或抽屉拦住。
    pub fn diag_flags(&self) -> String {
        format!("{}", self.diag_flags_display())
    }

    pub fn diag_flags_display(&self) -> DiagFlags<'_> {
        DiagFlags(self)
    }

    fn cancel_app_touch(&mut self) {
        self.with_live_app(self.route, |app, _host| app.touch_cancel());
    }

    // ---- 几何 ------------------------------------------------------------

    /// APP 在桌面上的出发/落点矩形：优先用桌面当前的实际格子（布局可以
    /// 被拖动改过），桌面以外的页面由 APP 自己用 `App::origin` 声明。
    fn app_origin(&mut self, route: Route) -> Rect {
        if let Some(Some(r)) = self.with_app(Route::Home, |app, _host| app.home_slot(route)) {
            return r;
        }
        self.with_live_app(route, |app, _host| app.origin()).unwrap_or(Rect {
            x: 272,
            y: 528,
            w: 112,
            h: 112,
        })
    }

    /// APP 图标所在的桌面页（目前只有一页）。
    fn app_page(_route: Route) -> i32 {
        0
    }

    fn sheet_rect(&self) -> Rect {
        let y = if self.sheet_bottom { pixels(1024-self.sheet_p,H) }
            else { pixels(self.sheet_p,SHEET_H)-SHEET_H };
        Rect { x: 0, y, w: W, h: SHEET_H }
    }

    fn move_sheet(&mut self, start:i32, dy:i32) {
        self.sheet_p = if self.sheet_bottom { follow(start,-dy,H) }
            else { follow(start,dy,SHEET_H) };
    }

    fn set_sheet_slider(&mut self, vol:bool, r:Rect, x:i32) {
        let v = ((x-r.x)*100/r.w).clamp(0,100);
        if vol { self.set_vol(v) } else { self.set_bright(v.max(5)) }
    }

    // ---- 动画 ------------------------------------------------------------

    fn start_surface_open(&mut self, route: Route, now: u64) {
        self.return_window();
        let rect = self.app_origin(route);
        // 归档的那一帧就是用户最后看到的页面：可以直接开始转场，不用渲染快照。
        let ready = self.last_frame_for(route).is_some() || self.activate_snapshot(route);
        if ready {
            self.prefetch = None;
        } else {
            // 先显示一帧桌面/图标，翻转后再渲染目标页面，然后才启动弹簧。
            // 这样第一帧动画中间不会卡 50-70ms 的快照渲染。
            self.prefetch = Some(route);
        }
        self.surface = Some(Surface {
            route,
            rect,
            p: 0,
            anim: if ready { Some(Spring::new(0, 1024, 0, now)) } else { None },
        });
    }

    fn start_surface_close(&mut self, rect: Rect, now: u64) {
        let route = self.route;
        if self.snap_route != Some(route) {
            self.snap_route = None;
        }
        self.surface = Some(Surface {
            route,
            rect,
            p: 1024,
            anim: Some(Spring::new(1024, 0, -1024, now)),
        });
    }

    fn open_modal(&mut self, now: u64) {
        self.settle_player(1024, 0, now);
    }

    fn settle_player(&mut self, target: i32, speed: i32, now: u64) {
        if target == 1024 {
            self.player_link = None;
            if self.route != Route::NowPlaying {
                self.modal_from = self.route;
                self.record_current(true);
            }
        }
        let duration = if speed == 0 && (target-self.modal_p).abs() == 1024 { MODAL_MS }
            else { 112 + (target-self.modal_p).unsigned_abs() as u64 * 148 / 1024 };
        self.modal_anim = Some(Release::timed(self.modal_p,target,speed*1024/H,now,duration));
    }

    fn close_modal(&mut self, now: u64) {
        self.settle_player(0, 0, now);
    }

    fn finish_modal(&mut self, target: i32) {
        self.modal_anim = None;
        self.shared_track = None;
        self.modal_p = target;
        self.route = if target == 1024 { Route::NowPlaying } else { self.modal_from };
        // Register the player even if the user collapses it before ever
        // opening Recents. Returning promotes the underlying app in turn.
        self.record_current(true);
    }

    fn open_sheet(&mut self, now: u64) {
        self.sheet_anim = Some(Release::panel(self.sheet_p, 1024, 0, now));
    }

    #[cfg(test)]
    fn close_sheet(&mut self, now: u64) {
        self.sheet_anim = Some(Release::panel(self.sheet_p, 0, 0, now));
    }

    /// 回到桌面：当前页面缩回它的图标（播放器缩回桌面小组件的位置）。
    pub fn go_home(&mut self, now: u64) {
        self.cancel_app_touch();
        self.sheet_anim = None;
        self.sheet_p = 0;
        self.modal_anim = None;
        if self.route == Route::Home {
            return;
        }
        let route = self.route;
        self.record_current(true);
        self.player_link=None;
        if route == Route::NowPlaying {
            self.modal_p = 0;
        }
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        let rect = self.app_origin(route);
        self.start_surface_close(rect, now);
    }

    /// 推进各 APP 自己的动画（列表惯性、回顶补间）。
    fn tick_apps(&mut self, now: u64) {
        self.with_app(self.route, |app, host| app.tick(host, now));
    }

    // A release has already chosen its destination. Both the final frame
    // and a new contact must commit that decision exactly once.
    fn finish_surface(&mut self, route: Route, opened: bool) {
        self.surface = None;
        self.prefetch = None;
        self.return_window();
        if opened {
            self.route = route;
            self.home_page = Self::app_page(route);
            self.page_off = -self.home_page * W;
            if route == Route::NowPlaying { self.modal_p = 1024; }
        } else {
            self.route = Route::Home;
            if route == Route::NowPlaying { self.modal_p = 0; }
        }
    }

    fn finish_detail(&mut self, to: i32) {
        self.detail = None;
        if to == W {
            self.with_app(self.route, |app,h| app.back(h));
            self.parent_frame = None;
        }
    }

    fn tick_anims(&mut self, now: u64) {
        // HUD 内容静止，截止时请求一次绘制来擦除。
        if let Some((_, until)) = self.hud {
            if now >= until {
                self.hud = None;
            }
        }
        if let Some(t) = self.page_anim {
            if t.done(now) {
                self.page_off = t.to;
                self.home_page = (-t.to / W).clamp(0, 1);
                self.page_anim = None;
            } else {
                self.page_off = t.value(now);
            }
        }
        if self.detail.as_ref().is_some_and(|d| d.route!=self.route) {self.detail=None;}
        if let Some(t)=self.detail.as_ref().and_then(|d| d.release) {
            if t.done(now) {
                self.finish_detail(t.to);
            } else if let Some(d)=self.detail.as_mut() { d.dx=t.value(now); }
        }
        self.tick_switcher(now);
        if !self.switcher.active() { self.tick_apps(now); }
        self.input.tick(now);
        if let Some(t) = self.modal_anim {
            if t.done(now) {
                self.cancel_app_touch();
                self.finish_modal(t.to);
            } else {
                self.modal_p = t.value(now);
            }
        }
        if let Some(t) = self.sheet_anim {
            if t.done(now) {
                self.sheet_p = t.to;
                // A bottom-corner panel must still close towards its origin.
                if t.to == 0 { self.sheet_bottom = false; }
                self.sheet_anim = None;
            } else {
                self.sheet_p = t.value(now);
            }
        }
        if let Some(t) = self.lock_anim {
            if t.done(now) {
                self.lock = t.to;
                self.lock_anim = None;
            } else {
                self.lock = t.value(now);
            }
        }
        if let Some(mut s) = self.surface {
            if let Some(mut a) = s.anim {
                s.p = a.advance(now);
                if a.done() {
                    self.finish_surface(s.route, a.target() >= 1024);
                } else {
                    s.anim = Some(a);
                    self.surface = Some(s);
                }
            }
            self.settle_stalled_surface(now);
        }
        if self.window_loan.is_some() && self.surface.is_none() && !self.switcher.active() {
            self.return_window();
        }
    }

    /// 没有后续输入时也要结束丢失抬起事件或快照超时留下的静止转场。
    fn settle_stalled_surface(&mut self, now: u64) {
        let idle = now.saturating_sub(self.last_input);
        if self.drag != Drag::None && idle > 1200 {
            // 系统弄丢了 touch-up（或手指离开了面板）。
            self.cancel_touch();
        }
        let Some(mut s) = self.surface else { return };
        if s.anim.is_some() || self.drag != Drag::None {
            return;
        }
        if self.prefetch.is_some() {
            if idle > 700 {
                // 快照一直没来：直接提交启动、画实时页面，而不是空等一层空白。
                self.prefetch = None;
                self.route = s.route;
                if s.route == Route::NowPlaying {
                    self.modal_p = 1024;
                }
                self.surface = None;
            }
            return;
        }
        let target = if s.p < 512 { 0 } else { 1024 };
        s.anim = Some(Spring::new(s.p, target, 0, now));
        self.surface = Some(s);
    }

    // ---- input -----------------------------------------------------------

    /// 该 APP 是否使用标准页头（返回键交给宿主处理）。
    fn app_host_back(&self, route: Route) -> bool {
        self.apps
            .iter()
            .flatten()
            .any(|a| a.id() == route && a.host_back() && (a.depth() > 0 || self.linked(route)))
    }

    fn app_touch_down(&mut self, route: Route, x: i32, y: i32, now: u64) -> bool {
        let route = route;
        self.with_app(route, |app, host| app.touch_down(host, x, y, now))
            .unwrap_or(false)
    }

    fn app_drag_begin(&mut self, y0: i32, y: i32, now: u64) -> bool {
        let route = self.route;
        self.with_app(route, |app, host| app.drag_begin(host, y0, y, now))
            .unwrap_or(false)
    }

    fn app_status_tap(&mut self, now: u64) -> bool {
        let route = self.route;
        self.with_app(route, |app, host| app.status_tap(host, now))
            .unwrap_or(false)
    }

    /// 系统边缘手势：从左边缘右滑 = 返回，从底边上滑 = 回桌面。触摸已经在
    /// APP 手里时同样生效（先让 APP 取消按压）。返回 true = 触摸归宿主。
    fn edge_intent(&mut self, x: i32, y: i32) -> bool {
        let dx = x - self.tx0;
        let dy = y - self.ty0;
        let edge = self.edge;
        let home = self.surface.map_or(self.route, |s| s.route) == Route::Home;
        let take = match edge {
            Edge::Left => dx > 14 && dx > dy.abs() + 6,
            Edge::Bottom => dy < -12 || (!home && dx.abs()>14),
            Edge::None => false,
        };
        if !take {
            // Once a perpendicular scroll wins, a later diagonal must not steal it.
            if self.gesture_window && match edge {
                Edge::Left => dy.abs() > 6 && dy.abs() > dx.abs(),
                Edge::Bottom => home && dx.abs() > 6 && dx.abs() > dy.abs(),
                Edge::None => false,
            } {
                self.edge = Edge::None;
            }
            return false;
        }
        // 左边缘右滑：APP 有二级页面时优先由它做页内返回。
        if edge == Edge::Left {
            let route = self.route;
            let x0 = self.tx0;
            let taken = self
                .with_app(route, |app, host| app.back_begin(host, x0))
                .unwrap_or(false);
            if taken {
                self.edge = Edge::None;
                self.pressed = None;
                if route==Route::Settings && !(self.linked(route)&&self.with_app(route,|a,_|a.depth())==Some(1)) {
                    self.drag=Drag::App;
                } else {
                    self.cancel_app_touch();
                    // At the edge the last settled image predates press feedback
                    // by a few frames. Never reuse a parent or a stale stack.
                    let mut frame=Vec::new();
                    if route==Route::Library && self.last_library_capture.is_some_and(|(serial,n)|
                        self.draw_serial.wrapping_sub(serial)<=6 && n>0 &&
                        self.with_app(route,|app,_|app.depth())==Some(n)) {
                        if let Some(src)=self.last_frame_for(route) {
                            frame=src.clone();
                            let x=(W-PILL_W)/2;
                            let y=HOME_PILL_Y-3;
                            let i=((y-1)*W+x) as usize;
                            for row in y..y+PILL_H {
                                frame.copy_within(i..i+PILL_W as usize,(row*W+x) as usize);
                            }
                        }
                    }
                    self.detail=Some(DetailSlide{route,dx:0,release:None,frame});
                    self.drag=Drag::Detail{x0};
                }
                return true;
            }
        }
        if edge == Edge::Left {
            // 首屏没有上级，后续触摸仍交给当前应用。
            self.edge = Edge::None;
            return false;
        }
        let opening = self.surface.take();
        if let Some(s) = opening { self.route = s.route; }
        self.start_pull(opening);
        true
    }

    /// Handle DOWN immediately, including velocity reset and held-touch timers.
    /// Skipping a redundant blocking pan here leaves evdev available for MOVE.
    /// Never suppress a repaint already requested by another event.
    pub(crate) fn contact_down(&mut self, x: i32, y: i32, now: u64) -> bool {
        let deferred = self.route == Route::Home && self.drag == Drag::None &&
            self.hud.is_none() && self.power.is_none() && self.lock == 0 &&
            self.modal_p == 0 && self.sheet_p == 0 && self.surface.is_none() &&
            self.detail.is_none() && !self.input.active() &&
            self.apps.iter().flatten().any(|a| a.id()==Route::Home && a.delayed_press());
        self.down(x, y, now);
        // Recheck after DOWN. Re-grabbing the painted page stops the
        // animation immediately. Independent redraw requests still win.
        !deferred || self.drag != Drag::App || self.frame_due(now)
    }

    pub fn down(&mut self, x: i32, y: i32, now: u64) {
        // A fresh contact supersedes a missing UP. A quiet held finger
        // alone is not evidence of a lost contact.
        if self.drag != Drag::None { self.cancel_touch(); }
        self.now = now;
        self.last_input = now;
        self.hud = None;
        self.gvx = 0;
        self.gvy = 0;
        self.gx = x;
        self.gy = y;
        self.gt = now;
        self.touch_velocity.reset(x, y, now);
        self.edge = Edge::None;
        self.tx0 = x;
        self.ty0 = y;
        self.t_down = now;
        // 关机页是最高优先级的模态层：只有滑块接触摸，点空白处取消。
        if self.power.is_some() {
            let tx = (W - POW_W) / 2;
            let in_slot = x >= tx && x <= tx + POW_W && y >= POW_Y && y <= POW_Y + POW_H;
            if in_slot {
                self.power_drag = x<=tx+4+POW_KNOB;
            } else {
                self.power = None;
            }
            return;
        }
        // Only a committed unlock exposes a tappable destination. A drag
        // on the part still covered by the lock screen continues to own it.
        if self.lock_anim.is_some_and(|t| t.to == 0) && y >= pixels(self.lock, H) {
            self.lock_anim = None;
            self.lock = 0;
        }
        if self.lock > 0 || self.lock_anim.is_some() {
            self.lock_anim = None;
            self.drag = Drag::Unlock { y0:y, p0:self.lock, moved:false };
            return;
        }
        // 输入浮层是模态的：它在的时候所有触摸都归它，APP 与系统手势都不响应。
        if self.input.active() {
            self.input.down(x, y, now);
            self.drag = Drag::None;
            return;
        }
        if let Some(t) = self.sheet_anim.take() {
            if t.to == 0 && !self.sheet_rect().contains(x, y) {
                self.sheet_p = 0;
                self.sheet_bottom = false;
            } else {
                self.drag = Drag::SheetClose { y0:y, p0:self.sheet_p };
                return;
            }
        }
        if self.sheet_p > 0 {
            let sr = self.sheet_rect();
            if sr.contains(x, y) && self.sheet_hit(x, y, now, true) {
                return; // 面板里的某个控件接了触摸
            }
            // 其余位置（面板内外都一样）拖动面板：往上推收起。
            self.drag = Drag::SheetClose { y0: y, p0: self.sheet_p };
            return;
        }
        if let Some(t) = self.detail.as_ref().and_then(|d| d.release) {
            // The exposed seam can be caught in either direction. Outside
            // the seam, let the new tap reach the committed destination.
            if !self.detail.as_ref().is_some_and(|d| (x-d.dx).abs() <= 36) {
                self.finish_detail(t.to);
            }
        }
        if let Some(d)=&mut self.detail {
            d.release=None;
            self.drag=Drag::Detail{x0:x-d.dx};
            return;
        }
        if self.switch_down(x,y) { return; }
        if let Some(s) = self.surface {
            if y>=H-44 && s.p>0 && s.anim.is_some() {
                self.edge=Edge::Bottom;
                self.drag=Drag::Pending;
                return;
            }
            // Do not discard a second DOWN while waiting for a cold launch
            // frame. A tap on the exposed desktop can still pick another icon.
            let opening = s.anim.map_or(true, |a| a.target() == 1024);
            let on_window = if s.p == 0 { s.rect } else { s.window() }.contains(x, y);
            self.finish_surface(s.route, opening && on_window);
        }
        if let Some(t) = self.modal_anim.take() {
            // Keep the handle draggable, dispatch other contacts to the
            // page selected on release instead of spending them on the sheet.
            if self.player_can_collapse() && (y - self.player_top()).abs() <= STATUS_H {
                self.route = Route::NowPlaying;
                self.modal_p = self.modal_p.clamp(0,1024);
                self.begin_player_drag(y,now);
                return;
            }
            self.finish_modal(t.to);
        }
        // 从状态栏开始的拖动会把快捷面板拉下来。
        if y < STATUS_H || (self.prefs.get("corners")==1&&y>=H-44&&(x<80||x>400)) {
            self.drag = Drag::Pending;
            return;
        }
        // 边缘手势不抢触摸，只等方向意图：从边缘附近开始的纵向滚动仍然是
        // 滚动。非 Home 路由一律记下 watcher —— 即使接下来由 APP 接管触摸，
        // “右滑返回 / 上滑回桌面”也始终是系统手势。
        if y >= H-44 && (self.route != Route::Home ||
            self.apps.iter().flatten().any(|a|a.id()==Route::Home && a.desktop_gesture())) {
            self.edge=Edge::Bottom;
            if y>=H-24 && (x-W/2).abs()<=74 {
                self.drag=Drag::Pending;
                return;
            }
        } else if self.route != Route::Home && x < 44 {
            self.edge=Edge::Left;
        }
        // 音乐库的分段控件与宿主返回热区重叠，必须先让它接收头部触摸；
        // 其他 APP（尤其设置页）的 touch_down 会把空白头部也当作滚动区域
        // 返回 true，不能整体提前，否则左上返回箭头会失效。
        let library_priority = self.route == Route::Library;
        if library_priority && self.app_touch_down(self.route, x, y, now) {
            self.drag = Drag::App;
            return;
        }
        // 宿主自己的返回键：使用标准页头的 APP 左上角那个箭头。
        if self.route != Route::Home && y < (if matches!(self.route,Route::Settings|Route::Library|Route::Clock){118}else{176}) && x < 100 && self.app_host_back(self.route) {
            self.pressed = Some((
                IconId::Back,
                Rect {
                    x: 0,
                    y: 42,
                    w: 104,
                    h: 142,
                },
                now,
            ));
            self.drag = Drag::Pending;
            return;
        }
        // 返回键未接管时，仍要把 Down 交给 APP（Home 图标、播放键、列表等）。
        let app_down = self.app_touch_down(self.route, x, y, now);
        if app_down {
            self.drag = Drag::App;
        } else {
            self.drag = Drag::Pending;
        }
    }

    pub fn mv(&mut self, x: i32, y: i32, now: u64) {
        self.now = now;
        self.last_input = now;
        if self.power.is_some() {
            if self.power_drag {
                self.power=Some(follow(0,x-self.tx0,POW_W-POW_KNOB-8));
            }
            return;
        }
        if self.input.active() {
            self.input.mv(x, y);
            return;
        }
        let dt = now.saturating_sub(self.gt);
        if self.gesture_window {
            (self.gvx, self.gvy) = self.touch_velocity.sample(x, y, now);
            self.gx = x;
            self.gy = y;
            self.gt = now;
        } else if dt >= 8 {
            let ivx = ((x - self.gx) * 16 / dt as i32).clamp(-192, 192);
            let ivy = ((y - self.gy) * 16 / dt as i32).clamp(-192, 192);
            self.gvx = (self.gvx * 2 + ivx) / 3;
            self.gvy = (self.gvy * 2 + ivy) / 3;
            self.gx = x;
            self.gy = y;
            self.gt = now;
        }
        // 系统边缘手势优先级最高：不管触摸此刻在宿主还是 APP 手里，
        // 一旦表现出“右滑 / 上滑”的意图就由宿主接管。
        if matches!(self.drag, Drag::Pending | Drag::App) {
            self.edge_intent(x,y);
        }
        let dx = x-self.tx0;
        let dy = y-self.ty0;
        if self.drag == Drag::Pending && self.edge != Edge::Bottom {
                let from_bottom = self.prefs.get("corners")==1 && self.ty0>=H-44
                    && (self.tx0<80 || self.tx0>400);
                if (self.ty0<STATUS_H && dy>6) || (from_bottom && dy< -6) {
                    self.sheet_bottom = from_bottom;
                    self.drag = Drag::SheetOpen { y0:self.ty0 };
                } else if dy.abs() > 10
                    && dy.abs() > dx.abs()
                    && self.app_drag_begin(self.ty0, y, now)
                {
                    self.drag = Drag::App;
                } else if self.route == Route::NowPlaying && self.player_can_collapse() && dy > 8 && dy > dx.abs() {
                    self.drag = Drag::Modal {
                        y0: self.ty0,
                        p0: self.modal_p,
                        moved: true,
                    };
                } else if dx.abs() > 36 || dy.abs() > 42 {
                    self.drag = Drag::None;
                    self.pressed = None;
                }
        }
        // Apply the sample that won arbitration, including an app-to-modal
        // handoff on this very same MOVE.
        if self.drag == Drag::App {
            self.with_app(self.route, |app, host| app.touch_move(host,x,y,now));
        }
        match self.drag {
            Drag::Window => self.switch_move(dx,dy,now),
            Drag::Detail{x0} => if let Some(d)=&mut self.detail {d.dx=(x-x0).clamp(0,W)},
            Drag::SheetOpen{y0} => self.move_sheet(0,y-y0),
            Drag::SheetClose{y0,p0} => self.move_sheet(p0,y-y0),
            Drag::Modal{y0,p0,..} => self.modal_p=follow(p0,y0-y,H),
            Drag::Unlock{y0,p0,moved} => {
                self.lock = follow(p0,y-y0,H);
                if !moved && (dy.abs() >= 12 || dx.abs() >= 12) {
                    self.drag = Drag::Unlock{y0,p0,moved:true};
                }
            }
            Drag::Chip{id:IconId::Quick(10),..} => self.wheel_move(x,y),
            Drag::Slide{active:false,..} | Drag::Chip{..}
                if dy.abs()>7 && dy.abs()>dx.abs() => {
                self.drag = Drag::SheetClose{y0:self.ty0,p0:self.sheet_p};
                self.move_sheet(self.sheet_p,dy);
            }
            Drag::Slide{vol,rect,active} if active || dx.abs()>7 => {
                self.drag=Drag::Slide{vol,rect,active:true};
                self.set_sheet_slider(vol,rect,x);
            }
            Drag::Chip{..} if dx.abs()>16 => self.drag=Drag::None,
            _ => {}
        }
    }

    pub fn up(&mut self, x: i32, y: i32, now: u64) {
        self.now = now;
        self.last_input = now;
        if let Some(pos) = self.power {
            self.power_drag = false;
            if pos >= 800 {
                // 滑到底：真正断电。进程会随系统一起结束。
                self.power = None;
                power_off();
            } else {
                // 没滑到底：回弹。
                self.power = Some(0);
            }
            return;
        }
        if self.input.active() {
            self.drag = Drag::None;
            if let Some(out) = self.input.release(x,y,now) {
                self.finish_input(out);
            }
            return;
        }
        if self.gesture_window && (x,y)!=(self.gx,self.gy) && self.drag!=Drag::None {
            self.mv(x,y,now);
        }
        if self.gesture_window {
            // UP 自身也携带时间和最终坐标；即使与最后 MOVE 同批，也不能
            // 沿用处理 MOVE 之前的旧速度。
            (self.gvx, self.gvy) = self.touch_velocity.sample(x, y, now);
            self.gt = now;
        } else if now.saturating_sub(self.gt) > 90 {
            // 旧指数平滑路径保留原有的停顿清零语义。
            self.gvx = 0;
            self.gvy = 0;
        }
        let gvx = self.gvx;
        let gvy = self.gvy;
        let drag = self.drag;
        let pending = drag == Drag::Pending;
        // 只有从头到尾没被拖动接管的触摸才算点按：在图标上拖动不应在抬起时打开它。
        let mut fire: Option<IconId> = None;
        if let Some((id, r, t0)) = self.pressed.take() {
            if pending && r.contains(x, y) && now.saturating_sub(t0) < 600 {
                fire = Some(id);
            }
        }
        match drag {
            Drag::App => {
                let route=self.route;
                let levels=self.with_app(route, |app, host| {
                    let before=app.depth();
                    app.touch_up(host,x,y,now);
                    (before,app.depth())
                });
                if let Some((from,to))=levels {
                    // Settings owns the source for its internal back gesture.
                    if to>from && route==self.route && route==Route::Settings {
                        self.parent_frame=None;
                    } else if to>from && route==self.route && route!=Route::Clock {
                        self.parent_frame=self.last_frame_for(route).map(|buf|(route,to,buf.clone()));
                    } else if to<from { self.parent_frame=None; }
                }
            }
            Drag::Detail{..} => if let Some(d)=&mut self.detail {
                let to=if finish(d.dx,gvx,W/3) {W} else {0};
                d.release = Some(Release::glide(d.dx, to, gvx, now));
            },
            Drag::Window => self.switch_up(x-self.tx0,y-self.ty0,now),
            Drag::SheetOpen { .. } | Drag::SheetClose { .. } => {
                let (v,extent) = if self.sheet_bottom {(-gvy,H)} else {(gvy,SHEET_H)};
                let d = pixels(self.sheet_p,extent);
                let opening = matches!(drag,Drag::SheetOpen{..})
                    || matches!(drag,Drag::SheetClose{p0,..} if p0<512);
                let open = if opening {finish(d,v,extent*2/5)}
                    else {!finish(extent-d,-v,extent*2/5)};
                self.sheet_anim = Some(Release::panel(
                    self.sheet_p, if open { 1024 } else { 0 }, v*1024/extent, now,
                ));
            }
            Drag::Modal { .. } => {
                if finish(pixels(1024-self.modal_p,H),gvy,H/3) {
                    if self.player_can_collapse() { self.settle_player(0, -gvy, now); }
                } else {
                    self.settle_player(1024, -gvy, now);
                }
            }
            Drag::Slide { vol,rect,active:false } => self.set_sheet_slider(vol,rect,x),
            Drag::Slide { .. } => {}
            Drag::Unlock { .. } => {
                if matches!(drag,Drag::Unlock{p0:1024,moved:false,..}) && self.lock==1024 && self.playback.is_loaded() && self.prefs.get("card")==1 && (y-self.ty0).abs()<20
                    && (x-self.tx0).abs()<20 && (535..617).contains(&y) && now.saturating_sub(self.t_down)<500 {
                    match x { 50..=171=>self.prev_track(), 180..=300=>self.toggle_play(), 310..=430=>self.next_track(), _=>{} }
                } else {
                    let target = if finish(pixels(1024-self.lock,H),-gvy,H/3) { 0 } else { 1024 };
                    self.lock_anim = Some(Release::glide(self.lock, target, gvy*1024/H, now));
                }
            }
            Drag::Chip { rect, id } => {
                if rect.contains(x, y) {
                    match id {
                        IconId::Quick(i)=>self.quick_fire(i,x,y,now),
                        _ => {}
                    }
                }
            }
            Drag::None | Drag::Pending => {}
        }
        if pending && fire.is_none() && self.ty0 < STATUS_H && y < STATUS_H && self.sheet_p == 0 {
            self.app_status_tap(now);
        }
        self.edge=Edge::None;
        self.drag = Drag::None;
        if let Some(id) = fire {
            self.fire(id, now);
        }
    }

    /// 宿主自己拥有的点按：标准页头的返回键、快捷面板里的行与开关。
    fn fire(&mut self, id: IconId, now: u64) {
        match id {
            IconId::Back => {
                self.with_app(self.route, |app, host| app.back(host));
            }
            IconId::Mini => self.open_player(now),
            IconId::PlayPause => self.toggle_play(),
            IconId::Quick(_)=>{}
        }
    }

    // ---- drawing orchestration ------------------------------------------

    /// 画一个 APP 的整页（由 APP 自己画，宿主不关心页面内容）。
    fn draw_app(&mut self, route: Route, c: &mut Canvas, font: &mut Text, now: u64) {
        self.with_app(route, |app, host| app.draw(host, c, font, now));
    }

    pub fn draw(&mut self, c: &mut Canvas, font: &mut Text, now: u64) {
        self.draw_frame(c,font,now,None);
    }

    pub(crate) fn draw_frame(&mut self,c:&mut Canvas,font:&mut Text,now:u64,
            mut target:Option<(usize,&mut seek_pages::SeekPages)>) {
        self.draw_serial = self.draw_serial.wrapping_add(1);
        self.diag_capture_us = 0;
        self.now = now;
        self.poll_playback();
        if self.opening_library() {
            self.with_live_app(Route::Library, |app, host| app.prepare_launch(host, font));
        }
        self.tick_anims(now);
        if self.modal_p == 0 || self.modal_p == 1024 {
            self.shared_track = None;
            if !self.shared_label.is_empty() { self.shared_label = Vec::new(); }
        } else if self.shared_track.is_none() {
            self.shared_track = Some(self.mini_source_visible()
                && self.apps.iter().flatten().filter(|a| a.id() == Route::NowPlaying).all(|a| a.can_morph()));
        }
        if self.route == Route::NowPlaying && self.modal_p == 0 && self.surface.is_none()
            && self.modal_anim.is_none() && !matches!(self.drag,Drag::Modal{..}) {
            self.modal_p = 1024;
        }
        if let Some(start)=self.saver_since {
            if self.power.is_none() && self.lock==0{
                self.draw_saver(c,font,now.saturating_sub(start));
                return;
            }
            self.saver_since=None;
        }
        if let Some((page,damage))=target.as_mut() {
            if damage.try_paint(*page,self,c,font) {return;}
        }
        let mut sheet_base = false;
        let fully_locked = self.lock >= 1024 && self.lock_anim.is_none();
        let t_base = std::time::Instant::now();
        if fully_locked {
            // 锁屏底下不用画
        } else if self.switcher.active() {
            self.draw_switcher(c,font);
        } else if let Some(mut d)=self.detail.take() {
            if d.frame.is_empty() {
                d.frame=vec![0;(W*H) as usize];
                self.draw_snapshot_into(d.route,font,&mut d.frame);
                if d.route==Route::Clock && !self.linked(d.route) {
                    let mut buf=vec![self.th.bg;(W*H) as usize];
                    let mut layer=Canvas::new(&mut buf,W as usize,W,H);
                    let n=self.with_app(d.route,|a,h|{a.draw_parent(h,&mut layer,font,now);a.depth()}).unwrap_or(0);
                    self.parent_frame=Some((d.route,n,buf));
                }
            }
            let depth=self.with_app(d.route,|app,_|app.depth()).unwrap_or(0);
            let previous=if depth==1&&self.linked(d.route){self.last_frame_for(Route::NowPlaying)}else{self.parent_frame.as_ref().filter(|(r,n,_)| *r==d.route && *n==depth).map(|(_,_,buf)|buf)};
            detail_pixels(c,previous.map(Vec::as_slice),&d.frame,d.dx,self.th.bg);
            self.detail=Some(d);
        } else if let Some(s) = self.surface {
            self.ensure_backdrop(font);
            self.draw_surface(c, font, s);
        } else {
            // 播放器抽屉底下画它被拉起时的那一页；抽屉全开时底下不用画。
            if self.modal_p < 1024 {
                let under = if self.route == Route::NowPlaying {
                    self.modal_from
                } else {
                    self.route
                };
                // Only compose the visible rows of the frozen underlay. The
                // drawer covers everything below its 44px rounded lip.
                let visible = (self.player_top() + 44).clamp(0,H);
                let covered = self.modal_anim.is_some() || self.modal_p>0
                    || self.sheet_anim.is_some() || self.sheet_p>0;
                let base = if under == Route::Home {
                    self.home_snap.as_ref()
                } else {
                    self.last_frame_for(under)
                };
                // 只有被锁屏、抽屉或控制中心遮住的底层才能复用静帧。
                // 桌面图层被回收或正在补字时，前台应用仍须响应输入并实时绘制。
                // 桌面本身也要回到 draw，才能重建图层或走低内存实时绘制。
                if let Some(buf) = base.filter(|_| covered || self.lock > 0) {
                    if self.sheet_p > 0 && self.modal_p == 0 && self.lock == 0 && buf.len() == (W*H) as usize {
                        // Fuse both background passes before writing the device page.
                        self.paint_sheet_base(c, buf, under != Route::Home);
                        sheet_base = true;
                    } else {
                        c.blit_rows(buf,W as usize,0,visible);
                        if under!=Route::Home {Self::clear_frozen_chrome(c,buf,0,0);}
                    }
                } else {
                    self.draw_app(under, c, font, now);
                }
            }
            if self.modal_p > 0 {
                self.draw_modal(c, font, now);
            }
        }
        let base_us = t_base.elapsed().as_micros();
        if self.diag_prof && base_us > 16_000 {
            eprintln!(
                "prof base route={:?} lock={} base={}us deck={} snap={} modal={} sheet={} detail={}",
                self.route, self.lock, base_us, self.home_deck_ready(),
                self.home_snap.is_some(), self.modal_p, self.sheet_p, self.detail.is_some()
            );
        }
        if self.sheet_p > 0 && self.lock == 0 {
            let strip = target.and_then(|(page, damage)| damage.slider_strip(page));
            self.draw_sheet_overlay(c, font, strip, sheet_base);
        }
        if let Some((kind, until)) = self.hud {
            if now < until {
                self.draw_hud(c, font, kind, now);
            }
        }
        // 播放错误提示：压在页面底部，不影响任何交互区域。
        if let Some((text, t0)) = self.toast.clone() {
            if t0.elapsed().as_millis() >= 2_400 {
                self.toast = None;
            } else {
                self.draw_toast(c, font, &text);
            }
        }
        if self.input.active() {
            let th = self.th;
            self.input.draw(&th, c, font);
        }
        if self.lock > 0 {
            let dy = -pixels(1024-self.lock,H);
            let t_lock = std::time::Instant::now();
            self.draw_lock(c, font, dy);
            if self.diag_prof {
                let lock_us = t_lock.elapsed().as_micros();
                if base_us + lock_us > 16_000 {
                    eprintln!(
                        "prof slow route={:?} lock={} base={}us lockdraw={}us home_snap={}",
                        self.route, self.lock, base_us, lock_us, self.home_snap.is_some()
                    );
                }
            }
        } else if self.sheet_p == 0 {
            self.draw_status_bar(c, font);
        }
        if self.sheet_p==0 && self.lock==0 && self.switcher.fixed_grip() && self.surface.is_none() { self.draw_home_indicator(c); }
        // 关机页盖在所有东西之上。
        if let Some(pos) = self.power {
            self.draw_power(c, font, pos);
        }
    }

    fn draw_home_indicator(&self,c:&mut Canvas) {
        let photo=self.lock>0 || self.on_wallpaper();
        c.rrect_alpha((W-PILL_W)/2,HOME_PILL_Y-3,PILL_W,PILL_H,3,
                     if photo {crate::canvas::WHITE} else {self.th.text},if photo {210}else{150});
    }

    /// 滑动关机页：暗底 + 一条带圆钮的滑轨。
    fn draw_power(&self, c: &mut Canvas, font: &mut Text, pos: i32) {
        let th = self.th;
        c.dim(170);
        let tx = (W - POW_W) / 2;
        c.rrect(tx, POW_Y, POW_W, POW_H, POW_H / 2, th.surf3);
        // 提示文字（滑钮遮住左侧也无所谓，iOS 也这样）。
        font.draw_center(
            c,
            tx + 40,
            tx + POW_W - 24,
            POW_Y + 46,
            "滑动来关机",
            24.0,
            th.text2,
            210,
        );
        let travel = POW_W - POW_KNOB - 8;
        let kx = tx + 4 + pixels(pos,travel);
        c.rrect(kx, POW_Y + 4, POW_KNOB, POW_KNOB, POW_KNOB / 2, th.text);
    }

    /// 切换深色/浅色配色。
    pub fn set_dark(&mut self, dark: bool) {
        self.th = if dark { Theme::dark() } else { Theme::light() };
        self.th.accent=self.accent();
        if self.art.as_ref().and_then(|a| a.fallback).is_some_and(|p| p != self.prefs.get("paper")) {
            self.art = None;
            self.cover_revision = self.cover_revision.wrapping_add(1);
        }
        self.home_retry = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.snap = None;
        self.snap_route = None;
        self.snap_cache.clear();
        self.snap_retry.clear();
        self.switcher.trim();
        self.window_loan = None;
        self.last_frames.clear();
        // 让各 APP 丢掉按旧配色渲染的缓存。
        self.each_app(|app, _host| app.on_theme_changed());
    }
}

/// 滑条卡片内部的可拖动范围。
pub(crate) fn slider_inner(r: Rect) -> Rect {
    Rect {
        x: r.x + 92,
        y: r.y + 26,
        w: r.w - 120,
        h: r.h - 52,
    }
}

pub(crate) fn bt_key(mac:&str)->String{format!("btVol_{}",mac.replace(':',""))}
impl Shell {
    pub fn wired_volume(&self)->i32{self.po_volume.unwrap_or(self.vol).min(self.prefs.get("limit").clamp(0,100))}
    pub fn remember_bt_level(&mut self)->bool{
        if self.bt_level==Some(self.vol){return false}
        let Some(e)=&self.device.wireless else{return false};
        self.prefs.set(&bt_key(&e.mac),self.vol);
        self.bt_level=Some(self.vol);
        true
    }
    pub fn change_output(&mut self,endpoint:Option<crate::media::Wireless>){
        if self.remember_bt_level(){self.save_prefs();}
        let wired=self.wired_volume();
        self.submit(Command::ChangeOutput(endpoint.clone()));
        self.device.wireless=endpoint;
        self.bt_level=None;
        if let Some(e)=&self.device.wireless {
            self.po_volume=Some(wired);
            self.vol=self.prefs.data.get(&bt_key(&e.mac)).copied().unwrap_or(6).clamp(0,self.cap());
            self.bt_level=Some(self.vol);
            self.device.line=false;
            self.revoke_gain();
        }else{
            self.po_volume=None;
            self.vol=wired;
        }
    }
    pub fn bt_format(&self)->String{
        match &self.device.wireless{
            Some(e)=>format!("{} · {} kHz",e.codec,if e.rate%1000==0{(e.rate/1000).to_string()}else{format!("{}.{}",e.rate/1000,e.rate%1000/100)}),
            None=>"本机".to_string()
        }
    }
}

// Keep the blend in cached memory. The mapped framebuffer is write-only here.
fn detail_pixels(c:&mut Canvas, parent:Option<&[Pixel]>, child:&[Pixel], dx:i32, bg:Pixel) {
    let dx=dx.clamp(0,W);
    let alpha=((W-dx)*55/W) as u32;
    let Some(out)=c.contiguous_full(W as usize,H as usize) else {
        c.fill(bg);
        if let Some(src)=parent {
            c.blit_at(src,W as usize,0,0,dx,H,255);
            Shell::clear_frozen_chrome(c,src,0,0);
        }
        c.dim_rect(0,0,dx,H,alpha);
        c.blit_at(child,W as usize,dx,0,W,H,255);
        c.rect(0,0,W,STATUS_H,bg);
        return;
    };
    let w=W as usize;
    let n=dx as usize;
    let py=(HOME_PILL_Y-3) as usize;
    let x=((W-PILL_W)/2) as usize;
    let mut row=[shade(bg,255-alpha);W as usize];
    out[..STATUS_H as usize*w].fill(bg);
    for y in STATUS_H as usize..H as usize {
        let i=y*w;
        if let Some(src)=parent {
            row[..n].copy_from_slice(&src[i..i+n]);
            if (py..py+PILL_H as usize).contains(&y) && n>x {
                let end=n.min(x+PILL_W as usize);
                let base=(py-1)*w;
                row[x..end].copy_from_slice(&src[base+x..base+end]);
            }
            crate::canvas::shade_blocks(&mut row[..n],255-alpha);
        }
        row[n..].copy_from_slice(&child[i..i+w-n]);
        out[i..i+w].copy_from_slice(&row);
    }
}

#[test]
fn detail_matches_padded_renderer() {
    let w=W as usize;
    let h=H as usize;
    let src:Vec<_>=(0..w*h).map(|i|i.wrapping_mul(9137) as Pixel).collect();
    let child:Vec<_>=src.iter().copied().rev().collect();
    let mut a=vec![0;w*h];
    let mut b=vec![0;(w+1)*h];
    for parent in [None,Some(&src[..])] {
        for dx in [0,1,107,239,411,479,480,167,0] {
            detail_pixels(&mut Canvas::new(&mut a,w,W,H),parent,&child,dx,0x7ab3);
            detail_pixels(&mut Canvas::new(&mut b,w+1,W,H),parent,&child,dx,0x7ab3);
            for y in 0..h {
                assert_eq!(&a[y*w..y*w+w],&b[y*(w+1)..y*(w+1)+w],"y={y} dx={dx}");
            }
        }
    }
}
