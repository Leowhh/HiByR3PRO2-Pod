//! UTC remains the board clock. Manual corrections affect only the player,
//! never filesystem timestamps, RTC registers, or monotonic sleep deadlines.
use super::{zones, Shell};
pub(crate) fn unix() -> i64 {
    unsafe { libc::time(std::ptr::null_mut()) as i64 }
}
fn month_days(y: i32, m: i32) -> i32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
pub(crate) fn step(p: &mut [i32; 6], field: usize, d: i32) {
    let lo = [2020, 1, 1, 0, 0, 0][field];
    let hi = [2040, 12, month_days(p[0], p[1]), 23, 59, 59][field];
    p[field] = (p[field] + d - lo).rem_euclid(hi - lo + 1) + lo;
    p[2] = p[2].min(month_days(p[0], p[1]));
}
pub(crate) fn parts(zone: i32, utc: i64) -> [i32; 6] {
    let t = utc + zones::offset(zone, utc) as i64;
    let mut days = t.div_euclid(86400);
    let mut y = 1970;
    while days < 0 {
        y -= 1;
        days += (337 + month_days(y, 2)) as i64;
    }
    loop {
        let n = (337 + month_days(y, 2)) as i64;
        if days < n {
            break;
        }
        days -= n;
        y += 1;
    }
    let mut m = 1;
    while days >= month_days(y, m) as i64 {
        days -= month_days(y, m) as i64;
        m += 1;
    }
    let s = t.rem_euclid(86400) as i32;
    [y, m, days as i32 + 1, s / 3600, s / 60 % 60, s % 60]
}
pub(crate) fn resolve(zone: i32, p: [i32; 6]) -> Option<i64> {
    let [y, m, d, h, min, s] = p;
    if !(2020..=2040).contains(&y) {
        return None;
    }
    let days = (1970..y).map(|year| 337 + month_days(year, 2)).sum::<i32>()
        + (1..m).map(|n| month_days(y, n)).sum::<i32>()
        + d
        - 1;
    let target = days as i64 * 86400 + (h * 3600 + min * 60 + s) as i64;
    // Prefer the first occurrence during a fall-back. Reject a spring gap.
    [target - 86400, target, target + 86400]
        .into_iter()
        .map(|t| target - zones::offset(zone, t) as i64)
        .filter(|&t| parts(zone, t) == p)
        .min()
}
pub(crate) fn labels(zone: i32, t: i64) -> (String, String) {
    let [_, m, d, h, min, _] = parts(zone, t);
    let day = (t + zones::offset(zone, t) as i64).div_euclid(86400);
    let w = ["日", "一", "二", "三", "四", "五", "六"][(day + 4).rem_euclid(7) as usize];
    (format!("{h:02}:{min:02}"), format!("{m}月{d}日 星期{w}"))
}
impl Shell {
    pub(crate) fn wall(&self) -> i64 {
        unix() + self.prefs.get("clockOffset") as i64
    }
    pub(crate) fn refresh_clock(&mut self) {
        (self.device.time, self.device.date_line) = labels(self.prefs.get("zone4"), self.wall());
        if self.prefs.get("autoTheme") == 1 && self.th.dark != self.night_time() {
            self.set_dark(self.night_time());
        }
    }
    pub(crate) fn clock_from_settings(&mut self, id: u8, now: u64) {
        self.parent_frame = None;
        self.route = super::Route::Clock;
        self.snap_cache.retain(|(r, _)| *r != super::Route::Clock);
        self.last_frames.retain(|(r, _)| *r != super::Route::Clock);
        self.with_app(self.route, |a, h| a.shortcut(h, id + 100, now));
    }
    pub fn clock_key(&mut self, key: u16) -> bool {
        if self.route != super::Route::Clock
            || self.lock > 0
            || self.sheet_p > 0
            || self.power.is_some()
            || self.saver_since.is_some()
            || self.surface.is_some()
            || self.detail.is_some()
        {
            return false;
        }
        self.with_app(self.route, |a, h| a.time_key(h, key))
            .unwrap_or(false)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leap_and_gap() {
        let mut a = [2024, 2, 29, 23, 59, 59];
        step(&mut a, 0, 1);
        assert_eq!(a, [2025, 2, 28, 23, 59, 59]);
        step(&mut a, 5, 1);
        assert_eq!(a[5], 0);
        assert!(resolve(9, [2026, 3, 8, 2, 30, 0]).is_none());
        let fold = [2026, 11, 1, 1, 30, 0];
        let t = resolve(9, fold).unwrap();
        assert_eq!(parts(9, t + 3600), fold);
        assert_eq!(labels(31, 0), ("08:00".into(), "1月1日 星期四".into()));
        for z in 0..48 {
            for a in [[2024, 2, 29, 11, 31, 7], [2040, 12, 31, 23, 59, 59]] {
                assert_eq!(parts(z, resolve(z, a).unwrap()), a);
            }
        }
    }
}
