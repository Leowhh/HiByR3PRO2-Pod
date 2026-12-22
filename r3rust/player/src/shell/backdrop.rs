//! A single sharp Home image feeds the tile and both directions of the
//! transition. The blurred copy belongs to that image, not to a gesture.
use super::*;
use crate::canvas::{blend_span, filter_pixel};

const WIDTH: usize = W as usize;
const HEIGHT: usize = H as usize;
const CELL: usize = 8;
const COLS: usize = WIDTH / CELL;
const ROWS: usize = HEIGHT / CELL;
pub(super) const GRID_LEN: usize = COLS * ROWS;

// Each pass has total weight 16. Even with rounding the independent red
// and blue sums fit in 12 bits. Keep green in a separate accumulator.
#[inline(always)]
fn rounded_sum(rb: u32, green: u32) -> Pixel {
    ((rb >> 4) & 0xff00ff) | ((green >> 4) & 0xff00)
}

fn filtered(src: &[Pixel], i: usize) -> Pixel {
    let lane = |mask: u32| (src[i-2] & mask) + (src[i+2] & mask) + (src[i] & mask) * 6
        + ((src[i-1] & mask) + (src[i+1] & mask)) * 4;
    rounded_sum(lane(0xff00ff) + 0x80008, lane(0xff00) + 0x800)
}

// One separable binomial pass per axis. Read the original at the centre
// of each 2x2 area, with 4% recession around the middle of the screen.
fn blur_grid(src: &[Pixel], grid: &mut [Pixel]) {
    let sample = |v: usize, size: usize| {
        (v as i32 + (v as i32 - size as i32 / 2) / 24).clamp(0, size as i32 - 1) as usize
    };
    let columns: [usize; WIDTH / 2] = std::array::from_fn(|i| sample(i * 2 + 1, WIDTH));
    let mut line = [0; COLS + 4];
    for y in 0..ROWS {
        let rows = [1, 3, 5, 7].map(|j| sample(y * CELL + j, HEIGHT) * WIDTH);
        for (x, group) in columns.chunks_exact(4).enumerate() {
            let (mut rb, mut green) = (0x80008, 0x800);
            for row in rows {
                for &sx in group {
                    let pixel = src[row + sx];
                    rb += pixel & 0xff00ff;
                    green += pixel & 0xff00;
                }
            }
            line[x + 2] = rounded_sum(rb, green);
        }
        line[0] = line[2];
        line[1] = line[2];
        line[COLS + 2] = line[COLS + 1];
        line[COLS + 3] = line[COLS + 1];
        for x in 0..COLS {
            grid[y * COLS + x] = filtered(&line, x + 2);
        }
    }
    let mut col = [0; ROWS + 4];
    for x in 0..COLS {
        for y in 0..ROWS + 4 {
            col[y] = grid[y.saturating_sub(2).min(ROWS - 1) * COLS + x];
        }
        for y in 0..ROWS {
            grid[y * COLS + x] = shade(filtered(&col, y + 2), 184);
        }
    }
}

// Pixel centres, including the half-pixel offset of an even-sized cell.
// Never broadcast a single colour into a 4x4 output square.
fn expand(grid: &[Pixel], y: usize, out: &mut [Pixel]) {
    let py = (2 * y + 1).saturating_sub(CELL);
    let top = py / (CELL * 2);
    let bottom = (top + 1).min(ROWS - 1);
    let mut row = [0; COLS];
    for (x, v) in row.iter_mut().enumerate() {
        *v = filter_pixel(
            grid[top * COLS + x],
            grid[bottom * COLS + x],
            (py % 16 * 16) as u32,
        );
    }
    out[..4].fill(row[0]);
    for (pair, group) in row.windows(2).zip(out[4..].chunks_exact_mut(CELL)) {
        // The eight exact horizontal weights are 1,3,..,15 over 16.
        // Advance the unrounded sums, never a rounded output pixel.
        let step = |mask: u32, bias: u32| {
            let a = pair[0] & mask;
            let b = pair[1] & mask;
            (15 * a + b + bias, b.wrapping_sub(a) << 1)
        };
        let (mut rb, drb) = step(0xff00ff, 0x80008);
        let (mut green, dg) = step(0xff00, 0x800);
        for pixel in group {
            *pixel = rounded_sum(rb, green);
            rb = rb.wrapping_add(drb);
            green = green.wrapping_add(dg);
        }
    }
    out[WIDTH - 4..].fill(row[COLS - 1]);
}

#[cfg(test)]
pub(super) fn prepare(src: &[Pixel], dst: &mut [Pixel]) {
    if dst.len() == GRID_LEN {
        blur_grid(src, dst);
    } else {
        let mut grid = [0; GRID_LEN];
        blur_grid(src, &mut grid);
        for (y, row) in dst.chunks_exact_mut(WIDTH).enumerate() {
            expand(&grid, y, row);
        }
    }
}

// Widget presses invalidate Home even if only the clock hand changed.
// Compare the *filtered* rows so the blur kernel and both interpolation
// neighbours are covered. A reused row is already the exact final image.
pub(super) fn refresh(src: &[Pixel], dst: &mut [Pixel], previous: &mut Vec<Pixel>) {
    if dst.len() == GRID_LEN {
        *previous = Vec::new();
        blur_grid(src, dst);
        return;
    }
    let mut grid = [0; GRID_LEN];
    blur_grid(src, &mut grid);
    let mut dirty = [true; ROWS];
    if previous.len() == GRID_LEN {
        for (y, row) in grid.chunks_exact(COLS).enumerate() {
            dirty[y] = row != &previous[y * COLS..(y + 1) * COLS];
        }
    }
    for (y, row) in dst.chunks_exact_mut(WIDTH).enumerate() {
        let top = (2 * y + 1).saturating_sub(CELL) / (CELL * 2);
        if dirty[top] || dirty[(top + 1).min(ROWS - 1)] {
            expand(&grid, y, row);
        }
    }
    previous.clear();
    previous.extend_from_slice(&grid);
}

// The tile retains square proportions while its glyph is visible. A small
// delay in centre motion lets its silhouette cover the original Home slot.
pub(super) fn tile(r: Rect) -> bool {
    matches!(r.w, 120 | 128)
        && r.w == r.h
        && r.x >= 0
        && r.y >= 0
        && r.x + r.w <= W
        && r.y + r.h <= H
}
pub(super) fn shape(slot: Rect, window: Rect, p: i32) -> Rect {
    if !tile(slot) {
        return lerp_rect(slot, window, p);
    }
    let travel = p - p * (1024 - p) / 2048;
    let w = lerp(slot.w, window.w, p);
    let h = lerp(w, lerp(slot.h, window.h, p), ((p - 270) * 3).clamp(0, 1024));
    Rect {
        x: lerp(slot.x + slot.w / 2, window.x + window.w / 2, travel) - w / 2,
        y: lerp(slot.y + slot.h / 2, window.y + window.h / 2, travel) - h / 2,
        w,
        h,
    }
}
pub(super) fn blur(p: i32) -> i32 {
    (p * 255 / 560).clamp(0, 255)
}
pub(super) fn content(p: i32) -> i32 {
    let t = ((p - 160) * 255 / 260).clamp(0, 255);
    t * t * (765 - 2 * t) / (255 * 255)
}
pub(super) fn window_radius(w: i32, content: i32) -> i32 {
    lerp(w * 28 / 100, radius(w), content * 1024 / 255)
}
pub(super) fn radius(w: i32) -> i32 {
    ((W - w) * 32 / (W - 324)).clamp(0, 34).min(w / 4)
}
pub(super) fn interior(r: Rect, inset: i32) -> (Rect, i32) {
    (r, inset.clamp(0, r.w.min(r.h).max(0) / 2))
}

impl Surface {
    pub(super) fn window(&self) -> Rect {
        shape(
            self.rect,
            Rect {
                x: 0,
                y: 0,
                w: W,
                h: H,
            },
            self.p.clamp(0, 1024),
        )
    }
}

impl Shell {
    pub(super) fn ensure_backdrop(&mut self, font: &mut Text) {
        if self.home_snap.is_none() {
            self.render_home_snapshot(font);
        } else if self.home_dim_snap.is_none() {
            // A pressure trim can evict just the blurred copy.
            let mut dim = self.take_home_buffer(true);
            refresh(self.home_snap.as_ref().unwrap(), &mut dim, &mut self.home_filter);
            self.home_dim_snap = Some(dim);
        }
    }
    pub(super) fn draw_tile(&self, c: &mut Canvas, slot: Rect, r: Rect, radius: i32) {
        if let Some(home) = &self.home_snap {
            c.blit_home_tile(
                home,
                (slot.x as usize, slot.y as usize),
                slot.w as usize,
                (r.x, r.y, r.w, r.h),
                radius,
            );
        }
    }

    pub(super) fn desktop_paper<'a>(
        &self,
        gradient: &'a mut [Pixel; HEIGHT],
    ) -> (&'a [Pixel], &'a [Pixel]) {
        let paper = self.prefs.get("paper");
        // Borrow the same resident pixels as the launcher. Solid and album
        // wallpapers require only a single colour per scanline.
        match paper {
            2 => (&[], gradient),
            4 => {
                *gradient = apps::icons::art_strip(self);
                (&[], gradient)
            }
            3 | 5 => (apps::icons::landscape(paper == 5), &[]),
            _ => (apps::icons::sky(), &[]),
        }
    }

    pub(super) fn draw_backdrop(
        &self,
        c: &mut Canvas,
        amount: i32,
        cover: Option<(Rect, i32)>,
        lifted: Option<Rect>,
    ) {
        let (Some(bright), Some(soft)) = (&self.home_snap, &self.home_dim_snap) else {
            return;
        };
        let (rect, radius) = cover.unwrap_or((Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        }, 0));
        if amount == 0 || (amount == 255 && soft.len() != GRID_LEN) {
            let src = if amount == 0 { bright } else { soft };
            c.blit_around(src, rect.x, rect.y + radius, rect.w, rect.h - radius * 2);
            return;
        }
        // Resample the sharp layer towards the prefiltered layer's scale.
        // A contiguous span needs two sequential loads and one store per
        // pixel. Split once per frame, including each clamped edge sample.
        let shift = |i: i32, size: i32| {
            ((i - size / 2) * amount / (24 * 255) + i).clamp(0, size - 1) as usize
        };
        // Up to ten cloned edge pixels per side use a constant input.
        // Keep those out of the span loop (one run per skipped column).
        let left = (0..WIDTH).take_while(|&x| shift(x as i32, W) == 0).count() - 1;
        let right = WIDTH + 1 - (0..WIDTH).rev()
            .take_while(|&x| shift(x as i32, W) == WIDTH - 1).count();
        let mut spans = [(0, 0, 0); 21];
        let mut count = 0;
        let mut start = left;
        let mut first = 0;
        for x in left + 1..=right {
            let next = shift(x as i32, W);
            if x == right || next != first + (x - start) {
                spans[count] = (start, x, first);
                count += 1;
                start = x;
                first = next;
            }
        }
        let mut scratch = [0; WIDTH];
        // A long or diagonal return can uncover the original icon. Replace
        // just that slot on the sharp layer. Never mutate the source of the
        // moving tile, or erase an inset album cover from a widget.
        let mut strip = [0; HEIGHT];
        let mut patched = [0; WIDTH];
        let vacant = lifted
            .filter(|r| r.w == 120 && tile(*r) && amount < 255)
            .map(|r| (r, self.desktop_paper(&mut strip)));
        let weight = (amount + (amount >> 7)) as u32;
        for y in 0..H {
            let dst = &mut c.buf[y as usize * c.stride..][..WIDTH];
            let sy = shift(y, H);
            let mut sharp = &bright[sy * WIDTH..][..WIDTH];
            if let Some((r, (wall, colors))) = vacant {
                if (r.y..r.y + r.h).contains(&(sy as i32)) {
                    patched.copy_from_slice(sharp);
                    let x = r.x as usize;
                    let part = &mut patched[x..x + r.w as usize];
                    if wall.is_empty() {
                        part.fill(colors[sy]);
                    } else {
                        part.copy_from_slice(&wall[sy * WIDTH + x..][..r.w as usize]);
                    }
                    sharp = &patched;
                }
            }
            let dim = if soft.len() == GRID_LEN {
                expand(soft, y as usize, &mut scratch);
                &scratch[..]
            } else {
                &soft[y as usize * WIDTH..][..WIDTH]
            };
            let mut paint = |lo: usize, hi: usize| {
                if lo >= hi {
                    return;
                }
                if amount == 255 {
                    dst[lo..hi].copy_from_slice(&dim[lo..hi]);
                    return;
                }
                for x in lo..left.min(hi) {
                    dst[x] = filter_pixel(sharp[0], dim[x], weight);
                }
                for &(x0, x1, src) in &spans[..count] {
                    if x0 >= hi { break; }
                    if x1 <= lo { continue; }
                    let a = x0.max(lo);
                    let b = x1.min(hi);
                    let first = src + (a - x0);
                    blend_span(&mut dst[a..b], &sharp[first..first + (b - a)], &dim[a..b], weight);
                }
                for x in right.max(lo)..hi {
                    dst[x] = filter_pixel(sharp[WIDTH - 1], dim[x], weight);
                }
            };
            if y >= rect.y && y < rect.y + rect.h {
                // Use the same pixel-centre test as draw_window_rows. Keep
                // the antialiased rim, even at the roundest tile handoff.
                let ly = (rect.y + radius - y).max(y - (rect.y + rect.h - radius) + 1);
                let pad = if ly > 0 {
                    let d = (2 * radius - 1).pow(2) - (2 * ly - 1).pow(2) - 1;
                    radius - (crate::canvas::isqrt(d.max(0) as u32) as i32 + 1) / 2
                } else { 0 };
                paint(0, (rect.x + pad).clamp(0, W) as usize);
                paint((rect.x + rect.w - pad).clamp(0, W) as usize, WIDTH);
            } else {
                paint(0, WIDTH);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::WHITE;

    #[test]
    fn packed_blur_matches_independent_channels_at_every_interpolation_step() {
        use crate::canvas::{components, from_components, mix256};
        let src: Vec<_> = (0..WIDTH * HEIGHT)
            .map(|i| (i as u32).wrapping_mul(0x875a39) & 0xffffff)
            .collect();
        let sample = |i: i32, n: i32| (i + (i - n / 2) / 24).clamp(0, n - 1) as usize;
        let weighted = |values: &[(Pixel, u32)]| {
            let mut s = [8; 3];
            for &(v, w) in values {
                for (acc, c) in s.iter_mut().zip(components(v)) { *acc += c * w; }
            }
            from_components(s[0] / 16, s[1] / 16, s[2] / 16)
        };
        let mut grid = vec![0; GRID_LEN];
        for y in 0..ROWS {
            for x in 0..COLS {
                let group = std::array::from_fn::<_, 16, _>(|i| {
                    let sx = sample((x * 8 + i % 4 * 2 + 1) as i32, W);
                    let sy = sample((y * 8 + i / 4 * 2 + 1) as i32, H);
                    (src[sy * WIDTH + sx], 1)
                });
                grid[y * COLS + x] = weighted(&group);
            }
        }
        for vertical in [false, true] {
            let old = grid.clone();
            for (i, out) in grid.iter_mut().enumerate() {
                let taps = [(-2, 1), (-1, 4), (0, 6), (1, 4), (2, 1)].map(|(d, w)| {
                    let x = (i % COLS).saturating_add_signed(if vertical { 0 } else { d }).min(COLS - 1);
                    let y = (i / COLS).saturating_add_signed(if vertical { d } else { 0 }).min(ROWS - 1);
                    (old[y * COLS + x], w)
                });
                *out = weighted(&taps);
                if vertical { *out = shade(*out, 184); }
            }
        }
        let mut actual = vec![0; src.len()];
        prepare(&src, &mut actual);
        for (i, &px) in actual.iter().enumerate() {
            let x = (2 * (i % WIDTH) + 1).saturating_sub(8);
            let y = (2 * (i / WIDTH) + 1).saturating_sub(8);
            let col = |u: usize| {
                let at = |v: usize| grid[v.min(ROWS - 1) * COLS + u.min(COLS - 1)];
                mix256(at(y / 16), at(y / 16 + 1), (y % 16 * 16) as u32)
            };
            assert_eq!(px, mix256(col(x / 16), col(x / 16 + 1), (x % 16 * 16) as u32), "i={i}");
        }
    }

    #[test]
    fn refreshed_blur_matches_full_expand_after_updates_reuse_and_pressure() {
        let mut h = Shell::new();
        let mut bright = vec![0x285994; WIDTH * HEIGHT];
        let mut expected = vec![0; bright.len()];
        for (i, y) in [0, 358, 358, 716, 91, 256, 513].into_iter().enumerate() {
            h.invalidate_home();
            if i == 4 { h.mem_available_kb = Some(8000); }
            else { h.mem_available_kb = Some(17000); }
            bright[y * WIDTH..(y + 4) * WIDTH].fill(WHITE);
            let mut dim = h.take_home_buffer(true);
            refresh(&bright, &mut dim, &mut h.home_filter);
            if i == 4 {
                assert_eq!(dim.len(), GRID_LEN);
                assert!(h.home_filter.is_empty());
            } else {
                prepare(&bright, &mut expected);
                assert!(dim == expected, "stale blur on pass {i}");
            }
            h.home_dim_snap = Some(dim);
            if i == 5 { h.home_dim_snap = None; }
        }
    }

    #[test]
    fn soft_grid_reconstructs_subcell_edges_and_pressure_keeps_exact_pixels() {
        let mut h = Shell::new();
        let mut bright = vec![0; WIDTH * HEIGHT];
        for (y, row) in bright.chunks_exact_mut(WIDTH).enumerate() {
            if y >= HEIGHT / 2 {
                row[WIDTH / 2..].fill(WHITE);
            }
        }
        let mut full = vec![0; bright.len()];
        prepare(&bright, &mut full);
        let ramp = |i: usize| full[400 * WIDTH + i];
        let vertical = |i: usize| full[i * WIDTH + 300];
        for start in [232, 236, 240, 244] {
            assert!(ramp(start) < ramp(start + 3));
            assert!(vertical(start + 120) < vertical(start + 123));
        }
        h.home_snap = Some(bright);
        h.mem_available_kb = Some(8000);
        let mut font = Text::load().unwrap();
        h.ensure_backdrop(&mut font);
        assert_eq!(h.home_dim_snap.as_ref().unwrap().len(), GRID_LEN);
        let mut out = vec![0; WIDTH * HEIGHT];
        h.draw_backdrop(&mut Canvas::new(&mut out, WIDTH, W, H), 255, None, None);
        assert!(full == out);
    }

    #[test]
    fn shifted_backdrop_matches_scalar_coordinates_with_clamped_edges_and_occlusion() {
        let mut h = Shell::new();
        let src: Vec<Pixel> = (0..W * H).map(|i| i as u32 * 41).collect();
        h.home_dim_snap = Some(src.iter().rev().copied().collect());
        h.home_snap = Some(src);
        let stride = WIDTH + 7;
        let mut dst = vec![0; stride * HEIGHT];
        for amount in [1, 39, 127, 128, 212, 254] {
            let skip = Rect { x: 39, y: 27, w: 173, h: 325 };
            dst.fill(0xdeadbeef);
            h.draw_backdrop(&mut Canvas::new(&mut dst, stride, W, H), amount, Some((skip, 0)), None);
            let at = |i: i32, n: i32| {
                (i + (i - n / 2) * amount / 6120).clamp(0, n - 1) as usize
            };
            for (i, &pixel) in dst.iter().enumerate() {
                let (x, y) = ((i % stride) as i32, (i / stride) as i32);
                let expected = if x >= W || skip.contains(x, y) {
                    0xdeadbeef
                } else {
                    let a = h.home_snap.as_ref().unwrap()[at(y, H) * WIDTH + at(x, W)];
                    let b = h.home_dim_snap.as_ref().unwrap()[(y * W + x) as usize];
                    crate::canvas::blend_pixel(a, b, amount as u32)
                };
                assert_eq!(pixel, expected, "({x},{y}) blur={amount}");
            }
        }
    }

    #[test]
    fn reversible_backdrop_has_exact_endpoints_and_skips_only_covered_pixels() {
        let mut h = Shell::new();
        h.home_snap = Some(vec![WHITE; WIDTH * HEIGHT]);
        h.home_dim_snap = Some(vec![0; WIDTH * HEIGHT]);
        let stride = WIDTH + 13;
        let cover = Rect {
            x: 94,
            y: 121,
            w: 288,
            h: 462,
        };
        let render = |amount| {
            let mut dst = vec![91; stride * HEIGHT];
            h.draw_backdrop(
                &mut Canvas::new(&mut dst, stride, W, H),
                amount,
                Some((cover, 0)),
                None,
            );
            for (y, row) in dst.chunks_exact(stride).enumerate() {
                for (x, &px) in row.iter().enumerate() {
                    let skip = x >= WIDTH || cover.contains(x as i32, y as i32);
                    let expected = if skip {
                        91
                    } else if amount == 0 {
                        WHITE
                    } else {
                        filter_pixel(WHITE, 0, (amount + (amount >> 7)) as u32)
                    };
                    assert_eq!(px, expected, "x={x} y={y} amount={amount}");
                }
            }
            dst
        };
        let first = render(112);
        assert!(render(0)[0] > first[0] && render(255)[0] < first[0]);
        assert!(first == render(112));
    }

    #[test]
    fn tile_path_hits_both_endpoints_and_borrows_the_actual_slot() {
        let slot = Rect {
            x: 292,
            y: 486,
            w: 120,
            h: 120,
        };
        let full = Rect {
            x: 0,
            y: 0,
            w: W,
            h: H,
        };
        assert!(shape(slot, full, 0) == slot && shape(slot, full, 1024) == full);
        let r = shape(slot, full, 140);
        assert!(r.w > slot.w && r.w == r.h);
        assert_eq!((content(140), content(420)), (0, 255));
        let mut h = Shell::new();
        let mut src = vec![0; WIDTH * HEIGHT];
        for y in 486..606 {
            src[y * WIDTH + 292..y * WIDTH + 412].fill(WHITE);
        }
        h.home_snap = Some(src);
        let mut out = vec![0; WIDTH * HEIGHT];
        h.prefs.set("paper", 2);
        h.home_dim_snap = Some(vec![0; WIDTH * HEIGHT]);
        h.draw_backdrop(
            &mut Canvas::new(&mut out, WIDTH, W, H),
            80,
            None,
            Some(slot),
        );
        assert!(out.iter().all(|&v| v == 0));
        h.draw_tile(&mut Canvas::new(&mut out, WIDTH, W, H), slot, r, 34);
        for y in r.y + 34..r.y + r.h - 34 {
            assert!(out[(y * W + r.x) as usize..][..r.w as usize]
                .iter()
                .all(|&v| v == WHITE));
        }
    }
}
