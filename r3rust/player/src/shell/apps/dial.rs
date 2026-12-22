//! Common geometry for the app face and launcher. Radii and widths are
//! Q10 screen pixels. Angles are in half-degrees, measured clockwise from 12.
use crate::canvas::Pixel;
use crate::{
    canvas::{rgb, Canvas},
    shell::{cos_q_pub, sin_q_pub},
};
pub(super) struct Dial {
    pub x: i32,
    pub y: i32,
    // The centre of an even-width asset is *between* two screen pixels.
    pub phase: i32,
}
impl Dial {
    pub fn hand(&self, c: &mut Canvas, a: i32, lo: i32, hi: i32, width: i32, ink: Pixel) {
        let a = a.rem_euclid(720);
        let deg = a / 2;
        let dx = (sin_q_pub(deg) + sin_q_pub(deg + a % 2)) / 2;
        let dy = -(cos_q_pub(deg) + cos_q_pub(deg + a % 2)) / 2;
        let radius = width.max(1024) / 2;
        let pad = (radius >> 10) + 3;
        let bounds = |d: i32| {
            let (a, b) = (lo * d / 1048576, hi * d / 1048576);
            a.min(b) - pad..=a.max(b) + pad
        };
        let inner = (radius - 512).pow(2);
        let outer = (radius + 512).pow(2);
        let ramp = (outer - inner) / 256;
        let cross_shift = self.phase * (dy - dx) / 1024;
        let along_shift = self.phase * (dy + dx) / 1024;
        for yy in bounds(dy) {
            for xx in bounds(dx) {
                let across = (xx * dy - yy * dx + cross_shift).abs();
                let along = xx * dx + yy * dy + along_shift;
                let end = along - along.clamp(lo, hi);
                if across >= radius + 512 || end.abs() >= radius + 512 {
                    continue;
                }
                let d = across * across + end * end;
                if d >= outer {
                    continue;
                }
                let alpha = if d <= inner {
                    255
                } else {
                    ((outer - d) / ramp).min(255)
                };
                c.blend(self.x + xx, self.y + yy, ink, alpha as u32);
            }
        }
    }
}
pub(super) fn hands(c: &mut Canvas, cx: i32, cy: i32, size: i32, time: &str, s: i32) {
    let Some((h, m)) = time.split_once(':') else {
        return;
    };
    let h = h.trim().parse::<i32>().unwrap_or(0).rem_euclid(12);
    let m = m
        .get(..2)
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0)
        .clamp(0, 59);
    let dial = Dial {
        x: cx,
        y: cy,
        phase: if size % 2 == 0 { 512 } else { 0 },
    };
    // The icon's SVG uses an 80-unit viewBox, including a short counterweight.
    let q = |u: i32| u * size * 1024 / 8000;
    let black = rgb(20, 22, 28);
    let orange = rgb(255, 80, 38);
    dial.hand(c, h * 60 + m, 0, q(1500), q(395), black);
    dial.hand(c, m * 12 + s / 5, 0, q(2200), q(280), black);
    dial.hand(c, s * 12, q(-600), q(2650), q(143), orange);
    dial.hand(c, 0, 0, 0, q(520), orange);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_sides_of_a_diagonal_have_partial_coverage() {
        let mut p = vec![65535; 120 * 120];
        let mut c = Canvas::new(&mut p, 120, 120, 120);
        Dial {
            x: 60,
            y: 60,
            phase: 512,
        }
        .hand(&mut c, 96, 0, 33 * 1024, 4300, 0);
        let partial = p.iter().filter(|&&x| x != 0 && x != 65535).count();
        assert!(partial > 48, "only {partial} antialiased pixels");
        assert!(p.iter().filter(|&&x| x == 0).count() > 80);
    }
    #[test]
    fn centre_and_edge_are_symmetric_at_all_launcher_sizes() {
        for size in [47, 57, 78, 100, 104, 117, 120] {
            let n = size as usize;
            let mut p = vec![0; n * n];
            let mut c = Canvas::new(&mut p, n, size, size);
            hands(&mut c, size / 2, size / 2, size, "12:00", 0);
            for row in p.chunks(n) {
                assert!(row.iter().eq(row.iter().rev()), "size {size}")
            }
            assert!(p[..n * 10 / 100 * n].iter().all(|&x| x == 0));
        }
    }
}
