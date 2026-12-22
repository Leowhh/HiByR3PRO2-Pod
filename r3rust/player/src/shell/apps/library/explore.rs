//! Music subpages retain their own scroll positions, without duplicating the library.
use super::*;
use crate::canvas::rgb;
use crate::motion::ScrollState;
use crate::shell::apps::{home::bold, icons::symbol};
#[path = "rack.rs"]
mod rack;
pub(super) use rack::play_button;

// 96 logical pixels of travel per album at 1.5x panel scale.
const STEP: i32 = 144;
const STAGE: std::ops::Range<i32> = 117..392;
const RAIL: std::ops::Range<i32> = 479..521;
const TRACK_WIDTH: i32 = 279;
const THUMB: i32 = 21;

fn round_record(x: i32) -> i32 {
    (x + STEP / 2).div_euclid(STEP)
}

fn gauge_left(count: usize) -> i32 {
    let chars = 2 * (count.max(1).ilog10() as i32 + 1) + 2;
    (W - TRACK_WIDTH - 18 - (chars * 104 + 5) / 10) / 2
}

const ROW: i32 = 86;
const ACTION: i32 = 76;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Page {
    Menu,
    Sort,
    Lists,
    Song(usize),
    GroupActions,
    FolderActions(usize),
    Rack,
    RackOptions,
    Picks,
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
            FolderActions(_) => &["播放全部", "随机播放", "下一首播放", "移至队尾", "加入歌单"],
            GroupActions | RackOptions => &["播放全部", "随机播放", "加入歌单"],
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
    painted_rack: i32,
    origin: i32,
    snap: Option<Release>,
    pub order: Option<usize>,
    limit: i32,
    pub(super) picks: super::picks::Picks,
    album_source: Option<Page>,
    scrub: bool,
    letter_until: Option<u64>,
    gauge_until: Option<u64>,
    fast_snap: bool,
    dealing: bool,
}
impl Browse {
    pub fn active(&self) -> bool {
        !self.stack.is_empty()
    }
    pub(super) fn on_deck(&self) -> bool {
        matches!(
            self.stack.last(),
            Some((Rack | AlbumSort | RackOptions | Picks, _))
        )
    }
    pub(super) fn mini_visible(&self) -> bool {
        matches!(self.page(), Rack | Picks | Category(_) | Tracks(..)) && !self.focus.active()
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
        self.album_source = None;
        self.stack.clear();
        self.scroll = 0
    }
    pub fn cancel(&mut self) {
        if self.scrub {
            self.rack = self.origin;
        }
        self.scrub = false;
        self.fast_snap = false;
        self.dealing = false;
        self.letter_until = None;
        self.gauge_until = None;
        self.focus = Default::default();
        self.down = None;
        self.motion.cancel();
        self.scroll = self.scroll.max(0);
        self.snap = None;
        self.rack = (self.index() as i32 * STEP).clamp(0, self.limit);
    }
    pub fn open_rack(&mut self, n: usize) {
        self.limit = n.saturating_sub(1) as i32 * STEP;
        self.rack = self.rack.clamp(0, self.limit);
        self.push(Rack)
    }
    pub(super) fn return_from_album(&mut self) {
        if let Some(source) = self.album_source.take() {
            self.push(Rack);
            if source == Picks {
                self.push(Picks);
            }
        }
    }
    fn count(&self) -> usize {
        (self.limit / STEP) as usize + 1
    }
    fn at(&self, n: i32) -> Option<usize> {
        let count = self.count() as i32;
        if count > 2 {
            Some(n.rem_euclid(count) as usize)
        } else {
            (0..count).contains(&n).then_some(n as usize)
        }
    }
    fn index(&self) -> usize {
        self.at(round_record(self.rack)).unwrap_or(0)
    }
    fn scrub_to(&mut self, x: i32) {
        let width = TRACK_WIDTH - THUMB;
        let travel = (x - gauge_left(self.count()) - THUMB / 2).clamp(0, width);
        self.rack = (travel as i64 * self.limit as i64 / width as i64) as i32;
    }
    fn settle(&mut self, n: i32, v: i32, now: u64) {
        let to = if self.count() > 2 {
            n * STEP
        } else {
            n.clamp(0, self.limit / STEP) * STEP
        };
        let distance = (to - self.rack).abs();
        let dur = 190 + distance.min(5 * STEP) * 48 / STEP;
        self.fast_snap = distance * 2 >= 3 * STEP && v.abs() * 110 >= 2 * STEP * 16;
        self.snap = (distance != 0).then(|| Release::timed(self.rack, to, v, now, dur as u64));
        if distance == 0 {
            self.rack = self.index() as i32 * STEP;
        }
    }
    // Static chrome sleeps between deadlines, even when the user holds the thumb.
    pub(super) fn wake_after(&self, now: u64) -> Option<u64> {
        self.letter_until
            .into_iter()
            .chain(self.gauge_until)
            .min()
            .map(|t| t.saturating_sub(now))
    }
    fn changed(&mut self, now: u64, fast: bool) {
        self.gauge_until = Some(now + 1200);
        if fast || self.letter_until.is_some() {
            self.letter_until = Some(now + 380);
        }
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
    fn start_deal(&mut self, view: &[usize], now: u64) {
        self.picks.deal(view, now);
        // Spin by the shorter path only if the destination is nearby.
        // A re-grab cancels the pending navigation just like an ordinary flick.
        if view.len() > 2 {
            let start = round_record(self.rack);
            if let Some(first) = self
                .picks
                .first()
                .and_then(|id| view.iter().position(|&v| v == id))
            {
                let n = view.len() as i32;
                let offset = (first as i32 - start).rem_euclid(n);
                let steps = if offset > n / 2 { offset - n } else { offset };
                if (1..=6).contains(&steps.abs()) {
                    self.dealing = true;
                    self.snap = Some(Release::timed(
                        self.rack,
                        (start + steps) * STEP,
                        0,
                        now,
                        720,
                    ));
                    return;
                }
            }
        }
        self.push(Picks);
    }
    pub fn down(&mut self, x: i32, y: i32, now: u64) {
        let rack = self.page() == Rack;
        let interrupted = self.snap.take().is_some();
        self.moved = if rack {
            interrupted && STAGE.contains(&y)
        } else {
            self.motion.animating() && y >= 120
        };
        self.fast_snap = false;
        self.dealing = false;
        self.scrub = rack
            && self.limit > 0
            && RAIL.contains(&y)
            && (gauge_left(self.count())..gauge_left(self.count()) + TRACK_WIDTH).contains(&x);
        if self.scrub || (rack && !STAGE.contains(&y)) {
            self.rack = self.index() as i32 * STEP;
        }
        self.origin = self.rack;
        if self.scrub {
            self.scrub_to(x);
        } else if rack && STAGE.contains(&y) {
            self.letter_until = None;
        }
        self.down = Some((x, y, now));
        self.scroll = self.scroll.clamp(0, self.max());
        self.motion.start(self.scroll, y);
    }
    pub fn moving(&self) -> bool {
        self.motion.animating()
            || self.snap.is_some()
            || self.focus.moving()
            || (matches!(self.stack.last(), Some((Picks, _))) && self.picks.moving())
    }
    pub fn tick(&mut self, now: u64) {
        self.motion.tick(&mut self.scroll, now);
        self.focus.tick(now);
        if self.scroll <= 10 {
            self.focus.to(false, now)
        }
        if matches!(self.stack.last(), Some((Picks, _))) {
            self.picks.tick(now);
        }
        if self.letter_until.is_some_and(|end| now >= end) {
            self.letter_until = None;
        }
        if self.gauge_until.is_some_and(|end| now >= end) {
            self.gauge_until = None;
        }
        if let Some(a) = self.snap {
            let old = self.index();
            self.rack = a.value(now);
            if old != self.index() {
                self.changed(now, self.fast_snap);
            }
            if a.done(now) {
                self.rack = self.index() as i32 * STEP;
                self.snap = None;
                if self.dealing {
                    self.push(Picks);
                    self.picks.begin(now);
                }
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
        let Some((x0, y0, start)) = b.down else {
            return;
        };
        b.moved |= (x - x0).abs().max((y - y0).abs()) > 9;
        match b.page() {
            Rack if b.scrub => b.scrub_to(x),
            Rack if STAGE.contains(&y0) && b.moved => {
                let old = b.index();
                let at = b.origin + x0 - x;
                b.rack = if b.count() > 2 {
                    at
                } else {
                    let edge = at.clamp(0, b.limit);
                    edge + (((at - edge) as f32 / STEP as f32).tanh() * (0.26 * STEP as f32)) as i32
                };
                let distance = (b.rack - b.origin).unsigned_abs() as u64;
                if old != b.index() {
                    b.changed(
                        now,
                        distance * 2 > 3 * STEP as u64
                            && now.saturating_sub(start) * (STEP as u64) < distance * 140,
                    );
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
        if page == Rack && (moved || b.scrub) {
            if b.scrub {
                b.scrub_to(x);
                b.scrub = false;
                b.changed(now, true);
                b.settle(round_record(b.rack), 0, now);
            } else if STAGE.contains(&y0) {
                let v = if (x - x0).abs() > 9 { -h.gvx } else { 0 };
                let extra = (v * 110 / 16).clamp(-5 * STEP, 5 * STEP);
                b.settle(round_record(b.rack + extra), v, now);
            }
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
                FolderActions(i) => {
                    b.close();
                    self.folder_action(h, i, row, now)
                }
                RackOptions => {
                    b.pop();
                    if let Some(&id) = self.album_view.get(b.index()) {
                        self.rack_action(h, id, row, now);
                    }
                }
                GroupActions => {
                    b.close();
                    match row {
                        0 => self.activate(h, LibHit::PlayAll, now),
                        1 => self.activate(h, LibHit::ShuffleAll, now),
                        _ => self.lists.add_many(h, &self.songs),
                    }
                }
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
                                self.focus(tab, &t.album_id(), t.album_label())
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
        if !b.focus.active() && y < STAGE.start {
            if x < 87 {
                b.pop()
            } else if x > 396 && page == Rack {
                b.push(AlbumSort)
            } else if page == Picks {
                self.tap_picks(h, x, y, now)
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
            Rack => self.tap_rack(h, x, y, now, now.saturating_sub(start) >= 500),
            Picks => self.tap_picks(h, x, y, now),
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
        // A tag-only rescan can change group order without replacing Tracks.
        // A detail row from the previous ordering cannot be reused.
        if let Category(k) | Tracks(k, _) = self.browse.page() {
            if self.browse.tags.stale(h) {
                if matches!(self.browse.page(), Tracks(..)) {
                    self.browse.pop();
                }
                self.browse.tags.start(h, k);
            }
        }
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
            RackOptions => self
                .album_view
                .get(self.browse.index())
                .map_or("专辑选项", |&id| self.albums[id].name.as_str()),
            Picks => "随心听",
            Lists => "歌单",
            FolderActions(i) => self.tree.rows.get(i).map_or("文件夹", |g| g.name.as_str()),
            GroupActions => self.scope.as_ref().map_or("更多", |s| s.name.as_str()),
            Song(i) => h.tracks.get(i).map_or("歌曲", |t| t.title.as_str()),
            Rack => "唱片架",
            Category(k) => tags::FACETS[k],
            Tracks(k, j) => self.browse.tags.get(k).get(j).map_or("", |g| g.0.as_str()),
        };
        let title = f.ellipsize(title, 30., 326);
        let top = page.top();
        if !page.labels().is_empty() {
            if matches!(page, AlbumSort | RackOptions) {
                self.draw_deck(h, c, f, false)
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
                    FolderActions(_) => ["play", "shuffle", "next", "queue", "plus"][n],
                    GroupActions | RackOptions => ["play", "shuffle", "plus"][n],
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
        if matches!(page, Rack | Picks) {
            self.draw_deck(h, c, f, page == Picks);
            return;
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
                            let msg = if self.browse.tags.pending() {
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
    fn request_sleeves(&mut self) {
        use std::fmt::Write;
        let b = &self.browse;
        let at = round_record(b.rack);
        let travel = b.snap.map_or_else(
            || {
                if b.down.is_some() {
                    b.rack - b.painted_rack
                } else {
                    0
                }
            },
            |a| a.to - b.rack,
        );
        let fast = travel.abs() >= if b.snap.is_some() { STEP } else { 18 };
        let dir = if travel < 0 { -1 } else { 1 };
        self.browse.painted_rack = self.browse.rack;
        let mut plan = ArtPlan::default();
        let mut ids = [0; ART_WINDOW];
        let mut key = std::mem::take(&mut self.draw_key);
        let mut add = |i: i32, hint| {
            let Some(&id) = self.browse.at(i).and_then(|pos| self.album_view.get(pos)) else {
                return;
            };
            key.clear();
            let _ = write!(&mut key, "{GRID_COVER}\0{}", self.albums[id].key);
            if let Some(rank) = plan.add(&key, hint) {
                ids[rank] = id;
            }
        };
        add(at, false);
        add(at + dir, false);
        if fast {
            // A fast release can travel five records. Probe the actual
            // landing slot before spending time on the receding side.
            if let Some(a) = self.browse.snap {
                let landing = round_record(a.to);
                if (landing - at).abs() > 2 {
                    add(landing, true);
                }
            }
            add(at + 2 * dir, false);
            add(at - dir, false);
            for n in 3..=5 {
                add(at + n * dir, true);
            }
        } else {
            add(at - dir, false);
            for n in [2, -2, 3, -3] {
                add(at + n * dir, false);
            }
            // While settled, both directions are plausible. These slots
            // are cheap TF-only reads, never speculative source decodes.
            add(at + 4 * dir, true);
            add(at - 4 * dir, true);
        }
        if self.publish_plan(plan) {
            let mut path = std::mem::take(&mut self.draw_sample);
            for (i, &id) in ids[..plan.len].iter().enumerate() {
                if self.covers.borrow().art_inflight >= ART_INFLIGHT {
                    break;
                }
                let hash = plan.keys[i];
                if self.covers.borrow().art_pending.contains(&hash) {
                    continue;
                }
                let g = &self.albums[id];
                key.clear();
                let _ = write!(&mut key, "{GRID_COVER}\0{}", g.key);
                if !self.art_contains(&key) {
                    path.clear();
                    path.push_str(&g.sample);
                    self.queue_art(&key, &path, GRID_COVER, Some((&plan, i)));
                }
            }
            self.draw_sample = path;
        }
        self.draw_key = key;
    }
}
pub(super) fn open_rack_album(app: &mut LibraryApp, h: &mut Shell, id: usize, now: u64) {
    let source = app.browse.page();
    app.browse.close();
    app.browse.album_source = Some(source);
    app.activate(h, LibHit::Album(id), now);
}

#[cfg(test)]
mod rack_tests {
    use super::*;

    #[test]
    fn focus_first_reverse_and_retry_prefetch_misses_only_when_visible() {
        let mut h = Shell::new();
        h.tracks = Arc::new(
            (0..24)
                .map(|i| {
                    let mut t = crate::shell::Track::from_path(&format!("/music/{i}/song.flac"));
                    t.album = format!("Disc{i}").into();
                    t
                })
                .collect(),
        );
        let mut a = LibraryApp::new();
        a.tab = Tab::Albums;
        a.sync(&h);
        assert_eq!(a.album_view.len(), 24);
        a.browse.open_rack(24);
        let (req, jobs) = crate::ui_sync::channel(ART_INFLIGHT);
        let (results, rx) = crate::ui_sync::channel(ART_INFLIGHT);
        a.covers.borrow_mut().art_req = req;
        a.covers.borrow_mut().art_rx = rx;
        a.covers.borrow_mut().art_requests_enabled = true;
        a.browse.rack = 10 * STEP;
        a.browse.settle(15, 80, 0);
        a.request_sleeves();
        let forward = jobs.try_iter().collect::<Vec<_>>();
        assert_eq!(forward.len(), ART_INFLIGHT);
        for (job, i) in forward.iter().zip([10usize, 11, 15, 12, 9, 13]) {
            assert_eq!(job.request.2, a.albums[a.album_view[i]].sample);
            assert_eq!(job.request.3, 208);
        }
        let plan = a.covers.borrow().art_priority.lock().unwrap().plan.unwrap();
        assert_eq!(plan.rank(&forward[2]), Some(2));
        assert_eq!(&plan.hints[..6], &[false, false, true, false, false, true]);
        for (pos, job) in forward.iter().enumerate() {
            let (epoch, key, path, _) = job.request.clone();
            let miss = plan.hints[pos].then(Vec::new);
            results.send((epoch, key, path, miss)).unwrap();
        }
        assert!(a.poll_art() && !a.art_contains(&forward[2].request.1));
        a.request_sleeves();
        let (epoch, key, path, _) = jobs.try_recv().unwrap().request;
        assert_eq!(path, a.albums[a.album_view[14]].sample);
        results.send((epoch, key, path, Some(Vec::new()))).unwrap();
        a.poll_art();
        a.request_sleeves();
        assert!(jobs.try_recv().is_err());
        a.browse.settle(5, -80, 10);
        a.request_sleeves();
        let reverse = a.covers.borrow().art_priority.lock().unwrap().plan.unwrap();
        assert_eq!(reverse.rank(&forward[2]), None);
        assert_eq!(reverse.rank(&forward[4]), Some(1));
        let old = jobs.try_iter().map(|job| job.request).collect::<Vec<_>>();
        assert!(!old.is_empty());
        a.leave_art_window();
        let window = *a.covers.borrow().art_priority.lock().unwrap();
        assert!(window.plan.is_none() && old.iter().all(|job| job.0 < window.retired_before));
        assert_eq!(a.covers.borrow().art_inflight, old.len());
        assert!(a.covers.borrow().art_pending.is_empty());
        for (epoch, key, path, _) in old {
            results.send((epoch, key, path, Some(Vec::new()))).unwrap();
        }
        assert!(a.poll_art() && a.covers.borrow().art_inflight == 0);
        a.browse.cancel();
        a.browse.rack = 15 * STEP;
        a.request_sleeves();
        assert_eq!(jobs.try_recv().unwrap().request.1, forward[2].request.1);
    }

    #[test]
    fn flick_spans_multiple_albums_and_regrab_catches_the_painted_sleeve() {
        let mut h = Shell::new();
        let mut a = LibraryApp::new();
        a.browse.open_rack(14);
        a.browse.down(300, 260, 0);
        a.move_explore(220, 260, 40);
        h.gvx = -48;
        a.up_explore(&mut h, 220, 260, 42);
        assert_eq!(a.browse.snap.unwrap().to, 3 * STEP);
        a.browse.tick(146);
        let pos = a.browse.rack;
        assert!((81..3 * STEP).contains(&pos));
        a.browse.down(200, 250, 147);
        a.browse.tick(480);
        assert_eq!(a.browse.rack, pos);
        h.gvx = 0;
        a.up_explore(&mut h, 200, 250, 485);
        a.browse.tick(1100);
        assert_eq!(a.browse.rack, ((pos + STEP / 2) / STEP) * STEP);
        assert!(a.browse.active() && !a.browse.moving());
        a.browse.down(200, 250, 1110);
        a.move_explore(225, 250, 1280);
        h.gvx = 3;
        a.up_explore(&mut h, 225, 250, 1290);
        a.browse.tick(1800);
        assert_eq!(a.browse.rack, ((pos + STEP / 2) / STEP) * STEP);
    }

    #[test]
    fn gauge_keeps_fractional_pose_while_held_then_snaps_or_restores() {
        let mut h = Shell::new();
        let mut a = LibraryApp::new();
        a.browse.open_rack(11);
        let left = gauge_left(11) + THUMB / 2;
        a.browse.down(left, 500, 0);
        a.move_explore(left + 90, 500, 10);
        assert!(a.browse.scrub);
        assert_eq!(a.browse.index(), 3);
        assert_ne!(a.browse.rack % STEP, 0);
        a.browse.tick(1500);
        assert!(a.browse.scrub && !a.browse.moving());
        a.move_explore(left + 55, 500, 1600);
        assert_eq!(a.browse.index(), 2);
        a.up_explore(&mut h, left + 55, 500, 1610);
        assert!(!a.browse.scrub);
        assert_eq!(a.browse.wake_after(1610), Some(380));
        a.browse.tick(2020);
        assert_eq!(a.browse.rack, 2 * STEP);
        assert_eq!(a.browse.wake_after(2020), Some(790));
        a.browse.down(left + 210, 500, 2500);
        a.browse.cancel();
        assert_eq!(a.browse.rack, 2 * STEP);
        assert!(a.browse.wake_after(2500).is_none());
        a.browse.down(left + 258, 500, 2510);
        a.up_explore(&mut h, left + 258, 500, 2600);
        assert_eq!(a.browse.index(), 10);
    }

    #[test]
    fn cyclic_shelf_crosses_zero_while_one_and_two_records_only_rebound() {
        let mut b = Browse::default();
        for n in [1, 2, 3, 12] {
            b.close();
            b.open_rack(n);
            b.rack = 0;
            b.settle(-1, 0, 100);
            b.tick(500);
            assert_eq!(b.index(), if n <= 2 { 0 } else { n - 1 });
            b.settle(n as i32, 0, 600);
            b.tick(1400);
            assert_eq!(b.index(), usize::from(n == 2));
            assert!(!b.moving());
        }
    }
}
