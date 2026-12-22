//! Wakeup scheduling is independent of rendering. Evdev is always in select.
//! Timeouts in microseconds. The 200ms upper bound keeps playback, card and
//! persistence service polling alive even if no frame is requested.
#[derive(Default, Debug, Clone, Copy)]
pub struct Wait {
    pub display: bool,
    pub refresh: bool,
    pub script: bool,
    pub assets: bool,
    pub gate_us: u64,
    pub timer_us: Option<u64>,
    pub volume_us: Option<u64>,
    pub power_us: Option<u64>,
}

impl Wait {
    pub fn micros(self) -> u64 {
        let mut wait=200_000;
        if self.script {
            wait=2_000;
        } else if self.display {
            if self.refresh {
                wait=self.gate_us.min(16_000);
            } else if self.assets {
                wait=8_000;
            }
        }
        if self.display && !self.refresh && !self.script {
            if let Some(us)=self.timer_us {wait=wait.min(us);}
        }
        if let Some(us)=self.volume_us {wait=wait.min(us);}
        if let Some(us)=self.power_us {wait=wait.min(us);}
        wait
    }
}

use crate::{platform::touch::Touch, shell::{W, H}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchRoute {
    Forward,
    Ignore,
    DismissSaver,
    Wake,
}

// Coordinates are evdev pixels (480 x 720). Use the same 48 logical px
// radius as the prototype. A drag that returns to its origin is still a drag.
const TAP_SLOP: i32 = 24;
const PAIR_RADIUS: i32 = 72;
const TAP_MS: u64 = 240;
const PAIR_MS: std::ops::RangeInclusive<u64> = 60..=365;

#[derive(Clone, Copy, Debug)]
struct Point { x: i32, y: i32, ms: u64 }

impl Point {
    fn valid(self) -> bool {
        (0..W).contains(&self.x) && (0..H).contains(&self.y)
    }

    fn near(self, x: i32, y: i32, radius: i32) -> bool {
        if !(0..W).contains(&x) || !(0..H).contains(&y) { return false; }
        let (dx, dy) = (x - self.x, y - self.y);
        dx * dx + dy * dy <= radius * radius
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct WakeTaps {
    pressed: Option<Point>,
    first: Option<Point>,
    tracking: Option<i32>,
    multiple: bool,
}

impl WakeTaps {
    fn feed(&mut self, event: &Touch, ms: u64) -> bool {
        match *event {
            Touch::Down(x, y) => {
                let p = Point { x, y, ms };
                if !self.multiple && p.valid() && self.pressed.is_none() {
                    self.pressed = Some(p);
                } else {
                    self.first = None;
                    self.pressed = None;
                }
            }
            Touch::Move(x, y) => {
                if !self.pressed.is_some_and(|p| p.near(x, y, TAP_SLOP)) {
                    self.pressed = None;
                    self.first = None;
                }
            }
            Touch::Up(x, y) => {
                // Always consume the entire contact. Only a completed tap can
                // arm or wake, and no timer/polling is needed between taps.
                let old = std::mem::take(self);
                let Some(p) = old.pressed else { return false; };
                if old.multiple || !p.near(x, y, TAP_SLOP)
                    || !ms.checked_sub(p.ms).is_some_and(|dt| dt <= TAP_MS) {
                    return false;
                }
                if let Some(a) = old.first {
                    if p.ms < a.ms { return false; }
                    if PAIR_MS.contains(&(ms - a.ms)) && a.near(p.x, p.y, PAIR_RADIUS) {
                        return true;
                    }
                }
                self.first = Some(Point { ms, ..p });
            }
            Touch::Cancel => *self = Self::default(),
        }
        false
    }
}

/// A single locked frame immediately after the backlight turns off prevents
/// stale private content flashing on wake. Thereafter, only the services run.
#[derive(Debug, Clone, Copy)]
pub struct Display {
    pub lit: bool,
    cover_due: bool,
    forwarding: bool,
    taps: WakeTaps,
}
impl Display {
    pub fn new() -> Self {
        Self { lit: true, cover_due: false, forwarding: false, taps: WakeTaps::default() }
    }

    /// The caller must cancel a foreground drag if we blanked during one.
    pub fn asleep(&mut self) -> bool {
        let cancel = self.forwarding;
        *self = Self { lit: false, cover_due: true, ..Self::new() };
        cancel
    }

    pub fn wake(&mut self) { *self = Self::new(); }

    // A dropped report may fall *between* contacts, when Stream has no
    // active touch to cancel. A second finger can also share a SYN_REPORT.
    pub fn observe_dark(&mut self, kind: u16, code: u16, value: i32) {
        use crate::platform::evdev::{EV_SYN, EV_ABS, ABS_MT_TRACKING_ID};
        match (kind, code) {
            (EV_SYN, 3) => self.taps = WakeTaps::default(),
            (EV_ABS, ABS_MT_TRACKING_ID) if value >= 0 => {
                if self.taps.tracking.replace(value).is_some_and(|id| id != value) {
                    self.taps.multiple = true;
                }
            }
            _ => {}
        }
    }

    pub fn route_touch(&mut self, event: &Touch, ms: u64, enabled: bool, saver: bool) -> TouchRoute {
        use TouchRoute::*;
        if !self.lit {
            if !enabled {
                self.taps = WakeTaps::default();
            } else if self.taps.feed(event, ms) {
                self.wake();
                return Wake;
            }
            return Ignore;
        }
        // Never pass an UP or MOVE into a new screen after the power key,
        // a timer or the screen saver consumed the contact's DOWN.
        if matches!(event, Touch::Down(..)) {
            self.forwarding = !saver;
            if saver { return DismissSaver; }
        }
        if !self.forwarding { return Ignore; }
        if matches!(event, Touch::Up(..) | Touch::Cancel) { self.forwarding = false; }
        Forward
    }

    pub fn may_draw(&self)->bool {self.lit || self.cover_due}
    pub fn submitted(&mut self){ self.cover_due=false; }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Touch::{Cancel, Down, Move, Up};
    use TouchRoute::{DismissSaver, Forward, Ignore, Wake};

    fn dark() -> Display {
        let mut d = Display::new();
        d.asleep();
        d.submitted();
        d
    }
    fn tap(d: &mut Display, t: u64, x: i32, y: i32) -> TouchRoute {
        assert_eq!(d.route_touch(&Down(x,y), t, true, false), Ignore);
        assert!(!d.may_draw());
        d.route_touch(&Up(x,y), t + 40, true, false)
    }

    #[test]
    fn disabled_means_no_touch_wake_or_stale_first_tap() {
        let mut d = dark();
        for t in [0, 100, 200, 300] {
            assert_eq!(d.route_touch(&Down(240,320), t, false, false), Ignore);
            assert_eq!(d.route_touch(&Up(240,320), t+40, false, false), Ignore);
            assert!(!d.may_draw());
        }
        assert_eq!(tap(&mut d, 400, 240, 320), Ignore);
        d.route_touch(&Down(240,320), 470, false, false);
        d.route_touch(&Up(240,320), 510, false, false);
        assert_eq!(tap(&mut d, 600, 240, 320), Ignore);
        d.wake();
        assert!(d.lit);
    }
    #[test]
    fn wake_only_on_second_completed_tap_and_no_click_through() {
        let mut d = dark();
        assert_eq!(tap(&mut d, 100, 224, 302), Ignore);
        assert_eq!(d.route_touch(&Down(232,312), 210, true, false), Ignore);
        assert_eq!(d.route_touch(&Move(237,311), 244, true, false), Ignore);
        assert!(!d.lit);
        assert_eq!(d.route_touch(&Up(237,311), 270, true, false), Wake);
        assert!(d.lit);
        assert_eq!(d.route_touch(&Up(237,311), 275, false, false), Ignore);
        assert_eq!(d.route_touch(&Down(237,311), 310, false, false), Forward);
        assert_eq!(d.route_touch(&Move(230,300), 326, false, false), Forward);
        assert_eq!(d.route_touch(&Up(230,300), 340, false, false), Forward);
    }
    #[test]
    fn double_tap_uses_radial_space_and_release_time_boundaries() {
        for (dt, x, y, expected) in [
            (59, 0, 0, Ignore), (60, 0, 0, Wake), (365, 72, 0, Wake),
            (366, 0, 0, Ignore), (135, 60, 60, Ignore), (235, 0, 73, Ignore),
        ] {
            let mut d = dark();
            assert_eq!(tap(&mut d, 0, 0, 0), Ignore);
            assert_eq!(tap(&mut d, dt, x, y), expected);
            if expected == Ignore {
                assert_eq!(tap(&mut d, dt+170, x, y), Wake);
            }
        }
    }
    #[test]
    fn invalid_contacts_clear_the_pair() {
        for events in [
            vec![(100, Down(220,230)), (350, Up(220,230))],
            vec![(100, Down(220,230)), (118, Move(280,295)), (154, Up(220,230))],
            vec![(100, Down(220,230)), (141, Up(245,230))],
            vec![(100, Down(220,230)), (135, Cancel)],
            vec![(100, Down(220,230)), (99, Up(220,230))],
            vec![(100, Down(-1,0)), (150, Up(-1,0))],
            vec![(100, Down(220,230)), (120, Move(i32::MIN,0)), (140, Up(220,230))],
        ] {
            let mut d = dark();
            assert_eq!(tap(&mut d, 0, 220, 230), Ignore);
            for (t, e) in events {
                assert_eq!(d.route_touch(&e, t, true, false), Ignore);
            }
            assert_eq!(tap(&mut d, 360, 220, 230), Ignore);
        }
    }
    #[test]
    fn report_loss_or_overlapping_fingers_cannot_complete_a_pair() {
        use crate::platform::evdev::{EV_SYN, EV_ABS, ABS_MT_TRACKING_ID};
        let mut d = dark();
        assert_eq!(tap(&mut d, 0, 100, 100), Ignore);
        d.observe_dark(EV_SYN, 3, 0);
        assert_eq!(tap(&mut d, 120, 100, 100), Ignore);
        d.observe_dark(EV_ABS, ABS_MT_TRACKING_ID, 1);
        d.observe_dark(EV_ABS, ABS_MT_TRACKING_ID, 2);
        assert_eq!(tap(&mut d, 240, 100, 100), Ignore);
        assert_eq!(tap(&mut d, 360, 100, 100), Ignore);
        assert_eq!(tap(&mut d, 480, 100, 100), Wake);
    }
    #[test]
    fn hardware_and_saver_consume_contacts_across_transitions() {
        let mut d = dark();
        assert_eq!(tap(&mut d, 0, 80, 90), Ignore);
        d.wake();
        d.asleep();
        d.submitted();
        assert_eq!(tap(&mut d, 140, 80, 90), Ignore);
        assert_eq!(d.route_touch(&Down(80,90), 210, true, false), Ignore);
        d.wake();
        assert_eq!(d.route_touch(&Up(80,90), 230, true, false), Ignore);
        assert_eq!(d.route_touch(&Down(80,90), 300, true, true), DismissSaver);
        assert_eq!(d.route_touch(&Up(80,90), 345, true, false), Ignore);
        assert_eq!(d.route_touch(&Down(80,90), 405, true, false), Forward);
        assert!(d.asleep());
        assert_eq!(d.route_touch(&Up(80,90), 430, true, false), Ignore);
    }

    #[test]
    fn dark_screen_cannot_be_spun_by_refresh_or_assets() {
        let mut d=Display::new();
        d.asleep();
        assert!(d.may_draw());
        d.submitted();
        for _ in 0..300 {
            assert!(!d.may_draw());
            let w=Wait{display:d.may_draw(),refresh:true,assets:true,
                timer_us:Some(0),..Default::default()};
            assert_eq!(w.micros(),200_000);
        }
        d.wake();
        assert!(d.may_draw());
        assert_eq!(Wait{display:d.lit,refresh:true,..Default::default()}.micros(),0);
    }
    #[test]
    fn dark_does_not_starve_hardware_deadlines() {
        let w=Wait{display:false,power_us:Some(61_000),volume_us:Some(22_000),..Default::default()};
        assert_eq!(w.micros(),22_000);
        assert_eq!(Wait{volume_us:None,..w}.micros(),61_000);
        assert_eq!(Wait{power_us:Some(0),..w}.micros(),0);
    }
    #[test]
    fn expiry_wakes_once_and_motion_uses_original_gate() {
        let idle=Wait{display:true,timer_us:Some(55_000),..Default::default()};
        assert_eq!(idle.micros(),55_000);
        assert_eq!(Wait{assets:true,..idle}.micros(),8_000);
        assert_eq!(Wait{refresh:true,..idle}.micros(),0);
        assert_eq!(Wait{refresh:true,gate_us:9400,..idle}.micros(),9400);
        assert_eq!(Wait{script:true,..idle}.micros(),2000);
    }
}
