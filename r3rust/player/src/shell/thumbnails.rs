//! A small row-cover cache for the queue, widgets and screen saver when
//! the music browser has been closed. Drawing them must not reopen it.
use super::{

    gen_art, Route, Shell,
};
use crate::{
    services::artwork::browser::{thumbnail_worker, ArtRequest, ArtResult, ROW_THUMB},
    canvas::{Canvas, Pixel, PIXEL_BYTES},
    ui_sync::{TryRecvError, TrySendError, UiReceiver, UiSender},
};

const SIDE: usize = ROW_THUMB as usize;
const IN_FLIGHT: usize = 2;
// Enough for the visible queue, adjacent sleeves and next-track widget.
const CACHE_LIMIT: usize = 12;

#[derive(Default)]
pub(super) struct Thumbnails {
    // Drop replies first so the decoder skips abandoned requests.
    worker: Option<(UiReceiver<ArtResult>, UiSender<ArtRequest>)>,
    revision: u64,
    requests: Vec<String>,
    retry: bool,
    // None remembers a missing or invalid cover, independent of wallpaper.
    cache: Vec<(String, Option<Vec<Pixel>>)>,
    fallback: Option<(i32, Vec<Pixel>)>,
}

impl Thumbnails {
    pub(super) fn bytes(&self) -> usize {
        let cached = self.cache.iter().filter_map(|(_, px)| px.as_ref());
        let fallback = self.fallback.iter().map(|(_, px)| px);
        cached.chain(fallback).map(Vec::capacity).sum::<usize>() * PIXEL_BYTES
    }

    pub(super) fn pending(&self) -> bool {
        self.retry || !self.requests.is_empty()
    }

    pub(super) fn poll(&mut self) -> bool {
        let mut changed = std::mem::take(&mut self.retry);
        while let Some((rx, _)) = &self.worker {
            match rx.try_recv() {
                Ok((revision, key, _, pixels)) => {
                    if revision != self.revision {
                        continue;
                    }
                    self.requests.retain(|path| path != &key);
                    if self.cache.len() == CACHE_LIMIT {
                        self.cache.remove(0);
                    }
                    self.cache.push((key, pixels.filter(|px| px.len() == SIDE * SIDE)));
                    // Even a miss frees a slot for another visible row.
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.requests.clear();
                    break;
                }
            }
        }
        changed
    }

    fn request(&mut self, path: &str) {
        if path.is_empty()
            || self.requests.len() >= IN_FLIGHT
            || self.requests.iter().any(|key| key == path)
        {
            return;
        }
        if self.worker.is_none() {
            if std::env::var_os("R3_UX_ART").is_some_and(|v| v == "0") {
                return;
            }
            let (tx, rx) = thumbnail_worker(IN_FLIGHT);
            self.worker = Some((rx, tx));
        }
        let (_, tx) = self.worker.as_ref().unwrap();
        match tx.try_send((self.revision, path.to_owned(), path.to_owned(), SIDE)) {
            Ok(()) => self.requests.push(path.to_owned()),
            // try_send also reports Full on momentary lock contention.
            Err(TrySendError::Full(_)) => self.retry = true,
            Err(TrySendError::Disconnected(_)) => {
                self.worker = None;
                self.requests.clear();
            }
        }
    }

    pub(super) fn cached(&self, revision: u64, path: &str) -> Option<(&[Pixel], usize)> {
        if revision != self.revision {
            return None;
        }
        let (_, pixels) = self.cache.iter().find(|(key, _)| key == path)?;
        Some((pixels.as_deref()?, SIDE))
    }

    fn pixels(&mut self, revision: u64, path: &str, paper: i32) -> &[Pixel] {
        if self.revision != revision {
            *self = Self { revision, ..Self::default() };
        }
        if let Some(i) = self.cache.iter().position(|(key, _)| key == path) {
            self.cache[i..].rotate_left(1);
            if let Some((_, Some(px))) = self.cache.last() {
                return px;
            }
        } else {
            self.request(path);
        }
        Self::placeholder(&mut self.fallback, paper)
    }

    fn placeholder(fallback: &mut Option<(i32, Vec<Pixel>)>, paper: i32)->&[Pixel] {
        if fallback.as_ref().is_none_or(|(p, _)| *p != paper) {
            *fallback = Some((paper, gen_art(paper, ROW_THUMB, ROW_THUMB)));
        }
        &fallback.as_ref().unwrap().1
    }
}

impl Shell {
    pub(super) fn draw_track_thumbnail(
        &mut self,
        c: &mut Canvas,
        idx: usize,
        x: i32,
        y: i32,
        size: i32,
    ) {
        if idx >= self.tracks.len() {
            return;
        }
        if self
            .with_live_app(Route::Library, |app, host| {
                app.thumbnail(c, &host.tracks[idx].path, x, y, size, false)
            })
            .is_some()
        {
            return;
        }
        if let Some(cache) = self.covers.live() {
            let path = &self.tracks[idx].path;
            let mut cache = cache.borrow_mut();
            cache.queue_art(path, path, ROW_THUMB, None);
            let pixels = cache.art_px(path).map(Vec::as_slice).unwrap_or_else(||
                Thumbnails::placeholder(&mut self.thumbnails.fallback, self.prefs.get("paper"))
            );
            c.blit_scaled_rrect(pixels, SIDE, SIDE, x, y, size, size, (size / 6).min(16), 255);
            return;
        }
        let pixels = self.thumbnails.pixels(
            self.tracks_revision,
            &self.tracks[idx].path,
            self.prefs.get("paper"),
        );
        c.blit_scaled_rrect(pixels, SIDE, SIDE, x, y, size, size, (size / 6).min(16), 255);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_sync::channel;

    #[test]
    fn scrolling_evicts_the_oldest_cover_and_keeps_the_visible_one() {
        let (tx, requests) = channel(IN_FLIGHT);
        let (replies, rx) = channel(IN_FLIGHT);
        let mut thumbs = Thumbnails { worker: Some((rx, tx)), ..Default::default() };
        for i in 0..=CACHE_LIMIT {
            thumbs.pixels(0, &i.to_string(), 0);
            let (epoch, key, file, _) = requests.try_recv().unwrap();
            replies.try_send((epoch, key, file, Some(vec![7; SIDE * SIDE]))).unwrap();
            assert!(thumbs.poll());
            thumbs.pixels(0, "0", 0);
        }
        assert!(thumbs.cached(0, "0").is_some());
        assert!(thumbs.cached(0, "1").is_none());
        assert_eq!(thumbs.bytes(), (CACHE_LIMIT + 1) * SIDE * SIDE * PIXEL_BYTES);
        drop(thumbs);
        assert!(replies.is_closed());
        assert_eq!(requests.try_recv().unwrap_err(), TryRecvError::Disconnected);
    }

    #[test]
    fn bounded_requests_remember_missing_art_and_refresh_only_the_default_on_paper_change() {
        let (tx, requests) = channel(IN_FLIGHT);
        let (replies, rx) = channel(IN_FLIGHT);
        let mut thumbs = Thumbnails { worker: Some((rx, tx)), ..Default::default() };
        assert_eq!(thumbs.bytes(), 0);
        for path in ["one", "one", "two", "three"] {
            thumbs.pixels(0, path, 0);
        }
        assert!(thumbs.pending());
        for (path, px) in [("one", None), ("two", Some(vec![7; SIDE * SIDE]))] {
            let (epoch, key, file, size) = requests.try_recv().unwrap();
            assert_eq!((file.as_str(), size), (path, SIDE));
            replies.try_send((epoch, key, file, px)).unwrap();
        }
        assert!(requests.try_recv().is_err());
        assert!(thumbs.poll());
        assert!(!thumbs.pending());
        assert_eq!(thumbs.pixels(0, "one", 5), gen_art(5, ROW_THUMB, ROW_THUMB));
        assert_eq!(thumbs.pixels(0, "two", 5), &[7; SIDE * SIDE]);
        assert!(!thumbs.pending());
        assert_eq!(thumbs.bytes(), 2 * SIDE * SIDE * PIXEL_BYTES);
        assert!(thumbs.cached(1, "two").is_none());
        thumbs.pixels(1, "", 5);
        assert!(thumbs.worker.is_none());
        assert!(thumbs.cached(1, "two").is_none());
    }
}
