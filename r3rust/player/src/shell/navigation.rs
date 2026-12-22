//! Page and modal transitions, including interrupted animations.

use super::*;

impl Shell {
    pub(super) fn cancel_app_touch(&mut self) {
        self.with_live_app(self.route, |app, _host| app.touch_cancel());
    }

    // ---- 几何 ------------------------------------------------------------

    /// APP 在桌面上的出发/落点矩形：优先用桌面当前的实际格子（布局可以
    /// 被拖动改过），桌面以外的页面由 APP 自己用 `App::origin` 声明。
    pub(super) fn app_origin(&mut self, route: Route) -> Rect {
        if let Some(Some(r)) = self.with_app(Route::Home, |app, _host| app.home_slot(route)) {
            return r;
        }
        self.with_live_app(route, |app, _host| app.origin())
            .unwrap_or(Rect {
                x: 272,
                y: 528,
                w: 112,
                h: 112,
            })
    }

    /// APP 图标所在的桌面页（目前只有一页）。
    pub(super) fn app_page(_route: Route) -> i32 {
        0
    }

    pub(super) fn sheet_rect(&self) -> Rect {
        let y = if self.sheet_bottom {
            pixels(1024 - self.sheet_p, H)
        } else {
            pixels(self.sheet_p, SHEET_H) - SHEET_H
        };
        Rect {
            x: 0,
            y,
            w: W,
            h: SHEET_H,
        }
    }

    pub(super) fn move_sheet(&mut self, start: i32, dy: i32) {
        self.sheet_p = if self.sheet_bottom {
            follow(start, -dy, H)
        } else {
            follow(start, dy, SHEET_H)
        };
    }

    pub(super) fn set_sheet_slider(&mut self, vol: bool, r: Rect, x: i32) {
        let v = ((x - r.x) * 100 / r.w).clamp(0, 100);
        if vol {
            self.set_vol(v)
        } else {
            self.set_bright(v.max(5))
        }
    }

    // ---- 动画 ------------------------------------------------------------

    pub(super) fn start_surface_open(&mut self, route: Route, now: u64) {
        self.return_window();
        let rect = self.app_origin(route);
        // 归档的那一帧就是用户最后看到的页面：可以直接开始转场，不用渲染快照。
        let ready = self.last_frame_for(route).is_some() || self.activate_snapshot(route);
        if ready {
            self.prefetch = None;
        } else {
            // 先显示一帧桌面/图标，翻转后再渲染目标页面，然后才启动弹簧。
            // 这样第一帧动画中间不会卡 50-70ms 的快照渲染。
            self.prefetch = Some(route);
        }
        self.surface = Some(Surface {
            route,
            rect,
            p: 0,
            anim: if ready {
                Some(Spring::new(0, 1024, 0, now))
            } else {
                None
            },
        });
    }

    fn start_surface_close(&mut self, rect: Rect, now: u64) {
        let route = self.route;
        if self.snap_route != Some(route) {
            self.snap_route = None;
        }
        self.surface = Some(Surface {
            route,
            rect,
            p: 1024,
            anim: Some(Spring::new(1024, 0, -1024, now)),
        });
    }

    pub(super) fn open_modal(&mut self, now: u64) {
        self.settle_player(1024, 0, now);
    }

    pub(super) fn settle_player(&mut self, target: i32, speed: i32, now: u64) {
        if target == 1024 {
            self.player_link = None;
            if self.route != Route::NowPlaying {
                self.modal_from = self.route;
                self.record_current(true);
            }
        }
        let duration = if speed == 0 && (target - self.modal_p).abs() == 1024 {
            MODAL_MS
        } else {
            112 + (target - self.modal_p).unsigned_abs() as u64 * 148 / 1024
        };
        self.modal_anim = Some(Release::timed(
            self.modal_p,
            target,
            speed * 1024 / H,
            now,
            duration,
        ));
    }

    pub(super) fn close_modal(&mut self, now: u64) {
        self.settle_player(0, 0, now);
    }

    pub(super) fn finish_modal(&mut self, target: i32) {
        self.modal_anim = None;
        self.shared_track = None;
        self.modal_p = target;
        self.route = if target == 1024 {
            Route::NowPlaying
        } else {
            self.modal_from
        };
        // Register the player even if the user collapses it before ever
        // opening Recents. Returning promotes the underlying app in turn.
        self.record_current(true);
    }

    pub(super) fn open_sheet(&mut self, now: u64) {
        self.sheet_anim = Some(Release::panel(self.sheet_p, 1024, 0, now));
    }

    #[cfg(test)]
    pub(super) fn close_sheet(&mut self, now: u64) {
        self.sheet_anim = Some(Release::panel(self.sheet_p, 0, 0, now));
    }

    /// 回到桌面：当前页面缩回它的图标（播放器缩回桌面小组件的位置）。
    pub fn go_home(&mut self, now: u64) {
        self.cancel_app_touch();
        self.sheet_anim = None;
        self.sheet_p = 0;
        self.modal_anim = None;
        if self.route == Route::Home {
            return;
        }
        let route = self.route;
        self.record_current(true);
        self.player_link = None;
        if route == Route::NowPlaying {
            self.modal_p = 0;
        }
        self.home_page = Shell::app_page(route);
        self.page_off = -self.home_page * W;
        let rect = self.app_origin(route);
        self.start_surface_close(rect, now);
    }

    /// 推进各 APP 自己的动画（列表惯性、回顶补间）。
    fn tick_apps(&mut self, now: u64) {
        self.with_app(self.route, |app, host| app.tick(host, now));
    }

    // A release has already chosen its destination. Both the final frame
    // and a new contact must commit that decision exactly once.
    pub(super) fn finish_surface(&mut self, route: Route, opened: bool) {
        self.surface = None;
        self.prefetch = None;
        self.return_window();
        if opened {
            self.route = route;
            self.home_page = Self::app_page(route);
            self.page_off = -self.home_page * W;
            if route == Route::NowPlaying {
                self.modal_p = 1024;
            }
        } else {
            self.route = Route::Home;
            if route == Route::NowPlaying {
                self.modal_p = 0;
            }
        }
    }

    pub(super) fn finish_detail(&mut self, to: i32) {
        self.detail = None;
        if to == W {
            self.with_app(self.route, |app, h| app.back(h));
            self.parent_frame = None;
        }
    }

    pub(super) fn tick_anims(&mut self, now: u64) {
        // HUD 内容静止，截止时请求一次绘制来擦除。
        if let Some((_, until)) = self.hud {
            if now >= until {
                self.hud = None;
            }
        }
        if let Some(t) = self.page_anim {
            if t.done(now) {
                self.page_off = t.to;
                self.home_page = (-t.to / W).clamp(0, 1);
                self.page_anim = None;
            } else {
                self.page_off = t.value(now);
            }
        }
        if self.detail.as_ref().is_some_and(|d| d.route != self.route) {
            self.detail = None;
        }
        if let Some(t) = self.detail.as_ref().and_then(|d| d.release) {
            if t.done(now) {
                self.finish_detail(t.to);
            } else if let Some(d) = self.detail.as_mut() {
                d.dx = t.value(now);
            }
        }
        self.tick_switcher(now);
        if !self.switcher.active() {
            self.tick_apps(now);
        }
        self.input.tick(now);
        if let Some(t) = self.modal_anim {
            if t.done(now) {
                self.cancel_app_touch();
                self.finish_modal(t.to);
            } else {
                self.modal_p = t.value(now);
            }
        }
        if let Some(t) = self.sheet_anim {
            if t.done(now) {
                self.sheet_p = t.to;
                // A bottom-corner panel must still close towards its origin.
                if t.to == 0 {
                    self.sheet_bottom = false;
                }
                self.sheet_anim = None;
            } else {
                self.sheet_p = t.value(now);
            }
        }
        if let Some(t) = self.lock_anim {
            if t.done(now) {
                self.lock = t.to;
                self.lock_anim = None;
            } else {
                self.lock = t.value(now);
            }
        }
        if let Some(mut s) = self.surface {
            if let Some(mut a) = s.anim {
                s.p = a.advance(now);
                if a.done() {
                    self.finish_surface(s.route, a.target() >= 1024);
                } else {
                    s.anim = Some(a);
                    self.surface = Some(s);
                }
            }
            self.settle_stalled_surface(now);
        }
        if self.window_loan.is_some() && self.surface.is_none() && !self.switcher.active() {
            self.return_window();
        }
    }

    /// 没有后续输入时也要结束丢失抬起事件或快照超时留下的静止转场。
    fn settle_stalled_surface(&mut self, now: u64) {
        let idle = now.saturating_sub(self.last_input);
        if self.drag != Drag::None && idle > 1200 {
            // 系统弄丢了 touch-up（或手指离开了面板）。
            self.cancel_touch();
        }
        let Some(mut s) = self.surface else { return };
        if s.anim.is_some() || self.drag != Drag::None {
            return;
        }
        if self.prefetch.is_some() {
            if idle > 700 {
                // 快照一直没来：直接提交启动、画实时页面，而不是空等一层空白。
                self.prefetch = None;
                self.route = s.route;
                if s.route == Route::NowPlaying {
                    self.modal_p = 1024;
                }
                self.surface = None;
            }
            return;
        }
        let target = if s.p < 512 { 0 } else { 1024 };
        s.anim = Some(Spring::new(s.p, target, 0, now));
        self.surface = Some(s);
    }
}
