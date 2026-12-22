//! Estimate the scan clock from successful blocking returns. This is a pacing
//! aid only. Never replace a raw measured presentation timestamp with a prediction.
pub const PERIOD_US: u64 = 16_234; // calibrated in the R3 Pro II 480x720 jzfb mode only

// Leave one short input collection window after every successful flip.
// The rest of the scan covers draw time and scheduler contention.
pub const HOME_LEAD_US:u64 = 13_500;

#[derive(Default,Debug,Clone,Copy)]
pub struct Phase { expected: Option<u64> }

impl Phase {
    pub fn reset(&mut self) { self.expected=None; }
    pub fn next(&self)->Option<u64> { self.expected }
    pub fn presented(&mut self, t: u64)->u64 {
        let Some(expected)=self.expected else {
            self.expected=Some(t+PERIOD_US);
            return t+PERIOD_US;
        };
        let k=t.saturating_sub(expected).saturating_add(PERIOD_US/2)/PERIOD_US;
        let predicted=expected.saturating_add(k.saturating_mul(PERIOD_US));
        let error=t as i64-predicted as i64;
        let phase = if k>=4 || error.abs()>5_000 {
            t
        } else {
            // A late wake is common on a single core. Avoid shifting the next
            // deadline by its jitter. Early evidence quickly fixes a late seed.
            let correction = if error< -350 {error} else {(error/8).clamp(-40,12)};
            (predicted as i64+correction) as u64
        };
        self.expected=Some(phase+PERIOD_US);
        phase+PERIOD_US
    }
    pub fn wait_us(&self,now:u64,lead:u64,initial_contact:bool)->u64{
        if initial_contact || lead==0 {return 0}
        self.expected.map(|v|v.saturating_sub(lead).saturating_sub(now).min(PERIOD_US)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn late_wake_must_not_shift_next_target(){
        let mut p=Phase::default();
        let a=100_000;
        let b=p.presented(a);
        assert_eq!(p.presented(b+2318),a+PERIOD_US*2+12);
        assert_eq!(p.wait_us(b+2318,11_000,false),2928);
        let c=p.presented(a+PERIOD_US*3);
        assert!(c.abs_diff(a+PERIOD_US*4)<20);
    }
    #[test]
    fn a_busy_desk_has_headroom_without_stalling_input_or_missing_a_late_wake(){
        let mut p=Phase::default();
        let t=1_000_000;
        let next=p.presented(t);
        assert_eq!(p.wait_us(t,HOME_LEAD_US,true),0);
        let pause=p.wait_us(t,HOME_LEAD_US,false);
        assert!(pause>0 && pause<3_000);
        assert_eq!(t+pause+HOME_LEAD_US,next);
        assert_eq!(p.wait_us(t+pause,HOME_LEAD_US,false),0);
        assert_eq!(p.wait_us(t+4_000,HOME_LEAD_US,false),0);
        assert_eq!(p.wait_us(next+2_000,HOME_LEAD_US,false),0);
        p.reset();
        assert_eq!(p.wait_us(t,HOME_LEAD_US,false),0);
    }
    #[test]
    fn contact_reacquisition_and_resume(){
        let mut p=Phase::default();
        assert_eq!(p.wait_us(0,4500,false),0);
        let b=p.presented(99_911);
        assert_eq!(p.wait_us(99_920,4500,true),0);
        assert_eq!(p.wait_us(b-2000,4500,false),0);
        assert_eq!(p.presented(b+9_000_000),b+9_000_000+PERIOD_US);
        p.reset();
        assert!(p.next().is_none());
    }
}
