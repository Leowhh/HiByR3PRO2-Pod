//! Lossless TF textures. Separate album storage keeps arbitrary grid reads
//! from evicting the shelf's precomputed covers.
//! Lookups read one 512-byte index bucket and the original XRGB pixels.
//! One background writer appends slots lazily. A partial write cannot
//! validate against the old key because the checksum includes the key.

use super::{Artwork, Cover, Pixel};
use crate::{metadata, shell::{card_guard, Track}, system::mounts};
use std::{
    fs::{self, File, OpenOptions},
    os::unix::{fs::{FileExt, MetadataExt, OpenOptionsExt}, io::AsRawFd},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicUsize, Ordering}, mpsc::{self, SyncSender}},
    time::{Duration, Instant},
};

const DIR: &str = ".lyra-covers-v1";
const MAGIC: &[u8; 12] = b"LYRA-XRGB-01";
const BLOCK: usize = 512;
const ENTRY: usize = 32;
const WAYS: usize = BLOCK / ENTRY;
const RESERVE: u64 = 256 * 1024 * 1024;
const SIZES: [(usize, usize); 3] = [(64, 8192), (208, 128), (336, 64)];
const ALBUMS: Layout = Layout { size: 208, slots: 2048 };
// The existing 336.bin has a fixed 64-entry index. Growing it in place
// would move every pixel offset and invalidate the user's recent covers.
const PLAYER: Layout = Layout { size: 336, slots: 1024 };

#[derive(Clone, Copy, PartialEq, Eq)]
struct Layout {
    size: usize,
    slots: usize,
}

impl Layout {
    fn new(size: usize) -> Option<Self> {
        SIZES.iter().find(|v| v.0 == size).map(|&(_, slots)| Self { size, slots })
    }
    fn bytes(self) -> u64 { (self.size * self.size * 4) as u64 }
    // Twice as many index entries as payload slots for the album pass.
    // A full bucket must not discard a neighbour on a warm lookup.
    fn entries(self) -> usize { if self == ALBUMS || self == PLAYER { self.slots * 2 } else { self.slots } }
    fn start(self) -> u64 { (BLOCK + self.entries() * ENTRY) as u64 }
    fn limit(self) -> u64 { self.start() + self.bytes() * self.slots as u64 }
    fn bucket(self, hash: u64) -> u64 {
        (1 + hash % (self.entries() / WAYS) as u64) * BLOCK as u64
    }
    fn file(self, dir: &Path, write: bool) -> Option<File> {
        let path = match self {
            ALBUMS => dir.join("albums.bin"),
            PLAYER => dir.join("player.bin"),
            _ => dir.join(format!("{}.bin", self.size)),
        };
        let mut options = OpenOptions::new();
        options.read(true).write(write).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let mut magic = [0u8; 16];
        magic[..12].copy_from_slice(MAGIC);
        magic[12..].copy_from_slice(&(self.size as u32).to_le_bytes());
        let file = match options.open(&path) {
            Err(e) if write && e.kind() == std::io::ErrorKind::NotFound => {
                let file = options.create_new(true).open(path).ok()?;
                file.write_all_at(&magic, 0).ok()?;
                file.set_len(self.start()).ok()?;
                return Some(file)
            }
            Ok(file) => file,
            _ => return None,
        };
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > self.limit() { return None }
        let mut actual = [0u8; 16];
        file.read_exact_at(&mut actual, 0).ok()?;
        if actual != magic { return None }
        if write && meta.len() < self.start() { file.set_len(self.start()).ok()?; }
        Some(file)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    hash: u64,
    stamp: u64,
}

impl Key {
    fn new(path: &str, dev: u64) -> Option<Self> {
        let path_part = mounts::CARD_POINTS.iter().find_map(|root| Path::new(path).strip_prefix(root).ok())?;
        if !path_part.components().all(|c| matches!(c, Component::Normal(_))) { return None }
        let m = fs::symlink_metadata(path).ok()?;
        if !m.is_file() || m.dev() != dev { return None }
        Some(Self {
            hash: metadata::hash(path_part.to_str()?),
            stamp: metadata::stamp(&m) ^ (m.mtime_nsec() as u64).rotate_left(19),
        })
    }
    fn matches(self, e: &[u8]) -> bool {
        e[..8] == self.hash.to_le_bytes() && e[8..16] == self.stamp.to_le_bytes()
    }
}

fn u32_at(buf: &[u8], n: usize) -> u32 {
    u32::from_le_bytes(buf[n..n+4].try_into().unwrap())
}

// A torn sector, stale palette or slot reuse must all turn into misses.
fn checksum(header: &[u8], pixels: &[Pixel]) -> u32 {
    let step = |a: u32, x: u32| (a ^ x).wrapping_mul(0x01000193);
    let initial = (0..28).step_by(4).fold(0x811c9dc5, |a, n| step(a, u32_at(header,n)));
    pixels.iter().copied().fold(initial, step)
}

// Share confirmed absence across list and shelf via the 64px index. Slot
// zero has no payload; older readers ignore it and may reuse the entry.
const NO_PICTURE: &[u8; 8] = b"NOART001";

fn entry(file: &File, layout: Layout, key: Key) -> Option<[u8; ENTRY]> {
    let mut bucket = [0u8; BLOCK];
    file.read_exact_at(&mut bucket, layout.bucket(key.hash)).ok()?;
    bucket.chunks_exact(ENTRY).find(|e| key.matches(e))?.try_into().ok()
}

fn absent(e: &[u8]) -> bool {
    u32_at(e, 16) == 0 && &e[20..28] == NO_PICTURE && checksum(e, &[]) == u32_at(e, 28)
}

fn lookup(file: &File, layout: Layout, key: Key, probe: bool) -> Option<Artwork<Cover>> {
    let e = &entry(file, layout, key)?;
    if layout.size == 64 && absent(e) { return Some(Artwork::Absent) }
    let slot = u32_at(e, 16).checked_sub(1)? as usize;
    if slot >= layout.slots { return None }
    let pal = (u32_at(e, 20), u32_at(e, 24));
    let mut px = Vec::<Pixel>::new();
    if !probe {
        px.resize(layout.size * layout.size, 0);
        // Pixel is u32. Every bit pattern is valid, and the mutable byte
        // borrow ends before reading the pixels for the checksum.
        let buf = unsafe { std::slice::from_raw_parts_mut(px.as_mut_ptr().cast::<u8>(), layout.bytes() as usize) };
        file.read_exact_at(buf, layout.start() + slot as u64 * layout.bytes()).ok()?;
        if checksum(e, &px) != u32_at(e, 28) { return None }
    }
    Some(Artwork::Image(Cover { px: Arc::new(px), pal }))
}

fn store_absent(file: &File, rows: Layout, key: Key) -> Option<()> {
    let base = rows.bucket(key.hash);
    let mut bucket = [0u8; BLOCK];
    file.read_exact_at(&mut bucket, base).ok()?;
    let chunks = || bucket.chunks_exact(ENTRY);
    // No image or other song's marker may be evicted by a negative.
    let i = chunks().position(|e| e[..8] == key.hash.to_le_bytes())
        .or_else(|| chunks().position(|e| e == [0; ENTRY]))?;
    let e = &mut bucket[i*ENTRY..(i+1)*ENTRY];
    if u32_at(e, 16) != 0 || (key.matches(e) && absent(e)) { return None }
    e[..8].copy_from_slice(&key.hash.to_le_bytes());
    e[8..16].copy_from_slice(&key.stamp.to_le_bytes());
    e[20..28].copy_from_slice(NO_PICTURE);
    let check = checksum(e, &[]);
    e[28..].copy_from_slice(&check.to_le_bytes());
    file.write_all_at(e, base + (i * ENTRY) as u64).ok()
}

fn store(file: &File, layout: Layout, key: Key, cover: &Cover, warm: bool) -> Option<()> {
    if cover.px.len() != layout.size * layout.size { return None }
    let mut bucket = [0u8; BLOCK];
    let base = layout.bucket(key.hash);
    file.read_exact_at(&mut bucket, base).ok()?;
    let chunks = || bucket.chunks_exact(ENTRY);
    let i = chunks().position(|e| e[..8] == key.hash.to_le_bytes())
        .or_else(|| chunks().position(|e| e == [0; ENTRY]))
        .or_else(|| chunks().position(|e| u32_at(e, 16) == 0))
        // Only visible lookups can evict an existing track.
        .or_else(|| (!warm).then_some((key.hash >> 32) as usize % WAYS))?;
    let e = &mut bucket[i*ENTRY..(i+1)*ENTRY];
    let slot = match u32_at(e,16).checked_sub(1) {
        Some(n) => n as u64,
        None => file.metadata().ok()?.len().checked_sub(layout.start())? / layout.bytes(),
    };
    if slot >= layout.slots as u64 { return None }
    e[..8].copy_from_slice(&key.hash.to_le_bytes());
    e[8..16].copy_from_slice(&key.stamp.to_le_bytes());
    e[16..20].copy_from_slice(&(slot as u32 + 1).to_le_bytes());
    e[20..24].copy_from_slice(&cover.pal.0.to_le_bytes());
    e[24..28].copy_from_slice(&cover.pal.1.to_le_bytes());
    let check = checksum(e, &cover.px);
    e[28..].copy_from_slice(&check.to_le_bytes());
    // The layout check above guarantees exactly bytes() initialized bytes.
    let buf = unsafe { std::slice::from_raw_parts(cover.px.as_ptr().cast::<u8>(), layout.bytes() as usize) };
    file.write_all_at(buf, layout.start() + slot * layout.bytes()).ok()?;
    file.write_all_at(e, base + (i * ENTRY) as u64).ok()
}

// Both card paths refer to the same mount. Hold a descriptor only for the
// operation in progress, so removal cannot redirect a write to internal flash.
fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

struct Card {
    dev: u64,
    point: String,
    block: PathBuf,
    mount: u64,
}

fn mount_id(root: &File) -> Option<u64> {
    fs::read_to_string(format!("/proc/self/fdinfo/{}", root.as_raw_fd())).ok()?
        .lines().find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse().ok())
}

#[derive(Clone, Copy, PartialEq)]
enum Read { Visible, Ahead, Probe }

fn read_files(path: &Path, layout: Layout, key: Key, mode: Read) -> Option<Artwork<Cover>> {
    let read = |l: Layout| lookup(&l.file(path, false)?, l, key, mode == Read::Probe);
    if layout.size == 64 { return read(layout) }
    // Check both full-resolution stores before consulting the marker.
    // A speculative read only needs real pixels and skips the extra I/O.
    let image = if layout.size == PLAYER.size {
        read(Layout::new(PLAYER.size)?).or_else(|| read(PLAYER))
    } else {
        read(ALBUMS).or_else(|| read(Layout::new(layout.size)?))
    };
    image.or_else(|| {
        if mode == Read::Ahead || (layout.size == PLAYER.size && mode != Read::Probe) { return None }
        let rows = Layout::new(64)?;
        let e = entry(&rows.file(path, false)?, rows, key)?;
        absent(&e).then_some(Artwork::Absent)
    })
}

impl Card {
    fn mounted() -> Option<Self> {
        let table = mounts::parse(&fs::read_to_string("/proc/mounts").ok()?);
        let e = table.card()?;
        if e.ro || !matches!(e.fstype.as_str(), "vfat" | "exfat") ||
            card_guard::read_only(e.dev.rsplit('/').next()?) { return None }
        let block = Path::new("/sys/class/block").join(e.dev.rsplit('/').next()?);
        let dev = fs::metadata(&e.dev).ok()?.rdev();
        let root = File::open(&e.point).ok()?;
        if dev == 0 || dev != root.metadata().ok()?.dev() || !block.exists() { return None }
        Some(Self { dev, point: e.point.clone(), block, mount: mount_id(&root)? })
    }

    fn directory(&self, write: bool) -> Option<File> {
        let root = File::open(&self.point).ok()?;
        // A different card can reuse the same device number. Compare the
        // mount on this open descriptor before following the anchored path.
        if root.metadata().ok()?.dev() != self.dev || mount_id(&root)? != self.mount
            || !self.block.exists() { return None }
        let path = fd_path(&root).join(DIR);
        if write {
            let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
            if unsafe { libc::fstatvfs(root.as_raw_fd(), &mut st) } != 0 { return None }
            let free = (st.f_bavail as u64).saturating_mul(st.f_frsize as u64);
            if free < RESERVE + 1024*1024 { return None }
            if let Err(e) = fs::create_dir(&path) {
                if e.kind() != std::io::ErrorKind::AlreadyExists { return None }
            }
        }
        let dir = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path).ok()?;
        (dir.metadata().ok()?.dev() == self.dev).then_some(dir)
    }

    fn read(&self, layout: Layout, key: Key, mode: Read) -> Option<Artwork<Cover>> {
        let dir = self.directory(false)?;
        read_files(&fd_path(&dir), layout, key, mode)
    }

    fn write(&self, job: Write, warm: bool) -> Option<()> {
        if Key::new(&job.path, self.dev)? != job.key { return None }
        let dir = self.directory(true)?;
        let path = fd_path(&dir);
        match job.cover {
            Artwork::Image(cover) => store(&job.layout.file(&path, true)?, job.layout, job.key, &cover, warm),
            Artwork::Absent => {
                let rows = Layout::new(64)?;
                store_absent(&rows.file(&path, true)?, rows, job.key)
            }
        }
    }
}

// The library fingerprint measures allocated bytes, not file lengths. Exclude
// only this cache's known objects, never other content next to them.
pub(crate) fn allocated() -> u64 {
    let Some(dir) = Card::mounted().and_then(|c| c.directory(false)) else { return 0 };
    let blocks = |file: &File| file.metadata().map_or(0, |m| m.blocks().saturating_mul(512));
    let path = fd_path(&dir);
    SIZES.into_iter().map(|(size, slots)| Layout { size, slots }).chain([ALBUMS, PLAYER])
        .filter_map(|layout| layout.file(&path,false))
        .map(|file| blocks(&file)).fold(blocks(&dir), u64::saturating_add)
}

struct Write {
    path: String,
    layout: Layout,
    key: Key,
    cover: Artwork<Cover>,
}

static EPOCH: AtomicUsize = AtomicUsize::new(0);
// Publish the session before the first restored track can request art.
// Only I/O workers initialize the mount, never the UI thread.
type Mount = Arc<OnceLock<Option<Card>>>;
static SESSION: Mutex<Option<(Mount, SyncSender<Write>)>> = Mutex::new(None);

pub(crate) fn stop() {
    let mut session = SESSION.lock().unwrap();
    EPOCH.fetch_add(1, Ordering::Relaxed);
    *session = None;
}

// Use the same first sample and album identity as add_group_indexed. Keep
// just the hashes for this idle pass and interleave list work, so a long
// album or thousands of singles cannot postpone the other view indefinitely.
fn warm_jobs(tracks: &[Track]) -> impl Iterator<Item = (&str, Layout)> {
    let rows = Layout::new(64).unwrap();
    let mut seen = std::collections::HashSet::new();
    let albums = tracks.iter().filter(|t| !t.path.is_empty())
        .filter(move |t| seen.insert(metadata::hash(&t.album_id())))
        .take(ALBUMS.slots).map(|t| (t.path.as_str(), ALBUMS));
    let mut last = "";
    let mut songs = tracks.iter().take(rows.slots).filter_map(move |t| {
        let path = t.path.as_str();
        if path == last { return None }
        last = path;
        Some((path, rows))
    });
    let mut albums = albums.fuse();
    let mut row_turn = false;
    std::iter::from_fn(move || {
        row_turn = !row_turn;
        if row_turn { songs.next().or_else(|| albums.next()) }
        else { albums.next().or_else(|| songs.next()) }
    })
}

// Start with the restored queue, then visit distinct files in library order.
// Spend at most one in five turns on large decodes while smaller jobs remain.
fn with_player_jobs(tracks: &[Track], priority: Vec<usize>) -> impl Iterator<Item = (&str, Layout)> {
    let mut small = warm_jobs(tracks).fuse();
    let mut seen = std::collections::HashSet::new();
    let mut large = priority.into_iter().chain(0..tracks.len())
        .filter_map(|i| tracks.get(i)).map(|t| t.path.as_str())
        .filter(move |p| !p.is_empty() && seen.insert(*p))
        .take(PLAYER.slots).map(|path| (path, PLAYER)).fuse();
    let mut turn = 0;
    std::iter::from_fn(move || {
        let player = turn == 0;
        turn = (turn + 1) % 5;
        if player { large.next().or_else(|| small.next()) }
        else { small.next().or_else(|| large.next()) }
    })
}

pub(crate) fn start(tracks: Arc<Vec<Track>>, priority: Vec<usize>, busy: impl Fn() -> bool + Send + 'static) {
    stop();
    if tracks.is_empty() { return }
    let epoch = EPOCH.load(Ordering::Relaxed);
    let mount = Mount::default();
    let (tx, rx) = mpsc::sync_channel(2);
    *SESSION.lock().unwrap() = Some((mount.clone(), tx));
    let spawned = std::thread::Builder::new().name("r3-tf-art".into()).spawn(move || {
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 15); }
        let current = || epoch == EPOCH.load(Ordering::Relaxed);
        let Some(card) = mount.get_or_init(Card::mounted) else { return };
        let mut jobs = with_player_jobs(&tracks, priority);
        let mut player_full = false;
        let mut warming = true;
        let mut next = Instant::now() + Duration::from_secs(4);
        while current() {
            // A payload is already decoded. Flush it before speculating
            // on another song. After a full pass, wait without polling.
            let wait = if !warming { Duration::from_secs(3600) }
                else { next.saturating_duration_since(Instant::now()) };
            match rx.recv_timeout(wait) {
                Ok(job) => {
                    if !current() { return }
                    let _ = card.write(job, false);
                    next = Instant::now() + Duration::from_secs(2);
                    continue
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                _ => {}
            }
            if !current() { return }
            if busy() {
                next = Instant::now() + Duration::from_millis(500);
                continue
            }
            next = Instant::now() + Duration::from_millis(3);
            let Some((path, layout)) = jobs.next() else { warming = false; continue };
            if layout == PLAYER && player_full { continue }
            let Some(key) = Key::new(path, card.dev) else { continue };
            if card.read(layout, key, Read::Probe).is_some() || busy() { continue }
            let Some(dir) = card.directory(true) else {
                // Stop the scan, but retain the receive loop. A failed write
                // must not disable future on-demand fills after space returns.
                warming = false;
                continue
            };
            if layout == PLAYER {
                // A full/foreign file must not cause repeated expensive
                // decodes. A changed track can still use the hot store.
                player_full = PLAYER.file(&fd_path(&dir), true).and_then(|f| f.metadata().ok())
                    .is_none_or(|m| m.len() >= PLAYER.limit());
                if player_full { continue }
            }
            drop(dir);
            if let Some(cover) = super::original(path, layout.size, true) {
                if !current() { return }
                if layout == PLAYER && busy() { continue }
                let job = Write { path: path.into(), layout, key, cover };
                let _ = card.write(job, true);
            }
            next = Instant::now() + Duration::from_millis(60);
        }
    });
    if spawned.is_err() { stop(); }
}

pub(super) fn cached(path: &str, size: usize) -> Option<Cover> {
    let layout = Layout::new(size)?;
    let (mount, _) = SESSION.lock().unwrap().clone()?;
    let card = mount.get_or_init(Card::mounted).as_ref()?;
    let key = Key::new(path, card.dev)?;
    card.read(layout, key, Read::Ahead)?.image()
}

pub(super) fn load(path: &str, size: usize) -> Option<Cover> {
    let original = || super::original(path, size, false);
    let Some(layout) = Layout::new(size) else { return original()?.image() };
    let session = SESSION.lock().unwrap().clone();
    let Some((mount, tx)) = session else { return original()?.image() };
    let Some(card) = mount.get_or_init(Card::mounted) else { return original()?.image() };
    let start = Instant::now();
    let Some(key) = Key::new(path, card.dev) else { return original()?.image() };
    let hit = card.read(layout, key, Read::Visible);
    let cached = matches!(hit, Some(Artwork::Image(_)));
    let negative = matches!(hit, Some(Artwork::Absent));
    let result = hit.or_else(|| {
        let cover = original()?;
        if size == 336 && matches!(cover, Artwork::Absent) { return None }
        let _ = tx.try_send(Write { path: path.into(), layout, key, cover: cover.clone() });
        Some(cover)
    }).and_then(Artwork::image);
    if diagnostics() {
        eprintln!("tfcover size={size} hit={} us={} ok={} negative={}", u8::from(cached), start.elapsed().as_micros(), u8::from(result.is_some()), u8::from(negative));
    }
    result
}

fn diagnostics() -> bool {
    std::env::var_os("R3_COVER_STATS").is_some() || std::env::var_os("R3_MEMPROF").is_some()
}

pub(crate) fn check(path: &str) {
    let Some(card) = Card::mounted() else { return };
    for (size,slots) in SIZES {
        let start = Instant::now();
        let Some(key) = Key::new(path, card.dev) else { return };
        let found = card.read(Layout { size, slots }, key, Read::Visible).and_then(Artwork::image);
        let read = start.elapsed().as_micros();
        let start = Instant::now();
        let original = super::original(path, size, false).and_then(Artwork::image);
        let time = start.elapsed().as_micros();
        let same = found.as_ref().zip(original.as_ref()).is_some_and(|(x,y)| x.pal == y.pal && x.px == y.px);
        eprintln!("tfcheck size={size} hit={} same={} read_us={read} decode_us={time}", u8::from(found.is_some()), u8::from(same));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(size: usize, seed: u32) -> Cover {
        let pixels = (0..size*size).map(|i| (i as u32 * 137 + seed) & 0xffffff).collect();
        Cover { px: Arc::new(pixels), pal: (0xa39155, 0xb83142) }
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("r3-lyra-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn every_size_roundtrips_exact_pixels_and_rejects_torn_records() {
        let dir = test_dir("pixels");
        let key = Key { hash: 0x123456789abcdef, stamp: 3412 };
        for (size, slots) in SIZES {
            let layout = Layout { size, slots };
            let source = sample(size, 253);
            let file = layout.file(&dir, true).unwrap();
            assert!(lookup(&file, layout, key, false).is_none());
            store(&file, layout, key, &source, false).unwrap();
            let reader = layout.file(&dir, false).unwrap();
            let hit = lookup(&reader, layout, key, false).unwrap().image().unwrap();
            assert_eq!(hit.pal, source.pal);
            assert_eq!(hit.px, source.px);
            let changed = Key { stamp: 3413, ..key };
            assert!(lookup(&reader, layout, changed, false).is_none());
            file.write_all_at(&[0], layout.start()).unwrap();
            assert!(lookup(&reader, layout, key, false).is_none());
            store(&file, layout, changed, &source, false).unwrap();
            assert!(lookup(&reader, layout, key, false).is_none());
            assert_eq!(lookup(&reader, layout, changed, false).unwrap().image().unwrap().px, source.px);
            assert_eq!(file.metadata().unwrap().len(), layout.start()+layout.bytes());
            file.set_len(layout.start() + 4).unwrap();
            assert!(lookup(&reader, layout, changed, false).is_none());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn confirmed_absence_is_shared_but_never_shadows_a_texture() {
        let dir = test_dir("noart");
        let key = Key { hash: 193, stamp: 3412 };
        let rows = Layout::new(64).unwrap();
        let file = rows.file(&dir, true).unwrap();
        store_absent(&file, rows, key).unwrap();
        assert_eq!(file.metadata().unwrap().len(), rows.start());
        let marker = entry(&file, rows, key).unwrap();
        assert_eq!(u32_at(&marker, 16), 0); // A miss for old readers.
        for layout in [rows, ALBUMS, Layout::new(208).unwrap()] {
            for mode in [Read::Visible, Read::Probe] {
                assert!(matches!(read_files(&dir, layout, key, mode), Some(Artwork::Absent)));
                let changed = Key { stamp: 3413, ..key };
                assert!(read_files(&dir, layout, changed, mode).is_none());
            }
            assert!(read_files(&dir, layout, key, Read::Ahead).and_then(Artwork::image).is_none());
        }
        assert!(read_files(&dir, Layout::new(336).unwrap(), key, Read::Visible).is_none());
        // A torn marker is a retryable miss.
        file.write_all_at(&[marker[28] ^ 1], rows.bucket(key.hash) + 28).unwrap();
        assert!(read_files(&dir, rows, key, Read::Visible).is_none());
        assert!(read_files(&dir, ALBUMS, key, Read::Probe).is_none());
        store_absent(&file, rows, key).unwrap();
        let grid = Layout::new(208).unwrap();
        let large = sample(208, 123);
        store(&grid.file(&dir, true).unwrap(), grid, key, &large, false).unwrap();
        assert_eq!(read_files(&dir, grid, key, Read::Visible).unwrap().image().unwrap().px, large.px);
        let thumb = sample(64, 42);
        store(&file, rows, key, &thumb, true).unwrap();
        assert!(store_absent(&file, rows, key).is_none());
        assert_eq!(read_files(&dir, rows, key, Read::Visible).unwrap().image().unwrap().px, thumb.px);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn negatives_never_displace_neighbours_or_reserve_pixel_slots() {
        let dir = test_dir("marker-slots");
        let rows = Layout { size: 64, slots: WAYS };
        let file = rows.file(&dir, true).unwrap();
        let key = |hash| Key { hash, stamp: 77 };
        for i in 1..=WAYS as u64 {
            store_absent(&file, rows, key(i)).unwrap();
        }
        assert!(store_absent(&file, rows, key(99)).is_none());
        for i in 1..=WAYS as u64 {
            assert!(absent(&entry(&file, rows, key(i)).unwrap()));
        }
        store(&file, rows, key(99), &sample(64, 42), true).unwrap();
        assert_eq!(file.metadata().unwrap().len(), rows.start() + rows.bytes());
        assert!(lookup(&file, rows, key(99), false).unwrap().image().is_some());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn album_pass_uses_group_sample_and_keeps_full_sized_grid_files_distinct() {
        let mut songs: Vec<_> = ["a","b","c","d"].map(Track::from_path).into();
        for t in &mut songs { t.album = "Live".into(); t.album_artist = "A".into(); }
        songs[2].album_artist = "B".into();
        songs[3].album = "Other".into();
        let jobs = warm_jobs(&songs).collect::<Vec<_>>();
        assert_eq!(jobs.iter().filter(|j| j.1 == ALBUMS).map(|j| j.0).collect::<Vec<_>>(), ["a","c","d"]);
        assert_eq!(jobs.iter().filter(|j| j.1.size == 64).count(), 4);
        let dir = test_dir("shelf");
        let key = Key { hash: 123, stamp: 1 };
        let grid = Layout::new(208).unwrap();
        let file = ALBUMS.file(&dir, true).unwrap();
        let px = sample(208, 2);
        store(&file, ALBUMS, key, &px, true).unwrap();
        assert_eq!(lookup(&file, ALBUMS, key, false).unwrap().image().unwrap().px, px.px);
        assert!(lookup(&grid.file(&dir,true).unwrap(), grid, key, false).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn player_pass_respects_queue_order_and_deduplicates_cue_paths() {
        let songs = ["a", "b", "b", "d", "e", "f", "g", "h"].map(Track::from_path);
        let jobs = with_player_jobs(&songs, vec![7, 1, 2, 99, 4]).collect::<Vec<_>>();
        assert!(jobs[0].1 == PLAYER);
        assert!(jobs[1..5].iter().all(|j| j.1 != PLAYER));
        assert_eq!(jobs.iter().filter(|j| j.1 == PLAYER).map(|j| j.0).collect::<Vec<_>>(),
            ["h", "b", "e", "a", "d", "f", "g"]);
        assert!(jobs.into_iter().filter(|j| j.1 != PLAYER).eq(warm_jobs(&songs)));
        let many: Vec<_> = (0..PLAYER.slots + 20).map(|i| Track::from_path(&format!("/{i}"))).collect();
        assert_eq!(with_player_jobs(&many, vec![]).filter(|j| j.1 == PLAYER).count(), PLAYER.slots);
    }

    #[test]
    fn player_reads_native_pixels_from_either_store_and_rejects_corruption() {
        let dir = test_dir("native-player");
        let key = Key { hash: 193, stamp: 12 };
        let hot = Layout::new(336).unwrap();
        assert_eq!(hot.start(), 2560);
        let recent = hot.file(&dir, true).unwrap();
        let warm = PLAYER.file(&dir, true).unwrap();
        let load = |mode| read_files(&dir, hot, key, mode).and_then(Artwork::image);
        let grid = Layout::new(208).unwrap();
        store(&grid.file(&dir, true).unwrap(), grid, key, &sample(208, 1), false).unwrap();
        assert!(load(Read::Visible).is_none());
        let art = sample(336, 3);
        store(&warm, PLAYER, key, &art, true).unwrap();
        assert_eq!(load(Read::Visible).unwrap().px, art.px);
        assert_eq!(load(Read::Ahead).unwrap().pal, art.pal);
        assert!(load(Read::Probe).unwrap().px.is_empty());
        assert!(read_files(&dir, hot, Key { stamp: 13, ..key }, Read::Visible).is_none());
        let replacement = sample(336, 4);
        store(&recent, hot, key, &replacement, false).unwrap();
        assert_eq!(load(Read::Ahead).unwrap().px, replacement.px);
        recent.write_all_at(&[0xff], hot.start()).unwrap();
        assert_eq!(load(Read::Visible).unwrap().px, art.px);
        warm.write_all_at(&[0xff], PLAYER.start()).unwrap();
        assert!(load(Read::Ahead).is_none());
        assert!(load(Read::Visible).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn warm_pass_is_bounded_and_never_replaces_other_songs() {
        let dir = test_dir("slots");
        let layout = Layout { size: 64, slots: WAYS };
        let file = layout.file(&dir, true).unwrap();
        let key = |hash| Key { hash, stamp: 77 };
        for i in 1..=WAYS as u64 {
            store(&file, layout, key(i), &sample(64, i as u32), true).unwrap();
        }
        let next = key(99);
        assert!(store(&file, layout, next, &sample(64, 77), true).is_none());
        assert_eq!(lookup(&file, layout, key(1), false).unwrap().image().unwrap().px, sample(64, 1).px);
        store(&file, layout, next, &sample(64, 77), false).unwrap();
        assert!(lookup(&file, layout, key(1), false).is_none());
        assert_eq!(lookup(&file, layout, next, false).unwrap().image().unwrap().px, sample(64, 77).px);
        assert_eq!(file.metadata().unwrap().len(), layout.limit());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_foreign_files_symlinks_and_unsupported_dimensions() {
        let dir = test_dir("foreign");
        let layout = Layout::new(64).unwrap();
        let dest = dir.join("64.bin");
        fs::write(&dest, b"existing file").unwrap();
        assert!(layout.file(&dir, true).is_none());
        std::os::unix::fs::symlink(&dest, dir.join("336.bin")).unwrap();
        assert!(Layout::new(336).unwrap().file(&dir, true).is_none());
        assert_eq!(fs::read(dest).unwrap(), b"existing file");
        assert!(Layout::new(32).is_none());
        assert!(Key::new("/tmp/cover.fake", 0).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reused_device_number_or_removed_block_cannot_create_a_cache() {
        let dir = test_dir("remount");
        let root = File::open(&dir).unwrap();
        let mut card = Card {
            dev: root.metadata().unwrap().dev(), point: dir.to_str().unwrap().to_owned(),
            block: dir.clone(), mount: mount_id(&root).unwrap() + 1,
        };
        assert!(card.directory(true).is_none());
        card.mount -= 1;
        card.block = dir.join("removed");
        assert!(card.directory(true).is_none());
        assert!(!dir.join(DIR).exists());
        fs::remove_dir(dir).unwrap();
    }
}
