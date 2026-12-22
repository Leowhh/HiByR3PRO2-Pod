//! A cache belongs to one mounted TF volume. Device numbers and mount
//! paths alone can both be reused after removal.
use crate::{metadata, shell::card_guard, system::mounts};
use std::{
    fs::{self, File, OpenOptions},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn mount_id(file: &File) -> Option<u64> {
    fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse().ok())
}

pub(crate) fn available(dir: &File) -> Option<u64> {
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatvfs(dir.as_raw_fd(), &mut st) } != 0 {
        return None;
    }
    Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

#[derive(Clone, Debug)]
pub(crate) struct Card {
    pub(crate) dev: u64,
    pub(crate) writable: bool,
    pub(crate) cid: Option<u64>,
    point: PathBuf,
    block: PathBuf,
    root_ino: u64,
    mount: u64,
    // Linux may recycle mnt_id immediately after MNT_DETACH. Holding an
    // fd pins its identity until every worker using this volume has exited.
    anchor: Arc<File>,
}

impl PartialEq for Card {
    fn eq(&self, other: &Self) -> bool {
        self.mount == other.mount
            && self.dev == other.dev
            && self.root_ino == other.root_ino
            && self.point == other.point
            && self.block == other.block
            && self.cid == other.cid
            && self.writable == other.writable
    }
}
impl Eq for Card {}

impl Card {
    pub(crate) fn mounted() -> Option<Self> {
        let table = mounts::parse(&fs::read_to_string("/proc/mounts").ok()?);
        let e = table.card()?;
        if !matches!(e.fstype.as_str(), "vfat" | "exfat") {
            return None;
        }
        let name = e.dev.rsplit('/').next()?;
        let disk = match name {
            "mmcblk0" | "mmcblk0p1" => "mmcblk0",
            "mmcblk1" | "mmcblk1p1" => "mmcblk1",
            _ => return None,
        };
        let block = Path::new("/sys/class/block").join(name);
        let dev = fs::metadata(&e.dev).ok()?.rdev();
        let root = File::open(&e.point).ok()?;
        if dev == 0 || dev != root.metadata().ok()?.dev() || !block.exists() {
            return None;
        }
        let cid = fs::read_to_string(format!("/sys/block/{disk}/device/cid"))
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|s| metadata::hash(&s));
        Some(Self {
            dev,
            point: e.point.clone().into(),
            block,
            root_ino: root.metadata().ok()?.ino(),
            mount: mount_id(&root)?,
            anchor: Arc::new(root),
            writable: !e.ro && !card_guard::read_only(name),
            cid,
        })
    }

    fn matches(&self, file: &File) -> bool {
        file.metadata().is_ok_and(|m| m.dev() == self.dev) && mount_id(file) == Some(self.mount)
    }

    fn root(&self) -> Option<File> {
        let root = File::open(&self.point).ok()?;
        (self.matches(&root) && self.block.exists() && root.metadata().ok()?.ino() == self.root_ino)
            .then_some(root)
    }

    pub(crate) fn current(&self) -> bool {
        self.root().is_some()
    }

    // Open relative to a checked descriptor. Never mkdir through a stale
    // pathname into the UBIFS mount point underneath a removed card.
    pub(crate) fn directory(&self, name: &str, min_free: Option<u64>) -> Option<File> {
        self.root()?;
        let root = &self.anchor;
        let path = fd_path(root).join(name);
        if let Some(minimum) = min_free {
            if !self.writable || available(root)? < minimum {
                return None;
            }
            if let Err(e) = fs::create_dir(&path) {
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return None;
                }
            }
        }
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)
            .ok()?;
        self.matches(&dir).then_some(dir)
    }

    #[cfg(test)]
    pub(crate) fn fixture(point: &Path, writable: bool) -> Self {
        let root = File::open(point).unwrap();
        Self {
            dev: root.metadata().unwrap().dev(),
            point: point.to_path_buf(),
            block: point.to_path_buf(),
            root_ino: root.metadata().unwrap().ino(),
            mount: mount_id(&root).unwrap(),
            anchor: Arc::new(root),
            writable,
            cid: Some(1),
        }
    }
}

#[test]
fn reused_device_number_or_removed_block_cannot_create_a_cache() {
    let dir = std::env::temp_dir().join(format!("lyra-remount-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut card = Card::fixture(&dir, true);
    card.mount += 1;
    assert!(card.directory("test", Some(1)).is_none());
    card.mount -= 1;
    card.block = dir.join("removed");
    assert!(card.directory("test", Some(1)).is_none());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir(dir).unwrap();
}
