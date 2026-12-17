//! 音乐库的命中测试与点击动作：分段控件、搜索按钮、列表行、专辑网格、
//! 迷你播放条。

use crate::shell::input::InputRequest;
use crate::shell::{Rect, Shell, W};

use super::group::{Scope, Tab};
use super::{
    clear_rect, search_rect, tabs_rect, LibHit, LibraryApp, GRID_CELL_H, GRID_CELL_W, GRID_COLS,
    GRID_GAP, GRID_M, GRID_PITCH, GROUP_H, HIST_HEAD, HIST_ROW, LIST_TOP, ROW_H,
};

impl LibraryApp {
    /// 头部（返回键除外）上的可点区域：搜索按钮、清除、分段控件。
    pub(super) fn hit_header(&self, x: i32, y: i32) -> Option<(LibHit, Rect)> {
        if self.in_detail(){
            return ((44..118).contains(&y)&&x>=342).then_some((if x<410{LibHit::Search}else{LibHit::ScopeMenu},Rect{x:if x<410{342}else{410},y:44,w:68,h:74}))
        }
        let albums=self.tab==Tab::Albums&&self.scope.is_none()&&self.query.is_empty()&&!self.search_mode;
        if albums && (216..279).contains(&x)&&(44..115).contains(&y){
            return Some((LibHit::Favorites,Rect{x:216,y:44,w:63,h:71}))
        }
        let heart = Rect {
            x: if albums{279}else{270},
            y: 44,
            w: 68,
            h: 71,
        };
        if heart.contains(x, y) {
            return Some((if albums{LibHit::Rack}else{LibHit::Favorites}, heart));
        }
        if (super::TAB_Y + super::TAB_H..LIST_TOP).contains(&y)
            && self.tab == Tab::Songs
            && !self.history_shown()
            && self.scope.is_none()
            && !self.songs.is_empty()
            && !self.search_active
            && self.group_build.is_none()
        {
            if x < 270 {
                return Some((
                    LibHit::PlayAll,
                    Rect {
                        x: 0,
                        y: super::TAB_Y + super::TAB_H,
                        w: 270,
                        h: LIST_TOP - super::TAB_Y - super::TAB_H,
                    },
                ));
            }
            if x > 307 {
                return Some((
                    LibHit::ShuffleAll,
                    Rect {
                        x: 308,
                        y: super::TAB_Y + super::TAB_H,
                        w: 172,
                        h: LIST_TOP - super::TAB_Y - super::TAB_H,
                    },
                ));
            }
        }
        if self.tab==Tab::Folders && !self.tree.parents.is_empty() && !self.search_mode && (184..LIST_TOP).contains(&y){
            return Some((LibHit::ParentDir,Rect{x:0,y:184,w:W,h:LIST_TOP-184}))
        }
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
                } else if albums{LibHit::AlbumList}else if self.tab==Tab::Folders{LibHit::Rescan}else {
                    LibHit::SortToggle
                };
                return Some((hit, r));
            }
        }
        let r = tabs_rect();
        if r.contains(x, y) {
            let seg = r.w / 5;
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
        let top=self.list_top();
        if y < self.view_top() || y >= self.view_bottom() || x < 0 || x >= W || self.group_build.is_some() {
            return None;
        }
        // 最近搜索：第 0 行是「输入关键字」，其余每行右侧 64px 是删除。
        if self.history_shown() {
            let body = y - top + self.scroll;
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
            let r = self.index_rect();
            if x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h {
                let n = self.index_sections().len() as i32;
                let i = ((y - r.y) * n / r.h.max(1)).clamp(0, n - 1) as usize;
                return Some((LibHit::Index(self.index_sections()[i].0), r));
            }
        }
        let local = y - top + self.scroll;
        if local<0{return None}
        if self.in_detail(){return self.detail_hit(x,y,local)}
        match self.tab {
            Tab::Albums if self.browse.album_list=>{
                let i=local/GROUP_H;
                Some((LibHit::Album(*self.album_view.get(i as usize)?),Rect{x:0,y:top+i*GROUP_H-self.scroll,w:W,h:GROUP_H}))
            }
            Tab::Songs => {
                let i = local / ROW_H;
                if i < 0 || i as usize >= self.songs.len() {
                    return None;
                }
                let r = Rect {
                    x: 12,
                    y: top + i * ROW_H - self.scroll,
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
                    y: top + (local / GRID_PITCH) * GRID_PITCH - self.scroll,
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
                    y: top + i * GROUP_H - self.scroll,
                    w: W - 24,
                    h: GROUP_H,
                };
                Some((LibHit::Artist(self.artist_view[i as usize]), r))
            }
            Tab::Folders => {
                let i = local / GROUP_H;
                if i as usize >= self.tree.rows.len() {
                    return self.direct_hit(x,y,local-self.tree.rows.len() as i32*GROUP_H);
                }
                let r = Rect {
                    x: 12,
                    y: top + i * GROUP_H - self.scroll,
                    w: W - 24,
                    h: GROUP_H,
                };
                Some((LibHit::Folder(i as usize), r))
            }
        }
    }

    fn open_search(&mut self, host: &mut Shell) {
        self.search_mode = true;
        let q = self.query.clone();
        host.request_input(
            InputRequest::new(super::SEARCH_TITLE, super::SEARCH_HINT)
                .initial(q)
                .max_len(40)
                .accept("搜索"),
        );
    }

    /// 从专辑 / 歌手 / 文件夹进入：切到「歌曲」页并按该分组过滤。
    pub(super) fn focus(&mut self, tab: Tab, key: &str, name: &str) {
        // 记住进入前的滚动位置，返回列表时还原。
        if self.scope.is_none() {
            self.scope_return = Some(self.scroll);
        }
        self.detail=Default::default();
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

    fn queue_for_scope(&self, h: &Shell) -> Vec<usize> {
        if self.tab==Tab::Folders{
            let mut out=self.tree.direct().to_vec();
            if h.prefs.get("folderSkip")==1 {
                if let Some(pos)=self.tree.order.iter().position(|p|Some(p)==self.tree.path.as_ref()){
                    for path in &self.tree.order[pos+1..]{out.extend_from_slice(&self.tree.tracks[path])}
                }
            }
            return out
        }
        let mut out = self.songs.clone();
        let Some(sc) = &self.scope else { return out };
        let groups = match sc.tab {
            Tab::Albums if h.prefs.get("albumSkip") == 1 => &self.albums,
            Tab::Folders if h.prefs.get("folderSkip") == 1 => &self.folders,
            _ => return out,
        };
        let Some(pos) = groups.iter().position(|g| g.key == sc.key) else {
            return out;
        };
        let mut paths = std::collections::BTreeMap::new();
        for (i, t) in h.tracks.iter().enumerate() {
            paths
                .entry(if sc.tab==Tab::Albums{t.album_id()}else{super::group::dir_of(&t.path)})
                .or_insert_with(Vec::new)
                .push(i);
        }
        for g in groups.iter().skip(pos + 1) {
            if let Some(ids) = paths.get_mut(g.key.as_str()) {
                if sc.tab==Tab::Albums{super::group::album_order(ids,&h.tracks)}
                out.extend_from_slice(ids)
            }
        }
        out
    }

    pub(super) fn activate(&mut self, host: &mut Shell, hit: LibHit, now: u64) {
        match hit {
            LibHit::More(i)=>self.browse.push(super::MusicPage::Song(i)),
            LibHit::ScopeMenu=>if !self.songs.is_empty(){self.browse.push(super::MusicPage::GroupActions)},
            LibHit::Child(i)=>self.open_child(host,i),
            LibHit::ArtistTab(songs)=>{self.detail.songs=songs;self.reset_scroll()},
            LibHit::Mini => host.open_player(now),
            LibHit::Next => host.next_track(),
            LibHit::Favorites => {
                host.open_player(now);
                host.with_app(crate::shell::Route::NowPlaying, |a, h| {
                    a.shortcut(h, 15, now)
                });
            }
            LibHit::Play => host.toggle_play(),
            LibHit::Search => {if self.in_detail(){self.detail.search=self.scope.take().map(|s|(s,self.scroll));self.views_dirty=true;self.reset_scroll()}self.open_search(host)},
            LibHit::Clear => if self.detail.search.is_some(){self.detail_back(host);}else{self.leave_filter()},
            LibHit::Tab(tab) => {
                // 四个分类共用同一份已过滤、已排序的歌曲下标；仅在离开
                // 搜索结果或分组详情时才需要恢复完整列表。单纯切分类若也
                // 置脏，会对 5015 首重复过滤和排序，造成近一秒的停顿。
                let needs_rebuild = self.scope.is_some() || !self.query.trim().is_empty();
                if self.tab==Tab::Folders && !self.query.is_empty(){self.tree=Default::default()}
                self.tree.target=None;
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
                host.play_row(gi, now, self.queue_for_scope(host));
            }
            LibHit::SortToggle => self.browse.push(super::MusicPage::Menu),
            LibHit::Rack => {
                if !self.album_view.is_empty() && self.group_build.is_none(){
                    self.browse.open_rack(self.album_view.len());
                }else{host.show_toast("暂无可浏览的专辑".into())}
            }
            LibHit::AlbumList => {
                self.browse.album_list=!self.browse.album_list;
                self.chrome_key=super::ChromeKey::empty();
                self.reset_scroll();
            }
            LibHit::Rescan => {
                if host.scanning {host.show_toast("曲库正在更新".into());return}
                host.request_scan(Vec::new(),false);
                host.show_toast("正在重新扫描曲库".into());
            }
            LibHit::Index(ch) => {
                if let Some(&(_, at)) = self.index_sections().iter().find(|(c, _)| *c == ch) {
                    self.anim = None;
                    self.vel = 0;
                    self.scroll = (at as i32) * self.index_row()+self.list_top()-self.view_top();
                    let max = self.max_scroll();
                    self.scroll = self.scroll.clamp(0, max);
                }
            }
            LibHit::PlayAll => {
                let q=self.queue_for_scope(host);if let Some(&first) = q.first() {
                    if host.shuffle {
                        host.toggle_shuffle();
                    }
                    host.play_row(first, now, q);
                }
            }
            LibHit::ShuffleAll => {
                let q=self.queue_for_scope(host);if !q.is_empty() {
                    if !host.shuffle {
                        host.toggle_shuffle();
                    }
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
            LibHit::ParentDir=>{self.parent_dir();}
            LibHit::Folder(i) => self.open_dir(i),
        }
    }
}
