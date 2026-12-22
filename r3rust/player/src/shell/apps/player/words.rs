use super::*;

const PLAIN: u32 = u32::MAX;
pub(super) const LINE_MS: u64 = 220;
pub(super) struct LyricLight {
    pub(super) from: u32,
    pub(super) fade: Tween,
    pub(super) amount: u32,
}
pub(super) fn words(text: &str) -> Lines {
    let mut lines = parse_lrc(text);
    if lines.is_empty() {
        return text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('['))
            .take(3000)
            .map(|s| (PLAIN, s.chars().take(160).collect()))
            .collect();
    }
    let delay = text
        .lines()
        .find_map(|l| {
            let (name, n) = l
                .trim()
                .strip_prefix('[')?
                .strip_suffix(']')?
                .split_once(':')?;
            if !name.eq_ignore_ascii_case("offset") {
                return None;
            }
            n.trim().parse::<i32>().ok()
        })
        .unwrap_or(0);
    for (ms, _) in &mut lines {
        *ms = (*ms as i64 - delay as i64).clamp(0, PLAIN as i64 - 1) as u32
    }
    lines
}
impl PlayerApp {
    pub(super) fn line_light(&self, ms: u32) -> u32 {
        if self.lyr.get(self.lyr_cur as usize).is_some_and(|l| l.0 == ms) {
            self.lyr_light.as_ref().map_or(255, |l| l.amount)
        } else {
            self.lyr_light.as_ref().filter(|l| l.from == ms).map_or(0, |l| 255 - l.amount)
        }
    }
    pub(super) fn plain(&self) -> bool {
        self.lyr.first().is_some_and(|line| line.0 == PLAIN)
    }
    pub(super) fn full(&self, h: &Shell) -> bool {
        self.panel == Panel::Lyrics && !self.lyr.is_empty() && h.prefs.get("fullLyrics") == 1
    }
    pub(super) fn lyric_geometry(&self, h: &Shell) -> (i32, i32, i32) {
        if self.full(h) {
            (94, 684, 99)
        } else {
            (121, FOOT, LYR_LINE)
        }
    }
    pub(super) fn offset_ms(&self, h: &Shell) -> i32 {
        self.lyric_key
            .as_ref()
            .and_then(|k| h.collection.lyric_steps.get(k))
            .copied()
            .unwrap_or(0) as i32
            * 500
    }
    pub(super) fn offset_change(&mut self, h: &mut Shell, step: i8, now: u64) {
        let Some(key) = self.lyric_key.clone() else {
            return;
        };
        let n = if step == 0 {
            0
        } else {
            (self.offset_ms(h) / 500 + step as i32).clamp(-30, 30) as i8
        };
        if n == 0 {
            h.collection.lyric_steps.remove(&key);
        } else {
            h.collection.lyric_steps.insert(key, n);
        }
        h.save_offsets();
        h.show_toast(format!("歌词偏移  {:+.1} 秒", n as f32 * 0.5));
        self.resync(h, now)
    }
    fn resync(&mut self, h: &Shell, now: u64) {
        self.gesture.cancel();
        self.center = None;
        self.lyr_manual = 0;
        self.sync_lyrics(h, now)
    }
    pub(super) fn full_lyrics(&mut self, h: &mut Shell, on: bool, now: u64) {
        let old = self.lyric_geometry(h).2;
        h.prefs.set("fullLyrics", i32::from(on));
        h.save_prefs();
        let line = self.lyric_geometry(h).2;
        self.scroll = (self.scroll * line / old).clamp(0, self.max_scroll(h));
        self.resync(h, now)
    }
    pub(super) fn lyric_tap(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        let (head, end, line) = self.lyric_geometry(h);
        let full = self.full(h);
        if full && y < head {
            self.full_lyrics(h, false, now);
            return true;
        }
        if !full && y < head {
            if x < 86 {
                self.close_panel(now)
            } else if x > 380 {
                let opt = if self.lyr.is_empty() {
                    Options::NoLines
                } else if self.plain() {
                    Options::Plain
                } else {
                    Options::Lyrics
                };
                self.show_options(opt, now)
            }
            return true;
        }
        if y >= end {
            return full;
        }
        if self.lyr_manual != 0 && !self.plain() && y > end - 72 && x >= 267 {
            self.resync(h, now);
            return true;
        }
        if self.lyr.is_empty() {
            if (325..404).contains(&y) {
                self.requested = None;
                self.ensure_lyrics(h)
            }
            return true;
        }
        let at = y - head + self.scroll;
        if at < 0 {
            return true;
        }
        if let Some(&(ms, _)) = self.lyr.get((at / line) as usize) {
            if self.plain() {
                self.full_lyrics(h, !full, now)
            } else {
                let sec =
                    (ms as i64 - Self::cue_ms(h) as i64 - self.offset_ms(h) as i64).max(0) / 1000;
                h.seek_sec(sec as u32);
                if !h.playback.playing {
                    h.toggle_play()
                }
                self.resync(h, now)
            }
        }
        true
    }
    pub(super) fn draw_words(&self, h: &Shell, c: &mut Canvas, f: &mut Text, top: i32) {
        let t = h.th;
        let (head, end, line) = self.lyric_geometry(h);
        let big = self.full(h);
        if big {
            symbol(c, "down", 431, top + 67, t.text2);
        } else {
            symbol(c, "back", 36, top + 80, t.text);
            let title = f.ellipsize(h.playback.title(), 32., 302);
            f.draw_center(c, 0, W, top + 91, &title, 32., t.text, 255);
            symbol(c, "more", 440, top + 80, t.text)
        }
        if self.lyr.is_empty() {
            symbol(c, "lyrics", 240, top + 207, t.text3);
            f.draw_center(
                c,
                0,
                W,
                top + 265,
                if self.pending.is_some() {
                    "正在读取歌词…"
                } else {
                    "暂无歌词"
                },
                30.,
                t.text,
                255,
            );
            f.draw_center(
                c,
                0,
                W,
                top + 309,
                "可读取同名的 LRC 或 TXT 文件",
                22.,
                t.text2,
                255,
            );
            c.rrect(145, top + 333, 190, 62, 31, t.surf3);
            f.draw_center(c, 0, W, top + 373, "重新读取", 24., t.text, 255);
        } else {
            let plain = self.plain();
            c.set_clip(0, top + head, W, end - head);
            for (i, (ms, s)) in self
                .lyr
                .iter()
                .enumerate()
                .skip((self.scroll / line).max(0) as usize)
                .take(9)
            {
                let y = top + head + i as i32 * line - self.scroll;
                if y >= top + end {
                    break;
                }
                if y + line / 2 < top + head || y + line / 2 > top + end {
                    continue;
                }
                let light = if plain { 255 } else { self.line_light(*ms) };
                let size = if big { 45. } else { 34. };
                let ink = blend_pixel(t.text2, t.text, light);
                let edge = (y + line / 2 - top - head).min(top + end - y - line / 2);
                let dim = (edge * 175 / 42).clamp(0, 175) as u32;
                let alpha = dim + (255 - dim) * light / 255;
                let mut fs = size;
                if f.width(s, fs) > 422 {
                    fs = if big { 34. } else { 28. }
                }
                if f.width(s, fs) <= 422 {
                    let baseline = y + line / 2 + fs as i32 / 3;
                    f.draw(c, 29, baseline, s, fs, ink, alpha);
                    if !plain && light > 0 {
                        f.draw(c, 30, baseline, s, fs, ink, light * 155 / 255);
                    }
                } else {
                    let cut = s
                        .char_indices()
                        .skip(1)
                        .take_while(|(k, _)| f.width(&s[..*k], fs) <= 422)
                        .last()
                        .map_or(s.len(), |(k, _)| k);
                    let tail = f.ellipsize(s[cut..].trim(), fs, 422);
                    f.draw(c, 29, y + line / 2 - 6, &s[..cut], fs, ink, alpha);
                    f.draw(c, 29, y + line / 2 + fs as i32, &tail, fs, ink, alpha)
                }
            }
            c.clear_clip();
            if self.lyr_manual != 0 && !plain {
                c.rrect(275, top + end - 67, 182, 58, 29, t.text);
                symbol(c, "recent", 306, top + end - 38, t.bg);
                f.draw(c, 337, top + end - 30, "回到当前", 23., t.bg, 255)
            }
        }
        if !big {
            self.controls(h, c, top)
        }
    }
}
