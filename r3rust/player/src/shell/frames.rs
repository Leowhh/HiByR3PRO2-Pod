//! Snapshot ownership, memory pressure and deferred buffer reclamation.

use super::*;

impl Shell {
    /// 归档即将显示的那一帧。之后的打开/关闭转场复用它，缩放的那一页
    /// 就是用户最后看到的画面，而不是过期的启动快照。
    pub fn capture_last_frame(&mut self, buf: &[Pixel]) {
        self.capture_rows(buf, W as usize, 0);
    }

    pub(super) fn capture_rows(&mut self, buf: &[Pixel], stride: usize, first_row: i32) -> bool {
        if std::env::var_os("R3_UX_CAPTURE").is_some_and(|v| v == "0") {
            return false;
        }
        if self.switcher.active()
            || self.surface.is_some()
            || self.detail.is_some()
            || self.sheet_p > 0
            || (self.modal_p > 0 && self.modal_p < 1024)
            || self.lock > 0
            || self.input.active()
            || self.route == Route::Home
        {
            return false;
        }
        if stride < W as usize || buf.len() < stride.saturating_mul(H as usize) {
            return false;
        }
        self.return_window();
        let t = std::time::Instant::now();
        let measure = telemetry::start();
        let route = self.route;
        let n = (W * H) as usize;
        let copy_into = |dst: &mut [Pixel], start: usize| {
            if stride == W as usize {
                dst[start..n].copy_from_slice(&buf[start..n]);
            } else {
                for (d, s) in dst[start..n]
                    .chunks_exact_mut(W as usize)
                    .zip(buf.chunks_exact(stride).skip(start / W as usize))
                {
                    d.copy_from_slice(&s[..W as usize]);
                }
            }
        };
        if route == Route::Library {
            self.last_library_capture = self
                .with_app(route, |app, _| app.depth())
                .map(|n| (self.draw_serial, n));
        } else {
            self.last_library_capture = None;
        }
        self.diag_capture_count = self.diag_capture_count.wrapping_add(1);
        // A live capture supersedes both the preheated page and any window
        // used to open it. Keep at most one untagged working buffer.
        let warm = self.take_cached_snapshot(route);
        if self.snap_route == Some(route) {
            self.snap_route = None;
        }
        let bytes = crate::canvas::PIXEL_BYTES;
        if let Some(i) = self.last_frames.iter().position(|(r, _)| *r == route) {
            self.last_frames[i..].rotate_left(1);
            let (_, dst) = self.last_frames.last_mut().unwrap();
            if let Some(raw) = dst.raw_mut() {
                let start = first_row.clamp(0, H) as usize * W as usize;
                copy_into(raw, start);
                self.diag_capture_us = t.elapsed().as_micros() as u64;
                telemetry::finish(
                    measure,
                    "ui",
                    "snapshot_copy",
                    self.tracks_revision,
                    1,
                    (n - start) * bytes,
                    true,
                );
                return true;
            }
            // A switch from the deck can bypass icon prefetch. Replace the
            // packed frame in full, including rows above the dirty region.
            self.last_frames.pop();
        }
        let recycled = if self.last_frames.len() >= 2 {
            let (_, old) = self.last_frames.remove(0);
            telemetry::count("evict", "last_frame", self.tracks_revision, 1, old.bytes());
            old.into_raw()
        } else {
            None
        };
        let reuse = recycled.or(warm).or_else(|| {
            if self.snap_route.is_none() {
                self.snap.take()
            } else {
                None
            }
        });
        let frame = if let Some(mut frame) = reuse {
            copy_into(&mut frame, 0);
            frame
        } else if stride == W as usize {
            buf[..n].to_vec()
        } else {
            let mut frame = vec![0; n];
            copy_into(&mut frame, 0);
            frame
        };
        self.last_frames.push((route, frame.into()));
        self.diag_capture_us = t.elapsed().as_micros() as u64;
        telemetry::finish(
            measure,
            "ui",
            "snapshot_copy",
            self.tracks_revision,
            1,
            n * bytes,
            true,
        );
        true
    }

    pub(super) fn has_frame(&self, route: Route) -> bool {
        self.last_frames.iter().any(|(r, _)| *r == route)
    }

    pub(super) fn last_frame_for(&self, route: Route) -> Option<&Vec<Pixel>> {
        let frame = self
            .last_frames
            .iter()
            .find(|(r, _)| *r == route)
            .and_then(|(_, b)| b.raw());
        telemetry::Cache::LastFrames.lookup(frame.is_some());
        frame
    }

    pub fn refresh_mem_available(&mut self) {
        if let Some(kb) = crate::shell::cached_mem_available_kb() {
            self.mem_available_kb = Some(kb);
        }
    }

    pub fn note_activity(&mut self, now: u64) {
        self.last_activity_ms = Some(now);
    }

    /// 系统内存吃紧时回收可重建的路由冻结帧和非活跃快照。
    /// 默认开启；R3_MEM_TRIM=0 仅供 A/B 回归关闭。
    /// 当前 APP 状态、home_snap、播放队列和封面均保留，转场期间不清理。
    pub fn maybe_trim_memory(&mut self, now: u64) {
        self.collect_retired();
        if std::env::var_os("R3_MEM_TRIM")
            .map(|v| v == "0")
            .unwrap_or(false)
        {
            return;
        }
        // Pressure can arrive while parked on the lock screen or player.
        // Release off-screen previews independently of the active surface.
        if !self.switcher.active()
            && (self.lock == 1024 || self.modal_p == 1024)
            && self.mem_available_kb.is_some_and(|kb| kb < 9 * 1024)
            && self
                .last_activity_ms
                .is_none_or(|t| now.saturating_sub(t) >= 1500)
        {
            self.switcher.trim_pressure(self.mem_available_kb.unwrap());
            // These are disposable startup images, never the current
            // window. Keep the launcher ready for the next unlock.
            if self.lock == 1024 && !self.snap_cache.is_empty() {
                let released = self
                    .snap_cache
                    .iter()
                    .map(|(_, b)| b.capacity() * crate::canvas::PIXEL_BYTES)
                    .sum();
                telemetry::count(
                    "evict",
                    "locked_warm_pages",
                    self.tracks_revision,
                    self.snap_cache.len(),
                    released,
                );
                self.snap_cache.clear();
            }
        }
        if !self.shell_in_motion()
            && !self.input.active()
            && self.sheet_p == 0
            && self
                .last_activity_ms
                .is_none_or(|t| now.saturating_sub(t) >= 1500)
            && self.mem_available_kb.is_some_and(|kb| kb < 9 * 1024)
            && self
                .last_mem_trim
                .is_none_or(|t| t.elapsed().as_secs() >= 5)
        {
            self.reclaim_inactive_apps(self.mem_available_kb.unwrap() < 7 * 1024);
        }
        if self.switcher.active()
            || self.page_anim.is_some()
            || self.modal_anim.is_some()
            || self.sheet_anim.is_some()
            || self.surface.is_some()
            || self.sheet_p > 0
            || self.modal_p > 0
            || self.lock > 0
            || self.input.active()
            || self
                .last_activity_ms
                .is_some_and(|t| now.saturating_sub(t) < 1_500)
        {
            return;
        }
        // Throttle eviction, not measurement. The memory peak while
        // loading a cover or scanning the SD card can be very short.
        if self
            .last_mem_trim
            .is_some_and(|t| t.elapsed().as_secs() < 5)
            || self.mem_available_kb.map_or(true, |kb| kb >= 9 * 1024)
        {
            return;
        }
        let t_discard = std::time::Instant::now();
        self.with_app(Route::Home, |app, _| app.discard_transient());
        let discard_us = t_discard.elapsed().as_micros() as u64;
        let previews = self.switcher.trim_pressure(self.mem_available_kb.unwrap());
        let released = previews
            + self
                .snap_cache
                .iter()
                .map(|(_, b)| b.len() * crate::canvas::PIXEL_BYTES)
                .sum::<usize>()
            + self
                .home_dim_snap
                .as_ref()
                .map_or(0, |b| b.len() * crate::canvas::PIXEL_BYTES)
            + self.home_filter.capacity() * crate::canvas::PIXEL_BYTES
            + self
                .home_spares
                .iter()
                .flatten()
                .map(|b| b.len() * crate::canvas::PIXEL_BYTES)
                .sum::<usize>()
            + self
                .last_frames
                .iter()
                .map(|(_, b)| b.bytes())
                .sum::<usize>()
            + self
                .snap
                .as_ref()
                .map_or(0, |b| b.len() * crate::canvas::PIXEL_BYTES);
        telemetry::count(
            "evict",
            "pressure_trim",
            self.tracks_revision,
            self.snap_cache.len() + self.last_frames.len(),
            released,
        );
        self.snap_cache.clear();
        self.snap_retry.clear();
        self.home_spares = [None, None];
        self.home_dim_snap = None;
        self.home_filter = Vec::new();
        // last_frames/snap 只用于再次进入 APP 的冻结画面，丢掉后可走实时绘制。
        // home_snap 保留：它是桌面转场背景，重建会带来明显长帧。
        self.parent_frame = None;
        self.window_loan = None;
        self.last_frames.clear();
        self.snap = None;
        self.snap_route = None;
        self.last_mem_trim = Some(std::time::Instant::now());
        // next_mem_check 保留字段兼容旧测试；内存采样改由后台线程完成。
        self.next_mem_check =
            Some(std::time::Instant::now() + std::time::Duration::from_millis(160));
        if discard_us > 5_000 {
            crate::ui_diag(&format!(
                "memdiscard discard_ms={:.1} released={}",
                discard_us as f64 / 1000.0,
                released
            ));
        }
        if std::env::var_os("R3_MEMTRIM_LOG").is_some() {
            eprintln!(
                "memtrim released_estimate={released} route={:?}",
                self.route
            );
        }
    }

    /// QA 低频资源账目，仅在 R3_MEMPROF 开启时由主循环调用。
    pub fn debug_mem_line(&self, now: u64) -> String {
        let pixels = |v: &Option<Vec<Pixel>>| {
            v.as_ref()
                .map_or(0, |b| b.len() * crate::canvas::PIXEL_BYTES)
        };
        let home = pixels(&self.home_snap) + pixels(&self.home_spares[0]);
        let dim = pixels(&self.home_dim_snap)
            + pixels(&self.home_spares[1])
            + self.home_filter.capacity() * crate::canvas::PIXEL_BYTES;
        let last = self
            .last_frames
            .iter()
            .map(|(_, b)| b.bytes())
            .sum::<usize>();
        let snap = pixels(&self.snap);
        let strips = self.window_strips.capacity() * crate::canvas::PIXEL_BYTES;
        let snap_cache = self
            .snap_cache
            .iter()
            .map(|(_, b)| b.len() * crate::canvas::PIXEL_BYTES)
            .sum::<usize>();
        let (cover, big, scaled) = self.cover_cache_bytes();
        let art = big + scaled + self.adjacent_bytes();
        let (cards, previews) = self.switcher.thumbnail_usage();
        let mut app_bytes = self.thumbnails.bytes();
        for app in self.apps.iter().flatten().chain(&self.retired) {
            app_bytes += app.debug_mem_bytes();
        }
        format!(
            "memprof t={now} route={:?} home={home} dim={dim} last={}@{last} snap={snap} snapcache={}@{snap_cache} cover={cover} art={art} app={app_bytes} previews={cards}@{previews} strips={strips}",
            self.route,
            self.last_frames.len(),
            self.snap_cache.len(),
        )
    }
}
