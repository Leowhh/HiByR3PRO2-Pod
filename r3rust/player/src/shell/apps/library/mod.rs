//! 音乐库：大标题 + 搜索按钮 + 四个分类（歌曲 / 专辑 / 歌手 / 文件夹）和
//! 底部迷你播放条。
//!
//! 文件划分：
//! - `mod.rs`     App 状态、分组与过滤缓存、滚动惯性、`App` 实现
//! - `group.rs`   专辑 / 歌手 / 文件夹的分组与关键字匹配
//! - `gesture.rs` 命中测试与点击动作
//! - `draw.rs`    页头、分段控件、四个视图、迷你播放条

mod draw;
mod gesture;
mod group;

use crate::canvas::Canvas;
use crate::font::Text;
use crate::motion::{ease_out, fling_dist, fling_dur, Tween, FLING_CAP};
use crate::shell::app::App;
use crate::shell::{gen_art, palette_for, Rect, Route, Shell, H, W};

use group::{add_group, album_of, artist_of, dir_of, pick, Group, Scope, Tab};

const TAB_Y: i32 = 148;
const TAB_H: i32 = 46;
const LIST_TOP: i32 = 206;

const ROW_H: i32 = 88;
const ROW_THUMB: i32 = 60;

const GROUP_H: i32 = 84;

const GRID_M: i32 = 16;
const GRID_GAP: i32 = 10;
const GRID_COLS: i32 = 3;
const GRID_CELL_W: i32 = (W - 2 * GRID_M - 2 * GRID_GAP) / GRID_COLS;
const GRID_COVER: i32 = GRID_CELL_W - 12;
const GRID_CELL_H: i32 = GRID_COVER + 52;
const GRID_PITCH: i32 = GRID_CELL_H + 14;

const MINI_H: i32 = 88;
const MINI_Y: i32 = H - 120;
const LIST_BOTTOM: i32 = MINI_Y - 12;

/// 专辑/歌手详情头部高度（大封面 + 标题 + 播放全部按钮）。
const HEAD_H: i32 = 240;
/// 头部封面边长。
const HEAD_COVER: i32 = 150;
/// 头部按钮尺寸（播放全部 / 随机播放）。
const HEAD_BTN_W: i32 = 120;
const HEAD_BTN_H: i32 = 44;
/// 排序方式（点击循环切换）。
pub(super) const SORT_LABELS: [&str; 4] = ["文件名", "标题", "艺术家", "专辑"];
/// 字母索引条宽度。
const INDEX_W: i32 = 26;
/// 最近搜索列表：标题行高度与每行高度。
const HIST_HEAD: i32 = 48;
pub(super) const HIST_ROW: i32 = 64;

/// 缩略封面缓存条数上限（按尺寸分开存，每项约 size² × 2 字节）。
const THUMB_CAP: usize = 24;

pub struct LibraryApp {
    tab: Tab,
    query: String,
    scope: Option<Scope>,
    scroll: i32,
    vel: i32,
    anim: Option<Tween>,
    /// 惯性采样：拖动开始时刻、累计位移、末速度、末段加速度（px/16ms）。
    drag_start: u64,
    drag_dist: i32,
    last_v: i32,
    last_acc: i32,
    pressed: Option<(LibHit, Rect, u64)>,
    drag: LibDrag,
    /// 曲目列表变了：需要重新分组。
    groups_dirty: bool,
    /// 关键字或筛选条件变了：需要重算四个视图。
    views_dirty: bool,
    albums: Vec<Group>,
    artists: Vec<Group>,
    folders: Vec<Group>,
    /// 各视图里要展示的曲目（全局索引）或分组索引。
    songs: Vec<usize>,
    album_view: Vec<usize>,
    artist_view: Vec<usize>,
    folder_view: Vec<usize>,
    thumbs: Vec<(String, i32, Vec<u16>)>,
    /// 专辑封面缩略图（内嵌封面，后台线程读），键见 `art_key`。
    art: std::collections::HashMap<String, Option<Vec<u16>>>,
    /// 已经发过请求、还没回来的封面键。
    art_pending: std::collections::HashSet<String>,
    /// 后台封面请求：(缓存键, 曲目路径, 目标边长)。
    art_req: std::sync::mpsc::Sender<(String, String, usize)>,
    art_rx: std::sync::mpsc::Receiver<(String, Option<Vec<u16>>)>,
    /// 歌曲行排版好的文字（标题、`歌手 · 专辑`），按曲目下标懒填充。
    /// 省略号和宽度测量每帧重算一遍在单核上要花掉好几毫秒。
    row_text: Vec<Option<(String, String)>>,
    /// 页头 / 分段控件 / 迷你条这些不随滚动变化的部分，整屏缓存成一张图，
    /// 每帧只做一次 blit，避免重复排版文字和画圆角。
    chrome: Vec<u16>,
    chrome_key: ChromeKey,
    /// 上一帧画列表时的滚动偏移，用来判断「正在滚动」以限流字形栅格化。
    drawn_scroll: i32,
    /// 歌手名是否已经注册进拼音词库（曲库加载完只注册一次）。
    words_registered: bool,
    /// 进入详情前的滚动位置；返回时恢复，避免用户回到列表顶部。
    scope_return: Option<i32>,
    /// 当前排序方式，与 Shell 的 `lib_sort` 同步（便于持久化）。
    sort: u8,
    /// 字母索引：(首字母, 该字母第一条在 songs 中的位置)。
    sections: Vec<(char, usize)>,
    /// 搜索态：关键字为空时展示最近搜索，而不是全量列表。
    search_mode: bool,
    /// 最近搜索的本地镜像（绘制和命中测试每帧都要用）。
    hist: Vec<String>,
    /// 曲目拼音索引缓存（标题 / 歌手 / 专辑三个字段各一份）。按需生成，
    /// 曲库变化时清空。
    py_keys: Vec<Option<PyKey>>,
}

/// 一条曲目的拼音索引：首字母位图用于简拼命中，全拼串作为补充。
struct PyKey {
    ini: [Vec<u32>; 3],
    full: [String; 3],
}

impl PyKey {
    fn build(tr: &crate::shell::Track) -> PyKey {
        let album = group::album_of(&tr.path);
        let fields = [tr.title.as_str(), tr.artist.as_str(), album.as_str()];
        let mut ini = [Vec::new(), Vec::new(), Vec::new()];
        let mut full = [String::new(), String::new(), String::new()];
        for (i, f) in fields.iter().enumerate() {
            ini[i] = group::py_masks(f);
            full[i] = group::full_pinyin(f);
        }
        PyKey { ini, full }
    }

    /// 命中规则：
    /// - 三个字段都做全拼包含匹配；
    /// - 首字母前缀只对歌手、专辑生效。标题里汉字多，多音字表又允许一字
    ///   多读音，长标题很容易凑出一串首字母（`第57次取消发送` 会被 `dzq`
    ///   命中），只用在名字类字段上噪音小得多。
    fn hit(&self, q: &str) -> bool {
        self.full.iter().any(|f| f.contains(q))
            || (1..3).any(|i| group::masks_prefix(&self.ini[i], q))
    }
}

/// 缓存图的失效依据：这些字段任何一个变了才需要重画整屏。
#[derive(PartialEq)]
struct ChromeKey {
    dark: bool,
    tab: Tab,
    query: String,
    scope: Option<String>,
    tracks: usize,
    albums: usize,
    scanning: bool,
    card_ok: bool,
    loaded: bool,
    playing: bool,
    title: String,
    art: bool,
    /// 排序标签画在页头，变了要重画缓存图。
    sort: u8,
    /// 搜索态会改页头第二行文案与右侧按钮。
    search_mode: bool,
    hist: usize,
}

impl ChromeKey {
    /// 和真实状态必然不同，保证第一帧一定会画缓存图。
    fn empty() -> ChromeKey {
        ChromeKey {
            dark: false,
            tab: Tab::Songs,
            query: String::new(),
            scope: None,
            tracks: usize::MAX,
            albums: usize::MAX,
            scanning: false,
            card_ok: false,
            loaded: false,
            playing: false,
            title: String::new(),
            art: false,
            sort: u8::MAX,
            search_mode: false,
            hist: usize::MAX,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum LibHit {
    Mini,
    Play,
    Search,
    Clear,
    Tab(Tab),
    /// 歌曲行的全局索引。
    Song(usize),
    Album(usize),
    Artist(usize),
    /// 详情头部：播放全部 / 随机播放。
    PlayAll,
    ShuffleAll,
    /// 切换排序方式。
    SortToggle,
    /// 字母索引跳转。
    Index(char),
    /// 最近搜索：打开输入框 / 选中某条 / 删除某条 / 退出搜索态。
    HistInput,
    Hist(usize),
    HistDel(usize),
    ExitSearch,
    Folder(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum LibDrag {
    None,
    Pending { x0: i32, y0: i32 },
    List {
        y0: i32,
        scroll0: i32,
        last_y: i32,
        last_t: u64,
        moved: bool,
    },
}

fn mini_rect() -> Rect {
    Rect {
        x: 16,
        y: MINI_Y,
        w: W - 32,
        h: MINI_H,
    }
}

fn tabs_rect() -> Rect {
    Rect {
        x: 16,
        y: TAB_Y,
        w: W - 32,
        h: TAB_H,
    }
}

fn search_rect() -> Rect {
    Rect {
        x: W - 80,
        y: 58,
        w: 56,
        h: 56,
    }
}

fn clear_rect() -> Rect {
    Rect {
        x: W - 54,
        y: 110,
        w: 40,
        h: 44,
    }
}

/// 排序键：ASCII 字母原样（转小写），汉字取拼音首字母，其余归 '#'。
fn sort_key_of(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars().take(32) {
        out.push(
            crate::shell::input::pinyin_initial(ch).to_ascii_lowercase(),
        );
    }
    out
}

/// 曲目在指定排序方式下的排序键。排序和字母分组必须用同一个键，
/// 否则分组字母在列表里不连续，索引条会碎成几十段。
fn track_key(tr: &crate::shell::Track, sort: u8) -> String {
    match sort {
        2 => sort_key_of(&tr.artist),
        3 => sort_key_of(&group::album_of(&tr.path)),
        _ => sort_key_of(&tr.title),
    }
}

/// 某个曲目在当前排序下的分组字母。
fn section_key(tr: &crate::shell::Track, sort: u8) -> char {
    track_key(tr, sort)
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('#')
}

/// 按当前排序方式重排曲目下标。文件名排序保留曲库原始顺序（按目录），
/// 这样“文件夹习惯”的用户看到的还是熟悉的排列。
fn sort_songs(list: &mut [usize], tracks: &[crate::shell::Track], sort: u8) {
    if sort == 0 {
        return;
    }
    list.sort_by(|&a, &b| {
        let (ta, tb) = (&tracks[a], &tracks[b]);
        track_key(ta, sort)
            .cmp(&track_key(tb, sort))
            // 主键相同时按次级键稳定排列，避免同组内顺序随机。
            .then_with(|| match sort {
                2 => track_key(ta, 1).cmp(&track_key(tb, 1)),
                3 => ta.start_ms.cmp(&tb.start_ms),
                _ => ta.path.cmp(&tb.path),
            })
    });
}

impl LibraryApp {
    pub fn new() -> LibraryApp {
        // 封面读取和 JPEG 解码都很吃单核，放到低优先级后台线程里做，
        // 每张按专辑去重，只在列表真的显示到它时才请求。
        let (art_req, req_rx) = std::sync::mpsc::channel::<(String, String, usize)>();
        let (res_tx, art_rx) = std::sync::mpsc::channel::<(String, Option<Vec<u16>>)>();
        std::thread::spawn(move || {
            unsafe {
                let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            }
            while let Ok((key, path, size)) = req_rx.recv() {
                // 损坏或异常的封面数据不能让解码线程整个死掉，否则之后再也不会加载。
                let px = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::cover::load(&path, size).map(|c| c.px)
                }))
                .ok()
                .flatten();
                if res_tx.send((key, px)).is_err() {
                    break;
                }
            }
        });
        LibraryApp {
            tab: Tab::Songs,
            query: String::new(),
            scope: None,
            scroll: 0,
            vel: 0,
            anim: None,
            drag_start: 0,
            drag_dist: 0,
            last_v: 0,
            last_acc: 0,
            pressed: None,
            drag: LibDrag::None,
            groups_dirty: true,
            views_dirty: true,
            albums: Vec::new(),
            artists: Vec::new(),
            folders: Vec::new(),
            songs: Vec::new(),
            album_view: Vec::new(),
            artist_view: Vec::new(),
            folder_view: Vec::new(),
            thumbs: Vec::new(),
            row_text: Vec::new(),
            chrome: Vec::new(),
            chrome_key: ChromeKey::empty(),
            drawn_scroll: 0,
            words_registered: false,
            scope_return: None,
            sort: 0,
            sections: Vec::new(),
            search_mode: false,
            hist: Vec::new(),
            py_keys: Vec::new(),
            art: std::collections::HashMap::new(),
            art_pending: std::collections::HashSet::new(),
            art_req,
            art_rx,
        }
    }

    // ---- 数据 -------------------------------------------------------------

    fn build_groups(&mut self, host: &Shell) {
        self.albums.clear();
        self.artists.clear();
        self.folders.clear();
        for tr in host.tracks.iter() {
            let dir = dir_of(&tr.path);
            let album = album_of(&tr.path);
            let artist = artist_of(tr).to_string();
            let folder = {
                let n = crate::shell::folder_name(&tr.path);
                if n.is_empty() {
                    dir.clone()
                } else {
                    n
                }
            };
            add_group(&mut self.albums, &dir, &album, &artist, &tr.path);
            add_group(&mut self.artists, &artist, &artist, &album, &tr.path);
            add_group(&mut self.folders, &dir, &folder, "", &tr.path);
        }
        // 把曲库里的歌名、歌手、专辑名注册进拼音词库：这是个播放器，
        // 用户搜的多半就是这些内容，注册后 `zhoujielun`、`zjl`、
        // `shuozoujiuzou` 都能直接打出来。
        if !self.words_registered && !host.tracks.is_empty() {
            self.words_registered = true;
            let mut items: Vec<(String, String)> = Vec::new();
            let mut artists: Vec<&str> = host
                .tracks
                .iter()
                .map(artist_of)
                .filter(|a| !a.is_empty())
                .collect();
            artists.sort_unstable();
            artists.dedup();
            for a in artists {
                items.push((a.to_string(), a.to_string()));
            }
            let mut titles: Vec<&str> = host
                .tracks
                .iter()
                .map(|t| t.title.as_str())
                .filter(|s| !s.is_empty())
                .collect();
            titles.sort_unstable();
            titles.dedup();
            for s in titles {
                items.push((s.to_string(), s.to_string()));
            }
            let mut albums: Vec<String> = host
                .tracks
                .iter()
                .map(|t| album_of(&t.path))
                .filter(|a| !a.is_empty())
                .collect();
            albums.sort_unstable();
            albums.dedup();
            for a in albums {
                items.push((a.clone(), a));
            }
            crate::shell::input::add_user_words(items);
        }
    }

    fn build_views(&mut self, host: &Shell) {
        let q = self.query.trim().to_lowercase();
        self.sort = host.lib_sort;
        if self.py_keys.len() != host.tracks.len() {
            self.py_keys = (0..host.tracks.len()).map(|_| None).collect();
        }
        let mut list: Vec<usize> = Vec::new();
        for i in 0..host.tracks.len() {
            let tr = &host.tracks[i];
            if let Some(sc) = &self.scope {
                if !group::scope_hit(sc, tr) {
                    continue;
                }
            }
            if q.is_empty() || self.track_hit(host, i, &q) {
                list.push(i);
            }
        }
        sort_songs(&mut list, &host.tracks, self.sort);
        // 字母索引：排序后相邻同首字母的只记第一次出现的位置。
        self.sections.clear();
        let mut last = '\0';
        for (pos, &gi) in list.iter().enumerate() {
            let key = section_key(&host.tracks[gi], self.sort);
            if key != last {
                self.sections.push((key, pos));
                last = key;
            }
        }
        self.songs = list;
        self.album_view = pick(&self.albums, &q);
        self.artist_view = pick(&self.artists, &q);
        self.folder_view = pick(&self.folders, &q);
    }

    /// 单曲是否命中关键字：先做普通子串匹配，关键字是纯小写字母时再做
    /// 拼音匹配（首字母、简拼、全拼）。拼音索引按曲目懒生成并缓存，避免
    /// 每次输入都重新查两万字的音节表。
    fn track_hit(&mut self, host: &Shell, gi: usize, q: &str) -> bool {
        let tr = &host.tracks[gi];
        if group::track_hit(tr, q) {
            return true;
        }
        if !group::is_pinyin_query(q) || gi >= self.py_keys.len() {
            return false;
        }
        let key = self.py_keys[gi].get_or_insert_with(|| PyKey::build(tr));
        key.hit(q)
    }

    /// 缓存过期就先重算。只有内容真的变了才把滚动位置钳回范围：
    /// 拖动中的越界位移是橡皮筋，每帧都钳会让回弹直接消失。
    fn sync(&mut self, host: &Shell) {
        // 排序方式可能被宿主持久化恢复改写，和当前视图不一致就重算。
        if self.sort != host.lib_sort {
            self.views_dirty = true;
        }
        // 搜索历史存在宿主的持久化状态里，这里只留一份只读镜像。
        if self.hist != host.search_hist {
            self.hist = host.search_hist.clone();
        }
        let mut changed = false;
        if self.groups_dirty {
            self.build_groups(host);
            self.groups_dirty = false;
            self.views_dirty = true;
            changed = true;
        }
        if self.views_dirty {
            self.build_views(host);
            self.views_dirty = false;
            changed = true;
        }
        if changed {
            let max = self.max_scroll();
            self.scroll = self.scroll.clamp(0, max);
        }
    }

    /// Songs 页带筛选（从专辑/歌手/文件夹进来）时，顶部显示详情头部。
    pub(super) fn header_h(&self) -> i32 {
        if self.tab == Tab::Songs && self.scope.is_some() {
            HEAD_H
        } else {
            0
        }
    }

    /// 头部两个按钮的可点区域（随滚动一起移动）。
    pub(super) fn head_rects(&self) -> (Rect, Rect) {
        let y0 = LIST_TOP - self.scroll;
        let tx = 32 + HEAD_COVER + 20;
        let by = y0 + 150;
        (
            Rect {
                x: tx,
                y: by,
                w: HEAD_BTN_W,
                h: HEAD_BTN_H,
            },
            Rect {
                x: tx + HEAD_BTN_W + 10,
                y: by,
                w: HEAD_BTN_W,
                h: HEAD_BTN_H,
            },
        )
    }

    /// 排序按钮区域（统计信息行右端，仅在未过滤时显示）。
    pub(super) fn sort_rect() -> Rect {
        Rect {
            x: W - 24 - 110,
            y: 116,
            w: 110,
            h: 34,
        }
    }

    /// 字母索引条区域。
    pub(super) fn index_rect() -> Rect {
        Rect {
            x: W - INDEX_W - 2,
            y: LIST_TOP + 6,
            w: INDEX_W,
            h: LIST_BOTTOM - LIST_TOP - 12,
        }
    }

    fn content_h(&self) -> i32 {
        match self.tab {
            Tab::Songs => {
                if self.history_shown() {
                    // 第 0 行是「输入关键字」，后面是历史条目。
                    HIST_HEAD + (self.hist.len() as i32 + 1) * HIST_ROW
                } else {
                    self.songs.len() as i32 * ROW_H + self.header_h()
                }
            }
            Tab::Albums => {
                let rows = (self.album_view.len() as i32 + GRID_COLS - 1) / GRID_COLS;
                rows * GRID_PITCH - 14
            }
            Tab::Artists => self.artist_view.len() as i32 * GROUP_H,
            Tab::Folders => self.folder_view.len() as i32 * GROUP_H,
        }
    }

    fn max_scroll(&self) -> i32 {
        (self.content_h() - (LIST_BOTTOM - LIST_TOP)).max(0)
    }

    fn count(&self) -> usize {
        match self.tab {
            Tab::Songs => self.songs.len(),
            Tab::Albums => self.album_view.len(),
            Tab::Artists => self.artist_view.len(),
            Tab::Folders => self.folder_view.len(),
        }
    }

    /// 取（必要时生成）某张封面的缩略图，返回缓存下标。按显示尺寸缓存，
    /// 生成一次就能 1:1 贴图，省掉每次滚动的缩放和 gen_art 的大图开销。
    /// 收后台线程读回来的真实封面。
    fn poll_art(&mut self) {
        while let Ok((key, px)) = self.art_rx.try_recv() {
            self.art_pending.remove(&key);
            if self.art.len() >= 300 {
                self.art.clear();
            }
            self.art.insert(key, px);
        }
    }

    /// 封面缓存键。必须按曲目唯一：专辑名是从目录名猜的，扁平曲库里
    /// 一整个目录都会叫同一个名字，按它缓存会让所有歌共用一张封面。
    fn art_key(tr: &crate::shell::Track) -> String {
        tr.path.clone()
    }

    fn thumb_index(&mut self, key: &str, size: i32) -> usize {
        if let Some(i) = self.thumbs.iter().position(|(k, s, _)| *s == size && k == key) {
            return i;
        }
        let px = gen_art(key, size, size, palette_for(key));
        if self.thumbs.len() >= THUMB_CAP {
            self.thumbs.remove(0);
        }
        self.thumbs.push((key.to_string(), size, px));
        self.thumbs.len() - 1
    }

    fn reset_scroll(&mut self) {
        self.scroll = 0;
        self.vel = 0;
        self.anim = None;
    }

    /// 取（必要时排版）某一行的标题与副标题。
    fn row_text(&mut self, gi: usize, tr: &crate::shell::Track, width: i32, font: &mut Text) -> &(String, String) {
        if self.row_text.len() <= gi {
            self.row_text.resize(gi + 1, None);
        }
        if self.row_text[gi].is_none() {
            let title = font.ellipsize(&tr.title, 28.0, width);
            let album = album_of(&tr.path);
            let sub = if tr.artist.is_empty() {
                album
            } else {
                format!("{} · {}", tr.artist, album)
            };
            let sub = font.ellipsize(&sub, 19.0, width);
            self.row_text[gi] = Some((title, sub));
        }
        self.row_text[gi].as_ref().unwrap()
    }

    /// 缓存图是否需要重画。
    fn chrome_stale(&self, host: &Shell) -> bool {
        let k = &self.chrome_key;
        self.chrome.is_empty()
            || k.dark != host.th.dark
            || k.tab != self.tab
            || k.query != self.query
            || k.scope.as_deref() != self.scope.as_ref().map(|s| s.key.as_str())
            || k.tracks != host.tracks.len()
            || k.albums != self.albums.len()
            || k.scanning != host.scanning
            || k.card_ok != host.device.card_ok
            || k.loaded != host.playback.is_loaded()
            || k.playing != host.playback.playing
            || k.title != host.playback.title()
            || k.art != host.art().is_some()
            || k.sort != self.sort
            || k.search_mode != self.search_mode
            || k.hist != self.hist.len()
    }

    /// 是否显示右侧字母索引：只在未进详情、且按字母序排列的歌曲列表里出现。
    pub(super) fn index_shown(&self) -> bool {
        self.tab == Tab::Songs
            && self.sort != 0
            && self.sections.len() > 1
            && self.header_h() == 0
            && !self.history_shown()
    }

    /// 搜索态且关键字为空：列表区换成「最近搜索」。
    pub(super) fn history_shown(&self) -> bool {
        self.search_mode && self.query.is_empty()
    }

    /// 最近搜索里第 `i` 行的位置（0 是「输入关键字」行）。
    pub(super) fn hist_row_rect(&self, i: i32) -> Rect {
        Rect {
            x: 12,
            y: LIST_TOP + HIST_HEAD + i * HIST_ROW - self.scroll,
            w: W - 24,
            h: HIST_ROW,
        }
    }
}

impl App for LibraryApp {
    fn id(&self) -> Route {
        Route::Library
    }

    /// 主页网格左上角的“音乐”图标。
    fn origin(&self) -> Rect {
        Rect {
            x: 96,
            y: 358,
            w: 112,
            h: 112,
        }
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        self.sync(host);
        self.poll_art();
        if self.chrome_stale(host) {
            self.render_chrome(host, font);
        }
        if host.tracks.is_empty() {
            // 空状态整屏都在缓存图里，直接贴整屏。
            c.blit(&self.chrome, W as usize);
            return;
        }
        // 列表区反正每一帧都会被行/格子重新画满，只贴页头（含分段控件）和
        // 底部迷你条，省掉半屏的读带宽——单核上这直接换算成帧时间。
        c.blit_rows(&self.chrome, W as usize, 0, LIST_TOP);
        c.blit_rows(&self.chrome, W as usize, LIST_BOTTOM, H);
        c.rect(0, LIST_TOP, W, LIST_BOTTOM - LIST_TOP, host.th.bg);
        // 快速滚动时把字形栅格化摊到几帧：新行进视口要一次烘二三十个字，
        // 一帧多出十几毫秒就会掉进翻页等待里，正好掉帧。慢速拖动一帧只挪
        // 几个像素，直接烘完，免得文字一行行“长出来”。
        let delta = (self.scroll - self.drawn_scroll).abs();
        font.set_glyph_budget(if delta > 8 { 1500 } else { u32::MAX });
        if self.history_shown() {
            self.draw_history(host, c, font);
        } else {
            match self.tab {
                Tab::Songs => self.draw_songs(host, c, font),
                Tab::Albums => self.draw_albums(host, c, font),
                Tab::Artists => self.draw_group_rows(host, c, font, true),
                Tab::Folders => self.draw_group_rows(host, c, font, false),
            }
        }
        font.set_glyph_budget(u32::MAX);
        self.drawn_scroll = self.scroll;
        // 让最后一行淡出到迷你播放条下面
        c.tint_v(LIST_BOTTOM - 28, 28, host.th.bg, 0, 255);
        // 索引条和滚动条占同一条边，有索引时就不画滚动条。
        if self.index_shown() {
            self.draw_index(host, c, font);
        } else {
            self.draw_scrollbar(host, c);
        }
    }

    fn touch_down(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        // 每次按下重置惯性采样。
        self.drag_start = now;
        self.drag_dist = 0;
        self.last_v = 0;
        self.last_acc = 0;
        // 返回键在左上角，由宿主统一处理，这里不接管。
        let mini = mini_rect();
        if mini.contains(x, y) && host.playback.is_loaded() {
            let play = Rect {
                x: mini.x + mini.w - 84,
                y: mini.y + 16,
                w: 64,
                h: 56,
            };
            self.pressed = Some(if play.contains(x, y) {
                (LibHit::Play, play, now)
            } else {
                (LibHit::Mini, mini, now)
            });
            self.drag = LibDrag::Pending { x0: x, y0: y };
            return true;
        }
        if let Some((hit, r)) = self.hit_header(x, y) {
            self.pressed = Some((hit, r, now));
            self.drag = LibDrag::Pending { x0: x, y0: y };
            return true;
        }
        if y > LIST_TOP - 10 && y < LIST_BOTTOM {
            self.sync(host);
            if let Some((hit, r)) = self.hit_content(x, y) {
                self.pressed = Some((hit, r, now));
            }
            self.drag = LibDrag::List {
                y0: y,
                scroll0: self.scroll,
                last_y: y,
                last_t: now,
                moved: false,
            };
            return true;
        }
        false
    }

    fn drag_begin(&mut self, _host: &mut Shell, y0: i32, y: i32, now: u64) -> bool {
        self.anim = None;
        self.pressed = None;
        self.drag_start = now;
        self.drag_dist = 0;
        self.last_v = 0;
        self.last_acc = 0;
        self.drag = LibDrag::List {
            y0,
            scroll0: self.scroll,
            last_y: y,
            last_t: now,
            moved: true,
        };
        true
    }

    fn touch_move(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        match self.drag {
            LibDrag::Pending { x0, y0 } => {
                let dx = x - x0;
                let dy = y - y0;
                if dy.abs() > 10 && dy.abs() > dx.abs() {
                    // A vertical drag from anywhere on the page (the header
                    // included) scrolls the list instead of pressing.
                    self.pressed = None;
                    self.anim = None;
                    self.drag = LibDrag::List {
                        y0,
                        scroll0: self.scroll,
                        last_y: y,
                        last_t: now,
                        moved: true,
                    };
                } else if dx.abs() > 36 || dy.abs() > 42 {
                    self.pressed = None;
                    self.drag = LibDrag::None;
                }
            }
            LibDrag::List {
                y0,
                scroll0,
                last_y,
                last_t,
                ..
            } => {
                if (y - y0).abs() > 6 {
                    self.pressed = None;
                }
                let dy = y - y0;
                let mut s = scroll0 - dy;
                let max = self.max_scroll();
                if s < 0 {
                    s /= 3;
                } else if s > max {
                    s = max + (s - max) / 3;
                }
                self.scroll = s;
                let dt = now.saturating_sub(last_t).max(1) as i32;
                let inst = (y - last_y) * 16 / dt;
                self.vel = (self.vel * 3 - inst) / 4;
                // 采集惯性参数：宿主的平滑速度（scroll 方向）及其变化率、累计位移。
                let v_now = -host.gvy;
                self.last_acc = v_now - self.last_v;
                self.last_v = v_now;
                self.drag_dist += y - last_y;
                self.drag = LibDrag::List {
                    y0,
                    scroll0,
                    last_y: y,
                    last_t: now,
                    moved: true,
                };
            }
            LibDrag::None => {}
        }
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        match self.drag {
            LibDrag::Pending { .. } | LibDrag::List { moved: false, .. } => {
                if let Some((hit, r, t0)) = self.pressed.take() {
                    if r.contains(x, y) && now.saturating_sub(t0) < 600 {
                        self.activate(host, hit, now);
                    }
                }
            }
            LibDrag::List {
                last_t,
                moved: true,
                ..
            } => {
                let max = self.max_scroll();
                let dur_ms = now.saturating_sub(self.drag_start).max(16) as i32;
                let mut mag = 0;
                let mut fling = 0;
                // 抬起前手指已经停住超过 90ms：不算甩动。
                if now.saturating_sub(last_t) <= 90 {
                    // 速度必须带符号（scroll 方向），否则往回滑也会继续往下冲。
                    let v = self.last_v.clamp(-400, 400);
                    mag = v.abs();
                    let mut f = if v < 0 { -fling_dist(mag) } else { fling_dist(mag) };
                    // 末段还在加速就多给一点，已经在减速就提前收住。
                    let dir = if v >= 0 { 1 } else { -1 };
                    if self.last_acc * dir > 0 {
                        f = f * 110 / 100;
                    } else if self.last_acc * dir < 0 {
                        f = f * 85 / 100;
                    }
                    fling = if mag < 4 {
                        0
                    } else {
                        f.clamp(-FLING_CAP, FLING_CAP)
                    };
                    // 临时诊断：设备上 touch 一个 /usr/data/r3dev/flinglog 才会打印。
                    if std::path::Path::new("/usr/data/r3dev/flinglog").exists() {
                        eprintln!(
                            "fling v={} acc={} dist={} drag={}ms -> {}",
                            v,
                            self.last_acc,
                            self.drag_dist,
                            dur_ms,
                            fling
                        );
                    }
                }
                // 越界（橡皮筋）时即使手指停住没甩，也要弹回边界。
                let target = (self.scroll + fling).clamp(0, max);
                if target != self.scroll {
                    self.anim = Some(Tween {
                        from: self.scroll,
                        to: target,
                        t0: now,
                        dur: fling_dur(mag),
                        curve: ease_out,
                    });
                }
                self.vel = 0;
            }
            LibDrag::None => {}
        }
        self.drag = LibDrag::None;
    }

    fn touch_cancel(&mut self) {
        self.pressed = None;
        self.drag = LibDrag::None;
        // 手势被系统打断时不会再收到 up，直接收回到边界内。
        self.scroll = self.scroll.clamp(0, self.max_scroll());
    }

    fn tick(&mut self, _host: &mut Shell, now: u64) {
        if let Some(t) = self.anim {
            if t.done(now) {
                self.scroll = t.to;
                self.anim = None;
            } else {
                self.scroll = t.value(now);
            }
        }
        if self.drag == LibDrag::None && self.vel != 0 && self.anim.is_none() {
            self.scroll += self.vel;
            let max = self.max_scroll();
            if self.scroll < 0 {
                self.scroll = 0;
                self.vel = 0;
            } else if self.scroll > max {
                self.scroll = max;
                self.vel = 0;
            }
            self.vel = self.vel * 86 / 100;
            if self.vel.abs() < 2 {
                self.vel = 0;
            }
        }
    }

    fn animating(&self, now: u64) -> bool {
        self.anim.map(|t| !t.done(now)).unwrap_or(false) || self.vel != 0 || !self.art_pending.is_empty()
    }

    fn status_tap(&mut self, _host: &mut Shell, now: u64) -> bool {
        self.vel = 0;
        self.anim = Some(Tween {
            from: self.scroll,
            to: 0,
            t0: now,
            dur: 360,
            curve: ease_out,
        });
        true
    }

    fn back(&mut self, _host: &mut Shell) -> bool {
        // 有筛选条件时，返回键先清掉筛选，再退桌面。
        if self.scope.is_some() || !self.query.is_empty() || self.search_mode {
            self.scope = None;
            self.query.clear();
            self.search_mode = false;
            self.views_dirty = true;
            match self.scope_return.take() {
                Some(s) => self.scroll = s.clamp(0, self.max_scroll()),
                None => self.reset_scroll(),
            }
            return true;
        }
        false
    }

    fn on_tracks_changed(&mut self, host: &mut Shell) {
        self.thumbs.clear();
        self.art.clear();
        self.art_pending.clear();
        self.row_text.clear();
        self.py_keys.clear();
        self.groups_dirty = true;
        self.sync(host);
    }

    fn on_input(&mut self, host: &mut Shell, text: Option<String>) {
        let Some(s) = text else {
            return;
        };
        let s = s.trim().to_string();
        if s.is_empty() {
            // 在输入框里清空并确认：等同于退出搜索，列表恢复全量。
            self.search_mode = false;
        } else {
            // 记住这次搜索：去重后放到最前，最多留 10 条，立即落盘。
            host.search_hist.retain(|h| h != &s);
            host.search_hist.insert(0, s.clone());
            host.search_hist.truncate(10);
            host.persist_now();
        }
        self.query = s;
        self.scope = None;
        self.views_dirty = true;
        self.reset_scroll();
    }

    fn debug_scroll(&mut self, v: i32) {
        self.scroll = v;
    }

    fn debug_tab(&mut self, v: i32) {
        if let Some(t) = Tab::ALL.get(v.max(0) as usize) {
            self.tab = *t;
            self.scroll = 0;
        }
    }

    fn debug_history(&mut self, hist: Vec<String>) {
        self.hist = hist;
        self.search_mode = true;
        self.query.clear();
        self.views_dirty = true;
        self.reset_scroll();
    }
}
