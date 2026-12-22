use super::*;

// In-player actions. Queue positions are only committed on release; moving
// the lifted row must never restart the decoder or change the active track.
pub(super) const QUEUE_TOP: i32 = 180;
pub(super) const QROW: i32 = 90;
pub(super) const INFO_TOP: i32 = 118;
pub(super) const INFO_HEADER: i32 = 218;
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Options {
    #[default]
    None,
    Queue,
    Row(usize),
    Lyrics,
    Plain,
    NoLines,
}
impl Options {
    pub(super) fn items(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Queue => &[
                ("调整队列顺序", "drag"),
                ("存为歌单", "plus"),
                ("查看歌单", "libraryStack"),
                ("定位当前曲目", "eq"),
            ],
            Self::Row(_) => &[
                ("下一首播放", "next"),
                ("移至队尾", "queue"),
                ("从队列移除", "minusCircle"),
            ],
            Self::Lyrics => &[
                ("大字全屏", "lyrics"),
                ("延后 0.5 秒", "prev"),
                ("提前 0.5 秒", "next"),
                ("还原时间偏移", "recent"),
                ("歌曲信息", "info"),
            ],
            Self::Plain => &[("大字全屏", "lyrics"), ("歌曲信息", "info")],
            Self::NoLines => &[("歌曲信息", "info")],
            Self::None => &[],
        }
    }
    pub(super) fn top(self) -> i32 {
        H - 28 - 82 * self.items().len() as i32 - 92
    }
}
#[derive(Clone, Copy)]
pub(super) struct Lift {
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) grab: i32,
    pub(super) y: i32,
    pub(super) id: usize,
    pub(super) count: usize,
    pub(super) revision: u64,
    pub(super) at: u64,
}
#[derive(Default)]
pub(super) struct PanelTools {
    pub(super) options: Options,
    pub(super) down: Option<(i32, i32)>,
    pub(super) edit: bool,
    pub(super) lift: Option<Lift>,
    // Cache the cursor; finding a song in a large queue on every frame is costly.
    pub(super) position: Option<(usize, usize)>,
    pub(super) slide: Option<Tween>,
}
impl PlayerApp {
    pub(super) fn show_options(&mut self, options: Options, now: u64) {
        self.panel_tools.options = options;
        self.panel_tools.down = None;
        self.panel_tools.slide = Some(Tween {
            from: H - options.top(),
            to: 0,
            t0: now,
            dur: 205,
            curve: ease_out,
        });
        self.gesture.cancel();
    }
    pub(super) fn draw_options(&self, h: &Shell, c: &mut Canvas, f: &mut Text, dy: i32, now: u64) {
        let opt = self.panel_tools.options;
        if opt == Options::None {
            return;
        }
        let t = h.th;
        let slide = self.panel_tools.slide.map_or(0, |a| a.value(now));
        let top = opt.top() + dy + slide;
        c.dim_rect(
            0,
            dy,
            W,
            H,
            (118 * (H - opt.top() - slide).max(0) / (H - opt.top())) as u32,
        );
        let bg = if t.dark {
            t.surf
        } else {
            blend_pixel(t.bg, t.text, 10)
        };
        c.rrect(0, top, W, H - top + dy + 42, 36, bg);
        let name = match opt {
            Options::Queue => "播放队列".into(),
            Options::Row(i) => h
                .tracks
                .get(i)
                .map_or_else(String::new, |t| t.title.clone()),
            Options::Lyrics => format!("歌词偏移  {:+.1} 秒", self.offset_ms(h) as f32 / 1000.),
            Options::Plain => "纯文本歌词".into(),
            _ => "歌词".into(),
        };
        let name = f.ellipsize(&name, 29., 355);
        bold(f, c, 30, top + 59, &name, 29., t.text);
        symbol(c, "down", 433, top + 47, t.text2);
        for (i, (label, glyph)) in opt.items().iter().enumerate() {
            let y = top + 92 + i as i32 * 82;
            let col = if *glyph == "minusCircle" {
                accent(t.dark)
            } else {
                t.text
            };
            c.rrect(
                24,
                y,
                432,
                74,
                21,
                blend_pixel(bg, t.text, if t.dark { 17 } else { 13 }),
            );
            symbol(c, glyph, 63, y + 37, col);
            f.draw(c, 104, y + 47, label, 27., col, 255)
        }
    }
    pub(super) fn options_up(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        let Some((sx, sy)) = self.panel_tools.down.take() else {
            return;
        };
        let options = self.panel_tools.options;
        if (sx - x).abs() > 19 || (sy - y).abs() > 19 {
            if y - sy > 65 {
                self.panel_tools.options = Options::None;
            }
            return;
        }
        let top = options.top();
        self.panel_tools.options = Options::None;
        self.panel_tools.slide = None;
        if y < top + 92 || !(24..456).contains(&x) {
            return;
        }
        let n = ((y - top - 92) / 82) as usize;
        if n >= options.items().len() {
            return;
        }
        match options {
            Options::Queue => match n {
                0 => self.panel_tools.edit = true,
                1 if h.queue.is_empty() => h.show_toast("队列为空".into()),
                1 => h.from_player(Route::Library, 36, now),
                2 => h.from_player(Route::Library, 16, now),
                _ => self.locate_queue(h),
            },
            Options::Row(id) => {
                if !h.queue.contains(&id) {
                    return;
                }
                if n < 2 {
                    h.enqueue(id, n == 0)
                } else if h.playback.track_index() == Some(id) || h.queue.len() < 2 {
                    h.show_toast("不能移除当前曲目".into())
                } else {
                    h.queue.retain(|&j| j != id);
                    if h.play_next == Some(id) {
                        h.play_next = None
                    }
                    h.persist_now();
                    self.scroll = self.scroll.min(self.max_scroll(h));
                    h.show_toast("已从队列移除".into())
                }
                self.panel_tools.position = None;
            }
            Options::Lyrics | Options::Plain | Options::NoLines => match options.items()[n].1 {
                "lyrics" => self.full_lyrics(h, true, now),
                "info" => self.open_panel(h, Panel::Info, now),
                icon => self.offset_change(
                    h,
                    match icon {
                        "prev" => -1,
                        "next" => 1,
                        _ => 0,
                    },
                    now,
                ),
            },
            _ => (),
        }
    }
    pub(super) fn queue_pos(&mut self, h: &Shell) -> Option<usize> {
        let id = h.playback.track_index().unwrap_or(h.sel);
        if let Some((song, index)) = self.panel_tools.position {
            if id == song && h.queue.get(index) == Some(&id) {
                return Some(index);
            }
        }
        let index = h.queue.iter().position(|&n| n == id)?;
        self.panel_tools.position = Some((id, index));
        Some(index)
    }
    pub(super) fn locate_queue(&mut self, h: &Shell) {
        let pos = self.queue_pos(h).unwrap_or(0) as i32;
        self.scroll = (pos * QROW + QROW / 2 - (FOOT - QUEUE_TOP) / 2).clamp(0, self.max_scroll(h));
    }
    pub(super) fn lift_down(&mut self, h: &Shell, x: i32, y: i32, now: u64) -> bool {
        if !self.panel_tools.edit || x < 386 || !(QUEUE_TOP..FOOT).contains(&y) {
            return false;
        }
        let local = y - QUEUE_TOP + self.scroll;
        if local < 0 {
            return false;
        }
        let from = (local / QROW) as usize;
        let Some(&id) = h.queue.get(from) else {
            return false;
        };
        self.gesture.cancel();
        self.panel_tools.lift = Some(Lift {
            from,
            to: from,
            grab: local % QROW,
            y,
            id,
            count: h.queue.len(),
            revision: h.tracks_revision,
            at: now,
        });
        true
    }
    pub(super) fn lift_update(&mut self, h: &Shell, y: i32, now: u64) {
        let max = self.max_scroll(h);
        let Some(l) = &mut self.panel_tools.lift else {
            return;
        };
        if h.tracks_revision != l.revision
            || h.queue.len() != l.count
            || h.queue.get(l.from) != Some(&l.id)
        {
            self.panel_tools.lift = None;
            return;
        }
        let dt = now.saturating_sub(l.at).min(36) as i32;
        let speed = (y - (FOOT - 42)).max(0) - (QUEUE_TOP + 42 - y).max(0);
        self.scroll = (self.scroll + speed.clamp(-60, 60) * dt / 80).clamp(0, max);
        l.at = now;
        l.y = y;
        l.to = ((self.scroll + y - l.grab - QUEUE_TOP + QROW / 2) / QROW)
            .clamp(0, l.count as i32 - 1) as usize;
    }
    pub(super) fn drop_queue(&mut self, h: &mut Shell, y: i32, now: u64) {
        self.lift_update(h, y, now);
        if let Some(l) = self.panel_tools.lift.take() {
            if l.from != l.to {
                let id = h.queue.remove(l.from);
                h.queue.insert(l.to, id);
                self.panel_tools.position = None;
                // An explicit reordering takes precedence over a pending "play next".
                h.play_next = None;
                h.persist_now();
            }
        }
    }
    pub(super) fn tap_queue(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        if y < 115 {
            if x < 88 && !self.panel_tools.edit {
                self.close_panel(now)
            } else if x < 88 || x >= 380 {
                if self.panel_tools.edit {
                    self.panel_tools.edit = false
                } else {
                    self.show_options(Options::Queue, now)
                }
            }
        } else if y < QUEUE_TOP {
            if x >= 380 {
                h.set_mode(match h.mode() {
                    0 => 3,
                    3 => 1,
                    1 => 2,
                    _ => 0,
                });
                h.persist_now()
            } else if !self.panel_tools.edit && h.modal_from == Route::Library {
                self.panel = Panel::None;
                self.panel_p = 0;
                self.panel_anim = None;
                h.close_player(now)
            } else {
                self.locate_queue(h)
            }
        } else if y >= FOOT {
            match x {
                0..=321 => self.close_panel(now),
                322..=402 => h.toggle_play(),
                _ => h.next_track(),
            }
        } else if !self.panel_tools.edit {
            let row = y - QUEUE_TOP + self.scroll;
            if row < 0 {
                return;
            }
            if let Some(&id) = h.queue.get((row / QROW) as usize) {
                if x >= 387 {
                    self.show_options(Options::Row(id), now)
                } else {
                    if h.playback.track_index() != Some(id) {
                        h.play_track(id)
                    } else if !h.playback.playing {
                        h.toggle_play()
                    }
                    self.close_panel(now)
                }
            }
        }
    }
    pub(super) fn draw_queue(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, top: i32) {
        let t = h.th;
        let hot = accent(t.dark);
        let edit = self.panel_tools.edit;
        symbol(c, "back", 36, top + 80, t.text);
        f.draw_center(
            c,
            0,
            W,
            top + 91,
            if edit { "调整顺序" } else { "播放队列" },
            33.,
            t.text,
            255,
        );
        symbol(
            c,
            if edit { "tick" } else { "more" },
            440,
            top + 80,
            if edit { hot } else { t.text },
        );
        let pos = self.queue_pos(h).map_or(0, |p| p + 1);
        let source = if h.modal_from == Route::Library {
            "音乐库"
        } else {
            "当前播放"
        };
        let label = if edit {
            "拖动右侧手柄".into()
        } else {
            format!("{}   ·   {} / {}", source, pos, h.queue.len())
        };
        f.draw(c, 26, top + 155, &label, 24., t.text2, 255);
        symbol(
            c,
            match h.mode() {
                0 => "queue",
                2 => "shuffle",
                _ => "repeat",
            },
            435,
            top + 146,
            hot,
        );
        if h.mode() == 1 {
            f.draw(c, 453, top + 151, "1", 17., hot, 255)
        }
        c.rect(0, top + QUEUE_TOP - 1, W, 1, t.surf3);
        let start = top + QUEUE_TOP;
        c.set_clip(0, start, W, FOOT - QUEUE_TOP);
        let first = (self.scroll / QROW).max(0) as usize;
        let lift = self.panel_tools.lift;
        for slot in first..(first + 7).min(h.queue.len()) {
            let mut i = slot;
            if let Some(l) = lift {
                if slot == l.to {
                    continue;
                }
                if slot >= l.from && slot < l.to {
                    i += 1
                }
                if slot <= l.from && slot > l.to {
                    i -= 1
                }
            }
            self.draw_queue_row(h, c, f, i, start + slot as i32 * QROW - self.scroll, false)
        }
        if let Some(l) = lift {
            self.draw_queue_row(
                h,
                c,
                f,
                l.from,
                top + (l.y - l.grab).clamp(QUEUE_TOP, FOOT - QROW),
                true,
            )
        }
        if h.queue.is_empty() {
            f.draw_center(c, 0, W, start + 195, "队列为空", 27., t.text2, 255)
        }
        c.clear_clip();
        let y = top + FOOT;
        c.rect(0, y, W, H - FOOT, t.surf);
        let progress =
            (W as u64 * h.playback.pos as u64 / h.playback.total.max(1) as u64).min(W as u64);
        c.rect(0, y, W, 3, t.surf3);
        c.rect(0, y, progress as i32, 3, hot);
        h.ensure_art_for_playback();
        if let Some(art) = h.art() {
            c.blit_scaled_rrect(
                &art.big,
                ART_B as usize,
                ART_B as usize,
                19,
                y + 15,
                63,
                63,
                11,
                255,
            )
        }
        let title = f.ellipsize(h.playback.title(), 26., 229);
        let artist = f.ellipsize(h.playback.subtitle(), 21., 229);
        bold(f, c, 98, y + 40, &title, 26., t.text);
        f.draw(c, 98, y + 71, &artist, 21., t.text2, 255);
        self.button.draw(c, Hit::Play, h.playback.playing, 366, y + 48, t.text);
        symbol(c, "next", 437, y + 48, t.text)
    }
    fn draw_queue_row(
        &self,
        h: &mut Shell,
        c: &mut Canvas,
        f: &mut Text,
        i: usize,
        y: i32,
        held: bool,
    ) {
        let Some(&id) = h.queue.get(i) else { return };
        let t = h.th;
        if held {
            c.rrect(8, y, W - 16, QROW, 19, t.surf3)
        }
        h.draw_track_thumbnail(c, id, 24, y + 13, 64);
        let Some(tr) = h.tracks.get(id) else { return };
        let active = h.playback.track_index() == Some(id);
        let title = f.ellipsize(&tr.title, 27., if active { 245 } else { 292 });
        let artist = f.ellipsize(&tr.artist, 22., 288);
        let left = if active {
            let hot = accent(t.dark);
            for (k, ht) in [12, 23, 17, 9].into_iter().enumerate() {
                c.rrect(106 + 7 * k as i32, y + 31 - ht / 2, 5, ht, 2, hot);
            }
            143
        } else {
            106
        };
        bold(
            f,
            c,
            left,
            y + 40,
            &title,
            27.,
            if active { accent(t.dark) } else { t.text },
        );
        f.draw(c, 106, y + 70, &artist, 22., t.text2, 255);
        symbol(
            c,
            if self.panel_tools.edit {
                "drag"
            } else {
                "more"
            },
            436,
            y + 45,
            if held { accent(t.dark) } else { t.text2 },
        );
        if !held {
            c.rect(106, y + QROW - 1, 350, 1, t.surf3)
        }
    }
}

#[cfg(test)]
mod panel_tests {
    use super::*;
    use crate::shell::{
        preferences::{key, Collection},
        Track,
    };
    fn loaded() -> (PlayerApp, Shell) {
        let mut h = Shell::new();
        h.tracks = std::sync::Arc::new(
            (0..18)
                .map(|i| {
                    Track::from_cue(
                        "/disc.ape",
                        &format!("Song {i}"),
                        "Singer",
                        i * 30000,
                        (i + 1) * 30000,
                    )
                })
                .collect(),
        );
        h.preview_playback(2, 1100, 30000, 1000);
        let mut p = PlayerApp::new();
        p.open_panel(&mut h, Panel::Playlist, 0);
        p.tick(&mut h, 400);
        (p, h)
    }
    #[test]
    fn queue_brake_consumes_tap_even_on_the_reorder_handle() {
        for edit in [false, true] {
            let (mut p, mut h) = loaded();
            p.panel_tools.edit = edit;
            let before = h.queue.clone();
            (h.tx0, h.ty0) = (255, 451);
            p.touch_down(&mut h, 255, 451, 500);
            p.touch_move(&mut h, 255, 350, 565);
            h.gvy = -18;
            p.touch_up(&mut h, 255, 350, 580);
            p.tick(&mut h, 631);
            let stop = p.scroll;
            assert!(p.gesture.animating());
            let x = if edit { 430 } else { 221 };
            p.touch_down(&mut h, x, 390, 632);
            assert!(!p.gesture.animating() && p.panel_tools.lift.is_none());
            p.touch_up(&mut h, x, 390, 695);
            p.tick(&mut h, 1400);
            assert_eq!(p.scroll, stop);
            assert_eq!(h.playback.track_index(), Some(2));
            assert_eq!(h.queue, before);
            assert!(p.panel == Panel::Playlist);
        }
    }
    #[test]
    fn lifted_queue_only_changes_on_release_and_preserves_position() {
        let (mut p, mut h) = loaded();
        p.tap_panel(&mut h, 440, 80, 420);
        p.touch_down(&mut h, 220, 405, 690);
        p.touch_up(&mut h, 220, 405, 750);
        assert!(p.panel_tools.edit);
        p.scroll = 0;
        for cancel in [true, false] {
            p.touch_down(&mut h, 435, 219, 800);
            p.touch_move(&mut h, 436, 495, 930);
            assert_eq!(p.panel_tools.lift.unwrap().to, 3);
            assert_eq!(h.queue[0], 0);
            if cancel {
                p.touch_cancel()
            } else {
                p.touch_up(&mut h, 436, 495, 962)
            }
        }
        assert_eq!(&h.queue[..4], &[1, 2, 3, 0]);
        assert_eq!(h.playback.track_index(), Some(2));
        assert_eq!(h.playback.pos, 1100);
        p.tap_panel(&mut h, 437, 78, 1120);
        assert!(!p.panel_tools.edit)
    }
    #[test]
    fn queue_scrolls_at_edges_and_drops_obsolete_drag() {
        let (mut p, mut h) = loaded();
        p.panel_tools.edit = true;
        assert!(p.lift_down(&h, 431, 222, 120));
        p.lift_update(&h, 596, 163);
        p.tick(&mut h, 200);
        assert!(p.scroll > 30);
        let before = h.queue.clone();
        h.tracks_revision += 1;
        p.drop_queue(&mut h, 590, 229);
        assert_eq!(h.queue, before);
        assert!(p.panel_tools.lift.is_none());
    }
    #[test]
    fn queue_row_actions_protect_current_and_remove_pending_next() {
        let (mut p, mut h) = loaded();
        for (id, choice) in [(2, 2), (7, 0), (7, 2)] {
            let opt = Options::Row(id);
            p.show_options(opt, 450);
            let y = opt.top() + 125 + 82 * choice;
            p.touch_down(&mut h, 160, y, 740);
            p.touch_up(&mut h, 160, y, 780);
            if choice == 0 {
                assert_eq!(h.play_next, Some(7))
            }
        }
        assert!(h.queue.contains(&2));
        assert!(!h.queue.contains(&7));
        assert!(h.play_next.is_none())
    }
    #[test]
    fn cue_offset_is_per_song_bounded_and_reversible() {
        let (mut p, mut h) = loaded();
        p.panel = Panel::Lyrics;
        p.lyric_key = Some(key(&h.tracks[2]));
        p.details.lyr = words("[01:00]a\n[01:01.5]b\n[01:03.5]c");
        p.offset_change(&mut h, 1, 100);
        assert_eq!(p.lyr_cur, 1);
        let mut decoded = Collection::decode(&h.collection.encode()).unwrap();
        assert!(decoded.lyric_steps.is_empty());
        assert!(decoded.load_offsets(&h.collection.encode_offsets()));
        assert_eq!(decoded.lyric_steps.get(&key(&h.tracks[2])), Some(&1));
        assert!(!decoded.lyric_steps.contains_key(&key(&h.tracks[1])));
        p.lyric_tap(&mut h, 100, 121 + 2 * LYR_LINE + 20, 200);
        assert_eq!(h.playback.pos, 3000);
        for n in 0..40 {
            p.offset_change(&mut h, 1, 220 + n)
        }
        assert_eq!(p.offset_ms(&h), 15000);
        p.offset_change(&mut h, 0, 300);
        assert!(h.collection.lyric_steps.is_empty());
    }
    #[test]
    fn plain_text_never_seeks_and_large_type_exits_in_place() {
        let (mut p, mut h) = loaded();
        p.panel = Panel::Lyrics;
        p.details.lyr = words("纸船\n灯塔");
        assert!(p.plain());
        p.tap_panel(&mut h, 120, 165, 700);
        assert!(p.full(&h));
        p.tap_panel(&mut h, 431, 65, 800);
        assert!(!p.full(&h));
        assert_eq!(h.playback.pos, 1100);
        assert_eq!(
            words("[offset:400]\n[00:03.0]灯塔"),
            vec![(2600, "灯塔".into())]
        );
    }
    #[test]
    fn info_can_scroll_to_final_path_component_and_open_folder() {
        let (mut p, mut h) = loaded();
        p.panel = Panel::Info;
        assert!(p.max_scroll(&h) > 0);
        p.scroll = 80;
        p.tap_panel(&mut h, 404, INFO_TOP + 173 - 80, 501);
        assert!(h.linked(Route::Library));
    }
}
