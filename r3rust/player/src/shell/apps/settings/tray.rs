//! Single-choice sheets use the normal page stack, so shortcuts, Back,
//! edge gestures and safe hardware confirmations keep the same owner.
use super::*;
use crate::shell::apps::{dial::Dial, home::bold, icons::symbol};

pub(super) const PAGE: Page = Page::Menu("选项");
const HEAD: i32 = 88;
const ROW: i32 = 76;
const FOOT: i32 = 24;
#[derive(Default)]
pub(super) struct Tray {
    pub base: Option<Vec<u16>>,
    pub press: Option<(i32, i32, i32)>,
    pub dy: i32,
    pub offset: i32,
}
impl SettingsApp {
    pub(super) fn option_top(&self) -> i32 {
        (H - FOOT - HEAD - ROW * self.choice.1.len() as i32).max(68)
    }
    pub(super) fn option_max(&self) -> i32 {
        (self.option_top() + HEAD + ROW * self.choice.1.len() as i32 + FOOT - H).max(0)
    }
    pub(super) fn option_row(&self, y: i32) -> Option<(usize, i32)> {
        let top = self.option_top() + HEAD;
        if !(top..H - FOOT).contains(&y) {
            return None;
        }
        let rel = y - top + self.scroll;
        if rel < 0 {
            return None;
        }
        let i = rel / ROW;
        ((i as usize) < self.choice.1.len()).then_some((i as usize, top + i * ROW - self.scroll))
    }
    pub(super) fn option_close(&self, x: i32, y: i32) -> bool {
        let top = self.option_top();
        y < top || (y < top + HEAD && x >= 382)
    }
    pub(super) fn option_overlay(&self) -> bool {
        self.page == PAGE || self.slide.is_some_and(|s| s.from == PAGE && s.dir < 0)
    }
    pub(super) fn option_init(&mut self, host: &Shell) {
        self.tray = Tray {
            base: self.snap.take(),
            ..Tray::default()
        };
        let i = catalog::value(host, self.choice.0);
        self.scroll =
            (i * ROW - (H - FOOT - HEAD - self.option_top() - ROW) / 2).clamp(0, self.option_max());
    }
    // Discard the chooser before pushing a confirmation. Back from a warning
    // always returns to its original row and never replays an output change.
    pub(super) fn drop_option(&mut self) {
        if self.page != PAGE || self.stack.len() < 2 {
            return;
        }
        self.stack.pop();
        self.page = *self.stack.last().unwrap();
        self.scroll = self.offsets.pop().unwrap_or(0);
        self.snap = self.tray.base.take();
        self.tray = Tray::default();
        self.scroll_gesture.cancel();
    }
    pub(super) fn option_motion(&mut self, x: i32, y: i32) -> bool {
        let Some((x0, y0, start)) = self.tray.press else {
            return false;
        };
        let top = self.option_top();
        if y0 < top {
            return true;
        }
        let delta = y - y0;
        if self.tray.dy > 0
            || (delta > 8 && delta > (x - x0).abs() && (y0 < top + HEAD || start <= 0))
        {
            self.scroll_gesture.cancel();
            self.scroll = start.max(0);
            self.tray.dy = delta.clamp(1, H - top);
            return true;
        }
        y0 < top + HEAD
    }
    pub(super) fn option_release(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        let Some((x0, y0, _)) = self.tray.press.take() else {
            return true;
        };
        let dy = std::mem::take(&mut self.tray.dy);
        if dy > 0 {
            let height = H - self.option_top();
            let p = crate::motion::follow(0, dy, height);
            let done = crate::motion::finish(dy, h.gvy, (height / 4).min(104));
            self.drag = DragMode::None;
            if done {
                if self.stack.len() == 2 && h.linked(Route::Settings) {
                    self.back(h);
                    return true;
                }
                self.pop(h, now)
            } else {
                let to = self
                    .stack
                    .iter()
                    .rev()
                    .nth(1)
                    .copied()
                    .unwrap_or(Page::Root);
                self.slide = Some(Slide {
                    from: PAGE,
                    to,
                    dir: -1,
                });
            }
            self.slide_p = p;
            self.tween = Some(Tween {
                from: p,
                to: if done { 1024 } else { 0 },
                t0: now,
                dur: 175,
                curve: ease_in_out,
            });
            return true;
        }
        if y0 < self.option_top() + HEAD {
            self.scroll_gesture.cancel();
            self.drag = DragMode::None;
            if (y - y0).abs().max((x - x0).abs()) <= 10
                && self.option_close(x0, y0)
                && self.option_close(x, y)
            {
                self.back(h);
            }
            return true;
        }
        if (y - y0).abs() > 8 {
            // A coalesced up may be the first event carrying the final y.
            let limit = self.option_max();
            self.scroll_gesture.mv(&mut self.scroll, y, limit);
        }
        if (x - x0).abs() > 12 && (y - y0).abs() < 9
            || (self.option_row(y0) != self.option_row(y) && (y - y0).abs() < 9)
        {
            self.scroll_gesture.cancel();
            self.drag = DragMode::None;
            return true;
        }
        false
    }
    pub(super) fn draw_option(&mut self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let active = self.page == PAGE;
        if self.tray.base.is_none() {
            let page = if active {
                self.stack
                    .iter()
                    .rev()
                    .nth(1)
                    .copied()
                    .unwrap_or(Page::Root)
            } else {
                self.page
            };
            let mut buf = vec![0; (W * H) as usize];
            let scroll = self.scroll;
            if active {
                self.scroll = self.offsets.last().copied().unwrap_or(0)
            }
            self.draw_page(page, h, &mut Canvas::new(&mut buf, W as usize, W, H), f);
            self.scroll = scroll;
            self.tray.base = Some(buf);
        }
        c.blit(self.tray.base.as_ref().unwrap(), W as usize);
        let top = self.option_top();
        let p = match self.slide {
            Some(s) if s.dir > 0 => self.slide_p,
            Some(_) => 1024 - self.slide_p,
            None => 1024 - crate::motion::follow(0, self.tray.dy, H - top),
        }
        .clamp(0, 1024);
        if p == 0 {
            return;
        }
        let y = H - crate::motion::pixels(p, H - top);
        c.dim_rect(0, 0, W, H, (118 * p / 1024) as u32);
        let fg = h.th.text;
        let accent = h.accent();
        let bg = menu::surface(h);
        let edge = crate::canvas::blend565(bg, fg, 22);
        c.rrect(0, y, W, H - y + 32, 30, bg);
        let title = f.ellipsize(self.choice.2, 28., 350);
        bold(f, c, 29, y + 54, &title, 28., fg);
        let close = Dial {
            x: 426,
            y: y + 44,
            phase: 0,
        };
        for a in [90, 270] {
            close.hand(c, a, -13 * 1024, 13 * 1024, 3100, fg)
        }
        c.rect(24, y + HEAD - 1, 432, 1, edge);
        if y + HEAD >= H - FOOT {
            return;
        }
        c.set_clip(0, y + HEAD, W, H - y - HEAD - FOOT);
        let scroll = if active {
            self.scroll
        } else {
            self.tray.offset
        };
        let selected = catalog::value(h, self.choice.0);
        for (i, &s) in self.choice.1.iter().enumerate() {
            let cy = y + HEAD + ROW / 2 + i as i32 * ROW - scroll;
            if cy + 38 <= y + HEAD || cy - 38 >= H - FOOT {
                continue;
            }
            let checked = selected == i as i32;
            let name = f.ellipsize(s, 25., 365);
            let ink = if checked { accent } else { fg };
            let desc = self.choice.0 == "theme" && i == 2;
            f.draw(c, 30, cy + if desc { -4 } else { 9 }, &name, 25., ink, 255);
            if desc {
                f.draw(
                    c,
                    30,
                    cy + 24,
                    "每日 19:00 至次日 7:00 使用深色",
                    19.,
                    h.th.text2,
                    255,
                )
            }
            if checked {
                symbol(c, "tick", 426, cy, ink)
            }
            if i + 1 < self.choice.1.len() {
                c.rect(29, cy + 37, 426, 1, edge)
            }
        }
        c.clear_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn open() -> (SettingsApp, Shell) {
        let mut h = Shell::new();
        h.lock = 0;
        h.route = Route::Settings;
        let mut a = SettingsApp::new();
        a.page = Page::Menu("外观与显示");
        a.stack.push(a.page);
        a.scroll = 172;
        a.choice = ("theme", &["浅色", "深色", "自动"], "外观模式");
        a.open(&mut h, PAGE, 100);
        a.tick(&mut h, 500);
        (a, h)
    }
    fn gesture(a: &mut SettingsApp, h: &mut Shell, x: i32, y: i32, end: i32, t: u64) {
        a.touch_down(h, x, y, t);
        a.touch_move(h, x, end, t + 30);
        a.touch_up(h, x, end, t + 60);
        a.tick(h, t + 500);
    }
    #[test]
    fn option_rows_match_rendered_bounds_and_restore_parent() {
        let (mut a, mut h) = open();
        let y = a.option_top() + HEAD;
        assert!(a.option_row(y - 1).is_none());
        assert_eq!(a.option_row(y + ROW), Some((1, y + ROW)));
        assert!(a.option_row(H - FOOT).is_none());
        gesture(&mut a, &mut h, 100, y + ROW * 2 + 18, y + ROW * 2 + 18, 600);
        assert_eq!(h.prefs.get("autoTheme"), 1);
        assert_eq!(a.scroll, 172);
        assert!(a.page == Page::Menu("外观与显示"));
    }
    #[test]
    fn downward_swipe_may_be_cancelled_and_never_selects_a_row() {
        let (mut a, mut h) = open();
        let top = a.option_top();
        gesture(&mut a, &mut h, 220, top + 12, top + 32, 600);
        assert!(a.page == PAGE);
        assert_eq!(a.tray.dy, 0);
        gesture(&mut a, &mut h, 220, top + 110, top + 228, 1200);
        assert!(a.page == Page::Menu("外观与显示"));
        assert_eq!(a.scroll, 172);
        assert_eq!(h.prefs.get("autoTheme"), 0);
    }
    #[test]
    fn tapping_the_mask_closes_without_changing_the_active_option() {
        let (mut a, mut h) = open();
        gesture(&mut a, &mut h, 220, 130, 130, 600);
        assert!(a.page == Page::Menu("外观与显示"));
        assert_eq!(h.prefs.get("autoTheme"), 0);
        assert!(h.actions().is_empty());
    }
    #[test]
    fn release_over_another_row_without_intermediate_move_is_not_a_tap() {
        let (mut a, mut h) = open();
        let y = a.option_top() + HEAD + 22;
        a.touch_down(&mut h, 180, y, 900);
        a.touch_up(&mut h, 180, y + 2 * ROW, 960);
        a.tick(&mut h, 1500);
        assert!(a.page == PAGE);
        assert_eq!(h.prefs.get("autoTheme"), 0);
    }
    #[test]
    fn long_list_scroll_has_no_dead_zone_or_tap_through() {
        let (mut a, mut h) = open();
        a.choice = ("sleep", catalog::SLEEP, "睡眠定时");
        assert!(a.option_max() > 0);
        gesture(&mut a, &mut h, 224, 433, 365, 600);
        assert!(a.page == PAGE);
        assert_eq!(a.scroll, a.option_max());
        assert_eq!(a.option_row(H - FOOT - 1).unwrap().0, 7);
        assert_eq!(h.prefs.sleep_until, 0);
    }
}
