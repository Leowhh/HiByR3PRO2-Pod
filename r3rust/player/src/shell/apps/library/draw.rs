//! 音乐库的绘制：页头（大标题 + 搜索按钮 + 当前筛选）、分段控件、
//! 歌曲 / 专辑 / 歌手 / 文件夹四个视图，以及底部迷你播放条。

use crate::canvas::Pixel;
use crate::canvas::{blend_pixel, rgb, Canvas};
use crate::shell::app::App;
use crate::font::Text;
use crate::shell::telemetry::Cache;
use crate::shell::{Rect, Shell, H, W};
use crate::theme::{icon, Icon, Theme};

use super::group::Tab;
use super::super::{icons::symbol,home::bold};
use super::{
    mini_rect, tabs_rect, LibraryApp, GRID_CELL_W, GRID_COLS, GRID_COVER,
    GRID_GAP, GRID_M, GRID_PITCH, GROUP_H, HIST_HEAD, LIST_BOTTOM, LIST_TOP,
    ROW_H, ROW_THUMB,
};

impl LibraryApp {
    fn text_lut(bg: Pixel, fg: Pixel, alpha: u32) -> [Pixel; 256] {
        let mut lut = [bg; 256];
        for (cov, out) in lut.iter_mut().enumerate().skip(1) {
            let a = if alpha >= 255 {
                cov as u32
            } else {
                crate::canvas::div255_pub(cov as u32 * alpha)
            };
            *out = if a >= 255 { fg } else { blend_pixel(bg, fg, a) };
        }
        lut
    }

    /// 非空列表的中间区域每帧重画，缓存仅保存页头和迷你条两段原尺寸像素。
    pub(super) fn render_chrome(&mut self, host: &mut Shell, font: &mut Text, mini_only: bool) {
        let empty = host.tracks.is_empty();
        let rows = if empty { H } else { LIST_TOP + (H - LIST_BOTTOM) };
        let len = (W * rows) as usize;
        let mut buf = std::mem::take(&mut self.chrome);
        let mini_only = mini_only && !empty && buf.len() == len;
        if buf.len() != len {
            // 空库变成非空时也归还多余容量。先释放旧图，避免同时占用两份。
            drop(buf);
            buf = vec![0; len];
        }
        {
            let top = if empty { H } else { LIST_TOP };
            let (header, mini) = buf.split_at_mut((W * top) as usize);
            let mut cc = Canvas::new(header, W as usize, W, top);
            if empty { cc.fill(host.th.bg); }
            if !mini_only {
                self.draw_header(host, &mut cc, font);
                if !self.in_detail(){self.draw_tabs(host, &mut cc, font);}
            }
            if empty {
                self.draw_empty(host, &mut cc, font);
            } else if host.playback.is_loaded() {
                let mut bar = Canvas::new(mini, W as usize, W, H - LIST_BOTTOM);
                self.draw_mini(host, &mut bar, font, Rect { y: 0, ..mini_rect() });
            } else {
                mini.fill(host.th.bg);
            }
        }
        self.chrome = buf;
        self.chrome_key = super::ChromeKey {
            dark: host.th.dark,
            tab: self.tab,
            query: self.query.clone(),
            scope: self.scope.as_ref().map(|s| s.key.clone()),
            tracks: host.tracks.len(),
            scanning: host.scanning,
            card_ok: host.device.card_ok,
            loaded: host.playback.is_loaded(),
            playing: host.playback.playing,
            title: host.playback.title().to_string(),
            subtitle: host.playback.subtitle().to_string(),
            art_key: host.playback.art_key().map(str::to_string),
            art: host.art().is_some(),
            cover_revision: host.cover_revision,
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
        font.draw_center(c, 0, W, 486, if host.scanning{"正在检查存储卡中的文件夹"}else{"支持卡根目录和各级音乐文件夹"}, 22.0, t.text2, 180);
    }

    pub(super) fn draw_header(&self,host:&Shell,c:&mut Canvas,font:&mut Text){
        let t=host.th;let orange=if t.dark{rgb(255,94,36)}else{rgb(202,60,16)};
        c.rect(0,0,W,LIST_TOP,t.bg);
        let nested = self.depth() > 0;
        if nested { symbol(c,"back",32,81,t.text); }
        if self.in_detail(){
            bold(font,c,63,92,if self.artist_page(){"歌手"}else{"专辑"},32.,t.text);
            symbol(c,"search",377,80,t.text);symbol(c,"more",441,80,t.text);return
        }
        if nested {
            bold(font,c,63,92,"音乐",32.,t.text);
        } else {
            bold(font,c,24,93,"音乐",f32::from(crate::shell::ROOT_TITLE_SIZE),t.text);
        }
        let albums=self.tab==Tab::Albums&&self.scope.is_none()&&self.query.is_empty()&&!self.search_mode;
        symbol(c,"heart",if albums{251}else{313},80,t.text);
        if albums{symbol(c,"disc",314,80,orange);}
        if self.scope.is_some()||!self.query.is_empty()||self.search_mode{
            font.draw_center(c,340,407,90,"退出",26.,orange,255);
        }else{symbol(c,if albums{if self.browse.album_list{"grid"}else{"queue"}}else if self.tab==Tab::Folders{"rotate"}else{"sort"},377,80,t.text)}
        symbol(c,"search",441,80,t.text);
        let y=220;
        if self.history_shown(){font.draw(c,28,y,"搜索音乐库",26.,t.text2,255);}
        else if self.search_active{font.draw(c,28,y,"正在筛选…",25.,t.text2,255);}
        else if let Some(sc)=&self.scope{
            let s=font.ellipsize(&sc.name,26.,324);font.draw(c,24,y,&s,26.,t.text2,255);
            font.draw_right(c,450,y,&format!("{} 首",self.count()),24.,t.text2,255);
        }else if self.tab==Tab::Songs&&self.count()>0{
            symbol(c,"play",40,211,orange);
            font.draw(c,66,y,"播放全部",27.,orange,255);
            font.draw(c,169,y,&self.count().to_string(),24.,t.text2,245);
            symbol(c,"shuffle",366,211,t.text2);
            font.draw(c,392,y,"随机",26.,t.text2,255);
        }else if self.tab==Tab::Folders&&!self.tree.parents.is_empty()&&!host.tracks.is_empty(){
            let root=self.tree.path.as_deref().and_then(|s|std::path::Path::new(s).file_name()).and_then(|n|n.to_str()).unwrap_or("音乐文件夹");
            let name=font.ellipsize(root,26.,276);
            if !self.tree.parents.is_empty(){
                symbol(c,"back",35,210,orange);
                font.draw_right(c,455,y,"上一级",22.,orange,255);
            }
            font.draw(c,if self.tree.parents.is_empty(){24}else{65},y,&name,26.,orange,255);
        }
        if !self.query.is_empty(){
            let s=font.ellipsize(&self.query,24.,120);font.draw(c,150,92,&s,24.,t.text2,255);
        }
    }
    pub(crate) fn prepare_header(host: &Shell, font: &mut Text, pressed: bool) {
        for (label, size) in [
            ("音乐", crate::shell::ROOT_TITLE_SIZE),
            ("歌曲专辑歌手文件夹歌单随机", 26),
            ("播放全部", 27),
            ("正在筛选…", 25),
            ("正在筛选…", 26),
            (host.playback.title(), 24),
            (host.playback.subtitle(), 20),
        ] {
            for ch in label.chars().take(24) {
                if pressed {
                    if !font.prepare_launch_char(ch, size) { return; }
                } else if font.can_prepare() {
                    font.prepare_char(ch, size);
                } else { return; }
            }
        }
    }

    pub(super) fn draw_tabs(&self,host:&Shell,c:&mut Canvas,font:&mut Text){
        let t=host.th;let r=tabs_rect();let seg=r.w/5;
        c.rect(0,r.y+r.h-1,W,1,t.surf3);
        for i in 0..5{
            let x=r.x+seg*i as i32;let sel=if i==4{self.lists.active()}else{!self.lists.active()&&Tab::ALL[i]==self.tab};
            font.draw_center(c,x,x+seg,157,if i==4{"歌单"}else{Tab::ALL[i].label()},26.,if sel{t.text}else{t.text2},255);
            if sel{c.rrect(x+seg/2-18,176,36,5,2,rgb(255,94,36));}
        }
    }

    pub(super) fn draw_hint(&self, host: &Shell, c: &mut Canvas, font: &mut Text, msg: &str) {
        font.draw_center(c, 0, W, LIST_TOP + 120, msg, 26.0, host.th.text2, 220);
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
        col: Pixel,
        hl: Pixel,
        alpha: u32,
        solid_lut: Option<&[Pixel; 256]>,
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
        c.set_clip(0,self.view_top(),W,self.view_bottom()-self.view_top());
        let body = self.view_scroll().max(0);
        let first = body / ROW_H;
        let mut y = LIST_TOP + first * ROW_H - self.scroll;
        let mut i = first;
        if y>self.view_top(){ c.rect(0,self.view_top(),W,y-self.view_top(),t.bg); }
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
                Self::text_lut(t.bg, t.text, 245),
                Self::text_lut(t.bg, t.text2, 225),
                Self::text_lut(t.bg, t.text3, 225),
            ];
            self.row_lut_colors = colors;
        }
        let row_cache_enabled = self.row_cache_enabled;
        self.visible_art_pending = 0;
        while y < self.view_bottom() && i < n {
            let gi = self.songs[i as usize];
            let tr = &host.tracks[gi];
            let r = Rect { x: 0, y, w: W, h: ROW_H };
            let full_row = y >= self.view_top() && y + ROW_H <= self.view_bottom();
            let art_state = self.art_contains(tr.path.as_str());
            let top = y + (ROW_H - ROW_THUMB) / 2;
            if !art_state && top < self.view_bottom() && top + ROW_THUMB > self.view_top() {
                self.visible_art_pending += 1;
            }
            Cache::CoverKeys.lookup(art_state);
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
            if self.row_cache_enabled { Cache::SongRows.lookup(cache_hit); }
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
            c.rect(0,y,W,ROW_H,t.bg);
            let selected = gi == host.sel;
            if selected && host.playback.track_index()==Some(gi) {
                c.rrect(7,r.y+32,5,29,2,rgb(255,94,36));
            }
            // 只复制本行需要的 LUT，避免跨 &mut self 方法持有借用。
            let luts = if selected { self.selected_luts } else { self.normal_luts };
            let title_lut = &luts[0];
            let sub_lut = &luts[1];
            let akey = tr.path.as_str();
            let mut drew_art = false;
            if let Some(px) = self.covers.borrow().art_px(akey) {
                c.blit_scaled_rrect(px, ROW_THUMB as usize, ROW_THUMB as usize,
                    22, r.y + (ROW_H - ROW_THUMB) / 2,
                    ROW_THUMB, ROW_THUMB, 10, 255);
                drew_art = true;
            }
            if !drew_art {
                let ki = self.thumb_index(ROW_THUMB);
                c.blit_scaled_rrect(&self.thumbs[ki].1, ROW_THUMB as usize, ROW_THUMB as usize,
                    22, r.y + (ROW_H - ROW_THUMB) / 2,
                    ROW_THUMB, ROW_THUMB, 10, 255);
            }
            let rx = 12;
            let rw = W - 24;
            let tx = 22 + ROW_THUMB + 17;
            let width = rx + rw - 44 - tx;
            let (title, sub) = self.row_text(gi, tr, width, font);
            Self::draw_marked(&query, c, font, tx, r.y + 40, title, super::SONG_SIZE,
                t.text, t.accent, 245, Some(&title_lut));
            Self::draw_marked(&query, c, font, tx, r.y + 72, sub, 20.0,
                t.text2, t.accent, 225, Some(&sub_lut));
            if has_divider {
                c.rect(tx, r.y + ROW_H - 1, 423-tx, 1, t.surf3);
            }
            if row_cache_enabled && full_row {
                let text_ready = font.text_ready(title, super::SONG_SIZE)
                    && font.text_ready(sub, 20.0);
                if text_ready {
                    self.diag_rows_written = self.diag_rows_written.saturating_add(1);
                    let (mut px, mut art_key, mut query_string) = self.take_row_storage(gi);
                    debug_assert_eq!(px.len(), W as usize * ROW_H as usize);
                    for row in 0..ROW_H as usize {
                        let src = (r.y as usize + row) * c.stride;
                        px[row * W as usize..(row + 1) * W as usize]
                            .copy_from_slice(&c.buf[src..src + W as usize]);
                    }
                    art_key.clear();
                    art_key.push_str(&tr.path);
                    query_string.clear();
                    query_string.push_str(query);
                    self.song_rows.insert(gi, super::CachedSongRow {
                        px,
                        art_key,
                        art_state,
                        selected: gi == host.sel,
                        has_divider,
                        colors,
                        query: query_string,
                    });
                    self.song_row_order.push_back(gi);
                }
            }
            y += ROW_H;
            i += 1;
        }
        if y<self.view_bottom(){ c.rect(0,y,W,self.view_bottom()-y,t.bg); }
        c.clear_clip();
        // During a fling the idle path doesn't run. A full title and artist
        // often take more than four jobs. Fill from the leading edge only
        // after visible rows, reserving half of the queue for a reversal.
        let delta = self.scroll - self.drawn_scroll;
        if delta != 0 && !host.rendering_snapshot() && font.can_prepare_scroll() {
            let start = if delta > 0 { i } else { first - 1 };
            let ahead = (delta.unsigned_abs() / 32 + 2).min(5) as i32;
            'prefetch: for offset in 0..ahead {
                let row = start + delta.signum() * offset;
                let Some(&gi) = self.songs.get(row as usize) else { break };
                for (ch, size) in super::row_letters(&host.tracks[gi]) {
                    if !font.prepare_scroll_char(ch, size) { break 'prefetch; }
                }
            }
        }
    }

    pub(super) fn draw_albums(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        self.take_grid_warmup();
        self.diag_art_us = 0;
        self.diag_text_us = 0;
        let t = host.th;
        let n = self.album_view.len() as i32;
        if n == 0 {
            self.draw_hint(host, c, font, "没有匹配的专辑");
            return;
        }
        c.set_clip(0,self.view_top(),W,self.view_bottom()-self.view_top());
        let first_row = (self.view_scroll() / GRID_PITCH).max(0);
        let mut y = self.list_top() + first_row*GRID_PITCH-self.scroll;
        let mut i = first_row * GRID_COLS;
        while y < self.view_bottom() && i < n {
            let mut col = 0;
            while col < GRID_COLS && i < n {
                let mut timer = self.probe.then(std::time::Instant::now);
                let mut finish = |us: &mut u64| {
                    if let Some(start) = timer.as_mut() {
                        let now = std::time::Instant::now();
                        *us += now.duration_since(*start).as_micros() as u64;
                        *start = now;
                    }
                };
                use std::fmt::Write as _;
                let index = self.album_view[i as usize];
                self.draw_key.clear();
                {
                    let g = &self.albums[index];
                    let _ = write!(&mut self.draw_key, "{GRID_COVER}\u{0}{}", g.key);
                }
                let x = GRID_M + col * (GRID_CELL_W + GRID_GAP) + (GRID_CELL_W - GRID_COVER) / 2;
                let known = self.art_contains(self.draw_key.as_str());
                Cache::CoverKeys.lookup(known);
                if !known && !self.covers.borrow().art_pending.contains(&super::art_key_hash(self.draw_key.as_str()))
                    && self.covers.borrow().art_inflight < super::ART_INFLIGHT {
                    let key = std::mem::take(&mut self.draw_key);
                    self.draw_sample.clear();
                    self.draw_sample.push_str(&self.albums[index].sample);
                    let path = std::mem::take(&mut self.draw_sample);
                    self.request_art(&key, &path, GRID_COVER);
                    self.draw_key = key;
                    self.draw_sample = path;
                }
                finish(&mut self.album_stages[0]);
                let cache = self.covers.clone();
                let cache = cache.borrow();
                let pixels = if let Some(px) = cache.art_px(self.draw_key.as_str()) {
                    px
                } else {
                    let ki = self.thumb_index(GRID_COVER);
                    &self.thumbs[ki].1
                };
                finish(&mut self.album_stages[1]);
                if self.album_spans {
                    c.blit_album(pixels, GRID_COVER, x, y);
                } else {
                    c.blit_scaled_rrect(pixels, GRID_COVER as usize, GRID_COVER as usize,
                        x, y, GRID_COVER, GRID_COVER, 18, 255);
                }
                finish(&mut self.album_stages[2]);
                {
                    let g = &self.albums[index];
                    font.ellipsize_into(&g.name, 24.0, GRID_COVER, &mut self.draw_name);
                    self.draw_sub.clear();
                    match g.extra.first() {
                        Some(a) => self.draw_sub.push_str(a),
                        None => { let _ = write!(&mut self.draw_sub, "{} 首", g.count); }
                    }
                }
                font.ellipsize_into(&self.draw_sub, 20.0, GRID_COVER, &mut self.draw_key);
                finish(&mut self.album_stages[3]);
                font.draw(c, x, y + GRID_COVER + 34, &self.draw_name, 24.0, t.text, 245);
                font.draw(c, x, y + GRID_COVER + 62, &self.draw_key, 20.0, t.text2, 225);
                finish(&mut self.album_stages[4]);
                i += 1;
                col += 1;
            }
            y += GRID_PITCH;
        }
        self.diag_art_us = self.album_stages[..3].iter().sum();
        self.diag_text_us = self.album_stages[3..].iter().sum();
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
        let album=self.tab==Tab::Albums;
        let n=if album{self.album_view.len()}else if circle{self.artist_view.len()}else{self.tree.rows.len()} as i32;
        if n==0{self.draw_hint(host,c,font,"暂无内容");return}
        let top=self.list_top();
        c.set_clip(0,self.view_top(),W,self.view_bottom()-self.view_top());
        let mut i=(self.view_scroll()/GROUP_H).max(0);
        let mut y=top+i*GROUP_H-self.scroll;
        while y<self.view_bottom() && i<n{
            use std::fmt::Write as _;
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
            let tx = art.x + 56 + 16;
            let name_w = r.x + r.w - 74 - tx;
            {
                let g=if album{&self.albums[self.album_view[i as usize]]}else if circle{&self.artists[self.artist_view[i as usize]]}else{&self.tree.rows[i as usize]};
                self.draw_sample.clear();
                self.draw_sample.push_str(&g.sample);
                font.ellipsize_into(&g.name, 25.0, name_w, &mut self.draw_name);
                self.draw_sub.clear();
                if album {
                    if let Some(s) = g.extra.first() {
                        let _ = write!(&mut self.draw_sub, "{} · {} 首", s, g.count);
                    } else {
                        let _ = write!(&mut self.draw_sub, "{} 首", g.count);
                    }
                } else {
                    let _ = write!(&mut self.draw_sub, "{} 首", g.count);
                }
            }
            font.ellipsize_into(&self.draw_sub, 21.0, 302, &mut self.draw_key);
            if circle {
                let sample = std::mem::take(&mut self.draw_sample);
                self.thumbnail(c,&sample,art.x-5,art.y-4,64,!album);
                self.draw_sample = sample;
            }else{
                symbol(c,"folder",art.x+26,art.y+28,rgb(255,96,32));
            }
            font.draw(c, tx, r.y + 38, &self.draw_name, 25.0, t.text, 245);
            font.draw(c, tx, r.y + 70, &self.draw_key, 21.0, t.text2, 225);
            symbol(c,"right",if self.tab==Tab::Artists{410}else{440},r.y+46,t.text3);
            if i + 1 < n {
                c.rect(r.x + 24, r.y + r.h - 1, r.w - 48, 1, blend_pixel(t.bg, t.rim, 12));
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
        let deck = self.browse.on_deck();
        let (bg, title, sub, title_px, sub_px) = match (deck, t.dark) {
            (true,true) => (0x171718,0xfaf9f7,0xa6a5a4,30.,25.),
            (true,false) => (0xedeae5,0x201f1e,0x686663,30.,25.),
            (false,_) => (if t.dark {rgb(33,34,37)} else {t.surf},t.text,t.text2,24.,20.),
        };
        c.rect(0,r.y,W,H-r.y,bg);
        c.rect(0,r.y,W,3,t.surf3);
        host.ensure_art_for_playback();
        if let Some(a)=host.art(){
            let n=crate::shell::ART_B as usize;
            c.blit_scaled_rrect(&a.big,n,n,18,r.y+14,62,62,10,255);
        }
        font.ellipsize_into(host.playback.title(),title_px,236,&mut self.draw_name);
        font.ellipsize_into(host.playback.subtitle(),sub_px,236,&mut self.draw_sub);
        if deck {
            crate::shell::apps::home::bold(font,c,95,r.y+39,&self.draw_name,title_px,title);
        } else {
            font.draw(c,95,r.y+40,&self.draw_name,title_px,title,255);
        }
        font.draw(c,95,r.y+68,&self.draw_sub,sub_px,sub,255);
        symbol(c,if host.playback.playing{"pause"}else{"play"},if deck {369} else {372},r.y+45,title);
        symbol(c,"next",438,r.y+45,title);
    }

    /// 右侧滚动条：滑块长度按「可见高度 / 内容总高」算，橡皮筋越界时
    /// 位置钳在两端，不会画到列表外面。
    pub(super) fn draw_scrollbar(&self, host: &Shell, c: &mut Canvas) {
        let max = self.max_scroll();
        if max <= 0 {
            return;
        }
        let t: Theme = host.th;
        let view = self.view_bottom()-self.view_top();
        let track_h = view - 16;
        let knob_h = (track_h * view / (view + max)).max(48);
        let s = self.scroll.clamp(0, max);
        let y = self.view_top() + 8 + (track_h - knob_h) * s / max;
        let knob = if t.dark { t.surf3 } else { rgb(176, 178, 186) };
        c.rrect(W - 8, y, 3, knob_h, 2, knob);
    }

    /// 右侧字母索引：显示当前排序下的分组字母，点一下跳到该组第一条。
    pub(super) fn draw_index(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        // 详情页顶部有大封面占位，行位置和索引位置对不上，且列表本来就短。
        if !self.index_shown() {
            return;
        }
        let t = host.th;
        let r=self.index_rect();
        let held=match self.pressed{Some((super::LibHit::Index(ch),_,_))=>Some(ch),_=>None};
        let pos=(self.view_scroll().max(0)/self.index_row())as usize;
        let sections=self.index_sections();
        let n=sections.len()as i32;
        let cur=held.or_else(||sections.iter().rev().find(|s|s.1<=pos).map(|s|s.0)).unwrap_or('#');
        let orange=if t.dark{rgb(255,105,45)}else{rgb(188,55,13)};
        let cell=r.h/n.max(1);
        let base=f32::from(self.index_size());
        if held.is_some(){c.rrect_alpha(r.x+1,r.y-3,43,r.h+6,13,t.text,15);}
        for (i,(ch,_)) in sections.iter().enumerate(){
            let y=r.y+((2*i as i32+1)*r.h)/(2*n);
            let on=*ch==cur;
            let ink=if held.is_some()&&on{c.rrect(r.x+6,y-cell/2,32,cell.max(12),6,orange);t.bg}
              else if on||held.is_some(){orange}else{t.text2};
            // 滚动时每帧都会画索引；单字用栈缓冲编码，避免 27 次堆分配
            // （低优先级工作线程持有分配器锁时，界面线程的 malloc 会被拖住）。
            let mut one=[0u8;4];
            font.draw_center(c,r.x-2,W-2,y+(base as i32+1)/3,ch.encode_utf8(&mut one),base,ink,255);
        }
        if let Some(ch)=held{
           let Some(i)=self.index_target(ch)else{return};
           let name=if self.tab==Tab::Artists{
             self.artist_view.get(i).and_then(|&j|self.artists.get(j)).map(|g|g.name.clone())
           }else{
             self.songs.get(i).and_then(|&j|host.tracks.get(j)).map(|tr|match self.sort{
               2=>super::group::artist_of(tr).to_string(),3=>super::group::album_of(tr),_=>tr.title.clone()})
           }.unwrap_or_default();
           let large=name.chars().next().unwrap_or(ch).to_string();
           let caption=font.ellipsize(&format!("{} · {}",ch,name),22.,156);
           let width=(font.width(&caption,22.)+30).clamp(124,190);
           let x=24;let y=(self.view_top()+self.view_bottom())/2-69;
           c.rrect_alpha(x,y+5,width,138,24,0,42);
           c.rrect_alpha(x,y,width,138,24,rgb(39,40,45),242);
           font.draw_center(c,x,x+width,y+82,&large,72.,rgb(255,255,255),255);
           font.draw_center(c,x,x+width,y+117,&caption,22.,rgb(228,228,230),255);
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
