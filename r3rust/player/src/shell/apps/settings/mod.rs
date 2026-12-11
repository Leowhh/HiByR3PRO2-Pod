//! 设置：iOS 式分组列表 + 二级页面。
//!
//! 根页面按「网络 / 显示与声音 / 通用 / 外观」分组，点一行从右侧滑入二级页；
//! 返回键、左边缘右滑逐级退回，退到根页面才由宿主回桌面。Wi-Fi 与蓝牙二级页
//! 负责扫描、连接、配对，Wi-Fi 密码用系统的输入浮层（`Shell::request_input`）
//! 输入。滚动与转场状态都由本 App 自持，设备和开关动作通过宿主的 `Action` 发出。

mod lists;
mod pages;

use crate::canvas::Canvas;
use crate::eq;
use crate::font::Text;
use crate::motion::{ease_in_out, ScrollState, Tween};
use crate::shell::app::App;
use crate::shell::input::InputRequest;
use crate::shell::{slider_inner, Action, Rect, Route, Shell, H, W};
use crate::theme::{Icon, CONTENT_W, MARGIN};

use lists::RowKind;

const TOP: i32 = 144;
const ROW_H: i32 = 104;
/// 二级页列表从这一行开始（开关卡片下方）。
const LIST_TOP: i32 = 312;

// ---- 声音页布局（内容坐标，绘制时统一减 scroll） ------------------------
const EQ_LABEL_Y: i32 = 376;
const EQ_CARD_Y: i32 = 390;
const EQ_CARD_H: i32 = 448;
/// 开关行高度，点整行都能切换。
const EQ_SW_H: i32 = 76;
/// 预放大行（点一下循环切换档位）。
const EQ_PRE_H: i32 = 56;
const EQ_VAL_Y: i32 = 546;
const EQ_TRACK_Y: i32 = 558;
const EQ_TRACK_H: i32 = 118;
const EQ_TRACK_W: i32 = 10;
const EQ_FREQ_Y: i32 = 708;
const EQ_COL_W: i32 = 68;
/// 第一段滑块的中心 x。
const EQ_COL_X0: i32 = 104;
const EQ_PRESET_Y: i32 = 720;
const EQ_PRESET_H: i32 = 44;
const EQ_PRESET_W: i32 = 121;
const EQ_PRESET_X0: i32 = 48;
const EQ_PRESET_GAP: i32 = 10;
const EQ_PRESET_ROW_GAP: i32 = 8;
/// 声音页内容总高度（从页头下沿量起，含底部留白），用于算滚动上限。
const SOUND_CONTENT_H: i32 = EQ_CARD_Y + EQ_CARD_H + 24 - TOP;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Root,
    Wifi,
    Bt,
    Display,
    Sound,
    Battery,
    Storage,
    About,
}

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Wifi,
    Bt,
    Display,
    Sound,
    Battery,
    Storage,
    About,
    Theme,
}

struct RootRow {
    ic: Icon,
    title: &'static str,
    target: Target,
}

struct RootSection {
    label: &'static str,
    rows: &'static [RootRow],
}

const NET_ROWS: &[RootRow] = &[
    RootRow {
        ic: Icon::Wifi,
        title: "Wi-Fi",
        target: Target::Wifi,
    },
    RootRow {
        ic: Icon::Bluetooth,
        title: "蓝牙",
        target: Target::Bt,
    },
];

const LOOK_ROWS: &[RootRow] = &[
    RootRow {
        ic: Icon::Sun,
        title: "显示与亮度",
        target: Target::Display,
    },
    RootRow {
        ic: Icon::Speaker,
        title: "声音",
        target: Target::Sound,
    },
];

const GENERAL_ROWS: &[RootRow] = &[
    RootRow {
        ic: Icon::Battery,
        title: "电池",
        target: Target::Battery,
    },
    RootRow {
        ic: Icon::Storage,
        title: "存储",
        target: Target::Storage,
    },
    RootRow {
        ic: Icon::Info,
        title: "关于本机",
        target: Target::About,
    },
];

const THEME_ROWS: &[RootRow] = &[RootRow {
    ic: Icon::Moon,
    title: "深色模式",
    target: Target::Theme,
}];

const ROOT: &[RootSection] = &[
    RootSection {
        label: "网络",
        rows: NET_ROWS,
    },
    RootSection {
        label: "显示与声音",
        rows: LOOK_ROWS,
    },
    RootSection {
        label: "通用",
        rows: GENERAL_ROWS,
    },
    RootSection {
        label: "外观",
        rows: THEME_ROWS,
    },
];

#[derive(Clone, Copy)]
struct Slide {
    from: Page,
    to: Page,
    /// +1 进入下一级，-1 返回上一级。
    dir: i32,
}

#[derive(Clone, Copy)]
enum DragMode {
    None,
    Scroll,
    /// 正在拖第 `band` 段 EQ 滑块。
    EqBand(usize),
    Slide {
        bright: bool,
        rect: Rect,
    },
}

pub struct SettingsApp {
    stack: Vec<Page>,
    page: Page,
    slide: Option<Slide>,
    slide_p: i32,
    tween: Option<Tween>,
    /// 正在离开的那一页的快照（转场时贴图）。
    snap: Option<Vec<u16>>,
    /// 进入页的离屏画布，避免每帧重画两页时反复分配。
    scratch: Option<Vec<u16>>,
    scroll: i32,
    /// 滚动列表的手势与惯性（统一动效模块，见 `motion::ScrollState`）。
    scroll_gesture: ScrollState,
    drag: DragMode,
    /// 左边缘返回手势
    back_drag: bool,
    back_x0: i32,
    /// 正在等密码的那个热点（输入浮层确认后用它发起连接）。
    pending_ssid: Option<String>,
    /// 关于页的实时数据：CPU 占用、内存占用（KB）。
    cpu_pct: u32,
    mem_used: u64,
    mem_total: u64,
    /// 上次 /proc/stat 的 (total, idle)，用于算两次采样的差值。
    cpu_prev: (u64, u64),
    /// 下一次采样的时刻。
    sys_next: u64,
}

impl SettingsApp {
    pub fn new() -> SettingsApp {
        SettingsApp {
            stack: vec![Page::Root],
            page: Page::Root,
            slide: None,
            slide_p: 0,
            tween: None,
            snap: None,
            scratch: None,
            scroll: 0,
            scroll_gesture: ScrollState::new(),
            drag: DragMode::None,
            back_drag: false,
            back_x0: 0,
            pending_ssid: None,
            cpu_pct: 0,
            mem_used: 0,
            mem_total: 0,
            cpu_prev: (0, 0),
            sys_next: 0,
        }
    }

    // ---- 导航 ------------------------------------------------------------

    fn open(&mut self, host: &mut Shell, to: Page, now: u64) {
        if self.slide.is_some() {
            return;
        }
        let from = self.page;
        self.stack.push(to);
        self.page = to;
        self.scroll = 0;
        self.scroll_gesture.cancel();
        self.slide = Some(Slide { from, to, dir: 1 });
        self.slide_p = 0;
        self.tween = Some(Tween {
            from: 0,
            to: 1024,
            t0: now,
            dur: 260,
            curve: ease_in_out,
        });
        match to {
            Page::Wifi if host.device.wifi_up => host.push_action(Action::WifiScan),
            Page::Bt if host.device.bt_up => host.push_action(Action::BtScan),
            _ => {}
        }
    }

    fn pop(&mut self, host: &mut Shell, now: u64) {
        if self.slide.is_some() || self.stack.len() < 2 {
            return;
        }
        let from = self.page;
        self.stack.pop();
        let to = *self.stack.last().unwrap_or(&Page::Root);
        self.page = to;
        self.scroll = 0;
        self.scroll_gesture.cancel();
        self.slide = Some(Slide { from, to, dir: -1 });
        self.slide_p = 0;
        self.tween = Some(Tween {
            from: 0,
            to: 1024,
            t0: now,
            dur: 240,
            curve: ease_in_out,
        });
    }

    fn finish_slide(&mut self) {
        self.slide = None;
        self.slide_p = 0;
        self.tween = None;
        self.snap = None;
    }

    // ---- 点击动作 --------------------------------------------------------

    fn tap(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        match self.page {
            Page::Root => {
                if let Some((target, _)) = self.root_hit(x, y) {
                    match target {
                        Target::Theme => host.push_action(Action::Theme(!host.th.dark)),
                        Target::Wifi => self.open(host, Page::Wifi, now),
                        Target::Bt => self.open(host, Page::Bt, now),
                        Target::Display => self.open(host, Page::Display, now),
                        Target::Sound => self.open(host, Page::Sound, now),
                        Target::Battery => self.open(host, Page::Battery, now),
                        Target::Storage => self.open(host, Page::Storage, now),
                        Target::About => self.open(host, Page::About, now),
                    }
                }
            }
            Page::Wifi => {
                if toggle_rect().contains(x, y) {
                    host.push_action(Action::Wifi(!host.device.wifi_up));
                    return;
                }
                match self.list_hit(host, x, y) {
                    Some(RowKind::Ap(i)) => {
                        let (ssid, saved, saved_id, secure) = match host.device.wifi_aps.get(i) {
                            Some(ap) => (ap.ssid.clone(), ap.saved, ap.saved_id.clone(), ap.secure),
                            None => return,
                        };
                        if saved && !saved_id.is_empty() {
                            host.push_action(Action::WifiSelect { id: saved_id });
                        } else if !secure {
                            host.push_action(Action::WifiConnect {
                                ssid,
                                psk: String::new(),
                                open: true,
                            });
                        } else {
                            self.pending_ssid = Some(ssid.clone());
                            host.request_input(
                                InputRequest::new(
                                    format!("连接「{}」", ssid),
                                    "请输入 Wi-Fi 密码",
                                )
                                .mask(true)
                                .max_len(63)
                                .accept("连接"),
                            );
                        }
                    }
                    Some(RowKind::Act(_)) => host.push_action(Action::WifiScan),
                    _ => {}
                }
            }
            Page::Bt => {
                if toggle_rect().contains(x, y) {
                    host.push_action(Action::Bt(!host.device.bt_up));
                    return;
                }
                match self.list_hit(host, x, y) {
                    Some(RowKind::Dev(i)) => {
                        let (mac, paired, connected) = match host.device.bt_devices.get(i) {
                            Some(d) => (d.mac.clone(), d.paired, d.connected),
                            None => return,
                        };
                        if connected {
                            host.push_action(Action::BtLink {
                                mac,
                                connect: false,
                            });
                        } else if paired {
                            host.push_action(Action::BtLink {
                                mac,
                                connect: true,
                            });
                        } else {
                            host.push_action(Action::BtPair { mac });
                        }
                    }
                    Some(RowKind::Act(_)) => host.push_action(Action::BtScan),
                    _ => {}
                }
            }
            Page::Sound => {
                let cy = y + self.scroll;
                if eq_switch_row().contains(x, cy) {
                    host.eq_on = !host.eq_on;
                    let (on, gains, pre) = (host.eq_on, host.eq_gains, host.eq_preamp);
                    host.set_eq(on, gains, pre);
                    return;
                }
                if eq_preamp_row().contains(x, cy) {
                    // 自动 → 关 → -3 → -6 → -9 → -12 → 自动
                    host.eq_preamp = (host.eq_preamp + 1) % eq::PREAMP_MODES.len();
                    let (on, gains, pre) = (host.eq_on, host.eq_gains, host.eq_preamp);
                    host.set_eq(on, gains, pre);
                    return;
                }
                for (i, p) in eq::PRESETS.iter().enumerate() {
                    if eq_preset_rect(i).contains(x, cy) {
                        // 选预设即视为要听这个效果，顺手把开关打开。
                        host.eq_gains = p.gains;
                        host.eq_on = true;
                        let (on, gains, pre) = (host.eq_on, host.eq_gains, host.eq_preamp);
                        host.set_eq(on, gains, pre);
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    fn slider_at(&self, x: i32, y: i32) -> Option<(bool, Rect)> {
        match self.page {
            Page::Display => {
                let r = slider_inner(slider_rect());
                r.contains(x, y).then(|| (true, r))
            }
            Page::Sound => {
                // 声音页整页可滚动，滑条要按滚动后的位置命中。
                let r = slider_inner(slider_rect());
                let r = Rect {
                    y: r.y - self.scroll,
                    ..r
                };
                r.contains(x, y).then(|| (false, r))
            }
            _ => None,
        }
    }

    /// 命中的 EQ 分段（0..BANDS）。
    fn eq_band_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.page != Page::Sound {
            return None;
        }
        let cy = y + self.scroll;
        (0..eq::BANDS).find(|&i| eq_band_col(i).contains(x, cy))
    }
}

impl App for SettingsApp {
    fn id(&self) -> Route {
        Route::Settings
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        match self.slide {
            None => {
                let h: &Shell = host;
                self.draw_page(self.page, h, c, font);
            }
            Some(s) => {
                if self.snap.is_none() {
                    let mut buf = vec![0u16; (W * H) as usize];
                    {
                        let mut cv = Canvas::new(&mut buf, W as usize, W, H);
                        let h: &Shell = host;
                        self.draw_page(s.from, h, &mut cv, font);
                    }
                    self.snap = Some(buf);
                }
                let p = self.slide_p.clamp(0, 1024);
                let (dx_from, dx_to) = if s.dir > 0 {
                    (-W * p / 1024, W - W * p / 1024)
                } else {
                    (W * p / 1024, -W + W * p / 1024)
                };
                c.fill(host.th.bg);
                if let Some(snap) = &self.snap {
                    c.blit_at(snap, W as usize, dx_from, 0, W, H, 255);
                }
                let mut buf = self
                    .scratch
                    .take()
                    .unwrap_or_else(|| vec![0u16; (W * H) as usize]);
                {
                    let mut cv = Canvas::new(&mut buf, W as usize, W, H);
                    let h: &Shell = host;
                    self.draw_page(s.to, h, &mut cv, font);
                }
                self.scratch = Some(buf);
                if let Some(scr) = &self.scratch {
                    c.blit_at(scr, W as usize, dx_to, 0, W, H, 255);
                }
            }
        }
    }

    fn touch_down(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        let _ = now;
        if self.slide.is_some() {
            return true;
        }
        self.scroll_gesture.start(self.scroll, y);
        self.drag = DragMode::Scroll;
        if let Some((bright, rect)) = self.slider_at(x, y) {
            self.drag = DragMode::Slide { bright, rect };
            return true;
        }
        if let Some(i) = self.eq_band_at(x, y) {
            self.scroll_gesture.cancel();
            self.drag = DragMode::EqBand(i);
            host.eq_gains[i] = eq_gain_from_y(y + self.scroll);
        }
        true
    }

    fn touch_move(&mut self, host: &mut Shell, x: i32, y: i32, _now: u64) {
        if self.back_drag {
            let p = ((x - self.back_x0) * 1024 / W).clamp(0, 1024);
            self.slide_p = p;
            return;
        }
        match self.drag {
            DragMode::Slide { bright, rect } => {
                let v = ((x - rect.x) * 100 / rect.w).clamp(0, 100);
                if bright {
                    host.set_bright(v);
                } else {
                    host.set_vol(v);
                }
            }
            DragMode::EqBand(i) => {
                host.eq_gains[i] = eq_gain_from_y(y + self.scroll);
            }
            DragMode::Scroll => {
                let max = self.max_scroll(host);
                self.scroll_gesture.mv(&mut self.scroll, y, max);
            }
            DragMode::None => {}
        }
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        if self.back_drag {
            self.back_drag = false;
            let p = self.slide_p;
            let commit = p > 400 || host.gvx > 6;
            if commit {
                if let Some(s) = self.slide {
                    self.stack.pop();
                    self.page = s.to;
                }
                self.tween = Some(Tween {
                    from: p,
                    to: 1024,
                    t0: now,
                    dur: 240,
                    curve: ease_in_out,
                });
            } else {
                self.slide = None;
                self.snap = None;
                self.slide_p = 0;
                self.tween = None;
            }
            self.drag = DragMode::None;
            return;
        }
        match self.drag {
            DragMode::Scroll => {
                let max = self.max_scroll(host);
                let moved = self.scroll_gesture.up(&mut self.scroll, host.gvy, max, now);
                if !moved {
                    self.tap(host, x, y, now);
                }
            }
            DragMode::EqBand(_) => {
                // 拖动过程中只改宿主的字段（即时听到效果），抬手才落盘。
                let (on, gains, pre) = (host.eq_on, host.eq_gains, host.eq_preamp);
                host.set_eq(on, gains, pre);
            }
            DragMode::Slide { .. } => {}
            DragMode::None => {}
        }
        self.drag = DragMode::None;
    }

    fn touch_cancel(&mut self) {
        self.drag = DragMode::None;
        self.back_drag = false;
        self.scroll_gesture.cancel();
        if self.slide.is_some() && self.tween.is_none() {
            self.slide = None;
            self.snap = None;
            self.slide_p = 0;
        }
    }

    fn tick(&mut self, _host: &mut Shell, now: u64) {
        // 关于页的系统数据每秒采样一次，读 /proc 两次求差值。
        if now >= self.sys_next {
            let (cpu, prev) = read_cpu(self.cpu_prev);
            self.cpu_prev = prev;
            self.cpu_pct = cpu;
            let (used, total) = read_mem();
            self.mem_used = used;
            self.mem_total = total;
            self.sys_next = now + 1000;
        }
        if let Some(a) = self.tween {
            if a.done(now) {
                self.slide_p = a.to;
                self.tween = None;
                if a.to >= 1024 {
                    self.finish_slide();
                }
            } else {
                self.slide_p = a.value(now);
            }
        }
        self.scroll_gesture.tick(&mut self.scroll, now);
    }

    fn animating(&self, _now: u64) -> bool {
        // 关于页要实时显示 CPU 与内存，停留时保持重绘。
        self.slide.is_some()
            || self.tween.is_some()
            || self.scroll_gesture.animating()
            || self.page == Page::About
    }

    fn back(&mut self, host: &mut Shell) -> bool {
        if self.slide.is_some() {
            return true;
        }
        if self.stack.len() > 1 {
            let now = host.frame_now();
            self.pop(host, now);
            return true;
        }
        false
    }

    fn back_begin(&mut self, _host: &mut Shell, x0: i32) -> bool {
        if self.slide.is_some() || self.stack.len() < 2 {
            return false;
        }
        let from = self.page;
        let to = self.stack[self.stack.len() - 2];
        self.scroll_gesture.cancel();
        self.drag = DragMode::None;
        self.slide = Some(Slide { from, to, dir: -1 });
        self.slide_p = 0;
        self.tween = None;
        self.back_drag = true;
        self.back_x0 = x0;
        true
    }

    fn status_tap(&mut self, _host: &mut Shell, _now: u64) -> bool {
        self.stack.len() > 1 || self.slide.is_some()
    }

    fn on_input(&mut self, host: &mut Shell, text: Option<String>) {
        let Some(ssid) = self.pending_ssid.take() else {
            return;
        };
        if let Some(psk) = text {
            if !psk.is_empty() {
                host.push_action(Action::WifiConnect {
                    ssid,
                    psk,
                    open: false,
                });
            }
        }
    }

    fn debug_scroll(&mut self, v: i32) {
        self.scroll = v;
    }

    fn debug_page(&mut self, v: i32) {
        self.page = match v {
            1 => Page::Wifi,
            2 => Page::Bt,
            3 => Page::Display,
            4 => Page::Sound,
            5 => Page::Battery,
            6 => Page::Storage,
            7 => Page::About,
            _ => Page::Root,
        };
        self.stack.clear();
        self.stack.push(self.page);
        self.slide = None;
        self.scroll = 0;
    }
}

fn root_switch_rect(r: Rect) -> Rect {
    Rect {
        x: r.x + r.w - 104,
        y: r.y + (r.h - 48) / 2,
        w: 80,
        h: 48,
    }
}

fn toggle_rect() -> Rect {
    Rect {
        x: MARGIN,
        y: 164,
        w: CONTENT_W,
        h: 104,
    }
}

fn toggle_switch_rect() -> Rect {
    Rect {
        x: MARGIN + CONTENT_W - 104,
        y: 164 + 28,
        w: 80,
        h: 48,
    }
}

fn slider_rect() -> Rect {
    Rect {
        x: MARGIN,
        y: 188,
        w: CONTENT_W,
        h: 128,
    }
}

/// 均衡器开关行：整行可点。
fn eq_switch_row() -> Rect {
    Rect {
        x: MARGIN,
        y: EQ_CARD_Y,
        w: CONTENT_W,
        h: EQ_SW_H,
    }
}

/// 预放大行：整行可点，点一下循环切换档位。
fn eq_preamp_row() -> Rect {
    Rect {
        x: MARGIN,
        y: EQ_CARD_Y + EQ_SW_H,
        w: CONTENT_W,
        h: EQ_PRE_H,
    }
}

/// 第 i 个预设在声音页上的矩形（内容坐标）。
fn eq_preset_rect(i: usize) -> Rect {
    let row = (i / 3) as i32;
    let col = (i % 3) as i32;
    Rect {
        x: EQ_PRESET_X0 + col * (EQ_PRESET_W + EQ_PRESET_GAP),
        y: EQ_PRESET_Y + row * (EQ_PRESET_H + EQ_PRESET_ROW_GAP),
        w: EQ_PRESET_W,
        h: EQ_PRESET_H,
    }
}

/// 第 i 段滑块的触摸热区：整列都算，手指不用精准压在细轨道上。
fn eq_band_col(i: usize) -> Rect {
    Rect {
        x: EQ_COL_X0 + i as i32 * EQ_COL_W - EQ_COL_W / 2,
        y: EQ_TRACK_Y - 26,
        w: EQ_COL_W,
        h: EQ_TRACK_H + 26 + 22,
    }
}

/// 增益 → 旋钮中心 y（内容坐标）。
fn eq_knob_y(g: i8) -> i32 {
    let span = (eq::MAX_DB - eq::MIN_DB) as i32;
    EQ_TRACK_Y + (eq::MAX_DB as i32 - g as i32) * EQ_TRACK_H / span
}

/// 触摸 y → 增益，1 dB 一档。
fn eq_gain_from_y(y: i32) -> i8 {
    let span = (eq::MAX_DB - eq::MIN_DB) as i32;
    let d = (y - EQ_TRACK_Y).clamp(0, EQ_TRACK_H);
    eq::clamp_db(eq::MAX_DB as i32 - d * span / EQ_TRACK_H)
}

/// 读 /proc/stat 首行，与上次的 (total, idle) 求差值得到 CPU 占用。
/// 首次调用没有基准，返回 0 并把基准带出去。
fn read_cpu(prev: (u64, u64)) -> (u32, (u64, u64)) {
    let Ok(s) = std::fs::read_to_string("/proc/stat") else {
        return (0, prev);
    };
    let Some(line) = s.lines().next() else {
        return (0, prev);
    };
    let mut nums = line.split_whitespace().skip(1).filter_map(|x| x.parse::<u64>().ok());
    let mut total = 0u64;
    let mut idle = 0u64;
    for (i, v) in nums.by_ref().enumerate() {
        total += v;
        if i == 3 || i == 4 {
            idle += v;
        }
    }
    if total == 0 {
        return (0, prev);
    }
    if prev.0 == 0 {
        return (0, (total, idle));
    }
    let dt = total.saturating_sub(prev.0);
    if dt == 0 {
        return (0, (total, idle));
    }
    let di = idle.saturating_sub(prev.1).min(dt);
    (((dt - di) * 100 / dt) as u32, (total, idle))
}

/// 读 /proc/meminfo，返回 (已用, 总量)，单位 KB。
fn read_mem() -> (u64, u64) {
    let Ok(s) = std::fs::read_to_string("/proc/meminfo") else {
        return (0, 0);
    };
    let mut total = 0u64;
    let mut avail = 0u64;
    for l in s.lines() {
        if let Some(v) = l.strip_prefix("MemTotal:") {
            total = v.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0);
        } else if let Some(v) = l.strip_prefix("MemAvailable:") {
            avail = v.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0);
        }
    }
    (total.saturating_sub(avail), total)
}
