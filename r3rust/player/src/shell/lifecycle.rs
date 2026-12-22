//! Application construction, borrowing, retirement and memory accounting.

use super::*;

impl Shell {
    pub(super) fn build_app(route: Route, covers: &mut crate::services::artwork::browser::CoverPool) -> Box<dyn App> {
        match route {
            Route::Home => Box::new(HomeApp::new()),
            Route::Library => Box::new(LibraryApp::using_covers(covers.open())),
            Route::NowPlaying => Box::new(PlayerApp::new()),
            Route::Settings => Box::new(SettingsApp::new()),
            Route::Connect => Box::new(ConnectApp::new()),
            Route::Battery => Box::new(BatteryApp::new()),
            Route::Clock => Box::new(ClockApp::new()),
            Route::Storage => Box::new(StorageApp::new()),
            Route::About => Box::new(AboutApp::new()),
            Route::Books | Route::Files => Box::new(apps::shelf::Shelf::new(route)),
        }
    }

    pub(super) fn slot(&self, route: Route) -> Option<usize> {
        APP_ROUTES.iter().position(|&r| r == route)
    }

    pub(super) fn resident(&self, route: Route) -> bool {
        self.slot(route).is_some_and(|i| self.apps[i].is_some())
    }

    pub(crate) fn diag_capture(&self) -> (u64, u32) {
        (self.diag_capture_us, self.diag_capture_count)
    }

    pub(crate) fn drawn_library(&self) -> Option<&LibraryApp> {
        let app = self.apps[self.slot(Route::Library)?].as_ref()?;
        let lib = app.as_any()?.downcast_ref::<LibraryApp>()?;
        (lib.draw_serial == self.draw_serial && self.draw_serial != 0).then_some(lib)
    }

    pub(crate) fn input_visible(&self) -> bool {
        self.input.active()
    }

    /// Charge a shared full-size image to current_cover only. While waiting for a
    /// different track, its placeholder and the previous cover can both be live.
    pub(super) fn cover_cache_bytes(&self) -> (usize, usize, usize) {
        let current = self.cover.as_ref().map(|(_, px, _)| px);
        let art = self.art.as_ref();
        let other = art.filter(|a| !current.is_some_and(|px| Arc::ptr_eq(px, &a.big)));
        let bytes = crate::canvas::PIXEL_BYTES;
        (
            current.map_or(0, |px| px.len() * bytes),
            other.map_or(0, |a| a.big.len() * bytes),
            art.and_then(|a| a.player.get())
                .map_or(0, |p| p.len() * bytes),
        )
    }

    pub(super) fn adjacent_bytes(&self) -> usize {
        self.adjacent_covers
            .iter()
            .filter_map(|a| a.image.as_ref())
            .map(|c| c.px.len() * crate::canvas::PIXEL_BYTES)
            .sum()
    }

    pub(crate) fn record_cache_sizes(&self) {
        let generation = self.tracks_revision;
        let buffers = [
            &self.home_snap,
            &self.home_dim_snap,
            &self.snap,
            &self.home_spares[0],
            &self.home_spares[1],
        ];
        let bytes = buffers
            .iter()
            .map(|s| {
                s.as_ref()
                    .map_or(0, |p| p.len() * crate::canvas::PIXEL_BYTES)
            })
            .sum::<usize>()
            + self.home_filter.capacity() * crate::canvas::PIXEL_BYTES
            + self
                .last_frames
                .iter()
                .map(|(_, p)| p.bytes())
                .sum::<usize>()
            + self
                .snap_cache
                .iter()
                .map(|(_, p)| p.len() * crate::canvas::PIXEL_BYTES)
                .sum::<usize>();
        let count = buffers.iter().filter(|s| s.is_some()).count()
            + self.last_frames.len()
            + self.snap_cache.len();
        telemetry::count("cache", "snapshots", generation, count, bytes);
        telemetry::count(
            "cache",
            "window_strips",
            generation,
            usize::from(self.window_loan.is_some()),
            self.window_strips.capacity() * crate::canvas::PIXEL_BYTES,
        );
        let (cards, pixels) = self.switcher.thumbnail_usage();
        telemetry::count("cache", "recent_cards", generation, cards, pixels);
        telemetry::count(
            "queue",
            "state_writer",
            generation,
            usize::from(self.state_writer.as_ref().is_some_and(|w| w.pending())),
            0,
        );
        let (cover, art, scaled) = self.cover_cache_bytes();
        telemetry::count(
            "cache",
            "current_cover",
            self.cover_revision,
            usize::from(cover != 0),
            cover,
        );
        telemetry::count(
            "cache",
            "adjacent_covers",
            generation,
            self.adjacent_covers.len(),
            self.adjacent_bytes(),
        );
        telemetry::count(
            "cache",
            "player_art",
            self.cover_revision,
            usize::from(art != 0),
            art,
        );
        telemetry::count(
            "cache",
            "scaled_player_art",
            generation,
            usize::from(scaled != 0),
            scaled,
        );
        if let Some(lib) = self
            .slot(Route::Library)
            .and_then(|i| self.apps[i].as_ref())
            .and_then(|app| app.as_any())
            .and_then(|a| a.downcast_ref::<LibraryApp>())
        {
            lib.record_cache_sizes();
        }
    }

    /// Explicit use (rendering an app, navigation or input) can start it.
    pub(super) fn with_app<R>(
        &mut self,
        route: Route,
        f: impl FnOnce(&mut dyn App, &mut Shell) -> R,
    ) -> Option<R> {
        let i = self.slot(route)?;
        if self.borrowed[i] {
            return None;
        }
        if self.apps[i].is_none() {
            self.retired.retain(|app| app.id() != route);
            if route == Route::Library {
                self.thumbnails = Default::default();
            }
            let mut app = Self::build_app(route, &mut self.covers);
            // An evicted shelf restored from a recent card bypasses Home::open.
            if matches!(route, Route::Files | Route::Books) && self.recent_contains(route) {
                app.shortcut(self, 0, self.now);
            }
            self.apps[i] = Some(app);
        }
        self.with_live_app(route, f)
    }

    /// Polling, cleanup and shared services must never relaunch a closed page.
    pub(super) fn with_live_app<R>(
        &mut self,
        route: Route,
        f: impl FnOnce(&mut dyn App, &mut Shell) -> R,
    ) -> Option<R> {
        let i = self.slot(route)?;
        let mut app = self.apps[i].take()?;
        self.borrowed[i] = true;
        if route == Route::Library {
            app.set_art_paper(self.prefs.get("paper"));
        }
        let r = f(app.as_mut(), self);
        self.borrowed[i] = false;
        self.apps[i] = Some(app);
        Some(r)
    }

    pub(super) fn each_app(&mut self, mut f: impl FnMut(&mut dyn App, &mut Shell)) {
        for route in APP_ROUTES {
            self.with_live_app(route, &mut f);
        }
    }

    pub(super) fn retire_app(&mut self, route: Route) {
        if route == Route::Home {
            return;
        }
        let Some(i) = self.slot(route) else { return };
        if let Some(app) = self.apps[i].take() {
            // The departure still draws its own preview. Free large lists
            // and shut down workers at rest, outside the release frame.
            self.retired.push(app);
        }
        if self.prefetch == Some(route) {
            self.prefetch = None;
        }
        if self.window_loan.is_some_and(|(r, _)| r == route) {
            self.window_strips.clear();
        } else if self.snap_route == Some(route) {
            self.snap_route = None;
            self.snap = None;
        }
        self.snap_retry.retain(|(r, _)| *r != route);
        self.snap_cache.retain(|(r, _)| *r != route);
        self.last_frames.retain(|(r, _)| *r != route);
        if route == Route::Library {
            self.last_library_capture = None;
        }
        if route == Route::NowPlaying {
            if let Some(art) = &mut self.art {
                art.player.take();
            }
            self.adjacent_covers.clear();
            self.player_cover_pending = false;
        }
        if route == Route::Settings {
            self.prefs.audition = None;
            self.lamp_clear();
            if self.last_lab {
                eq::monitor(None);
                self.last_lab = false;
            }
        }
    }

    pub(super) fn collect_retired(&mut self) {
        if self.drag == Drag::None
            && !self.switcher.animating()
            && self.surface.is_none()
            && self.detail.is_none()
            && self.modal_anim.is_none()
        {
            self.retired.clear();
        }
    }
}
