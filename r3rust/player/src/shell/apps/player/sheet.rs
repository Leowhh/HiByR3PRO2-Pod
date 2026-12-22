use super::*;

#[derive(Default, PartialEq, Clone, Copy)]
pub(super) enum SongPage {
    #[default]
    Closed,
    Main,
    Rating,
    Order,
    Rate,
    Sleep,
}
#[derive(Default)]
pub(super) struct SongSheet {
    pub(super) page: SongPage,
    pub(super) offset: i32,
    pub(super) anim: Option<Release>,
    pub(super) down: Option<(i32, i32, i32)>,
    pub(super) dragged: bool,
}
const SONG_TRAVEL: i32 = 468;
pub(super) const SPEEDS: [&str; 8] = ["0.5×", "0.75×", "0.9×", "1×", "1.1×", "1.25×", "1.5×", "2×"];
const TIMER: [u64; 8] = [0, 5, 10, 15, 30, 45, 60, 90];
impl SongSheet {
    pub(super) fn active(&self) -> bool {
        self.page != SongPage::Closed
    }
    pub(super) fn show(&mut self, now: u64) {
        self.page = SongPage::Main;
        self.offset = SONG_TRAVEL;
        self.slide(0, now)
    }
    pub(super) fn slide(&mut self, to: i32, now: u64) {
        self.settle(to, 0, now)
    }
    pub(super) fn settle(&mut self, to: i32, speed: i32, now: u64) {
        self.anim = Some(Release::panel(self.offset, to, speed, now));
    }
    pub(super) fn grab(&mut self, x: i32, y: i32) {
        self.down = Some((x, y, self.offset));
        self.dragged = false;
        self.anim = None;
    }
    pub(super) fn tick(&mut self, now: u64) {
        if let Some(t) = self.anim {
            self.offset = t.value(now);
            if t.done(now) {
                self.anim = None;
                self.offset = t.to;
                if t.to > 0 {
                    *self = Self::default()
                }
            }
        }
    }
    pub(super) fn move_to(&mut self, x: i32, y: i32) {
        if let Some((sx, sy, v)) = self.down {
            self.dragged |= (x - sx).abs() > 16 || (y - sy).abs() > 16;
            self.offset = (v + y - sy).clamp(0, SONG_TRAVEL)
        }
    }
    // Actions trail the header slightly as the sheet rises. Keep one
    // continuous function for drawing, reverse drags and tap hit-testing.
    fn action_shift(offset: i32) -> i32 { offset * 24 / SONG_TRAVEL }
    pub(super) fn options(&self, h: &Shell) -> (&'static str, &'static [&'static str], i32) {
        match self.page {
            SongPage::Order => (
                "播放顺序",
                &["顺序播放", "单曲循环", "随机播放", "列表循环"],
                h.mode(),
            ),
            SongPage::Rate => ("播放速度", &SPEEDS, h.prefs.get("rate")),
            SongPage::Sleep => (
                "睡眠定时",
                &[
                    "关闭",
                    "5 分钟",
                    "10 分钟",
                    "15 分钟",
                    "30 分钟",
                    "45 分钟",
                    "60 分钟",
                    "90 分钟",
                ],
                if !h.prefs.sleeping() {
                    0
                } else {
                    h.prefs.get("sleep")
                },
            ),
            _ => ("", &[], -1),
        }
    }
    pub(super) fn draw(&self, h: &Shell, c: &mut Canvas, f: &mut Text, dy: i32) {
        if !self.active() {
            return;
        }
        let t = h.th;
        let y0 = 252 + self.offset + dy;
        let fg = t.text;
        let reveal = (SONG_TRAVEL - self.offset) * 1024 / SONG_TRAVEL;
        c.dim_rect(0, dy, W, H, (ease_in_out(reveal) * 118 / 1024) as u32);
        let bg = if t.dark {
            t.surf
        } else {
            blend_pixel(t.bg, fg, 12)
        };
        c.rrect(0, y0, W, 506, 36, bg);
        let tr = h.playback.track_index().and_then(|i| h.tracks.get(i));
        let stars = tr
            .and_then(|t| h.collection.ratings.get(&crate::shell::preferences::key(t)))
            .copied()
            .unwrap_or(0);
        if let Some(a) = h.art() {
            c.blit_scaled_rrect(
                &a.big,
                ART_B as usize,
                ART_B as usize,
                29,
                y0 + 26,
                68,
                68,
                12,
                255,
            )
        } else {
            c.rrect(29, y0 + 26, 68, 68, 12, t.surf3);
            symbol(c, "musicSolid", 63, y0 + 60, t.text2)
        }
        let name = f.ellipsize(h.playback.title(), 25., 272);
        let artist = f.ellipsize(
            tr.map_or(h.playback.subtitle(), |t| {
                if t.artist.is_empty() {
                    "未知歌手"
                } else {
                    &t.artist
                }
            }),
            21.,
            274,
        );
        bold(f, c, 114, y0 + 54, &name, 25., fg);
        f.draw(c, 114, y0 + 86, &artist, 21., t.text2, 255);
        let actions = y0 + Self::action_shift(self.offset);
        if self.page == SongPage::Main {
            for k in [-1, 1] {
                c.line(417, y0 + 60 - k * 9, 435, y0 + 60 + k * 9, 3, fg)
            }
            for (n, (ic, label)) in [
                ("plus", "加入歌单"),
                ("star", "评分"),
                ("info", "歌曲信息"),
                ("shuffle", "播放顺序"),
                ("speed", "播放速度"),
                ("moon", "睡眠定时"),
            ]
            .iter()
            .enumerate()
            {
                let x = 24 + n as i32 % 3 * 148;
                let y = actions + 120 + n as i32 / 3 * 126;
                c.rrect_alpha(x, y, 136, 114, 20, fg, 18);
                if n == 1 {
                    crate::shell::apps::icons::star(c, x + 68, y + 38, if stars > 0 { h.accent() } else { fg })
                } else {
                    symbol(
                        c,
                        ic,
                        x + 68,
                        y + 38,
                        if n == 5 && h.prefs.sleeping() {
                            h.accent()
                        } else {
                            fg
                        },
                    )
                }
                f.draw_center(c, x, x + 136, y + 88, label, 22., fg, 255)
            }
            c.rrect_alpha(24, actions + 372, 432, 68, 18, fg, 18);
            symbol(c, "playTune", 189, actions + 406, fg);
            f.draw(c, 215, actions + 414, "播放设置", 23., fg, 255);
        } else {
            symbol(c, "back", 426, y0 + 60, fg);
            let y0 = actions;
            if self.page == SongPage::Rating {
                f.draw_center(c, 0, W, y0 + 185, "歌曲评分", 26., fg, 255);
                for j in 0..5 {
                    crate::shell::apps::icons::star(
                        c,
                        80 + j * 80,
                        y0 + 262,
                        if j < stars as i32 {
                            h.accent()
                        } else {
                            t.text3
                        },
                    )
                }
                f.draw_center(
                    c,
                    0,
                    W,
                    y0 + 357,
                    "再次点按相同星级可取消评分",
                    20.,
                    t.text2,
                    255,
                )
            } else {
                let (title, items, sel) = self.options(h);
                bold(f, c, 26, y0 + 143, title, 24., fg);
                if self.page==SongPage::Sleep {
                    f.draw_right(c,450,y0+143,"自定时间  ›",22.,h.accent(),255);
                }
                for (n, label) in items.iter().enumerate() {
                    let x = 24 + n as i32 % 2 * 222;
                    let y = y0 + 164 + n as i32 / 2 * 70;
                    let active = sel == n as i32;
                    c.rrect_alpha(x, y, 210, 62, 16, fg, if active { 255 } else { 18 });
                    f.draw_center(
                        c,
                        x,
                        x + 210,
                        y + 40,
                        label,
                        22.,
                        if active { bg } else { fg },
                        255,
                    )
                }
            }
        }
    }
}
impl PlayerApp {
    pub(super) fn sheet_up(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        use SongPage::*;
        self.sheet.move_to(x, y);
        let Some((_, sy, start)) = self.sheet.down.take() else {
            return;
        };
        if self.sheet.dragged {
            let close = y > sy + 15 && finish(self.sheet.offset, h.gvy, 90);
            self.sheet.settle(if close { SONG_TRAVEL } else { 0 }, h.gvy, now);
            return;
        }
        if self.sheet.offset != 0 { self.sheet.slide(0, now); }
        let y = y - start;
        let page = self.sheet.page;
        if y < 252 {
            self.sheet.slide(SONG_TRAVEL, now);
            return;
        }
        if y < 372 && x >= 382 {
            if page == Main {
                self.sheet.slide(SONG_TRAVEL, now)
            } else {
                self.sheet.page = Main
            }
            return;
        }
        let y = y - SongSheet::action_shift(start);
        if page==Sleep && (360..416).contains(&y) && x>=282 {
            self.sheet=Default::default();
            h.from_player(Route::Clock,35,now);
            return;
        }
        if page == Main {
            if !(24..456).contains(&x) || !(372..692).contains(&y) {
                return;
            }
            if y >= 624 {
                self.sheet = Default::default();
                h.from_player(Route::Settings, 27, now);
                return;
            }
            if (x - 24) % 148 >= 136 || (y - 372) % 126 >= 114 {
                return;
            }
            match (y - 372) / 126 * 3 + (x - 24) / 148 {
                0 => {
                    if h.playback.track_index().is_some_and(|i| i < h.tracks.len()) {
                        self.sheet = Default::default();
                        h.from_player(Route::Library, 35, now)
                    } else {
                        h.show_toast("仅支持本地曲目".into())
                    }
                }
                1 => self.sheet.page = Rating,
                2 => {
                    self.sheet = Default::default();
                    self.open_panel(h, Panel::Info, now)
                }
                3 => self.sheet.page = Order,
                4 => self.sheet.page = Rate,
                _ => self.sheet.page = Sleep,
            }
        } else if page == Rating {
            if !(40..440).contains(&x) || !(470..559).contains(&y) {
                return;
            }
            let Some(t) = h.playback.track_index().and_then(|i| h.tracks.get(i)) else {
                h.show_toast("仅支持本地曲目".into());
                return;
            };
            let k = crate::shell::preferences::key(t);
            let n = ((x - 40) / 80 + 1) as u8;
            h.collection.toggle_rating(k,n);
            h.save_lists();
        } else if (24..456).contains(&x)
            && (416..696).contains(&y)
            && (x - 24) % 222 < 210
            && (y - 416) % 70 < 62
        {
            let n = (y - 416) / 70 * 2 + (x - 24) / 222;
            if n as usize >= self.sheet.options(h).1.len() {
                return;
            }
            match page {
                Order => {
                    h.set_mode(n);
                    h.persist_now()
                }
                Rate => {
                    h.prefs.set("rate", n);
                    h.save_prefs()
                }
                Sleep => {
                    h.prefs.arm_sleep(now,TIMER[n as usize],false,false);
                    h.save_prefs()
                }
                _ => return,
            }
            self.sheet.slide(SONG_TRAVEL, now)
        }
    }
}

#[cfg(test)]
mod song_sheet_tests {
    use super::*;

    #[test]
    fn panels_can_reverse_and_regrab_without_committing_a_tap() {
        let (mut p, mut h) = (PlayerApp::new(), Shell::new());
        p.sheet.show(0);
        p.tick(&mut h, 300);
        p.touch_down(&mut h, 226, 432, 310);
        p.touch_move(&mut h, 226, 556, 420);
        h.gvy = -12;
        p.touch_up(&mut h, 226, 554, 430);
        p.tick(&mut h, 700);
        assert!(p.sheet.page == SongPage::Main && p.sheet.offset == 0);
        p.touch_down(&mut h, 226, 432, 710);
        p.touch_move(&mut h, 226, 492, 725);
        h.gvy = 18;
        p.touch_up(&mut h, 226, 492, 726);
        p.tick(&mut h, 750);
        let start = p.sheet.offset;
        assert!((61..SONG_TRAVEL).contains(&start));
        p.touch_down(&mut h, 226, 500, 751);
        p.touch_move(&mut h, 226, 440, 800);
        assert_eq!(p.sheet.offset, start - 60);
        p.touch_move(&mut h, 226, 500, 838);
        p.touch_up(&mut h, 226, 500, 850);
        p.tick(&mut h, 1150);
        assert!(p.sheet.page == SongPage::Main && p.sheet.offset == 0);
        assert!(!p.animating(1150));
    }

    #[test]
    fn tapping_during_entry_hits_the_moving_row() {
        let (mut p, mut h) = (PlayerApp::new(), Shell::new());
        p.sheet.show(100);
        p.tick(&mut h, 170);
        let shift = p.sheet.offset + SongSheet::action_shift(p.sheet.offset);
        assert!((18..233).contains(&shift));
        p.touch_down(&mut h, 228, 478 + shift, 171);
        p.touch_up(&mut h, 228, 478 + shift, 215);
        assert!(p.sheet.page == SongPage::Rating);
        p.tick(&mut h, 510);
        assert_eq!(p.sheet.offset, 0);
    }
}
