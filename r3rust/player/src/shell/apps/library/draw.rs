//! 音乐库的绘制：页头（大标题 + 搜索按钮 + 当前筛选）、分段控件、
//! 歌曲 / 专辑 / 歌手 / 文件夹四个视图，以及底部迷你播放条。

use crate::canvas::{blend565, rgb, shade, Canvas};
use crate::font::Text;
use crate::shell::{Rect, Shell, H, W};
use crate::theme::{icon, Icon, Theme};

use super::group::Tab;
use super::{
    clear_rect, mini_rect, search_rect, tabs_rect, LibraryApp, GRID_CELL_W, GRID_COLS, GRID_COVER,
    GRID_GAP, GRID_M, GRID_PITCH, GROUP_H, HEAD_COVER, HEAD_H, HIST_HEAD, LIST_BOTTOM, LIST_TOP,
    ROW_H, ROW_THUMB, SONG_ROW_CAP, SORT_LABELS, TAB_H, TAB_Y,
};

impl LibraryApp {
    fn text_lut(bg: u16, fg: u16, alpha: u32) -> [u16; 256] {
        let mut lut = [bg; 256];
        for (cov, out) in lut.iter_mut().enumerate().skip(1) {
            let a = if alpha >= 255 {
                cov as u32
            } else {
                crate::canvas::div255_pub(cov as u32 * alpha)
            };
            *out = if a >= 255 { fg } else { blend565(bg, fg, a) };
        }
        lut
    }

    /// 把页头、分段控件、空状态和迷你条画进整屏缓存图；只有主题、分类、
    /// 过滤条件、曲目或播放状态变化时才需要重来一次。
    pub(super) fn render_chrome(&mut self, host: &mut Shell, font: &mut Text) {
        let mut buf = std::mem::take(&mut self.chrome);
        buf.clear();
        buf.resize((W * H) as usize, 0);
        {
            let mut cc = Canvas::new(&mut buf, W as usize, W, H);
            cc.fill(host.th.bg);
            self.draw_header(host, &mut cc, font);
            self.draw_tabs(host, &mut cc, font);
            if host.tracks.is_empty() {
                self.draw_empty(host, &mut cc, font);
            } else if host.playback.is_loaded() {
                self.draw_mini(host, &mut cc, font, mini_rect());
            }
        }
        self.chrome = buf;
        self.chrome_key = super::ChromeKey {
            dark: host.th.dark,
            tab: self.tab,
            query: self.query.clone(),
            scope: self.scope.as_ref().map(|s| s.key.clone()),
            tracks: host.tracks.len(),
            albums: self.album_count,
            scanning: host.scanning,
            card_ok: host.device.card_ok,
            loaded: host.playback.is_loaded(),
            playing: host.playback.playing,
            title: host.playback.title().to_string(),
            subtitle: host.playback.subtitle().to_string(),
            art_key: host.playback.art_key().map(str::to_string),
            art: host.art().is_some(),
            sort: self.sort,
            search_mode: self.search_mode,
            hist: self.hist.len(),
            result_count: self.count(),
            searching: self.search_active,
        };
    }

    pub(super) fn draw_empty(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        c.circle(W / 2, 360, 64, t.surf);
        c.rrect_outline(W / 2 - 64, 296, 128, 128, 64, t.rim, 10);
        icon(c, Icon::Music, W / 2, 360, 80, t.text2);
        let msg = if host.scanning {
            "正在扫描音乐…"
        } else if host.device.card_ok {
            "卡上没有找到歌曲"
        } else {
            "请插入存储卡"
        };
        font.draw_center(c, 0, W, 454, msg, 30.0, t.text, 245);
        font.draw_center(c, 0, W, 486, "把音乐放进 MUSIC 文件夹", 22.0, t.text2, 180);
    }

    pub(super) fn draw_header(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        let top = if t.dark {
            shade(t.bg, 175)
        } else {
            shade(t.bg, 252)
        };
        c.gradient_v(0, 0, W, TAB_Y + TAB_H + 10, top, t.bg);
        icon(c, Icon::Back, 52, 92, 40, t.text2);
        font.draw(c, 104, 104, "音乐库", 46.0, t.text, 255);

        let s = search_rect();
        let cx = s.x + s.w / 2;
        let cy = s.y + s.h / 2;
        c.circle(cx, cy, 25, t.surf);
        c.ring(cx, cy, 25, 1, blend565(t.bg, t.rim, 26));
        icon(c, Icon::Search, cx, cy, 38, t.text2);

        // 第二行：默认是统计信息，搜索或从分组进来时显示当前过滤条件。
        let filter = self.scope.is_some() || !self.query.is_empty();
        let hist = self.history_shown();
        let line = if let Some(sc) = &self.scope {
            format!("{}「{}」· {} 首", sc.tab.label(), sc.name, self.count())
        } else if !self.query.is_empty() && self.search_active {
            format!("搜索「{}」· 正在筛选…", self.query)
        } else if !self.query.is_empty() {
            format!("搜索「{}」· {} 个结果", self.query, self.count())
        } else if hist {
            format!("最近搜索 · {} 条", self.hist.len())
        } else {
            format!("{} 首 · {} 张专辑", host.tracks.len(), self.album_count)
        };
        let right = if filter {
            clear_rect().x - 8
        } else {
            Self::sort_rect().x - 8
        };
        let line = font.ellipsize(&line, 20.0, right - 104);
        let col = if filter { t.text2 } else { t.text3 };
        font.draw(c, 104, 136, &line, 20.0, col, 255);
        if filter {
            let r = clear_rect();
            let ccx = r.x + r.w / 2;
            let ccy = r.y + r.h / 2;
            c.circle(ccx, ccy, 13, t.surf3);
            c.line(ccx - 5, ccy - 5, ccx + 5, ccy + 5, 2, t.text2);
            c.line(ccx - 5, ccy + 5, ccx + 5, ccy - 5, 2, t.text2);
        } else if hist {
            // 搜索态：这个位置是「退出」，点一下回到全量列表。
            let r = Self::sort_rect();
            let bg = if t.dark { t.surf2 } else { t.surf3 };
            c.rrect(r.x, r.y, r.w, r.h, 17, bg);
            let w = font.width("退出", 17.0);
            font.draw(c, r.x + (r.w - w) / 2, r.y + 23, "退出", 17.0, t.text2, 255);
        } else {
            // 排序切换：未搜索时显示在统计行右端，点一下换一种排序。
            let r = Self::sort_rect();
            let bg = if t.dark { t.surf2 } else { t.surf3 };
            c.rrect(r.x, r.y, r.w, r.h, 17, bg);
            let label = format!(
                "排序·{}",
                SORT_LABELS[self.sort as usize % SORT_LABELS.len()]
            );
            let w = font.width(&label, 17.0);
            font.draw(c, r.x + (r.w - w) / 2, r.y + 23, &label, 17.0, t.text2, 255);
        }
    }

    pub(super) fn draw_tabs(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        let r = tabs_rect();
        let bg = if t.dark { t.surf2 } else { t.surf3 };
        let on = if t.dark { t.surf3 } else { t.surf };
        c.rrect(r.x, r.y, r.w, r.h, r.h / 2, bg);
        let seg = r.w / 4;
        for (i, tab) in Tab::ALL.iter().enumerate() {
            let x = r.x + seg * i as i32;
            let sel = *tab == self.tab;
            if sel {
                c.rrect(x + 3, r.y + 3, seg - 6, r.h - 6, (r.h - 6) / 2, on);
            }
            let col = if sel { t.text } else { t.text2 };
            font.draw_center(c, x, x + seg, r.y + r.h / 2 + 9, tab.label(), 23.0, col, 255);
        }
    }

    pub(super) fn draw_hint(&self, host: &Shell, c: &mut Canvas, font: &mut Text, msg: &str) {
        font.draw_center(c, 0, W, LIST_TOP + 120, msg, 26.0, host.th.text2, 220);
    }

    /// 专辑/歌手详情头部：大封面、名称、曲目数、播放全部 / 随机播放。
    fn draw_scope_header(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text, y0: i32) {
        if y0 >= LIST_BOTTOM || y0 + HEAD_H <= LIST_TOP {
            return;
        }
        let t = host.th;
        let (name, count) = match &self.scope {
            Some(sc) => (sc.name.clone(), self.songs.len()),
            None => return,
        };
        c.rrect(16, y0 + 12, W - 32, HEAD_H - 24, 26, t.surf);
        // 封面：取当前列表第一首的封面（专辑内各曲共用同一张内嵌图）。
        let (cx, cy) = (32, y0 + 30);
        if let Some(&gi) = self.songs.first() {
            let tr = &host.tracks[gi];
            let akey = Self::art_key(tr);
            let mut drew = false;
            if let Some(Some(px)) = self.art.get(akey) {
                c.blit_scaled_rrect(
                    px,
                    HEAD_COVER as usize,
                    HEAD_COVER as usize,
                    cx,
                    cy,
                    HEAD_COVER,
                    HEAD_COVER,
                    18,
                    255,
                );
                drew = true;
            }
            if !drew {
                if !self.art.contains_key(akey)
                    && !self.art_pending.contains(akey)
                    && self.art_pending.len() < 6
                {
                    self.art_pending.insert(akey.to_string());
                    let _ = self
                        .art_req
                        .send((akey.to_string(), tr.path.clone(), HEAD_COVER as usize));
                }
                let ki = self.thumb_index(&tr.path, HEAD_COVER);
                c.blit_scaled_rrect(
                    &self.thumbs[ki].2,
                    HEAD_COVER as usize,
                    HEAD_COVER as usize,
                    cx,
                    cy,
                    HEAD_COVER,
                    HEAD_COVER,
                    18,
                    255,
                );
            }
        }
        let tx = cx + HEAD_COVER + 20;
        let width = W - 32 - tx;
        let title = self.fit_text(&name, width, 26.0, font);
        font.draw(c, tx, y0 + 66, &title, 26.0, t.text, 245);
        font.draw(c, tx, y0 + 94, &format!("{} 首", count), 19.0, t.text2, 225);
        let (b1, b2) = self.head_rects();
        c.rrect(b1.x, b1.y, b1.w, b1.h, 22, t.accent);
        let l1 = "播放全部";
        let w1 = font.width(l1, 18.0);
        font.draw(c, b1.x + (b1.w - w1) / 2, b1.y + 29, l1, 18.0, t.on_accent, 255);
        c.rrect_outline(b2.x, b2.y, b2.w, b2.h, 22, t.rim, 22);
        let l2 = "随机播放";
        let w2 = font.width(l2, 18.0);
        font.draw(c, b2.x + (b2.w - w2) / 2, b2.y + 29, l2, 18.0, t.text, 255);
    }

    /// 按宽度截断文本，超出部分用省略号。
    fn fit_text(&self, s: &str, width: i32, size: f32, font: &mut Text) -> String {
        if font.width(s, size) <= width {
            return s.to_string();
        }
        let mut out = String::new();
        for ch in s.chars() {
            let mut cand = out.clone();
            cand.push(ch);
            if font.width(&cand, size) + font.width("…", size) > width {
                break;
            }
            out = cand;
        }
        out.push('…');
        out
    }

    /// 搜索态且关键字为空时的「最近搜索」列表：第一行是打开输入框，
    /// 之后每行一条历史，右侧 ✕ 单条删除。
    pub(super) fn draw_history(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        c.set_clip(0, LIST_TOP, W, LIST_BOTTOM - LIST_TOP);
        let hy = LIST_TOP + HIST_HEAD - self.scroll;
        if hy > LIST_TOP - 8 && hy < LIST_BOTTOM {
            let label = if self.hist.is_empty() {
                "暂无搜索历史"
            } else {
                "最近搜索"
            };
            font.draw(c, 24, hy - 12, label, 20.0, t.text3, 230);
        }
        // 第一行：再打开一次输入框。
        let r = self.hist_row_rect(0);
        if r.y + r.h > LIST_TOP && r.y < LIST_BOTTOM {
            let cy = r.y + r.h / 2;
            c.circle(48, cy, 19, t.surf3);
            icon(c, Icon::Search, 48, cy, 26, t.text2);
            font.draw(c, 80, cy + 8, "输入关键字…", 22.0, t.accent, 255);
        }
        for (k, q) in self.hist.iter().enumerate() {
            let r = self.hist_row_rect(k as i32 + 1);
            if r.y + r.h <= LIST_TOP || r.y >= LIST_BOTTOM {
                continue;
            }
            let cy = r.y + r.h / 2;
            let text = self.fit_text(q, W - 80 - 84, 22.0, font);
            font.draw(c, 80, cy + 8, &text, 22.0, t.text, 240);
            // 删除按钮
            let dx = W - 44;
            c.circle(dx, cy, 15, t.surf3);
            c.line(dx - 5, cy - 5, dx + 5, cy + 5, 2, t.text2);
            c.line(dx - 5, cy + 5, dx + 5, cy - 5, 2, t.text2);
        }
        c.clear_clip();
    }

    /// 画一行文字，并把关键字第一次出现的位置换成强调色。
    #[allow(clippy::too_many_arguments)]
    fn draw_marked(
        query: &str,
        c: &mut Canvas,
        font: &mut Text,
        x: i32,
        baseline: i32,
        s: &str,
        px: f32,
        col: u16,
        hl: u16,
        alpha: u32,
        solid_lut: Option<&[u16; 256]>,
    ) {
        if query.is_empty() {
            if let Some(lut) = solid_lut {
                font.draw_on_solid(c, x, baseline, s, px, lut);
            } else {
                font.draw(c, x, baseline, s, px, col, alpha);
            }
            return;
        }
        match find_match(s, query) {
            Some((a, b)) => {
                let (pre, mid, post) = (&s[..a], &s[a..b], &s[b..]);
                let mut pen = x;
                font.draw(c, pen, baseline, pre, px, col, alpha);
                pen += font.width(pre, px);
                font.draw(c, pen, baseline, mid, px, hl, alpha);
                pen += font.width(mid, px);
                font.draw(c, pen, baseline, post, px, col, alpha);
            }
            None => font.draw(c, x, baseline, s, px, col, alpha),
        }
    }

    pub(super) fn draw_songs(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        let n = self.songs.len() as i32;
        if n == 0 {
            self.draw_hint(
                host,
                c,
                font,
                if self.search_active { "正在筛选…" } else { "没有匹配的歌曲" },
            );
            return;
        }
        c.set_clip(0, LIST_TOP, W, LIST_BOTTOM - LIST_TOP);
        let head = self.header_h();
        if head > 0 {
            self.draw_scope_header(host, c, font, LIST_TOP - self.scroll);
        }
        let body = (self.scroll - head).max(0);
        let first = body / ROW_H;
        let mut y = LIST_TOP + head - (body % ROW_H);
        let mut i = first;
        let query_owned;
        let query = if self.query.is_empty() {
            ""
        } else {
            query_owned = self.query.clone();
            query_owned.as_str()
        };
        let colors = [t.bg, t.surf, t.text, t.text2, t.text3, t.rim];
        if self.row_lut_colors != colors {
            self.normal_luts = [
                Self::text_lut(t.bg, t.text, 245),
                Self::text_lut(t.bg, t.text2, 225),
                Self::text_lut(t.bg, t.text3, 225),
            ];
            self.selected_luts = [
                Self::text_lut(t.surf, t.text, 245),
                Self::text_lut(t.surf, t.text2, 225),
                Self::text_lut(t.surf, t.text3, 225),
            ];
            self.row_lut_colors = colors;
        }
        let row_cache_enabled = self.row_cache_enabled;
        while y < LIST_BOTTOM && i < n {
            let gi = self.songs[i as usize];
            let tr = &host.tracks[gi];
            let r = Rect { x: 0, y, w: W, h: ROW_H };
            let full_row = y >= LIST_TOP && y + ROW_H <= LIST_BOTTOM;
            let art_state = self.art.contains_key(Self::art_key(tr));
            let has_divider = i + 1 < n;
            let cache_hit = self.row_cache_enabled
                && self.song_rows.get(&gi).is_some_and(|row| {
                    row.matches(
                        &tr.path,
                        art_state,
                        gi == host.sel,
                        has_divider,
                        colors,
                        query,
                    )
                });
            if cache_hit {
                self.diag_rows_hit = self.diag_rows_hit.saturating_add(1);
                let row = &self.song_rows[&gi];
                c.blit_at(&row.px, W as usize, 0, y, W, ROW_H, 255);
                if let Some(pos) = self.song_row_order.iter().position(|k| *k == gi) {
                    self.song_row_order.remove(pos);
                }
                self.song_row_order.push_back(gi);
                y += ROW_H;
                i += 1;
                continue;
            }
            let selected = gi == host.sel;
            if selected {
                c.rrect(12, r.y + 4, W - 24, r.h - 8, 22, t.surf);
            }
            // 只复制本行需要的 LUT，避免跨 &mut self 方法持有借用。
            let luts = if selected { self.selected_luts } else { self.normal_luts };
            let title_lut = &luts[0];
            let sub_lut = &luts[1];
            let ext_lut = &luts[2];
            let akey = Self::art_key(tr);
            let mut drew_art = false;
            if let Some(Some(px)) = self.art.get(akey) {
                c.blit_scaled_rrect(px, ROW_THUMB as usize, ROW_THUMB as usize,
                    28, r.y + (ROW_H - ROW_THUMB) / 2,
                    ROW_THUMB, ROW_THUMB, 14, 255);
                drew_art = true;
            }
            if !drew_art {
                if self.art_requests_enabled
                    && !self.art.contains_key(akey)
                    && !self.art_pending.contains(akey)
                    && self.art_pending.len() < 6
                {
                    self.art_pending.insert(akey.to_string());
                    let _ = self.art_req.send((akey.to_string(), tr.path.clone(), ROW_THUMB as usize));
                }
                let ki = self.thumb_index(&tr.path, ROW_THUMB);
                c.blit_scaled_rrect(&self.thumbs[ki].2, ROW_THUMB as usize, ROW_THUMB as usize,
                    28, r.y + (ROW_H - ROW_THUMB) / 2,
                    ROW_THUMB, ROW_THUMB, 14, 255);
            }
            let rx = 12;
            let rw = W - 24;
            let tx = rx + 16 + ROW_THUMB + 16;
            let width = rx + rw - 60 - tx;
            let (title, sub) = self.row_text(gi, tr, width, font);
            Self::draw_marked(&query, c, font, tx, r.y + 40, title, 28.0,
                t.text, t.accent, 245, Some(&title_lut));
            Self::draw_marked(&query, c, font, tx, r.y + 66, sub, 19.0,
                t.text2, t.accent, 225, Some(&sub_lut));
            let ext_w = font.width(&tr.ext, 17.0);
            font.draw_on_solid(c, W - 30 - ext_w, r.y + 46, &tr.ext, 17.0, &ext_lut);
            if has_divider {
                c.rect(36, r.y + ROW_H - 1, W - 72, 1, blend565(t.bg, t.rim, 12));
            }
            if row_cache_enabled && full_row {
                let text_ready = font.text_ready(title, 28.0)
                    && font.text_ready(sub, 19.0)
                    && font.text_ready(&tr.ext, 17.0);
                if text_ready {
                    self.diag_rows_written = self.diag_rows_written.saturating_add(1);
                    let mut px = self.song_row_pool.pop().unwrap_or_else(|| {
                        vec![0u16; W as usize * ROW_H as usize]
                    });
                    debug_assert_eq!(px.len(), W as usize * ROW_H as usize);
                    for row in 0..ROW_H as usize {
                        let src = (r.y as usize + row) * c.stride;
                        px[row * W as usize..(row + 1) * W as usize]
                            .copy_from_slice(&c.buf[src..src + W as usize]);
                    }
                    if self.song_row_order.len() >= SONG_ROW_CAP {
                        if let Some(old) = self.song_row_order.pop_front() {
                            if let Some(old_row) = self.song_rows.remove(&old) {
                                if self.song_row_pool.len() < SONG_ROW_CAP {
                                    self.song_row_pool.push(old_row.px);
                                }
                            }
                        }
                    }
                    self.song_rows.insert(gi, super::CachedSongRow {
                        px,
                        art_key: tr.path.clone(),
                        art_state,
                        selected: gi == host.sel,
                        has_divider,
                        colors,
                        query: query.to_string(),
                    });
                    self.song_row_order.retain(|k| *k != gi);
                    self.song_row_order.push_back(gi);
                }
            }
            y += ROW_H;
            i += 1;
        }
        c.clear_clip();
    }

    pub(super) fn draw_albums(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        self.diag_art_us = 0;
        self.diag_text_us = 0;
        let t = host.th;
        let n = self.album_view.len() as i32;
        if n == 0 {
            self.draw_hint(host, c, font, "没有匹配的专辑");
            return;
        }
        c.set_clip(0, LIST_TOP, W, LIST_BOTTOM - LIST_TOP);
        let first_row = (self.scroll / GRID_PITCH).max(0);
        let mut y = LIST_TOP - self.scroll % GRID_PITCH;
        let mut i = first_row * GRID_COLS;
        while y < LIST_BOTTOM && i < n {
            let mut col = 0;
            while col < GRID_COLS && i < n {
                let (key, name, count, artist, sample) = {
                    let g = &self.albums[self.album_view[i as usize]];
                    (
                        g.key.clone(),
                        g.name.clone(),
                        g.count,
                        g.extra.first().cloned(),
                        g.sample.clone(),
                    )
                };
                let x =
                    GRID_M + col * (GRID_CELL_W + GRID_GAP) + (GRID_CELL_W - GRID_COVER) / 2;
                let art_t0 = std::time::Instant::now();
                // 专辑封面：优先用组内第一首歌的内嵌封面；读回来之前先画
                // 生成图占位，并且只请求一次（失败也缓存 None，不反复读盘）。
                let mut drew_art = false;
                if let Some(Some(px)) = self.art.get(&key) {
                    c.blit_scaled_rrect(
                        px,
                        GRID_COVER as usize,
                        GRID_COVER as usize,
                        x,
                        y,
                        GRID_COVER,
                        GRID_COVER,
                        18,
                        255,
                    );
                    drew_art = true;
                }
                if !drew_art {
                    if !self.art.contains_key(&key)
                        && !self.art_pending.contains(&key)
                        && self.art_pending.len() < 6
                        && !sample.is_empty()
                    {
                        self.art_pending.insert(key.clone());
                        let _ = self.art_req.send((key.clone(), sample, GRID_COVER as usize));
                    }
                    let ki = self.thumb_index(&key, GRID_COVER);
                    c.blit_scaled_rrect(
                        &self.thumbs[ki].2,
                        GRID_COVER as usize,
                        GRID_COVER as usize,
                        x,
                        y,
                        GRID_COVER,
                        GRID_COVER,
                        18,
                        255,
                    );
                }
                self.diag_art_us = self.diag_art_us.saturating_add(art_t0.elapsed().as_micros() as u64);
                let text_t0 = std::time::Instant::now();
                let name = font.ellipsize(&name, 20.0, GRID_COVER);
                font.draw(c, x, y + GRID_COVER + 26, &name, 20.0, t.text, 245);
                let sub = match artist {
                    Some(a) => format!("{} 首 · {}", count, a),
                    None => format!("{} 首", count),
                };
                let sub = font.ellipsize(&sub, 17.0, GRID_COVER);
                font.draw(c, x, y + GRID_COVER + 46, &sub, 17.0, t.text2, 225);
                self.diag_text_us = self.diag_text_us.saturating_add(text_t0.elapsed().as_micros() as u64);
                i += 1;
                col += 1;
            }
            y += GRID_PITCH;
        }
        c.clear_clip();
    }

    /// 歌手 / 文件夹共用的行式布局；`circle` 为 true 时用圆形头像。
    pub(super) fn draw_group_rows(
        &mut self,
        host: &Shell,
        c: &mut Canvas,
        font: &mut Text,
        circle: bool,
    ) {
        let t = host.th;
        let n = if circle {
            self.artist_view.len() as i32
        } else {
            self.folder_view.len() as i32
        };
        if n == 0 {
            self.draw_hint(
                host,
                c,
                font,
                if circle {
                    "没有匹配的歌手"
                } else {
                    "没有匹配的文件夹"
                },
            );
            return;
        }
        c.set_clip(0, LIST_TOP, W, LIST_BOTTOM - LIST_TOP);
        let first = (self.scroll / GROUP_H).max(0);
        let mut y = LIST_TOP - self.scroll % GROUP_H;
        let mut i = first;
        while y < LIST_BOTTOM && i < n {
            let (key, name, count, albums) = if circle {
                let g = &self.artists[self.artist_view[i as usize]];
                (g.key.clone(), g.name.clone(), g.count, g.extra.len())
            } else {
                let g = &self.folders[self.folder_view[i as usize]];
                (g.key.clone(), g.name.clone(), g.count, 0)
            };
            let r = Rect {
                x: 12,
                y,
                w: W - 24,
                h: GROUP_H,
            };
            let art = Rect {
                x: r.x + 16,
                y: r.y + (GROUP_H - 56) / 2,
                w: 56,
                h: 56,
            };
            if circle {
                let ki = self.thumb_index(&key, 56);
                c.blit_scaled_rrect(
                    &self.thumbs[ki].2,
                    56,
                    56,
                    art.x,
                    art.y,
                    56,
                    56,
                    28,
                    255,
                );
            } else {
                c.rrect(art.x, art.y, art.w, art.h, 16, t.surf2);
                icon(c, Icon::Folder, art.x + 28, art.y + 28, 34, t.text2);
            }
            let tx = art.x + 56 + 16;
            let name = font.ellipsize(&name, 26.0, r.x + r.w - 24 - tx);
            font.draw(c, tx, r.y + 38, &name, 26.0, t.text, 245);
            let sub = if circle {
                format!("{} 首 · {} 张专辑", count, albums)
            } else {
                format!("{} 首", count)
            };
            font.draw(c, tx, r.y + 64, &sub, 19.0, t.text2, 225);
            font.draw_right(c, r.x + r.w - 22, r.y + 44, "›", 24.0, t.text3, 200);
            if i + 1 < n {
                c.rect(r.x + 24, r.y + r.h - 1, r.w - 48, 1, blend565(t.bg, t.rim, 12));
            }
            y += GROUP_H;
            i += 1;
        }
        c.clear_clip();
    }

    pub(super) fn draw_mini(
        &mut self,
        host: &mut Shell,
        c: &mut Canvas,
        font: &mut Text,
        r: Rect,
    ) {
        let t = host.th;
        c.rrect(r.x, r.y, r.w, r.h, 30, t.surf);
        c.rrect_outline(r.x, r.y, r.w, r.h, 30, t.rim, 14);
        host.ensure_art_for_playback();
        if let Some(a) = host.art() {
            c.blit_scaled_rrect(
                &a.big,
                crate::shell::ART_B as usize,
                crate::shell::ART_B as usize,
                r.x + 14,
                r.y + 12,
                64,
                64,
                18,
                255,
            );
        }
        let title = font.ellipsize(host.playback.title(), 28.0, r.w - 214);
        font.draw(c, r.x + 94, r.y + 40, &title, 28.0, t.text, 255);
        let sub = font.ellipsize(host.playback.subtitle(), 20.0, r.w - 214);
        font.draw(c, r.x + 94, r.y + 68, &sub, 20.0, t.text2, 220);
        let cx = r.x + r.w - 52;
        let cy = r.y + r.h / 2;
        c.circle(cx, cy, 26, t.accent);
        if host.playback.playing {
            c.rrect(cx - 10, cy - 10, 7, 20, 3, t.on_accent);
            c.rrect(cx + 3, cy - 10, 7, 20, 3, t.on_accent);
        } else {
            c.triangle(cx - 7, cy - 11, cx - 7, cy + 11, cx + 10, cy, t.on_accent);
        }
    }

    /// 右侧滚动条：滑块长度按「可见高度 / 内容总高」算，橡皮筋越界时
    /// 位置钳在两端，不会画到列表外面。
    pub(super) fn draw_scrollbar(&self, host: &Shell, c: &mut Canvas) {
        let max = self.max_scroll();
        if max <= 0 {
            return;
        }
        let t: Theme = host.th;
        let view = LIST_BOTTOM - LIST_TOP;
        let track_h = view - 16;
        let knob_h = (track_h * view / (view + max)).max(48);
        let s = self.scroll.clamp(0, max);
        let y = LIST_TOP + 8 + (track_h - knob_h) * s / max;
        let knob = if t.dark { t.rim } else { rgb(176, 178, 186) };
        c.rrect(W - 8, y, 3, knob_h, 2, knob);
    }

    /// 右侧字母索引：显示当前排序下的分组字母，点一下跳到该组第一条。
    pub(super) fn draw_index(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        // 详情页顶部有大封面占位，行位置和索引位置对不上，且列表本来就短。
        if !self.index_shown() {
            return;
        }
        let t = host.th;
        let r = Self::index_rect();
        let n = self.sections.len() as i32;
        let cell = (r.h / n.max(1)).max(1);
        // 字母多的时候字号也要跟着缩，否则会糊成一条。
        let base = (cell as f32 - 3.0).clamp(9.0, 11.0);
        let pos = (self.scroll / ROW_H) as usize;
        let mut cur = self.sections.first().map(|s| s.0).unwrap_or('#');
        for (ch, at) in &self.sections {
            if *at <= pos {
                cur = *ch;
            }
        }
        // 半透明底，避免直接压在歌曲行文字上。
        let bg = blend565(t.bg, t.surf3, 215);
        c.rrect(r.x - 3, r.y - 4, r.w + 3, r.h + 8, 13, bg);
        for (i, (ch, _)) in self.sections.iter().enumerate() {
            let y = r.y + cell * i as i32 + cell / 2;
            let on = *ch == cur;
            let size = if on { base + 2.0 } else { base };
            let col = if on { t.accent } else { t.text3 };
            font.draw_center(c, r.x - 3, r.x + r.w, y + 4, &ch.to_string(), size, col, 255);
        }
    }
}

/// 在 `s` 里找 `q` 第一次出现的字节区间（按字符小写后比较，ASCII 不区分大小写）。
fn find_match(s: &str, q: &str) -> Option<(usize, usize)> {
    if q.is_empty() || s.is_empty() {
        return None;
    }
    let ql: Vec<char> = q.chars().map(|c| c.to_ascii_lowercase()).collect();
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    if ql.len() > chars.len() {
        return None;
    }
    for start in 0..=chars.len() - ql.len() {
        let hit = ql
            .iter()
            .enumerate()
            .all(|(k, c)| chars[start + k].1.to_ascii_lowercase() == *c);
        if hit {
            let a = chars[start].0;
            let b = chars
                .get(start + ql.len())
                .map(|(i, _)| *i)
                .unwrap_or(s.len());
            return Some((a, b));
        }
    }
    None
}
