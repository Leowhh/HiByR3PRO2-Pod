//! One opaque square per active wallpaper, in settings PAPERS order.
//! Corners are masked by the destination, including round artist thumbnails.
use crate::canvas::{art_pixel, components, from_components, Pixel, ART_BYTES};

// Persisted IDs must survive backup/restore. The retired ID 1 falls back to 0.
pub(crate) const PAPER_IDS: [i32; 5] = [0, 2, 3, 4, 5];
const CELL: i32 = 336;
const EDGE: usize = CELL as usize;
const BYTES: usize = EDGE * EDGE * ART_BYTES;
const COUNT: usize = PAPER_IDS.len();
static LOCAL: &[u8; BYTES * COUNT] = include_bytes!("../../assets/covers/local-art.rgb");

// Sample the plum sky and turntable directly, even before a track is loaded.
pub(crate) const FOLLOW_PALETTE: (Pixel, Pixel) = {
    let start = variant(4) * EDGE * EDGE;
    (art_pixel(LOCAL, start + 211 * EDGE + 47), art_pixel(LOCAL, start + 262 * EDGE + 184))
};

pub(crate) const fn variant(paper: i32) -> usize {
    let mut i = 0;
    while i < COUNT {
        if PAPER_IDS[i] == paper { return i; }
        i += 1;
    }
    0
}

pub(crate) fn preview(paper: i32) -> &'static [Pixel] {
    use std::sync::OnceLock;
    static SMALL: [OnceLock<Vec<Pixel>>; COUNT] = [const { OnceLock::new() }; COUNT];
    SMALL[variant(paper)].get_or_init(|| render_default(paper, 52, 52))
}

pub(crate) fn render_default(paper: i32, w: i32, h: i32) -> Vec<Pixel> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let start = variant(paper) * BYTES;
    let cell = &LOCAL[start..start + BYTES];
    if w == CELL && h == CELL {
        return cell.chunks_exact(ART_BYTES).map(|p| art_pixel(p, 0)).collect();
    }
    let mut out = vec![Pixel::default(); (w * h) as usize];
    for dy in 0..h {
        let y0 = dy * CELL / h;
        let y1 = ((dy + 1) * CELL / h).max(y0 + 1).min(CELL);
        for dx in 0..w {
            let x0 = dx * CELL / w;
            let x1 = ((dx + 1) * CELL / w).max(x0 + 1).min(CELL);
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let [r, g, b] = components(art_pixel(cell, (y * CELL + x) as usize));
                    sr += r;
                    sg += g;
                    sb += b;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            let avg = |sum| (sum + n / 2) / n;
            out[(dy * w + dx) as usize] = from_components(avg(sr), avg(sg), avg(sb));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_sleeve_keeps_native_precision_down_to_the_preview() {
        let master = include_bytes!("../../assets/covers/local-art.rgb");
        for (slot, id) in [0, 2, 3, 4, 5].into_iter().enumerate() {
            let large = super::render_default(id, 336, 336);
            for (i, &pixel) in large.iter().enumerate() {
                let j = 3 * (slot * large.len() + i);
                assert_eq!(pixel, crate::canvas::rgb(master[j] as u32,
                    master[j + 1] as u32, master[j + 2] as u32));
            }
            let preview = super::preview(id);
            let mut sum = [0u32; 3];
            for row in large.chunks_exact(336).take(6) {
                for &pixel in &row[..6] {
                    for (s, v) in sum.iter_mut().zip(crate::canvas::channels(pixel)) {
                        *s += u32::from(v);
                    }
                }
            }
            assert_eq!(crate::canvas::channels(preview[0]), sum.map(|s| ((s + 18) / 36) as u8));
        }
    }

    #[test]
    fn wallpapers_have_distinct_sleeves_and_unknown_ids_use_the_lake() {
        let covers = super::PAPER_IDS.map(|id| super::render_default(id, 52, 52));
        for (i, cover) in covers.iter().enumerate() {
            assert_eq!(cover.len(), 52*52);
            assert!(!covers[..i].contains(cover));
        }
        for bad in [-1, 1, 6, i32::MAX] {
            assert!(super::render_default(bad,52,52) == covers[0]);
            assert!(std::ptr::eq(super::preview(bad), super::preview(0)));
        }
        let lake = super::render_default(0,336,336);
        // Sunset, black record and orange centre label.
        assert!(crate::canvas::channels(lake[0])[0] >> 3 > 26);
        assert!(crate::canvas::channels(lake[100*336+168])[0] >> 3 < 8);
        assert!(crate::canvas::channels(lake[168*336+145])[0] >> 3 > 26);
    }
}
