// 238 logical px between centers in the reference strip.
const PITCH: i32 = 357;
#[derive(Default)]
struct CoverTools {
    open: bool,
    modes: bool,
    amount: i32,
    fade: Option<Tween>,
}
impl CoverTools {
    fn active(&self) -> bool {
        self.open || self.amount != 0 || self.fade.is_some()
    }
    fn show(&mut self, open: bool, now: u64) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.modes = false;
        self.fade = Some(Tween {
            from: self.amount,
            to: if open { 1024 } else { 0 },
            t0: now,
            dur: 155,
            curve: ease_out,
        });
    }
    fn hide(&mut self, now: u64) {
        self.show(false, now)
    }
    fn tick(&mut self, now: u64) {
        if let Some(t) = self.fade {
            self.amount = t.value(now);
            if t.done(now) {
                self.amount = t.to;
                self.fade = None
            }
        }
    }
}
fn sleeve_bounds(offset: i32) -> (i32, i32, i32, u32) {
    let d = offset.abs().min(PITCH);
    let side = ART_S - 2 * ((21 * d + PITCH / 2) / PITCH);
    (
        W / 2 + offset - side / 2,
        ART_Y + (ART_S - side) / 2,
        side,
        (128 * d / PITCH) as u32,
    )
}
impl PlayerApp {
    fn settle_cover(&mut self, h: &mut Shell, dir: i32, now: u64) {
        let old = h.playback.track_index();
        if dir != 0 {
            self.tools = CoverTools::default();
            if dir > 0 {
                h.next_track()
            } else {
                h.prev_track()
            }
            if h.playback.track_index() != old && !h.shuffle && h.prefs.get("layout") == 0 {
                // Change reference to the new center without changing screen coordinates.
                self.swipe = (self.swipe + dir * PITCH).clamp(-PITCH, PITCH);
            } else if h.playback.track_index() != old {
                self.swipe = 0;
            }
        }
        self.cover_return = (self.swipe != 0).then_some(Tween {
            from: self.swipe,
            to: 0,
            t0: now,
            dur: 150 + (self.swipe.abs() * 90 / PITCH) as u64,
            curve: ease_out,
        });
    }
    fn cover_tap(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        let col = (x - ART_X).clamp(0, ART_S - 1);
        if !(ART_X..ART_X + ART_S).contains(&x) {
            if !h.shuffle
                && h.prefs.get("layout") == 0
                && (if h.queue.is_empty() {
                    h.tracks.len()
                } else {
                    h.queue.len()
                }) > 1
                && h.playback.track_index().is_some()
            {
                self.settle_cover(h, if x < ART_X { -1 } else { 1 }, now);
            } else {
                self.tools.hide(now)
            }
        } else if self.tools.modes {
            if (126..406).contains(&y) {
                let row = (y - 126) / 70;
                h.shuffle = row == 3;
                h.repeat = match row {
                    1 => Repeat::All,
                    2 => Repeat::One,
                    _ => Repeat::Off,
                };
            }
            self.tools.modes = false;
        } else if self.tools.open && y >= ART_Y + ART_S - 90 {
            match col * 3 / ART_S {
                0 => self.tools.modes = true,
                1 => self.open_panel(h, Panel::Lyrics, now),
                _ => {
                    self.tools = CoverTools::default();
                    h.from_player(Route::Settings, 32, now)
                }
            }
        } else {
            self.tools.show(!self.tools.open, now)
        }
    }
    fn draw_carousel(&self, h: &mut Shell, c: &mut Canvas, f: &mut Text, dy: i32, alpha: u32) {
        let wide = h.prefs.get("layout") == 1;
        let count = if h.queue.is_empty() {
            h.tracks.len()
        } else {
            h.queue.len()
        };
        if let Some(id) = h
            .playback
            .track_index()
            .filter(|_| !wide && !h.shuffle && count > 1)
        {
            let pos = if h.queue.is_empty() {
                id
            } else {
                h.queue_pos(id)
            };
            for dir in [-1, 1] {
                let (x, y, size, shade) = sleeve_bounds(self.swipe + dir * PITCH);
                if x >= W || x + size <= 0 {
                    continue;
                }
                let idx = if dir < 0 {
                    h.queue_get((pos + count - 1) % count)
                } else {
                    h.play_next
                        .filter(|i| h.queue.is_empty() || h.queue.contains(i))
                        .or_else(|| h.queue_get((pos + 1) % count))
                };
                if let Some(idx) = idx {
                    h.with_app(Route::Library, |app, h| {
                        if let Some(track) = h.tracks.get(idx) {
                            app.thumbnail(c, &track.path, x, dy + y, size, false);
                            c.rrect_alpha(x, dy + y, size, size, 16, Self::background(h), shade);
                        }
                    });
                }
            }
        }
        let (x, y, size, shade) = if wide {
            (58 + self.swipe, 92, 364, 0)
        } else {
            sleeve_bounds(self.swipe)
        };
        let radius = if wide { 24 } else { 16 };
        let full = h
            .cover
            .as_ref()
            .is_some_and(|(key, _, _)| Some(key.as_str()) == h.playback.art_key());
        // Keep the same embedded image while the full-size decoder catches up.
        let thumb = if !full {
            h.slot(Route::Library)
                .and_then(|i| h.apps[i].as_ref())
                .and_then(|app| app.cached_art(h.playback.art_key()?))
        } else {
            None
        };
        if let Some((px, n)) = thumb {
            c.blit_scaled_rrect(px, n, n, x, dy + y, size, size, radius, alpha);
        } else if let Some(a) = h.art() {
            if size == ART_S && self.cache_player_cover && alpha == 255 {
                crate::shell::telemetry::Cache::PlayerArt.lookup(a.player.get().is_some());
                c.blit_player_cover(&a.big, &a.player, ART_B as usize, ART_S, x, dy + y);
            } else {
                c.blit_scaled_rrect(
                    &a.big,
                    ART_B as usize,
                    ART_B as usize,
                    x,
                    dy + y,
                    size,
                    size,
                    radius,
                    alpha,
                );
            }
        }
        if shade > 0 {
            c.rrect_alpha(x, dy + y, size, size, radius, Self::background(h), shade);
        }
        if self.tools.amount > 0 && self.swipe == 0 {
            self.draw_cover_tools(h, c, f, dy);
        }
    }
    fn draw_cover_tools(&self, h: &Shell, c: &mut Canvas, f: &mut Text, dy: i32) {
        let fg = rgb(253, 253, 253);
        let active = rgb(255, 138, 100);
        let mode = if h.shuffle {
            3
        } else {
            match h.repeat {
                Repeat::Off => 0,
                Repeat::All => 1,
                Repeat::One => 2,
            }
        };
        if self.tools.modes {
            c.rrect_alpha(ART_X, dy + ART_Y, ART_S, ART_S, 16, rgb(12, 13, 17), 227);
            for (i, label) in ["顺序播放", "列表循环", "单曲循环", "随机播放"]
                .iter()
                .enumerate()
            {
                let y = dy + 126 + 70 * i as i32;
                if i == mode {
                    c.rrect_alpha(94, y + 3, 292, 64, 17, fg, 30);
                }
                f.draw_center(
                    c,
                    94,
                    386,
                    y + 44,
                    label,
                    26.,
                    if i == mode { active } else { fg },
                    255,
                );
            }
            return;
        }
        let p = self.tools.amount.clamp(0, 1024);
        let bottom = dy + ART_Y + ART_S;
        for j in 0..108 {
            let d = (16 - j).max(0);
            let inset = 16 - crate::canvas::isqrt((256 - d * d) as u32) as i32;
            c.dim_rect(
                ART_X + inset,
                bottom - 1 - j,
                ART_S - 2 * inset,
                1,
                ((108 - j) * 4).min(222) as u32 * p as u32 / 1024,
            );
        }
        if p < 140 {
            return;
        }
        let offset = 12 - 12 * p / 1024;
        let (name, icon) = [
            ("顺序", "queue"),
            ("循环", "repeat"),
            ("单曲", "repeat"),
            ("随机", "shuffle"),
        ][mode];
        for (i, (label, key)) in [(name, icon), ("歌词", "lyrics"), ("音效", "sliders")]
            .into_iter()
            .enumerate()
        {
            let x = ART_X + ART_S * (2 * i as i32 + 1) / 6;
            let color = if i == 0 && mode != 0 { active } else { fg };
            symbol(c, key, x, bottom - 60 + offset, color);
            f.draw_center(
                c,
                x - 55,
                x + 55,
                bottom - 18 + offset,
                label,
                20.,
                color,
                (p * 255 / 1024) as u32,
            );
        }
    }
}

// Store 1/20-pixel units so fine adjustments survive slow single-pixel moves.
#[derive(Default)]
struct PrecisionSeek {
    y0: i32,
    last_x: i32,
    base: i32,
    origin: i32,
    units: i32,
    divisor: i32,
}
impl PrecisionSeek {
    fn at(x: i32, y: i32) -> Self {
        let r = scrub_rect();
        let units = (x - r.x).clamp(0, r.w) * 20;
        Self {
            y0: y,
            last_x: x,
            base: units,
            origin: x,
            units,
            divisor: 1,
        }
    }
    fn update(&mut self, x: i32, y: i32) {
        let up = self.y0 - y;
        let divisor = if up > 153 {
            20
        } else if up > 63 {
            5
        } else {
            1
        };
        if divisor != self.divisor {
            self.origin = self.last_x;
            self.base = self.units;
            self.divisor = divisor;
        }
        self.last_x = x;
        self.units = (self.base + (x - self.origin) * (20 / divisor)).clamp(0, scrub_rect().w * 20);
    }
    fn fraction(&self) -> i32 {
        let n = scrub_rect().w * 20;
        (self.units * 1024 + n / 2) / n
    }
    fn position(&self, total: u32) -> u32 {
        (total as u64 * self.units as u64 / (scrub_rect().w * 20) as u64) as u32
    }
    fn draw(&self, c: &mut Canvas, f: &mut Text, dy: i32, sec: u32) {
        c.rrect_alpha(113, dy + 201, 254, 130, 26, rgb(18, 18, 21), 230);
        let title = if self.divisor == 5 {
            "精细定位  ·  1/5 速"
        } else {
            "精细定位  ·  1/20 速"
        };
        f.draw_center(c, 113, 367, dy + 242, title, 22., rgb(218, 218, 223), 255);
        f.draw_center(
            c,
            113,
            367,
            dy + 305,
            &fmt_time(sec),
            49.,
            rgb(255, 255, 255),
            255,
        );
    }
}

#[cfg(test)]
mod cover_tests {
    use super::*;
    #[test]
    fn precision_has_no_jump_at_ratio_changes_or_reverse() {
        let mut s = PrecisionSeek::at(240, 575);
        assert_eq!(s.position(42000), 21000);
        s.update(240, 485);
        s.update(290, 485);
        assert_eq!(s.position(42000), 22000);
        s.update(290, 390);
        assert_eq!(s.position(42000), 22000);
        for x in 291..=310 {
            s.update(x, 390)
        }
        assert_eq!(s.position(42000), 22100);
        s.update(290, 390);
        s.update(290, 575);
        assert_eq!(s.position(42000), 22000);
        s.update(280, 575);
        assert_eq!(s.position(42000), 21000);
    }
    #[test]
    fn lift_lyrics_and_return_without_a_song_change() {
        let (mut p, mut h) = (PlayerApp::new(), Shell::new());
        p.touch_down(&mut h, 250, 359, 100);
        p.touch_move(&mut h, 245, 162, 190);
        assert!(p.panel == Panel::Lyrics);
        assert_eq!(pixels(p.panel_p, H), 197);
        p.touch_up(&mut h, 245, 162, 200);
        p.tick(&mut h, 500);
        assert_eq!(p.panel_p, 1024);
        p.back(&mut h);
        p.touch_down(&mut h, 241, 356, 700);
        p.touch_move(&mut h, 240, 327, 750);
        p.touch_up(&mut h, 240, 327, 760);
        p.tick(&mut h, 1100);
        assert!(p.bare_player());
    }
    #[test]
    fn tool_shade_selects_order_without_seeking() {
        let (mut p, mut h) = (PlayerApp::new(), Shell::new());
        for (x, y, t) in [(256, 225, 100), (130, 375, 400), (233, 287, 680)] {
            p.touch_down(&mut h, x, y, t);
            p.touch_up(&mut h, x, y, t + 45);
            p.tick(&mut h, t + 260);
        }
        assert!(h.repeat == Repeat::One && !h.shuffle);
        assert!(!p.bare_player());
        p.cover_tap(&mut h, 240, 210, 1000);
        p.tick(&mut h, 1300);
        assert!(p.bare_player());
    }
    #[test]
    fn return_can_be_grabbed_without_restarting_or_skipping() {
        let (mut p, mut h) = (PlayerApp::new(), Shell::new());
        p.touch_down(&mut h, 285, 202, 0);
        p.touch_move(&mut h, 237, 202, 85);
        p.touch_up(&mut h, 237, 202, 140);
        p.tick(&mut h, 172);
        let pos = p.swipe;
        assert!(pos < 0 && !p.bare_player());
        p.touch_down(&mut h, 187, 181, 173);
        p.touch_move(&mut h, 194, 181, 185);
        assert_eq!(p.swipe, pos + 7);
        p.touch_up(&mut h, 194, 181, 210);
        p.tick(&mut h, 520);
        assert!(p.bare_player() && p.swipe == 0);
    }
}
