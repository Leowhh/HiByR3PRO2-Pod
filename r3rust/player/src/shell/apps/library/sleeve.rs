//! A rigid jacket in a local perspective camera. The cover, its reflection
//! and the narrow printed edge are projected from the same two corners.
use super::*;
use crate::canvas::WHITE;

const CY: i32 = 237;
const FLOOR: i32 = 392;
const SIDE: i32 = 216;
const N: usize = GRID_COVER as usize;

#[derive(Clone, Copy)]
struct Edge {
    x: i32,
    h: i32,
}

struct Pose {
    left: Edge,
    right: Edge,
    back: Edge,
    fold: i32,
    opacity: u32,
    shade: i32,
    shine: i32,
}

fn pose(dx: i32, step: i32, count: usize) -> Pose {
    let d = dx as f32 / step as f32;
    let a = d.abs();
    let u = a.min(1.);
    let behind = a - u;
    let turn = u * u * (3. - 2. * u);
    let mid = 240. + d.signum() * (144. * u - 12.75 * u.powi(8) + 42. * behind);
    let angle = -d.signum() * 69. * turn;
    let (sin, cos) = angle.to_radians().sin_cos();
    let scale = 1. - 0.22 * turn - 0.032 * behind;
    // CSS scale() affects x/y only. Multiplying z too would flatten the
    // outer edge and separate the spine from the face at mid-turn.
    let edge = |x: f32, z: f32| {
        let k = scale * 510. / (510. + x * sin - z * cos);
        Edge {
            x: (mid + k * (x * cos + z * sin)).round() as i32,
            h: (SIDE as f32 * k).round() as i32,
        }
    };
    let extent = if count > 2 {
        ((count + 1) as f32 / 2.).min(4.)
    } else {
        4.
    };
    Pose {
        left: edge(-108., 5.25),
        right: edge(108., 5.25),
        back: edge(d.signum() * 108., -5.25),
        fold: (7.5 * (1. - angle.abs() / 12.).max(0.)).round() as i32,
        opacity: (255. * (extent - a) * if extent < 4. { 1. } else { 2. }).clamp(0., 255.) as u32,
        shade: (256. * (0.11 * turn + 0.15 * behind)).round() as i32,
        shine: ((0.5 + angle * 0.0075) * GRID_COVER as f32).round() as i32,
    }
}

// The two very soft diagonal gradients share a texture-space axis. Bake
// their combined gain and highlight into one lookup per jacket, not pixel.
#[derive(Default, Clone, Copy)]
struct Light {
    gain: u32,
    lift: u32,
}

impl Light {
    #[inline(always)]
    fn apply(self, p: Pixel) -> Pixel {
        let rb = (((p & 0xff00ff) * self.gain) >> 8) & 0xff00ff;
        let g = (((p & 0xff00) * self.gain) >> 8) & 0xff00;
        (rb | g) + self.lift
    }
}

fn lighting(p: &Pose) -> [Light; N] {
    std::array::from_fn(|i| {
        let v = i as i32;
        let distance = v - p.shine;
        let glint = (17 - distance.abs() * 17 / if distance < 0 { 62 } else { 54 }).max(0);
        let rim = (17 - v * 17 / 50).max(0) + ((v - 191) * 34 / 33).max(0);
        let lift = (glint + rim).min(40) as u32;
        let dark = p.shade + ((v - 50) * 17 / 125).clamp(0, 17);
        Light {
            gain: (256 - dark as u32) * (256 - lift) / 256,
            lift: lift * 0x010101,
        }
    })
}

// A horizontal footprint often spans 3-5 texels on the tilted jackets.
// Filter across it first, then resample along y. The scratch column is
// shared by the face and its reflection, with no per-album allocation.
#[inline]
fn filter_column(src: &[Pixel], sx: i32, footprint: i32, out: &mut [Pixel; N]) {
    use crate::canvas::filter_pixel as mix;
    let last = GRID_COVER - 1;
    if footprint <= 384 {
        let u = sx.clamp(0, last * 256);
        let i = (u >> 8).min(last - 1) as usize;
        let w = u as u32 - i as u32 * 256;
        for (p, row) in out.iter_mut().zip(src.chunks_exact(N)) {
            *p = mix(row[i], row[i + 1], w);
        }
    } else {
        let tap = |dx: i32| ((sx + 128 + dx) >> 8).clamp(0, last) as usize;
        let a = tap(-footprint * 3 / 8);
        let b = tap(-footprint / 8);
        let d = tap(footprint / 8);
        let e = tap(footprint * 3 / 8);
        for (p, row) in out.iter_mut().zip(src.chunks_exact(N)) {
            let (a, b, d, e) = (row[a], row[b], row[d], row[e]);
            let rb = (a & 0xff00ff) + (b & 0xff00ff) + (d & 0xff00ff) + (e & 0xff00ff);
            let g = (a & 0xff00) + (b & 0xff00) + (d & 0xff00) + (e & 0xff00);
            *p = (((rb + 0x20002) >> 2) & 0xff00ff) | (((g + 0x200) >> 2) & 0xff00);
        }
    }
}

fn round_cut(x: i32, radius: i32) -> i32 {
    if x >= radius {
        return 0;
    }
    let dx = radius * 2 - 2 * x - 1;
    radius * 256 - crate::canvas::isqrt(((4 * radius * radius - dx * dx) << 14) as u32) as i32
}

#[inline]
fn projection(a: Edge, b: Edge, x: i32) -> (i32, i32, i32) {
    let w = b.x - a.x;
    let u = x - a.x;
    let r = w - u - 1;
    let scale = (2 * r + 1) * a.h + (2 * u + 1) * b.h;
    let half_q8 = (scale * 64 + w / 2) / w;
    // Divide before promoting from 6 to 8 fractional bits on 32-bit MIPS.
    let sx = ((2 * u + 1) * b.h * GRID_COVER * 64 + scale / 2) / scale * 4 - 128;
    let footprint = (2 * b.h * GRID_COVER * 256 / scale) * (2 * w * a.h) / scale;
    (half_q8, sx, footprint)
}

fn spine_bounds(p: &Pose, left: bool) -> (Edge, Edge) {
    let (mut a, mut b) = if left {
        (p.back, p.left)
    } else {
        (p.right, p.back)
    };
    // Leave room for paper margins on the rear board, without shifting the face.
    let extra = ((b.x - a.x).max(0) * 5 + 4) / 9;
    if left {
        a.x -= extra;
    } else {
        b.x += extra;
    }
    (a, b)
}

fn visible_width(p: &Pose, near: Option<&Pose>, left: bool) -> std::ops::Range<i32> {
    let mut start = p.left.x.max(0);
    let mut end = p.right.x.min(W);
    if let Some(n) = near.filter(|n| n.opacity == 255) {
        // On either bank the next jacket may cover most of this one.
        // A nearer *shorter* edge must not clip an exposed triangle. Leave
        // corners, antialiasing and the seam to the normal compositor.
        let (a, b) = spine_bounds(n, left);
        let hides = |x: i32| {
            let h = projection(p.left, p.right, x).0;
            if (n.left.x..n.right.x).contains(&x) {
                let u = x - n.left.x;
                let r = n.right.x - x - 1;
                let cut = round_cut(u, if left { n.fold } else { 8 })
                    .max(round_cut(r, if left { 8 } else { n.fold }));
                return projection(n.left, n.right, x).0 - cut >= h + 256;
            }
            (a.x..b.x).contains(&x) && a.h.min(b.h) * 128 >= h + 768
        };
        if left {
            while start < end && hides(end - 1) {
                end -= 1;
            }
        } else {
            while start < end && hides(start) {
                start += 1;
            }
        }
    }
    start..end
}

fn face(c: &mut Canvas, src: &[Pixel], p: &Pose, left: bool, bg: Pixel, near: Option<&Pose>) {
    use crate::canvas::filter_pixel as mix;
    let (a, b) = (p.left, p.right);
    let w = b.x - a.x;
    let range = visible_width(p, near, left);
    let (start, end) = (range.start, range.end);
    if start >= end || p.opacity == 0 {
        return;
    }
    let light = lighting(p);
    let fade = if bg == 0x070707 { 119 } else { 83 };
    let mut column = [0; N];
    // Write the opaque interior eight columns at a time. This keeps the
    // scatter from the perspective walk in CPU cache, off the display bus.
    const BAND: usize = 8;
    const MAX: usize = 240;
    let mut tile = [[0u32; BAND]; MAX];
    let opaque = p.opacity == 255 && c.contiguous_full(W as usize, H as usize).is_some();
    for start_x in (start..end).step_by(BAND) {
        let stop = (start_x + BAND as i32).min(end);
        let half = if opaque {
            // Tighter tile bounds keep the triangular ends off the slow
            // clipped path. A fixed eight-pixel copy becomes inline stores.
            let shallow = if a.h < b.h { start_x } else { stop - 1 };
            let margin = if start_x - a.x >= 8 && b.x - stop >= 8 {
                1
            } else {
                9
            };
            (projection(a, b, shallow).0 >> 8) - margin
        } else {
            0
        };
        let y0 = CY - half;
        for x in start_x..stop {
            let u = x - a.x;
            let r = w - 1 - u;
            let (half_q8, sx, footprint) = projection(a, b, x);
            filter_column(src, sx, footprint, &mut column);
            let cut = round_cut(u, if left { p.fold } else { 8 })
                .max(round_cut(r, if left { 8 } else { p.fold }));
            let extent = half_q8 - cut;
            let span = (extent + 255) >> 8;
            let coverage = ((extent - 1) & 255) + 1;
            let sy0 = CY - span;
            let height = span * 2;
            let k = (x - start_x) as usize;
            // Evaluate at pixel centres relative to the true optical centre.
            // Rounding the projected height first made diagonal lines jump
            // a whole row whenever a column crossed a half-pixel boundary.
            let inc = ((GRID_COVER << 23) + half_q8 / 2) / half_q8;
            let mut v = ((GRID_COVER - 1) << 15) - span * inc + inc / 2;
            let lit = ((sx + 128) >> 8).clamp(0, GRID_COVER - 1) as usize * 3;
            let offset = (MAX / 2) - span as usize;
            let stripe = &mut tile[offset..offset + height as usize];
            for row in stripe.iter_mut() {
                let t = v.clamp(0, ((GRID_COVER - 1) << 16) - 1);
                let j = (t >> 16) as usize;
                let pixel = mix(column[j], column[j + 1], ((t >> 8) & 255) as u32);
                row[k] = light[(lit + j) >> 2].apply(pixel);
                v += inc;
            }
            if u < 3 || r == 0 {
                let (ink, t) = if u < 3 { (WHITE, 33) } else { (0, 85) };
                for row in stripe.iter_mut() {
                    row[k] = mix(row[k], ink, t);
                }
            }
            let last = height as usize - 1;
            let mut edge = |i: usize, y: i32, ink: Pixel, alpha: i32| {
                let p0 = stripe[i][k];
                let frac = (coverage * alpha) >> 8;
                stripe[i][k] = mix(p0, ink, frac as u32);
                let p1 = &mut stripe[if i == 0 { 1 } else { last - 1 }][k];
                *p1 = mix(*p1, ink, (alpha - frac) as u32);
                c.blend(x, y, stripe[i][k], (coverage as u32 * p.opacity + 128) >> 8);
            };
            edge(0, sy0, WHITE, 82);
            edge(last, sy0 + height - 1, 0, 85);
            let mut strip = |from: i32, to: i32| {
                for j in from..to {
                    let px = stripe[j as usize][k];
                    if p.opacity == 255 {
                        c.put(x, sy0 + j, px);
                    } else {
                        c.blend(x, sy0 + j, px, p.opacity);
                    }
                }
            };
            strip(1, span - half);
            strip(span + half, height - 1);
            let bottom = CY + span + 1 + (cut >> 7);
            let length = half_q8 * 44 / 25600;
            let split = half_q8 / 1280;
            let slope = (fade - 51) * 256 / split;
            let tail = 51 * 256 / (length - split);
            for j in 0..(length - (cut >> 8)).min(FLOOR - bottom) {
                let a = if j < split {
                    (fade * 256 - j * slope) >> 8
                } else {
                    ((length - j) * tail) >> 8
                };
                let px = stripe[last - j as usize][k];
                c.put(
                    x,
                    bottom + j,
                    mix(bg, px, (a as u32 * p.opacity + 128) >> 8),
                );
            }
        }
        if half > 0 {
            let begin = MAX / 2 - half as usize;
            let len = (stop - start_x) as usize;
            for (dy, row) in tile[begin..begin + 2 * half as usize].iter().enumerate() {
                let at = (y0 as usize + dy) * c.stride + start_x as usize;
                if len == BAND {
                    c.buf[at..at + BAND].copy_from_slice(row);
                } else {
                    c.buf[at..at + len].copy_from_slice(&row[..len]);
                }
            }
        }
    }
}

pub(super) fn draw(
    c: &mut Canvas,
    src: &[Pixel],
    dx: i32,
    step: i32,
    count: usize,
    bg: Pixel,
    f: &mut Text,
    name: &str,
    artist: &str,
) {
    if src.len() < N * N {
        return;
    }
    let p = pose(dx, step, count);
    let near = (dx.abs() >= step).then(|| pose(dx - dx.signum() * step, step, count));
    face(c, src, &p, dx < 0, bg, near.as_ref());
    let (a, b) = spine_bounds(&p, dx < 0);
    super::spine::draw(c, src, a.x, b.x, a.h, b.h, p.opacity, f, name, artist);
}

/// Deal and replace use a larger camera distance and no spine or reflection.
pub(super) fn draw_pick(
    c: &mut Canvas,
    src: &[Pixel],
    cx: i32,
    cy: i32,
    size: i32,
    angle: f32,
    opacity: u32,
) {
    if src.len() < N * N || opacity == 0 || size <= 0 {
        return;
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let edge = |side: f32| {
        let k = 720. / (720. + side * size as f32 * 0.5 * sin);
        Edge {
            x: cx + (side * size as f32 * 0.5 * cos * k).round() as i32,
            h: (k * size as f32).round() as i32,
        }
    };
    let (a, b) = (edge(-1.), edge(1.));
    let mut column = [0; N];
    let w = b.x - a.x;
    for x in a.x.max(0)..b.x.min(W) {
        let u = x - a.x;
        let r = w - u - 1;
        let (half_q8, sx, footprint) = projection(a, b, x);
        filter_column(src, sx, footprint, &mut column);
        let extent = half_q8 - round_cut(u.min(r), 3);
        let span = (extent + 255) >> 8;
        let coverage = ((extent - 1) & 255) + 1;
        let inc = ((GRID_COVER << 23) + half_q8 / 2) / half_q8;
        let mut v = ((GRID_COVER - 1) << 15) - span * inc + inc / 2;
        for y in cy - span..cy + span {
            let t = v.clamp(0, ((GRID_COVER - 1) << 16) - 1);
            let j = (t >> 16) as usize;
            let px = crate::canvas::filter_pixel(column[j], column[j + 1], ((t >> 8) & 255) as u32);
            let a = if y == cy - span || y == cy + span - 1 {
                (opacity * coverage as u32 + 128) >> 8
            } else {
                opacity
            };
            if a == 255 {
                c.put(x, y, px);
            } else {
                c.blend(x, y, px, a);
            }
            v += inc;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_stripes_average_and_front_face_preserves_source_centres() {
        let stripes: Vec<_> = (0..N * N)
            .map(|x| if x % 2 == 0 { WHITE } else { 0 })
            .collect();
        let mut out = [0; N];
        for (sx, footprint, want) in [
            (0, 256, WHITE),
            (256, 256, 0),
            (128, 256, 0x808080),
            (10 * 256, 1024, 0x808080),
            (11 * 256, 1024, 0x808080),
        ] {
            filter_column(&stripes, sx, footprint, &mut out);
            assert!(out.iter().all(|&p| p == want));
        }
        let mut guard = vec![0x526377; ((W + 3) * H) as usize];
        let mut c = Canvas::new(&mut guard, (W + 3) as usize, W, H);
        c.set_clip(0, 117, W, 490);
        for angle in -88..=0 {
            draw_pick(&mut c, &stripes, 240, 238, 210, angle as f32, 255);
        }
        assert!(guard
            .chunks((W + 3) as usize)
            .all(|row| row[480..] == [0x526377; 3]));
        assert!(guard[..117 * 483].iter().all(|&p| p == 0x526377));
    }

    #[test]
    fn occlusion_keeps_every_exposed_face_and_its_outer_edge() {
        for dx in 144..576 {
            let p = pose(dx, 144, 20);
            let near = pose(dx - 144, 144, 20);
            let clip = visible_width(&p, Some(&near), false);
            let mirrored = visible_width(&pose(-dx, 144, 20), Some(&pose(144 - dx, 144, 20)), true);
            assert_eq!(clip.start, W - mirrored.end);
            assert_eq!(clip.end, p.right.x.min(W));
            assert!(clip.start >= p.left.x);
            if dx == 288 {
                assert!(clip.start - p.left.x >= 24);
            }
        }
    }

    #[test]
    fn chrome_geometry_matches_front_parallel_neighbours_and_half_turn() {
        let center = pose(0, 144, 10);
        assert_eq!(
            (center.left.x, center.left.h, center.right.x),
            (131, 218, 349)
        );
        let right = pose(144, 144, 10);
        assert_eq!(
            (right.left.x, right.right.x, right.back.x, right.right.h),
            (343, 404, 413, 211)
        );
        let left = pose(-144, 144, 10);
        assert_eq!(left.back.x, W - right.back.x);
        let half = pose(72, 144, 10);
        assert!((half.left.x - 240).abs() <= 2 && (half.right.x - 400).abs() <= 2);
        assert_eq!(pose(288, 144, 10).back.x, 454);
        assert_eq!(pose(288, 144, 3).opacity, 0);
    }

    #[test]
    fn scanlines_match_clipped_projection_including_glints_and_reflection() {
        let mut fast = vec![0x526377; (W * H) as usize];
        let mut guard = vec![0x526377; ((W + 3) * H) as usize];
        let pixels: Vec<_> = (0..N * N)
            .map(|x| (x as u32).wrapping_mul(0x71939d) & 0xffffff)
            .collect();
        for dx in (-576..=576)
            .step_by(13)
            .chain([-145, -144, -143, -1, 0, 1, 143, 144, 145])
        {
            let p = pose(dx, 144, 16);
            face(
                &mut Canvas::new(&mut fast, W as usize, W, H),
                &pixels,
                &p,
                dx < 0,
                0x070707,
                None,
            );
            face(
                &mut Canvas::new(&mut guard, (W + 3) as usize, W, H),
                &pixels,
                &p,
                dx < 0,
                0x070707,
                None,
            );
            assert!(
                fast.chunks(W as usize)
                    .zip(guard.chunks((W + 3) as usize))
                    .all(|(a, b)| a == &b[..W as usize] && b[W as usize..] == [0x526377; 3]),
                "offset {dx}"
            );
        }
        assert!(fast[..117 * 480]
            .iter()
            .chain(&fast[392 * 480..])
            .all(|&v| v == 0x526377));
        assert_ne!(fast[CY as usize * 480 + 240], 0x526377);
    }
}
