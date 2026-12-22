//! The moving window and its saved preview use the same pixel centres.
//! Drawing a packed preview uses two temporary scanlines. Only a full-size
//! launch frame needs to be unpacked for editing the status and grip strips.
use super::{div255, isqrt, Canvas, Pixel, PIXEL_BYTES};

const WIDTH: usize = 480;
const HEIGHT: usize = 720;

#[derive(Default)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
pub(crate) struct WindowPreview {
    pixels: Vec<Pixel>,
    runs: Vec<u32>,
    size: (usize, usize),
    tried_pack: bool,
}

impl From<Vec<Pixel>> for WindowPreview {
    fn from(pixels: Vec<Pixel>) -> Self {
        Self { pixels, size: (WIDTH, HEIGHT), ..Self::default() }
    }
}

impl WindowPreview {
    pub fn bytes(&self) -> usize {
        (self.pixels.capacity() + self.runs.capacity()) * PIXEL_BYTES
    }

    pub fn raw(&self) -> Option<&Vec<Pixel>> {
        self.runs.is_empty().then_some(&self.pixels)
    }

    pub fn raw_mut(&mut self) -> Option<&mut Vec<Pixel>> {
        if !self.runs.is_empty() { return None; }
        self.tried_pack = false;
        Some(&mut self.pixels)
    }

    // Evicting a cold frame must never fault a full screen back in.
    pub fn into_raw(self) -> Option<Vec<Pixel>> {
        self.runs.is_empty().then_some(self.pixels)
    }

    pub fn restore(&mut self) {
        if self.runs.is_empty() { return; }
        let (w, h) = self.size;
        let mut pixels = Vec::with_capacity(w * h);
        for &run in &self.runs[h + 1..] {
            let extra = (run >> 24) as usize;
            if extra == 0 {
                pixels.push(run);
            } else {
                pixels.resize(pixels.len() + 1 + extra, run & 0xffffff);
            }
        }
        debug_assert_eq!(pixels.len(), w * h);
        self.pixels = pixels;
        self.runs = Vec::new();
        self.tried_pack = false;
    }

    pub fn capture(&mut self, src: &[Pixel], w: i32, h: i32) {
        self.size = (w as usize, h as usize);
        self.runs = Vec::new();
        self.tried_pack = false;
        self.pixels.resize((w * h) as usize, 0);
        Canvas::new(&mut self.pixels, w as usize, w, h)
            .blit_window(src, WIDTH, HEIGHT, 0, 0, w, h, 0, 255);
    }

    pub fn can_compact(&self) -> bool {
        !self.tried_pack && !self.pixels.is_empty()
    }

    // Each row has an offset followed by colour runs (high byte = count - 1).
    // Short-circuit photographic frames without retrying on every gesture.
    pub fn compact(&mut self) {
        if !self.can_compact() {
            return;
        }
        self.tried_pack = true;
        let (w, h) = self.size;
        // A packed run occupies one pixel word. Require at least 2:1 compression.
        let limit = self.pixels.len() / 2;
        if limit <= h + 1 || self.pixels.len() != w * h {
            return;
        }
        let mut packed = Vec::with_capacity(limit);
        packed.resize(h + 1, 0);
        for (y, row) in self.pixels.chunks_exact(w).enumerate() {
            packed[y] = packed.len() as u32;
            let mut x = 0;
            while x < w {
                if packed.len() >= limit {
                    return;
                }
                let colour = row[x];
                // The run count reuses the otherwise unused XRGB byte.
                if colour > 0x00ff_ffff {
                    return;
                }
                let mut end = x + 1;
                while end < w && end - x < 256 && row[end] == colour {
                    end += 1;
                }
                packed.push(((end - x - 1) as u32) << 24 | colour);
                x = end;
            }
        }
        packed[h] = packed.len() as u32;
        self.pixels = Vec::new();
        packed.shrink_to_fit();
        self.runs = packed;
    }

    fn rows(&self) -> Rows<'_> {
        if self.runs.is_empty() {
            Rows::Raw(&self.pixels, self.size.0)
        } else {
            Rows::Packed(&self.runs)
        }
    }

    pub fn draw(&self, dst: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32, alpha: u32) {
        let rows = page_rows(self.size.0, self.size.1, w, h);
        dst.draw_window_rows(self.rows(), self.size.0, rows, x, y, w, h, r, alpha, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_over_tile(
        &self,
        c: &mut Canvas,
        home: &[Pixel],
        origin: (usize, usize),
        size: usize,
        dst: (i32, i32, i32, i32),
        r: i32,
        alpha: u32,
    ) {
        let (x, y, w, h) = dst;
        let rows = page_rows(self.size.0, self.size.1, w, h);
        c.draw_window_rows(self.rows(), self.size.0, rows, x, y, w, h, r, alpha,
            Some((home, origin, size)));
    }
}

// Reveal the page from its top edge as the square tile grows taller.
// Normal 2:3 card geometry (including integer rounding) uses every row.
fn page_rows(sw: usize, sh: usize, w: i32, h: i32) -> usize {
    if w <= 0 || h <= 0 || h + 1 >= w * 3 / 2 {
        return sh;
    }
    ((h as usize * sw + w as usize / 2) / w as usize).min(sh)
}

enum Rows<'a> {
    Raw(&'a [Pixel], usize),
    Packed(&'a [u32]),
}

impl Rows<'_> {
    fn row<'a>(
        &'a self,
        y: usize,
        width: usize,
        end: usize,
        scratch: &'a mut [Pixel; WIDTH],
    ) -> &'a [Pixel] {
        match self {
            Self::Raw(src, stride) => &src[y * stride..][..width],
            Self::Packed(runs) => {
                let mut x = 0;
                for &run in &runs[runs[y] as usize..runs[y + 1] as usize] {
                    let next = x + 1 + (run >> 24) as usize;
                    if next == x + 1 {
                        scratch[x] = run;
                    } else {
                        scratch[x..next].fill(run & 0xffffff);
                    }
                    x = next;
                    if x >= end {
                        break;
                    }
                }
                &scratch[..width]
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(transparent)]
struct Tap(u32);

impl Tap {
    // Absolute destination coordinate so clipping never changes a sample.
    fn at(i: usize, src: usize, dst: usize) -> Self {
        let q = (((2 * i + 1) * src * 128 + dst / 2) / dst)
            .saturating_sub(128)
            .min((src - 1) * 256);
        Self(q as u32)
    }
    fn a(self) -> usize {
        (self.0 >> 8) as usize
    }
    fn b(self, size: usize) -> usize {
        (self.a() + 1).min(size - 1)
    }
    fn weight(self) -> u32 {
        self.0 & 255
    }
}

#[inline(always)]
pub(crate) fn mix(a: Pixel, b: Pixel, w: u32) -> Pixel {
    // a + (b - a) * w/256, two 16-bit lanes for red and blue.
    // The final weighted sum fits even if the delta wraps.
    let lane = |mask: u32| {
        let start = a & mask;
        (b & mask)
            .wrapping_sub(start)
            .wrapping_mul(w)
            .wrapping_add(start << 8)
    };
    ((lane(0xff00ff) + 0x800080) >> 8 & 0xff00ff) | ((lane(0xff00) + 0x8000) >> 8 & 0xff00)
}

// Two packed deltas per pixel. Bound the inner loop to one pair of
// sequential input slices; the framebuffer is only ever written.
#[inline(always)]
pub(crate) fn blend_span(dst: &mut [Pixel], bright: &[Pixel], dim: &[Pixel], w: u32) {
    #[cfg(r3_native_blend)]
    {
        unsafe extern "C" {
            fn r3_blend_span(out: *mut Pixel, a: *const Pixel, b: *const Pixel, len: u32, w: u32);
        }
        let n = dst.len();
        assert!(n <= WIDTH && n <= bright.len() && n <= dim.len());
        // SAFETY: The exclusive destination cannot alias either source.
        // All three contain n u32 pixels, and the C loop uses no padding.
        unsafe {
            r3_blend_span(dst.as_mut_ptr(), bright.as_ptr(), dim.as_ptr(), n as u32, w);
        }
    }
    #[cfg(not(r3_native_blend))]
    for ((out, &a), &b) in dst.iter_mut().zip(bright).zip(dim) {
        *out = mix(a, b, w);
    }
}

// During handoff the launcher tile is usually enlarged. Adjacent output
// rows share one or both horizontal interpolations. Cache by source-row
// parity, preserving the original horizontal-then-vertical rounding.
struct TileRows<'a> {
    source: &'a [Pixel],
    size: usize,
    columns: [Tap; WIDTH],
    lines: [[Pixel; WIDTH]; 2],
    keys: [usize; 2],
}

impl TileRows<'_> {
    fn sample(&mut self, dst: &mut [Pixel], y: usize, height: usize) {
        let tap = Tap::at(y, self.size, height);
        let a = tap.a();
        let b = tap.b(self.size);
        let count = dst.len();
        for sy in [a, b] {
            let slot = sy & 1;
            if self.keys[slot] == sy { continue; }
            let src = &self.source[sy * WIDTH..][..self.size];
            let line = &mut self.lines[slot][..count];
            for (out, &x) in line.iter_mut().zip(&self.columns) {
                *out = mix(src[x.a()], src[x.b(self.size)], x.weight());
            }
            self.keys[slot] = sy;
        }
        let top = &self.lines[a & 1][..count];
        let bottom = &self.lines[b & 1][..count];
        blend_span(dst, top, bottom, tap.weight());
    }
}

fn solid(row: &[Pixel], color: Pixel) -> bool {
    let (blocks, tail) = row.as_chunks::<4>();
    blocks.iter().all(|&[a, b, c, d]| (a ^ color) | (b ^ color) | (c ^ color) | (d ^ color) == 0)
        && tail.iter().all(|&x| x == color)
}

impl Canvas<'_> {
    // The front window can shrink or move earlier than the card behind
    // it. Leave both corner squares untouched by the occlusion test. Each
    // visible band retains the original window's absolute sampling phase.
    pub(crate) fn behind_window(
        &mut self,
        (x, y, w, h): (i32, i32, i32, i32),
        radius: i32,
        mut paint: impl FnMut(&mut Self),
    ) {
        let saved = self.clip;
        let (x0, y0, x1, y1) = saved;
        if w <= 0 || h <= 0 || x >= x1 || x+w <= x0 || y >= y1 || y+h <= y0 {
            paint(self);
            return;
        }
        let r = radius.clamp(0, w.min(h)/2);
        let mut band = |left: i32, top: i32, right: i32, bottom: i32| {
            let clip = (left.max(x0), top.max(y0), right.min(x1), bottom.min(y1));
            if clip.0 < clip.2 && clip.1 < clip.3 {
                self.clip = clip;
                paint(self);
            }
        };
        band(x0, y0, x1, y);
        for (a, b, inset) in [(y, y+r, r), (y+r, y+h-r, 0), (y+h-r, y+h, r)] {
            band(x0, a, x+inset, b);
            band(x+w-inset, a, x1, b);
        }
        band(x0, y+h, x1, y1);
        self.clip = saved;
    }

    pub(crate) fn blit_app(&mut self, frame: &[Pixel], dst: (i32, i32, i32, i32), r: i32, a: u32) {
        let (x, y, w, h) = dst;
        self.blit_window(
            frame,
            WIDTH,
            page_rows(WIDTH, HEIGHT, w, h),
            x,
            y,
            w,
            h,
            r,
            a,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_app_over_tile(
        &mut self,
        frame: &[Pixel],
        home: &[Pixel],
        origin: (usize, usize),
        size: usize,
        dst: (i32, i32, i32, i32),
        r: i32,
        alpha: u32,
    ) {
        let (x, y, w, h) = dst;
        let rows = page_rows(WIDTH, HEIGHT, w, h);
        if frame.len() < WIDTH * rows || w > WIDTH as i32 || h > HEIGHT as i32 {
            self.blit_home_tile(home, origin, size, dst, r);
            self.blit_app(frame, dst, r, alpha);
            return;
        }
        self.draw_window_rows(Rows::Raw(frame, WIDTH), WIDTH, rows, x, y, w, h, r, alpha,
            Some((home, origin, size)));
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_window(
        &mut self,
        src: &[Pixel],
        sw: usize,
        sh: usize,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        r: i32,
        alpha: u32,
    ) {
        if sw == 0 || sh == 0 || src.len() < sw.saturating_mul(sh) {
            return;
        }
        if dw > WIDTH as i32 || sw > WIDTH || sh > HEIGHT || dh > HEIGHT as i32 {
            self.blit_scaled_rrect(src, sw, sh, dx, dy, dw, dh, r, alpha);
            return;
        }
        self.draw_window_rows(Rows::Raw(src, sw), sw, sh, dx, dy, dw, dh, r, alpha, None);
    }

    // Borrow the actual launcher tile, including its material and live dial.
    // A row in this subimage still advances by a full desktop scanline.
    pub(crate) fn blit_home_tile(
        &mut self,
        home: &[Pixel],
        origin: (usize, usize),
        size: usize,
        dst: (i32, i32, i32, i32),
        radius: i32,
    ) {
        let (x, y) = origin;
        let (dx, dy, w, h) = dst;
        if x.saturating_add(size) > WIDTH
            || y.saturating_add(size) > HEIGHT
            || home.len() < WIDTH * HEIGHT
            || size == 0
            || w > WIDTH as i32
            || h > HEIGHT as i32
        {
            return;
        }
        self.draw_window_rows(
            Rows::Raw(&home[y * WIDTH + x..], WIDTH),
            size,
            size,
            dx,
            dy,
            w,
            h,
            radius,
            255,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_window_rows(
        &mut self,
        src: Rows<'_>,
        sw: usize,
        sh: usize,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        r: i32,
        alpha: u32,
        tile: Option<(&[Pixel], (usize, usize), usize)>,
    ) {
        if alpha == 0 || sw == 0 || sh == 0 {
            if let Some((home, origin, size)) = tile {
                self.blit_home_tile(home, origin, size, (dx, dy, dw, dh), r);
            }
            return;
        }
        if dw <= 0 || dh <= 0 {
            return;
        }
        let x0 = dx.max(self.clip.0);
        let x1 = (dx + dw).min(self.clip.2);
        let y0 = dy.max(self.clip.1);
        let y1 = (dy + dh).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let r = r.clamp(0, (dw / 2).min(dh / 2));
        let mut tile = tile.and_then(|(home, (x, y), size)| {
            if size == 0 || x.saturating_add(size) > WIDTH || y.saturating_add(size) > HEIGHT
                || home.len() < WIDTH * HEIGHT || dw > WIDTH as i32 || dh > HEIGHT as i32
            {
                return None;
            }
            let mut columns = [Tap::default(); WIDTH];
            for (i, col) in columns[..(x1 - x0) as usize].iter_mut().enumerate() {
                *col = Tap::at((x0 - dx) as usize + i, size, dw as usize);
            }
            Some(TileRows {
                source: &home[y * WIDTH + x..], size, columns,
                lines: [[0; WIDTH]; 2], keys: [usize::MAX; 2],
            })
        });
        let mut under = [0; WIDTH];
        let direct = sw == dw as usize && sh == dh as usize;
        let mut columns = [Tap::default(); WIDTH];
        let cols = &mut columns[..(x1 - x0) as usize];
        if !direct {
            for (i, col) in cols.iter_mut().enumerate() {
                *col = Tap::at((x0 - dx) as usize + i, sw, dw as usize);
            }
        }
        let end = if direct {
            (x1 - dx) as usize
        } else {
            cols[cols.len() - 1].b(sw) + 1
        };
        let mut scratch = [[0; WIDTH]; 2];
        let mut scaled = [0; WIDTH];
        // Compute the taps once for the entire window. The final
        // column can be sampled twice at the right edge.
        let last = cols.partition_point(|tap| tap.a() + 1 < sw);
        let scale_line = |dst: &mut [Pixel], top: &[Pixel], bottom: &[Pixel], wy: u32| {
            debug_assert_eq!(top.len(), sw);
            debug_assert_eq!(bottom.len(), sw);
            // Empty space and list gutters frequently span a whole line.
            // Only skip taps after checking every participating source pixel.
            // Reject photographs quickly, without scanning the entire row.
            if cols.len() >= 48 && end - cols[0].a() <= cols.len() * 3 {
                let start = cols[0].a();
                let color = top[start];
                if color >> 24 == 0 && top[end - 1] == color && bottom[start] == color
                    && bottom[end - 1] == color && top[(start + end) / 2] == color
                    && solid(&top[start..end], color) && solid(&bottom[start..end], color)
                {
                    dst.fill(color);
                    return;
                }
            }
            let (middle, edge) = dst.split_at_mut(last);
            if !edge.is_empty() {
                edge.fill(mix(top[sw - 1], bottom[sw - 1], wy));
            }
            #[cfg(r3_native_blend)]
            {
                unsafe extern "C" {
                    fn r3_scale_span(dst: *mut Pixel, a: *const Pixel, b: *const Pixel,
                                     taps: *const u32, n: u32, wy: u32);
                }
                // SAFETY: the monotone taps before 'last' all satisfy i+1 < sw.
                // Both source rows hold sw pixels and the disjoint output and
                // repr(transparent) tap array have at least 'last' elements.
                unsafe {
                    r3_scale_span(middle.as_mut_ptr(), top.as_ptr(), bottom.as_ptr(),
                        cols.as_ptr().cast::<u32>(), last as u32, wy);
                }
            }
            #[cfg(not(r3_native_blend))]
            for (out, &x) in middle.iter_mut().zip(cols[..last].iter()) {
                let i = x.a();
                // SAFETY: Tap::at is monotone, and last excludes every
                // tap with i+1 >= sw. Both rows above have exactly sw pixels.
                let (a, b, c, d) = unsafe {
                    (
                        *top.get_unchecked(i),
                        *top.get_unchecked(i + 1),
                        *bottom.get_unchecked(i),
                        *bottom.get_unchecked(i + 1),
                    )
                };
                *out = if (a ^ b) | (c ^ d) | (a ^ c) == 0 {
                    a
                } else {
                    mix(mix(a, b, x.weight()), mix(c, d, x.weight()), wy)
                };
            }
        };
        for y in y0..y1 {
            let pixels = if direct {
                &src.row((y - dy) as usize, sw, end, &mut scratch[0])[(x0 - dx) as usize..end]
            } else {
                let tap = Tap::at((y - dy) as usize, sh, dh as usize);
                let [first, second] = &mut scratch;
                let top = src.row(tap.a(), sw, end, first);
                let bottom = src.row(tap.b(sh), sw, end, second);
                // Write the opaque interior straight to its final row.
                // Only the rounded ends and translucent windows need scratch.
                if alpha >= 255 && y >= dy + r && y < dy + dh - r {
                    let start = y as usize * self.stride + x0 as usize;
                    let line = &mut self.buf[start..start + cols.len()];
                    scale_line(line, top, bottom, tap.weight());
                    continue;
                }
                scale_line(&mut scaled[..cols.len()], top, bottom, tap.weight());
                &scaled[..cols.len()]
            };
            let ly = (dy + r - y).max(y - (dy + dh - r) + 1);
            if let Some(tile) = &mut tile {
                tile.sample(&mut under[..pixels.len()], (y - dy) as usize, dh as usize);
            }
            let mut left = x0;
            let mut right = x1;
            if ly > 0 {
                let ny = 2 * ly - 1;
                let [full, soft, outer] = [2 * r - 1, 2 * r, 2 * r + 1]
                    .map(|k| (isqrt((k * k - ny * ny - 1).max(0) as u32) as i32 + 1) / 2);
                left = left.max(dx + r - full);
                right = right.min(dx + dw - r + full);
                for (lo, hi, cov) in [(full, soft, 254), (soft, outer, 127)] {
                    let a = if alpha >= 255 {
                        cov
                    } else {
                        div255(cov * alpha)
                    };
                    for offset in lo + 1..=hi {
                        for x in [dx + r - offset, dx + dw - 1 - r + offset] {
                            if x >= x0 && x < x1 {
                                // Keep both coverages: anti-aliased tile on
                                // Home, then the fading page on the tile.
                                if tile.is_some() {
                                    self.blend(x, y, under[(x - x0) as usize], cov);
                                }
                                self.blend(x, y, pixels[(x - x0) as usize], a);
                            }
                        }
                    }
                }
            }
            if right <= left {
                continue;
            }
            let start = y as usize * self.stride + left as usize;
            let dst = &mut self.buf[start..start + (right - left) as usize];
            let line = &pixels[(left - x0) as usize..(right - x0) as usize];
            if alpha >= 255 {
                dst.copy_from_slice(line);
            } else if tile.is_some() {
                // Do not read a just-written tile from the framebuffer.
                let base = &under[(left - x0) as usize..(right - x0) as usize];
                let weight = alpha + (alpha >> 7);
                blend_span(dst, base, line, weight);
            } else {
                let weight = alpha + (alpha >> 7);
                for (out, &p) in dst.iter_mut().zip(line) {
                    *out = mix(*out, p, weight);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{rgb, WHITE};

    #[test]
    fn span_kernel_matches_window_rounding_at_all_weights() {
        let a: Vec<_> = (0..WIDTH as u32).map(|x| x.wrapping_mul(0xf1ea_4963)).collect();
        let b: Vec<_> = a.iter().rev().map(|&v| !v).collect();
        let mut out = [0; WIDTH];
        for w in 0..=256 {
            let n = WIDTH - (w % 8) as usize;
            blend_span(&mut out[..n], &a, &b, w);
            for i in 0..n {
                assert_eq!(out[i], mix(a[i], b[i], w));
            }
        }
    }

    #[test]
    fn tile_handoff_matches_two_pass_composite_including_both_corner_coverages() {
        let home: Vec<_> = (0..WIDTH * HEIGHT)
            .map(|i| (i as u32).wrapping_mul(0x7745d9) & 0xffffff)
            .collect();
        let frame: Vec<_> = (0..WIDTH * HEIGHT)
            .map(|i| if i % WIDTH < 384 { 0x1f2922 } else { home[i] ^ 0x808080 })
            .collect();
        let mut preview = WindowPreview::default();
        preview.capture(&frame, 324, 486);
        let mut packed = WindowPreview::default();
        packed.capture(&frame, 324, 486);
        packed.compact();
        assert!(!packed.runs.is_empty());
        let mut expected = vec![0xcafe_beef; 491 * HEIGHT];
        let mut actual = expected.clone();
        for (dst, radius, alpha) in [
            ((27, 411, 120, 120), 33, 0),
            ((80, 122, 163, 163), 45, 1),
            ((84, 133, 202, 215), 38, 129),
            ((-32, 141, 262, 314), 35, 254),
            ((335, -31, 166, 177), 40, 128),
            ((94, 336, 324, 486), 32, 192),
            ((134, 150, 193, 209), 49, 255),
            ((279, 601, 119, 119), 34, 127),
        ] {
            let (x, y, w, h) = dst;
            for source in [None, Some(&preview), Some(&packed)] {
                let mut reference = Canvas::new(&mut expected, 491, 480, 720);
                let mut fast = Canvas::new(&mut actual, 491, 480, 720);
                reference.set_clip(4, 6, 467, 705);
                fast.set_clip(4, 6, 467, 705);
                let origin = (360, 600);
                reference.blit_home_tile(&home, origin, 120, dst, radius);
                if let Some(card) = source {
                    card.draw(&mut reference, x, y, w, h, radius, alpha);
                    card.draw_over_tile(&mut fast, &home, origin, 120, dst, radius, alpha);
                } else {
                    reference.blit_app(&frame, dst, radius, alpha);
                    fast.blit_app_over_tile(&frame, &home, origin, 120, dst, radius, alpha);
                }
                assert!(actual == expected, "dst={dst:?} radius={radius} alpha={alpha}");
            }
        }
    }

    #[test]
    fn solid_rows_never_hide_a_stroke_between_the_probe_positions() {
        let mut source = vec![0x123456; WIDTH * HEIGHT];
        let (w, h) = (458, 687);
        let mut pixels = vec![0; w * h];
        for (x, y) in [(31, 101), (257, 240), (440, 648)] {
            source[y * WIDTH + x] = WHITE;
        }
        Canvas::new(&mut pixels, w, w as i32, h as i32)
            .blit_app(&source, (0, 0, w as i32, h as i32), 0, 255);
        for (i, &px) in pixels.iter().enumerate() {
            let x = Tap::at(i % w, WIDTH, w);
            let y = Tap::at(i / w, HEIGHT, h);
            let line = |row| {
                let p = &source[row * WIDTH..][..WIDTH];
                mix(p[x.a()], p[x.b(WIDTH)], x.weight())
            };
            assert_eq!(px, mix(line(y.a()), line(y.b(HEIGHT)), y.weight()), "pixel={i}");
        }
    }

    #[test]
    fn enlarged_edges_repeat_the_last_pixel_even_with_a_one_column_source() {
        let mut dst = [0; 7 * 3];
        for width in [1, 2, 3] {
            let mut src = vec![0; width];
            src[width - 1] = WHITE;
            let mut canvas = Canvas::new(&mut dst, 7, 7, 3);
            canvas.blit_window(&src, width, 1, 0, 0, 7, 3, 0, 255);
            for row in dst.chunks_exact(7) {
                assert_eq!(row[6], WHITE);
                assert_eq!(row[0], src[0]);
                if width == 1 {
                    assert_eq!(row, &[WHITE; 7]);
                }
            }
        }
    }

    #[test]
    fn single_pixel_strokes_do_not_vanish_in_a_card() {
        for offset in 0..40 {
            let mut src = vec![0; 40 * 40];
            for i in 0..40 {
                src[i * 40 + offset] = WHITE;
                src[offset * 40 + i] = WHITE;
            }
            let mut dst = vec![0; 27 * 27];
            Canvas::new(&mut dst, 27, 27, 27).blit_window(&src, 40, 40, 0, 0, 27, 27, 0, 255);
            let test = if offset < 20 { 26 } else { 0 };
            assert!((0..27).any(|i| dst[i * 27 + test] != 0));
            assert!((0..27).any(|i| dst[test * 27 + i] != 0));
        }
    }

    #[test]
    fn icon_handoff_crops_the_page_instead_of_squashing_its_rows() {
        let mut frame = vec![0; WIDTH * HEIGHT];
        frame[WIDTH * 480..].fill(WHITE);
        let mut square = vec![0; 240 * 240];
        let mut c = Canvas::new(&mut square, 240, 240, 240);
        c.blit_app(&frame, (0, 0, 240, 240), 0, 255);
        assert!(c.buf.iter().all(|&pixel| pixel == 0));
        let mut preview = WindowPreview::default();
        preview.capture(&frame, 324, 486);
        preview.compact();
        preview.draw(&mut c, 0, 0, 240, 240, 0, 255);
        assert!(c.buf.iter().all(|&pixel| pixel == 0));
        assert_eq!(page_rows(WIDTH, HEIGHT, 325, 487), HEIGHT);
    }

    #[test]
    fn preview_keeps_raw_pixels_if_the_run_count_byte_is_occupied() {
        let mut preview = WindowPreview {
            pixels: vec![0x7f123456; 32],
            size: (16, 2),
            ..WindowPreview::default()
        };
        preview.compact();
        assert!(preview.runs.is_empty());
        assert_eq!(preview.pixels, [0x7f123456; 32]);
    }

    #[test]
    fn packed_preview_is_pixel_identical_after_browsing_and_restoring() {
        let src: Vec<_> = (0..480 * 720)
            .map(|i| {
                let y = i / 480;
                if i % 480 < 407 {
                    rgb(y, 12, 50)
                } else {
                    rgb(0, y, i / 12)
                }
            })
            .collect();
        let mut preview = WindowPreview::default();
        preview.capture(&src, 324, 486);
        let original = preview.pixels.clone();
        preview.compact();
        assert!(!preview.runs.is_empty());
        for (x, w, alpha) in [
            (-107, 278, 190),
            (78, 324, 255),
            (373, 305, 255),
            (-1, 479, 220),
        ] {
            let mut a = vec![WHITE; 496 * 720];
            let mut b = a.clone();
            let mut raw = Canvas::new(&mut a, 496, 480, 720);
            let mut packed = Canvas::new(&mut b, 496, 480, 720);
            raw.set_clip(7, 57, 425, 621);
            packed.set_clip(7, 57, 425, 621);
            raw.blit_window(&original, 324, 486, x, 0, w, w * 3 / 2, 32, alpha);
            preview.draw(&mut packed, x, 0, w, w * 3 / 2, 32, alpha);
            assert!(a == b, "x={x} w={w}");
        }
        preview.capture(&src, 324, 486);
        assert!(preview.runs.is_empty() && preview.pixels == original);
    }
}
