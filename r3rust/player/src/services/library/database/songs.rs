//! A complete, scan-ordered catalog revision is published in one transaction.
//! Neither opening a category nor closing the music app owns this work.
use super::{
    catalog, incremental, personal, yield_for_input, Arc, Card, Connection, Facets, Fresh, Groups,
    Index, Path, Result, Track, Weak, MUSIC_DB,
};
use crate::{metadata, services::library::group::Prepared};
use rusqlite::{params, Error};
use std::collections::BTreeMap;

/// Include scan order, not just the file count. The queue, title permutation
/// and classification members all use this exact sequence of CUE tracks.
fn identity(tracks: &[Track]) -> Vec<u8> {
    let mut h = crc32fast::Hasher::new();
    for tr in tracks {
        for v in [
            &*tr.path,
            &*tr.title,
            &*tr.artist,
            &*tr.album,
            &*tr.album_artist,
            &*tr.ext,
        ] {
            h.update(v.as_bytes());
            h.update(&[0]);
        }
        h.update(&tr.start_ms.to_le_bytes());
        h.update(&tr.end_ms.to_le_bytes());
    }
    let mut key = b"facets-search-1".to_vec();
    key.extend((tracks.len() as u64).to_le_bytes());
    key.extend(h.finalize().to_le_bytes());
    key
}

// Only the v1 format coupled identity to the device TSV. v2 owns the
// complete source values and a tag-only change invalidates the live index.
fn legacy_identity(tracks: &[Track]) -> Vec<u8> {
    let mut key = identity(tracks);
    if let Ok(m) = std::fs::metadata(metadata::CACHE) {
        key.extend(metadata::stamp(&m).to_le_bytes());
        if let Ok(d) = m.modified().and_then(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .map_err(std::io::Error::other)
        }) {
            key.extend(d.subsec_nanos().to_le_bytes());
        }
    }
    key
}

type Maps = [BTreeMap<String, Vec<usize>>; 5];

fn classify(maps: &mut Maps, i: usize, values: [&str; 5], crc: &mut crc32fast::Hasher) {
    for (k, s) in values.into_iter().enumerate() {
        crc.update(s.as_bytes());
        crc.update(&[0]);
        let key = match (k, s) {
            (3, "") => continue,
            (4, "") => "未知格式",
            (_, "") => "未标注",
            _ => s,
        };
        if let Some(g) = maps[k].get_mut(key) {
            g.push(i)
        } else {
            maps[k].insert(key.into(), vec![i]);
        }
    }
}

fn finish(maps: Maps) -> Facets {
    let mut groups = maps.map(|m| m.into_iter().collect::<Groups>());
    groups[1].reverse();
    for g in &mut groups[..3] {
        if let Some(i) = g.iter().position(|p| p.0 == "未标注") {
            let unknown = g.remove(i);
            g.push(unknown);
        }
    }
    groups
}

fn read(
    mut db: Connection,
    key: &[u8],
    tracks: &[Track],
    owner: &Weak<Index>,
    mut migrate: Option<&mut Vec<[String; 5]>>,
) -> Result<(Facets, Option<Prepared>)> {
    let legacy = super::header(&db)?.1 == 1;
    let tx = db.transaction()?;
    let (bytes, checksum): (Vec<u8>, u32) = tx.query_row(
        "SELECT filter, checksum FROM metadata WHERE id=1 AND identity=?1 AND length(filter)<=?2",
        params![key, tracks.len() * 39],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut crc = crc32fast::Hasher::new();
    crc.update(&bytes);
    let mut maps = Maps::default();
    let mut stmt = tx.prepare(if legacy {
        "SELECT id,genre,year,composer,hires,format FROM songs ORDER BY id"
    } else {
        "SELECT path,genre,year,composer,hires,format,cue FROM songs ORDER BY path,cue,part"
    })?;
    let mut rows = stmt.query([])?;
    for i in 0..tracks.len() {
        if i % 64 == 0 && !yield_for_input(owner) {
            return Err(Error::InvalidQuery);
        }
        let r = rows.next()?.ok_or(Error::InvalidQuery)?;
        let matches = if legacy {
            r.get::<_, usize>(0)? == i
        } else {
            r.get_ref(0)?.as_str().ok() == Some(tracks[i].path.as_str())
                && r.get::<_, u32>(6)? == tracks[i].start_ms
        };
        if !matches {
            return Err(Error::InvalidQuery);
        }
        let field = |n: usize| r.get_ref(n)?.as_str().map_err(|_| Error::InvalidQuery);
        let fields = [field(1)?, field(2)?, field(3)?, field(4)?, field(5)?];
        classify(&mut maps, i, fields, &mut crc);
        if let Some(labels) = migrate.as_mut() {
            labels.push(fields.map(str::to_owned));
        }
    }
    if rows.next()?.is_some() || checksum != crc.finalize() {
        return Err(Error::InvalidQuery);
    }
    let filter = if bytes.is_empty() {
        None
    } else {
        Some(Prepared::decode(&bytes, tracks.len()).ok_or(Error::InvalidQuery)?)
    };
    Ok((finish(maps), filter))
}

fn save(
    db: &mut Connection,
    owner: &Weak<Index>,
    key: &[u8],
    tracks: &[Track],
    labels: &[[String; 5]],
    bytes: &[u8],
    crc: u32,
    tags: &metadata::Cache,
) -> Result<()> {
    let tx = db.transaction()?;
    incremental::reconcile(&tx, owner, tracks, labels, tags)?;
    tx.execute(
        "INSERT OR REPLACE INTO metadata VALUES(1,?1,?2,?3,0,NULL)",
        params![key, bytes, crc],
    )?;
    if owner.strong_count() == 0 {
        return Err(Error::InvalidQuery);
    }
    tx.commit()
}

pub(super) fn restore(owner: &Weak<Index>, tracks: &[Track], card: &Card) -> bool {
    let Some(read_once) = owner.upgrade().map(|index| Arc::clone(&index.disk_read)) else {
        return false;
    };
    *read_once.get_or_init(|| {
        if !yield_for_input(owner) {
            return false;
        }
        let Ok((groups, filter)) = catalog::with_reader(card, |db| {
            let key = if super::header(&db)?.1 == 1 {
                legacy_identity(tracks)
            } else {
                identity(tracks)
            };
            read(db, &key, tracks, owner, None)
        }) else {
            return false;
        };
        if !card.current() {
            return false;
        }
        let Some(index) = owner.upgrade() else {
            return false;
        };
        if let Some(filter) = filter {
            let _ = index.search.set(Arc::new(filter));
        }
        let _ = index.facets.set(Arc::new(groups));
        eprintln!("sqlite: catalog hit (SD)");
        true
    })
}

fn persist(
    card: &Card,
    owner: &Weak<Index>,
    key: &[u8],
    tracks: &[Track],
    labels: &[[String; 5]],
    bytes: &[u8],
    checksum: u32,
    tags: &metadata::Cache,
) {
    let stored = catalog::publish(
        card,
        || owner.strong_count() != 0,
        |db| save(db, owner, key, tracks, labels, bytes, checksum, tags),
    );
    match stored {
        Ok(()) => {
            eprintln!("sqlite: catalog stored (SD)");
            personal::retire_catalog();
        }
        Err(e) => eprintln!("sqlite: catalog in memory: {e}"),
    }
}

// Copy only validated classification values. Build a new SD database from
// the scanned tracks, never copy the old file, its free pages or collection.
pub(super) fn migrate(
    old: &Path,
    owner: &Weak<Index>,
    tracks: &[Track],
    card: &Card,
    key: &[u8],
) -> Result<()> {
    let db = super::open(old, false)?;
    if super::header(&db)?.1 != super::LEGACY {
        return Err(Error::InvalidQuery);
    }
    let mut labels = Vec::with_capacity(tracks.len());
    let (groups, filter) = read(db, key, tracks, owner, Some(&mut labels))?;
    if !card.current() {
        return Err(Error::InvalidQuery);
    }
    let index = owner.upgrade().ok_or(Error::InvalidQuery)?;
    let bytes = if let Some(filter) = filter {
        let bytes = filter.encode();
        let _ = index.search.set(Arc::new(filter));
        bytes
    } else {
        Vec::new()
    };
    let _ = index.facets.set(Arc::new(groups));
    drop(index);
    eprintln!("sqlite: validated legacy catalog ({} tracks)", tracks.len());
    if card.writable {
        let mut crc = crc32fast::Hasher::new();
        crc.update(&bytes);
        for label in &labels {
            for field in label {
                crc.update(field.as_bytes());
                crc.update(&[0]);
            }
        }
        persist(
            card,
            owner,
            &identity(tracks),
            tracks,
            &labels,
            &bytes,
            crc.finalize(),
            &Default::default(),
        );
    }
    Ok(())
}

pub(super) fn prepare(
    owner: &Weak<Index>,
    tracks: &[Track],
    card: Option<&Card>,
    mut fresh: Fresh,
) -> bool {
    if !yield_for_input(owner) || card.is_some_and(|c| !c.current()) {
        return false;
    }
    if !fresh.dirty && card.is_some_and(|c| restore(owner, tracks, c)) {
        personal::retire_catalog();
        return true;
    }
    let key = identity(tracks);
    if !fresh.dirty
        && card.is_some_and(|c| {
            migrate(
                Path::new(MUSIC_DB),
                owner,
                tracks,
                c,
                &legacy_identity(tracks),
            )
            .is_ok()
        })
    {
        return true;
    }
    let target = card.filter(|c| c.writable);
    let filter = Prepared::build(tracks, || yield_for_input(owner)).map(Arc::new);
    if let (Some(index), Some(filter)) = (owner.upgrade(), &filter) {
        let _ = index.search.set(Arc::clone(filter));
    }
    let bytes = filter.map_or_else(Vec::new, |p| p.encode());
    let mut crc = crc32fast::Hasher::new();
    crc.update(&bytes);
    let mut maps = Maps::default();
    let mut labels = Vec::new();
    let mut previous = None;
    let fallback = metadata::Tags::default();
    let mut fields = &fallback;
    let mut complete = true;
    for (i, tr) in tracks.iter().enumerate() {
        if !yield_for_input(owner) {
            return false;
        }
        if previous != Some(&tr.path) {
            previous = Some(&tr.path);
            let key = metadata::hash(&tr.path);
            if let std::collections::hash_map::Entry::Vacant(slot) = fresh.tags.entry(key) {
                // Standalone UI builds and scoped scans may lack source data.
                // Never assign a stamp from a later stat to older tag values.
                if let Some(t) = metadata::read(&tr.path) {
                    slot.insert((0, t));
                } else {
                    complete = false;
                }
            }
            fields = fresh.tags.get(&key).map_or(&fallback, |v| &v.1);
        }
        let hires = fields.high_resolution(&tr.ext).unwrap_or_default();
        let format = tr.ext.to_ascii_uppercase();
        let (genre, year, composer) = (&fields.genre, &fields.year, &fields.composer);
        classify(
            &mut maps,
            i,
            [genre, year, composer, &hires, &format],
            &mut crc,
        );
        if target.is_some() && complete {
            labels.push([genre.clone(), year.clone(), composer.clone(), hires, format]);
        }
    }
    if card.is_some_and(|c| !c.current()) {
        return false;
    }
    let Some(index) = owner.upgrade() else {
        return false;
    };
    let _ = index.facets.set(Arc::new(finish(maps)));
    drop(index);
    // Never commit a partially readable card. Publish the in-memory result
    // first so a slow/full filesystem cannot delay category navigation.
    if let Some(c) = target.filter(|_| complete) {
        persist(
            c,
            owner,
            &key,
            tracks,
            &labels,
            &bytes,
            crc.finalize(),
            &fresh.tags,
        );
    } else if !complete && card.is_some() {
        eprintln!("sqlite: catalog incomplete, not persisted");
    }
    true
}

#[test]
#[ignore = "requires a private LYRA_USER_FIXTURE v1 SQLite snapshot"]
fn migrate_real_combined_library_without_private_rows() {
    let Some(root) = std::env::var_os("LYRA_USER_FIXTURE") else {
        return;
    };
    let source = Path::new(&root).join("lyra/shared/music");
    let old = source.join("music.sqlite3");
    if !old.is_file() {
        return;
    }
    let db = super::open(&old, false).unwrap();
    if super::header(&db).unwrap().1 != super::LEGACY {
        return;
    }
    let tracks = crate::services::library::parse_cached(
        crate::services::library::MUSIC_ROOT,
        &std::fs::read_to_string(source.join("library.txt")).unwrap(),
        std::time::Instant::now(),
    );
    let key: Vec<u8> = db
        .query_row("SELECT identity FROM metadata", [], |r| r.get(0))
        .unwrap();
    // The host has no /usr/data tags file. Keep the validated track prefix
    // and supply the device timestamp from this read-only fixture.
    assert!(key.starts_with(&identity(&tracks)));
    let dir = std::env::temp_dir().join(format!("lyra-split-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let card = Card::fixture(&dir, true);
    let idx = Arc::new(Index::default());
    let owner = Arc::downgrade(&idx);
    assert!(migrate(&old, &owner, &tracks, &card, b"wrong").is_err());
    assert!(!catalog::file(&dir).exists());
    migrate(&old, &owner, &tracks, &card, &key).unwrap();
    let copied = catalog::read(&card).unwrap();
    assert!(copied.prepare("SELECT * FROM collection").is_err());
    assert_eq!(
        copied
            .query_row("SELECT count(*) FROM songs", [], |r| r.get::<_, usize>(0))
            .unwrap(),
        tracks.len()
    );
    let (facets, filter) = read(copied, &identity(&tracks), &tracks, &owner, None).unwrap();
    assert_eq!(&facets, idx.facets.get().unwrap().as_ref());
    assert!(filter.unwrap().encode() == idx.search.get().unwrap().encode());
    std::fs::remove_dir_all(dir).unwrap();
}
