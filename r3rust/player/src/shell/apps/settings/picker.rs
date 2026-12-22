//! One directory per worker request. Parent pages are retained (within a
//! memory budget) so back never blocks on the card and restores scroll.
use super::*;
use crate::{
    canvas::{blend_pixel, rgb},
    shell::{
        apps::{home::bold, icons::symbol},
        card_guard, selection,
    },
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};
const LIST: i32 = 178;
const FOOT: i32 = 604;
const STEP: i32 = 79;
pub(super) fn handles(p: Page) -> bool {
    matches!(p, Page::Menu("选择照片" | "选择目录" | "选择文件夹"))
}
#[derive(Default)]
struct Level {
    dir: PathBuf,
    files: Vec<(String, bool)>,
    error: Option<S>,
    bytes: usize,
}
#[derive(Default)]
pub(super) struct Picker {
    page: S,
    parents: Vec<Level>,
    current: Level,
    pending: Option<Receiver<Result<Level, S>>>,
    selected: Vec<PathBuf>,
    pub saved: Vec<PathBuf>,
    root: Option<String>,
}
fn list(root: &str, relative: &Path, photo: bool) -> Result<Level, S> {
    let base = Path::new(root);
    let root_level = relative.as_os_str().is_empty();
    let path = if root_level {
        base.to_path_buf()
    } else {
        selection::confined(base, relative.to_str().ok_or("目录名无效")?)
            .ok_or("目录已移动或移除")?
    };
    let mut level = Level {
        dir: relative.into(),
        ..Default::default()
    };
    let entries = card_guard::entries(&path, root_level, &mut 0).map_err(|_| "无法读取这个目录")?;
    for (name, entry) in entries {
        let Ok(name) = name.into_string() else {
            continue;
        };
        if !selection::valid(&name)
            || ["System Volume Information", "$RECYCLE.BIN", "RECYCLER"]
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n))
        {
            continue;
        }
        let Ok(t) = entry.file_type() else { continue };
        if !(t.is_dir() || photo && t.is_file() && selection::image(&name)) {
            continue;
        }
        level.bytes += name.len() + 40;
        if level.bytes > 768 * 1024 {
            return Err("目录过大，请先整理文件");
        }
        level.files.push((name, t.is_dir()));
    }
    level
        .files
        .sort_by_cached_key(|(name, dir)| (!*dir, name.to_lowercase()));
    Ok(level)
}
impl Picker {
    pub fn start(&mut self, h: &Shell, page: S) {
        self.page = page;
        self.root = h.library_root.clone().filter(|_| h.device.card_ok);
        self.parents.clear();
        self.selected = if page == "选择照片" {
            h.prefs.photos.iter().map(PathBuf::from).collect()
        } else {
            self.saved.clone()
        };
        self.load(PathBuf::new())
    }
    fn load(&mut self, dir: PathBuf) {
        self.pending = None;
        self.current = Level {
            dir: dir.clone(),
            ..Default::default()
        };
        let Some(root) = self.root.clone() else {
            self.current.error = Some("请插入 TF 卡");
            return;
        };
        let photo = self.page == "选择照片";
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("r3-pick".into())
            .spawn(move || {
                #[cfg(target_os = "linux")]
                unsafe {
                    libc::setpriority(libc::PRIO_PROCESS, 0, 14);
                }
                let _ = tx.send(list(&root, &dir, photo));
            });
    }
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => self.current.error = Some("读取失败，点按重试"),
            Ok(Err(e)) => self.current.error = Some(e),
            Ok(Ok(level)) => self.current = level,
        }
        self.pending = None;
        true
    }
    pub fn pop(&mut self) {
        self.pending = None;
        self.current = self.parents.pop().unwrap_or_default();
    }
    pub fn max(&self) -> i32 {
        (self.current.files.len() as i32 * STEP + 26 - (FOOT - LIST)).max(0)
    }
    fn chosen(&self, p: &Path) -> bool {
        self.selected.iter().any(|s| p.starts_with(s))
    }
    fn toggle(&mut self, path: PathBuf) -> Result<(), S> {
        let Some(s) = path.to_str() else {
            return Err("路径无效");
        };
        if !selection::valid(s) {
            return Err("路径过长或无效");
        }
        if let Some(i) = self.selected.iter().position(|s| path.starts_with(s)) {
            self.selected.remove(i);
            return Ok(());
        }
        if self.page == "选择文件夹" {
            self.selected.clear()
        }
        self.selected.retain(|s| !s.starts_with(&path));
        let photo = self.page == "选择照片";
        if self.selected.len() >= if photo { 16 } else { 32 } {
            return Err(if photo {
                "最多选择 16 张照片"
            } else {
                "最多选择 32 个目录"
            });
        }
        self.selected.push(path);
        Ok(())
    }
    pub fn draw(&self, h: &Shell, c: &mut Canvas, f: &mut Text, scroll: i32, parent: bool) {
        let t = h.th;
        let bg = super::menu::background(h);
        let card = super::menu::surface(h);
        let accent = h.accent();
        let photo = self.page == "选择照片";
        let level = if parent {
            self.parents.last().unwrap_or(&self.current)
        } else {
            &self.current
        };
        let title = level
            .dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(self.page);
        c.fill(bg);
        symbol(c, "back", 36, 80, t.text);
        let name = f.ellipsize(title, 35., 304);
        let x = 240 - f.width(&name, 35.) / 2;
        bold(f, c, x, 92, &name, 35., t.text);
        f.draw_right(
            c,
            453,
            90,
            "清空",
            26.,
            if self.selected.is_empty() {
                t.text3
            } else {
                accent
            },
            255,
        );
        let count = self.selected.len();
        let loc = if level.dir.as_os_str().is_empty() {
            "TF 卡"
        } else {
            "上一级"
        };
        if loc == "上一级" {
            symbol(c, "back", 40, 144, accent);
        }
        f.draw(
            c,
            if loc == "TF 卡" { 34 } else { 64 },
            153,
            loc,
            25.,
            if loc == "TF 卡" { t.text2 } else { accent },
            255,
        );
        let n = if photo {
            format!("已选 {count} / 16 张")
        } else {
            format!("已选 {count} 个目录")
        };
        f.draw_right(c, 444, 152, &n, 23., t.text2, 255);
        c.set_clip(0, LIST, W, FOOT - LIST);
        if level.files.is_empty() {
            let desc = level.error.unwrap_or(if !parent && self.waiting() {
                "正在读取…"
            } else if photo {
                "没有照片或子文件夹"
            } else {
                "没有子文件夹"
            });
            f.draw_center(c, 0, 480, 338, desc, 27., t.text2, 255);
            if !photo
                && !level.dir.as_os_str().is_empty()
                && level.error.is_none()
                && !self.waiting()
            {
                f.draw_center(
                    c,
                    0,
                    W,
                    411,
                    if self.chosen(&level.dir) {
                        "移除当前目录"
                    } else {
                        "选择当前目录"
                    },
                    28.,
                    accent,
                    255,
                );
            }
        }
        let n = level.files.len() as i32;
        if n > 0 {
            let first = (scroll / STEP).max(0) as usize;
            c.rrect(20, LIST - scroll, 440, n * STEP, 24, card);
            for (i, (name, dir)) in level.files.iter().enumerate().skip(first).take(8) {
                let top = LIST + i as i32 * STEP - scroll;
                let cy = top + STEP / 2;
                if i != 0 {
                    c.rect(97, top, 363, 1, blend_pixel(card, t.text, 22));
                }
                symbol(
                    c,
                    if *dir { "folder" } else { "photo" },
                    59,
                    cy,
                    if *dir {
                        rgb(249, 164, 49)
                    } else {
                        rgb(135, 109, 239)
                    },
                );
                let label = f.ellipsize(name, 28., if *dir && !photo { 231 } else { 272 });
                f.draw(c, 98, cy + 10, &label, 28., t.text, 255);
                if *dir {
                    symbol(c, "right", if photo { 431 } else { 365 }, cy, t.text3)
                }
                if !*dir || !photo {
                    let selected = self.chosen(&level.dir.join(name));
                    c.circle_aa(418, cy, 17, if selected { accent } else { t.text3 });
                    if selected {
                        symbol(c, "tick", 418, cy, crate::canvas::WHITE)
                    } else {
                        c.circle_aa(418, cy, 15, card)
                    }
                }
            }
        }
        c.clear_clip();
        c.rect(0, FOOT, W, 1, blend_pixel(bg, t.text, 25));
        let text = match self.page {
            "选择照片" if count == 0 => "使用曲库封面".to_string(),
            "选择照片" => format!("使用 {count} 张照片"),
            "选择文件夹" if count == 0 => "使用整张 TF 卡".into(),
            "选择文件夹" => "使用此文件夹".into(),
            _ if count > 0 => format!("扫描 {count} 个目录"),
            _ => "扫描所选目录".into(),
        };
        let enabled = (count > 0 || self.page != "选择目录") && !self.waiting();
        c.rrect(24, 623, 432, 64, 22, if enabled { t.text } else { card });
        let x = 240 - f.width(&text, 28.) / 2;
        bold(f, c, x, 665, &text, 28., if enabled { bg } else { t.text3 });
    }
    pub fn sample(&mut self, title: S) {
        self.page = title;
        self.current.files = [
            "Music",
            "专辑收藏",
            "古典音乐",
            "周杰伦",
            "演唱会",
            "轻音乐",
            "音乐会实况",
        ]
        .iter()
        .map(|s| (s.to_string(), true))
        .collect();
        self.selected = vec!["周杰伦".into(), "轻音乐".into()];
        if title == "选择照片" {
            self.current.files = vec![
                ("封面".into(), true),
                ("旅行".into(), true),
                ("Blue Hour.jpg".into(), false),
                ("天空.png".into(), false),
                ("暮光湖.jpg".into(), false),
            ];
            self.selected = vec!["天空.png".into()];
        }
    }
}

impl SettingsApp {
    pub(super) fn begin_pick(&mut self, h: &mut Shell, title: S, now: u64) {
        self.picker.start(h, title);
        self.open(h, Page::Menu(title), now);
    }
    fn close_picker(&mut self, h: &mut Shell, now: u64) {
        let n = self.picker.parents.len();
        self.stack.truncate(self.stack.len().saturating_sub(n));
        self.offsets.truncate(self.offsets.len().saturating_sub(n));
        self.picker.parents.clear();
        self.pop(h, now);
    }
    pub(super) fn picker_tap(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        let p = &mut self.picker;
        if y < 111 {
            if x >= 378 {
                p.selected.clear()
            } else if x < 85 {
                self.pop(h, now)
            }
            return;
        }
        if y < LIST {
            if !p.parents.is_empty() && x < 220 {
                self.pop(h, now)
            }
            return;
        }
        if p.waiting() {
            return;
        }
        if y >= FOOT {
            if !(617..695).contains(&y) {
                return;
            }
            if p.page == "选择照片" {
                h.prefs.photos = p
                    .selected
                    .iter()
                    .filter_map(|s| s.to_str().map(String::from))
                    .collect();
                h.slideshow = Default::default();
                h.save_prefs();
            } else {
                if p.page == "选择目录" && p.selected.is_empty() {
                    h.show_toast("请先勾选目录".into());
                    return;
                }
                if !h.device.card_ok || p.root != h.library_root {
                    h.show_toast("请检查 TF 卡".into());
                    return;
                }
                if h.scanning {
                    h.show_toast("曲库正在更新".into());
                    return;
                }
                p.saved = p.selected.clone();
                if p.page == "选择目录" || h.prefs.get("scan") == 0 {
                    h.request_scan(p.saved.clone(), false)
                }
            }
            self.close_picker(h, now);
            return;
        }
        if p.current.error.is_some() {
            p.root = h.library_root.clone().filter(|_| h.device.card_ok);
            p.load(p.current.dir.clone());
            return;
        }
        let photo = p.page == "选择照片";
        if p.current.files.is_empty()
            && !photo
            && !p.current.dir.as_os_str().is_empty()
            && (355..440).contains(&y)
        {
            if let Err(e) = p.toggle(p.current.dir.clone()) {
                h.show_toast(e.into())
            }
            return;
        }
        let pos = y - LIST + self.scroll;
        if pos < 0 {
            return;
        }
        let Some((name, dir)) = p.current.files.get((pos / STEP) as usize) else {
            return;
        };
        let path = p.current.dir.join(name);
        if *dir && (x < 375 || photo) {
            if p.parents.len() >= 48
                || p.current.bytes + p.parents.iter().map(|v| v.bytes).sum::<usize>() > 1536 * 1024
            {
                h.show_toast("目录层级过深".into());
                return;
            }
            p.parents.push(std::mem::take(&mut p.current));
            p.load(path);
            self.open(h, self.page, now);
        } else if let Err(e) = p.toggle(path) {
            h.show_toast(e.into())
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parent_replaces_covered_branches_and_sibling_prefix_is_independent() {
        let mut p = Picker {
            page: "选择目录",
            ..Default::default()
        };
        for path in ["A/B", "A/C", "A2", "A"] {
            p.toggle(path.into()).unwrap()
        }
        assert_eq!(p.selected, vec![PathBuf::from("A2"), PathBuf::from("A")]);
        p.toggle("A/B".into()).unwrap();
        assert_eq!(p.selected, [PathBuf::from("A2")]);
        assert!(p.toggle("../Music".into()).is_err());
    }
    #[test]
    fn selection_cap_and_closing_nested_picker_preserve_navigation() {
        let mut a = SettingsApp::new();
        let mut h = Shell::new();
        a.open(&mut h, Page::Menu("屏保"), 0);
        a.finish_slide();
        a.scroll = 57;
        a.begin_pick(&mut h, "选择照片", 1000);
        a.finish_slide();
        let p = &mut a.picker;
        for n in 0..16 {
            p.toggle(format!("{n}.jpg").into()).unwrap()
        }
        assert!(p.toggle("extra.jpg".into()).is_err());
        p.parents.push(Level::default());
        a.open(&mut h, a.page, 1500);
        a.finish_slide();
        a.picker_tap(&mut h, 234, 669, 1700);
        assert_eq!(h.prefs.photos.len(), 16);
        assert!(a.page == Page::Menu("屏保"));
        assert_eq!(a.scroll, 57);
        assert_eq!(a.stack.len(), a.offsets.len() + 1)
    }
    #[test]
    fn listing_ignores_hidden_paths_and_symlinks() {
        let root = std::env::temp_dir().join(format!("r138-pick-{}", std::process::id()));
        std::fs::create_dir_all(root.join("A")).unwrap();
        for file in ["cover.JPEG", ".hidden.png", "not.txt", "x.flac"] {
            std::fs::write(root.join(file), b"").unwrap()
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("A", root.join("linked")).unwrap();
        let names = |photo| {
            list(root.to_str().unwrap(), Path::new(""), photo)
                .unwrap()
                .files
        };
        assert_eq!(names(false), vec![("A".into(), true)]);
        assert_eq!(
            names(true),
            vec![("A".into(), true), ("cover.JPEG".into(), false)]
        );
        assert!(selection::confined(&root, "linked/cover.jpg").is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
