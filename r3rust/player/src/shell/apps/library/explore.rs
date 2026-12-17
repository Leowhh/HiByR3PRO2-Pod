//! Music subpages retain their own scroll positions, without duplicating the library.
use super::*;
use crate::canvas::rgb;
use crate::motion::ScrollState;
use crate::shell::apps::{home::bold, icons::symbol};
const STEP: i32 = 254;
const ROW: i32 = 86;
const ACTION: i32 = 76;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Page {
    Menu,
    Sort,
    Lists,
    Song(usize),GroupActions,FolderActions(usize),
    Rack,
    AlbumSort,
    Category(usize),
    Tracks(usize, usize),
}
use Page::*;
impl Page {
    fn labels(self) -> &'static [&'static str] {
        match self {
            Menu => &[
                "歌曲排序",
                tags::FACETS[0],
                tags::FACETS[1],
                tags::FACETS[2],
                tags::FACETS[3],
                tags::FACETS[4],
                "播放设置",
            ],
            Sort => &["标题", "歌手", "专辑", "文件名"],
            Lists => &["新建歌单", "最近播放", "最常播放", "最近添加"],
            FolderActions(_)=> &["播放全部","随机播放","下一首播放","移至队尾","加入歌单"],
            GroupActions=> &["播放全部","随机播放","加入歌单"],
            Song(_) => &[
                "下一首播放",
                "移至队尾",
                "加入歌单",
                "我喜欢",
                "查看专辑",
                "查看歌手",
            ],
            AlbumSort => &["专辑名称", "歌手", "歌曲数量"],
            _ => &[],
        }
    }
    fn top(self) -> i32 {
        match self {
            Category(_) => 121,
            Tracks(..) => 180,
            _ => H - 106 - ACTION * self.labels().len() as i32,
        }
    }
}
#[derive(Default)]
pub(super) struct Browse {
    pub stack: Vec<(Page, i32)>,
    pub album_list: bool,
    pub tags: tags::Index,
    scroll: i32,
    motion: ScrollState,
    focus: focus::Focus,
    down: Option<(i32, i32, u64)>,
    moved: bool,
    rack: i32,
    origin: i32,
    snap: Option<Tween>,
    pub order: Option<usize>,
    limit: i32,
}
impl Browse {
    pub fn active(&self) -> bool {
        !self.stack.is_empty()
    }
    fn page(&self) -> Page {
        self.stack.last().unwrap().0
    }
    pub fn push(&mut self, p: Page) {
        self.cancel();
        self.stack.push((p, self.scroll));
        self.scroll = 0;
    }
    pub fn pop(&mut self) {
        self.cancel();
        if let Some((_, s)) = self.stack.pop() {
            self.scroll = s
        }
    }
    pub fn close(&mut self) {
        self.cancel();
        self.stack.clear();
        self.scroll = 0
    }
    pub fn cancel(&mut self) {
        self.focus = Default::default();
        self.down = None;
        self.motion.cancel();
        self.scroll = self.scroll.max(0);
        if let Some(t) = self.snap.take() {
            self.rack = t.to
        }
    }
    pub fn open_rack(&mut self, n: usize) {
        self.limit = n.saturating_sub(1) as i32 * STEP;
        self.rack = self.rack.clamp(0, self.limit);
        self.push(Rack)
    }
    fn index(&self) -> usize {
        ((self.rack + STEP / 2) / STEP) as usize
    }
    fn settle(&mut self, n: i32, now: u64) {
        let to = n.clamp(0, self.limit / STEP) * STEP;
        self.snap = Some(Tween {
            from: self.rack,
            to,
            t0: now,
            dur: 255,
            curve: ease_out,
        });
    }
    fn visible_top(&self, p: Page) -> i32 {
        p.top() - self.focus.offset(p.top(), self.scroll)
    }
    fn max(&self) -> i32 {
        let n = match self.page() {
            Category(k) => self.tags.get(k).len(),
            Tracks(k, j) => self.tags.get(k).get(j).map_or(0, |a| a.1.len()),
            _ => return 0,
        };
        (n as i32 * ROW + self.page().top() - self.focus.bottom()).max(0)
    }
    pub fn down(&mut self, x: i32, y: i32, now: u64) {
        self.moved = self.moving() && y >= 120;
        self.snap = None;
        self.origin = self.rack;
        self.down = Some((x, y, now));
        self.scroll = self.scroll.clamp(0, self.max());
        self.motion.start(self.scroll, y);
    }
    pub fn moving(&self) -> bool {
        self.motion.animating() || self.snap.is_some() || self.focus.moving()
    }
    pub fn tick(&mut self, now: u64) {
        self.motion.tick(&mut self.scroll, now);
        self.focus.tick(now);
        if self.scroll <= 10 {
            self.focus.to(false, now)
        }
        if let Some(a) = self.snap {
            self.rack = a.value(now);
            if a.done(now) {
                self.rack = a.to;
                self.snap = None
            }
        }
    }
}
impl LibraryApp {
    pub(super) fn order_albums(&mut self, row: usize) {
        let albums = &self.albums;
        self.album_view.sort_by(|&a, &d| {
            let (a, d) = (&albums[a], &albums[d]);
            match row {
                1 => a.extra.first().cmp(&d.extra.first()),
                2 => d.count.cmp(&a.count),
                _ => std::cmp::Ordering::Equal,
            }
            .then_with(|| a.name.cmp(&d.name))
        });
    }
    pub(super) fn move_explore(&mut self, x: i32, y: i32, now: u64) {
        let b = &mut self.browse;
        let Some((x0, y0, _)) = b.down else { return };
        b.moved |= (x - x0).abs().max((y - y0).abs()) > 9;
        match b.page() {
            Rack if (115..515).contains(&y0) => {
                b.rack = if (397..431).contains(&y0) {
                    ((x - 70).clamp(0, 340) as i64 * b.limit as i64 / 340) as i32
                } else {
                    (b.origin + x0 - x).clamp(0, b.limit)
                }
            }
            p @ (Category(_) | Tracks(..))
                if (b.visible_top(p)..b.focus.bottom()).contains(&y0) =>
            {
                let max = b.max();
                let old = b.scroll;
                b.moved |= b.motion.mv(&mut b.scroll, y, max);
                b.focus.follow(
                    b.scroll - old,
                    b.scroll,
                    max + b.focus.bottom() - MINI_Y,
                    now,
                );
            }
            _ => (),
        }
    }
    pub(super) fn up_explore(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        let b = &mut self.browse;
        let Some((x0, y0, start)) = b.down.take() else {
            return;
        };
        let page = b.page();
        let max = b.max();
        if b.motion.up(&mut b.scroll, h.gvy, max, now) {
            return;
        }
        let moved = b.moved || (x - x0).abs().max((y - y0).abs()) > 10;
        if page == Rack && (115..515).contains(&y0) && (moved || (397..431).contains(&y0)) {
            let n = if (397..431).contains(&y0) {
                (((x - 70).clamp(0, 340) as i64 * b.limit as i64 / 340) as i32 + STEP / 2) / STEP
            } else {
                (b.rack - (h.gvx * 6).clamp(-STEP, STEP) + STEP / 2) / STEP
            };
            b.settle(n, now);
            return;
        }
        if moved {
            return;
        }
        if !page.labels().is_empty() {
            let delta = y - page.top();
            if delta < 88 {
                if delta < 0 || x > 390 {
                    b.pop()
                }
                return;
            }
            let row = ((delta - 88) / ACTION) as usize;
            if row >= page.labels().len() {
                return;
            }
            match page {
                Menu => match row {
                    0 => b.push(Sort),
                    6 => {
                        b.close();
                        h.jump(Route::Settings, 27, now)
                    }
                    _ => {
                        b.tags.start(h, row - 1);
                        b.push(Category(row - 1))
                    }
                },
                Sort => {
                    b.close();
                    h.lib_sort = ((row + 1) % 4) as u8;
                    self.sort = h.lib_sort;
                    self.views_dirty = true;
                    self.reset_scroll();
                    h.persist_now();
                }
                AlbumSort => {
                    let selected = self.album_view.get(b.index()).copied();
                    self.order_albums(row);
                    let b = &mut self.browse;
                    b.order = Some(row);
                    b.rack = self
                        .album_view
                        .iter()
                        .position(|i| Some(*i) == selected)
                        .unwrap_or(0) as i32
                        * STEP;
                    b.pop()
                }
                Lists => {
                    b.close();
                    self.lists.shortcut(h, row)
                }
                FolderActions(i)=>{b.close();self.folder_action(h,i,row,now)}
                GroupActions=>{b.close();match row{
                    0=>self.activate(h,LibHit::PlayAll,now),1=>self.activate(h,LibHit::ShuffleAll,now),
                    _=>self.lists.add_many(h,&self.songs),
                }}
                Song(i) => {
                    b.pop();
                    let Some(t) = h.tracks.get(i) else { return };
                    match row {
                        0 | 1 => h.enqueue(i, row == 0),
                        2 => self.lists.add(h, i),
                        3 => h.toggle_track_like(i),
                        4 | 5 => {
                            b.close();
                            let tab = if row == 4 { Tab::Albums } else { Tab::Artists };
                            if row == 4 {
                                self.focus(
                                    tab,
                                    &t.album_id(),
                                    t.album_label(),
                                )
                            } else {
                                let name = group::artist_of(t);
                                self.focus(tab, name, name)
                            }
                        }
                        _ => (),
                    }
                }
                _ => (),
            }
            return;
        }
        if b.focus.active() && (y < b.visible_top(page) || y >= b.focus.bottom()) {
            b.focus.to(false, now);
            return;
        }
        if !b.focus.active() && y < 119 {
            if x < 87 {
                b.pop()
            } else if x > 396 && page == Rack {
                b.push(AlbumSort)
            }
            return;
        }
        if y >= b.focus.bottom() {
            if h.playback.is_loaded() {
                match x {
                    334..408 => h.toggle_play(),
                    408.. => h.next_track(),
                    _ => h.open_player(now),
                }
            }
            return;
        }
        let local = y - page.top() + b.scroll;
        let n = (local.max(0) / ROW) as usize;
        match page {
            Rack => {
                let at = b.index();
                let Some(&idx) = self.album_view.get(at) else {
                    return;
                };
                if y >= 516 && (132..348).contains(&x) {
                    let key = &self.albums[idx].key;
                    let mut q: Vec<_> = h
                        .tracks
                        .iter()
                        .enumerate()
                        .filter_map(|(i, t)| t.in_album(key).then_some(i))
                        .collect();
                    group::album_order(&mut q,&h.tracks);
                    if let Some(&first) = q.first() {
                        if h.shuffle {
                            h.toggle_shuffle()
                        }
                        h.play_row(first, now, q)
                    }
                } else if y < 516 && (x < 100 || x > 380) {
                    b.settle(at as i32 + if x < 100 { -1 } else { 1 }, now)
                } else if y < 516 || x < 110 {
                    b.close();
                    self.activate(h, LibHit::Album(idx), now)
                }
            }
            Category(k) => {
                if local >= 0 && b.tags.get(k).get(n).is_some() {
                    b.push(Tracks(k, n))
                }
            }
            Tracks(k, j) => {
                let Some((_, q)) = b.tags.get(k).get(j) else {
                    return;
                };
                if q.is_empty() {
                    return;
                }
                if y < b.visible_top(page) {
                    let shuffle = x >= 300;
                    if shuffle != h.shuffle {
                        h.toggle_shuffle()
                    }
                    let pos = if shuffle {
                        (now as usize).wrapping_mul(2654435761) % q.len()
                    } else {
                        0
                    };
                    h.play_row(q[pos], now, q.clone());
                } else if local >= 0 {
                    if let Some(&i) = q.get(n) {
                        if now.saturating_sub(start) >= 480 {
                            b.push(Song(i))
                        } else {
                            h.play_row(i, now, q.clone())
                        }
                    }
                }
            }
            _ => (),
        }
    }
    pub(super) fn draw_explore(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text) {
        let page = self.browse.page();
        let t = h.th;
        let orange = if t.dark {
            rgb(255, 94, 36)
        } else {
            rgb(202, 60, 16)
        };
        let title = match page {
            Menu => "分类与排序",
            Sort => "歌曲排序",
            AlbumSort => "专辑排序",
            Lists => "歌单",
            FolderActions(i)=>self.tree.rows.get(i).map_or("文件夹",|g|g.name.as_str()),
            GroupActions=>self.scope.as_ref().map_or("更多",|s|s.name.as_str()),
            Song(i) => h.tracks.get(i).map_or("歌曲", |t| t.title.as_str()),
            Rack => "唱片架",
            Category(k) => tags::FACETS[k],
            Tracks(k, j) => self.browse.tags.get(k).get(j).map_or("", |g| g.0.as_str()),
        };
        let title = f.ellipsize(title, 30., 326);
        let top = page.top();
        if !page.labels().is_empty() {
            if page == AlbumSort {
                self.draw_rack(h, c, f)
            } else if matches!(page, Song(_)) && self.browse.stack.len() > 1 {
                let frame = self.browse.stack.pop().unwrap();
                let old = std::mem::replace(&mut self.browse.scroll, frame.1);
                self.draw_explore(h, c, f);
                self.browse.scroll = old;
                self.browse.stack.push(frame);
            }
            c.rrect_alpha(0, 0, W, H, 0, 0, 135);
            c.rrect(
                0,
                top,
                W,
                H - top + 35,
                31,
                if t.dark { rgb(33, 34, 37) } else { t.surf },
            );
            bold(f, c, 29, top + 56, &title, 29., t.text);
            for sign in [-1, 1] {
                c.line(
                    416,
                    top + 44 - sign * 9,
                    434,
                    top + 44 + sign * 9,
                    3,
                    t.text,
                )
            }
            for (n, &s) in page.labels().iter().enumerate() {
                let y = top + 88 + n as i32 * ACTION;
                let mut text = s.to_owned();
                let mut check = false;
                let icon = match page {
                    Menu => {
                        if n == 0 {
                            text =
                                format!("歌曲排序 · {}", SORT_LABELS[(self.sort as usize).min(3)])
                        }
                        [
                            "sort",
                            "libraryStack",
                            "clock",
                            "musicSolid",
                            "hiRes",
                            "wavePro",
                            "playTune",
                        ][n]
                    }
                    Song(i) => {
                        if n == 3 && h.tracks.get(i).is_some_and(|t| h.is_favorite(t)) {
                            text = "取消喜欢".into()
                        }
                        ["next", "queue", "plus", "heart", "disc", "musicSolid"][n]
                    }
                    FolderActions(_)=>["play","shuffle","next","queue","plus"][n],
                    GroupActions=>["play","shuffle","plus"][n],
                    Lists => ["plus", "recent", "frequent", "clock"][n],
                    Sort => {
                        check = (n + 1) % 4 == self.sort as usize;
                        ""
                    }
                    _ => {
                        check = Some(n) == self.browse.order;
                        ""
                    }
                };
                c.rect(24, y, W - 48, 1, t.surf3);
                if !icon.is_empty() {
                    symbol(c, icon, 46, y + 38, t.text)
                }
                f.draw(
                    c,
                    if icon.is_empty() { 30 } else { 83 },
                    y + 48,
                    &text,
                    25.,
                    t.text,
                    255,
                );
                if check {
                    symbol(c, "tick", 435, y + 38, orange)
                }
            }
            return;
        }
        if page == Rack {
            self.draw_rack(h, c, f)
        } else {
            c.fill(t.bg);
            if let Tracks(..) = page {
                symbol(c, "play", 40, 149, orange);
                f.draw(c, 66, 159, "播放全部", 25., orange, 255);
                symbol(c, "shuffle", 365, 149, t.text2);
                f.draw(c, 391, 159, "随机", 25., t.text2, 255);
            }
            symbol(c, "back", 35, 81, t.text);
            f.draw_center(c, 66, 414, 92, &title, 29., t.text, 255);
            let start = self.browse.visible_top(page);
            let end = self.browse.focus.bottom();
            self.browse.focus.raise_header(c, top, self.browse.scroll);
            c.rect(0, start, W, end - start, t.bg);
            c.set_clip(0, start, W, end - start);
            let first = ((self.browse.scroll + start - top) / ROW).max(0);
            for n in first..first + 10 {
                let y = top + n * ROW - self.browse.scroll;
                if y >= end {
                    break;
                }
                match page {
                    Category(k) => {
                        let groups = self.browse.tags.get(k);
                        if groups.is_empty() {
                            let msg = if k != 4 && self.browse.tags.rx.is_some() {
                                "正在读取音乐标签…"
                            } else if self.browse.tags.failed {
                                "读取失败，请返回重试"
                            } else {
                                "暂无匹配歌曲"
                            };
                            f.draw_center(c, 0, W, 324, msg, 25., t.text2, 255);
                            break;
                        }
                        let Some((name, ids)) = groups.get(n as usize) else {
                            break;
                        };
                        let name = f.ellipsize(name, 26., 280);
                        f.draw(c, 25, y + 51, &name, 26., t.text, 255);
                        f.draw_right(
                            c,
                            410,
                            y + 51,
                            &format!("{} 首", ids.len()),
                            22.,
                            t.text2,
                            255,
                        );
                        symbol(c, "right", 441, y + 43, t.text2);
                    }
                    Tracks(k, j) => {
                        let Some(&idx) = self
                            .browse
                            .tags
                            .get(k)
                            .get(j)
                            .and_then(|g| g.1.get(n as usize))
                        else {
                            break;
                        };
                        let Some(tr) = h.tracks.get(idx) else { break };
                        self.thumbnail(c, &tr.path, 22, y + 11, 64, false);
                        let name = f.ellipsize(&tr.title, 26., 346);
                        let sub = f.ellipsize(group::artist_of(tr), 20., 346);
                        f.draw(c, 104, y + 37, &name, 26., t.text, 255);
                        f.draw(c, 104, y + 67, &sub, 20., t.text2, 255);
                    }
                    _ => break,
                }
                c.rect(
                    if matches!(page, Category(_)) { 24 } else { 104 },
                    y + ROW - 1,
                    W,
                    1,
                    t.surf3,
                )
            }
            c.clear_clip();
        }
        if page == Rack {
            symbol(c, "back", 35, 81, t.text);
            f.draw_center(c, 66, 414, 92, &title, 29., t.text, 255);
        }
        let end = self.browse.focus.bottom();
        if h.playback.is_loaded() && end < H - 20 {
            self.draw_mini(
                h,
                c,
                f,
                Rect {
                    y: end,
                    ..mini_rect()
                },
            );
            c.rect(0, end, h.playback.progress_1024() * W / 1024, 3, orange)
        }
    }
    fn draw_rack(&mut self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let t = h.th;
        let orange = rgb(255, 94, 36);
        c.fill(t.bg);
        symbol(c, "sort", 441, 81, t.text);
        let at = self.browse.index();
        let Some(&idx) = self.album_view.get(at) else {
            return;
        };
        for delta in [-3, 3, -2, 2, -1, 1, 0] {
            let i = at as i32 + delta;
            let Some(&id) = self.album_view.get(i as usize) else {
                continue;
            };
            let dx = i * STEP - self.browse.rack;
            if dx.abs() > STEP * 3 {
                continue;
            }
            let g = &self.albums[id];
            let key = Self::sized_key(&g.key, GRID_COVER);
            if !self.art.contains_key(&key) {
                let path = g.sample.clone();
                self.request_art(&key, &path, GRID_COVER)
            }
            let px = if let Some(Some(px)) = self.art.get(&key) {
                px
            } else {
                let style = self.albums[id].key.clone();
                let k = self.thumb_index(&style, GRID_COVER);
                &self.thumbs[k].2
            };
            super::sleeve::draw(c, px, dx, STEP, t.bg);
        }
        let g = &self.albums[idx];
        let w = (340i64 * self.browse.rack as i64 / self.browse.limit.max(1) as i64) as i32;
        c.rrect(70, 407, 340, 5, 2, t.surf3);
        c.rrect(70, 407, w, 5, 2, orange);
        c.rrect(60 + w, 404, 21, 11, 5, orange);
        let name = f.ellipsize(&g.name, 29., 340);
        let sub = f.ellipsize(
            &format!(
                "{} · {} 首",
                g.extra.first().map_or("未知歌手", |s| s.as_str()),
                g.count
            ),
            21.,
            337,
        );
        let tx = (W - f.width(&name, 29.)) / 2;
        bold(f, c, tx, 462, &name, 29., t.text);
        f.draw_center(c, 54, 426, 498, &sub, 21., t.text2, 255);
        symbol(c, "back", 32, 466, t.text2);
        symbol(c, "right", 447, 466, t.text2);
        symbol(c, "more", 59, 556, t.text);
        c.rrect(139, 527, 202, 58, 29, t.text);
        symbol(c, "play", 191, 556, t.bg);
        f.draw(c, 215, 565, "播放专辑", 23., t.bg, 255);
        f.draw_center(
            c,
            345,
            480,
            564,
            &format!("{} / {}", at + 1, self.album_view.len()),
            19.,
            t.text2,
            255,
        )
    }
}
