use super::super::{home::bold, icons::symbol};
use super::*;
use crate::shell::fmt_time;

#[derive(Default)]
pub(super) struct Detail {
    pub songs: bool,
    pub parent: Option<(Scope, i32)>,
    pub search: Option<(Scope, i32)>,
    albums: Vec<(usize, usize)>,
    rows: Vec<Row>,
    duration: Option<u32>,
    restore: Option<i32>,
}
#[derive(Clone, Copy)]
enum Row {
    Disc(u16),
    Track(usize, usize),
}

impl LibraryApp {
    pub(super) fn in_detail(&self) -> bool {
        self.scope.is_some() && !self.search_mode
    }
    pub(super) fn artist_page(&self) -> bool {
        self.scope.as_ref().is_some_and(|s| s.tab == Tab::Artists)
    }
    pub(super) fn sync_detail(&mut self, h: &Shell) {
        if !self.in_detail() || self.search_active {
            return;
        }
        let artist = self.artist_page();
        let d = &mut self.detail;
        if let Some(y) = d.restore.take() {
            self.scroll = y
        }
        d.albums.clear();
        d.rows.clear();
        let mut albums = std::collections::HashMap::<String, usize>::new();
        let mut last = 0;
        let mut sum = Some(0u32);
        let multi = !artist
            && self
                .songs
                .iter()
                .any(|&i| h.tracks[i].disc.max(1) != h.tracks[self.songs[0]].disc.max(1));
        for (n, &i) in self.songs.iter().enumerate() {
            let tr = &h.tracks[i];
            sum = sum.and_then(|s| {
                if tr.seconds > 0 {
                    s.checked_add(tr.seconds)
                } else {
                    None
                }
            });
            if artist {
                let ix = albums.entry(tr.album_id()).or_insert_with(|| {
                    d.albums.push((i, 0));
                    d.albums.len() - 1
                });
                d.albums[*ix].1 += 1;
            } else {
                if multi && last != tr.disc.max(1) {
                    last = tr.disc.max(1);
                    d.rows.push(Row::Disc(last))
                }
                d.rows.push(Row::Track(i, n + 1))
            }
        }
        d.duration = sum;
        d.albums
            .sort_by_cached_key(|&(i, _)| group::sort_key_of(h.tracks[i].album_label()));
    }
    pub(super) fn open_child(&mut self, h: &Shell, i: usize) {
        let Some(tr) = h.tracks.get(i) else { return };
        let parent = self.scope.take().map(|s| (s, self.scroll));
        let ret = self.scope_return;
        self.focus(Tab::Albums, &tr.album_id(), tr.album_label());
        self.scope_return = ret;
        self.detail.parent = parent;
    }
    pub(super) fn detail_back(&mut self, h: &mut Shell) -> bool {
        if let Some((scope, y)) = self
            .detail
            .search
            .take()
            .or_else(|| self.detail.parent.take())
        {
            self.search_mode = false;
            self.query.clear();
            self.scope = Some(scope);
            self.views_dirty = true;
            self.reset_scroll();
            self.detail.restore = Some(y);
            return true;
        }
        if h.linked(Route::Library) {
            self.leave_filter();
            h.return_player();
            return true;
        }
        false
    }
    pub(super) fn detail_height(&self) -> i32 {
        if self.artist_page() {
            322 + ROW_H
                * if self.detail.songs {
                    self.songs.len()
                } else {
                    self.detail.albums.len()
                } as i32
        } else {
            260 + self.detail.rows.len() as i32 * 78
        }
    }
    pub(super) fn direct_hit(&self, x: i32, y: i32, local: i32) -> Option<(LibHit, Rect)> {
        if self.tree.direct().is_empty() {
            return None;
        }
        if local < 72 {
            return Some((
                if x < 310 {
                    LibHit::PlayAll
                } else {
                    LibHit::ShuffleAll
                },
                Rect {
                    x: if x < 310 { 0 } else { 310 },
                    y: y - local,
                    w: if x < 310 { 310 } else { 170 },
                    h: 72,
                },
            ));
        }
        let i = *self.tree.direct().get(((local - 72) / ROW_H) as usize)?;
        Some(row_hit(i, x, y - (local - 72) % ROW_H, ROW_H))
    }
    pub(super) fn detail_hit(&self, x: i32, y: i32, local: i32) -> Option<(LibHit, Rect)> {
        let base = y - local;
        if (175..241).contains(&local) {
            let r = Rect {
                x: if x < 240 { 24 } else { 246 },
                y: base + 175,
                w: 210,
                h: 66,
            };
            return r.contains(x, y).then_some((
                if x < 240 {
                    LibHit::PlayAll
                } else {
                    LibHit::ShuffleAll
                },
                r,
            ));
        }
        if local < 260 {
            return None;
        }
        if self.artist_page() {
            if local < 322 {
                return Some((
                    LibHit::ArtistTab(x >= 240),
                    Rect {
                        x: x / 240 * 240,
                        y: base + 260,
                        w: 240,
                        h: 62,
                    },
                ));
            }
            let n = ((local - 322) / ROW_H) as usize;
            let top = y - (local - 322) % ROW_H;
            if self.detail.songs {
                return Some(row_hit(*self.songs.get(n)?, x, top, ROW_H));
            }
            return Some((
                LibHit::Child(self.detail.albums.get(n)?.0),
                Rect {
                    x: 0,
                    y: top,
                    w: W,
                    h: ROW_H,
                },
            ));
        }
        match *self.detail.rows.get(((local - 260) / 78) as usize)? {
            Row::Disc(_) => None,
            Row::Track(i, _) => Some(row_hit(i, x, y - (local - 260) % 78, 78)),
        }
    }
    pub(super) fn draw_detail(&mut self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let t = h.th;
        let a = h.accent();
        let artist = self.artist_page();
        let base = self.list_top() - self.scroll;
        let top = self.view_top();
        let end = self.view_bottom();
        let Some(&first) = self.songs.first() else {
            f.draw_center(
                c,
                0,
                W,
                355,
                if self.search_active {
                    "正在读取…"
                } else {
                    "没有歌曲"
                },
                25.,
                t.text2,
                255,
            );
            return;
        };
        c.set_clip(0, top, W, end - top);
        if base + 241 > top {
            let tr = &h.tracks[first];
            let key=Self::sized_key(&tr.path,HEAD_COVER);
            self.request_art(&key,&tr.path,HEAD_COVER);
            let cache=self.covers.clone();
            let cache=cache.borrow();
            let pixels=if let Some(data)=cache.art_px(&key){data}else{
                let idx=self.thumb_index(HEAD_COVER);&self.thumbs[idx].1
            };
            c.blit_scaled_rrect(pixels,HEAD_COVER as usize,HEAD_COVER as usize,24,base+16,HEAD_COVER,HEAD_COVER,if artist{HEAD_COVER/2}else{14},255);
            let name = f.ellipsize(&self.scope.as_ref().unwrap().name, 35., 272);
            bold(f, c, 185, base + 76, &name, 35., t.text);
            let mut count = format!("{} 首", self.songs.len());
            if let Some(sec) = self.detail.duration {
                count.push_str(&format!(" · {}", fmt_time(sec)))
            }
            let lead = if artist {
                format!("{} 张", self.detail.albums.len())
            } else if tr.album.is_empty() {
                String::new()
            } else {
                tr.owner().to_owned()
            };
            let room = 270 - f.width(&count, 21.) - 23;
            let sub = if lead.is_empty() || room < 32 {
                count
            } else {
                format!("{} · {}", f.ellipsize(&lead, 23., room), count)
            };
            f.draw(c, 185, base + 117, &sub, 23., t.text2, 255);
            for (x, ic, label, col) in [
                (24, "play", "播放全部", t.bg),
                (246, "shuffle", "随机播放", t.text),
            ] {
                c.rrect_alpha(
                    x,
                    base + 175,
                    210,
                    66,
                    17,
                    t.text,
                    if x == 24 { 255 } else { 15 },
                );
                symbol(c, ic, x + 52, base + 208, col);
                bold(f, c, x + 76, base + 217, label, 25., col);
            }
        }
        if artist {
            for (n, label) in ["专辑", "歌曲"].iter().enumerate() {
                let x = n as i32 * 240;
                let active = self.detail.songs == (n == 1);
                f.draw_center(
                    c,
                    x,
                    x + 240,
                    base + 297,
                    label,
                    24.,
                    if active { t.text } else { t.text2 },
                    255,
                );
                if active {
                    c.rrect(x + 99, base + 309, 42, 5, 2, a)
                }
            }
            self.draw_track_rows(h, c, f, base + 322, false);
        } else {
            let y0 = base + 260;
            for n in ((top - y0) / 78).max(0) as usize..self.detail.rows.len() {
                let y = y0 + n as i32 * 78;
                if y >= end {
                    break;
                }
                match self.detail.rows[n] {
                    Row::Disc(d) => bold(f, c, 27, y + 51, &format!("Disc {d}"), 24., t.text2),
                    Row::Track(i, num) => {
                        let tr = &h.tracks[i];
                        let hot = h.playback.track_index() == Some(i);
                        let s = if tr.seconds > 0 {
                            fmt_time(tr.seconds)
                        } else {
                            "–:–".into()
                        };
                        let room = 320 - f.width(&s, 20.);
                        let title = f.ellipsize(&tr.title, 27., room);
                        let number = if tr.number > 0 {
                            tr.number as usize
                        } else {
                            num
                        };
                        f.draw_center(
                            c,
                            13,
                            69,
                            y + 47,
                            &format!("{number:02}"),
                            if number > 99 { 16. } else { 20. },
                            if hot { a } else { t.text2 },
                            255,
                        );
                        bold(f, c, 74, y + 48, &title, 27., if hot { a } else { t.text });
                        f.draw_right(c, 411, y + 47, &s, 20., t.text2, 255);
                        symbol(c, "more", 446, y + 39, t.text2);
                        c.rect(74, y + 77, 394, 1, t.surf3);
                    }
                }
            }
        }
        c.clear_clip();
    }
    pub(super) fn draw_direct(&mut self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let n = self.tree.direct().len();
        if n == 0 {
            return;
        }
        let y = self.list_top() - self.scroll + self.tree.rows.len() as i32 * GROUP_H;
        if y >= self.view_bottom() {
            return;
        }
        c.set_clip(0, self.view_top(), W, self.view_bottom() - self.view_top());
        let a = h.accent();
        let t = h.th;
        symbol(c, "play", 40, y + 36, a);
        bold(f, c, 64, y + 45, "播放全部", 24., a);
        f.draw(c, 173, y + 45, &n.to_string(), 22., t.text2, 255);
        symbol(c, "shuffle", 394, y + 36, t.text2);
        f.draw(c, 418, y + 45, "随机", 22., t.text2, 255);
        self.draw_track_rows(h, c, f, y + 72, true);
        c.clear_clip()
    }
    fn draw_track_rows(&mut self, h: &Shell, c: &mut Canvas, f: &mut Text, y0: i32, folder: bool) {
        let t = h.th;
        let child = !folder && !self.detail.songs;
        let count = if folder {
            self.tree.direct().len()
        } else if child {
            self.detail.albums.len()
        } else {
            self.songs.len()
        };
        for n in ((self.view_top() - y0) / ROW_H).max(0) as usize..count {
            let y = y0 + n as i32 * ROW_H;
            if y >= self.view_bottom() {
                break;
            }
            let i = if folder {
                self.tree.direct()[n]
            } else if child {
                self.detail.albums[n].0
            } else {
                self.songs[n]
            };
            let tr = &h.tracks[i];
            let hot = !child && h.playback.track_index() == Some(i);
            self.thumbnail(c, &tr.path, 23, y + 14, 64, false);
            let title = f.ellipsize(
                if child { tr.album_label() } else { &tr.title },
                26.,
                if hot { 260 } else { 300 },
            );
            let sub = if child {
                format!("{} 首", self.detail.albums[n].1)
            } else {
                f.ellipsize(artist_of(tr), 23., 300)
            };
            bold(
                f,
                c,
                103,
                y + 41,
                &title,
                26.,
                if hot { h.accent() } else { t.text },
            );
            f.draw(c, 103, y + 73, &sub, 23., t.text2, 255);
            if hot {
                for (j, b) in [10, 23, 16, 9].iter().enumerate() {
                    c.rrect(385 + 8 * j as i32, y + 46 - b / 2, 4, *b, 2, h.accent())
                }
            }
            symbol(
                c,
                if child { "right" } else { "more" },
                446,
                y + 46,
                t.text2,
            );
            c.rect(103, y + ROW_H - 1, 363, 1, t.surf3)
        }
    }
}
fn row_hit(i: usize, x: i32, y: i32, h: i32) -> (LibHit, Rect) {
    if x >= 416 {
        (
            LibHit::More(i),
            Rect {
                x: 416,
                y,
                w: 64,
                h,
            },
        )
    } else {
        (LibHit::Song(i), Rect { x: 0, y, w: 416, h })
    }
}
