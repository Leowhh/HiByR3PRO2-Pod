//! Frame deadlines, pending work and idle asset preparation.

use super::*;

impl Shell {
    /// 某个 APP 是否还欠帧（自己的滚动惯性、补间）。
    fn hidden_clock(&self, route: Route) -> bool {
        matches!(route, Route::Clock | Route::Home)
            && (self.route != route
                || self.saver_since.is_some()
                || self.detail.is_some()
                || self.surface.is_some()
                || self.sheet_p > 0
                || self.modal_p > 0)
    }
    pub(crate) fn home_left(&self) -> i32 {
        self.apps
            .iter()
            .flatten()
            .find_map(|app| app.home_left())
            .unwrap_or(-999)
    }
    pub(crate) fn back_dx(&self) -> i32 {
        if let Some(d) = &self.detail {
            return d.dx;
        }
        -1
    }
    pub(crate) fn tracking_home_page(&self, now: u64) -> bool {
        self.route == Route::Home
            && matches!(self.drag, Drag::App | Drag::None)
            && self.lock == 0
            && self.sheet_p == 0
            && self.modal_p == 0
            && self.surface.is_none()
            && self
                .apps
                .iter()
                .flatten()
                .any(|a| a.id() == Route::Home && a.tracking_page(now))
    }
    pub(super) fn home_deck_ready(&self) -> bool {
        self.apps
            .iter()
            .flatten()
            .any(|a| a.id() == Route::Home && a.deck_ready())
    }
    fn app_animating(&self, route: Route, now: u64) -> bool {
        if self.switcher.active() || self.hidden_clock(route) {
            return false;
        }
        self.apps
            .iter()
            .flatten()
            .any(|a| a.id() == route && a.animating(now))
    }

    /// True while the shell still owes the screen a frame.
    ///
    /// Tweens are only finalized (route switch, `surface` release, HUD clear)
    /// inside `draw` -> `tick_anims`. So a live tween has to keep the loop
    /// awake even after its time is up: testing `!done(now)` here made the
    /// driver stop one frame early, leaving the player mid-transition — a
    /// scaled snapshot on screen, `surface` still set, and every touch
    /// ignored — until some unrelated redraw (battery poll, progress tick)
    /// happened to finalize it.
    pub(crate) fn frame_due(&self, now: u64) -> bool {
        self.switcher.animating()
            || self.detail.as_ref().is_some_and(|d| d.release.is_some())
            || self.page_anim.is_some()
            || self.modal_anim.is_some()
            || self.sheet_anim.is_some()
            || self.surface.map(|s| s.anim.is_some()).unwrap_or(false)
            || (self.surface.is_some()
                && self.drag != Drag::None
                && now.saturating_sub(self.last_input) > 1200)
            || self.lock_anim.is_some()
            || self.prefetch.is_some()
            || self.input.animating()
            || self.hud.is_some_and(|(_, until)| now >= until)
            || self
                .toast
                .as_ref()
                .is_some_and(|(_, start)| start.elapsed().as_millis() >= 2_400)
            || (self.lock < 1024 && self.power.is_none() && self.app_animating(self.route, now))
            || (self.modal_p > 0
                && self.modal_p < 1024
                && self.lock < 1024
                && self.power.is_none()
                && self.app_animating(self.modal_from, now))
    }

    // Window poses change only on input. Keep the display cadence through
    // short touch sampling gaps, but let evdev wake a truly parked preview.
    pub(crate) fn stationary_window(&self, now: u64) -> bool {
        self.drag == Drag::Window
            && !self.switcher.animating()
            && now.saturating_sub(self.last_input) >= 64
    }

    pub fn needs_frame(&self, now: u64) -> bool {
        // A stationary finger must still inhibit snapshot capture. It does
        // not need another display interrupt until a real move or a timer.
        self.drag != Drag::None || self.frame_due(now)
    }

    /// Deadlines for static overlays. A pending seek wakes the controller to
    /// collect an acknowledgement, but does not require drawing the same pixels.
    pub(crate) fn quiet_wait_us(&self, now: u64) -> Option<u64> {
        let hud = self
            .hud
            .map(|(_, end)| end.saturating_sub(now).saturating_mul(1000));
        let toast = self
            .toast
            .as_ref()
            .map(|(_, start)| 2_400_000u64.saturating_sub(start.elapsed().as_micros() as u64));
        let seek = self.seek_hold.as_ref().map(|_| 16_000u64);
        let stalled = (self.surface.is_some() && self.drag != Drag::None).then(|| {
            self.last_input
                .saturating_add(1201)
                .saturating_sub(now)
                .saturating_mul(1000)
        });
        let page = if self.lock < 1024
            && self.power.is_none()
            && !self.switcher.active()
            && !self.hidden_clock(self.route)
        {
            self.apps
                .iter()
                .flatten()
                .find(|a| a.id() == self.route)
                .and_then(|a| a.wake_after_ms(now))
                .map(|ms| ms.saturating_mul(1000))
        } else {
            None
        };
        // Give a settled Home screen one early idle pass. The usual 200 ms
        // timeout can coincide with a clock tick and defer reclaim past the
        // next launch. Input still wakes select and prevents idle work.
        let compact = (self.route == Route::Home
            && self.lock == 0
            && self.modal_p == 0
            && self.sheet_p == 0
            && !self.shell_in_motion()
            && !self.app_animating(self.route, now)
            && self
                .last_frames
                .iter()
                .any(|(r, f)| matches!(r, Route::Library | Route::Settings) && f.can_compact()))
        .then_some(80_000);
        [
            hud,
            toast,
            seek,
            page,
            stalled,
            compact,
            self.lamp_wait(now),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn assets_pending(&self) -> bool {
        if self.player_cover_pending && self.live_player_cover() {
            return true;
        }
        if self.saver_since.is_some() && self.slideshow.waiting() {
            return true;
        }
        if (self.saver_since.is_some() || matches!(self.route, Route::NowPlaying | Route::Home))
            && (self.thumbnails.pending() || (!self.resident(Route::Library)
                && self.covers.live().is_some_and(|cache| cache.borrow().pending())))
        {
            return true;
        }
        self.apps.iter().flatten().any(|app| {
            (app.id() == self.route && app.assets_pending())
                || ((self.saver_since.is_some()
                    || matches!(self.route, Route::NowPlaying | Route::Home))
                    && app.id() == Route::Library
                    && app.thumbnails_pending())
        })
    }

    pub(super) fn shell_in_motion(&self) -> bool {
        self.switcher.active()
            || self.surface.is_some()
            || self.detail.is_some()
            || self.drag != Drag::None
            || self.sheet_anim.is_some()
            || self.modal_anim.is_some()
            || self.lock_anim.is_some()
            || self.page_anim.is_some()
    }

    pub(crate) fn in_motion(&self) -> bool {
        self.shell_in_motion() || self.app_animating(self.route, self.now)
    }

    pub fn prepare_idle(&mut self, text: &mut Text, now: u64) {
        // 没有触摸或前台绘制时，重试期限也必须按单调时钟推进。
        self.now = now;
        self.collect_retired();
        // Snapshot and dimming cost two full frames. A swipe invalidates
        // the old desktop on release and at rest. Do this work only after
        // idle, never on a moving frame or on its final presentation.
        // draw_surface still has an on-demand fallback for a fast launch.
        // 停在锁屏时也要预热：桌面第一次绘制要 40ms 以上，放到解锁跟手动画里
        // 会直接吞掉三个扫描周期。锁屏期间画的是不可见缓存，不影响用户画面。
        // A complete backdrop can outlive its card values during a long lock.
        // Refresh it before the first live desktop frame, without bypassing
        // the missing-glyph retry deadline or rebuilding a trimmed deck.
        // A hidden dial's expired deadline cannot be consumed until unlock.
        // Keep all shell gesture gates, just as frame_due does under full lock.
        let hidden_home = self.route == Route::Home && self.lock == 1024;
        if self.shell_in_motion() || (!hidden_home && self.app_animating(self.route, now)) {
            return;
        }
        // Settings owns a separate slide source while visible. The shell's
        // settled capture already covers relaunch. Reclaim only after the
        // destination has settled, off the gesture and final flip paths.
        if self.route != Route::Settings && self.modal_p == 0 && self.sheet_p == 0 {
            self.with_live_app(Route::Settings, |app, _| app.discard_transient());
            if self.route == Route::Home && self.lock == 0 {
                self.with_live_app(Route::Library, |app, _| app.discard_transient());
                self.switcher.compact_settings();
                for (route, frame) in &mut self.last_frames {
                    if matches!(route, Route::Settings | Route::Library) {
                        frame.compact();
                    }
                }
            }
        }
        let locked_home = hidden_home && self.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024);
        let warm_due = self.home_snap.is_none()
            || (locked_home && self.home_retry.is_none()
                && self.apps.iter().flatten().any(|app| app.deck_stale(self)))
            || self.home_retry.is_some_and(|retry| retry.due(text, now))
            // 压力回收保留亮底图。内存恢复后再补暗底图和桌面图层。
            || (self.home_dim_snap.is_none() && self.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024));
        if warm_due
            && self.sheet_p == 0
            && self.modal_p == 0
            && !self.input.active()
            && self.power.is_none()
            && self.saver_since.is_none()
            && self.mem_available_kb.is_none_or(|kb| kb >= 9 * 1024)
        {
            self.render_home_snapshot(text);
        }
        // Cold Settings has no page to snapshot. Its first frozen window
        // still needs the actual menu glyphs, even below the frame budget.
        if self.route == Route::Home
            && self.sheet_p == 0
            && self.modal_p == 0
            && !self.input.active()
            && self.power.is_none()
            && self.saver_since.is_none()
            && text.can_prepare()
        {
            if !self.resident(Route::Settings) {
                SettingsApp::prepare_root(self, text, false);
            }
            if !self.resident(Route::Library) && text.can_prepare() {
                LibraryApp::prepare_header(self, text, false);
            }
        }
        // Startup snapshots with missing glyphs are rejected. Retry Settings
        // on a separate idle pass so launch need not prefetch after a flip.
        if locked_home
            && self.resident(Route::Settings)
            && !warm_due
            && self.sheet_p == 0
            && self.modal_p == 0
            && !self.input.active()
            && self.power.is_none()
            && self.saver_since.is_none()
            && !self.scanning
            && self.home_retry.is_none()
            && self.snap_route != Some(Route::Settings)
            && !self.has_frame(Route::Settings)
        {
            if self.snap_cache.iter().any(|(r, _)| *r == Route::Settings) {
                self.with_app(Route::Settings, |app, host| app.prepare_idle(host, text));
            } else {
                self.cache_snapshot(Route::Settings, text);
            }
        }
        if hidden_home
            && self.resident(Route::Clock)
            && !warm_due
            && !self.scanning
            && self.home_retry.is_none()
            && self.mem_available_kb.is_some_and(|kb| kb >= 11 * 1024)
            && self
                .snap_retry
                .iter()
                .any(|(r, retry)| *r == Route::Clock && retry.due(text, now))
        {
            self.cache_snapshot(Route::Clock, text);
        }
        // Cover replacement invalidates the library image. Warm it once while
        // parked on Home, with memory hysteresis above the trim threshold.
        if self.route == Route::Home
            && self.lock == 0
            && self.modal_p == 0
            && self.sheet_p == 0
            && !self.scanning
            && !self.input.active()
            && self.power.is_none()
            && self.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024)
            && self.resident(Route::Library)
            && self.snap_route != Some(Route::Library)
            && !self.has_frame(Route::Library)
        {
            self.cache_snapshot(Route::Library, text);
        }
        if matches!(self.route, Route::Library | Route::Settings)
            && self.lock == 0
            && self.sheet_p == 0
            && self.modal_p == 0
            && !self.input.active()
        {
            self.with_live_app(self.route, |app, host| app.prepare_idle(host, text));
        }
    }

    /// 非阻塞接收当前页面的后台资源；返回是否需要一次重绘。
    pub fn poll_assets(&mut self) -> bool {
        if self.saver_since.is_some() {
            if self.slideshow.poll() {
                return true;
            }
        } else if self.slideshow.pixels.is_some() || self.slideshow.waiting() {
            self.slideshow = Default::default()
        }
        let route = self.route;
        let changed = self
            .with_live_app(route, |app, _host| app.poll_assets())
            .unwrap_or(false);
        // Hold the library's incoming row art for its first live frame.
        // Draining it as widget art would rebuild the moving Home backdrop.
        if self.opening_library() {
            return changed;
        }
        if (self.saver_since.is_some() || matches!(route, Route::NowPlaying | Route::Home))
            && (self.thumbnails.poll()
                || self
                    .with_live_app(Route::Library, |a, _| a.poll_thumbnails())
                    .unwrap_or_else(|| self.covers.live().is_some_and(|cache| cache.borrow_mut().poll_art(|_| {}))))
        {
            if route == Route::Home {
                self.invalidate_home();
            }
            self.thumbnail_revision = self.thumbnail_revision.wrapping_add(1);
            return true;
        }
        changed
    }

    pub(super) fn opening_library(&self) -> bool {
        self.surface.is_some_and(|s| {
            s.route == Route::Library && s.anim.is_some_and(|a| a.target() == 1024)
        })
    }

    // ---- 提供给 APP 的服务 ------------------------------------------------
}
