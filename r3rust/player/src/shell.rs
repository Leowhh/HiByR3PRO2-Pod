//! 口袋系统 Shell：一个 APP 宿主（AppHost）。宿主负责导航、转场动画和各类
//! 覆盖层（播放器抽屉、快捷面板、锁屏、HUD、状态栏），以及所有 APP 共享的
//! 服务（主题、设备信息、播放状态、曲目、封面）。每个屏幕都是一个 `App`
//! （见 `shell/app.rs`），在 `Shell::build_apps` 里注册；APP 之间互相不可见，
//! 各自的状态不会串。
//! 绘制全部是整数运算并只经由 `canvas`/`font`；副作用以 `Action` 返回，
//! 因此同一份代码既能跑在电脑预览工具里，也能跑在设备上。

use crate::canvas::{blend565, mix, rgb, shade, Canvas};
use crate::eq;
use crate::font::Text;
use crate::media::{
    Command, FileSource, MediaId, MediaKind, MediaMeta, MediaSource, PlaybackApi, SharedState,
    Snapshot,
};
use crate::motion::*;
use crate::theme::{icon, Icon, Theme, MARGIN, PILL_H, PILL_W, STATUS_H};
use std::sync::atomic::Ordering;
use std::sync::Arc;

// 本文件同时被主程序和预览工具（src/bin/render.rs 用 #[path] 引入）当作模块编译，
// 所以子模块路径写死成相对 src/ 的形式，两边解析结果才一致。
#[path = "shell/app.rs"]
mod app;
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
use apps::player::PlayerApp;
use apps::settings::SettingsApp;
use apps::tools::{AboutApp, BatteryApp, ClockApp, ConnectApp, StorageApp};

pub const W: i32 = 480;
pub const H: i32 = 720;

/// 主页指示条（home indicator）的 y。
/// 关机：优先用系统的 poweroff（会走 PMU 断电），失败再退回 reboot 系统调用。
fn power_off() {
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
const HOME_PILL_Y: i32 = H - 10;

#[derive(Clone, PartialEq, Eq)]
pub struct Track {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub ext: String,
    /// CUE 分轨起点（毫秒）；0 表示普通整轨。
    pub start_ms: u32,
    /// CUE 分轨终点（毫秒）；0 表示到文件结尾。
    pub end_ms: u32,
}

impl Track {
    pub fn from_path(p: &str) -> Track {
        let stem = std::path::Path::new(p)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        let ext = std::path::Path::new(p)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_uppercase();
        let (artist, title) = split_name(stem.as_str());
        Track {
            path: p.to_string(),
            title,
            artist,
            ext,
            start_ms: 0,
            end_ms: 0,
        }
    }

    /// CUE 分轨：同一个音频文件，按时间切段。
    pub fn from_cue(p: &str, title: &str, artist: &str, start_ms: u32, end_ms: u32) -> Track {
        let mut t = Track::from_path(p);
        if !title.trim().is_empty() {
            t.title = title.trim().to_string();
        }
        if !artist.trim().is_empty() {
            t.artist = artist.trim().to_string();
        }
        t.start_ms = start_ms;
        t.end_ms = end_ms;
        t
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

#[derive(Clone, PartialEq)]
pub struct Device {
    pub battery: i32,
    pub charging: bool,
    pub voltage_mv: i32,
    pub temp_c: i32,
    pub wifi_up: bool,
    pub wifi_ip: String,
    pub wifi_ssid: String,
    pub wifi_busy: bool,
    pub wifi_scanning: bool,
    pub wifi_aps: Vec<WifiAp>,
    pub bt_up: bool,
    pub bt_addr: String,
    pub bt_busy: bool,
    pub bt_scanning: bool,
    pub bt_devices: Vec<BtDevice>,
    pub time: String,
    pub date_line: String,
    pub uptime: String,
    pub card_used: u64,
    pub card_total: u64,
    pub card_ok: bool,
    pub data_used: u64,
    pub data_total: u64,
    pub serial: String,
    pub build: String,
}

impl Default for Device {
    fn default() -> Self {
        Device {
            battery: 100,
            charging: false,
            voltage_mv: 4391,
            temp_c: 253,
            wifi_up: false,
            wifi_ip: String::new(),
            wifi_ssid: String::new(),
            wifi_busy: false,
            wifi_scanning: false,
            wifi_aps: Vec::new(),
            bt_up: false,
            bt_addr: String::new(),
            bt_busy: false,
            bt_scanning: false,
            bt_devices: Vec::new(),
            time: "17:54".into(),
            date_line: "12月10日 星期四".into(),
            uptime: "2 分钟".into(),
            card_used: 139_400_000_000,
            card_total: 255_800_000_000,
            card_ok: true,
            data_used: 0,
            data_total: 0,
            serial: "8bae2bfe8496c40".into(),
            build: "2026-12-10".into(),
        }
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
}

#[derive(Clone, Debug)]
pub enum Action {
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
    /// 配对并连接一个蓝牙设备。
    BtPair { mac: String },
    /// 连接或断开一个已配对设备。
    BtLink { mac: String, connect: bool },
    /// 桌面布局变了（小组件位置与四格顺序），由主程序写进配置文件。
    HomeLayout { widget_bottom: bool, order: [usize; 4] },
}

/// 宿主自己拥有的可点区域（页面返回键、快捷面板里的两行）。
#[derive(Clone, Copy, PartialEq)]
enum IconId {
    Back,
    Mini,
    PlayPause,
    WifiChip,
    BtChip,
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

/// 当前触摸由谁持有。
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    /// 去向未定的触摸：可能是点按、系统手势，或稍后转交给 APP。
    Pending,
    /// APP 接管了这次触摸（`App::touch_down` / `App::drag_begin` 返回 true）。
    App,
    /// 从底边上滑：当前 APP 缩回桌面图标。
    HomeSwipe { y0: i32 },
    /// 从左边右滑：返回。
    Back { x0: i32 },
    /// 下拉状态栏打开快捷面板。
    SheetOpen { y0: i32 },
    /// 下滑收起快捷面板。
    SheetClose { y0: i32, p0: i32 },
    /// 下拉播放器抽屉。
    Modal { y0: i32, p0: i32, moved: bool },
    /// 上滑解锁。
    Unlock { y0: i32 },
    /// 快捷面板里的开关。
    Chip { rect: Rect, id: IconId },
    /// 快捷面板里的亮度/音量条拖动。
    Slide { vol: bool, rect: Rect },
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

/// 当前曲目的封面位图缓存（key = 曲目路径）。
pub(crate) struct Art {
    key: String,
    big: Vec<u16>,
}

/// 解码后封面的边长（ART_B x ART_B 的 RGB565）。
pub(crate) const ART_B: i32 = 336;

pub struct Shell {
    pub route: Route,
    pub home_page: i32,
    pub page_off: i32,
    page_anim: Option<Tween>,
    pub sel: usize,
    pub vol: i32,
    pub brightness: i32,
    /// 均衡器开关与各段增益（dB），声卡线程读的是 `eq` 模块里的同一份值。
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
    /// 播放状态快照：每帧从播放服务同步，APP 只读不写。
    pub playback: Snapshot,
    /// 播放服务句柄（独立线程）。预览工具不注入，只展示 fixture 快照。
    pb_api: Option<Arc<dyn PlaybackApi>>,
    pb_state: Option<Arc<SharedState>>,
    pb_gen: u32,
    /// seek 之后的一小段时间里进度条要停在目标位置：解码线程还没落位，
    /// 直接读 `state.pos` 会闪回旧值（暂停时甚至一直停在旧值）。
    /// 记单调时钟而不是 `now`：`now` 只在绘制帧更新，暂停久了就严重滞后。
    seek_hold: Option<(u32, std::time::Instant)>,
    /// 刚提交了新的 Play，等解码服务切到新 generation 再采信其状态。
    await_gen: bool,
    /// 已经提示过的播放错误序号，用来避免同一条错误反复弹。
    err_seq_seen: u32,
    /// 底部文本提示（内容, 出现时刻）。用单调时钟，暂停时也能正常计时。
    toast: Option<(String, std::time::Instant)>,
    /// 连续多少首没能正常打开（几乎全是 0 时长），用来防止坏文件无限跳。
    fail_streak: u32,
    /// 播放状态的持久化文件；为空表示不持久化（预览工具）。
    persist_path: Option<String>,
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
    /// 不可变曲目快照。曲库发布时整体替换，后台搜索可安全持有同一 Arc，
    /// 不需要在 UI 线程复制 5000 条路径和标题。
    pub tracks: Arc<Vec<Track>>,
    /// 每次 `set_tracks` 发布递增；用于丢弃旧曲库上的搜索结果。
    pub tracks_revision: u64,
    pub scanning: bool,
    pub th: Theme,
    now: u64,
    surface: Option<Surface>,
    modal_p: i32,
    /// 播放器抽屉是从哪个页面拉起来的（收起时画在底下）。
    modal_from: Route,
    modal_anim: Option<Tween>,
    sheet_p: i32,
    sheet_anim: Option<Tween>,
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
    /// 当前曲目的内嵌封面（路径 key、ART_B² 像素、主色）。
    pub cover: Option<(String, Vec<u16>, (u16, u16))>,
    /// 下一帧显示后要预渲染快照的 APP，这样点按启动动画一开始就有热快照。
    prefetch: Option<Route>,
    /// 锁屏进度：1024 = 完全锁住，0 = 已解锁。
    pub lock: i32,
    lock_anim: Option<Tween>,
    /// 系统输入浮层（软键盘 + 拼音输入法），所有 APP 共用。
    input: InputService,
    /// 关机页：`Some(pos)` 表示正在显示，`pos` 是滑块位置 0..1024。
    power: Option<i32>,
    power_drag: bool,

    home_snap: Option<Vec<u16>>,
    home_dim_snap: Option<Vec<u16>>,
    /// 用户实际看到的上一个画面（按 APP 存），再次打开时显示离开时的
    /// 那一帧（类似 iOS 的冻结画面）。
    last_frames: Vec<(Route, Vec<u16>)>,
    pub(crate) diag_capture_us: u64,
    pub(crate) diag_capture_count: u32,
    last_input: u64,
    snap: Option<Vec<u16>>,
    snap_route: Option<Route>,
    snap_cache: Vec<(Route, Vec<u16>)>,
    /// 压力回收节流：避免后台预热与封面解码反复创建/释放同一份快照。
    last_mem_trim: Option<std::time::Instant>,
    /// /proc/meminfo 最多每秒读取一次，避免空闲主循环反复打开文件。
    next_mem_check: Option<std::time::Instant>,
    mem_available_kb: Option<u64>,
    actions: Vec<Action>,
    /// APP 注册表，见 `Shell::build_apps`。
    apps: Vec<Option<Box<dyn App>>>,
}

impl Shell {
    /// APP 注册表。新增 APP = 给 `Route` 加一个变体 + 写一个实现 `App`
    /// 的 struct + 在这里加一行。槽位按 `App::id` 查找，顺序无所谓。
    fn build_apps() -> Vec<Option<Box<dyn App>>> {
        vec![
            Some(Box::new(HomeApp::new()) as Box<dyn App>),
            Some(Box::new(LibraryApp::new())),
            Some(Box::new(PlayerApp::new())),
            Some(Box::new(SettingsApp::new())),
            Some(Box::new(ConnectApp::new())),
            Some(Box::new(BatteryApp::new())),
            Some(Box::new(ClockApp::new())),
            Some(Box::new(StorageApp::new())),
            Some(Box::new(AboutApp::new())),
        ]
    }

    /// 注册表里该 APP 的下标（只有个位数条目，线性查找足够）。
    fn slot(&self, route: Route) -> Option<usize> {
        self.apps
            .iter()
            .position(|a| a.as_ref().map_or(false, |a| a.id() == route))
    }

    /// 把一个 APP 从注册表里暂时取出交给 `f`，避免 `&mut app` 与
    /// `&mut self` 借用冲突；`f` 结束后原样放回。
    pub(crate) fn diag_capture(&self) -> (u64, u32) {
        (self.diag_capture_us, self.diag_capture_count)
    }

    pub(crate) fn diag_library_draw(
        &self,
    ) -> Option<(u64, u64, u64, u64, u32, u32, u32, u64, u64)> {
        let i = self.slot(Route::Library)?;
        let app = self.apps[i].as_ref()?;
        let lib = app.as_any()?.downcast_ref::<LibraryApp>()?;
        Some((
            lib.diag_sync_us,
            lib.diag_poll_art_us,
            lib.diag_chrome_us,
            lib.diag_list_us,
            lib.diag_rows_written,
            lib.diag_rows_hit,
            lib.diag_index_us as u32,
            lib.diag_art_us,
            lib.diag_text_us,
        ))
    }

    fn with_app<R>(
        &mut self,
        route: Route,
        f: impl FnOnce(&mut dyn App, &mut Shell) -> R,
    ) -> Option<R> {
        let i = self.slot(route)?;
        let mut app = self.apps[i].take()?;
        let r = f(app.as_mut(), self);
        self.apps[i] = Some(app);
        Some(r)
    }

    /// 依次把每个 APP 交给 `f`（同样取出再放回）。
    fn each_app(&mut self, mut f: impl FnMut(&mut dyn App, &mut Shell)) {
        for i in 0..self.apps.len() {
            if let Some(mut app) = self.apps[i].take() {
                f(app.as_mut(), self);
                self.apps[i] = Some(app);
            }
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
            brightness: 84,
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
            playback: Snapshot::default(),
            pb_api: None,
            pb_state: None,
            pb_gen: 0,
            seek_hold: None,
            await_gen: false,
            err_seq_seen: 0,
            toast: None,
            fail_streak: 0,
            persist_path: None,
            restored: false,
            session_started: false,
            resume_sec: 0,
            pending_seek: None,
            last_key: (usize::MAX, false, 0, false, -1, 0),
            last_write: std::time::Instant::now(),
            device: Device::default(),
            tracks: Arc::new(Vec::new()),
            tracks_revision: 0,
            scanning: false,
            th: Theme::dark(),
            now: 0,
            surface: None,
            modal_p: 0,
            modal_from: Route::Library,
            lock: 1024,
            lock_anim: None,
            power: None,
            power_drag: false,
            input: InputService::new(),
            modal_anim: None,
            sheet_p: 0,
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
            cover: None,
            prefetch: None,
            home_snap: None,
            home_dim_snap: None,
            last_frames: Vec::new(),
            diag_capture_us: 0,
            diag_capture_count: 0,
            last_input: 0,
            snap: None,
            snap_route: None,
            snap_cache: Vec::new(),
            last_mem_trim: None,
            next_mem_check: None,
            mem_available_kb: None,
            actions: Vec::new(),
            apps: Shell::build_apps(),
        }
    }

    pub fn actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// 归档即将显示的那一帧。之后的打开/关闭转场复用它，缩放的那一页
    /// 就是用户最后看到的画面，而不是过期的启动快照。
    pub fn capture_last_frame(&mut self, buf: &[u16]) {
        if std::env::var_os("R3_UX_CAPTURE").is_some_and(|v| v == "0") {
            return;
        }
        if self.surface.is_some()
            || self.sheet_p > 0
            || (self.modal_p > 0 && self.modal_p < 1024)
            || self.lock > 0
            || self.input.active()
            || self.route == Route::Home
        {
            return;
        }
        if buf.len() < (W * H) as usize {
            return;
        }
        let t = std::time::Instant::now();
        let route = self.route;
        let n = (W * H) as usize;
        self.diag_capture_count = self.diag_capture_count.wrapping_add(1);
        if let Some((_, dst)) = self.last_frames.iter_mut().find(|(r, _)| *r == route) {
            dst[..n].copy_from_slice(&buf[..n]);
            self.diag_capture_us = t.elapsed().as_micros() as u64;
            return;
        }
        // 两条足够（当前 APP + 上一个）；设备只有 56MB，每条 675KB。
        if self.last_frames.len() >= 2 {
            self.last_frames.remove(0);
        }
        self.last_frames.push((route, buf[..n].to_vec()));
        self.diag_capture_us = t.elapsed().as_micros() as u64;
    }

    fn last_frame_for(&self, route: Route) -> Option<&Vec<u16>> {
        self.last_frames
            .iter()
            .find(|(r, _)| *r == route)
            .map(|(_, b)| b)
    }

    fn mem_available_kb() -> Option<u64> {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
        line.split_whitespace().nth(1)?.parse().ok()
    }

    /// 系统内存吃紧时回收可重建的路由冻结帧和非活跃快照。
    /// 默认开启；R3_MEM_TRIM=0 仅供 A/B 回归关闭。
    /// 当前 APP 状态、home_snap、播放队列和封面均保留，转场期间不清理。
    pub fn maybe_trim_memory(&mut self, _now: u64) {
        if std::env::var_os("R3_MEM_TRIM").map(|v| v == "0").unwrap_or(false) {
            return;
        }
        if self.page_anim.is_some()
            || self.modal_anim.is_some()
            || self.sheet_anim.is_some()
            || self.surface.is_some()
            || self.sheet_p > 0
            || self.modal_p > 0
            || self.lock > 0
            || self.input.active()
        {
            return;
        }
        if self.last_mem_trim.map(|t| t.elapsed().as_secs() < 5).unwrap_or(false) {
            return;
        }
        let now = std::time::Instant::now();
        if self.next_mem_check.map(|t| now >= t).unwrap_or(true) {
            self.mem_available_kb = Self::mem_available_kb();
            self.next_mem_check = Some(now + std::time::Duration::from_secs(1));
        }
        if self.mem_available_kb.map_or(true, |kb| kb >= 9 * 1024) {
            return;
        }
        let released = self.snap_cache.iter().map(|(_, b)| b.len() * 2).sum::<usize>()
            + self.home_dim_snap.as_ref().map_or(0, |b| b.len() * 2)
            + self.last_frames.iter().map(|(_, b)| b.len() * 2).sum::<usize>()
            + self.snap.as_ref().map_or(0, |b| b.len() * 2);
        self.snap_cache.clear();
        self.home_dim_snap = None;
        // last_frames/snap 只用于再次进入 APP 的冻结画面，丢掉后可走实时绘制。
        // home_snap 保留：它是桌面转场背景，重建会带来明显长帧。
        self.last_frames.clear();
        self.snap = None;
        self.snap_route = None;
        self.last_mem_trim = Some(now);
        if std::env::var_os("R3_MEMTRIM_LOG").is_some() {
            eprintln!("memtrim released_estimate={released} route={:?}", self.route);
        }
    }

    /// QA 低频资源账目，仅在 R3_MEMPROF 开启时由主循环调用。
    pub fn debug_mem_line(&self, now: u64) -> String {
        let pixels = |v: &Option<Vec<u16>>| v.as_ref().map_or(0, |b| b.len() * 2);
        let home = pixels(&self.home_snap);
        let dim = pixels(&self.home_dim_snap);
        let last = self.last_frames.iter().map(|(_, b)| b.len() * 2).sum::<usize>();
        let snap = pixels(&self.snap);
        let snap_cache = self.snap_cache.iter().map(|(_, b)| b.len() * 2).sum::<usize>();
        let cover = self.cover.as_ref().map_or(0, |(_, px, _)| px.len() * 2);
        let art = self.art.as_ref().map_or(0, |a| a.big.len() * 2);
        let mut app_bytes = 0usize;
        for app in self.apps.iter().flatten() {
            app_bytes += app.debug_mem_bytes();
        }
        format!(
            "memprof t={now} route={:?} home={home} dim={dim} last={}@{last} snap={snap} snapcache={}@{snap_cache} cover={cover} art={art} app={app_bytes}",
            self.route,
            self.last_frames.len(),
            self.snap_cache.len(),
        )
    }

    /// 强制显示某个屏幕（预览/调试用，无动画）。
    pub fn preview_route(&mut self, route: Route) {
        self.route = route;
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        self.modal_p = if route == Route::NowPlaying { 1024 } else { 0 };
        self.modal_anim = None;
        self.sheet_p = 0;
        self.sheet_anim = None;
        self.surface = None;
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
                artist: tr.artist.clone(),
                art_key: tr.path.clone(),
                ext: tr.ext.clone(),
                kind: MediaKind::Local,
            }));
        }
        self.playback.playing = true;
        self.playback.pos = pos;
        self.playback.total = total;
        self.playback.rate = rate;
    }

    pub fn preview_sheet(&mut self, p: i32) {
        self.sheet_p = p;
    }

    pub fn preview_modal(&mut self, p: i32) {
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
        self.power = Some(0);
        self.power_drag = false;
    }

    /// 立即锁屏（开机与电源键用），并清掉进行中的触摸。
    pub fn lock_now(&mut self, _now: u64) {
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
        if self.home_snap.is_none() {
            self.render_home_snapshot(font);
        }
        // 开机时预渲染三个全屏 APP 快照。否则第一次点按要花 50-70ms 画文字，
        // 弹簧动画迟迟动不了。
        for route in [Route::Library, Route::Settings, Route::Clock] {
            self.cache_snapshot(route, font);
        }
    }

    pub fn take_prefetch(&mut self) -> Option<Route> {
        self.prefetch.take()
    }

    /// 帧已翻转：渲染手指按着的那个 APP 的快照，不会拖慢用户正看到的画面。
    pub fn prefetch(&mut self, route: Route, font: &mut Text, now: u64) {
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
    pub fn set_cover(&mut self, key: String, px: Vec<u16>, pal: (u16, u16)) {
        self.cover = Some((key, px, pal));
        self.art = None;
        self.home_snap = None;
        self.home_dim_snap = None;
        self.snap = None;
        self.snap_route = None;
        self.snap_cache
            .retain(|(r, _)| *r != Route::Library && *r != Route::NowPlaying);
    }

    /// 桌面布局变了：转场复用的桌面快照已经过期。
    pub(crate) fn invalidate_home(&mut self) {
        self.home_snap = None;
        self.home_dim_snap = None;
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

    pub fn set_tracks(&mut self, tracks: Vec<Track>) {
        // 曲库重新扫描后下标可能整体变化，旧队列作废，下次播放时重建。
        if tracks.len() != self.tracks.len()
            || tracks.iter().zip(self.tracks.iter()).any(|(a, b)| a.path != b.path)
        {
            self.queue.clear();
        }
        self.tracks = Arc::new(tracks);
        self.tracks_revision = self.tracks_revision.wrapping_add(1);
        // 让各 APP 修正自己的状态（例如音乐库把滚动位置钳回列表范围）。
        self.each_app(|app, host| app.on_tracks_changed(host));
        self.snap = None;
        self.snap_route = None;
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
        s.push_str(&format!("vol={}\n", self.vol));
        s.push_str(&format!("queue_all={}\n", u8::from(all)));
        if !all {
            // 大队列按曲目下标存：排序后的“全部歌曲”动辄几千条，
            // 一条路径一行会把状态文件写到几百 KB，每次切歌都落盘太伤卡。
            if self.queue.len() >= 64 {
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
        let Some(path) = self.persist_path.clone() else {
            return;
        };
        let text = self.persist_text();
        let tmp = format!("{}.tmp", path);
        if std::fs::write(&tmp, text.as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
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
        if self.persist_key() == self.last_key && self.last_write.elapsed().as_secs() < 5 {
            return;
        }
        self.persist_write();
    }

    /// 退出前强制写一次。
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
                        self.vol = v.clamp(0, 100);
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
        if self.restored || self.session_started || self.tracks.is_empty() {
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
                artist: tr.artist.clone(),
                art_key: tr.path.clone(),
                ext: tr.ext.clone(),
                kind: MediaKind::Local,
            }));
            self.playback.playing = false;
            self.playback.ended = false;
            // 时长要等真正加载才知道；先用 44.1k 把断点秒数显示出来。
            self.playback.rate = 44_100;
            self.playback.pos = pos.saturating_mul(44_100);
            self.playback.total = 0;
            self.resume_sec = pos;
            self.restored = true;
        } else if let Some(i) = sel.filter(|i| *i < self.tracks.len()) {
            self.sel = i;
        }
        self.last_key = (usize::MAX, false, 0, false, -1, 0);
    }

    pub fn hud_volume(&mut self, v: i32, now: u64) {
        self.vol = v.clamp(0, 100);
        self.show_hud(HudKind::Volume, now);
    }

    pub fn hud_brightness(&mut self, v: i32, now: u64) {
        self.brightness = v.clamp(0, 100);
        self.show_hud(HudKind::Brightness, now);
    }

    /// 底部文本提示（播放错误等），2.4 秒后自动消失。
    fn show_toast(&mut self, text: String) {
        self.toast = Some((text, std::time::Instant::now()));
    }

    /// 某个 APP 是否还欠帧（自己的滚动惯性、补间）。
    fn app_animating(&self, route: Route, now: u64) -> bool {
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
    fn animating(&self, now: u64) -> bool {
        self.page_anim.is_some()
            || self.modal_anim.is_some()
            || self.sheet_anim.is_some()
            || self.surface.map(|s| s.anim.is_some()).unwrap_or(false)
            || self.drag != Drag::None
            || self.lock_anim.is_some()
            || self.hud.is_some()
            || self.prefetch.is_some()
            || self.input.animating()
            || self
                .toast
                .as_ref()
                .map(|(_, t0)| t0.elapsed().as_millis() < 2_400)
                .unwrap_or(false)
            // seek 落位期间保持重绘：暂停时没有播放进度驱动，桌面小组件
            // 否则会停在旧位置不动。
            || self
                .seek_hold
                .map(|(_, t0)| t0.elapsed().as_millis() < 2_000)
                .unwrap_or(false)
            || self.app_animating(self.route, now)
            || (self.modal_p > 0 && self.app_animating(self.modal_from, now))
    }

    pub fn needs_frame(&self, now: u64) -> bool {
        self.animating(now)
    }

    pub fn assets_pending(&self) -> bool {
        self.apps
            .iter()
            .flatten()
            .any(|app| app.assets_pending())
    }

    /// 非阻塞接收当前页面的后台资源；返回是否需要一次重绘。
    pub fn poll_assets(&mut self) -> bool {
        let route = self.route;
        self.with_app(route, |app, _host| app.poll_assets())
            .unwrap_or(false)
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
    }

    /// 手指按在桌面图标上时预约：下一帧翻转后预渲染该 APP 的快照。
    pub(crate) fn set_prefetch(&mut self, route: Route) {
        self.prefetch = Some(route);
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
        self.close_modal(now);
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
        self.poll_playback();
    }

    /// 把服务状态搬进 UI 快照：进度每帧读原子，元数据只在切歌时取一次。
    /// 主循环和 draw 都会调用，保证不重绘时状态也是新的。
    /// 返回值表示当前媒体换了（用于开播后重新下发硬件音量）。
    pub(crate) fn poll_playback(&mut self) -> bool {
        let Some(state) = self.pb_state.clone() else {
            return false;
        };
        let gen = state.generation();
        // 刚提交新的 Play：worker 还没切过去，state 里剩的是上一首的状态。
        // 照抄会把"上一首已播完"的 ended 立刻当成新曲结束，触发自动续播把
        // 用户刚点的歌顶掉，进度也会瞬间跳回旧值。等 generation 变了再采信。
        let stale = self.await_gen && gen == self.pb_gen;
        // 恢复态还没有向解码服务提交 Play，服务里的 0 不是“上次进度归零”。
        // 在用户按播放前保留 apply_saved 写入的断点，否则 poll_playback 会
        // 在扫描完成后的第一帧把 pos 覆盖成 0，并由 persist_tick 写回磁盘。
        let keep_resume = self.restored;
        if !stale {
            self.await_gen = false;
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
            if let Some((target, t0)) = self.seek_hold {
                if t0.elapsed().as_millis() < 2_000 {
                    self.playback.pos = target;
                } else {
                    self.seek_hold = None;
                }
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
            self.playback.media = state.media();
            true
        } else {
            false
        };
        // 恢复断点：曲目刚加载时 total 还是 0，等元数据到位再 seek。
        if let Some((sec, t0)) = self.pending_seek {
            if state.total.load(Ordering::Relaxed) > 0 {
                self.pending_seek = None;
                self.seek_sec(sec);
            } else if t0.elapsed().as_millis() > 3_000 {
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
        changed
    }
    fn submit(&mut self, cmd: Command) {
        if let Some(api) = &self.pb_api {
            api.submit(cmd);
        }
    }

    /// 播放本地曲库第 i 首。
    pub(crate) fn play_track(&mut self, i: usize) {
        self.session_started = true;
        // 换曲后旧的 seek 目标失效，别让进度条钉在上一首的位置。
        self.seek_hold = None;
        // 新曲的状态要等解码服务切换后再读，避免沿用上一首的 ended/pos。
        self.await_gen = true;
        let (title, artist, path, ext) = match self.tracks.get(i) {
            Some(tr) => (
                tr.title.clone(),
                tr.artist.clone(),
                tr.path.clone(),
                tr.ext.clone(),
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
        self.playback.media = Some(Arc::new(meta.clone()));
        self.playback.playing = true;
        self.playback.ended = false;
        self.playback.pos = 0;
        self.playback.total = 0;
        self.submit(Command::Play { source, meta });
    }

    pub(crate) fn toggle_play(&mut self) {
        // 恢复态：UI 上有上次的曲目，但解码器还没加载。用户点播放才真正开播，
        // 并从断点继续，避免开机就自动出声。
        if self.restored {
            self.restored = false;
            let i = self.playback.track_index().unwrap_or(self.sel);
            let sec = self.resume_sec;
            self.resume_sec = 0;
            if i < self.tracks.len() {
                self.play_track(i);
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

    pub(crate) fn seek_sec(&mut self, sec: u32) {
        if self.playback.is_loaded() {
            let rate = self.playback.rate.max(1);
            // 拖到最末尾时留最后 1 秒：正好落在 EOF 上解码器找不到帧，
            // 反而会变成一次“无效 seek”。
            let end = self.playback.total / rate;
            let sec = if end > 1 { sec.min(end - 1) } else { sec };
            self.playback.pos = sec.saturating_mul(rate);
            // 在解码线程确认落位之前，进度显示先钉在目标上（见 `seek_hold`）。
            self.seek_hold = Some((self.playback.pos, std::time::Instant::now()));
            // CUE 分轨：对外是"本轨内秒数"，提交给解码器要加回本轨起点。
            let abs = sec + self.cue_offset_sec();
            self.submit(Command::SeekSec(abs));
        }
    }

    /// 当前曲目的 CUE 起点（秒）；普通整轨为 0。
    fn cue_offset_sec(&self) -> u32 {
        self.playback
            .track_index()
            .and_then(|i| self.tracks.get(i))
            .map(|t| t.start_ms / 1000)
            .unwrap_or(0)
    }

    /// 本地曲库的上一首/下一首（流媒体 APP 自己管理播放列表）。
    /// 随机播放时跳到队列里另一首随机曲目。
    pub(crate) fn next_track(&mut self) {
        self.ensure_queue();
        if self.queue.is_empty() {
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

    /// 停止播放并清空快照（拔卡时用）。
    pub(crate) fn stop_playback(&mut self) {
        self.submit(Command::Stop);
        self.playback = Snapshot::default();
    }

    pub(crate) fn set_vol(&mut self, v: i32) {
        self.vol = v.clamp(0, 100);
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
    fn cancel_app_touch(&mut self) {
        self.with_app(self.route, |app, _host| app.touch_cancel());
    }

    // ---- 几何 ------------------------------------------------------------

    /// APP 在桌面上的出发/落点矩形：优先用桌面当前的实际格子（布局可以
    /// 被拖动改过），桌面以外的页面由 APP 自己用 `App::origin` 声明。
    fn app_origin(&mut self, route: Route) -> Rect {
        if let Some(Some(r)) = self.with_app(Route::Home, |app, _host| app.home_slot(route)) {
            return r;
        }
        self.with_app(route, |app, _host| app.origin()).unwrap_or(Rect {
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
        let full = 500;
        let y = -full + self.sheet_p * full / 1024;
        Rect { x: 0, y, w: W, h: full }
    }

    // ---- 动画 ------------------------------------------------------------

    fn start_surface_open(&mut self, route: Route, now: u64) {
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
        // 记住抽屉盖在哪个页面上面，收起时回到那里。
        if self.route != Route::NowPlaying {
            self.modal_from = self.route;
        }
        self.modal_anim = Some(Tween {
            from: self.modal_p,
            to: 1024,
            t0: now,
            dur: MODAL_MS,
            curve: spring,
        });
    }

    fn close_modal(&mut self, now: u64) {
        self.modal_anim = Some(Tween {
            from: self.modal_p,
            to: 0,
            t0: now,
            dur: MODAL_MS,
            curve: ease_in_out,
        });
    }

    fn open_sheet(&mut self, now: u64) {
        self.sheet_anim = Some(Tween {
            from: self.sheet_p,
            to: 1024,
            t0: now,
            dur: SHEET_MS,
            curve: spring,
        });
    }

    fn close_sheet(&mut self, now: u64) {
        self.sheet_anim = Some(Tween {
            from: self.sheet_p,
            to: 0,
            t0: now,
            dur: SHEET_MS,
            curve: ease_in_out,
        });
    }

    /// 回到桌面：当前页面缩回它的图标（播放器缩回桌面小组件的位置）。
    pub fn go_home(&mut self, now: u64) {
        self.sheet_anim = None;
        self.sheet_p = 0;
        self.modal_anim = None;
        if self.route == Route::Home {
            return;
        }
        let route = self.route;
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
        self.each_app(|app, host| app.tick(host, now));
    }

    fn tick_anims(&mut self, now: u64) {
        // HUD 到期的当帧就撤掉，这样 `needs_frame` 可以靠 `hud.is_some()`
        // 请求那一帧擦除。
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
        self.tick_apps(now);
        self.input.tick(now);
        if let Some(t) = self.modal_anim {
            if t.done(now) {
                self.modal_p = t.to;
                self.modal_anim = None;
                if t.to == 1024 {
                    self.route = Route::NowPlaying;
                } else {
                    self.route = self.modal_from;
                }
            } else {
                self.modal_p = t.value(now);
            }
        }
        if let Some(t) = self.sheet_anim {
            if t.done(now) {
                self.sheet_p = t.to;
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
                    s.p = a.target();
                    s.anim = None;
                    if s.p >= 1024 {
                        self.route = s.route;
                        self.home_page = Shell::app_page(s.route);
                        self.page_off = -self.home_page * W;
                        self.surface = None;
                    } else {
                        self.route = Route::Home;
                        if s.route == Route::NowPlaying {
                            self.modal_p = 0;
                        }
                        self.surface = None;
                    }
                } else {
                    s.anim = Some(a);
                    self.surface = Some(s);
                }
            }
            self.settle_stalled_surface(now);
        }
    }

    /// 没有动画的转场层是个死状态：它不请求帧，`down()` 又忽略所有触摸，
    /// 设备看上去就像冻住了。它出现在抬起事件丢失、或启动等待的快照一直
    /// 没到的时候。这里把它了结掉，而不是让 shell 卡住。
    fn settle_stalled_surface(&mut self, now: u64) {
        let idle = now.saturating_sub(self.last_input);
        if self.drag != Drag::None && idle > 1200 {
            // 系统弄丢了 touch-up（或手指离开了面板）。
            self.cancel_app_touch();
            self.drag = Drag::None;
            self.pressed = None;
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
            .any(|a| a.id() == route && a.host_back())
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
        let take = match edge {
            Edge::Left => dx > 14 && dx > dy.abs() + 6,
            Edge::Bottom => dy < -12 && dy.abs() > dx.abs() + 4,
            Edge::None => false,
        };
        if !take {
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
                self.drag = Drag::App;
                return true;
            }
        }
        if self.drag == Drag::App {
            self.cancel_app_touch();
        }
        self.edge = Edge::None;
        self.pressed = None;
        self.drag = match edge {
            Edge::Left => Drag::Back { x0: self.tx0 },
            _ => Drag::HomeSwipe { y0: self.ty0 },
        };
        true
    }

    pub fn down(&mut self, x: i32, y: i32, now: u64) {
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
                self.power_drag = true;
            } else {
                self.power = None;
            }
            return;
        }
        if self.lock > 0 {
            if self.lock_anim.is_none() {
                self.drag = Drag::Unlock { y0: y };
            }
            return;
        }
        // 输入浮层是模态的：它在的时候所有触摸都归它，APP 与系统手势都不响应。
        if self.input.active() {
            self.input.down(x, y);
            self.drag = Drag::None;
            return;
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
        if self.surface.is_some() {
            return;
        }
        // 从状态栏开始的拖动会把快捷面板拉下来。
        if y < STATUS_H {
            self.drag = Drag::Pending;
            return;
        }
        // 边缘手势不抢触摸，只等方向意图：从边缘附近开始的纵向滚动仍然是
        // 滚动。非 Home 路由一律记下 watcher —— 即使接下来由 APP 接管触摸，
        // “右滑返回 / 上滑回桌面”也始终是系统手势。
        if self.route != Route::Home {
            if y >= H - 44 {
                self.edge = Edge::Bottom;
            } else if x < 44 {
                self.edge = Edge::Left;
            }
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
        if self.route != Route::Home && y < 176 && x < 100 && self.app_host_back(self.route) {
            self.pressed = Some((
                IconId::Back,
                Rect {
                    x: 0,
                    y: 88,
                    w: 104,
                    h: 96,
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
                let tx = (W - POW_W) / 2;
                let travel = POW_W - POW_KNOB - 8;
                let rel = (x - tx - 4).clamp(0, travel);
                self.power = Some(rel * 1024 / travel);
            }
            return;
        }
        if self.input.active() {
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
        if matches!(self.drag, Drag::Pending | Drag::App) && self.edge_intent(x, y) {
            return;
        }
        match self.drag {
            Drag::Pending => {
                let dx = x - self.tx0;
                let dy = y - self.ty0;
                if self.ty0 < STATUS_H && dy > 16 {
                    self.drag = Drag::SheetOpen { y0: self.ty0 };
                } else if dy.abs() > 10
                    && dy.abs() > dx.abs()
                    && self.app_drag_begin(self.ty0, y, now)
                {
                    self.drag = Drag::App;
                } else if self.route == Route::NowPlaying && dy > 24 && dy > dx.abs() {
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
            Drag::App => {
                let route = self.route;
                self.with_app(route, |app, host| app.touch_move(host, x, y, now));
            }
            Drag::HomeSwipe { y0 } => {
                let p = ((y0 - y) * 1024 / 300).clamp(0, 1024);
                if let Some(mut s) = self.surface {
                    s.p = 1024 - p;
                    s.anim = None;
                    self.surface = Some(s);
                } else if self.route != Route::Home && p > 8 {
                    let r = self.app_origin(self.route);
                    self.surface = Some(Surface {
                        route: self.route,
                        rect: r,
                        p: 1024 - p,
                        anim: None,
                    });
                    // 播放器抽屉缩回桌面：抽屉进度同步归零，否则缩完后它还盖在桌面上。
                    if self.route == Route::NowPlaying {
                        self.modal_p = 0;
                    }
                    self.route = Route::Home;
                }
            }
            Drag::Back { x0 } => {
                let p = ((x - x0) * 1024 / 320).clamp(0, 1024);
                if let Some(mut s) = self.surface {
                    s.p = 1024 - p;
                    s.anim = None;
                    self.surface = Some(s);
                } else if self.route != Route::Home && p > 8 {
                    let r = self.app_origin(self.route);
                    self.surface = Some(Surface {
                        route: self.route,
                        rect: r,
                        p: 1024 - p,
                        anim: None,
                    });
                    if self.route == Route::NowPlaying {
                        self.modal_p = 0;
                    }
                    self.route = Route::Home;
                }
            }
            Drag::SheetOpen { y0 } => {
                let _ = y0;
                self.sheet_p = ((y.clamp(0, 300)) * 1024 / 300).clamp(0, 1024);
            }
            Drag::SheetClose { y0, p0 } => {
                self.sheet_p = (p0 + (y - y0) * 1024 / 220).clamp(0, 1024);
            }
            Drag::Modal { y0, p0, .. } => {
                self.modal_p = (p0 - (y - y0) * 1024 / 300).clamp(0, 1024);
            }
            Drag::Slide { vol, rect } => {
                let v = ((x - rect.x) * 100 / rect.w).clamp(0, 100);
                if vol {
                    self.vol = v;
                    self.actions.push(Action::Volume(v));
                } else {
                    self.brightness = v;
                    self.actions.push(Action::Brightness(v));
                }
            }
            Drag::Chip { .. } => {}
            Drag::Unlock { y0 } => {
                let p = ((y0 - y) * 1024 / 300).clamp(0, 1024);
                self.lock = 1024 - p;
            }
            Drag::None => {}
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
            if let Some(out) = self.input.up(x, y) {
                self.finish_input(out);
            }
            return;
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
                self.with_app(self.route, |app, host| app.touch_up(host, x, y, now));
            }
            Drag::HomeSwipe { .. } | Drag::Back { .. } => {
                let p = if let Some(s) = self.surface { s.p } else { 1024 };
                let flick_home = gvy < -7 || gvx > 7;
                // 甩动或拖过中线就完成收起；拖得短就弹回 APP。保留手指松开时的
                // 速度，让弹簧接着手势走，而不是另起一条不连贯的缓动曲线。
                let to_home = flick_home || p < 700;
                if let Some(s) = self.surface {
                    let velocity = match drag {
                        Drag::Back { .. } => gvx * 205,
                        Drag::HomeSwipe { .. } => -gvy * 218,
                        _ => 0,
                    };
                    let target = if to_home { 0 } else { 1024 };
                    self.surface = Some(Surface {
                        route: s.route,
                        rect: s.rect,
                        p: s.p,
                        anim: Some(Spring::new(s.p, target, velocity, now)),
                    });
                }
            }
            Drag::SheetOpen { .. } | Drag::SheetClose { .. } => {
                if self.sheet_p < 620 || gvy < -7 {
                    self.close_sheet(now);
                } else {
                    self.open_sheet(now);
                }
            }
            Drag::Modal { .. } => {
                if self.modal_p < 700 || gvy > 7 {
                    self.close_modal(now);
                } else {
                    self.open_modal(now);
                }
            }
            Drag::Slide { .. } => {}
            Drag::Unlock { .. } => {
                if self.lock < 620 || gvy < -7 {
                    self.lock_anim = Some(Tween {
                        from: self.lock,
                        to: 0,
                        t0: now,
                        dur: 320,
                        curve: ease_out,
                    });
                } else {
                    self.lock_anim = Some(Tween {
                        from: self.lock,
                        to: 1024,
                        t0: now,
                        dur: 260,
                        curve: ease_out,
                    });
                }
            }
            Drag::Chip { rect, id } => {
                if rect.contains(x, y) {
                    match id {
                        IconId::WifiChip => self.actions.push(Action::Wifi(!self.device.wifi_up)),
                        IconId::BtChip => self.actions.push(Action::Bt(!self.device.bt_up)),
                        IconId::PlayPause => self.toggle_play(),
                        _ => {}
                    }
                }
            }
            Drag::None | Drag::Pending => {}
        }
        // 状态栏点按：APP 自己不处理就离开它回桌面（iOS 风格）。
        if pending && fire.is_none() && y < STATUS_H && self.sheet_p == 0 {
            if self.route != Route::Home && !self.app_status_tap(now) {
                self.go_home(now);
            }
        }
        self.drag = Drag::None;
        if let Some(id) = fire {
            self.fire(id, now);
        }
    }

    /// 宿主自己拥有的点按：标准页头的返回键、快捷面板里的行与开关。
    fn fire(&mut self, id: IconId, now: u64) {
        match id {
            // APP 有二级页面时先退一级，退到底才回桌面。
            IconId::Back => {
                let route = self.route;
                let kept = self
                    .with_app(route, |app, host| app.back(host))
                    .unwrap_or(false);
                if !kept {
                    self.go_home(now);
                }
            }
            IconId::Mini => self.open_player(now),
            IconId::PlayPause => self.toggle_play(),
            IconId::WifiChip => self.actions.push(Action::Wifi(!self.device.wifi_up)),
            IconId::BtChip => self.actions.push(Action::Bt(!self.device.bt_up)),
        }
    }

    /// 快捷面板里的控件命中。返回 true = 触摸归宿主；`down` 时顺带设置拖动状态。
    fn sheet_hit(&mut self, x: i32, y: i32, now: u64, down: bool) -> bool {
        let sr = self.sheet_rect();
        let bright = Rect {
            x: 28,
            y: sr.y + 150,
            w: 424,
            h: 56,
        };
        let vol = Rect {
            x: 28,
            y: sr.y + 226,
            w: 424,
            h: 56,
        };
        let tall = |r: Rect| Rect {
            x: r.x,
            y: r.y - 12,
            w: r.w,
            h: r.h + 24,
        };
        if tall(bright).contains(x, y) {
            if down {
                self.drag = Drag::Slide {
                    vol: false,
                    rect: bright,
                };
            }
            return true;
        }
        if tall(vol).contains(x, y) {
            if down {
                self.drag = Drag::Slide { vol: true, rect: vol };
            }
            return true;
        }
        // 正在播放那一行：右边的圆钮是播放/暂停，其余区域打开播放器。
        let pr = Rect {
            x: W - 100,
            y: sr.y + 44,
            w: 56,
            h: 56,
        };
        if pr.contains(x, y) {
            if down {
                self.pressed = Some((IconId::PlayPause, pr, now));
                self.drag = Drag::Pending;
            }
            return true;
        }
        let row = Rect {
            x: 20,
            y: sr.y + 28,
            w: W - 40,
            h: 92,
        };
        if row.contains(x, y) && self.playback.is_loaded() {
            if down {
                self.pressed = Some((IconId::Mini, row, now));
                self.drag = Drag::Pending;
            }
            return true;
        }
        if let Some((id, r)) = self.sheet_chip_hit(x, y) {
            if down {
                self.drag = Drag::Chip { rect: r, id };
            }
            return true;
        }
        false
    }

    fn sheet_chip_hit(&self, x: i32, y: i32) -> Option<(IconId, Rect)> {
        let sr = self.sheet_rect();
        let w = Rect {
            x: 28,
            y: sr.y + 330,
            w: 204,
            h: 96,
        };
        let b = Rect {
            x: 252,
            y: sr.y + 330,
            w: 204,
            h: 96,
        };
        if w.contains(x, y) {
            return Some((IconId::WifiChip, w));
        }
        if b.contains(x, y) {
            return Some((IconId::BtChip, b));
        }
        None
    }

    // ---- drawing orchestration ------------------------------------------

    /// 画一个 APP 的整页（由 APP 自己画，宿主不关心页面内容）。
    fn draw_app(&mut self, route: Route, c: &mut Canvas, font: &mut Text, now: u64) {
        self.with_app(route, |app, host| app.draw(host, c, font, now));
    }

    pub fn draw(&mut self, c: &mut Canvas, font: &mut Text, now: u64) {
        self.now = now;
        self.poll_playback();
        self.tick_anims(now);
        if self.route == Route::NowPlaying && self.modal_p == 0 && self.surface.is_none() {
            self.modal_p = 1024;
        }
        let fully_locked = self.lock >= 1024 && self.lock_anim.is_none();
        if fully_locked {
            // 锁屏底下不用画
        } else if let Some(s) = self.surface {
            // 转场底下的桌面是静止的：每次转场只渲染一次。
            if self.home_snap.is_none() {
                self.render_home_snapshot(font);
            }
            if let Some(hs) = self.home_dim_snap.as_ref().or(self.home_snap.as_ref()) {
                c.blit(hs, W as usize);
            }
            self.draw_surface(c, font, s);
        } else {
            // 播放器抽屉底下画它被拉起时的那一页；抽屉全开时底下不用画。
            if self.modal_p < 1024 {
                let under = if self.route == Route::NowPlaying {
                    self.modal_from
                } else {
                    self.route
                };
                self.draw_app(under, c, font, now);
            }
            if self.modal_p > 0 {
                self.draw_modal(c, font, now);
            }
        }
        if self.sheet_p > 0 && self.lock == 0 {
            self.draw_sheet_overlay(c, font);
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
            let dy = -((1024 - self.lock.clamp(0, 1024)) * H) / 1024;
            self.draw_lock(c, font, dy);
        } else {
            self.draw_status_bar(c, font);
        }
        // 手边常备一帧桌面，启动/收起转场才能立刻开始。
        if self.lock == 0
            && self.route == Route::Home
            && self.surface.is_none()
            && self.modal_p == 0
            && self.sheet_p == 0
            && self.home_snap.is_none()
        {
            self.render_home_snapshot(font);
        }
        // home indicator
        let a = if self.route == Route::Home && self.sheet_p == 0 {
            70
        } else {
            110
        };
        let text = self.th.text;
        c.rrect(
            W / 2 - PILL_W / 2,
            HOME_PILL_Y,
            PILL_W,
            PILL_H,
            PILL_H / 2,
            shade(text, a),
        );
        // 关机页盖在所有东西之上。
        if let Some(pos) = self.power {
            self.draw_power(c, font, pos);
        }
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
        let kx = tx + 4 + pos.clamp(0, 1024) * travel / 1024;
        c.rrect(kx, POW_Y + 4, POW_KNOB, POW_KNOB, POW_KNOB / 2, th.text);
    }

    /// 切换深色/浅色配色。
    pub fn set_dark(&mut self, dark: bool) {
        self.th = if dark { Theme::dark() } else { Theme::light() };
        self.home_snap = None;
        self.home_dim_snap = None;
        self.snap = None;
        self.snap_route = None;
        self.snap_cache.clear();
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
