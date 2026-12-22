//! The switch is a view of the current setting, never a second source of truth.
//! This also handles asynchronous Wi-Fi/Bluetooth status changes and reversals.
use super::{Canvas, Pixel, Rect, S, Tween};
use crate::motion::{ease_out, pixels, TOGGLE_MS};

struct Track {
    key: S,
    seen: bool,
    position: Tween,
    stretch: Tween,
}

#[derive(Default)]
pub(super) struct Switches {
    tracks: Vec<Track>,
    contact: Option<(i32, i32)>,
    frame: Option<u64>,
    until: Option<u64>,
}

impl Switches {
    pub fn down(&mut self, x: i32, y: i32) {
        self.contact = Some((x, y));
    }

    pub fn moved(&mut self, x: i32, y: i32) {
        if self.contact.is_some_and(|(a, b)| (a - x).abs().max((b - y).abs()) > 8) {
            self.release();
        }
    }

    pub fn release(&mut self) {
        self.contact = None;
    }

    pub fn tick(&mut self, now: u64) {
        if self.until.is_some_and(|end| now >= end) {
            self.until = None;
        }
    }

    pub fn animating(&self) -> bool {
        self.until.is_some()
    }

    // First appearance and frozen frames always show the actual value.
    // Keep at most the visible rows of the current and preceding frames.
    pub fn begin(&mut self, frame: Option<u64>) {
        self.frame = frame;
        self.until = None;
        self.tracks.retain_mut(|t| std::mem::take(&mut t.seen) && frame.is_some());
    }

    fn sample(&mut self, key: S, r: Rect, on: bool) -> (i32, i32) {
        let target = i32::from(on) * 1024;
        let Some(now) = self.frame else { return (target, 0) };
        let pressed = self.contact.is_some_and(|(x, y)| r.contains(x, y));
        let index = self.tracks.iter().position(|t| t.key == key).unwrap_or_else(|| {
            let fixed = |v| Tween { from: v, to: v, t0: now, dur: 0, curve: ease_out };
            self.tracks.push(Track {
                key, seen: false, position: fixed(target), stretch: fixed(0),
            });
            self.tracks.len() - 1
        });
        let t = &mut self.tracks[index];
        t.seen = true;
        // A small initial deformation is visible even on the down frame.
        for (a, to, dur, min_start) in [
            (&mut t.position, target, TOGGLE_MS, 0),
            (&mut t.stretch, if pressed { 6 } else { 0 }, 96, if pressed { 2 } else { 0 }),
        ] {
            if a.to != to {
                let from = a.value(now).max(min_start);
                *a = Tween { from, to, t0: now, dur, curve: ease_out };
            }
            if !a.done(now) && a.from != a.to {
                self.until = Some(self.until.unwrap_or(0).max(a.t0 + a.dur));
            }
        }
        (t.position.value(now), t.stretch.value(now))
    }

    pub fn draw(&mut self, c: &mut Canvas, key: S, r: Rect, on: bool, off: Pixel, accent: Pixel) {
        let (p, extra) = self.sample(key, r, on);
        let bg = crate::canvas::mix256(off, accent, (p / 4) as u32);
        c.rrect(r.x, r.y, r.w, r.h, r.h / 2, bg);
        let radius = r.h / 2 - r.h / 12;
        let x = r.x + r.h / 2 + pixels(p, r.w - r.h - extra);
        let y = r.y + r.h / 2;
        if extra > 0 {
            c.rrect(x - radius, y - radius, radius * 2 + extra, radius * 2, radius, crate::canvas::WHITE);
        } else {
            c.circle_aa(x, y, radius, crate::canvas::WHITE);
        }
    }

    pub fn small(&mut self, c: &mut Canvas, key: S, x: i32, y: i32, on: bool, off: Pixel, accent: Pixel) {
        self.draw(c, key, Rect { x: x - 32, y: y - 18, w: 64, h: 36 }, on, off, accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::WHITE;

    #[test]
    fn track_and_knob_reverse_together_on_device_failure() {
        let mut state = Switches::default();
        let mut sample = |now, on| {
            let mut data = vec![0; 64 * 36];
            let mut c = Canvas::new(&mut data, 64, 64, 36);
            state.begin(Some(now));
            state.small(&mut c, "wifi", 32, 18, on, 0, 0xff0000);
            let row = &data[18 * 64..19 * 64];
            let left = row.iter().position(|p| *p == WHITE).unwrap();
            let right = row.iter().rposition(|p| *p == WHITE).unwrap();
            (data[64 + 32], (left + right) / 2, state.animating())
        };
        let off = sample(0, false);
        assert_eq!(off.0, 0);
        assert_eq!(sample(1, true), (0, off.1, true));
        let mid = sample(45, true);
        assert!(mid.0 > 0 && mid.0 < 0xff0000 && mid.1 > off.1 && mid.1 < 46);
        assert_eq!(sample(45, false), mid);
        let back = sample(90, false);
        assert!(back.0 < mid.0 && back.1 < mid.1);
        assert_eq!(sample(250, false), off);
    }

    #[test]
    fn press_deforms_only_its_switch_and_frozen_frames_do_not_animate() {
        let mut state = Switches::default();
        let r = Rect { x: 10, y: 20, w: 64, h: 36 };
        state.down(30, 30);
        state.begin(Some(1));
        assert_eq!(state.sample("lock", r, false), (0, 2));
        assert_eq!(state.sample("card", Rect { y: 80, ..r }, true), (1024, 0));
        state.begin(Some(101));
        assert_eq!(state.sample("lock", r, false), (0, 6));
        assert!(!state.animating());
        state.moved(30, 55);
        state.begin(Some(102));
        assert_eq!(state.sample("lock", r, false), (0, 6));
        assert!(state.animating());
        state.begin(Some(220));
        assert_eq!(state.sample("lock", r, false), (0, 0));
        state.begin(None);
        assert_eq!(state.sample("lock", r, true), (1024, 0));
        assert!(!state.animating());
    }
}
