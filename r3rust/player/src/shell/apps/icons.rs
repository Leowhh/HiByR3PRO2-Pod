//! Apple 风格的桌面图标：按 iOS 的视觉规则生成整块图块，一次性烘好位图与
//! 8 位覆盖率蒙版，桌面每帧只做一次带蒙版的贴图。
//!
//! iOS 图标的几个固定特征在这里逐条实现：
//! - 形状是超椭圆（|u|^4 + |v|^4 = 1），视觉上的圆角约等于边长的 22.4%，
//!   而不是普通圆角矩形；
//! - 竖向多段渐变 + 顶部柔和高光 + 底部收暗，叠一圈 1px 内描边（上亮下暗）；
//! - 字形只占 60% 左右的居中区域，笔画按实际像素对齐；
//! - 图块外带一点烘焙好的投影，浅色壁纸下也有层次。
//!
//! 全部整数运算（目标机没有 FPU），只在首次显示或换主题时构建一次。

use crate::canvas::{blend565, mix, rgb, shade};
use crate::theme::{cos_q, sin_q};

/// 可见图块的边长。
pub const TILE: i32 = 112;
/// 图块四周为投影预留的边距。
pub const PAD: i32 = 6;
/// 返回位图与蒙版的边长。
pub const IMG: i32 = TILE + PAD * 2;

/// 桌面上的四个图标。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Music,
    Play,
    Clock,
    Settings,
}

/// 构建一块图标：返回 (RGB565 位图, 同尺寸覆盖率蒙版)，边长均为 `IMG`。
pub fn build(art: Art) -> (Vec<u16>, Vec<u8>) {
    let n = (IMG * IMG) as usize;
    let mut px = vec![0u16; n];
    let mut mask = vec![0u8; n];
    let (top, bot) = base(art);
    let c4 = (PAD + TILE / 2) * 4;
    let h4 = TILE * 2;
    let tile = move |x4: i32, y4: i32| in_sq(x4, y4, c4, c4, h4);
    let inner = move |x4: i32, y4: i32| in_sq(x4, y4, c4, c4, h4 - 3);
    // 投影：向下 4px、四周放大 2px 的同一超椭圆。
    let shadow = move |x4: i32, y4: i32| in_sq(x4, y4, c4, c4 + 16, h4 + 8);

    for y in 0..IMG {
        let ly = y - PAD;
        for x in 0..IMG {
            let q = cover(&tile, x, y);
            let sa = if q < 255 {
                cover(&shadow, x, y) as u32 * 34 / 255 * (255 - q as u32) / 255
            } else {
                0
            };
            let i = (y * IMG + x) as usize;
            mask[i] = (q as u32).max(sa) as u8;
            if q == 0 {
                px[i] = rgb(0, 0, 0);
                continue;
            }
            let t = ly.clamp(0, TILE - 1) * 255 / (TILE - 1);
            let mut col = mix(top, bot, t as u32);
            // 顶部高光：越靠上越亮，模拟受光面。
            let hi = TILE * 58 / 100;
            if ly < hi {
                let a = (54 - ly.max(0) * 54 / hi).max(0) as u32;
                col = blend565(col, 0xffff, a);
            }
            // 底部收暗，避免大面积单色发灰。
            let lo = TILE * 72 / 100;
            if ly > lo {
                let k = ((ly - lo) * 34 / (TILE - lo)).clamp(0, 34) as u32;
                col = shade(col, 255 - k);
            }
            // 1px 内描边：上半亮、下半暗，图块的“玻璃厚度”全靠它。
            if q == 255 {
                let rim = 255 - cover(&inner, x, y);
                if rim > 0 {
                    if ly < TILE / 2 {
                        let lit = 26 + ly.max(0) * 22 / (TILE / 2);
                        col = blend565(col, 0xffff, rim as u32 * lit as u32 / 255);
                    } else {
                        let dark = 30 + (ly - TILE / 2) * 30 / (TILE / 2);
                        col = shade(col, 255 - rim as u32 * dark as u32 / 255);
                    }
                }
            } else {
                // 边缘像素只做一点内部压暗，防止浅色图块糊在浅色壁上。
                col = blend565(col, rgb(120, 124, 136), 26);
            }
            px[i] = col;
        }
    }

    let mut ink = Ink::new(TILE);
    match art {
        Art::Music => note(&mut ink),
        Art::Play => play_glyph(&mut ink),
        Art::Clock => clock_face(&mut ink),
        Art::Settings => gear(&mut ink),
    }
    ink.paint(&mut px, art);
    (px, mask)
}

/// 每块图块的底色（上 → 下）。
fn base(art: Art) -> (u16, u16) {
    match art {
        Art::Music => (rgb(255, 255, 255), rgb(233, 234, 240)),
        Art::Play => (rgb(94, 168, 255), rgb(9, 86, 226)),
        Art::Clock => (rgb(255, 255, 255), rgb(236, 237, 243)),
        Art::Settings => (rgb(228, 231, 237), rgb(173, 178, 189)),
    }
}

/// 超椭圆测试：`(x4, y4)` 是 Q4 采样点，`(cx4, cy4)` 为中心、`h4` 为半轴，
/// 单位都是 Q4。形状与 iOS 图标一致，|u|⁴ + |v|⁴ ≤ 1。
fn in_sq(x4: i32, y4: i32, cx4: i32, cy4: i32, h4: i32) -> bool {
    let a = (x4 - cx4) as i64;
    let b = (y4 - cy4) as i64;
    let (a2, b2, h) = (a * a, b * b, h4 as i64);
    a2 * a2 + b2 * b2 <= h * h * h * h
}

/// 单像素覆盖率：先用中心 + 四角快速判断整体在内 / 在外，只有边界像素才做
/// 16 点超采样。图元都是凸的，这个前提成立。
fn cover(f: &impl Fn(i32, i32) -> bool, x: i32, y: i32) -> u8 {
    let (x4, y4) = (x * 4, y * 4);
    let c = f(x4 + 2, y4 + 2);
    let p0 = f(x4, y4);
    let p1 = f(x4 + 3, y4);
    let p2 = f(x4, y4 + 3);
    let p3 = f(x4 + 3, y4 + 3);
    if c && p0 && p1 && p2 && p3 {
        return 255;
    }
    if !c && !p0 && !p1 && !p2 && !p3 {
        return 0;
    }
    let mut n = 0u32;
    for j in 0..4 {
        for i in 0..4 {
            if f(x4 + i, y4 + j) {
                n += 1;
            }
        }
    }
    (n * 255 / 16) as u8
}

// ---- 字形 -----------------------------------------------------------------

/// 字形覆盖率，三个通道分别对应主色、辅助色、强调色。
struct Ink {
    s: i32,
    a: Vec<u8>,
    b: Vec<u8>,
    c: Vec<u8>,
}

impl Ink {
    fn new(s: i32) -> Ink {
        let n = (s * s) as usize;
        Ink {
            s,
            a: vec![0u8; n],
            b: vec![0u8; n],
            c: vec![0u8; n],
        }
    }

    /// 在包围盒内按覆盖率填写，取最大值（多个图元叠加不会加深）。
    fn fill(&mut self, bb: (i32, i32, i32, i32), ch: usize, f: impl Fn(i32, i32) -> bool) {
        let s = self.s;
        let e = match ch {
            1 => &mut self.b,
            2 => &mut self.c,
            _ => &mut self.a,
        };
        for y in bb.1.max(0)..bb.3.min(s) {
            for x in bb.0.max(0)..bb.2.min(s) {
                let cov = cover(&f, x, y);
                if cov == 0 {
                    continue;
                }
                let i = (y * s + x) as usize;
                if cov > e[i] {
                    e[i] = cov;
                }
            }
        }
    }

    fn disc(&mut self, cx: i32, cy: i32, r: i32, ch: usize) {
        let (cx4, cy4, r4) = (cx * 4, cy * 4, r * 4);
        let f = move |x4: i32, y4: i32| {
            let dx = x4 - cx4;
            let dy = y4 - cy4;
            dx * dx + dy * dy <= r4 * r4
        };
        self.fill((cx - r - 1, cy - r - 1, cx + r + 2, cy + r + 2), ch, f);
    }

    fn ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, ch: usize) {
        let (cx4, cy4) = (cx * 4, cy * 4);
        let (rx4, ry4) = ((rx * 4) as i64, (ry * 4) as i64);
        let den = rx4 * rx4 * ry4 * ry4;
        let f = move |x4: i32, y4: i32| {
            let dx = (x4 - cx4) as i64;
            let dy = (y4 - cy4) as i64;
            dx * dx * ry4 * ry4 + dy * dy * rx4 * rx4 <= den
        };
        self.fill((cx - rx - 1, cy - ry - 1, cx + rx + 2, cy + ry + 2), ch, f);
    }

    /// 圆头线段（胶囊），`w` 是总宽度。
    fn capsule(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, w: i32, ch: usize) {
        let (ax, ay) = ((x0 * 4) as i64, (y0 * 4) as i64);
        let (vx, vy) = ((x1 * 4) as i64 - ax, (y1 * 4) as i64 - ay);
        let len2 = (vx * vx + vy * vy).max(1);
        let half = (w * 4 / 2).max(1) as i64;
        let lim = half * half * len2 * len2;
        let f = move |x4: i32, y4: i32| {
            let px = x4 as i64 - ax;
            let py = y4 as i64 - ay;
            let t = (px * vx + py * vy).clamp(0, len2);
            let dx = px * len2 - vx * t;
            let dy = py * len2 - vy * t;
            dx * dx + dy * dy <= lim
        };
        let r = w / 2 + 1;
        let bb = (
            x0.min(x1) - r,
            y0.min(y1) - r,
            x0.max(x1) + r + 1,
            y0.max(y1) + r + 1,
        );
        self.fill(bb, ch, f);
    }

    /// 奇偶规则填充多边形。
    fn poly(&mut self, pts: &[(i32, i32)], ch: usize) {
        let n = pts.len();
        let f = move |x4: i32, y4: i32| {
            let mut inside = false;
            let mut j = n - 1;
            for i in 0..n {
                let (xi, yi) = (pts[i].0 * 4, pts[i].1 * 4);
                let (xj, yj) = (pts[j].0 * 4, pts[j].1 * 4);
                if (yi > y4) != (yj > y4) {
                    let x = xi as i64 + (y4 - yi) as i64 * (xj - xi) as i64 / (yj - yi) as i64;
                    if (x4 as i64) < x {
                        inside = !inside;
                    }
                }
                j = i;
            }
            inside
        };
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for p in pts {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        self.fill((x0 - 1, y0 - 1, x1 + 2, y1 + 2), ch, f);
    }

    /// 圆环：外圆减内圆。
    fn ring(&mut self, cx: i32, cy: i32, r: i32, w: i32, ch: usize) {
        let (cx4, cy4) = (cx * 4, cy * 4);
        let (o, i) = (r * 4, (r - w).max(0) * 4);
        let f = move |x4: i32, y4: i32| {
            let dx = x4 - cx4;
            let dy = y4 - cy4;
            let d = dx * dx + dy * dy;
            d <= o * o && d > i * i
        };
        self.fill((cx - r - 1, cy - r - 1, cx + r + 2, cy + r + 2), ch, f);
    }

    /// 圆角多边形：取「到多边形距离 ≤ r」的点集，等于把每个角磨成半径 r
    /// 的圆弧、直线边保持原位。先内缩再加圆头的做法会让直线边比切线内收
    /// r，圆头就会凸出来。
    fn round_poly(&mut self, pts: &[(i32, i32)], r: i32, ch: usize) {
        let n = pts.len();
        let f = move |x4: i32, y4: i32| {
            let mut inside = false;
            let mut j = n - 1;
            for i in 0..n {
                let (xi, yi) = (pts[i].0 * 4, pts[i].1 * 4);
                let (xj, yj) = (pts[j].0 * 4, pts[j].1 * 4);
                if (yi > y4) != (yj > y4) {
                    let x = xi as i64 + (y4 - yi) as i64 * (xj - xi) as i64 / (yj - yi) as i64;
                    if (x4 as i64) < x {
                        inside = !inside;
                    }
                }
                j = i;
            }
            if inside {
                return true;
            }
            let r4 = (r * 4) as i64;
            for i in 0..n {
                let (ax, ay) = ((pts[i].0 * 4) as i64, (pts[i].1 * 4) as i64);
                let j = (i + n - 1) % n;
                let (vx, vy) = (
                    (pts[j].0 * 4) as i64 - ax,
                    (pts[j].1 * 4) as i64 - ay,
                );
                let len2 = (vx * vx + vy * vy).max(1);
                let (px, py) = (x4 as i64 - ax, y4 as i64 - ay);
                let t = (px * vx + py * vy).clamp(0, len2);
                let dx = px * len2 - vx * t;
                let dy = py * len2 - vy * t;
                if dx * dx + dy * dy <= r4 * r4 * len2 * len2 {
                    return true;
                }
            }
            false
        };
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for p in pts {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        let m = r + 2;
        self.fill((x0 - m, y0 - m, x1 + m, y1 + m), ch, f);
    }

    /// 挖掉一个圆（齿轮的轴孔）。
    fn cut_disc(&mut self, cx: i32, cy: i32, r: i32) {
        let (cx4, cy4, r4) = (cx * 4, cy * 4, r * 4);
        for y in (cy - r - 1).max(0)..(cy + r + 2).min(self.s) {
            for x in (cx - r - 1).max(0)..(cx + r + 2).min(self.s) {
                let dx = x * 4 + 2 - cx4;
                let dy = y * 4 + 2 - cy4;
                if dx * dx + dy * dy > r4 * r4 {
                    continue;
                }
                let i = (y * self.s + x) as usize;
                self.a[i] = 0;
                self.b[i] = 0;
                self.c[i] = 0;
            }
        }
    }

    /// 把字形贴到图块上（`(PAD, PAD)` 为图块左上角）。
    fn paint(&self, px: &mut [u16], art: Art) {
        for y in 0..TILE {
            let row = (PAD + y) * IMG + PAD;
            for x in 0..TILE {
                let i = (y * TILE + x) as usize;
                let a = self.a[i] as u32;
                let b = self.b[i] as u32;
                let c = self.c[i] as u32;
                if a == 0 && b == 0 && c == 0 {
                    continue;
                }
                let d = &mut px[(row + x) as usize];
                if a > 0 {
                    *d = blend565(*d, glyph_color(art, 0, y), a);
                }
                if b > 0 {
                    *d = blend565(*d, glyph_color(art, 1, y), b);
                }
                if c > 0 {
                    *d = blend565(*d, glyph_color(art, 2, y), c);
                }
            }
        }
    }
}

fn glyph_color(art: Art, ch: usize, y: i32) -> u16 {
    match (art, ch) {
        // 苹果「音乐」：白底上的粉红渐变音符。
        (Art::Music, _) => {
            let t = (y.clamp(20, 92) - 20) * 255 / 72;
            mix(rgb(255, 116, 150), rgb(226, 30, 74), t as u32)
        }
        // 「播放」：纯白三角。
        (Art::Play, _) => rgb(255, 255, 255),
        // 时钟：深色刻度与指针 / 灰色表圈 / 橙色秒针。
        (Art::Clock, 0) => rgb(28, 28, 32),
        (Art::Clock, 1) => rgb(158, 162, 172),
        (Art::Clock, _) => rgb(255, 96, 60),
        // 设置：浅灰齿轮，底部略深。
        (Art::Settings, _) => {
            let t = (y.clamp(24, 90) - 24) * 255 / 66;
            mix(rgb(150, 155, 167), rgb(112, 117, 129), t as u32)
        }
    }
}

/// 「音乐」：带横梁的双八分音符。
fn note(k: &mut Ink) {
    k.ellipse(39, 77, 12, 10, 0);
    k.ellipse(71, 69, 12, 10, 0);
    k.capsule(50, 75, 50, 34, 6, 0);
    k.capsule(82, 67, 82, 28, 6, 0);
    k.poly(&[(50, 34), (82, 28), (82, 35), (50, 41)], 0);
}

/// 「播放」：圆角三角。
fn play_glyph(k: &mut Ink) {
    k.round_poly(&[(45, 33), (45, 79), (83, 56)], 6, 0);
}

/// 「时钟」：白盘、灰色表圈、刻度与 10:09 的指针。
fn clock_face(k: &mut Ink) {
    let c = 56;
    k.ring(c, c, 46, 3, 1);
    for i in 0..12 {
        let a = i * 30;
        let (cs, sn) = (cos_q(a) as i64, sin_q(a) as i64);
        let major = i % 3 == 0;
        let (r0, r1, w, ch) = if major { (30, 38, 5, 0) } else { (33, 38, 3, 1) };
        let x0 = c + (cs * r0 as i64 / 1024) as i32;
        let y0 = c + (sn * r0 as i64 / 1024) as i32;
        let x1 = c + (cs * r1 as i64 / 1024) as i32;
        let y1 = c + (sn * r1 as i64 / 1024) as i32;
        k.capsule(x0, y0, x1, y1, w, ch);
    }
    // 10:09，指针与秒针。
    hand(k, c, 214, 22, 7, 0);
    hand(k, c, 324, 31, 5, 0);
    hand(k, c, 114, 34, 2, 2);
    hand(k, c, 294, 8, 2, 2);
    k.disc(c, c, 5, 0);
    k.disc(c, c, 2, 2);
}

fn hand(k: &mut Ink, c: i32, deg: i32, len: i32, w: i32, ch: usize) {
    let (cs, sn) = (cos_q(deg) as i64, sin_q(deg) as i64);
    let x = c + (cs * len as i64 / 1024) as i32;
    let y = c + (sn * len as i64 / 1024) as i32;
    k.capsule(c, c, x, y, w, ch);
}

/// 「设置」：八齿齿轮，齿是平顶梯形（圆头齿会连成一圈花瓣），中心留轴孔。
fn gear(k: &mut Ink) {
    let c = 56;
    for i in 0..8 {
        let a = i * 45 + 22;
        let (cs, sn) = (cos_q(a) as i64, sin_q(a) as i64);
        // 沿半径 r、法向偏移 w：法向 = (-sin, cos)。
        let at = |r: i64, w: i64| -> (i32, i32) {
            let x = c as i64 * 1024 + cs * r - sn * w;
            let y = c as i64 * 1024 + sn * r + cs * w;
            ((x / 1024) as i32, (y / 1024) as i32)
        };
        let p0 = at(21, 9);
        let p1 = at(37, 5);
        let p2 = at(37, -5);
        let p3 = at(21, -9);
        k.poly(&[p0, p1, p2, p3], 0);
    }
    k.disc(c, c, 29, 0);
    k.cut_disc(c, c, 13);
}
