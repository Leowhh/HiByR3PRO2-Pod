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
mod tests {
    use super::*;

    fn shell(route: Route) -> Shell {
        let mut h = Shell::new();
        h.lock = 0;
        h.preview_route(route);
        h
    }
    fn pull(h: &mut Shell, t: u64) {
        h.down(240, 708, t);
        h.mv(240, 558, t + 80);
        h.tick_anims(t + 1180);
        assert!(h.switcher.pulling && !h.switcher.deck && !h.switcher.animating());
        assert!(h.switcher.cards.iter().all(|c| c.pose.label == 0));
        h.up(240, 558, t + 1200);
        h.tick_anims(t + 1600);
        assert!(h.switcher.deck);
    }

    #[test]
    fn empty_pull_matches_full_wallpaper_sampling_with_padded_rows() {
        let mut h = shell(Route::Home);
        let (w, height, stride) = (W as usize, H as usize, W as usize + 9);
        let mut wall = vec![0; w * height];
        for paper in crate::shell::artwork::PAPER_IDS {
            h.prefs.set("paper", paper);
            apps::icons::wallpaper(
                &mut Canvas::new(&mut wall, w, W, H), &h, paper, 0, 0, W, H, 0,
            );
            let mut src = wall.clone();
            for (i, p) in src.iter_mut().enumerate() {
                if (i / w / 70 + i % w / 53) % 3 == 1 {
                    *p ^= crate::canvas::WHITE;
                }
            }
            h.home_snap = Some(src);
            for k in [0, 1, 12, 110, 325, 444, 649, 650] {
                h.switcher.empty_scale = k;
                let mut frame = vec![53; stride * height];
                h.draw_empty_pull(&mut Canvas::new(&mut frame, stride, W, H));
                let src = h.home_snap.as_ref().unwrap();
                let dw = (W * (10000 - k) + 5000) as usize / 10000;
                let dh = (H * (10000 - k) + 5000) as usize / 10000;
                let left = (w - dw) / 2;
                let top = (height - dh) / 2;
                for (y, row) in frame.chunks_exact(stride).enumerate() {
                    assert_eq!(&row[w..], &[53; 9]);
                    for (x, &pixel) in row[..w].iter().enumerate() {
                        let mut expected = wall[y * w + x];
                        if (left..left + dw).contains(&x) && (top..top + dh).contains(&y) {
                            let sx = ((x - left) * w + w / 2) / dw;
                            let sy = ((y - top) * height + height / 2) / dh;
                            let pos = sy * w + sx;
                            if src[pos] != wall[pos] {
                                expected = src[pos];
                            }
                        }
                        assert_eq!(pixel, expected, "paper={paper} k={k} ({x},{y})");
                    }
                }
            }
        }
    }

    fn six_cards() -> Switcher {
        let mut s = Switcher::default();
        for route in [Route::Books, Route::Files, Route::Library, Route::Clock,
                      Route::Settings, Route::NowPlaying] {
            s.remember(route, Route::Home, None, true);
            s.compact_distant(s.current);
            let n = s.current;
            let src: Vec<_> = (0..W * H)
                .map(|i| ((i / W + i % W / 48 + n as i32 * 119) & 65535) as Pixel)
                .collect();
            s.cards[n].thumb.capture(&src, CW, CH);
        }
        s
    }

    #[test]
    fn idle_compaction_preserves_live_deck_and_keeps_music_direct() {
        let mut s = Switcher::default();
        let pixels = vec![0x334455; (W * H) as usize];
        for route in [Route::Library, Route::Settings] {
            s.remember(route, Route::Home, None, true);
            s.cards.last_mut().unwrap().thumb.capture(&pixels, CW, CH);
        }
        let full = (CW * CH) as usize * crate::canvas::PIXEL_BYTES;
        s.deck = true;
        s.compact_settings();
        assert_eq!(s.thumbnail_usage(), (2, 2 * full));
        s.reset();
        s.compact_settings();
        assert_eq!(s.cards[0].thumb.bytes(), full);
        assert!(s.cards[1].thumb.bytes() < full / 2);
        let compact = s.thumbnail_usage();
        s.compact_settings();
        assert_eq!(s.thumbnail_usage(), compact);
    }

    #[test]
    fn flat_ui_previews_stay_within_the_six_card_budget() {
        let mut s = six_cards();
        let full = (CW * CH) as usize * crate::canvas::PIXEL_BYTES;
        assert_eq!(s.thumbnail_usage().0, 6);
        assert!(s.thumbnail_usage().1 <= 3 * full);
        for c in &s.cards[4..] {
            assert_eq!(c.thumb.bytes(), full);
        }
        s.trim();
        assert_eq!(s.thumbnail_usage(), (0, 0));
        assert_eq!(s.cards.len(), LIMIT);
    }

    #[test]
    fn first_pull_defers_only_unused_preview_and_commits_the_same_pixels() {
        let mut f = Text::load().unwrap();
        let mut dst = vec![0; (W * H) as usize];
        let src: Vec<Pixel> = (0..W * H).map(|i| (i as u32 * 37) & 0xffffff).collect();
        for target in [None, Some(CW), Some(260), Some(230)] {
            let mut h = shell(Route::Settings);
            h.home_snap = Some(vec![0xaabbcc; dst.len()]);
            h.home_dim_snap = Some(vec![0x332211; dst.len()]);
            h.capture_last_frame(&src);
            h.down(240, 710, 100);
            h.mv(240, 675, 120);
            h.draw_switcher_at(&mut Canvas::new(&mut dst, W as usize, W, H), &mut f, 0);
            assert_eq!(h.switcher.pending_preview, Some(Route::Settings));
            assert_eq!(h.switcher.cards[0].thumb.bytes(), 0);
            let mut expected = WindowPreview::default();
            expected.capture(h.snap.as_ref().unwrap(), CW, CH);
            if let Some(width) = target {
                if width == 260 {
                    // At width 280 we still sample only the original.
                    h.mv(240, 510, 145);
                    h.draw_switcher_at(&mut Canvas::new(&mut dst, W as usize, W, H), &mut f, 0);
                    assert_eq!(h.switcher.pending_preview, Some(Route::Settings));
                }
                h.mv(240, 710 - (W - width), 160);
                assert_eq!(h.switcher.cards[0].pose.rect.w, width);
                h.draw_switcher_at(&mut Canvas::new(&mut dst, W as usize, W, H), &mut f, 0);
            } else {
                h.up(240, 675, 135);
                h.down(240, 675, 150);
            }
            assert!(h.switcher.pending_preview.is_none());
            assert!(h.switcher.cards[0].thumb == expected);
        }
    }

    #[test]
    fn pressure_after_restoring_preserves_recent_previews_and_accounts_for_bytes() {
        let mut h = shell(Route::Settings);
        let mut font = Text::load().unwrap();
        let mut pixels = vec![0; (W * H) as usize];
        for (i, route) in [Route::Clock, Route::Library, Route::Settings].into_iter().enumerate() {
            h.preview_route(route);
            h.record_current(true);
            h.mem_available_kb = Some(8 * 1024);
            pixels.fill(i as Pixel + 1);
            h.capture_last_frame(&pixels);
            h.capture_card(route, &mut font);
            h.finish_preview();
        }
        let full = (CW * CH) as usize * crate::canvas::PIXEL_BYTES;
        assert!(h.switcher.thumbnail_usage().1 <= full * 5 / 2);
        h.maybe_trim_memory(2000);
        assert_eq!(h.switcher.thumbnail_usage().0, 3);
        let before = h.switcher.thumbnail_usage().1;
        let freed = h.switcher.trim_pressure(7500);
        assert_eq!(before - freed, h.switcher.thumbnail_usage().1);
        assert!(h.switcher.thumbnail_usage().1 <= full * 3 / 2);
        assert!(h.switcher.cards[1..].iter().all(|c| c.thumb.bytes() > 0));
        h.switcher.trim_pressure(6900);
        assert_eq!(h.switcher.thumbnail_usage(), (0, 0));
        assert_eq!(h.switcher.cards.len(), 3);
    }

    #[test]
    fn every_visible_neighbour_keeps_its_icon_without_a_title_or_snapshot() {
        let mut h = shell(Route::Home);
        h.switcher = six_cards();
        h.switcher.deck = true;
        h.switcher.blur = 255;
        h.home_snap = Some(vec![0; (W * H) as usize]);
        let mut font = Text::load().unwrap();
        for trim in [false, true] {
            if trim {
                h.switcher.trim();
            }
            for position in [4 * STEP, 4 * STEP - STEP / 2] {
                h.switcher.position = position;
                h.switcher.layout(false);
                let mut frame = vec![0; (W * H) as usize];
                h.draw_switcher(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font);
                let mut visible = 0;
                for card in &h.switcher.cards {
                    let p = card.pose;
                    let (x, y) = (p.rect.x + 6, p.rect.y - 44);
                    if x < 0 || x + 34 > W || p.label != 0 { continue; }
                    visible += 1;
                    assert_eq!(p.badge, 255);
                    let painted = (y..y + 34).map(|row| {
                        frame[(row * W + x) as usize..][..34].iter().filter(|&&v| v != 0).count()
                    }).sum::<usize>();
                    assert!(painted > 500, "missing icon at {x},{y}");
                }
                assert!(visible >= 2);
            }
        }
    }

    #[test]
    fn entering_with_packed_settings_matches_full_composition() {
        let mut h = shell(Route::Home);
        let mut font = Text::load().unwrap();
        h.home_snap = Some(vec![0x226633; (W * H) as usize]);
        h.home_dim_snap = Some(vec![0x445588; (W * H) as usize]);
        for (i, route) in [Route::Clock, Route::Settings, Route::Library].into_iter().enumerate() {
            h.switcher.remember(route, Route::Home, None, true);
            let pixels = vec![0x112233 * (i as Pixel + 1); (W * H) as usize];
            h.switcher.cards[i].thumb.capture(&pixels, CW, CH);
        }
        h.switcher.compact_settings();
        h.down(244, 710, 100);
        h.mv(244, 478, 406);
        h.up(244, 478, 616);
        let stride = W as usize + 5;
        for elapsed in [1, 32, 64, 100, 155, 202, 234, 275, 310, 339] {
            h.tick_anims(616 + elapsed);
            assert!(matches!(h.switcher.transition, Some((_, Goal::Deck))));
            let mut actual = vec![0x987654; stride * H as usize];
            let mut reference = actual.clone();
            let mut c = Canvas::new(&mut reference, stride, W, H);
            h.draw_backdrop(&mut c, h.switcher.blur, None, h.switcher.slot);
            for card in &h.switcher.cards {
                h.draw_card(&mut c, &mut font, card, 23, None);
            }
            h.draw_switcher_at(&mut Canvas::new(&mut actual, stride, W, H), &mut font, 23);
            if let Some(i) = reference.iter().zip(&actual).position(|(a,b)| a != b) {
                panic!("entry {elapsed}ms mismatch ({},{})", i % stride, i / stride);
            }
        }
    }

    #[test]
    fn deck_exit_with_taller_fading_card_matches_unculled_composition() {
        let mut h = shell(Route::Home);
        let mut font = Text::load().unwrap();
        let pixels: Vec<_> = (0..W*H)
            .map(|i| if i%W < 362 { 0x315372 } else { i as u32 * 41 })
            .collect();
        h.home_dim_snap = Some(pixels.iter().rev().copied().collect());
        for (i, route) in [Route::Settings, Route::Library].into_iter().enumerate() {
            h.switcher.remember(route, Route::Home, None, true);
            h.switcher.cards[i].thumb.capture(&pixels, CW, CH);
        }
        h.home_snap = Some(pixels);
        h.switcher.compact_settings();
        assert!(h.switcher.cards[0].thumb.raw().is_none());
        h.switcher.deck = true;
        h.switcher.position = STEP;
        h.switcher.blur = 255;
        h.switcher.layout(false);
        h.down(239, 653, 100);
        h.up(239, 653, 160);
        let stride = W as usize + 7;
        let mut clipped = false;
        for elapsed in [0, 2, 6, 12, 16, 24, 32, 48, 64, 88, 112, 160, 200] {
            h.tick_anims(160 + elapsed);
            let s = &h.switcher;
            assert!(matches!(s.transition, Some((_, Goal::Home))));
            let (behind, front) = (s.cards[0].pose, s.cards[1].pose);
            clipped |= behind.alpha > 0 && behind.alpha < 255 && behind.rect.h > front.rect.h
                && behind.rect.x + behind.rect.w > front.rect.x;
            let mut actual = vec![0xdeadbeef; stride * H as usize];
            let mut reference = actual.clone();
            let mut c = Canvas::new(&mut reference, stride, W, H);
            h.draw_backdrop(&mut c, s.blur, None, s.slot);
            for card in &s.cards {
                h.draw_card(&mut c, &mut font, card, 23, None);
            }
            h.draw_switcher_at(&mut Canvas::new(&mut actual, stride, W, H), &mut font, 23);
            if let Some(i) = reference.iter().zip(&actual).position(|(a,b)| a != b) {
                panic!("exit {elapsed}ms mismatch ({},{})", i % stride, i / stride);
            }
        }
        assert!(clipped);
    }

    #[test]
    fn returning_to_icon_skips_only_pixels_the_window_will_replace() {
        let mut h = shell(Route::Library);
        let mut f = Text::load().unwrap();
        h.record_current(true);
        let pixels: Vec<Pixel> = (0..W * H).map(|i| (i as u32 * 47) & 0xffffff).collect();
        h.home_dim_snap = Some(pixels.iter().rev().copied().collect());
        h.home_snap = Some(pixels.clone());
        h.switcher.cards[0].thumb.capture(&pixels, CW, CH);
        let stride = W as usize + 3;
        let slot = Rect { x: 60, y: 477, w: 120, h: 120 };
        h.switcher.slot = Some(slot);
        h.switcher.pulling = true;
        for width in [168, CW, 458] {
            let window = Rect { x: 240 - width / 2, y: 60, w: width, h: width * 3 / 2 };
            for p in [1024, 720, 420, 419, 312, 160, 70, 0] {
                let mut pose = Pose::window(backdrop::shape(slot, window, p));
                pose.reveal = p;
                h.switcher.cards[0].pose = pose;
                h.switcher.blur = 255 - (1024 - p) * (1024 - p) * 255 / (1024 * 1024);
                let mut actual = vec![0xdeadbeef; stride * H as usize];
                let mut reference = actual.clone();
                let mut c = Canvas::new(&mut reference, stride, W, H);
                h.draw_backdrop(&mut c, h.switcher.blur, None, Some(slot));
                h.draw_card(&mut c, &mut f, &h.switcher.cards[0], 23, None);
                h.draw_switcher_at(&mut Canvas::new(&mut actual, stride, W, H), &mut f, 23);
                if let Some(i) = reference.iter().zip(&actual).position(|(a,b)| a != b) {
                    panic!("width={width} p={p} pixel=({}, {})", i % stride, i / stride);
                }
            }
        }
    }

    #[test]
    fn restoring_window_matches_unculled_composition() {
        let mut h = shell(Route::Home);
        h.switcher = six_cards();
        h.switcher.deck = true;
        h.switcher.blur = 255;
        h.home_snap = Some(vec![712; (W * H) as usize]);
        h.home_dim_snap = h.home_snap.clone();
        let mut font = Text::load().unwrap();
        let stride = W as usize + 9;
        for position in [0, STEP + 70, STEP * 4, STEP * 5 + 89] {
            h.switcher.position = position;
            h.switcher.layout(false);
            h.switcher.exit(Goal::App(Route::Settings), None, 100);
            for t in [0, 160, 420, 780, 1024] {
                for card in &mut h.switcher.cards {
                    card.pose = card.start.between(card.end, t);
                }
                let mut frame = vec![53; stride * H as usize];
                let mut reference = frame.clone();
                let mut c = Canvas::new(&mut reference, stride, W, H);
                c.blit(h.home_snap.as_ref().unwrap(), W as usize);
                for card in &h.switcher.cards {
                    h.draw_card(&mut c, &mut font, card, 29, None);
                }
                h.draw_switcher_at(&mut Canvas::new(&mut frame, stride, W, H), &mut font, 29);
                if let Some(i) = reference.iter().zip(&frame).position(|(a, b)| a != b) {
                    panic!("position={position} t={t} pixel=({}, {})", i % stride, i / stride);
                }
            }
        }
    }

    #[test]
    fn straight_lift_never_paints_a_neighbour_and_lateral_intent_is_reversible() {
        let mut h = shell(Route::Library);
        h.record_current(true);
        h.preview_route(Route::Settings);
        h.down(240,708,100);
        for (x, y, t) in [(238,678,118),(255,612,142),(260,554,166)] {
            h.mv(x,y,t);
            assert_eq!(h.switcher.cards[0].pose.alpha,0);
        }
        h.mv(355,554,179);
        assert_eq!(h.switcher.cards[0].pose.alpha,255);
        h.mv(246,530,201);
        assert_eq!(h.switcher.cards[0].pose.alpha,0);
        h.up(246,530,202);
        let mut blur=255;
        for t in (202..622).step_by(13) {
            h.tick_anims(t);
            let s=&h.switcher;
            assert!(!s.deck && s.blur<=blur);
            assert_eq!(s.cards[0].pose.alpha,0);
            assert_eq!(s.cards[1].pose.alpha,255);
            blur=s.blur;
        }
        assert!(blur<5);
        h.tick_anims(630);
        assert_eq!(h.route,Route::Home);
    }

    #[test]
    fn deck_exits_land_the_centred_card_without_reordering() {
        for bottom in [true,false] {
            let mut h=shell(Route::Clock);
            h.record_current(true);
            h.preview_route(Route::Library);
            h.record_current(true);
            h.preview_route(Route::Settings);
            pull(&mut h,100);
            let start=h.switcher.cards[1].pose.rect;
            if bottom {
                h.down(240,708,2000);
                h.mv(240,620,2050);
                assert!(h.switcher.blur<255 && h.switcher.cards[1].pose.rect.w<start.w);
                h.mv(240,708,2090);
                assert!(h.switcher.cards[1].pose.rect==start && h.switcher.blur==255);
                h.mv(240,620,2130);
                h.up(240,620,2150);
            } else {
                h.down(240,658,2110);
                h.up(240,658,2150);
            }
            assert_eq!(h.switcher.current,1);
            let slot=h.switcher.slot.unwrap();
            assert!(slot==h.app_origin(Route::Library));
            h.tick_anims(2260);
            let cards=&h.switcher.cards;
            assert_eq!((cards[0].pose.alpha,cards[2].pose.alpha),(0,0));
            assert!(cards[1].pose.rect.w<start.w && cards[1].pose.alpha==255);
            h.tick_anims(2600);
            assert_eq!(h.route,Route::Home);
            assert_eq!(h.switcher.cards.iter().map(|c|c.route).collect::<Vec<_>>(),
                [Route::Clock,Route::Library,Route::Settings]);
        }
    }

    #[test]
    fn grabbing_a_launch_preserves_the_tile_and_desktop_at_zero_displacement() {
        let mut h=shell(Route::Settings);
        h.preview_launch(Route::Settings,231);
        let surface=h.surface.take().unwrap();
        h.route=surface.route;
        h.start_pull(Some(surface));
        h.switch_move(0,0,100);
        let s=&h.switcher;
        assert!(s.cards[0].pose.rect==surface.window());
        assert_eq!(s.cards[0].pose.reveal,surface.p);
        assert_eq!(s.blur,backdrop::blur(surface.p));
        h.switch_move(0,-165,200);
        assert_eq!(h.switcher.cards[0].pose.reveal,1024);
    }

    #[test]
    fn hold_survives_finger_drift_and_the_final_lift_sample() {
        for tail_y in [541, 575] {
            let mut h = shell(Route::Library);
            h.down(240, 708, 1000);
            h.mv(240, 558, 1080);
            h.mv(249, 565, 1120);
            h.mv(234, 550, 1160);
            h.tick_anims(1200);
            assert!(h.switcher.pulling && !h.switcher.deck && !h.switcher.animating());
            // The touch controller can deliver a final position and UP together.
            h.mv(238, tail_y, 1220);
            h.up(238, tail_y, 1220);
            h.tick_anims(1600);
            assert!(h.switcher.deck, "lift y={tail_y}");
        }
    }

    #[test]
    fn slowing_to_a_short_pause_opens_deck_but_a_flick_goes_home() {
        let mut h = shell(Route::Clock);
        h.down(240, 708, 100);
        h.mv(240, 651, 130);
        h.mv(240, 572, 160);
        h.mv(240, 558, 180);
        h.mv(240, 553, 198);
        h.mv(240, 550, 222);
        h.up(240, 550, 255);
        h.tick_anims(700);
        assert!(h.switcher.deck);

        // Even a sparse report with no measurable velocity needs actual dwell.
        for last in [145, 230] {
            let mut h = shell(Route::Clock);
            h.down(240, 708, 100);
            h.mv(240, 550, last);
            h.up(240, 550, last);
            h.tick_anims(750);
            assert_eq!(h.route, Route::Home);
            assert!(!h.switcher.active());
        }
    }

    #[test]
    fn returning_to_the_bottom_cancels_an_armed_hold() {
        let mut h = shell(Route::Settings);
        h.down(240, 708, 1000);
        h.mv(240, 558, 1080);
        h.tick_anims(1300);
        h.mv(240, 675, 1320);
        h.up(240, 675, 1340);
        h.tick_anims(1800);
        assert_eq!(h.route, Route::Settings);
        assert!(!h.switcher.active());
    }

    #[test]
    fn tapping_middle_card_promotes_it_only_after_restore_and_keeps_other_order() {
        let order = |h: &Shell| h.switcher.cards.iter().map(|c| c.route).collect::<Vec<_>>();
        let mut h = shell(Route::Library);
        h.record_current(true);
        h.preview_route(Route::Clock);
        h.record_current(true);
        h.preview_route(Route::Settings);
        pull(&mut h, 100);
        h.down(200, 300, 1800);
        h.up(200, 300, 1850);
        h.tick_anims(1970);
        assert_eq!(order(&h), [Route::Library, Route::Clock, Route::Settings]);
        h.tick_anims(2300);
        assert_eq!(h.route, Route::Clock);
        assert_eq!(order(&h), [Route::Library, Route::Settings, Route::Clock]);
        pull(&mut h, 2400);
        assert_eq!(order(&h), [Route::Library, Route::Settings, Route::Clock]);
        assert_eq!(h.switcher.cards[1].pose.rect.x, 78);
        assert_eq!(h.switcher.cards[2].pose.rect.x, 360);
    }

    #[test]
    fn stationary_hold_keeps_ownership_and_wakes_on_move_or_release() {
        let mut h = shell(Route::Clock);
        h.down(240, 708, 1000);
        h.mv(240, 558, 1080);
        assert!(!h.stationary_window(1143));
        assert!(h.stationary_window(1144) && h.needs_frame(1144));
        assert!(!h.frame_due(1280) && !h.switcher.deck);
        h.mv(240, 548, 1300);
        assert!(!h.stationary_window(1300));
        assert!(h.stationary_window(1550));
        h.up(240, 548, 1551);
        assert!(!h.stationary_window(1551) && h.frame_due(1551));
        h.tick_anims(2000);
        assert!(h.switcher.deck);
    }

    #[test]
    fn empty_home_shrinks_without_entering_switcher_and_can_be_regrabbed() {
        let mut h = shell(Route::Home);
        h.down(240, 708, 1);
        h.mv(240, 627, 78);
        assert_eq!(h.switcher.empty_scale, 325);
        h.up(240, 627, 2000);
        h.tick_anims(2050);
        let k = h.switcher.empty_scale;
        assert!(k > 0 && k < 325);
        h.down(240, 708, 2051);
        h.mv(240, 690, 2068);
        assert!(h.switcher.empty_scale > k);
        h.cancel_touch();
        h.tick_anims(2400);
        assert!(!h.switcher.active() && h.switcher.cards.is_empty());
        assert_eq!(h.route, Route::Home);
    }
    #[test]
    fn pause_commits_on_release_only_and_deep_pull_cancels_pending_hold() {
        let mut h = shell(Route::Library);
        h.down(240, 708, 1);
        h.mv(240, 558, 51);
        assert_eq!(h.switcher.cards[0].pose.rect.w, 330);
        h.mv(240, 390, 400);
        h.up(240, 390, 1000);
        h.tick_anims(1500);
        assert_eq!(h.route, Route::Home);
        pull(&mut h, 2000);
        assert_eq!(h.switcher.cards[0].pose.rect.x, 78);
        h.down(240, 708, 3700);
        h.mv(240, 300, 3850);
        h.up(240, 300, 3900);
        h.tick_anims(4400);
        assert!(!h.switcher.active() && h.recent_contains(Route::Library));
    }
    #[test]
    fn quick_switch_round_trip_preserves_order_and_center_chooses_left_neighbour() {
        let mut h = shell(Route::Library);
        h.record_current(true);
        h.preview_route(Route::Settings);
        for (t, dir, r) in [(10, 1, Route::Library), (600, -1, Route::Settings)] {
            h.down(240, 708, t);
            h.mv(240 + dir * 8, 708, t + 8);
            h.mv(240 + dir * 165, 708, t + 100);
            h.up(240 + dir * 165, 708, t + 108);
            h.tick_anims(t + 500);
            assert_eq!(h.route, r);
        }
        pull(&mut h, 1200);
        let s = &h.switcher;
        assert_eq!(s.cards.len(), 2);
        assert_eq!(s.cards[0].route, Route::Library);
        assert_eq!(s.cards[0].pose.rect.x, 78);
        assert_eq!(s.cards[1].pose.rect.x, 360);
        h.down(400, 300, 3000);
        h.up(400, 300, 3050);
        h.tick_anims(3450);
        assert_eq!(h.route, Route::Settings);
        assert!(!h.switcher.active());
    }
    #[test]
    fn player_survives_collapse_and_unlinks_a_dismissed_origin_on_power_interrupt() {
        let mut h = shell(Route::Library);
        h.open_player(10);
        h.tick_anims(600);
        h.close_player(700);
        h.tick_anims(1300);
        assert_eq!(h.route, Route::Library);
        assert!(h.recent_contains(Route::NowPlaying));
        h.open_player(1400);
        h.tick_anims(2000);
        h.from_player(Route::Settings, 27, 2100);
        h.record_current(true);
        h.switcher.cards.retain(|c| c.route != Route::Library);
        h.dismiss_recent(Route::Library);
        h.open_power();
        h.power = None;
        h.return_player();
        assert_eq!(h.modal_from, Route::Home);
        assert!(!h.player_can_collapse() && !h.resident(Route::Library));
    }

    #[test]
    fn closing_library_reclaims_its_window_without_restarting_it_for_widgets() {
        let mut h = shell(Route::Home);
        h.set_tracks(vec![Track::from_path("/song.flac")]);
        h.preview_playback(0, 42_000, 180_000, 1000);
        h.queue = vec![0];
        h.mem_available_kb = Some(18 * 1024);
        let mut font = Text::load().unwrap();
        h.precompute_home(&mut font);
        assert_eq!(h.apps.iter().flatten().count(), 1);
        h.preview_route(Route::Library);
        h.with_app(Route::Library, |_, h| {
            assert!(h.with_app(Route::Library, |_, _| ()).is_none());
        });
        h.capture_last_frame(&vec![0; (W * H) as usize]);
        h.record_current(true);
        h.preview_route(Route::NowPlaying);
        h.modal_from = Route::Library;
        h.with_app(Route::NowPlaying, |_, _| ());
        pull(&mut h, 100);
        h.down(200, 400, 1800);
        h.mv(200, 185, 1890);
        h.up(200, 185, 1900);
        h.tick_anims(2400);
        h.maybe_trim_memory(2400);
        assert!(h.retired.is_empty() && !h.resident(Route::Library));
        assert!(!h.has_frame(Route::Library) && h.resident(Route::NowPlaying));
        assert_eq!(h.switcher.cards[0].from, Route::Home);
        h.down(240, 658, 2500);
        h.up(240, 658, 2530);
        h.tick_anims(3100);
        let mut pixels = vec![0; (W * H) as usize];
        let mut c = Canvas::new(&mut pixels, W as usize, W, H);
        h.draw_track_thumbnail(&mut c, 0, 10, 10, 64);
        for t in [3200, 3600, 4200] {
            h.poll_assets();
            h.prepare_idle(&mut font, t);
        }
        h.lock_now(5000);
        h.draw(&mut c, &mut font, 5010);
        h.prepare_idle(&mut font, 5300);
        assert!(!h.resident(Route::Library));
        assert!(!h.snap_cache.iter().any(|(r, _)| *r == Route::Library));
        assert!(h.playback.playing && h.playback.pos == 42_000 && h.queue == [0]);
        assert_eq!(h.with_app(Route::Library, |app, _| app.depth()), Some(0));
    }

    #[test]
    fn pressure_reclaims_inactive_views_without_dismissing_or_stopping_audio() {
        let mut h = shell(Route::Home);
        h.playback.playing = true;
        h.queue = vec![1, 0];
        for route in [Route::NowPlaying, Route::Library, Route::Clock] {
            h.with_app(route, |_, _| ());
            h.switcher.remember(route, Route::Home, None, true);
        }
        h.mem_available_kb = Some(8 * 1024);
        h.maybe_trim_memory(3100);
        assert!(h.resident(Route::Clock) && h.resident(Route::Home));
        assert!(!h.resident(Route::NowPlaying) && !h.resident(Route::Library));
        assert!(h.playback.playing && h.queue == [1, 0]);
        assert!(h.recent_contains(Route::NowPlaying) && h.recent_contains(Route::Library));
    }

    #[test]
    fn only_committing_the_player_card_dismissal_stops_the_session() {
        assert_ne!(identity(Route::NowPlaying).0, identity(Route::Library).0);
        for (first, second) in [(Route::Library, Route::NowPlaying), (Route::NowPlaying, Route::Library)] {
            let mut h = shell(first);
            h.tracks = Arc::new(vec![Track::from_path("/song.flac")]);
            h.preview_playback(0, 42_000, 180_000, 1000);
            h.queue = vec![0];
            h.record_current(true);
            h.preview_route(second);
            pull(&mut h, 100);

            // The left neighbour is centred. Neither a cancelled swipe nor
            // pulling the card back down should affect playback.
            h.down(200, 400, 1800);
            h.mv(200, 180, 1880);
            h.cancel_touch();
            h.tick_anims(2300);
            h.down(200, 400, 2400);
            h.mv(200, 180, 2480);
            h.mv(200, 395, 2560);
            h.up(200, 395, 2570);
            h.tick_anims(3000);
            assert!(h.playback.playing && h.switcher.cards.len() == 2);

            for (route, t) in [(first, 3100), (second, 3800)] {
                let playing = h.playback.playing;
                h.down(200, 400, t);
                h.mv(200, 185, t + 90);
                assert_eq!(h.playback.playing, playing);
                h.up(200, 185, t + 100);
                assert_eq!(h.playback.playing, playing && route != Route::NowPlaying);
                assert!(!h.recent_contains(route));
                h.tick_anims(t + 500);
            }
            assert_eq!(h.route, Route::Home);
            assert!(h.restored && h.resume_sec == 42 && h.queue == [0]);
        }
    }

    #[test]
    fn leaving_player_or_evicting_its_card_is_not_a_dismissal() {
        let mut h = shell(Route::NowPlaying);
        h.playback.playing = true;
        h.down(240, 708, 100);
        h.mv(240, 550, 180);
        h.up(240, 550, 200);
        h.tick_anims(800);
        assert_eq!(h.route, Route::Home);
        assert!(h.playback.playing && h.recent_contains(Route::NowPlaying));
        pull(&mut h, 900);
        h.down(240, 708, 2600);
        h.mv(240, 595, 2670);
        h.up(240, 595, 2690);
        h.tick_anims(3200);
        assert!(h.playback.playing && h.recent_contains(Route::NowPlaying));
        for route in [Route::Library, Route::Settings, Route::Clock, Route::Files, Route::Books, Route::Storage] {
            h.switcher.remember(route, Route::Home, None, true);
        }
        assert!(!h.recent_contains(Route::NowPlaying) && h.playback.playing);
    }

    #[test]
    fn clear_only_hit_card_cancel_keeps_queue_and_last_card_returns_home() {
        let mut h = shell(Route::Library);
        h.queue = vec![0, 2, 1];
        h.playback.playing = true;
        h.record_current(true);
        h.preview_route(Route::Settings);
        pull(&mut h, 100);
        h.down(200, 400, 1800);
        h.mv(200, 201, 2000);
        h.cancel_touch();
        h.tick_anims(2400);
        assert_eq!(h.switcher.cards.len(), 2);
        for t in [2500, 3200] {
            h.down(200, 400, t);
            h.mv(200, 185, t + 90);
            h.up(200, 185, t + 100);
            h.tick_anims(t + 500);
            assert!(!h.recent_contains(Route::Library));
            if t == 2500 {
                assert_eq!(h.switcher.cards[0].pose.rect.x, 78);
            }
        }
        assert!(h.playback.playing && h.queue == [0, 2, 1]);
        assert_eq!(h.route, Route::Home);
        assert!(!h.switcher.active() && h.switcher.cards.is_empty());
    }
    fn settings_with_recent(routes: &[Route]) -> Shell {
        let mut h = shell(Route::Settings);
        for &route in routes {
            h.switcher.remember(route, Route::Home, None, true);
        }
        h
    }

    #[test]
    fn tap_visible_card_during_entry_then_interrupt_restore_promotes_only_once() {
        let mut h = settings_with_recent(&[Route::Clock, Route::Library]);
        h.down(240, 708, 100);
        h.mv(240, 558, 180);
        h.up(240, 558, 360);
        h.tick_anims(410);
        let card = &h.switcher.cards[1];
        assert!(card.pose.rect.contains(50, 300) && !card.end.rect.contains(50, 300));
        h.down(50, 300, 412);
        assert_eq!(h.switcher.hit, Some(1));
        h.up(50, 300, 430);
        h.tick_anims(470);
        assert!(matches!(h.switcher.transition, Some((_, Goal::App(Route::Library)))));
        assert_eq!(h.switcher.cards[2].route, Route::Settings);
        h.down(149, 151, 480);
        assert!(h.drag == Drag::App && !h.switcher.active());
        assert_eq!(h.route, Route::Library);
        h.cancel_touch();
        h.tick_anims(1000);
        let order: Vec<_> = h.switcher.cards.iter().map(|c| c.route).collect();
        assert_eq!(order, [Route::Clock, Route::Settings, Route::Library]);
    }

    #[test]
    fn grab_inertial_scroll_then_reverse_from_the_painted_position() {
        let mut h = settings_with_recent(&[Route::Clock, Route::Library, Route::Files]);
        pull(&mut h, 100);
        h.down(130, 300, 1800);
        h.mv(210, 300, 1832);
        h.mv(290, 300, 1864);
        h.up(290, 300, 1872);
        assert_eq!(h.switcher.spring.unwrap().target(), 0);
        h.tick_anims(1952);
        let held = h.switcher.position;
        assert!(held > 0 && held % STEP != 0);
        let poses = |h: &Shell| h.switcher.cards.iter().map(|c| c.pose.rect).collect::<Vec<_>>();
        let before = poses(&h);
        h.down(300, 300, 1953);
        h.tick_anims(2010);
        assert!(h.switcher.spring.is_none() && poses(&h) == before);
        assert_eq!(h.switcher.position, held);
        h.mv(240, 300, 2034);
        assert_eq!(h.switcher.position, held + 60);
        h.mv(170, 300, 2062);
        h.up(170, 300, 2070);
        let target = h.switcher.spring.unwrap().target();
        assert!(target > held && target % STEP == 0);
        h.tick_anims(2700);
        assert!(!h.switcher.animating());
        assert_eq!(h.switcher.position, target);
        assert_eq!(h.switcher.cards[(target / STEP) as usize].pose.rect.x, 78);
    }

    #[test]
    fn touching_the_next_card_does_not_cut_off_a_dismissal() {
        let mut h = settings_with_recent(&[Route::Clock, Route::Library]);
        pull(&mut h, 100);
        h.down(210, 415, 1800);
        h.mv(210, 205, 1890);
        h.up(210, 205, 1900);
        h.tick_anims(1932);
        let rect = h.switcher.leaving.as_ref().unwrap().pose.rect;
        h.down(400, 400, 1933);
        assert_eq!(h.switcher.hit, Some(1));
        assert!(h.switcher.leaving.as_ref().unwrap().pose.rect == rect);
        h.tick_anims(2300);
        assert!(h.switcher.leaving.is_none() && h.switcher.deck);
        assert_eq!(h.switcher.cards.len(), 2);
        assert!(!h.recent_contains(Route::Library));
        h.up(400, 400, 2310);
        h.tick_anims(2700);
        assert_eq!(h.route, Route::Settings);
    }

    fn horizontal_release(count: usize, anchor: i32, dx: i32, vx: i32) -> Switcher {
        let mut s = Switcher::default();
        for r in [Route::Clock, Route::Library, Route::Files, Route::Settings,
                  Route::Books, Route::NowPlaying].into_iter().take(count) {
            s.remember(r, Route::Home, None, true);
        }
        s.deck = true;
        s.position = anchor;
        s.anchor = anchor;
        s.browse(dx, 0, false);
        assert_eq!(s.position, anchor - dx);
        assert!(s.spring.is_none());
        assert!(s.release_deck(false, 0, vx, 0, 100).is_none());
        s
    }

    #[test]
    fn deck_flick_projects_speed_but_short_drags_and_pauses_settle_nearby() {
        for sign in [-1, 1] {
            let origin = if sign == 1 { 4 * STEP } else { STEP };
            for (dx, vx, steps) in [(12, 90, 0), (98, 4, 0), (158, 0, 1),
                                    (44, 12, 1), (96, 20, 1), (96, 32, 2), (96, 400, 3)] {
                let s = horizontal_release(6, origin, sign * dx, sign * vx);
                let target = origin - sign * steps * STEP;
                let mut glide = s.spring.unwrap();
                assert_eq!(glide.target(), target, "dx={dx} vx={vx}");
                let mut prev = s.position;
                for now in (100..=580).step_by(16) {
                    let pos = glide.advance(now);
                    assert!((pos - prev).abs() <= 60);
                    if steps > 0 {
                        assert!((prev - pos) * sign >= 0 && (pos - target) * sign >= 0);
                    }
                    prev = pos;
                }
                assert!(glide.done() && prev == target);
            }
        }
    }

    #[test]
    fn deck_edges_rebound_in_mirror_even_with_a_single_card() {
        for count in [1, 2, 6] {
            let max = (count as i32 - 1) * STEP;
            for (distance, vx) in [54,103,180,306].into_iter()
                .flat_map(|dx| [-48,0,48].map(|v| (dx,v))) {
                let mut left = horizontal_release(count, 0, distance, vx);
                let mut right = horizontal_release(count, max, -distance, -vx);
                for now in (100..=580).step_by(16) {
                    left.position = left.spring.as_mut().unwrap().advance(now);
                    right.position = right.spring.as_mut().unwrap().advance(now);
                    left.layout(false);
                    right.layout(false);
                    assert!(left.position <= 0 && right.position >= max);
                    let l = left.cards[0].pose.rect;
                    let r = right.cards[count-1].pose.rect;
                    assert_eq!((l.w,l.h,r.w,r.h),(CW,CH,CW,CH));
                    assert_eq!(l.x-78,78-r.x);
                    if count == 6 && vx == 0 && distance != 103 && (now-100)%64 == 0 {
                        eprintln!("edge_trace,{distance},{},{},{}",now-100,l.x+CW/2,r.x+CW/2);
                    }
                }
                assert_eq!((left.position, right.position), (0, max));
            }
        }
    }

    #[test]
    fn recent_limit_and_symmetric_rubber_band() {
        let mut s = Switcher::default();
        for r in [
            Route::About,
            Route::Settings,
            Route::Library,
            Route::Files,
            Route::Clock,
            Route::Books,
            Route::NowPlaying,
        ] {
            s.remember(r, Route::Home, None, true);
        }
        assert_eq!(s.cards.len(), LIMIT);
        assert_eq!(s.cards[0].route, Route::Settings);
        for d in [54, 180, 306] {
            s.position = -d;
            s.layout(false);
            let left = s.cards[0].pose.rect.x - 78;
            s.position = s.max() + d;
            s.layout(false);
            assert_eq!(left, 78 - s.cards[LIMIT - 1].pose.rect.x);
            assert!(left > 0 && left < d);
        }
    }
    #[test]
    fn lock_aborts_hold_and_widget_player_cannot_dismiss_to_desktop() {
        let mut h = shell(Route::NowPlaying);
        h.modal_from = Route::Home;
        h.down(39, 67, 10);
        h.up(39, 67, 20);
        h.down(210, 180, 100);
        h.mv(210, 500, 200);
        h.up(210, 500, 230);
        h.tick_anims(700);
        assert!(h.route == Route::NowPlaying && h.modal_p == 1024);
        h.down(240, 708, 800);
        h.mv(240, 558, 900);
        h.lock_now(1400);
        h.up(240, 558, 1500);
        h.tick_anims(2100);
        assert!(h.lock == 1024 && !h.switcher.active());
    }
}
