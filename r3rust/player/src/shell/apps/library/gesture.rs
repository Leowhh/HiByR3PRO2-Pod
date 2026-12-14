//! 音乐库的命中测试与点击动作：分段控件、搜索按钮、列表行、专辑网格、
//! 迷你播放条。

use crate::shell::input::InputRequest;
use crate::shell::{Rect, Shell, W};

use super::group::{Scope, Tab};
use super::{
    clear_rect, search_rect, tabs_rect, LibHit, LibraryApp, GRID_CELL_H, GRID_CELL_W, GRID_COLS,
    GRID_GAP, GRID_M, GRID_PITCH, GROUP_H, HIST_HEAD, HIST_ROW, LIST_BOTTOM, LIST_TOP, ROW_H,
};

impl LibraryApp {
    /// 头部（返回键除外）上的可点区域：搜索按钮、清除、分段控件。
    pub(super) fn hit_header(&self, x: i32, y: i32) -> Option<(LibHit, Rect)> {
        let s = search_rect();
        if s.contains(x, y) {
            return Some((LibHit::Search, s));
        }
        if (self.scope.is_some() || !self.query.is_empty()) && clear_rect().contains(x, y) {
            return Some((LibHit::Clear, clear_rect()));
        }
        // 未过滤时才显示排序按钮，避免和搜索清除按钮抢位置；
        // 搜索态（无关键字、展示最近搜索）时这个位置换成「退出」。
        if self.scope.is_none() && self.query.is_empty() {
            let r = Self::sort_rect();
            if r.contains(x, y) {
                let hit = if self.search_mode {
                    LibHit::ExitSearch
                } else {
                    LibHit::SortToggle
                };
                return Some((hit, r));
            }
        }
        let r = tabs_rect();
        if r.contains(x, y) {
            let seg = r.w / 4;
            let i = ((x - r.x) / seg).clamp(0, 3) as usize;
            let cell = Rect {
                x: r.x + seg * i as i32,
                y: r.y,
                w: seg,
                h: r.h,
            };
            return Some((LibHit::Tab(Tab::ALL[i]), cell));
        }
        None
    }

    /// 内容区（当前分类的列表或网格）上的可点区域。
    pub(super) fn hit_content(&self, x: i32, y: i32) -> Option<(LibHit, Rect)> {
        if y < LIST_TOP || y >= LIST_BOTTOM || x < 0 || x >= W || self.group_build.is_some() {
            return None;
        }
        // 最近搜索：第 0 行是「输入关键字」，其余每行右侧 64px 是删除。
        if self.history_shown() {
            let body = y - LIST_TOP + self.scroll;
            if body < HIST_HEAD {
                return None;
            }
            let i = (body - HIST_HEAD) / HIST_ROW;
            let r = self.hist_row_rect(i);
            if i == 0 {
                return Some((LibHit::HistInput, r));
            }
            let idx = (i - 1) as usize;
            if idx >= self.hist.len() {
                return None;
            }
            let del = Rect {
                x: W - 76,
                y: r.y,
                w: 64,
                h: r.h,
            };
            if del.contains(x, y) {
                return Some((LibHit::HistDel(idx), del));
            }
            return Some((LibHit::Hist(idx), r));
        }
        // 歌曲视图正在重建时，旧下标不可点击；搜索历史已在上方处理。
        if self.tab == Tab::Songs && self.search_active {
            return None;
        }
        // 右侧字母索引优先于列表行，避免点索引时误触歌曲。
        if self.index_shown() {
            let r = Self::index_rect();
            if x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h {
                let n = self.sections.len() as i32;
                let i = ((y - r.y) * n / r.h.max(1)).clamp(0, n - 1) as usize;
                return Some((LibHit::Index(self.sections[i].0), r));
            }
        }
        let local = y - LIST_TOP + self.scroll;
        match self.tab {
            Tab::Songs => {
                let head = self.header_h();
                if head > 0 && local < head {
                    let (b1, b2) = self.head_rects();
                    if b1.contains(x, y) {
                        return Some((LibHit::PlayAll, b1));
                    }
                    if b2.contains(x, y) {
                        return Some((LibHit::ShuffleAll, b2));
                    }
                    return None;
                }
                let i = (local - head) / ROW_H;
                if i < 0 || i as usize >= self.songs.len() {
                    return None;
                }
                let r = Rect {
                    x: 12,
                    y: LIST_TOP + head + i * ROW_H - self.scroll,
                    w: W - 24,
                    h: ROW_H,
                };
                Some((LibHit::Song(self.songs[i as usize]), r))
            }
            Tab::Albums => {
                if x < GRID_M {
                    return None;
                }
                let col = (x - GRID_M) / (GRID_CELL_W + GRID_GAP);
                if col >= GRID_COLS {
                    return None;
                }
                if x > GRID_M + col * (GRID_CELL_W + GRID_GAP) + GRID_CELL_W {
                    return None;
                }
                if local % GRID_PITCH > GRID_CELL_H {
                    return None;
                }
                let i = (local / GRID_PITCH) * GRID_COLS + col;
                if i < 0 || i as usize >= self.album_view.len() {
                    return None;
                }
                let r = Rect {
                    x: GRID_M + col * (GRID_CELL_W + GRID_GAP),
                    y: LIST_TOP + (local / GRID_PITCH) * GRID_PITCH - self.scroll,
                    w: GRID_CELL_W,
                    h: GRID_CELL_H,
                };
                Some((LibHit::Album(self.album_view[i as usize]), r))
            }
            Tab::Artists => {
                let i = local / GROUP_H;
                if i < 0 || i as usize >= self.artist_view.len() {
                    return None;
                }
                let r = Rect {
                    x: 12,
                    y: LIST_TOP + i * GROUP_H - self.scroll,
                    w: W - 24,
                    h: GROUP_H,
                };
                Some((LibHit::Artist(self.artist_view[i as usize]), r))
            }
            Tab::Folders => {
                let i = local / GROUP_H;
                if i < 0 || i as usize >= self.folder_view.len() {
                    return None;
                }
                let r = Rect {
                    x: 12,
                    y: LIST_TOP + i * GROUP_H - self.scroll,
                    w: W - 24,
                    h: GROUP_H,
                };
                Some((LibHit::Folder(self.folder_view[i as usize]), r))
            }
        }
    }

    fn open_search(&mut self, host: &mut Shell) {
        self.search_mode = true;
        let q = self.query.clone();
        host.request_input(
            InputRequest::new("搜索音乐库", "歌名、歌手、专辑，或拼音首字母")
                .initial(q)
                .max_len(40)
                .accept("搜索"),
        );
    }

    /// 从专辑 / 歌手 / 文件夹进入：切到「歌曲」页并按该分组过滤。
    fn focus(&mut self, tab: Tab, key: &str, name: &str) {
        // 记住进入前的滚动位置，返回列表时还原。
        if self.scope.is_none() {
            self.scope_return = Some(self.scroll);
        }
        self.scope = Some(Scope {
            tab,
            key: key.to_string(),
            name: name.to_string(),
        });
        self.tab = Tab::Songs;
        self.query.clear();
        self.search_mode = false;
        self.views_dirty = true;
        self.reset_scroll();
    }

    pub(super) fn activate(&mut self, host: &mut Shell, hit: LibHit, now: u64) {
        match hit {
            LibHit::Mini => host.open_player(now),
            LibHit::Play => host.toggle_play(),
            LibHit::Search => self.open_search(host),
            LibHit::Clear => {
                self.query.clear();
                self.scope = None;
                self.search_mode = false;
                self.views_dirty = true;
                match self.scope_return.take() {
                    Some(s) => self.scroll = s.clamp(0, self.max_scroll()),
                    None => self.reset_scroll(),
                }
            }
            LibHit::Tab(tab) => {
                // 四个分类共用同一份已过滤、已排序的歌曲下标；仅在离开
                // 搜索结果或分组详情时才需要恢复完整列表。单纯切分类若也
                // 置脏，会对 5015 首重复过滤和排序，造成近一秒的停顿。
                let needs_rebuild = self.scope.is_some() || !self.query.trim().is_empty();
                self.tab = tab;
                self.scope = None;
                self.scope_return = None;
                self.query.clear();
                self.search_mode = false;
                if needs_rebuild {
                    self.views_dirty = true;
                }
                self.reset_scroll();
            }
            LibHit::ExitSearch => {
                self.search_mode = false;
                self.query.clear();
                self.views_dirty = true;
                self.reset_scroll();
            }
            LibHit::HistInput => self.open_search(host),
            LibHit::Hist(i) => {
                if let Some(q) = self.hist.get(i).cloned() {
                    host.search_hist.retain(|h| h != &q);
                    host.search_hist.insert(0, q.clone());
                    host.persist_now();
                    self.query = q;
                    self.scope = None;
                    self.views_dirty = true;
                    self.reset_scroll();
                }
            }
            LibHit::HistDel(i) => {
                if i < host.search_hist.len() {
                    host.search_hist.remove(i);
                    host.persist_now();
                }
                if i < self.hist.len() {
                    self.hist.remove(i);
                }
                let max = self.max_scroll();
                self.scroll = self.scroll.clamp(0, max);
            }
            LibHit::Song(gi) => {
                // 把当前可见的歌曲列表作为播放队列：从专辑点进来，下一首
                // 就只在这张专辑里转；搜索结果、歌手、文件夹同理。
                host.play_row(gi, now, self.songs.clone());
            }
            LibHit::SortToggle => {
                let n = super::SORT_LABELS.len() as u8;
                host.lib_sort = (host.lib_sort + 1) % n;
                self.sort = host.lib_sort;
                self.views_dirty = true;
                self.reset_scroll();
            }
            LibHit::Index(ch) => {
                if let Some((_, at)) = self.sections.iter().find(|(c, _)| *c == ch) {
                    self.anim = None;
                    self.vel = 0;
                    self.scroll = (*at as i32) * ROW_H;
                    let max = self.max_scroll();
                    self.scroll = self.scroll.clamp(0, max);
                }
            }
            LibHit::PlayAll => {
                if let Some(&first) = self.songs.first() {
                    let q = self.songs.clone();
                    host.play_row(first, now, q);
                }
            }
            LibHit::ShuffleAll => {
                if !self.songs.is_empty() {
                    if !host.shuffle {
                        host.toggle_shuffle();
                    }
                    let q = self.songs.clone();
                    // 起点随机：用一个和列表长度互质的步进挑一首。
                    let k = (now as usize).wrapping_mul(2654435761) % q.len();
                    host.play_row(q[k], now, q);
                }
            }
            LibHit::Album(i) => {
                let (k, n) = (self.albums[i].key.clone(), self.albums[i].name.clone());
                self.focus(Tab::Albums, &k, &n);
            }
            LibHit::Artist(i) => {
                let (k, n) = (self.artists[i].key.clone(), self.artists[i].name.clone());
                self.focus(Tab::Artists, &k, &n);
            }
            LibHit::Folder(i) => {
                let (k, n) = (self.folders[i].key.clone(), self.folders[i].name.clone());
                self.focus(Tab::Folders, &k, &n);
            }
        }
    }
}
