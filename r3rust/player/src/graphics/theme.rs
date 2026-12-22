//! Design tokens (dark / light) and the vector icon set for the shell.

use crate::canvas::Pixel;
use crate::canvas::{blend_pixel, rgb, Canvas};

// ---- palette -------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: Pixel,
    pub bg1: Pixel,
    pub surf: Pixel,
    pub surf2: Pixel,
    pub surf3: Pixel,
    pub rim: Pixel,
    pub text: Pixel,
    pub text2: Pixel,
    pub text3: Pixel,
    pub accent: Pixel,
    pub on_accent: Pixel,
    pub mint: Pixel,
    pub violet: Pixel,
    pub danger: Pixel,
    pub ok: Pixel,
}

impl Theme {
    pub const fn dark() -> Theme {
        Theme {
            dark: true,
            bg: rgb(9, 10, 14),
            bg1: rgb(14, 16, 22),
            surf: rgb(26, 29, 38),
            surf2: rgb(34, 38, 50),
            surf3: rgb(46, 51, 66),
            rim: rgb(255, 255, 255),
            text: rgb(246, 247, 250),
            text2: rgb(158, 165, 180),
            text3: rgb(104, 111, 126),
            accent: rgb(255, 184, 107),
            on_accent: rgb(26, 18, 6),
            mint: rgb(110, 231, 216),
            violet: rgb(139, 92, 246),
            danger: rgb(255, 107, 107),
            ok: rgb(126, 231, 163),
        }
    }

    pub const fn light() -> Theme {
        Theme {
            dark: false,
            bg: rgb(242, 242, 247),
            bg1: rgb(233, 233, 240),
            surf: rgb(255, 255, 255),
            surf2: rgb(242, 242, 247),
            surf3: rgb(227, 227, 234),
            rim: rgb(0, 0, 0),
            text: rgb(16, 16, 20),
            text2: rgb(105, 105, 114),
            text3: rgb(158, 158, 168),
            accent: rgb(242, 123, 44),
            on_accent: rgb(255, 255, 255),
            mint: rgb(0, 150, 136),
            violet: rgb(110, 78, 214),
            danger: rgb(214, 48, 48),
            ok: rgb(40, 160, 80),
        }
    }
}

// ---- metrics -------------------------------------------------------------

pub const STATUS_H: i32 = 44;
pub const MARGIN: i32 = 28;
pub const CONTENT_W: i32 = 424;
pub const PILL_W: i32 = 144;
pub const PILL_H: i32 = 6;

// ---- icon primitives -----------------------------------------------------

// sin of 0..=90 degrees in Q10.
const SIN90: [i32; 91] = [
    0, 18, 36, 54, 71, 89, 107, 125, 143, 160, 178, 195, 213, 230, 248, 265, 282, 299, 316, 333,
    350, 367, 384, 400, 416, 433, 449, 465, 481, 496, 512, 527, 543, 558, 573, 587, 602, 616,
    630, 644, 658, 672, 685, 698, 711, 724, 737, 749, 761, 773, 784, 796, 807, 818, 828, 839, 849,
    859, 868, 878, 887, 896, 904, 912, 920, 928, 935, 943, 949, 956, 962, 968, 974, 979, 984,
    989, 994, 998, 1002, 1005, 1008, 1011, 1014, 1016, 1018, 1020, 1022, 1023, 1023, 1024, 1024,
];

pub(crate) fn sin_q(deg: i32) -> i32 {
    let d = ((deg % 360) + 360) % 360;
    let (sign, d) = if d <= 90 {
        (1, d)
    } else if d <= 180 {
        (1, 180 - d)
    } else if d <= 270 {
        (-1, d - 180)
    } else {
        (-1, 360 - d)
    };
    sign * SIN90[d as usize]
}

pub(crate) fn cos_q(deg: i32) -> i32 {
    sin_q(deg + 90)
}

/// Poly-line arc, angles in degrees, 0 = +x, 90 = +y (screen down).
fn arc(c: &mut Canvas, cx: i32, cy: i32, r: i32, a0: i32, a1: i32, th: i32, col: Pixel) {
    let steps = (a1 - a0).unsigned_abs() as i32 / 6 + 2;
    let mut px = cx + r * cos_q(a0) / 1024;
    let mut py = cy + r * sin_q(a0) / 1024;
    for i in 1..=steps {
        let a = a0 + (a1 - a0) * i / steps;
        let x = cx + r * cos_q(a) / 1024;
        let y = cy + r * sin_q(a) / 1024;
        c.line(px, py, x, y, th, col);
        px = x;
        py = y;
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Music,
    Play,
    Pause,
    Next,
    Prev,
    Sliders,
    Wifi,
    Bluetooth,
    Battery,
    Clock,
    Storage,
    Info,
    Sun,
    Speaker,
    ChevronRight,
    Back,
    ChevronDown,
    Home,
    Moon,
    Lock,
    Search,
    Folder,
    Shuffle,
    Repeat,
    List,
    Lyrics,
}

/// Draw `icon` centred at (cx, cy) in a box of `s` px (the icon spans about
/// 0.62*s). `col` is the main colour.
pub fn icon(c: &mut Canvas, ic: Icon, cx: i32, cy: i32, s: i32, col: Pixel) {
    let u = s.max(8) as i32;
    let t = (u / 14).max(2); // stroke thickness
    match ic {
        Icon::Music => {
            let x = cx + u / 6;
            c.line(x, cy - u * 3 / 10, x, cy + u / 6, t, col);
            c.circle(cx - u / 12, cy + u / 6, u / 9, col);
            c.line(x, cy - u * 3 / 10, cx + u * 3 / 10, cy - u / 4, t, col);
            c.line(cx + u * 3 / 10, cy - u / 4, cx + u * 3 / 10, cy - u / 20, t, col);
        }
        Icon::Play => {
            let r = u * 3 / 10;
            c.triangle(cx - r + 2, cy - r, cx - r + 2, cy + r, cx + r, cy, col);
        }
        Icon::Pause => {
            let bw = (u / 8).max(3);
            let h = u * 3 / 10;
            c.rrect(cx - bw - bw / 2, cy - h, bw, 2 * h, bw / 2, col);
            c.rrect(cx + bw / 2, cy - h, bw, 2 * h, bw / 2, col);
        }
        Icon::Next => {
            let r = u * 3 / 10;
            c.triangle(cx - r * 3 / 2, cy - r, cx - r * 3 / 2, cy + r, cx - r / 6, cy, col);
            c.triangle(cx - r / 6, cy - r, cx - r / 6, cy + r, cx + r, cy, col);
            let bw = (u / 10).max(2);
            c.rrect(cx + r * 2 / 3, cy - r, bw, 2 * r, bw / 2, col);
        }
        Icon::Prev => {
            let r = u * 3 / 10;
            c.triangle(cx + r * 3 / 2, cy - r, cx + r * 3 / 2, cy + r, cx + r / 6, cy, col);
            c.triangle(cx + r / 6, cy - r, cx + r / 6, cy + r, cx - r, cy, col);
            let bw = (u / 10).max(2);
            c.rrect(cx - r * 2 / 3 - bw, cy - r, bw, 2 * r, bw / 2, col);
        }
        Icon::Sliders => {
            let w = u * 3 / 10;
            let knobs = [1, -1, 1];
            for (i, &kx) in knobs.iter().enumerate() {
                let y = cy + (i as i32 - 1) * u / 5;
                c.line(cx - w, y, cx + w, y, t / 2 + 1, col);
                c.circle(cx + kx * w / 2, y, t + 1, col);
            }
        }
        Icon::Wifi => {
            let vertex_y = cy + u * 3 / 10;
            let th = (u / 22).max(1);
            for (i, r) in [u / 8, u / 4, u * 3 / 8].iter().enumerate() {
                let rr = r + i as i32;
                arc(c, cx, vertex_y, rr.max(1), 215, 325, th, col);
            }
            c.circle(cx, vertex_y - u / 20, (u / 14).max(1), col);
        }
        Icon::Bluetooth => {
            let h = u * 3 / 10;
            c.line(cx, cy - h, cx, cy + h, t, col);
            c.line(cx, cy - h, cx + h / 2, cy - h / 2, t, col);
            c.line(cx + h / 2, cy - h / 2, cx - h / 2, cy + h / 2, t, col);
            c.line(cx - h / 2, cy - h / 2, cx + h / 2, cy + h / 2, t, col);
            c.line(cx + h / 2, cy + h / 2, cx, cy + h, t, col);
        }
        Icon::Battery => {
            let w = u * 3 / 5;
            let h = w / 2;
            c.rrect(cx - w / 2, cy - h / 2, w, h, h / 3, col);
            c.rrect(cx + w / 2, cy - h / 6, w / 12 + 1, h / 3, 1, col);
        }
        Icon::Clock => {
            let r = u * 3 / 10;
            c.ring(cx, cy, r, t, col);
            c.line(cx, cy, cx, cy - r * 2 / 3, t, col);
            c.line(cx, cy, cx + r / 2, cy + r / 3, t, col);
            c.circle(cx, cy, t, col);
        }
        Icon::Storage => {
            let w = u * 3 / 5;
            let h = w * 3 / 4;
            c.rrect(cx - w / 2, cy - h / 2, w, h, h / 5, col);
            c.blend_line(cx - w / 3, cy - h / 6, cx + w / 3, cy - h / 6, col, 200);
        }
        Icon::Info => {
            let r = u * 3 / 10;
            c.ring(cx, cy, r, t, col);
            c.circle(cx, cy - r / 2, t.max(2), col);
            c.line(cx, cy - r / 8, cx, cy + r / 2, t, col);
        }
        Icon::Sun => {
            let r = u / 6;
            c.ring(cx, cy, r, t, col);
            for a in 0..8 {
                let ang = a * 45;
                let x0 = cx + (r + 3) * cos_q(ang) / 1024;
                let y0 = cy + (r + 3) * sin_q(ang) / 1024;
                let x1 = cx + (r + 6) * cos_q(ang) / 1024;
                let y1 = cy + (r + 6) * sin_q(ang) / 1024;
                c.line(x0, y0, x1, y1, t, col);
            }
        }
        Icon::Moon => {
            let r = u * 3 / 10;
            c.crescent_aa(cx, cy, r, cx + r * 45 / 100, cy - r * 35 / 100, (r * 82 / 100).max(1), col);
        }
        Icon::Speaker => {
            let w = u / 4;
            c.triangle(cx - w, cy - u / 8, cx - w, cy + u / 8, cx - w / 4, cy + u / 4, col);
            c.triangle(cx - w, cy - u / 8, cx - w / 4, cy + u / 4, cx - w / 4, cy - u / 4, col);
            arc(c, cx - w / 3, cy, u / 6, 300, 420, t, col);
            arc(c, cx - w / 3, cy, u / 3, 300, 420, t, col);
        }
        Icon::ChevronRight => {
            c.line(cx - u / 10, cy - u / 6, cx + u / 10, cy, t, col);
            c.line(cx + u / 10, cy, cx - u / 10, cy + u / 6, t, col);
        }
        Icon::ChevronDown => {
            c.line(cx - u / 6, cy - u / 10, cx, cy + u / 10, t, col);
            c.line(cx, cy + u / 10, cx + u / 6, cy - u / 10, t, col);
        }
        Icon::Back => {
            c.line(cx + u / 12, cy - u / 6, cx - u / 12, cy, t, col);
            c.line(cx - u / 12, cy, cx + u / 12, cy + u / 6, t, col);
        }
        Icon::Home => {
            let w = u / 4;
            c.rrect(cx - w, cy + u / 12, 2 * w, u / 6, u / 20, col);
        }
        Icon::Lock => {
            let w = u * 2 / 5;
            let h = u / 3;
            let by = cy - h / 2 + u / 10;
            c.rrect(cx - w / 2, by, w, h, h / 4, col);
            arc(c, cx, by, w / 3, 180, 360, t, col);
        }
        Icon::Search => {
            let r = u * 3 / 10;
            c.ring(cx - u / 24, cy - u / 24, r, t, col);
            c.line(cx + r / 2, cy + r / 2, cx + u * 2 / 5, cy + u * 2 / 5, t, col);
        }
        Icon::Folder => {
            let w = u * 3 / 5;
            let h = w * 4 / 5;
            let x = cx - w / 2;
            let y = cy - h / 2;
            c.rrect(x, y + h / 5, w, h * 4 / 5, h / 5, col);
            c.rrect(x, y, w * 43 / 100, h * 2 / 5, h / 6, col);
        }
        Icon::Shuffle => {
            // 两条交叉的走向线，右端各一个箭头。
            let w = u * 3 / 10;
            let h = u / 5;
            c.line(cx - w, cy - h, cx + w - t * 2, cy + h, t, col);
            c.line(cx - w, cy + h, cx + w - t * 2, cy - h, t, col);
            let a = t * 2 + 1;
            c.triangle(cx + w, cy + h, cx + w - a, cy + h - a, cx + w - a, cy + h + a / 2, col);
            c.triangle(cx + w, cy - h, cx + w - a, cy - h + a, cx + w - a, cy - h - a / 2, col);
        }
        Icon::Repeat => {
            // 闭合环路：上面一条从左到右，下面一条从右到左，右端带箭头。
            let w = u * 3 / 10;
            let h = u / 5;
            let x0 = cx - w;
            let x1 = cx + w;
            c.line(x0, cy - h, x1 - t, cy - h, t, col);
            c.line(x1, cy - h, x1, cy + h / 2, t, col);
            c.line(x1, cy + h, x0 + t, cy + h, t, col);
            c.line(x0, cy + h, x0, cy - h / 2, t, col);
            let a = t * 2 + 1;
            c.triangle(x0, cy + h, x0 + a, cy + h - a, x0 + a, cy + h + a / 2, col);
        }
        Icon::List => {
            let w = u * 3 / 10;
            let step = u / 5;
            for i in -1..=1 {
                let y = cy + i * step;
                c.circle(cx - w, y, t.max(1), col);
                c.line(cx - w + t * 2 + 2, y, cx + w, y, t, col);
            }
        }
        Icon::Lyrics => {
            // 对话气泡（歌词/文本）。
            let w = u * 3 / 5;
            let h = w * 3 / 4;
            let x = cx - w / 2;
            let y = cy - h / 2;
            c.rrect_outline(x, y, w, h, h / 4, col, 255);
            c.line(x + w / 5, cy - h / 6, x + w * 4 / 5, cy - h / 6, t / 2 + 1, col);
            c.line(x + w / 5, cy + h / 6, x + w * 3 / 5, cy + h / 6, t / 2 + 1, col);
        }
    }
}

/// A tiny two-tone “artwork” is drawn by the shell; this helper supplies a
/// readable secondary tone for a base colour.
pub fn tint(c: Pixel, t: u32) -> Pixel {
    blend_pixel(c, crate::canvas::WHITE, t)
}
