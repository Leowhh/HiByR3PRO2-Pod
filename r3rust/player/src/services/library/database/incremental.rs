//! Keep the original file tags distinct from the display text of a CUE
//! segment. A change to the sheet alone must not require opening its audio.
use super::{catalog, yield_for_input, Card, Connection, Index, Result, Track, Weak};
use crate::metadata::{self, Cache, Tags};
use rusqlite::{params, Error};

#[derive(Default)]
pub(crate) struct Fresh {
    pub(crate) tags: Cache,
    pub(crate) dirty: bool,
}

impl Fresh {
    pub(crate) fn new() -> Self {
        Self::default()
    }
}

// Little-endian numbers and seven length-delimited UTF-8 strings. Include
// the exact source path in the checksum so stamps cannot move between songs.
fn pack(path: &str, stamp: u64, t: &Tags) -> Result<Vec<u8>> {
    let mut b = Vec::with_capacity(128);
    b.extend(stamp.to_le_bytes());
    for n in [t.rate, t.bits, t.seconds] {
        b.extend(n.to_le_bytes());
    }
    for n in [t.number, t.disc] {
        b.extend(n.to_le_bytes());
    }
    for s in [
        &t.title,
        &t.artist,
        &t.album,
        &t.owner,
        &t.genre,
        &t.year,
        &t.composer,
    ] {
        if s.len() > 720 {
            return Err(Error::InvalidQuery);
        }
        b.extend((s.len() as u16).to_le_bytes());
        b.extend(s.as_bytes());
    }
    let mut h = crc32fast::Hasher::new();
    h.update(path.as_bytes());
    h.update(&b);
    b.extend(h.finalize().to_le_bytes());
    Ok(b)
}

fn unpack(path: &str, b: &[u8]) -> Option<(u64, Tags)> {
    fn take<const N: usize>(data: &mut &[u8]) -> Option<[u8; N]> {
        let (v, rest) = data.split_at_checked(N)?;
        *data = rest;
        v.try_into().ok()
    }
    let (mut data, tail) = b.split_at_checked(b.len().checked_sub(4)?)?;
    let mut h = crc32fast::Hasher::new();
    h.update(path.as_bytes());
    h.update(data);
    if h.finalize().to_le_bytes() != tail {
        return None;
    }
    let stamp = u64::from_le_bytes(take(&mut data)?);
    let rate = u32::from_le_bytes(take(&mut data)?);
    let bits = u32::from_le_bytes(take(&mut data)?);
    let seconds = u32::from_le_bytes(take(&mut data)?);
    let number = u16::from_le_bytes(take(&mut data)?);
    let disc = u16::from_le_bytes(take(&mut data)?);
    let mut text = || {
        let n = u16::from_le_bytes(take(&mut data)?) as usize;
        if n > 720 {
            return None;
        }
        let (s, rest) = data.split_at_checked(n)?;
        data = rest;
        Some(std::str::from_utf8(s).ok()?.to_owned())
    };
    let tags = Tags {
        rate,
        bits,
        seconds,
        number,
        disc,
        title: text()?,
        artist: text()?,
        album: text()?,
        owner: text()?,
        genre: text()?,
        year: text()?,
        composer: text()?,
    };
    data.is_empty().then_some((stamp, tags))
}

pub(in crate::services::library) fn sources(
    card: &Card,
    alive: impl Fn() -> bool,
) -> Option<Cache> {
    card.cid?;
    catalog::with_reader(card, |db| {
        let mut stmt = db.prepare("SELECT path,source FROM songs ORDER BY path,cue,part")?;
        let mut rows = stmt.query([])?;
        let mut cache = Cache::new();
        let mut last = String::new();
        let mut budget = 8 * 1024 * 1024usize;
        let mut count = 0;
        while let Some(r) = rows.next()? {
            if count % 64 == 0 && !alive() {
                return Err(Error::InvalidQuery);
            }
            count += 1;
            let path = r.get_ref(0)?.as_str().map_err(|_| Error::InvalidQuery)?;
            if path == last {
                continue;
            }
            let data = r.get_ref(1)?.as_blob().map_err(|_| Error::InvalidQuery)?;
            if path.is_empty() || path.len() > 4096 || data.len() > 5200 {
                return Err(Error::InvalidQuery);
            }
            budget = budget
                .checked_sub(data.len() + 160)
                .ok_or(Error::InvalidQuery)?;
            last.clear();
            last.push_str(path);
            // A damaged source entry is a miss only for its own file.
            if let Some(value) = unpack(path, data) {
                if cache.insert(metadata::hash(path), value).is_some() {
                    return Err(Error::InvalidQuery);
                }
            }
        }
        if !alive() || !card.current() {
            return Err(Error::InvalidQuery);
        }
        Ok(cache)
    })
    .ok()
}

type Key<'a> = (&'a str, u32, usize);
fn keys(tracks: &[Track]) -> impl Iterator<Item = Key<'_>> {
    let mut part = 0;
    tracks.iter().enumerate().map(move |(i, t)| {
        if i > 0 && tracks[i - 1].path == t.path && tracks[i - 1].start_ms == t.start_ms {
            part += 1;
        } else {
            part = 0;
        }
        (t.path.as_str(), t.start_ms, part)
    })
}

fn encode(tags: &Cache, path: &str) -> Result<Vec<u8>> {
    match tags.get(&metadata::hash(path)) {
        Some((stamp, t)) => pack(path, *stamp, t),
        // A migrated v1 classification has no source stamp. Never synthesize one.
        None => Ok(Vec::new()),
    }
}

pub(super) fn reconcile(
    db: &Connection,
    owner: &Weak<Index>,
    tracks: &[Track],
    labels: &[[String; 5]],
    tags: &Cache,
) -> Result<()> {
    if labels.len() != tracks.len() {
        return Err(Error::InvalidQuery);
    }
    let mut changes = Vec::new();
    let mut removed = Vec::new();
    // Merge the two sorted streams. Finish the SELECT before modifying songs.
    // Never shift the keys of thousands of rows after inserting a first track.
    {
        let mut desired = keys(tracks).enumerate().peekable();
        let mut stmt=db.prepare("SELECT path,cue,part,title,artist,album,owner,genre,year,composer,hires,format,source FROM songs ORDER BY path,cue,part")?;
        let mut rows = stmt.query([])?;
        let mut n = 0;
        while let Some(row) = rows.next()? {
            if n % 64 == 0 && !yield_for_input(owner) {
                return Err(Error::InvalidQuery);
            }
            n += 1;
            let text = |j: usize| row.get_ref(j)?.as_str().map_err(|_| Error::InvalidQuery);
            let path = text(0)?;
            let k: Key = (path, row.get(1)?, row.get(2)?);
            while desired.peek().is_some_and(|&(_, key)| key < k) {
                changes.push(desired.next().unwrap());
            }
            if desired.peek().is_none_or(|&(_, key)| key != k) {
                removed.push((path.to_owned(), k.1, k.2));
                continue;
            }
            let (i, key) = desired.next().unwrap();
            let t = &tracks[i];
            let v = &labels[i];
            let expected = [
                t.title.as_str(),
                &*t.artist,
                &*t.album,
                t.owner(),
                &v[0],
                &v[1],
                &v[2],
                &v[3],
                &v[4],
            ];
            let same = expected
                .iter()
                .enumerate()
                .all(|(j, s)| text(j + 3).ok() == Some(*s));
            if !same
                || row
                    .get_ref(12)?
                    .as_blob()
                    .map_err(|_| Error::InvalidQuery)?
                    != encode(tags, path)?
            {
                changes.push((i, key));
            }
        }
        changes.extend(desired);
    }
    let mut delete = db.prepare("DELETE FROM songs WHERE path=?1 AND cue=?2 AND part=?3")?;
    for (i, k) in removed.iter().enumerate() {
        if i % 32 == 0 && !yield_for_input(owner) {
            return Err(Error::InvalidQuery);
        }
        delete.execute(params![k.0, k.1, k.2])?;
    }
    let mut put = db.prepare("INSERT OR REPLACE INTO songs VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)")?;
    for (n, &(i, (path, cue, part))) in changes.iter().enumerate() {
        if n % 32 == 0 && !yield_for_input(owner) {
            return Err(Error::InvalidQuery);
        }
        let t = &tracks[i];
        let v = &labels[i];
        put.execute(params![
            path,
            cue,
            part,
            t.title,
            &*t.artist,
            &*t.album,
            t.owner(),
            v[0],
            v[1],
            v[2],
            v[3],
            v[4],
            encode(tags, path)?
        ])?;
    }
    eprintln!(
        "sqlite: standby upserts={} deletes={}",
        changes.len(),
        removed.len()
    );
    Ok(())
}
