//! Scroll positions always refer to the expanded header. Only the clip moves,
//! so hiding the controls cannot move a song out from under a finger.
use super::*;
#[derive(Default)]
pub(super) struct Focus {
    amount: i32,
    slide: Option<Tween>,
    travel: i32,
    hidden: bool,
}
impl Focus {
    pub fn follow(&mut self, dy: i32, pos: i32, limit: i32, now: u64) {
        if limit < 310 {
            return;
        }
        if dy.signum() != self.travel.signum() {
            self.travel = 0
        }
        self.travel = (self.travel + dy).clamp(-36, 36);
        if self.travel >= 26 && pos >= 25 {
            self.to(true, now)
        } else if self.travel <= -15 || pos < 12 {
            self.to(false, now)
        }
    }
    pub fn to(&mut self, hidden: bool, now: u64) {
        if hidden == self.hidden {
            return;
        }
        self.hidden = hidden;
        self.travel = 0;
        self.slide = Some(Tween {
            from: self.amount,
            to: if hidden { 1024 } else { 0 },
            t0: now,
            dur: if hidden { 190 } else { 155 },
            curve: ease_out,
        })
    }
    pub fn tick(&mut self, now: u64) {
        if let Some(t) = self.slide {
            self.amount = t.value(now);
            if t.done(now) {
                self.amount = t.to;
                self.slide = None
            }
        }
    }
    pub fn moving(&self) -> bool {
        self.slide.is_some()
    }
    pub fn active(&self) -> bool {
        self.amount != 0 || self.hidden
    }
    pub fn offset(&self, base: i32, scroll: i32) -> i32 {
        ((base - 44) * self.amount / 1024).min(scroll.max(0))
    }
    pub fn bottom(&self) -> i32 {
        MINI_Y + (H - 20 - MINI_Y) * self.amount / 1024
    }
    pub fn raise_header(&self, c: &mut Canvas, base: i32, scroll: i32) {
        let off = self.offset(base, scroll);
        if off <= 0 || base > c.h {
            return;
        }
        let stride = c.stride;
        c.buf.copy_within(
            (44 + off) as usize * stride..base as usize * stride,
            44 * stride,
        );
    }
}
impl LibraryApp {
    pub(super) fn view_top(&self) -> i32 {
        self.list_top() - self.focus_ui.offset(self.list_top(), self.scroll)
    }
    pub(super) fn view_bottom(&self) -> i32 {
        self.focus_ui.bottom()
    }
    pub(super) fn view_scroll(&self) -> i32 {
        self.scroll - self.list_top() + self.view_top()
    }
    pub(super) fn index_target(&self, ch: char) -> Option<usize> {
        self.index_sections()
            .iter()
            .find(|s| s.0 == ch)
            .map(|s| s.1)
    }
}
#[test]
fn reverse_threshold_and_static_short_lists() {
    let mut f = Focus::default();
    f.follow(100, 100, 220, 0);
    assert!(!f.active());
    f.follow(55, 55, 900, 1);
    f.tick(240);
    assert_eq!(f.offset(238, 240), 194);
    assert_eq!(f.bottom(), 700);
    f.follow(-7, 233, 900, 242);
    assert!(!f.moving());
    f.follow(-12, 221, 900, 251);
    f.tick(450);
    assert!(!f.active());
}
