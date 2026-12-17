//! A single decoder for the playing track. Queue at most one newer request
//! and one completed cover. Never hold a lock while reading or decoding.

use crate::cover::Cover;
use crate::shell::{telemetry, writer::LatestWriter};
use std::sync::{Arc, Mutex};

type Request = (u64, Option<String>);
type ResultSlot = Arc<Mutex<Option<(u64, Cover)>>>;

pub(crate) struct CurrentCover {
    key: Option<String>,
    revision: u64,
    generation: u64,
    requests: LatestWriter<Request>,
    result: ResultSlot,
}

impl CurrentCover {
    pub fn new() -> std::io::Result<Self> {
        Self::with_loader(|path| crate::cover::load(path, 336))
    }

    fn with_loader(mut load: impl FnMut(&str) -> Option<Cover> + Send + 'static) -> std::io::Result<Self> {
        let result: ResultSlot = Arc::new(Mutex::new(None));
        let ready = Arc::clone(&result);
        let requests = LatestWriter::with_kind("r3-cover", "cover_request", move |(id, key): Request| {
            let Some(path) = key else { return };
            let start = telemetry::start();
            let cover = load(&path);
            let size = cover.as_ref().map_or(0, |c| c.px.len() * 2);
            telemetry::finish(start, "worker", "current_cover", id, 1, size, cover.is_some());
            let old = {
                let mut slot = ready.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut *slot, cover.map(|c| (id, c)))
            };
            if old.is_some() { telemetry::count("discard", "cover_result", id, 1, 0); }
        })?;
        Ok(Self { key: None, revision: 0, generation: 0, requests, result })
    }

    /// Changing to no media also cancels an outstanding request. Compare
    /// generations even on A→B→A and on a rescan with the same pathname.
    pub fn poll(&mut self, key: Option<&str>, revision: u64) -> Option<(String, Cover)> {
        if self.key.as_deref() != key || self.revision != revision {
            self.key = key.map(str::to_owned);
            self.revision = revision;
            self.generation = self.generation.wrapping_add(1);
            self.requests.submit((self.generation, self.key.clone()));
        }
        let (id, cover) = self.result.try_lock().ok()?.take()?;
        if id != self.generation {
            telemetry::count("discard", "cover_result", id, 1, cover.px.len() * 2);
            return None;
        }
        Some((self.key.clone()?, cover))
    }

    pub fn record_sizes(&self) {
        let slot = self.result.lock().unwrap_or_else(|e| e.into_inner());
        let count = usize::from(slot.is_some());
        let size = slot.as_ref().map_or(0, |(_, c)| c.px.len() * 2);
        drop(slot);
        telemetry::count("queue", "cover_request", self.generation,
                         usize::from(self.requests.pending()), 0);
        telemetry::count("queue", "cover_result", self.generation, count, size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    fn image(color: u16) -> Cover {
        Cover { px: vec![color], pal: (color, color) }
    }

    #[test]
    fn slow_cover_keeps_only_latest_request_and_rejects_stale_aba() {
        let (send, started) = channel();
        let (release, wait) = channel();
        let mut n = 0;
        let mut worker = CurrentCover::with_loader(move |key| {
            n += 1;
            send.send((key.to_owned(), n)).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            Some(image(n))
        }).unwrap();
        let timeout = Duration::from_secs(5);
        assert!(worker.poll(Some("a"), 1).is_none());
        assert_eq!(started.recv_timeout(timeout).unwrap(), ("a".into(), 1));
        for i in 0..100 {
            assert!(worker.poll(Some(&format!("b{i}")), 1).is_none());
        }
        assert!(worker.poll(Some("a"), 1).is_none());
        assert!(worker.requests.pending());
        release.send(()).unwrap();
        assert_eq!(started.recv_timeout(timeout).unwrap(), ("a".into(), 2));
        assert!(worker.poll(Some("a"), 1).is_none());
        assert!(!worker.requests.pending());
        release.send(()).unwrap();
        let start = Instant::now();
        loop {
            if let Some((key, c)) = worker.poll(Some("a"), 1) {
                assert_eq!((key.as_str(), c.px[0]), ("a", 2));
                break;
            }
            assert!(start.elapsed() < timeout);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(started.try_recv().is_err());
    }

    #[test]
    fn rescan_or_no_playback_invalidates_unread_image() {
        let mut worker = CurrentCover::with_loader(|_| None).unwrap();
        assert!(worker.poll(Some("x"), 1).is_none());
        *worker.result.lock().unwrap() = Some((worker.generation, image(1)));
        assert!(worker.poll(Some("x"), 2).is_none());
        *worker.result.lock().unwrap() = Some((worker.generation, image(2)));
        assert!(worker.poll(None, 2).is_none());
    }
}
