//! Two generations live on the same card. Only the older one may be moved
//! to staging. A half-written stage is never considered a published revision.
use super::{
    connect, header, initialize, set_limit, Card, Connection, OpenFlags, Path, Result, MIB, PAGE,
};
use crate::services::card::{available, fd_path};
use rusqlite::Error;
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    sync::Mutex,
};

const DIR: &str = ".lyra-library-v1";
const FILE: &str = "catalog.sqlite3";
const SECOND: &str = "catalog-b.sqlite3";
const STAGE: &str = "catalog.new";
const SPARE: &str = "catalog-retry.new";
const APPLICATION: i32 = 0x4c595243; // LYRC, independent of the device's LYRA database
const VERSION: i32 = 2;
// The row position in the UI changes whenever a file sorts before it.
// Preserve duplicate zero-offset CUE entries by numbering ties only.
const SCHEMA: &str = "
CREATE TABLE metadata(id INTEGER PRIMARY KEY CHECK(id=1), identity BLOB NOT NULL,
    filter BLOB NOT NULL, checksum INTEGER NOT NULL, generation INTEGER NOT NULL, cid INTEGER);
CREATE TABLE songs(path TEXT NOT NULL, cue INTEGER NOT NULL, part INTEGER NOT NULL,
    title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, owner TEXT NOT NULL,
    genre TEXT NOT NULL, year TEXT NOT NULL, composer TEXT NOT NULL, hires TEXT NOT NULL,
    format TEXT NOT NULL, source BLOB NOT NULL, PRIMARY KEY(path,cue,part)) WITHOUT ROWID;";
const RESERVE: u64 = 256 * MIB;
static WRITER: Mutex<()> = Mutex::new(());

pub(in crate::services::library) fn allocated(card: &Card) -> u64 {
    let Some(dir) = card.directory(DIR, None) else {
        return 0;
    };
    let base = fd_path(&dir);
    let mut n = dir.metadata().map_or(0, |m| m.blocks());
    for name in [FILE, SECOND, STAGE, SPARE] {
        if let Ok(m) = fs::symlink_metadata(base.join(name)) {
            if m.is_file() {
                n = n.saturating_add(m.blocks());
            }
        }
    }
    n.saturating_mul(512)
}

fn io_ok<T>(value: io::Result<T>) -> Result<T> {
    value.map_err(|_| Error::InvalidQuery)
}

// The Unix SQLite VFS resolves symlinks. Pass a real, existing path with
// NOFOLLOW and without CREATE. All directory mutations use the checked fd.
fn path(dir: &File, name: &str) -> Result<PathBuf> {
    let path = io_ok(fs::read_link(fd_path(dir)))?.join(name);
    let real = io_ok(fs::symlink_metadata(&path))?;
    let anchored = io_ok(fs::symlink_metadata(fd_path(dir).join(name)))?;
    if !real.is_file()
        || real.dev() != anchored.dev()
        || real.ino() != anchored.ino()
        || real.dev() != io_ok(dir.metadata())?.dev()
        || real.nlink() != 1
    {
        return Err(Error::InvalidQuery);
    }
    Ok(path)
}

fn verified(path: &Path) -> Result<Connection> {
    let name = path.to_str().ok_or(Error::InvalidQuery)?;
    if !path.is_absolute() || name.contains(['?', '#', '%']) {
        return Err(Error::InvalidQuery);
    }
    let uri = format!("file:{name}?immutable=1");
    let db = connect(
        Path::new(&uri),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    // A card may have been edited by another device. Bound any single
    // SQLite value, including the largest (16,384 * 39 byte) search mask.
    db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, MIB as i32)?;
    let (app, version) = header(&db)?;
    if app != APPLICATION || !matches!(version, 1 | VERSION) {
        return Err(Error::InvalidQuery);
    }
    // Never update an externally extended schema (triggers, extra tables,
    // indexes etc). Compare the actual CREATE statements before reuse.
    let schema = if version == 1 {
        super::CATALOG_SCHEMA
    } else {
        SCHEMA
    };
    let mut stmt = db.prepare("SELECT sql FROM sqlite_schema ORDER BY name")?;
    let mut rows = stmt.query([])?;
    for sql in schema.split_terminator(';') {
        if rows
            .next()?
            .ok_or(Error::InvalidQuery)?
            .get::<_, String>(0)?
            != sql.trim()
        {
            return Err(Error::InvalidQuery);
        }
    }
    if rows.next()?.is_some() {
        return Err(Error::InvalidQuery);
    }
    drop(rows);
    drop(stmt);
    Ok(db)
}

fn generation(db: &Connection) -> Result<i64> {
    if header(db)?.1 == 1 {
        return Ok(0);
    }
    db.query_row(
        "SELECT generation FROM metadata WHERE id=1 AND generation>0",
        [],
        |r| r.get(0),
    )
}

fn latest(dir: &File) -> Option<(&'static str, i64, Connection)> {
    [FILE, SECOND]
        .into_iter()
        .filter_map(|name| {
            let db = verified(&path(dir, name).ok()?).ok()?;
            Some((name, generation(&db).ok()?, db))
        })
        .max_by_key(|(_, rev, _)| *rev)
}

pub(super) fn read(card: &Card) -> Result<Connection> {
    let dir = card.directory(DIR, None).ok_or(Error::InvalidQuery)?;
    let (_, _, db) = latest(&dir).ok_or(Error::InvalidQuery)?;
    if !card.current()
        || (header(&db)?.1 == VERSION
            && db.query_row("SELECT cid FROM metadata WHERE id=1", [], |r| {
                r.get::<_, Option<i64>>(0)
            })? != card.cid.map(|n| n as i64))
    {
        return Err(Error::InvalidQuery);
    }
    Ok(db)
}

pub(super) fn with_reader<T>(card: &Card, f: impl FnOnce(Connection) -> Result<T>) -> Result<T> {
    let _guard = WRITER.lock().unwrap();
    f(read(card)?)
}

fn existing(dir: &File, name: &str) -> Result<Option<(u64, u64)>> {
    match fs::symlink_metadata(fd_path(dir).join(name)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(m) => {
            verified(&path(dir, name)?)?;
            Ok(Some((m.dev(), m.ino())))
        }
        _ => Err(Error::InvalidQuery),
    }
}

fn budget(free: u64) -> Result<u64> {
    // Leave a cluster margin in addition to the same user headroom as
    // artwork. The old snapshot remains allocated throughout this write.
    free.checked_sub(RESERVE + MIB)
        .map(|n| n / PAGE)
        .filter(|&n| n >= 16)
        .ok_or(Error::InvalidQuery)
}

pub(super) fn publish(
    card: &Card,
    live: impl Fn() -> bool,
    write: impl FnOnce(&mut Connection) -> Result<()>,
) -> Result<()> {
    let _guard = WRITER.lock().unwrap();
    if !live() {
        return Err(Error::InvalidQuery);
    }
    let dir = card
        .directory(DIR, Some(RESERVE + 2 * MIB))
        .ok_or(Error::InvalidQuery)?;
    let (active, rev) = latest(&dir).map_or((SECOND, 0), |(n, g, _)| (n, g));
    let next = rev.checked_add(1).ok_or(Error::InvalidQuery)?;
    let name = if active == FILE { SECOND } else { FILE };
    let original = existing(&dir, active)?;
    let standby = existing(&dir, name)?;
    let dest = fd_path(&dir).join(name);
    // Power may have failed before SQLite finished the staging header.
    // Keep unidentifiable bytes untouched and use a bounded alternate name.
    let (stage, orphan) = [STAGE, SPARE]
        .into_iter()
        .find_map(|slot| existing(&dir, slot).ok().map(|old| (slot, old)))
        .ok_or(Error::InvalidQuery)?;
    let tmp = fd_path(&dir).join(stage);
    if orphan.is_some() {
        io_ok(fs::remove_file(&tmp))?;
    }
    let free = available(&dir).ok_or(Error::InvalidQuery)?;
    let mut pages = budget(free)?;
    let mut reuse = false;
    if standby.is_some() {
        let old = verified(&path(&dir, name)?)?;
        reuse = header(&old)?.1 == VERSION
            && old
                .query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))
                .is_ok_and(|s| s == "ok");
    }
    if !live() || !card.current() {
        return Err(Error::InvalidQuery);
    }
    let file = if reuse {
        io_ok(fs::rename(&dest, &tmp))?;
        io_ok(dir.sync_all())?;
        let file = io_ok(
            OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&tmp),
        )?;
        let m = io_ok(file.metadata())?;
        if Some((m.dev(), m.ino())) != standby {
            return Err(Error::InvalidQuery);
        }
        pages += m.len() / PAGE;
        file
    } else {
        io_ok(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&tmp),
        )?
    };
    let result = (|| {
        // The second generation can start with a byte-for-byte seed once.
        // Subsequent updates reconcile the inactive generation in place.
        let seed = !reuse && rev > 0;
        if seed {
            let mut source = io_ok(File::open(path(&dir, active)?))?;
            let len = io_ok(source.metadata())?.len();
            if len > pages * PAGE || io_ok(io::copy(&mut source, &mut &file))? != len {
                return Err(Error::InvalidQuery);
            }
        }
        if !live() || !card.current() {
            return Err(Error::InvalidQuery);
        }
        let mut db = connect(&path(&dir, stage)?, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, MIB as i32)?;
        db.execute_batch("PRAGMA journal_mode=MEMORY; PRAGMA synchronous=FULL;")?;
        set_limit(&db, pages)?;
        if !reuse && !seed {
            initialize(&mut db, APPLICATION, VERSION, SCHEMA)?;
        } else if header(&db)? != (APPLICATION, VERSION) {
            return Err(Error::InvalidQuery);
        }
        write(&mut db)?;
        if db.execute(
            "UPDATE metadata SET generation=?1,cid=?2 WHERE id=1",
            rusqlite::params![next, card.cid.map(|n| n as i64)],
        )? != 1
        {
            return Err(Error::InvalidQuery);
        }
        db.close().map_err(|(_, e)| e)?;
        io_ok(file.sync_all())?;
        let staged = verified(&path(&dir, stage)?)?;
        let check: String = staged.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if check != "ok"
            || generation(&staged)? != next
            || io_ok(file.metadata())?.ino() != io_ok(fs::symlink_metadata(&tmp))?.ino()
            || existing(&dir, active)? != original
            || existing(&dir, name)? != if reuse { None } else { standby }
            || !card.current()
            || !live()
        {
            return Err(Error::InvalidQuery);
        }
        drop(staged);
        io_ok(fs::rename(&tmp, &dest))?;
        io_ok(dir.sync_all())
    })();
    if result.is_err()
        && file
            .metadata()
            .ok()
            .zip(fs::symlink_metadata(&tmp).ok())
            .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
    {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
pub(super) fn file(root: &Path) -> PathBuf {
    root.join(DIR).join(FILE)
}

#[test]
fn card_budget_is_independent_of_the_installer() {
    assert!(budget(RESERVE + MIB).is_err());
    assert_eq!(budget(RESERVE + 10 * MIB).unwrap(), 9 * MIB / PAGE);
}
