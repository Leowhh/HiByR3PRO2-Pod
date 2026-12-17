//! 设置：iOS 式分组列表 + 二级页面。
//!
//! 根页面按「网络 / 显示与声音 / 通用 / 外观」分组，点一行从右侧滑入二级页；
//! 返回键、左边缘右滑逐级退回，退到根页面才由宿主回桌面。Wi-Fi 与蓝牙二级页
//! 负责扫描、连接、配对，Wi-Fi 密码用系统的输入浮层（`Shell::request_input`）
//! 输入。滚动与转场状态都由本 App 自持，设备和开关动作通过宿主的 `Action` 发出。

mod catalog;
mod menu;
mod usage;
mod lab;
mod picker;
mod tray;
use catalog::S;
mod lists;
mod pages;

use crate::canvas::Canvas;
use crate::eq;
use crate::font::Text;
use crate::motion::{ease_in_out, ScrollState, Tween};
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
    tween: Option<Tween>,
    /// 正在离开的那一页的快照（转场时贴图）。
    snap: Option<Vec<u16>>,
    /// 进入页的离屏画布，避免每帧重画两页时反复分配。
    scratch: Option<Vec<u16>>,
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
        self.tween = Some(Tween {
            from: 0,
            to: 1024,
            t0: now,
            dur: 240,
            curve: ease_in_out,
        });
    }

    fn finish_slide(&mut self) {
        if self.page!=tray::PAGE{self.tray=tray::Tray::default()}
        self.slide = None;
        self.slide_p = 0;
        self.tween = None;
        self.refresh_live = true;
        self.scratch = None;
    }

    // ---- 点击动作 --------------------------------------------------------

    fn tap(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        match self.page {
            Page::Root | Page::Menu(_) => self.menu_tap(host, x, y, now),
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

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        self.scan_due=(self.page==Page::Menu("更新音乐库") && host.scanning && host.saver_since.is_none()).then_some(_now+350);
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
                self.draw_page(self.page, host, c, font);
                // Preserve the settled page before the shell adds its status bar.
                // Snapshot includes the actual scroll position of the outgoing page.
                if !self.scroll_gesture.animating()
                    && matches!(self.drag, DragMode::None | DragMode::Scroll)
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
                    let mut buf = vec![0u16; (W * H) as usize];
                    {
                        let mut cv = Canvas::new(&mut buf, W as usize, W, H);
                        let h: &Shell = host;
                        self.draw_page(s.from, h, &mut cv, font);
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
                    let mut buf = vec![0u16; (W * H) as usize];
                    let mut cv = Canvas::new(&mut buf, W as usize, W, H);
                    let scroll = self.scroll;
                    self.scroll = if self.back_drag {
                        self.offsets.last().copied().unwrap_or(0)
                    } else {
                        scroll
                    };
                    self.draw_page(s.to, host, &mut cv, font);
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
        let _ = now;
        if self.slide.is_some() {
            return true;
        }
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
        if self.page==tray::PAGE {self.tray.press=Some((x,y,self.scroll));self.drag=DragMode::Scroll;return true}
        if matches!(self.page, Page::Root | Page::Menu(_)) && self.special_down(host, x, y) {
            return true;
        }
        self.drag = DragMode::Scroll;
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
                self.drag=DragMode::Scroll;
            } else { self.adjusting=true; }
        }
        if self.special_move(host, x, y) {
            return;
        }
        if self.back_drag {
            let p = crate::motion::follow(0,x-self.back_x0,W);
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
            let p = self.slide_p;
            let commit = crate::motion::finish(crate::motion::pixels(p,W),host.gvx,W/3);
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
                self.tween = Some(Tween {
                    from: p,
                    to: 1024,
                    t0: now,
                    dur: 240,
                    curve: ease_in_out,
                });
            } else {
                self.tween = Some(Tween {
                    from: p,
                    to: 0,
                    t0: now,
                    dur: 180,
                    curve: ease_in_out,
                });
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
            self.slide_p = 0;
        }
    }

    fn tick(&mut self, _host: &mut Shell, now: u64) {
        if self.page==Page::Bt && self.slide.is_none() && matches!(self.drag,DragMode::None) && !self.scroll_gesture.animating(){
            self.scroll=self.scroll.clamp(0,self.max_scroll(_host));
        }
        // 关于页的系统数据每秒采样一次，读 /proc 两次求差值。
        if self.page == Page::About && now >= self.sys_next {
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
                if a.to == 1024 {
                    self.snap = self.scratch.take();
                }
                self.finish_slide();
            } else {
                self.slide_p = a.value(now);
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
            || self.scroll_gesture.animating()
            || self.wake_after_ms(now) == Some(0)
    }

    fn wake_after_ms(&self, now: u64) -> Option<u64> {
        if self.page==Page::Menu("更新音乐库"){return self.scan_due.map(|t|t.saturating_sub(now))}
        (self.page == Page::About).then(|| self.sys_next.saturating_sub(now))
    }

    fn host_back(&self)->bool{self.page!=tray::PAGE && !lab::handles(self.page)}
    fn depth(&self)->usize{self.stack.len().saturating_sub(1)+usize::from(lab::handles(self.page)&&self.lab.guarded())}
    fn back(&mut self, host: &mut Shell) -> bool {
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
