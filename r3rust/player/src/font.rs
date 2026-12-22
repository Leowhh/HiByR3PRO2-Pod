//! Glyph rasterization using the stock firmware's OTF font
//! (`/usr/resource/fonts/default.otf`, CFF/CJK). Characters the main font
//! lacks (Hangul, Thai, a few symbols) fall back glyph-by-glyph to the
//! firmware's other fonts. Glyphs are cached per (char, size) so a redraw only
//! blends pre-rasterized coverage bitmaps.

use crate::canvas::Pixel;
use crate::canvas::Canvas;
use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont};
use std::collections::HashMap;
use std::os::unix::io::AsRawFd;
use std::sync::Arc;

/// 回退字库：主字体缺字时依次尝试，首次真正用到才载入内存。`hint` 是该字库
/// 主打的码位区间，命中的字库排到最前试，免得一个泰文字先把 4MB 的韩文字库
/// 读进来。
const FALLBACKS: &[Fallback] = &[
    Fallback {
        path: "/usr/resource/fonts/Korean.ttf",
        // 谚文字母、兼容字母、扩展-A、音节
        hint: &[(0x1100, 0x11FF), (0x3130, 0x318F), (0xA960, 0xA97F), (0xAC00, 0xD7FF)],
    },
    Fallback {
        path: "/usr/resource/fonts/Thai.ttf",
        hint: &[(0x0E00, 0x0E7F)],
    },
];

struct Fallback {
    path: &'static str,
    hint: &'static [(u32, u32)],
}

const GLYPH_CACHE_CAP: usize = 4096;
const ADVANCE_CACHE_CAP: usize = 8192;
const DEFERRED_JOB_CAP: usize = 512;

/// 回退字库的载入状态；打不开或解析失败记为 `Failed`，不再反复去读闪存。
enum Slot {
    Unloaded,
    Loaded(Arc<FontRef<'static>>),
    Failed,
}

struct Glyph {
    w: usize,
    h: usize,
    left: i32,
    top: i32,
    advance: i32,
    cover: Vec<u8>,
    /// 只占了位、还没栅格化（本帧预算用完），下一帧补上。
    pending: bool,
    recent: bool,
}

pub struct Text {
    font: Arc<FontRef<'static>>,
    /// 与 `FALLBACKS` 同序的回退字库。
    fallbacks: Vec<Slot>,
    /// 提供字形的字库序号（0 表示主字库或所有字库都没有）。
    which: HashMap<char, usize>,
    reuse_metrics: bool,
    cache: HashMap<(char, u32), Glyph>,
    // Only warm_status inserts outside this clock. Those keys stay pinned.
    clock: std::collections::VecDeque<GlyphKey>,
    advance_cache: HashMap<(char, u32), i32>,
    /// 本帧允许花在字形栅格化上的时间（微秒），`u32::MAX` 表示不限。
    ///
    /// 正常绘制不使用空白占位。显式有限预算供降级路径和回归测试使用。
    budget_us: u32,
    spent_us: u32,
    /// 字形缓存内容版本：新增占位、栅格化补全都会递增。调用方可据此
    /// 使包含文字的位图缓存失效，而不必逐帧比较全部字形。
    generation: u64,
    pending_touched: bool,
    pending_keys: std::collections::HashSet<GlyphKey>,
    async_tx: Option<crate::ui_sync::UiSender<GlyphJob>>,
    async_rx: Option<crate::ui_sync::UiReceiver<(GlyphKey, Glyph)>>,
    inflight: std::collections::HashSet<GlyphKey>,
    speculative: std::collections::HashSet<GlyphKey>,
    deferred_jobs: std::collections::VecDeque<GlyphJob>,
    deferred_keys: std::collections::HashSet<GlyphKey>,
    retry_sync: bool,
    /// 累计访问到占位字形的次数，调用方用前后差值判断本次绘制是否缺字。
    pending_hits: u32,
}

pub type GlyphKey = (char, u32);

struct GlyphJob {
    key: GlyphKey,
    ch: char,
    px: f32,
    // Retry queues move only a handle, not an entire parsed OpenType face.
    font: Arc<FontRef<'static>>,
    snapshot: bool,
}

// The firmware uses a soft-float Rust ABI. Keep parsing, font selection,
// metrics and bounding boxes in ab_glyph. Only send outline geometry to
// the FPU; never rely on the Rust enum layout or pass a float by value.
#[cfg(r3_native_glyph)]
fn native_mask(outline: &ab_glyph::Outline, scale: ab_glyph::PxScaleFactor,
               bb: ab_glyph::Rect, mask: &mut [u8]) -> bool {
    use ab_glyph::OutlineCurve::*;
    #[repr(C)]
    struct Segment { n: u32, points: [[f32; 2]; 4] }
    extern "C" {
        fn r3_glyph(segments: *const Segment, count: u32, transform: *const f32,
                    w: u32, h: u32, scratch: *mut f32, mask: *mut u8) -> i32;
    }
    let (w, h) = (bb.width() as u32, bb.height() as u32);
    if w == 0 || h == 0 || w >= 512 || h >= 512 || mask.len() != (w * h) as usize {
        return false;
    }
    let xy = |p: ab_glyph::Point| [p.x, p.y];
    let curves: Vec<_> = outline.curves.iter().map(|curve| match *curve {
        Line(a, b) => Segment { n: 2, points: [xy(a), xy(b), [0.; 2], [0.; 2]] },
        Quad(a, b, c) => Segment { n: 3, points: [xy(a), xy(b), xy(c), [0.; 2]] },
        Cubic(a, b, c, d) => Segment { n: 4, points: [xy(a), xy(b), xy(c), xy(d)] },
    }).collect();
    let transform = [scale.horizontal, -scale.vertical, -bb.min.x, -bb.min.y];
    let mut area = vec![0f32; mask.len() + 4];
    // SAFETY: both output buffers have the exact sizes required by glyph.c,
    // and all four allocations remain distinct and live through this call.
    unsafe {
        r3_glyph(curves.as_ptr(), curves.len() as u32, transform.as_ptr(), w, h,
                 area.as_mut_ptr(), mask.as_mut_ptr()) == 1
    }
}

/// 把字形轮廓栅格化成覆盖率图。
fn rasterize(font: &FontRef<'static>, ch: char, px: f32) -> Glyph {
    let t = crate::shell::telemetry::start();
    let scale = PxScale::from(px);
    let sf = font.as_scaled(scale);
    let gid = font.glyph_id(ch);
    let advance = sf.h_advance(gid).round() as i32;
    let mut g = Glyph {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        advance,
        cover: Vec::new(),
        pending: false,
        recent: false,
    };
    if let Some(outline) = font.outline(gid) {
        let factor = sf.scale_factor();
        let glyph = gid.with_scale(scale);
        let bb = outline.px_bounds(factor, glyph.position);
        let w = bb.width().ceil() as i32;
        let h = bb.height().ceil() as i32;
        if w > 0 && h > 0 && w < 512 && h < 512 {
            let mut cover = vec![0u8; (w * h) as usize];
            #[cfg(r3_native_glyph)]
            let drawn = native_mask(&outline, factor, bb, &mut cover);
            #[cfg(not(r3_native_glyph))]
            let drawn = false;
            if !drawn {
                let outlined = ab_glyph::OutlinedGlyph::new(glyph, outline, factor);
                outlined.draw(|x, y, c| {
                    cover[y as usize * w as usize + x as usize] = (c * 255.0).round() as u8;
                });
            }
            g.w = w as usize;
            g.h = h as usize;
            g.left = bb.min.x.floor() as i32;
            g.top = bb.min.y.floor() as i32;
            g.cover = cover;
        }
    }
    crate::shell::telemetry::finish(t, "font", "raster", 0, 1, g.cover.len(), true);
    g
}

/// 只占位、不栅格化：宽度正确，形状下一帧再补。
fn placeholder(advance: i32) -> Glyph {
    Glyph {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        advance,
        cover: Vec::new(),
        pending: true,
        recent: false,
    }
}

/// 字库里有没有这个字（0 号字形是 .notdef）。
fn has_glyph(font: &FontRef<'static>, ch: char) -> bool {
    font.glyph_id(ch) != GlyphId(0)
}

/// 后台把 mmap 回退字库逐页读入页缓存：否则首次滚动到含回退字符（韩文/泰文）
/// 的曲名时，界面线程的缺字测量会触发闪存主缺页，偶尔出现 30–50ms 卡帧。
/// 只读页缓存、不增加匿名内存；线程优先级与其它后台线程相同。
fn warm_mmap_pages(data: &'static [u8], label: &'static str) {
    if data.len() < 64 * 1024 {
        return;
    }
    let _ = std::thread::Builder::new().name("font-warm".into()).spawn(move || {
        unsafe {
            let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15);
        }
        let ptr = data.as_ptr();
        let len = data.len();
        let mut off = 0usize;
        while off < len {
            // 每页触碰一个字节，把该页读进共享页缓存。
            unsafe { let _ = std::ptr::read_volatile(ptr.add(off)); }
            off += 4096;
        }
        eprintln!("font: warmed {label} {} bytes", len);
    });
}

/// 只读 mmap 回退字库：页面由页缓存支撑，内存紧张时内核可回收再用时重读，
/// 不会像 `read` 那样整份变成匿名内存（设备只有 56MB 且无 swap）。
fn open(path: &str) -> Option<&'static [u8]> {
    let f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    if len == 0 {
        return None;
    }
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            f.as_raw_fd(),
            0,
        )
    };
    if ptr == libc::MAP_FAILED {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr as *const u8, len) })
}

fn main_font_data(path: &str) -> Option<&'static [u8]> {
    let load = || {
        let data = std::fs::read(path).ok()?;
        Some(&*Box::leak(data.into_boxed_slice()))
    };
    // Device tests instantiate several independent Text engines in one
    // process. Share only the immutable fixture bytes, never their glyph
    // state. The real program loads its primary font once per process.
    #[cfg(test)]
    if std::env::var_os("R3_FONT").as_deref() == Some(std::ffi::OsStr::new(path)) {
        static FIXTURE: std::sync::OnceLock<(String, Option<&'static [u8]>)> = std::sync::OnceLock::new();
        let (key, bytes) = FIXTURE.get_or_init(|| (path.to_owned(), load()));
        if key == path && bytes.is_some() { return *bytes; }
    }
    // 主字库必须常驻匿名内存：界面线程测量字形宽度/判定缺字会随机访问整份
    // 6.5MB 字库表，改 mmap 后每次翻新字符都触发主缺页从闪存读回（实测
    // 16 秒滑动增加 402 次主缺页、绘制尖峰 33–66ms）。
    load()
}

impl Text {
    pub fn load() -> Option<Text> {
        let path = std::env::var("R3_FONT")
            .unwrap_or_else(|_| "/usr/resource/fonts/default.otf".to_string());
        Self::load_from(&path)
    }

    pub fn load_from(path: &str) -> Option<Text> {
        let glyph_async = std::env::var_os("R3_UX_LEGACY").map(|v| v == "0").unwrap_or(true)
            && std::env::var_os("R3_UX_GLYPH_ASYNC").map(|v| v != "0").unwrap_or(true);
        Self::load_with_worker(path, glyph_async)
    }

    pub(crate) fn load_with_worker(path: &str, glyph_async: bool) -> Option<Text> {
        let leaked = main_font_data(path)?;
        match FontRef::try_from_slice(leaked) {
            Ok(font) => {
                eprintln!("font: loaded {} ({} bytes)", path, leaked.len());
                let (async_tx, async_rx) = if glyph_async {
                    // 界面侧只用 try_send/try_recv，绝不在 std mpsc 的槽位
                    // 忙等上被低优先级字形线程反向拖住。
                    let (job_tx, job_rx) = crate::ui_sync::channel::<GlyphJob>(24);
                    // When the UI cannot drain results, only the worker may
                    // wait. At most 24 queued, one running and 48 ready jobs.
                    let (done_tx, done_rx) = crate::ui_sync::channel(48);
                    std::thread::spawn(move || {
                        unsafe {
                            // Foreground labels precede cover decoding (5),
                            // but still yield to audio (0) and the UI (-12).
                            let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 2);
                        }
                        while let Ok(job) = job_rx.recv() {
                            let g = rasterize(&job.font, job.ch, job.px);
                            if done_tx.send((job.key, g)).is_err() {
                                break;
                            }
                        }
                    });
                    (Some(job_tx), Some(done_rx))
                } else {
                    (None, None)
                };
                let mut text = Text {
                    font: Arc::new(font),
                    fallbacks: (0..FALLBACKS.len()).map(|_| Slot::Unloaded).collect(),
                    // 预分配：滚动时逐字形/逐行走哈希表扩容会在界面线程上做堆分配，
                    // 一旦与低优先级工作线程争用分配器锁就会造成几十毫秒卡顿。
                    which: HashMap::with_capacity(ADVANCE_CACHE_CAP),
                    reuse_metrics: std::env::var_os("R3_UX_REUSE_METRICS").is_none_or(|v| v != "0"),
                    cache: HashMap::with_capacity(GLYPH_CACHE_CAP),
                    clock: std::collections::VecDeque::with_capacity(GLYPH_CACHE_CAP),
                    advance_cache: HashMap::with_capacity(ADVANCE_CACHE_CAP),
                    budget_us: u32::MAX,
                    spent_us: 0,
                    generation: 1,
                    pending_touched: false,
                    pending_keys: std::collections::HashSet::with_capacity(1024),
                    async_tx,
                    async_rx,
                    inflight: std::collections::HashSet::with_capacity(96),
                    speculative: std::collections::HashSet::with_capacity(64),
                    deferred_jobs: std::collections::VecDeque::with_capacity(DEFERRED_JOB_CAP),
                    deferred_keys: std::collections::HashSet::with_capacity(DEFERRED_JOB_CAP),
                    retry_sync: false,
                    pending_hits: 0,
                };
                // 首次缺字时 mmap+解析 4MB CFF/TTF 会让 UI 停顿几十毫秒。
                // 启动阶段一次性准备；失败仍保留原有按需重试到 Failed 的语义。
                if std::env::var_os("R3_UX_FALLBACK_PREWARM")
                    .map(|v| v != "0")
                    .unwrap_or(true)
                {
                    for i in 0..FALLBACKS.len() {
                        text.ensure(i);
                    }
                }
                // The first appearance of 17:19 must not present a frame
                // saying 17:1 while the last glyph is on the worker queue.
                // Keep this small fixed status alphabet ready across evictions.
                text.warm_status();
                Some(text)
            }
            Err(e) => {
                eprintln!("font: cannot parse {}: {:?}", path, e);
                None
            }
        }
    }

    /// 设置本帧的字形栅格化预算；`u32::MAX` 表示不限（一帧内全部烘完）。
    pub fn set_glyph_budget(&mut self, us: u32) {
        self.budget_us = us;
        self.spent_us = 0;
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 访问到占位字形的累计次数，调用方用前后差值判断本次绘制是否缺字。
    pub fn pending_hits(&self) -> u32 {
        self.pending_hits
    }

    /// 清掉已经离开视口的排队字形任务：每帧绘制后 `pending_keys` 就是当前
    /// 画面真正缺的字。快速滑动时旧行留下的任务若继续排在队里，会把新露出
    /// 行的字拖到几十上百个字形之后才出图。
    pub fn keep_pending_jobs(&mut self) {
        if self.deferred_jobs.is_empty() {
            return;
        }
        let keys = &self.pending_keys;
        let spec = &self.speculative;
        let deferred_keys = &mut self.deferred_keys;
        self.deferred_jobs.retain(|job| {
            let keep = job.snapshot || keys.contains(&job.key) || spec.contains(&job.key);
            if !keep {
                deferred_keys.remove(&job.key);
            }
            keep
        });
    }

    // A launch snapshot is drawn once, then scaled for many frames. Its
    // missing letters will not be seen again by glyph() until the last
    // frame. Keep at most one queue of overflow jobs across those frames.
    // They only hold a shared font and metrics, never an app or a bitmap.
    pub(crate) fn keep_snapshot_jobs(&mut self) {
        let mut left = 24usize.saturating_sub(self.deferred_jobs.iter().filter(|j| j.snapshot).count());
        for job in &mut self.deferred_jobs {
            if left == 0 { break; }
            if !job.snapshot && self.pending_keys.contains(&job.key) {
                job.snapshot = true;
                left -= 1;
            }
        }
    }

    /// 文本涉及的每个字形都已完成栅格化。只查询、不补字形，供位图缓存
    /// 判断是否可以复用；占位字形的 advance 虽然正确，但形状尚未完成。
    pub fn text_ready(&self, s: &str, px: f32) -> bool {
        let key_scale = (px * 4.0) as u32;
        s.chars().all(|ch| {
            self.cache
                .get(&(ch, key_scale))
                .is_some_and(|g| !g.pending)
        })
    }

    pub fn async_waiting(&self) -> bool {
        !self.inflight.is_empty() || !self.deferred_jobs.is_empty()
    }

    fn worker_disconnected(&mut self) {
        self.async_tx = None;
        self.async_rx = None;
        self.inflight.clear();
        self.speculative.clear();
        self.deferred_jobs.clear();
        self.deferred_keys.clear();
        // A result may never arrive for a visible placeholder. Schedule
        // one synchronous retry without counting a fake completion.
        self.retry_sync |= self.cache.values().any(|g| g.pending);
    }

    pub(crate) fn take_sync_retry(&mut self) -> bool {
        std::mem::take(&mut self.retry_sync)
    }

    /// 每帧重试因有界通道满而未能入队的任务。
    fn flush_deferred_jobs(&mut self) {
        if self.deferred_jobs.is_empty() {
            return;
        }
        while let Some(job) = self.deferred_jobs.pop_front() {
            if self.inflight.contains(&job.key) {
                self.deferred_keys.remove(&job.key);
                continue;
            }
            let Some(tx) = self.async_tx.as_ref() else {
                self.worker_disconnected();
                break;
            };
            let key = job.key;
            match tx.try_send(job) {
                Ok(()) => {
                    self.deferred_keys.remove(&key);
                    self.inflight.insert(key);
                }
                Err(crate::ui_sync::TrySendError::Full(job)) => {
                    // The worker cannot drain an entire backlog during
                    // this loop. Keep the original order and allocation.
                    self.deferred_jobs.push_front(job);
                    break;
                }
                Err(crate::ui_sync::TrySendError::Disconnected(_)) => {
                    self.worker_disconnected();
                    break;
                }
            }
        }
    }

    // Only submit to the existing glyph worker when no visible work is
    // backlogged. Never touch pending_touched or block waiting for a slot.
    pub(crate) fn can_prepare(&self) -> bool {
        self.has_room(4)
    }

    fn has_room(&self, limit: usize) -> bool {
        self.async_tx.is_some() && self.inflight.len() < limit && self.deferred_jobs.is_empty()
            && self.fallbacks.iter().all(|s| !matches!(s, Slot::Unloaded))
    }

    pub(crate) fn prepare_char(&mut self, ch: char, size: u8) {
        if self.can_prepare() { self.request_letter(ch, size); }
    }

    pub(crate) fn can_prepare_scroll(&self) -> bool {
        self.has_room(12)
    }

    pub(crate) fn prepare_scroll_char(&mut self, ch: char, size: u8) -> bool {
        if !self.can_prepare_scroll() { return false; }
        self.request_letter(ch, size);
        true
    }

    // The target of an opening animation is already known. Keep four
    // slots for a new touch, even when preparing a whole index alphabet.
    pub(crate) fn prepare_launch_char(&mut self, ch: char, size: u8) -> bool {
        if !self.has_room(20) { return false; }
        self.request_letter(ch, size);
        true
    }

    fn request_letter(&mut self, ch: char, size: u8) {
        let key = (ch, u32::from(size)*4);
        if self.cache.get(&key).is_some_and(|g| !g.pending) || self.glyph_job_pending(&key) {
            return;
        }
        let slot = self.pick(ch);
        self.queue_async(key, ch, f32::from(size), self.at(slot).clone());
        if self.glyph_job_pending(&key) { self.speculative.insert(key); }
    }

    /// 只返回需要重绘的完成数，纯预热不生成额外帧。
    pub fn pump_async(&mut self) -> usize {
        self.flush_deferred_jobs();
        let mut completed = 0;
        let mut disconnected = false;
        // 把接收端临时取出，逐条处理结果，避免每帧构造批量 Vec 的堆分配。
        if let Some(rx) = self.async_rx.take() {
            // 冷字符成批完成时一次多收一些，避免字形按每秒几十个的节奏
            // 一块一块冒出来；结果队列有界，剩余的下次调用继续取。
            for _ in 0..32 {
                match rx.try_recv() {
                    Ok((key, glyph)) => {
                        self.inflight.remove(&key);
                        let speculative = self.speculative.remove(&key);
                        if self.cache.get(&key).is_some_and(|g| !g.pending) {
                            // A first paint overtook the worker. Don't replace a
                            // ready bitmap, invalidate snapshots or wake the UI.
                            continue;
                        }
                        if speculative && !self.cache.contains_key(&key) {
                            self.make_room(key);
                            self.cache.insert(key, glyph);
                        } else {
                            self.publish_glyph(key, glyph);
                            completed += 1;
                        }
                    }
                    Err(crate::ui_sync::TryRecvError::Empty) => break,
                    Err(crate::ui_sync::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if !disconnected {
                self.async_rx = Some(rx);
            }
        }
        if disconnected {
            self.worker_disconnected();
        }
        completed
    }

    pub fn probe_counts(&self) -> (usize, usize) {
        (self.cache.len(), self.inflight.len() + self.deferred_jobs.len())
    }

    pub(crate) fn record_cache_sizes(&self) {
        use crate::shell::telemetry::count;
        count("cache", "glyphs", self.generation, self.cache.len(),
              self.cache.values().map(|g| g.cover.len()).sum());
        count("cache", "advances", self.generation, self.advance_cache.len(),
              self.advance_cache.len() * std::mem::size_of::<(GlyphKey, i32)>());
        count("cache", "font_choices", self.generation, self.which.len(),
              self.which.len() * std::mem::size_of::<(char, usize)>());
        count("queue", "glyphs", self.generation, self.probe_counts().1, 0);
    }

    fn warm_status(&mut self) {
        for (size,s) in [(24,"0123456789: AMP"),(22,"0123456789LO"),(21,"0123456789"),(18,"10")] {
            for ch in s.chars() {
                let i=self.pick(ch);
                let g=rasterize(self.at(i),ch,size as f32);
                self.cache.insert((ch,size*4),g);
            }
        }
    }

    fn make_room(&mut self, key: GlyphKey) {
        if self.cache.contains_key(&key) { return; }
        // Incremental second chance. Never drop all 4K masks on the frame
        // where a new row arrives. Bound work even if every glyph was hot.
        if self.cache.len() >= GLYPH_CACHE_CAP {
            for skip in 0..=32 {
                let old = self.clock.pop_front().expect("a full cache has non-status glyphs");
                if skip < 32 && self.cache.get_mut(&old).is_some_and(|g| std::mem::take(&mut g.recent)) {
                    self.clock.push_back(old);
                    continue;
                }
                self.cache.remove(&old);
                crate::shell::telemetry::count("evict", "glyphs", self.generation, 1, 0);
                break;
            }
        }
        self.clock.push_back(key);
    }

    fn publish_glyph(&mut self, key: GlyphKey, glyph: Glyph) {
        self.make_room(key);
        self.cache.insert(key, glyph);
        self.generation = self.generation.wrapping_add(1);
    }

    fn queue_async(&mut self, key: GlyphKey, ch: char, px: f32, font: Arc<FontRef<'static>>) {
        if self.inflight.contains(&key) || self.deferred_keys.contains(&key) {
            return;
        }
        let Some(tx) = self.async_tx.as_ref() else {
            return;
        };
        match tx.try_send(GlyphJob { key, ch, px, font, snapshot: false }) {
            Ok(()) => {
                self.inflight.insert(key);
            }
            Err(crate::ui_sync::TrySendError::Full(job)) => {
                if self.deferred_jobs.len() < DEFERRED_JOB_CAP {
                    self.deferred_keys.insert(key);
                    self.deferred_jobs.push_back(job);
                } else {
                    // 队列和延迟队列都满时直接丢弃会让这个占位字形永久留白
                    // （停止滚动后不再有帧来重试）。请求一帧重试，让 glyph()
                    // 在后续帧重新入队；滚动中多余任务仍由 keep_pending_jobs 清理。
                    drop(job);
                    self.retry_sync = true;
                }
            }
            Err(crate::ui_sync::TrySendError::Disconnected(_)) => {
                self.worker_disconnected();
            }
        }
    }

    /// 本帧是否访问到仍为占位的可视字形。由 draw 路径在 glyph() 中设置，
    /// 只反映刚刚绘制/测量的文本，避免扫描整个历史字形缓存。
    pub fn take_pending_touched(&mut self) -> bool {
        let pending = self.pending_touched;
        self.pending_touched = false;
        self.pending_keys.clear();
        pending
    }

    /// A cached desktop must keep retrying visible glyphs until all are
    /// available. Leave the frame-level flag intact for the render loop.
    pub(crate) fn used_placeholder(&self) -> bool {
        self.pending_touched
    }

    pub fn clear_pending_keys(&mut self) {
        self.pending_keys.clear();
    }

    /// 把本帧记录过的占位字形键排空到调用方已有集合，双方容量都保持不变。
    pub fn take_pending_keys_into(&mut self, out: &mut std::collections::HashSet<GlyphKey>) {
        // Cached library headers, like snapshots, are not drawn every frame.
        self.keep_snapshot_jobs();
        out.clear();
        out.extend(self.pending_keys.drain());
    }

    // An evicted or unscheduled placeholder must be drawn again, even
    // when no worker can ever signal completion (e.g. synchronous mode).
    pub fn glyph_job_pending(&self, key: &GlyphKey) -> bool {
        self.inflight.contains(key) || self.deferred_keys.contains(key)
    }

    /// 第 `i` 个字库：0 是主字体，n+1 是 `FALLBACKS[n]`。
    fn at(&self, i: usize) -> &Arc<FontRef<'static>> {
        match i.checked_sub(1).and_then(|n| match &self.fallbacks[n] {
            Slot::Loaded(f) => Some(f),
            _ => None,
        }) {
            Some(f) => f,
            None => &self.font,
        }
    }

    /// 取出第 `i` 个回退字库，没载入的现在载入；不可用返回 `None`。
    fn ensure(&mut self, i: usize) -> Option<&FontRef<'static>> {
        if matches!(self.fallbacks[i], Slot::Unloaded) {
            let path = FALLBACKS[i].path;
            let loaded = match open(path) {
                None => {
                    eprintln!("font: fallback {} unavailable", path);
                    None
                }
                Some(data) => match FontRef::try_from_slice(data) {
                    Ok(font) => {
                        eprintln!("font: fallback {} ({} bytes)", path, data.len());
                        warm_mmap_pages(data, path);
                        Some(font)
                    }
                    Err(e) => {
                        eprintln!("font: cannot parse {}: {:?}", path, e);
                        None
                    }
                },
            };
            self.fallbacks[i] = match loaded {
                Some(f) => Slot::Loaded(Arc::new(f)),
                None => Slot::Failed,
            };
        }
        match &self.fallbacks[i] {
            Slot::Loaded(f) => Some(f),
            _ => None,
        }
    }

    /// 找出能画出 `ch` 的字库序号（见 `at`）。主字体有字直接用；缺字时先试
    /// 码位区间命中的回退字库，再按声明顺序试其余；全都没有仍返回 0，画主字体
    /// 的 .notdef。
    fn pick(&mut self, ch: char) -> usize {
        if self.reuse_metrics {
            if let Some(&i) = self.which.get(&ch) { return i; }
        }
        if has_glyph(&self.font, ch) {
            if self.reuse_metrics {
                if self.which.len() >= ADVANCE_CACHE_CAP { self.which.clear(); }
                self.which.insert(ch, 0);
            }
            return 0;
        }
        if let Some(&i) = self.which.get(&ch) {
            return i;
        }
        let cp = ch as u32;
        let hinted = FALLBACKS
            .iter()
            .position(|f| f.hint.iter().any(|&(lo, hi)| (lo..=hi).contains(&cp)));
        let mut order = hinted
            .into_iter()
            .chain((0..FALLBACKS.len()).filter(|i| Some(*i) != hinted));
        let found = order
            .find_map(|i| {
                let font = self.ensure(i)?;
                has_glyph(font, ch).then_some(i + 1)
            })
            .unwrap_or(0);
        if self.which.len() >= ADVANCE_CACHE_CAP { self.which.clear(); }
        self.which.insert(ch, found);
        found
    }

    fn glyph(&mut self, ch: char, px: f32) -> &Glyph {
        let key = (ch, (px * 4.0) as u32);
        let cached = self.cache.get_mut(&key);
        let present = cached.is_some();
        let ready = cached.is_some_and(|g| {
            g.recent = true;
            !g.pending
        });
        crate::shell::telemetry::Cache::Glyphs.lookup(ready);
        if ready { return &self.cache[&key]; }

        // Only a draw (never measurement) gets here. A snapshot might stay
        // on screen for the whole transition without another draw. Resolve
        // visible misses locally, even if a speculative job is in flight.
        // Don't wait on the worker or spend a frame with a blank advance.
        let i = self.pick(ch);
        if self.budget_us == u32::MAX || self.spent_us < self.budget_us {
            let start = (self.budget_us != u32::MAX).then(std::time::Instant::now);
            let mut g = rasterize(self.at(i), ch, px);
            if let Some(t) = start {
                self.spent_us = self.spent_us.saturating_add(t.elapsed().as_micros() as u32);
            }
            g.recent = true;
            self.publish_glyph(key, g);
        } else {
            self.pending_touched = true;
            self.pending_hits = self.pending_hits.saturating_add(1);
            self.pending_keys.insert(key);
            if !present {
                let advance = self.advance(ch, px);
                self.publish_glyph(key, placeholder(advance));
            }
            if self.async_tx.is_some() && !self.glyph_job_pending(&key) {
                self.queue_async(key, ch, px, self.at(i).clone());
            }
        }
        &self.cache[&key]
    }

    /// 只取排版前进宽度，不栅格化轮廓。省略号测量、右对齐和搜索高亮
    /// 经常只需要宽度；若走 `glyph()`，会为尚未绘制甚至最终被裁掉的文字
    /// 做昂贵的 CFF 轮廓分解。已栅格化的字符直接复用其 advance。
    fn advance(&mut self, ch: char, px: f32) -> i32 {
        let key = (ch, (px * 4.0) as u32);
        if let Some(g) = self.cache.get(&key) {
            return g.advance;
        }
        if let Some(&adv) = self.advance_cache.get(&key) {
            return adv;
        }
        let i = self.pick(ch);
        let font = self.at(i);
        let scale = PxScale::from(px);
        let adv = font.as_scaled(scale).h_advance(font.glyph_id(ch)).round() as i32;
        // The lookup above already proved a miss. insert also replaces an old value.
        if self.advance_cache.len() >= ADVANCE_CACHE_CAP {
            self.advance_cache.clear();
        }
        self.advance_cache.insert(key, adv);
        adv
    }

    pub fn width(&mut self, s: &str, px: f32) -> i32 {
        s.chars().map(|c| self.advance(c, px)).sum()
    }

    /// Cut `s` so it fits `max_w` at `px`, appending an ellipsis if needed.
    pub fn ellipsize(&mut self, s: &str, px: f32, max_w: i32) -> String {
        let mut out = String::new();
        self.ellipsize_into(s, px, max_w, &mut out);
        out
    }

    /// 与 `ellipsize` 相同，但写入调用方已有的字符串以避免滚动时反复堆分配。
    pub fn ellipsize_into(&mut self, s: &str, px: f32, max_w: i32, out: &mut String) {
        // 只需知道“是否超限”，不必测量完整长字符串。旧实现先求整串宽度，
        // 会为不可见的后缀也栅格化字形，长标题/路径滚动时形成明显尖峰。
        out.clear();
        let mut full_w = 0i32;
        let mut exceeds = false;
        for ch in s.chars() {
            full_w += self.advance(ch, px);
            if full_w > max_w {
                exceeds = true;
                break;
            }
        }
        if !exceeds {
            out.push_str(s);
            return;
        }
        let dots = self.width("…", px);
        let mut w = 0;
        for ch in s.chars() {
            let cw = self.advance(ch, px);
            if w + cw + dots > max_w {
                break;
            }
            out.push(ch);
            w += cw;
        }
        out.push('…');
    }

    /// Draw `s` with its left edge at `x` and baseline at `baseline`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        c: &mut Canvas,
        x: i32,
        baseline: i32,
        s: &str,
        px: f32,
        color: Pixel,
        alpha: u32,
    ) {
        let alpha = alpha.min(255);
        if alpha == 0 {
            return;
        }
        let mut pen = x;
        for ch in s.chars() {
            let g = self.glyph(ch, px);
            let adv = g.advance;
            if g.w > 0 && g.h > 0 {
                c.blend_mask(&g.cover, g.w, g.h, pen + g.left, baseline + g.top, color, alpha);
            }
            pen += adv;
        }
    }

    /// 在已知纯色背景上绘制；LUT 由调用者按 bg/fg/alpha 预计算。
    pub fn draw_on_solid(
        &mut self,
        c: &mut Canvas,
        x: i32,
        baseline: i32,
        s: &str,
        px: f32,
        lut: &[Pixel; 256],
    ) {
        let mut pen = x;
        for ch in s.chars() {
            let g = self.glyph(ch, px);
            let adv = g.advance;
            if g.w > 0 && g.h > 0 {
                c.blend_mask_on_solid(&g.cover, g.w, g.h, pen + g.left,
                    baseline + g.top, lut);
            }
            pen += adv;
        }
    }

    /// Draw centred horizontally within [x0, x1).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_center(
        &mut self,
        c: &mut Canvas,
        x0: i32,
        x1: i32,
        baseline: i32,
        s: &str,
        px: f32,
        color: Pixel,
        alpha: u32,
    ) {
        let tw = self.width(s, px);
        let x = x0 + (x1 - x0 - tw) / 2;
        self.draw(c, x, baseline, s, px, color, alpha);
    }

    /// Draw right-aligned at `x1`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_right(
        &mut self,
        c: &mut Canvas,
        x1: i32,
        baseline: i32,
        s: &str,
        px: f32,
        color: Pixel,
        alpha: u32,
    ) {
        let tw = self.width(s, px);
        self.draw(c, x1 - tw, baseline, s, px, color, alpha);
    }
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn glyph_insert_at_capacity_retains_new_glyph() {
    let mut font = Text::load().unwrap();
    assert!(font.text_ready("9:41 AM",24.));
    let _ = font.glyph('音', 44.);
    for i in 0..=GLYPH_CACHE_CAP {
        if i % 16 == 0 { let _ = font.glyph('音', 44.); }
        let ch = char::from_u32(0x4000 + i as u32).unwrap();
        let glyph = font.glyph(ch, 12.0);
        assert!(!glyph.pending);
        assert!(font.cache.len() <= GLYPH_CACHE_CAP);
    }
    assert!(font.text_ready("音", 44.));
    assert_eq!(font.cache.len(), GLYPH_CACHE_CAP);
    assert!(font.clock.len() < GLYPH_CACHE_CAP);
    assert!(font.text_ready("17:19",24.) && font.text_ready("100",18.) && font.text_ready("99",21.));
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn measured_placeholder_and_final_glyph_match_at_all_ui_sizes() {
    let mut text = Text::load().unwrap();
    assert!(text.async_tx.is_none());
    text.reuse_metrics = true;
    // Status "A" at 24 px is already rasterized. This test deliberately
    // exercises a cold cache, including the prewarmed alphabet.
    text.set_glyph_budget(0);
    assert!(!text.glyph('A', 24.).pending);
    text.cache.clear();
    for px in [12., 14., 16., 18., 19.5, 22., 24., 26., 28., 32., 40., 54.] {
        for ch in "邓紫棋…Aｚ☀🙂".chars() {
            let adv = text.advance(ch, px);
            text.set_glyph_budget(0);
            let g = text.glyph(ch, px);
            assert!(g.pending);
            assert_eq!(g.advance, adv);
            text.set_glyph_budget(u32::MAX);
            let g = text.glyph(ch, px);
            assert!(!g.pending);
            assert_eq!(g.advance, adv);
        }
    }
    assert!(text.which.len() <= ADVANCE_CACHE_CAP);
}

#[cfg(test)]
#[test]
#[ignore = "requires immutable R3_FONT"]
fn shared_fixture_uses_one_primary_allocation() {
    let path = std::env::var("R3_FONT").unwrap();
    let a = main_font_data(&path).unwrap();
    let b = main_font_data(&path).unwrap();
    assert!(!a.is_empty() && std::ptr::eq(a,b));
}

#[cfg(test)]
#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn full_queue_retries_in_order_and_disconnection_recovers_visible_text() {
    let mut text = Text::load().unwrap();
    text.set_glyph_budget(0);
    let (tx, jobs) = crate::ui_sync::channel(1);
    let (done, rx) = crate::ui_sync::channel(1);
    text.async_tx = Some(tx);
    text.async_rx = Some(rx);
    assert!(text.glyph('M', 20.).pending);
    for i in 0..DEFERRED_JOB_CAP + 10 {
        let ch = char::from_u32(0x4e00 + i as u32).unwrap();
        text.queue_async((ch, 80), ch, 20., text.font.clone());
    }
    assert_eq!(text.deferred_jobs.len(), DEFERRED_JOB_CAP);
    assert_eq!(text.deferred_keys.len(), DEFERRED_JOB_CAP);
    let cap = text.deferred_jobs.capacity();
    for _ in 0..3 { assert_eq!(text.pump_async(), 0); }
    assert_eq!(text.deferred_jobs.capacity(), cap);
    assert_eq!(jobs.try_recv().unwrap().ch, 'M');
    assert_eq!(text.pump_async(), 0);
    assert_eq!(jobs.try_recv().unwrap().ch, '一');
    assert_eq!(text.deferred_keys.len(), DEFERRED_JOB_CAP - 1);
    drop(done);
    assert_eq!(text.pump_async(), 0);
    assert!(text.take_sync_retry() && !text.take_sync_retry());
    assert!(!text.async_waiting() && text.deferred_keys.is_empty());
    text.set_glyph_budget(u32::MAX);
    assert!(!text.glyph('M', 20.).pending);
}

#[cfg(test)]
#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn frozen_page_preserves_a_bounded_tail_but_scroll_jobs_are_still_cancelled() {
    let mut text = Text::load().unwrap();
    text.set_glyph_budget(0);
    let (tx, jobs) = crate::ui_sync::channel(1);
    let (_done, rx) = crate::ui_sync::channel(1);
    text.async_tx = Some(tx);
    text.async_rx = Some(rx);
    for ch in "ABCDEFGHIJKLMNOPQRSTUVWXYZ".chars() { assert!(text.glyph(ch, 28.).pending); }
    text.keep_snapshot_jobs();
    assert!(text.take_pending_touched());
    assert!(text.glyph('a', 28.).pending);
    assert!(text.take_pending_touched());
    text.keep_pending_jobs();
    assert_eq!(text.deferred_jobs.len(), 24);
    assert!(!text.glyph_job_pending(&('a', 112)));
    assert!(!text.glyph_job_pending(&('Z', 112)));
    let first = jobs.try_recv().unwrap();
    assert_eq!(first.ch, 'A');
    assert!(Arc::ptr_eq(&first.font, &text.font));
    text.pump_async();
    assert_eq!(jobs.try_recv().unwrap().ch, 'B');
}

#[cfg(test)]
#[test]
#[ignore = "requires R3_FONT"]
fn visible_glyph_overtakes_stalled_preload_without_a_second_paint() {
    let mut t = Text::load_with_worker(&std::env::var("R3_FONT").unwrap(), false).unwrap();
    let (tx, jobs) = crate::ui_sync::channel(1);
    let (done, rx) = crate::ui_sync::channel(1);
    t.async_tx = Some(tx);
    t.async_rx = Some(rx);
    t.prepare_char('乐', 44);
    let job = jobs.try_recv().unwrap();
    assert!(!t.text_ready("乐", 44.));
    let expected = rasterize(&job.font, job.ch, job.px);
    let g = t.glyph('乐', 44.);
    assert!(!g.pending && g.cover.iter().any(|&a| a != 0));
    assert_eq!(g.cover, expected.cover);
    assert!(!t.take_pending_touched());
    let generation = t.generation();
    done.send((job.key, expected)).unwrap();
    assert_eq!(t.pump_async(), 0);
    assert_eq!(generation, t.generation());
    assert!(!t.async_waiting() && t.speculative.is_empty());
}

#[cfg(test)]
#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn idle_letter_work_is_bounded_quiet_and_promotes_a_visible_lookup() {
    let mut text = Text::load().unwrap();
    text.set_glyph_budget(0);
    let (tx, jobs) = crate::ui_sync::channel(24);
    let (done, rx) = crate::ui_sync::channel(64);
    text.async_tx = Some(tx);
    text.async_rx = Some(rx);
    for ch in "AABCDEF".chars() { text.prepare_char(ch, 20); }
    assert_eq!(text.inflight.len(), 4);
    assert_eq!(text.speculative.len(), 4);
    assert!(!text.take_pending_touched());
    let finish = || {
        let job = jobs.try_recv().unwrap();
        let glyph = rasterize(&job.font, job.ch, job.px);
        done.send((job.key, glyph)).unwrap();
    };
    finish();
    assert_eq!(text.pump_async(), 0);
    assert!(!text.glyph('A', 20.).pending);
    assert!(text.glyph('B', 20.).pending);
    assert!(text.take_pending_touched());
    for _ in 0..3 { finish(); }
    assert_eq!(text.pump_async(), 1);
    assert!(!text.glyph('B', 20.).pending);
    assert!(!text.async_waiting() && text.speculative.is_empty());
    assert!(jobs.try_recv().is_err());
    text.prepare_char('E', 20);
    drop(done);
    assert_eq!(text.pump_async(), 0);
    assert!(!text.can_prepare() && text.speculative.is_empty());
}

#[cfg(all(test, r3_native_glyph))]
#[test]
#[ignore = "requires R3_FONT"]
fn native_glyph_mask_matches_stock_font_pixel_for_pixel() {
    let text = Text::load().unwrap();
    let mut checked = 0;
    for size in [17., 20., 24., 26., 28., 32., 38., 40., 44., 72.] {
        let factor = text.font.as_scaled(size).scale_factor();
        let letters = "设置音乐唱片架…ÅgQa9·ゅホ。".chars()
            .chain((0x4e00..0x9fa5).step_by(97).filter_map(char::from_u32));
        for ch in letters {
            let id = text.font.glyph_id(ch);
            let Some(source) = text.font.outline(id) else { continue };
            let reference = text.font.outline_glyph(id.with_scale(size)).unwrap();
            let bb = reference.px_bounds();
            let width = bb.width() as usize;
            let mut expected = vec![0; width * bb.height() as usize];
            if expected.is_empty() { continue; }
            reference.draw(|x,y,c| expected[y as usize * width + x as usize] = (255. * c).round() as u8);
            let mut actual = vec![0; expected.len()];
            assert!(native_mask(&source, factor, bb, &mut actual));
            if let Some(i) = expected.iter().zip(&actual).position(|(a,b)| a != b) {
                panic!("glyph {ch} at {size} sample {i}: {} vs {}", actual[i], expected[i]);
            }
            checked += 1;
        }
    }
    assert!(checked > 2000);
}
