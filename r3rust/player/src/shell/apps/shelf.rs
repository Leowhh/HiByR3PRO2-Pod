//! Browsing never mutates the library or the mounted drives.
use super::{
    home::bold,
    icons::{symbol, tile},
};
use crate::{
    canvas::{rgb, Canvas},
    font::Text,
    motion::ScrollState,
    media::{FileSource, MediaId, MediaKind, MediaMeta},
    shell::{app::App, fmt_size, Route, Shell, Track},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};
#[derive(Debug)]
struct Row {
    name: String,
    path: PathBuf,
    dir: bool,
    size: u64,
    track: Option<usize>,
}
#[derive(Default)]
struct Drives {
    tf: Option<PathBuf>,
    usb: Option<PathBuf>,
}
fn drives(s: &str) -> Drives {
    let mut d = Drives::default();
    for line in s.lines() {
        let mut fields = line.split_whitespace();
        let Some(src) = fields.next() else { continue };
        let Some(m) = fields.next() else { continue };
        if matches!(m,"/data/mnt/sd_0"|"/usr/data/mnt/sd_0") {
            d.tf = Some(m.into())
        } else if (src.starts_with("/dev/sd") || src.starts_with("/dev/block/sd"))
            && ["/data/mnt/", "/usr/data/mnt/", "/mnt/", "/media/", "/run/media/"]
                .iter()
                .any(|p| m.starts_with(p))
        {
            d.usb = Some(m.replace("\\040", " ").into());
        }
    }
    d
}
fn book(t: &Track) -> bool {
    t.path.split('/').any(|p| {
        matches!(
            p.to_ascii_lowercase().as_str(),
            "audiobooks" | "audiobook" | "podcasts" | "podcast" | "有声书" | "播客" | "听书"
        )
    })
}
fn scan(root: &Path, path: &Path) -> std::io::Result<Vec<Row>> {
    let path = path.canonicalize()?;
    if !path.starts_with(root.canonicalize()?) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let mut rows = vec![];
    let mut budget=3*1024*1024usize;
    let is_root=path==root.canonicalize()?;
    for (name,e) in crate::shell::card_guard::entries(&path,is_root,&mut 0)? {
        let t=e.file_type()?;
        if !t.is_file() && !t.is_dir() {
            continue;
        }
        let name = name.into_string().map_err(|_|std::io::ErrorKind::InvalidData)?;
        budget=budget.checked_sub(path.as_os_str().len()+2*name.len()+96).ok_or(std::io::ErrorKind::OutOfMemory)?;
        if name.starts_with('.') {
            continue;
        }
        rows.push(Row {
            name,
            path: e.path(),
            dir: t.is_dir(),
            size: if t.is_dir() {
                0
            } else {
                e.metadata().map_or(0, |m| m.len())
            },
            track: None,
        });
    }
    rows.sort_unstable_by(|a, b| b.dir.cmp(&a.dir).then(a.name.cmp(&b.name)));
    Ok(rows)
}
const ROW_H: i32 = 89;
const BOTTOM: i32 = 697;

struct Press {
    x: i32,
    y: i32,
    list: bool,
    suppress_tap: bool,
}

pub struct Shelf {
    kind: Route,
    usb: bool,
    drives: Drives,
    path: PathBuf,
    rows: Vec<Row>,
    pending: Option<Receiver<std::io::Result<Vec<Row>>>>,
    hint: String,
    scroll: i32,
    gesture: ScrollState,
    press: Option<Press>,
    parents: Vec<i32>,
    restore: i32,
    revision: Option<u64>,
    edge: Option<i32>,
}
impl Shelf {
    pub fn new(kind: Route) -> Self {
        Self {
            kind,
            usb: false,
            drives: Drives::default(),
            path: PathBuf::new(),
            rows: vec![],
            pending: None,
            hint: "未检测到 TF 卡".into(),
            scroll: 0,
            press: None,
            gesture: ScrollState::new(),
            parents: Vec::new(),
            restore: 0,
            revision: None,
            edge: None,
        }
    }
    fn books(&self) -> bool {
        self.kind == Route::Books
    }
    fn root(&self) -> Option<&Path> {
        if self.usb {
            self.drives.usb.as_deref()
        } else {
            self.drives.tf.as_deref()
        }
    }
    fn nested(&self) -> bool {
        self.root()
            .is_some_and(|r| r != self.path && self.path.starts_with(r))
    }
    fn top(&self) -> i32 {
        if self.books() {
            if self.rows.is_empty() {
                235
            } else {
                368
            }
        } else if self.nested() {
            198
        } else {
            301
        }
    }
    fn max_scroll(&self) -> i32 {
        (self.rows.len() as i32 * ROW_H - (BOTTOM - self.top())).max(0)
    }
    fn refresh(&mut self, reset: bool) {
        self.refresh_at(reset, 0)
    }
    fn refresh_at(&mut self, reset: bool, offset: i32) {
        self.touch_cancel();
        self.restore = offset;
        self.drives = drives(&fs::read_to_string("/proc/mounts").unwrap_or_default());
        self.scroll = 0;
        self.rows.clear();
        self.pending = None;
        let Some(root) = self.root().map(Path::to_owned) else {
            self.path.clear();
            self.parents.clear();
            self.restore = 0;
            self.hint = if self.usb {
                "未检测到已挂载的 OTG 设备"
            } else {
                "未检测到 TF 卡"
            }
            .into();
            return;
        };
        if reset || !self.path.starts_with(&root) {
            self.path = root.clone();
            self.parents.clear();
            self.restore = 0;
        }
        let (tx, rx) = mpsc::channel();
        let path = self.path.clone();
        self.hint = "正在读取…".into();
        if std::thread::Builder::new()
            .name("files".into())
            .spawn(move || {
                let _ = tx.send(scan(&root, &path));
            })
            .is_ok()
        {
            self.pending = Some(rx)
        } else {
            self.hint = "无法读取目录，请重试".into()
        }
    }
    fn collect_books(&mut self, h: &Shell) {
        self.touch_cancel();
        self.rows = h
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| book(t))
            .map(|(i, t)| Row {
                name: t.title.clone(),
                path: t.path.clone().into(),
                dir: false,
                size: 0,
                track: Some(i),
            })
            .collect();
        self.revision = Some(h.tracks_revision as u64);
        self.scroll = 0;
        self.hint = "还没有有声书或播客".into();
    }
    fn select(&mut self, h: &mut Shell, i: usize, now: u64) {
        let Some(row) = self.rows.get(i) else { return };
        if let Some(idx) = row.track {
            if h.playback.track_index() == Some(idx) {
                if !h.playback.playing {
                    h.toggle_play()
                }
                h.open_player(now)
            } else {
                h.play_row(idx, now, self.rows.iter().filter_map(|r| r.track).collect());
            }
            return;
        }
        if row.dir {
            self.parents.push(self.scroll.clamp(0, self.max_scroll()));
            self.path = row.path.clone();
            self.refresh(false);
            return;
        }
        let Some(path) = row.path.to_str() else {
            return;
        };
        if !self
            .root()
            .is_some_and(|root| row.path.canonicalize().is_ok_and(|p| p.starts_with(root)))
            || !row.path.is_file()
        {
            h.show_toast("文件已移除".into());
            self.refresh(false);
            return;
        }
        let t = Track::from_path(path);
        if let Some(index) = h.tracks.iter().position(|t| t.path == path) {
            let parent = row.path.parent();
            let queue = h
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| Path::new(&t.path).parent() == parent)
                .map(|(i, _)| i)
                .collect();
            h.play_row(index, now, queue);
        } else if matches!(t.ext.as_str(), "FLAC" | "MP3" | "WAV" | "APE") {
            h.persist_tick();
            h.play_source(
                Box::new(FileSource::new(path)),
                MediaMeta {
                    id: MediaId::Uri(path.into()),
                    title: t.title,
                    artist: t.artist,
                    ext: t.ext,
                    kind: MediaKind::Local,
                    art_key: path.into(),
                },
            );
            h.open_player(now)
        } else {
            h.show_toast(format!("{} · {}", t.ext, fmt_size(row.size)))
        }
    }
}
impl App for Shelf {
    fn id(&self) -> Route {
        self.kind
    }
    fn shortcut(&mut self, h: &mut Shell, _: u8, _: u64) {
        if self.books() {
            self.collect_books(h)
        } else {
            self.refresh(false)
        }
    }
    fn assets_pending(&self) -> bool {
        self.pending.is_some()
    }
    fn poll_assets(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(v)) => {
                self.rows = v;
                self.hint = "空文件夹".into();
            }
            Ok(Err(e)) => self.hint = match e.kind() {
                std::io::ErrorKind::InvalidData => "目录异常，请返回上一级",
                std::io::ErrorKind::TimedOut => "目录读取超限，请返回",
                std::io::ErrorKind::OutOfMemory => "目录过大，无法完整显示",
                _ => "读取失败，轻点刷新重试",
            }.into(),
            _ => self.hint = "读取失败，轻点刷新重试".into(),
        }
        self.pending = None;
        // A scan can complete underneath a resting finger. Never open a
        // newly arrived row or apply momentum from the old directory.
        self.touch_cancel();
        self.scroll = std::mem::take(&mut self.restore).clamp(0, self.max_scroll());
        true
    }
    fn depth(&self) -> usize { self.path.components().count() }
    fn back_begin(&mut self, _: &mut Shell, x: i32) -> bool {
        if self.nested() {
            self.edge = Some(x);
            true
        } else {
            false
        }
    }
    fn host_back(&self) -> bool {
        false
    }
    fn back(&mut self, _: &mut Shell) -> bool {
        if self.nested() {
            self.path.pop();
            let offset = self.parents.pop().unwrap_or(0);
            self.refresh_at(false, offset);
            true
        } else {
            false
        }
    }
    fn draw(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, _: u64) {
        if self.books() && self.revision != Some(h.tracks_revision as u64) {
            self.collect_books(h)
        }
        let t = h.th;
        let accent = rgb(255, 97, 36);
        c.fill(if t.dark { rgb(17, 18, 20) } else { t.bg });
        symbol(c, "back", 34, 80, t.text);
        if self.books() {
            f.draw_center(c, 0, 480, 91, "听书", 34., t.text, 255);
            if let Some(row) = self.rows.get(self.current(h)) {
                tile(c, 2, 107, 216, 172, &h.device.time,h.prefs.get("glass"));
                f.draw(c, 218, 166, "本地音频", 24., t.text2, 255);
                let label = f.ellipsize(&row.name, 31., 235);
                bold(f, c, 218, 210, &label, 31., t.text);
                c.rrect(218, 234, 168, 54, 27, t.text);
                f.draw_center(
                    c,
                    218,
                    386,
                    269,
                    if h.playback.track_index() == row.track {
                        "继续收听"
                    } else {
                        "播放"
                    },
                    26.,
                    t.bg,
                    255,
                );
                f.draw(
                    c,
                    30,
                    352,
                    &format!("共 {} 章", self.rows.len()),
                    24.,
                    t.text2,
                    240,
                );
            } else {
                for (k, s) in [
                    "将音频放入 TF 卡上的",
                    "Audiobooks 或 Podcasts 文件夹，",
                    "扫描曲库后会在这里显示。",
                ]
                .iter()
                .enumerate()
                {
                    f.draw_center(c, 0, 480, 317 + 37 * k as i32, s, 25., t.text2, 255);
                }
            }
        } else {
            let label = f.ellipsize(
                if self.nested() {
                    self.path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("文件夹")
                } else {
                    "文件管理"
                },
                33.,
                300,
            );
            bold(f, c, 69, 92, &label, 33., t.text);
            f.draw_right(c, 455, 90, "刷新", 26., accent, 255);
            if !self.nested() {
                for (j, drive) in [self.drives.tf.as_ref(), self.drives.usb.as_ref()]
                    .iter()
                    .enumerate()
                {
                    let x = 20 + 227 * j as i32;
                    let chosen = self.usb == (j == 1);
                    c.rrect(x, 123, 213, 112, 25, t.surf);
                    if chosen {
                        c.rrect_alpha(x, 123, 213, 112, 25, rgb(40, 116, 236), 35);
                        c.rrect_outline(x, 123, 213, 112, 25, rgb(68, 147, 246), 250)
                    }
                    tile(
                        c,
                        if j == 0 { 6 } else { 5 },
                        x + 48,
                        179,
                        58,
                        &h.device.time,h.prefs.get("glass"),
                    );
                    bold(
                        f,
                        c,
                        x + 90,
                        175,
                        if j == 0 { "TF 卡" } else { "OTG" },
                        25.,
                        t.text,
                    );
                    f.draw(
                        c,
                        x + 90,
                        207,
                        if drive.is_some() {
                            "已挂载"
                        } else {
                            "未连接"
                        },
                        23.,
                        t.text2,
                        245,
                    );
                }
            } else {
                let s = f.ellipsize(&self.path.to_string_lossy(), 23., 430);
                f.draw(c, 24, 145, &s, 23., t.text2, 255);
            }
            f.draw(
                c,
                31,
                self.top() - 17,
                &format!("{} 项", self.rows.len()),
                24.,
                t.text2,
                245,
            );
        }
        let top = self.top();
        if self.rows.is_empty() {
            f.draw_center(c, 0, 480, top + 47, &self.hint, 23., t.text2, 255);
            return;
        }
        c.set_clip(0, top, 480, BOTTOM - top);
        let start = top + (-self.scroll).max(0);
        let end = (top + self.rows.len() as i32 * ROW_H - self.scroll).min(BOTTOM);
        c.rrect(
            20,
            start,
            440,
            end - start,
            25,
            t.surf,
        );
        for (j, row) in self
            .rows
            .iter()
            .enumerate()
            .skip((self.scroll.max(0) / ROW_H) as usize)
            .take(8)
        {
            let y = top + j as i32 * ROW_H - self.scroll;
            if y >= BOTTOM {
                break;
            }
            if j > 0 {
                c.rect(39, y, 418, 1, t.surf3)
            }
            if self.books() {
                symbol(c, "play", 62, y + 44, accent)
            } else {
                tile(
                    c,
                    if row.dir { 6 } else { 5 },
                    65,
                    y + 45,
                    56,
                    &h.device.time,h.prefs.get("glass"),
                )
            }
            let name = f.ellipsize(&row.name, 29., 311);
            f.draw(c, 112, y + 38, &name, 29., t.text, 255);
            let sub = if row.dir {
                "文件夹".into()
            } else if self.books() {
                format!("第 {} 章", j + 1)
            } else {
                fmt_size(row.size)
            };
            f.draw(c, 112, y + 67, &sub, 23., t.text2, 245);
            if row.dir {
                crate::theme::icon(
                    c,
                    crate::theme::Icon::ChevronRight,
                    433,
                    y + 45,
                    24,
                    t.text2,
                )
            }
        }
        let max = self.max_scroll();
        if max > 0 {
            let view = BOTTOM - top;
            let rail = view - 16;
            let height = (rail * view / (view + max)).max(48);
            let offset = (rail - height) as i64 * self.scroll.clamp(0, max) as i64 / max as i64;
            c.rrect(472, top + 8 + offset as i32, 3, height, 2,
                if t.dark { t.rim } else { rgb(176, 178, 186) });
        }
        c.clear_clip();
    }
    fn tick(&mut self, _: &mut Shell, now: u64) {
        self.gesture.tick(&mut self.scroll, now);
    }
    fn animating(&self, _: u64) -> bool {
        self.gesture.animating()
    }
    fn touch_down(&mut self, _: &mut Shell, x: i32, y: i32, _: u64) -> bool {
        let list = (self.top()..BOTTOM).contains(&y);
        let braking = list && self.gesture.animating();
        self.scroll = self.scroll.clamp(0, self.max_scroll());
        self.gesture.start(self.scroll, y);
        self.press = Some(Press { x, y, list, suppress_tap: braking });
        true
    }
    fn touch_move(&mut self, _: &mut Shell, x: i32, y: i32, _: u64) {
        let Some(p) = &mut self.press else { return };
        p.suppress_tap |= (p.x - x).abs().max((p.y - y).abs()) > 12;
        if p.list {
            let max = self.max_scroll();
            if max > 0 {
                self.gesture.mv(&mut self.scroll, y, max);
            }
        }
    }
    fn touch_up(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        if let Some(left) = self.edge.take() {
            self.touch_cancel();
            if crate::motion::finish(x-left,h.gvx,160) {
                self.back(h);
            }
            return;
        }
        // The last coordinate may arrive only in the release packet.
        self.touch_move(h, x, y, now);
        let Some(p) = self.press.take() else { return };
        let max = self.max_scroll();
        if p.list && self.gesture.up(&mut self.scroll, h.gvy, max, now) {
            return;
        }
        if p.suppress_tap {
            return;
        }
        if y < 119 && x < 95 {
            if !self.back(h) {
                h.go_home(now)
            }
        } else if !self.books() && y < 119 && x > 359 {
            self.refresh(false)
        } else if !self.books() && !self.nested() && (123..235).contains(&y) {
            self.usb = x >= 240;
            self.refresh(true)
        } else if self.books() && (125..310).contains(&y) {
            self.select(h, self.current(h), now)
        } else if p.list && (self.top()..BOTTOM).contains(&y) {
            let index = |pos: i32| ((pos - self.top() + self.scroll) / ROW_H) as usize;
            if index(p.y) == index(y) {
                self.select(h, index(y), now)
            }
        }
    }
    fn touch_cancel(&mut self) {
        self.press = None;
        self.gesture.cancel();
        self.scroll = self.scroll.clamp(0, self.max_scroll());
        self.edge = None
    }
}
impl Shelf {
    fn current(&self, h: &Shell) -> usize {
        self.rows
            .iter()
            .position(|r| r.track == h.playback.track_index())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn filled(kind: Route, n: usize) -> Shelf {
        let mut shelf=Shelf::new(kind);
        shelf.rows=(0..n).map(|i|Row{
            name:format!("row {i}"),path:PathBuf::new(),dir:false,size:0,track:None
        }).collect();
        shelf
    }
    #[test]
    fn tf_otg_and_books_follow_reverse_and_coast() {
        let mut h=Shell::new();
        for (kind,usb) in [(Route::Files,false),(Route::Files,true),(Route::Books,false)] {
            let mut s=filled(kind,5015);
            s.usb=usb;
            s.touch_down(&mut h,230,640,0);
            s.touch_move(&mut h,230,440,80);
            assert_eq!(s.scroll,200);
            s.touch_move(&mut h,230,500,100);
            assert_eq!(s.scroll,140);
            h.gvy=-24;
            s.touch_up(&mut h,230,390,180);
            assert_eq!(s.scroll,250);
            assert!(s.animating(180));
            s.tick(&mut h,310);
            assert!(s.scroll>250);
            s.tick(&mut h,2300);
            assert_eq!(s.scroll,250+crate::motion::fling_dist(24));
            assert!(!s.animating(2300));
        }
    }
    #[test]
    fn braking_does_not_open_a_row_and_next_drag_has_a_fresh_anchor() {
        let mut h=Shell::new();
        let mut s=filled(Route::Files,68);
        for r in &mut s.rows { r.dir=true; r.path=PathBuf::from("/not-opened"); }
        s.touch_down(&mut h,240,620,0);
        h.gvy=-32;
        s.touch_up(&mut h,240,360,110);
        s.tick(&mut h,260);
        let frozen=s.scroll;
        assert!(frozen>260);
        s.touch_down(&mut h,242,480,261);
        s.touch_up(&mut h,242,480,300);
        s.tick(&mut h,1900);
        assert_eq!(s.scroll,frozen);
        assert_eq!(s.rows.len(),68);
        s.touch_down(&mut h,242,480,1910);
        s.touch_move(&mut h,242,509,1940);
        assert_eq!(s.scroll,frozen-29);
        s.touch_cancel();
        s.touch_up(&mut h,242,590,2000);
        assert!(!s.animating(2000));
    }
    #[test]
    fn overscroll_settles_and_short_lists_stay_still() {
        let mut h=Shell::new();
        let mut s=filled(Route::Files,30);
        s.touch_down(&mut h,240,310,10);
        s.touch_move(&mut h,240,640,80);
        assert_eq!(s.scroll,-110);
        h.gvy=22;
        s.touch_up(&mut h,240,640,90);
        s.tick(&mut h,2200);
        assert_eq!(s.scroll,0);
        s.scroll=s.max_scroll();
        s.touch_down(&mut h,240,620,2210);
        s.touch_move(&mut h,240,320,2300);
        assert_eq!(s.scroll,s.max_scroll()+100);
        s.touch_cancel();
        assert_eq!(s.scroll,s.max_scroll());
        let mut short=filled(Route::Files,2);
        short.touch_down(&mut h,240,600,0);
        short.touch_up(&mut h,240,350,120);
        assert!(!short.animating(120));
        assert_eq!(short.scroll,0);
    }
    #[test]
    fn parent_restore_waits_for_scan_clamps_and_cancels_stale_input() {
        let mut h=Shell::new();
        for (offset,count) in [(836,68),(836,6),(836,0)] {
            let mut s=Shelf::new(Route::Files);
            s.restore=offset;
            let (tx,rx)=mpsc::channel();
            s.pending=Some(rx);
            s.touch_down(&mut h,240,630,0);
            tx.send(Ok(filled(Route::Files,count).rows)).unwrap();
            assert!(s.poll_assets());
            assert!(s.press.is_none());
            s.touch_up(&mut h,240,330,50);
            assert_eq!(s.scroll,offset.min(s.max_scroll()));
            assert!(!s.animating(100));
        }
    }
    #[test]
    fn mounts_distinguish_tf_otg_and_system() {
        let board=drives("/dev/mmcblk0p1 /usr/data/mnt/sd_0 vfat ro\n/dev/sda1 /usr/data/mnt/udisk exfat rw\n");
        assert_eq!(board.tf.as_deref(),Some(Path::new("/usr/data/mnt/sd_0")));
        assert_eq!(board.usb.as_deref(),Some(Path::new("/usr/data/mnt/udisk")));
        let d=drives("/dev/mmcblk0p1 /data/mnt/sd_0 vfat rw\n/dev/sda / ext4 ro\n/dev/sda1 /data/mnt/USB\\040DISK exfat rw\n");
        assert_eq!(d.tf.as_deref(), Some(Path::new("/data/mnt/sd_0")));
        assert_eq!(d.usb.as_deref(), Some(Path::new("/data/mnt/USB DISK")));
        assert!(drives("/dev/sda1 /usr/data ext4 rw").usb.is_none());
    }
    #[test]
    fn local_book_queue_excludes_music() {
        let mut h = Shell::new();
        h.set_tracks(
            [
                "/MUSIC/1.flac",
                "/MUSIC/Audiobooks/01.mp3",
                "/MUSIC/播客/02.wav",
                "/MUSIC/audiobooks.flac",
            ]
            .map(Track::from_path)
            .to_vec(),
        );
        let mut shelf = Shelf::new(Route::Books);
        shelf.collect_books(&h);
        shelf.select(&mut h, 1, 0);
        assert_eq!(h.queue, vec![1, 2]);
        assert_eq!(h.playback.track_index(), Some(2));
    }
    #[test]
    fn browse_is_confined_and_direct_file_does_not_advance_tf_queue() {
        let temp = std::env::temp_dir().join(format!("shelf-{}", std::process::id()));
        fs::create_dir(&temp).unwrap();
        fs::create_dir(temp.join("music")).unwrap();
        fs::write(temp.join("a.flac"), b"fixture").unwrap();
        std::os::unix::fs::symlink("/", temp.join("escape")).unwrap();
        let rows = scan(&temp, &temp).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].dir);
        assert!(scan(&temp, &temp.join("escape")).is_err());
        fs::write(temp.join("music/broken?.flac"), b"").unwrap();
        assert!(matches!(scan(&temp,&temp.join("music")),Err(e) if e.kind()==std::io::ErrorKind::InvalidData));
        assert_eq!(scan(&temp,&temp).unwrap().len(),2);
        fs::remove_file(temp.join("music/broken?.flac")).unwrap();
        assert!(scan(&temp,&temp.join("music")).unwrap().is_empty());
        let mut s = Shelf::new(Route::Files);
        s.drives.usb = Some(temp.clone());
        s.usb = true;
        s.rows = rows;
        let mut h = Shell::new();
        h.set_tracks(vec![Track::from_path("/MUSIC/one.mp3")]);
        h.restored = true;
        s.select(&mut h, 1, 0);
        assert!(h.direct_file().is_some());
        assert!(!h.restored);
        h.playback.ended = true;
        h.track_ended();
        assert!(h.direct_file().is_some());
        h.toggle_play();
        assert!(!h.playback.ended);
        assert!(h.direct_file().is_some());
        fs::remove_dir_all(temp).unwrap();
    }
}
