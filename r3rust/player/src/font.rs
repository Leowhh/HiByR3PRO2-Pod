//! Glyph rasterization using the stock firmware's OTF font
//! (`/usr/resource/fonts/default.otf`, CFF/CJK). Characters the main font
//! lacks (Hangul, Thai, a few symbols) fall back glyph-by-glyph to the
//! firmware's other fonts. Glyphs are cached per (char, size) so a redraw only
//! blends pre-rasterized coverage bitmaps.

use crate::canvas::Canvas;
use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont};
use std::collections::HashMap;
use std::os::unix::io::AsRawFd;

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
    Loaded(FontRef<'static>),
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
}

pub struct Text {
    font: FontRef<'static>,
    /// 与 `FALLBACKS` 同序的回退字库。
    fallbacks: Vec<Slot>,
    /// 主字体缺字的字符 → 提供字形的字库序号（0 表示所有字库都没有），避免
    /// 每帧再到各个字库里找一遍。
    which: HashMap<char, usize>,
    cache: HashMap<(char, u32), Glyph>,
    advance_cache: HashMap<(char, u32), i32>,
    /// 本帧允许花在字形栅格化上的时间（微秒），`u32::MAX` 表示不限。
    ///
    /// 单核软浮点上栅格化一个汉字约 0.3~0.7ms，滑动时新行进视口要一次烘
    /// 二三十个字，一帧就多出十几毫秒，正好撞在翻页等待里变成掉帧。滚动
    /// 期间把这个时间限住，让新行的字分两三帧补齐（停下后立刻补全）。
    budget_us: u32,
    spent_us: u32,
    /// 字形缓存内容版本：新增占位、栅格化补全都会递增。调用方可据此
    /// 使包含文字的位图缓存失效，而不必逐帧比较全部字形。
    generation: u64,
    pending_touched: bool,
    pending_keys: std::collections::HashSet<GlyphKey>,
    async_tx: Option<std::sync::mpsc::SyncSender<GlyphJob>>,
    async_rx: Option<std::sync::mpsc::Receiver<(GlyphKey, Glyph)>>,
    inflight: std::collections::HashSet<GlyphKey>,
    deferred_jobs: Vec<GlyphJob>,
    deferred_keys: std::collections::HashSet<GlyphKey>,
    completed: std::collections::HashSet<GlyphKey>,
}

pub type GlyphKey = (char, u32);

struct GlyphJob {
    key: GlyphKey,
    ch: char,
    px: f32,
    font: FontRef<'static>,
}

/// 把字形轮廓栅格化成覆盖率图。
fn rasterize(font: &FontRef<'static>, ch: char, px: f32) -> Glyph {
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
    };
    if let Some(outlined) = font.outline_glyph(gid.with_scale(scale)) {
        let bb = outlined.px_bounds();
        let w = bb.width().ceil() as i32;
        let h = bb.height().ceil() as i32;
        if w > 0 && h > 0 && w < 512 && h < 512 {
            let mut cover = vec![0u8; (w * h) as usize];
            outlined.draw(|x, y, c| {
                let (xx, yy) = (x as i32, y as i32);
                if xx >= 0 && yy >= 0 && xx < w && yy < h {
                    cover[(yy * w + xx) as usize] = (c * 255.0).round() as u8;
                }
            });
            g.w = w as usize;
            g.h = h as usize;
            g.left = bb.min.x.floor() as i32;
            g.top = bb.min.y.floor() as i32;
            g.cover = cover;
        }
    }
    g
}

/// 只占位、不栅格化：宽度正确，形状下一帧再补。
fn placeholder(font: &FontRef<'static>, ch: char, px: f32) -> Glyph {
    let sf = font.as_scaled(PxScale::from(px));
    Glyph {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        advance: sf.h_advance(font.glyph_id(ch)).round() as i32,
        cover: Vec::new(),
        pending: true,
    }
}

/// 字库里有没有这个字（0 号字形是 .notdef）。
fn has_glyph(font: &FontRef<'static>, ch: char) -> bool {
    font.glyph_id(ch) != GlyphId(0)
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

impl Text {
    pub fn load() -> Option<Text> {
        let path = std::env::var("R3_FONT")
            .unwrap_or_else(|_| "/usr/resource/fonts/default.otf".to_string());
        Self::load_from(&path)
    }

    pub fn load_from(path: &str) -> Option<Text> {
        let data = std::fs::read(path).ok()?;
        let leaked: &'static [u8] = Box::leak(data.into_boxed_slice());
        match FontRef::try_from_slice(leaked) {
            Ok(font) => {
                eprintln!("font: loaded {} ({} bytes)", path, leaked.len());
                let glyph_async = std::env::var_os("R3_UX_LEGACY").map(|v| v == "0").unwrap_or(true)
                    && std::env::var_os("R3_UX_GLYPH_ASYNC").map(|v| v != "0").unwrap_or(true);
                let (async_tx, async_rx) = if glyph_async {
                    let (job_tx, job_rx) = std::sync::mpsc::sync_channel::<GlyphJob>(24);
                    let (done_tx, done_rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        unsafe {
                            let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15);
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
                    font,
                    fallbacks: (0..FALLBACKS.len()).map(|_| Slot::Unloaded).collect(),
                    which: HashMap::new(),
                    cache: HashMap::new(),
                    advance_cache: HashMap::new(),
                    budget_us: u32::MAX,
                    spent_us: 0,
                    generation: 1,
                    pending_touched: false,
                    pending_keys: std::collections::HashSet::new(),
                    async_tx,
                    async_rx,
                    inflight: std::collections::HashSet::new(),
                    deferred_jobs: Vec::new(),
                    deferred_keys: std::collections::HashSet::new(),
                    completed: std::collections::HashSet::new(),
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

    /// 每帧重试因有界通道满而未能入队的任务。
    fn flush_deferred_jobs(&mut self) {
        if self.deferred_jobs.is_empty() {
            return;
        }
        let jobs = std::mem::take(&mut self.deferred_jobs);
        self.deferred_keys.clear();
        for job in jobs {
            if self.inflight.contains(&job.key) {
                continue;
            }
            let Some(tx) = self.async_tx.as_ref() else {
                continue;
            };
            let key = job.key;
            match tx.try_send(job) {
                Ok(()) => {
                    self.inflight.insert(key);
                }
                Err(std::sync::mpsc::TrySendError::Full(job)) => {
                    if self.deferred_jobs.len() < DEFERRED_JOB_CAP {
                        self.deferred_keys.insert(job.key);
                        self.deferred_jobs.push(job);
                    }
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                    self.async_tx = None;
                    self.async_rx = None;
                    self.inflight.clear();
                    self.deferred_keys.clear();
                    self.deferred_jobs.clear();
                    break;
                }
            }
        }
    }

    /// 非阻塞回收后台完成的字形。返回本帧新完成的数量，供主循环请求重绘。
    pub fn pump_async(&mut self) -> usize {
        self.flush_deferred_jobs();
        let mut completed = 0;
        let mut disconnected = false;
        let mut batch = Vec::new();
        if let Some(rx) = self.async_rx.as_ref() {
            // 大量冷字符同时完成时，位图插入本身也可能耗时；每帧最多发布
            // 8 个，剩余结果留在有界语义的 MPSC 队列中下帧继续取。
            for _ in 0..8 {
                match rx.try_recv() {
                    Ok(item) => batch.push(item),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for (key, glyph) in batch {
            self.inflight.remove(&key);
            self.publish_glyph(key, glyph);
            completed += 1;
        }
        if disconnected {
            self.async_rx = None;
            self.async_tx = None;
            self.inflight.clear();
        }
        completed
    }

    fn publish_glyph(&mut self, key: GlyphKey, glyph: Glyph) {
        self.completed.insert(key);
        self.cache.insert(key, glyph);
        if self.cache.len() > GLYPH_CACHE_CAP {
            // 整体失效比 LRU 链表更简单，也不会把 completed 与 cache 留在
            // 不一致状态。inflight/deferred 不清，正在执行的任务仍可发布。
            self.cache.clear();
            self.completed.clear();
        }
        self.generation = self.generation.wrapping_add(1);
    }

    fn queue_async(&mut self, key: GlyphKey, ch: char, px: f32, font: FontRef<'static>) {
        if self.inflight.contains(&key) || self.deferred_keys.contains(&key) {
            return;
        }
        let Some(tx) = self.async_tx.as_ref() else {
            return;
        };
        match tx.try_send(GlyphJob { key, ch, px, font }) {
            Ok(()) => {
                self.inflight.insert(key);
            }
            Err(std::sync::mpsc::TrySendError::Full(job)) => {
                if self.deferred_jobs.len() < DEFERRED_JOB_CAP {
                    self.deferred_keys.insert(key);
                    self.deferred_jobs.push(job);
                }
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                self.async_tx = None;
                self.async_rx = None;
                self.inflight.clear();
                self.deferred_keys.clear();
                self.deferred_jobs.clear();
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

    pub fn take_pending_keys(&mut self) -> std::collections::HashSet<GlyphKey> {
        std::mem::take(&mut self.pending_keys)
    }

    pub fn glyph_ready_key(&self, key: &GlyphKey) -> bool {
        self.completed.contains(key)
            || self.cache.get(key).is_some_and(|g| !g.pending)
    }

    /// 第 `i` 个字库：0 是主字体，n+1 是 `FALLBACKS[n]`。
    fn at(&self, i: usize) -> &FontRef<'static> {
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
                        Some(font)
                    }
                    Err(e) => {
                        eprintln!("font: cannot parse {}: {:?}", path, e);
                        None
                    }
                },
            };
            self.fallbacks[i] = match loaded {
                Some(f) => Slot::Loaded(f),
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
        if has_glyph(&self.font, ch) {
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
        self.which.insert(ch, found);
        found
    }

    fn glyph(&mut self, ch: char, px: f32) -> &Glyph {
        let key = (ch, (px * 4.0) as u32);
        let allow = self.spent_us < self.budget_us;
        let async_on = self.async_tx.is_some();
        let pending = self.cache.get(&key).is_some_and(|g| g.pending);
        if pending {
            self.pending_touched = true;
            self.pending_keys.insert(key);
        }
        if pending && async_on {
            let i = self.pick(ch);
            let font = self.at(i).clone();
            self.queue_async(key, ch, px, font);
        } else if self.cache.contains_key(&key) {
            // 同步回退：之前只占位的字形，预算够就趁这一帧补上。
            if allow && pending {
                let i = self.pick(ch);
                let font = self.at(i);
                let t = std::time::Instant::now();
                let g = rasterize(font, ch, px);
                let elapsed = t.elapsed().as_micros() as u32;
                self.spent_us = self.spent_us.saturating_add(elapsed);
                self.publish_glyph(key, g);
            }
        } else if async_on || !allow {
            self.pending_touched = true;
            self.pending_keys.insert(key);
            let i = self.pick(ch);
            let font = self.at(i).clone();
            let g = placeholder(&font, ch, px);
            self.cache.insert(key, g);
            self.generation = self.generation.wrapping_add(1);
            if async_on {
                self.queue_async(key, ch, px, font);
            }
        } else {
            let i = self.pick(ch);
            let font = self.at(i);
            let t = std::time::Instant::now();
            let g = rasterize(font, ch, px);
            let elapsed = t.elapsed().as_micros() as u32;
            self.spent_us = self.spent_us.saturating_add(elapsed);
            self.publish_glyph(key, g);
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
        // 首次 pick 可能触发回退字体加载；此前若已按缺字字体缓存过同字符
        // 宽度，必须丢弃，否则会一直使用错误的 fallback 前进宽度。
        self.advance_cache.retain(|(c, size), _| (*c, *size) != key);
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
        // 只需知道“是否超限”，不必测量完整长字符串。旧实现先求整串宽度，
        // 会为不可见的后缀也栅格化字形，长标题/路径滚动时形成明显尖峰。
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
            return s.to_string();
        }
        let dots = self.width("…", px);
        let mut out = String::new();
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
        out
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
        color: u16,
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
        lut: &[u16; 256],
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
        color: u16,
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
        color: u16,
        alpha: u32,
    ) {
        let tw = self.width(s, px);
        self.draw(c, x1 - tw, baseline, s, px, color, alpha);
    }
}
