//! A single decoder for the playing track. Queue at most one newer request
//! and one completed cover. Never hold a lock while reading or decoding.

use crate::cover::Cover;
use crate::shell::{telemetry, writer::LatestWriter, AdjacentCover, Shell, ART_B};
use std::sync::{Arc, Mutex};

type Request = (u64, Option<String>, bool);
// A negative reply must also release the single worker slot.
type ResultSlot = Arc<Mutex<Option<(u64, Option<Cover>)>>>;

pub(crate) struct CurrentCover {
    key: Option<String>,
    loading: Option<String>,
    cache_only: bool,
    revision: u64,
    generation: u64,
    requests: LatestWriter<Request>,
    result: ResultSlot,
}

impl CurrentCover {
    pub fn new() -> std::io::Result<Self> {
        Self::with_loader(|path| crate::cover::load(path, ART_B as usize))
    }

    fn with_loader(mut load: impl FnMut(&str) -> Option<Cover> + Send + 'static) -> std::io::Result<Self> {
        let result: ResultSlot = Arc::new(Mutex::new(None));
        let ready = Arc::clone(&result);
        let requests = LatestWriter::with_kind("r3-cover", "cover_request", move |(id, key, cached): Request| {
            let Some(path) = key else { return };
            let start = telemetry::start();
            let cover = if cached { crate::cover::cached(&path, ART_B as usize) } else { load(&path) };
            let size = cover.as_ref().map_or(0, |c| c.px.len() * crate::canvas::PIXEL_BYTES);
            telemetry::finish(start, "worker", "current_cover", id, 1, size, cover.is_some());
            let old = {
                let mut slot = ready.lock().unwrap_or_else(|e| e.into_inner());
                slot.replace((id, cover))
            };
            if old.is_some() { telemetry::count("discard", "cover_result", id, 1, 0); }
        })?;
        Ok(Self { key: None, loading: None, cache_only: false, revision: 0, generation: 0, requests, result })
    }

    fn request(&mut self, path: Option<String>, cached: bool) {
        self.generation = self.generation.wrapping_add(1);
        self.loading = path;
        self.cache_only = cached;
        self.requests.submit((self.generation, self.loading.clone(), cached));
    }

    fn receive(&mut self) -> Option<(String, Option<Cover>)> {
        let (id, cover) = self.result.try_lock().ok()?.take()?;
        if id != self.generation {
            let bytes = cover.map_or(0, |c| c.px.len() * crate::canvas::PIXEL_BYTES);
            telemetry::count("discard", "cover_result", id, 1, bytes);
            return None;
        }
        Some((self.loading.take()?, cover))
    }

    pub fn poll_shell(&mut self, h: &mut Shell, lit: bool) -> bool {
        let live = lit && h.live_player_cover();
        if !live && h.in_motion() { return false; }
        let available = crate::shell::cached_mem_available_kb().unwrap_or(0);
        let neighbors = if live && available >= 9 * 1024 { h.player_neighbors() } else { [None; 2] };
        // Avoid speculative source decodes around high-rate playback and
        // under pressure. Cached reads still use the full-size TF store.
        let cached = available < 14 * 1024 || (h.playback.playing && h.playback.rate > 48_000);
        let changed = self.update(h, neighbors, cached);
        h.player_cover_pending = live && self.loading.is_some();
        changed
    }

    fn update(&mut self, h: &mut Shell, neighbors: [Option<usize>; 2], cached: bool) -> bool {
        let key = h.playback.art_key();
        let revision_change = self.revision != h.tracks_revision;
        let mut changed = false;
        let mut incoming = None;
        if revision_change || key.is_none() { h.adjacent_covers.clear(); }
        if revision_change || self.key.as_deref() != key {
            self.key = key.map(str::to_owned);
            self.revision = h.tracks_revision;
            // A finished speculative image becomes the current image on the
            // very first frame of the glide. An in-progress decode follows
            // the same path without restarting. A rescan always supersedes it.
            if let Some(path) = key {
                if let Some(i) = h.adjacent_covers.iter().position(|a| a.path == path) {
                    incoming = h.adjacent_covers.swap_remove(i).image;
                }
            }
            if incoming.is_some() || key.is_none() {
                if self.loading.is_some() { self.request(None, false); }
            } else if revision_change || self.loading != self.key {
                self.request(self.key.clone(), false);
            }
        }
        let paths = neighbors.map(|id| id.and_then(|i| h.tracks.get(i)).map(|t| t.path.as_str()));
        let wanted = |path: &str| paths.contains(&Some(path)) && Some(path) != key;
        h.adjacent_covers.retain(|a| wanted(&a.path) && (cached || !a.probe_only || a.image.is_some()));
        if self.loading.as_deref().is_some_and(|p| Some(p) != key && !wanted(p)) {
            self.request(None, false);
        }
        if let Some((path, image)) = self.receive() {
            if Some(path.as_str()) == key {
                if self.cache_only && image.is_none() {
                    // The in-flight cache probe became the current track.
                    self.request(Some(path), false);
                } else {
                    incoming = image;
                }
            } else if wanted(&path) {
                changed = image.is_some();
                if cached || !self.cache_only || image.is_some() {
                    h.adjacent_covers.push(AdjacentCover { path, image, probe_only: self.cache_only });
                }
            }
        }
        if let Some(image) = incoming {
            // Recycle the outgoing Arc for an immediate swipe back. Compare
            // paths, not indices: multiple CUE tracks can share one file.
            if let Some((path, px, pal)) = h.cover.take() {
                if !revision_change && wanted(&path) {
                    h.adjacent_covers.push(AdjacentCover {
                        path, image: Some(Cover { px, pal }), probe_only: false,
                    });
                }
            }
            h.set_cover(self.key.clone().unwrap(), image.px, image.pal);
            changed = true;
        }
        if self.loading.is_none() {
            for i in neighbors.into_iter().flatten() {
                let path = &h.tracks[i].path;
                if self.key.as_ref() == Some(path)
                    || h.cover.as_ref().is_some_and(|(k, _, _)| k == path)
                    || h.adjacent_covers.iter().any(|a| a.path == *path) { continue; }
                self.request(Some(path.clone()), cached);
                break;
            }
        }
        debug_assert!(h.adjacent_covers.len() <= 2);
        changed
    }

    pub fn record_sizes(&self) {
        let slot = self.result.lock().unwrap_or_else(|e| e.into_inner());
        let count = usize::from(slot.is_some());
        let size = slot.as_ref().and_then(|(_, c)| c.as_ref())
            .map_or(0, |c| c.px.len() * crate::canvas::PIXEL_BYTES);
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

    fn image(color: crate::canvas::Pixel) -> Cover {
        Cover { px: Arc::new(vec![color]), pal: (color, color) }
    }

    fn select(h: &mut Shell, path: &str, revision: u64) {
        h.tracks = Arc::new(vec![crate::shell::Track::from_path(path)]);
        h.tracks_revision = revision;
        h.preview_playback(0, 0, 100, 100);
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
        let mut h = Shell::new();
        select(&mut h, "a", 1);
        assert!(!worker.poll_shell(&mut h, true));
        assert_eq!(started.recv_timeout(timeout).unwrap(), ("a".into(), 1));
        for i in 0..100 {
            select(&mut h, &format!("b{i}"), 1);
            assert!(!worker.poll_shell(&mut h, true));
        }
        select(&mut h, "a", 1);
        assert!(!worker.poll_shell(&mut h, true));
        assert!(worker.requests.pending());
        release.send(()).unwrap();
        assert_eq!(started.recv_timeout(timeout).unwrap(), ("a".into(), 2));
        assert!(!worker.poll_shell(&mut h, true));
        assert!(!worker.requests.pending());
        release.send(()).unwrap();
        let start = Instant::now();
        loop {
            if worker.poll_shell(&mut h, true) {
                let (key, px, _) = h.cover.as_ref().unwrap();
                assert_eq!((key.as_str(), px[0]), ("a", 2));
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
        let mut h = Shell::new();
        select(&mut h, "x", 1);
        assert!(!worker.poll_shell(&mut h, true));
        *worker.result.lock().unwrap() = Some((worker.generation, Some(image(1))));
        select(&mut h, "x", 2);
        assert!(!worker.poll_shell(&mut h, true));
        *worker.result.lock().unwrap() = Some((worker.generation, Some(image(2))));
        h.playback.media = None;
        assert!(!worker.poll_shell(&mut h, true));
        assert!(h.cover.is_none() && h.adjacent_covers.is_empty());
    }

    fn finish(worker: &mut CurrentCover, h: &mut Shell, probe: bool) {
        let start = Instant::now();
        loop {
            let ids = h.player_neighbors();
            worker.update(h, ids, probe);
            if worker.loading.is_none() { break; }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn restored_queue_seeds_tf_in_play_order_without_predicting_shuffle() {
        let mut h = Shell::new();
        h.tracks = Arc::new((0..5).map(|i| crate::shell::Track::from_path(&format!("/{i}"))).collect());
        h.queue = vec![3, 1, 4, 2];
        h.preview_playback(1, 0, 100, 100);
        assert_eq!(h.player_warm_order()[..3], [4, 3, 1]);
        h.shuffle = true;
        assert_eq!(h.player_warm_order(), [1]);
        h.shuffle = false;
        h.queue.clear();
        assert_eq!(h.player_warm_order()[..3], [2, 0, 1]);
    }

    #[test]
    #[ignore = "requires R3_FONT"]
    fn player_swipes_promote_native_neighbors_and_reuse_both_directions() {
        let mut h = Shell::new();
        let mut f = crate::font::Text::load().unwrap();
        let mut pixels = vec![0; 480 * 720];
        h.lock = 0;
        h.preview_route(crate::shell::Route::NowPlaying);
        h.tracks = Arc::new((0..4).map(|i| crate::shell::Track::from_path(&format!("/{i}"))).collect());
        h.queue = vec![0, 3, 2];
        h.preview_playback(0, 0, 100, 100);
        let (send, log) = channel();
        let mut worker = CurrentCover::with_loader(move |path| {
            let color = path.as_bytes()[1] as u32;
            send.send(path.to_owned()).unwrap();
            let px = (0..(ART_B * ART_B) as u32).map(|i| i + (color << 17)).collect();
            Some(Cover { px: Arc::new(px), pal: (color, 0) })
        }).unwrap();
        finish(&mut worker, &mut h, false);
        assert_eq!(log.try_iter().collect::<Vec<_>>(), ["/0", "/3", "/2"]);
        let a = h.player_cover_pixels("/0").unwrap().clone();
        let b = h.player_cover_pixels("/3").unwrap().clone();
        for (i, target) in [3, 0, 3, 0].into_iter().enumerate() {
            let t = 1000 + i as u64 * 500;
            let (x, y) = if target == 3 { (320, 140) } else { (140, 320) };
            h.down(x, 240, t);
            h.mv(y, 240, t + 70);
            h.up(y, 240, t + 110);
            assert_eq!(h.playback.track_index(), Some(target));
            assert!(h.in_motion() && h.live_player_cover());
            let ids = h.player_neighbors();
            assert!(worker.update(&mut h, ids, false));
            h.ensure_art_for_playback();
            let px = &h.cover.as_ref().unwrap().1;
            assert!(Arc::ptr_eq(px, if target == 3 { &b } else { &a }));
            assert_eq!(h.adjacent_covers.len(), 2);
            let expected = px.clone();
            h.draw(&mut crate::canvas::Canvas::new(&mut pixels, 480, 480, 720), &mut f, t + 470);
            for x in 1..331 {
                let sx = (x * ((336usize << 16) / 332)) >> 16;
                assert_eq!(pixels[266 * 480 + 74 + x], expected[168 * 336 + sx]);
            }
        }
        assert!(log.try_recv().is_err());
        worker.poll_shell(&mut h, false);
        assert!(h.adjacent_covers.is_empty());
    }

    #[test]
    fn cache_only_miss_retries_once_after_pressure_and_again_on_real_selection() {
        let mut h = Shell::new();
        h.tracks = Arc::new((0..2).map(|i| crate::shell::Track::from_path(&format!("/{i}"))).collect());
        h.preview_playback(0, 0, 100, 100);
        let (send, log) = channel();
        let mut worker = CurrentCover::with_loader(move |path| {
            send.send(path.to_owned()).unwrap();
            None
        }).unwrap();
        finish(&mut worker, &mut h, true);
        assert_eq!(log.try_iter().collect::<Vec<_>>(), ["/0"]);
        assert_eq!(h.adjacent_covers.len(), 1);
        finish(&mut worker, &mut h, false);
        finish(&mut worker, &mut h, false);
        assert_eq!(log.try_iter().collect::<Vec<_>>(), ["/1"]);
        h.preview_playback(1, 0, 100, 100);
        finish(&mut worker, &mut h, true);
        assert_eq!(log.try_iter().collect::<Vec<_>>(), ["/1"]);
    }
}
