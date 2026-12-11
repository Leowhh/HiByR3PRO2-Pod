//! 桌面：iOS 风格的应用网格加音乐小组件。
//!
//! 图标由 `icons` 按苹果的视觉规则烘成位图，本 APP 自己持有网格布局、背景
//! 与图标缓存；播放、主题与设备状态来自宿主。
//!
//! 交互按 iOS 桌面的习惯来：
//! - 长按图标或小组件进入编辑态，图块开始轻微抖动；
//! - 编辑态下拖动图标，松手落到最近格子并与该格交换；
//! - 编辑态下拖动小组件，松手按落点高低停在图标区上方或下方；
//! - 点按空白处、点按状态栏退出编辑态。布局变化经宿主写进配置文件。

use crate::canvas::{rgb, Canvas};
use crate::font::Text;
use crate::motion::ease_out;
use crate::shell::app::App;
use crate::shell::{fmt_time, glow, lerp_rect, Action, Rect, Route, Shell, H, W};
use crate::theme::{icon, Icon, CONTENT_W, MARGIN};

use super::icons::{self, Art, IMG, PAD};

/// 长按进入编辑态的时长。
const LONG_PRESS_MS: u64 = 460;
/// 松手后图块归位的时长。
const SETTLE_MS: u64 = 200;
/// 抖动换向的间隔。
const JIGGLE_MS: u64 = 70;
/// 拖动超过这个距离就不再算长按。
const TAP_SLOP: i32 = 28;

pub struct HomeApp {
    bg: Option<Vec<u16>>,
    icons: Option<Vec<(Vec<u16>, Vec<u8>)>>,
    pressed: Option<(HomeHit, Rect, u64)>,
    drag: HomeDrag,
    /// 每个格子里放的是 `home_apps` 的哪个下标。
    order: [usize; 4],
    /// 小组件停在图标区上方还是下方。
    widget_bottom: bool,
    /// 编辑态：图块抖动且可拖动。
    edit: bool,
    edit_t0: u64,
    lift: Option<Lift>,
    touch: (i32, i32),
    exit_on_up: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum HomeHit {
    Widget,
    Play,
    App(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum HomeDrag {
    None,
    Pending { x0: i32, y0: i32 },
}

/// 编辑态里被手指拿起来的图块。
#[derive(Clone, Copy)]
struct Lift {
    item: HomeHit,
    rect: Rect,
    ox: i32,
    oy: i32,
    /// 松手归位：起点、终点与开始时刻。
    settle: Option<(Rect, Rect, u64)>,
}

fn shifted(r: Rect, dx: i32, dy: i32) -> Rect {
    Rect {
        x: r.x + dx,
        y: r.y + dy,
        ..r
    }
}

impl HomeApp {
    pub fn new() -> HomeApp {
        HomeApp {
            bg: None,
            icons: None,
            pressed: None,
            drag: HomeDrag::None,
            order: [0, 1, 2, 3],
            widget_bottom: false,
            edit: false,
            edit_t0: 0,
            lift: None,
            touch: (0, 0),
            exit_on_up: false,
        }
    }

    fn ensure_bg(&mut self, host: &Shell) {
        if self.bg.is_some() {
            return;
        }
        let t = host.th;
        let mut v = vec![0u16; (W * H) as usize];
        {
            let mut cv = Canvas::new(&mut v, W as usize, W, H);
            if t.dark {
                cv.gradient_v(0, 0, W, H, rgb(17, 18, 26), rgb(7, 8, 11));
                glow(&mut cv, 260, 220, 330, rgb(139, 92, 246), 24);
                glow(&mut cv, 110, 560, 300, rgb(255, 184, 107), 15);
            } else {
                cv.gradient_v(0, 0, W, H, rgb(252, 252, 255), rgb(231, 232, 240));
                glow(&mut cv, 270, 220, 330, rgb(255, 170, 90), 12);
                glow(&mut cv, 100, 580, 300, rgb(139, 92, 246), 8);
            }
        }
        self.bg = Some(v);
    }

    // ---- 几何 ------------------------------------------------------------

    fn widget_rect(&self) -> Rect {
        Rect {
            x: MARGIN,
            y: if self.widget_bottom { 458 } else { 100 },
            w: CONTENT_W,
            h: 232,
        }
    }

    fn play_rect(&self) -> Rect {
        let r = self.widget_rect();
        Rect {
            x: r.x + r.w - 92,
            y: r.y + 156,
            w: 64,
            h: 64,
        }
    }

    /// 第 `slot` 格的图标方框（2 列 × 2 行）。
    fn icon_rect(&self, slot: usize) -> Rect {
        let col = (slot % 2) as i32;
        let row = (slot / 2) as i32;
        let top = if self.widget_bottom { 118 } else { 358 };
        Rect {
            x: 96 + col * 176,
            y: top + row * 170,
            w: 112,
            h: 112,
        }
    }

    /// 命中哪一格（连图标下面的文字一起算）。
    fn slot_hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..4).find(|&slot| {
            let r = self.icon_rect(slot);
            Rect {
                x: r.x - 12,
                y: r.y - 8,
                w: r.w + 24,
                h: r.h + 66,
            }
            .contains(x, y)
        })
    }

    fn app_at(&self, slot: usize) -> Route {
        home_apps()[self.order[slot]].1
    }

    // ---- 编辑态 ----------------------------------------------------------

    /// 抖动：iOS 是靠微旋转，这里没有旋转图元，用两像素级的错位代替，
    /// 每块图块相位错开，看上去就是一片在轻轻晃动。
    fn jiggle(&self, now: u64, phase: usize) -> (i32, i32) {
        const STEP: [(i32, i32); 8] = [
            (2, 0),
            (2, -1),
            (0, -2),
            (-2, -1),
            (-2, 0),
            (-1, 1),
            (0, 2),
            (1, 1),
        ];
        let t = (now.saturating_sub(self.edit_t0) / JIGGLE_MS + phase as u64 * 3) % 8;
        STEP[t as usize]
    }

    fn begin_edit(&mut self, _host: &mut Shell, now: u64, hit: HomeHit) {
        let (item, rect) = match hit {
            HomeHit::App(slot) => (HomeHit::App(slot), self.icon_rect(slot)),
            _ => (HomeHit::Widget, self.widget_rect()),
        };
        let (tx, ty) = self.touch;
        self.edit = true;
        self.edit_t0 = now;
        self.pressed = None;
        self.drag = HomeDrag::None;
        self.exit_on_up = false;
        self.lift = Some(Lift {
            item,
            rect,
            ox: (tx - rect.x).clamp(0, rect.w - 1),
            oy: (ty - rect.y).clamp(0, rect.h - 1),
            settle: None,
        });
    }

    /// 松手落到哪里：图标取最近格子并与其交换，小组件按落点高低选上/下。
    /// 返回（松手后的图块身份、目标矩形、布局是否变化）。
    fn drop_lift(&mut self, item: HomeHit, rect: Rect) -> (HomeHit, Rect, bool) {
        match item {
            HomeHit::App(slot) => {
                let (cx, cy) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                let mut best = slot;
                let mut dist = i32::MAX;
                for s in 0..4 {
                    let r = self.icon_rect(s);
                    let d = (r.x + r.w / 2 - cx).abs() + (r.y + r.h / 2 - cy).abs();
                    if d < dist {
                        dist = d;
                        best = s;
                    }
                }
                let changed = best != slot;
                if changed {
                    self.order.swap(slot, best);
                }
                (HomeHit::App(best), self.icon_rect(best), changed)
            }
            _ => {
                let bottom = rect.y + rect.h / 2 > 400;
                let changed = bottom != self.widget_bottom;
                self.widget_bottom = bottom;
                (HomeHit::Widget, self.widget_rect(), changed)
            }
        }
    }

    fn save_layout(&self, host: &mut Shell) {
        host.invalidate_home();
        host.push_action(Action::HomeLayout {
            widget_bottom: self.widget_bottom,
            order: self.order,
        });
    }

    // ---- 绘制 ------------------------------------------------------------

    fn draw_widget(
        &mut self,
        host: &mut Shell,
        c: &mut Canvas,
        font: &mut Text,
        r: Rect,
        pressed: bool,
    ) {
        let t = host.th;
        c.rrect(r.x, r.y, r.w, r.h, 36, t.surf);
        c.rrect_outline(r.x, r.y, r.w, r.h, 36, t.rim, 12);
        if pressed {
            c.rrect_alpha(r.x, r.y, r.w, r.h, 36, t.text, 14);
        }
        host.ensure_art_for_playback();
        let cov = Rect {
            x: r.x + 20,
            y: r.y + 22,
            w: 128,
            h: 128,
        };
        match host.art() {
            Some(a) => c.blit_scaled_rrect(
                &a.big,
                crate::shell::ART_B as usize,
                crate::shell::ART_B as usize,
                cov.x,
                cov.y,
                cov.w,
                cov.h,
                30,
                255,
            ),
            None => {
                c.rrect(cov.x, cov.y, cov.w, cov.h, 30, t.surf2);
                icon(c, Icon::Music, cov.x + 64, cov.y + 64, 64, t.text3);
            }
        }
        let total = host.playback.total;
        let rate = host.playback.rate.max(1);
        let pos = host.playback.pos.min(total);
        let frac = if total > 0 {
            (pos * 1024 / total) as i32
        } else {
            0
        };
        let tx = cov.x + cov.w + 20;
        let tw = r.x + r.w - 24 - tx;
        let (title, artist) = if host.playback.is_loaded() {
            (
                host.playback.title().to_string(),
                host.playback.subtitle().to_string(),
            )
        } else {
            ("还没有播放".into(), "点按进入音乐库".into())
        };
        let title = font.ellipsize(&title, 30.0, tw);
        font.draw(c, tx, r.y + 60, &title, 30.0, t.text, 255);
        let artist = font.ellipsize(&artist, 22.0, tw);
        font.draw(c, tx, r.y + 92, &artist, 22.0, t.text2, 225);
        // progress
        c.rrect(tx, r.y + 118, tw, 5, 2, t.surf3);
        if frac > 0 {
            c.rrect(tx, r.y + 118, (tw * frac / 1024).max(3), 5, 2, t.accent);
        }
        font.draw(c, tx, r.y + 146, &fmt_time(pos / rate), 18.0, t.text3, 210);
        font.draw_right(
            c,
            tx + tw,
            r.y + 146,
            &fmt_time(total.saturating_sub(pos) / rate),
            18.0,
            t.text3,
            210,
        );
        // play / pause
        if host.playback.is_loaded() {
            let pr = Rect {
                x: r.x + r.w - 92,
                y: r.y + 156,
                w: 64,
                h: 64,
            };
            let cx = pr.x + pr.w / 2;
            let cy = pr.y + pr.h / 2;
            c.circle(cx, cy, 28, t.accent);
            if host.playback.playing {
                c.rrect(cx - 9, cy - 12, 6, 24, 3, t.on_accent);
                c.rrect(cx + 3, cy - 12, 6, 24, 3, t.on_accent);
            } else {
                c.triangle(cx - 6, cy - 13, cx - 6, cy + 13, cx + 12, cy, t.on_accent);
            }
        }
    }

    fn draw_icon(&self, host: &Shell, c: &mut Canvas, font: &mut Text, slot: usize, r: Rect) {
        let Some(icons) = &self.icons else { return };
        let app = self.order[slot];
        let (px, mask) = &icons[app];
        c.blit_mask(px, mask, IMG as usize, r.x - PAD, r.y - PAD, IMG, IMG);
        if matches!(self.pressed, Some((HomeHit::App(s), ..)) if s == slot) {
            c.rrect_alpha(r.x, r.y, r.w, r.h, 30, host.th.text, 26);
        }
        font.draw_center(
            c,
            r.x - 30,
            r.x + r.w + 30,
            r.y + r.h + 40,
            home_apps()[app].0,
            24.0,
            host.th.text,
            240,
        );
    }
}

impl App for HomeApp {
    fn id(&self) -> Route {
        Route::Home
    }

    /// 转场起点跟着当前布局走：拖动换位之后，展开/收回仍然从图标所在
    /// 的那一格开始。
    fn home_slot(&self, route: Route) -> Option<Rect> {
        (0..4)
            .find(|&slot| self.app_at(slot) == route)
            .map(|slot| self.icon_rect(slot))
    }

    fn set_home_layout(&mut self, widget_bottom: bool, order: [usize; 4]) {
        self.widget_bottom = widget_bottom;
        self.order = order;
    }

    fn debug_home_edit(&mut self) {
        self.edit = true;
        self.edit_t0 = 0;
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, now: u64) {
        self.ensure_bg(host);
        if let Some(bg) = &self.bg {
            c.blit(bg, W as usize);
        }
        if self.icons.is_none() {
            self.icons = Some(
                [Art::Music, Art::Play, Art::Clock, Art::Settings]
                    .iter()
                    .map(|a| icons::build(*a))
                    .collect(),
            );
        }
        let lift = self.lift;
        let widget_pressed = matches!(self.pressed, Some((HomeHit::Widget, ..)));
        if !matches!(lift, Some(l) if l.item == HomeHit::Widget) {
            let (dx, dy) = if self.edit { self.jiggle(now, 0) } else { (0, 0) };
            let r = shifted(self.widget_rect(), dx, dy);
            self.draw_widget(host, c, font, r, widget_pressed);
        }
        for slot in 0..4 {
            if matches!(lift, Some(l) if l.item == HomeHit::App(slot)) {
                continue;
            }
            let (dx, dy) = if self.edit {
                self.jiggle(now, slot + 1)
            } else {
                (0, 0)
            };
            self.draw_icon(host, c, font, slot, shifted(self.icon_rect(slot), dx, dy));
        }
        // 被拿起来的图块画在最上层。
        if let Some(l) = lift {
            match l.item {
                HomeHit::Widget => self.draw_widget(host, c, font, l.rect, false),
                HomeHit::App(slot) => self.draw_icon(host, c, font, slot, l.rect),
                HomeHit::Play => {}
            }
        }
        if self.edit {
            font.draw_center(
                c,
                MARGIN,
                W - MARGIN,
                74,
                "拖动图标调整位置，点按空白处完成",
                22.0,
                host.th.text2,
                215,
            );
        }
    }

    fn draw_layer(
        &mut self,
        host: &mut Shell,
        c: &mut Canvas,
        font: &mut Text,
        now: u64,
        _dy: i32,
        _alpha: u32,
    ) {
        self.draw(host, c, font, now);
    }

    fn touch_down(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        self.touch = (x, y);
        if self.edit {
            if let Some(slot) = self.slot_hit(x, y) {
                let r = self.icon_rect(slot);
                self.lift = Some(Lift {
                    item: HomeHit::App(slot),
                    rect: r,
                    ox: x - r.x,
                    oy: y - r.y,
                    settle: None,
                });
                return true;
            }
            let w = self.widget_rect();
            if w.inflated(8).contains(x, y) {
                self.lift = Some(Lift {
                    item: HomeHit::Widget,
                    rect: w,
                    ox: x - w.x,
                    oy: y - w.y,
                    settle: None,
                });
                return true;
            }
            self.exit_on_up = true;
            return true;
        }
        let play = self.play_rect();
        if play.contains(x, y) && host.playback.is_loaded() {
            self.pressed = Some((HomeHit::Play, play, now));
            self.drag = HomeDrag::Pending { x0: x, y0: y };
            return true;
        }
        let w = self.widget_rect();
        if w.contains(x, y) {
            self.pressed = Some((HomeHit::Widget, w, now));
            self.drag = HomeDrag::Pending { x0: x, y0: y };
            return true;
        }
        if let Some(slot) = self.slot_hit(x, y) {
            self.pressed = Some((HomeHit::App(slot), self.icon_rect(slot), now));
            self.drag = HomeDrag::Pending { x0: x, y0: y };
            let route = self.app_at(slot);
            if route != Route::NowPlaying {
                host.set_prefetch(route);
            }
            return true;
        }
        false
    }

    fn touch_move(&mut self, _host: &mut Shell, x: i32, y: i32, _now: u64) {
        self.touch = (x, y);
        if let Some(l) = &mut self.lift {
            if l.settle.is_none() {
                l.rect.x = x - l.ox;
                l.rect.y = y - l.oy;
            }
            return;
        }
        if self.edit {
            return;
        }
        if let HomeDrag::Pending { x0, y0 } = self.drag {
            if (x - x0).abs() > TAP_SLOP || (y - y0).abs() > TAP_SLOP {
                self.pressed = None;
                self.drag = HomeDrag::None;
            }
        }
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        self.touch = (x, y);
        if let Some(lift) = self.lift {
            let (item, target, changed) = self.drop_lift(lift.item, lift.rect);
            self.lift = Some(Lift {
                item,
                rect: lift.rect,
                ox: lift.ox,
                oy: lift.oy,
                settle: Some((lift.rect, target, now)),
            });
            if changed {
                self.save_layout(host);
            }
            return;
        }
        if self.exit_on_up {
            self.exit_on_up = false;
            self.edit = false;
            return;
        }
        if let Some((hit, r, t0)) = self.pressed.take() {
            if matches!(self.drag, HomeDrag::Pending { .. })
                && r.contains(x, y)
                && now.saturating_sub(t0) < 600
            {
                match hit {
                    HomeHit::Widget => {
                        if host.playback.is_loaded() {
                            host.open_player(now);
                        } else {
                            host.launch(Route::Library, now);
                        }
                    }
                    HomeHit::Play => host.toggle_play(),
                    HomeHit::App(slot) => {
                        let route = self.app_at(slot);
                        // 播放器是盖在桌面上的抽屉，不是新开的页面。
                        if route == Route::NowPlaying {
                            host.open_player(now);
                        } else {
                            host.launch(route, now);
                        }
                    }
                }
            }
        }
        self.drag = HomeDrag::None;
    }

    fn touch_cancel(&mut self) {
        self.pressed = None;
        self.drag = HomeDrag::None;
        self.exit_on_up = false;
        if let Some(l) = self.lift {
            if l.settle.is_none() {
                let target = match l.item {
                    HomeHit::App(slot) => self.icon_rect(slot),
                    _ => self.widget_rect(),
                };
                self.lift = Some(Lift {
                    settle: Some((l.rect, target, 0)),
                    ..l
                });
            }
        }
    }

    fn tick(&mut self, host: &mut Shell, now: u64) {
        if let Some(mut l) = self.lift {
            if let Some((from, to, t0)) = l.settle {
                let el = now.saturating_sub(t0);
                if el >= SETTLE_MS {
                    self.lift = None;
                    return;
                }
                l.rect = lerp_rect(from, to, ease_out(el as i32 * 1024 / SETTLE_MS as i32));
                self.lift = Some(l);
            }
            return;
        }
        if self.edit {
            return;
        }
        if let Some((hit, _, t0)) = self.pressed {
            if now.saturating_sub(t0) >= LONG_PRESS_MS {
                self.begin_edit(host, now, hit);
            }
        }
    }

    fn animating(&self, _now: u64) -> bool {
        self.edit || self.lift.is_some()
    }

    fn status_tap(&mut self, _host: &mut Shell, _now: u64) -> bool {
        if self.edit {
            self.edit = false;
            self.lift = None;
        }
        true
    }

    fn on_theme_changed(&mut self) {
        self.bg = None;
    }
}

// ---- 桌面网格 --------------------------------------------------------------

/// 桌面上的四个 APP：(名称, 目的地)。顺序即 `order` 的取值域。
pub(crate) fn home_apps() -> [(&'static str, Route); 4] {
    [
        ("音乐", Route::Library),
        ("播放", Route::NowPlaying),
        ("时钟", Route::Clock),
        ("设置", Route::Settings),
    ]
}
