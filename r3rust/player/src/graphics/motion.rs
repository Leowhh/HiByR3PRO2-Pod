//! Integer easing curves and small motion helpers (no FPU on the X1600).

/// `t` in 0..=1024.
pub fn ease_out(t: i32) -> i32 {
    let t = t.clamp(0, 1024);
    let u = 1024 - t;
    1024 - (u as i64 * u as i64 * u as i64 / (1024 * 1024)) as i32
}

/// `t` in 0..=1024.
pub fn ease_in_out(t: i32) -> i32 {
    let t = t.clamp(0, 1024) as i64;
    let v = if t < 512 {
        4 * t * t * t / (1024 * 1024)
    } else {
        let u = 1024 - t;
        1024 - 4 * u * u * u / (1024 * 1024)
    };
    v as i32
}

/// Slight overshoot (~4%) for sheets and tiles.
pub fn spring(t: i32) -> i32 {
    let t = t.clamp(0, 1024) as i64;
    let u = t - 1024; // -1024..0
    let c1: i64 = 923; // 0.9
    let c3: i64 = 1946; // 1.9
    let y = 1024
        + (c3 * u * u * u / (1024 * 1024) + c1 * u * u / 1024) / 1024;
    y as i32
}

#[inline]
pub fn lerp(a: i32, b: i32, t: i32) -> i32 {
    a + (b - a) * t / 1024
}

// ---- 触摸速度采样 ----------------------------------------------------------

/// 最近约 100ms 的触摸样本。设备事件时间可能在调度积压后一次送达，
/// 因此速度必须来自 evdev 时间，而不是 UI 处理完输入的墙钟时间。
#[derive(Clone, Debug, Default)]
pub struct TouchVelocity {
    samples: std::collections::VecDeque<(u64, i32, i32)>,
    gt: u64,
    vx: i32,
    vy: i32,
}

impl TouchVelocity {
    pub fn new() -> Self {
        Self {
            samples: std::collections::VecDeque::with_capacity(16),
            ..Self::default()
        }
    }

    pub fn reset(&mut self, x: i32, y: i32, now: u64) {
        self.samples.clear();
        self.samples.push_back((now, x, y));
        self.gt = now;
        self.vx = 0;
        self.vy = 0;
    }

    /// 提交一个真实输入样本，返回 (vx, vy)，单位 px/16ms。
    /// `up` 与最后一个 MOVE 同批到达时也调用；重复坐标只更新时间窗口，
    /// 不制造额外位移。
    pub fn sample(&mut self, x: i32, y: i32, now: u64) -> (i32, i32) {
        if now < self.gt {
            // 时钟回退或跨输入设备序列：立即以当前点重锚，本次不产生速度。
            self.reset(x, y, now);
            return (0, 0);
        }
        let dt = now - self.gt;
        if dt > 90 {
            self.samples.clear();
            self.vx = 0;
            self.vy = 0;
        } else if let Some(&(_, px, py)) = self.samples.back() {
            // 单点异常/协议错位不能被当成一次极速滑动。以当前点重锚，
            // 后续真实移动仍可继续采样。
            if (x - px).abs() > 240 || (y - py).abs() > 240 {
                self.samples.clear();
                self.vx = 0;
                self.vy = 0;
            }
        }
        // Require two consecutive opposite samples before discarding
        // momentum. Position always follows raw coordinates, even for jitter.
        let n = self.samples.len();
        if n >= 2 {
            let (t,ax,ay) = self.samples[n-2];
            let (_,bx,by) = self.samples[n-1];
            let reversed = |a:i32,b:i32,c:i32,v:i32| {
                (c-b)*(b-a)>0 && (c-a).abs()>=8 && (c-a)*v<0
            };
            if reversed(ax,bx,x,self.vx) && (x-ax).abs()>(y-ay).abs()
                || reversed(ay,by,y,self.vy) && (y-ay).abs()>=(x-ax).abs() {
                self.reset(ax,ay,t);
            }
        }
        self.samples.push_back((now, x, y));
        while self.samples.len() > 16
            || self.samples.len() >= 2
                && now.saturating_sub(self.samples[0].0) > 100
        {
            self.samples.pop_front();
        }
        if self.samples.len() >= 2 {
            if let Some(&(t0, x0, y0)) = self.samples.front() {
                let span = now.saturating_sub(t0);
                // 8ms 以下的两个样本会把量化噪声放大；保留上一稳定速度，
                // 等窗口有足够跨度再更新。
                if span >= 8 {
                    self.vx = ((x - x0) * 16 / span as i32).clamp(-400, 400);
                    self.vy = ((y - y0) * 16 / span as i32).clamp(-400, 400);
                }
            }
        }
        self.gt = now;
        (self.vx, self.vy)
    }

    pub fn velocity(&self) -> (i32, i32) {
        (self.vx, self.vy)
    }
}

// ---- 滚动惯性 --------------------------------------------------------------

/// 惯性滑行的最大距离，防止极端甩动滚到列表尽头。
pub const FLING_CAP: i32 = 4800;

/// Travel for the shared exponential coast. Motion starts at v px/16ms.
/// Faster gestures get a longer time constant, up to about half a second.
pub fn fling_dist(v: i32) -> i32 {
    if v < 6 { return 0; }
    let v = v.min(400);
    (v * (100 + 9*v).min(510) / 16).min(FLING_CAP)
}

#[derive(Clone, Copy, Debug)]
enum Curve {
    Cubic,
    Coast,
    Critical,
}

/// A release uses the last presented position, not a newly extrapolated one.
/// Velocity is in the same units as the endpoints, per 16 ms.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Release {
    from: i32,
    pub to: i32,
    t0: u64,
    dur: u64,
    tangent: i64,
    curve: Curve,
}

// Q20. Approximate exp(-x) by (1 - x/1024)^1024 using ten squarings.
// x is in Q10 and in [0, 9]. No floating point in the frame loop.
fn decay(x: i64) -> i64 {
    let mut y = (1 << 20) - x;
    for _ in 0..10 { y = (y*y + (1 << 19)) >> 20; }
    y
}

impl Release {
    pub fn timed(from: i32, to: i32, velocity: i32, now: u64, dur: u64) -> Self {
        let d = (to - from) as i64;
        let slope = velocity as i64 * dur as i64 / 16;
        // A zero end slope and an initial slope in [0,3] give a monotone cubic.
        let tangent = (slope * d.signum()).clamp(0, 3*d.abs()) * d.signum();
        Self { from, to, t0: now, dur: if d == 0 { 0 } else { dur }, tangent, curve: Curve::Cubic }
    }
    pub fn glide(from: i32, to: i32, velocity: i32, now: u64) -> Self {
        let d = (to-from).abs();
        let speed = (velocity*(to-from).signum()).max(0);
        let dur = ((95+d*2/5).min(260)).min(40*d/speed.max(1)).max(48);
        Self::timed(from,to,velocity,now,dur as u64)
    }
    pub fn panel(from: i32, to: i32, velocity: i32, now: u64) -> Self {
        let d = (to-from).abs();
        let dur = (160 + d*160/1024) as u64;
        let mut t = Self::timed(from,to,velocity,now,dur);
        t.curve = Curve::Critical;
        t
    }
    pub fn done(&self, now: u64) -> bool { now.saturating_sub(self.t0) >= self.dur }
    pub fn value(&self, now: u64) -> i32 {
        if self.done(now) { return self.to; }
        let dt = now.saturating_sub(self.t0);
        let d = (self.to - self.from) as i64;
        let u = (dt*65536/self.dur) as i64;
        let delta = match self.curve {
            Curve::Cubic => {
                let v = 65536-u;
                (d*((u*u*(65536+2*v))>>16) + self.tangent*((u*v*v)>>16)) / (1i64<<32)
            }
            Curve::Critical => {
                // x(t) = end - (distance + (omega*distance - v0)*t) exp(-omega*t).
                let x = 9*u/64;
                d - (d*65536 + (9*d-self.tangent)*u)*decay(x) / (1i64<<36)
            }
            Curve::Coast => {
                // Integrate exp(-5t) minus its terminal value. The velocity
                // reaches zero at the target, even with a short runway.
                let tail = decay(5*1024);
                let x = 5*u/64;
                let integral = (1<<20) - decay(x) - x*tail/1024;
                d * integral / ((1<<20)-6*tail)
            }
        };
        (self.from + delta as i32).clamp(self.from.min(self.to), self.from.max(self.to))
    }
}

/// Shorten the decay time when near a boundary instead of scaling down
/// the launch velocity. A finger already past the edge only rebounds.
pub(crate) fn coast(scroll: i32, velocity: i32, max: i32, now: u64) -> Option<Release> {
    let edge = scroll.clamp(0,max.max(0));
    if edge != scroll { return Some(Release::timed(scroll,edge,velocity,now,195)); }
    let speed = velocity.abs();
    let to = (scroll + velocity.signum()*fling_dist(speed)).clamp(0,max.max(0));
    let distance = (to-scroll).abs();
    if distance == 0 { return None; }
    let dur = (distance*77/speed).max(16) as u64;
    let mut t = Release::timed(scroll,to,velocity,now,dur);
    t.curve = Curve::Coast;
    Some(t)
}

/// Invert the 1:3 resistance before a second grab, so the first MOVE
/// never applies it twice to an already stretched list.
pub(crate) fn rubber_scroll(start: i32, dy: i32, max: i32) -> i32 {
    let edge = start.clamp(0,max);
    let raw = edge + 3*(start-edge) - dy;
    let bound = raw.clamp(0,max);
    bound + (raw-bound)/3
}

/// 列表滚动的通用手势状态：跟手拖动、越界橡皮筋、松手惯性、收尾动画。
///
/// 各 App 自己持有 `scroll` 偏移（绘制时直接读），把触摸事件转给它即可，
/// 新页面不用再重复写惯性参数：
/// ```ignore
/// self.scroll_gesture.start(self.scroll, y);
/// self.scroll_gesture.mv(&mut self.scroll, y, max);
/// if !self.scroll_gesture.up(&mut self.scroll, host.gvy, max, now) {
///     self.tap(x, y); // 没滚动，当作点击
/// }
/// // 每帧：self.scroll_gesture.tick(&mut self.scroll, now);
/// // 是否还需要重绘：self.scroll_gesture.animating()
/// ```
#[derive(Clone, Copy, Default)]
pub struct ScrollState {
    y0: i32,
    scroll0: i32,
    moved: bool,
    braking: bool,
    anim: Option<Release>,
}

// Quantize only once per input sample. Every display extent is < 1024,
// so round-tripping a whole pixel through Q10 is exact, even on reversal.
pub(crate) fn pixels(p: i32, extent: i32) -> i32 {
    (p.clamp(0, 1024) * extent + 512) / 1024
}
pub(crate) fn follow(start: i32, delta: i32, extent: i32) -> i32 {
    let px = (pixels(start, extent) + delta).clamp(0, extent);
    (px * 1024 + extent / 2) / extent
}
pub(crate) fn finish(distance: i32, speed: i32, threshold: i32) -> bool {
    distance > 0 && speed > -8 && (distance >= threshold || (distance >= 12 && speed >= 8))
}

impl ScrollState {
    pub fn new() -> ScrollState {
        ScrollState::default()
    }

    /// 按下：记录起点并停掉正在进行的收尾动画。
    pub fn start(&mut self, scroll: i32, y: i32) {
        self.y0 = y;
        self.scroll0 = scroll;
        self.moved = false;
        self.braking = self.anim.take().is_some();
    }

    /// 拖动：超过 8px 才算滚动，越界用 1/3 位移做橡皮筋。
    pub fn mv(&mut self, scroll: &mut i32, y: i32, max: i32) -> bool {
        let dy = y - self.y0;
        if self.moved || dy.abs() > 8 {
            *scroll = rubber_scroll(self.scroll0, dy, max);
            self.moved = true;
        }
        self.moved
    }

    /// 松手：算惯性目标并启动收尾。返回 false 表示这次没滚动，调用方可以当成点击。
    pub fn up(&mut self, scroll: &mut i32, gvy: i32, max: i32, now: u64) -> bool {
        let moved = self.moved;
        self.moved = false;
        let braking = std::mem::take(&mut self.braking);
        if !moved && !braking { return false; }
        self.anim = coast(*scroll, if moved { -gvy } else { 0 }, max, now);
        true
    }

    /// 每帧推进收尾动画。
    pub fn tick(&mut self, scroll: &mut i32, now: u64) {
        if let Some(a) = self.anim {
            if a.done(now) {
                *scroll = a.to;
                self.anim = None;
            } else {
                *scroll = a.value(now);
            }
        }
    }

    pub fn animating(&self) -> bool {
        self.anim.is_some()
    }

    /// 打断当前手势与动画（切页、返回上一级时调用）。
    pub fn cancel(&mut self) {
        self.braking = false;
        self.moved = false;
        self.anim = None;
    }
}

#[inline]
pub fn clamp01(t: i32) -> i32 {
    t.clamp(0, 1024)
}

/// Progress 0..=1024 for an animation that started `elapsed_ms` ago.
pub fn progress(elapsed_ms: u64, dur_ms: u64, f: fn(i32) -> i32) -> i32 {
    if dur_ms == 0 {
        return 1024;
    }
    let t = (elapsed_ms.min(dur_ms) * 1024 / dur_ms) as i32;
    f(clamp01(t))
}

pub const TAP_IN_MS: u64 = 110;
pub const TAP_OUT_MS: u64 = 220;
pub const SHEET_MS: u64 = 360;
pub const PAGE_MS: u64 = 380;
pub const MODAL_MS: u64 = 320;
pub const HUD_MS: u64 = 200;
pub const TOGGLE_MS: u64 = 200;

/// Position in Q10 progress units, velocity in Q10 units per second.
/// Keep both fractional remainders so a slow release cannot stick near zero.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    x: i64,
    target: i32,
    v: i64,
    last: u64,
    started: u64,
}

impl Spring {
    pub fn new(value:i32, target:i32, velocity:i32, now:u64) -> Self {
        let v = if value == target { 0 } else { velocity.clamp(-8192,8192) };
        Self { x: value as i64 * 1024, target, v: v as i64 * 1000, last:now, started:now }
    }
    pub fn target(&self) -> i32 { self.target }
    pub fn done(&self) -> bool { self.x == self.target as i64 * 1024 && self.v == 0 }
    pub fn advance(&mut self, now:u64) -> i32 {
        let end = self.target as i64 * 1024;
        let mut left = now.saturating_sub(self.last);
        self.last = self.last.max(now);
        if now.saturating_sub(self.started) >= 480 {
            self.x = end;
            self.v = 0;
        }
        while left > 0 && !self.done() {
            let dt = left.min(3) as i64;
            let accel = (end-self.x)*876 - self.v*48;
            self.v += accel*dt/1000;
            self.x += self.v*dt/1000;
            if (end-self.x).abs() <= 512 && self.v.abs() <= 10240 {
                self.x = end;
                self.v = 0;
            }
            left -= dt as u64;
        }
        ((self.x+512).div_euclid(1024)) as i32
    }
}

#[test]
fn all_releases_settle_and_accept_the_next_tap() {
    for start in (0..=1024).step_by(4) {
        for end in [0,1024] {
            for speed in [-8192,-2050,0,1845,8192] {
                let mut s=Spring::new(start,end,speed,1);
                for i in 1..=29 { s.advance(1+i*16+i/4); }
                assert!(s.done(), "{start} {end} {speed} {s:?}");
                assert_eq!(s.advance(500),end);
            }
        }
    }
}

/// A timed one-shot tween between two integer values (scroll offsets,
/// overlay progress). `curve` maps 0..=1024 to 0..=1024.
#[derive(Clone, Copy)]
pub struct Tween {
    pub from: i32,
    pub to: i32,
    pub t0: u64,
    pub dur: u64,
    pub curve: fn(i32) -> i32,
}

impl Tween {
    pub fn value(&self, now: u64) -> i32 {
        let e = now.saturating_sub(self.t0);
        let t = if self.dur == 0 {
            1024
        } else {
            (e.min(self.dur) * 1024 / self.dur) as i32
        };
        lerp(self.from, self.to, (self.curve)(t.clamp(0, 1024)))
    }

    pub fn done(&self, now: u64) -> bool {
        now.saturating_sub(self.t0) >= self.dur
    }
}

#[cfg(test)]
mod tests {
    use super::{ease_out, ScrollState, TouchVelocity, Tween};

    #[test]
    fn constant_drag_uses_event_time() {
        let mut v = TouchVelocity::new();
        v.reset(240, 600, 1_000);
        for i in 1..=10 {
            let (_, vy) = v.sample(240, 600 - i * 10, (1_000 + i * 16) as u64);
            assert!((vy + 10).abs() <= 1, "vy={vy} at i={i}");
        }
    }

    #[test]
    fn release_stop_and_stale_window_have_no_fling_velocity() {
        let mut v = TouchVelocity::new();
        v.reset(240, 600, 0);
        v.sample(240, 500, 16);
        v.sample(240, 400, 32);
        let (_, vy) = v.sample(240, 400, 160);
        assert_eq!(vy, 0);

        let mut v = TouchVelocity::new();
        v.reset(0, 0, 10_000);
        v.sample(0, 100, 10_016);
        let (_, vy) = v.sample(0, 100, 13_000);
        assert_eq!(vy, 0, "2.984s gap must not reuse old motion");
    }

    #[test]
    fn quick_reversal_uses_recent_displacement() {
        let mut v = TouchVelocity::new();
        v.reset(0, 0, 0);
        for i in 1..=6 {
            v.sample(0, i * 20, (i * 16) as u64);
        }
        let (_, down) = v.sample(0, 100, 6 * 16 + 16);
        assert!(down > 0);
        for i in 1..=6 {
            let (_, up) = v.sample(0, 100 - i * 20, (112 + i * 16) as u64);
            if i >= 3 {
                assert!(up < 0, "recent upward motion should dominate: {up}");
            }
        }
    }

    #[test]
    fn duplicate_syn_and_clock_rollback_do_not_create_spikes() {
        let mut v = TouchVelocity::new();
        v.reset(10, 10, 100);
        v.sample(10, 20, 116);
        let (_, vy) = v.sample(10, 20, 116);
        assert_eq!(vy, 10);
        let (_, vy) = v.sample(10, 20, 90);
        assert_eq!(vy, 0);
        let (_, vy) = v.sample(10, 300, 106);
        assert_eq!(vy, 0, "rollback starts a new sequence, not a spike");
    }

    #[test]
    fn click_and_low_velocity_release_do_not_fling() {
        let mut s = ScrollState::new();
        let mut scroll = 100;
        s.start(scroll, 300);
        assert!(!s.up(&mut scroll, 0, 1000, 16));
        assert!(!s.animating());
        assert_eq!(scroll, 100);

        let mut s = ScrollState::new();
        s.start(scroll, 300);
        assert!(!s.mv(&mut scroll, 304, 1000), "within touch slop");
        assert!(!s.up(&mut scroll, 3, 1000, 32));
        assert!(!s.animating());
    }

    #[test]
    fn scroll_tracks_absolute_motion_and_cancel_stops_tick() {
        let mut s = ScrollState::new();
        let mut scroll = 100;
        s.start(scroll, 400);
        assert!(s.mv(&mut scroll, 300, 1000));
        assert_eq!(scroll, 200);
        s.cancel();
        let cancelled_at = scroll;
        s.tick(&mut scroll, 5000);
        assert_eq!(scroll, cancelled_at);
        assert!(!s.animating());
    }

    #[test]
    fn fling_is_clamped_and_large_late_steps_finish_without_overshoot() {
        let mut s = ScrollState::new();
        let mut scroll = 900;
        s.start(scroll, 500);
        s.mv(&mut scroll, 200, 10_000);
        assert!(s.up(&mut scroll, -400, 10_000, 10_016));
        assert!(s.animating());
        s.tick(&mut scroll, 10_016 + 33);
        assert!(scroll >= 900 && scroll <= 10_000);
        s.tick(&mut scroll, 10_016 + 100);
        assert!(scroll >= 900 && scroll <= 10_000);
        s.tick(&mut scroll, 20_000);
        assert_eq!(scroll, 6_000, "drag offset plus capped fling target");
        assert!(!s.animating());
    }

    #[test]
    fn tween_uses_real_elapsed_time_and_never_exceeds_target() {
        let tw = Tween {
            from: 100,
            to: 900,
            t0: 1000,
            dur: 500,
            curve: ease_out,
        };
        let at_33 = tw.value(1033);
        let at_100 = tw.value(1100);
        assert!(at_33 > 100 && at_33 < at_100 && at_100 < 900);
        assert_eq!(tw.value(1500), 900);
        assert_eq!(tw.value(9000), 900);
    }
}

#[cfg(test)]
mod release_tests {
    use super::*;

    #[test]
    fn coast_inherits_velocity_brakes_at_the_edge_and_never_reverses() {
        for v in [6, 12, 24, 36, 120, 400] {
            let full = coast(0, v, 60_000, 100).unwrap();
            assert!((full.value(116) - v).abs() <= 1 + v/20);
            let clipped = coast(0, v, full.to/2, 100).unwrap();
            assert!(clipped.dur < full.dur);
            for t in [full,clipped] {
                let mut pos = 0;
                for now in 100..=100+t.dur {
                    let next = t.value(now);
                    assert!(next >= pos && next <= t.to, "{t:?} at {now}: {pos} -> {next}");
                    pos = next;
                }
                assert_eq!(pos,t.to);
            }
        }
        assert!(coast(90, 0, 100, 1).is_none());
        assert!(coast(100, 42, 100, 1).is_none());
    }

    #[test]
    fn touching_inertia_brakes_without_click_and_regrabbing_a_bounce_is_continuous() {
        let mut s = ScrollState::new();
        let mut y = 100;
        s.start(y,300);
        s.mv(&mut y,250,500);
        assert!(s.up(&mut y,-18,500,40));
        s.tick(&mut y,100);
        let held = y;
        s.start(y,305);
        assert!(s.up(&mut y,0,500,160));
        s.tick(&mut y,3000);
        assert_eq!(y,held);
        assert!(!s.animating());
        for pos in [-45,545] {
            y = pos;
            s.start(y,240);
            s.mv(&mut y,225,500);
            assert_eq!(y,pos+5);
            assert!(s.up(&mut y,-40,500,3001));
            s.tick(&mut y,3300);
            assert_eq!(y,pos.clamp(0,500));
        }
    }

    #[test]
    fn releases_are_monotone_in_both_directions_and_shorter_with_less_distance() {
        for end in [0,1024] {
            for velocity in [-400,-20,0,20,400] {
                for start in [1,170,700,1023] {
                    for t in [Release::panel(start,end,velocity,0),Release::glide(start,end,velocity,0)] {
                        let mut last = start;
                        for now in 0..=t.dur {
                            let current = t.value(now);
                            assert!((current-last)*(end-start) >= 0, "{t:?} at {now}: {last} -> {current}");
                            last = current;
                        }
                        assert_eq!(last,end);
                    }
                }
            }
        }
        assert!(Release::glide(440,480,0,0).dur < Release::glide(200,480,0,0).dur);
        assert!(Release::glide(200,480,38,0).value(16) > Release::glide(200,480,0,0).value(16));
        assert_eq!(Release::timed(800_000,0,0,0,360).value(180),400_000);
    }
}
