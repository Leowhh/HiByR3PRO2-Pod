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
use crate::shell::{art_style, gen_art, Rect, Route, Shell, H, W};
use std::sync::Arc;

use group::{
    add_group_indexed, album_of, artist_of, compute_song_view, dir_of, pick_mut, song_id_matches,
    Group, GroupIndex, Scope, SongViewId, Tab, ViewCancel,
};

const TAB_Y: i32 = 148;
const TAB_H: i32 = 46;
const LIST_TOP: i32 = 206;

const ROW_H: i32 = 88;
const ROW_THUMB: i32 = 60;

const GROUP_H: i32 = 84;
/// 分类首建在 UI 线程分片执行。192 首/批约为全量 96ms 的 1/26，
/// 避免一次进入专辑/歌手/文件夹就阻塞输入近 100ms。
const GROUP_BUILD_BATCH: usize = 192;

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
/// 专辑封面缓存条数上限。设备只有 56MB 内存，每张 GRID_COVER 图约 33KB，
/// 之前按 300 张才整体清空，峰值接近 10MB。一屏最多 9 张加详情页 1 张，
/// 32 张足够覆盖滚动预取，超出后按插入顺序淘汰最早的。
const ART_CAP: usize = 32;
/// 只缓存完整可见、文字与封面均已稳定的歌曲行。每行约 90KiB，
/// 10 行不足 1MiB；命中后直接复用，不做整表清空。
const SONG_ROW_CAP: usize = 10;

struct CachedSongRow {
    px: Vec<u16>,
    art_key: String,
    art_state: bool,
    selected: bool,
    has_divider: bool,
    colors: [u16; 6],
    /// 搜索关键字决定高亮分段；同一曲目在不同 query 下不能复用像素。
    query: String,
}

struct GroupBuild {
    mask: u8,
    next_track: usize,
    album_index: GroupIndex,
    artist_index: GroupIndex,
    folder_index: GroupIndex,
}

impl GroupBuild {
    fn new(mask: u8) -> Self {
        Self {
            mask,
            next_track: 0,
            album_index: GroupIndex::default(),
            artist_index: GroupIndex::default(),
            folder_index: GroupIndex::default(),
        }
    }
}

impl CachedSongRow {
    #[allow(clippy::too_many_arguments)]
    fn matches(
        &self,
        art_key: &str,
        art_state: bool,
        selected: bool,
        has_divider: bool,
        colors: [u16; 6],
        query: &str,
    ) -> bool {
        self.art_key == art_key
            && self.art_state == art_state
            && self.selected == selected
            && self.has_divider == has_divider
            && self.colors == colors
            && self.query == query
    }
}

pub struct LibraryApp {
    tab: Tab,
    query: String,
    scope: Option<Scope>,
    scroll: i32,
    vel: i32,
    anim: Option<Tween>,
    /// 本次拖动开始时刻，仅用于 fling 诊断； release velocity 由 Shell 的
    /// 统一 100ms 事件时间窗口提供，避免 App 与系统手势各算一套。
    drag_start: u64,
    pressed: Option<(LibHit, Rect, u64)>,
    drag: LibDrag,
    /// 曲目列表变了：已有分组全部失效。
    groups_dirty: bool,
    /// 已构建的分类位图；专辑/歌手/文件夹只在首次进入时构建。
    groups_built: u8,
    /// 正在分片构建的分类、下一曲目和增量哈希索引。索引不跨发布保留。
    group_build: Option<GroupBuild>,
    /// R3_UX_INDEX=0 时恢复一次性同步构建。
    group_build_chunked: bool,
    /// 页头统计使用的专辑数，与是否构建专辑列表无关。
    album_count: usize,
    /// 关键字或筛选条件变了：需要重算当前视图。
    views_dirty: bool,
    /// 歌曲全量筛选/排序结果的缓存键；切 tab 不应重排 5015 首。
    songs_cache_dirty: bool,
    songs_id: SongViewId,
    albums: Vec<Group>,
    artists: Vec<Group>,
    folders: Vec<Group>,
    /// 各视图里要展示的曲目（全局索引）或分组索引。
    songs: Vec<usize>,
    album_view: Vec<usize>,
    artist_view: Vec<usize>,
    folder_view: Vec<usize>,
    /// 程序化占位封面只由几何变体与配色决定；不同曲目可共享同一张。
    thumbs: Vec<(usize, i32, Vec<u16>)>,
    /// 专辑封面缩略图（内嵌封面，后台线程读），键见 `art_key`。
    art: std::collections::HashMap<String, Option<Vec<u16>>>,
    /// `art` 里真正带像素的键的插入顺序，用于超过 `ART_CAP` 时淘汰最早的一张。
    art_order: std::collections::VecDeque<String>,
    /// 解码失败键的独立有界队列，防止 negative entry 随浏览无界增长。
    art_negative_order: std::collections::VecDeque<String>,
    /// 已经发过请求、还没回来的封面键。
    art_pending: std::collections::HashSet<String>,
    /// 后台封面请求：(缓存键, 曲目路径, 目标边长)。
    art_req: std::sync::mpsc::Sender<(String, String, usize)>,
    art_rx: std::sync::mpsc::Receiver<(String, Option<Vec<u16>>)>,
    /// 歌曲行排版好的文字（标题、`歌手 · 专辑`），按曲目下标懒填充。
    /// 省略号和宽度测量每帧重算一遍在单核上要花掉好几毫秒。
    row_text: Vec<Option<(String, String)>>,
    song_rows: std::collections::HashMap<usize, CachedSongRow>,
    song_row_order: std::collections::VecDeque<usize>,
    /// 淘汰行的像素分配不立即还给 allocator：快速滚动时新行大小完全相同，
    /// 复用可避免每出现一行就分配/清零约 96KB。只保留像素，不保留曲目身份。
    song_row_pool: Vec<Vec<u16>>,
    /// 当前主题的普通/选中行文字 LUT。旧实现每帧重建 6×256 项；滚动时
    /// 颜色不变，没有必要反复做 RGB565 混合。
    row_lut_colors: [u16; 6],
    normal_luts: [[u16; 256]; 3],
    selected_luts: [[u16; 256]; 3],
    row_cache_enabled: bool,
    art_requests_enabled: bool,
    /// 页头 / 分段控件 / 迷你条这些不随滚动变化的部分，整屏缓存成一张图，
    /// 每帧只做一次 blit，避免重复排版文字和画圆角。
    chrome: Vec<u16>,
    chrome_key: ChromeKey,
    chrome_pending_glyphs: std::collections::HashSet<crate::font::GlyphKey>,
    /// 上一帧画列表时的滚动偏移，用来判断「正在滚动」以限流字形栅格化。
    drawn_scroll: i32,
    pub(crate) diag_sync_us: u64,
    pub(crate) diag_poll_art_us: u64,
    pub(crate) diag_chrome_us: u64,
    pub(crate) diag_index_us: u64,
    pub(crate) diag_list_us: u64,
    pub(crate) diag_art_us: u64,
    pub(crate) diag_text_us: u64,
    pub(crate) diag_rows_written: u32,
    pub(crate) diag_rows_hit: u32,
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
    /// 后台歌曲筛选/排序。只有一个 worker；新查询覆盖待算请求并递增代际，
    /// 已在计算的旧结果完成后由 UI 丢弃，避免连续输入时线程和队列堆积。
    search_req: std::sync::Arc<std::sync::Mutex<Option<SearchRequest>>>,
    search_slot: std::sync::Arc<std::sync::Mutex<Option<Result<SearchResult, u64>>>>,
    search_wake: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    search_generation: u64,
    search_pending: Option<u64>,
    search_active: bool,
    search_async: bool,
    search_cancel: Arc<ViewCancel>,
}

struct SearchRequest {
    id: SongViewId,
    tracks: std::sync::Arc<Vec<crate::shell::Track>>,
}

struct SearchResult {
    id: SongViewId,
    songs: Vec<usize>,
    sections: Vec<(char, usize)>,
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
    subtitle: String,
    art_key: Option<String>,
    art: bool,
    /// 排序标签画在页头，变了要重画缓存图。
    sort: u8,
    /// 搜索态会改页头第二行文案与右侧按钮。
    search_mode: bool,
    hist: usize,
    result_count: usize,
    searching: bool,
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
            subtitle: String::new(),
            art_key: None,
            art: false,
            sort: u8::MAX,
            search_mode: false,
            hist: usize::MAX,
            result_count: usize::MAX,
            searching: true,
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
        x0: i32,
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
        let search_req = std::sync::Arc::new(std::sync::Mutex::new(None));
        let search_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let search_wake = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let search_cancel = Arc::new(ViewCancel::new());
        {
            let req = Arc::clone(&search_req);
            let slot = Arc::clone(&search_slot);
            let wake = Arc::clone(&search_wake);
            let cancel = Arc::clone(&search_cancel);
            std::thread::spawn(move || loop {
                let request: SearchRequest = {
                    let mut guard = wake.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if cancel.stopped() {
                            return;
                        }
                        if let Some(req) = req.lock().unwrap_or_else(|e| e.into_inner()).take() {
                            *guard = false;
                            break req;
                        }
                        guard = wake.1.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let generation = request.id.generation;
                if cancel.cancelled(ViewCancel::key(generation)) {
                    continue;
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    compute_song_view(
                        &request.tracks,
                        &request.id.query,
                        request.id.scope.as_ref(),
                        request.id.sort,
                        Some((&cancel, generation)),
                    )
                }));
                let result = match result {
                    Ok(Some((songs, sections))) => Ok(SearchResult {
                        id: request.id,
                        songs,
                        sections,
                    }),
                    // 过期/取消结果不入槽。新请求可能正在计算，不能用旧 Err
                    // 触发 UI 同步回退；UI 的完整 ID 校验是第二道防线。
                    Ok(None) => continue,
                    Err(_) => Err(generation),
                };
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            });
        }
        LibraryApp {
            tab: Tab::Songs,
            query: String::new(),
            scope: None,
            scroll: 0,
            vel: 0,
            anim: None,
            drag_start: 0,
            pressed: None,
            drag: LibDrag::None,
            groups_dirty: true,
            groups_built: 0,
            group_build: None,
            group_build_chunked: std::env::var_os("R3_UX_INDEX").is_none_or(|v| v != "0"),
            album_count: 0,
            views_dirty: true,
            songs_cache_dirty: true,
            songs_id: SongViewId {
                generation: 0,
                revision: u64::MAX,
                query: String::new(),
                scope: None,
                sort: u8::MAX,
            },

            albums: Vec::new(),
            artists: Vec::new(),
            folders: Vec::new(),
            songs: Vec::new(),
            album_view: Vec::new(),
            artist_view: Vec::new(),
            folder_view: Vec::new(),
            thumbs: Vec::new(),
            row_text: Vec::new(),
            song_rows: std::collections::HashMap::new(),
            song_row_order: std::collections::VecDeque::new(),
            song_row_pool: Vec::with_capacity(SONG_ROW_CAP),
            row_lut_colors: [u16::MAX; 6],
            normal_luts: [[0; 256]; 3],
            selected_luts: [[0; 256]; 3],
            row_cache_enabled: std::env::var_os("R3_UX_ROWCACHE").is_none_or(|v| v != "0"),
            art_requests_enabled: std::env::var_os("R3_UX_ART").is_none_or(|v| v != "0"),
            chrome: Vec::new(),
            chrome_key: ChromeKey::empty(),
            chrome_pending_glyphs: std::collections::HashSet::new(),
            drawn_scroll: 0,
            diag_sync_us: 0,
            diag_poll_art_us: 0,
            diag_chrome_us: 0,
            diag_index_us: 0,
            diag_list_us: 0,
            diag_art_us: 0,
            diag_text_us: 0,
            diag_rows_written: 0,
            diag_rows_hit: 0,
            words_registered: false,
            scope_return: None,
            sort: 0,
            sections: Vec::new(),
            search_mode: false,
            hist: Vec::new(),
            search_req,
            search_slot,
            search_wake,
            search_generation: 0,
            search_pending: None,
            search_active: false,
            search_async: std::env::var_os("R3_UX_INDEX").is_none_or(|v| v != "0"),
            search_cancel,
            art: std::collections::HashMap::new(),
            art_order: std::collections::VecDeque::new(),
            art_negative_order: std::collections::VecDeque::new(),
            art_pending: std::collections::HashSet::new(),
            art_req,
            art_rx,
        }
    }

    // ---- 数据 -------------------------------------------------------------

    fn clear_groups(&mut self, mask: u8) {
        const ALBUM: u8 = 1;
        const ARTIST: u8 = 2;
        const FOLDER: u8 = 4;
        if mask & ALBUM != 0 {
            self.albums.clear();
        }
        if mask & ARTIST != 0 {
            self.artists.clear();
        }
        if mask & FOLDER != 0 {
            self.folders.clear();
        }
    }

    fn build_groups(&mut self, host: &Shell, mask: u8) {
        self.clear_groups(mask);
        let mut build = GroupBuild::new(mask);
        self.build_group_batch(host, &mut build, host.tracks.len());
    }

    /// 处理至多 `limit` 首曲目。返回 true 表示该分类已经完整。
    /// 分组顺序与一次性遍历完全一致；哈希索引只加速查找，不参与排序。
    fn build_group_batch(
        &mut self,
        host: &Shell,
        build: &mut GroupBuild,
        limit: usize,
    ) -> bool {
        const ALBUM: u8 = 1;
        const ARTIST: u8 = 2;
        const FOLDER: u8 = 4;
        let mask = build.mask;
        let end = (build.next_track.saturating_add(limit)).min(host.tracks.len());
        for tr in &host.tracks[build.next_track..end] {
            let dir = if mask & (ALBUM | FOLDER) != 0 {
                dir_of(&tr.path)
            } else {
                String::new()
            };
            let album = if mask & (ALBUM | ARTIST) != 0 {
                album_of(&tr.path)
            } else {
                String::new()
            };
            let artist = if mask & (ALBUM | ARTIST) != 0 {
                artist_of(tr)
            } else {
                ""
            };
            if mask & ALBUM != 0 {
                add_group_indexed(
                    &mut self.albums,
                    &mut build.album_index,
                    &dir,
                    &album,
                    artist,
                    &tr.path,
                );
            }
            if mask & ARTIST != 0 {
                add_group_indexed(
                    &mut self.artists,
                    &mut build.artist_index,
                    artist,
                    artist,
                    &album,
                    &tr.path,
                );
            }
            if mask & FOLDER != 0 {
                let folder = {
                    let n = crate::shell::folder_name(&tr.path);
                    if n.is_empty() { dir.clone() } else { n }
                };
                add_group_indexed(
                    &mut self.folders,
                    &mut build.folder_index,
                    &dir,
                    &folder,
                    "",
                    &tr.path,
                );
            }
        }
        build.next_track = end;
        end >= host.tracks.len()
    }

    fn group_bit(tab: Tab) -> u8 {
        match tab {
            Tab::Songs => 0,
            Tab::Albums => 1,
            Tab::Artists => 2,
            Tab::Folders => 4,
        }
    }

    fn register_words(&mut self, host: &Shell) {
        if self.words_registered || host.tracks.is_empty() {
            return;
        }
        self.words_registered = true;
        let tracks = host.tracks.clone();
        // 全库歌名/歌手/专辑的收集、排序、去重和拼音转换都可能耗时；
        // 它们只影响输入法候选，不应阻塞曲库发布。后台完成前仍可使用
        // 内置词表和直接搜索。Arc 快照保证本轮处理的是同一代曲目。
        std::thread::spawn(move || {
            unsafe {
                let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            }
            let mut items: Vec<(String, String)> = Vec::new();
            let mut artists: Vec<&str> = tracks
                .iter()
                .map(artist_of)
                .filter(|a| !a.is_empty())
                .collect();
            artists.sort_unstable();
            artists.dedup();
            for a in artists {
                items.push((a.to_string(), a.to_string()));
            }
            let mut titles: Vec<&str> = tracks
                .iter()
                .map(|t| t.title.as_str())
                .filter(|s| !s.is_empty())
                .collect();
            titles.sort_unstable();
            titles.dedup();
            for s in titles {
                items.push((s.to_string(), s.to_string()));
            }
            let mut albums: Vec<String> = tracks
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
        });
    }

    fn build_views(&mut self, host: &Shell) {
        let q = self.query.trim().to_lowercase();
        self.sort = host.lib_sort;
        let same_view = self.songs_id.same_view(
            host.tracks_revision,
            &q,
            &self.scope,
            self.sort,
        );
        if self.songs_cache_dirty || !same_view {
            self.start_song_search(host, q.clone());
        }
        if q.is_empty() {
            // 已构建的分类可以立即复用；未进入过的分类保持空，不提前付费。
            self.album_view = if self.groups_built & 1 != 0 {
                pick_mut(&mut self.albums, &q)
            } else {
                Vec::new()
            };
            self.artist_view = if self.groups_built & 2 != 0 {
                pick_mut(&mut self.artists, &q)
            } else {
                Vec::new()
            };
            self.folder_view = if self.groups_built & 4 != 0 {
                pick_mut(&mut self.folders, &q)
            } else {
                Vec::new()
            };
        } else if self.groups_built & Self::group_bit(self.tab) != 0 {
            // 查询态下切分类会清空查询并置脏，因此只需重建当前可见分类。
            match self.tab {
                Tab::Albums => {
                    self.album_view = pick_mut(&mut self.albums, &q);
                    self.artist_view.clear();
                    self.folder_view.clear();
                }
                Tab::Artists => {
                    self.artist_view = pick_mut(&mut self.artists, &q);
                    self.album_view.clear();
                    self.folder_view.clear();
                }
                Tab::Folders => {
                    self.folder_view = pick_mut(&mut self.folders, &q);
                    self.album_view.clear();
                    self.artist_view.clear();
                }
                Tab::Songs => {
                    self.album_view.clear();
                    self.artist_view.clear();
                    self.folder_view.clear();
                }
            }
        }
    }

    fn publish_song_result(&mut self, songs: Vec<usize>, sections: Vec<(char, usize)>) {
        self.songs = songs;
        self.sections = sections;
        self.search_pending = None;
        self.search_active = false;
        self.views_dirty = true;
        let max = self.max_scroll();
        self.scroll = self.scroll.clamp(0, max);
    }

    fn start_song_search(&mut self, host: &Shell, q: String) {
        self.search_generation = self.search_generation.wrapping_add(1);
        if self.search_generation == 0 || self.search_generation == u64::MAX {
            self.search_generation = 1;
        }
        let generation = self.search_generation;
        let revision = host.tracks_revision;
        self.search_cancel.restart(generation);
        *self.search_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.songs.clear();
        self.sections.clear();
        self.songs_id = SongViewId {
            generation,
            revision,
            query: q.clone(),
            scope: self.scope.clone(),
            sort: self.sort,
        };
        self.songs_cache_dirty = false;
        self.search_pending = Some(generation);
        self.search_active = true;
        let synchronous = !self.search_async || host.tracks.len() < 256;
        if synchronous {
            let t = std::time::Instant::now();
            let Some((songs, sections)) = compute_song_view(
                &host.tracks,
                &q,
                self.scope.as_ref(),
                self.sort,
                None,
            ) else {
                unreachable!("synchronous song view cannot be cancelled");
            };
            let us = t.elapsed().as_micros();
            if std::env::var_os("R3_UX_STALL").is_some() && us > 8_000 {
                eprintln!(
                    "uxlib stage=search_sync us={us} tracks={} qlen={}",
                    host.tracks.len(),
                    q.len()
                );
            }
            self.publish_song_result(songs, sections);
            return;
        }
        let request = SearchRequest {
            id: self.songs_id.clone(),
            tracks: std::sync::Arc::clone(&host.tracks),
        };
        *self.search_req.lock().unwrap_or_else(|e| e.into_inner()) = Some(request);
        let (lock, cv) = &*self.search_wake;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_one();
    }

    /// 非阻塞接收搜索结果。旧代结果直接丢弃；返回是否有新结果可重绘。
    fn poll_song_search(&mut self) -> bool {
        if !self.search_active {
            return false;
        }
        let Some(generation) = self.search_pending else {
            self.search_active = false;
            return false;
        };
        let outcome = self
            .search_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(outcome) = outcome else {
            return false;
        };
        match outcome {
            Ok(result) => {
                if !song_id_matches(&self.songs_id, &result.id) {
                    // 只丢弃旧结果；当前请求仍在计算，不能清掉它的 pending。
                    return false;
                }
                self.publish_song_result(result.songs, result.sections);
                true
            }
            Err(failed_generation) => {
                if failed_generation != generation {
                    return false;
                }
                // worker 异常不能让列表永久停在“筛选中”。回退到同一纯函数，
                // 这次调用可能较长，但保证功能可用并留下明确日志。
                self.search_async = false;
                self.search_pending = None;
                self.search_active = false;
                self.songs_cache_dirty = true;
                self.views_dirty = true;
                eprintln!("uxlib search worker failed generation={generation}; sync fallback");
                true
            }
        }
    }

    /// 缓存过期就先重算。只有内容真的变了才把滚动位置钳回范围：
    /// 拖动中的越界位移是橡皮筋，每帧都钳会让回弹直接消失。
    fn sync(&mut self, host: &Shell) {
        // 排序方式可能被宿主持久化恢复改写，和当前视图不一致就重算。
        if self.sort != host.lib_sort {
            self.songs_cache_dirty = true;
            self.views_dirty = true;
        }
        // 搜索历史存在宿主的持久化状态里，这里只留一份只读镜像。
        if self.hist != host.search_hist {
            self.hist = host.search_hist.clone();
        }
        let mut changed = false;
        self.register_words(host);
        if self.groups_dirty {
            self.albums.clear();
            self.artists.clear();
            self.folders.clear();
            self.album_count = {
                let mut dirs = std::collections::HashSet::new();
                for tr in host.tracks.iter() {
                    dirs.insert(dir_of(&tr.path));
                }
                dirs.len()
            };
            self.groups_built = 0;
            self.group_build = None;
            self.songs_cache_dirty = true;
            self.views_dirty = true;
            changed = true;
        }
        let needed = Self::group_bit(self.tab);
        if self.group_build.as_ref().is_some_and(|build| build.mask != needed) {
            // 离开正在构建的分类后不再消耗 CPU，也不让它驱动歌曲页重绘。
            self.group_build = None;
        }
        if needed != 0 && self.groups_built & needed == 0 {
            let t = std::time::Instant::now();
            let complete = if self.group_build_chunked {
                let mut build = match self.group_build.take() {
                    Some(build) if build.mask == needed => build,
                    _ => {
                        self.clear_groups(needed);
                        GroupBuild::new(needed)
                    }
                };
                let done = self.build_group_batch(host, &mut build, GROUP_BUILD_BATCH);
                if !done {
                    self.group_build = Some(build);
                }
                done
            } else {
                self.build_groups(host, needed);
                true
            };
            let groups_us = t.elapsed().as_micros();
            if std::env::var_os("R3_UX_STALL").is_some() && groups_us > 8_000 {
                eprintln!(
                    "uxlib stage=build_groups tab={} us={groups_us} tracks={} chunked={}",
                    self.tab.label(),
                    host.tracks.len(),
                    self.group_build_chunked
                );
            }
            if complete {
                self.group_build = None;
                self.groups_built |= needed;
                self.views_dirty = true;
                changed = true;
            }
        }
        self.groups_dirty = false;
        if self.views_dirty {
            let t = std::time::Instant::now();
            self.build_views(host);
            let views_us = t.elapsed().as_micros();
            if std::env::var_os("R3_UX_STALL").is_some() && views_us > 8_000 {
                eprintln!("uxlib stage=build_views us={views_us} tracks={}", host.tracks.len());
            }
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
    fn invalidate_song_rows_for_art(&mut self, key: &str) {
        let stale: Vec<usize> = self
            .song_rows
            .iter()
            .filter(|(_, row)| row.art_key == key)
            .map(|(gi, _)| *gi)
            .collect();
        for gi in stale {
            if let Some(old) = self.song_rows.remove(&gi) {
                if self.song_row_pool.len() < SONG_ROW_CAP {
                    self.song_row_pool.push(old.px);
                }
            }
            if let Some(pos) = self.song_row_order.iter().position(|k| *k == gi) {
                self.song_row_order.remove(pos);
            }
        }
    }

    /// 收后台线程读回来的真实封面。
    fn poll_art(&mut self) -> bool {
        let mut changed = false;
        while let Ok((key, px)) = self.art_rx.try_recv() {
            self.art_pending.remove(&key);
            self.invalidate_song_rows_for_art(&key);
            if px.is_some() {
                if let Some(pos) = self.art_negative_order.iter().position(|k| *k == key) {
                    self.art_negative_order.remove(pos);
                }
                if let Some(pos) = self.art_order.iter().position(|k| *k == key) {
                    self.art_order.remove(pos);
                }
                self.art_order.push_back(key.clone());
                while self.art_order.len() > ART_CAP {
                    if let Some(old) = self.art_order.pop_front() {
                        self.art.remove(&old);
                        self.invalidate_song_rows_for_art(&old);
                        changed = true;
                    }
                }
            } else {
                if let Some(pos) = self.art_order.iter().position(|k| *k == key) {
                    self.art_order.remove(pos);
                }
                if let Some(pos) = self.art_negative_order.iter().position(|k| *k == key) {
                    self.art_negative_order.remove(pos);
                }
                self.art_negative_order.push_back(key.clone());
                while self.art_negative_order.len() > 64 {
                    if let Some(old) = self.art_negative_order.pop_front() {
                        self.art.remove(&old);
                    }
                }
            }
            self.art.insert(key, px);
            changed = true;
        }
        changed
    }

    /// 封面缓存键。必须按曲目唯一：专辑名是从目录名猜的，扁平曲库里
    /// 一整个目录都会叫同一个名字，按它缓存会让所有歌共用一张封面。
    fn art_key(tr: &crate::shell::Track) -> &str {
        &tr.path
    }

    fn thumb_index(&mut self, key: &str, size: i32) -> usize {
        let style = art_style(key);
        if let Some(i) = self.thumbs.iter().position(|(k, s, _)| *s == size && *k == style) {
            return i;
        }
        let px = gen_art(style, size, size);
        if self.thumbs.len() >= THUMB_CAP {
            self.thumbs.remove(0);
        }
        self.thumbs.push((style, size, px));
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
            || k.albums != self.album_count
            || k.scanning != host.scanning
            || k.card_ok != host.device.card_ok
            || k.loaded != host.playback.is_loaded()
            || k.playing != host.playback.playing
            || k.title != host.playback.title()
            || k.subtitle != host.playback.subtitle()
            || k.art_key.as_deref() != host.playback.art_key()
            || k.art != host.art().is_some()
            || k.sort != self.sort
            || k.search_mode != self.search_mode
            || k.hist != self.hist.len()
            || k.result_count != self.count()
            || k.searching != self.search_active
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

impl Drop for LibraryApp {
    fn drop(&mut self) {
        self.search_cancel.stop();
        let (lock, cv) = &*self.search_wake;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }
}

impl App for LibraryApp {
    fn id(&self) -> Route {
        Route::Library
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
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
        self.diag_rows_written = 0;
        self.diag_rows_hit = 0;
        let t0 = std::time::Instant::now();
        self.sync(host);
        self.diag_sync_us = t0.elapsed().as_micros() as u64;
        let t_art = std::time::Instant::now();
        self.poll_art();
        self.diag_poll_art_us = t_art.elapsed().as_micros() as u64;
        let t1 = std::time::Instant::now();
        let chrome_glyphs_ready = self.chrome_pending_glyphs.iter().all(|k| font.glyph_ready_key(k));
        let chrome_dirty = self.chrome.is_empty()
            || (chrome_glyphs_ready && !self.chrome_pending_glyphs.is_empty())
            || self.chrome_stale(host);
        if chrome_dirty {
            let _ = font.take_pending_keys();
            self.render_chrome(host, font);
            self.chrome_pending_glyphs = font.take_pending_keys();
        }
        self.diag_chrome_us = t1.elapsed().as_micros() as u64;
        let t2 = std::time::Instant::now();
        if host.tracks.is_empty() {
            // 空状态整屏都在缓存图里，直接贴整屏。
            c.blit(&self.chrome, W as usize);
            self.diag_list_us = t2.elapsed().as_micros() as u64;
            return;
        }
        // 列表区反正每一帧都会被行/格子重新画满，只贴页头（含分段控件）和
        // 底部迷你条，省掉半屏的读带宽——单核上这直接换算成帧时间。
        c.blit_rows(&self.chrome, W as usize, 0, LIST_TOP);
        c.blit_rows(&self.chrome, W as usize, LIST_BOTTOM, H);
        c.rect(0, LIST_TOP, W, LIST_BOTTOM - LIST_TOP, host.th.bg);
        // 不论本帧滚动 1px 还是 30px，只要仍在交互/惯性中，就不能让一行
        // 新汉字的无限栅格化把帧推过 vsync。停止后由 pending_touched 请求
        // 额外帧补全，避免永久占位。
        let scrolling = !matches!(self.drag, LibDrag::None)
            || self.anim.is_some()
            || self.vel != 0;
        font.set_glyph_budget(if scrolling { 1_500 } else { 6_000 });
        if self.group_build.is_some() {
            font.draw_center(c, 0, W, 410, "正在整理音乐分类…", 26.0, host.th.text2, 230);
        } else if self.history_shown() {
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
        if let Some((hit, r, _)) = self.pressed {
            // hit_content 返回的 r.y 已包含当前 scroll，是屏幕坐标。按控件
            // 所在区域裁剪：列表行不能盖到页头/迷你条，页头按钮也不能因
            // 统一使用列表 clip 而完全没有按下反馈。
            if r.y < LIST_TOP {
                c.set_clip(0, 0, W, LIST_TOP);
            } else if r.y >= LIST_BOTTOM {
                c.set_clip(0, LIST_BOTTOM, W, H - LIST_BOTTOM);
            } else {
                c.set_clip(0, LIST_TOP, W, LIST_BOTTOM - LIST_TOP);
            }
            let visible = r.y + r.h > 0 && r.y < H;
            if visible && !matches!(hit, LibHit::Index(_)) {
                c.rrect_alpha(r.x, r.y + 2, r.w, (r.h - 4).max(4), 16, host.th.accent, 28);
            }
            c.clear_clip();
        }
        // 让最后一行淡出到迷你播放条下面
        c.tint_v(LIST_BOTTOM - 28, 28, host.th.bg, 0, 255);
        // 索引条和滚动条占同一条边，有索引时就不画滚动条。
        let t_index = std::time::Instant::now();
        if self.index_shown() {
            self.draw_index(host, c, font);
        } else {
            self.draw_scrollbar(host, c);
        }
        self.diag_index_us = t_index.elapsed().as_micros() as u64;
        self.diag_list_us = t2.elapsed().as_micros() as u64;
    }

    fn touch_down(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        // 每次按下重置惯性采样。
        self.drag_start = now;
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
                x0: x,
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

    fn drag_begin(&mut self, host: &mut Shell, y0: i32, y: i32, now: u64) -> bool {
        self.anim = None;
        self.pressed = None;
        self.drag_start = now;
        self.drag = LibDrag::List {
            x0: host.tx0,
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
                        x0,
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
                x0,
                y0,
                scroll0,
                last_y,
                last_t,
                moved,
            } => {
                let dx = x - x0;
                if !moved && host.gesture_window {
                    let dy0 = y - y0;
                    if dy0.abs() <= 6 && dx.abs() <= 6 {
                        return;
                    }
                    if dy0.abs() <= dx.abs() {
                        // 横向意图不抢给列表；边缘返回已在 Shell 层优先仲裁。
                        self.pressed = None;
                        self.drag = LibDrag::None;
                        return;
                    }
                    self.pressed = None;
                    self.anim = None;
                }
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
                self.drag = LibDrag::List {
                    x0,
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
                // 抬起前手指已经停住超过 90ms：不算甩动。宿主在 up 时
                // 已把 UP 样本计入统一速度窗口；scroll 与手指方向相反。
                if now.saturating_sub(last_t) <= 90 {
                    let v = (-host.gvy).clamp(-400, 400);
                    mag = v.abs();
                    let f = if v < 0 { -fling_dist(mag) } else { fling_dist(mag) };
                    fling = if mag < 4 {
                        0
                    } else {
                        f.clamp(-FLING_CAP, FLING_CAP)
                    };
                    // 调试文件存在性检查与 stderr 写入都不能进入正式抬手路径；
                    // 仅在显式打开诊断时记录，避免遗留空文件改变帧时序。
                    if std::env::var_os("R3_UX_FLINGLOG").is_some() {
                        eprintln!(
                            "fling v={} drag={}ms -> {}",
                            v, dur_ms, fling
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
        // 封面 pending 不是屏幕动画：它只需要主循环短轮询接收结果，
        // 不应驱动 60fps 全列表重绘。
        self.anim.map(|t| !t.done(now)).unwrap_or(false)
            || self.vel != 0
            || self.group_build.is_some()
    }

    fn assets_pending(&self) -> bool {
        !self.art_pending.is_empty() || self.search_active || self.group_build.is_some()
    }

    fn poll_assets(&mut self) -> bool {
        let search_changed = self.poll_song_search();
        self.poll_art() || search_changed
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
        let t0 = std::time::Instant::now();
        self.thumbs.clear();
        self.art.clear();
        self.art_order.clear();
        self.art_negative_order.clear();
        self.art_pending.clear();
        self.row_text.clear();
        for (_, row) in self.song_rows.drain() {
            if self.song_row_pool.len() < SONG_ROW_CAP {
                self.song_row_pool.push(row.px);
            }
        }
        self.song_row_order.clear();
        self.groups_dirty = true;
        let clear_us = t0.elapsed().as_micros();
        let t_sync = std::time::Instant::now();
        self.sync(host);
        if std::env::var_os("R3_UXPROBE").is_some() {
            eprintln!(
                "uxlib stage=tracks_changed clear_us={clear_us} sync_us={} tab={:?}",
                t_sync.elapsed().as_micros(),
                self.tab
            );
        }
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

    fn debug_mem_bytes(&self) -> usize {
        // 只统计像素载荷，不含 String/HashMap 容量和分配器开销。
        let thumb = self.thumbs.iter().map(|(_, _, px)| px.len() * 2).sum::<usize>();
        let art = self.art.values().flatten().map(Vec::len).sum::<usize>() * 2;
        let rows = self.song_rows.values().map(|r| r.px.len() * 2).sum::<usize>();
        thumb + art + rows + self.chrome.len() * 2
    }
}

#[cfg(test)]
mod song_row_cache_tests {
    use super::CachedSongRow;

    fn cached_row(query: &str) -> CachedSongRow {
        CachedSongRow {
            px: Vec::new(),
            art_key: "track.flac".to_string(),
            art_state: true,
            selected: false,
            has_divider: true,
            colors: [1, 2, 3, 4, 5, 6],
            query: query.to_string(),
        }
    }

    #[test]
    fn query_and_visual_state_invalidate_cached_pixels() {
        let row = cached_row("dzq");
        assert!(row.matches("track.flac", true, false, true, [1, 2, 3, 4, 5, 6], "dzq"));
        assert!(!row.matches("track.flac", true, false, true, [1, 2, 3, 4, 5, 6], ""));
        assert!(!row.matches("track.flac", false, false, true, [1, 2, 3, 4, 5, 6], "dzq"));
        assert!(!row.matches("track.flac", true, true, true, [1, 2, 3, 4, 5, 6], "dzq"));
        assert!(!row.matches("track.flac", true, false, false, [1, 2, 3, 4, 5, 6], "dzq"));
        assert!(!row.matches("track.flac", true, false, true, [1, 2, 3, 4, 5, 7], "dzq"));
        assert!(!row.matches("other.flac", true, false, true, [1, 2, 3, 4, 5, 6], "dzq"));
    }
}
