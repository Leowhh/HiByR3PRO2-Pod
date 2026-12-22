use super::*;

// Screen drawing for the shell, split by app. Every size here is chosen for
// the real panel: 480x720 at ~300 ppi behaves like a phone screen, so body
// text is ~26-32 px and controls are >= 80 px tall.
//


// 空闲预热按字形进度合并。后台队列被清空、工作线程断开或同步
// 预算恢复都可能没有代次变化，允许在队列静止后额外试一次。
#[derive(Clone, Copy)]
pub(super) struct SnapshotRetry {
    pub(super) generation: u64,
    pub(super) after: u64,
    pub(super) retried: bool,
}

impl SnapshotRetry {
    pub(super) fn pending(previous: Option<Self>, font: &Text, now: u64) -> Self {
        let generation = font.generation();
        Self {
            generation,
            after: now.saturating_add(150),
            retried: previous.is_some_and(|p| p.generation == generation),
        }
    }

    pub(super) fn due(self, font: &Text, now: u64) -> bool {
        now >= self.after && (font.generation() != self.generation
            || (!self.retried && !font.async_waiting()))
    }
}

impl Shell {
    // Captures from the display already contain system chrome. Restore the
    // narrow background strips from adjacent plain rows before compositing
    // an overlay, otherwise the time and home pill appear a second time.
    pub(super) fn clear_frozen_chrome(c:&mut Canvas, frame:&[Pixel], dx:i32, dy:i32) {
        let w=W as usize;
        let top=(STATUS_H-4) as usize;
        for y in 0..top {
            c.blit_at(&frame[top*w..],w,dx,dy+y as i32,W,1,255);
        }
        let py=HOME_PILL_Y-3;
        let x=(W-PILL_W)/2;
        let src=((py-1)*W+x) as usize;
        for y in 0..PILL_H {
            c.blit_at(&frame[src..],w,dx+x,dy+py+y,PILL_W,1,255);
        }
    }

    // ---- transitions -----------------------------------------------------

    pub(crate) fn render_home_snapshot(&mut self, font: &mut Text) {
        let t_snap = std::time::Instant::now();
        let mut buf = self.take_home_buffer(false);
        let now = self.now;
        let hits = font.pending_hits();
        {
            let mut cv = Canvas::new(&mut buf, W as usize, W, H);
            let was_snapshot = std::mem::replace(&mut self.rendering_snapshot, true);
            self.with_app(Route::Home, |app, host| app.draw(host, &mut cv, font, now));
            self.rendering_snapshot = was_snapshot;
        }
        // 快照即使暂时含占位字形也先保留，避免转场每帧现场重画桌面；
        // 记录本次字形代次，等缺字补齐后只重建一次。
        // 补字节流期间可能直接合成含占位符的旧图层，没有新的 pending_hits。
        let pending = font.pending_hits() != hits
            || (self.mem_available_kb.is_some_and(|kb| kb >= 12 * 1024) && !self.home_deck_ready());
        let mut dim = self.take_home_buffer(true);
        backdrop::refresh(&buf, &mut dim, &mut self.home_filter);
        self.home_snap = Some(buf);
        self.home_dim_snap = Some(dim);
        self.home_retry = pending.then(|| SnapshotRetry::pending(self.home_retry, font, now));
        if std::env::var_os("R3_PROF").is_some() {
            eprintln!(
                "home_snap rendered in {}us pending={pending}",
                t_snap.elapsed().as_micros()
            );
        }
    }

    pub(super) fn draw_surface(&mut self, c: &mut Canvas, font: &mut Text, s: Surface) {
        let p = s.p.clamp(0, 1024);
        let r = s.window();
        let linked = backdrop::tile(s.rect);
        let alpha = if linked { backdrop::content(p) } else { (p*255/300).min(255) };
        let radius = backdrop::window_radius(r.w, if linked { alpha } else { 255 });
        let cover = (p > 0 && (linked || alpha == 255)).then(|| backdrop::interior(r, radius));
        self.draw_backdrop(c, backdrop::blur(p), cover, linked.then_some(s.rect));
        if alpha == 0 {
            if linked && p > 0 { self.draw_tile(c, s.rect, r, radius); }
            return;
        }
        if self.snap_route != Some(s.route) || self.snap.is_none() {
            self.prepare_window(s.route,font);
        }
        if let Some(frame) = &self.snap {
            let dst = (r.x, r.y, r.w, r.h);
            if let Some(home) = self.home_snap.as_ref().filter(|_| linked && alpha < 255) {
                c.blit_app_over_tile(frame, home, (s.rect.x as usize, s.rect.y as usize),
                    s.rect.w as usize, dst, radius, alpha as u32);
            } else {
                c.blit_app(frame, dst, radius, alpha as u32);
            }
        } else if linked && alpha < 255 {
            self.draw_tile(c, s.rect, r, radius);
        }
        self.window_grip(c,r,alpha);
        if p < 1023 && radius > 1 {
            let rim = self.th.rim;
            c.rrect_outline(r.x, r.y, r.w, r.h, radius, rim, (alpha/6) as u32);
        }
    }

    pub(crate) fn rendering_snapshot(&self) -> bool { self.rendering_snapshot }

    pub(super) fn draw_snapshot_into(&mut self, route: Route, font: &mut Text, buf: &mut [Pixel]) {
        let mut cv = Canvas::new(buf, W as usize, W, H);
        // Fresh instances open on the root menu or the Songs tab. Both
        // paint every row, even with an empty library or pending search.
        // Existing instances may instead be showing a nested overlay.
        if !matches!(route, Route::Settings | Route::Library) || self.resident(route) {
            cv.fill(self.th.bg);
        }
        let now = self.now;
        // 画快照期间把 route 换成目标页面：APP 画图时读到的 host.route 要对。
        let prev = std::mem::replace(&mut self.route, route);
        let was_snapshot = std::mem::replace(&mut self.rendering_snapshot, true);
        self.with_app(route, |app, host| app.draw(host, &mut cv, font, now));
        self.rendering_snapshot = was_snapshot;
        self.route = prev;
    }

    pub(super) fn render_snapshot(&mut self, route: Route, font: &mut Text) {
        self.return_window();
        let t_snap = std::time::Instant::now();
        let mut buf = self
            .snap
            .take()
            .unwrap_or_else(|| vec![Pixel::default(); (W * H) as usize]);
        self.draw_snapshot_into(route, font, &mut buf);
        font.keep_snapshot_jobs();
        self.snap = Some(buf);
        self.snap_route = Some(route);
        if std::env::var_os("R3_PROF").is_some() {
            eprintln!("snap {:?} rendered in {}us", route, t_snap.elapsed().as_micros());
        }
    }

    pub(super) fn take_cached_snapshot(&mut self, route: Route) -> Option<Vec<Pixel>> {
        let pos = self.snap_cache.iter().position(|(r, _)| *r == route)?;
        Some(self.snap_cache.swap_remove(pos).1)
    }

    pub(super) fn cache_snapshot(&mut self, route: Route, font: &mut Text) {
        // Only the three startup pages own warm slots. A settled capture is
        // newer than the startup page and must survive a subsequent idle pass.
        if !matches!(route, Route::Library | Route::Settings | Route::Clock)
            || self.snap_cache.iter().any(|(r, _)| *r == route)
            || (self.snap_route == Some(route) && self.snap.is_some())
            || self.has_frame(route)
        {
            return;
        }
        let retry = self.snap_retry.iter().find(|(r, _)| *r == route).map(|(_, retry)| *retry);
        if retry.is_some_and(|r| !r.due(font, self.now)) {
            return;
        }
        let t_snap = std::time::Instant::now();
        let mut buf = if self.snap_route.is_none() { self.snap.take() } else { None }
            .unwrap_or_else(|| vec![Pixel::default(); (W * H) as usize]);
        let hits = font.pending_hits();
        self.draw_snapshot_into(route, font, &mut buf);
        self.snap_retry.retain(|(r, _)| *r != route);
        if font.pending_hits() != hits {
            self.snap_retry.push((route, SnapshotRetry::pending(retry, font, self.now)));
            return;
        }
        self.snap_cache.push((route, buf));
        if std::env::var_os("R3_PROF").is_some() {
            eprintln!("snap {:?} cached in {}us", route, t_snap.elapsed().as_micros());
        }
    }

    pub(super) fn activate_snapshot(&mut self, route: Route) -> bool {
        self.return_window();
        if self.snap_route == Some(route) && self.snap.is_some() {
            return true;
        }
        let Some(buf) = self.take_cached_snapshot(route) else { return false };
        // The previous window can be a transient pull/launch image. Never
        // enqueue it as a fresh startup page when switching applications.
        self.snap_route = Some(route);
        self.snap = Some(buf);
        true
    }

    // ---- status bar ------------------------------------------------------

    pub(super) fn on_wallpaper(&self)->bool{
        self.route==Route::Home && self.modal_p==0 && self.sheet_p==0 &&
            self.slot(Route::Home).and_then(|i|self.apps[i].as_ref()).is_some_and(|a|a.on_wallpaper())
    }

    pub(crate) fn draw_status_bar(&mut self,c:&mut Canvas,font:&mut Text){
        self.indicators(c,font,0,false);
    }

    /// 状态栏每帧都要画：格式化到栈缓冲，避免每帧为时钟/电量/音量做堆分配，
    /// 否则低优先级后台线程持有分配器锁时会卡住界面绘制。
    fn clock_text<'a>(&'a self, buf: &'a mut [u8;16]) -> &'a str {
        if self.prefs.get("clock24") != 0 {
            return self.device.time.as_str();
        }
        let s = self.device.time.as_bytes();
        let (hour, minute) = if s.len() >= 5 && s[2] == b':' {
            ((s[0].wrapping_sub(b'0')) * 10 + s[1].wrapping_sub(b'0'),
             (s[3].wrapping_sub(b'0')) * 10 + s[4].wrapping_sub(b'0'))
        } else if s.len() >= 4 && s[1] == b':' {
            (s[0].wrapping_sub(b'0'),
             (s[2].wrapping_sub(b'0')) * 10 + s[3].wrapping_sub(b'0'))
        } else {
            return self.device.time.as_str();
        };
        if hour > 23 || minute > 59 { return self.device.time.as_str(); }
        let h12 = (hour + 11) % 12 + 1;
        let mut i = 0;
        if h12 >= 10 { buf[i] = b'0' + (h12 / 10) as u8; i += 1; }
        buf[i] = b'0' + (h12 % 10) as u8; i += 1;
        buf[i] = b':'; i += 1;
        buf[i] = b'0' + (minute / 10) as u8; i += 1;
        buf[i] = b'0' + (minute % 10) as u8; i += 1;
        buf[i] = b' '; i += 1;
        let ampm = if hour < 12 { b"AM" } else { b"PM" };
        buf[i] = ampm[0]; i += 1;
        buf[i] = ampm[1]; i += 1;
        std::str::from_utf8(&buf[..i]).unwrap_or("")
    }

    pub(super) fn indicators(&self,c:&mut Canvas,font:&mut Text,y:i32,locked:bool){
        use apps::icons::symbol;
        let photo=locked || self.switcher.over_wallpaper()
            || self.surface.is_some_and(|s| s.window().y >= STATUS_H/2)
            || self.on_wallpaper() && self.surface.is_none();
        let ink=if photo {crate::canvas::WHITE}else{self.th.text};
        let inverse=if photo||self.th.dark {rgb(16,17,20)}else{crate::canvas::WHITE};
        if locked {symbol(c,"lock",29,y+25,ink);}
        else {
            let mut clock_buf=[0u8;16];
            let clock=self.clock_text(&mut clock_buf);
            apps::home::bold(font,c,22,y+29,clock,24.,ink);
            if self.prefs.sleeping() {
                let x=22+font.width(clock,24.)+if self.playback.is_loaded(){44}else{17};
                c.crescent_aa(x,y+22,9,x+4,y+18,8,ink);
            }
            if self.playback.is_loaded() {
                let x=22+font.width(clock,24.)+19;
                if self.playback.playing {c.triangle(x-6,y+14,x-6,y+29,x+7,y+21,ink);}
                else {for dx in [-6,1] {c.rrect(x+dx,y+15,5,14,2,ink);}}
            }
        }
        let pct=self.device.battery.clamp(0,100);
        let fill=if self.device.charging {rgb(62,222,114)}else if pct<=15 {rgb(255,98,85)}else{ink};
        c.rrect_alpha(415,y+12,38,21,6,ink,140);
        c.rrect_alpha(455,y+18,3,9,1,ink,170);
        if pct>0 {c.rrect(415,y+12,(38*pct/100).max(4),21,5,fill);}
        let mut bat_buf=[0u8;4];
        let n=decimal_str(pct as u32,&mut bat_buf);
        let px=if pct==100{18.}else{21.};
        let left=434-font.width(n,px)/2;
        if self.prefs.get("percentage")==1{apps::home::bold(font,c,left,y+29,n,px,inverse);}
        let mut vol_buf=[0u8;4];
        let v=if self.device.line {"LO"} else {decimal_str(self.vol.max(0) as u32,&mut vol_buf)};
        font.draw_right(c,404,y+29,v,22.,ink,255);
        let mut x=385-font.width(v,22.);
        if self.device.line {x+=14;} else {symbol(c,if self.device.wireless.is_some(){"phones"}else{"speaker"},x,y+22,ink);}
        if self.device.bt_up {x-=30;symbol(c,"bluetooth",x,y+22,ink);}
        if self.device.wifi_up {symbol(c,"wifi",x-30,y+22,ink);}
    }

    pub(super) fn draw_hud(&mut self, c: &mut Canvas, font: &mut Text, kind: HudKind, _now: u64) {
        if self.device.line && matches!(kind,HudKind::Volume){return;}
        if self.route == Route::NowPlaying {
            return;
        }
        let t = self.th;
        let r = Rect {
            x: 120,
            y: H - 170,
            w: 240,
            h: 56,
        };
        c.rrect(r.x, r.y, r.w, r.h, 28, t.surf2);
        c.rrect_outline(r.x, r.y, r.w, r.h, 28, t.rim, 18);
        let (ic, v) = match kind {
            HudKind::Volume => (Icon::Speaker, self.vol),
            HudKind::Brightness => (Icon::Sun, self.brightness),
        };
        icon(c, ic, r.x + 30, r.y + 28, 26, t.text2);
        c.rrect(r.x + 56, r.y + 24, 120, 8, 4, t.surf3);
        c.rrect(r.x + 56, r.y + 24, (120 * v / 100).max(5), 8, 4, t.accent);
        let s = format!("{}", v);
        font.draw_right(c, r.x + r.w - 20, r.y + 36, &s, 22.0, t.text2, 255);
    }

    /// 底部文本提示：胶囊底 + 浅色文字，居中，自动随内容变宽。
    pub(super) fn draw_toast(&mut self, c: &mut Canvas, font: &mut Text, text: &str) {
        let t = self.th;
        let size = 20.0;
        let tw = font.width(text, size);
        let w = (tw + 44).min(W - 24);
        let x = (W - w) / 2;
        let y = H - 252;
        c.rrect(x, y, w, 48, 24, t.surf2);
        c.rrect_outline(x, y, w, 48, 24, t.rim, 18);
        font.draw(c, x + 22, y + 32, text, size, t.text, 255);
    }

    // ---- 播放器抽屉与封面（宿主部分） -------------------------------------
    pub(super) fn mini_source_visible(&self) -> bool {
        self.modal_from == Route::Library && !self.tracks.is_empty() && self.playback.is_loaded()
            && self.apps.iter().flatten().any(|a| a.id() == Route::Library && a.can_morph())
    }

    pub(super) fn player_top(&self) -> i32 {
        if self.shared_track == Some(true) && self.modal_p > 0 {
            // The mini bar is already present at p=0, so move from its top
            // edge. Leave room for the cover before it crosses the lyrics.
            let remaining = (1024-self.modal_p).clamp(0,1024);
            return pixels(remaining,H-112) - 200*remaining*(1024-remaining)/(1024*1024);
        }
        pixels(1024-self.modal_p,H)
    }

    /// 播放器抽屉：作为一层从底部滑上来的页面，画在当前页面之上。
    pub(crate) fn draw_modal(&mut self, c: &mut Canvas, font: &mut Text, now: u64) {
        let p = self.modal_p;
        if p <= 0 {
            return;
        }
        let over = 1024 - p;
        let y = self.player_top();
        if p < 1024 {
            static CLIP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let clip = *CLIP.get_or_init(|| std::env::var_os("R3_UX_PANEL_SHADE").is_none_or(|v| v != "0"));
            // The drawer gradient covers every row below the rounded header.
            let height = if clip { (y+44).min(H) } else { H };
            c.dim_rect(0, 0, W, height, (over * p * 360 / (1024 * 1024)) as u32);
        }
        self.with_app(Route::NowPlaying, |app, host| {
            app.draw_layer(host, c, font, now, y, 255)
        });
    }

    /// 保证当前媒体的封面已经解码/生成好（画图前调用）。
    pub(crate) fn ensure_art_for_playback(&mut self) {
        if let Some(key) = self.playback.art_key() {
            let key = key.to_string();
            self.ensure_art(&key);
        }
    }

    // A live transport can accept an image even mid-swipe. The system's
    // captured windows and the shared mini-player transition must stay frozen.
    pub(crate) fn live_player_cover(&self) -> bool {
        self.route == Route::NowPlaying && self.modal_p == 1024 && self.modal_anim.is_none()
            && self.lock == 0 && self.lock_anim.is_none() && self.saver_since.is_none()
            && self.sheet_p == 0 && self.sheet_anim.is_none() && self.power.is_none()
            && !self.switcher.active() && self.surface.is_none() && self.detail.is_none()
            && matches!(self.drag, Drag::None | Drag::App | Drag::Pending)
    }

    /// Return NEXT first for prefetch. Drawing and loading must agree on
    /// queue order, including an explicit "play next" and implicit full queue.
    pub(crate) fn player_neighbors(&self) -> [Option<usize>; 2] {
        let Some(cur) = self.playback.track_index() else { return [None; 2] };
        let n = if self.queue.is_empty() { self.tracks.len() } else { self.queue.len() };
        if n < 2 || cur >= self.tracks.len() || self.shuffle { return [None; 2] }
        let pos = if self.queue.is_empty() { cur } else { self.queue_pos(cur) };
        let next = self.play_next.filter(|&i| i < self.tracks.len()
            && (self.queue.is_empty() || self.queue.contains(&i)));
        [next.or_else(|| self.queue_get((pos + 1) % n)), self.queue_get((pos + n - 1) % n)]
            .map(|id| id.filter(|&i| i < self.tracks.len()))
    }

    /// Seed the TF pass once after restoring playback. Never clone a full
    /// library queue or guess the next random selection.
    pub(crate) fn player_warm_order(&self) -> Vec<usize> {
        let Some(cur) = self.playback.track_index() else { return Vec::new() };
        if self.shuffle || cur >= self.tracks.len() { return vec![cur] }
        let n = if self.queue.is_empty() { self.tracks.len() } else { self.queue.len() };
        let pos = if self.queue.is_empty() { cur } else { self.queue_pos(cur) };
        self.player_neighbors().into_iter().flatten().chain([cur])
            .chain((1..n.min(33)).filter_map(|step| self.queue_get((pos + step) % n)))
            .collect()
    }

    pub(crate) fn player_cover_pixels(&self, path: &str) -> Option<&Arc<Vec<Pixel>>> {
        if let Some((_, px, _)) = self.cover.as_ref().filter(|(k, _, _)| k == path) {
            return Some(px);
        }
        self.adjacent_covers.iter().find(|a| a.path == path)?.image.as_ref().map(|a| &a.px)
    }

    fn ensure_art(&mut self, key: &str) {
        let embedded = self.player_cover_pixels(key);
        let fallback = embedded.is_none().then(|| self.prefs.get("paper"));
        if self.art.as_ref().is_some_and(|a| a.key == key && a.fallback == fallback) {
            return;
        }
        let big = match embedded {
            Some(px) => Arc::clone(px),
            None => Arc::new(gen_art(self.prefs.get("paper"), ART_B, ART_B)),
        };
        self.art = Some(Art { key: key.to_string(), fallback, big, player: std::sync::OnceLock::new() });
    }

    /// The follow-record tile previews its own fallback even when another
    /// wallpaper is selected. Retain the last wallpaper across a transient
    /// empty transport, but never use its colours for a different song.
    pub(crate) fn art_palette(&self) -> (Pixel, Pixel) {
        self.cover.as_ref()
            .filter(|(k,_,_)| self.playback.art_key().is_none_or(|key| key == k.as_str()))
            .map_or(artwork::FOLLOW_PALETTE, |v| v.2)
    }

    /// 当前曲目的封面位图（ART_B × ART_B，XRGB8888）。
    pub(crate) fn art(&self) -> Option<&Art> {
        self.art.as_ref()
    }
}

// ---- free helpers --------------------------------------------------------

pub(super) fn section_label(c: &mut Canvas, font: &mut Text, t: Theme, s: &str, y: i32) {
    font.draw(c, MARGIN, y, s, 24.0, t.text2, 200);
}

pub(super) fn draw_slider_card(
    c: &mut Canvas,
    font: &mut Text,
    t: Theme,
    r: Rect,
    ic: Icon,
    v: i32,
    col: Pixel,
) {
    c.rrect(r.x, r.y, r.w, r.h, 32, t.surf);
    c.rrect_outline(r.x, r.y, r.w, r.h, 32, t.rim, 10);
    icon(c, ic, r.x + 46, r.y + r.h / 2, 34, t.text2);
    let tr = slider_inner(r);
    c.rrect(tr.x, tr.y, tr.w, tr.h, tr.h / 2, t.surf3);
    let fw = (tr.w * v / 100).max(tr.h);
    c.rrect(tr.x, tr.y, fw, tr.h, tr.h / 2, col);
    let s = format!("{}", v);
    let tw = font.width(&s, 22.0);
    let tx = tr.x + tr.w - 18 - tw;
    let on_fill = tx + 4 < tr.x + fw;
    font.draw_right(
        c,
        tr.x + tr.w - 18,
        tr.y + 34,
        &s,
        22.0,
        if on_fill { t.on_accent } else { t.text2 },
        255,
    );
}

fn draw_sheet_slider(c: &mut Canvas, font: &mut Text, t: Theme, r: Rect, ic: Icon, v: i32) {
    let track = if t.dark { rgb(38, 44, 58) } else { rgb(232, 232, 238) };
    c.rrect(r.x, r.y, r.w, r.h, r.h / 2, track);
    let fw = (r.w * v / 100).max(r.h);
    c.rrect(r.x, r.y, fw, r.h, r.h / 2, t.accent);
    icon(c, ic, r.x + 30, r.y + r.h / 2, 26, t.on_accent);
    let s = format!("{}", v);
    font.draw_right(c, r.x + r.w - 22, r.y + 36, &s, 22.0, t.text2, 255);
}

fn draw_chip(c: &mut Canvas, font: &mut Text, t: Theme, r: Rect, ic: Icon, label: &str, on: bool) {
    let bg = if on {
        if t.dark {
            rgb(64, 48, 30)
        } else {
            mix(t.surf, t.accent, 22)
        }
    } else {
        t.surf2
    };
    c.rrect(r.x, r.y, r.w, r.h, 28, bg);
    icon(c, ic, r.x + 40, r.y + r.h / 2, 32, if on { t.accent } else { t.text2 });
    font.draw(c, r.x + 72, r.y + 56, label, 26.0, if on { t.text } else { t.text2 }, 255);
    c.circle(
        r.x + r.w - 30,
        r.y + r.h / 2,
        6,
        if on { t.ok } else { t.text3 },
    );
}

pub(super) fn draw_switch(c: &mut Canvas, t: Theme, r: Rect, on: bool) {
    let bg = if on {
        t.accent
    } else if t.dark {
        t.surf3
    } else {
        rgb(209, 209, 214)
    };
    c.rrect(r.x, r.y, r.w, r.h, r.h / 2, bg);
    let kr = r.h / 2 - 4;
    let kx = if on {
        r.x + r.w - r.h / 2
    } else {
        r.x + r.h / 2
    };
    c.circle(kx, r.y + r.h / 2, kr, crate::canvas::WHITE);
}

/// 标准卡片：圆角面板 + 一圈很淡的描边。
pub(crate) fn card(c: &mut Canvas, t: Theme, r: Rect) {
    c.rrect(r.x, r.y, r.w, r.h, 32, t.surf);
    c.rrect_outline(r.x, r.y, r.w, r.h, 32, t.rim, 10);
}

/// 标准页头：返回箭头 + 标题（可带一行小字副标题）。返回键的点击区域由宿主统一处理。
pub(crate) fn page_header(c: &mut Canvas, font: &mut Text, t: Theme, title: &str, sub: Option<&str>) {
    c.fill(t.bg);
    let top = if t.dark { shade(t.bg, 175) } else { shade(t.bg, 252) };
    c.gradient_v(0, 0, W, 158, top, t.bg);
    font.draw(c, 26, 112, title, 52.0, t.text, 255);
    if let Some(s) = sub {
        font.draw(c, 26, 142, s, 22.0, t.text3, 240);
    }
}

pub(super) fn folder_name(path: &str) -> String {
    let s = std::path::Path::new(path)
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("");
    s.replace(".-.", " · ").replace('_', " ")
}

pub(super) fn fmt_time(sec: u32) -> String {
    format!("{}:{:02}", sec / 60, sec % 60)
}

pub(super) fn fmt_size(n: u64) -> String {
    let mut v = n as f64;
    let mut unit = "B";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 999.5 {
            break;
        }
        v /= 1000.0;
        unit = u;
    }
    if v >= 10.0 {
        format!("{:.0} {}", v, unit)
    } else {
        format!("{:.1} {}", v, unit)
    }
}

fn glow(c: &mut Canvas, cx: i32, cy: i32, r: i32, col: Pixel, strength: i32) {
    let r2 = r * r;
    for y in (cy - r).max(0)..(cy + r).min(c.h) {
        for x in (cx - r).max(0)..(cx + r).min(c.w) {
            let dx = x - cx;
            let dy = y - cy;
            let d2 = dx * dx + dy * dy;
            if d2 >= r2 {
                continue;
            }
            let k = (r - crate::canvas::isqrt(d2 as u32) as i32).max(0);
            let a = (k * strength / r).clamp(0, 255) as u32;
            if a > 0 {
                c.blend(x, y, col, a);
            }
        }
    }
}

fn decimal_str(mut v: u32, buf: &mut [u8;4]) -> &str {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 { break; }
    }
    std::str::from_utf8(&buf[i..]).unwrap_or("0")
}

pub fn gen_art(paper: i32, w: i32, h: i32) -> Vec<Pixel> {
    artwork::render_default(paper, w, h)
}

pub(super) fn sin_q_pub(deg: i32) -> i32 {
    pub(super) const S: [i32; 91] = [
        0, 18, 36, 54, 71, 89, 107, 125, 143, 160, 178, 195, 213, 230, 248, 265, 282, 299, 316,
        333, 350, 367, 384, 400, 416, 433, 449, 465, 481, 496, 512, 527, 543, 558, 573, 587, 602,
        616, 630, 644, 658, 672, 685, 698, 711, 724, 737, 749, 761, 773, 784, 796, 807, 818, 828,
        839, 849, 859, 868, 878, 887, 896, 904, 912, 920, 928, 935, 943, 949, 956, 962, 968, 974,
        979, 984, 989, 994, 998, 1002, 1005, 1008, 1011, 1014, 1016, 1018, 1020, 1022, 1023,
        1023, 1024, 1024,
    ];
    let d = ((deg % 360) + 360) % 360;
    let (sign, d) = if d <= 90 {
        (1, d)
    } else if d <= 180 {
        (1, 180 - d)
    } else if d <= 270 {
        (-1, d - 180)
    } else {
        (-1, 360 - d)
    };
    sign * S[d as usize]
}

pub(super) fn cos_q_pub(deg: i32) -> i32 {
    sin_q_pub(deg + 90)
}

#[cfg(test)]
#[test]
fn embedded_cover_shares_pixels_until_replacement_and_counts_each_buffer_once() {
    let mut shell = Shell::new();
    let count = (ART_B * ART_B) as usize;
    let bytes = count * crate::canvas::PIXEL_BYTES;
    let decoded = crate::cover::Cover {
        px: Arc::new(vec![rgb(42, 54, 98); count]),
        pal: (0, 0),
    };
    let hit = decoded.clone();
    shell.set_cover("track".into(), hit.px, hit.pal);
    shell.ensure_art("track");
    let art = shell.art().unwrap();
    assert!(Arc::ptr_eq(&art.big, &decoded.px));
    assert_eq!(shell.cover_cache_bytes(), (bytes, 0, 0));
    art.player.set(vec![0; 332 * 332]).unwrap();
    let scaled = 332 * 332 * crate::canvas::PIXEL_BYTES;
    assert_eq!(shell.cover_cache_bytes(), (bytes, 0, scaled));
    assert!(shell.debug_mem_line(0).contains(&format!("cover={bytes} art={scaled} ")));

    // Rescanning the same path must drop the previous scaled copy.
    shell.set_cover("track".into(), vec![123; count], (1, 2));
    shell.ensure_art("track");
    assert_eq!(Arc::strong_count(&decoded.px), 1);
    assert_eq!(shell.art().unwrap().big[0], 123);
    assert_eq!(shell.cover_cache_bytes(), (bytes, 0, 0));
    shell.ensure_art("next");
    assert_eq!(shell.cover_cache_bytes(), (bytes, bytes, 0));
}

#[cfg(test)]
#[test]
fn default_cover_renders_at_every_size() {
        for (w, h) in [(60,60), (64,64), (138,138), (208,208), (133,117), (ART_B,ART_B)] {
            let px = gen_art(0, w, h);
            assert_eq!(px.len(), (w * h) as usize, "{w}x{h}");
            assert!(px.iter().any(|&p| p != px[0]), "{w}x{h}");
        }
}

#[cfg(test)]
#[test]
fn dimming_only_exposed_drawer_rows_preserves_the_rounded_header() {
    let original: Vec<_> = (0..W*H).map(|n| (n*51) as Pixel).collect();
    for y in [0,1,2,43,44,333,512,676,677,719] {
        let draw = |height, cap| {
            let mut buf = original.clone();
            let mut c = Canvas::new(&mut buf,W as usize,W,H);
            c.dim_rect(0,0,W,height,97);
            c.set_clip(0,y,W,H-y);
            c.rrect(0,y,W,cap,44,rgb(206,174,181));
            c.gradient_v(0,y+44,W,H-44,rgb(206,174,181),rgb(8,4,148));
            buf
        };
        assert!(draw(H, H) == draw((y+44).min(H), H), "dy={y}");
        assert!(draw(H, H) == draw(H, 88), "gradient dy={y}");
    }
}
