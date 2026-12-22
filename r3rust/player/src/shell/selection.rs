//! TF selections are relative to the card, never to the host filesystem.
//! Neither scanning nor decoding a selected photo runs on the input thread.
use crate::canvas::Pixel;
use std::{
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        mpsc::{self, Receiver},
        Arc,
    },
};

pub fn valid(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 2048
        && !path.contains(['\0', '\n', '\r', '\t'])
        && Path::new(path)
            .components()
            .all(|p| matches!(p,Component::Normal(s) if !s.to_string_lossy().starts_with('.')))
}
pub fn image(path: &str) -> bool {
    valid(path)
        && Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| {
                ["jpg", "jpeg", "png"]
                    .iter()
                    .any(|e| s.eq_ignore_ascii_case(e))
            })
}
pub fn confined(root: &Path, relative: &str) -> Option<PathBuf> {
    if !valid(relative) {
        return None;
    }
    let base = root.canonicalize().ok()?;
    let mut path = base.clone();
    for part in Path::new(relative).components() {
        path.push(part);
        if path.symlink_metadata().ok()?.is_symlink() {
            return None;
        }
    }
    let path = path.canonicalize().ok()?;
    path.starts_with(base).then_some(path)
}
#[derive(Default)]
pub struct Scan {
    pub folders: Vec<PathBuf>,
    pub full: bool,
    pub stopped: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub refreshed: AtomicUsize,
}
impl Scan {
    pub fn stop(&self) {
        self.stopped.store(true, Relaxed)
    }
    pub fn cancelled(&self) -> bool {
        self.stopped.load(Relaxed)
    }
    pub fn within(&self, path: &Path) -> bool {
        self.folders.is_empty() || self.folders.iter().any(|p| path.starts_with(p))
    }
    pub fn visit(&self, path: &Path) -> bool {
        self.within(path) || self.folders.iter().any(|p| p.starts_with(path))
    }
    pub fn status(&self) -> String {
        if self.cancelled() {
            return "正在停止，保留原曲库".into();
        }
        let n = self.total.load(Relaxed);
        if n == 0 {
            "正在检查文件夹…".into()
        } else {
            format!("已检查 {} / {} 个音频", self.done.load(Relaxed).min(n), n)
        }
    }
}
impl super::Shell {
    pub fn request_scan(&mut self, folders: Vec<PathBuf>, full: bool) {
        if self.scanning {
            return;
        }
        if folders.iter().any(|p| !p.to_str().is_some_and(valid)) {
            self.show_toast("目录已失效，请重新选择".into());
            return;
        }
        self.scan_job = Arc::new(Scan {
            folders,
            full,
            ..Scan::default()
        });
        self.scanning = true;
        self.push_action(super::Action::Rescan)
    }
    pub fn scan_complete(&mut self, readable: bool) {
        self.scanning = false;
        let job = std::mem::take(&mut self.scan_job);
        self.scan_summary = if job.cancelled() {
            "已停止，原曲库未改动".into()
        } else if !readable {
            "未完成，请检查 TF 卡与目录".into()
        } else {
            format!(
                "已检查 {} 个音频 · 重读 {} 个",
                job.done.load(Relaxed),
                job.refreshed.load(Relaxed)
            )
        }
    }
}
#[derive(Default)]
pub struct Slideshow {
    current: Option<(String, usize, String)>,
    pending: Option<Receiver<Option<Vec<Pixel>>>>,
    pub pixels: Option<Vec<Pixel>>,
}
impl Slideshow {
    pub fn load(&mut self, root: &str, i: usize, path: &str) {
        if self
            .current
            .as_ref()
            .is_some_and(|(r, n, s)| r == root && *n == i && s == path)
            || self.pending.is_some()
        {
            return;
        }
        self.current = Some((root.into(), i, path.into()));
        let path = path.to_string();
        let base = PathBuf::from(root);
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("r3-photo".into())
            .spawn(move || {
                #[cfg(target_os = "linux")]
                unsafe {
                    libc::setpriority(libc::PRIO_PROCESS, 0, 14);
                }
                let px = if image(&path) {
                    confined(&base, &path).and_then(|p| crate::cover::screen_photo(&p))
                } else {
                    None
                };
                let _ = tx.send(px);
            });
    }
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.pixels = match rx.try_recv() {
            Ok(p) => p,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => None,
        };
        self.pending = None;
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_paths_and_ancestor_checks_are_component_based() {
        let job = Scan {
            folders: vec!["AC/DC".into(), "现场".into()],
            ..Default::default()
        };
        assert!(job.visit(Path::new("AC")));
        assert!(!job.within(Path::new("AC")));
        assert!(job.within(Path::new("AC/DC/a.flac")));
        assert!(!job.visit(Path::new("AC/DC2")));
        assert!(!job.visit(Path::new("现场2/a.wav")));
        assert!(job.within(Path::new("现场/cd1/a.mp3")));
        for path in [
            "/test.jpeg",
            "../test.jpg",
            "photo/../../a.png",
            "a.jpg\nb.png",
            ".cover.jpg",
            "art/.trash/a.JPG",
            "art/not.flac",
        ] {
            assert!(!image(path))
        }
        assert!(image("我的 照片/风景=1.JPG"))
    }
}
