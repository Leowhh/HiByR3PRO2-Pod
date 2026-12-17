//! Same integer renderer in the Cargo build script and the player.
//! Changing the art or requesting another size always has a scalar fallback.
use crate::canvas::{Canvas, mix, rgb, shade};

// These are optimisation hints, not layout constants. Unexpected sizes,
// non-square images and styles outside the hash cycle render normally.
pub(crate) const SIZES: [i32; 6] = [60, 64, 130, 150, 208, 336];
pub(crate) const VARIANTS: usize = 6;

pub(crate) fn art_style_for_hash(h: u32) -> usize {
    (h % 3 * 6 + h % 6) as usize
}

pub(crate) fn palette_for_style(style: usize) -> (u16, u16) {
    const PAL: [(u16, u16); 6] = [
        (rgb(255, 190, 120), rgb(62, 40, 118)),
        (rgb(110, 231, 216), rgb(26, 58, 118)),
        (rgb(255, 130, 180), rgb(70, 38, 118)),
        (rgb(255, 205, 120), rgb(148, 50, 58)),
        (rgb(120, 200, 255), rgb(20, 80, 92)),
        (rgb(200, 160, 255), rgb(118, 48, 40)),
    ];
    PAL[style % 6]
}

pub(crate) fn render_style(style: usize, w: i32, h: i32, fast: bool) -> Vec<u16> {
    if w <= 0 || h <= 0 { return Vec::new(); }
    let n = w.max(h);
    let mut out = vec![0u16; (w * h) as usize];
    let (vivid, deep) = palette_for_style(style);
    let variant = style / 6;
    let mid = mix(deep, vivid, 120);
    let end = shade(deep, 80);
    const DITHER: [[i32; 2]; 2] = [[0, 2], [3, 1]];
    if fast {
        // Pixels on each 3*x+5*y diagonal share the same integer quotient.
        let span = w*3 + h*5;
        let level: Vec<_> = (0..span).map(|i| (i*255/span) as u8).collect();
        let palette: [u16; 256] = std::array::from_fn(|t| mix(mid, end, t as u32));
        for (y, row) in out.chunks_exact_mut(w as usize).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                let t = level[3*x+5*y] as i32 + DITHER[y&1][x&1] - 2;
                *pixel = palette[t.clamp(0,255) as usize];
            }
        }
    } else {
        for y in 0..h {
            for x in 0..w {
                let mut t = (x * 3 + y * 5) * 255 / (w * 3 + h * 5);
                t += DITHER[(y & 1) as usize][(x & 1) as usize] - 2;
                out[(y * w + x) as usize] = mix(mid, end, t.clamp(0, 255) as u32);
            }
        }
    }
    {
        let mut cv = Canvas::new(&mut out, w as usize, w, h);
        let light = mix(0xffff, vivid, 90);
        match variant {
            0 => {
                cv.circle_aa(n * 3 / 4, n * 2 / 5, n * 2 / 5, shade(vivid, 210));
                cv.circle_aa(n / 3, n * 3 / 5, n / 5, shade(deep, 180));
                if fast { cv.ring_spans(n / 2, n / 2, n / 3, (n / 120).max(2), light); }
                else { cv.ring(n / 2, n / 2, n / 3, (n / 120).max(2), light); }
                cv.line(n / 10, n * 9 / 10, n * 9 / 10, n / 10, (n / 90).max(2), light);
            }
            1 => {
                cv.line(n / 8, n * 7 / 8, n * 7 / 8, n / 8, (n / 9).max(8), shade(vivid, 220));
                cv.circle_aa(n / 4, n / 4, n / 6, shade(deep, 210));
                if fast { cv.ring_spans(n * 3 / 4, n * 3 / 4, n / 5, (n / 110).max(2), light); }
                else { cv.ring(n * 3 / 4, n * 3 / 4, n / 5, (n / 110).max(2), light); }
                cv.circle_aa(n * 3 / 4, n / 4, n / 12, light);
            }
            _ => {
                cv.circle_aa(n * 2 / 5, n * 2 / 5, n / 3, shade(vivid, 215));
                cv.circle_aa(n * 3 / 5, n * 3 / 5, n / 4, shade(deep, 200));
                cv.line(0, n / 2, n, n / 2, (n / 100).max(2), light);
                cv.circle_aa(n * 3 / 4, n / 4, n / 12, mix(0xffff, vivid, 60));
            }
        }
    }
    let square = |i: i32, n: i32| ((i - n / 2) * 200 / n).pow(2);
    let xs = fast.then(|| (0..w).map(|x| square(x,w)).collect::<Vec<_>>());
    for y in 0..h {
        let vy2 = square(y,h);
        for x in 0..w {
            let vx2 = xs.as_ref().map_or_else(|| square(x,w), |x2| x2[x as usize]);
            let v = (vx2 + vy2) / 100;
            if v > 80 {
                let i = (y * w + x) as usize;
                out[i] = shade(out[i], 255 - ((v - 80).min(140) as u32 * 80 / 140));
            }
        }
    }
    out
}
