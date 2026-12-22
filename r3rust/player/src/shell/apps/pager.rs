//! Native horizontal launcher compositor. Keep the wallpaper stationary,
//! translate only the painted rows of each tile, then render clock hands at
//! their actual current angle. The live grid remains the low-memory fallback.
use crate::canvas::Pixel;
use super::*;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
const W: usize = 480;
const H: usize = 720;
const LIMIT: usize = 8192;

/// Interpolate between actual contacts, in display time. Uneven arrival of
/// one or two reports per scan would otherwise produce alternating steps,
/// or leave a scan empty when a report just misses the wake-up. No projected
/// touch, no velocity integration and no residual distance after lift.
#[derive(Default)]
pub(super) struct Contacts {
    points: [(u64, i32); 4],
    len: usize,
}
impl Contacts {
    pub(super) fn reset(&mut self, t: u64, x: i32) {
        self.points[0] = (t, x);
        self.len = 1;
    }
    pub(super) fn record(&mut self, t: u64, x: i32) {
        if self.len == 0 {
            return self.reset(t, x);
        }
        let (last, old) = self.points[self.len - 1];
        if t == last {
            self.points[self.len - 1].1 = x;
            return;
        }
        // Keep the real down coordinate through a stationary hold. Otherwise
        // the first report jumps to its endpoint, then sticks there for a
        // scan. Once movement has started a gap still clears stale motion.
        if t < last || (t - last > 36 && self.len > 1) {
            self.reset(t, x);
            return;
        }
        if self.len == 1 && old == x {
            return;
        }
        // A reversal must take effect on the next paint, even if the old
        // timestamps still bracket the presentation instant.
        if self.len >= 2 && (x - old) * (old - self.points[self.len - 2].1) < 0 {
            self.reset(last, old);
        }
        if self.len == self.points.len() {
            self.points.rotate_left(1);
            self.len -= 1;
        }
        self.points[self.len] = (t, x);
        self.len += 1;
    }
    pub(super) fn active(&self, now: u64) -> bool {
        // A re-grab inherits an offset, not an ongoing motion. Present
        // that position once and sleep on evdev until a second contact
        // sample arrives. Otherwise a duplicate blocking pan can occupy
        // the scan in which the first reverse movement was reported.
        self.len >= 2 && now.saturating_sub(self.points[self.len - 1].0) < 35
    }
    pub(super) fn sample(&self, down: u64, now: u64, raw: i32) -> i32 {
        if self.len == 2 && self.points[0].0 == down && self.points[1].1 == raw {
            // On the first move there is not yet a report period estimate.
            // Show at least one pixel immediately. Retain at most 8 pixels
            // for the next scan. Never ease an actual change of direction.
            let change = raw - self.points[0].1;
            let age = now.saturating_sub(self.points[1].0).min(12) as i32;
            let tail = ((change.abs() * (12 - age) + 8) / 16)
                .min(8)
                .min((change.abs() - 1).max(0));
            return raw - change.signum() * tail;
        }
        self.position(now, raw)
    }
    pub(super) fn position(&self, now: u64, raw: i32) -> i32 {
        if self.len < 3 {
            return raw;
        }
        let points = &self.points[..self.len];
        let (last, recent) = points[self.len - 1];
        if raw != recent || now < last {
            return raw;
        }
        // A pause before the first move is not part of the report period.
        // Ignore it once there is a real move-to-move interval to measure.
        let points = if points[1].0 - points[0].0 > 36 {
            &points[1..]
        } else {
            points
        };
        let span = last - points[0].0;
        let interval = (span * 8 / (points.len() - 1) as u64).min(8 * 24);
        // Work in eighths of a millisecond so a 8/9 ms or 16/17 ms
        // cadence does not lose a pixel on each phase change.
        let sample = (8 * now).saturating_sub(interval * 7 / 8);
        if sample >= last * 8 {
            return raw;
        }
        for pair in points.windows(2).rev() {
            let [(ta, a), (tb, b)] = [pair[0], pair[1]];
            if sample >= ta * 8 {
                let total = ((tb - ta) * 8) as i32;
                let delta = (sample - ta * 8) as i32;
                let distance = (b - a) * delta;
                let interpolated = a + (distance + distance.signum() * total / 2) / total;
                return interpolated.clamp(raw - 12, raw + 12);
            }
        }
        raw
    }
}
pub(super) const SETTLE_MS: u64 = 230;
/// A monotone cubic joins the finger's release speed (pixels per 16 ms)
/// to the stationary destination. No overshoot, even on a quick reversal.
pub(super) fn settling(distance: i32, velocity: i32, elapsed: u64) -> i32 {
    let dur = SETTLE_MS as i64;
    let t = elapsed.min(SETTLE_MS) as i64;
    let d = distance.unsigned_abs() as i64;
    let sign = distance.signum() as i64;
    let slope = (-sign * velocity as i64 * dur / 16).clamp(0, 3 * d);
    let area = (dur - t) * (dur - t) * (d * (dur + 2 * t) - slope * t);
    let scale = dur * dur * dur;
    (sign * ((area + scale / 2) / scale)) as i32
}
pub(super) type Hands = (usize, i32, i32, i32);
#[derive(Clone, Copy)]
struct Run {
    slot: u16,
    y: u16,
    left: u16,
    end: u16,
}
// Keep a narrow strip of the original glass for each changing value. All
// these fields lie inside opaque card runs, so the pan index stays valid.
// There are no allocations or text lookups on a moving frame.
struct Field {
    id: u8,
    tile: Rect,
    pen: i32,
    band: Rect,
    clean: Vec<Pixel>,
    stamp: Option<u64>,
}
fn value_key(h: &Shell, id: u8) -> u64 {
    let mut k = DefaultHasher::new();
    match id {
        10 => {
            let p = &h.playback;
            (
                p.title(),
                p.subtitle(),
                p.playing,
                p.art_key(),
                h.cover_revision,
            )
                .hash(&mut k);
        }
        13 => {
            let next = HomeApp::next_song(h);
            (next, h.tracks_revision).hash(&mut k);
            if next.is_some() {
                h.thumbnail_revision.hash(&mut k);
            } else {
                (h.playback.art_key(), h.cover_revision).hash(&mut k);
            }
        }
        12 | 14 => h.device.time.hash(&mut k),
        17 => (
            h.prefs.listening[6] / 60000,
            listening_bars(&h.prefs.listening),
        )
            .hash(&mut k),
        18 => (h.prefs.sleeping(), h.prefs.sleep_end).hash(&mut k),
        19 => h
            .favorites
            .values()
            .map(|v| v.len())
            .sum::<usize>()
            .hash(&mut k),
        20 => (h.device.battery, h.device.charging).hash(&mut k),
        _ => {}
    }
    k.finish()
}
impl Field {
    fn capture(image: &[Pixel], id: u8, tile: Rect, pen: i32) -> Option<Self> {
        let cy = tile.y + tile.h / 2;
        let band = match id {
            12 => Rect {
                x: pen - 5,
                y: cy - 60,
                w: tile.x + tile.w - pen + 1,
                h: 112,
            },
            14 => Rect {
                x: tile.x,
                y: cy - 51,
                w: tile.w,
                h: 100,
            },
            17 => Rect {
                x: tile.x + 22,
                y: cy - 50,
                w: tile.w - 48,
                h: 102,
            },
            18..=20 => Rect {
                x: tile.x,
                y: cy - 72,
                w: tile.w,
                h: 130,
            },
            _ => return None,
        };
        let Rect { x, y, w, h } = band;
        if w <= 0 || x < tile.x || x + w > tile.x + tile.w || y < tile.y || y + h > tile.y + tile.h
        {
            return None;
        }
        let mut clean = Vec::new();
        clean.try_reserve_exact((w * h) as usize).ok()?;
        for row in y..y + h {
            let start = row as usize * W + x as usize;
            clean.extend_from_slice(&image[start..start + w as usize]);
        }
        Some(Self {
            id,
            tile,
            pen,
            band,
            clean,
            stamp: None,
        })
    }
    fn paint(&mut self, image: &mut [Pixel], h: &Shell, f: &mut Text) {
        let stamp = value_key(h, self.id);
        if self.stamp == Some(stamp) {
            return;
        }
        let Rect { x, y, w, h: height } = self.band;
        for (i, row) in self.clean.chunks_exact(w as usize).enumerate() {
            let start = (y as usize + i) * W + x as usize;
            image[start..start + row.len()].copy_from_slice(row);
        }
        let mut c = Canvas::new(image, W, W as i32, H as i32);
        c.set_clip(x, y, w, height);
        let hits = f.pending_hits();
        HomeApp::paint_value(h, f, &mut c, self.id, self.tile, self.pen);
        self.stamp = (f.pending_hits() == hits).then_some(stamp);
    }
}

#[derive(Default)]
struct Layer {
    fields: Vec<Field>,
    media: [Option<u64>; 3],
    image: Vec<Pixel>,
    rows: Vec<Run>,
    exposed: [Vec<(u32, Pixel)>; 6],
    hands: Vec<Hands>,
    progress: Option<(usize, Rect)>,
}
// Store the exact background used to build the layers until a new
// layout is committed. Album colours may change during an active pan.
enum Backdrop {
    Image(&'static [Pixel]),
    Strip(Box<[Pixel; H]>),
}

impl Backdrop {
    fn new(paper: i32, h: &Shell) -> Self {
        match paper {
            2 => Self::Strip(Box::new([0; H])),
            4 => Self::Strip(Box::new(super::super::icons::art_strip(h))),
            3 | 5 => Self::Image(super::super::icons::landscape(paper == 5)),
            _ => Self::Image(sky()),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Image(_) => 0,
            Self::Strip(_) => H * crate::canvas::PIXEL_BYTES,
        }
    }

    // A gap between launcher spans may cross several scanlines.
    #[inline]
    fn copy(&self, dst: &mut [Pixel], start: usize, end: usize) {
        match self {
            Self::Image(pixels) => dst[start..end].copy_from_slice(&pixels[start..end]),
            Self::Strip(rows) => {
                let mut at = start;
                while at < end {
                    let y = at / W;
                    let next = end.min((y + 1) * W);
                    dst[at..next].fill(rows[y]);
                    at = next;
                }
            }
        }
    }

    fn paint(&self, c: &mut Canvas) {
        match self {
            Self::Image(pixels) => c.blit(pixels, W),
            Self::Strip(rows) => {
                for (y, &color) in rows.iter().enumerate() {
                    c.rect(0, y as i32, W as i32, 1, color);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Deck {
    paper: Option<Backdrop>,
    layers: [Layer; 2],
    key: Option<u64>,
    // Signature of the actual unpressed transition image, not the latest
    // live repaint. The hands and progress are drawn after the cached layer.
    pub(super) snapshot: Option<u64>,
    snapshot_layer: Option<(u64, usize)>,
    layout: Option<u64>,
    retry_fields: bool,
    #[cfg(test)]
    builds: usize,
    pub(super) refresh_at: Option<u64>,
    // Absolute x of the left desk last sent to the screen. Page selection
    // can already have changed even though its animation is not finished.
    pub(super) painted_left: Option<i32>,
    retry_text: bool,
    retry_gen: Option<u64>,
    retry_at: u64,
}

fn buffer(b: &mut Vec<Pixel>) -> bool {
    if b.len() == W * H {
        return true;
    }
    if b.try_reserve_exact(W * H).is_err() {
        return false;
    }
    b.resize(W * H, 0);
    true
}

impl Layer {
    // A press moves the indexed spans down three pixels. Cache only the
    // wallpaper which will show through the holes at their old positions.
    // The spans for one slot are still consecutive and ordered at this point.
    fn index_press(&mut self, bg: &Backdrop, slot: usize, first: usize) {
        let Backdrop::Image(paper) = bg else { return };
        let spans = &self.rows[first..];
        let exposed = &mut self.exposed[slot % 6];
        let mut prev = 0;
        for span in spans {
            let mut x = span.left;
            while prev < spans.len() && spans[prev].y + 3 < span.y {
                prev += 1;
            }
            let mut j = prev;
            while x < span.end {
                while j < spans.len() && spans[j].y + 3 == span.y && spans[j].end <= x {
                    j += 1;
                }
                let mut stop = span.end;
                if let Some(above) = spans.get(j).filter(|s| s.y + 3 == span.y) {
                    if above.left <= x {
                        x = above.end;
                        continue;
                    }
                    stop = stop.min(above.left);
                }
                let n = (stop - x) as usize;
                // Pathological labels and allocation pressure keep the
                // general compositor. Never grow a slot past 16 KiB.
                let need = exposed.len() + n;
                if need > 2048 || (need > exposed.capacity()
                    && exposed.try_reserve_exact(need.next_power_of_two() - exposed.len()).is_err()) {
                    exposed.clear();
                    return;
                }
                let start = span.y as usize * W + x as usize;
                for i in start..start + n {
                    exposed.push((i as u32, paper[i]));
                }
                x = stop;
            }
        }
    }

    fn press(&self, dst: &mut [Pixel], slot: usize) -> bool {
        let exposed = &self.exposed[slot % 6];
        if exposed.is_empty() { return false; }
        dst.copy_from_slice(&self.image);
        for &(at, pixel) in exposed {
            dst[at as usize] = pixel;
        }
        for run in &self.rows {
            if run.slot as usize != slot { continue; }
            let start = run.y as usize * W + run.left as usize;
            let end = run.y as usize * W + run.end as usize;
            dst[start + 3 * W..end + 3 * W].copy_from_slice(&self.image[start..end]);
        }
        true
    }

    // Solid card interiors are one copy per scanline. Split text into
    // separate spans so the space between letters remains transparent.
    fn index(&mut self, background: &Backdrop, a: &HomeApp, id: usize) -> bool {
        let rect = a.rect(id);
        let wide = wide(a.grid.0[id]);
        let is_app = rect.w == 120;
        let left = if wide { 0 } else { (id % 2) * 240 };
        let end = if wide { W } else { left + 240 };
        let top = 55 + (id % 6 / 2) * 204;
        let mut strip = [0; W];
        for y in top..top + 204 {
            let row = &self.image[y * W..(y + 1) * W];
            let base = match background {
                Backdrop::Image(pixels) => &pixels[y * W..(y + 1) * W],
                Backdrop::Strip(rows) => {
                    strip.fill(rows[y]);
                    &strip[..]
                }
            };
            let mut x = left;
            let label = is_app && y >= rect.y as usize + 128;
            while x < end {
                while x < end && row[x] == base[x] {
                    x += 1
                }
                if x == end {
                    break;
                }
                let start = x;
                if label {
                    while x < end && row[x] != base[x] {
                        x += 1
                    }
                } else {
                    x = end;
                    while x > start && row[x - 1] == base[x - 1] {
                        x -= 1
                    }
                }
                if self.rows.len() >= LIMIT || self.rows.try_reserve(1).is_err() {
                    return false;
                }
                self.rows.push(Run {
                    slot: id as u16,
                    y: y as u16,
                    left: start as u16,
                    end: x as u16,
                });
                if !label {
                    break;
                }
            }
        }
        true
    }
    fn prepare(
        &mut self,
        a: &HomeApp,
        page: usize,
        h: &mut Shell,
        f: &mut Text,
        background: &Backdrop,
    ) -> bool {
        if !buffer(&mut self.image) {
            return false;
        }
        if self
            .rows
            .try_reserve_exact(3072usize.saturating_sub(self.rows.len()))
            .is_err()
        {
            return false;
        }
        background.copy(&mut self.image, 0, W * H);
        self.hands.clear();
        self.fields.clear();
        self.media = [None; 3];
        self.progress = None;
        self.rows.clear();
        for pixels in &mut self.exposed { pixels.clear(); }
        let start = page * 6;
        for i in start..start + 6 {
            let id = a.grid.0[i];
            if id == 0 || (i % 2 == 1 && wide(id)) {
                continue;
            }
            let mut cv = Canvas::new(&mut self.image, W, W as i32, H as i32);
            if id == 10 {
                self.progress = Some((i, a.rect(i)));
            }
            let hits = f.pending_hits();
            a.item_layer(h, &mut cv, f, i, a.rect(i), Some(&mut self.hands));
            if matches!(id, 10 | 13) {
                // 如果这次绘制用到了异步占位字形，不能把媒体 stamp 记为已刷新；
                // 否则后续增量重绘会跳过这张卡片，缺字状态直到切歌才恢复。
                let complete = f.pending_hits() == hits;
                self.media[(i % 6) / 2] = complete.then(|| value_key(h, id));
            }
            if matches!(id, 12 | 14 | 17..=20) {
                let pen = if id == 12 {
                    let Some(&(slot, cx, _, size)) = self.hands.last() else {
                        return false;
                    };
                    if slot != i {
                        return false;
                    }
                    cx - size / 2 + size + 25
                } else {
                    0
                };
                let Some(mut field) = Field::capture(&self.image, id, a.rect(i), pen) else {
                    return false;
                };
                if self.fields.try_reserve(1).is_err() {
                    return false;
                }
                field.paint(&mut self.image, h, f);
                self.fields.push(field);
            }
            let first = self.rows.len();
            if !self.index(background, a, i) {
                return false;
            }
            self.index_press(background, i, first);
        }
        // Within one scan line the left slot is always before the right.
        // Sort once when the cached deck changes, never on the drag path.
        self.rows.sort_unstable_by_key(|r| (r.y, r.left));
        true
    }
    // The shape of a wide glass card never depends on album art, title,
    // or transport state. Repaint just its own rectangle on a cover change.
    // Its existing outer scanline ranges remain valid. No third framebuffer.
    fn refresh_cards(&mut self, a: &HomeApp, page: usize, h: &mut Shell, f: &mut Text, bg: &Backdrop) {
        for row in 0..3 {
            let i = page * 6 + row * 2;
            let id = a.grid.0[i];
            if !matches!(id, 10 | 13) {
                continue;
            }
            let stamp = value_key(h, id);
            if self.media[row] == Some(stamp) {
                continue;
            }
            let r = a.rect(i);
            for y in r.y..r.y + r.h {
                let start = y as usize * W + r.x as usize;
                let end = start + r.w as usize;
                bg.copy(&mut self.image, start, end);
            }
            let mut c = Canvas::new(&mut self.image, W, W as i32, H as i32);
            c.set_clip(r.x, r.y, r.w, r.h);
            let hits = f.pending_hits();
            a.item_layer(h, &mut c, f, i, r, Some(&mut self.hands));
            self.media[row] = (f.pending_hits() == hits).then_some(stamp);
        }
    }
    // 便宜的补字路径：卡片与数值由 refresh_cards/Field 重画，桌面图标的标题
    // 直接画在壁纸上，必须同样从背景恢复文字带再重画，否则首次建层时缺字会
    // 一直留在缓存里，桌面启动器只剩图标没有名字。
    fn refresh_labels(&mut self, a: &HomeApp, page: usize, f: &mut Text, bg: &Backdrop) -> bool {
        if self.image.is_empty() { return true; }
        let start = page * 6;
        for i in start..start + 6 {
            let id = a.grid.0[i];
            if id == 0 || wide(id) || matches!(id, 14 | 18..=20) || (i % 2 == 1 && wide(id)) {
                continue;
            }
            let r = a.rect(i);
            let cx = r.x + r.w / 2;
            let x0 = (cx - 100).clamp(0, W as i32);
            let x1 = (cx + 100).clamp(0, W as i32);
            let y0 = (r.y + 126).max(0);
            let y1 = (r.y + 170).min(H as i32);
            for y in y0..y1 {
                let s = y as usize * W + x0 as usize;
                let e = y as usize * W + x1 as usize;
                bg.copy(&mut self.image, s, e);
            }
            let mut c = Canvas::new(&mut self.image, W, W as i32, H as i32);
            c.set_clip(x0, y0, x1 - x0, y1 - y0);
            let py = r.y + 157;
            f.draw_center(&mut c, cx - 95, cx + 95, py + 2, title(id), 30., 0, 170);
            f.draw_center(&mut c, cx - 95, cx + 95, py, title(id), 30., WHITE, 255);
            // The placeholder and the final glyph have different holes.
            // Rebuild both span lists together or a press leaves ghost ink.
            self.rows.retain(|run| run.slot as usize != i);
            self.exposed[i % 6].clear();
            let first = self.rows.len();
            if !self.index(bg, a, i) { return false; }
            self.index_press(bg, i, first);
        }
        self.rows.sort_unstable_by_key(|r| (r.y, r.left));
        true
    }
    fn composite(
        &self,
        c: &mut Canvas,
        dx: i32,
        pressed: Option<usize>,
        time: &str,
        second: i32,
        progress: i32,
    ) {
        if dx.abs() >= W as i32 || self.image.is_empty() {
            return;
        }
        if dx == 0 && pressed.is_none() {
            c.blit(&self.image, W)
        } else {
            for &Run { slot, y, left, end } in &self.rows {
                let x = dx + left as i32;
                if x >= W as i32 || dx + end as i32 <= 0 {
                    continue;
                }
                let y = y as usize;
                let w = (end - left) as usize;
                let dy = if Some(slot as usize) == pressed { 3 } else { 0 };
                let src = &self.image[y * W + left as usize..y * W + end as usize];
                c.blit_at(src, w, x, y as i32 + dy, w as i32, 1, 255);
            }
        }
        self.details(c, dx, pressed, time, second, progress);
    }
    fn details(
        &self,
        c: &mut Canvas,
        dx: i32,
        pressed: Option<usize>,
        time: &str,
        second: i32,
        progress: i32,
    ) {
        if let Some((slot, r)) = self.progress {
            let dy = if Some(slot) == pressed { 3 } else { 0 };
            progress_fill(c, r.x + dx, r.y + dy, r.w, r.h, progress);
        }
        for &(slot, x, y, sz) in &self.hands {
            let dy = if Some(slot) == pressed { 3 } else { 0 };
            super::super::dial::hands(c, x + dx, y + dy, sz, time, second)
        }
    }
}
impl HomeApp {
    // A stationary icon press gives us time to update the unpressed copy.
    // The cached layer has neither hands nor progress, so it also erases
    // their old positions. Never patch a different page or widget revision.
    pub(super) fn prepare_icon(&mut self, h: &mut Shell) {
        let deck = &self.deck;
        if deck.snapshot.is_none() || !deck.ready() || deck.refresh_at.is_some()
            || h.home_retry.is_some() || !h.mem_available_kb.is_some_and(|kb| kb >= 9 * 1024)
            || deck.snapshot_layer != Some((Deck::signatures(self, h).1, self.page))
            || deck.snapshot_layer.map(|s| s.0) != deck.key
        {
            return;
        }
        let sec = h.wall().rem_euclid(60) as i32;
        let progress = h.playback.progress_1024();
        let stamp = deck.snapshot_key(self, h, sec, progress);
        if deck.snapshot == Some(stamp) { return; }
        let (Some(bright), Some(dim)) = (&mut h.home_snap, &mut h.home_dim_snap) else { return };
        let layer = &deck.layers[self.page];
        if layer.image.len() != W * H || bright.len() != W * H || dim.len() != W * H {
            return;
        }
        let mut copy = |x: i32, y: i32, w: i32, height: i32| {
            for row in y..y + height {
                let i = row as usize * W + x as usize;
                bright[i..i+w as usize].copy_from_slice(&layer.image[i..i+w as usize]);
            }
        };
        if let Some((_, r)) = layer.progress {
            copy(r.x + 36, r.y + r.h - 20, r.w - 72, 5);
        }
        for &(_, cx, cy, size) in &layer.hands {
            copy(cx - size/2, cy - size/2, size, size);
        }
        layer.details(&mut Canvas::new(bright, W, W as i32, H as i32),
            0, None, &h.device.time, sec, progress);
        crate::shell::backdrop::refresh(bright, dim, &mut h.home_filter);
        self.deck.snapshot = Some(stamp);
    }
}
impl Deck {
    fn snapshot_key(&self, a: &HomeApp, h: &Shell, sec: i32, progress: i32) -> u64 {
        let mut k = DefaultHasher::new();
        (self.key, a.page).hash(&mut k);
        let layer = &self.layers[a.page];
        if !layer.hands.is_empty() {
            (&h.device.time, sec).hash(&mut k);
        }
        if layer.progress.is_some() {
            progress.hash(&mut k);
        }
        k.finish()
    }

    pub(super) fn snapshot_current(&self, a: &HomeApp, h: &Shell) -> bool {
        self.snapshot.is_some() && self.ready() && self.refresh_at.is_none()
            && h.home_retry.is_none() && h.home_snap.is_some() && h.home_dim_snap.is_some()
            && h.mem_available_kb.is_some_and(|kb| kb >= 9 * 1024)
            && self.key == Some(Self::signatures(a, h).1)
            && self.snapshot == Some(self.snapshot_key(a, h, h.wall().rem_euclid(60) as i32,
                h.playback.progress_1024()))
    }

    pub(super) fn retry_deadline(&self) -> Option<u64> {
        self.retry_gen.map(|_| self.retry_at)
    }

    pub(super) fn stale(&self, a: &HomeApp, h: &Shell) -> bool {
        self.ready() && self.refresh_at.is_none() && self.key != Some(Self::signatures(a, h).1)
    }

    // A pending glyph changes readiness, not allocation. At 9–12 MiB the
    // resident deck can still paint and finish its throttled text retry.
    pub(super) fn can_paint(&self, a: &HomeApp, h: &Shell) -> bool {
        let available = h.mem_available_kb.unwrap_or(0);
        // Two 480×720 XRGB layers cost about 2.64 MiB. Reuse an existing
        // layout below 12 MiB, but leave at least 9 MiB for other work.
        available >= 12 * 1024
            || (available >= 9 * 1024
                && self.key.is_some()
                && self.layout == Some(Self::signatures(a, h).0))
    }

    pub(super) fn ready(&self) -> bool {
        self.key.is_some() && !self.retry_text && !self.retry_fields
    }
    pub(super) fn bytes(&self) -> usize {
        self.paper.as_ref().map_or(0, Backdrop::bytes)
            + self
                .layers
                .iter()
                .map(|v| {
                    v.image.capacity() * crate::canvas::PIXEL_BYTES
                        + v.rows.capacity() * std::mem::size_of::<Run>()
                        + v.exposed.iter().map(|p| p.capacity() * std::mem::size_of::<(u32, Pixel)>()).sum::<usize>()
                        + v.hands.capacity() * std::mem::size_of::<Hands>()
                        + v.fields.capacity() * std::mem::size_of::<Field>()
                        + v.fields
                            .iter()
                            .map(|v| v.clean.capacity() * crate::canvas::PIXEL_BYTES)
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
    // Only the visible content invalidates a finished raster. A glyph
    // loaded by an unrelated page cannot change the cached native pixels.
    #[cfg(test)]
    fn state(a: &HomeApp, h: &Shell, _f: &Text) -> u64 {
        Self::signatures(a, h).1
    }
    fn signatures(a: &HomeApp, h: &Shell) -> (u64, u64) {
        let mut k = DefaultHasher::new();
        a.grid.0.hash(&mut k);
        (h.prefs.get("glass"), h.prefs.get("paper"), h.th.dark).hash(&mut k);
        if h.prefs.get("paper") == 4 {
            h.art_palette().hash(&mut k);
        }
        if a.grid.0.iter().any(|id| matches!(*id, 12 | 14)) {
            (h.prefs.get("clock24"), &h.device.date_line).hash(&mut k);
        }
        let layout = k.finish();
        for (i, &id) in a.grid.0.iter().enumerate() {
            if matches!(id, 10 | 12..=14 | 17..=20) && !(wide(id) && i % 2 == 1) {
                value_key(h, id).hash(&mut k)
            }
        }
        (layout, k.finish())
    }
    /// Merge the two ordered sets of visible spans with the stationary
    /// wallpaper. Each native destination pixel is written once, in order.
    /// Do not read framebuffer memory. Cropped or padded targets, pressed
    /// tiles and single-page frames keep the general compositor below.
    fn pan(&self, dst: &mut [Pixel], paper: &Backdrop, left: i32) {
        debug_assert!((-479..0).contains(&left));
        let mut lists = [
            self.layers[0].rows.as_slice(),
            self.layers[1].rows.as_slice(),
        ];
        let mut cursor = 0;
        loop {
            // At equal y the left desk always comes first.
            let i = match (lists[0].first(), lists[1].first()) {
                (Some(a), Some(b)) => usize::from(a.y > b.y),
                (Some(_), None) => 0,
                (None, Some(_)) => 1,
                (None, None) => break,
            };
            let run = lists[i][0];
            lists[i] = &lists[i][1..];
            let dx = left + i as i32 * W as i32;
            let x = (dx + run.left as i32).max(0);
            let end = (dx + run.end as i32).min(W as i32);
            if x >= end {
                continue;
            }
            let y = run.y as usize * W;
            let start = y + x as usize;
            let stop = y + end as usize;
            let source = y + (x - dx) as usize;
            if start > cursor {
                paper.copy(dst, cursor, start);
            }
            dst[start..stop].copy_from_slice(&self.layers[i].image[source..source + stop - start]);
            cursor = stop;
        }
        paper.copy(dst, cursor, W * H);
    }

    pub(super) fn frame(
        &mut self,
        a: &HomeApp,
        h: &mut Shell,
        c: &mut Canvas,
        f: &mut Text,
        offset: i32,
        now: u64,
    ) -> bool {
        let busy = a.press.is_some() || a.slide.is_some() || a.overlay.is_some();
        let paper = h.prefs.get("paper");
        if self.key.is_none() || !busy {
            let (layout, key) = Self::signatures(a, h);
            // 只节流同一份内容的补字。布局、壁纸、卡片数值变化不能被吞掉。
            let retry_wait = self.retry_gen == Some(f.generation()) && now < self.retry_at;
            if self.key == Some(key) && (self.ready() || retry_wait) {
                self.refresh_at = None;
            } else if self.refresh_at.is_none()
                && self.key.is_some()
                && self.layout == Some(layout)
            {
                // 字形还没就绪（retry_text）只需要重画卡片与文字，不能因此整层
                // 重建：解锁那一帧曾因此吃掉 70ms，占掉四个扫描周期。
                let Some(bg) = self.paper.as_ref() else { return false };
                let hits = f.pending_hits();
                for (page, layer) in self.layers.iter_mut().enumerate() {
                    layer.refresh_cards(a, page, h, f, bg);
                    // A card value change cannot alter complete icon labels.
                    if self.retry_text && !layer.refresh_labels(a, page, f, bg) {
                        *self = Self::default();
                        return false;
                    }
                    for field in &mut layer.fields {
                        field.paint(&mut layer.image, h, f);
                    }
                }
                let pending = f.pending_hits() != hits;
                self.retry_text = pending;
                self.retry_fields = pending;
                self.retry_gen = pending.then(|| f.generation());
                self.retry_at = if pending { now.saturating_add(120) } else { 0 };
                self.key = Some(key);
            } else if self.key.is_none() || self.refresh_at.is_none() {
                // 整层重建要 40-80ms。R3_PROF 下打出触发原因，避免在解锁路径上
                // 靠猜。
                if h.diag_prof {
                    eprintln!(
                        "prof deck rebuild key_none={} layout_same={} refresh_none={} retry_text={} retry_fields={}",
                        self.key.is_none(),
                        self.layout == Some(layout),
                        self.refresh_at.is_none(),
                        self.retry_text,
                        self.retry_fields
                    );
                }
                self.key = None;
                let bg = self.paper.insert(Backdrop::new(paper, h));
                let hits = f.pending_hits();
                for page in [a.page, 1 - a.page] {
                    if page==1 && a.page==0 && a.grid.0[6..]==[0;6] {
                        self.layers[page]=Default::default();
                        continue;
                    }
                    if !self.layers[page].prepare(a, page, h, f, bg) {
                        *self = Self::default();
                        return false;
                    }
                }
                // Some cover data may first become available inside prepare().
                let (layout, key) = Self::signatures(a, h);
                self.layout = Some(layout);
                self.key = Some(key);
                let pending = f.pending_hits() != hits;
                self.retry_text = pending;
                self.retry_fields = pending;
                self.retry_gen = pending.then(|| f.generation());
                self.retry_at = if pending { now.saturating_add(120) } else { 0 };
                #[cfg(test)]
                {
                    self.builds += 1;
                }
                self.refresh_at = None;
            }
        }
        let press = a
            .press
            .as_ref()
            .filter(|p| !p.moved && !p.horizontal && p.feedback)
            .and_then(|p| a.slot(p.x, p.y));
        let sec = h.wall().rem_euclid(60) as i32;
        let progress = h.playback.progress_1024();
        if h.rendering_snapshot() && !busy && offset == 0 && self.ready() && self.refresh_at.is_none() {
            self.snapshot = Some(self.snapshot_key(a, h, sec, progress));
            self.snapshot_layer = self.key.map(|key| (key, a.page));
        }
        if offset != 0 || press.is_some() {
            let Some(bg) = self.paper.as_ref() else { return false };
            if let Some(slot) = press.filter(|_| offset == 0) {
                let layer = &self.layers[a.page];
                if c.contiguous_full(W, H).is_some_and(|dst| layer.press(dst, slot)) {
                    layer.details(c, 0, press, &h.device.time, sec, progress);
                    return true;
                }
            }
            let left = offset - a.page as i32 * W as i32;
            if press.is_none() && left < 0 && left > -(W as i32) {
                if let Some(dst) = c.contiguous_full(W, H) {
                    self.pan(dst, bg, left);
                    for i in 0..2 {
                        self.layers[i].details(
                            c,
                            left + (i * W) as i32,
                            None,
                            &h.device.time,
                            sec,
                            progress,
                        );
                    }
                    return true;
                }
            }
            bg.paint(c);
        }
        for i in 0..2 {
            let dx = offset + (i as i32 - a.page as i32) * W as i32;
            self.layers[i].composite(c, dx, press, &h.device.time, sec, progress);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_snapshot_tracks_live_details_and_previous_backdrop() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.mem_available_kb = Some(18 * 1024);
        h.home_snap = Some(vec![0; W * H]);
        h.home_dim_snap = Some(vec![0; W * H]);
        h.playback.total = 1024;
        h.playback.pos = 0;
        a.deck.layers[0].progress = Some((0, a.rect(0)));
        a.deck.key = Some(Deck::signatures(&a, &h).1);
        a.deck.snapshot = Some(a.deck.snapshot_key(&a, &h, 0, 0));
        assert!(a.deck.snapshot_current(&a, &h));
        h.playback.pos = 512;
        assert!(!a.deck.snapshot_current(&a, &h));
        h.playback.pos = 0;
        a.deck.retry_fields = true;
        assert!(!a.deck.snapshot_current(&a, &h));
        a.deck.retry_fields = false;
        h.cover_revision += 1;
        assert!(!a.deck.snapshot_current(&a, &h));
        // A later live repaint updates the deck, not the frozen image.
        a.deck.key = Some(Deck::signatures(&a, &h).1);
        assert!(!a.deck.snapshot_current(&a, &h));
        a.deck.layers[0].hands.push((4, 127, 525, 120));
        let key = a.deck.snapshot_key(&a, &h, 15, 0);
        assert_ne!(key, a.deck.snapshot_key(&a, &h, 16, 0));
        h.device.time.push('1');
        assert_ne!(key, a.deck.snapshot_key(&a, &h, 15, 0));
    }

    #[test]
    #[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
    fn icon_press_repairs_changed_clock_and_progress_without_press_pixels() {
        let mut h = Shell::new();
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(18 * 1024);
        h.playback.total = 1024;
        h.playback.pos = 947;
        h.device.time = "18:32".into();
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        h.render_home_snapshot(&mut f);
        h.playback.pos = 318;
        // An unset clock removes both hands. This also keeps the reference
        // independent of a wall-clock rollover between the two renders.
        h.device.time.clear();
        h.down(352, 546, 10);
        let bright = h.home_snap.clone().unwrap();
        let dim = h.home_dim_snap.clone().unwrap();
        h.cancel_touch();
        h.invalidate_home();
        h.render_home_snapshot(&mut f);
        assert!(h.home_snap.as_ref().unwrap() == &bright);
        assert!(h.home_dim_snap.as_ref().unwrap() == &dim);
    }

    #[test]
    #[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
    fn icon_launch_reuses_only_an_identical_unpressed_widget_snapshot() {
        let mut h = Shell::new();
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(18 * 1024);
        assert!(h.restore_grid("v2 10 10 1 2 5 4 0 0 0 0 0 0"));
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        h.render_home_snapshot(&mut f);
        let bright = h.home_snap.clone();
        let dim = h.home_dim_snap.clone();
        h.down(352, 546, 10);
        let mut frame = vec![0; W * H];
        h.draw(&mut Canvas::new(&mut frame, W, 480, 720), &mut f, 70);
        h.up(352, 546, 80);
        assert!(h.surface.is_some() && h.home_snap.is_some() && h.home_dim_snap.is_some());
        h.tick_anims(80);
        assert!(h.home_snap == bright && h.home_dim_snap == dim);
        h.invalidate_home();
        h.render_home_snapshot(&mut f);
        assert!(h.home_snap == bright && h.home_dim_snap == dim);
        // Simulate the playback poll between input and the first launch frame.
        h.surface = None;
        h.down(352, 546, 110);
        h.up(352, 546, 170);
        assert!(h.home_snap.is_some());
        h.playback.total = 1024;
        h.playback.pos = 520;
        h.tick_anims(170);
        assert!(h.home_snap.is_none() && h.home_dim_snap.is_none());
    }

    #[test]
    fn album_and_solid_wallpapers_match_full_size_pixels_across_pan_gaps() {
        let h = Shell::new();
        let mut full = vec![0; W * H];
        for id in [2, 4] {
            super::super::super::icons::wallpaper(
                &mut Canvas::new(&mut full, W, 480, 720), &h, id, 0, 0, 480, 720, 0,
            );
            let bg = Backdrop::new(id, &h);
            assert_eq!(bg.bytes(), H * crate::canvas::PIXEL_BYTES);
            let mut got = vec![53; W * H];
            for (a, b) in [(0, 0), (3, W - 1), (W + 17, 9 * W + 25), (11 * W, H * W)] {
                bg.copy(&mut got, a, b);
                assert_eq!(&got[a..b], &full[a..b]);
            }
            assert_eq!(got[W], 53);
            let mut c = Canvas::new(&mut got, W, 480, 720);
            c.set_clip(1, 1, 478, 717);
            bg.paint(&mut c);
            for y in 1..718 {
                assert_eq!(&got[y * W + 1..y * W + 479], &full[y * W + 1..y * W + 479]);
            }
            assert_eq!(got[W], 53);
        }
    }

    #[test]
    fn pending_deck_survives_moderate_pressure_without_allocating_new_layout() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.prefs.set("paper", 0);
        h.mem_available_kb=Some(12*1024);
        assert!(a.deck.can_paint(&a,&h));
        h.mem_available_kb=Some(12*1024-1);
        assert!(!a.deck.can_paint(&a,&h));
        let (layout,key)=Deck::signatures(&a,&h);
        a.deck.layout=Some(layout);
        a.deck.key=Some(key);
        a.deck.retry_text=true;
        assert!(!a.deck.ready());
        assert!(a.deck.can_paint(&a,&h));
        h.mem_available_kb=Some(8*1024);
        assert!(!a.deck.can_paint(&a,&h));
    }
    #[test]
    #[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
    fn trimmed_home_preserves_pressed_icons_and_live_clock() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(18 * 1024);
        a.grid = Grid([2, 5, 3, 4, 1, 6, 12, 12, 13, 13, 17, 17]);
        let mut font = Text::load().unwrap();
        let mut bright = vec![0; W * H];
        h.device.time = "12:00".into();
        a.grid_frame(&mut h, &mut Canvas::new(&mut bright, W, 480, 720), &mut font, 0);
        assert!(a.deck.ready());
        h.mem_available_kb = Some(8 * 1024);
        h.device.time = "03:30".into();
        a.touch_down(&mut h, 348, 342, 100);
        let mut expected = vec![0; W * H];
        let mut actual = vec![0; W * H];
        let wall = h.wall();
        a.live_grid(&mut h, &mut Canvas::new(&mut expected, W, 480, 720), &mut font, 120);
        assert!(expected != bright);
        h.home_snap = Some(bright);
        a.grid_frame(&mut h, &mut Canvas::new(&mut actual, W, 480, 720), &mut font, 120);
        let diff = actual.iter().zip(&expected).filter(|(a,b)| a != b).count();
        if wall == h.wall() { assert_eq!(diff, 0); } else { assert!(diff < 360); }
        assert_eq!(a.deck.bytes(), 0);
        a.touch_up(&mut h, 348, 342, 165);
        assert!(h.home_snap.is_some() && h.surface.is_some());
    }

    #[test]
    #[ignore = "requires R3_FONT and deterministic glyph rasterization"]
    fn two_desks_keep_stationary_pixels_and_do_not_rebuild_during_motion() {
        let mut h = Shell::new();
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(17 * 1024);
        let mut a = HomeApp::new();
        a.grid = Grid([10, 10, 3, 2, 1, 4, 12, 12, 13, 13, 17, 17]);
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        for material in 0..3 {
            h.prefs.set("glass", material);
            h.prefs.set("paper", [0, 3, 4][material as usize]);
            for page in 0..2 {
                a.page = page;
                let stride = W + 7;
                let mut expected = vec![0x33a5; stride * H];
                let mut got = expected.clone();
                h.device.time = "09:09".into();
                let t = h.wall();
                a.live_grid(
                    &mut h,
                    &mut Canvas::new(&mut expected, stride, 480, 720),
                    &mut f,
                    100,
                );
                a.grid_frame(
                    &mut h,
                    &mut Canvas::new(&mut got, stride, 480, 720),
                    &mut f,
                    100,
                );
                assert!(a.deck.ready());
                // Two native desktops plus row spans and clean value strips.
                // A third full-screen wallpaper must never fit this budget.
                let budget = (2 * W * H + 160_000) * crate::canvas::PIXEL_BYTES;
                assert!(a.deck.bytes() <= budget, "{} > {budget}", a.deck.bytes());
                assert!(a.deck.paper.as_ref().unwrap().bytes() <= H * crate::canvas::PIXEL_BYTES);
                let diff = got.iter().zip(&expected).filter(|(a, b)| a != b).count();
                if t == h.wall() {
                    assert_eq!(diff, 0, "page {page}, material {material}")
                } else {
                    assert!(diff < 360)
                }
            }
        }
        let key = a.deck.key;
        let mut live = vec![0; W * H];
        a.touch_down(&mut h, 65, 384, 200);
        for n in 0..13 {
            a.touch_move(&mut h, 65 + n * 29, 384, 201 + 10 * n as u64);
            a.grid_frame(
                &mut h,
                &mut Canvas::new(&mut live, W, 480, 720),
                &mut f,
                201 + 10 * n as u64,
            );
            assert_eq!(a.deck.key, key);
        }
        a.touch_cancel();
        h.mem_available_kb = Some(8 * 1024);
        a.grid_frame(
            &mut h,
            &mut Canvas::new(&mut live, W, 480, 720),
            &mut f,
            600,
        );
        assert_eq!(a.deck.bytes(), 0);
    }
    #[test]
    #[ignore = "requires R3_FONT and deterministic glyph rasterization"]
    fn release_and_settling_frames_defer_both_transition_images_until_idle() {
        let mut h = Shell::new();
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(17 * 1024);
        assert!(h.restore_grid("v2 10 10 3 2 1 4 12 12 13 13 17 17"));
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut frame = vec![0; W * H];
        let mut c = Canvas::new(&mut frame, W, W as i32, H as i32);
        h.draw(&mut c, &mut f, 10);
        h.prepare_idle(&mut f, 10);
        assert!(h.home_snap.is_some() && h.home_dim_snap.is_some());
        let bright = h.home_snap.as_ref().unwrap().as_ptr();
        let dim = h.home_dim_snap.as_ref().unwrap().as_ptr();
        h.down(390, 449, 50);
        h.mv(77, 449, 240);
        h.up(77, 449, 250);
        for now in [250, 266, 348, 465] {
            h.draw(&mut c, &mut f, now);
            assert!(h.in_motion());
            h.prepare_idle(&mut f, now);
            assert!(h.home_snap.is_none() && h.home_dim_snap.is_none());
        }
        assert_eq!(h.home_spares[0].as_ref().unwrap().as_ptr(), bright);
        assert_eq!(h.home_spares[1].as_ref().unwrap().as_ptr(), dim);
        h.draw(&mut c, &mut f, 490);
        assert!(!h.in_motion());
        assert!(h.home_snap.is_none() && h.home_dim_snap.is_none());
        h.prepare_idle(&mut f, 490);
        assert!(h.home_snap.is_some() && h.home_dim_snap.is_some());
        assert_eq!(h.home_snap.as_ref().unwrap().as_ptr(), bright);
        assert_eq!(h.home_dim_snap.as_ref().unwrap().as_ptr(), dim);
        assert!(h.home_spares.iter().all(Option::is_none));
        let mut expected = vec![0; W * H];
        crate::shell::backdrop::prepare(h.home_snap.as_ref().unwrap(), &mut expected);
        assert!(h.home_dim_snap.as_ref().unwrap() == &expected);
        assert_eq!(
            &frame[60 * W..660 * W],
            &h.home_snap.as_ref().unwrap()[60 * W..660 * W]
        );
    }

    #[test]
    fn invalid_snapshot_storage_is_bounded_and_dropped_under_pressure() {
        let mut h = Shell::new();
        h.mem_available_kb = Some(16 * 1024);
        h.home_snap = Some(vec![123; W * H]);
        h.home_dim_snap = Some(vec![321; W * H]);
        for _ in 0..6 {
            h.invalidate_home();
        }
        assert!(h.home_snap.is_none() && h.home_dim_snap.is_none());
        assert_eq!(
            h.home_spares.iter().flatten().map(Vec::len).sum::<usize>(),
            2 * W * H
        );
        h.mem_available_kb = Some(8 * 1024);
        h.invalidate_home();
        assert!(h.home_spares.iter().all(Option::is_none));
    }
    #[test]
    fn a_regrab_parks_the_visible_offset_until_the_first_real_move() {
        for (page, sign) in [(1, 1), (0, -1)] {
            for elapsed in [30, 35, 60, 90, 110, 135, 170] {
                let (mut a, mut h) = (HomeApp::new(), Shell::new());
                a.grid = Grid([10, 10, 3, 2, 1, 4, 12, 12, 13, 13, 17, 17]);
                a.deck.key = Some(1);
                a.page = page;
                a.slide = Some((184 * sign, 100, -7 * sign));
                let now = 100 + elapsed;
                let at = a.slide_offset(now);
                assert_ne!(at, 0);
                assert!(a.tracking_page(now));
                assert!(a.touch_down(&mut h, 240, 449, now));
                assert_eq!(a.display_offset(now), at);
                for time in [now, now + 8, now + 16] {
                    assert!(!a.tracking_page(time));
                    assert!(!a.animating(time));
                    assert_eq!(a.display_offset(time), at);
                }
                a.touch_move(&mut h, 240, 450, now + 9);
                assert!(!a.tracking_page(now + 9));
                a.touch_move(&mut h, 240 + 6 * sign, 449, now + 18);
                assert!(a.tracking_page(now + 18));
                assert!((1..=6).contains(&((a.display_offset(now + 18) - at) * sign)));
                assert_eq!(a.display_offset(now + 54), at + 6 * sign);
                assert!(!a.tracking_page(now + 54));
            }
        }
    }

    #[test]
    #[ignore = "requires the device font"]
    fn catching_a_slide_freezes_the_painted_position_without_requesting_a_pan() {
        let mut h = Shell::new();
        h.mem_available_kb = Some(18 * 1024);
        h.lock = 0;
        h.route = Route::Home;
        assert!(h.restore_grid("v2 10 10 1 2 5 4 17 17 13 13 14 20"));
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut frame = vec![0; W * H];
        let mut c = Canvas::new(&mut frame, W, 480, 720);
        h.draw(&mut c, &mut f, 1);
        assert!(!h.contact_down(390, 449, 2));
        h.mv(250, 449, 100);
        h.mv(90, 449, 200);
        h.draw(&mut c, &mut f, 201);
        h.up(90, 449, 204);
        h.draw(&mut c, &mut f, 253);
        assert!(h.tracking_home_page(263));
        assert!(h.frame_due(263));
        assert!(!h.contact_down(85, 449, 263));
        assert!(!h.frame_due(280));
        h.mv(92, 449, 281);
        assert!(h.frame_due(281));
        h.up(92, 449, 286);

        for page in 0..=1 {
            let mut a = HomeApp::new();
            a.grid = Grid([10, 10, 1, 2, 5, 4, 17, 17, 13, 13, 14, 20]);
            a.deck.key = Some(123);
            a.deck.painted_left = Some(-325);
            a.page = page;
            a.slide = Some((if page == 1 { 180 } else { -325 }, 100, 0));
            a.touch_down(&mut h, 220, 449, 140);
            let anchor = page as i32 * 480 - 325;
            assert_eq!(a.display_offset(160), anchor);
            a.touch_move(&mut h, 245, 449, 172);
            assert_eq!(a.display_offset(230), anchor + 25);
        }
    }

    #[test]
    fn contacts_interpolate_without_prediction_lag_on_stop_or_stale_reversal() {
        let mut path = Contacts::default();
        path.reset(0, 40);
        path.record(16, 50);
        assert_eq!(path.position(18, 50), 50);
        path.record(32, 60);
        assert_eq!(path.position(38, 60), 55);
        assert_eq!(path.position(50, 60), 60);
        path.record(48, 70);
        path.record(49, 63);
        assert_eq!(path.position(49, 63), 63);
        path.record(49, 61);
        assert_eq!(path.position(49, 61), 61);
        path.record(90, 54);
        assert_eq!(path.position(91, 54), 54);
        assert!(!path.active(126));
        path.record(60, 59);
        assert_eq!(path.position(61, 59), 59);
    }

    #[test]
    fn held_start_uses_actual_motion_interval_and_keeps_direction() {
        for sign in [-1, 1] {
            for hold in [38, 65, 130, 322] {
                let mut path = Contacts::default();
                path.reset(0, 200);
                path.record(17, 200);
                let first = 200 + sign * 8;
                path.record(hold, first);
                let start = path.sample(0, hold, first);
                assert_eq!(start, 200 + sign * 2);
                assert_eq!(path.sample(0, hold + 16, first), first);
                let second = first + sign * 8;
                path.record(hold + 16, second);
                assert_eq!(path.sample(0, hold + 16, second), first + sign);
                assert_eq!(path.sample(0, hold + 32, second), second);
                path.record(hold + 33, first);
                assert_eq!(path.sample(0, hold + 33, first), first);
            }
        }
    }

    #[test]
    fn short_first_motion_is_split_across_two_paints_only_once() {
        // The first pan can return within a few milliseconds. At 120 Hz
        // the next report may still be in flight when the second draw starts.
        for page in 0..=1 {
            let (mut a, mut h) = (HomeApp::new(), Shell::new());
            a.grid.place(6, 5);
            a.deck.key = Some(1);
            a.page = page;
            let (x, sign) = if page == 0 { (390, -1) } else { (90, 1) };
            let origin = -(page as i32) * 480;
            for change in 2..=12 {
                for delay in 2..=11 {
                    a.deck.painted_left = Some(origin);
                    a.touch_down(&mut h, x, 449, 0);
                    a.touch_move(&mut h, x + sign * change, 449, 18);
                    let first = a.display_offset(18);
                    assert!((1..change).contains(&(first * sign)));
                    // Merely calculating a frame must not consume the first step.
                    assert_eq!(a.display_offset(18), first);
                    a.deck.painted_left = Some(origin + first);
                    assert_eq!(a.display_offset(18 + delay), sign * change);
                    a.deck.painted_left = Some(origin + sign * change);
                    assert_eq!(a.display_offset(19 + delay), sign * change);
                    a.touch_move(&mut h, x, 449, 30);
                    assert_eq!(a.display_offset(30), 0);
                    a.touch_cancel();
                }
            }
        }
    }

    #[test]
    fn held_first_step_paints_twice_even_with_no_second_report() {
        for page in [0usize, 1] {
            let (mut a, mut h) = (HomeApp::new(), Shell::new());
            a.grid.place(6, 5);
            a.deck.key = Some(1);
            a.page = page;
            let (x, sign) = if page == 0 { (390, -1) } else { (90, 1) };
            a.touch_down(&mut h, x, 546, 10);
            a.tick(&mut h, 70);
            a.touch_move(&mut h, x + sign * 5, 546, 140);
            assert_eq!(a.display_offset(140), sign);
            assert_eq!(a.display_offset(156), sign * 5);
            assert_eq!(a.display_offset(190), sign * 5);
            a.touch_cancel();
            assert!(!a.tracking_page(191));
        }
    }

    #[test]
    fn lift_continues_the_displayed_trajectory_but_decides_from_actual_finger() {
        for page in [0usize, 1] {
            let (mut a, mut h) = (HomeApp::new(), Shell::new());
            a.grid.place(6, 5);
            a.deck.key = Some(1);
            a.page = page;
            let (x, sign) = if page == 0 { (390, -1) } else { (90, 1) };
            a.touch_down(&mut h, x, 546, 0);
            for i in 1..=30 {
                a.touch_move(&mut h, x + i * sign * 10, 546, i as u64 * 16);
            }
            let drawn = a.display_offset(480);
            assert!(drawn.abs() < 300 && drawn.abs() > 285);
            h.gvx = sign * 10;
            a.touch_up(&mut h, x + sign * 300, 546, 480);
            assert_eq!(a.page, 1 - page);
            assert_eq!(a.slide_offset(480) + sign * 480, drawn);
            let next = a.slide_offset(496) + sign * 480;
            assert!((8..=14).contains(&((next - drawn) * sign)));
            assert_eq!(a.slide_offset(480 + SETTLE_MS), 0);
        }
    }

    #[test]
    fn stationary_drag_converges_and_edge_clamping_uses_actual_contact() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.grid.place(6, 5);
        a.deck.key = Some(1);
        a.touch_down(&mut h, 390, 450, 0);
        for i in 1..=15 {
            a.touch_move(&mut h, 390 - i * 4, 450, i as u64 * 16);
            assert_eq!(a.slide_offset(i as u64 * 16), -i * 4);
            assert!(a.display_offset(i as u64 * 16) >= -i * 4);
        }
        assert!(a.animating(243));
        assert_eq!(a.display_offset(266), -60);
        assert!(!a.animating(280));
        a.touch_move(&mut h, 430, 450, 281);
        assert_eq!(a.display_offset(281), 0);
        a.touch_cancel();
        assert!(!a.animating(282));
    }

    #[test]
    #[ignore = "requires R3_FONT and deterministic glyph rasterization"]
    fn compositor_displays_the_interpolated_edge_and_dynamic_progress() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.mem_available_kb = Some(18 * 1024);
        h.lock = 0;
        h.route = Route::Home;
        a.grid = Grid([10, 10, 3, 2, 1, 4, 12, 12, 13, 13, 17, 17]);
        a.page = 1;
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut buf = vec![0; W * H];
        let mut cv = Canvas::new(&mut buf, W, W as i32, H as i32);
        a.grid_frame(&mut h, &mut cv, &mut f, 0);
        assert!(a.deck.ready());
        let start = 132 * W + 21;
        let rim = a.deck.layers[1].image[start..start + 5].to_owned();
        assert_ne!(rim[0], rim[1]);
        a.touch_down(&mut h, 90, 449, 0);
        a.touch_move(&mut h, 100, 449, 16);
        a.touch_move(&mut h, 110, 449, 32);
        a.grid_frame(&mut h, &mut cv, &mut f, 38);
        assert_eq!(a.slide_offset(38), 20);
        assert_eq!(a.display_offset(38), 15);
        assert_eq!(&buf[start + 15..start + 20], rim.as_slice());
        a.touch_cancel();
        let progress = a.deck.layers[0].progress.unwrap().1;
        a.deck.layers[0].composite(
            &mut Canvas::new(&mut buf, W, 480, 720),
            0,
            None,
            "12:00",
            0,
            512,
        );
        let pos = ((progress.y + progress.h - 18) * 480 + progress.x + 42) as usize;
        assert_eq!(buf[pos], WHITE);
        assert_ne!(a.deck.layers[0].image[pos], WHITE);
        assert_eq!(buf[pos + 240], a.deck.layers[0].image[pos + 240]);
        h.prefs.listening[6] = 22000;
        let stamp = Deck::state(&a, &h, &f);
        h.prefs.listening[6] += 1000;
        assert_eq!(stamp, Deck::state(&a, &h, &f));
        h.prefs.listening[6] += 60000;
        assert_ne!(stamp, Deck::state(&a, &h, &f));
    }

    #[test]
    fn first_report_moves_immediately_then_stops_exactly_and_cannot_reverse() {
        for direction in [-1, 1] {
            let mut trail = Contacts::default();
            trail.reset(20, 250);
            let x = 250 + direction * 6;
            trail.record(38, x);
            let initial = trail.sample(20, 38, x);
            assert!((1..6).contains(&((initial - 250) * direction)));
            assert_eq!(trail.sample(20, 54, x), x);
            trail.record(55, 250);
            assert_eq!(trail.sample(20, 55, 250), 250);
        }
        for distance in [-480, -236, -50, -1, 1, 50, 236, 480] {
            for speed in [-192, -15, 0, 6, 24, 192] {
                let mut previous = settling(distance, speed, 0);
                assert_eq!(previous, distance);
                for t in 1..=260 {
                    let next = settling(distance, speed, t);
                    assert!(next.abs() <= previous.abs());
                    assert!(next * distance >= 0);
                    previous = next;
                }
                assert_eq!(previous, 0);
            }
        }
    }
    #[test]
    #[ignore = "requires the device font"]
    fn raster_merge_matches_clipped_fallback_on_both_desks() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.mem_available_kb = Some(18 * 1024);
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut expected = vec![Pixel::default(); W * H];
        let mut output = vec![Pixel::default(); W * H];
        let mut padded = vec![Pixel::default(); (W + 4) * H];
        assert!(Canvas::new(&mut padded, W + 4, 480, 720)
            .contiguous_full(W, H)
            .is_none());
        let mut crop = Canvas::new(&mut output, W, 480, 720);
        crop.set_clip(10, 10, 380, 500);
        assert!(crop.contiguous_full(W, H).is_none());
        for grid in [
            Grid([10, 10, 3, 2, 1, 4, 12, 12, 13, 13, 17, 17]),
            Grid([1, 4, 3, 2, 18, 19, 20, 0, 0, 3, 0, 0]),
            Grid([0, 0, 0, 0, 0, 0, 12, 12, 0, 0, 0, 0]),
        ] {
            a.grid = grid;
            let paper = Backdrop::Image(sky());
            let mut layers = [Layer::default(), Layer::default()];
            for (i, l) in layers.iter_mut().enumerate() {
                assert!(l.prepare(&a, i, &mut h, &mut f, &paper));
                for slot in i * 6..i * 6 + 6 {
                    if !l.press(&mut output, slot) {
                        assert!(!matches!(a.grid.0[slot], 1 | 4));
                        continue;
                    }
                    paper.copy(&mut expected, 0, W * H);
                    l.composite(&mut Canvas::new(&mut expected, W, 480, 720), 0,
                        Some(slot), "18:23", 54, 763);
                    l.details(&mut Canvas::new(&mut output, W, 480, 720), 0,
                        Some(slot), "18:23", 54, 763);
                    assert!(output == expected, "pressed slot {slot}");
                }
            }
            let d = Deck {
                layers,
                ..Default::default()
            };
            for x in [
                1, 2, 21, 27, 50, 101, 172, 205, 227, 239, 240, 241, 330, 391, 450, 478, 479,
            ] {
                paper.copy(&mut expected, 0, W * H);
                output.fill(0xaaaa);
                d.pan(&mut output, &paper, -x);
                for i in 0..2 {
                    let dx = i as i32 * 480 - x;
                    d.layers[i].composite(
                        &mut Canvas::new(&mut expected, W, 480, 720),
                        dx,
                        None,
                        "18:23",
                        54,
                        763,
                    );
                    d.layers[i].details(
                        &mut Canvas::new(&mut output, W, 480, 720),
                        dx,
                        None,
                        "18:23",
                        54,
                        763,
                    );
                }
                assert_eq!(
                    output.iter().zip(&expected).position(|(a, b)| a != b),
                    None,
                    "x={x}"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires the device font"]
    fn deferred_home_down_keeps_movement_hold_hud_and_system_input_live() {
        let mut h = Shell::new();
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(17 * 1024);
        assert!(h.restore_grid("v2 10 10 1 2 5 4 17 17 13 13 14 20"));
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut frame = vec![0; W * H];
        let mut c = Canvas::new(&mut frame, W, 480, 720);
        // First paint uncached, or over a HUD or status bar, stays immediate.
        assert!(h.contact_down(355, 345, 0));
        h.cancel_touch();
        h.draw(&mut c, &mut f, 10);
        h.hud_brightness(17, 20);
        assert!(h.contact_down(355, 345, 22));
        h.cancel_touch();
        assert!(h.contact_down(355, 10, 30));
        h.cancel_touch();
        h.draw(&mut c, &mut f, 33);
        assert!(!h.contact_down(355, 345, 40));
        assert!(!h.frame_due(41));
        h.mv(350, 345, 51);
        assert!(h.frame_due(51));
        h.cancel_touch();
        h.draw(&mut c, &mut f, 55);
        assert!(!h.contact_down(355, 345, 60));
        assert!(!h.frame_due(114));
        assert!(h.frame_due(115));
        h.draw(&mut c, &mut f, 115);
        assert!(!h.frame_due(116));
        assert!(h.frame_due(520));
        h.draw(&mut c, &mut f, 520);
        h.up(355, 345, 550);
        // Edit mode must still paint immediately.
        assert!(h.contact_down(120, 330, 590));
    }

    #[test]
    #[ignore = "requires the device font"]
    fn clock_rollover_waits_for_the_final_slide_frame_and_refreshes_once() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(18 * 1024);
        a.grid = Grid([10, 10, 3, 2, 1, 4, 12, 12, 13, 13, 17, 17]);
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut frame = vec![0; W * H];
        let mut c = Canvas::new(&mut frame, W, 480, 720);
        h.device.time = "09:59".into();
        a.grid_frame(&mut h, &mut c, &mut f, 0);
        let old = a.deck.key.unwrap();
        a.page = 1;
        a.slide = Some((180, 10, -2));
        h.device.time = "10:00".into();
        a.tick(&mut h, 240);
        a.grid_frame(&mut h, &mut c, &mut f, 240);
        assert_eq!(a.deck.key, Some(old));
        assert_eq!(a.wake_after_ms(240), Some(100));
        a.tick(&mut h, 340);
        a.grid_frame(&mut h, &mut c, &mut f, 340);
        assert_ne!(a.deck.key, Some(old));
        assert_eq!(a.deck.builds, 1);
        assert_eq!(a.deck.refresh_at, None);
        a.slide = Some((108, 400, 0));
        a.tick(&mut h, 630);
        a.grid_frame(&mut h, &mut c, &mut f, 630);
        assert_eq!(a.deck.refresh_at, None);
    }

    #[test]
    #[ignore = "requires the device font"]
    fn value_changes_only_patch_the_ink_and_match_the_live_grid() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.lock = 0;
        h.route = Route::Home;
        h.mem_available_kb = Some(18 * 1024);
        a.grid = Grid([12, 12, 14, 20, 17, 17, 18, 19, 4, 5, 3, 1]);
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut frame = vec![0; W * H];
        let mut live = vec![0; W * H];
        for mode in [0, 1] {
            h.prefs.set("clock24", mode);
            h.prefs.set("paper", if mode == 0 { 0 } else { 4 });
            h.prefs.set("glass", mode);
            let builds = a.deck.builds;
            for (n, time) in ["09:59", "10:00", "12:28", "23:10", "00:00", "01:01"]
                .iter()
                .enumerate()
            {
                h.device.time = time.to_string();
                h.device.battery = [100, 91, 14, 0, 5, 99][n];
                h.device.charging = n % 3 == 1;
                h.prefs.sleep_end = n % 2 == 0;
                h.prefs.listening[6] = [193, 0, 8, 1440, 33, 0][n] * 60000;
                // An unrelated glyph becoming ready must not spoil a valid desk.
                f.draw(
                    &mut Canvas::new(&mut live, W, 480, 720),
                    10,
                    65,
                    "Q",
                    50. + n as f32,
                    WHITE,
                    255,
                );
                for page in 0..2 {
                    a.page = page;
                    let t = h.wall();
                    a.grid_frame(
                        &mut h,
                        &mut Canvas::new(&mut frame, W, 480, 720),
                        &mut f,
                        100,
                    );
                    assert_eq!(a.deck.builds, builds + 1);
                    a.live_grid(
                        &mut h,
                        &mut Canvas::new(&mut live, W, 480, 720),
                        &mut f,
                        100,
                    );
                    if h.wall() == t {
                        let first = frame
                            .iter()
                            .zip(&live)
                            .position(|(a, b)| a != b)
                            .map(|i| (i % W, i / W));
                        assert_eq!(first, None, "clock24={mode}, {time}, page {page}");
                    }
                }
            }
            h.device.date_line.push(' ');
            a.grid_frame(
                &mut h,
                &mut Canvas::new(&mut frame, W, 480, 720),
                &mut f,
                200,
            );
            assert_eq!(a.deck.builds, builds + 2);
        }
    }

    #[test]
    #[ignore = "requires the device font"]
    fn replacing_art_play_state_and_queue_preserves_other_cards_and_matches_a_redraw() {
        use crate::media::{MediaId, MediaKind, MediaMeta};
        use crate::shell::Track;
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.mem_available_kb = Some(18 * 1024);
        a.grid = Grid([10, 10, 2, 1, 4, 5, 13, 13, 17, 17, 14, 20]);
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(u32::MAX);
        let mut frame = vec![0; W * H];
        let mut live = vec![0; W * H];
        h.set_tracks(
            ["001.flac", "002.flac", "003.flac"]
                .into_iter()
                .map(Track::from_path)
                .collect(),
        );
        for paper in crate::shell::artwork::PAPER_IDS {
            h.prefs.set("paper", paper);
            let builds = a.deck.builds;
            for step in 0..7 {
                match step {
                    0 => h.playback.media = None,
                    1 => {
                        h.playback.media = Some(std::sync::Arc::new(MediaMeta {
                            id: MediaId::Track(0),
                            title: "标题和歌曲的封面".into(),
                            artist: "演唱者".into(),
                            ext: "flac".into(),
                            kind: MediaKind::Local,
                            art_key: "001.flac".into(),
                        }))
                    }
                    2 | 3 => h.set_cover(
                        "001.flac".into(),
                        vec![if step == 2 { 0x1245 } else { 0xc023 }; (ART_B * ART_B) as usize],
                        (0, 0),
                    ),
                    4 => h.playback.playing = !h.playback.playing,
                    5 => {
                        h.queue = vec![0, 2, 1];
                        h.thumbnail_revision += 1;
                    }
                    _ => {
                        h.queue.clear();
                        h.playback.total = 100;
                        h.playback.pos = 37;
                    }
                }
                let previous = a.deck.layers[1].media;
                for page in 0..2 {
                    a.page = page;
                    a.grid_frame(
                        &mut h,
                        &mut Canvas::new(&mut frame, W, 480, 720),
                        &mut f,
                        100,
                    );
                    assert_eq!(a.deck.builds, builds + 1);
                    a.live_grid(
                        &mut h,
                        &mut Canvas::new(&mut live, W, 480, 720),
                        &mut f,
                        100,
                    );
                    let first = frame
                        .iter()
                        .zip(&live)
                        .position(|(x, y)| x != y)
                        .map(|i| (i % W, i / W));
                    assert_eq!(first, None, "paper {paper} step {step}, page {page}");
                }
                if step == 4 {
                    assert_eq!(a.deck.layers[1].media, previous);
                }
                if step == 5 {
                    assert_ne!(a.deck.layers[1].media, previous);
                }
            }
        }
    }

    #[test]
    #[ignore = "requires the device font"]
    fn changing_digits_retry_without_rebuilding_static_cards() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.mem_available_kb = Some(18 * 1024);
        a.grid = Grid([14, 3, 0, 0, 0, 0, 12, 12, 1, 2, 4, 5]);
        h.device.time = "11:11".into();
        h.prefs.set("clock24", 1);
        let mut f = Text::load().unwrap();
        let mut frame = vec![0; W * H];
        let mut c = Canvas::new(&mut frame, W, 480, 720);
        f.set_glyph_budget(u32::MAX);
        a.grid_frame(&mut h, &mut c, &mut f, 1);
        f.set_glyph_budget(0);
        h.device.time = "22:22".into();
        a.grid_frame(&mut h, &mut c, &mut f, 2);
        assert!(a.deck.retry_fields && f.take_pending_touched());
        f.set_glyph_budget(u32::MAX);
        for t in [130, 200, 300] {
            a.grid_frame(&mut h, &mut c, &mut f, t);
            f.take_pending_touched();
        }
        assert!(!a.deck.retry_fields);
        assert_eq!(a.deck.builds, 1);
    }

    #[test]
    #[ignore = "requires the device font"]
    fn incomplete_rasterization_is_retried_without_a_new_generation() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.mem_available_kb = Some(18 * 1024);
        h.lock = 0;
        h.route = Route::Home;
        a.grid = Grid([10, 10, 3, 2, 1, 4, 12, 12, 13, 13, 17, 17]);
        let mut f = Text::load().unwrap();
        f.set_glyph_budget(0);
        let mut frame = vec![0; W * H];
        let mut c = Canvas::new(&mut frame, W, 480, 720);
        a.grid_frame(&mut h, &mut c, &mut f, 0);
        assert!(a.deck.retry_text && f.take_pending_touched());
        let initial = f.generation();
        // No background job and no external generation change. Rendering
        // the same incomplete screen must retry the visible labels.
        f.set_glyph_budget(u32::MAX);
        let hits = f.pending_hits();
        for t in [16, 50, 119] {
            a.grid_frame(&mut h, &mut c, &mut f, t);
            assert_eq!(f.pending_hits(), hits);
            assert_eq!(f.generation(), initial);
            assert_eq!(a.wake_after_ms(t), Some(120 - t));
        }
        a.grid_frame(&mut h, &mut c, &mut f, 120);
        assert!(f.generation() > initial);
        f.take_pending_touched();
        a.grid_frame(&mut h, &mut c, &mut f, 240);
        assert!(!a.deck.retry_text);
        assert_eq!(a.deck.key, Some(Deck::state(&a, &h, &f)));
        let bg = a.deck.paper.as_ref().unwrap();
        let mut fresh = Layer::default();
        assert!(fresh.prepare(&a, 0, &mut h, &mut f, bg));
        for slot in [4, 5] {
            let mut live = vec![0; W * H];
            assert!(a.deck.layers[0].press(&mut live, slot));
            let mut expected = vec![0; W * H];
            assert!(fresh.press(&mut expected, slot));
            let top = (55 + 2 * 204) * W;
            assert!(live[top..] == expected[top..], "stale label on slot {slot}");
        }
    }

    #[test]
    fn cropped_rows_preserve_stride_and_move_one_pixel_per_input_pixel() {
        let mut a = HomeApp::new();
        a.grid = Grid([1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let bg = vec![0; W * H];
        let mut layer = Layer {
            image: bg.clone(),
            ..Layer::default()
        };
        layer.image[83 * W + 100..83 * W + 104].fill(0x9595);
        assert!(layer.index(&Backdrop::Strip(Box::new([0; H])), &a, 0));
        for x in [-104, -102, -22, -1, 1, 360, 379, 388] {
            let mut d = vec![0x4444; (W + 9) * H];
            let mut c = Canvas::new(&mut d, W + 9, 480, 720);
            layer.composite(&mut c, x, None, "12:00", 0, 0);
            for i in 0..W + 9 {
                let hit = i < W && (x + 100..x + 104).contains(&(i as i32));
                assert_eq!(d[83 * (W + 9) + i], if hit { 0x9595 } else { 0x4444 });
            }
        }
    }
}
