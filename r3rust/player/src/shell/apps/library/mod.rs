//! 音乐库：大标题 + 搜索按钮 + 四个分类（歌曲 / 专辑 / 歌手 / 文件夹）和
//! 底部迷你播放条。
//!
//! 文件划分：
//! - `mod.rs`     App 状态、分组与过滤缓存、滚动惯性、`App` 实现
//! - `group.rs`   专辑 / 歌手 / 文件夹的分组与关键字匹配
//! - `gesture.rs` 命中测试与点击动作
//! - `draw.rs`    页头、分段控件、四个视图、迷你播放条

use crate::canvas::Pixel;
mod draw;
mod detail;
mod focus;
mod sleeve;
mod spine;
mod picks;
mod directory;
mod explore;
mod tags;
use explore::Page as MusicPage;
mod playlists;
mod gesture;
mod group;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::check_fixture_views;

use crate::canvas::Canvas;
use crate::font::Text;
use crate::motion::{coast, ease_out, rubber_scroll, Release, Tween};
use crate::shell::app::App;
use crate::shell::telemetry;
use crate::shell::{gen_art, Rect, Route, Shell, H, W};
use std::sync::Arc;

use group::{
    add_group_indexed, album_of, artist_of, compute_song_view, dir_of, pick_mut, song_id_matches,
    Group, GroupIndex, Scope, SongViewId, Tab, ViewCancel,
};

const TAB_Y: i32 = 118;
const TAB_H: i32 = 66;
const LIST_TOP: i32 = 238;

const SEARCH_TITLE: &str = "搜索音乐库";
const SEARCH_HINT: &str = "数字或拼音首字母，如 397 找邓紫棋";

// Only the fixed text of the initial keyboard and history screen. No user
// input, dictionary lookups, history or album names are kept in this cursor.
#[derive(Default)]
struct SearchLabels {
    line: usize,
    offset: usize,
}

impl Iterator for SearchLabels {
    type Item = (char, u8);

    fn next(&mut self) -> Option<Self::Item> {
        const LABELS: &[(&str, u8)] = &[
            (SEARCH_TITLE, 22), ("取消输入关键字…", 22),
            ("最近搜索 · 0123456789条暂无历史", 20), (SEARCH_HINT, 24),
            ("拼音输入，如 nihao", 20), ("中英删除空格", 19),
            ("Aabcdefghijklmnopqrstuvwxyz", 22),
        ];
        while let Some(&(line, size)) = LABELS.get(self.line) {
            if let Some(ch) = line[self.offset..].chars().next() {
                self.offset += ch.len_utf8();
                return Some((ch, size));
            }
            self.line += 1;
            self.offset = 0;
        }
        None
    }
}

const ROW_H: i32 = 93;
const SONG_SIZE:f32=28.;
pub(crate) const ROW_THUMB: i32 = 64;

fn row_subtitle(tr: &crate::shell::Track) -> &str {
    if tr.artist.is_empty() { tr.album_label() } else { tr.artist.as_ref() }
}

fn row_letters(tr: &crate::shell::Track) -> impl Iterator<Item = (char, u8)> + '_ {
    tr.title.chars().take(24).map(|ch| (ch, SONG_SIZE as u8))
        .chain(row_subtitle(tr).chars().take(28).map(|ch| (ch, 20)))
}

const GROUP_H: i32 = 92;
/// 分类首建在 UI 线程分片执行。192 首/批约为全量 96ms 的 1/26，
/// 避免一次进入专辑/歌手/文件夹就阻塞输入近 100ms。
const GROUP_BUILD_BATCH: usize = 192;

const GRID_M: i32 = 22;
const GRID_GAP: i32 = 20;
const GRID_COLS: i32 = 2;
const GRID_CELL_W: i32 = (W - 2 * GRID_M - (GRID_COLS-1) * GRID_GAP) / GRID_COLS;
const GRID_COVER: i32 = GRID_CELL_W;
const GRID_CELL_H: i32 = GRID_COVER + 69;
const GRID_PITCH: i32 = GRID_CELL_H + 14;

const MINI_H: i32 = 89;
const MINI_Y: i32 = H - 112;
const LIST_BOTTOM: i32 = MINI_Y;

const HEAD_COVER:i32=138;
/// 排序方式（点击循环切换）。
pub(super) const SORT_LABELS: [&str; 4] = ["文件名", "标题", "歌手", "专辑"];
/// 字母索引条宽度。
const INDEX_W: i32 = 26;
/// 最近搜索列表：标题行高度与每行高度。
const HIST_HEAD: i32 = 48;
pub(super) const HIST_ROW: i32 = 64;

/// 缩略封面缓存条数上限（按尺寸分开存，每项约 size² × 4 字节）。
const THUMB_CAP: usize = 24;
/// 不同尺寸的真实封面共用条数与像素上限，优先保留可见项。
const ART_CAP: usize = 32;
// 2.5 MiB of decoded XRGB8888 covers irrespective of the mix of sizes.
const ART_PIXEL_BUDGET:usize=640*1024;
const ART_INFLIGHT: usize = 6;
const NEGATIVE_CAP: usize = 64;
// At most nine partial/full rows when the controls retract, plus four
// predictions. Only the existing six decode slots can be in flight.
const ART_WINDOW: usize = 9 + 4;
#[derive(Default, Clone, Copy)]
struct ArtPlan {
    keys: [u64; ART_WINDOW],
    hints: [bool; ART_WINDOW],
    len: usize,
}

impl ArtPlan {
    fn add(&mut self, key: &str, hint: bool) -> Option<usize> {
        let hash = art_key_hash(key);
        if let Some(i) = self.keys[..self.len].iter().position(|&h| h == hash) {
            // Small circular racks can expose the projected landing album
            // again as a visible neighbour. A real request wins.
            self.hints[i] &= hint;
            return None;
        }
        if self.len == ART_WINDOW { return None; }
        let i = self.len;
        self.keys[i] = hash;
        self.hints[i] = hint;
        self.len += 1;
        Some(i)
    }

    // Only use the hash to schedule work. Cache hits still compare full keys.
    fn rank(&self, job: &ArtJob) -> Option<usize> {
        if !job.planned && job.request.3 != GRID_COVER as usize { return Some(0); }
        self.keys[..self.len].iter().position(|&hash| hash == job.hash)
    }
}

#[derive(Default, Clone, Copy)]
struct ArtWindow {
    plan: Option<ArtPlan>,
    retired_before: u64,
}
type ArtPriority = Arc<std::sync::Mutex<ArtWindow>>;
pub(crate) type ArtRequest = (u64, String, String, usize);
#[derive(Debug)]
struct ArtJob {
    request: ArtRequest,
    hash: u64,
    // A parked library can still serve the queue, desktop or lock screen.
    // Their 64px requests must bypass the last visible list's priority.
    planned: bool,
}
impl From<ArtRequest> for ArtJob {
    fn from(request: ArtRequest) -> Self {
        Self { request, hash: 0, planned: false }
    }
}
/// 结果把请求里的键/路径缓冲一起还回界面线程，供下次请求复用。
pub(crate) type ArtResult = (u64, String, String, Option<Vec<Pixel>>);
type ArtChannels<T = ArtRequest> = (crate::ui_sync::UiSender<T>, crate::ui_sync::UiReceiver<ArtResult>);
type WarmPair = (Vec<Pixel>, Vec<Pixel>);

/// 封面缓存项。键字符串来自预分配池，淘汰时归还池中；
/// 顺序用递增代号维护，避免在界面线程复制键字符串。
struct ArtEntry {
    hash: u64,
    key: String,
    gen: u64,
    px: Option<Vec<Pixel>>,
}

fn art_key_hash(key: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in key.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn art_px_of<'a>(art: &'a [ArtEntry], key: &str) -> Option<&'a Vec<Pixel>> {
    let hash = art_key_hash(key);
    art.iter().find(|e| e.hash == hash && e.key == key).and_then(|e| e.px.as_ref())
}
/// 只缓存完整可见、文字与封面均已稳定的歌曲行。每行约 174 KiB，
/// 10 行约 1.7 MiB。命中后直接复用，不做整表清空。
const SONG_ROW_CAP: usize = 10;
// A fixed ring still covers over twenty viewports without allocating labels
// while scrolling. Cold launches no longer initialise 1024 separate strings.
const ROW_TEXT_CAP: usize = 128;

struct RowText {
    track: usize,
    width: i32,
    labels: (String, String),
}

/// 预分配并提前写入容量范围，把首次触页放在启动阶段，避免滚动时在内存紧张下
/// 因为匿名页首次缺页触发内核回收而卡帧。
fn warmed_string(cap: usize) -> String {
    let mut s = String::with_capacity(cap);
    for _ in 0..cap { s.push(' '); }
    s.clear();
    s
}

impl RowText {
    fn empty() -> RowText {
        RowText {
            track: usize::MAX,
            width: 0,
            // 仅缓存一行省略后的文字，长文本仍可扩容。
            labels: (warmed_string(128), warmed_string(96)),
        }
    }
}

struct CachedSongRow {
    px: Vec<Pixel>,
    art_key: String,
    art_state: bool,
    selected: bool,
    has_divider: bool,
    colors: [Pixel; 6],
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
        colors: [Pixel; 6],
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
    browse: explore::Browse,
    focus_ui:focus::Focus,
    lists:playlists::Lists,
    tab: Tab,
    query: String,
    scope: Option<Scope>,
    scroll: i32,
    vel: i32,
    anim: Option<Release>,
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
    // One receiver per library revision. Replacing it disconnects a stale
    // producer without ever blocking a touch or replacing a partial build.
    prepare_albums: bool,
    prepared_albums: Option<crate::ui_sync::UiReceiver<Vec<Group>>>,
    album_letters: Option<crate::ui_sync::UiReceiver<(char, u8)>>,
    search_labels: Option<SearchLabels>,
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
    artist_sections:Vec<(char,usize)>,
    folder_view: Vec<usize>,
    detail:detail::Detail,
    tree:directory::Tree,
    /// 原型的本地黑胶占位图按尺寸共享，真实封面仍按媒体标识缓存。
    art_paper: i32,
    thumbs: Vec<(i32, Vec<Pixel>)>,
    // 一批预生成的网格与歌曲行默认封面。这里不跨曲库版本传递解码封面、元数据或曲目身份。
    grid_warm: Option<crate::ui_sync::UiReceiver<WarmPair>>,
    thumb_slots: std::collections::HashMap<i32, usize>,
    thumb_next: usize,
    row_thumbs_warmed: bool,
    art_epoch: u64,
    // Includes outstanding requests from older track revisions.
    art_inflight: usize,
    art_priority: ArtPriority,
    art_hints: [u64; ART_WINDOW],
    art_retry: bool,
    /// 专辑封面缩略图（内嵌封面，后台线程读），键见 `art_key`。
    art: Vec<ArtEntry>,
    art_gen: u64,
    art_key_pool: Vec<String>,
    art_path_pool: Vec<String>,
    /// 已经发过请求、还没回来的封面键哈希。
    art_pending: std::collections::HashSet<u64>,
    /// 先断开结果通道，工作线程便可跳过尚未解码的请求。
    art_rx: crate::ui_sync::UiReceiver<ArtResult>,
    /// 后台封面请求：(代次, 缓存键, 曲目路径, 目标边长)。
    art_req: crate::ui_sync::UiSender<ArtJob>,
    /// 歌曲行排版好的文字（标题、`歌手 · 专辑`），按曲目下标懒填充。
    /// 省略号和宽度测量每帧重算一遍在单核上要花掉好几毫秒。
    row_text: Vec<Option<RowText>>,
    /// 绘制热路径复用的临时字符串（封面键、标题、副标题、缩略图源键），
    /// 避免每帧为每个可见单元格做堆分配而与后台线程争用分配器锁。
    draw_key: String,
    draw_name: String,
    draw_sub: String,
    draw_sample: String,
    song_rows: std::collections::HashMap<usize, CachedSongRow>,
    /// 被淘汰歌曲行回收的字符串，复用给新缓存行，避免滚动时界面线程再分配。
    song_row_strings: Vec<(String, String)>,
    song_row_order: std::collections::VecDeque<usize>,
    /// 淘汰行的像素分配不立即还给 allocator：快速滚动时新行大小完全相同，
    /// 复用可避免每出现一行就重新分配和清零。只保留像素，不保留曲目身份。
    song_row_pool: Vec<Vec<Pixel>>,
    /// 当前主题的普通/选中行文字 LUT。旧实现每帧重建 6×256 项；滚动时
    /// 颜色不变，没有必要反复做像素混合。
    row_lut_colors: [Pixel; 6],
    normal_luts: [[Pixel; 256]; 3],
    selected_luts: [[Pixel; 256]; 3],
    row_cache_enabled: bool,
    art_requests_enabled: bool,
    /// 非空时只存页头和紧随其后的迷你条，均为原尺寸。空库含居中提示，保留整屏。
    chrome: Vec<Pixel>,
    chrome_key: ChromeKey,
    reuse_header: bool,
    chrome_pending_glyphs: std::collections::HashSet<crate::font::GlyphKey>,
    /// 上一帧画列表时的滚动偏移，用来判断「正在滚动」以限流字形栅格化。
    drawn_scroll: i32,
    probe: bool,
    album_spans: bool,
    pub(crate) draw_serial: u64,
    pub(crate) album_stages: [u64; 5],
    pub(crate) chrome_rebuilt: bool,
    pub(crate) diag_sync_us: u64,
    pub(crate) diag_poll_art_us: u64,
    pub(crate) diag_chrome_us: u64,
    pub(crate) diag_index_us: u64,
    pub(crate) diag_list_us: u64,
    pub(crate) diag_art_us: u64,
    pub(crate) diag_text_us: u64,
    pub(crate) diag_rows_written: u32,
    pub(crate) diag_rows_hit: u32,
    // The queue includes TF-only predictions. Count unresolved visible song
    // covers or the central jacket separately. -1 means the view wasn't drawn.
    pub(crate) visible_art_pending: i32,
    pub(crate) rack_caption_pending: i32,
    /// 歌手名是否已经注册进拼音词库（曲库加载完只注册一次）。
    words_revision: Option<u64>,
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
    search_worker: std::thread::Thread,
    search_generation: u64,
    search_pending: Option<u64>,
    launch_offset: Option<usize>,
    search_active: bool,
    search_async: bool,
    search_cancel: Arc<ViewCancel>,
    search_bytes: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) search_us: i64,
    pub(crate) search_order_hit: bool,
}

struct SearchRequest {
    id: SongViewId,
    tracks: std::sync::Arc<Vec<crate::shell::Track>>,
}

struct SearchResult {
    id: SongViewId,
    songs: Vec<usize>,
    sections: Vec<(char, usize)>,
    elapsed_us: i64,
    order_hit: bool,
}

/// 共用一块像素缓存，分别跟踪页头和迷你条的可见内容。
#[derive(PartialEq)]
struct ChromeKey {
    dark: bool,
    tab: Tab,
    query: String,
    scope: Option<String>,
    tracks: usize,
    scanning: bool,
    card_ok: bool,
    loaded: bool,
    playing: bool,
    title: String,
    subtitle: String,
    art_key: Option<String>,
    art: bool,
    cover_revision: u64,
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
            scanning: false,
            card_ok: false,
            loaded: false,
            playing: false,
            title: String::new(),
            subtitle: String::new(),
            art_key: None,
            art: false,
            cover_revision: 0,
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
    Favorites,
    Next,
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
    Rack,
    AlbumList,
    Rescan,
    ParentDir, More(usize), Child(usize), ArtistTab(bool), ScopeMenu,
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
    Back { x0: i32, dx: i32 },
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
        x: 0,
        y: MINI_Y,
        w: W,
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
        x: 410,
        y: 44,
        w: 70,
        h: 71,
    }
}

fn clear_rect() -> Rect {
    Rect {
        x: 339,
        y: 44,
        w: 70,
        h: 71,
    }
}

/// The shell can request thumbnails without loading the library or warming
/// its album grid. Each owner has a separate, bounded request/result pair.
pub(crate) fn thumbnail_worker(capacity: usize) -> ArtChannels {
    artwork_worker(capacity, None, None)
}

fn artwork_worker<T: Into<ArtJob> + Send + 'static>(capacity: usize, warm: Option<crate::ui_sync::UiSender<WarmPair>>,
                  priority: Option<ArtPriority>) -> ArtChannels<T> {
    let (art_req, req_rx) = crate::ui_sync::channel::<T>(capacity);
    let (res_tx, art_rx) = crate::ui_sync::channel::<ArtResult>(capacity);
    std::thread::spawn(move || {
        unsafe {
            // 低于字形、音频和界面，但高于可选的整库预热。负载高时
            // 解码线程若被饿死，界面线程的 malloc 会等它持有的分配器锁。
            let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 5);
        }
        if let Some(warm_tx) = warm.filter(|tx| !tx.is_closed()) {
            let grid = gen_art(0, GRID_COVER, GRID_COVER);
            if !warm_tx.is_closed() {
                let rows = gen_art(0, ROW_THUMB, ROW_THUMB);
                let _ = warm_tx.try_send((grid, rows));
            }
        }
        let mut queued = Vec::<ArtJob>::with_capacity(capacity);
        loop {
            if queued.is_empty() {
                let Ok(job) = req_rx.recv() else { break };
                queued.push(job.into());
            }
            // recv() drains queued jobs even after the sender was dropped.
            if res_tx.is_closed() { break; }
            // Read priorities *after* draining: a new job may have arrived
            // with an updated window while this worker was descheduled.
            let window = priority.as_ref().map(|p| {
                queued.extend(req_rx.try_iter().take(capacity.saturating_sub(queued.len())).map(|j| -> ArtJob { j.into() }));
                *p.lock().unwrap_or_else(|e| e.into_inner())
            }).unwrap_or_default();
            let (i, rank) = if let Some(plan) = &window.plan {
                queued.iter().enumerate().map(|(i, job)| (i, plan.rank(job)))
                    .min_by_key(|&(_, rank)| rank).unwrap()
            } else { (0, Some(0)) };
            let job = queued.remove(i);
            let (epoch, key, path, size) = job.request;
            // Release cancelled slots before doing more I/O. A zero-length
            // reply is retryable; only None means a genuine missing cover.
            if rank.is_none() || epoch < window.retired_before {
                if res_tx.send((epoch, key, path, Some(Vec::new()))).is_err() { break; }
                continue;
            }
            let cache_only = job.planned && window.plan.is_some_and(|plan| plan.hints[rank.unwrap()]);
            let timer = telemetry::start();
            // 损坏或异常的封面数据不能让解码线程整个死掉，否则之后再也不会加载。
            let px = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let cover = if cache_only { crate::cover::cached(&path, size) }
                    else { crate::cover::load(&path, size) };
                cover.map(|c| Arc::unwrap_or_clone(c.px))
            }))
            .ok()
            .flatten();
            telemetry::finish(timer, "worker", "cover_decode_resize", epoch, 1,
                              px.as_ref().map_or(0, |p| p.len() * crate::canvas::PIXEL_BYTES), px.is_some());
            let result = if cache_only && px.is_none() { Some(Vec::new()) } else { px };
            if res_tx.send((epoch, key, path, result)).is_err() {
                break;
            }
        }
    });
    (art_req, art_rx)
}

fn prepared_album_count(tracks: &[crate::shell::Track]) -> usize {
    let mut albums = std::collections::HashSet::new();
    for tr in tracks {
        albums.insert((tr.album_label(), if tr.album.is_empty() { "" } else { tr.owner() }));
        if albums.len() > group::PREPARED_ALBUM_LIMIT { break; }
    }
    albums.len()
}

impl LibraryApp {
    pub fn new() -> LibraryApp {
        let (warm_tx, grid_warm) = if std::env::var_os("R3_UX_GRID_WARM").is_none_or(|v| v != "0") {
            let (tx, rx) = crate::ui_sync::channel(1);
            (Some(tx), Some(rx))
        } else { (None, None) };
        let art_priority = ArtPriority::default();
        let (art_req, art_rx) = artwork_worker(ART_INFLIGHT, warm_tx, Some(art_priority.clone()));
        let search_req = std::sync::Arc::new(std::sync::Mutex::new(None));
        let search_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let search_cancel = Arc::new(ViewCancel::new());
        let search_bytes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let search_worker = {
            let req = Arc::clone(&search_req);
            let slot = Arc::clone(&search_slot);
            let cancel = Arc::clone(&search_cancel);
            let bytes = Arc::clone(&search_bytes);
            let masks = std::env::var_os("R3_UX_SEARCH_MASK").is_none_or(|v| v != "0");
            let order = std::env::var_os("R3_UX_RESTORE_ORDER").is_none_or(|v| v != "0");
            let mut cache = group::ViewCache::default();
            let mut run = move || loop {
                if cancel.stopped() { return; }
                let pending: Option<SearchRequest> = req.lock().unwrap_or_else(|e| e.into_inner()).take();
                let Some(request) = pending else {
                    // unpark retains one token if a request or shutdown arrives
                    // between the empty check and park. Never park with a lock.
                    std::thread::park();
                    continue;
                };
                let generation = request.id.generation;
                if cancel.cancelled(ViewCancel::key(generation)) {
                    continue;
                }
                let start = std::time::Instant::now();
                let timer = telemetry::start();
                let full = request.id.query.is_empty() && request.id.scope.is_none();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    #[cfg(test)]
                    if request.id.query == "\0panic-worker" { panic!("test worker panic"); }
                    cache.run(&request.tracks, &request.id, &cancel, order)
                }));
                telemetry::finish(timer, "worker", "search_build", generation, request.tracks.len(),
                                  cache.bytes(), matches!(&result, Ok(Some(_))));
                let result = match result {
                    Ok(Some((songs, sections, order_hit))) => Ok(SearchResult {
                        id: request.id,
                        songs,
                        sections,
                        elapsed_us: start.elapsed().as_micros() as i64,
                        order_hit,
                    }),
                    // 过期/取消结果不入槽。新请求可能正在计算，不能用旧 Err
                    // 触发 UI 同步回退；UI 的完整 ID 校验是第二道防线。
                    Ok(None) => continue,
                    Err(_) => Err(generation),
                };
                let can_warm = full && masks && result.is_ok();
                bytes.store(cache.bytes(), std::sync::atomic::Ordering::Relaxed);
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                // Publish first. New input interrupts the optional warmup.
                if can_warm {
                    let warm = telemetry::start();
                    // The first visible sort is interactive. Building search
                    // masks for the entire card after publishing that result
                    // must yield to the newly visible letters and covers.
                    #[cfg(target_arch = "mips")]
                    unsafe { let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 12); }
                    cache.warm(&request.tracks, generation, &cancel);
                    #[cfg(target_arch = "mips")]
                    unsafe { let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 0); }
                    telemetry::finish(warm, "worker", "letter_masks", generation,
                                      request.tracks.len(), cache.bytes(), !cancel.cancelled(ViewCancel::key(generation)));
                    bytes.store(cache.bytes(), std::sync::atomic::Ordering::Relaxed);
                }
            };
            std::thread::spawn(move || {
                // Reopening after startup must not inherit the UI's nice -12.
                unsafe { let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 0); }
                run()
            }).thread().clone()
        };
        let lib = LibraryApp {
            lists:Default::default(),
            browse:Default::default(),
            focus_ui:Default::default(),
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
            prepare_albums: std::env::var_os("R3_UX_ALBUM_INDEX").is_none_or(|v| v != "0"),
            prepared_albums: None,
            album_letters: None,
            search_labels: std::env::var_os("R3_UX_KEY_WARM").is_none_or(|v| v != "0")
                .then(SearchLabels::default),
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
            artist_sections:Vec::new(),
            folder_view: Vec::new(),
            detail:Default::default(),
            tree:Default::default(),
            art_paper: 0,
            thumbs: Vec::with_capacity(THUMB_CAP),
            grid_warm,
            thumb_slots: std::collections::HashMap::with_capacity(THUMB_CAP * 2),
            thumb_next: 0,
            row_thumbs_warmed: false,
            art_epoch: 0,
            art_inflight: 0,
            art_priority,
            art_hints: [0; ART_WINDOW],
            art_retry: false,
            row_text: (0..ROW_TEXT_CAP).map(|_| Some(RowText::empty())).collect(),
            draw_key: warmed_string(384),
            draw_name: warmed_string(384),
            draw_sub: warmed_string(384),
            draw_sample: warmed_string(384),
            song_rows: std::collections::HashMap::with_capacity(SONG_ROW_CAP + 4),
            song_row_strings: (0..SONG_ROW_CAP)
                .map(|_| (warmed_string(384), warmed_string(48))).collect(),
            song_row_order: std::collections::VecDeque::with_capacity(SONG_ROW_CAP),
            song_row_pool: Vec::with_capacity(SONG_ROW_CAP),
            row_lut_colors: [Pixel::MAX; 6],
            normal_luts: [[0; 256]; 3],
            selected_luts: [[0; 256]; 3],
            row_cache_enabled: std::env::var_os("R3_UX_ROWCACHE").is_none_or(|v| v != "0"),
            art_requests_enabled: std::env::var_os("R3_UX_ART").is_none_or(|v| v != "0"),
            chrome: Vec::new(),
            chrome_key: ChromeKey::empty(),
            reuse_header: std::env::var_os("R3_UX_HEADER").is_none_or(|v| v != "0"),
            chrome_pending_glyphs: std::collections::HashSet::with_capacity(64),
            drawn_scroll: 0,
            album_spans: std::env::var_os("R3_UX_ALBUM_SPANS").is_none_or(|v| v != "0"),
            probe: std::env::var_os("R3_UXPROBE").is_some(),
            draw_serial: 0,
            album_stages: [0; 5],
            chrome_rebuilt: false,
            diag_sync_us: 0,
            diag_poll_art_us: 0,
            diag_chrome_us: 0,
            diag_index_us: 0,
            diag_list_us: 0,
            diag_art_us: 0,
            diag_text_us: 0,
            diag_rows_written: 0,
            diag_rows_hit: 0,
            visible_art_pending: -1,
            rack_caption_pending: -1,
            words_revision: None,
            scope_return: None,
            sort: 0,
            sections: Vec::new(),
            search_mode: false,
            hist: Vec::new(),
            search_req,
            search_slot,
            search_worker,
            search_generation: 0,
            search_pending: None,
            launch_offset: None,
            search_active: false,
            search_async: std::env::var_os("R3_UX_INDEX").is_none_or(|v| v != "0"),
            search_cancel,
            search_bytes,
            search_us: -1,
            search_order_hit: false,
            art: Vec::with_capacity(ART_CAP + NEGATIVE_CAP),
            art_gen: 0,
            art_key_pool: (0..ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8)
                .map(|_| warmed_string(384)).collect(),
            art_path_pool: (0..ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8)
                .map(|_| warmed_string(384)).collect(),
            art_pending: std::collections::HashSet::with_capacity(ART_INFLIGHT + 4),
            art_req,
            art_rx,
        };
        lib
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
            let dir = if mask & FOLDER != 0 {
                dir_of(&tr.path)
            } else {
                String::new()
            };
            let album = if mask & (ALBUM | ARTIST) != 0 {
                album_of(tr)
            } else {
                String::new()
            };
            let artist = if mask & (ALBUM | ARTIST) != 0 {
                artist_of(tr)
            } else {
                ""
            };
            if mask & ALBUM != 0 {
                let id = add_group_indexed(
                    &mut self.albums,
                    &mut build.album_index,
                    &tr.album_id(),
                    &album,
                    tr.owner(),
                    &tr.path,
                );
                let album = &mut self.albums[id];
                album.seconds = album.seconds.saturating_add(tr.seconds);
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
        if self.words_revision == Some(host.tracks_revision)
            || (self.words_revision.is_none() && host.tracks.is_empty()) {
            return;
        }
        self.words_revision = Some(host.tracks_revision);
        let tracks = host.tracks.clone();
        let prepare = if self.prepare_albums && self.group_build_chunked
            && (256..=group::PREPARED_TRACK_LIMIT).contains(&tracks.len())
            && self.tab != Tab::Albums {
            let (tx, rx) = crate::ui_sync::channel(1);
            self.prepared_albums = Some(rx);
            Some(tx)
        } else { None };
        let letters = if prepare.is_some()
            && std::env::var_os("R3_UX_GRID_TEXT").is_none_or(|v| v != "0") {
            let (tx, rx) = crate::ui_sync::channel(192);
            self.album_letters = Some(rx);
            Some(tx)
        } else { None };
        // Sorting and tokenising the library must stay off the input thread.
        crate::shell::input::replace_user_words(move || {
            let mut items = Vec::new();
            let mut artists: Vec<_> = tracks.iter().map(artist_of).filter(|a| !a.is_empty()).collect();
            artists.sort_unstable();
            artists.dedup();
            items.extend(artists.into_iter().map(|a| (a.to_owned(), true)));
            let mut titles: Vec<_> = tracks.iter().map(|t| t.title.as_str()).filter(|s| !s.is_empty()).collect();
            titles.sort_unstable();
            titles.dedup();
            items.extend(titles.into_iter().map(|s| (s.to_owned(), false)));
            let mut albums: Vec<_> = tracks.iter().map(|t| album_of(t)).filter(|a| !a.is_empty()).collect();
            if let Some(tx) = prepare.filter(|tx| !tx.is_closed()) {
                let timer = telemetry::start();
                // This count is used only for speculative album grouping.
                // Never walk the whole card on a launch or rescan frame.
                let count = prepared_album_count(&tracks);
                let prepared = group::prepare_albums(&tracks, &albums, count);
                telemetry::finish(timer, "worker", "album_groups", 0, count, 0, prepared.is_some());
                if let Some(groups) = prepared {
                    if let Some(hints) = letters {
                        // Only the first visible rows. No pixels or strings
                        // are retained in this hint channel.
                        for group in groups.iter().take(9) {
                            for ch in group.name.chars().take(10).chain(['…']) {
                                let _ = hints.try_send((ch, 20));
                            }
                            let sub = format!("{} 首 · ", group.count);
                            let artist = group.extra.first().map(String::as_str).unwrap_or("");
                            for ch in sub.chars().chain(artist.chars()).take(9).chain(['…']) {
                                let _ = hints.try_send((ch, 17));
                            }
                        }
                    }
                    let _ = tx.try_send(groups);
                }
            }
            albums.sort_unstable();
            albums.dedup();
            items.extend(albums.into_iter().map(|a| (a, false)));
            items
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
        if self.groups_built&4!=0 && (self.tab==Tab::Folders||self.tree.path.is_none()){
            if !q.is_empty(){self.tree=Default::default()}
            if self.tree.tracks.is_empty(){self.tree.prepare(host)}
            if q.is_empty(){
                if let Some(root)=host.library_root.as_deref(){self.tree.start_at(root)}
            }
            self.tree.rebuild(&self.folders,&self.folder_view);
            self.chrome_key=ChromeKey::empty();
            // The initial folder pass may need many frames. Resolve the
            // deep link once, after publishing all (including nested) groups.
            if let Some(target)=self.tree.target.take(){
                let dir=std::path::Path::new(&target);
                while let Some(i)=self.tree.rows.iter().position(|r|dir.starts_with(&r.key)){
                    self.open_dir(i);
                }
                self.reset_scroll();
                self.chrome_key=ChromeKey::empty();
            }
        }
        self.artist_sections.clear();
        let artists=&self.artists;
        self.artist_view.sort_by_cached_key(|&i|group::sort_key_of(&artists[i].name));
        for (pos,&i) in self.artist_view.iter().enumerate(){
            let ch=artists[i].name.chars().next().map(crate::shell::input::pinyin_initial)
                .filter(char::is_ascii_alphabetic).map(|c|c.to_ascii_uppercase()).unwrap_or('#');
            if self.artist_sections.last().is_none_or(|s|s.0!=ch){self.artist_sections.push((ch,pos))}
        }
        if let Some(order)=self.browse.order {self.order_albums(order)}
    }

    fn publish_song_result(&mut self, songs: Vec<usize>, sections: Vec<(char, usize)>) {
        self.songs = songs;
        self.sections = sections;
        // Sorting can complete in sync(), in the asset poll or in the
        // launch callback. In each case the first visible rows need warming.
        self.launch_offset = Some(0);
        self.search_pending = None;
        self.search_active = false;
        self.views_dirty = true;
        let max = self.max_scroll();
        self.scroll = self.scroll.clamp(0, max);
    }

    fn start_song_search(&mut self, host: &Shell, q: String) {
        self.search_us = -1;
        self.search_order_hit = false;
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
        self.launch_offset = None;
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
            self.search_us = us as i64;
            if std::env::var_os("R3_UX_STALL").is_some() && std::env::var_os("R3_PROF_VERBOSE").is_some() && us > 8_000 {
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
        self.search_worker.unpark();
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
        let outcome = match self.search_slot.try_lock() {
            Ok(mut slot) => slot.take(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().take(),
        };
        let Some(outcome) = outcome else {
            return false;
        };
        match outcome {
            Ok(result) => {
                if !song_id_matches(&self.songs_id, &result.id) {
                    // 只丢弃旧结果；当前请求仍在计算，不能清掉它的 pending。
                    return false;
                }
                self.search_us = result.elapsed_us;
                self.search_order_hit = result.order_hit;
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
        if self.groups_dirty {
            self.prepared_albums = None;
            self.album_letters = None;
            self.albums.clear();
            self.artists.clear();
            self.folders.clear();
            self.groups_built = 0;
            self.group_build = None;
            self.songs_cache_dirty = true;
            self.views_dirty = true;
            changed = true;
        }
        self.register_words(host);
        let needed = Self::group_bit(self.tab);
        if self.group_build.as_ref().is_some_and(|build| build.mask != needed) {
            // 离开正在构建的分类后不再消耗 CPU，也不让它驱动歌曲页重绘。
            self.group_build = None;
        }
        if needed != 0 && self.groups_built & needed == 0 {
            let t = std::time::Instant::now();
            let timer = telemetry::start();
            let prepared = if self.tab == Tab::Albums && self.group_build.is_none() {
                self.album_letters = None;
                self.prepared_albums.take().and_then(|rx| rx.try_recv().ok())
            } else { None };
            let complete = if let Some(albums) = prepared {
                self.albums = albums;
                true
            } else if self.group_build_chunked {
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
            telemetry::finish(timer, "ui", "group_batch", host.tracks_revision,
                              self.group_build.as_ref().map_or(host.tracks.len(), |b| b.next_track), 0, true);
            if std::env::var_os("R3_UX_STALL").is_some() && std::env::var_os("R3_PROF_VERBOSE").is_some() && groups_us > 8_000 {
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
            self.sync_detail(host);
            let views_us = t.elapsed().as_micros();
            if std::env::var_os("R3_UX_STALL").is_some() && std::env::var_os("R3_PROF_VERBOSE").is_some() && views_us > 8_000 {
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

    /// 排序按钮区域（统计信息行右端，仅在未过滤时显示）。
    pub(super) fn sort_rect() -> Rect {
        Rect {
            x: 339,
            y: 44,
            w: 70,
            h: 71,
        }
    }

    /// 字母索引条区域。
    pub(super) fn index_rect(&self)->Rect{
        let top=self.view_top()+4;
        let height=(self.view_bottom()-top-4).min(self.index_sections().len() as i32*35);
        Rect{x:W-48,y:top+(self.view_bottom()-top-height)/2,w:48,h:height}
    }

    fn content_h(&self) -> i32 {
        if self.in_detail(){return self.detail_height()}
        match self.tab {
            Tab::Songs => {
                if self.history_shown() {
                    // 第 0 行是「输入关键字」，后面是历史条目。
                    HIST_HEAD + (self.hist.len() as i32 + 1) * HIST_ROW
                } else {
                    self.songs.len() as i32 * ROW_H
                }
            }
            Tab::Albums => {
                if self.browse.album_list{return self.album_view.len() as i32 * GROUP_H}
                let rows = (self.album_view.len() as i32 + GRID_COLS - 1) / GRID_COLS;
                rows * GRID_PITCH - 14
            }
            Tab::Artists => self.artist_view.len() as i32 * GROUP_H,
            Tab::Folders => self.tree.rows.len() as i32 * GROUP_H+if self.tree.direct().is_empty(){0}else{72+self.tree.direct().len()as i32*ROW_H},
        }
    }

    fn list_top(&self)->i32 {
        if self.in_detail(){return 118}
        if self.history_shown(){return LIST_TOP}
        match self.tab{
            Tab::Folders if self.tree.parents.is_empty()=>TAB_Y+TAB_H,
            Tab::Artists=>184,
            Tab::Albums if self.browse.album_list=>184,
            Tab::Albums=>204,
            _=>LIST_TOP,
        }
    }
    fn max_scroll(&self) -> i32 {
        (self.content_h() - (self.view_bottom() - self.list_top())).max(0)
    }

    fn count(&self) -> usize {
        match self.tab {
            Tab::Songs => self.songs.len(),
            Tab::Albums => self.album_view.len(),
            Tab::Artists => self.artist_view.len(),
            Tab::Folders => self.tree.rows.len()+self.tree.direct().len(),
        }
    }

    // Reuse the stale row itself or evict before copying. This bounds the
    // active rows and spare pixel buffers together to SONG_ROW_CAP.
    fn take_row_storage(&mut self, gi: usize) -> (Vec<Pixel>, String, String) {
        if let Some(row) = self.song_rows.remove(&gi) {
            self.song_row_order.retain(|&id| id != gi);
            return (row.px, row.art_key, row.query);
        }
        if self.song_rows.len() == SONG_ROW_CAP {
            let oldest = self.song_row_order.pop_front().unwrap();
            let row = self.song_rows.remove(&oldest).unwrap();
            telemetry::count("evict", "song_row", self.art_epoch, 1,
                row.px.len() * crate::canvas::PIXEL_BYTES);
            return (row.px, row.art_key, row.query);
        }
        let px = self.song_row_pool.pop()
            .unwrap_or_else(|| vec![Pixel::default(); (W * ROW_H) as usize]);
        let (key, query) = self.song_row_strings.pop().unwrap();
        (px, key, query)
    }

    fn invalidate_song_rows_for_art(&mut self, key: &str) {
        let mut stale = [0usize; SONG_ROW_CAP + 4];
        let mut n = 0;
        for (gi, row) in &self.song_rows {
            if row.art_key == key && n < stale.len() {
                stale[n] = *gi;
                n += 1;
            }
        }
        for &gi in &stale[..n] {
            if let Some(old) = self.song_rows.remove(&gi) {
                self.song_row_pool.push(old.px);
                self.song_row_strings.push((old.art_key, old.query));
            }
            if let Some(pos) = self.song_row_order.iter().position(|k| *k == gi) {
                self.song_row_order.remove(pos);
            }
        }
    }

    /// 收后台线程读回来的真实封面。
    fn art_entry(&self, key: &str) -> Option<&ArtEntry> {
        let hash = art_key_hash(key);
        self.art.iter().find(|e| e.hash == hash && e.key == key)
    }

    fn art_contains(&self, key: &str) -> bool {
        self.art_entry(key).is_some()
    }

    fn art_px(&self, key: &str) -> Option<&Vec<Pixel>> {
        art_px_of(&self.art, key)
    }

    fn poll_art(&mut self) -> bool {
        let mut changed = std::mem::take(&mut self.art_retry);
        while let Ok((epoch, key, path, px)) = self.art_rx.try_recv() {
            self.art_inflight = self.art_inflight.saturating_sub(1);
            if self.art_path_pool.len() < ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8 {
                if path.capacity() >= 256 { self.art_path_pool.push(path); }
            }
            // Draining stale work releases bounded channel capacity, so retry visible requests.
            if epoch != self.art_epoch {
                telemetry::count("discard", "cover", epoch, 1, 0);
                if key.capacity() >= 256 { self.art_key_pool.push(key); }
                changed = true;
                continue;
            }
            self.art_pending.remove(&art_key_hash(&key));
            if px.as_ref().is_some_and(Vec::is_empty) {
                if key.capacity() >= 256 { self.art_key_pool.push(key); }
                changed = true;
                continue;
            }
            self.invalidate_song_rows_for_art(&key);
            let px = px.filter(|v| v.len() <= ART_PIXEL_BUDGET);
            self.art_gen = self.art_gen.wrapping_add(1);
            let gen = self.art_gen;
            let hash = art_key_hash(&key);
            // 重复键（极少见）先移除旧项并回收旧键。
            if let Some(pos) = self.art.iter().position(|e| e.hash == hash && e.key == key) {
                let old = self.art.swap_remove(pos);
                if old.key.capacity() >= 256 { self.art_key_pool.push(old.key); }
            }
            self.art.push(ArtEntry { hash, key, gen, px });
            let mut pos_count = self.art.iter().filter(|e| e.px.is_some()).count();
            let mut pixels: usize = self.art.iter().filter_map(|e| e.px.as_ref()).map(Vec::len).sum();
            while pos_count > ART_CAP || pixels > ART_PIXEL_BUDGET {
                let Some((idx, _)) = self.art.iter().enumerate()
                    .filter(|(_, e)| e.px.is_some())
                    .min_by_key(|(_, e)| e.gen) else { break; };
                let old = self.art.swap_remove(idx);
                if let Some(buf) = old.px {
                    pixels = pixels.saturating_sub(buf.len());
                }
                pos_count -= 1;
                telemetry::count("evict", "cover", epoch, 1, 0);
                self.invalidate_song_rows_for_art(&old.key);
                if old.key.capacity() >= 256 { self.art_key_pool.push(old.key); }
            }
            let mut neg_count = self.art.len() - pos_count;
            while neg_count > NEGATIVE_CAP {
                let Some((idx, _)) = self.art.iter().enumerate()
                    .filter(|(_, e)| e.px.is_none())
                    .min_by_key(|(_, e)| e.gen) else { break; };
                let old = self.art.swap_remove(idx);
                neg_count -= 1;
                telemetry::count("evict", "missing_cover", epoch, 1, 0);
                self.invalidate_song_rows_for_art(&old.key);
                if old.key.capacity() >= 256 { self.art_key_pool.push(old.key); }
            }
            changed = true;
        }
        changed
    }

    // Song rows use the unmodified path (no allocation on a hit). A NUL cannot
    // occur in a file path, so the other sizes never alias a row or each other.
    fn sized_key(path: &str, size: i32) -> String {
        format!("{size}\0{path}")
    }

    fn request_art(&mut self, key: &str, path: &str, size: i32) {
        self.queue_art(key, path, size, None);
    }

    fn publish_plan(&mut self, plan: ArtPlan) -> bool {
        // The worker takes a copy before touching the card. A contended
        // lock must not strand a still viewport without a future redraw.
        let Ok(mut window) = self.art_priority.try_lock() else {
            self.art_retry = true;
            return false;
        };
        window.plan = Some(plan);
        drop(window);
        let old = self.art_hints;
        self.art_hints = std::array::from_fn(|i| {
            if plan.hints[i] && old.contains(&plan.keys[i]) { plan.keys[i] } else { 0 }
        });
        // Promote only visible hits, never predictions. Reversing a flick
        // must not evict the current centre while loading the opposite side.
        for entry in &mut self.art {
            if plan.keys[..plan.len].iter().enumerate().any(|(i, &h)| !plan.hints[i] && h == entry.hash) {
                self.art_gen = self.art_gen.wrapping_add(1);
                entry.gen = self.art_gen;
            }
        }
        true
    }

    fn queue_art(&mut self, key: &str, path: &str, size: i32, place: Option<(&ArtPlan, usize)>) {
        let hash = place.map_or_else(|| art_key_hash(key), |(plan, i)| plan.keys[i]);
        if !self.art_requests_enabled || path.is_empty() || self.art_inflight >= ART_INFLIGHT
            || self.art_pending.contains(&hash)
            || self.art.iter().any(|e| e.hash == hash && e.key == key)
            || place.is_some_and(|(p, i)| p.hints[i] && self.art_hints[i] == hash) {
            return;
        }
        let mut key_buf = self.art_key_pool.pop().unwrap_or_else(|| String::with_capacity(384));
        let mut path_buf = self.art_path_pool.pop().unwrap_or_else(|| String::with_capacity(384));
        key_buf.clear();
        key_buf.push_str(key);
        path_buf.clear();
        path_buf.push_str(path);
        let job = ArtJob {
            request: (self.art_epoch, key_buf, path_buf, size as usize),
            hash,
            planned: place.is_some(),
        };
        match self.art_req.try_send(job) {
            Ok(()) => {
                self.art_inflight += 1;
                self.art_pending.insert(hash);
                if let Some((plan, i)) = place {
                    if plan.hints[i] { self.art_hints[i] = hash; }
                }
            }
            Err(err) => {
                let job = match err {
                    crate::ui_sync::TrySendError::Full(r) => { self.art_retry = true; r }
                    crate::ui_sync::TrySendError::Disconnected(r) => r,
                };
                let (_, key_buf, path_buf, _) = job.request;
                self.art_key_pool.push(key_buf);
                self.art_path_pool.push(path_buf);
            }
        }
    }

    fn request_song_art(&mut self, host: &Shell) {
        if !self.art_requests_enabled { return; }
        let first = self.view_scroll().max(0) / ROW_H;
        let end = ((self.scroll + self.view_bottom() - LIST_TOP + ROW_H - 1).max(0) / ROW_H)
            .min(self.songs.len() as i32);
        let travel = self.anim.map_or(self.scroll - self.drawn_scroll, |a| a.to - self.scroll);
        let mut plan = ArtPlan::default();
        let mut tracks = [0; ART_WINDOW];
        let mut add = |row: i32, hint| {
            let Some(&gi) = self.songs.get(row as usize) else { return };
            if let Some(i) = plan.add(&host.tracks[gi].path, hint) { tracks[i] = gi; }
        };
        // The newly entering edge has the longest remaining time on screen.
        for j in first..end {
            add(if travel > 0 { end - 1 - (j - first) } else { j }, false);
        }
        if end > first && !host.rendering_snapshot() {
            let dir = if travel < 0 { -1 } else { 1 };
            let next = if dir < 0 { first - 1 } else { end };
            add(next, true);
            if let Some(a) = self.anim {
                let center = (self.view_top() + self.view_bottom()) / 2 - LIST_TOP;
                add((a.to + center) / ROW_H, true);
            }
            add(next + dir, true);
            if travel != 0 { add(next + 2 * dir, true); }
        }
        if !self.publish_plan(plan) { return; }
        for (i, &gi) in tracks[..plan.len].iter().enumerate() {
            if self.art_inflight >= ART_INFLIGHT { break; }
            let path = &host.tracks[gi].path;
            self.queue_art(path, path, ROW_THUMB, Some((&plan, i)));
        }
    }

    fn clear_sleeves_and_rows(&mut self) {
        self.thumbs.clear();
        self.thumb_slots.clear();
        self.thumb_next = 0;
        self.row_thumbs_warmed = false;
        self.chrome_key = ChromeKey::empty();
        for (_, row) in self.song_rows.drain() {
            self.song_row_pool.push(row.px);
            self.song_row_strings.push((row.art_key, row.query));
        }
        self.song_row_order.clear();
    }

    fn thumb_index(&mut self, size: i32) -> usize {
        let slot = self.thumb_slots.get(&size);
        telemetry::Cache::Thumbs.lookup(slot.is_some());
        if let Some(&i) = slot { return i; }
        self.insert_thumb(size, gen_art(self.art_paper, size, size))
    }

    fn take_grid_warmup(&mut self) {
        let Some(rx) = self.grid_warm.as_ref() else { return; };
        let result = rx.try_recv();
        if matches!(result, Err(crate::ui_sync::TryRecvError::Empty)) { return; }
        self.grid_warm = None;
        if let Ok((grid, rows)) = result {
            for (size, pixels) in [(GRID_COVER, grid), (ROW_THUMB, rows)] {
                if !self.thumb_slots.contains_key(&size) {
                    self.insert_thumb(size, pixels);
                }
            }
        }
    }

    fn insert_thumb(&mut self, size: i32, pixels: Vec<Pixel>) -> usize {
        let thumb = (size, pixels);
        let i = self.thumb_next;
        if self.thumbs.len() == THUMB_CAP {
            telemetry::count("evict", "thumb", self.art_epoch, 1, 0);
            let old = std::mem::replace(&mut self.thumbs[i], thumb);
            self.thumb_slots.remove(&old.0);
        } else {
            self.thumbs.push(thumb);
        }
        self.thumb_slots.insert(size, i);
        self.thumb_next = (i + 1) % THUMB_CAP;
        i
    }

    pub(crate) fn search_cache_bytes(&self) -> usize {
        self.search_bytes.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn record_cache_sizes(&self) {
        let items = self.row_text.iter().flatten();
        let strings = items.clone().map(|r| r.labels.0.capacity()+r.labels.1.capacity()).sum::<usize>();
        telemetry::count("cache", "row_text", self.art_epoch, items.count(),
            self.row_text.capacity()*std::mem::size_of::<Option<RowText>>() + strings);
        telemetry::count("cache", "song_rows", self.art_epoch, self.song_rows.len(),
            self.song_rows.values().map(|r| r.px.len() * crate::canvas::PIXEL_BYTES).sum());
        telemetry::count("cache", "row_pool", self.art_epoch, self.song_row_pool.len(),
            self.song_row_pool.iter().map(|p| p.capacity() * crate::canvas::PIXEL_BYTES).sum());
        let covers = self.art.iter().filter(|e| e.px.is_some()).count();
        telemetry::count("cache", "covers", self.art_epoch, covers,
            self.art.iter().filter_map(|e| e.px.as_ref()).map(|p| p.len() * crate::canvas::PIXEL_BYTES).sum());
        telemetry::count("cache", "missing_covers", self.art_epoch, self.art.len() - covers, 0);
        telemetry::count("cache", "thumbs", self.art_epoch, self.thumbs.len(),
            self.thumbs.iter().map(|t| t.1.len() * crate::canvas::PIXEL_BYTES).sum());
        telemetry::count("queue", "covers", self.art_epoch, self.art_inflight, 0);
        telemetry::count("queue", "search", self.search_generation, usize::from(self.search_active), 0);
        telemetry::count("cache", "search_index", self.search_generation,
            usize::from(self.search_cache_bytes()>0), self.search_cache_bytes());
        telemetry::count("cache", "song_view", self.search_generation, self.songs.len(),
            self.songs.capacity()*std::mem::size_of::<usize>() +
            self.sections.capacity()*std::mem::size_of::<(char,usize)>());
    }

    pub(crate) fn frame_state(&self) -> [i64; 11] {
        [self.tab as i64, self.scroll as i64, self.max_scroll() as i64, self.count() as i64,
         self.search_generation as i64, self.search_active as i64, (self.query == "dzq") as i64,
         self.group_build.is_some() as i64, self.art_inflight as i64,
         self.debug_mem_bytes() as i64, self.scope.is_some() as i64]
    }

    fn reset_scroll(&mut self) {
        self.focus_ui=Default::default();
        self.scroll = 0;
        self.vel = 0;
        self.anim = None;
    }

    fn leave_filter(&mut self) {
        self.focus_ui=Default::default();
        // A detail page temporarily shows Songs, but the saved scroll belongs
        // to the source tab. Clamp only after sync has rebuilt that view.
        self.touch_cancel();
        if self.tab==Tab::Folders && !self.query.is_empty(){self.tree=Default::default()}
        self.detail=Default::default();
        if let Some(scope) = self.scope.take() {
            self.tab = scope.tab;
        }
        self.query.clear();
        self.search_mode = false;
        self.views_dirty = true;
        self.scroll = self.scope_return.take().unwrap_or(0).max(0);
        self.browse.return_from_album();
    }

    /// 取（必要时排版）某一行的标题与副标题。
    fn row_text(&mut self, gi: usize, tr: &crate::shell::Track, width: i32, font: &mut Text) -> &(String, String) {
        // 固定环槽：所有槽位构造时已带标签字符串容量，滚动进新行只重写内容，
        // 界面线程不会在分配器锁上与后台线程发生优先级反转。
        let slot = gi % ROW_TEXT_CAP;
        let hit = self.row_text[slot].as_ref().is_some_and(|r| r.track == gi && r.width == width);
        telemetry::Cache::RowText.lookup(hit);
        if !hit {
            let timer = telemetry::start();
            // 直接借用专辑标签，不在界面线程为缺歌手曲目分配临时 String。
            let sub_src = row_subtitle(tr);
            if let Some(r) = self.row_text[slot].as_mut() {
                if r.track != usize::MAX {
                    telemetry::count("evict", "row_text", self.art_epoch, 1, 0);
                }
                r.track = gi;
                r.width = width;
                font.ellipsize_into(&tr.title, SONG_SIZE, width, &mut r.labels.0);
                font.ellipsize_into(sub_src, 20.0, width, &mut r.labels.1);
            }
            let labels = &self.row_text[slot].as_ref().unwrap().labels;
            telemetry::finish(timer, "ui", "row_layout", self.art_epoch, 1,
                labels.0.len()+labels.1.len(), true);
        }
        &self.row_text[slot].as_ref().unwrap().labels
    }

    /// 播放变化不影响页头、标签或统计行。
    fn header_stale(&self, host: &Shell) -> bool {
        let k = &self.chrome_key;
        self.chrome.is_empty()
            || k.dark != host.th.dark
            || k.tab != self.tab
            || k.query != self.query
            || k.scope.as_deref() != self.scope.as_ref().map(|s| s.key.as_str())
            || k.tracks != host.tracks.len()
            || k.scanning != host.scanning
            || k.card_ok != host.device.card_ok
            || k.sort != self.sort
            || k.search_mode != self.search_mode
            || k.hist != self.hist.len()
            || k.result_count != self.count()
            || k.searching != self.search_active
    }

    fn mini_stale(&self, host: &Shell) -> bool {
        let k = &self.chrome_key;
        k.cover_revision != host.cover_revision
            || k.loaded != host.playback.is_loaded()
            || k.playing != host.playback.playing
            || k.title != host.playback.title()
            || k.subtitle != host.playback.subtitle()
            || k.art_key.as_deref() != host.playback.art_key()
            || k.art != host.art().is_some()
    }

    /// 是否显示右侧字母索引：只在未进详情、且按字母序排列的歌曲列表里出现。
    fn index_sections(&self)->&[(char,usize)]{
        if self.tab==Tab::Artists{&self.artist_sections}else{&self.sections}
    }
    fn index_row(&self)->i32{if self.tab==Tab::Artists{GROUP_H}else{ROW_H}}
    fn index_size(&self) -> u8 {
        // Only the anchors move during the header transition. Intermediate
        // sizes would each trigger another pass over the entire alphabet.
        let n = (self.index_sections().len() as i32).max(1);
        let cell = self.index_rect().h / n;
        let compact = (LIST_BOTTOM - self.list_top() - 8) / n;
        let size = if self.focus_ui.moving() { compact.min(cell) } else { cell };
        (size - 1).clamp(11, 18) as u8
    }
    pub(super) fn index_shown(&self) -> bool {
        if self.tab==Tab::Artists{return !self.history_shown() && self.artist_sections.len()>1 && self.group_build.is_none()}
        self.tab == Tab::Songs
            && self.sort != 0
            && self.sections.len() > 1
            && self.scope.is_none()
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
        // The UI must not join a worker or wait on its wake mutex. Dropping
        // the artwork channel endpoints also wakes a blocked recv/send.
        self.search_cancel.stop();
        self.search_worker.unpark();
    }
}

impl App for LibraryApp {
    fn cached_art(&self,path:&str)->Option<(&[Pixel],usize)>{
        let px=self.art_px(path)?;
        (px.len()==(ROW_THUMB*ROW_THUMB)as usize).then_some((px,ROW_THUMB as usize))
    }
    fn set_art_paper(&mut self, paper:i32) {
        if paper == self.art_paper { return; }
        self.art_paper = paper;
        // Boot warmup produces the lake pair. A late reply must never
        // overwrite the active theme. Keep real covers and in-flight decodes.
        self.grid_warm = None;
        self.clear_sleeves_and_rows();
    }

    fn thumbnails_pending(&self)->bool{self.art_inflight>0 || self.art_retry}
    fn poll_thumbnails(&mut self)->bool{self.poll_art()}
    fn thumbnail(&mut self,c:&mut Canvas,path:&str,x:i32,y:i32,size:i32,round:bool){
        self.request_art(path,path,ROW_THUMB);
        let pixels=if let Some(data)=self.art_px(path){data}else{
            let i=self.thumb_index(ROW_THUMB);&self.thumbs[i].1
        };
        c.blit_scaled_rrect(pixels,ROW_THUMB as usize,ROW_THUMB as usize,x,y,size,size,
            if round{size/2}else{(size/6).min(16)},255);
    }
    fn shortcut(&mut self, host:&mut Shell,id:u8,now:u64) {
        self.browse.close();
        if id==36 {
            self.leave_filter();
            self.lists=Default::default();
            self.lists.add_many(host,&host.queue);
            return
        }
        if id==37 {
            self.leave_filter();
            self.lists=Default::default();
            self.activate(host,LibHit::Tab(Tab::Folders),now);
            self.tree.path=None;
            self.tree.parents.clear();
            self.tree.target=host.playback.track_index().and_then(|i|host.tracks.get(i)).map(|t|dir_of(&t.path));
            self.views_dirty=true;
            self.sync(host);
            return
        }
        if id==35{self.leave_filter();self.lists=Default::default();if let Some(i)=host.playback.track_index(){self.lists.add(host,i)}return}
        if id==16{self.lists.root(host);return} self.lists=Default::default();
        if matches!(id,33|34){
            if let Some(t)=host.playback.track_index().and_then(|i|host.tracks.get(i)){
                self.scope=None;
                self.reset_scroll();
                if id==33 {self.focus(Tab::Albums,&t.album_id(),t.album_label())}
                else {let artist=group::artist_of(t);self.focus(Tab::Artists,artist,artist)}
            }
            return
        }
        let tab = match id { 17=>Tab::Songs,6=>Tab::Folders, 8=>Tab::Albums, 9=>Tab::Artists, _=>return };
        self.activate(host,LibHit::Tab(tab),now);
    }

    fn id(&self) -> Route {
        Route::Library
    }

    fn can_morph(&self) -> bool {
        if self.browse.active() { return self.browse.mini_visible(); }
        if self.lists.active() { return !self.lists.immersed(); }
        !self.focus_ui.active()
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

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, now: u64) {
        self.draw_music(host,c,font,now);
        if self.browse.active(){self.draw_explore(host,c,font);}
    }
    fn touch_down(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        if self.browse.active(){self.browse.down(x,y,now);return true}
        let tabs=tabs_rect();
        if self.lists.active() || (!self.in_detail()&&!self.focus_ui.active()&&tabs.contains(x,y)&&x>=tabs.x+4*(tabs.w/5)){
            self.lists.down(x,y,now);return true;
        }
        // 每次按下重置惯性采样。
        self.drag_start = now;
        self.pressed = None;
        let stopping = self.anim.take().is_some() || self.vel != 0;
        self.vel = 0;
        if !stopping { self.scroll = self.scroll.clamp(0, self.max_scroll()); }
        // 返回键在左上角，由宿主统一处理，这里不接管。
        let mini = mini_rect();
        if !self.focus_ui.active()&&mini.contains(x, y) && host.playback.is_loaded() {
            let play=Rect{x:334,y:MINI_Y,w:74,h:MINI_H};
            let next=Rect{x:408,y:MINI_Y,w:72,h:MINI_H};
            self.pressed=Some(if play.contains(x,y){(LibHit::Play,play,now)}
                else if next.contains(x,y){(LibHit::Next,next,now)}
                else{(LibHit::Mini,Rect{w:334,..mini},now)});
            self.drag = LibDrag::Pending { x0: x, y0: y };
            return true;
        }
        if self.focus_ui.active()&&(y<self.view_top()||y>=self.view_bottom()){
            self.focus_ui.to(false,now);self.drag=LibDrag::Pending{x0:x,y0:y};return true
        }
        if let Some((hit, r)) = self.hit_header(x, y).filter(|_|!self.focus_ui.active()) {
            self.pressed = Some((hit, r, now));
            self.drag = LibDrag::Pending { x0: x, y0: y };
            return true;
        }
        if y >= self.view_top() && y < self.view_bottom() {
            self.sync(host);
            if let Some((hit,r))=self.hit_content(x,y){
                if matches!(hit,LibHit::Index(_)){self.activate(host,hit,now)}
                if !stopping||matches!(hit,LibHit::Index(_)){self.pressed=Some((hit,r,now))}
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
        if self.browse.active(){self.move_explore(x,y,now);return}
        if self.lists.pressed(){self.lists.move_at(host,y,now);return}
        match self.drag {
            LibDrag::Back { x0, .. } => self.drag = LibDrag::Back { x0, dx: x - x0 },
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
                    self.touch_move(host,x,y,now);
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
                if let Some((LibHit::Index(_),r,t))=self.pressed{
                    if let Some((LibHit::Index(ch),_))=self.hit_content(r.x+2,y.clamp(r.y,r.y+r.h-1)){
                        self.pressed=Some((LibHit::Index(ch),r,t));
                        self.activate(host,LibHit::Index(ch),now);
                    }
                    return;
                }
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
                let s = scroll0 - dy;
                if !self.history_shown() && !self.search_active && !self.lists.active(){
                    let limit=self.content_h()-LIST_BOTTOM+self.list_top();
                    self.focus_ui.follow(last_y-y,s,limit,now);
                }
                let max = self.max_scroll();
                self.scroll = rubber_scroll(scroll0, dy, max);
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
        if self.browse.active(){self.up_explore(host,x,y,now);return}
        if self.lists.pressed(){
            if self.lists.at_root() && !self.lists.immersed() && self.lists.same(x,y) && (42..118).contains(&y) && x>=340 {
                self.lists.cancel();
                if x>=410 {self.lists=Default::default();self.activate(host,LibHit::Tab(Tab::Songs),now);self.activate(host,LibHit::Search,now)}
                else {self.browse.push(MusicPage::Lists)}
                return
            }
            let r=tabs_rect();
            if !self.lists.immersed()&&(!self.lists.active()||self.lists.at_root())&&r.contains(x,y)&&self.lists.same(x,y){
               let i=((x-r.x)/(r.w/5))as usize;
               if i>=4{self.lists.root(host)}else{self.lists=Default::default();self.activate(host,LibHit::Tab(Tab::ALL[i]),now)}
            }else if self.lists.active(){self.lists.up(host,x,y,now);if !self.lists.active()&&host.linked(Route::Library)&&self.scope.is_none(){host.return_player()}}else{self.lists.cancel()}
            return
        }
        match self.drag {
            LibDrag::Back { x0, .. } => {
                // Match the host's completion distance and velocity. A short
                // swipe released at rest or a reversal leaves the detail open.
                if crate::motion::finish(x-x0,host.gvx,W/3) {
                    self.back(host);
                }
            }
            LibDrag::Pending { .. } | LibDrag::List { moved: false, .. } => {
                if self.pressed.is_none() {
                    self.anim = coast(self.scroll, 0, self.max_scroll(), now);
                }
                if let Some((hit, r, t0)) = self.pressed.take() {
                    if r.contains(x,y)&&now.saturating_sub(t0)>=480&&matches!(hit,LibHit::Song(_)|LibHit::Folder(_)){
                        match hit{
                            LibHit::Song(i)=>self.browse.push(MusicPage::Song(i)),
                            LibHit::Folder(i)=>self.browse.push(MusicPage::FolderActions(i)),
                            _=>{}
                        }
                    }else if r.contains(x, y) && now.saturating_sub(t0) < 600 {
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
                let v = if now.saturating_sub(last_t) > 90 { 0 } else { -host.gvy };
                self.anim = coast(self.scroll, v, max, now);
                if std::env::var_os("R3_UX_FLINGLOG").is_some() {
                    let distance = self.anim.map_or(0, |a| a.to - self.scroll);
                    eprintln!("fling v={} drag={}ms -> {}", v, now.saturating_sub(self.drag_start), distance);
                }
                self.vel = 0;
            }
            LibDrag::None => {}
        }
        self.drag = LibDrag::None;
    }

    fn touch_cancel(&mut self) {
        self.browse.cancel();
        self.lists.cancel();
        self.anim = None;
        self.vel = 0;
        self.pressed = None;
        self.drag = LibDrag::None;
        // 手势被系统打断时不会再收到 up，直接收回到边界内。
        self.scroll = self.scroll.clamp(0, self.max_scroll());
    }

    fn tick(&mut self, _host: &mut Shell, now: u64) {
        self.focus_ui.tick(now);
        if self.scroll<=10&&self.focus_ui.active(){self.focus_ui.to(false,now)}
        self.browse.tick(now);
        self.lists.tick(now);
        if let Some(t) = self.anim {
            if t.done(now) {
                self.scroll = t.to;
                self.anim = None;
            } else {
                self.scroll = t.value(now);
            }
        }
        if self.focus_ui.active()&&self.drag==LibDrag::None&&self.anim.is_none(){
            self.scroll=self.scroll.min(self.max_scroll());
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

    fn wake_after_ms(&self, now: u64) -> Option<u64> {
        self.browse.wake_after(now)
    }

    fn animating(&self, now: u64) -> bool {
        // 封面 pending 不是屏幕动画：它只需要主循环短轮询接收结果，
        // 不应驱动 60fps 全列表重绘。
        self.browse.wake_after(now) == Some(0) || self.focus_ui.moving() || self.browse.moving() || self.lists.moving() || self.anim.is_some()
            || self.vel != 0
            || self.group_build.is_some()
    }

    // Called by the shell only after leaving the library and settling.
    // Keep partial rows and a neighbour on either side, including when the
    // header is raised. A resumed scroll can still blit those rows directly.
    fn discard_transient(&mut self) {
        // The stable frame holds both bands during the return animation.
        // The first live draw treats an empty buffer as a full cache miss.
        self.chrome = Vec::new();
        self.song_row_pool.clear();
        if self.song_rows.is_empty() { return; }
        let first = (self.view_scroll().max(0) / ROW_H) as usize;
        let end = ((self.scroll + self.view_bottom() - LIST_TOP + ROW_H - 1).max(0)
            / ROW_H) as usize;
        let keep = if self.tab == Tab::Songs && !self.in_detail() && !self.history_shown() {
            self.songs.get(first.saturating_sub(1)..(end + 1).min(self.songs.len()))
                .unwrap_or_default()
        } else {
            &[]
        };
        self.song_row_order.retain(|gi| {
            if keep.contains(gi) { return true; }
            let old = self.song_rows.remove(gi).unwrap();
            self.song_row_strings.push((old.art_key, old.query));
            false
        });
    }

    fn assets_pending(&self) -> bool {
        self.browse.tags.rx.is_some() || self.thumbnails_pending() || self.search_active || self.group_build.is_some()
    }

    fn prepare_launch(&mut self, host: &Shell, font: &mut Text) {
        if self.tab != Tab::Songs || self.scope.is_some() || self.search_mode
            || self.browse.active() || self.lists.active() || self.in_detail()
            || !self.songs_id.same_view(host.tracks_revision, "", &None, host.lib_sort)
        {
            return;
        }
        let fresh = self.poll_song_search();
        let header = "播放全部".chars().map(|ch| (ch, 27)).chain([('随', 26), ('机', 26)]);
        if self.search_active {
            // These labels replace the filtering indicator after sorting.
            // Start them as soon as the frozen header leaves room.
            for (ch, size) in header {
                if !font.prepare_launch_char(ch, size) { break; }
            }
            return;
        }
        if self.songs.is_empty() { return; }
        let Some(offset) = self.launch_offset else { return; };
        let start = (self.view_scroll().max(0) / ROW_H) as usize;
        let end = ((self.scroll + self.view_bottom() - LIST_TOP + ROW_H - 1).max(0)
            / ROW_H) as usize;
        let end = end.min(self.songs.len());
        if fresh {
            for i in start..end {
                let Some(tr) = host.tracks.get(self.songs[i]) else { continue };
                self.request_art(&tr.path, &tr.path, ROW_THUMB);
            }
        }
        // Sorting often finishes while the worker is still rasterizing the
        // header. Resume on later animation frames, without measuring rows,
        // painting pixels or requesting a redraw for prefetched glyphs.
        let rows = self.songs.get(start..end).unwrap_or_default().iter()
            .filter_map(|&gi| host.tracks.get(gi)).flat_map(row_letters);
        let index_size = self.index_size();
        let index = self.index_sections().iter().take(if self.index_shown() { 27 } else { 0 })
            .map(|&(ch, _)| (ch, index_size));
        let mut letters = rows.chain(header).chain(index)
            .chain([('…', SONG_SIZE as u8), ('…', 20)]).skip(offset);
        let mut next = None;
        for i in offset..offset + 24 {
            let Some((ch, size)) = letters.next() else { next = None; break; };
            if !font.prepare_launch_char(ch, size) { next = Some(i); break; }
            next = Some(i + 1);
        }
        self.launch_offset = next;
    }

    fn prepare_idle(&mut self, host:&Shell, font: &mut Text) {
        if self.tab == Tab::Albums && self.group_build.is_none()
            && (!self.browse.active() || matches!(self.browse.stack.last(), Some((MusicPage::Rack, _))))
        {
            self.prepare_shelf(font);
            return;
        }
        if self.tab != Tab::Songs || self.search_active || self.scope.is_some() { return; }
        // The alphabet grows when the bars retract. Prepare that endpoint
        // before the first fling instead of rasterizing a whole column at once.
        if self.index_shown() && !self.in_detail() {
            let sections = self.index_sections();
            let expanded = ((H - 20 - 44 - 8) / sections.len() as i32 - 1).clamp(11, 18) as u8;
            if expanded != self.index_size() {
                for &(ch, _) in sections.iter().take(27) {
                    if !font.can_prepare() { return; }
                    font.prepare_char(ch, expanded);
                }
            }
        }
        // Warm one viewport ahead without polling or requesting extra frames.
        // In particular, the first fallback glyph can fault in a font table.
        if self.query.is_empty() && !self.history_shown() && !self.in_detail() {
            let start=(self.view_scroll().max(0)/ROW_H) as usize;
            let timer=std::time::Instant::now();
            for &gi in self.songs.iter().skip(start).take(16) {
                if !font.can_prepare() || timer.elapsed().as_micros()>700 {break}
                let Some(tr)=host.tracks.get(gi) else {continue};
                for (ch, px) in row_letters(tr) {
                    if !font.can_prepare(){break}
                    font.prepare_char(ch,px);
                }
            }
        }
        // At most four jobs compete with a new tap. The next timeout will
        // drain more hints, without driving a full refresh of the list.
        for _ in 0..16 {
            if !font.can_prepare() { break; }
            if let Some(rx) = &self.album_letters {
                match rx.try_recv() {
                    Ok((ch, size)) => {
                        font.prepare_char(ch, size);
                        continue;
                    }
                    Err(crate::ui_sync::TryRecvError::Empty) => {}
                    Err(crate::ui_sync::TryRecvError::Disconnected) => self.album_letters = None,
                }
            }
            let Some(labels) = &mut self.search_labels else { break };
            let Some((ch, size)) = labels.next() else {
                self.search_labels = None;
                break;
            };
            font.prepare_char(ch, size);
        }
    }

    fn poll_assets(&mut self) -> bool {
        let search_changed = self.poll_song_search();
        self.browse.tags.poll() | self.poll_art() | search_changed
    }

    fn status_tap(&mut self, _host: &mut Shell, now: u64) -> bool {
        self.focus_ui.to(false,now);
        self.vel = 0;
        self.anim = Some(Release::timed(self.scroll, 0, 0, now, 360));
        true
    }

    fn depth(&self) -> usize {
        (if self.tab==Tab::Folders{self.tree.parents.len()}else{0})+self.browse.stack.len()+self.lists.depth()+usize::from(self.detail.parent.is_some())+usize::from(self.scope.is_some() || !self.query.is_empty() || self.search_mode)
    }
    fn back_begin(&mut self, host: &mut Shell, x0: i32) -> bool {
        if self.browse.active(){return true}
        if !host.gesture_window || ((self.tab!=Tab::Folders||self.tree.parents.is_empty()) && !self.lists.active() && self.scope.is_none() && self.query.is_empty() && !self.search_mode) {
            return false;
        }
        self.touch_cancel();
        self.drag = LibDrag::Back { x0, dx: 0 };
        true
    }

    fn back(&mut self, _host: &mut Shell) -> bool {
        if self.browse.active(){self.browse.pop();return true}
        if self.lists.back(_host){if _host.linked(Route::Library)&&!self.lists.active()&&self.scope.is_none(){_host.return_player()} return true}
        if self.tab==Tab::Folders&&self.query.is_empty()&&!self.search_mode&&self.parent_dir(){return true}
        if self.detail_back(_host){return true}
        // 有筛选条件时，返回键先清掉筛选，再退桌面。
        if self.scope.is_some() || !self.query.is_empty() || self.search_mode {
            self.leave_filter();
            return true;
        }
        false
    }

    fn on_tracks_changed(&mut self, host: &mut Shell) {
        self.art_hints.fill(0);
        self.art_retry = false;
        self.browse=Default::default();
        self.tree=Default::default();
        self.focus_ui=Default::default();
        self.lists.refresh(host);
        let t0 = std::time::Instant::now();
        self.touch_cancel();
        self.clear_sleeves_and_rows();
        self.art_epoch = self.art_epoch.wrapping_add(1);
        self.chrome_key = ChromeKey::empty();
        for e in self.art.drain(..) {
            if e.key.capacity() >= 256 && self.art_key_pool.len() < ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8 {
                self.art_key_pool.push(e.key);
            }
        }
        self.art_pending.clear();
        for slot in &mut self.row_text {
            if let Some(r) = slot {
                r.track = usize::MAX;
                r.width = 0;
                r.labels.0.clear();
                r.labels.1.clear();
            }
        }
        if self.row_text.len() < ROW_TEXT_CAP {
            self.row_text.resize_with(ROW_TEXT_CAP, || Some(RowText::empty()));
        }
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
        if self.lists.input(host,text.clone()){return}
        if text.is_none()&&self.detail.search.is_some(){self.detail_back(host);return}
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
        // Count the maximum in-flight batch even while it is being generated.
        let pending = usize::from(self.grid_warm.is_some())
            * ((GRID_COVER * GRID_COVER + ROW_THUMB * ROW_THUMB) as usize) * crate::canvas::PIXEL_BYTES;
        let thumb = pending + self.thumbs.iter().map(|(_, px)| px.len() * crate::canvas::PIXEL_BYTES).sum::<usize>();
        let art = self.art.iter().filter_map(|e| e.px.as_ref()).map(Vec::len).sum::<usize>() * crate::canvas::PIXEL_BYTES;
        let rows = self.song_rows.values().map(|r| r.px.len() * crate::canvas::PIXEL_BYTES).sum::<usize>();
        thumb + art + rows + self.chrome.len() * crate::canvas::PIXEL_BYTES + self.song_row_pool.iter().map(|p| p.capacity() * crate::canvas::PIXEL_BYTES).sum::<usize>()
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

impl LibraryApp {
    fn leave_art_window(&mut self) {
        let Ok(mut window) = self.art_priority.try_lock() else { self.art_retry = true; return; };
        if window.plan.take().is_some() {
            // Old hints must not become regular decodes when returning to
            // the album grid. Count their slots until the worker replies.
            self.art_epoch = self.art_epoch.wrapping_add(1);
            window.retired_before = self.art_epoch;
            self.art_pending.clear();
            self.art_hints.fill(0);
        }
    }

    fn draw_music(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now:u64) {
        self.launch_offset = None;
        self.visible_art_pending = -1;
        self.rack_caption_pending = -1;
        let rack = matches!(self.browse.stack.last(), Some((MusicPage::Rack | MusicPage::AlbumSort | MusicPage::RackOptions, _)));
        if !rack && (self.lists.active() || self.tab != Tab::Songs || self.in_detail() || self.history_shown()) {
            self.leave_art_window();
        }
        self.set_art_paper(host.prefs.get("paper"));
        if self.lists.active(){self.draw_lists(host,c,font);return}
        self.take_grid_warmup();
        if !self.row_thumbs_warmed && self.grid_warm.is_none() {
            self.row_thumbs_warmed = true;
            if !self.thumb_slots.contains_key(&ROW_THUMB) {
                self.insert_thumb(ROW_THUMB, gen_art(self.art_paper, ROW_THUMB, ROW_THUMB));
            }

        }
        self.draw_serial = host.draw_serial;
        self.album_stages = [0; 5];
        self.diag_art_us = 0;
        self.diag_text_us = 0;
        self.diag_index_us = 0;
        self.diag_rows_written = 0;
        self.diag_rows_hit = 0;
        let t0 = std::time::Instant::now();
        let timer = telemetry::start();
        self.sync(host);
        self.diag_sync_us = t0.elapsed().as_micros() as u64;
        telemetry::finish(timer, "ui", "app_sync", host.tracks_revision, host.tracks.len(), 0, true);
        let t_art = std::time::Instant::now();
        self.poll_art();
        self.diag_poll_art_us = t_art.elapsed().as_micros() as u64;
        // The rack and draw views paint their entire backdrop. Drawing the hidden
        // album grid would also enqueue covers from an unrelated viewport.
        if rack || matches!(self.browse.stack.last(), Some((MusicPage::Picks, _))) {
            self.diag_chrome_us = 0;
            self.diag_list_us = 0;
            self.chrome_rebuilt = false;
            return;
        }
        let t1 = std::time::Instant::now();
        let chrome_retry = !self.chrome_pending_glyphs.is_empty()
            && self.chrome_pending_glyphs.iter().all(|k| !font.glyph_job_pending(k));
        let header_dirty = chrome_retry || self.header_stale(host);
        let chrome_dirty = header_dirty || self.mini_stale(host);
        self.chrome_rebuilt = chrome_dirty;
        if chrome_dirty {
            font.clear_pending_keys();
            // Never drop pending glyph dependencies for the preserved area.
            // Empty-state rendering uses both bands plus the entire list.
            let mini_only = self.reuse_header && !header_dirty && !host.tracks.is_empty()
                && self.chrome_pending_glyphs.is_empty();
            self.render_chrome(host, font, mini_only);
            font.take_pending_keys_into(&mut self.chrome_pending_glyphs);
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
        let top=self.view_top();
        let bottom=self.view_bottom();
        c.blit_rows(&self.chrome,W as usize,0,self.list_top());
        self.focus_ui.raise_header(c,self.list_top(),self.scroll);
        if bottom < H - 20 {
            let mini = &self.chrome[(LIST_TOP * W) as usize..];
            c.blit_at(mini, W as usize, 0, bottom, W, H - bottom, 255);
        } else {
            c.rect(0,bottom,W,H-bottom,host.th.bg);
        }
        if host.playback.is_loaded()&&bottom<H-20{
            let width=host.playback.progress_1024()*W/1024;
            if width>0{c.rect(0,bottom,width,3,crate::canvas::rgb(255,90,28));}
        }
        // Nonempty song rows cover the viewport, including overscroll gaps.
        if self.group_build.is_some() || self.history_shown() || !matches!(self.tab,Tab::Songs)
            || self.in_detail() || self.songs.is_empty() {
            c.rect(0,top,W,bottom-top,host.th.bg);
        }
        // Keep the caller's policy. Directional work stays speculative, but
        // visible rows and any snapshot containing them need complete masks.
        if self.group_build.is_some() {
            font.draw_center(c, 0, W, 410, "正在整理音乐分类…", 26.0, host.th.text2, 230);
        } else if self.history_shown() {
            self.draw_history(host, c, font);
        } else {
            match self.tab {
                Tab::Songs if self.in_detail()=>self.draw_detail(host,c,font),
                Tab::Songs => {
                    self.request_song_art(host);
                    self.draw_songs(host, c, font);
                }
                Tab::Albums if self.browse.album_list=>self.draw_group_rows(host,c,font,true),
                Tab::Albums => self.draw_albums(host, c, font),
                Tab::Artists => self.draw_group_rows(host, c, font, true),
                Tab::Folders => {if !self.tree.rows.is_empty()||self.tree.direct().is_empty(){self.draw_group_rows(host,c,font,false)} self.draw_direct(host,c,font)},
            }
        }
        self.drawn_scroll = self.scroll;
        if let LibDrag::Back { dx, .. } = self.drag {
            c.rrect_alpha(16, 56, 72, 72, 36, host.th.accent, (dx.clamp(0,102) * 64 / 102) as u32);
        }
        if let Some((hit, r, _)) = self.pressed {
            // hit_content 返回的 r.y 已包含当前 scroll，是屏幕坐标。按控件
            // 所在区域裁剪：列表行不能盖到页头/迷你条，页头按钮也不能因
            // 统一使用列表 clip 而完全没有按下反馈。
            if !matches!(hit,LibHit::Song(_)|LibHit::Album(_)|LibHit::Folder(_)|LibHit::Artist(_)) && r.y < self.list_top(){
                c.set_clip(0, 0, W, self.list_top());
            } else if r.y >= self.view_bottom() {
                c.set_clip(0, LIST_BOTTOM, W, H - LIST_BOTTOM);
            } else {
                c.set_clip(0,top,W,bottom-top);
            }
            let visible = r.y + r.h > 0 && r.y < H;
            if visible && !matches!(hit, LibHit::Index(_)) {
                c.rrect_alpha(r.x, r.y + 2, r.w, (r.h - 4).max(4), 16, host.th.accent, 28);
            }
            c.clear_clip();
        }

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

}
