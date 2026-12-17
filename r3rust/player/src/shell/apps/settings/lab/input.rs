use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(in super::super) enum Event {
    Stay,
    Back,
    Output,
}
use Event::*;
impl Lab {
    pub(in super::super) fn cancel(&mut self) {
        if self.editing {
            if let Some(old) = self.origin.take() {
                self.five = old.five;
                self.ten = old.ten;
                self.width = old.width;
                self.balance = old.balance;
                self.voice = old.voice;
                self.enabled = old.enabled;
                self.before = old.before;
                self.draft.bands[self.point] = old.band;
            }
            self.monitor = false;
            self.before = false;
            eq::monitor(None)
        }
        self.editing = false;
        self.down = None;
        self.moved = false;
        self.guard_edge = false;
    }
    pub(in super::super) fn press(&mut self, x: i32, y: i32, now: u64, h: &Shell) {
        self.cancel();
        let grab = if self.popup != Popup::None {
            if matches!(self.popup, Popup::Fine(_)) && (465..=535).contains(&y) {
                Grab::Fine
            } else {
                Grab::Scroll(self.offset)
            }
        } else {
            match self.mode {
                Five if (349..534).contains(&y) => Grab::Five(((x - 24) / 86).clamp(0, 4) as usize),
                Ten if (371..525).contains(&y) => {
                    Grab::Ten(((x - 21) / 88).clamp(0, 4) as usize + self.half * 5)
                }
                Voice if (369..621).contains(&y) && x > 147 => {
                    let (_, first, n) = GROUPS[self.group];
                    let j = ((y - 369) / 84) as usize;
                    if j < n {
                        Grab::Axis(first + j)
                    } else {
                        Grab::Tap
                    }
                }
                Param if (177..446).contains(&y) => {
                    let (i, _) = self
                        .draft
                        .filters()
                        .iter()
                        .enumerate()
                        .map(|(i, b)| {
                            let dx = x - 31 - position(b.hz, 418);
                            let dy = y - 300 + b.gain * 96 / 240;
                            (i, dx * dx + dy * dy)
                        })
                        .min_by_key(|(_, d)| *d)
                        .unwrap();
                    self.point = i;
                    Grab::Node(i)
                }
                Width if (458..540).contains(&y) => Grab::Width,
                Balance if (212..288).contains(&y) => Grab::Pan,
                _ => Grab::Tap,
            }
        };
        self.origin = Some(Origin {
            five: self.five,
            ten: self.ten,
            width: self.width,
            balance: self.balance,
            voice: self.voice,
            enabled: self.enabled,
            before: self.before,
            band: self.draft.bands[self.point],
        });
        self.down = Some((x, y, grab, now));
        let _ = h;
    }
    pub(in super::super) fn motion(&mut self, h: &mut Shell, x: i32, y: i32) {
        let Some((x0, y0, g, _)) = self.down else {
            return;
        };
        if (x - x0).abs().max((y - y0).abs()) < 6 && !self.moved {
            return;
        }
        self.moved = true;
        match g {
            Grab::Scroll(base) => {
                let max = self.panel_max(h);
                self.offset = (base + y0 - y).clamp(0, max)
            }
            Grab::Tap => {}
            _ => self.adjust(h, g, x, y),
        }
    }
    fn adjust(&mut self, h: &Shell, g: Grab, x: i32, y: i32) {
        match g {
            Grab::Axis(i) => {
                self.voice.axes[i] = ((x - 295) * 100 / 112).clamp(-100, 100);
                self.enabled = true;
                self.before = false
            }
            Grab::Five(i) => self.five[i] = (((522 - y) * 24 + 82) / 165 - 12).clamp(-12, 12) as i8,
            Grab::Ten(i) => self.ten[i] = ((446 - y) * 120 / 68).clamp(-120, 120),
            Grab::Width => self.width = (((x - 40) * 200 + 199) / 399).clamp(0, 200),
            Grab::Pan => self.balance = (((x - 40) * 80 + 199) / 399 - 40).clamp(-40, 40),
            Grab::Node(i) => {
                self.draft.bands[i].hz = hz_at(x - 31, 418);
                self.draft.bands[i].gain = ((300 - y) * 240 / 96).clamp(-240, 240)
            }
            Grab::Fine => {
                if let Popup::Fine(a) = self.popup {
                    let (lo, hi) = a.bounds();
                    let pos = (x - 48).clamp(0, 384);
                    self.fine = if a == Adjust::Freq {
                        hz_at(pos, 384)
                    } else {
                        lo + ((hi - lo) * pos + 192) / 384
                    };
                }
                return;
            }
            _ => return,
        }
        self.editing = true;
        self.preview(h)
    }
    pub(in super::super) fn release(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) -> Event {
        let Some((x0, y0, g, t0)) = self.down.take() else {
            return Stay;
        };
        let moved = self.moved || (x - x0).abs().max((y - y0).abs()) >= 10;
        let mut result = Stay;
        if self.popup != Popup::None {
            if matches!(g, Grab::Fine) {
                self.adjust(h, g, x, y)
            } else if !moved {
                result = self.panel_tap(h, x, y, now.saturating_sub(t0) > 530)
            } else if y - y0 > 58 && y0 < self.panel_top(h) + 80 {
                self.panel(Popup::None)
            }
        } else {
            match g {
                Grab::Tap if !moved => result = self.tap(h, x, y),
                Grab::Tap if (x - x0).abs() > 70 && (x - x0).abs() > (y - y0).abs() * 2 => {
                    if self.mode == Voice {
                        self.group = (self.group as i32 + (x0 - x).signum()).clamp(0, 3) as usize
                    }
                    if self.mode == Ten {
                        self.half = usize::from(x < x0)
                    }
                }
                Grab::Tap | Grab::Scroll(_) | Grab::Fine => {}
                Grab::Node(_) if !moved => {}
                Grab::Node(_) => self.adjust(h, g, x, y),
                _ => {
                    self.adjust(h, g, x, y);
                    self.commit(h);
                }
            }
        }
        self.editing = false;
        self.origin = None;
        self.moved = false;
        result
    }
    fn tap(&mut self, h: &mut Shell, x: i32, y: i32) -> Event {
        if y < 114 {
            if x < 72 {
                if self.intercept_back(h) {
                    return Stay;
                }
                return Back;
            }
            if x >= 408 {
                if matches!(self.mode, Width | Balance) {
                    play(h)
                } else {
                    self.panel(Popup::Menu)
                }
            } else if matches!(self.mode, Five | Ten | Param) {
                self.change(h, [Five, Param, Ten][((x - 72) / 112).clamp(0, 2) as usize])
            }
            return Stay;
        }
        match self.mode {
            Five => match y {
                114..183 => self.toggle(h),
                183..313 => {
                    let i = ((y - 183) / 65 * 3 + ((x - 24) / 147).clamp(0, 2)) as usize;
                    self.five = eq::PRESETS[i].gains;
                    self.commit(h)
                }
                567..635 => self.panel(Popup::Preamp),
                635..699 => return Output,
                _ => {}
            },
            Voice => match y {
                114..187 if x < 94 => play(h),
                114..187 if x < 370 => self.panel(Popup::Voices),
                114..187 => {
                    self.enabled = !self.enabled;
                    self.before = false;
                    h.prefs.set("tone", self.enabled as i32);
                    h.save_prefs();
                    eq::monitor(None);
                }
                187..297 => self.panel(Popup::VoiceInfo),
                297..369 => self.group = ((x - 18) / 111).clamp(0, 3) as usize,
                369..621 if x <= 147 => {
                    let (_, first, n) = GROUPS[self.group];
                    let j = ((y - 369) / 84) as usize;
                    if j < n {
                        self.open_fine(Adjust::Axis(first + j))
                    }
                }
                625..701 if x < 323 => self.compare(h, x >= 166),
                625..701 => self.audition(h),
                _ => {}
            },
            Ten => match y {
                114..198 if x < 106 => play(h),
                114..198 if x < 222 => {
                    self.ten = [0; 10];
                    self.commit(h)
                }
                114..198 if x < 358 => self.panel(Popup::Graphic),
                114..198 => self.toggle(h),
                198..329 => self.panel(Popup::Details),
                329..561 => self.open_fine(Adjust::Level(
                    ((x - 21) / 88).clamp(0, 4) as usize + self.half * 5,
                )),
                561..645 => self.half = usize::from(x >= 240),
                645..701 => self.panel(Popup::Details),
                _ => {}
            },
            Param => {
                let n = self.draft.count;
                match y {
                    114..177 if x < 200 => self.toggle(h),
                    114..177 => self.panel(Popup::Trim),
                    446..518 if x < 64 => self.point = (self.point + n - 1) % n,
                    446..518 if x < 140 => self.panel(Popup::Bands),
                    446..518 if x < 200 => self.point = (self.point + 1) % n,
                    446..518 if x < 307 => self.panel(Popup::Filters),
                    446..518 if x < 418 => self.panel(Popup::Sides),
                    446..518 => {
                        self.draft.bands[self.point].on ^= true;
                        self.preview(h)
                    }
                    518..621 if x < 165 => self.open_fine(Adjust::Freq),
                    518..621 if x < 314 => self.open_fine(Adjust::Gain),
                    518..621 if self.draft.bands[self.point].kind == 0 => self.open_fine(Adjust::Q),
                    518..621 => h.show_toast("架式滤波使用固定斜率".into()),
                    621..701 if x < 93 => play(h),
                    621..701 if x < 280 => {
                        self.monitor = !self.monitor;
                        self.preview(h)
                    }
                    621..701 => {
                        self.commit(h);
                        h.show_toast("已应用参数均衡".into())
                    }
                    _ => {}
                }
            }
            Width => match y {
                339..418 => {
                    h.prefs.set("field", 1 - h.prefs.get("field").clamp(0, 1));
                    h.save_prefs()
                }
                630..704 => {
                    self.width = 100;
                    h.prefs.set("width", 100);
                    h.save_prefs()
                }
                _ => {}
            },
            Balance => match y {
                290..374 => {
                    self.balance = 0;
                    self.commit(h)
                }
                480..632 => {
                    let key = if y < 555 { "mono" } else { "swap" };
                    h.prefs.set(key, 1 - h.prefs.get(key).clamp(0, 1));
                    h.save_prefs()
                }
                _ => {}
            },
        }
        Stay
    }
}
