//! The dice preview holds at most three album IDs. Only Play builds a queue.
use super::explore::{open_rack_album, play_button};
use super::*;
use crate::motion::{lerp, progress};
use crate::shell::random_below;
use std::fmt::Write;

const DEAL: u64 = 620;
const DELAY: u64 = 120;
const SWAP: u64 = 320;
const PITCH: i32 = 153;
const SIDE: i32 = 140;
const SWAP_Y: i32 = 407;
const PLAY_Y: i32 = 560;

// Same repeat glyph as the player, sampled at 14 logical pixels once at build time.
const REPEAT: [u8; 21 * 21] = {
    let src = include_bytes!("../../../../assets/icons/repeat.mask");
    let mut dst = [0; 21 * 21];
    let mut i = 0;
    while i < dst.len() {
        let u = (2 * (i % 21) + 1) * 17 * 256 / 21 - 128;
        let v = (2 * (i / 21) + 1) * 17 * 256 / 21 - 128;
        let k = (v / 256) * 34 + u / 256;
        let (a, b) = (u % 256, v % 256);
        let top = (256 - a) * src[k] as usize + a * src[k + 1] as usize;
        let bottom = (256 - a) * src[k + 34] as usize + a * src[k + 35] as usize;
        dst[i] = (((256 - b) * top + b * bottom + 32768) >> 16) as u8;
        i += 1;
    }
    dst
};

#[derive(Default)]
pub(super) struct Picks {
    ids: Vec<usize>,
    start: Option<u64>,
    elapsed: u64,
    replacing: Option<usize>,
}

impl Picks {
    // The rack view already has one ID per album. Sample among the remaining
    // IDs without allocating a shuffled copy, even for a card with many albums.
    fn spare(&self, view: &[usize]) -> Option<usize> {
        if view.len() <= self.ids.len() {
            return None;
        }
        let rank = random_below(view.len() - self.ids.len(), None);
        view.iter()
            .copied()
            .filter(|id| !self.ids.contains(id))
            .nth(rank)
    }

    pub(super) fn first(&self) -> Option<usize> {
        self.ids.first().copied()
    }

    pub(super) fn deal(&mut self, view: &[usize], now: u64) {
        self.ids.clear();
        for _ in 0..3 {
            let Some(id) = self.spare(view) else { break };
            self.ids.push(id);
        }
        self.begin(now);
    }

    pub(super) fn begin(&mut self, now: u64) {
        self.start = (!self.ids.is_empty()).then_some(now);
        self.replacing = None;
        self.elapsed = 0;
    }

    fn replace(&mut self, slot: usize, view: &[usize], now: u64) {
        let Some(id) = self.spare(view) else { return };
        self.ids[slot] = id;
        self.start = Some(now);
        self.replacing = Some(slot);
        self.elapsed = 0;
    }

    pub(super) fn moving(&self) -> bool {
        self.start.is_some()
    }

    pub(super) fn tick(&mut self, now: u64) {
        let Some(start) = self.start else { return };
        self.elapsed = now.saturating_sub(start);
        let duration = if self.replacing.is_some() {
            SWAP
        } else {
            DEAL + DELAY * self.ids.len().saturating_sub(1) as u64
        };
        if self.elapsed >= duration {
            self.start = None;
        }
    }

    fn center(&self, slot: usize) -> i32 {
        W / 2 + (2 * slot as i32 + 1 - self.ids.len() as i32) * PITCH / 2
    }

    // Match the 0%, 46% and 100% poses of flowDeal. Text enters after the
    // cover, except when replacing a single slot, which leaves labels fixed.
    fn draw_cover(&self, c: &mut Canvas, px: &[Pixel], slot: usize, cy: i32) -> i32 {
        let x = self.center(slot);
        let mut label = 1024;
        let (cx, dy, size, angle, alpha) =
            if !self.moving() || self.replacing.is_some_and(|i| i != slot) {
                (x, 0, SIDE, 0, 255)
            } else if self.replacing.is_some() {
                let p = progress(self.elapsed, SWAP, ease_out);
                (x, lerp(18, 0, p), SIDE, lerp(-76, 0, p), lerp(0, 255, p))
            } else {
                let ms = self.elapsed.saturating_sub(DELAY * slot as u64);
                label = progress(ms.saturating_sub(240), 280, ease_out);
                let mid = x + (W / 2 - x) * 58 / 102;
                if ms < 285 {
                    let p = progress(ms, 285, ease_out);
                    (
                        lerp(W / 2, mid, p),
                        lerp(50, 6, p),
                        lerp(210, 173, p),
                        lerp(-88, -35, p),
                        lerp(0, 255, p),
                    )
                } else {
                    let p = progress(ms - 285, DEAL - 285, ease_out);
                    (
                        lerp(mid, x, p),
                        lerp(6, 0, p),
                        lerp(173, SIDE, p),
                        lerp(-35, 0, p),
                        255,
                    )
                }
            };
        if alpha != 0 {
            sleeve::draw_pick(c, px, cx, cy + dy, size, angle as f32, alpha as u32);
        }
        label
    }
}

impl LibraryApp {
    pub(super) fn tap_picks(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        let picks = &mut self.browse.picks;
        if y < 117 {
            if x > 396 {
                picks.deal(&self.album_view, now);
            }
        } else if (y - PLAY_Y).abs() <= 30 && (x - W / 2).abs() <= 103 {
            let mut queue = Vec::new();
            for &id in &picks.ids {
                let Some(g) = self.albums.get(id) else { return };
                let start = queue.len();
                queue.extend(
                    h.tracks
                        .iter()
                        .enumerate()
                        .filter_map(|(i, t)| t.in_album(&g.key).then_some(i)),
                );
                group::album_order(&mut queue[start..], &h.tracks);
            }
            if let Some(&first) = queue.first() {
                if h.shuffle {
                    h.toggle_shuffle();
                }
                h.play_row(first, now, queue);
            }
        } else if let Some(i) =
            (0..picks.ids.len()).find(|&i| (x - picks.center(i)).abs() < SIDE / 2)
        {
            let swap = self.album_view.len() > picks.ids.len();
            let y0 = if swap { 169 } else { 199 };
            if swap && (SWAP_Y - 30..SWAP_Y + 30).contains(&y) {
                picks.replace(i, &self.album_view, now);
            } else if (y0..y0 + 208).contains(&y) {
                let id = picks.ids[i];
                if id < self.albums.len() {
                    open_rack_album(self, h, id, now);
                }
            }
        }
    }

    pub(super) fn draw_picks(&mut self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let dark = h.th.dark;
        let (fg, muted, action) = if dark {
            (0xfaf9f7, 0xa6a5a4, 0xdedbd5)
        } else {
            (0x201f1e, 0x686663, 0x464442)
        };
        let count = self.browse.picks.ids.len();
        if count == 0 {
            f.draw_center(c, 0, W, 350, "暂无专辑", 24., muted, 255);
            return;
        }
        let swap = self.album_view.len() > count;
        let offset = if swap { 0 } else { 30 };
        let mut songs = 0u64;
        let mut seconds = 0u64;
        for slot in 0..count {
            let id = self.browse.picks.ids[slot];
            let Some(g) = self.albums.get(id) else {
                continue;
            };
            songs += g.count as u64;
            seconds += g.seconds as u64;
            let mut key = std::mem::take(&mut self.draw_key);
            key.clear();
            let _ = write!(&mut key, "{GRID_COVER}\0{}", g.key);
            if !self.art_contains(&key) {
                let mut path = std::mem::take(&mut self.draw_sample);
                path.clear();
                path.push_str(&g.sample);
                self.request_art(&key, &path, GRID_COVER);
                self.draw_sample = path;
            }
            self.draw_key = key;
            let px = if let Some(px) = art_px_of(&self.art, &self.draw_key) {
                px
            } else {
                let k = self.thumb_index(GRID_COVER);
                &self.thumbs[k].1
            };
            let picks = &self.browse.picks;
            let t = picks.draw_cover(c, px, slot, 238 + offset);
            let x = picks.center(slot);
            let g = &self.albums[id];
            let title = f.ellipsize(&g.name, 28., SIDE - 1);
            let artist = f.ellipsize(g.extra.first().map_or("", String::as_str), 24., SIDE);
            let a = lerp(0, 255, t) as u32;
            let dy = lerp(9, 0, t);
            let left = x - f.width(&title, 28.) / 2;
            f.draw(c, left, 345 + offset + dy, &title, 28., fg, a);
            f.draw(
                c,
                left + 1,
                345 + offset + dy,
                &title,
                28.,
                fg,
                a * 155 / 255,
            );
            f.draw_center(c, x - 70, x + 70, 373 + offset + dy, &artist, 24., muted, a);
            if swap && a != 0 {
                c.blend_mask(&REPEAT, 21, 21, x - 40, SWAP_Y - 10 + dy, action, a);
                f.draw(c, x - 13, SWAP_Y + 7 + dy, "换一张", 24., action, a);
            }
        }
        let duration = if seconds >= 3600 {
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        } else {
            format!("{}:{:02}", seconds / 60, seconds % 60)
        };
        let summary = format!("{count} 张专辑 · {songs} 首 · {duration}");
        f.draw_center(c, 0, W, 489, &summary, 26., muted, 255);
        play_button(c, f, dark, PLAY_Y, "播放全部");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_pools_do_not_repeat_and_last_card_controls_deal_duration() {
        let mut picks = Picks::default();
        let view = [17, 9, 42, 3, 65];
        for n in 0..=view.len() {
            let pool = &view[..n];
            picks.deal(pool, 100);
            assert_eq!(picks.ids.len(), n.min(3));
            for (i, id) in picks.ids.iter().enumerate() {
                assert!(pool.contains(id) && !picks.ids[..i].contains(id));
            }
            if n == 0 {
                assert!(!picks.moving());
                continue;
            }
            let end = 100 + DEAL + DELAY * (picks.ids.len() - 1) as u64;
            picks.tick(end - 1);
            assert!(picks.moving());
            picks.tick(end);
            assert!(!picks.moving());
            let old = picks.ids.clone();
            picks.replace(0, pool, end);
            assert_eq!(picks.moving(), n > 3);
            assert_eq!(&old[1..], &picks.ids[1..]);
            assert_eq!(old.contains(&picks.ids[0]), n <= 3);
            picks.tick(end + SWAP);
            assert!(!picks.moving());
        }
    }

    #[test]
    fn swap_and_redeal_preview_only_then_play_in_slot_and_track_order() {
        let mut h = Shell::new();
        h.tracks = Arc::new(
            (0..8)
                .map(|i| {
                    let mut t = crate::shell::Track::from_path(&format!("/music/{i}.flac"));
                    t.album = format!("album {}", i / 2).into();
                    t.number = 2 - (i % 2) as u16;
                    t
                })
                .collect(),
        );
        let mut app = LibraryApp::new();
        app.tab = Tab::Albums;
        app.sync(&h);
        h.queue = vec![6, 4];
        h.shuffle = true;
        app.tap_picks(&mut h, 444, 81, 0);
        let old = app.browse.picks.ids.clone();
        assert_eq!(old.len(), 3);
        app.tap_picks(&mut h, 240, SWAP_Y, 1000);
        let ids = &app.browse.picks.ids;
        assert!(!old.contains(&ids[1]));
        assert_eq!(h.queue, [6, 4]);
        assert!(h.shuffle && !h.playback.is_loaded());
        let expected: Vec<_> = ids.iter().flat_map(|&i| [2 * i + 1, 2 * i]).collect();
        app.tap_picks(&mut h, 240, PLAY_Y, 2000);
        assert_eq!(h.queue, expected);
        assert!(!h.shuffle);
    }
}
