//! Printed jacket edges. Keep type locked to the output pixel grid instead
//! of resampling the letters independently with every projected column.
use super::*;
use crate::canvas::{blend_pixel, mix256, WHITE};

const CY: i32 = 237;
const ROWS: usize = 22;
const STRIDE: usize = 384;
const FONT: f32 = 24.; // Two samples per pixel, about nine pixels per CJK glyph.
const BASELINE: i32 = 17;
const PAD: i32 = 2;
const LABEL_TOP: i32 = 26;
const LABEL_BOTTOM: i32 = 22;
const INK: Pixel = 0x25231f;

// The intermediate stores only glyph coverage. Supplying it directly avoids
// three-channel blending into a temporary white-on-black bitmap.
const COVERAGE: [Pixel; 256] = {
    let mut lut = [0; 256];
    let mut i = 0;
    while i < 256 {
        lut[i] = i as Pixel;
        i += 1;
    }
    lut
};

fn print(mask: &mut [Pixel], f: &mut Text, name: &str, artist: &str, length: i32) -> usize {
    let width = (2 * length).min(STRIDE as i32);
    let mut label = Canvas::new(mask, STRIDE, width, ROWS as i32);
    let mut line = String::new();
    f.ellipsize_into(name, FONT, width, &mut line);
    f.draw_on_solid(&mut label, 0, BASELINE, &line, FONT, &COVERAGE);
    let end = f.width(&line, FONT);
    let next = end + 20;
    if width - next >= 44 && !artist.is_empty() && artist != name {
        f.ellipsize_into(artist, FONT, width - next, &mut line);
        f.draw_on_solid(&mut label, next, BASELINE, &line, FONT, &COVERAGE);
    }
    end as usize
}

// Average the four samples *before* darkening thin strokes. The boost is
// stronger for the title, but leaves both the paper and solid ink intact.
#[inline(always)]
fn coverage(mask: &[Pixel], at: usize, title: bool) -> u32 {
    let sum = mask[at] + mask[at + 1] + mask[at + STRIDE] + mask[at + STRIDE + 1];
    let a = (sum + 2) >> 2;
    if title {
        (a + (a >> 2)).min(255)
    } else {
        a
    }
}

pub(super) fn draw(
    c: &mut Canvas,
    src: &[Pixel],
    x0: i32,
    x1: i32,
    h0: i32,
    h1: i32,
    opacity: u32,
    f: &mut Text,
    name: &str,
    artist: &str,
) {
    let w = x1 - x0;
    if w <= 0 || x0 >= W || x1 <= 0 || opacity == 0 {
        return;
    }
    let h = h0.min(h1);
    let y0 = CY - h / 2;
    let length = (h - LABEL_TOP - LABEL_BOTTOM).clamp(0, STRIDE as i32 / 2);
    // A single strip is reused through the call, never retained per album.
    let mut mask = [0; ROWS * STRIDE];
    let legibility = ((w - 10) * 64).clamp(0, 256) as u32;
    let title_end = if legibility != 0 && length >= 16 {
        print(&mut mask, f, name, artist, length)
    } else {
        0
    };
    // Use a quiet, album-tinted stock. High contrast artwork behind tiny
    // letters otherwise splits up their stems as the spine moves.
    let swatch = src
        .get((GRID_COVER * GRID_COVER / 2 + 20) as usize)
        .copied()
        .unwrap_or(0xdbcdb7);
    let stock = mix256(0xf5efe2, swatch, 17);
    for x in x0.max(0)..x1.min(W) {
        let u = x - x0;
        let height = h0 + (h1 - h0) * u / w;
        let edge = u == 0 || u == w - 1;
        let top = CY - height / 2 + i32::from(edge);
        let end = CY - height / 2 + height - i32::from(edge);
        let paper = if edge {
            mix256(stock, 0x554f46, 91)
        } else if u == 1 {
            mix256(stock, WHITE, 112)
        } else {
            stock
        };
        // Clockwise rotation, two source rows per panel column. A changing
        // perspective can shift the top edge but never shears a character.
        let sy = ROWS as i32 / 2 - 2 + w - 2 * u;
        let printed = legibility > 0
            && (PAD..w - PAD).contains(&u)
            && (0..ROWS as i32 - 1).contains(&sy);
        let base = sy.max(0) as usize * STRIDE;
        let dx = 2 * u + 1 - w;
        for y in top..end {
            let v = y - y0;
            let mut px = paper;
            if (LABEL_TOP..LABEL_TOP + length).contains(&v) && printed {
                let at = (v - LABEL_TOP) as usize * 2;
                let ink = coverage(&mask, base + at, at < title_end);
                if ink != 0 {
                    px = blend_pixel(paper, INK, ink * legibility >> 8);
                }
            } else if y == top {
                px = mix256(px, WHITE, 165);
            } else if (9..=17).contains(&v) {
                let d2 = dx * dx + (2 * (v - 13)).pow(2);
                let alpha = ((36 - d2) * 12).clamp(0, 255) as u32;
                px = blend_pixel(px, 0xc54624, alpha);
            } else if dx.abs() <= w - 6 && matches!(h - v, 8 | 10 | 11 | 14) {
                px = 0x302d2b;
            }
            if opacity == 255 {
                c.put(x, y, px);
            } else {
                c.blend(x, y, px, opacity);
            }
        }
    }
}

#[test]
fn print_coverage_preserves_fine_strokes_and_title_weight() {
    let mut mask = [0; 2 * STRIDE];
    assert_eq!(coverage(&mask, 0, true), 0);
    mask[0] = 255;
    assert_eq!(coverage(&mask, 0, false), 64);
    assert_eq!(coverage(&mask, 0, true), 80);
    mask.fill(255);
    assert_eq!(coverage(&mask, STRIDE - 2, true), 255);
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn long_labels_leave_paper_between_ink_edges_and_end_marks() {
    let mut f = Text::load().unwrap();
    for w in 8..=16 {
        let h = 206;
        let y0 = CY - h / 2;
        let mut render = |name: &str, artist: &str| {
            let mut pixels = vec![0; (w * H) as usize];
            let mut c = Canvas::new(&mut pixels, w as usize, w, H);
            draw(&mut c, &[], 0, w, h, h + 3, 255, &mut f, name, artist);
            pixels
        };
        let paper = render("", "");
        for title in ["红玫瑰", "Playing Écho 夜曲 01 — Live in Concert (Deluxe Edition)"] {
            let label = render(title, "An artist with a very long name");
            let mut found = false;
            for (i, (a, b)) in label.iter().zip(&paper).enumerate() {
                if a == b {
                    continue;
                }
                found = true;
                let x = i as i32 % w;
                let y = i as i32 / w - y0;
                assert!((2..w - 2).contains(&x));
                assert!((26..h - 22).contains(&y));
            }
            assert_eq!(found, w > 10);
        }
    }
}
