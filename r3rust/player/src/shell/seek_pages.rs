//! Damage tracking for the *two physical surfaces* in the device loop.
//! Temporary rendering for snapshots and preview images never populates this cache.
use super::{Arc, Canvas, Drag, MediaMeta, Repeat, Route, Shell, Text, Theme, H, W};

#[derive(PartialEq)]
struct Fixed {
    theme: Theme,
    cover: u64,
    thumbs: u64,
    repeat: Repeat,
    shuffle: bool,
    playing: bool,
    volume: i32,
    rate: u32,
    bits: u32,
    liked: bool,
    battery: i32,
    charging: bool,
    wifi: bool,
    bt: bool,
}
impl Fixed {
    fn of(h: &Shell) -> Self {
        Self {
            theme: h.th,
            cover: h.cover_revision,
            thumbs: h.thumbnail_revision,
            repeat: h.repeat,
            shuffle: h.shuffle,
            playing: h.playback.playing,
            volume: h.vol,
            rate: h.playback.rate,
            bits: h.playback.bits,
            liked: h.liked(),
            battery: h.device.battery,
            charging: h.device.charging,
            wifi: h.device.wifi_up,
            bt: h.device.bt_up,
        }
    }
}

struct StaticArea {
    // Keep a single strong reference. An allocator cannot recycle the old
    // identity for a different track between two presentations.
    track: Arc<MediaMeta>,
    fixed: Fixed,
    time: String,
}

#[derive(Default)]
pub(crate) struct SeekPages {
    still: Option<StaticArea>,
    ready: [bool; 2],
    captured: bool,
    #[cfg(test)]
    pub(super) repaints: usize,
}

impl Shell {
    pub(crate) fn scrubbing(&self) -> bool {
        self.route == Route::NowPlaying
            && self.drag == Drag::App
            && self
                .slot(Route::NowPlaying)
                .and_then(|i| self.apps[i].as_ref())
                .is_some_and(|a| a.scrubbing())
    }
    pub(crate) fn progress_visible(&self) -> bool {
        // Only these views draw position or elapsed time. All other routes
        // still receive play/pause, track changes and error notifications.
        if !self.playback.playing
            || self.playback.total == 0
            || self.power.is_some()
            || self.scrubbing()
        {
            return false;
        }
        if self.lock > 0 {
            return true;
        }
        if self.sheet_p > 0 {
            return false;
        }
        self.modal_p > 0
            || self.route == Route::NowPlaying
            || self.route == Route::Home && self.on_wallpaper()
            || self.route == Route::Library && !self.tracks.is_empty() && self.playback.is_loaded()
    }
}

impl SeekPages {
    pub(crate) fn clear(&mut self) {
        self.ready = [false; 2];
        self.still = None;
        self.captured = false;
    }

    /// Only advance the cached transition image's changed rows after this
    /// exact background has been captured at least once. Evictions are safe:
    /// the shell always creates a whole snapshot on a miss.
    pub(crate) fn capture(&mut self, h: &mut Shell, buf: &[u16], stride: usize) {
        if h.saver_since.is_some(){self.clear();return;}
        let first_row = if self.captured && self.still.is_some() {
            super::apps::player::TRANSPORT_Y
        } else {
            0
        };
        let saved = h.capture_rows(buf, stride, first_row);
        self.captured = self.still.is_some() && saved;
    }

    /// Called after state transfer and animation tick. Primes each page with
    /// a complete render before reusing it. A new background invalidates both.
    pub(super) fn try_paint(
        &mut self,
        page: usize,
        h: &mut Shell,
        c: &mut Canvas,
        font: &mut Text,
    ) -> bool {
        if page > 1
            || c.w != W
            || c.h != H
            || c.stride < W as usize
            || h.route != Route::NowPlaying
            || h.modal_p != 1024
            || h.lock != 0
            || h.sheet_p != 0
            || h.input.active()
            || h.power.is_some()
            || h.hud.is_some()
            || h.toast.is_some()
            || h.surface.is_some() || h.detail.is_some()
            || h.lock_anim.is_some()
            || h.sheet_anim.is_some()
            || h.page_anim.is_some()
            || h.modal_anim.is_some()
            || h.prefetch.is_some()
            || !(h.drag == Drag::None || h.scrubbing())
            || !h
                .slot(Route::NowPlaying)
                .and_then(|i| h.apps[i].as_ref())
                .is_some_and(|a| a.bare_player())
        {
            self.clear();
            return false;
        }
        let Some(track) = h.playback.media.as_ref() else {
            self.clear();
            return false;
        };
        let fixed = Fixed::of(h);
        if self.still.as_ref().is_none_or(|s| {
            s.fixed != fixed || s.time != h.device.time || !Arc::ptr_eq(&s.track, track)
        }) {
            self.ready = [false; 2];
            self.captured = false;
            self.still = Some(StaticArea {
                track: track.clone(),
                fixed,
                time: h.device.time.clone(),
            });
        }
        if !self.ready[page] {
            self.ready[page] = true;
            return false;
        }
        let ok = h.with_app(Route::NowPlaying, |app, host| {
            app.draw_transport_rows(host, c, font)
        }) == Some(true);
        if !ok {
            self.clear();
            return false;
        }
        h.draw_home_indicator(c);
        #[cfg(test)]
        {
            self.repaints += 1;
        }
        true
    }
}
