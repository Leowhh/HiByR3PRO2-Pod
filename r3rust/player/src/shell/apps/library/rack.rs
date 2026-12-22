//! Portrait shelf. Coordinates are in 480x720 panel pixels, including the
//! system bars. Hit regions match the untransformed buttons in the prototype.
use super::*;
use crate::canvas::{mix256, WHITE};
use std::fmt::Write;

// The device font uses ascender-to-descender pixels. 40 units here gives
// the same CJK advance as the prototype’s 20 CSS px on a 1.5x panel.
struct Ink {
    bg: Pixel,
    title: Pixel,
    detail: Pixel,
    muted: Pixel,
    track: Pixel,
    fill: Pixel,
    thumb: Pixel,
}
impl Ink {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                bg: 0x070707,
                title: 0xfaf9f7,
                detail: 0xc7c6c5,
                muted: 0xa6a5a4,
                track: 0x454543,
                fill: 0xb3afa9,
                thumb: 0xfffaf2,
            }
        } else {
            Self {
                bg: 0xf8f7f4,
                title: 0x201f1e,
                detail: 0x504e4c,
                muted: 0x686663,
                track: 0xd2cfca,
                fill: 0x83807c,
                thumb: 0x373532,
            }
        }
    }
}

// A 23px outline die tilted twelve degrees, with round corners and five pips.
const fn die_mask() -> [u8; 34 * 34] {
    let mut out = [0; 34 * 34];
    let mut i = 0;
    while i < 34 * 34 {
        let mut n = 0;
        let mut hit = 0;
        while n < 16 {
            let dx = ((i % 34) as i32 * 8 - 135) + n % 4 * 2;
            let dy = ((i / 34) as i32 * 8 - 135) + n / 4 * 2;
            let x = ((dx * 978 - dy * 208) / 1000).abs();
            let y = ((dy * 978 + dx * 208) / 1000).abs();
            let u = if x > 52 { x - 52 } else { 0 };
            let v = if y > 52 { y - 52 } else { 0 };
            let r = u * u + v * v;
            if (r >= 41 * 41 && r <= 62 * 62)
                || x * x + y * y <= 17 * 17
                || (x - 46) * (x - 46) + (y - 46) * (y - 46) <= 17 * 17
            {
                hit += 1;
            }
            n += 1;
        }
        out[i] = (hit * 255 / 16) as u8;
        i += 1;
    }
    out
}
const DIE: [u8; 34 * 34] = die_mask();

pub(in super::super) fn play_button(
    c: &mut Canvas,
    f: &mut Text,
    dark: bool,
    cy: i32,
    label: &str,
) {
    let (top, bottom, edge, ink) = if dark {
        (0x3a3835, 0x242323, 0x5b5957, WHITE)
    } else {
        (0xffffff, 0xe7e4df, 0xc9c5bf, 0x262421)
    };
    let gradient: [Pixel; 384] =
        std::array::from_fn(|i| mix256(top, bottom, (i as u32 * 256 / 320).min(256)));
    for y in 0..60 {
        let dy = (y * 2i32 - 59).abs();
        let radius = crate::canvas::isqrt((3600 - dy * dy) as u32) as i32 / 2;
        let half = 73 + radius;
        let strip = &gradient[3 * y as usize..];
        c.blit_at(
            strip,
            strip.len(),
            240 - half,
            cy - 30 + y,
            half * 2,
            1,
            255,
        );
    }
    c.rrect_outline(137, cy - 30, 206, 60, 30, edge, 215);
    // 15 logical pixels, narrower than the transport play icon.
    for y in -9i32..=9 {
        let w = (19 - 2 * y.abs()).min(17);
        c.rect(182, cy + y, w, 1, ink);
        c.blend(182 + w, cy + y, ink, 145);
    }
    bold(f, c, 212, cy + 9, label, 30., ink);
}

impl LibraryApp {
    pub(super) fn rack_action(&mut self, h: &mut Shell, id: usize, row: usize, now: u64) {
        let key = &self.albums[id].key;
        let mut q: Vec<_> = h
            .tracks
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.in_album(key).then_some(i))
            .collect();
        group::album_order(&mut q, &h.tracks);
        if q.is_empty() {
            return;
        }
        if row == 2 {
            self.browse.close();
            self.lists.add_many(h, &q);
            return;
        }
        let shuffle = row == 1;
        if shuffle != h.shuffle {
            h.toggle_shuffle();
        }
        let start = if shuffle {
            crate::shell::random_below(q.len(), None)
        } else {
            0
        };
        h.play_row(q[start], now, q);
    }

    pub(super) fn tap_rack(&mut self, h: &mut Shell, x: i32, y: i32, now: u64, long: bool) {
        let b = &mut self.browse;
        let Some(&id) = self.album_view.get(b.index()) else {
            return;
        };
        if (122..353).contains(&y) {
            let dist = (x - 240).abs();
            if (132..339).contains(&y) && dist <= 108 {
                if long {
                    b.push(RackOptions)
                } else {
                    open_rack_album(self, h, id, now)
                }
            } else if dist > 108 && b.count() > 1 {
                // Front button extends to +/-108, then each tilted jacket
                // owns the uncovered part of its 78px touch target.
                let n = 1 + (dist - 129).max(0) / 42;
                let max = if b.count() > 2 {
                    (b.count() / 2).min(3) as i32
                } else {
                    1
                };
                if dist <= 131 + 42 * (max - 1) + 39 {
                    b.settle(
                        round_record(b.rack) + (x - 240).signum() * n.min(max),
                        0,
                        now,
                    );
                }
            }
        } else if (395..476).contains(&y) {
            if (68..412).contains(&x) {
                open_rack_album(self, h, id, now)
            } else if b.count() > 1 {
                b.settle(round_record(b.rack) + (x - 240).signum(), 0, now)
            }
        } else if (527..594).contains(&y) {
            if (14..89).contains(&x) && b.count() > 1 {
                b.start_deal(&self.album_view, now);
            } else if (137..343).contains(&x) && (y - 560).abs() <= 30 {
                self.rack_action(h, id, 0, now);
            } else if (392..467).contains(&x) {
                b.push(RackOptions)
            }
        }
    }

    pub(super) fn draw_deck(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, picks: bool) {
        let ink = Ink::new(h.th.dark);
        c.fill(ink.bg);
        symbol(c, "back", 36, 80, ink.title);
        let label = if picks { "随心听" } else { "唱片架" };
        let width = f.width(label, 38.);
        bold(f, c, (W - width) / 2, 90, label, 38., ink.title);
        symbol(
            c,
            if picks { "shuffle" } else { "sort" },
            444,
            80,
            ink.title,
        );
        if picks {
            self.draw_picks(h, c, f)
        } else {
            self.draw_shelf(c, f, &ink, h.th.dark)
        }
        if h.playback.is_loaded() {
            self.draw_mini(h, c, f, mini_rect());
            c.rect(
                0,
                MINI_Y,
                h.playback.progress_1024() * W / 1024,
                3,
                if h.th.dark { 0xff5e24 } else { 0xca3c10 },
            );
        }
    }

    fn draw_shelf(&mut self, c: &mut Canvas, f: &mut Text, ink: &Ink, dark: bool) {
        let at = self.browse.index();
        let count = self.album_view.len();
        let Some(&idx) = self.album_view.get(at) else {
            return;
        };
        let center = round_record(self.browse.rack);
        let travel = self.browse.snap.map_or(self.browse.rack - self.browse.painted_rack,
                                             |a| a.to - self.browse.rack);
        self.request_sleeves();
        // The reflection ends at y=392. Submit the centre caption before
        // the back-to-front pass requests text for the distant spines.
        let g = &self.albums[idx];
        let before = f.pending_hits();
        f.ellipsize_into(&g.name, 40., 344, &mut self.draw_name);
        let x = (W - f.width(&self.draw_name, 40.)) / 2;
        bold(f, c, x, 431, &self.draw_name, 40., ink.title);
        let s = g.seconds;
        self.draw_sub.clear();
        let _ = write!(
            &mut self.draw_sub,
            "{} · {} 首",
            g.extra.first().map_or("未知歌手", String::as_str),
            g.count
        );
        if s >= 3600 {
            let _ = write!(
                &mut self.draw_sub,
                " · {}:{:02}:{:02}",
                s / 3600,
                s / 60 % 60,
                s % 60
            );
        } else if s > 0 {
            let _ = write!(&mut self.draw_sub, " · {}:{:02}", s / 60, s % 60);
        }
        f.ellipsize_into(&self.draw_sub, 26., 344, &mut self.draw_name);
        f.draw_center(c, 68, 412, 464, &self.draw_name, 26., ink.detail, 255);
        self.rack_caption_pending = i32::from(f.pending_hits() != before);
        let dir = if self.browse.rack < center * STEP {
            -1
        } else {
            1
        };
        for delta in [4, -3, 3, -2, 2, -1, 1, 0] {
            let i = center + dir * delta;
            let dx = i * STEP - self.browse.rack;
            if dx.abs() >= 4 * STEP || (count > 2 && 2 * dx.abs() >= (count as i32 + 1) * STEP) {
                continue;
            }
            let Some(&id) = self.browse.at(i).and_then(|k| self.album_view.get(k)) else {
                continue;
            };
            self.draw_key.clear();
            let _ = write!(&mut self.draw_key, "{GRID_COVER}\0{}", self.albums[id].key);
            if delta == 0 {
                self.visible_art_pending = i32::from(!self.art_contains(&self.draw_key));
            }
            let px = if let Some(px) = super::super::art_px_of(&self.art, &self.draw_key) {
                px
            } else {
                let k = self.thumb_index(GRID_COVER);
                &self.thumbs[k].1
            };
            let g = &self.albums[id];
            sleeve::draw(
                c,
                px,
                dx,
                STEP,
                count,
                ink.bg,
                f,
                &g.name,
                g.extra.first().map_or("", String::as_str),
            );
        }
        let g = &self.albums[idx];
        if self.browse.scrub || self.browse.letter_until.is_some() {
            let ch = record_initial(&g.name).to_string();
            initial(c, f, &ch, dark);
        }
        let mut counter_x = 240;
        if count > 1 {
            for (cx, side) in [(34, -1), (446, 1)] {
                for dy in [-9, 9] {
                    c.line(cx + side * 4, 435, cx - side * 4, 435 + dy, 2, ink.muted)
                }
            }
            let x = gauge_left(count);
            let spot = if self.browse.scrub {
                self.browse.rack
            } else {
                at as i32 * STEP
            };
            let width =
                |n: i32| ((n as i64 * spot as i64) / self.browse.limit.max(1) as i64) as i32;
            let active = self.browse.scrub || self.browse.gauge_until.is_some();
            let tone = |p| if active { p } else { mix256(ink.bg, p, 174) };
            c.rrect(x, 498, TRACK_WIDTH, 3, 1, tone(ink.track));
            c.rrect(x, 498, width(TRACK_WIDTH), 3, 1, tone(ink.fill));
            c.rrect(
                x + width(TRACK_WIDTH - THUMB),
                495,
                THUMB,
                9,
                4,
                tone(ink.thumb),
            );
            counter_x = x + TRACK_WIDTH + 18;
            c.blend_mask(&DIE, 34, 34, 34, 543, ink.title, 255);
        }
        self.draw_sub.clear();
        let _ = write!(&mut self.draw_sub, "{} / {}", at + 1, count);
        if count == 1 {
            counter_x -= f.width(&self.draw_sub, 22.) / 2;
        }
        f.draw(c, counter_x, 505, &self.draw_sub, 22., ink.muted, 255);
        play_button(c, f, dark, 560, "播放专辑");
        for x in [419, 429, 439] {
            c.circle_aa(x, 560, 3, ink.title);
        }
        if travel != 0 && !self.browse.scrub && f.can_prepare_scroll() {
            let dir = travel.signum();
            let landing = self.browse.snap.map(|a| round_record(a.to));
            for i in [Some(center + dir), landing, Some(center + 2*dir)].into_iter().flatten() {
                if i != center && !self.prepare_record(f, i, false, false) { return; }
            }
            self.prepare_record(f, center + 4*dir, true, false);
        }
    }

    fn prepare_record(&self, f: &mut Text, i: i32, spine: bool, idle: bool) -> bool {
        // The album grid can prepare the first turn before open_rack has
        // set Browse::limit. Derive wrapping from the actual sorted view.
        let n = self.album_view.len();
        let pos = if n > 2 { i.rem_euclid(n as i32) as usize } else { i as usize };
        let Some(&id) = self.album_view.get(pos) else {
            return true;
        };
        let album = &self.albums[id];
        if !spine {
            for ch in record_initial(&album.name) {
                if idle {
                    if !f.can_prepare() { return false; }
                    f.prepare_char(ch, INITIAL_SIZE);
                } else if !f.prepare_scroll_char(ch, INITIAL_SIZE) { return false; }
            }
        }
        let artist = album.extra.first().map_or("未知歌手", String::as_str);
        for (label, size) in [(album.name.as_str(), if spine { 24 } else { 40 }),
                              (artist, if spine { 24 } else { 26 })] {
            for ch in label.chars().take(20) {
                if idle {
                    if !f.can_prepare() { return false; }
                    f.prepare_char(ch, size);
                } else if !f.prepare_scroll_char(ch, size) {
                    return false;
                }
            }
        }
        true
    }

    pub(in super::super) fn prepare_shelf(&self, f: &mut Text) {
        if self.album_view.is_empty() || !f.can_prepare() { return; }
        let at = round_record(self.browse.rack);
        for (label, size) in [("唱片架", 38), ("播放专辑", 30), ("0123456789: · 首…", 26),
                              ("…", 40), ("…", 24), (" / ", 22)] {
            for ch in label.chars() {
                if !f.can_prepare() { return; }
                f.prepare_char(ch, size);
            }
        }
        for n in [0, 1, -1, 2, -2, 3, -3, 4, -4] {
            if !self.prepare_record(f, at + n, false, true)
                || !self.prepare_record(f, at + n, true, true) { break; }
        }
    }
}

const INITIAL_SIZE: u8 = 64;

fn record_initial(name: &str) -> std::char::ToUppercase {
    name.trim().chars().next().unwrap_or('#').to_uppercase()
}

// Filter just the patch beneath the initial. A coarse box filter followed
// by bilinear expansion keeps the lettering legible without a screen buffer.
fn initial(c: &mut Canvas, f: &mut Text, ch: &str, dark: bool) {
    let mut grid = [[0u32; 10]; 10];
    let (tint, fg) = if dark {
        (0x101014, 0xfaf9f7)
    } else {
        (0xfffdf8, 0x201f1e)
    };
    if c.w < W || c.h < H {
        return;
    }
    for (y, row) in grid.iter_mut().enumerate() {
        for (x, px) in row.iter_mut().enumerate() {
            let mut rb = 0;
            let mut g = 0;
            for j in 0..8 {
                let start = (176 + y * 10 + j * 4) * c.stride + 179 + x * 10;
                for i in 0..8 {
                    let p = c.buf[start + i * 4];
                    rb += p & 0xff00ff;
                    g += p & 0xff00;
                }
            }
            let avg = ((rb >> 6) & 0xff00ff) | ((g >> 6) & 0xff00);
            *px = mix256(avg, tint, if dark { 173 } else { 201 });
        }
    }
    for y in 0..86 {
        let r = (18 - y.min(85 - y)).max(0);
        let cut = 18 - crate::canvas::isqrt((324 - r * r) as u32) as i32;
        for x in cut..86 - cut {
            let row = |j: usize| {
                mix256(
                    grid[j][x as usize / 10],
                    grid[j][x as usize / 10 + 1],
                    (x % 10 * 256 / 10) as u32,
                )
            };
            c.put(
                197 + x,
                194 + y,
                mix256(
                    row(y as usize / 10),
                    row(y as usize / 10 + 1),
                    (y % 10 * 256 / 10) as u32,
                ),
            );
        }
    }
    const SIZE: f32 = INITIAL_SIZE as f32;
    let label = f.ellipsize(ch, SIZE, 80);
    let x = (W - f.width(&label, SIZE)) / 2;
    bold(f, c, x, 254, &label, SIZE, fg);
}
