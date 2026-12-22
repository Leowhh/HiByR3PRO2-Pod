//! Boot preferences, layout and equalizer persistence.

use crate::eq;

/// The UI mode lives in a tiny config file so it survives reboots.
pub(crate) fn load_dark() -> bool {
    match std::fs::read_to_string("/usr/data/r3dev/ui.conf") {
        Ok(s) => !s.contains("dark=0"),
        Err(_) => true,
    }
}

pub(crate) const DARK_PATH: &str = "/usr/data/r3dev/ui.conf";
pub(crate) const BACKUP: &str = "/usr/data/r3dev/backup-v1.txt";
pub(crate) const PREFS: &str = "/usr/data/r3dev/preferences-v1.txt";
pub(crate) const LYRIC_OFFSETS: &str = "/usr/data/r3dev/lyric-offsets-v1.txt";
pub(crate) const LISTS: &str = "/usr/data/r3dev/playlists-v1.txt";
pub(crate) const LIKES_PATH: &str = "/usr/data/r3dev/favorites.tsv";

pub(crate) const EQ_PATH: &str = "/usr/data/r3dev/eq.conf";

pub(crate) fn load_eq() -> (bool, [i8; eq::BANDS], usize) {
    let mut on = false;
    let mut gains = [0i8; eq::BANDS];
    let mut preamp = 0usize;
    if let Ok(s) = std::fs::read_to_string(EQ_PATH) {
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("on=") {
                on = v.trim() == "1";
            } else if let Some(v) = line.strip_prefix("pre=") {
                preamp = v.trim().parse().unwrap_or(0);
                if preamp >= eq::PREAMP_MODES.len() {
                    preamp = 0;
                }
            } else if let Some(v) = line.strip_prefix("g=") {
                for (i, tok) in v.trim().split(',').enumerate() {
                    if i < eq::BANDS {
                        gains[i] = eq::clamp_db(tok.trim().parse().unwrap_or(0));
                    }
                }
            }
        }
    }
    (on, gains, preamp)
}

pub(crate) fn eq_text(on: bool, gains: &[i8; eq::BANDS], preamp: usize) -> String {
    let mut s = if on {
        "on=1\n".to_string()
    } else {
        "on=0\n".to_string()
    };
    s.push_str(&format!("pre={}\n", preamp));
    s.push_str("g=");
    for (i, v) in gains.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&v.to_string());
    }
    s.push('\n');
    s
}

/// 桌面布局（小组件在上/在下、四个格子的顺序）也放在小配置里，重启后保留。
const HOME_CONF: &str = "/usr/data/r3dev/home.conf";

pub(crate) fn load_home_layout() -> Option<(bool, [usize; 4])> {
    let s = std::fs::read_to_string(HOME_CONF).ok()?;
    let mut bottom = false;
    let mut order: Option<[usize; 4]> = None;
    for line in s.lines() {
        if let Some(v) = line.strip_prefix("widget=") {
            bottom = v.trim() == "bottom";
        } else if let Some(v) = line.strip_prefix("order=") {
            let mut o = [0usize; 4];
            let mut seen = [false; 4];
            let mut ok = true;
            for (i, p) in v.split(',').take(4).enumerate() {
                match p.trim().parse::<usize>() {
                    Ok(n) if n < 4 && !seen[n] => {
                        o[i] = n;
                        seen[n] = true;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            // 必须是 0..4 的一个排列，否则整份配置当没写过。
            if ok && seen.iter().all(|v| *v) {
                order = Some(o);
            }
        }
    }
    order.map(|o| (bottom, o))
}

pub(crate) const GRID_CONF: &str = "/usr/data/r3dev/home-v2.conf";

use std::collections::BTreeMap;
// Persisted IDs must survive backup/restore. The retired ID 1 falls back to 0.
pub(crate) const PAPER_IDS: [i32; 5] = [0, 2, 3, 4, 5];
pub(crate) const QUICK: [(&str, &str); 17] = [
    ("蓝牙", "bluetooth"),
    ("Wi-Fi", "wifi"),
    ("听感", "wavePro"),
    ("均衡器", "eq"),
    ("定时", "moon"),
    ("播放顺序", "shuffle"),
    ("我喜欢", "heart"),
    ("锁屏", "lock"),
    ("声场", "fieldPro"),
    ("歌单", "libraryStack"),
    ("深色", "appearance"),
    ("播放设置", "playTune"),
    ("电池", "battery"),
    ("指示灯", "lampIO"),
    ("增益", "gainPro"),
    ("输出", "phones"),
    ("淡入淡出", "wavePro"),
];
pub(crate) const DEFAULT: [usize; 5] = [0, 1, 2, 3, 4];
pub(crate) const LOCK_PAPER_IDS: [i32; 2] = [0, 2];
pub(crate) struct Preferences {
    pub data: BTreeMap<String, i32>,
    pub quick: [usize; 5],
    pub sleep_until: u64,
    pub sleep_end: bool,
    pub sleep_shutdown: bool,
    pub sleep_effect: Option<bool>,
    pub audition: Option<u32>,
    pub ab: Option<(u32, Option<u32>)>,
    pub wheel: bool,
    pub wheel_angle: Option<i32>,
    pub wheel_delta: i32,
    pub history: Vec<(i64, i32, bool)>,
    pub day: usize,
    pub activity: super::energy::Activity,
    pub energy_hour: Option<i32>,
    pub energy_share: bool,
    pub photos: Vec<String>,
    pub listening: [u32; 7],
    pub listen_day: i64,
    listen_clock: Option<(u64, bool)>,
    listen_unsaved: u32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            data: BTreeMap::new(),
            quick: DEFAULT,
            sleep_until: 0,
            sleep_end: false,
            sleep_shutdown: false,
            sleep_effect: None,
            audition: None,
            ab: None,
            wheel: false,
            wheel_angle: None,
            wheel_delta: 0,
            history: vec![],
            day: 0,
            activity: Default::default(),
            energy_hour: None,
            energy_share: false,
            photos: Vec::new(),
            listening: [0; 7],
            listen_day: 0,
            listen_clock: None,
            listen_unsaved: 0,
        }
    }
}
impl Preferences {
    pub fn sleeping(&self) -> bool {
        self.sleep_end || self.sleep_until > 0
    }
    pub fn arm_sleep(&mut self, now: u64, minutes: u64, end: bool, shutdown: bool) {
        self.sleep_end = end;
        self.sleep_until = if minutes == 0 || end {
            0
        } else {
            now + minutes * 60_000
        };
        self.sleep_shutdown = shutdown && self.sleeping();
        if minutes > 0 {
            self.set("sleepMin", minutes as i32);
        }
        let preset = [0, 5, 10, 15, 30, 45, 60, 90]
            .iter()
            .position(|m| *m == minutes);
        self.set(
            "sleep",
            if end {
                -1
            } else {
                preset.map_or(-1, |i| i as i32)
            },
        );
    }
    pub fn get(&self, k: &str) -> i32 {
        self.data.get(k).copied().unwrap_or(match k {
            "zone4" => 31,
            "sleepMin" => 30,
            "limit" | "digital" => 85,
            "boot" => 20,
            "resume" => 2,
            "width" => 100,
            "step" | "filter" => 2,
            "percentage" | "lock" | "clock24" | "memory" | "dsdReceiver" => 1,
            "card" | "led" | "remote" | "standby" | "dacVol" => 1,
            "hz0" => 1,
            "hz1" => 3,
            "hz2" => 5,
            "hz3" => 7,
            "hz4" => 9,
            "q0" | "q1" | "q2" | "q3" | "q4" => 11,
            "rate" => 3,
            _ => 0,
        })
    }
    pub fn set(&mut self, k: &str, v: i32) {
        // Startup and backup restore both pass through here. ID 1 was the
        // retired blur in both lists. Retain all other valid on-disk IDs.
        let v = match k {
            "paper" if !PAPER_IDS.contains(&v) => 0,
            "lockPaper" if !LOCK_PAPER_IDS.contains(&v) => 0,
            _ => v,
        };
        self.data.insert(k.to_owned(), v);
    }
    pub fn quick_set(&mut self, i: usize, q: usize) {
        if q >= QUICK.len() || i >= 5 {
            return;
        }
        if let Some(j) = self.quick.iter().position(|n| *n == q) {
            self.quick.swap(i, j)
        } else {
            self.quick[i] = q
        }
    }
    pub fn encode(&self) -> String {
        use std::fmt::Write;
        let mut s = String::from("prefs1\n");
        for (k, v) in &self.data {
            if k == "gain" {
                continue;
            } // consent only for this physical connection
            let _ = writeln!(s, "{k}={v}");
        }
        for (i, q) in self.quick.iter().enumerate() {
            let _ = writeln!(s, "!{i}={q}");
        }
        if self.listen_day > 0 {
            for (i, ms) in self.listening.iter().enumerate() {
                let _ = writeln!(s, "#{}={}", self.listen_day - 6 + i as i64, ms);
            }
        }
        // Hex keys keep prefs1 readable by older builds and make '=' in a
        // path safe. Never persist an absolute path or an unbounded list.
        for path in self
            .photos
            .iter()
            .filter(|s| super::paths::image(s))
            .take(16)
        {
            s.push('~');
            for b in path.as_bytes() {
                let _ = write!(s, "{b:02x}");
            }
            s.push_str("=1\n");
        }
        self.activity.encode(&mut s);
        for (ts, p, c) in &self.history {
            let _ = writeln!(s, "@{ts}={}", p + if *c { 101 } else { 0 });
        }
        // 电量统计页的查看方式/选中日期/小时筛选需要跨重启保留。
        // '+' 前缀旧版本会忽略，不破坏 prefs1 兼容性。
        let _ = writeln!(s, "+day={}", self.day as i32);
        let _ = writeln!(s, "+hour={}", self.energy_hour.map_or(-1, |h| h as i32));
        let _ = writeln!(s, "+share={}", i32::from(self.energy_share));
        s
    }
    pub fn decode(s: &str) -> Option<Self> {
        let mut a = Self::default();
        let mut lines = s.lines();
        if lines.next() != Some("prefs1") {
            return None;
        }
        for l in lines {
            let (k, v) = l.split_once('=')?;
            let v: i32 = v.parse().ok()?;
            if let Some(key) = k.strip_prefix('~') {
                if v != 1
                    || a.photos.len() >= 16
                    || key.len() > 4096
                    || key.len() % 2 != 0
                    || !key.is_ascii()
                {
                    continue;
                }
                let bytes: Option<Vec<u8>> = (0..key.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&key[i..i + 2], 16).ok())
                    .collect();
                if let Some(p) = bytes.and_then(|b| String::from_utf8(b).ok()) {
                    if super::paths::image(&p) && !a.photos.contains(&p) {
                        a.photos.push(p)
                    }
                }
            } else if let Some(i) = k.strip_prefix('!') {
                a.quick_set(i.parse().ok()?, v as usize)
            } else if let Some(ts) = k.strip_prefix('#') {
                let day = ts.parse::<i64>().ok()?;
                if (1..=365000).contains(&day) && day >= a.listen_day {
                    a.roll_days(day);
                    a.listening[6] = v.clamp(0, 86400000) as u32;
                }
            } else if let Some(key) = k.strip_prefix('^') {
                a.activity.load(key, v);
            } else if let Some(ts) = k.strip_prefix('@') {
                if (0..=201).contains(&v) && a.history.len() < 192 {
                    let hour = ts.parse().ok()?;
                    if (0..8760000).contains(&hour) {
                        a.sample(hour, v % 101, v > 100);
                    }
                }
            } else if let Some(key) = k.strip_prefix('+') {
                match key {
                    "day" => a.day = v.clamp(0, 7) as usize,
                    "hour" => a.energy_hour = (0..=23).contains(&v).then_some(v),
                    "share" => a.energy_share = v != 0,
                    _ => {}
                }
            } else if k.len() <= 48 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                if k == "gain" {
                    continue;
                } // r121 stored a nonfunctional demo flag
                  // r118 exposed 4 as a fifth setting, which the OEM driver maps to 0.
                a.set(
                    k,
                    if k == "clockOffset" {
                        v
                    } else if k == "filter" && !(0..4).contains(&v) {
                        0
                    } else {
                        v.clamp(-20000, 20000)
                    },
                );
            }
        }
        Some(a)
    }
    fn roll_days(&mut self, day: i64) {
        let n = (day - self.listen_day).clamp(0, 7) as usize;
        self.listening.rotate_left(n);
        self.listening[7 - n..].fill(0);
        self.listen_day = day;
    }
    // Monotonic wall time, independent of seek, playback speed and track changes.
    // A clock correction to yesterday must not delete today's observations.
    pub fn listen_tick(&mut self, now: u64, day: i64, playing: bool) -> bool {
        let (prev, active) = self
            .listen_clock
            .replace((now, playing))
            .unwrap_or((now, false));
        if day < 1 || day + 6 < self.listen_day {
            return false;
        }
        if day > self.listen_day {
            self.roll_days(day);
        }
        if active {
            let index = 6 - (self.listen_day - day) as usize;
            let elapsed = now.saturating_sub(prev).min(86400000) as u32;
            self.listening[index] = (self.listening[index] + elapsed).min(86400000);
            self.listen_unsaved += elapsed;
        }
        if self.listen_unsaved >= 60000 || (!playing && self.listen_unsaved > 0) {
            self.listen_unsaved = 0;
            return true;
        }
        false
    }
    pub fn sample(&mut self, hour: i64, pct: i32, charging: bool) -> bool {
        if !(0..=100).contains(&pct) {
            return false;
        }
        let newest = self.history.last().map_or(hour, |v| hour.max(v.0));
        if hour <= newest - 192 {
            return false;
        }
        self.history.retain(|v| v.0 > newest - 192);
        match self.history.binary_search_by_key(&hour, |v| v.0) {
            Ok(i) => {
                let entry = &mut self.history[i];
                if entry.1 == pct && (entry.2 || !charging) {
                    return false;
                }
                entry.1 = pct;
                entry.2 |= charging;
            }
            Err(i) => self.history.insert(i, (hour, pct, charging)),
        }
        true
    }
}

impl Preferences {
    pub(crate) fn dac_settings(&self) -> crate::platform::dac::Settings {
        crate::platform::dac::Settings {
            nos: self.get("nos") == 1,
            filter: self.get("filter"),
            limit: self.get("limit"),
            dual_po: self.get("dualPo") == 1,
        }
    }
}
