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

// ---- 滚动惯性 --------------------------------------------------------------

/// 惯性滑行的最大距离，防止极端甩动滚到列表尽头。
pub const FLING_CAP: i32 = 4800;

/// 手势末速度 → 惯性滑行距离。`v` 单位是 px/16ms，实测这块屏上手指
/// 快速甩动也只有 30~35，所以按 6~40 的真实区间校准：距离与速度近似
/// 平方关系，超过 18 之后再额外加权，快甩能到四千像素，和中速拉开差距。
/// 所有带滚动列表的界面都走这一套，手感保持一致。
pub fn fling_dist(v: i32) -> i32 {
    if v < 6 {
        return 0;
    }
    let base = v * v * 7 / 8;
    let boost = if v <= 18 { 8 } else { 8 + (v - 18) * 3 / 2 };
    (((base as i64 * boost as i64) / 8) as i32).min(FLING_CAP)
}

/// 惯性收尾时长：轻滑四百毫秒左右停稳，快甩最长 1.8 秒。
pub fn fling_dur(v: i32) -> u64 {
    (200 + v * 4 + v * v).clamp(200, 1800) as u64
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
    anim: Option<Tween>,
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
        self.anim = None;
    }

    /// 拖动：超过 8px 才算滚动，越界用 1/3 位移做橡皮筋。
    pub fn mv(&mut self, scroll: &mut i32, y: i32, max: i32) -> bool {
        let dy = y - self.y0;
        if dy.abs() > 8 {
            let mut s = self.scroll0 - dy;
            if s < 0 {
                s /= 3;
            } else if s > max {
                s = max + (s - max) / 3;
            }
            *scroll = s;
            self.moved = true;
        }
        self.moved
    }

    /// 松手：算惯性目标并启动收尾。返回 false 表示这次没滚动，调用方可以当成点击。
    pub fn up(&mut self, scroll: &mut i32, gvy: i32, max: i32, now: u64) -> bool {
        let moved = self.moved;
        self.moved = false;
        if !moved {
            return false;
        }
        let v = -gvy;
        let fling = if v < 0 { -fling_dist(-v) } else { fling_dist(v) };
        let target = (*scroll + fling).clamp(0, max);
        if target != *scroll {
            self.anim = Some(Tween {
                from: *scroll,
                to: target,
                t0: now,
                dur: fling_dur(v.abs()),
                curve: ease_out,
            });
        }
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

/// A small fixed-point damped spring. `value` uses the same 0..=1024 scale as
/// the tweens above; `velocity` is value units per millisecond in 1/1024
/// units. Integrating in <=8ms steps keeps it stable even when a software
/// framebuffer frame arrives late.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    value: i32,
    target: i32,
    velocity: i32,
    last: u64,
}

impl Spring {
    pub fn new(value: i32, target: i32, velocity: i32, now: u64) -> Spring {
        Spring {
            value,
            target,
            velocity: velocity.clamp(-8192, 8192),
            last: now,
        }
    }

    pub fn target(&self) -> i32 {
        self.target
    }

    pub fn advance(&mut self, now: u64) -> i32 {
        let mut left = now.saturating_sub(self.last).min(160);
        while left > 0 {
            let dt = left.min(8) as i32;
            // k = 0.00014, c = 0.018: about 2% overshoot with a soft settle.
            let accel = ((self.target - self.value) * 140 - self.velocity * 18) / 1000;
            self.velocity += accel * dt;
            self.value += self.velocity * dt / 1024;
            // Integer truncation can otherwise leave a tiny residual velocity
            // pushing against an equally tiny error forever (for example -10
            // position units at -28 velocity units). Snap only inside a
            // sub-pixel visual deadzone.
            if (self.target - self.value).abs() <= 16 && self.velocity.abs() <= 96 {
                self.value = self.target;
                self.velocity = 0;
            }
            left -= dt as u64;
        }
        self.last = now;
        self.value
    }

    pub fn done(&self) -> bool {
        (self.target - self.value).abs() <= 2 && self.velocity.abs() <= 24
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
