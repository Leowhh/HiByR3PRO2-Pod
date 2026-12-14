// Screen drawing for the shell, split by app. Every size here is chosen for
// the real panel: 480x720 at ~300 ppi behaves like a phone screen, so body
// text is ~26-32 px and controls are >= 80 px tall.
//
// Included into `shell.rs` with `include!`, so these files share that
// module's imports and privacy.

impl Shell {
    // ---- transitions -----------------------------------------------------

    pub(crate) fn render_home_snapshot(&mut self, font: &mut Text) {
        let t_snap = std::time::Instant::now();
        let mut buf = self
            .home_snap
            .take()
            .unwrap_or_else(|| vec![0u16; (W * H) as usize]);
        let now = self.now;
        {
            let mut cv = Canvas::new(&mut buf, W as usize, W, H);
            self.with_app(Route::Home, |app, host| app.draw(host, &mut cv, font, now));
        }
        self.home_snap = Some(buf);
        if let Some(home) = &self.home_snap {
            let dim = home.iter().map(|px| shade(*px, 191)).collect();
            self.home_dim_snap = Some(dim);
        }
        if std::env::var_os("R3_PROF").is_some() {
            eprintln!("home_snap rendered in {}us", t_snap.elapsed().as_micros());
        }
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
        let t_snap = std::time::Instant::now();
        let mut buf = vec![0u16; (W * H) as usize];
        self.draw_snapshot_into(route, font, &mut buf);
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

    pub(crate) fn draw_status_bar(&mut self, c: &mut Canvas, font: &mut Text) {
        let status_t0 = std::env::var_os("R3_UX_STAGE").is_some().then(std::time::Instant::now);
        let t = self.th;
        c.tint_v(0, 64, t.bg, 200, 0);
        font.draw(c, MARGIN, 30, &self.device.time, 22.0, t.text2, 235);
        let mut x = W - MARGIN;
        let bw = 34;
        let bh = 16;
        let by = 13;
        let bx = x - bw;
        c.rrect_outline(bx, by, bw, bh, 5, t.text2, 150);
        c.rrect(bx + bw, by + 4, 3, bh - 8, 1, t.text2);
        let fill = (bw - 5) * self.device.battery.clamp(0, 100) / 100;
        if fill > 0 {
            let col = if self.device.charging {
                t.ok
            } else if self.device.battery <= 15 {
                t.danger
            } else {
                t.text
            };
            c.rrect(bx + 2, by + 2, fill.max(2), bh - 4, 3, col);
        }
        x = bx - 8;
        let pct = format!("{}%", self.device.battery);
        font.draw_right(c, x, 28, &pct, 20.0, t.text2, 210);
        x -= font.width(&pct, 20.0) + 12;
        if self.device.bt_up {
            icon(c, Icon::Bluetooth, x - 13, 21, 27, t.text2);
            x -= 32;
        }
        if self.device.wifi_up {
            icon(c, Icon::Wifi, x - 13, 21, 28, t.text2);
        }
        if let Some(t0) = status_t0 {
            let us = t0.elapsed().as_micros();
            if us > 1500 {
                eprintln!("uxstage status_bar_us={us}");
            }
        }
    }

    fn draw_hud(&mut self, c: &mut Canvas, font: &mut Text, kind: HudKind, _now: u64) {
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
        let y = over * H / 1024;
        if p < 1024 {
            c.dim_rect(0, 0, W, H, (over * 110 / 1024) as u32);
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
        self.art = Some(Art { key: key.to_string(), big });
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
    let h = art_style_hash(key);
    (h % 3 * 6 + h % 6) as usize
}

fn palette_for_style(style: usize) -> (u16, u16) {
    const PAL: [(u16, u16); 6] = [
        (rgb(255, 190, 120), rgb(62, 40, 118)),
        (rgb(110, 231, 216), rgb(26, 58, 118)),
        (rgb(255, 130, 180), rgb(70, 38, 118)),
        (rgb(255, 205, 120), rgb(148, 50, 58)),
        (rgb(120, 200, 255), rgb(20, 80, 92)),
        (rgb(200, 160, 255), rgb(118, 48, 40)),
    ];
    PAL[style % 6]
}

pub fn gen_art(style: usize, w: i32, h: i32) -> Vec<u16> {
    let n = w.max(h);
    let mut out = vec![0u16; (w * h) as usize];
    let (vivid, deep) = palette_for_style(style);
    let variant = style / 6;
    let mid = mix(deep, vivid, 120);
    let end = shade(deep, 80);
    const DITHER: [[i32; 2]; 2] = [[0, 2], [3, 1]];
    for y in 0..h {
        for x in 0..w {
            let mut t = ((x * 3 + y * 5) * 255 / (w * 3 + h * 5)) as i32;
            t += DITHER[(y & 1) as usize][(x & 1) as usize] - 2;
            let t = t.clamp(0, 255) as u32;
            out[(y * w + x) as usize] = mix(mid, end, t);
        }
    }
    {
        let mut cv = Canvas::new(&mut out, w as usize, w, h);
        let light = mix(0xffff, vivid, 90);
        match variant {
            0 => {
                cv.circle_aa(n * 3 / 4, n * 2 / 5, n * 2 / 5, shade(vivid, 210));
                cv.circle_aa(n / 3, n * 3 / 5, n / 5, shade(deep, 180));
                cv.ring(n / 2, n / 2, n / 3, (n / 120).max(2), light);
                cv.line(n / 10, n * 9 / 10, n * 9 / 10, n / 10, (n / 90).max(2), light);
            }
            1 => {
                cv.line(n / 8, n * 7 / 8, n * 7 / 8, n / 8, (n / 9).max(8), shade(vivid, 220));
                cv.circle_aa(n / 4, n / 4, n / 6, shade(deep, 210));
                cv.ring(n * 3 / 4, n * 3 / 4, n / 5, (n / 110).max(2), light);
                cv.circle_aa(n * 3 / 4, n / 4, n / 12, light);
            }
            _ => {
                cv.circle_aa(n * 2 / 5, n * 2 / 5, n / 3, shade(vivid, 215));
                cv.circle_aa(n * 3 / 5, n * 3 / 5, n / 4, shade(deep, 200));
                cv.line(0, n / 2, n, n / 2, (n / 100).max(2), light);
                cv.circle_aa(n * 3 / 4, n / 4, n / 12, mix(0xffff, vivid, 60));
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let vx = (x - w / 2) * 2 * 100 / w;
            let vy = (y - h / 2) * 2 * 100 / h;
            let v = (vx * vx + vy * vy) / 100;
            if v > 80 {
                let i = (y * w + x) as usize;
                out[i] = shade(out[i], 255 - ((v - 80).min(140) as u32 * 80 / 140));
            }
        }
    }
    out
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
