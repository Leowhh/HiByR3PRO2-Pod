//! Damage tracking for the *two physical surfaces* in the device loop.
//! Temporary rendering for snapshots and preview images never populates this cache.
use crate::canvas::Pixel;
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

// Only the number and thumb change during a control-centre drag. Preserve
// the translucent background before drawing either. Each physical page is
// primed independently, and only for this contact with a fully open sheet.
pub(super) const VOLUME_Y: i32 = 274;
pub(super) const BRIGHTNESS_Y: i32 = 378;
const STRIP_ABOVE: i32 = 68;
const STRIP_HEIGHT: i32 = 88;
const STRIP_LEN: usize = STRIP_HEIGHT as usize * W as usize;

pub(super) fn save_slider_strip(c: &Canvas, center: i32, dst: &mut Vec<Pixel>) {
    dst.clear();
    if dst.try_reserve_exact(STRIP_LEN).is_err() { return; }
    let top = (center - STRIP_ABOVE) as usize;
    for y in top..top + STRIP_HEIGHT as usize {
        let i = y * c.stride;
        dst.extend_from_slice(&c.buf[i..i+W as usize]);
    }
}

struct SliderDrag {
    center: i32,
    line: bool,
    down: u64,
    route: Route,
    track: Option<Arc<MediaMeta>>,
    fixed: Fixed,
    bright: i32,
    sleeping: bool,
    strips: [Vec<Pixel>; 2],
}

#[derive(Default)]
pub(crate) struct SeekPages {
    slider: Option<SliderDrag>,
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
        if self.sheet_p > 0 || self.switcher.active() {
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
        self.slider = None;
        self.ready = [false; 2];
        self.still = None;
        self.captured = false;
    }

    /// Only advance the cached transition image's changed rows after this
    /// exact background has been captured at least once. Evictions are safe:
    /// the shell always creates a whole snapshot on a miss.
    pub(crate) fn capture(&mut self, h: &mut Shell, buf: &[Pixel], stride: usize) {
        if h.saver_since.is_some(){self.clear();return;}
        let first_row = if self.captured && self.still.is_some() {
            super::apps::player::TRANSPORT_Y
        } else {
            0
        };
        let saved = h.capture_rows(buf, stride, first_row);
        self.captured = self.still.is_some() && saved;
    }

    pub(super) fn slider_strip(&mut self, page: usize) -> Option<(i32, &mut Vec<Pixel>)> {
        let drag = self.slider.as_mut()?;
        Some((drag.center, drag.strips.get_mut(page)?))
    }

    fn paint_slider(&mut self, vol: bool, page: usize, h: &Shell, c: &mut Canvas, font: &mut Text) -> bool {
        self.ready = [false; 2];
        self.still = None;
        self.captured = false;
        let mut fixed = Fixed::of(h);
        // Only the active control is repainted. A hardware volume key during a
        // brightness drag, for example, must invalidate both backgrounds.
        let (center, value, bright) = if vol {
            fixed.volume = 0;
            (VOLUME_Y, h.vol, h.brightness)
        } else {
            (BRIGHTNESS_Y, h.brightness, 0)
        };
        let track = &h.playback.media;
        let sleeping = h.prefs.sleeping();
        if self.slider.as_ref().is_none_or(|s| {
            s.down != h.t_down || s.route != h.route || s.fixed != fixed
                || s.center != center || s.line != h.device.line
                || s.bright != bright || s.sleeping != sleeping
                || s.track.as_ref().map(Arc::as_ptr) != track.as_ref().map(Arc::as_ptr)
        }) {
            self.slider = Some(SliderDrag {
                center, line: h.device.line,
                down: h.t_down, route: h.route, fixed, track: track.clone(),
                bright, sleeping, strips: Default::default(),
            });
        }
        let Some((_, bg)) = self.slider_strip(page).filter(|(_, v)| v.len() == STRIP_LEN) else {
            return false;
        };
        c.blit_at(bg, W as usize, 0, center - STRIP_ABOVE, W, STRIP_HEIGHT, 255);
        h.draw_slider_value(c, font, center, value);
        #[cfg(test)]
        { self.repaints += 1; }
        true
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
            || h.lock != 0
            || h.input.active()
            || h.power.is_some()
            || h.hud.is_some()
            || h.toast.is_some()
            || h.switcher.active() || h.surface.is_some() || h.detail.is_some()
            || h.lock_anim.is_some()
            || h.sheet_anim.is_some()
            || h.page_anim.is_some()
            || h.modal_anim.is_some()
            || h.prefetch.is_some()
        {
            self.clear();
            return false;
        }
        if let Drag::Slide { vol, .. } = h.drag {
            if h.sheet_p == 1024 && !h.prefs.wheel && (!vol || !h.device.line) {
                return self.paint_slider(vol, page, h, c, font);
            }
        }
        self.slider = None;
        if h.route != Route::NowPlaying || h.modal_p != 1024 || h.sheet_p != 0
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
