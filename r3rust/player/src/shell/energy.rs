// Local-hour buckets. Wall time selects a bucket, elapsed time is monotonic.
// Four mutually exclusive states let us report time without estimating watts.
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Default)]
pub(crate) struct Activity {
    pub hours: BTreeMap<i64, [u32; 4]>,
    previous: Option<(u64, i64, usize)>,
    pending: u32,
}
impl Activity {
    pub fn tick(&mut self, now: u64, local: i64, lit: bool, playing: bool) -> bool {
        let state = 2 * (lit as usize) + playing as usize;
        let Some((then, wall, prev)) = self.previous.replace((now, local, state)) else {return false};
        let elapsed = now.saturating_sub(then).min(3600000) as u32;
        if elapsed == 0 || wall < 0 {return false}
        let hour = wall / 3600;
        let next = local.div_euclid(3600);
        // Split a normal hour boundary. Never fill gaps caused by editing
        // the clock or changing time zone with invented activity.
        let second = if next == hour+1 && (local-wall-elapsed as i64/1000).abs() <= 1 {
            elapsed.min((local.rem_euclid(3600)*1000) as u32)
        } else {0};
        for (stamp,ms) in [(hour,elapsed-second),(next,second)] {
            if ms==0 {continue}
            let bins = self.hours.entry(stamp).or_default();
            bins[prev] = (bins[prev]+ms).min(3600000);
        }
        if let Some(&latest)=self.hours.keys().next_back(){
            while self.hours.keys().next().is_some_and(|&h| h<=latest-192){ self.hours.pop_first(); }
        }
        self.pending+=elapsed;
        if self.pending >= 300000 || hour != next || (prev != state && self.pending>=10000) {
            self.pending=0;return true
        }
        false
    }
    pub fn encode(&self, s: &mut String) {
        for (hour,bins) in &self.hours {
            for (i,&ms) in bins.iter().enumerate(){
                if ms>0 {let _=writeln!(s,"^{hour}.{i}={ms}");}
            }
        }
    }
    pub fn load(&mut self,k:&str,ms:i32){
        let Some((h,i))=k.split_once('.') else{return};
        let (Ok(hour),Ok(index))=(h.parse::<i64>(),i.parse::<usize>()) else{return};
        if (0..8760000).contains(&hour) && index<4 && (1..=3600000).contains(&ms)
            && (self.hours.len()<192 || self.hours.contains_key(&hour)){
            self.hours.entry(hour).or_default()[index]=ms as u32;
        }
    }
    pub fn totals(&self, day:i64, filter:Option<i32>)->Option<[u32;4]> {
        let mut total=None;
        for (&hour,bins) in self.hours.range(day*24..day*24+24) {
            if filter.is_some_and(|n|hour%24!=n as i64){continue}
            let sums=total.get_or_insert([0u32;4]);
            for i in 0..4 {sums[i]+=bins[i];}
        }
        total
    }
}
#[derive(Clone,Copy)]
pub(crate) struct Day {
    pub levels:[Option<(i32,bool)>;24],
    pub used:Option<i32>,
}
pub(crate) fn days(history:&[(i64,i32,bool)],today:i64)->[Day;8]{
    let mut out=[Day{levels:[None;24],used:None};8];
    let mut prev=None;
    for &(ts,level,charging) in history {
        let index=ts.div_euclid(24)-today+7;
        if (0..8).contains(&index){
            let day=&mut out[index as usize];
            day.levels[ts.rem_euclid(24) as usize]=Some((level,charging));
            if let Some((last,old))=prev{
                if last+1==ts && !charging {
                    *day.used.get_or_insert(0)+=i32::max(0,old-level);
                }
            }
        }
        prev=Some((ts,level));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_screen_activity_across_midnight_and_clock_edits(){
        let mut a=Activity::default();
        a.tick(0,86399,true,true);
        a.tick(2000,86401,false,true);
        a.tick(62000,86461,false,false);
        a.tick(64000,100000,true,false);
        assert_eq!(a.totals(0,None),Some([0,0,0,1000]));
        assert_eq!(a.totals(1,Some(0)),Some([2000,60000,0,1000]));
        assert_eq!(a.totals(1,Some(1)),None);
        for hour in 30..240 {a.tick(hour*10000,hour as i64*3600,true,false);}
        assert_eq!(a.hours.len(),192);
    }
    #[test]
    fn missing_hours_and_charging_do_not_create_usage(){
        let stats=days(&[(23,92,false),(24,86,false),(25,88,true),(28,70,false),(29,65,false)],1);
        assert_eq!(stats[6].used,None);
        assert_eq!(stats[7].used,Some(11));
        assert_eq!(stats[7].levels[1],Some((88,true)));
        assert_eq!(stats[7].levels[2],None);
    }
}
