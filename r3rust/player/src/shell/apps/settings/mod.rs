//! 设置：iOS 式分组列表 + 二级页面。
//!
//! 根页面按「网络 / 显示与声音 / 通用 / 外观」分组，点一行从右侧滑入二级页；
//! 返回键、左边缘右滑逐级退回，根页面不再返回桌面。Wi-Fi 与蓝牙二级页
//! 负责扫描、连接、配对，Wi-Fi 密码用系统的输入浮层（`Shell::request_input`）
//! 输入。滚动与转场状态都由本 App 自持，设备和开关动作通过宿主的 `Action` 发出。

use crate::canvas::Pixel;
mod catalog;
mod menu;
mod usage;
mod lab;
mod picker;
mod switches;
mod tray;
use catalog::S;
mod lists;
mod pages;

use crate::canvas::Canvas;
use crate::eq;
use crate::font::Text;
use crate::motion::{follow, Release, ScrollState, Tween};
use crate::shell::app::App;
use crate::shell::input::InputRequest;
use crate::shell::{slider_inner, Action, Rect, Route, Shell, H, W};
use crate::theme::{CONTENT_W, MARGIN};

use lists::RowKind;

const TOP: i32 = 144;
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
    Menu(S),
    Wifi,
    Bt,
    Display,
    Sound,
    Battery,
    Storage,
    About,
}

#[derive(Clone, Copy)]
struct Slide {
    from: Page,
    to: Page,
    /// +1 进入下一级，-1 返回上一级。
    dir: i32,
}

/// Only the local DAC publishes a result bound to the current filter request.
/// Keep the last verified preference until that request succeeds or fails.
struct NosChange {
    previous: i32,
    filter: i32,
    plug_epoch: u32,
}

#[derive(Clone, Copy)]
enum DragMode {
    None,
    Scroll { interrupted: bool },
    /// 正在拖第 `band` 段 EQ 滑块。
    EqBand(usize),
    Slide {
        bright: bool,
        rect: Rect,
    },
}

pub struct SettingsApp {
    picker:picker::Picker,
    scan_due:Option<u64>,
    lab:lab::Lab,
    tray: tray::Tray,
    choice: (S, &'static [S], S),
    confirm: (S, S, S, i32),
    slot: usize,
    query: String,
    searching: bool,
    reorder: Option<(usize, i32, i32, i32)>,
    slider: Option<(S, i32, i32)>,
    adjusting:bool,

    offsets: Vec<i32>,
    stack: Vec<Page>,
    page: Page,
    slide: Option<Slide>,
    slide_p: i32,
    tween: Option<Release>,
    switches: switches::Switches,
    nos_change: Option<NosChange>,
    confirmed_led: Option<bool>,
    /// 正在离开的那一页的快照（转场时贴图）。
    snap: Option<Vec<Pixel>>,
    /// 进入页的离屏画布，避免每帧重画两页时反复分配。
    scratch: Option<Vec<Pixel>>,
    refresh_live: bool,
    scroll: i32,
    /// 滚动列表的手势与惯性（统一动效模块，见 `motion::ScrollState`）。
    scroll_gesture: ScrollState,
    drag: DragMode,
    /// 左边缘返回手势
    back_drag: bool,
    back_x0: i32,
    /// 正在等密码的那个热点（输入浮层确认后用它发起连接）。
    pending_ssid: Option<String>,
    bt_press: Option<(String,u64)>,
    level_press: Option<(String,bool)>,
    chart_press: Option<bool>,
    forget:Option<(String,String)>,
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
            picker:picker::Picker::default(),scan_due:None,
            lab:lab::Lab::default(),
            tray: tray::Tray::default(),
            choice: ("", &[], ""),
            confirm: ("", "", "", 0),
            slot: 0,
            query: String::new(),
            searching: false,
            reorder: None,
            slider: None,
            adjusting:false,

            offsets: vec![],
            page: Page::Root,
            slide: None,
            slide_p: 0,
            tween: None,
            switches: switches::Switches::default(),
            nos_change: None,
            confirmed_led: None,
            snap: None,
            scratch: None,
            refresh_live: false,
            scroll: 0,
            scroll_gesture: ScrollState::new(),
            drag: DragMode::None,
            back_drag: false,
            back_x0: 0,
            pending_ssid: None,
            bt_press:None,level_press:None,chart_press:None,forget:None,
            cpu_pct: 0,
            mem_used: 0,
            mem_total: 0,
            cpu_prev: (0, 0),
            sys_next: 0,
        }
    }

    fn observe_switches(&mut self, host: &mut Shell) {
        use crate::shell::{board, DacState};
        // The lamp worker also reports autonomous pattern changes. Without a
        // request identity, a fault cannot justify overwriting the preference.
        let lamp = host.device.lamp_read;
        if lamp == board::OFF || board::PATTERNS.contains(&lamp) {
            self.confirmed_led = Some(lamp != board::OFF);
        }
        let Some(change) = self.nos_change.take() else { return };
        if host.device.plug_epoch != change.plug_epoch || host.device.wireless.is_some()
            || host.prefs.get("filter") != change.filter || host.prefs.get("nos") != 1 - change.previous
        {
            return;
        }
        match host.device.dac {
            DacState::Waiting => self.nos_change = Some(change),
            DacState::Failed | DacState::Sent => {
                host.prefs.set("nos", change.previous);
                host.save_prefs();
                host.show_toast("NOS 未生效，已恢复原设置".into());
            }
            _ => {}
        }
    }

    // ---- 导航 ------------------------------------------------------------

    fn open(&mut self, host: &mut Shell, to: Page, now: u64) {
        if self.slide.is_some() {
            return;
        }
        host.lamp_clear();
        if self.page==tray::PAGE && to==Page::Menu("确认"){self.drop_option()}
        let from = self.page;
        if lab::handles(to){ self.lab.begin(to,host) }
        self.offsets.push(self.scroll);
        self.stack.push(to);
        self.page = to;
        self.scroll = 0;
        if to==tray::PAGE{self.option_init(host)}
        self.scroll_gesture.cancel();
        self.scratch = None;
        self.slide = Some(Slide { from, to, dir: 1 });
        self.slide_p = 0;
        self.tween = Some(Release::timed(0, W, 0, now, 260));
        match to {
            Page::Wifi if host.device.wifi_up => host.push_action(Action::WifiScan),
            Page::Bt if host.device.bt_up => host.push_action(Action::BtScan),
            _ => {}
        }
    }

    fn pop(&mut self, _host: &mut Shell, now: u64) {
        _host.lamp_clear();
        if self.slide.is_some() || self.stack.len() < 2 {
            return;
        }
        let from = self.page;
        if from==tray::PAGE{self.tray.offset=self.scroll}
        if lab::handles(from){self.lab.exit(_host)}
        if picker::handles(from){self.picker.pop()}
        self.stack.pop();
        let to = *self.stack.last().unwrap_or(&Page::Root);
        self.page = to;
        self.scroll = self.offsets.pop().unwrap_or(0);
        self.scroll_gesture.cancel();
        self.scratch = None;
        self.slide = Some(Slide { from, to, dir: -1 });
        self.slide_p = 0;
        self.tween = Some(Release::timed(0, W, 0, now, 240));
    }

    fn finish_slide(&mut self) {
        // A cancelled edge swipe keeps its original frame. A committed push or
        // pop can reuse the destination only if it has actually been painted.
        if self.tween.is_some_and(|a| a.to == W) {
            self.snap = self.scratch.take();
        }
        if self.page!=tray::PAGE{self.tray=tray::Tray::default()}
        self.slide = None;
        self.slide_p = 0;
        self.tween = None;
        self.refresh_live = true;
        self.scratch = None;
    }

    fn settle_released_slide(&mut self) {
        // The stack was updated at navigation or release time. Never pop it
        // again here, and never decide an edge swipe while it is still held.
        if let (Some(s), Some(a)) = (self.slide, self.tween) {
            if !self.back_drag && ((a.to == W && self.page == s.to)
                || (a.to == 0 && self.page == s.from)) {
                self.finish_slide();
            }
        }
    }

    // ---- 点击动作 --------------------------------------------------------

    fn tap(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        match self.page {
            Page::Root | Page::Menu(_) => self.menu_tap(host, x, y, now),
            Page::About if pages::version_hit(x, y) => {
                self.open(host, Page::Menu(catalog::RELEASE), now);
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
                                InputRequest::new(format!("连接「{}」", ssid), "请输入 Wi-Fi 密码")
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
                if y<107{return;}
                if host.device.bt_busy {host.show_toast("正在处理蓝牙连接".into());return;}
                match self.list_hit(host,x,y){
                    Some(RowKind::Act("蓝牙"))=>host.push_action(Action::Bt(!host.device.bt_up)),
                    Some(RowKind::Act("耳机音量"))=>{
                        let Some((mac,plus))=self.level_press.take() else{return};
                        if x>=302 && (x>=373)==plus && host.device.wireless.as_ref().is_some_and(|e|e.mac==mac){
                            host.push_action(Action::BtLevel(mac,if plus{4}else{-4}));
                        }
                    }
                    Some(RowKind::Act("自动重连"))=>{
                        let on=host.prefs.get("autoBT")!=1;
                        host.prefs.set("autoBT",on as i32);host.save_prefs();
                        host.push_action(Action::BtAuto(on));
                    }
                    Some(RowKind::Label("附近设备"))|Some(RowKind::Hint(_)) if host.device.bt_up=>{
                        if !host.device.bt_scanning{host.push_action(Action::BtScan);}
                    }
                    Some(RowKind::Dev(i))=>{
                        let Some(d)=host.device.bt_devices.get(i) else{return};
                        let Some((mac,down))=self.bt_press.take() else{return};
                        if mac!=d.mac{return;}
                        if d.paired && now.saturating_sub(down)>=520 {
                            self.forget=Some((mac,d.name.clone()));
                            self.confirm=("忘记这台设备","再次使用需要重新配对","forget",0);
                            self.open(host,Page::Menu("确认"),now);
                        }else if d.paired{
                            host.push_action(Action::BtLink{mac,connect:!d.connected});
                        }else{host.push_action(Action::BtPair{mac});}
                    }
                    _=>{}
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
    fn shortcut(&mut self, _host: &mut Shell, id: u8, _now: u64) {
        if lab::handles(self.page){self.lab.exit(_host)}
        *self = Self::new();
        _host.lamp_clear();
        let to = match id {
            7 => Page::Menu("均衡器"),
            20 => Page::Menu("控制中心"),
            21 => Page::Wifi,
            22 => Page::Bt,
            23 => Page::Menu("听感调校"),
            24 => Page::Menu("播放界面"),
            25 => Page::Menu("播放与衔接"),
            26 => Page::Menu("声场"),
            27 => Page::Menu("播放设置"),
            28 => Page::Menu("电池与关机"),
            29 => Page::Menu("LED 指示灯"),
            30 => Page::Menu("音量与增益"),
            31 => Page::Menu("输出与解码"),
            32 => Page::Menu("音效与声场"),
            33 => Page::Menu("听歌统计"),
            34 => {self.choice=("sleep",catalog::SLEEP,"睡眠定时");Page::Menu("选项")},
            _ => return,
        };
        self.stack.push(to);
        self.page = to;
        if to==tray::PAGE{self.option_init(_host)}
        if lab::handles(to){self.lab.begin(to,_host)}
        if to == Page::Wifi && _host.device.wifi_up {
            _host.push_action(Action::WifiScan)
        }
        if to == Page::Bt && _host.device.bt_up {
            _host.push_action(Action::BtScan)
        }
    }

    fn id(&self) -> Route {
        Route::Settings
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, now: u64) {
        self.scan_due=(self.page==Page::Menu("更新音乐库") && host.scanning && host.saver_since.is_none()).then_some(now+350);
        let live = self.slide.is_none() && !self.option_overlay() && !host.rendering_snapshot();
        self.switches.begin(live.then_some(now));
        self.lab.prepare(self.page,host);
        if self.option_overlay(){self.draw_option(host,c,font);return}
        match self.slide {
            None => {
                if self.refresh_live {
                    if let Some(snap) = &self.snap {
                        c.blit(snap, W as usize);
                        return;
                    }
                }
                // At icon landing the shell already owns a launch or settled
                // frame and captures the live one after drawing the chrome.
                // Paint current text, theme and connection state directly.
                // The private outgoing page is needed only for a local push.
                if live && self.page == Page::Root && self.snap.is_none()
                    && matches!(self.drag, DragMode::None)
                    && (host.snap_route == Some(Route::Settings) || host.has_frame(Route::Settings))
                {
                    self.draw_page(Page::Root, host, c, font);
                    return;
                }
                // The menu paints its entire background. Draw into the slide
                // source so text blends in RAM and needs no panel readback.
                if live && matches!(self.page, Page::Root | Page::Menu(_))
                    && !self.scroll_gesture.animating()
                    && matches!(self.drag, DragMode::None | DragMode::Scroll { .. })
                    && c.contiguous_full(W as usize, H as usize).is_some()
                {
                    let mut buf = self.snap.take().unwrap_or_else(|| vec![0; (W * H) as usize]);
                    let mut page = Canvas::new(&mut buf, W as usize, W, H);
                    self.draw_page(self.page, host, &mut page, font);
                    c.blit(&buf, W as usize);
                    self.snap = Some(buf);
                    return;
                }
                self.draw_page(self.page, host, c, font);
                // The shell already owns this off-screen launch/gesture frame.
                // Only a live draw may update the outgoing page for a local slide.
                if host.rendering_snapshot() {
                    return;
                }
                // Preserve the settled page before the shell adds its status bar.
                // Snapshot includes the actual scroll position of the outgoing page.
                if !self.scroll_gesture.animating()
                    && matches!(self.drag, DragMode::None | DragMode::Scroll { .. })
                {
                    let snap = self.snap.get_or_insert_with(|| vec![0; (W * H) as usize]);
                    for (dst, src) in snap
                        .chunks_exact_mut(W as usize)
                        .zip(c.buf.chunks_exact(c.stride))
                    {
                        dst.copy_from_slice(&src[..W as usize]);
                    }
                } else {
                    self.snap = None;
                }
            }
            Some(s) => {
                if self.snap.is_none() {
                    let mut buf = vec![Pixel::default(); (W * H) as usize];
                    {
                        let mut cv = Canvas::new(&mut buf, W as usize, W, H);
                        // A tap can push before the first idle pass. open()
                        // has already swapped scroll to the destination.
                        let scroll = self.scroll;
                        if s.dir > 0 && s.from == Page::Root {
                            self.scroll = self.offsets.last().copied().unwrap_or(0);
                        }
                        self.draw_page(s.from, host, &mut cv, font);
                        self.scroll = scroll;
                    }
                    self.snap = Some(buf);
                }
                let p = self.slide_p.clamp(0, 1024);
                let px = crate::motion::pixels(p,W);
                let (dx_from, dx_to) = if s.dir > 0 {
                    (-px, W-px)
                } else {
                    (px, -W+px)
                };
                if let Some(snap) = &self.snap {
                    c.blit_at(snap, W as usize, dx_from, 0, W, H, 255);
                }
                if self.scratch.is_none() {
                    let mut buf = vec![Pixel::default(); (W * H) as usize];
                    let mut cv = Canvas::new(&mut buf, W as usize, W, H);
                    let scroll = self.scroll;
                    self.scroll = if self.back_drag {
                        self.offsets.last().copied().unwrap_or(0)
                    } else {
                        scroll
                    };
                    self.draw_page(s.to, host, &mut cv, font);
                    // The next transition frames only blit this destination.
                    // Preserve its outstanding letters until the live redraw.
                    font.keep_snapshot_jobs();
                    self.scroll = scroll;
                    self.scratch = Some(buf);
                }
                if let Some(scr) = &self.scratch {
                    c.blit_at(scr, W as usize, dx_to, 0, W, H, 255);
                }
            }
        }
    }

    fn touch_down(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        let interrupted = self.slide.is_some();
        if let Some(slide) = self.slide {
            self.settle_released_slide();
            if self.slide.is_some() {
                return true;
            }
            // An in-flight sheet must never pass a tap to its parent. Destructive
            // confirmations likewise need a fresh contact on the settled page.
            if matches!(slide.from, tray::PAGE | Page::Menu("确认"))
                || matches!(self.page, tray::PAGE | Page::Menu("确认"))
            {
                self.touch_cancel();
                return false;
            }
        }
        // A touch that stops a fling cannot also operate a switch or slider.
        if self.scroll_gesture.animating() && self.page != tray::PAGE {
            self.scroll_gesture.start(self.scroll, y);
            self.drag = DragMode::Scroll { interrupted };
            return true;
        }
        self.switches.down(x, y);
        if lab::handles(self.page) {
            self.lab.prepare(self.page,host);
            self.lab.press(x,y,now,host);return true
        }
        self.bt_press=None;
        self.level_press=None;
        self.chart_press=None;
        if self.page==Page::Bt{
            if x>=302 && matches!(self.list_hit(host,x,y),Some(RowKind::Act("耳机音量"))){
                self.level_press=host.device.wireless.as_ref().map(|e|(e.mac.clone(),x>=373));
            }
            if let Some(RowKind::Dev(i))=self.list_hit(host,x,y){
                self.bt_press=host.device.bt_devices.get(i).map(|d|(d.mac.clone(),now));
            }
        }
        self.adjusting=false;
        self.scroll_gesture.start(self.scroll,y);
        if self.page==tray::PAGE {self.tray.press=Some((x,y,self.scroll));self.drag=DragMode::Scroll { interrupted };return true}
        if matches!(self.page, Page::Root | Page::Menu(_)) && self.special_down(host, x, y) {
            return true;
        }
        self.drag = DragMode::Scroll { interrupted };
        if let Some((bright, rect)) = self.slider_at(x, y).filter(|(bright,_)|*bright || !host.device.line) {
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
        self.switches.moved(x, y);
        if self.slide.is_some() && !self.back_drag{return}
        if self.page==tray::PAGE && !self.back_drag && self.option_motion(x,y){return}
        if lab::handles(self.page)&&!self.back_drag{
            if self.slide.is_none(){self.lab.motion(host,x,y)}
            return
        }
        if !self.adjusting && (self.slider.is_some() || self.chart_press.is_some() || matches!(self.drag,DragMode::Slide{..})) {
            let (dx,dy)=((x-host.tx0).abs(),(y-host.ty0).abs());
            if dy.max(dx)<=7 {return;}
            if dy>dx {
                self.slider=None;
                self.chart_press=None;
                self.drag=DragMode::Scroll { interrupted: false };
            } else { self.adjusting=true; }
        }
        if self.special_move(host, x, y) {
            return;
        }
        if self.back_drag {
            self.slide_p = follow(0, x - self.back_x0, W);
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
            DragMode::Scroll { .. } => {
                let max = self.max_scroll(host);
                self.scroll_gesture.mv(&mut self.scroll, y, max);
            }
            DragMode::None => {}
        }
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        self.switches.release();
        if self.slide.is_some() && !self.back_drag{return}
        if self.page==tray::PAGE && !self.back_drag && self.option_release(host,x,y,now){return}
        if lab::handles(self.page)&&!self.back_drag {
            if self.slide.is_some(){return}
            if self.lab.guard_edge{self.lab.guard_edge=false;self.lab.intercept_back(host);return}
            match self.lab.release(host,x,y,now){
                lab::Event::Stay=>{},
                lab::Event::Back=>{self.back(host);},
                lab::Event::Output=>self.open(host,Page::Menu("输出与解码"),now),
            }
            return
        }
        if self.slider.is_some() && !self.adjusting { self.special_move(host,x,y); }
        if self.special_up(host, x, y, now) {
            return;
        }
        if self.back_drag {
            self.back_drag = false;
            let dx = (x - self.back_x0).clamp(0, W);
            self.slide_p = follow(0, dx, W);
            let commit = crate::motion::finish(dx, host.gvx, W / 3);
            if commit {
                if let Some(s) = self.slide {
                    self.stack.pop();
                    if self.page==tray::PAGE{self.tray.offset=self.scroll}
                    if lab::handles(self.page){self.lab.exit(host)}
                    if picker::handles(self.page){self.picker.pop()}
                    host.lamp_clear();
                    self.page = s.to;
                    self.scroll = self.offsets.pop().unwrap_or(0);
                }
            }
            self.tween = Some(Release::glide(dx, if commit { W } else { 0 }, host.gvx, now));
            self.drag = DragMode::None;
            return;
        }
        match self.drag {
            DragMode::Scroll { interrupted } => {
                let max = self.max_scroll(host);
                // A coalesced UP can be the only event past the drag threshold.
                self.scroll_gesture.mv(&mut self.scroll, y, max);
                let moved = self.scroll_gesture.up(&mut self.scroll, host.gvy, max, now);
                // Hit-test at UP, since this is where the selected row is read.
                let power = interrupted && self.page == Page::Menu("电池与关机")
                    && self.hit(host, y).is_some_and(|(row, _)| matches!(row.kind, catalog::Kind::Command("power")));
                if !moved && !power {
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
        self.switches.release();
        self.tray.press=None;self.tray.dy=0;
        self.lab.cancel();
        self.bt_press=None;
        self.chart_press=None;
        self.reorder = None;
        self.slider = None;
        self.drag = DragMode::None;
        self.back_drag = false;
        self.scroll_gesture.cancel();
        if self.slide.is_some() && self.tween.is_none() {
            self.slide = None;
            self.snap = None;
            self.scratch = None;
            self.slide_p = 0;
        }
    }

    fn discard_transient(&mut self) {
        // An edge drag owns both pages even before its release tween exists.
        if self.slide.is_some() || self.tween.is_some() || self.back_drag {
            return;
        }
        self.snap = None;
        self.scratch = None;
    }

    fn debug_mem_bytes(&self) -> usize {
        // The choice sheet takes ownership of the outgoing page until closed.
        [&self.snap, &self.scratch, &self.tray.base].into_iter()
            .filter_map(Option::as_ref)
            .map(|p| p.capacity() * crate::canvas::PIXEL_BYTES)
            .sum()
    }

    fn prepare_idle(&mut self, host: &Shell, font: &mut Text) {
        if self.page != Page::Root || self.slide.is_some() || !font.can_prepare()
            || !host.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024)
        {
            return;
        }
        // Only a settled visible root may prime the local slide source.
        // Hidden launch preparation must not retain a second screen.
        if host.route == Route::Settings && host.has_frame(Route::Settings)
            && self.snap.is_none() && !self.scroll_gesture.animating()
            && matches!(self.drag, DragMode::None)
        {
            let mut buf = vec![0; (W * H) as usize];
            let hits = font.pending_hits();
            self.draw_page(Page::Root, host, &mut Canvas::new(&mut buf, W as usize, W, H), font);
            if hits == font.pending_hits() {
                self.snap = Some(buf);
            }
        }
        // Prime only glyphs for About, never a stale image or a /proc sample.
        // Text limits speculative work to four in-flight jobs.
        pages::prepare_about(host, font);
    }

    fn tick(&mut self, _host: &mut Shell, now: u64) {
        self.observe_switches(_host);
        self.switches.tick(now);
        if self.page==Page::Bt && self.slide.is_none() && matches!(self.drag,DragMode::None) && !self.scroll_gesture.animating(){
            self.scroll=self.scroll.clamp(0,self.max_scroll(_host));
        }
        // 关于页的系统数据每秒采样一次，读 /proc 两次求差值。
        // The slide uses a frozen image. Sample on the first live repaint.
        if self.page == Page::About && self.slide.is_none() && now >= self.sys_next {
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
                self.finish_slide();
            } else {
                self.slide_p = follow(0, a.value(now), W);
            }
        }
        self.scroll_gesture.tick(&mut self.scroll, now);
    }

    fn poll_assets(&mut self) -> bool {
        std::mem::take(&mut self.refresh_live) | self.picker.poll()
    }

    fn assets_pending(&self) -> bool {
        self.refresh_live || self.picker.waiting()
    }

    fn animating(&self, now: u64) -> bool {
        self.tween.is_some()
            || self.switches.animating()
            || self.scroll_gesture.animating()
            || self.wake_after_ms(now) == Some(0)
    }

    fn wake_after_ms(&self, now: u64) -> Option<u64> {
        if self.page==Page::Menu("更新音乐库"){return self.scan_due.map(|t|t.saturating_sub(now))}
        (self.page == Page::About && self.slide.is_none()).then(|| self.sys_next.saturating_sub(now))
    }

    fn host_back(&self)->bool{self.page!=tray::PAGE && !lab::handles(self.page)}
    fn depth(&self)->usize{self.stack.len().saturating_sub(1)+usize::from(lab::handles(self.page)&&self.lab.guarded())}
    fn back(&mut self, host: &mut Shell) -> bool {
        self.settle_released_slide();
        if self.slide.is_none() && lab::handles(self.page) && self.lab.intercept_back(host){return true}
        if self.stack.len()==2 && self.slide.is_none() && host.linked(crate::shell::Route::Settings){
            *self=Self::new();host.return_player();return true
        }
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
        self.settle_released_slide();
        if self.slide.is_none() && lab::handles(self.page) && self.lab.guarded() {
            self.touch_cancel();self.lab.guard_edge=true;return true
        }
        if self.stack.len()==2 && self.slide.is_none() && _host.linked(crate::shell::Route::Settings){return true}
        if self.slide.is_some() || self.stack.len() < 2 {
            return false;
        }
        self.touch_cancel();
        let from = self.page;
        let to = self.stack[self.stack.len() - 2];
        self.scroll_gesture.cancel();
        self.drag = DragMode::None;
        self.scratch = None;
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
        if self.lab.name_input(host,text.as_deref()){return}
        if self.searching {
            self.searching = false;
            if let Some(s) = text {
                self.query = s.trim().into();
                if self.page != Page::Menu("搜索设置") {
                    self.open(host, Page::Menu("搜索设置"), host.frame_now())
                } else {
                    self.scroll = 0
                }
            }
            return;
        }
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
        self.lab=lab::Lab::default();
        self.page = match v {
            40=>{self.picker.sample("选择目录");Page::Menu("选择目录")},
            41=>{self.picker.sample("选择照片");Page::Menu("选择照片")},
            42=>Page::Menu("曲库与备份"),
            32=>Page::Menu("均衡器"),33=>Page::Menu("参数均衡"),34=>Page::Menu("十段均衡"),
            35=>Page::Menu("声场"),36=>Page::Menu("声道平衡"),37=>Page::Menu("更新音乐库"),
            38=>Page::Menu("蓝牙与网络"),39=>Page::Menu("DSD 输出模式"),
            1 => Page::Wifi,
            2 => Page::Bt,
            3 => Page::Display,
            4 => Page::Sound,
            5 => Page::Battery,
            6 => Page::Storage,
            7 => Page::About,
            8 => Page::Menu("播放设置"),
            9 => Page::Menu("输出与解码"),
            10 => Page::Menu("控制中心"),
            11 => Page::Menu("通用"),
            12 => Page::Menu("音效与声场"),
            13 => Page::Menu("音量与增益"),
            14 => Page::Menu("播放与衔接"),
            15 => Page::Menu("播放界面"),
            16 => Page::Menu("外观与显示"),
            17 => Page::Menu("电池与关机"),
            18 => Page::Menu("关于本机"),
            19 => Page::Menu("听感调校"),
            20 => Page::Menu("电量统计"),
            21 => Page::Menu("LED 指示灯"),
            22 => Page::Menu("USB 工作模式"),
            23 => Page::Menu("按键与转轮"),
            24 => Page::Menu("关于 NOS"),
            25 => Page::Menu("日期与时间"),
            26 => Page::Menu("电池状态"),
            27=>Page::Menu("听歌统计"),28=>Page::Menu("屏保"),29=>Page::Menu("锁定屏幕"),
            30=>Page::Menu("曲库与备份"),31=>Page::Menu("壁纸与图标"),
            _ => Page::Root,
        };
        self.stack.clear();
        self.stack.push(self.page);
        self.slide = None;
        self.scroll = 0;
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
    let mut nums = line
        .split_whitespace()
        .skip(1)
        .filter_map(|x| x.parse::<u64>().ok());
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
            total = v
                .split_whitespace()
                .next()
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
        } else if let Some(v) = l.strip_prefix("MemAvailable:") {
            avail = v
                .split_whitespace()
                .next()
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
        }
    }
    (total.saturating_sub(avail), total)
}

#[cfg(test)]
mod refresh_tests {
    use super::*;

    #[test]
    fn edge_release_uses_last_sample_speed_distance_and_direction() {
        let mut host = Shell::new();
        for (dx, vx, commit) in [(48, 0, false), (48, 35, true), (240, 0, true),
            (240, 35, true), (432, -20, false), (432, 0, true)] {
            let mut app = SettingsApp::new();
            app.stack.push(Page::Menu("通用"));
            app.offsets.push(39);
            app.page = Page::Menu("通用");
            app.scroll = 95;
            assert!(app.back_begin(&mut host, 11));
            app.touch_move(&mut host, 49, 300, 8);
            host.gvx = vx;
            app.touch_up(&mut host, 11 + dx, 300, 20);
            let end = if commit { W } else { 0 };
            let release = app.tween.unwrap();
            assert_eq!(release.to, end);
            assert_eq!(release.value(20), dx);
            if dx == 240 && vx > 0 {
                assert!(release.value(36) > Release::glide(dx, end, 0, 20).value(36));
            }
            if dx == 432 && vx == 0 { assert!(release.done(150)); }
            if vx < 0 { assert!(release.value(36) < dx); }
            app.tick(&mut host, 350);
            assert_eq!(app.depth(), usize::from(!commit));
            assert_eq!(app.scroll, if commit { 39 } else { 95 });
            assert!(!app.animating(350));
        }
    }

    #[test]
    fn only_failed_current_nos_requests_restore_a_confirmed_setting() {
        use crate::shell::DacState::*;
        for (start, response, unplug, expected) in [
            (Matched, Failed, false, 0), (Matched, Sent, false, 0),
            (Matched, Matched, false, 1), (Matched, Unreadable, false, 1),
            (Matched, Failed, true, 1), (Idle, Failed, false, 1), (Failed, Failed, false, 1),
        ] {
            let mut host = Shell::new();
            let mut app = SettingsApp::new();
            app.page = Page::Menu("输出与解码");
            host.device.dac = start;
            let y = (120..660).step_by(24).find(|&y| app.hit(&host, y).is_some_and(|(r, _)|
                matches!(r.kind, catalog::Kind::Switch("nos")))).unwrap();
            app.menu_tap(&mut host, 410, y, 10);
            assert_eq!(host.prefs.get("nos"), 1);
            host.device.dac = Waiting;
            app.tick(&mut host, 30);
            assert_eq!(host.prefs.get("nos"), 1);
            host.device.plug_epoch += u32::from(unplug);
            host.device.dac = response;
            app.tick(&mut host, 150);
            assert_eq!(host.prefs.get("nos"), expected);
            host.device.dac = Failed;
            app.tick(&mut host, 160);
            assert_eq!(host.prefs.get("nos"), expected);
        }
    }

    #[test]
    fn braking_a_fling_or_cancelling_a_switch_never_changes_its_value() {
        let mut host = Shell::new();
        let mut app = SettingsApp::new();
        app.page = Page::Menu("电池与关机");
        let max = app.max_scroll(&host);
        app.scroll_gesture.start(0, 400);
        app.scroll_gesture.mv(&mut app.scroll, 375, max);
        app.scroll_gesture.up(&mut app.scroll, -30, max, 80);
        assert!(app.scroll_gesture.animating());
        let y = (120..650).find(|&y| app.hit(&host, y).is_some_and(|(r, top)|
            matches!(r.kind, catalog::Kind::Switch("standby")) && y == top + 37)).unwrap();
        app.touch_down(&mut host, 410, y, 90);
        app.touch_up(&mut host, 410, y, 92);
        assert_eq!(host.prefs.get("standby"), 1);
        app.touch_down(&mut host, 410, y, 100);
        app.touch_cancel();
        assert_eq!(host.prefs.get("standby"), 1);
        for (time, value) in [(120, 0), (136, 1)] {
            app.touch_down(&mut host, 410, y, time);
            app.touch_up(&mut host, 410, y, time + 8);
            assert_eq!(host.prefs.get("standby"), value);
        }
    }

    fn tap_during_slide(app: &mut SettingsApp, host: &mut Shell, x: i32, y: i32, now: u64) {
        assert!(app.slide.is_some());
        if app.touch_down(host, x, y, now) {
            app.touch_up(host, x, y, now + 5);
        }
    }

    #[test]
    fn next_tap_interrupts_push_pop_and_cancelled_edge_return_once() {
        let mut host = Shell::new();
        let mut app = SettingsApp::new();
        app.open(&mut host, Page::Menu("通用"), 0);
        tap_during_slide(&mut app, &mut host, 230, 155, 25);
        assert!(app.page == Page::Menu("USB 工作模式"));
        assert_eq!(app.depth(), 2);
        assert!(app.back(&mut host));
        assert!(app.page == Page::Menu("通用"));
        tap_during_slide(&mut app, &mut host, 230, 155, 50);
        assert!(app.page == Page::Menu("USB 工作模式"));
        assert!(app.back_begin(&mut host, 12));
        app.touch_move(&mut host, 44, 305, 80);
        assert!(app.back(&mut host)); // a held swipe cannot be settled by a key
        assert!(app.back_drag && app.tween.is_none());
        app.touch_up(&mut host, 44, 305, 85);
        assert_eq!(app.tween.unwrap().to, 0);
        tap_during_slide(&mut app, &mut host, 421, 80, 90);
        assert!(app.page == Page::Menu("USB 连接状态"));
        assert_eq!(app.depth(), 3);
        assert_eq!(app.offsets.len(), 3);

        assert!(app.back_begin(&mut host, 12));
        app.touch_move(&mut host, 337, 305, 120);
        app.touch_up(&mut host, 337, 305, 125);
        assert_eq!(app.tween.unwrap().to, W);
        tap_during_slide(&mut app, &mut host, 421, 80, 150);
        assert!(app.page == Page::Menu("USB 连接状态"));
        assert_eq!(app.depth(), 3);
    }

    #[test]
    fn interrupting_a_sheet_confirmation_or_power_row_never_activates_it() {
        let mut host = Shell::new();
        let mut app = SettingsApp::new();
        app.open(&mut host, Page::Menu("通用"), 0);
        app.tick(&mut host, 300);
        app.choice = ("sleep", catalog::SLEEP, "睡眠定时");
        app.open(&mut host, tray::PAGE, 310);
        let y = app.option_top() + 88 + 76 + 38;
        tap_during_slide(&mut app, &mut host, 230, y, 330);
        assert!(app.page == tray::PAGE && app.slide.is_none());
        app.pop(&mut host, 340);
        tap_during_slide(&mut app, &mut host, 230, 155, 360);
        assert!(app.page == Page::Menu("通用") && app.slide.is_none());
        app.confirm = ("还原设置", "", "reset", 0);
        app.open(&mut host, Page::Menu("确认"), 410);
        tap_during_slide(&mut app, &mut host, 230, 160, 440);
        assert!(app.page == Page::Menu("确认") && app.slide.is_none());
        app.pop(&mut host, 450);
        app.tick(&mut host, 700);
        app.open(&mut host, Page::Menu("电池与关机"), 710);
        app.scroll = app.menu_max(&host);
        let power_y = H - 64;
        assert!(matches!(app.hit(&host, power_y).unwrap().0.kind, catalog::Kind::Command("power")));
        tap_during_slide(&mut app, &mut host, 230, power_y, 740);
        assert!(host.power.is_none());
        assert!(app.touch_down(&mut host, 230, power_y, 850));
        app.touch_up(&mut host, 230, power_y, 870);
        assert_eq!(host.power, Some(0));
    }

    #[test]
    #[ignore = "requires R3_FONT"]
    fn cold_settings_prepares_the_actual_root_before_its_first_snapshot() {
        let mut host = Shell::new();
        host.route = Route::Home;
        host.lock = 0;
        host.mem_available_kb = Some(8 * 1024);
        host.device.bt_devices.push(crate::shell::BtDevice {
            mac: String::new(), name: "Headphones with a very long name".into(),
            paired: true, connected: true,
        });
        let mut font = Text::load_with_worker(&std::env::var("R3_FONT").unwrap(), true).unwrap();
        host.set_prefetch(Route::Settings);
        let route = host.take_prefetch().unwrap();
        host.prefetch(route, &mut font, 1);
        assert!(font.async_waiting() && font.probe_counts().1 <= 20);
        let started = std::time::Instant::now();
        loop {
            assert_eq!(font.pump_async(), 0);
            let jobs = font.probe_counts().1;
            host.prepare_idle(&mut font, started.elapsed().as_millis() as u64 + 2);
            assert!(font.probe_counts().1 <= jobs.max(4));
            if !font.async_waiting() { break; }
            assert!(started.elapsed() < std::time::Duration::from_secs(3));
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!host.resident(Route::Settings) && host.snap_cache.is_empty());
        assert!(font.text_ready("设置", 44.) && font.text_ready("通用", 31.));
        let mut frame = vec![0; (W * H) as usize];
        host.draw_snapshot_into(Route::Settings, &mut font, &mut frame);
        assert_eq!(font.pending_hits(), 0);
    }

    #[test]
    fn settings_launch_only_keeps_the_shell_copy_and_live_draw_restores_local_cache() {
        let mut host = Shell::new();
        let mut font = Text::load().unwrap();
        let mut launch = vec![0; (W * H) as usize];
        host.draw_snapshot_into(Route::Settings, &mut font, &mut launch);
        assert!(!host.rendering_snapshot());
        assert_eq!(host.with_app(Route::Settings, |a, _| a.debug_mem_bytes()), Some(0));
        host.route = Route::Settings;
        let mut live = vec![0; launch.len()];
        host.draw_app(Route::Settings, &mut Canvas::new(&mut live, W as usize, W, H), &mut font, 1);
        assert!(live == launch);
        host.with_app(Route::Settings, |app, _| {
            assert_eq!(app.debug_mem_bytes(), launch.len() * crate::canvas::PIXEL_BYTES);
            app.discard_transient();
            assert_eq!(app.debug_mem_bytes(), 0);
        }).unwrap();
    }

    #[test]
    fn root_landing_redraws_live_bluetooth_and_preserves_scroll_on_immediate_push() {
        let mut host = Shell::new();
        host.route = Route::Settings;
        host.snap_route = Some(Route::Settings);
        host.snap = Some(vec![0x123456; (W * H) as usize]);
        let mut app = SettingsApp::new();
        app.scroll = 23;
        let mut font = Text::load().unwrap();
        let mut actual = vec![0; (W * H) as usize];
        let mut expected = actual.clone();
        host.device.bt_devices.push(crate::shell::BtDevice {
            mac: String::new(), name: "Headphones".into(), paired: true, connected: true,
        });
        for connected in [true, false] {
            host.device.bt_devices[0].connected = connected;
            app.draw(&mut host, &mut Canvas::new(&mut actual, W as usize, W, H), &mut font, 1);
            app.draw_page(Page::Root, &host, &mut Canvas::new(&mut expected, W as usize, W, H), &mut font);
            assert!(actual == expected);
            assert!(app.snap.is_none());
        }
        app.open(&mut host, Page::Menu("通用"), 2);
        app.draw(&mut host, &mut Canvas::new(&mut actual, W as usize, W, H), &mut font, 2);
        assert!(app.snap.as_deref() == Some(&expected[..]));
        assert_eq!(app.scroll, 0);
        assert_eq!(app.offsets, [23]);
    }

    #[test]
    fn settings_reclaim_preserves_slides_refresh_and_navigation() {
        let mut host = Shell::new();
        let mut app = SettingsApp::new();
        let mut font = Text::load().unwrap();
        let mut pixels = vec![0; (W * H) as usize];
        let bytes = pixels.len() * crate::canvas::PIXEL_BYTES;
        let mut c = Canvas::new(&mut pixels, W as usize, W, H);
        app.scroll = 84;
        app.draw(&mut host, &mut c, &mut font, 0);
        app.open(&mut host, Page::Menu("通用"), 1);
        app.draw(&mut host, &mut c, &mut font, 1);
        app.discard_transient();
        assert_eq!(app.debug_mem_bytes(), 2 * bytes);
        let target = app.scratch.as_ref().unwrap().as_ptr();
        app.tick(&mut host, 261);
        assert_eq!(app.snap.as_ref().unwrap().as_ptr(), target);
        app.draw(&mut host, &mut c, &mut font, 261);
        assert!(app.snap.as_deref().unwrap() == &c.buf[..]);
        app.discard_transient();
        assert_eq!(app.debug_mem_bytes(), 0);
        assert!(app.poll_assets());
        assert!(!app.poll_assets());
        assert!(app.page == Page::Menu("通用"));
        assert_eq!(app.offsets, [84]);
        app.draw(&mut host, &mut c, &mut font, 262);
        assert!(app.back_begin(&mut host, 1));
        app.draw(&mut host, &mut c, &mut font, 263);
        app.discard_transient();
        assert_eq!(app.debug_mem_bytes(), 2 * bytes);
        app.touch_cancel();
        assert_eq!(app.debug_mem_bytes(), 0);
        assert_eq!(app.offsets, [84]);
    }

    #[test]
    #[ignore = "requires R3_FONT"]
    fn cold_submenu_slide_does_not_freeze_blank_labels() {
        let path = std::env::var("R3_FONT").unwrap();
        let mut host = Shell::new();
        let mut app = SettingsApp::new();
        let mut f = Text::load_with_worker(&path, true).unwrap();
        let mut pixels = vec![0; (W * H) as usize];
        let mut c = Canvas::new(&mut pixels, W as usize, W, H);
        app.open(&mut host, Page::Menu("播放设置"), 1);
        app.draw(&mut host, &mut c, &mut f, 1);
        assert_eq!(f.pending_hits(), 0);
        let mut reference = Text::load_with_worker(&path, false).unwrap();
        app.draw_page(Page::Menu("播放设置"), &host, &mut c, &mut reference);
        let frozen = app.scratch.as_deref().unwrap();
        assert_eq!(frozen.iter().zip(c.buf.iter()).position(|(a,b)| a != b), None);
    }

    #[test]
    fn about_samples_after_the_slide_on_the_first_live_frame() {
        let mut app = SettingsApp::new();
        let mut shell = Shell::new();
        app.open(&mut shell, Page::About, 100);
        for now in [100, 200, 359] {
            app.tick(&mut shell, now);
            assert_eq!(app.sys_next, 0);
            assert_eq!(app.wake_after_ms(now), None);
            assert!(app.animating(now));
        }
        app.tick(&mut shell, 360);
        assert!(app.poll_assets());
        assert_eq!(app.wake_after_ms(360), Some(0));
        app.tick(&mut shell, 376);
        assert_eq!(app.sys_next, 1376);
    }

    #[test]
    fn only_about_polls_and_only_on_its_second() {
        let mut app = SettingsApp::new();
        let mut shell = Shell::new();
        app.tick(&mut shell, 8_000);
        assert_eq!(app.sys_next, 0);
        assert_eq!(app.wake_after_ms(8000), None);
        app.page = Page::About;
        assert!(app.animating(8000));
        app.tick(&mut shell, 8000);
        assert_eq!(app.sys_next, 9000);
        assert_eq!(app.wake_after_ms(8850), Some(150));
        assert!(!app.animating(8999));
        assert!(app.animating(9000));
        app.page = Page::Root;
        assert_eq!(app.wake_after_ms(9001), None);
    }
}

#[cfg(test)]
#[test]
fn settings_back_interactive_displacement_is_exact_and_reversible() {
    let (mut a,mut h)=(SettingsApp::new(),Shell::new());
    a.stack=vec![Page::Root,Page::Menu("通用")];
    a.page=Page::Menu("通用");
    assert!(a.back_begin(&mut h,13));
    for x in [31,422,255,91,14,13] {
        a.touch_move(&mut h,x,307,10);
        assert_eq!(crate::motion::pixels(a.slide_p,W),x-13);
    }
    a.touch_up(&mut h,13,307,600);
    assert_eq!(a.stack.len(),2);
}

#[cfg(test)]
#[test]
fn bluetooth_controls_are_bound_to_the_device_pressed(){
    use crate::shell::BtDevice;
    let mut h=Shell::new();
    h.lock=0;
    h.device.bt_up=true;
    h.device.bt_devices=vec![BtDevice{mac:"01:23:45:67:89:AB".into(),name:"A".into(),paired:true,connected:false}];
    let mut a=SettingsApp::new();
    a.page=Page::Bt;
    a.stack.push(Page::Bt);
    let row=|a:&SettingsApp,h:&Shell|a.bt_entries(h).into_iter().find(|r|matches!(r.kind,RowKind::Dev(0))).unwrap().y+107+30;
    let y=row(&a,&h);
    h.actions();
    a.touch_down(&mut h,230,y,50);
    h.device.bt_devices[0].mac="00:01:02:03:04:05".into();
    a.touch_up(&mut h,230,y,90);
    assert!(h.actions().is_empty());
    a.touch_down(&mut h,230,y,100);
    a.touch_up(&mut h,230,y,150);
    assert!(matches!(h.actions().as_slice(),[Action::BtLink{connect:true,..}]));
    a.touch_down(&mut h,230,y,300);
    a.touch_up(&mut h,230,y,990);
    assert!(a.page==Page::Menu("确认"));
    assert!(h.actions().iter().all(|v|!matches!(v,Action::BtForget(_))));
    assert_eq!(a.forget.unwrap().0,"00:01:02:03:04:05");
}
