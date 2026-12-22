//! Touch arbitration across foreground apps, overlays and the switcher.

use super::*;

impl Shell {
    // ---- input -----------------------------------------------------------

    /// 该 APP 是否使用标准页头（返回键交给宿主处理）。
    fn app_host_back(&self, route: Route) -> bool {
        self.apps
            .iter()
            .flatten()
            .any(|a| a.id() == route && a.host_back() && (a.depth() > 0 || self.linked(route)))
    }

    fn app_touch_down(&mut self, route: Route, x: i32, y: i32, now: u64) -> bool {
        let route = route;
        self.with_app(route, |app, host| app.touch_down(host, x, y, now))
            .unwrap_or(false)
    }

    fn app_drag_begin(&mut self, y0: i32, y: i32, now: u64) -> bool {
        let route = self.route;
        self.with_app(route, |app, host| app.drag_begin(host, y0, y, now))
            .unwrap_or(false)
    }

    fn app_status_tap(&mut self, now: u64) -> bool {
        let route = self.route;
        self.with_app(route, |app, host| app.status_tap(host, now))
            .unwrap_or(false)
    }

    /// 系统边缘手势：从左边缘右滑 = 返回，从底边上滑 = 回桌面。触摸已经在
    /// APP 手里时同样生效（先让 APP 取消按压）。返回 true = 触摸归宿主。
    fn edge_intent(&mut self, x: i32, y: i32) -> bool {
        let dx = x - self.tx0;
        let dy = y - self.ty0;
        let edge = self.edge;
        let home = self.surface.map_or(self.route, |s| s.route) == Route::Home;
        let take = match edge {
            Edge::Left => dx > 14 && dx > dy.abs() + 6,
            Edge::Bottom => dy < -12 || (!home && dx.abs() > 14),
            Edge::None => false,
        };
        if !take {
            // Once a perpendicular scroll wins, a later diagonal must not steal it.
            if self.gesture_window
                && match edge {
                    Edge::Left => dy.abs() > 6 && dy.abs() > dx.abs(),
                    Edge::Bottom => home && dx.abs() > 6 && dx.abs() > dy.abs(),
                    Edge::None => false,
                }
            {
                self.edge = Edge::None;
            }
            return false;
        }
        // 左边缘右滑：APP 有二级页面时优先由它做页内返回。
        if edge == Edge::Left {
            let route = self.route;
            let x0 = self.tx0;
            let taken = self
                .with_app(route, |app, host| app.back_begin(host, x0))
                .unwrap_or(false);
            if taken {
                self.edge = Edge::None;
                self.pressed = None;
                if route == Route::Settings
                    && !(self.linked(route) && self.with_app(route, |a, _| a.depth()) == Some(1))
                {
                    self.drag = Drag::App;
                } else {
                    self.cancel_app_touch();
                    // At the edge the last settled image predates press feedback
                    // by a few frames. Never reuse a parent or a stale stack.
                    let mut frame = Vec::new();
                    if route == Route::Library
                        && self.last_library_capture.is_some_and(|(serial, n)| {
                            self.draw_serial.wrapping_sub(serial) <= 6
                                && n > 0
                                && self.with_app(route, |app, _| app.depth()) == Some(n)
                        })
                    {
                        if let Some(src) = self.last_frame_for(route) {
                            frame = src.clone();
                            let x = (W - PILL_W) / 2;
                            let y = HOME_PILL_Y - 3;
                            let i = ((y - 1) * W + x) as usize;
                            for row in y..y + PILL_H {
                                frame.copy_within(i..i + PILL_W as usize, (row * W + x) as usize);
                            }
                        }
                    }
                    self.detail = Some(DetailSlide {
                        route,
                        dx: 0,
                        release: None,
                        frame,
                    });
                    self.drag = Drag::Detail { x0 };
                }
                return true;
            }
        }
        if edge == Edge::Left {
            // 首屏没有上级，后续触摸仍交给当前应用。
            self.edge = Edge::None;
            return false;
        }
        let opening = self.surface.take();
        if let Some(s) = opening {
            self.route = s.route;
        }
        self.start_pull(opening);
        true
    }

    /// Handle DOWN immediately, including velocity reset and held-touch timers.
    /// Skipping a redundant blocking pan here leaves evdev available for MOVE.
    /// Never suppress a repaint already requested by another event.
    pub(crate) fn contact_down(&mut self, x: i32, y: i32, now: u64) -> bool {
        let deferred = self.route == Route::Home
            && self.drag == Drag::None
            && self.hud.is_none()
            && self.power.is_none()
            && self.lock == 0
            && self.modal_p == 0
            && self.sheet_p == 0
            && self.surface.is_none()
            && self.detail.is_none()
            && !self.input.active()
            && self
                .apps
                .iter()
                .flatten()
                .any(|a| a.id() == Route::Home && a.delayed_press());
        self.down(x, y, now);
        // Recheck after DOWN. Re-grabbing the painted page stops the
        // animation immediately. Independent redraw requests still win.
        !deferred || self.drag != Drag::App || self.frame_due(now)
    }

    pub fn down(&mut self, x: i32, y: i32, now: u64) {
        // A fresh contact supersedes a missing UP. A quiet held finger
        // alone is not evidence of a lost contact.
        if self.drag != Drag::None {
            self.cancel_touch();
        }
        self.now = now;
        self.last_input = now;
        self.hud = None;
        self.gvx = 0;
        self.gvy = 0;
        self.gx = x;
        self.gy = y;
        self.gt = now;
        self.touch_velocity.reset(x, y, now);
        self.edge = Edge::None;
        self.tx0 = x;
        self.ty0 = y;
        self.t_down = now;
        // 关机页是最高优先级的模态层：只有滑块接触摸，点空白处取消。
        if self.power.is_some() {
            let tx = (W - POW_W) / 2;
            let in_slot = x >= tx && x <= tx + POW_W && y >= POW_Y && y <= POW_Y + POW_H;
            if in_slot {
                self.power_drag = x <= tx + 4 + POW_KNOB;
            } else {
                self.power = None;
            }
            return;
        }
        // Only a committed unlock exposes a tappable destination. A drag
        // on the part still covered by the lock screen continues to own it.
        if self.lock_anim.is_some_and(|t| t.to == 0) && y >= pixels(self.lock, H) {
            self.lock_anim = None;
            self.lock = 0;
        }
        if self.lock > 0 || self.lock_anim.is_some() {
            self.lock_anim = None;
            self.drag = Drag::Unlock {
                y0: y,
                p0: self.lock,
                moved: false,
            };
            return;
        }
        // 输入浮层是模态的：它在的时候所有触摸都归它，APP 与系统手势都不响应。
        if self.input.active() {
            self.input.down(x, y, now);
            self.drag = Drag::None;
            return;
        }
        if let Some(t) = self.sheet_anim.take() {
            if t.to == 0 && !self.sheet_rect().contains(x, y) {
                self.sheet_p = 0;
                self.sheet_bottom = false;
            } else {
                self.drag = Drag::SheetClose {
                    y0: y,
                    p0: self.sheet_p,
                };
                return;
            }
        }
        if self.sheet_p > 0 {
            let sr = self.sheet_rect();
            if sr.contains(x, y) && self.sheet_hit(x, y, now, true) {
                return; // 面板里的某个控件接了触摸
            }
            // 其余位置（面板内外都一样）拖动面板：往上推收起。
            self.drag = Drag::SheetClose {
                y0: y,
                p0: self.sheet_p,
            };
            return;
        }
        if let Some(t) = self.detail.as_ref().and_then(|d| d.release) {
            // The exposed seam can be caught in either direction. Outside
            // the seam, let the new tap reach the committed destination.
            if !self.detail.as_ref().is_some_and(|d| (x - d.dx).abs() <= 36) {
                self.finish_detail(t.to);
            }
        }
        if let Some(d) = &mut self.detail {
            d.release = None;
            self.drag = Drag::Detail { x0: x - d.dx };
            return;
        }
        if self.switch_down(x, y) {
            return;
        }
        if let Some(s) = self.surface {
            if y >= H - 44 && s.p > 0 && s.anim.is_some() {
                self.edge = Edge::Bottom;
                self.drag = Drag::Pending;
                return;
            }
            // Do not discard a second DOWN while waiting for a cold launch
            // frame. A tap on the exposed desktop can still pick another icon.
            let opening = s.anim.map_or(true, |a| a.target() == 1024);
            let on_window = if s.p == 0 { s.rect } else { s.window() }.contains(x, y);
            self.finish_surface(s.route, opening && on_window);
        }
        if let Some(t) = self.modal_anim.take() {
            // Keep the handle draggable, dispatch other contacts to the
            // page selected on release instead of spending them on the sheet.
            if self.player_can_collapse() && (y - self.player_top()).abs() <= STATUS_H {
                self.route = Route::NowPlaying;
                self.modal_p = self.modal_p.clamp(0, 1024);
                self.begin_player_drag(y, now);
                return;
            }
            self.finish_modal(t.to);
        }
        // 从状态栏开始的拖动会把快捷面板拉下来。
        if y < STATUS_H || (self.prefs.get("corners") == 1 && y >= H - 44 && (x < 80 || x > 400)) {
            self.drag = Drag::Pending;
            return;
        }
        // 边缘手势不抢触摸，只等方向意图：从边缘附近开始的纵向滚动仍然是
        // 滚动。非 Home 路由一律记下 watcher —— 即使接下来由 APP 接管触摸，
        // “右滑返回 / 上滑回桌面”也始终是系统手势。
        if y >= H - 44
            && (self.route != Route::Home
                || self
                    .apps
                    .iter()
                    .flatten()
                    .any(|a| a.id() == Route::Home && a.desktop_gesture()))
        {
            self.edge = Edge::Bottom;
            if y >= H - 24 && (x - W / 2).abs() <= 74 {
                self.drag = Drag::Pending;
                return;
            }
        } else if self.route != Route::Home && x < 44 {
            self.edge = Edge::Left;
        }
        // 音乐库的分段控件与宿主返回热区重叠，必须先让它接收头部触摸；
        // 其他 APP（尤其设置页）的 touch_down 会把空白头部也当作滚动区域
        // 返回 true，不能整体提前，否则左上返回箭头会失效。
        let library_priority = self.route == Route::Library;
        if library_priority && self.app_touch_down(self.route, x, y, now) {
            self.drag = Drag::App;
            return;
        }
        // 宿主自己的返回键：使用标准页头的 APP 左上角那个箭头。
        if self.route != Route::Home
            && y < (if matches!(self.route, Route::Settings | Route::Library | Route::Clock) {
                118
            } else {
                176
            })
            && x < 100
            && self.app_host_back(self.route)
        {
            self.pressed = Some((
                IconId::Back,
                Rect {
                    x: 0,
                    y: 42,
                    w: 104,
                    h: 142,
                },
                now,
            ));
            self.drag = Drag::Pending;
            return;
        }
        // 返回键未接管时，仍要把 Down 交给 APP（Home 图标、播放键、列表等）。
        let app_down = self.app_touch_down(self.route, x, y, now);
        if app_down {
            self.drag = Drag::App;
        } else {
            self.drag = Drag::Pending;
        }
    }

    pub fn mv(&mut self, x: i32, y: i32, now: u64) {
        self.now = now;
        self.last_input = now;
        if self.power.is_some() {
            if self.power_drag {
                self.power = Some(follow(0, x - self.tx0, POW_W - POW_KNOB - 8));
            }
            return;
        }
        if self.input.active() {
            self.input.mv(x, y);
            return;
        }
        let dt = now.saturating_sub(self.gt);
        if self.gesture_window {
            (self.gvx, self.gvy) = self.touch_velocity.sample(x, y, now);
            self.gx = x;
            self.gy = y;
            self.gt = now;
        } else if dt >= 8 {
            let ivx = ((x - self.gx) * 16 / dt as i32).clamp(-192, 192);
            let ivy = ((y - self.gy) * 16 / dt as i32).clamp(-192, 192);
            self.gvx = (self.gvx * 2 + ivx) / 3;
            self.gvy = (self.gvy * 2 + ivy) / 3;
            self.gx = x;
            self.gy = y;
            self.gt = now;
        }
        // 系统边缘手势优先级最高：不管触摸此刻在宿主还是 APP 手里，
        // 一旦表现出“右滑 / 上滑”的意图就由宿主接管。
        if matches!(self.drag, Drag::Pending | Drag::App) {
            self.edge_intent(x, y);
        }
        let dx = x - self.tx0;
        let dy = y - self.ty0;
        if self.drag == Drag::Pending && self.edge != Edge::Bottom {
            let from_bottom = self.prefs.get("corners") == 1
                && self.ty0 >= H - 44
                && (self.tx0 < 80 || self.tx0 > 400);
            if (self.ty0 < STATUS_H && dy > 6) || (from_bottom && dy < -6) {
                self.sheet_bottom = from_bottom;
                self.drag = Drag::SheetOpen { y0: self.ty0 };
            } else if dy.abs() > 10 && dy.abs() > dx.abs() && self.app_drag_begin(self.ty0, y, now)
            {
                self.drag = Drag::App;
            } else if self.route == Route::NowPlaying
                && self.player_can_collapse()
                && dy > 8
                && dy > dx.abs()
            {
                self.drag = Drag::Modal {
                    y0: self.ty0,
                    p0: self.modal_p,
                    moved: true,
                };
            } else if dx.abs() > 36 || dy.abs() > 42 {
                self.drag = Drag::None;
                self.pressed = None;
            }
        }
        // Apply the sample that won arbitration, including an app-to-modal
        // handoff on this very same MOVE.
        if self.drag == Drag::App {
            self.with_app(self.route, |app, host| app.touch_move(host, x, y, now));
        }
        match self.drag {
            Drag::Window => self.switch_move(dx, dy, now),
            Drag::Detail { x0 } => {
                if let Some(d) = &mut self.detail {
                    d.dx = (x - x0).clamp(0, W)
                }
            }
            Drag::SheetOpen { y0 } => self.move_sheet(0, y - y0),
            Drag::SheetClose { y0, p0 } => self.move_sheet(p0, y - y0),
            Drag::Modal { y0, p0, .. } => self.modal_p = follow(p0, y0 - y, H),
            Drag::Unlock { y0, p0, moved } => {
                self.lock = follow(p0, y - y0, H);
                if !moved && (dy.abs() >= 12 || dx.abs() >= 12) {
                    self.drag = Drag::Unlock {
                        y0,
                        p0,
                        moved: true,
                    };
                }
            }
            Drag::Chip {
                id: IconId::Quick(10),
                ..
            } => self.wheel_move(x, y),
            Drag::Slide { active: false, .. } | Drag::Chip { .. }
                if dy.abs() > 7 && dy.abs() > dx.abs() =>
            {
                self.drag = Drag::SheetClose {
                    y0: self.ty0,
                    p0: self.sheet_p,
                };
                self.move_sheet(self.sheet_p, dy);
            }
            Drag::Slide { vol, rect, active } if active || dx.abs() > 7 => {
                self.drag = Drag::Slide {
                    vol,
                    rect,
                    active: true,
                };
                self.set_sheet_slider(vol, rect, x);
            }
            Drag::Chip { .. } if dx.abs() > 16 => self.drag = Drag::None,
            _ => {}
        }
    }

    pub fn up(&mut self, x: i32, y: i32, now: u64) {
        self.now = now;
        self.last_input = now;
        if let Some(pos) = self.power {
            self.power_drag = false;
            if pos >= 800 {
                // 滑到底：真正断电。进程会随系统一起结束。
                self.power = None;
                power_off();
            } else {
                // 没滑到底：回弹。
                self.power = Some(0);
            }
            return;
        }
        if self.input.active() {
            self.drag = Drag::None;
            if let Some(out) = self.input.release(x, y, now) {
                self.finish_input(out);
            }
            return;
        }
        if self.gesture_window && (x, y) != (self.gx, self.gy) && self.drag != Drag::None {
            self.mv(x, y, now);
        }
        if self.gesture_window {
            // UP 自身也携带时间和最终坐标；即使与最后 MOVE 同批，也不能
            // 沿用处理 MOVE 之前的旧速度。
            (self.gvx, self.gvy) = self.touch_velocity.sample(x, y, now);
            self.gt = now;
        } else if now.saturating_sub(self.gt) > 90 {
            // 旧指数平滑路径保留原有的停顿清零语义。
            self.gvx = 0;
            self.gvy = 0;
        }
        let gvx = self.gvx;
        let gvy = self.gvy;
        let drag = self.drag;
        let pending = drag == Drag::Pending;
        // 只有从头到尾没被拖动接管的触摸才算点按：在图标上拖动不应在抬起时打开它。
        let mut fire: Option<IconId> = None;
        if let Some((id, r, t0)) = self.pressed.take() {
            if pending && r.contains(x, y) && now.saturating_sub(t0) < 600 {
                fire = Some(id);
            }
        }
        match drag {
            Drag::App => {
                let route = self.route;
                let levels = self.with_app(route, |app, host| {
                    let before = app.depth();
                    app.touch_up(host, x, y, now);
                    (before, app.depth())
                });
                if let Some((from, to)) = levels {
                    // Settings owns the source for its internal back gesture.
                    if to > from && route == self.route && route == Route::Settings {
                        self.parent_frame = None;
                    } else if to > from && route == self.route && route != Route::Clock {
                        self.parent_frame = self
                            .last_frame_for(route)
                            .map(|buf| (route, to, buf.clone()));
                    } else if to < from {
                        self.parent_frame = None;
                    }
                }
            }
            Drag::Detail { .. } => {
                if let Some(d) = &mut self.detail {
                    let to = if finish(d.dx, gvx, W / 3) { W } else { 0 };
                    d.release = Some(Release::glide(d.dx, to, gvx, now));
                }
            }
            Drag::Window => self.switch_up(x - self.tx0, y - self.ty0, now),
            Drag::SheetOpen { .. } | Drag::SheetClose { .. } => {
                let (v, extent) = if self.sheet_bottom {
                    (-gvy, H)
                } else {
                    (gvy, SHEET_H)
                };
                let d = pixels(self.sheet_p, extent);
                let opening = matches!(drag, Drag::SheetOpen { .. })
                    || matches!(drag,Drag::SheetClose{p0,..} if p0<512);
                let open = if opening {
                    finish(d, v, extent * 2 / 5)
                } else {
                    !finish(extent - d, -v, extent * 2 / 5)
                };
                self.sheet_anim = Some(Release::panel(
                    self.sheet_p,
                    if open { 1024 } else { 0 },
                    v * 1024 / extent,
                    now,
                ));
            }
            Drag::Modal { .. } => {
                if finish(pixels(1024 - self.modal_p, H), gvy, H / 3) {
                    if self.player_can_collapse() {
                        self.settle_player(0, -gvy, now);
                    }
                } else {
                    self.settle_player(1024, -gvy, now);
                }
            }
            Drag::Slide {
                vol,
                rect,
                active: false,
            } => self.set_sheet_slider(vol, rect, x),
            Drag::Slide { .. } => {}
            Drag::Unlock { .. } => {
                if matches!(
                    drag,
                    Drag::Unlock {
                        p0: 1024,
                        moved: false,
                        ..
                    }
                ) && self.lock == 1024
                    && self.playback.is_loaded()
                    && self.prefs.get("card") == 1
                    && (y - self.ty0).abs() < 20
                    && (x - self.tx0).abs() < 20
                    && (535..617).contains(&y)
                    && now.saturating_sub(self.t_down) < 500
                {
                    match x {
                        50..=171 => self.prev_track(),
                        180..=300 => self.toggle_play(),
                        310..=430 => self.next_track(),
                        _ => {}
                    }
                } else {
                    let target = if finish(pixels(1024 - self.lock, H), -gvy, H / 3) {
                        0
                    } else {
                        1024
                    };
                    self.lock_anim = Some(Release::glide(self.lock, target, gvy * 1024 / H, now));
                }
            }
            Drag::Chip { rect, id } => {
                if rect.contains(x, y) {
                    match id {
                        IconId::Quick(i) => self.quick_fire(i, x, y, now),
                        _ => {}
                    }
                }
            }
            Drag::None | Drag::Pending => {}
        }
        if pending && fire.is_none() && self.ty0 < STATUS_H && y < STATUS_H && self.sheet_p == 0 {
            self.app_status_tap(now);
        }
        self.edge = Edge::None;
        self.drag = Drag::None;
        if let Some(id) = fire {
            self.fire(id, now);
        }
    }

    /// 宿主自己拥有的点按：标准页头的返回键、快捷面板里的行与开关。
    pub(super) fn fire(&mut self, id: IconId, now: u64) {
        match id {
            IconId::Back => {
                self.with_app(self.route, |app, host| app.back(host));
            }
            IconId::Mini => self.open_player(now),
            IconId::PlayPause => self.toggle_play(),
            IconId::Quick(_) => {}
        }
    }
}
