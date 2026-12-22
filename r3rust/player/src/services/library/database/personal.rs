//! SQL rows retain list order, duplicates, empty playlists, CUE offsets and
//! the full unsigned play serial. The file journal also serves older players.
use super::{open, Connection, Path, Result, MUSIC_DB};
use crate::services::storage::{self, LIKES_PATH, LISTS};
use rusqlite::{params, Error};
use std::{
    fs::{self, File, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    sync::Mutex,
};

// Serialize the one-time file replacement with every personal SQL writer.
// File commits are authoritative even if their SQL projection is delayed.
static PERSONAL: Mutex<()> = Mutex::new(());
static LEGACY_PENDING: super::AtomicBool = super::AtomicBool::new(true);

pub(super) fn migration_pending() -> bool {
    LEGACY_PENDING.load(super::Ordering::Acquire)
}

fn doc(path: &str) -> Result<i32> {
    match path {
        LIKES_PATH => Ok(0),
        LISTS => Ok(1),
        _ => Err(Error::InvalidQuery),
    }
}

fn export(db: &Connection, id: i32) -> Result<String> {
    use std::fmt::Write;
    let mut out = if id == 1 {
        String::from("lists1\n")
    } else {
        String::new()
    };
    let mut stmt = db.prepare(
        "SELECT kind, path, cue, value, last_play, name
        FROM collection WHERE doc=? ORDER BY seq",
    )?;
    let mut rows = stmt.query([id])?;
    while let Some(r) = rows.next()? {
        let field = |n: usize| r.get_ref(n)?.as_str().map_err(|_| Error::InvalidQuery);
        match field(0)? {
            "L" => {
                let _ = writeln!(out, "L\t{}", field(5)?);
                continue;
            }
            "F" => (),
            "T" | "A" => {
                let _ = write!(out, "{}\t", field(0)?);
            }
            "R" => {
                let _ = write!(out, "R\t{}\t", r.get::<_, u8>(3)?);
            }
            "P" => {
                let _ = write!(out, "P\t{}\t{}\t", r.get::<_, u32>(3)?, field(4)?);
            }
            _ => return Err(Error::InvalidQuery),
        }
        let _ = writeln!(out, "{}\t{}", r.get::<_, u32>(2)?, field(1)?);
    }
    Ok(out)
}

fn replace(db: &mut Connection, id: i32, text: &str) -> Result<()> {
    let mut rows = text.lines();
    if id == 1 && rows.next() != Some("lists1") {
        return Err(Error::InvalidQuery);
    }
    let tx = db.transaction()?;
    let mut insert = tx.prepare("INSERT INTO collection VALUES(?,?,?,?,?,?,?,?,?)
        ON CONFLICT(doc,seq) DO UPDATE SET kind=excluded.kind,playlist=excluded.playlist,
        path=excluded.path,cue=excluded.cue,value=excluded.value,last_play=excluded.last_play,name=excluded.name
        WHERE (kind,playlist,path,cue,value,last_play,name) IS NOT
        (excluded.kind,excluded.playlist,excluded.path,excluded.cue,excluded.value,excluded.last_play,excluded.name)")?;
    let mut seq = 0i64;
    let mut list = None;
    for row in rows {
        let (kind, mut rest) = if id == 0 {
            ("F", row)
        } else {
            row.split_once('\t').ok_or(Error::InvalidQuery)?
        };
        let mut value = None;
        let mut last_play = None;
        let mut name = None;
        let mut cue = None;
        let mut path = None;
        if kind == "L" {
            name = Some(rest);
            list = Some(seq);
        } else {
            if matches!(kind, "R" | "P") {
                let (n, tail) = rest.split_once('\t').ok_or(Error::InvalidQuery)?;
                value = Some(n.parse::<u32>().map_err(|_| Error::InvalidQuery)?);
                rest = tail;
                if kind == "P" {
                    let (last, tail) = rest.split_once('\t').ok_or(Error::InvalidQuery)?;
                    last.parse::<u64>().map_err(|_| Error::InvalidQuery)?;
                    last_play = Some(last);
                    rest = tail;
                }
            }
            if kind == "T" && list.is_none() {
                return Err(Error::InvalidQuery);
            }
            let (start, file) = rest.split_once('\t').ok_or(Error::InvalidQuery)?;
            cue = Some(start.parse::<u32>().map_err(|_| Error::InvalidQuery)?);
            path = Some(file);
        }
        let playlist = if matches!(kind, "L" | "T") {
            list
        } else {
            None
        };
        insert.execute(params![
            id, seq, kind, playlist, path, cue, value, last_play, name
        ])?;
        seq += 1;
    }
    drop(insert);
    tx.execute(
        "DELETE FROM collection WHERE doc=?1 AND seq>=?2",
        params![id, seq],
    )?;
    if export(&tx, id)? != text {
        return Err(Error::InvalidQuery);
    }
    tx.commit()
}

// A crash after the checked file was replaced but before SQL commit is
// repaired by replaying that document. Never reintroduce a removed favorite.
fn load(db: &mut Connection, id: i32, text: &str) -> Result<String> {
    if let Ok(value) = export(db, id) {
        if value == text {
            return Ok(value);
        }
    }
    replace(db, id, text)?;
    Ok(text.to_owned())
}

pub(crate) fn restore() -> (Option<String>, Option<String>) {
    let _lock = PERSONAL.lock().unwrap();
    let mut db = open(Path::new(MUSIC_DB), true);
    if let Ok(db) = &db {
        LEGACY_PENDING.store(
            !matches!(super::header(db), Ok((_, super::VERSION))),
            super::Ordering::Release,
        );
    } else if let Err(e) = &db {
        eprintln!("sqlite: using recovery documents: {e}");
    }
    let mut read = |path| {
        let text = storage::read(path).ok()?;
        if let Ok(db) = &mut db {
            match load(db, doc(path).ok()?, &text) {
                Ok(s) => return Some(s),
                Err(e) => eprintln!("sqlite: document replay deferred: {e}"),
            }
        }
        Some(text)
    };
    (read(LISTS), read(LIKES_PATH))
}

pub(crate) fn saved(path: &str, text: &str) {
    let _lock = PERSONAL.lock().unwrap();
    if let Err(e) =
        open(Path::new(MUSIC_DB), true).and_then(|mut db| replace(&mut db, doc(path)?, text))
    {
        eprintln!("sqlite: durable document pending replay: {e}");
    }
}

// Only after the SD snapshot is durable. Rebuild just the private rows in
// a small file instead of journalling and vacuuming the entire old database.
pub(super) fn retire_catalog() {
    if !migration_pending() || cfg!(test) {
        return;
    }
    let _lock = PERSONAL.lock().unwrap();
    let path = Path::new(MUSIC_DB);
    let Ok(db) = open(path, false) else { return };
    if !matches!(super::header(&db), Ok((super::APPLICATION, super::LEGACY))) {
        return;
    }
    let docs = [storage::read(LIKES_PATH).ok(), storage::read(LISTS).ok()];
    let Some(pages) = super::device_limit()
        .and_then(|n| n.checked_sub(fs::metadata(path).ok()?.len() / super::PAGE))
    else {
        return;
    };
    match compact(path, db, docs, pages) {
        Ok(()) => {
            LEGACY_PENDING.store(false, super::Ordering::Release);
            eprintln!("sqlite: device collection migrated to v2");
        }
        Err(e) => eprintln!("sqlite: keeping legacy database: {e}"),
    }
}

fn compact(path: &Path, db: Connection, docs: [Option<String>; 2], pages: u64) -> Result<()> {
    let bad = |_| Error::InvalidQuery;
    let Some(parent) = path.parent() else {
        return Err(Error::InvalidQuery);
    };
    if super::header(&db)? != (super::APPLICATION, super::LEGACY)
        || db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name NOT IN
        ('metadata','songs','collection','by_song','playlist_entries')",
            [],
            |r| r.get::<_, u64>(0),
        )? != 0
    {
        return Err(Error::InvalidQuery);
    }
    for (id, doc) in docs.iter().enumerate() {
        let original = export(&db, id as i32)?;
        let expected = doc
            .as_deref()
            .unwrap_or(if id == 0 { "" } else { "lists1\n" });
        if original != expected {
            return Err(Error::InvalidQuery);
        }
    }
    drop(db);
    let tmp = path.with_extension("v2.new");
    if tmp.exists() {
        // An interrupted attempt can only leave a private, known v2 stage.
        if super::header(&open(&tmp, false)?)? != (super::APPLICATION, super::VERSION) {
            return Err(Error::InvalidQuery);
        }
        fs::remove_file(&tmp).map_err(bad)?;
    }
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(bad)?;
    let result = (|| {
        let mut new = super::connect(&tmp, super::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        new.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;")?;
        super::set_limit(&new, pages)?;
        super::initialize(
            &mut new,
            super::APPLICATION,
            super::VERSION,
            super::PERSONAL_SCHEMA,
        )?;
        for (id, text) in docs.iter().enumerate() {
            if let Some(text) = text {
                replace(&mut new, id as i32, text)?;
            }
        }
        new.close().map_err(|(_, e)| e)?;
        file.sync_all().map_err(bad)?;
        let check = open(&tmp, false)?;
        if check.query_row("PRAGMA integrity_check(1)", [], |r| r.get::<_, String>(0))? != "ok" {
            return Err(Error::InvalidQuery);
        }
        for (id, text) in docs.iter().enumerate() {
            if let Some(text) = text {
                if export(&check, id as i32)? != *text {
                    return Err(Error::InvalidQuery);
                }
            }
        }
        drop(check);
        fs::rename(&tmp, path).map_err(bad)?;
        File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(bad)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
#[test]
fn document_replay_is_exact_and_transactional() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(super::PERSONAL_SCHEMA).unwrap();
    let original="lists1\nA\t8\ta\nP\t3\t18446744073709551615\t0\t音轨\nR\t5\t1234\tb\nL\t空\nL\t收藏\nT\t10\ta\nT\t11\ta\n";
    assert_eq!(load(&mut db, 1, original).unwrap(), original);
    replace(&mut db, 0, "11\ta\n").unwrap();
    assert!(replace(&mut db, 1, "lists1\nA\t0\ta\nX\t2\tb\n").is_err());
    assert_eq!(export(&db, 1).unwrap(), original);
    assert_eq!(load(&mut db, 0, "").unwrap(), "");
    assert_eq!(export(&db, 0).unwrap(), "");
    assert_eq!(
        load(&mut db, 1, "lists1\nL\t空\n").unwrap(),
        "lists1\nL\t空\n"
    );
    assert_eq!(export(&db, 1).unwrap(), "lists1\nL\t空\n");
}

#[test]
fn only_checked_rows_survive_compaction_and_low_space_preserves_legacy() {
    let dir = std::env::temp_dir().join(format!("lyra-private-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("music.sqlite3");
    let mut db = Connection::open(&path).unwrap();
    super::initialize(
        &mut db,
        super::APPLICATION,
        super::LEGACY,
        super::PERSONAL_SCHEMA,
    )
    .unwrap();
    db.execute_batch(super::CATALOG_SCHEMA).unwrap();
    let first = "0\t/a.flac\n";
    let lists = "lists1\nL\t空\nL\t混合\nT\t13\t/a.flac\nT\t13\t/a.flac\n";
    replace(&mut db, 0, first).unwrap();
    replace(&mut db, 1, lists).unwrap();
    let docs = [Some(first.to_string()), Some(lists.to_string())];
    let backup = fs::read(&path).unwrap();
    assert!(compact(&path, db, [None, None], 256).is_err());
    assert!(compact(&path, open(&path, false).unwrap(), docs.clone(), 3).is_err());
    assert_eq!(fs::read(&path).unwrap(), backup);
    compact(&path, open(&path, false).unwrap(), docs, 256).unwrap();
    let db = open(&path, false).unwrap();
    assert_eq!(
        super::header(&db).unwrap(),
        (super::APPLICATION, super::VERSION)
    );
    assert_eq!(export(&db, 0).unwrap(), first);
    assert_eq!(export(&db, 1).unwrap(), lists);
    assert!(db.prepare("SELECT * FROM songs").is_err());
    assert!(db.prepare("SELECT * FROM metadata").is_err());
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}
