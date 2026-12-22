//! One evdev stream, one coherent position per SYN_REPORT. No move queue.
use super::evdev::{InputEvent, ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_TRACKING_ID,
    BTN_TOUCH, EV_ABS, EV_KEY, EV_SYN};

#[derive(Debug, PartialEq)]
pub enum Touch {
    Down(i32, i32),
    Move(i32, i32),
    Up(i32, i32),
    Cancel,
}

#[derive(Default)]
pub struct Stream {
    x: Option<i32>,
    y: Option<i32>,
    start: bool,
    end: bool,
    last: Option<(i32, i32)>,
    dropped: bool,
}

impl Stream {
    // Hardware sleep can swallow a release. Preserve the axes because
    // evdev may omit unchanged coordinates on the next press.
    pub fn interrupt(&mut self) {
        *self = Self { x: self.x, y: self.y, ..Self::default() };
    }

    pub fn feed(&mut self, e: &InputEvent, absolute: bool, mut emit: impl FnMut(Touch)) {
        let report = (e.type_, e.code) == (EV_SYN, 0);
        if self.dropped {
            if report { self.dropped = false; }
            return;
        }
        match (e.type_, e.code) {
            (EV_SYN, 3) => { // SYN_DROPPED: never turn a lost release into a tap.
                if self.last.is_some() { emit(Touch::Cancel); }
                *self = Self { dropped: true, ..Self::default() };
            }
            (EV_ABS, ABS_MT_POSITION_X) => self.x = Some(e.value),
            (EV_ABS, ABS_MT_POSITION_Y) => self.y = Some(e.value),
            (EV_ABS, ABS_MT_TRACKING_ID) | (EV_KEY, BTN_TOUCH) => {
                let down = if e.type_ == EV_KEY { e.value != 0 } else { e.value >= 0 };
                if down {
                    if self.last.is_none() { self.start = true; }
                } else {
                    self.end = true;
                }
            }
            (EV_SYN, 0) => {
                if let (Some(x), Some(y)) = (self.x, self.y) {
                    if self.start {
                        self.start = false;
                        self.last = Some((x, y));
                        emit(Touch::Down(x, y));
                    } else if let Some((lx, ly)) = self.last {
                        let pos = if absolute { (x, y) } else {
                            (lx + (x - lx).clamp(-80, 80), ly + (y - ly).clamp(-80, 80))
                        };
                        if pos != (lx, ly) {
                            self.last = Some(pos);
                            emit(Touch::Move(pos.0, pos.1));
                        }
                    }
                    if self.end && self.last.is_some() {
                        emit(Touch::Up(x, y));
                        // Protocol B can suppress unchanged axes on the next
                        // contact. Only retain coordinates of a complete tap.
                        *self = Self { x: Some(x), y: Some(y), ..Self::default() };
                    }
                }
                // A late release after a panel reset is not a new tap.
                // Keep a complete axis pair even if there was no active DOWN.
                if self.end {
                    if self.x.is_some() && self.y.is_some() { self.interrupt(); }
                    else { *self = Self::default(); }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Touch::*;
    const START: (u16,u16,i32) = (EV_ABS, ABS_MT_TRACKING_ID, 1);
    const END: (u16,u16,i32) = (EV_ABS, ABS_MT_TRACKING_ID, -1);
    const SYN: (u16,u16,i32) = (EV_SYN, 0, 0);
    fn x(v: i32) -> (u16,u16,i32) { (EV_ABS, ABS_MT_POSITION_X, v) }
    fn y(v: i32) -> (u16,u16,i32) { (EV_ABS, ABS_MT_POSITION_Y, v) }
    fn replay(events: &[(u16,u16,i32)], absolute: bool) -> Vec<Touch> {
        let mut stream = Stream::default();
        let mut out = vec![];
        for batch in events.chunks(256) {
            for &(type_, code, value) in batch {
                stream.feed(&InputEvent { tv_sec: 1, tv_usec: 0, type_, code, value },
                    absolute, |t| out.push(t));
            }
        }
        assert!(stream.last.is_none() && !stream.start && !stream.end);
        out
    }

    #[test]
    fn panel_interrupt_abandons_contact_but_keeps_evdev_axes() {
        let mut stream=Stream::default();
        let mut events=Vec::new();
        for batch in [vec![START,x(120),y(100),SYN], vec![END,SYN,START,SYN,END,SYN]] {
            stream.interrupt();
            for (type_,code,value) in batch {
                let mut ev: InputEvent = unsafe {std::mem::zeroed()};
                ev.type_=type_;ev.code=code;ev.value=value;
                stream.feed(&ev,true,|t|events.push(t));
            }
        }
        assert_eq!(events, [Touch::Down(120,100),Touch::Down(120,100),Touch::Up(120,100)]);
    }

    #[test]
    fn split_axes_duplicate_keys_and_final_move_before_one_up() {
        let events = [START,x(10),SYN,END,SYN,START,y(1),SYN,(EV_KEY,BTN_TOUCH,1),x(20),
            SYN,SYN,x(220),SYN,x(12),END,(EV_KEY,BTN_TOUCH,0),SYN,SYN];
        assert_eq!(replay(&events,true), [Down(20,1),Move(220,1),Move(12,1),Up(12,1)]);
        assert_eq!(replay(&events,false)[1], Move(100,1));
    }

    #[test]
    fn unchanged_axes_across_taps_remain_valid_without_an_extra_syn() {
        let events = [START,x(50),y(70),SYN,END,SYN,SYN,START,y(90),SYN,END,SYN,
                      START,SYN,END,SYN];
        assert_eq!(replay(&events,true), [Down(50,70),Up(50,70),Down(50,90),
            Up(50,90),Down(50,90),Up(50,90)]);
    }

    #[test]
    fn hundred_moves_cross_read_limit_no_truncation_or_pending_samples() {
        let mut events = vec![x(0),START,y(0),SYN];
        for i in 1..=100 { events.extend([x(i),y(i*5),SYN]); }
        events.extend([END,SYN]);
        let out = replay(&events,true);
        assert_eq!(out.len(),102);
        for i in 1..=100 { assert_eq!(out[i as usize],Move(i,i*5)); }
        assert_eq!(out[101],Up(100,500));
    }

    #[test]
    fn lost_report_cancels_without_click_and_resyncs() {
        let events = [START,x(1),y(2),SYN,(EV_SYN,3,0),END,SYN,START,x(3),y(4),SYN,END,SYN];
        assert_eq!(replay(&events,true), [Down(1,2),Cancel,Down(3,4),Up(3,4)]);
    }
}
