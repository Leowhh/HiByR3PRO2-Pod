//! R3 Pro II: the Goodix framebuffer notifier samples gesture_sw on
//! both suspend AND resume. Keep it unchanged throughout a blank cycle.
use super::{io::read_trim, framebuffer::{FBIOBLANK, FB_BLANK_UNBLANK}};
use std::os::raw::c_int;

const GESTURE: &str = "/sys/bus/i2c/devices/1-0014/gesture_sw";
const POWERDOWN: c_int = 4;

trait Driver {
    fn select(&mut self, gesture: bool) -> bool;
    fn blank(&mut self, sleep: bool) -> bool;
}

struct Framebuffer(c_int);

impl Driver for Framebuffer {
    fn select(&mut self, gesture: bool) -> bool {
        // The driver's store method matches "on", NOT "1". Its show
        // method returns "1" or "0". A failed verification leaves fb on.
        let want = if gesture { "1" } else { "0" };
        if read_trim(GESTURE).as_deref() != Some(want) {
            let token = if gesture { "on\n" } else { "off\n" };
            if std::fs::write(GESTURE, token).is_err() { return false; }
        }
        read_trim(GESTURE).as_deref() == Some(want)
    }

    fn blank(&mut self, sleep: bool) -> bool {
        let level = if sleep { POWERDOWN } else { FB_BLANK_UNBLANK };
        unsafe { libc::ioctl(self.0, FBIOBLANK as _, level) == 0 }
    }
}

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
enum Mode {
    #[default]
    Running,   // Also used for r139 software fallback on unsupported panels.
    Off,
    Doze,
    Recovery,
}

#[derive(Default)]
pub struct Panel {
    mode: Mode,
    gesture_down: bool,
}

impl Panel {
    pub fn suspended(&self) -> bool { self.mode != Mode::Running }

    pub fn mode_name(&self) -> &'static str {
        match self.mode {
            Mode::Running => "running",
            Mode::Off => "off",
            Mode::Doze => "doze",
            Mode::Recovery => "recovery",
        }
    }

    pub fn sleep(&mut self, fd: c_int, gesture: bool) {
        self.suspend(&mut Framebuffer(fd), gesture);
        if self.mode == Mode::Running {
            eprintln!("panel: hardware sleep unavailable, using backlight-only policy");
        }
    }

    fn suspend(&mut self, drv: &mut impl Driver, gesture: bool) {
        if self.suspended() || !drv.select(gesture) { return; }
        self.gesture_down = false;
        if drv.blank(true) {
            self.mode = if gesture {Mode::Doze} else {Mode::Off};
        } else {
            // A failing notifier can already have changed the panel.
            self.mode = Mode::Recovery;
            self.restore(drv);
        }
    }

    fn restore(&mut self, drv: &mut impl Driver) -> bool {
        self.gesture_down = false;
        if !self.suspended() { return true; }
        for _ in 0..2 {
            if drv.blank(false) {
                self.mode = Mode::Running;
                return true;
            }
        }
        // Leave the light off. A subsequent power key can retry safely.
        self.mode = Mode::Recovery;
        false
    }

    pub fn resume(&mut self, fd: c_int) -> bool {
        let ok = self.restore(&mut Framebuffer(fd));
        if !ok { eprintln!("panel: unblank failed, power key can retry"); }
        ok
    }

    // Goodix sends a KEY_POWER press/release for an accepted gesture.
    // This is a wake request only. Never feed it to physical key handling.
    pub fn gesture_key(&mut self, value: i32, allowed: bool) -> bool {
        if !allowed || self.mode != Mode::Doze {
            self.gesture_down = false;
            return false;
        }
        match value {
            1 => { self.gesture_down = true; false }
            0 => std::mem::take(&mut self.gesture_down),
            _ => false,
        }
    }

    pub fn cancel_key(&mut self) { self.gesture_down = false; }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct TestDriver {
        operations: Vec<&'static str>,
        bad_switch: bool,
        bad_suspend: bool,
        bad_resume: u32,
    }
    impl Driver for TestDriver {
        fn select(&mut self, gesture: bool) -> bool {
            self.operations.push(if gesture { "on" } else { "off" });
            !self.bad_switch
        }
        fn blank(&mut self, sleep: bool) -> bool {
            self.operations.push(if sleep { "blank" } else { "unblank" });
            if sleep {return !self.bad_suspend;}
            if self.bad_resume == 0 {return true;}
            self.bad_resume -= 1;
            false
        }
    }
    #[test]
    fn sets_mode_while_awake_and_never_reprograms_a_sleeping_chip() {
        let mut d = TestDriver::default();
        let mut p = Panel::default();
        p.suspend(&mut d, true);
        p.suspend(&mut d, false);
        assert_eq!(p.mode,Mode::Doze);
        assert!(p.restore(&mut d));
        assert!(p.restore(&mut d));
        p.suspend(&mut d, false);
        assert_eq!(p.mode,Mode::Off);
        assert!(p.restore(&mut d));
        assert_eq!(d.operations,["on","blank","unblank","off","blank","unblank"]);
    }
    #[test]
    fn only_a_complete_authorized_doze_key_can_wake_once() {
        let mut d = TestDriver::default();
        let mut p = Panel::default();
        for mode in [Mode::Running, Mode::Off, Mode::Recovery] {
            p.mode = mode;
            assert!(!p.gesture_key(1,true));
            assert!(!p.gesture_key(0,true));
        }
        p.mode = Mode::Doze;
        assert!(!p.gesture_key(0,true));
        assert!(!p.gesture_key(1,true));
        p.cancel_key();
        assert!(!p.gesture_key(0,true));
        assert!(!p.gesture_key(1,true));
        assert!(!p.gesture_key(0,false));
        assert!(!p.gesture_key(1,true));
        assert!(!p.gesture_key(2,true));
        assert!(p.gesture_key(0,true));
        assert!(!p.gesture_key(0,true));
        assert!(!p.gesture_key(1,true));
        assert!(p.restore(&mut d));
        p.suspend(&mut d,true);
        assert!(!p.gesture_key(0,true));
    }
    #[test]
    fn failed_switch_or_blank_preserves_software_fallback() {
        let mut p = Panel::default();
        let mut d = TestDriver {bad_switch:true,..Default::default()};
        p.suspend(&mut d,true);
        assert!(!p.suspended());
        assert_eq!(d.operations,["on"]);
        d.bad_switch=false;
        d.bad_suspend=true;
        p.suspend(&mut d,false);
        assert!(!p.suspended());
        assert_eq!(d.operations,["on","off","blank","unblank"]);
    }
    #[test]
    fn failed_unblank_can_be_retried_without_wrong_gesture_setting() {
        let mut p = Panel::default();
        let mut d = TestDriver {bad_resume:2,..Default::default()};
        p.suspend(&mut d,true);
        assert!(!p.restore(&mut d));
        assert_eq!(p.mode,Mode::Recovery);
        assert!(!p.gesture_key(1,true));
        assert!(!p.gesture_key(0,true));
        assert!(p.restore(&mut d));
        assert_eq!(d.operations,["on","blank","unblank","unblank","unblank"]);
    }
}
