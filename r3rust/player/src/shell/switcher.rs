//! 最近应用只持有路由、窗口几何和可丢弃的缩略图。真正的页面和播放状态仍由原实例持有。
use crate::canvas::{Pixel, WindowPreview};
use super::*;
use super::backdrop::radius;

const LIMIT: usize = 6;
const STEP: i32 = 312;
const CW: i32 = 324;
const CH: i32 = 486;
const HOLD_MS: u64 = 110;
const HOLD_SLOP: i32 = 11;
const RELEASE_SLOP: i32 = 24;
const FULL: Rect = Rect {
    x: 0,
    y: 0,
    w: W,
    h: H,
};

#[derive(Clone, Copy)]
struct Pose {
    rect: Rect,
    alpha: i32,
    badge: i32,
    label: i32,
    grip: i32,
    // Icon (0) to app content (1024), independent of card visibility.
    reveal: i32,
}

impl Pose {
    fn window(rect: Rect) -> Self {
        Self {
            rect,
            alpha: 255,
            badge: 0,
            label: 0,
            grip: 255,
            reveal: 1024,
        }
    }
    fn hidden(mut self) -> Self {
        self.alpha = 0;
        self.badge = 0;
        self.label = 0;
        self.grip = 0;
        self
    }
    fn between(self, end: Self, p: i32) -> Self {
        Self {
            rect: lerp_rect(self.rect, end.rect, p),
            alpha: lerp(self.alpha, end.alpha, p),
            badge: lerp(self.badge, end.badge, p),
            label: lerp(self.label, end.label, p),
            grip: lerp(self.grip, end.grip, p),
            reveal: lerp(self.reveal, end.reveal, p),
        }
    }
}

struct Card {
    route: Route,
    from: Route,
    link: Option<(Route, Route)>,
    thumb: WindowPreview,
    pose: Pose,
    start: Pose,
    end: Pose,
}

impl Card {
    fn new(route: Route) -> Self {
        let pose = Pose::window(FULL).hidden();
        Self {
            route,
            from: Route::Home,
            link: None,
            thumb: WindowPreview::default(),
            pose,
            start: pose,
            end: pose,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Deck,
    Home,
    App(Route),
}

// 松手后按实际经过时间求位置。三次 Hermite 曲线保留起速，落在卡片中心时速度归零。
// 只在横向浏览使用，避免跨多卡时按固定弹簧刚度加速、越过目标再反向。
#[derive(Clone, Copy)]
struct DeckGlide {
    from: i32,
    to: i32,
    tangent: i32,
    start: u64,
    duration: u64,
    settled: bool,
}

impl DeckGlide {
    fn new(from: i32, to: i32, speed: i32, now: u64) -> Self {
        let span = (to - from).abs();
        let duration = (170 + span * 2 / 5).min(480);
        // 斜率是归一化时间上的位移。向目标运动时限制在三倍行程内，
        // 反向吸附时只让余速多带出一小段，再由 layout 施加越界阻尼。
        let initial = speed * duration / 16;
        let limit = if initial.signum() == (to - from).signum() { 3 * span } else { span.min(96) };
        Self {
            from, to, tangent: initial.clamp(-limit, limit),
            start: now, duration: duration as u64, settled: from == to,
        }
    }
    fn target(&self) -> i32 { self.to }
    fn done(&self) -> bool { self.settled }
    fn advance(&mut self, now: u64) -> i32 {
        let t = now.saturating_sub(self.start).min(self.duration) as i64;
        if self.settled || t == self.duration as i64 {
            self.settled = true;
            return self.target();
        }
        let d = self.duration as i64;
        let offset = t * (self.tangent as i64 * (d - t) * (d - t)
            + (self.to - self.from) as i64 * t * (3 * d - 2 * t));
        let scale = d * d * d;
        let p = self.from + ((offset + offset.signum() * (scale / 2)) / scale) as i32;
        self.settled = p == self.to;
        p
    }
}

#[derive(Default)]
pub(super) struct Switcher {
    // 从旧到新。点卡恢复完成后置前，底边快切仍保序，允许反向切回。
    cards: Vec<Card>,
    leaving: Option<Card>,
    transition: Option<(Tween, Goal)>,
    // A drag can begin before the deck settles. Blend from the last
    // displayed poses to the moving layout without dropping the contact.
    handoff: Option<(Tween, i32, i32, bool)>,
    spring: Option<DeckGlide>,
    deck: bool,
    pulling: bool,
    position: i32,
    anchor: i32,
    hit: Option<usize>,
    vertical: Option<bool>,
    current: usize,
    pause: Option<(i32, i32, u64)>,
    deep: bool,
    distance: i32,
    carry: i32,
    opening: Option<Surface>,
    slot: Option<Rect>,
    blur: i32,
    start_blur: i32,
    capture: Option<Route>,
    full: Option<Route>,
    pending_preview: Option<Route>,
    empty_scale: i32,
    rebound: Option<Tween>,
}

fn rubber(d: i32) -> i32 {
    96 * d / (d.abs() + 168)
}
fn shrink(d: i32) -> i32 {
    650 * d / (d + 81)
}

fn stacked(delta: i32, shift: i32) -> Pose {
    // 左侧按层叠放，右侧露出 120px。中心与手势位移连续，阻尼只作用于整叠。
    let depth = (-delta).clamp(0, STEP * 4);
    let w = CW - depth * 20 / STEP;
    let x = if delta < 0 {
        78 - depth * 42 / STEP
    } else {
        78 + delta * 282 / STEP
    };
    Pose {
        rect: Rect {
            x: x + shift,
            y: 130 + (CW - w) * 3 / 4,
            w,
            h: w * 3 / 2,
        },
        alpha: 255,
        badge: 255,
        label: 255 - (delta.abs() * 510 / STEP).min(255),
        grip: 0,
        reveal: 1024,
    }
}

impl Switcher {
    pub(super) fn active(&self) -> bool {
        self.deck || self.pulling || self.animating()
    }
    pub(super) fn animating(&self) -> bool {
        self.transition.is_some() || self.spring.is_some() || self.rebound.is_some()
            || self.handoff.is_some()
    }
    fn max(&self) -> i32 {
        self.cards.len().saturating_sub(1) as i32 * STEP
    }
    fn layout(&mut self, animate: bool) {
        let p = self.position.clamp(0, self.max());
        let shift = rubber(p - self.position);
        for (i, c) in self.cards.iter_mut().enumerate() {
            let pose = stacked(i as i32 * STEP - p, shift);
            if animate {
                c.end = pose
            } else {
                c.pose = pose
            }
        }
    }
    fn transition(&mut self, goal: Goal, now: u64, dur: u64) {
        self.handoff = None;
        self.start_blur = self.blur;
        if let Some(c) = &mut self.leaving { c.start = c.pose; }
        for c in &mut self.cards {
            c.start = c.pose;
        }
        self.pulling = false;
        self.pause = None;
        self.spring = None;
        self.transition = Some((
            Tween {
                from: 0,
                to: 1024,
                t0: now,
                dur,
                curve: ease_out,
            },
            goal,
        ));
    }
    fn exit(&mut self, goal: Goal, rect: Option<Rect>, now: u64) {
        if goal == Goal::Home { self.slot = rect.filter(|&r| backdrop::tile(r)); }
        for (i, c) in self.cards.iter_mut().enumerate() {
            c.end = c.pose.hidden();
            if goal == Goal::App(c.route) {
                c.end = Pose::window(FULL);
            } else if let Goal::App(r) = goal {
                if !self.deck && c.pose.alpha > 0 {
                    c.end.rect = Rect {
                        x: if i < self.current
                            || self.current == i && c.route != r && c.pose.rect.x < 0
                        {
                            -W - 18
                        } else {
                            W + 18
                        },
                        ..FULL
                    };
                }
            } else if i == self.current && rect.is_some() {
                c.end.rect = rect.unwrap();
                if self.slot.is_some() {
                    c.end.alpha = 255;
                    c.end.reveal = 0;
                }
            } else {
                // A cancelled Home pull returns to the left edge as well.
                c.end.rect.x = if i <= self.current { -c.pose.rect.w-18 } else { W+18 };
            }
        }
        self.transition(goal, now, if rect.is_some() { 420 } else { 280 });
    }
    pub(super) fn remember(
        &mut self,
        route: Route,
        from: Route,
        link: Option<(Route, Route)>,
        front: bool,
    ) {
        if route == Route::Home {
            return;
        }
        let idx = self.cards.iter().position(|c| c.route == route);
        let i = if let Some(i) = idx.filter(|_| !front) {
            i
        } else {
            let card = idx
                .map(|i| self.cards.remove(i))
                .unwrap_or_else(|| Card::new(route));
            if self.cards.len() == LIMIT {
                self.cards.remove(0);
            }
            self.cards.push(card);
            self.cards.len() - 1
        };
        self.cards[i].from = from;
        self.cards[i].link = link;
        self.current = i;
    }
    pub(super) fn thumbnail_usage(&self) -> (usize, usize) {
        self.cards.iter().chain(self.leaving.iter())
            .filter(|c| c.thumb.bytes() > 0)
            .fold((0, 0), |(count, bytes), c|
                (count + 1, bytes + c.thumb.bytes()))
    }

    // Keep the common quick-switch pair ready for direct blits. Pack
    // distant rows losslessly instead of discarding every other pixel.
    fn compact_distant(&mut self, current: usize) {
        let other = if current > 0 { current - 1 } else { 1 };
        for (i, card) in self.cards.iter_mut().enumerate() {
            if i != current && i != other {
                card.thumb.compact();
            }
        }
    }

    // Settings mostly contains flat fills. Pack its preview after the return
    // to Home so that re-opening the live settings page has room for its
    // slide buffer. Keep cover-heavy previews on the direct blit path.
    pub(super) fn compact_settings(&mut self) {
        if !self.active() {
            if let Some(card) = self.cards.iter_mut().find(|c| c.route == Route::Settings) {
                card.thumb.compact();
            }
        }
    }

    pub(super) fn trim(&mut self) {
        for c in &mut self.cards {
            c.thumb = WindowPreview::default();
        }
    }

    // A low sample can coincide with restoring the very card we are about
    // to show again. Compact oldest first, then evict only the excess.
    pub(super) fn trim_pressure(&mut self, kb: u64) -> usize {
        if kb >= 9 * 1024 { return 0; }
        let before = self.thumbnail_usage().1;
        if kb < 7 * 1024 {
            self.trim();
            return before;
        }
        let full = (CW * CH) as usize * crate::canvas::PIXEL_BYTES;
        let budget = if kb >= 8 * 1024 { full * 5 / 2 } else { full * 3 / 2 };
        let mut bytes = before;
        for card in &mut self.cards {
            if bytes <= budget { break; }
            let old = card.thumb.bytes();
            card.thumb.compact();
            bytes = bytes - old + card.thumb.bytes();
        }
        let live = self.active().then_some(self.current);
        for (i, card) in self.cards.iter_mut().enumerate() {
            if bytes <= budget { break; }
            if Some(i) == live { continue; }
            bytes -= card.thumb.bytes();
            card.thumb = WindowPreview::default();
        }
        before - bytes
    }

    pub(super) fn reset(&mut self) {
        let cards = std::mem::take(&mut self.cards);
        *self = Self {
            cards,
            ..Self::default()
        };
    }
    pub(super) fn over_wallpaper(&self) -> bool {
        self.active() && !self.cards.iter().any(|c| {
            let r = c.pose.rect;
            c.pose.alpha == 255 && r.y < STATUS_H/2 && r.x < 40 && r.x+r.w > W-40
        })
    }
    pub(super) fn fixed_grip(&self) -> bool {
        !self.active() || self.cards.is_empty() && self.leaving.is_none()
    }
    fn start_pull(&mut self, route: Route, opening: Option<Surface>) {
        self.pulling = true;
        self.opening = opening;
        self.slot = opening.map(|s| s.rect).filter(|&r| backdrop::tile(r));
        self.deep = false;
        self.pause = None;
        self.distance = 0;
        self.carry = 0;
        if route == Route::Home {
            self.current = self.cards.len().saturating_sub(1);
            if self.rebound.take().is_some() {
                self.carry = 81 * self.empty_scale / (650 - self.empty_scale).max(1);
            }
        } else {
            self.capture = Some(route);
        }
    }
    fn follow(&mut self, home: bool, dx: i32, dy: i32, now: u64) {
        let d = (self.carry - dy).max(0);
        self.distance = d;
        if self.cards.is_empty() {
            self.empty_scale = shrink(d);
            return;
        }
        if d >= 288 {
            self.deep = true;
        }
        if d < 222 {
            self.deep = false;
        }
        // Anchor a pause to a point, not the previous report. Otherwise a
        // slow drag accumulates as a hold, or lift-off jitter erases a hold.
        let settled = self.pause.is_some_and(|(_, y, t)| {
            now.saturating_sub(t) >= HOLD_MS && (d - y).abs() <= RELEASE_SLOP
        });
        if self.deep || d < 60 {
            self.pause = None;
        } else if !settled && self.pause.is_none_or(|(x, y, _)| {
            (dx - x).abs().max((d - y).abs()) > HOLD_SLOP
        }) {
            self.pause = (d >= 72 && dx.abs() <= d).then_some((dx, d, now));
        }
        let w = if home {
            W - 156 * d.min(222) / 222
        } else {
            W - d.min(288) - 68 * (d - 288).max(0) / (d - 288).max(0).saturating_add(72)
        };
        let height = w * 3 / 2;
        let x = if home {
            -(w + 18) + (w + 18 + (W - w) / 2) * d.min(222) / 222
        } else if (self.current == 0 && dx > 0) || (self.current + 1 == self.cards.len() && dx < 0)
        {
            rubber(dx)
        } else {
            dx
        };
        // A vertical lift creates margins on both sides. Those margins must
        // not expose a neighbour before horizontal intent or a committed deck.
        let side = ((dx.abs() - (12 + d / 5).min(48)) * 255 / 52).clamp(0,255);
        let take = (d + dx.abs()).min(160) * 1024 / 160;
        self.blur = if home { (d * 255 / 150).min(255) }
            else { (80 + (d + dx.abs()) * 175 / 132).min(255) };
        if let Some(s) = self.opening {
            self.blur = lerp(backdrop::blur(s.p),255,take);
        }
        for (i, c) in self.cards.iter_mut().enumerate() {
            let delta = i as i32 - self.current as i32;
            let rect = Rect {
                x: x + delta * (w + 18) + if home { 0 } else { (W - w) / 2 },
                y: if home {
                    130 * d.min(222) / 222
                } else {
                    H - d - height
                },
                w,
                h: height,
            };
            c.pose = Pose::window(rect);
            if delta == 0 {
                if let Some(s) = self.opening {
                    c.pose.rect = lerp_rect(s.window(),rect,take);
                    c.pose.reveal = lerp(s.p.clamp(0,1024),1024,take);
                }
            } else {
                c.pose.alpha = if home || delta * dx >= 0 {
                    0
                } else {
                    side.min(((288 - d) * 255 / 100).clamp(0, 255))
                };
                c.pose.grip = ((110 - d) * 255 / 80).clamp(0, 255);
            }
        }
    }
    fn rebound(&mut self, now: u64) {
        self.pulling = false;
        self.rebound = Some(Tween {
            from: self.empty_scale,
            to: 0,
            t0: now,
            dur: 300,
            curve: ease_out,
        });
    }
    fn grab(&mut self, x: i32, y: i32) {
        self.spring = None;
        self.anchor = self.position;
        self.vertical = None;
        self.hit = self.cards.iter().rposition(|c| c.pose.alpha > 0 && c.pose.rect.contains(x, y));
    }
    fn blend_grab(&mut self, now: u64) {
        let Some((t, dx, dy, bottom)) = self.handoff else { return };
        self.blur = 255;
        self.layout(false);
        self.browse(dx, dy, bottom);
        if t.done(now) {
            self.handoff = None;
            self.leaving = None;
            return;
        }
        let p = t.value(now);
        if let Some(c) = &mut self.leaving { c.pose = c.start.between(c.end, p); }
        self.blur = lerp(self.start_blur, self.blur, p);
        for c in &mut self.cards { c.pose = c.start.between(c.pose, p); }
    }
    fn browse(&mut self, dx: i32, dy: i32, bottom: bool) {
        if bottom {
            // Recompute from the resting deck so reversing the drag is exact.
            self.layout(false);
            let lift = (-dy).clamp(0, 180);
            let centre = (self.position.clamp(0,self.max()) + STEP/2)/STEP;
            self.blur = 255 - lift/2;
            for (i,card) in self.cards.iter_mut().enumerate() {
                let p = &mut card.pose;
                let side = (i as i32-centre).signum();
                let inset = lift/5;
                p.rect.x += inset + side*lift;
                p.rect.y -= lift/3;
                p.rect.w -= inset*2;
                p.rect.h -= inset*3;
                p.badge = (255 - lift*2).max(0);
                p.label = p.label.min(p.badge);
            }
            return;
        }
        if self.vertical.is_none() && dx.abs().max(dy.abs()) > 8 {
            self.vertical = Some(dy.abs() > dx.abs());
        }
        match self.vertical {
            Some(false) => {
                self.position = self.anchor - dx;
                self.layout(false);
            }
            Some(true) => {
                if let Some(i) = self.hit {
                    self.layout(false);
                    let c = &mut self.cards[i];
                    let y = if dy > 0 { rubber(dy) } else { dy };
                    c.pose.rect.y += y;
                    c.pose.label = c.pose.label.min((255 + y * 2).max(0));
                }
            }
            _ => {}
        }
    }
    fn snap(&mut self, vx: i32, now: u64) {
        // 输入为手指 px/16ms，卡片序号向反方向增长。抑制抬手抖动和异常高速样本。
        let travel = self.position - self.anchor;
        let speed = if travel.abs() < 24 || (-5..=5).contains(&vx) {
            0
        } else {
            -vx.clamp(-52, 52)
        };
        let max = self.max();
        let target = if self.position < 0 || self.position > max {
            // 越界后先让端点归中，即使刚刚回拉也不跳去另一张卡。
            self.position.clamp(0, max)
        } else {
            // 轻滑就近吸附，快甩延长惯性投影，允许一次越过多张卡。
            let horizon = 100 + (speed.abs() * 4).min(144);
            let projected = (self.position + speed * horizon / 16).clamp(0, max);
            let dir = if speed == 0 { travel } else { speed };
            let nearest = |x: i32| (x + STEP / 2 - i32::from(dir < 0)) / STEP * STEP;
            let target = nearest(projected);
            let origin = nearest(self.anchor.clamp(0, max));
            if target == origin && speed.abs() >= 11 && travel.signum() == speed.signum() {
                (origin + speed.signum() * STEP).clamp(0, max)
            } else {
                target
            }
        };
        self.spring = (target != self.position).then(|| DeckGlide::new(self.position, target, speed, now));
    }
    // Report only a dismissal committed by this UP. The departing card may
    // still be on screen when the next gesture takes over.
    fn release_deck(&mut self, bottom: bool, dy: i32, vx: i32, vy: i32, now: u64) -> Option<Route> {
        if bottom {
            if self.blur < 255 {
                self.restore_deck(now);
            } else {
                self.snap(0, now);
            }
            return None;
        }
        let mut dismissed = None;
        match self.vertical {
            Some(false) => self.snap(vx, now),
            None => {
                if let Some(i) = self.hit {
                    self.exit(Goal::App(self.cards[i].route), None, now);
                }
            }
            Some(true) => {
                if let Some(i) = self
                    .hit
                    .filter(|_| dy < -36 && vy <= 3 && -dy - vy * 110 / 16 >= 135)
                {
                    let mut gone = self.cards.remove(i);
                    dismissed = Some(gone.route);
                    gone.start = gone.pose;
                    gone.end = gone.pose.hidden();
                    gone.end.rect.y = -CH - 50;
                    self.leaving = Some(gone);
                    if self.position > i as i32 * STEP {
                        self.position -= STEP
                    }
                }
                self.restore_deck(now);
            }
        }
        dismissed
    }
    fn restore_deck(&mut self, now: u64) {
        self.position = ((self.position + STEP / 2) / STEP * STEP).clamp(0, self.max());
        self.layout(true);
        self.transition(
            if self.cards.is_empty() {
                Goal::Home
            } else {
                Goal::Deck
            },
            now,
            300,
        );
    }
}

impl Shell {
    pub(super) fn recent_contains(&self, r: Route) -> bool {
        self.switcher.cards.iter().any(|c| c.route == r)
    }
    fn dismiss_recent(&mut self, route: Route) {
        if route == Route::NowPlaying {
            self.stop_from_player_card();
        }
        // A drawer or linked settings page may outlive its origin. Returning
        // from it must not silently recreate a card the user just removed.
        let unlink = |link: &mut Option<(Route, Route)>| {
            if route == Route::NowPlaying {
                *link = None;
            } else if let Some((_, origin)) = link {
                if *origin == route { *origin = Route::Home; }
            }
        };
        for card in &mut self.switcher.cards {
            if card.from == route { card.from = Route::Home; }
            unlink(&mut card.link);
        }
        // A power overlay can reset the deck before finish_switch copies
        // the surviving card back to the active navigation state.
        unlink(&mut self.player_link);
        if self.modal_from == route { self.modal_from = Route::Home; }
        if self.route == route {
            self.route = Route::Home;
            self.modal_p = 0;
            self.player_link = None;
            self.parent_frame = None;
        }
        self.retire_app(route);
    }

    pub(super) fn reclaim_inactive_apps(&mut self, critical: bool) {
        let newest = self.switcher.cards.last().map(|c| c.route);
        for r in APP_ROUTES {
            if r == Route::Home || r == self.route || !self.resident(r)
                || (!critical && Some(r) == newest)
                || (self.route == Route::NowPlaying && r == self.modal_from)
                || self.player_link.is_some_and(|(_, origin)| r == Route::NowPlaying || r == origin)
                || (r == Route::Settings && self.with_live_app(r, |a, _| a.depth()) != Some(0))
            { continue; }
            self.retire_app(r);
        }
        self.collect_retired();
    }
    pub(super) fn player_can_collapse(&self) -> bool {
        self.modal_from != Route::Home
    }
    pub(super) fn record_current(&mut self, front: bool) {
        self.switcher
            .remember(self.route, self.modal_from, self.player_link, front);
    }
    pub(super) fn start_pull(&mut self, opening: Option<Surface>) {
        self.cancel_app_touch();
        self.prefetch = None;
        self.pressed = None;
        self.edge = Edge::None;
        self.record_current(false);
        self.switcher.start_pull(self.route, opening);
        self.drag = Drag::Window;
    }
    pub(super) fn switch_down(&mut self, x: i32, y: i32) -> bool {
        if let Some((_, goal)) = self.switcher.transition {
            if goal == Goal::Deck {
                // Hit test the actual visible card, not its future slot.
                let s = &mut self.switcher;
                s.transition = None;
                if let Some(c) = &mut s.leaving { c.start = c.pose; }
                s.deck = true;
                s.start_blur = s.blur;
                for c in &mut s.cards { c.start = c.pose; }
                s.handoff = Some((Tween { from: 0, to: 1024, t0: self.now, dur: 110,
                    curve: ease_out }, 0, 0, y >= H - 44));
            } else {
                // Landing on Home or an app is already committed. Route this
                // very DOWN to it, including fast switches and bottom swipes.
                self.finish_switch(goal);
                return false;
            }
        }
        if self.switcher.deck {
            self.switcher.grab(x, y);
            self.drag = Drag::Window;
            return true;
        }
        if self.switcher.rebound.is_some() && y < H - 44 {
            self.switcher.reset();
        }
        false
    }
    pub(super) fn switch_move(&mut self, dx: i32, dy: i32, now: u64) {
        if let Some((_, x, y, _)) = &mut self.switcher.handoff {
            *x = dx;
            *y = dy;
            self.switcher.blend_grab(now);
        } else if self.switcher.deck {
            self.switcher.browse(dx, dy, self.ty0 >= H - 44)
        } else {
            self.switcher.follow(self.route == Route::Home, dx, dy, now)
        }
    }
    pub(super) fn cancel_switch(&mut self, now: u64) {
        let s = &mut self.switcher;
        if s.deck {
            s.restore_deck(now)
        } else if s.cards.is_empty() {
            s.rebound(now)
        } else {
            s.exit(
                if self.route == Route::Home {
                    Goal::Home
                } else {
                    Goal::App(self.route)
                },
                None,
                now,
            )
        }
    }
    fn return_to_desktop(&mut self, now: u64) {
        let s = &mut self.switcher;
        if s.cards.is_empty() { return; }
        if s.deck {
            // The centred window lands without changing recency or launching it.
            s.current = ((s.position.clamp(0,s.max()) + STEP/2) / STEP) as usize;
        }
        let route = s.cards[s.current].route;
        let slot = self.with_app(Route::Home, |a,_| a.home_slot(route)).flatten()
            .unwrap_or(Rect{x:212,y:188,w:56,h:56});
        self.switcher.exit(Goal::Home,Some(slot),now);
    }
    pub(super) fn switch_up(&mut self, dx: i32, dy: i32, now: u64) {
        let (vx, vy) = (self.gvx, self.gvy);
        let home = self.route == Route::Home;
        let s = &mut self.switcher;
        if s.deck {
            let bottom = self.ty0 >= H - 44;
            if s.handoff.take().is_some() && (bottom || s.vertical == Some(false)) {
                // The contact ended before the handoff did. Settle from
                // exactly what was presented, even for a very short flick.
                if !bottom {
                    s.snap(vx, now);
                    if let Some(glide) = s.spring.take() { s.position = glide.target(); }
                    s.restore_deck(now);
                    return;
                }
                if dy >= -36 { s.restore_deck(now); return; }
            }
            if (bottom && dy < -36) || (!bottom && s.vertical.is_none() && s.hit.is_none()) {
                self.return_to_desktop(now);
            } else if let Some(route) = s.release_deck(bottom, dy, vx, vy, now) {
                self.dismiss_recent(route);
            }
            return;
        }
        if s.cards.is_empty() {
            s.rebound(now);
            return;
        }
        let d = s.distance;
        // UP may follow a silent interval, or carry a final MOVE in the
        // same evdev report. Require actual dwell even if velocity is zero.
        let held = s.pause.is_some_and(|(_, _, t)| {
            let dwell = now.saturating_sub(t);
            dwell >= HOLD_MS ||
                (dwell >= 60 && d >= 96 && dx.abs() < d && (-7..=7).contains(&vy))
        });
        if held || home && d >= 150 && !s.deep {
            let i = if home {
                s.current
            } else {
                s.current.saturating_sub(1)
            };
            s.position = i as i32 * STEP;
            s.layout(true);
            s.transition(Goal::Deck, now, 340);
        } else if home {
            s.exit(Goal::Home, None, now)
        } else if d < 140
            && dx.abs() > 36
            && dx.abs() > d
            && (dx + vx * 100 / 16).abs() >= 135
            && dx.signum() == (dx + vx * 100 / 16).signum()
        {
            let i = (s.current as i32 - dx.signum()).clamp(0, s.cards.len() as i32 - 1) as usize;
            s.exit(Goal::App(s.cards[i].route), None, now)
        } else if d >= 36 && (s.deep || d - vy * 110 / 16 >= 110) && vy < 6 {
            self.return_to_desktop(now);
        } else {
            s.exit(Goal::App(self.route), None, now)
        }
    }
    pub(super) fn tick_switcher(&mut self, now: u64) {
        let s = &mut self.switcher;
        s.blend_grab(now);
        if let Some(t) = s.rebound {
            s.empty_scale = t.value(now);
            if t.done(now) {
                s.reset();
            }
        }
        if let Some(a) = &mut s.spring {
            s.position = a.advance(now);
            if a.done() {
                s.spring = None;
            }
            s.layout(false);
        }
        let Some((t, goal)) = s.transition else {
            return;
        };
        let p = t.value(now);
        let home = goal == Goal::Home;
        s.blur = if home {
            lerp(s.start_blur, 0, p*p/1024)
        } else {
            lerp(s.start_blur, 255, p)
        };
        for (i,c) in s.cards.iter_mut().enumerate() {
            let retreat = (p*2).min(1024);
            c.pose = c.start.between(c.end, if home && i != s.current { retreat } else { p });
            if home && i == s.current {
                c.pose.badge = lerp(c.start.badge,0,retreat);
                c.pose.label = lerp(c.start.label,0,retreat);
                if let Some(slot)=s.slot {
                    c.pose.rect=backdrop::shape(slot,c.start.rect,1024-p);
                }
            }
        }
        if let Some(c) = &mut s.leaving {
            c.pose = c.start.between(c.end,p);
        }
        if !t.done(now) {
            return;
        }
        self.finish_switch(goal);
    }

    fn finish_switch(&mut self, goal: Goal) {
        // A second press may commit the transition before the next draw.
        self.finish_preview();
        let s = &mut self.switcher;
        s.transition = None;
        s.leaving = None;
        if goal == Goal::Deck {
            s.deck = true;
            return;
        }
        if let Goal::App(r) = goal {
            if let Some(c) = s.cards.iter().find(|c| c.route == r) {
                self.route = r;
                self.modal_from = c.from;
                self.player_link = c.link;
                if s.deck {
                    s.remember(r, self.modal_from, self.player_link, true);
                }
            }
        } else {
            if !s.deck {
                s.remember(self.route, self.modal_from, self.player_link, true);
            }
            self.route = Route::Home;
            self.player_link = None;
        }
        self.modal_p = if self.route == Route::NowPlaying {
            1024
        } else {
            0
        };
        self.modal_anim = None;
        self.parent_frame = None;
        s.reset();
        self.return_window();
    }
}

// At most 6.5% contraction, so there are at most 32 runs of contiguous
// source columns. Write framebuffer pixels once and in order. In particular
// never read back a partially written row from uncached display memory.
fn shrink_desktop(c: &mut Canvas, src: &[Pixel], wall: &[Pixel], strip: &[Pixel], w: usize, h: usize) {
    let (width, height) = (W as usize, H as usize);
    let (left, top) = ((width - w) / 2, (height - h) / 2);
    let mut runs = [(0, 0, 0); 33];
    let mut n = 0;
    let mut start = 0;
    for x in 0..w {
        let sx = (x * width + width / 2) / w;
        if sx != x + n {
            runs[n] = (start, x, start + n);
            start = x;
            n += 1;
        }
    }
    runs[n] = (start, w, start + n);
    let mut solid_src = [0; W as usize];
    let mut solid_dst = [0; W as usize];
    for y in 0..height {
        let dst = &mut c.buf[y*c.stride..][..width];
        let bg = if wall.is_empty() {
            solid_dst.fill(strip[y]);
            &solid_dst[..]
        } else { &wall[y*width..][..width] };
        if y < top || y >= top + h {
            dst.copy_from_slice(bg);
            continue;
        }
        let sy = ((y - top) * height + height / 2) / h;
        let original = if wall.is_empty() {
            solid_src.fill(strip[sy]);
            &solid_src[..]
        } else { &wall[sy*width..][..width] };
        let row = &src[sy*width..][..width];
        dst[..left].copy_from_slice(&bg[..left]);
        for &(a,b,x) in &runs[..=n] {
            let len = b - a;
            let out = &mut dst[left+a..left+b];
            let moved = &row[x..x+len];
            let before = &original[x..x+len];
            let behind = &bg[left+a..left+b];
            for (((d, &pixel), &old), &new) in out.iter_mut().zip(moved).zip(before).zip(behind) {
                *d = if pixel == old { new } else { pixel };
            }
        }
        dst[left+w..].copy_from_slice(&bg[left+w..]);
    }
}

fn identity(r: Route) -> (u8, &'static str) {
    match r {
        Route::Library => (1, "音乐"),
        Route::Books => (2, "听书"),
        Route::Clock => (3, "时钟"),
        Route::Settings => (4, "设置"),
        Route::Files => (5, "文件管理"),
        Route::NowPlaying => (10, "正在播放"),
        Route::Connect => (4, "连接"),
        Route::Battery => (4, "电池"),
        Route::Storage => (5, "存储"),
        Route::About => (4, "关于本机"),
        Route::Home => (1, "主屏幕"),
    }
}

impl Shell {
    pub(super) fn window_grip(&self, c: &mut Canvas, r: Rect, alpha: i32) {
        if alpha <= 0 {
            return;
        }
        let w = PILL_W * r.w / W;
        let h = (PILL_H * r.w / W).max(2);
        c.rrect_alpha(
            r.x + (r.w - w) / 2,
            r.y + r.h - 9 * r.w / W - h,
            w,
            h,
            h / 2,
            self.th.text,
            (alpha * 150 / 255) as u32,
        );
    }

    // Physical captures include the status and grip. Patch the same rows as
    // clear_frozen_chrome in place, then restore the exact pixels and LRU slot.
    pub(super) fn return_window(&mut self) {
        let Some((route, index)) = self.window_loan.take() else { return };
        if self.snap_route != Some(route) { return; }
        self.snap_route = None;
        let Some(mut frame) = self.snap.take() else { return };
        // Invalidated during the loan (e.g. hardware favourite shortcut).
        if self.window_strips.is_empty() { return; }
        let (head, pill) = Self::chrome_strips();
        let (status, grip) = self.window_strips.split_at(head);
        frame[..head].copy_from_slice(status);
        for (row, strip) in grip.chunks_exact(PILL_W as usize).enumerate() {
            let start = pill + row * W as usize;
            frame[start..start+strip.len()].copy_from_slice(strip);
        }
        self.last_frames.insert(index.min(self.last_frames.len()), (route, frame.into()));
    }

    fn chrome_strips() -> (usize, usize) {
        (((STATUS_H - 4) * W) as usize, ((HOME_PILL_Y - 3) * W + (W - PILL_W) / 2) as usize)
    }

    pub(super) fn prepare_window(&mut self, r: Route, font: &mut Text) {
        self.return_window();
        if let Some(index) = self.last_frames.iter().position(|(route, _)| *route == r) {
            let (_, mut saved) = self.last_frames.remove(index);
            saved.restore();
            let mut buf = saved.into_raw().unwrap();
            let (head, pill) = Self::chrome_strips();
            let w = W as usize;
            let strips = &mut self.window_strips;
            strips.clear();
            strips.reserve(head + (PILL_W * PILL_H) as usize);
            strips.extend_from_slice(&buf[..head]);
            for dst in (0..head).step_by(w) {
                buf.copy_within(head..head + w, dst);
            }
            for y in 0..PILL_H as usize {
                let dst = pill + y * w;
                strips.extend_from_slice(&buf[dst..dst + PILL_W as usize]);
                buf.copy_within(pill-w..pill-w + PILL_W as usize, dst);
            }
            self.window_loan = Some((r, index));
            self.snap = Some(buf);
            self.snap_route = Some(r);
        } else {
            self.render_snapshot(r, font);
        }
    }

    fn capture_card(&mut self, r: Route, font: &mut Text) {
        // A bottom gesture can interrupt launch between two frames. Keep
        // the same clean page in that case, not a newly rendered instance.
        if self.switcher.opening.is_none() || self.snap_route != Some(r) || self.snap.is_none() {
            self.prepare_window(r, font);
        }
        self.switcher.full = Some(r);
        self.switcher.pending_preview = Some(r);
        self.switcher.compact_distant(self.switcher.current);
    }

    pub(super) fn finish_preview(&mut self) {
        let Some(r) = self.switcher.pending_preview.take() else { return };
        let kb = self.mem_available_kb.unwrap_or(u64::MAX);
        if kb < 7 * 1024 {
            self.switcher.trim();
            return;
        }
        if let Some(card) = self.switcher.cards.iter_mut().find(|c| c.route == r) {
            if self.snap_route != Some(r) || self.snap.is_none()
                || (kb < 8 * 1024 && card.thumb.bytes() < (CW * CH) as usize * crate::canvas::PIXEL_BYTES)
            {
                // Draw the live window from snap. Do not retain stale content.
                card.thumb = WindowPreview::default();
            } else if let Some(frame) = &self.snap {
                card.thumb.capture(frame, CW, CH);
            }
        }
        self.switcher.trim_pressure(kb);
    }
    fn draw_card(&self, c: &mut Canvas, f: &mut Text, card: &Card, second: i32, front: Option<Rect>) {
        let mut p = card.pose;
        let r = p.rect;
        if p.alpha <= 0 || r.x >= W || r.x + r.w <= 0 || r.y + r.h <= 0 {
            return;
        }
        let (id, name) = identity(card.route);
        let radius = backdrop::window_radius(r.w, if self.switcher.slot.is_some() {
            backdrop::content(p.reveal)
        } else { 255 });
        if p.badge > 0 {
            // Draw only the exposed shadow, never blend the entire covered centre.
            c.rrect_alpha(
                r.x + radius,
                r.y + r.h,
                r.w - 2 * radius,
                4,
                2,
                0,
                (p.badge / 5) as u32,
            );
            // Neighbours expose a 42 px strip. Keep their native 34 px
            // icon in that strip independently of the title cross-fade.
            apps::icons::timed_tile(
                c,
                id,
                r.x + 23,
                r.y - 27,
                (p.badge * 34 / 255).max(1),
                &self.device.time,
                self.prefs.get("glass"),
                second,
            );
            if p.label > 0 {
                f.draw(c, r.x + 52, r.y - 19, name, 23., crate::canvas::WHITE, p.label as u32);
            }
        }
        let tile = self.switcher.slot.filter(|_| p.reveal < 420);
        if p.reveal < 420 {
            if tile.is_some() {
                p.alpha = p.alpha.min(backdrop::content(p.reveal));
            } else {
                p.alpha = p.alpha.min(p.reveal * 255 / 300);
            }
            if p.alpha == 0 {
                if let Some(slot) = tile { self.draw_tile(c, slot, r, radius); }
                return;
            }
        }
        let cached = card.thumb.bytes() != 0;
        // For deep pulls use the prefiltered image as a mip level. Near
        // full screen keep a single pass from the original 480 × 720.
        let use_preview = cached && ((r.w == CW && r.h == CH) || r.w < W / 2);
        let full = !use_preview && self.switcher.full == Some(card.route)
            && self.snap_route == Some(card.route);
        let frame = self.snap.as_ref().filter(|_| full);
        if let Some((slot, home)) = tile.zip(self.home_snap.as_deref()).filter(|_| frame.is_some() || cached) {
            let origin = (slot.x as usize, slot.y as usize);
            let dst = (r.x, r.y, r.w, r.h);
            if let Some(frame) = frame {
                c.blit_app_over_tile(frame, home, origin, slot.w as usize, dst, radius, p.alpha as u32);
            } else {
                card.thumb.draw_over_tile(c, home, origin, slot.w as usize, dst, radius, p.alpha as u32);
            }
        } else if frame.is_some() || cached {
            let paint = |dst: &mut Canvas| {
                if let Some(frame) = frame {
                    dst.blit_app(frame, (r.x,r.y,r.w,r.h), radius, p.alpha as u32);
                } else {
                    card.thumb.draw(dst, r.x, r.y, r.w, r.h, radius, p.alpha as u32);
                }
            };
            if let Some(n) = front {
                c.behind_window((n.x, n.y, n.w, n.h), backdrop::radius(n.w), paint);
            } else {
                paint(c);
            }
        } else {
            if let Some(slot) = tile { self.draw_tile(c, slot, r, radius); }
            if p.alpha == 255 {
                c.rrect(r.x, r.y, r.w, r.h, radius, self.th.bg);
            } else {
                c.rrect_alpha(r.x, r.y, r.w, r.h, radius, self.th.bg, p.alpha as u32);
            }
            if p.alpha > 100 {
                apps::icons::timed_tile(
                    c,
                    id,
                    r.x + r.w / 2,
                    r.y + r.h / 2,
                    68,
                    &self.device.time,
                    self.prefs.get("glass"),
                    second,
                );
                f.draw_center(
                    c,
                    r.x,
                    r.x + r.w,
                    r.y + r.h / 2 + 70,
                    name,
                    25.,
                    self.th.text,
                    p.alpha as u32,
                );
            }
        }
        if radius > 1 {
            c.rrect_outline(
                r.x,
                r.y,
                r.w,
                r.h,
                radius,
                self.th.rim,
                (p.alpha / 6) as u32,
            );
        }
        self.window_grip(c, r, p.grip.min(p.alpha));
    }
    fn draw_empty_pull(&self, c: &mut Canvas) {
        let Some(src) = &self.home_snap else { return };
        let k = 10000 - self.switcher.empty_scale;
        let w = ((W * k + 5000) / 10000) as usize;
        let h = ((H * k + 5000) / 10000) as usize;
        if w == W as usize && h == H as usize {
            c.blit(src, W as usize);
            return;
        }
        let mut gradient = [0; H as usize];
        let (wall,strip) = self.desktop_paper(&mut gradient);
        shrink_desktop(c, src, wall, strip, w, h);
    }
    pub(super) fn draw_switcher(&mut self, c: &mut Canvas, f: &mut Text) {
        // Keep the clock badge and any placeholder on the same instant.
        self.draw_switcher_at(c, f, self.wall().rem_euclid(60) as i32);
    }
    fn draw_switcher_at(&mut self, c: &mut Canvas, f: &mut Text, second: i32) {
        self.ensure_backdrop(f);
        if let Some(r) = self.switcher.capture.take() {
            self.capture_card(r, f);
        }
        // The first few pull frames sample only the full-resolution loan.
        // Build its exact mip level once the window is smaller, always
        // before its first use, a handoff or the return of the loan.
        let s = &self.switcher;
        if let Some(r) = s.pending_preview {
            let still_large = s.pulling && s.cards.get(s.current).is_some_and(|card| {
                let rect = card.pose.rect;
                card.route == r && rect.w > W / 2 + 32 && (rect.w, rect.h) != (CW, CH)
            });
            if !still_large || self.mem_available_kb.is_some_and(|kb| kb < 9 * 1024) {
                self.finish_preview();
            }
        }
        if self.switcher.fixed_grip() {
            self.draw_empty_pull(c);
            return;
        }
        let s = &self.switcher;
        let cover = s.cards.iter().rev().find_map(|card| {
            let p = card.pose;
            let r = p.rect;
            if p.alpha <= 0 || r.x >= W || r.x + r.w <= 0 || r.y >= H || r.y + r.h <= 0 {
                return None;
            }
            // The lifted tile under a fading window is itself opaque.
            if p.reveal < 420 && s.slot.is_some() {
                let radius = backdrop::window_radius(r.w, backdrop::content(p.reveal));
                Some(backdrop::interior(r, radius))
            } else {
                (p.alpha == 255 && p.reveal >= 420).then(|| backdrop::interior(r, radius(r.w)))
            }
        });
        self.draw_backdrop(c, s.blur, cover, s.slot);
        let entering = !s.deck && matches!(s.transition, Some((_, Goal::Deck)));
        // A fading neighbour can be taller than the landing window.
        // Its badge, shadow and rim stay independent of the preview clip.
        let landing = s.cards.get(s.current).map(|card| card.pose).filter(|p| {
            s.deck && matches!(s.transition, Some((_, Goal::Home)))
                && p.alpha == 255 && p.reveal >= 420
        });
        for (i, card) in s.cards.iter().enumerate() {
            // A restoring window can pass the older card's left edge. Only
            // its solid interior occludes pixels, never its rounded corners.
            let p = card.pose;
            let r = p.rect;
            let clip = if (s.deck || entering) && p.label == 0 {
                s.cards[i+1..].iter().filter_map(|next| {
                    let n = next.pose.rect;
                    let inset = radius(n.w);
                    // During entry the back card can still be taller than
                    // the foreground. Keep all of its shadow and badge
                    // until the foreground covers the full clipped strip.
                    (next.pose.alpha == 255 && next.pose.reveal >= 420
                        && n.y <= r.y && n.y + n.h >= r.y + r.h
                        && (!entering || (n.y + n.h >= r.y + r.h + 4 && n.x + inset >= r.x + 41))
                        && n.x + n.w - inset >= r.x + r.w)
                        .then_some(n.x + inset)
                }).min()
            } else { None };
            if let Some(x) = clip {
                if x <= r.x || x <= 0 { continue; }
                c.set_clip(0, 0, x, H);
            }
            let front = landing.filter(|_| i < s.current && clip.is_none()).map(|p| p.rect);
            self.draw_card(c, f, card, second, front);
            if clip.is_some() {
                c.clear_clip();
            }
        }
        if let Some(card) = &s.leaving {
            self.draw_card(c, f, card, second, None);
        }
    }
}

#[cfg(test)]
mod tests;
