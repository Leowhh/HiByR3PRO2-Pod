//! Bounded artwork plans, cache entries and the library/thumbnail worker.

use super::*;

/// 缩略封面缓存条数上限（按尺寸分开存，每项约 size² × 4 字节）。
pub(super) const THUMB_CAP: usize = 24;
/// 不同尺寸的真实封面共用条数与像素上限，优先保留可见项。
pub(super) const ART_CAP: usize = 32;
// 2.5 MiB of decoded XRGB8888 covers irrespective of the mix of sizes.
pub(super) const ART_PIXEL_BUDGET: usize = 640 * 1024;
pub(super) const ART_INFLIGHT: usize = 6;
pub(super) const NEGATIVE_CAP: usize = 64;
// At most nine partial/full rows when the controls retract, plus four
// predictions. Only the existing six decode slots can be in flight.
pub(super) const ART_WINDOW: usize = 9 + 4;
#[derive(Default, Clone, Copy)]
pub(super) struct ArtPlan {
    pub(super) keys: [u64; ART_WINDOW],
    pub(super) hints: [bool; ART_WINDOW],
    pub(super) len: usize,
}

impl ArtPlan {
    pub(super) fn add(&mut self, key: &str, hint: bool) -> Option<usize> {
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
    pub(super) fn rank(&self, job: &ArtJob) -> Option<usize> {
        if !job.planned && job.request.3 != GRID_COVER as usize {
            return Some(0);
        }
        self.keys[..self.len]
            .iter()
            .position(|&hash| hash == job.hash)
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct ArtWindow {
    pub(super) plan: Option<ArtPlan>,
    pub(super) retired_before: u64,
}
pub(super) type ArtPriority = Arc<std::sync::Mutex<ArtWindow>>;
pub(crate) type ArtRequest = (u64, String, String, usize);
#[derive(Debug)]
pub(super) struct ArtJob {
    pub(super) request: ArtRequest,
    pub(super) hash: u64,
    // A parked library can still serve the queue, desktop or lock screen.
    // Their 64px requests must bypass the last visible list's priority.
    pub(super) planned: bool,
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
pub(super) type ArtChannels<T = ArtRequest> = (
    crate::ui_sync::UiSender<T>,
    crate::ui_sync::UiReceiver<ArtResult>,
);
pub(super) type WarmPair = (Vec<Pixel>, Vec<Pixel>);

/// 封面缓存项。键字符串来自预分配池，淘汰时归还池中；
/// 顺序用递增代号维护，避免在界面线程复制键字符串。
pub(super) struct ArtEntry {
    pub(super) hash: u64,
    pub(super) key: String,
    pub(super) gen: u64,
    pub(super) px: Option<Vec<Pixel>>,
}

pub(super) fn art_key_hash(key: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in key.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(super) fn art_px_of<'a>(art: &'a [ArtEntry], key: &str) -> Option<&'a Vec<Pixel>> {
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

pub(super) fn artwork_worker<T: Into<ArtJob> + Send + 'static>(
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
