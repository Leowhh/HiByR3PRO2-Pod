use crate::canvas::Pixel;
use super::*;
use std::collections::BTreeMap;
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
    ("指示灯","lampIO"),
    ("增益","gainPro"),
    ("输出","phones"),
    ("淡入淡出","wavePro"),
];
pub(crate) const DEFAULT: [usize; 5] = [0, 1, 2, 3, 4];
pub(crate) const LOCK_PAPER_IDS: [i32; 2] = [0, 2];
pub(crate) type Key = (String, u32);
#[derive(Default, Clone)]
pub(crate) struct List {
    pub name: String,
    pub entries: Vec<Key>,
}
pub(crate) fn key(t: &Track) -> Key {
    (t.path.clone(), t.start_ms)
}
#[derive(Default)]
pub(crate) struct Collection {
    pub added: Vec<Key>,
    pub lists: Vec<List>,
    pub ratings:BTreeMap<Key,u8>,
    pub rating_revision:u64,
    pub lyric_steps:BTreeMap<Key,i8>,
    pub plays: BTreeMap<Key, (u32, u64)>,
    serial: u64,
}
impl Collection {
    // r126 rejects an entire lists1 file if it encounters an unknown row.
    // Keep per-track timing separate and avoid re-encoding lists on each tap.
    pub fn encode_offsets(&self)->String {
        use std::fmt::Write;
        let mut text=String::from("lyrics1\n");
        for ((path,start),n) in &self.lyric_steps {
            if !path.contains(['\r','\n','\0']) {
                let _=writeln!(text,"{n}\t{start}\t{path}");
            }
        }
        text
    }
    pub fn load_offsets(&mut self,text:&str)->bool{
        let mut rows=text.lines();
        if rows.next()!=Some("lyrics1"){return false}
        let mut steps=BTreeMap::new();
        for line in rows{
            let mut row=line.splitn(3,'\t');
            let Some(n @ -30..=30)=row.next().and_then(|v|v.parse::<i8>().ok()) else{return false};
            let Some(start)=row.next().and_then(|v|v.parse::<u32>().ok()) else{return false};
            let Some(path)=row.next().filter(|s|!s.is_empty()) else{return false};
            if n!=0 {steps.insert((path.into(),start),n);}
        }
        self.lyric_steps=steps;
        true
    }
    pub fn toggle_rating(&mut self,k:Key,n:u8){
        if !(1..=5).contains(&n){return}
        if self.ratings.get(&k)==Some(&n){self.ratings.remove(&k);}else{self.ratings.insert(k,n);}
        self.rating_revision=self.rating_revision.wrapping_add(1);
    }
    // A scan is one batch. Preserve scan order within it, and keep older
    // batches behind newly discovered songs even if the library is re-sorted.
    pub fn scan_delta(&mut self, prev: &[Track], next: &[Track]) -> bool {
        if next.is_empty() {
            return false;
        }
        let known = prev
            .iter()
            .map(|t| (t.path.as_str(), t.start_ms))
            .collect::<std::collections::BTreeSet<_>>();
        let mut added = next
            .iter()
            .filter(|t| !known.contains(&(t.path.as_str(), t.start_ms)))
            .take(200)
            .map(key)
            .collect::<Vec<_>>();
        if added.is_empty() {
            return false;
        }
        let batch = added
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        added.extend(
            self.added
                .iter()
                .filter(|k| !batch.contains(k))
                .take(200 - added.len())
                .cloned(),
        );
        if added == self.added {
            return false;
        }
        self.added = added;
        true
    }
    pub fn record(&mut self, t: &Track) {
        self.serial = self.serial.saturating_add(1);
        let e = self.plays.entry(key(t)).or_default();
        e.0 = e.0.saturating_add(1);
        e.1 = self.serial;
    }
    pub fn encode(&self) -> String {
        use std::fmt::Write;
        let mut out = "lists1\n".to_string();
        for (path, start) in &self.added {
            if !path.contains(['\r', '\n']) {
                let _ = writeln!(out, "A\t{start}\t{path}");
            }
        }
        for ((path, start), (n, last)) in &self.plays {
            if !path.contains(['\r', '\n']) {
                let _ = writeln!(out, "P\t{n}\t{last}\t{start}\t{path}");
            }
        }
        for ((path,start),n) in &self.ratings {
            if !path.contains(['\r','\n']) {let _=writeln!(out,"R\t{n}\t{start}\t{path}");}
        }
        for l in &self.lists {
            let _ = writeln!(out, "L\t{}", l.name);
            for (path, start) in &l.entries {
                if !path.contains(['\r', '\n']) {
                    let _ = writeln!(out, "T\t{start}\t{path}");
                }
            }
        }
        out
    }
    pub fn decode(s: &str) -> Option<Self> {
        let mut it = s.lines();
        if it.next() != Some("lists1") {
            return None;
        }
        let mut a = Self::default();
        for line in it {
            let (kind, rest) = line.split_once('\t')?;
            match kind {
                "L" if !rest.is_empty() => a.lists.push(List {
                    name: rest.into(),
                    entries: vec![],
                }),
                "A" => {
                    let (start, path) = rest.split_once('\t')?;
                    if a.added.len() < 200 {
                        a.added.push((path.into(), start.parse().ok()?));
                    }
                }
                "T" => {
                    let (start, path) = rest.split_once('\t')?;
                    a.lists
                        .last_mut()?
                        .entries
                        .push((path.into(), start.parse().ok()?));
                }
                "R" => {
                    let mut fields=rest.splitn(3,'\t');
                    let rating:u8=fields.next()?.parse().ok()?;
                    let start=fields.next()?.parse().ok()?;
                    if (1..=5).contains(&rating){a.ratings.insert((fields.next()?.into(),start),rating);}
                }
                "P" => {
                    let mut r = rest.splitn(4, '\t');
                    let n = r.next()?.parse().ok()?;
                    let last = r.next()?.parse().ok()?;
                    let start = r.next()?.parse().ok()?;
                    let path = r.next()?;
                    a.serial = a.serial.max(last);
                    a.plays.insert((path.into(), start), (n, last));
                }
                _ => return None,
            }
        }
        Some(a)
    }
}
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
            activity:Default::default(),energy_hour:None,energy_share:false,
            photos: Vec::new(),
            listening: [0;7], listen_day: 0,listen_clock: None,listen_unsaved: 0,
        }
    }
}
impl Preferences {
    pub fn sleeping(&self) -> bool { self.sleep_end || self.sleep_until>0 }
    pub fn arm_sleep(&mut self, now:u64, minutes:u64, end:bool, shutdown:bool){
        self.sleep_end=end;
        self.sleep_until=if minutes==0||end {0} else {now+minutes*60_000};
        self.sleep_shutdown=shutdown && self.sleeping();
        if minutes>0 {self.set("sleepMin",minutes as i32);}
        let preset=[0,5,10,15,30,45,60,90].iter().position(|m|*m==minutes);
        self.set("sleep",if end {-1} else {preset.map_or(-1,|i|i as i32)});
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
            "paper" if !super::artwork::PAPER_IDS.contains(&v) => 0,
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
            if k=="gain" {continue;} // consent only for this physical connection
            let _ = writeln!(s, "{k}={v}");
        }
        for (i, q) in self.quick.iter().enumerate() {
            let _ = writeln!(s, "!{i}={q}");
        }
        if self.listen_day>0 {
            for (i,ms) in self.listening.iter().enumerate(){
                let _=writeln!(s,"#{}={}",self.listen_day-6+i as i64,ms);
            }
        }
        // Hex keys keep prefs1 readable by older builds and make '=' in a
        // path safe. Never persist an absolute path or an unbounded list.
        for path in self.photos.iter().filter(|s|super::selection::image(s)).take(16) {
            s.push('~');
            for b in path.as_bytes(){let _=write!(s,"{b:02x}");}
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
            if let Some(key)=k.strip_prefix('~') {
                if v!=1 || a.photos.len()>=16 || key.len()>4096 || key.len()%2!=0 || !key.is_ascii(){continue}
                let bytes:Option<Vec<u8>>=(0..key.len()).step_by(2)
                    .map(|i|u8::from_str_radix(&key[i..i+2],16).ok()).collect();
                if let Some(p)=bytes.and_then(|b|String::from_utf8(b).ok()) {
                    if super::selection::image(&p) && !a.photos.contains(&p){a.photos.push(p)}
                }
            } else if let Some(i) = k.strip_prefix('!') {
                a.quick_set(i.parse().ok()?, v as usize)
            } else if let Some(ts)=k.strip_prefix('#'){
                let day=ts.parse::<i64>().ok()?;
                if (1..=365000).contains(&day) && day>=a.listen_day {
                    a.roll_days(day); a.listening[6]=v.clamp(0,86400000)as u32;
                }
            } else if let Some(key) = k.strip_prefix('^') {
                a.activity.load(key,v);
            } else if let Some(ts) = k.strip_prefix('@') {
                if (0..=201).contains(&v) && a.history.len() < 192 {
                    let hour = ts.parse().ok()?;
                    if (0..8760000).contains(&hour){a.sample(hour,v%101,v>100);}
                }
            } else if let Some(key) = k.strip_prefix('+') {
                match key {
                    "day" => a.day = v.clamp(0, 7) as usize,
                    "hour" => a.energy_hour = (0..=23).contains(&v).then_some(v),
                    "share" => a.energy_share = v != 0,
                    _ => {}
                }
            } else if k.len() <= 48 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                if k=="gain" {continue;} // r121 stored a nonfunctional demo flag
                // r118 exposed 4 as a fifth setting, which the OEM driver maps to 0.
                a.set(k, if k=="clockOffset" {v} else if k=="filter" && !(0..4).contains(&v){0}else{v.clamp(-20000, 20000)});
            }
        }
        Some(a)
    }
    fn roll_days(&mut self,day:i64) {
        let n=(day-self.listen_day).clamp(0,7)as usize;
        self.listening.rotate_left(n);
        self.listening[7-n..].fill(0);
        self.listen_day=day;
    }
    // Monotonic wall time, independent of seek, playback speed and track changes.
    // A clock correction to yesterday must not delete today's observations.
    pub fn listen_tick(&mut self,now:u64,day:i64,playing:bool)->bool {
        let (prev,active)=self.listen_clock.replace((now,playing)).unwrap_or((now,false));
        if day<1 || day+6<self.listen_day {return false;}
        if day>self.listen_day {self.roll_days(day);}
        if active {
            let index=6-(self.listen_day-day)as usize;
            let elapsed=now.saturating_sub(prev).min(86400000)as u32;
            self.listening[index]=(self.listening[index]+elapsed).min(86400000);
            self.listen_unsaved+=elapsed;
        }
        if self.listen_unsaved>=60000 || (!playing && self.listen_unsaved>0) {
            self.listen_unsaved=0;return true;
        }
        false
    }
    pub fn sample(&mut self, hour: i64, pct: i32, charging: bool) -> bool {
        if !(0..=100).contains(&pct) {
            return false;
        }
        let newest=self.history.last().map_or(hour,|v|hour.max(v.0));
        if hour<=newest-192{return false}
        self.history.retain(|v|v.0>newest-192);
        match self.history.binary_search_by_key(&hour,|v|v.0){
            Ok(i)=>{
                let entry=&mut self.history[i];
                if entry.1==pct && (entry.2 || !charging){return false}
                entry.1=pct;
                entry.2|=charging;
            }
            Err(i)=>self.history.insert(i,(hour,pct,charging)),
        }
        true
    }
}
impl Shell {
    pub fn save_prefs(&mut self) {
        self.actions.push(Action::Preferences(self.prefs.encode()));
    }
    pub fn save_offsets(&mut self) {
        self.actions.push(Action::LyricOffsets(self.collection.encode_offsets()));
    }
    pub fn save_lists(&mut self) {
        self.actions
            .push(Action::Collections(self.collection.encode()));
    }
    pub fn cap(&self) -> i32 {
        self.prefs.get(if self.device.wireless.is_some(){"digital"}else{"limit"}).clamp(0, 100)
    }
    pub fn mode(&self) -> i32 {
        if self.shuffle {
            2
        } else {
            match self.repeat {
                Repeat::Off => 0,
                Repeat::One => 1,
                Repeat::All => 3,
            }
        }
    }
    pub fn set_mode(&mut self, n: i32) {
        self.shuffle = n == 2;
        self.repeat = match n {
            0 => Repeat::Off,
            1 => Repeat::One,
            _ => Repeat::All,
        };
    }
    pub(crate) fn finish_sleep(&mut self) {
        self.prefs.sleep_effect=Some(self.prefs.sleep_shutdown && !self.device.plugged && !self.device.charging);
        self.prefs.arm_sleep(0,0,false,false);
        self.prefs.audition=None;
        self.prefs.ab=None;
        // A CUE boundary can be inside an active PCM stream. Never toggle at EOF.
        self.submit(Command::Pause);
        self.playback.playing=false;
        self.show_toast("睡眠定时已结束".into());
    }
    pub fn preference_tick(&mut self, now: u64) -> bool {
        if self.prefs.sleep_until > 0 && now >= self.prefs.sleep_until {
            self.finish_sleep();
            return true;
        }
        if self.route != Route::Settings {
            if self.last_lab {crate::eq::monitor(None);self.last_lab=false;}
            self.prefs.audition = None
        }
        if self.route==Route::Settings{self.last_lab=true;}
        let segment = self
            .prefs
            .audition
            .map(|a| (a, Some(a + 8)))
            .or(self.prefs.ab);
        if let Some((a, Some(b))) = segment {
            if self.playback.playing
                && self.playback.rate > 0
                && self.playback.pos / self.playback.rate >= b
                && self.seek_hold.is_none()
            {
                self.seek_sec(a);
                return true;
            }
        }
        false
    }
    pub(crate) fn night_time(&self)->bool{
        self.device.time.split_once(':').and_then(|(hour,_)|hour.parse::<u8>().ok()).map_or(self.th.dark,|hour|!(7..19).contains(&hour))
    }
    pub fn play_key_held(&mut self,now:u64){
        if self.power.is_some() || self.input.active(){return;}
        if self.prefs.get("holdStyle")==1 {self.toggle_like();return;}
        if self.lock>0{return;}
        self.cancel_touch();
        match self.prefs.get("holdStyle"){
            n @ (2|3)=>{
                let target=if n==2{7}else{34};
                if self.route==Route::NowPlaying {self.from_player(Route::Settings,target,now);}
                else{self.jump(Route::Settings,target,now);}
            }
            _=>{self.prefs.wheel=false;self.open_sheet(now);}
        }
    }
    pub fn linked(&self, route:Route)->bool { self.player_link.is_some_and(|(r,_)|r==route) }
    pub fn from_player(&mut self, route:Route,id:u8,now:u64){
        let origin=self.modal_from;
        self.jump(route,id,now);
        self.player_link=Some((route,origin));
    }
    pub fn return_player(&mut self){
        if let Some((_,origin))=self.player_link.take(){
            self.parent_frame=None;
            self.route=Route::NowPlaying;
            self.modal_from=origin;
            self.modal_p=1024;
            self.modal_anim=None;
            self.snap_cache.clear();
        }
    }
    pub fn jump(&mut self, route: Route, id: u8, now: u64) {
        self.player_link=None;
        self.prefs.audition = None;
        self.sheet_p = 0;
        self.sheet_anim = None;
        self.surface = None;
        self.modal_p = 0;
        self.modal_anim = None;
        self.route = route;
        self.snap_cache.retain(|(r, _)| *r != route);
        self.last_frames.retain(|(r, _)| *r != route);
        self.with_app(route, |a, h| a.shortcut(h, id, now));
    }
}

impl Shell {
    pub(crate) fn accent(&self) -> Pixel {
        match self.prefs.get("accent") {
            1 => rgb(32, 135, 247),
            2 => rgb(12, 173, 132),
            3 => rgb(235, 57, 96),
            _ => rgb(255, 91, 34),
        }
    }
    pub(crate) fn make_backup(&mut self) {
        let mut likes = String::new();
        for (path, times) in &self.favorites {
            for ms in times {
                likes.push_str(&format!("{ms}\t{path}\n"));
            }
        }
        let mut text = [self.prefs.encode(), self.collection.encode(), likes].join("\0");
        text.push('\0');
        text.push_str(&self.collection.encode_offsets());
        if let Some(grid)=self.with_app(Route::Home,|a,_|a.saved_grid()).flatten(){
            text.push('\0');text.push_str(&grid);
        }
        self.backup = Some(text.clone());
        self.push_action(Action::Backup(text));
        self.show_toast("已提交本机备份".into())
    }
    pub(crate) fn restore_backup(&mut self) {
        let parts = self
            .backup
            .as_deref()
            .unwrap_or("")
            .split('\0')
            .collect::<Vec<_>>();
        if let [prefs, lists, likes, extra @ ..] = parts.as_slice() {
            if let (Some(p), Some(mut c)) = (Preferences::decode(prefs), Collection::decode(lists)) {
                if extra.len()>2 || extra.first().is_some_and(|text|!c.load_offsets(text)){
                    self.show_toast("备份中的歌词偏移损坏".into());
                    return;
                }
                let s = likes.to_string();
                if let Some(grid)=extra.get(1).map(|g|g.to_string()){
                    if !self.restore_grid(&grid){
                        self.show_toast("备份中的主屏布局损坏".into());return;
                    }
                    self.push_action(Action::HomeLayout(grid));
                }
                let restored_bright = p
                    .data
                    .get("brightness")
                    .copied()
                    .filter(|v| (5..=100).contains(v))
                    .unwrap_or(self.brightness.clamp(5, 100));
                self.prefs = p;
                self.prefs.set("brightness", restored_bright);
                self.collection = c;
                self.restore_favorites(&s);
                self.save_prefs();
                self.save_lists();
                self.save_offsets();
                self.push_action(Action::Favorites(s));
                self.set_vol(self.vol.min(self.cap()));
                self.set_bright(restored_bright);
                self.with_live_app(Route::Library, |a, h| a.shortcut(h, 17, 0));
                self.push_action(Action::Theme(self.th.dark));
                self.show_toast("已恢复本机备份".into());
                return;
            }
        }
        self.show_toast("没有可用的本机备份".into())
    }
    pub(crate) fn clock_label(&self) -> String {
        let s = &self.device.time;
        if self.prefs.get("clock24") == 0 {
            if let Some((hour, minute)) = s.split_once(':') {
                if let Ok(v) = hour.parse::<u32>() {
                    return format!(
                        "{}:{} {}",
                        (v + 11) % 12 + 1,
                        minute,
                        if v < 12 { "AM" } else { "PM" }
                    );
                }
            }
        }
        s.clone()
    }
}

#[test]
fn retired_wallpaper_ids_migrate_on_load_and_restore_without_renumbering() {
    let old = "prefs1\npaper=1\nlockPaper=1\n";
    let p = Preferences::decode(old).unwrap();
    assert_eq!((p.get("paper"), p.get("lockPaper")), (0, 0));

    let mut h = Shell::new();
    h.prefs.set("paper", 3);
    h.prefs.set("lockPaper", 2);
    h.backup = Some(format!("{old}\0lists1\n\0"));
    h.restore_backup();
    assert_eq!((h.prefs.get("paper"), h.prefs.get("lockPaper")), (0, 0));
    for id in [0, 2, 3, 4, 5] {
        let text = format!("prefs1\npaper={id}\nlockPaper=2\n");
        let p = Preferences::decode(&text).unwrap();
        let saved = Preferences::decode(&p.encode()).unwrap();
        assert_eq!((saved.get("paper"), saved.get("lockPaper")), (id, 2));
    }
}

#[test]
fn lyric_offsets_leave_old_playlists_intact_and_restore_atomically(){
    let mut h=Shell::new();
    let k=("/music/one\tpart.ape".to_string(),43000u32);
    h.collection.toggle_rating(k.clone(),4);
    let old=h.collection.encode();
    h.make_backup();
    let backup=h.backup.clone();
    h.collection.lyric_steps.insert(k.clone(),-8);
    assert_eq!(old,h.collection.encode());
    assert!(!h.collection.load_offsets("lyrics1\n8\t99\t/test\n31\t0\t/bad\n"));
    assert_eq!(h.collection.lyric_steps.len(),1);
    assert_eq!(h.collection.lyric_steps[&k],-8);
    h.make_backup();
    h.collection.lyric_steps.clear();
    h.restore_backup();
    assert_eq!(h.collection.lyric_steps[&k],-8);
    h.backup=backup;
    h.restore_backup();
    assert!(h.collection.lyric_steps.is_empty());
    assert_eq!(h.collection.ratings[&k],4);
}

#[test]
fn listening_counts_only_active_time_and_keeps_seven_dates(){
    let mut p=Preferences::default();
    p.listen_tick(0,21000,false);
    p.listen_tick(80000,21000,true);
    assert!(p.listen_tick(141000,21000,false));
    assert_eq!(p.listening[6],61000);
    p.listen_tick(180000,21002,true);
    p.listen_tick(190000,21002,false);
    let mut restored=Preferences::decode(&p.encode()).unwrap();
    assert_eq!(restored.listening,[0,0,0,0,61000,0,10000]);
    restored.listen_tick(0,21009,false);
    assert_eq!(restored.listening,[0;7]);
}

#[test]
fn legacy_and_widget_backups_restore_without_partial_changes(){
    let mut h=Shell::new();
    let grid="v2 17 17 14 18 19 20 0 0 0 0 0 0";
    assert!(h.restore_grid(grid));
    h.prefs.set("accent",2);
    h.make_backup();
    let snapshot=h.backup.clone().unwrap();
    let mut other=Shell::new();
    other.backup=Some(snapshot.clone());
    other.restore_backup();
    assert!(!other.resident(Route::Library));
    assert_eq!(other.prefs.get("accent"),2);
    assert!(other.actions().iter().any(|a|matches!(a,Action::HomeLayout(g) if g.trim()==grid)));
    other.prefs.set("accent",3);
    other.backup=Some(snapshot.replace(grid,"v2 99"));
    other.restore_backup();
    assert_eq!(other.prefs.get("accent"),3);
    other.backup=Some(snapshot.split('\0').take(3).collect::<Vec<_>>().join("\0"));
    other.restore_backup();
    assert_eq!(other.prefs.get("accent"),2);
    assert!(!other.actions().iter().any(|a|matches!(a,Action::HomeLayout(_))));
}

#[test]
fn hold_action_keeps_player_return_and_saver_keeps_page(){
    let mut h=Shell::new();
    h.lock=0;h.route=Route::NowPlaying;
    h.prefs.set("holdStyle",3);
    h.play_key_held(820);
    assert!(h.linked(Route::Settings));
    assert!(h.route==Route::Settings);
    h.start_saver(1500);
    assert_eq!(h.saver_since,Some(1500));
    assert!(h.route==Route::Settings);
    h.saver_since=None;
    h.return_player();
    assert!(h.route==Route::NowPlaying);
    h.lock_now(2000);
    h.start_saver(3000);
    assert!(h.saver_since.is_none());
    for (t,dark) in [("06:59",true),("07:00",false),("18:59",false),("19:00",true)]{
        h.device.time=t.into();
        assert_eq!(h.night_time(),dark);
    }
}

#[test]
fn activity_and_charge_flags_roundtrip_without_losing_newer_hours(){
    let mut p=Preferences::default();
    p.sample(200,88,true);
    p.sample(200,86,false);
    p.sample(198,71,false);
    p.activity.tick(0,720000,true,false);
    p.activity.tick(50123,720050,false,true);
    let saved=Preferences::decode(&p.encode()).unwrap();
    assert_eq!(saved.history,[(198,71,false),(200,86,true)]);
    assert_eq!(saved.activity.totals(8,None),Some([0,0,50123,0]));
}

#[test]
fn energy_view_selection_survives_restart() {
    let mut p = Preferences::default();
    p.day = 3;
    p.energy_hour = Some(12);
    p.energy_share = true;
    let saved = Preferences::decode(&p.encode()).unwrap();
    assert_eq!((saved.day, saved.energy_hour, saved.energy_share), (3, Some(12), true));
    p.energy_hour = None;
    p.energy_share = false;
    let saved = Preferences::decode(&p.encode()).unwrap();
    assert_eq!((saved.energy_hour, saved.energy_share), (None, false));
}

#[cfg(test)]
#[test]
fn screensaver_preserves_unicode_and_rejects_unsafe_names(){
    let mut p=Preferences::default();
    p.photos=vec!["照片/海边=日落.JPG".into(),"/outside.jpg".into(),"../old.png".into(),"照片/海边=日落.JPG".into()];
    let mut saved=p.encode();
    saved.push_str("~2e2e2f612e706e67=1\n~ñ=1\n~xz=1\n");
    assert_eq!(Preferences::decode(&saved).unwrap().photos,["照片/海边=日落.JPG"]);
}

// Only timbre, EQ and the stereo matrix belong to an output. Headphone gain,
// LO, loudness limits, saved presets, sleep and library state never travel.
fn sound_key(k:&str)->bool{
    matches!(k,"eqType"|"tone"|"preset"|"field"|"width"|"feed"|"balance"|"swap"|"mono"|
        "labCount"|"labManual"|"labTrim"|"labAuto"|"labVoice"|"labDepth"|"labCut"|"labGraphic"|"labTenCut")
        || ["tone","g","q","hz","pg","labF","labG","labQ","labS","labV","labT"].iter().any(|prefix|
           k.strip_prefix(prefix).is_some_and(|n|n.parse::<usize>().is_ok_and(|i|i<30)))
}
impl Shell{
    pub(crate) fn sync_effects_output(&mut self)->bool{
        use super::Jacks;
        let next=if self.device.wireless.is_some(){3}
            else if self.device.route_failed{return false}
            else{match self.device.jacks{
                Jacks::Phones=>1,Jacks::Balanced=>2,
                Jacks::Both=>if self.prefs.get("dualPo")==1{1}else{2},
                _=>return false
            }};
        if self.effects_route==next{return false}
        self.effects_route=next;
        let old=self.prefs.get("soundRoute");
        if old==next{return false}
        self.prefs.set("soundRoute",next);
        if self.prefs.get("memory")==1 && (1..=3).contains(&old){
            self.prefs.audition=None;
            crate::eq::monitor(None);
            let from=format!("out{old}_");
            let to=format!("out{next}_");
            self.prefs.data.retain(|key,_|!key.starts_with(&from));
            let snapshot:Vec<_>=self.prefs.data.iter().filter(|(k,_)|sound_key(k)).map(|(k,&v)|(format!("{from}{k}"),v)).collect();
            self.prefs.data.extend(snapshot);
            self.prefs.set(&format!("{from}eqOn"),self.eq_on as i32);
            self.prefs.set(&format!("{from}pre"),self.eq_preamp as i32);
            for (i,&g) in self.eq_gains.iter().enumerate(){self.prefs.set(&format!("{from}five{i}"),g as i32)}
            // A newly attached output starts with the current settings. Once
            // adjusted, any return to it restores just its own saved bank.
            if self.prefs.data.contains_key(&format!("{to}eqOn")){
                let saved:Vec<_>=self.prefs.data.iter().filter_map(|(k,&v)|{
                    let name=k.strip_prefix(&to)?;sound_key(name).then(||(name.to_string(),v))
                }).collect();
                self.prefs.data.retain(|key,_|!sound_key(key));
                self.prefs.data.extend(saved);
                let gains=std::array::from_fn(|i|self.prefs.get(&format!("{to}five{i}")).clamp(-12,12)as i8);
                let on=self.prefs.get(&format!("{to}eqOn"))==1;
                let pre=self.prefs.get(&format!("{to}pre")).clamp(0,5) as usize;
                self.set_eq(on,gains,pre);
            }
        }
        self.save_prefs();
        true
    }
}
#[cfg(test)]
#[test]
fn dac_volume_defaults_on_and_remembers_explicit_opt_out() {
    let mut p = Preferences::default();
    assert_eq!(p.get("dacVol"), 1);
    p.set("dacVol", 0);
    assert_eq!(Preferences::decode(&p.encode()).unwrap().get("dacVol"), 0);
}
#[cfg(test)]
#[test]
fn active_outputs_recall_lab_banks_independently_of_transport_plans(){
    use super::Jacks;
    let mut h=Shell::new();
    h.device.jacks=Jacks::Phones;
    h.prefs.set("labCount",30);h.prefs.set("labG29",79);
    h.prefs.set("labV2",77);h.prefs.set("width",149);
    h.prefs.set("eqType",2);h.prefs.set("tone",1);
    h.eq_on=true;h.eq_gains=[-2;5];h.eq_preamp=3;
    assert!(h.sync_effects_output());
    h.device.jacks=Jacks::Empty;
    assert!(!h.sync_effects_output());
    h.device.jacks=Jacks::Balanced;
    assert!(h.sync_effects_output());
    h.eq_on=false;h.prefs.set("labG29",-23);h.prefs.set("labV2",0);
    h.prefs.set("port",3);h.prefs.set("limit",57);h.prefs.set("filter",1);
    h.prefs.set("width",48);
    assert!(!h.sync_effects_output());
    h.prefs=Preferences::decode(&h.prefs.encode()).unwrap();
    h.device.jacks=Jacks::Both;h.prefs.set("dualPo",1);
    assert!(h.sync_effects_output());
    assert!(h.eq_on);
    assert_eq!((h.eq_preamp,h.eq_gains),(3,[-2;5]));
    assert_eq!(h.prefs.get("labG29"),79);
    assert_eq!(h.prefs.get("labV2"),77);
    assert_eq!(h.prefs.get("width"),149);
    assert_eq!(h.prefs.get("filter"),1);
    assert_eq!(h.prefs.get("limit"),57);
    assert_eq!(h.prefs.get("port"),3);
    h.device.jacks=Jacks::Balanced;h.sync_effects_output();
    assert_eq!(h.prefs.get("labG29"),-23);
    assert!(!h.eq_on);
    h.prefs.set("memory",0);
    h.device.jacks=Jacks::Phones;h.sync_effects_output();
    assert_eq!(h.prefs.get("width"),48);
}
