//! Bounded artwork plans, cache entries and the library/thumbnail worker.

use crate::{canvas::Pixel, services::telemetry, shell::gen_art};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
};

pub(crate) const ROW_THUMB: i32 = 64;
pub(crate) const GRID_COVER: i32 = 208;

/// 缩略封面缓存条数上限（按尺寸分开存，每项约 size² × 4 字节）。
pub(crate) const THUMB_CAP: usize = 24;
/// 不同尺寸的真实封面共用条数与像素上限，优先保留可见项。
pub(crate) const ART_CAP: usize = 32;
// 2.5 MiB of decoded XRGB8888 covers irrespective of the mix of sizes.
pub(crate) const ART_PIXEL_BUDGET: usize = 640 * 1024;
pub(crate) const ART_INFLIGHT: usize = 6;
pub(crate) const NEGATIVE_CAP: usize = 64;
// At most nine partial/full rows when the controls retract, plus four
// predictions. Only the existing six decode slots can be in flight.
pub(crate) const ART_WINDOW: usize = 9 + 4;
#[derive(Default, Clone, Copy)]
pub(crate) struct ArtPlan {
    pub(crate) keys: [u64; ART_WINDOW],
    pub(crate) hints: [bool; ART_WINDOW],
    pub(crate) len: usize,
}

impl ArtPlan {
    pub(crate) fn add(&mut self, key: &str, hint: bool) -> Option<usize> {
        let hash = art_key_hash(key);
        if let Some(i) = self.keys[..self.len].iter().position(|&h| h == hash) {
            // Small circular racks can expose the projected landing album
            // again as a visible neighbour. A real request wins.
            self.hints[i] &= hint;
            return None;
        }
        if self.len == ART_WINDOW {
            return None;
        }
        let i = self.len;
        self.keys[i] = hash;
        self.hints[i] = hint;
        self.len += 1;
        Some(i)
    }

    // Only use the hash to schedule work. Cache hits still compare full keys.
    pub(crate) fn rank(&self, job: &ArtJob) -> Option<usize> {
        if !job.planned {
            return Some(0);
        }
        self.keys[..self.len]
            .iter()
            .position(|&hash| hash == job.hash)
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct ArtWindow {
    pub(crate) plan: Option<ArtPlan>,
    pub(crate) retired_before: u64,
}
pub(crate) type ArtPriority = Arc<std::sync::Mutex<ArtWindow>>;
pub(crate) type ArtRequest = (u64, String, String, usize);
#[derive(Debug)]
pub(crate) struct ArtJob {
    pub(crate) request: ArtRequest,
    pub(crate) hash: u64,
    // A parked library can still serve the queue, desktop or lock screen.
    // Their 64px requests must bypass the last visible list's priority.
    pub(crate) planned: bool,
}
impl From<ArtRequest> for ArtJob {
    fn from(request: ArtRequest) -> Self {
        Self {
            request,
            hash: 0,
            planned: false,
        }
    }
}
/// 结果把请求里的键/路径缓冲一起还回界面线程，供下次请求复用。
pub(crate) type ArtResult = (u64, String, String, Option<Vec<Pixel>>);
pub(crate) type ArtChannels<T = ArtRequest> = (
    crate::ui_sync::UiSender<T>,
    crate::ui_sync::UiReceiver<ArtResult>,
);
pub(crate) type WarmPair = (Vec<Pixel>, Vec<Pixel>);

/// 封面缓存项。键字符串来自预分配池，淘汰时归还池中；
/// 顺序用递增代号维护，避免在界面线程复制键字符串。
pub(crate) struct ArtEntry {
    pub(crate) hash: u64,
    pub(crate) key: String,
    pub(crate) gen: u64,
    pub(crate) px: Option<Vec<Pixel>>,
}

pub(crate) fn art_key_hash(key: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in key.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(crate) fn art_px_of<'a>(art: &'a [ArtEntry], key: &str) -> Option<&'a Vec<Pixel>> {
    let hash = art_key_hash(key);
    art.iter()
        .find(|e| e.hash == hash && e.key == key)
        .and_then(|e| e.px.as_ref())
}

/// The shell can request thumbnails without loading the library or warming
/// its album grid. Each owner has a separate, bounded request/result pair.
pub(crate) fn thumbnail_worker(capacity: usize) -> ArtChannels {
    artwork_worker(capacity, None, None)
}

pub(crate) fn artwork_worker<T: Into<ArtJob> + Send + 'static>(
    capacity: usize,
    warm: Option<crate::ui_sync::UiSender<WarmPair>>,
    priority: Option<ArtPriority>,
) -> ArtChannels<T> {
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
            if res_tx.is_closed() {
                break;
            }
            // Read priorities *after* draining: a new job may have arrived
            // with an updated window while this worker was descheduled.
            let window = priority
                .as_ref()
                .map(|p| {
                    queued.extend(
                        req_rx
                            .try_iter()
                            .take(capacity.saturating_sub(queued.len()))
                            .map(|j| -> ArtJob { j.into() }),
                    );
                    *p.lock().unwrap_or_else(|e| e.into_inner())
                })
                .unwrap_or_default();
            let (i, rank) = if let Some(plan) = &window.plan {
                queued
                    .iter()
                    .enumerate()
                    .map(|(i, job)| (i, plan.rank(job)))
                    .min_by_key(|&(_, rank)| rank)
                    .unwrap()
            } else {
                (0, Some(0))
            };
            let job = queued.remove(i);
            let (epoch, key, path, size) = job.request;
            // Release cancelled slots before doing more I/O. A zero-length
            // reply is retryable; only None means a genuine missing cover.
            if rank.is_none() || epoch < window.retired_before {
                if res_tx.send((epoch, key, path, Some(Vec::new()))).is_err() {
                    break;
                }
                continue;
            }
            let cache_only =
                job.planned && window.plan.is_some_and(|plan| plan.hints[rank.unwrap()]);
            let timer = telemetry::start();
            // 损坏或异常的封面数据不能让解码线程整个死掉，否则之后再也不会加载。
            let px = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let cover = if cache_only {
                    crate::cover::cached(&path, size)
                } else {
                    crate::cover::load(&path, size)
                };
                cover.map(|c| Arc::unwrap_or_clone(c.px))
            }))
            .ok()
            .flatten();
            telemetry::finish(
                timer,
                "worker",
                "cover_decode_resize",
                epoch,
                1,
                px.as_ref()
                    .map_or(0, |p| p.len() * crate::canvas::PIXEL_BYTES),
                px.is_some(),
            );
            let result = if cache_only && px.is_none() {
                Some(Vec::new())
            } else {
                px
            };
            if res_tx.send((epoch, key, path, result)).is_err() {
                break;
            }
        }
    });
    (art_req, art_rx)
}

/// One UI-thread cache per system. The shell holds a weak link, so releasing
/// the last browser also disconnects the bounded decoder and drops its pixels.
pub(crate) type Covers = Rc<RefCell<CoverCache>>;
#[derive(Default)]
pub(crate) struct CoverPool(Weak<RefCell<CoverCache>>);

impl CoverPool {
    pub(crate) fn live(&self) -> Option<Covers> {
        self.0.upgrade()
    }
    pub(crate) fn open(&mut self) -> Covers {
        if let Some(cache) = self.live() {
            return cache;
        }
        let cache = Rc::new(RefCell::new(CoverCache::new()));
        self.0 = Rc::downgrade(&cache);
        cache
    }
}
/// 预分配并提前写入容量范围，把首次触页放在启动阶段，避免滚动时在内存紧张下
/// 因为匿名页首次缺页触发内核回收而卡帧。
pub(crate) fn warmed_string(cap: usize) -> String {
    let mut s = String::with_capacity(cap);
    for _ in 0..cap {
        s.push(' ');
    }
    s.clear();
    s
}

pub(crate) struct CoverCache {
    pub(crate) grid_warm: Option<crate::ui_sync::UiReceiver<WarmPair>>,
    pub(crate) art_requests_enabled: bool,
    pub(crate) art_epoch: u64,
    // Includes outstanding requests from older track revisions.
    pub(crate) art_inflight: usize,
    pub(crate) art_priority: ArtPriority,
    pub(crate) art_hints: [u64; ART_WINDOW],
    pub(crate) art_retry: bool,
    /// 专辑封面缩略图（内嵌封面，后台线程读），键见 `art_key`。
    pub(crate) art: Vec<ArtEntry>,
    pub(crate) art_gen: u64,
    pub(crate) art_key_pool: Vec<String>,
    pub(crate) art_path_pool: Vec<String>,
    /// 已经发过请求、还没回来的封面键哈希。
    pub(crate) art_pending: std::collections::HashSet<u64>,
    /// 先断开结果通道，工作线程便可跳过尚未解码的请求。
    pub(crate) art_rx: crate::ui_sync::UiReceiver<ArtResult>,
    /// 后台封面请求：(代次, 缓存键, 曲目路径, 目标边长)。
    pub(crate) art_req: crate::ui_sync::UiSender<ArtJob>,
}
impl CoverCache {
    fn new() -> Self {
        let (warm_tx, grid_warm) = if std::env::var_os("R3_UX_GRID_WARM").is_none_or(|v| v != "0") {
            let (tx, rx) = crate::ui_sync::channel(1);
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };
        let art_priority = ArtPriority::default();
        let (art_req, art_rx) = artwork_worker(ART_INFLIGHT, warm_tx, Some(art_priority.clone()));
        Self {
            grid_warm,
            art_requests_enabled: std::env::var_os("R3_UX_ART").is_none_or(|v| v != "0"),
            art_epoch: 0,
            art_inflight: 0,
            art_priority,
            art_hints: [0; ART_WINDOW],
            art_retry: false,
            art: Vec::with_capacity(ART_CAP + NEGATIVE_CAP),
            art_gen: 0,
            art_key_pool: (0..ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8)
                .map(|_| warmed_string(384))
                .collect(),
            art_path_pool: (0..ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8)
                .map(|_| warmed_string(384))
                .collect(),
            art_pending: std::collections::HashSet::with_capacity(ART_INFLIGHT + 4),
            art_req,
            art_rx,
        }
    }
    pub(crate) fn pending(&self) -> bool {
        self.art_inflight > 0 || self.art_retry
    }
    pub(crate) fn reset(&mut self) {
        self.art_hints.fill(0);
        self.art_retry = false;
        self.art_epoch = self.art_epoch.wrapping_add(1);
        for e in self.art.drain(..) {
            if e.key.capacity() >= 256
                && self.art_key_pool.len() < ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8
            {
                self.art_key_pool.push(e.key);
            }
        }
        self.art_pending.clear();
    }
    /// 收后台线程读回来的真实封面。
    fn art_entry(&self, key: &str) -> Option<&ArtEntry> {
        let hash = art_key_hash(key);
        self.art.iter().find(|e| e.hash == hash && e.key == key)
    }

    pub(crate) fn art_contains(&self, key: &str) -> bool {
        self.art_entry(key).is_some()
    }

    pub(crate) fn art_px(&self, key: &str) -> Option<&Vec<Pixel>> {
        art_px_of(&self.art, key)
    }

    pub(crate) fn poll_art(&mut self, mut invalidate: impl FnMut(&str)) -> bool {
        let mut changed = std::mem::take(&mut self.art_retry);
        while let Ok((epoch, key, path, px)) = self.art_rx.try_recv() {
            self.art_inflight = self.art_inflight.saturating_sub(1);
            if self.art_path_pool.len() < ART_CAP + NEGATIVE_CAP + ART_INFLIGHT + 8 {
                if path.capacity() >= 256 {
                    self.art_path_pool.push(path);
                }
            }
            // Draining stale work releases bounded channel capacity, so retry visible requests.
            if epoch != self.art_epoch {
                telemetry::count("discard", "cover", epoch, 1, 0);
                if key.capacity() >= 256 {
                    self.art_key_pool.push(key);
                }
                changed = true;
                continue;
            }
            self.art_pending.remove(&art_key_hash(&key));
            if px.as_ref().is_some_and(Vec::is_empty) {
                if key.capacity() >= 256 {
                    self.art_key_pool.push(key);
                }
                changed = true;
                continue;
            }
            invalidate(&key);
            let px = px.filter(|v| v.len() <= ART_PIXEL_BUDGET);
            self.art_gen = self.art_gen.wrapping_add(1);
            let gen = self.art_gen;
            let hash = art_key_hash(&key);
            // 重复键（极少见）先移除旧项并回收旧键。
            if let Some(pos) = self.art.iter().position(|e| e.hash == hash && e.key == key) {
                let old = self.art.swap_remove(pos);
                if old.key.capacity() >= 256 {
                    self.art_key_pool.push(old.key);
                }
            }
            self.art.push(ArtEntry { hash, key, gen, px });
            let mut pos_count = self.art.iter().filter(|e| e.px.is_some()).count();
            let mut pixels: usize = self
                .art
                .iter()
                .filter_map(|e| e.px.as_ref())
                .map(Vec::len)
                .sum();
            while pos_count > ART_CAP || pixels > ART_PIXEL_BUDGET {
                let Some((idx, _)) = self
                    .art
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.px.is_some())
                    .min_by_key(|(_, e)| e.gen)
                else {
                    break;
                };
                let old = self.art.swap_remove(idx);
                if let Some(buf) = old.px {
                    pixels = pixels.saturating_sub(buf.len());
                }
                pos_count -= 1;
                telemetry::count("evict", "cover", epoch, 1, 0);
                invalidate(&old.key);
                if old.key.capacity() >= 256 {
                    self.art_key_pool.push(old.key);
                }
            }
            let mut neg_count = self.art.len() - pos_count;
            while neg_count > NEGATIVE_CAP {
                let Some((idx, _)) = self
                    .art
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.px.is_none())
                    .min_by_key(|(_, e)| e.gen)
                else {
                    break;
                };
                let old = self.art.swap_remove(idx);
                neg_count -= 1;
                telemetry::count("evict", "missing_cover", epoch, 1, 0);
                invalidate(&old.key);
                if old.key.capacity() >= 256 {
                    self.art_key_pool.push(old.key);
                }
            }
            changed = true;
        }
        changed
    }

    pub(crate) fn publish_plan(&mut self, plan: ArtPlan) -> bool {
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
            if plan.hints[i] && old.contains(&plan.keys[i]) {
                plan.keys[i]
            } else {
                0
            }
        });
        // Promote only visible hits, never predictions. Reversing a flick
        // must not evict the current centre while loading the opposite side.
        for entry in &mut self.art {
            if plan.keys[..plan.len]
                .iter()
                .enumerate()
                .any(|(i, &h)| !plan.hints[i] && h == entry.hash)
            {
                self.art_gen = self.art_gen.wrapping_add(1);
                entry.gen = self.art_gen;
            }
        }
        true
    }

    pub(crate) fn queue_art(
        &mut self,
        key: &str,
        path: &str,
        size: i32,
        place: Option<(&ArtPlan, usize)>,
    ) {
        let hash = place.map_or_else(|| art_key_hash(key), |(plan, i)| plan.keys[i]);
        if !self.art_requests_enabled
            || path.is_empty()
            || self.art_inflight >= ART_INFLIGHT
            || self.art_pending.contains(&hash)
            || self.art.iter().any(|e| e.hash == hash && e.key == key)
            || place.is_some_and(|(p, i)| p.hints[i] && self.art_hints[i] == hash)
        {
            return;
        }
        let mut key_buf = self
            .art_key_pool
            .pop()
            .unwrap_or_else(|| String::with_capacity(384));
        let mut path_buf = self
            .art_path_pool
            .pop()
            .unwrap_or_else(|| String::with_capacity(384));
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
                    if plan.hints[i] {
                        self.art_hints[i] = hash;
                    }
                }
            }
            Err(err) => {
                let job = match err {
                    crate::ui_sync::TrySendError::Full(r) => {
                        self.art_retry = true;
                        r
                    }
                    crate::ui_sync::TrySendError::Disconnected(r) => r,
                };
                let (_, key_buf, path_buf, _) = job.request;
                self.art_key_pool.push(key_buf);
                self.art_path_pool.push(path_buf);
            }
        }
    }

    pub(crate) fn leave_art_window(&mut self) {
        let Ok(mut window) = self.art_priority.try_lock() else {
            self.art_retry = true;
            return;
        };
        if window.plan.take().is_some() {
            // Old hints must not become regular decodes when returning to
            // the album grid. Count their slots until the worker replies.
            self.art_epoch = self.art_epoch.wrapping_add(1);
            window.retired_before = self.art_epoch;
            self.art_pending.clear();
            self.art_hints.fill(0);
        }
    }
}
