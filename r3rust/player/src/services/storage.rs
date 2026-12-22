//! Versioned player data on userdata. Only these legacy basenames are imported.
//! The appliance exposes /data as a symlink to /usr/data. Never walk the mount
//! tree (including the TF card), Wi-Fi credentials or HiBy's configuration.
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const ROOT: &str = "/usr/data/lyra";
const VERSION: &str = "2\n";
const STAGE: &str = ".lyra-v2.import";
const AUTO: &str = "backups/auto";

macro_rules! documents {
    ($($name:ident: $relative:literal),+ $(,)?) => {
        $(pub(crate) const $name: &str = concat!("/usr/data/lyra/", $relative);)+
        const PROTECTED: &[&str] = &[$($name),+];
    };
}

// Basenames are unique, so a document can be addressed in both the original
// flat directory and the automatic backup directory without a second index.
documents! {
    PREFS: "config/preferences-v1.txt",
    DARK_PATH: "config/ui.conf",
    EQ_PATH: "config/eq.conf",
    BLUETOOTH: "config/bluetooth-v1",
    CARD_GUARD: "config/card-guard-v1",
    GRID_CONF: "apps/home/home-v2.conf",
    HOME_CONF: "apps/home/home.conf",
    STATE_PATH: "state/state.txt",
    LIKES_PATH: "shared/music/favorites.tsv",
    LISTS: "shared/music/playlists-v1.txt",
    LYRIC_OFFSETS: "shared/music/lyric-offsets-v1.txt",
    BACKUP: "backups/manual/backup-v1.txt",
}

// Rebuildable data keeps its streaming format. The library also defines the
// meaning of the queue's qidx values, so publish it in the same transaction.
pub const LIBRARY: &str = "/usr/data/lyra/shared/music/library.txt";
pub(crate) const MUSIC_DB: &str = "/usr/data/lyra/shared/music/music.sqlite3";
pub const TAGS: &str = "/usr/data/lyra/cache/tags-v1.tsv";
pub(crate) const EVENTS: &str = "/usr/data/lyra/logs/events.log";
pub(crate) const UI_LOG: &str = "/usr/data/lyra/logs/ui-diag.log";
pub(crate) const FRAMES: &str = "/usr/data/lyra/logs/uxframes.csv";

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

fn relative(path: &str) -> &Path {
    Path::new(path).strip_prefix(ROOT).unwrap()
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

fn backup(root: &Path, path: &str) -> PathBuf {
    root.join(AUTO).join(name(path))
}

// Fail closed on redirection and on I/O errors. Only ENOENT means absent.
fn exists(path: &Path, directory: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if (directory && m.is_dir()) || (!directory && m.is_file()) => Ok(true),
        Ok(_) => Err(invalid("unexpected file type in user data")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn mkdir(path: &Path) -> io::Result<()> {
    if !exists(path, true)? {
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    Ok(())
}

fn directories(root: &Path) -> io::Result<()> {
    mkdir(root)?;
    for dir in [
        "config",
        "apps",
        "apps/home",
        "shared",
        "shared/music",
        "state",
        "cache",
        "logs",
        "backups",
        "backups/manual",
        AUTO,
    ] {
        mkdir(&root.join(dir))?;
    }
    Ok(())
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

fn temp(path: &Path) -> io::Result<PathBuf> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    if exists(&tmp, false)? {
        // Only our private scratch file. Never open a leftover hard link for writing.
        fs::remove_file(&tmp)?;
    }
    Ok(tmp)
}

fn scratch(tmp: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(tmp)
}

fn atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = temp(path)?;
    let mut file = scratch(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    sync_dir(path.parent().unwrap())
}

// v2 wraps the exact v1 payload, including unknown preference keys, NULs in
// manual exports and CUE positions. Check the name too, to detect swapped files.
fn checksum(path: &str, text: &str) -> u32 {
    let mut crc = crc32fast::Hasher::new();
    crc.update(name(path).as_bytes());
    crc.update(b"\0");
    crc.update(text.as_bytes());
    crc.finalize()
}

fn encode(path: &str, text: &str) -> String {
    format!("lyra2 {:08x}\n{text}", checksum(path, text))
}

fn decode<'a>(path: &str, document: &'a str) -> io::Result<&'a str> {
    let (header, text) = document
        .split_once('\n')
        .ok_or_else(|| invalid("missing header"))?;
    if header
        .strip_prefix("lyra2 ")
        .and_then(|v| u32::from_str_radix(v, 16).ok())
        != Some(checksum(path, text))
    {
        return Err(invalid("bad user document checksum"));
    }
    Ok(text)
}

pub(crate) fn read(path: &str) -> io::Result<String> {
    let mut document = fs::read_to_string(path)?;
    let offset = document.len() - decode(path, &document)?.len();
    document.drain(..offset);
    Ok(document)
}

// Called on the existing per-file writer, never by the frame scheduler.
// A hard link pins the old immutable inode without copying a large queue
// every five seconds. All active writes replace the inode, never truncate it.
fn commit(root: &Path, path: &str, text: &str) -> io::Result<()> {
    let active = root.join(relative(path));
    let previous = backup(root, path);
    let next = encode(path, text);
    if exists(&active, false)? {
        let old = fs::read_to_string(&active)?;
        decode(path, &old)?;
        if old == next {
            return Ok(());
        }
        let tmp = temp(&previous)?;
        match fs::hard_link(&active, &tmp) {
            Ok(()) => {
                fs::rename(&tmp, &previous)?;
                // rename is a no-op if a previous attempt stopped after rotation.
                if tmp.try_exists()? {
                    fs::remove_file(tmp)?;
                }
                sync_dir(previous.parent().unwrap())?;
            }
            Err(_) => atomic(&previous, old.as_bytes())?,
        }
    } else {
        if exists(&previous, false)? {
            return Err(invalid("missing active document; recover before writing"));
        }
        atomic(&previous, next.as_bytes())?;
    }
    atomic(&active, next.as_bytes())
}

pub(crate) fn protected(path: &str) -> bool {
    PROTECTED.contains(&path)
}

pub(crate) fn save(path: &str, text: &str) -> io::Result<()> {
    debug_assert!(protected(path));
    commit(Path::new(ROOT), path, text)?;
    if matches!(path, LISTS | LIKES_PATH) {
        // The recovery document must be durable before advancing its SQL projection.
        super::library::database::personal::saved(path, text);
    }
    Ok(())
}

fn check_legacy(path: &str, text: &str) -> io::Result<()> {
    use super::{collection::Collection, preferences::Preferences};
    let usable = match path {
        PREFS => Preferences::decode(text).is_some(),
        LISTS => Collection::decode(text).is_some(),
        LYRIC_OFFSETS => Collection::default().load_offsets(text),
        LIKES_PATH => text.lines().all(|line| {
            line.split_once('\t')
                .is_some_and(|(ms, p)| ms.parse::<u32>().is_ok() && !p.is_empty())
        }),
        STATE_PATH => {
            text.lines().next() == Some("v1")
                && ["cur=", "pos="].iter().all(|key| {
                    text.lines().any(|line| {
                        line.strip_prefix(key)
                            .is_some_and(|v| v.parse::<u32>().is_ok())
                    })
                })
        }
        GRID_CONF => text.starts_with("v2 "),
        DARK_PATH => text.lines().any(|l| matches!(l, "dark=0" | "dark=1")),
        _ => true,
    };
    if usable {
        Ok(())
    } else {
        Err(invalid("unrecognized legacy data"))
    }
}

// The catalog and tag cache can be several MiB each. Verify the staged copy
// without allocating two additional library-sized buffers on a cold boot.
fn copy_index(src: &Path, dst: &Path) -> io::Result<()> {
    let tmp = temp(dst)?;
    let mut source = File::open(src)?;
    let mut out = scratch(&tmp)?;
    io::copy(&mut source, &mut out)?;
    out.sync_all()?;
    drop(out);
    let mut original = File::open(src)?;
    let mut copy = File::open(&tmp)?;
    let mut a = [0; 8192];
    let mut b = [0; 8192];
    loop {
        let n = original.read(&mut a)?;
        copy.read_exact(&mut b[..n])?;
        if a[..n] != b[..n] || (n == 0 && copy.read(&mut b)? != 0) {
            return Err(invalid("index readback failed"));
        }
        if n == 0 {
            break;
        }
    }
    fs::rename(tmp, dst)?;
    sync_dir(dst.parent().unwrap())
}

fn import(parent: &Path, root: &Path) -> io::Result<()> {
    let old = parent.join("r3dev");
    exists(&old, true)?;
    let stage = parent.join(STAGE);
    directories(&stage)?;
    let mut count = 0;
    for &path in PROTECTED.iter().chain([&LIBRARY, &TAGS]) {
        let src = old.join(name(path));
        let dst = stage.join(relative(path));
        let spare = backup(&stage, path);
        let targets = std::iter::once(&dst).chain(protected(path).then_some(&spare));
        // Rebuild an interrupted staging area from the still authoritative
        // originals. Never re-use a file that disappeared before the retry.
        if !exists(&src, false)? {
            for p in targets {
                if exists(p, false)? {
                    fs::remove_file(p)?;
                }
            }
            continue;
        }
        if !protected(path) {
            exists(&dst, false)?;
            copy_index(&src, &dst)?;
            count += 1;
            continue;
        }
        let text = fs::read_to_string(&src)?;
        check_legacy(path, &text).map_err(|e| invalid_file(path, e))?;
        let bytes = encode(path, &text);
        for p in targets {
            exists(p, false)?;
            atomic(p, bytes.as_bytes())?;
            if fs::read(p)? != bytes.as_bytes() {
                return Err(invalid("migration readback failed"));
            }
        }
        count += 1;
    }
    atomic(&stage.join("schema-version"), VERSION.as_bytes())?;
    // No reader can observe a half-migrated library and playback state.
    for parent_dir in ["apps", "shared", "backups", ""] {
        sync_dir(&stage.join(parent_dir))?;
    }
    fs::rename(stage, root)?;
    sync_dir(parent)?;
    eprintln!("lyra storage: migrated {count} files to v2");
    Ok(())
}

fn invalid_file(path: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", name(path)))
}

fn checked(file: &Path, path: &str) -> io::Result<Option<Vec<u8>>> {
    if !exists(file, false)? {
        return Ok(None);
    }
    let bytes = fs::read(file)?;
    let valid = std::str::from_utf8(&bytes)
        .ok()
        .is_some_and(|s| decode(path, s).is_ok());
    Ok(valid.then_some(bytes))
}

fn recover(root: &Path, path: &str) -> io::Result<()> {
    let active = root.join(relative(path));
    let previous = backup(root, path);
    match (checked(&active, path)?, checked(&previous, path)?) {
        (Some(_), Some(_)) => Ok(()),
        (Some(bytes), None) => atomic(&previous, &bytes),
        (None, Some(bytes)) => {
            atomic(&active, &bytes)?;
            eprintln!("lyra storage: recovered {}", name(path));
            Ok(())
        }
        (None, None) if !active.try_exists()? && !previous.try_exists()? => Ok(()),
        _ => Err(invalid("no intact copy; refusing to reset")),
    }
}

fn prepare(parent: &Path) -> io::Result<()> {
    let root = parent.join("lyra");
    if !exists(&root, true)? {
        return import(parent, &root);
    }
    let marker = root.join("schema-version");
    if !exists(&marker, false)? || fs::read_to_string(marker)? != VERSION {
        return Err(invalid("unknown LYRA schema; refusing to overwrite"));
    }
    directories(&root)?;
    for &path in PROTECTED {
        recover(&root, path).map_err(|e| invalid_file(path, e))?;
    }
    Ok(())
}

pub(crate) fn init() -> io::Result<()> {
    prepare(Path::new("/usr/data"))
}

#[cfg(test)]
mod tests;
