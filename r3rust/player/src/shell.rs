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

pub(crate) mod card_guard;
pub(crate) mod board;
pub(crate) mod selection;
pub(crate) mod energy;
pub(crate) mod zones;
pub(crate) mod timepiece;
pub(crate) mod writer;
pub(crate) mod telemetry;
pub(crate) mod seek_pages;
#[cfg(test)]
mod resume_tests;
mod artwork;
mod app;
mod switcher;
mod thumbnails;
mod backdrop;
pub(crate) mod preferences;
mod apps;
pub(crate) mod input;

mod lifecycle;
mod frames;
mod preview;
mod session;
mod scheduling;
mod transport;
mod navigation;
mod gestures;
mod drawing;
mod chrome;
mod lock;
mod sheet;

use chrome::*;
pub(crate) use chrome::{card, page_header, gen_art};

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
