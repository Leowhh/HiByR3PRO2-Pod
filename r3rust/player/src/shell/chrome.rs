// Screen drawing for the shell, split by app. Every size here is chosen for
// the real panel: 480x720 at ~300 ppi behaves like a phone screen, so body
// text is ~26-32 px and controls are >= 80 px tall.
//
// Included into `shell.rs` with `include!`, so these files share that
// module's imports and privacy.

impl Shell {
    // Captures from the display already contain system chrome. Restore the
    // narrow background strips from adjacent plain rows before compositing
    // an overlay, otherwise the time and home pill appear a second time.
    fn clear_frozen_chrome(c:&mut Canvas, frame:&[u16], dx:i32, dy:i32) {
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
        self.home_warm_at = self.now;
        let mut buf = self.take_home_buffer(false);
        let now = self.now;
        let hits = font.pending_hits();
        {
            let mut cv = Canvas::new(&mut buf, W as usize, W, H);
            self.with_app(Route::Home, |app, host| app.draw(host, &mut cv, font, now));
        }
        // 快照即使暂时含占位字形也先保留，避免转场每帧现场重画桌面；
        // 记录本次字形代次，等缺字补齐后只重建一次。
        let pending = font.pending_hits() != hits;
        let mut dim = self.take_home_buffer(true);
        dim.copy_from_slice(&buf);
        crate::canvas::shade_blocks(&mut dim,191);
        self.home_snap = Some(buf);
        self.home_dim_snap = Some(dim);
        self.home_snap_pending = pending;
        self.home_retry_gen = Some(font.generation());
        if std::env::var_os("R3_PROF").is_some() {
            eprintln!(
                "home_snap rendered in {}us pending={pending}",
                t_snap.elapsed().as_micros()
            );
        }
    }

    /// 只有快照缺失、或占位字形对应的字形代次已经变化时才重建，
    /// 不能用“快照仍为 None/未就绪”做逐帧重画条件。
    pub(crate) fn home_snapshot_retry_due(&self, font: &Text) -> bool {
        if self.home_snap.is_none() {
            return self.home_retry_gen.is_none()
                || self.now.saturating_sub(self.home_warm_at) >= 150;
        }
        self.home_snap_pending
            && self.home_retry_gen != Some(font.generation())
            && self.now.saturating_sub(self.home_warm_at) >= 150
    }

    pub(crate) fn snapshot_retry_due(&self, route: Route, font: &Text) -> bool {
        !self
            .snap_retry
            .iter()
            .any(|(r, gen)| *r == route && *gen == font.generation())
    }

    fn draw_surface(&mut self, c: &mut Canvas, font: &mut Text, s: Surface) {
        if s.p <= 0
            && self.snap_route != Some(s.route)
            && self.last_frame_for(s.route).is_none()
        {
            return;
        }
        let p = s.p.clamp(0, 1024);
        let r = lerp_rect(Rect { x: 0, y: 0, w: W, h: H }, s.rect, 1024 - p);
        let radius = 40 * (1024 - p) / 1024;
        let archived = self.last_frame_for(s.route).is_some();
        if !archived && (self.snap_route != Some(s.route) || self.snap.is_none()) {
            self.render_snapshot(s.route, font);
        }
        if s.axis != Edge::None {
            let (dx,dy) = if s.axis==Edge::Left {(pixels(1024-p,W),0)}
                else {(0,-pixels(1024-p,H))};
            if let Some(frame) = self.last_frame_for(s.route).or(self.snap.as_ref()) {
                c.blit_at(frame,W as usize,dx,dy,W,H,255);
                if archived { Self::clear_frozen_chrome(c,frame,dx,dy); }
            }
            return;
        }
        if let Some(frame) = self.last_frame_for(s.route) {
            // Keep the app at its final 1:1 layout and reveal it through the
            // expanding container. Scaling a full portrait page into a square
            // icon made text and controls visibly differ from the opened page.
            c.blit_region_rrect(
                frame,
                W as usize,
                r.x,
                r.y,
                r.w.max(1),
                r.h.max(1),
                radius.max(2),
                255,
            );
        } else if let Some(snap) = &self.snap {
            c.blit_region_rrect(
                snap,
                W as usize,
                r.x,
                r.y,
                r.w.max(1),
                r.h.max(1),
                radius.max(2),
                255,
            );
        }
        if p < 1023 && radius > 1 {
            let rim = self.th.rim;
            c.rrect_outline(r.x, r.y, r.w, r.h, radius, rim, 22);
        }
    }

    fn draw_snapshot_into(&mut self, route: Route, font: &mut Text, buf: &mut [u16]) {
        let mut cv = Canvas::new(buf, W as usize, W, H);
        cv.fill(self.th.bg);
        let now = self.now;
        // 画快照期间把 route 换成目标页面：APP 画图时读到的 host.route 要对。
        let prev = std::mem::replace(&mut self.route, route);
        self.with_app(route, |app, host| app.draw(host, &mut cv, font, now));
        self.route = prev;
    }

    fn render_snapshot(&mut self, route: Route, font: &mut Text) {
        let t_snap = std::time::Instant::now();
        let mut buf = self
            .snap
            .take()
            .unwrap_or_else(|| vec![0u16; (W * H) as usize]);
        self.draw_snapshot_into(route, font, &mut buf);
        self.snap = Some(buf);
        self.snap_route = Some(route);
        if std::env::var_os("R3_PROF").is_some() {
            eprintln!("snap {:?} rendered in {}us", route, t_snap.elapsed().as_micros());
        }
    }

    fn cache_snapshot(&mut self, route: Route, font: &mut Text) {
        if self.snap_cache.iter().any(|(r, _)| *r == route) {
            return;
        }
        if !self.snapshot_retry_due(route, font) {
            return;
        }
        let t_snap = std::time::Instant::now();
        let mut buf = vec![0u16; (W * H) as usize];
        let hits = font.pending_hits();
        self.draw_snapshot_into(route, font, &mut buf);
        // 含占位缺字的快照若压入缓存就再也不会重建；跳过本次缓存并记住
        // 字形代次，等缺字补齐后重试，不能每帧重画整页。
        if font.pending_hits() != hits {
            let gen = font.generation();
            if let Some(entry) = self.snap_retry.iter_mut().find(|(r, _)| *r == route) {
                entry.1 = gen;
            } else {
                self.snap_retry.push((route, gen));
            }
            return;
        }
        self.snap_retry.retain(|(r, _)| *r != route);
        self.snap_cache.push((route, buf));
        if std::env::var_os("R3_PROF").is_some() {
            eprintln!("snap {:?} cached in {}us", route, t_snap.elapsed().as_micros());
        }
    }

    fn activate_snapshot(&mut self, route: Route) -> bool {
        if self.snap_route == Some(route) && self.snap.is_some() {
            return true;
        }
        let pos = self.snap_cache.iter().position(|(r, _)| *r == route);
        let Some(pos) = pos else { return false };
        let (_, buf) = self.snap_cache.swap_remove(pos);
        if let Some(old) = self.snap.take() {
            if let Some(old_route) = self.snap_route.replace(route) {
                self.snap_cache.push((old_route, old));
            }
        } else {
            self.snap_route = Some(route);
        }
        self.snap = Some(buf);
        true
    }

    // ---- status bar ------------------------------------------------------

    fn on_wallpaper(&self)->bool{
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

    fn indicators(&self,c:&mut Canvas,font:&mut Text,y:i32,locked:bool){
        use apps::icons::symbol;
        let photo=locked||self.on_wallpaper();
        let ink=if photo {0xffff}else{self.th.text};
        let inverse=if photo||self.th.dark {rgb(16,17,20)}else{0xffff};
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

    fn draw_hud(&mut self, c: &mut Canvas, font: &mut Text, kind: HudKind, _now: u64) {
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
    fn draw_toast(&mut self, c: &mut Canvas, font: &mut Text, text: &str) {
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
    /// 播放器抽屉：作为一层从底部滑上来的页面，画在当前页面之上。
    pub(crate) fn draw_modal(&mut self, c: &mut Canvas, font: &mut Text, now: u64) {
        let p = self.modal_p;
        if p <= 0 {
            return;
        }
        let over = 1024 - p;
        let y = pixels(over,H);
        if p < 1024 {
            static CLIP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let clip = *CLIP.get_or_init(|| std::env::var_os("R3_UX_PANEL_SHADE").is_none_or(|v| v != "0"));
            // The drawer gradient covers every row below the rounded header.
            let height = if clip { (y+44).min(H) } else { H };
            c.dim_rect(0, 0, W, height, (over * 110 / 1024) as u32);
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

    fn ensure_art(&mut self, key: &str) {
        let needs = match &self.art {
            Some(a) => a.key != key,
            None => true,
        };
        if !needs {
            return;
        }
        let embedded = match &self.cover {
            Some((k, px, pal)) if k == key => Some((px.clone(), *pal)),
            _ => None,
        };
        let big = match embedded {
            Some((px, _pal)) => px,
            None => gen_art(art_style(key), ART_B, ART_B),
        };
        self.art = Some(Art { key: key.to_string(), big, player: std::sync::OnceLock::new() });
    }

    /// 当前封面的主色（播放器背景/氛围用）。
    pub(crate) fn art_palette(&self) -> (u16, u16) {
        if let Some(a) = &self.art {
            if let Some((k, _, pal)) = &self.cover {
                if k == &a.key {
                    return *pal;
                }
            }
            palette_for_style(art_style(&a.key))
        } else {
            (rgb(139, 92, 246), rgb(255, 184, 107))
        }
    }

    /// 当前曲目的封面位图（ART_B x ART_B，RGB565）。
    pub(crate) fn art(&self) -> Option<&Art> {
        self.art.as_ref()
    }
}

// ---- free helpers --------------------------------------------------------

fn section_label(c: &mut Canvas, font: &mut Text, t: Theme, s: &str, y: i32) {
    font.draw(c, MARGIN, y, s, 24.0, t.text2, 200);
}

fn draw_slider_card(
    c: &mut Canvas,
    font: &mut Text,
    t: Theme,
    r: Rect,
    ic: Icon,
    v: i32,
    col: u16,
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

fn draw_switch(c: &mut Canvas, t: Theme, r: Rect, on: bool) {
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
    c.circle(kx, r.y + r.h / 2, kr, 0xffff);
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
    icon(c, Icon::Back, 52, 92, 40, t.text2);
    font.draw(c, 104, 112, title, 52.0, t.text, 255);
    if let Some(s) = sub {
        font.draw(c, 104, 142, s, 22.0, t.text3, 240);
    }
}

fn folder_name(path: &str) -> String {
    let s = std::path::Path::new(path)
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("");
    s.replace(".-.", " · ").replace('_', " ")
}

fn fmt_time(sec: u32) -> String {
    format!("{}:{:02}", sec / 60, sec % 60)
}

fn fmt_size(n: u64) -> String {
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

fn glow(c: &mut Canvas, cx: i32, cy: i32, r: i32, col: u16, strength: i32) {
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

fn fnv(s: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

/// 32 位终混。FNV 的低位对相近路径分布不均，直接取模会让相邻专辑
/// 反复拿到同一套配色，所以先做一次雪崩。
fn mix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    h
}

fn art_style_hash(key: &str) -> u32 {
    mix32(fnv(key))
}

pub fn art_style(key: &str) -> usize {
    art_style_for_hash(art_style_hash(key))
}

pub(crate) use artwork::art_style_for_hash;
use artwork::{render_style, palette_for_style};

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

#[cfg(r3_prepared_art)]
include!(concat!(env!("OUT_DIR"), "/art_index.rs"));

#[cfg(r3_prepared_art)]
fn unpack_style(style: usize, size: i32) -> Option<Vec<u16>> {
    let id = style % artwork::VARIANTS;
    if art_style_for_hash(id as u32) != style { return None; }
    let slot = artwork::SIZES.iter().position(|&x| x == size)?;
    let encoded = PACKED_ART[slot * artwork::VARIANTS + id];
    // The original dither frequently alternates two colours. Each triple
    // repeats a pair of palette indices. Only the requested image expands.
    let (palette, runs) = encoded.split_at_checked(512)?;
    let mut colors = [0u16; 256];
    for (v, bytes) in colors.iter_mut().zip(palette.as_chunks::<2>().0) {
        *v = u16::from_le_bytes(*bytes);
    }
    let mut pixels = vec![0; (size*size) as usize];
    let (mut dst, tail) = pixels.as_chunks_mut::<2>();
    let (runs, rest) = runs.as_chunks::<3>();
    if !tail.is_empty() || !rest.is_empty() { return None; }
    for &[n, a, b] in runs {
        let (head, next) = dst.split_at_mut_checked(usize::from(n))?;
        head.fill([colors[usize::from(a)], colors[usize::from(b)]]);
        dst = next;
    }
    if !dst.is_empty() { return None; }
    Some(pixels)
}

pub fn gen_art(style: usize, w: i32, h: i32) -> Vec<u16> {
    #[cfg(r3_prepared_art)]
    if w == h {
        static PACKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *PACKED.get_or_init(|| std::env::var_os("R3_UX_PACKED_ART").is_none_or(|v| v != "0")) {
            if let Some(pixels) = unpack_style(style, w) { return pixels; }
        }
    }
    static FAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let fast = *FAST.get_or_init(|| std::env::var_os("R3_UX_FAST_ART").is_none_or(|v| v != "0"));
    render_style(style, w, h, fast)
}

fn sin_q_pub(deg: i32) -> i32 {
    const S: [i32; 91] = [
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

fn cos_q_pub(deg: i32) -> i32 {
    sin_q_pub(deg + 90)
}

#[cfg(test)]
#[test]
fn prepared_artwork_matches_every_style_and_size() {
    for style in 0..6 {
        let style = art_style_for_hash(style);
        for (w, h) in [(60,60), (132,132), (133,117), (ART_B,ART_B)] {
            let old = render_style(style, w, h, false);
            let fast = render_style(style, w, h, true);
            assert!(old == fast, "style {style}, {w}x{h}");
        }
    }
}

#[cfg(test)]
#[test]
fn dimming_only_exposed_drawer_rows_preserves_the_rounded_header() {
    let original: Vec<_> = (0..W*H).map(|n| (n*51) as u16).collect();
    for y in [0,1,2,43,44,333,512,676,677,719] {
        let draw = |height, cap| {
            let mut buf = original.clone();
            let mut c = Canvas::new(&mut buf,W as usize,W,H);
            c.dim_rect(0,0,W,height,97);
            c.set_clip(0,y,W,H-y);
            c.rrect(0,y,W,cap,44,0xcd76);
            c.gradient_v(0,y+44,W,H-44,0xcd76,0x0832);
            buf
        };
        assert!(draw(H, H) == draw((y+44).min(H), H), "dy={y}");
        assert!(draw(H, H) == draw(H, 88), "gradient dy={y}");
    }
}


#[cfg(all(test, r3_prepared_art))]
#[test]
fn packed_icons_match_every_rgb565_pixel() {
    for size in artwork::SIZES {
        for id in 0..artwork::VARIANTS {
            let style = art_style_for_hash(id as u32);
            let actual = unpack_style(style, size).unwrap();
            assert!(actual == render_style(style, size, size, false), "style {style}, size {size}");
        }
    }
    assert!(unpack_style(1, 336).is_none());
    assert!(unpack_style(0, 335).is_none());
}
