//! 全屏播放器：盖在主页/音乐库之上的 sheet。弹出、下滑收起、边缘手势等
//! 过渡由宿主负责；本 App 只负责内容绘制、进度条拖动、传输键，以及三个
//! 抽屉面板（播放列表 / 歌词 / 歌曲信息）。
//! 背景按(主色, 底色)缓存成一整张 RGB565，静止时直接整屏 blit。

use crate::canvas::{blend565, mix, rgb, shade, Canvas};
use crate::font::Text;
use crate::motion::{ease_in_out, spring, ScrollState, Tween};
use crate::shell::app::App;
use crate::shell::{fmt_size, fmt_time, Rect, Repeat, Route, Shell, ART_B, H, W};
use crate::theme::{icon, Icon};

/// 封面区域：缩小一点，把传输模式行塞进封面与歌名之间。
const ART_X: i32 = 90;
const ART_Y: i32 = 96;
const ART_S: i32 = 300;
/// 传输模式行（随机 / 循环 / 列表 / 歌词 / 信息）的纵向范围。
const MODE_Y: i32 = 408;
const MODE_H: i32 = 52;
const MODE_N: i32 = 5;
/// 面板展开后的顶边与头部高度。
const PANEL_TOP: i32 = 96;
const PANEL_HEAD: i32 = 96;
/// 列表 / 歌词 / 信息三种面板的行高。
const LIST_ROW: i32 = 76;
const LYR_LINE: i32 = 64;
const INFO_ROW: i32 = 64;
const INFO_ROWS: i32 = 8;

pub struct PlayerApp {
    /// 缓存的全屏背景：((上色, 下色), 像素)
    bg: Option<((u16, u16), Vec<u16>)>,
    /// 拖动进度时显示的比例 0..=1024
    scrub_frac: i32,
    pressed: Option<(Hit, Rect, u64)>,
    drag: Drag,
    /// 当前面板与展开进度（0 = 收起，1024 = 完全展开）。
    panel: Panel,
    panel_p: i32,
    panel_anim: Option<Tween>,
    /// 面板内容滚动偏移 + 手势（列表/歌词/信息共用，切换面板时归零）。
    scroll: i32,
    gesture: ScrollState,
    /// 当前曲目的歌词（起始毫秒, 文本）与它对应的曲目路径。
    lyr: Vec<(u32, String)>,
    lyr_path: String,
    lyr_cur: i32,
    /// 用户手动滚过歌词的时间点，之后几秒内不再自动居中。
    lyr_manual: u64,
    info_path: String,
    info_size: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Back,
    Play,
    Prev,
    Next,
    Shuffle,
    Repeat,
    Playlist,
    Lyrics,
    Info,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Pending { x0: i32, y0: i32 },
    Scrub,
    /// 面板内的列表手势（滚动或点选）。
    Panel,
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    None,
    Playlist,
    Lyrics,
    Info,
}

fn scrub_rect() -> Rect {
    Rect {
        x: 70,
        y: 566,
        w: 340,
        h: 46,
    }
}

fn play_rect() -> Rect {
    Rect {
        x: 194,
        y: 614,
        w: 92,
        h: 92,
    }
}

fn prev_rect() -> Rect {
    Rect {
        x: 100,
        y: 620,
        w: 80,
        h: 80,
    }
}

fn next_rect() -> Rect {
    Rect {
        x: 300,
        y: 620,
        w: 80,
        h: 80,
    }
}

/// 模式行第 i 个按钮的命中区（5 个等距排开）。
fn mode_rect(i: i32) -> Rect {
    let cx = 84 + i * 78;
    Rect {
        x: cx - 37,
        y: MODE_Y,
        w: 74,
        h: MODE_H,
    }
}

/// 面板顶边：`p` 为展开进度，0 时整块藏在屏幕下沿之外。
fn panel_top(p: i32) -> i32 {
    PANEL_TOP + (1024 - p.clamp(0, 1024)) * (H - PANEL_TOP) / 1024
}

fn close_rect(top: i32) -> Rect {
    Rect {
        x: W - 84,
        y: top + 26,
        w: 68,
        h: 64,
    }
}

fn panel_view() -> (i32, i32) {
    let top = PANEL_TOP + PANEL_HEAD;
    (top, H - top - 12)
}

impl PlayerApp {
    pub fn new() -> PlayerApp {
        PlayerApp {
            bg: None,
            scrub_frac: 0,
            pressed: None,
            drag: Drag::None,
            panel: Panel::None,
            panel_p: 0,
            panel_anim: None,
            scroll: 0,
            gesture: ScrollState::new(),
            lyr: Vec::new(),
            lyr_path: String::new(),
            lyr_cur: -1,
            lyr_manual: 0,
            info_path: String::new(),
            info_size: 0,
        }
    }

    fn open_panel(&mut self, host: &mut Shell, p: Panel, now: u64) {
        if self.panel == p {
            self.close_panel(now);
            return;
        }
        if p == Panel::Playlist {
            host.ensure_queue();
        }
        self.panel = p;
        self.gesture.cancel();
        self.drag = Drag::None;
        self.pressed = None;
        self.panel_anim = Some(Tween {
            from: self.panel_p.max(0),
            to: 1024,
            t0: now,
            dur: 260,
            curve: spring,
        });
        match p {
            Panel::Playlist => {
                // 打开时把正在播的那首滚到中间。
                let (_, view) = panel_view();
                let cur = host.playback.track_index().unwrap_or(host.sel);
                let cur_pos = host
                    .queue
                    .iter()
                    .position(|&g| g == cur)
                    .unwrap_or(0) as i32;
                let max = (host.queue.len() as i32 * LIST_ROW - view).max(0);
                self.scroll = (cur_pos * LIST_ROW + LIST_ROW / 2 - view / 2).clamp(0, max);
            }
            Panel::Lyrics => {
                self.ensure_lyrics(host);
                self.lyr_cur = -1;
                self.sync_lyrics(host, now);
            }
            Panel::Info => {
                self.ensure_info(host);
                self.scroll = 0;
            }
            Panel::None => {}
        }
    }

    fn close_panel(&mut self, now: u64) {
        self.panel_anim = Some(Tween {
            from: self.panel_p,
            to: 0,
            t0: now,
            dur: 220,
            curve: ease_in_out,
        });
        self.gesture.cancel();
    }

    fn max_scroll(&self, host: &Shell) -> i32 {
        let (_, view) = panel_view();
        let content = match self.panel {
            Panel::Playlist => host.queue.len() as i32 * LIST_ROW,
            Panel::Lyrics => self.lyr.len() as i32 * LYR_LINE,
            Panel::Info => INFO_ROWS * INFO_ROW,
            Panel::None => 0,
        };
        (content - view).max(0)
    }

    /// 读出当前曲目同名 .lrc（曲目变了才重读）。
    fn ensure_lyrics(&mut self, host: &Shell) {
        let path = host
            .playback
            .track_index()
            .and_then(|i| host.tracks.get(i))
            .map(|t| t.path.clone())
            .unwrap_or_default();
        if path == self.lyr_path {
            return;
        }
        self.lyr_path = path.clone();
        self.lyr = if path.is_empty() {
            Vec::new()
        } else {
            read_lrc(&path)
        };
        self.lyr_cur = -1;
        self.scroll = 0;
    }

    fn sync_lyrics(&mut self, host: &Shell, now: u64) {
        if self.lyr.is_empty() {
            return;
        }
        let rate = host.playback.rate.max(1) as u64;
        let ms = host.playback.pos as u64 * 1000 / rate;
        let ms = ms.min(u32::MAX as u64) as u32;
        let mut idx: i32 = -1;
        for (i, e) in self.lyr.iter().enumerate() {
            if e.0 <= ms {
                idx = i as i32;
            } else {
                break;
            }
        }
        if idx != self.lyr_cur {
            self.lyr_cur = idx;
            if now.saturating_sub(self.lyr_manual) > 5000 {
                let (_, view) = panel_view();
                let max = (self.lyr.len() as i32 * LYR_LINE - view).max(0);
                let target = if idx < 0 {
                    0
                } else {
                    idx * LYR_LINE + LYR_LINE / 2 - view / 2
                };
                self.scroll = target.clamp(0, max);
            }
        }
    }

    /// 歌曲信息面板要用文件大小，只在曲目变化时取一次 metadata。
    fn ensure_info(&mut self, host: &Shell) {
        let path = host
            .playback
            .track_index()
            .and_then(|i| host.tracks.get(i))
            .map(|t| t.path.clone())
            .unwrap_or_default();
        if path == self.info_path {
            return;
        }
        self.info_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.info_path = path;
    }

    fn tap_panel(&mut self, host: &mut Shell, _x: i32, y: i32) {
        if self.panel != Panel::Playlist {
            return;
        }
        let (view_top, _) = panel_view();
        if y < view_top {
            return;
        }
        let i = (y - view_top + self.scroll) / LIST_ROW;
        if i >= 0 {
            if let Some(&gi) = host.queue.get(i as usize) {
                // 点队列里的歌：保持队列不变，只切曲目。
                host.play_track(gi);
            }
        }
    }
}

impl App for PlayerApp {
    fn id(&self) -> Route {
        Route::NowPlaying
    }

    /// 上滑回主页时 sheet 缩回的区域（主页音乐小部件附近）。
    fn origin(&self) -> Rect {
        Rect {
            x: 24,
            y: 140,
            w: 432,
            h: 300,
        }
    }

    /// 播放器自己画返回箭头（语义是“收起 sheet”），不用宿主的标准返回区。
    fn host_back(&self) -> bool {
        false
    }

    /// 被当作整页绘制时（缩回桌面的转场、快照），就是贴满全屏的一层。
    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, now: u64) {
        self.draw_layer(host, c, font, now, 0, 255);
    }

    fn draw_layer(
        &mut self,
        host: &mut Shell,
        c: &mut Canvas,
        font: &mut Text,
        _now: u64,
        dy: i32,
        alpha: u32,
    ) {
        let t = host.th;
        c.set_clip(0, dy.max(0), W, H - dy.max(0));
        host.ensure_art_for_playback();
        let (c0, _) = host.art_palette();
        let top = if t.dark { shade(c0, 34) } else { mix(t.bg, c0, 42) };
        let key = (top, t.bg);
        if dy == 0 {
            let need = match &self.bg {
                Some((k, _)) => *k != key,
                None => true,
            };
            if need {
                let mut buf = vec![0u16; (W * H) as usize];
                {
                    let mut cc = Canvas::new(&mut buf, W as usize, W, H);
                    cc.rrect(0, 0, W, H, 44, top);
                    cc.gradient_v(0, 44, W, H - 44, top, t.bg);
                }
                self.bg = Some((key, buf));
            }
            if let Some((_, bg)) = &self.bg {
                c.blit(bg, W as usize);
            }
        } else {
            c.rrect(0, dy, W, H, 44, top);
            c.gradient_v(0, dy + 44, W, H - 44, top, t.bg);
        }
        c.rrect(W / 2 - 24, dy + 16, 48, 5, 2, blend565(t.bg, t.rim, 70));
        icon(c, Icon::ChevronDown, 52, dy + 76, 34, t.text2);
        if let Some(a) = host.art() {
            c.blit_scaled_rrect(
                &a.big,
                ART_B as usize,
                ART_B as usize,
                ART_X,
                dy + ART_Y,
                ART_S,
                ART_S,
                36,
                alpha,
            );
        }
        if !host.playback.is_loaded() {
            font.draw(c, 70, dy + 500, "还没有播放", 40.0, t.text, alpha);
            self.draw_modes(host, c, font, dy);
            self.draw_panel(host, c, font, dy);
            c.clear_clip();
            return;
        }
        // 模式行：随机 / 循环 / 播放列表 / 歌词 / 信息
        self.draw_modes(host, c, font, dy);

        let title = font.ellipsize(host.playback.title(), 40.0, W - 140);
        font.draw(c, 70, dy + 500, &title, 40.0, t.text, alpha);
        let sub = font.ellipsize(host.playback.subtitle(), 24.0, W - 140);
        font.draw(c, 70, dy + 534, &sub, 24.0, t.text2, alpha * 235 / 255);
        // 进度条：拖动中显示手指位置，否则显示真实播放进度
        let r = scrub_rect();
        let ry = r.y + dy;
        let total = host.playback.total;
        let total64 = total as u64;
        let frac = if total > 0 {
            (host.playback.pos.min(total) as u64 * 1024 / total64) as i32
        } else {
            0
        };
        let scrubbing = self.drag == Drag::Scrub;
        let shown = if scrubbing { self.scrub_frac } else { frac };
        c.rrect(r.x, ry + 16, r.w, 5, 2, blend565(t.bg, t.rim, 40));
        let fillw = (r.w * shown / 1024).max(0);
        c.rrect(r.x, ry + 16, fillw, 5, 2, t.accent);
        c.circle(r.x + fillw, ry + 18, 9, t.accent);
        let pos = if scrubbing {
            (total64 * shown as u64 / 1024) as u32
        } else {
            host.playback.pos.min(total)
        };
        let rate = host.playback.rate.max(1);
        font.draw(c, r.x, ry + 52, &fmt_time(pos / rate), 20.0, t.text3, alpha);
        font.draw_right(
            c,
            r.x + r.w,
            ry + 52,
            &fmt_time(total.saturating_sub(pos) / rate),
            20.0,
            t.text3,
            alpha,
        );
        // 传输键
        let pr = play_rect();
        let pcx = pr.x + pr.w / 2;
        let pcy = pr.y + pr.h / 2 + dy;
        c.circle(pcx, pcy, 46, t.accent);
        if host.playback.playing {
            c.rrect(pcx - 16, pcy - 22, 10, 44, 4, t.on_accent);
            c.rrect(pcx + 6, pcy - 22, 10, 44, 4, t.on_accent);
        } else {
            c.triangle(
                pcx - 12,
                pcy - 24,
                pcx - 12,
                pcy + 24,
                pcx + 20,
                pcy,
                t.on_accent,
            );
        }
        icon(c, Icon::Prev, 140, pcy, 46, t.text);
        icon(c, Icon::Next, 340, pcy, 46, t.text);
        // 面板画在一切之上
        self.draw_panel(host, c, font, dy);
        c.clear_clip();
    }

    fn touch_down(&mut self, _host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        // 面板打开时它就是模态层：只处理关闭、滚动和点选。
        if self.panel != Panel::None {
            let top = panel_top(self.panel_p);
            if y < top || close_rect(top).contains(x, y) {
                self.close_panel(now);
                return true;
            }
            self.gesture.start(self.scroll, y);
            self.drag = Drag::Panel;
            return true;
        }
        let hit = if y < 116 && x < 104 {
            Some((Hit::Back, Rect { x: 0, y: 44, w: 104, h: 72 }))
        } else if play_rect().contains(x, y) {
            Some((Hit::Play, play_rect()))
        } else if prev_rect().contains(x, y) {
            Some((Hit::Prev, prev_rect()))
        } else if next_rect().contains(x, y) {
            Some((Hit::Next, next_rect()))
        } else if mode_rect(0).contains(x, y) {
            Some((Hit::Shuffle, mode_rect(0)))
        } else if mode_rect(1).contains(x, y) {
            Some((Hit::Repeat, mode_rect(1)))
        } else if mode_rect(2).contains(x, y) {
            Some((Hit::Playlist, mode_rect(2)))
        } else if mode_rect(3).contains(x, y) {
            Some((Hit::Lyrics, mode_rect(3)))
        } else if mode_rect(4).contains(x, y) {
            Some((Hit::Info, mode_rect(4)))
        } else {
            None
        };
        if let Some((h, r)) = hit {
            self.pressed = Some((h, r, now));
            self.drag = Drag::Pending { x0: x, y0: y };
            return true;
        }
        let sb = scrub_rect();
        if sb.contains(x, y) {
            self.scrub_frac = ((x - sb.x) * 1024 / sb.w).clamp(0, 1024);
            self.drag = Drag::Scrub;
            return true;
        }
        false
    }

    fn touch_move(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        match self.drag {
            Drag::Pending { x0, y0 } => {
                let dx = x - x0;
                let dy = y - y0;
                if dy > 24 && dy > dx.abs() {
                    // 下滑：交给宿主，让 sheet 跟手收起
                    self.pressed = None;
                    self.drag = Drag::None;
                    host.begin_player_drag(y0, now);
                } else if dx.abs() > 36 || dy.abs() > 42 {
                    self.pressed = None;
                    self.drag = Drag::None;
                }
            }
            Drag::Scrub => {
                let r = scrub_rect();
                self.scrub_frac = ((x - r.x) * 1024 / r.w).clamp(0, 1024);
            }
            Drag::Panel => {
                let max = self.max_scroll(host);
                if self.gesture.mv(&mut self.scroll, y, max) && self.panel == Panel::Lyrics {
                    self.lyr_manual = now;
                }
            }
            Drag::None => {}
        }
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        match self.drag {
            Drag::Pending { .. } => {
                if let Some((hit, r, t0)) = self.pressed.take() {
                    if r.contains(x, y) && now.saturating_sub(t0) < 600 {
                        match hit {
                            Hit::Back => host.close_player(now),
                            Hit::Play => host.toggle_play(),
                            Hit::Prev => host.prev_track(),
                            Hit::Next => host.next_track(),
                            Hit::Shuffle => host.toggle_shuffle(),
                            Hit::Repeat => host.cycle_repeat(),
                            Hit::Playlist => self.open_panel(host, Panel::Playlist, now),
                            Hit::Lyrics => self.open_panel(host, Panel::Lyrics, now),
                            Hit::Info => self.open_panel(host, Panel::Info, now),
                        }
                    }
                }
            }
            Drag::Scrub => {
                let total = host.playback.total as u64;
                let rate = host.playback.rate.max(1) as u64;
                let sec = (total * self.scrub_frac as u64 / 1024 / rate) as u32;
                host.seek_sec(sec);
            }
            Drag::Panel => {
                let max = self.max_scroll(host);
                if !self.gesture.up(&mut self.scroll, host.gvy, max, now) {
                    self.tap_panel(host, x, y);
                } else if self.panel == Panel::Lyrics {
                    self.lyr_manual = now;
                }
            }
            Drag::None => {}
        }
        self.drag = Drag::None;
    }

    fn touch_cancel(&mut self) {
        self.pressed = None;
        self.drag = Drag::None;
        self.scroll = self.scroll.max(0);
    }

    fn tick(&mut self, host: &mut Shell, now: u64) {
        self.gesture.tick(&mut self.scroll, now);
        if let Some(t) = self.panel_anim {
            if t.done(now) {
                self.panel_p = t.to;
                self.panel_anim = None;
                if t.to == 0 {
                    self.panel = Panel::None;
                    self.scroll = 0;
                }
            } else {
                self.panel_p = t.value(now);
            }
        }
        if self.panel == Panel::Lyrics {
            self.ensure_lyrics(host);
            self.sync_lyrics(host, now);
        } else if self.panel == Panel::Info {
            self.ensure_info(host);
        }
    }

    fn animating(&self, _now: u64) -> bool {
        self.panel_anim.is_some() || self.gesture.animating()
    }

    /// 播放器顶部没有状态栏：吃掉状态栏点按，什么都不做。
    fn status_tap(&mut self, _host: &mut Shell, _now: u64) -> bool {
        true
    }

    fn on_theme_changed(&mut self) {
        self.bg = None;
    }
}

// ---- 绘制 ----------------------------------------------------------------

impl PlayerApp {
    /// 传输模式行：随机 / 循环 / 播放列表 / 歌词 / 信息。
    fn draw_modes(&self, host: &Shell, c: &mut Canvas, font: &mut Text, dy: i32) {
        let t = host.th;
        for i in 0..MODE_N {
            let r = mode_rect(i);
            let cx = r.x + r.w / 2;
            let cy = r.y + r.h / 2 + dy;
            let on = match i {
                0 => host.shuffle,
                1 => host.repeat != Repeat::Off,
                _ => false,
            };
            if self.panel != Panel::None && self.panel == panel_of(i) {
                c.circle(cx, cy, 24, t.surf2);
            }
            let col = if on { t.accent } else { t.text2 };
            match i {
                0 => icon(c, Icon::Shuffle, cx, cy, 30, col),
                1 => {
                    icon(c, Icon::Repeat, cx, cy, 30, col);
                    if host.repeat == Repeat::One {
                        font.draw_center(c, cx - 8, cx + 8, cy + 6, "1", 16.0, col, 255);
                    }
                }
                2 => icon(c, Icon::List, cx, cy, 30, col),
                3 => icon(c, Icon::Lyrics, cx, cy, 30, col),
                _ => icon(c, Icon::Info, cx, cy, 30, col),
            }
        }
    }

    fn draw_panel(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, dy: i32) {
        if self.panel == Panel::None {
            return;
        }
        let p = self.panel_p.clamp(0, 1024);
        if p <= 0 {
            return;
        }
        let t = host.th;
        let panel_bg = if t.dark { rgb(24, 28, 38) } else { rgb(250, 250, 252) };
        c.dim_rect(0, 0, W, H, (p * 120 / 1024) as u32);
        let top = panel_top(p) + dy;
        c.rrect(-2, top, W + 4, H - top + 80, 44, panel_bg);
        c.rrect(W / 2 - 24, top + 14, 48, 5, 2, blend565(panel_bg, t.rim, 70));
        let title = match self.panel {
            Panel::Playlist => format!("播放列表 · {} 首", host.queue.len()),
            Panel::Lyrics => "歌词".to_string(),
            Panel::Info => "歌曲信息".to_string(),
            Panel::None => String::new(),
        };
        font.draw(c, 40, top + 68, &title, 30.0, t.text, 255);
        // 关闭按钮
        let cr = close_rect(top);
        let ccx = cr.x + cr.w / 2;
        let ccy = cr.y + cr.h / 2;
        c.circle(ccx, ccy, 22, t.surf2);
        c.line(ccx - 7, ccy - 7, ccx + 7, ccy + 7, 3, t.text2);
        c.line(ccx - 7, ccy + 7, ccx + 7, ccy - 7, 3, t.text2);

        let (view_top, view_h) = panel_view();
        let view_top = view_top + dy;
        c.set_clip(0, view_top, W, view_h);
        match self.panel {
            Panel::Playlist => self.draw_playlist(host, c, font, view_top),
            Panel::Lyrics => self.draw_lyrics(host, c, font, view_top),
            Panel::Info => self.draw_info(host, c, font, view_top),
            Panel::None => {}
        }
        c.clear_clip();
        // 滚动条
        let max = self.max_scroll(host);
        if max > 0 {
            let knob_h = (view_h * view_h / (view_h + max)).max(48);
            let s = self.scroll.clamp(0, max);
            let y = view_top + (view_h - knob_h) * s / max;
            let knob = if t.dark { t.rim } else { rgb(176, 178, 186) };
            c.rrect(W - 8, y, 3, knob_h, 2, knob);
        }
    }

    fn draw_playlist(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text, view_top: i32) {
        let t = host.th;
        let n = host.queue.len() as i32;
        if n == 0 {
            font.draw_center(c, 0, W, view_top + 120, "播放列表是空的", 26.0, t.text2, 220);
            return;
        }
        let cur = host.playback.track_index();
        let first = (self.scroll / LIST_ROW).max(0);
        let mut y = view_top - self.scroll % LIST_ROW;
        let mut i = first;
        while y < H && i < n {
            let Some(&gi) = host.queue.get(i as usize) else {
                break;
            };
            let Some(tr) = host.tracks.get(gi) else {
                i += 1;
                y += LIST_ROW;
                continue;
            };
            let r = Rect {
                x: 12,
                y,
                w: W - 24,
                h: LIST_ROW,
            };
            let active = cur == Some(gi);
            if active {
                c.rrect(r.x, r.y + 4, r.w, r.h - 8, 22, t.surf);
                c.rrect(r.x, r.y + 20, 4, r.h - 40, 2, t.accent);
            }
            // 左侧序号 / 正在播放指示
            if active {
                let bx = r.x + 34;
                let by = r.y + r.h / 2;
                let hh = if host.playback.playing { 18 } else { 10 };
                c.rrect(bx - 9, by - hh / 2, 4, hh, 2, t.accent);
                c.rrect(bx - 2, by - 9, 4, 18, 2, t.accent);
                c.rrect(bx + 5, by - 6, 4, 12, 2, t.accent);
            } else {
                let s = format!("{}", i + 1);
                font.draw(c, r.x + 22, r.y + 46, &s, 18.0, t.text3, 200);
            }
            let tx = r.x + 62;
            let wmax = r.x + r.w - 74 - tx;
            let title = font.ellipsize(&tr.title, 26.0, wmax);
            font.draw(c, tx, r.y + 34, &title, 26.0, t.text, 245);
            let sub = if tr.artist.is_empty() {
                tr.ext.clone()
            } else {
                font.ellipsize(&tr.artist, 18.0, wmax)
            };
            font.draw(c, tx, r.y + 58, &sub, 18.0, t.text2, 220);
            if i + 1 < n {
                c.rect(r.x + 24, r.y + r.h - 1, r.w - 48, 1, blend565(t.bg, t.rim, 12));
            }
            y += LIST_ROW;
            i += 1;
        }
    }

    fn draw_lyrics(&self, host: &Shell, c: &mut Canvas, font: &mut Text, view_top: i32) {
        let t = host.th;
        if self.lyr.is_empty() {
            font.draw_center(c, 0, W, view_top + 110, "没有找到歌词", 28.0, t.text, 230);
            font.draw_center(
                c,
                0,
                W,
                view_top + 148,
                "把同名 .lrc 放在歌曲旁边即可显示",
                20.0,
                t.text2,
                200,
            );
            return;
        }
        let first = (self.scroll / LYR_LINE).max(0);
        let mut y = view_top - self.scroll % LYR_LINE;
        let mut i = first;
        let n = self.lyr.len() as i32;
        while y < H && i < n {
            let line = &self.lyr[i as usize].1;
            let active = i == self.lyr_cur;
            let px = if active { 28.0 } else { 23.0 };
            let col = if active { t.accent } else { t.text2 };
            let a = if active { 255 } else { 190 };
            let s = font.ellipsize(line, px, W - 80);
            font.draw_center(c, 40, W - 40, y + LYR_LINE / 2 + 10, &s, px, col, a);
            y += LYR_LINE;
            i += 1;
        }
    }

    fn draw_info(&self, host: &Shell, c: &mut Canvas, font: &mut Text, view_top: i32) {
        let t = host.th;
        let rows = self.info_rows(host);
        let mut y = view_top - self.scroll;
        for (label, value) in rows.iter() {
            if y + INFO_ROW > view_top - 1 && y < H {
                font.draw(c, 40, y + 26, label, 18.0, t.text3, 230);
                let s = font.ellipsize(value, 25.0, W - 80);
                font.draw(c, 40, y + 54, &s, 25.0, t.text, 245);
            }
            y += INFO_ROW;
        }
    }

    fn info_rows(&self, host: &Shell) -> Vec<(&'static str, String)> {
        let mut rows: Vec<(&'static str, String)> = Vec::new();
        let idx = host.playback.track_index();
        let tr = idx.and_then(|i| host.tracks.get(i));
        let rate = host.playback.rate.max(1);
        rows.push((
            "标题",
            tr.map(|t| t.title.clone())
                .unwrap_or_else(|| host.playback.title().to_string()),
        ));
        rows.push((
            "歌手",
            match tr.map(|t| t.artist.clone()) {
                Some(a) if !a.is_empty() => a,
                _ => "未知".to_string(),
            },
        ));
        rows.push((
            "格式",
            tr.map(|t| t.ext.clone()).unwrap_or_else(|| "—".to_string()),
        ));
        rows.push((
            "时长",
            if host.playback.total > 0 {
                fmt_time(host.playback.total / rate)
            } else {
                "—".to_string()
            },
        ));
        rows.push((
            "采样率",
            if host.playback.rate > 0 {
                format!(
                    "{}.{} kHz",
                    host.playback.rate / 1000,
                    (host.playback.rate % 1000) / 100
                )
            } else {
                "—".to_string()
            },
        ));
        rows.push((
            "位深",
            match host.playback.bits {
                0 => "—（有损）".to_string(),
                b => format!("{} bit", b),
            },
        ));
        rows.push((
            "声道",
            match host.playback.channels {
                1 => "单声道".to_string(),
                2 => "立体声".to_string(),
                0 => "—".to_string(),
                n => format!("{} 声道", n),
            },
        ));
        rows.push((
            "文件大小",
            if self.info_size > 0 {
                fmt_size(self.info_size)
            } else {
                "—".to_string()
            },
        ));
        rows
    }
}

/// 模式行下标 → 面板。
fn panel_of(i: i32) -> Panel {
    match i {
        2 => Panel::Playlist,
        3 => Panel::Lyrics,
        4 => Panel::Info,
        _ => Panel::None,
    }
}

// ---- 歌词文件 -------------------------------------------------------------

/// 读同名 .lrc（UTF-8；不是 UTF-8 时按有损替换，至少 ASCII 部分可读）。
fn read_lrc(song: &str) -> Vec<(u32, String)> {
    let p = std::path::Path::new(song);
    let lrc = p.with_extension("lrc");
    let bytes = std::fs::read(&lrc)
        .or_else(|_| std::fs::read(p.with_extension("LRC")))
        .or_else(|_| std::fs::read(p.with_extension("txt")));
    let Ok(b) = bytes else {
        return Vec::new();
    };
    let text = match String::from_utf8(b) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).to_string(),
    };
    parse_lrc(&text)
}

/// `[mm:ss.xx]歌词` 逐行解析；一行多个时间标签都算。
fn parse_lrc(text: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    for raw in text.lines() {
        let mut s = raw.trim_start_matches('\u{feff}').trim();
        let mut stamps: Vec<u32> = Vec::new();
        let mut ok = true;
        loop {
            if !s.starts_with('[') {
                break;
            }
            let Some(end) = s.find(']') else {
                ok = false;
                break;
            };
            match parse_stamp(&s[1..end]) {
                Some(ms) => {
                    stamps.push(ms);
                    s = s[end + 1..].trim_start();
                }
                None => {
                    // [ti:] / [ar:] / [offset:] 这类元信息整行跳过。
                    ok = false;
                    break;
                }
            }
        }
        if !ok || stamps.is_empty() {
            continue;
        }
        let body = s.trim();
        if body.is_empty() {
            continue;
        }
        for ms in stamps {
            out.push((ms, body.to_string()));
        }
    }
    out.sort_by_key(|e| e.0);
    out
}

/// `mm:ss`、`mm:ss.xx`、`mm:ss:xx` 都接受。
fn parse_stamp(tag: &str) -> Option<u32> {
    let (m, rest) = tag.split_once(':')?;
    let m: u32 = m.trim().parse().ok()?;
    let (sec, frac) = match rest.split_once(['.', ':']) {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let sec: u32 = sec.trim().parse().ok()?;
    let frac = frac.trim();
    let frac_ms = if frac.is_empty() {
        0
    } else {
        let d: u32 = frac.parse().ok()?;
        match frac.len() {
            1 => d * 100,
            2 => d * 10,
            _ => d.min(999),
        }
    };
    Some((m * 60 + sec) * 1000 + frac_ms)
}
