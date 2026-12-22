use super::*;

// 238 logical px between centers in the reference strip.
pub(super) const PITCH: i32 = 357;
#[derive(Default)]
pub(super) struct CoverTools {
    pub(super) open: bool,
    pub(super) modes: bool,
    pub(super) amount: i32,
    pub(super) fade: Option<Tween>,
}
impl CoverTools {
    pub(super) fn active(&self) -> bool {
        self.open || self.amount != 0 || self.fade.is_some()
    }
    pub(super) fn show(&mut self, open: bool, now: u64) {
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
    pub(super) fn hide(&mut self, now: u64) {
        self.show(false, now)
    }
    pub(super) fn tick(&mut self, now: u64) {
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
    pub(super) fn cover_id(h: &Shell) -> (u64, Option<usize>) {
        (h.tracks_revision, h.playback.track_index())
    }
    pub(super) fn reset_cover(&mut self) {
        self.swipe = 0;
        self.cover_return = None;
        self.cover_owner = None;
        self.departing = None;
        self.departing_px = None;
    }
    pub(super) fn check_cover_owner(&mut self, h: &Shell) {
        if self.cover_owner.is_some_and(|id| id != Self::cover_id(h)) {
            // Hardware next, automatic advance or rescan supersedes the drag.
            // Its eventual UP must not skip another track.
            if matches!(self.drag, Drag::Cover { .. })
                || self.pressed.is_some_and(|(hit, _, _)| hit == Hit::Cover) {
                self.pressed = None;
                self.drag = Drag::None;
            }
            self.reset_cover();
        }
    }
    pub(super) fn settle_cover(&mut self, h: &mut Shell, dir: i32, speed: i32, now: u64) {
        let old = h.playback.track_index();
        if dir != 0 {
            self.tools = CoverTools::default();
            if dir > 0 {
                h.next_track()
            } else {
                h.prev_track()
            }
            if h.playback.track_index() != old {
                // Keep the old sleeve under the finger. A shuffled destination
                // is only known once the playback service has accepted NEXT.
                let pitch = if h.prefs.get("layout") == 1 { 428 }
                    else if h.shuffle { 408 } else { PITCH };
                self.swipe += dir * pitch;
                self.departing = old.map(|id| (id, -dir * pitch));
                // A jump or shuffle can remove the previous track from both
                // neighbor slots. Share its texture only until the glide ends.
                self.departing_px = old.and_then(|id| h.tracks.get(id))
                    .and_then(|tr| h.player_cover_pixels(&tr.path)).cloned();
            }
        }
        if self.swipe == 0 {
            self.reset_cover();
        } else {
            self.cover_owner = Some(Self::cover_id(h));
            self.cover_return = Some(Release::glide(self.swipe, 0, speed, now));
        }
    }
    pub(super) fn cover_tap(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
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
                self.settle_cover(h, if x < ART_X { -1 } else { 1 }, 0, now);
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
    // A row texture is useful only at mini-bar size. Never enlarge it to
    // fill the carousel, even for one frame while the decoder catches up.
    pub(super) fn draw_current_thumb(h: &Shell, size:i32, paint:impl FnOnce(&[Pixel],usize)) -> bool {
        let side=crate::services::artwork::browser::ROW_THUMB as usize;
        let Some(key)=h.playback.art_key() else { return false; };
        if size > side as i32 || h.player_cover_pixels(key).is_some() { return false; }
        if let Some(cache) = h.covers.live() {
            if let Some(px)=cache.borrow().art_px(key).filter(|p| p.len()==side*side) {
                paint(px,side);
                return true;
            }
        }
        if let Some((px,n))=h.thumbnails.cached(h.tracks_revision,key) {
            paint(px,n);
            return true;
        }
        false
    }
    pub(super) fn draw_carousel(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, dy: i32, alpha: u32) {
        let wide = h.prefs.get("layout") == 1;
        // Share a single native fallback across missing neighbors and the
        // center, releasing it as soon as all exposed sleeves are ready.
        let mut used_default = false;
        let fallback = &mut self.side_default;
        let mut draw_side = |c: &mut Canvas, idx: usize, old: Option<&Vec<Pixel>>, x, y, size, radius| {
            let Some(tr) = h.tracks.get(idx) else { return };
            let image = old.or_else(|| h.player_cover_pixels(&tr.path).map(|p| p.as_ref()))
                .or_else(|| h.art().filter(|a| a.fallback.is_some()).map(|a| a.big.as_ref()));
            let px = if let Some(img) = image { img } else {
                used_default = true;
                let paper = h.prefs.get("paper");
                if fallback.as_ref().is_none_or(|(p, _)| *p != paper) {
                    *fallback = Some((paper, crate::shell::gen_art(paper, ART_B, ART_B)));
                }
                &fallback.as_ref().unwrap().1
            };
            c.blit_scaled_rrect(px, ART_B as usize, ART_B as usize,
                x, dy + y, size, size, radius, alpha);
        };
        let outgoing = self.departing.filter(|&(_, shift)| self.swipe * shift < 0);
        if let Some((old, shift)) = outgoing {
            let (x, y, size, shade) = if wide { (58 + self.swipe + shift, 92, 364, 0) }
                else { sleeve_bounds(self.swipe + shift) };
            if x < W && x + size > 0 {
                let radius = if wide { 24 } else { 16 };
                draw_side(c, old, self.departing_px.as_deref(), x, y, size, radius);
                if shade > 0 {
                    c.rrect_alpha(x, dy + y, size, size, radius, Self::background(h), shade);
                }
            }
        }
        if !wide {
            let [next, prev] = h.player_neighbors();
            for (dir, idx) in [(-1, prev), (1, next)] {
                if outgoing.is_some_and(|(_, shift)| shift == dir * PITCH) { continue; }
                let (x, y, size, shade) = sleeve_bounds(self.swipe + dir * PITCH);
                if x >= W || x + size <= 0 {
                    continue;
                }
                if let Some(idx) = idx {
                    draw_side(c, idx, None, x, y, size, 16);
                    c.rrect_alpha(x, dy + y, size, size, 16, Self::background(h), shade);
                }
            }
        }
        if !used_default { self.side_default = None; }
        let (x, y, size, shade) = if wide {
            (58 + self.swipe, 92, 364, 0)
        } else {
            sleeve_bounds(self.swipe)
        };
        let radius = if wide { 24 } else { 16 };
        if let Some(a) = h.art() {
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
pub(super) struct PrecisionSeek {
    pub(super) y0: i32,
    pub(super) last_x: i32,
    pub(super) base: i32,
    pub(super) origin: i32,
    pub(super) units: i32,
    pub(super) divisor: i32,
}
impl PrecisionSeek {
    pub(super) fn at(x: i32, y: i32) -> Self {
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
    pub(super) fn update(&mut self, x: i32, y: i32) {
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
    pub(super) fn fraction(&self) -> i32 {
        let n = scrub_rect().w * 20;
        (self.units * 1024 + n / 2) / n
    }
    pub(super) fn position(&self, total: u32) -> u32 {
        (total as u64 * self.units as u64 / (scrub_rect().w * 20) as u64) as u32
    }
    pub(super) fn draw(&self, c: &mut Canvas, f: &mut Text, dy: i32, sec: u32) {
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
    fn playing() -> (PlayerApp, Shell) {
        let mut h = Shell::new();
        h.tracks = std::sync::Arc::new((0..4)
            .map(|i| crate::shell::Track::from_path(&format!("/{i}.flac")))
            .collect());
        h.preview_playback(0, 10, 100, 1);
        h.queue = vec![0, 1, 2, 3];
        (PlayerApp::new(), h)
    }

    #[test]
    fn cover_release_follows_velocity_only_once_and_keeps_the_correct_sleeve() {
        let at_48 = |speed| {
            let (mut p, mut h) = playing();
            h.play_next = Some(2);
            p.touch_down(&mut h, 282, 234, 100);
            p.touch_move(&mut h, 182, 234, 180);
            h.gvx = speed;
            p.touch_up(&mut h, 182, 234, 200);
            assert_eq!(h.playback.track_index(), Some(2));
            assert_eq!(p.departing, Some((0, -PITCH)));
            assert_eq!(p.swipe - PITCH, -100);
            p.tick(&mut h, 248);
            let first = p.swipe;
            let mut last = first;
            for t in (264..=520).step_by(16) {
                p.tick(&mut h, t);
                assert!((0..=last).contains(&p.swipe));
                last = p.swipe;
            }
            assert_eq!(last, 0);
            assert!(p.bare_player() && p.departing.is_none());
            assert_eq!(h.playback.track_index(), Some(2));
            first
        };
        assert!(at_48(-35) < at_48(0));
    }

    #[test]
    fn cover_drag_yields_to_external_changes_and_cancel_never_steps() {
        for mode in 0..4 {
            let (mut p, mut h) = playing();
            p.touch_down(&mut h, 280, 200, 0);
            p.touch_move(&mut h, 123, 200, 60);
            match mode {
                0 => p.touch_cancel(),
                1 => h.tracks_revision += 1,
                2 => h.next_track(),
                _ => h.gvx = 13,
            }
            p.touch_up(&mut h, 123, 200, 80);
            p.tick(&mut h, 400);
            assert_eq!(h.playback.track_index(), Some(usize::from(mode == 2)));
            assert!(p.bare_player());
        }
    }

    #[test]
    fn fast_shuffle_or_wide_swipes_never_retain_an_obsolete_neighbor() {
        for wide in [0, 1] {
            let (mut p, mut h) = playing();
            h.prefs.set("layout", wide);
            h.shuffle = wide == 0;
            for now in [10, 400, 800] {
                let old = h.playback.track_index().unwrap();
                p.touch_down(&mut h, 230, 205, now);
                p.touch_move(&mut h, 212, 205, now + 16);
                h.gvx = -18;
                p.touch_up(&mut h, 212, 205, now + 17);
                assert_ne!(h.playback.track_index(), Some(old));
                let (outgoing, shift) = p.departing.unwrap();
                assert_eq!(outgoing, old);
                assert_eq!(p.swipe + shift, -18);
                let before = p.swipe;
                p.touch_down(&mut h, 206, 205, now + 18);
                p.touch_move(&mut h, 201, 205, now + 24);
                assert_eq!(p.swipe, before - 5);
                let switched = h.playback.track_index();
                p.touch_up(&mut h, 201, 205, now + 25);
                p.tick(&mut h, now + 350);
                assert_eq!(h.playback.track_index(), switched);
                assert!(p.bare_player());
            }
        }
    }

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
