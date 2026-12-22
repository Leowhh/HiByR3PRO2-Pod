//! A view owns only its cancellation and search state. Tracks are shared by Arc.
use super::group::{self, SongViewId, ViewCancel};
use crate::services::telemetry;
use std::sync::Arc;

pub(crate) struct SearchRequest {
    pub(crate) id: SongViewId,
    pub(crate) tracks: std::sync::Arc<Vec<crate::shell::Track>>,
    prepared: Option<Arc<group::Prepared>>,
}

pub(crate) struct SearchResult {
    pub(crate) id: SongViewId,
    pub(crate) songs: Vec<usize>,
    pub(crate) sections: Vec<(char, usize)>,
    pub(crate) elapsed_us: i64,
    pub(crate) order_hit: bool,
}

pub(crate) struct Search {
    pub(crate) search_req: std::sync::Arc<std::sync::Mutex<Option<SearchRequest>>>,
    pub(crate) search_slot: std::sync::Arc<std::sync::Mutex<Option<Result<SearchResult, u64>>>>,
    pub(crate) search_worker: std::thread::Thread,
    pub(crate) search_cancel: Arc<ViewCancel>,
    pub(crate) search_bytes: Arc<std::sync::atomic::AtomicUsize>,
}
impl Search {
    pub(crate) fn new() -> Self {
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
                if cancel.stopped() {
                    return;
                }
                let pending: Option<SearchRequest> =
                    req.lock().unwrap_or_else(|e| e.into_inner()).take();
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
                    if request.id.query == "\0panic-worker" {
                        panic!("test worker panic");
                    }
                    if let Some(index) = &request.prepared {
                        cache = group::ViewCache::default();
                        index.run(&request.tracks, &request.id, &cancel)
                    } else {
                        cache.run(&request.tracks, &request.id, &cancel, order)
                    }
                }));
                telemetry::finish(
                    timer,
                    "worker",
                    "search_build",
                    generation,
                    request.tracks.len(),
                    cache.bytes(),
                    matches!(&result, Ok(Some(_))),
                );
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
                let can_warm = request.prepared.is_none() && full && masks && result.is_ok();
                bytes.store(cache.bytes(), std::sync::atomic::Ordering::Relaxed);
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                // Publish first. New input interrupts the optional warmup.
                if can_warm {
                    let warm = telemetry::start();
                    // The first visible sort is interactive. Building search
                    // masks for the entire card after publishing that result
                    // must yield to the newly visible letters and covers.
                    #[cfg(target_arch = "mips")]
                    unsafe {
                        let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 12);
                    }
                    cache.warm(&request.tracks, generation, &cancel);
                    #[cfg(target_arch = "mips")]
                    unsafe {
                        let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 0);
                    }
                    telemetry::finish(
                        warm,
                        "worker",
                        "letter_masks",
                        generation,
                        request.tracks.len(),
                        cache.bytes(),
                        !cancel.cancelled(ViewCancel::key(generation)),
                    );
                    bytes.store(cache.bytes(), std::sync::atomic::Ordering::Relaxed);
                }
            };
            std::thread::spawn(move || {
                // Reopening after startup must not inherit the UI's nice -12.
                unsafe {
                    let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 0);
                }
                run()
            })
            .thread()
            .clone()
        };

        Self {
            search_req,
            search_slot,
            search_worker,
            search_cancel,
            search_bytes,
        }
    }
    pub(crate) fn bytes(&self) -> usize {
        self.search_bytes.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(crate) fn begin(&self, generation: u64) {
        self.search_cancel.restart(generation);
        *self.search_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    pub(crate) fn submit(&self, host: &crate::shell::Shell, id: SongViewId) {
        let request = SearchRequest {
            id,
            tracks: Arc::clone(&host.tracks),
            prepared: host.catalog.index.search.get().cloned(),
        };
        *self.search_req.lock().unwrap_or_else(|e| e.into_inner()) = Some(request);
        self.search_worker.unpark();
    }
    pub(crate) fn take(&self) -> Option<Result<SearchResult, u64>> {
        match self.search_slot.try_lock() {
            Ok(mut slot) => slot.take(),
            Err(std::sync::TryLockError::WouldBlock) => None,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().take(),
        }
    }
}
impl Drop for Search {
    fn drop(&mut self) {
        self.search_cancel.stop();
        self.search_worker.unpark();
    }
}
