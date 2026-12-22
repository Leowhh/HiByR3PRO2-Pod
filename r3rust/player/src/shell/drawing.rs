//! Compose the visible frame and system overlays.

use super::*;

impl Shell {
    // ---- drawing orchestration ------------------------------------------

    /// 画一个 APP 的整页（由 APP 自己画，宿主不关心页面内容）。
    pub(super) fn draw_app(&mut self, route: Route, c: &mut Canvas, font: &mut Text, now: u64) {
        self.with_app(route, |app, host| app.draw(host, c, font, now));
    }

    pub fn draw(&mut self, c: &mut Canvas, font: &mut Text, now: u64) {
        self.draw_frame(c, font, now, None);
    }

    pub(crate) fn draw_frame(
        &mut self,
        c: &mut Canvas,
        font: &mut Text,
        now: u64,
        mut target: Option<(usize, &mut seek_pages::SeekPages)>,
    ) {
        self.draw_serial = self.draw_serial.wrapping_add(1);
        self.diag_capture_us = 0;
        self.now = now;
        self.poll_playback();
        if self.opening_library() {
            self.with_live_app(Route::Library, |app, host| app.prepare_launch(host, font));
        }
        self.tick_anims(now);
        if self.modal_p == 0 || self.modal_p == 1024 {
            self.shared_track = None;
            if !self.shared_label.is_empty() {
                self.shared_label = Vec::new();
            }
        } else if self.shared_track.is_none() {
            self.shared_track = Some(
                self.mini_source_visible()
                    && self
                        .apps
                        .iter()
                        .flatten()
                        .filter(|a| a.id() == Route::NowPlaying)
                        .all(|a| a.can_morph()),
            );
        }
        if self.route == Route::NowPlaying
            && self.modal_p == 0
            && self.surface.is_none()
            && self.modal_anim.is_none()
            && !matches!(self.drag, Drag::Modal { .. })
        {
            self.modal_p = 1024;
        }
        if let Some(start) = self.saver_since {
            if self.power.is_none() && self.lock == 0 {
                self.draw_saver(c, font, now.saturating_sub(start));
                return;
            }
            self.saver_since = None;
        }
        if let Some((page, damage)) = target.as_mut() {
            if damage.try_paint(*page, self, c, font) {
                return;
            }
        }
        let mut sheet_base = false;
        let fully_locked = self.lock >= 1024 && self.lock_anim.is_none();
        let t_base = std::time::Instant::now();
        if fully_locked {
            // 锁屏底下不用画
        } else if self.switcher.active() {
            self.draw_switcher(c, font);
        } else if let Some(mut d) = self.detail.take() {
            if d.frame.is_empty() {
                d.frame = vec![0; (W * H) as usize];
                self.draw_snapshot_into(d.route, font, &mut d.frame);
                if d.route == Route::Clock && !self.linked(d.route) {
                    let mut buf = vec![self.th.bg; (W * H) as usize];
                    let mut layer = Canvas::new(&mut buf, W as usize, W, H);
                    let n = self
                        .with_app(d.route, |a, h| {
                            a.draw_parent(h, &mut layer, font, now);
                            a.depth()
                        })
                        .unwrap_or(0);
                    self.parent_frame = Some((d.route, n, buf));
                }
            }
            let depth = self.with_app(d.route, |app, _| app.depth()).unwrap_or(0);
            let previous = if depth == 1 && self.linked(d.route) {
                self.last_frame_for(Route::NowPlaying)
            } else {
                self.parent_frame
                    .as_ref()
                    .filter(|(r, n, _)| *r == d.route && *n == depth)
                    .map(|(_, _, buf)| buf)
            };
            detail_pixels(c, previous.map(Vec::as_slice), &d.frame, d.dx, self.th.bg);
            self.detail = Some(d);
        } else if let Some(s) = self.surface {
            self.ensure_backdrop(font);
            self.draw_surface(c, font, s);
        } else {
            // 播放器抽屉底下画它被拉起时的那一页；抽屉全开时底下不用画。
            if self.modal_p < 1024 {
                let under = if self.route == Route::NowPlaying {
                    self.modal_from
                } else {
                    self.route
                };
                // Only compose the visible rows of the frozen underlay. The
                // drawer covers everything below its 44px rounded lip.
                let visible = (self.player_top() + 44).clamp(0, H);
                let covered = self.modal_anim.is_some()
                    || self.modal_p > 0
                    || self.sheet_anim.is_some()
                    || self.sheet_p > 0;
                let base = if under == Route::Home {
                    self.home_snap.as_ref()
                } else {
                    self.last_frame_for(under)
                };
                // 只有被锁屏、抽屉或控制中心遮住的底层才能复用静帧。
                // 桌面图层被回收或正在补字时，前台应用仍须响应输入并实时绘制。
                // 桌面本身也要回到 draw，才能重建图层或走低内存实时绘制。
                if let Some(buf) = base.filter(|_| covered || self.lock > 0) {
                    if self.sheet_p > 0
                        && self.modal_p == 0
                        && self.lock == 0
                        && buf.len() == (W * H) as usize
                    {
                        // Fuse both background passes before writing the device page.
                        self.paint_sheet_base(c, buf, under != Route::Home);
                        sheet_base = true;
                    } else {
                        c.blit_rows(buf, W as usize, 0, visible);
                        if under != Route::Home {
                            Self::clear_frozen_chrome(c, buf, 0, 0);
                        }
                    }
                } else {
                    self.draw_app(under, c, font, now);
                }
            }
            if self.modal_p > 0 {
                self.draw_modal(c, font, now);
            }
        }
        let base_us = t_base.elapsed().as_micros();
        if self.diag_prof && base_us > 16_000 {
            eprintln!(
                "prof base route={:?} lock={} base={}us deck={} snap={} modal={} sheet={} detail={}",
                self.route, self.lock, base_us, self.home_deck_ready(),
                self.home_snap.is_some(), self.modal_p, self.sheet_p, self.detail.is_some()
            );
        }
        if self.sheet_p > 0 && self.lock == 0 {
            let strip = target.and_then(|(page, damage)| damage.slider_strip(page));
            self.draw_sheet_overlay(c, font, strip, sheet_base);
        }
        if let Some((kind, until)) = self.hud {
            if now < until {
                self.draw_hud(c, font, kind, now);
            }
        }
        // 播放错误提示：压在页面底部，不影响任何交互区域。
        if let Some((text, t0)) = self.toast.clone() {
            if t0.elapsed().as_millis() >= 2_400 {
                self.toast = None;
            } else {
                self.draw_toast(c, font, &text);
            }
        }
        if self.input.active() {
            let th = self.th;
            self.input.draw(&th, c, font);
        }
        if self.lock > 0 {
            let dy = -pixels(1024 - self.lock, H);
            let t_lock = std::time::Instant::now();
            self.draw_lock(c, font, dy);
            if self.diag_prof {
                let lock_us = t_lock.elapsed().as_micros();
                if base_us + lock_us > 16_000 {
                    eprintln!(
                        "prof slow route={:?} lock={} base={}us lockdraw={}us home_snap={}",
                        self.route,
                        self.lock,
                        base_us,
                        lock_us,
                        self.home_snap.is_some()
                    );
                }
            }
        } else if self.sheet_p == 0 {
            self.draw_status_bar(c, font);
        }
        if self.sheet_p == 0
            && self.lock == 0
            && self.switcher.fixed_grip()
            && self.surface.is_none()
        {
            self.draw_home_indicator(c);
        }
        // 关机页盖在所有东西之上。
        if let Some(pos) = self.power {
            self.draw_power(c, font, pos);
        }
    }

    pub(super) fn draw_home_indicator(&self, c: &mut Canvas) {
        let photo = self.lock > 0 || self.on_wallpaper();
        c.rrect_alpha(
            (W - PILL_W) / 2,
            HOME_PILL_Y - 3,
            PILL_W,
            PILL_H,
            3,
            if photo {
                crate::canvas::WHITE
            } else {
                self.th.text
            },
            if photo { 210 } else { 150 },
        );
    }

    /// 滑动关机页：暗底 + 一条带圆钮的滑轨。
    fn draw_power(&self, c: &mut Canvas, font: &mut Text, pos: i32) {
        let th = self.th;
        c.dim(170);
        let tx = (W - POW_W) / 2;
        c.rrect(tx, POW_Y, POW_W, POW_H, POW_H / 2, th.surf3);
        // 提示文字（滑钮遮住左侧也无所谓，iOS 也这样）。
        font.draw_center(
            c,
            tx + 40,
            tx + POW_W - 24,
            POW_Y + 46,
            "滑动来关机",
            24.0,
            th.text2,
            210,
        );
        let travel = POW_W - POW_KNOB - 8;
        let kx = tx + 4 + pixels(pos, travel);
        c.rrect(kx, POW_Y + 4, POW_KNOB, POW_KNOB, POW_KNOB / 2, th.text);
    }
}
