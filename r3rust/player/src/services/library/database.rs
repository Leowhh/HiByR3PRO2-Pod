//! Split storage: the removable catalog never contains the player's private
//! collection. Queue order and checked recovery documents stay on the device.
use crate::{
    services::{card::Card, storage::MUSIC_DB},
    shell::Track,
};
use rusqlite::{Connection, OpenFlags, Result};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, OnceLock, Weak,
};

mod catalog;
pub(super) use catalog::allocated;
mod incremental;
pub(crate) mod personal;
mod songs;
pub(super) use incremental::sources;
pub(crate) use incremental::Fresh;
#[cfg(test)]
mod tests;

const APPLICATION: i32 = 0x4c595241; // LYRA
const VERSION: i32 = 2;
const LEGACY: i32 = 1;
const PAGE: u64 = 4096;
const MIB: u64 = 1024 * 1024;
const CATALOG_SCHEMA: &str = "
CREATE TABLE metadata(id INTEGER PRIMARY KEY CHECK(id=1), identity BLOB NOT NULL,
    filter BLOB NOT NULL, checksum INTEGER NOT NULL);
CREATE TABLE songs(id INTEGER PRIMARY KEY, path TEXT NOT NULL, cue INTEGER NOT NULL,
    title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, owner TEXT NOT NULL,
    genre TEXT NOT NULL, year TEXT NOT NULL, composer TEXT NOT NULL, hires TEXT NOT NULL,
    format TEXT NOT NULL);";
const PERSONAL_SCHEMA: &str = "
CREATE TABLE collection(doc INTEGER NOT NULL, seq INTEGER NOT NULL, kind TEXT NOT NULL,
    playlist INTEGER, path TEXT, cue INTEGER, value INTEGER, last_play TEXT, name TEXT,
    PRIMARY KEY(doc,seq)) WITHOUT ROWID;
CREATE INDEX by_song ON collection(path,cue,kind);
CREATE INDEX playlist_entries ON collection(playlist,seq) WHERE playlist IS NOT NULL;";

// Allow the next upload, the installer's 1 MiB guard and an additional
// 512 KiB margin. Do not count on UBIFS compression or TF-card free space.
fn page_limit(free: u64, exe: u64, existing: u64) -> Option<u64> {
    let reserve = exe.max(11 * MIB) + MIB + MIB / 2;
    let growth = free.checked_sub(reserve)?;
    Some((existing + growth.min(3 * MIB)) / PAGE)
}

fn device_limit() -> Option<u64> {
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c"/usr/data".as_ptr(), &mut fs) } != 0 {
        return None;
    }
    let free = (fs.f_bavail as u64).saturating_mul(fs.f_bsize as u64);
    let exe = std::fs::metadata("/proc/self/exe").ok()?.len();
    let existing = std::fs::metadata(MUSIC_DB).map_or(0, |m| m.len());
    page_limit(free, exe, existing)
}

fn connect(path: &Path, flags: OpenFlags) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        flags | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(std::time::Duration::from_millis(150))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA cache_size=-96; PRAGMA temp_store=MEMORY; PRAGMA mmap_size=0;")?;
    Ok(db)
}

fn header(db: &Connection) -> Result<(i32, i32)> {
    Ok((
        db.query_row("PRAGMA application_id", [], |r| r.get(0))?,
        db.query_row("PRAGMA user_version", [], |r| r.get(0))?,
    ))
}

fn initialize(db: &mut Connection, id: i32, version: i32, schema: &str) -> Result<()> {
    let tx = db.transaction()?;
    tx.execute_batch(schema)?;
    tx.pragma_update(None, "application_id", id)?;
    tx.pragma_update(None, "user_version", version)?;
    tx.commit()
}

fn set_limit(db: &Connection, pages: u64) -> Result<()> {
    if pages < 16 || db.query_row("PRAGMA page_size", [], |r| r.get::<_, u64>(0))? != PAGE {
        return Err(rusqlite::Error::InvalidQuery);
    }
    db.pragma_update_and_check(None, "max_page_count", pages.min(0xffff_fffe) as i64, |r| {
        if r.get::<_, u64>(0)? > pages {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    })
}

// Only this connection can create an on-device database. An old combined
// library remains usable for personal edits until the card copy is durable.
fn open(path: &Path, write: bool) -> Result<Connection> {
    let limit = if write && path == Path::new(MUSIC_DB) {
        Some(
            device_limit()
                .filter(|p| *p >= 16)
                .ok_or(rusqlite::Error::InvalidQuery)?,
        )
    } else {
        None
    };
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let mut db = connect(path, flags)?;
    if let Some(pages) = limit {
        set_limit(&db, pages)?;
    }
    match header(&db)? {
        (APPLICATION, LEGACY | VERSION) => (),
        (0, 0)
            if write
                && db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
                    r.get::<_, i32>(0)
                })? == 0 =>
        {
            initialize(&mut db, APPLICATION, VERSION, PERSONAL_SCHEMA)?;
        }
        _ => return Err(rusqlite::Error::InvalidQuery),
    }
    Ok(db)
}

pub(crate) type Groups = Vec<(String, Vec<usize>)>;
pub(crate) type Facets = [Groups; 5];

/// One owner per published catalog. Only workers touch SQLite and audio files.
/// Reopening a window borrows complete results without an extra set of rows.
#[derive(Default)]
pub(crate) struct Index {
    pub(crate) facets: OnceLock<Arc<Facets>>,
    pub(crate) search: OnceLock<Arc<super::group::Prepared>>,
    // A slow mount and the post-scan worker may overlap. Only the workers
    // wait for the read. A separate Arc never pins a superseded catalog.
    disk_read: Arc<OnceLock<bool>>,
    volume: OnceLock<Option<Card>>,
    running: AtomicBool,
    failed: AtomicBool,
}

impl Index {
    pub(crate) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub(crate) fn scan_failed(&self) {
        self.failed.store(true, Ordering::Release);
    }

    pub(crate) fn bind(&self, card: Option<&Card>) -> bool {
        self.volume.get_or_init(|| card.cloned()).as_ref() == card
    }

    // Consult the matching card while its free-cluster scan is in flight.
    // A miss must not open a single source file or create an empty database.
    pub(crate) fn prefetch(self: &Arc<Self>, tracks: &Arc<Vec<Track>>, cid: u64) {
        if tracks.is_empty() || self.facets.get().is_some() || self.running.load(Ordering::Acquire)
        {
            return;
        }
        let owner = Arc::downgrade(self);
        let tracks = Arc::clone(tracks);
        let _ = std::thread::Builder::new()
            .name("cached-index".into())
            .spawn(move || {
                crate::platform::io::background_priority();
                let now = std::time::Instant::now();
                let Some(card) = Card::mounted().filter(|c| c.cid == Some(cid)) else {
                    return;
                };
                if !owner.upgrade().is_some_and(|index| index.bind(Some(&card))) {
                    return;
                }
                if songs::restore(&owner, &tracks, &card) {
                    eprintln!(
                        "sqlite: prefetched {} tracks in {}ms",
                        tracks.len(),
                        now.elapsed().as_millis()
                    );
                }
            });
    }

    pub(crate) fn start(
        self: &Arc<Self>,
        tracks: &Arc<Vec<Track>>,
        card: Option<Card>,
        fresh: Fresh,
    ) {
        if !self.bind(card.as_ref())
            // A reboot can interrupt migration after the SD rename but before
            // personal compaction. A prefetch hit must not suppress that retry.
            || (self.facets.get().is_some()
                && !(card.is_some() && self.disk_read.get() == Some(&true)
                    && personal::migration_pending()))
            || self.running.swap(true, Ordering::AcqRel)
        {
            return;
        }
        self.failed.store(false, Ordering::Release);
        let work = Arc::downgrade(self);
        let tracks = Arc::clone(tracks);
        let result = std::thread::Builder::new()
            .name("music-index".into())
            .spawn(move || {
                crate::platform::io::background_priority();
                let now = std::time::Instant::now();
                let complete = songs::prepare(&work, &tracks, card.as_ref(), fresh);
                if let Some(index) = work.upgrade() {
                    index.failed.store(!complete, Ordering::Release);
                    index.running.store(false, Ordering::Release);
                    eprintln!(
                        "sqlite: index ready={complete} tracks={} elapsed_ms={}",
                        tracks.len(),
                        now.elapsed().as_millis()
                    );
                }
            });
        if result.is_err() {
            self.failed.store(true, Ordering::Release);
            self.running.store(false, Ordering::Release);
        }
    }
}

fn yield_for_input(owner: &Weak<Index>) -> bool {
    while super::defer_card_work() && owner.strong_count() != 0 {
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    owner.strong_count() != 0
}
