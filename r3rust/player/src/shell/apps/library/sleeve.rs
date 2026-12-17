//! Perspective projection for Cover Flow. Height varies linearly across
//! the projected plane, the horizontal texture coordinate is perspective-correct.
use super::*;
use crate::canvas::{blend565, shade};
pub(super) fn draw(c: &mut Canvas, src: &[u16], dx: i32, step: i32, bg: u16) {
    let n = GRID_COVER as usize;
    if src.len() < n * n {
        return;
    }
    let side = dx.signum();
    let d = dx.abs();
    let turn = (d * 1024 / step).min(1024);
    let depth = ((d - step).max(0) * 1024 / step).min(3072);
    let offset = if d < step {
        d - (d * d * 96) / (step * step)
    } else {
        158 + depth * 49 / 1024
    };
    let mid = 240 + side * offset;
    let width = 248 - 142 * turn / 1024 - 9 * depth / 1024;
    let height = 248 - 57 * turn / 1024 - 13 * depth / 1024;
    let yaw = side * 36 * turn / 1024;
    let left = mid - width / 2;
    let h0 = height - yaw;
    let h1 = height + yaw;
    let dim = (255 - 33 * turn / 1024 - 39 * depth / 1024) as u32;
    let edge = if turn < 1024 { 5 } else { 2 };
    let center = 246;
    for x in left.max(0)..(left + width).min(W) {
        let u = x - left;
        let scale = (width - u) * h0 + u * h1;
        let h = scale / width;
        let sx = ((u * h1 * GRID_COVER) / scale).min(GRID_COVER - 1) as usize;
        let xdist = u.min(width - u - 1);
        let corner = if xdist < edge {
            edge - crate::canvas::isqrt((edge * edge - (edge - xdist) * (edge - xdist)) as u32)
                as i32
        } else {
            0
        };
        let top = center - h / 2;
        let inc = (GRID_COVER << 16) / h;
        let mut v = inc * corner;
        let light = dim.saturating_sub((turn * (width - xdist * 2) / (width * 40)) as u32);
        for dy in corner..h - corner {
            let raw = src[(v >> 16) as usize * n + sx];
            let mut px = if light >= 255 { raw } else { shade(raw, light) };
            if xdist == 0 || dy == corner || dy == h - 1 - corner {
                px = blend565(px, 0xffff, 45)
            }
            c.put(x, top + dy, px);
            v += inc;
        }
        // Reflection follows the actual lower edge, including tilt.
        let y0 = top + h + 2;
        for j in corner..(403 - y0).min(52) {
            let sy = GRID_COVER - 1 - j * GRID_COVER / h;
            let px = src[sy as usize * n + sx];
            let a = (52 - j) * (52 - j) * dim as i32 / 8800;
            c.put(x, y0 + j, blend565(bg, px, a as u32));
        }
    }
}
#[test]
fn projected_cards_clip_to_stage_and_keep_guards() {
    let mut pixels = vec![0u16; 484 * 720];
    let img = vec![0xeeee; GRID_COVER as usize * GRID_COVER as usize];
    for dx in (-1016..=1016).step_by(13) {
        draw(
            &mut Canvas::new(&mut pixels, 484, 480, 720),
            &img,
            dx,
            254,
            0,
        );
    }
    assert!(pixels.chunks(484).all(|r| r[480..].iter().all(|&p| p == 0)));
    assert!(pixels[403 * 484..].iter().all(|&p| p == 0));
    assert_ne!(pixels[246 * 484 + 240], 0);
}
