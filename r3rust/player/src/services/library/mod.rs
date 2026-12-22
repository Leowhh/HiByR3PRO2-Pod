//! Track identity, card sessions, cached indexes and cancellable background scanning.

use crate::platform::io::background_priority;
use crate::runtime::diagnostics::monotonic_us;
use crate::shell::Track;
use super::card::Card;
use crate::{cover, metadata, shell, system};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) mod catalog;
pub(crate) mod database;
pub(crate) mod group;
pub(crate) mod search;
mod card_scan;
pub(crate) use card_scan::collect as inspect_card;

pub(crate) const MUSIC_ROOT: &str = MOUNT_POINT;
const LEGACY_MUSIC_ROOT: &str = "/data/mnt/sd_0/MUSIC";
/// 卡的挂载点取自 `system::mounts`，历史路径只在那一处维护。
pub(crate) const MOUNT_POINT: &str = system::mounts::CARD_POINTS[0];
const CARD_BLOCKS: [&str; 4] = ["mmcblk0p1", "mmcblk1p1", "mmcblk0", "mmcblk1"];
pub(crate) const CARD_CHECK: Duration = Duration::from_secs(2);

// Only the card worker waits. Input handling, playback and card removal
// checks never block on metadata work. The hint expires even on a lost UP.
pub(crate) static LAST_PAGE_MS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn recently_swiping(last: u32, now: u32) -> bool {
    last != 0 && now.wrapping_sub(last) < 100
}
pub(crate) fn defer_card_work() -> bool {
    let last = LAST_PAGE_MS.load(Ordering::Relaxed);
    last != 0 && recently_swiping(last, (monotonic_us() / 1000) as u32)
}
fn scan_yield(job: &shell::selection::Scan) {
    while defer_card_work() && !job.cancelled() {
        std::thread::sleep(Duration::from_millis(16));
    }
}
#[test]
fn scan_pause_expires_across_wrap_and_never_delays_startup() {
    assert!(!recently_swiping(0, 10));
    assert!(recently_swiping(10, 109));
    assert!(!recently_swiping(10, 110));
    assert!(recently_swiping(u32::MAX - 20, 12));
    assert!(!recently_swiping(u32::MAX - 20, 80));
}

// ---- library -------------------------------------------------------------

// Temporary per scan/load. Limit the directory even for cards with mostly
// unique metadata. Clearing only affects future sharing, never a live label.
#[derive(Default)]
struct TrackLabels(std::collections::HashSet<Arc<str>>);

impl TrackLabels {
    fn intern(&mut self, text: &str) -> Arc<str> {
        if let Some(value) = self.0.get(text) {
            return value.clone();
        }
        if self.0.len() >= 3584 {
            self.0.clear();
        }
        let value = Arc::<str>::from(text);
        self.0.insert(value.clone());
        value
    }

    fn share(&mut self, track: &mut Track) {
        for value in [
            &mut track.ext,
            &mut track.artist,
            &mut track.album,
            &mut track.album_artist,
        ] {
            if let Some(shared) = self.0.get(value.as_ref()) {
                *value = Arc::clone(shared);
            } else {
                // At most 4096 hash buckets (about 36 KiB on the device).
                if self.0.len() >= 3584 {
                    self.0.clear();
                }
                self.0.insert(Arc::clone(value));
            }
        }
    }
}

#[cfg(test)]
fn scan_tracks(root: &str) -> (Vec<Track>, bool) {
    scan_with(root, &shell::selection::Scan::default())
}
#[cfg(test)]
pub(crate) fn scan_with(root: &str, job: &shell::selection::Scan) -> (Vec<Track>, bool) {
    scan_indexed(root, job, &mut database::Fresh::default(), true, None)
}

// FAT directory timestamps may be rounded when the inode is reloaded.
// Retry a changed stamp once and accept only a stable read on the same card.
fn read_stable(path: &str, mut stamp: u64, card: Option<&Card>) -> Option<(u64, metadata::Tags)> {
    for _ in 0..2 {
        let tags = metadata::read(path)?;
        if card.is_none() {
            return Some((stamp, tags));
        }
        let after = metadata::stamp(&std::fs::metadata(path).ok()?);
        if after == stamp {
            return Some((stamp, tags));
        }
        stamp = after;
    }
    None
}

fn scan_indexed(
    root: &str,
    job: &shell::selection::Scan,
    fresh: &mut database::Fresh,
    reuse_tags: bool,
    card: Option<&Card>,
) -> (Vec<Track>, bool) {
    let started = Instant::now();
    let Some(mut files) = card_scan::collect_in(Path::new(root), job) else {
        return (Vec::new(), false);
    };
    job.total.store(
        files.iter().filter(|(_, cue, _)| !*cue).count(),
        Ordering::Relaxed,
    );
    let enumeration_ms = started.elapsed().as_millis();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    // 先展开 CUE：一个整轨文件按时间拆成多条虚拟曲目，原整轨不再单独出现。
    let mut consumed: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut out: Vec<Track> = Vec::new();
    for (p, is_cue, _) in &files {
        if job.cancelled() {
            return (Vec::new(), false);
        }
        if !*is_cue {
            continue;
        }
        let Some(sheet) = crate::cue::parse(p) else {
            continue;
        };
        let Some(audio) = sheet.resolve_audio(p) else {
            continue;
        };
        // Resolve the spelling actually returned by the card (FAT ignores case).
        // A cue must refer to an audio file in this scan, including ignore rules.
        let Some(audio) = card_scan::indexed_path(Path::new(root), &files, &audio) else {
            continue;
        };
        if !consumed.insert(audio.clone()) {
            continue;
        }
        let path = audio.to_string_lossy().to_string();
        for (k, t) in sheet.tracks.into_iter().enumerate() {
            // 有些 CUE 不写 TITLE，退化成“第 N 轨”，避免整张专辑一堆同名文件。
            let title = if t.title.trim().is_empty() {
                format!("第{}轨", k + 1)
            } else {
                t.title
            };
            let mut tr = Track::from_cue(&path, &title, &t.artist, t.start_ms, t.end_ms);
            tr.album = sheet.album.as_str().into();
            tr.album_artist = sheet.album_artist.as_str().into();
            tr.number = (k + 1) as u16;
            out.push(tr);
        }
    }
    scan_yield(job);
    let cue_ms = started.elapsed().as_millis() - enumeration_ms;
    let mut tags = if let Some(c) = card {
        // A scoped forced refresh must still retain the untouched folders.
        if job.full && job.folders.is_empty() {
            metadata::Cache::new()
        } else {
            database::sources(c, || {
                scan_yield(job);
                !job.cancelled()
            }).unwrap_or_default()
        }
    } else if reuse_tags {
        metadata::load_with_yield(metadata::CACHE, || scan_yield(job))
    } else {
        metadata::Cache::new()
    };
    let lookup_ms = started.elapsed().as_millis() - enumeration_ms - cue_ms;
    let mut misses = 0;
    let mut keys = std::collections::HashSet::new();
    for (idx, (p, is_cue, stamp)) in files.into_iter().enumerate() {
        if idx % 32 == 0 {
            scan_yield(job);
        }
        if job.cancelled() {
            return (Vec::new(), false);
        }
        if is_cue {
            continue;
        }
        let path = p.to_string_lossy();
        let key = metadata::hash(&path);
        if !keys.insert(key) {
            // A hash collision must not associate another file's tags.
            return (Vec::new(), false);
        }
        if job.full || tags.get(&key).is_none_or(|v| v.0 != stamp) {
            let Some((confirmed, t)) = read_stable(&path, stamp, card) else {
                eprintln!("library scan: source unavailable or changed while reading");
                return (Vec::new(), false);
            };
            tags.insert(key, (confirmed, t));
            misses += 1;
            job.refreshed.store(misses, Ordering::Relaxed);
            if misses % 64 == 0 {
                std::thread::sleep(Duration::from_millis(4))
            }
        }
        if !consumed.contains(&p) {
            out.push(Track::from_path(&path));
        }
        job.done.fetch_add(1, Ordering::Relaxed);
    }
    scan_yield(job);
    let old = tags.len();
    if job.cancelled() {
        return (Vec::new(), false);
    }
    if job.folders.is_empty() {
        tags.retain(|k, _| keys.contains(k));
    }
    fresh.dirty = misses != 0 || old != tags.len();
    if card.is_none()
        && !keys.is_empty()
        && (misses != 0 || old != tags.len())
        && root == MUSIC_ROOT
        && mounted_at(MOUNT_POINT)
    {
        if let Err(e) = metadata::save(metadata::CACHE, &tags) {
            eprintln!("tag cache: {e}")
        }
    }
    drop(keys);
    drop(consumed);
    let mut tagged = 0;
    let mut labels = TrackLabels::default();
    for (idx, tr) in out.iter_mut().enumerate() {
        if idx % 64 == 0 {
            scan_yield(job);
        }
        if job.cancelled() {
            return (Vec::new(), false);
        }
        if let Some((_, t)) = tags.get(&metadata::hash(&tr.path)) {
            tr.apply_tags(t)
        }
        labels.share(tr);
        if !tr.album.is_empty() {
            tagged += 1
        }
    }
    drop(labels);
    if card.is_some() {
        fresh.tags = tags;
    }
    eprintln!(
        "tags: {} tracks, {} with album, {} refreshed",
        out.len(),
        tagged,
        misses
    );
    // 同一文件的多个分轨按起点排列，整体再按路径排序，保持列表稳定。
    out.sort_by(|a, b| a.path.cmp(&b.path).then(a.start_ms.cmp(&b.start_ms)));
    eprintln!("library phases: directories_ms={enumeration_ms} cues_ms={cue_ms} cache_ms={lookup_ms} indexed_ms={}", started.elapsed().as_millis());
    (out, true)
}

// Old compact queues store positions in library.txt. Match both path and
// CUE offset before publishing a new ordering, so removing sidecars cannot
// move resume/queue entries onto unrelated tracks.
pub(crate) fn remap_snapshot(text: &mut String, old: &[Track], new: &[Track]) {
    if old.is_empty()
        || new.is_empty()
        || (old.len() == new.len()
            && old
                .iter()
                .zip(new)
                .all(|(a, b)| a.path == b.path && a.start_ms == b.start_ms))
    {
        return;
    }
    let idx = |s: &str| -> Option<usize> {
        let t = old.get(s.parse::<usize>().ok()?)?;
        new.binary_search_by(|v| v.path.cmp(&t.path).then(v.start_ms.cmp(&t.start_ms)))
            .ok()
    };
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        match line.split_once('=') {
            Some((key @ ("cur" | "sel"), s)) => {
                if let Some(i) = idx(s) {
                    out.push_str(&format!("{key}={i}\n"))
                }
            }
            Some(("qidx", s)) => {
                out.push_str("qidx=");
                let mut first = true;
                for n in s.split(',').filter_map(idx) {
                    if !first {
                        out.push(',')
                    }
                    first = false;
                    out.push_str(&n.to_string());
                }
                out.push('\n');
            }
            _ => {
                out.push_str(line);
                out.push('\n')
            }
        }
    }
    *text = out;
}

#[test]
fn sidecars_never_shift_resume_or_cue_queue() {
    let old = [
        Track::from_path("/._one.flac"),
        Track::from_cue("/one.flac", "one", "", 0, 3000),
        Track::from_cue("/one.flac", "two", "", 3000, 0),
    ];
    let mut s = "v1\ncur=2\nsel=1\npos=6\nqidx=2,0,1\n".to_owned();
    remap_snapshot(&mut s, &old, &old[1..]);
    assert_eq!(s, "v1\ncur=1\nsel=0\npos=6\nqidx=1,0\n");
}

pub(crate) use super::storage::LIBRARY as DB_PATH;
const CARD_HEAD: &str = "#r3card ";

// An old snapshot still maps queue positions, but used bytes alone cannot
// identify the card. Confirm it by enumeration once before enabling fast boot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Fingerprint {
    pub(crate) used: u64,
    pub(crate) cid: Option<u64>,
}

impl Fingerprint {
    pub(crate) fn matches(self, now: Self) -> bool {
        self.cid.is_some() && self.cid == now.cid && self.used.abs_diff(now.used) <= 64 * 1024
    }
}

fn card_fingerprint(root: &str, card: &Card) -> Option<Fingerprint> {
    let path = CString::new(root).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(path.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let used = (st.f_blocks as u64)
        .saturating_sub(st.f_bfree as u64)
        .saturating_mul(st.f_bsize as u64);
    let used = used.saturating_sub(cover::cache::allocated(card))
        .saturating_sub(database::allocated(card));
    Some(Fingerprint { used, cid: card.cid })
}

pub(crate) fn cached_fingerprint(text: &str) -> Option<Fingerprint> {
    let line = text.lines().find_map(|l| l.strip_prefix(CARD_HEAD))?;
    let mut fields = line.split_whitespace();
    let used = fields.next()?.parse().ok()?;
    let cid = fields.next().and_then(|s| u64::from_str_radix(s.strip_prefix("cid=")?, 16).ok());
    Some(Fingerprint { used, cid })
}

/// Path list from the last scan. Returns empty when the file is missing or
/// was written for another root.
pub(crate) fn parse_cached(root: &str, s: &str, t0: Instant) -> Vec<Track> {
    let mut lines = s.lines();
    let head = lines.next().unwrap_or("");
    let Some(saved_root) = head.strip_prefix("#r3lib ") else {
        return Vec::new();
    };
    // A MUSIC-only cache is still the identity map for the old queue. It is
    // never used as a scan boundary. Other custom roots remain isolated.
    if saved_root != root && !(root == MUSIC_ROOT && saved_root == LEGACY_MUSIC_ROOT) {
        return Vec::new();
    }
    let mut labels = TrackLabels::default();
    // The queue snapshot is already in scan order. Decode populated rows
    // directly and intern borrowed labels before allocating any strings.
    let mut tracks = Vec::with_capacity((s.len() / 150).min(16_384));
    tracks.extend(lines
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.split('\t');
            let p = it.next().unwrap_or("");
            let mut tr = match (it.next(), it.next(), it.next(), it.next()) {
                (Some(t), Some(a), Some(s), Some(e)) if !t.trim().is_empty() && !a.trim().is_empty() => {
                    let filename = p.rsplit('/').next().unwrap_or("");
                    let ext = filename.rsplit_once('.').filter(|(stem, _)| !stem.is_empty() && *stem != ".")
                        .map_or("", |(_, ext)| ext);
                    return Track {
                        path: p.to_owned(), title: t.trim().to_owned(),
                        artist: labels.intern(a.trim()),
                        ext: if ext.bytes().any(|b| b.is_ascii_lowercase()) {
                            labels.intern(&ext.to_ascii_uppercase())
                        } else { labels.intern(ext) },
                        start_ms: s.parse().unwrap_or(0), end_ms: e.parse().unwrap_or(0),
                        album: labels.intern(it.next().unwrap_or("")),
                        album_artist: labels.intern(it.next().unwrap_or("")),
                        number: it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                        disc: it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                        seconds: it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                    };
                }
                (Some(t), Some(a), Some(s), Some(e)) => {
                    Track::from_cue(p, t, a, s.parse().unwrap_or(0), e.parse().unwrap_or(0))
                }
                _ => Track::from_path(p),
            };
            if let Some(album) = it.next() {
                tr.album = album.into();
                tr.album_artist = it.next().unwrap_or("").into();
                tr.number = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                tr.disc = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                tr.seconds = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            labels.share(&mut tr);
            tr
        })
        );
    if std::env::var_os("R3_PROF").is_some() {
        eprintln!(
            "load_cached: {} tracks in {}ms ({} bytes)",
            tracks.len(),
            t0.elapsed().as_millis(),
            s.len()
        );
    }
    tracks
}

// Only the device binary owns the TF database parser. The preview renderer
// compiles the same LibraryApp tests without that device-specific entry point.
#[test]
#[ignore = "requires the 5015-track stable fixture"]
fn view_cache_matches_uncached_fixture_across_queries_orders_and_scopes() {
    let data =
        std::fs::read_to_string("../out/qa-ux-20261213/fixtures/library.r85-stable.txt").unwrap();
    shell::check_fixture_views(Arc::new(parse_cached(MUSIC_ROOT, &data, Instant::now())));
}

#[test]
fn cached_tracks_share_labels_without_merging_cue_identity_or_altering_text() {
    let library = concat!(
        "#r3lib /sd\n",
        "/sd/disc.flac\t 一 \t 歌手 \t0\t4200\t专辑\t歌手\t1\t2\t4\n",
        "/sd/disc.flac\t二\t歌手\t4200\t0\t专辑\t歌手\t2\t2\t5\n",
        "/sd/歌手 - 三.FlAc\n",
    );
    let tracks = parse_cached("/sd", library, Instant::now());
    assert_eq!(tracks.len(), 3);
    let (a, b, c) = (&tracks[0], &tracks[1], &tracks[2]);
    assert_eq!(a.path, b.path);
    assert_eq!(
        (a.start_ms, a.end_ms, b.start_ms, b.end_ms),
        (0, 4200, 4200, 0)
    );
    assert_eq!((&*a.title, &*b.title, &*c.title), ("一", "二", "三"));
    assert_eq!((&*a.artist, &*a.ext, &*a.album), ("歌手", "FLAC", "专辑"));
    assert!(Arc::ptr_eq(&a.ext, &c.ext));
    assert!(Arc::ptr_eq(&a.album, &b.album));
    assert!(Arc::ptr_eq(&a.artist, &b.album_artist));
    assert!(Arc::ptr_eq(&a.artist, &c.artist));
    assert_eq!(Arc::strong_count(&a.ext), 3); // No retained interning table.
    assert!(c == &Track::from_path(&c.path));
}

pub(crate) fn track_needs_cached_metadata(t: &Track) -> bool {
    let from_path = Track::from_path(&t.path);
    t.start_ms > 0
        || t.end_ms > 0
        || !t.album.is_empty()
        || !t.album_artist.is_empty()
        || t.seconds != 0
        || t.number != 0
        || t.disc != 0
        || t.title != from_path.title
        || t.artist != from_path.artist
}

pub(crate) fn save_cached(root: &str, tracks: &[Track], fingerprint: Option<Fingerprint>) {
    let t0 = Instant::now();
    let mut s = String::with_capacity(tracks.len() * 72 + 64);
    s.push_str("#r3lib ");
    s.push_str(root);
    s.push('\n');
    if let Some(Fingerprint { used, cid: Some(cid) }) = fingerprint {
        s.push_str(&format!("{CARD_HEAD}{used} cid={cid:016x}\n"));
    }
    for t in tracks {
        // start=end=0 也可能是 CUE 的第一轨或未知终点轨；仅按时间判断会
        // 丢掉其标题/艺术家，导致下次扫描判 changed 并清空全部行/封面缓存。
        // 普通整轨仍写兼容的一行路径，附加标签列兼容旧版路径与五列读取。
        if track_needs_cached_metadata(t) {
            // CUE/特殊命名元数据需要把标题、艺术家与起止时间一起存下来。
            s.push_str(&t.path);
            s.push('\t');
            s.push_str(&t.title.replace(['\t', '\r', '\n'], " "));
            s.push('\t');
            s.push_str(&t.artist.replace(['\t', '\r', '\n'], " "));
            s.push('\t');
            s.push_str(&t.start_ms.to_string());
            s.push('\t');
            s.push_str(&t.end_ms.to_string());
            // CUE 引号内的制表符/换行会破坏 TSV 列对齐，和标题、艺术家一样
            // 在写入缓存前替换成空格，否则重启后编号/时长/专辑字段错位。
            let album = t.album.replace(['\t', '\r', '\n'], " ");
            let album_artist = t.album_artist.replace(['\t', '\r', '\n'], " ");
            s.push_str(&format!(
                "\t{}\t{}\t{}\t{}\t{}",
                album, album_artist, t.number, t.disc, t.seconds
            ));
            s.push('\n');
        } else {
            s.push_str(&t.path);
            s.push('\n');
        }
    }
    if let Err(e) = shell::writer::replace(DB_PATH, &s) {
        eprintln!("library write failed: {e}");
    }
    if std::env::var_os("R3_UXPROBE").is_some() {
        eprintln!(
            "uxlib stage=save_cached us={} tracks={} bytes={}",
            t0.elapsed().as_micros(),
            tracks.len(),
            s.len()
        );
    }
}

pub(crate) struct ScanResult {
    pub(crate) card: Option<Card>,
    pub(crate) fingerprint: Option<Fingerprint>,
    pub(crate) fresh: database::Fresh,
    pub(crate) returning: Option<Arc<Vec<Track>>>,
    pub(crate) root: String,
    pub(crate) mounted: bool,
    pub(crate) root_readable: bool,
    pub(crate) tracks: Arc<Vec<Track>>,
    pub(crate) epoch: u64,
}

// Reconcile with the exact immutable library used when the worker started.
// A typical boot rescan finds no edits. Compare and drop its thousands of
// duplicate strings on that worker, never in the first frame after a swipe.
fn share_scan(fresh: Vec<Track>, baseline: &Arc<Vec<Track>>) -> Arc<Vec<Track>> {
    if fresh.as_slice() == baseline.as_slice() {
        Arc::clone(baseline)
    } else {
        Arc::new(fresh)
    }
}

pub(crate) fn scan_changed(result: &Arc<Vec<Track>>, live: &Arc<Vec<Track>>) -> bool {
    // A different library can have been installed while the worker was
    // running. Never rely only on equality with the old baseline.
    !Arc::ptr_eq(result, live) && result.as_slice() != live.as_slice()
}

#[test]
fn unchanged_scan_shares_storage_but_a_new_live_library_is_compared_again() {
    let original = Arc::new(vec![
        Track::from_path("/aa.flac"),
        Track::from_path("/bb.flac"),
    ]);
    let same = share_scan(original.as_ref().clone(), &original);
    assert!(Arc::ptr_eq(&original, &same));
    assert!(!scan_changed(&same, &original));
    let mut edited = original.as_ref().clone();
    edited[1].album = "新专辑".into();
    let changed = share_scan(edited, &original);
    assert!(!Arc::ptr_eq(&changed, &original));
    assert!(scan_changed(&changed, &original));
    assert!(scan_changed(&same, &changed));
    let again = share_scan(changed.as_ref().clone(), &original);
    assert!(!scan_changed(&again, &changed));
    let empty = share_scan(Vec::new(), &original);
    assert!(scan_changed(&empty, &same));
}

#[derive(Clone, Copy)]
pub(crate) struct CardState {
    pub(crate) mounted: bool,
    pub(crate) present: bool,
    pub(crate) mount_attempt: bool,
    /// 挂载后的只读原因，未挂载为 None。
    pub(crate) ro: Option<system::mounts::ReadOnly>,
}

/// Periodic card checks must not create a new thread in the middle of a
/// gesture. A single bounded request slot keeps the UI non-blocking, even
/// when checking /proc/mounts or the SD slot takes seconds. Actual card
/// changes still go through the existing epoch, mount and removal logic.
pub(crate) fn monitor_card(
    states: Arc<crate::ui_sync::UiSlot<CardState>>,
    probe: fn() -> CardState,
) -> crate::ui_sync::UiSender<()> {
    let (request, rx) = crate::ui_sync::channel(1);
    let worker = std::thread::Builder::new()
        .name("r3-card".into())
        .spawn(move || {
            background_priority();
            while rx.recv().is_ok() {
                states.put(probe());
            }
        });
    if let Err(err) = worker {
        eprintln!("card monitor unavailable: {err}");
    }
    request
}
pub(crate) fn card_sample() -> CardState {
    // 这个函数只跑在 r3-card 线程上：一次读取同时得到挂载、在位与只读原因，
    // 状态变化在后台线程里落盘，UI 线程只消费结果。
    let table = read_mounts();
    let mut present = card_present();
    // The kernel can retain the old vfat mount after the block device
    // disappears. Retry on the same worker until it is gone. A latch reset
    // by a later sample misses unplug -> remount -> unplug between checks.
    if let Some(entry) = table.card() {
        if !present || same_card_device(entry) != Some(true) {
            // Deliver a removal even if the new card was inserted before
            // this poll. The next sample can mount it with a fresh epoch.
            present = false;
            unmount_removed_card(entry);
        }
    }
    let state = CardState {
        mounted: present && table.card().is_some(),
        present,
        mount_attempt: false,
        ro: if present { card_ro(&table) } else { None },
    };
    report_card(state.mounted, state.present, state.ro);
    state
}
#[test]
fn idle_card_monitor_reuses_the_same_worker_without_polling() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    fn sample() -> CardState {
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        CardState {
            mounted: n > 0,
            present: true,
            mount_attempt: false,
            ro: None,
        }
    }
    let states = Arc::new(crate::ui_sync::UiSlot::<CardState>::new());
    let request = monitor_card(Arc::clone(&states), sample);
    assert!(states.try_take().is_none());
    for mounted in [false, true, true] {
        request.try_send(()).unwrap();
        let mut got = None;
        for _ in 0..200 {
            if let Some(state) = states.try_take() {
                got = Some(state);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let state = got.expect("card state");
        assert!(state.present && !state.mount_attempt);
        assert_eq!(state.mounted, mounted);
    }
    drop(request);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(COUNT.load(Ordering::Relaxed), 3);
}

/// Scan the card off the UI thread. Waits for the card at boot and retries
/// while it is still empty, so the UI never blocks on the filesystem.
// Leave untouched folders (and root-level songs) in the library. This merge
// runs off the UI thread and retains the exact CUE offsets used for remapping.
pub(crate) fn merge_scoped(
    root: &Path,
    job: &shell::selection::Scan,
    tracks: &mut Vec<Track>,
    previous: &[Track],
) {
    if job.folders.is_empty() {
        return;
    }
    tracks.extend(
        previous
            .iter()
            .filter(|t| {
                Path::new(&t.path)
                    .strip_prefix(root)
                    .is_ok_and(|r| !job.within(r))
            })
            .cloned(),
    );
    tracks.sort_by(|a, b| a.path.cmp(&b.path).then(a.start_ms.cmp(&b.start_ms)));
}
pub(crate) struct ReturningCard {
    pub(crate) epoch: u64,
    pub(crate) cid: u64,
    pub(crate) tracks: Vec<Track>,
}

pub(crate) fn spawn_scan(
    root: String,
    tx: std::sync::mpsc::Sender<ScanResult>,
    epoch: u64,
    job: Arc<shell::selection::Scan>,
    previous: Arc<Vec<Track>>,
    cache_fingerprint: Option<Fingerprint>,
    warm: Option<std::sync::mpsc::Sender<ReturningCard>>,
) {
    std::thread::spawn(move || {
        let started = Instant::now();
        background_priority();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut mounted = mounted_at(MOUNT_POINT) || try_mount_card();
        while !job.cancelled() && !mounted && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(600));
            mounted = mounted_at(MOUNT_POINT) || try_mount_card();
        }
        let card = (mounted && root == MUSIC_ROOT).then(Card::mounted).flatten();
        // Removal frees the live list. Recover the prior index coordinates
        // on the worker only for the same physical card, even if its size
        // changed. They are never a substitute for enumerating current files.
        let returning = if previous.is_empty() && mounted && !job.cancelled() {
            card.as_ref().and_then(|c| c.cid).and_then(|cid| {
                let s = std::fs::read_to_string(DB_PATH).ok()?;
                (cached_fingerprint(&s)?.cid == Some(cid))
                    .then(|| Arc::new(parse_cached(&root, &s, Instant::now())))
            })
        } else { None };
        if let (Some(sender), Some(c), Some(old)) = (warm, card.as_ref(), returning.as_ref()) {
            if !old.is_empty() && !job.cancelled() && c.current() {
                if let Some(cid) = c.cid {
                    let _ = sender.send(ReturningCard { epoch, cid, tracks: old.as_ref().clone() });
                }
            }
        }
        let fingerprint = card.as_ref().and_then(|c| card_fingerprint(&root, c));
        // The warm snapshot is already visible. Even on the same card,
        // renames and tag edits can leave the allocated byte count unchanged.
        let mut fresh = database::Fresh::new();
        let (mut tracks, mut root_readable) = if mounted && !job.cancelled() {
            // Never reuse tags solely by a matching path and timestamp after
            // swapping cards. A legacy snapshot is checked against the scan.
            let reuse = root != MUSIC_ROOT || cache_fingerprint.map_or(!previous.is_empty(), |fp| {
                fp.cid.is_none() || fp.cid == card.as_ref().and_then(|c| c.cid)
            });
            scan_indexed(&root, &job, &mut fresh, reuse, card.as_ref())
        } else {
            (Vec::new(), false)
        };
        let baseline = returning.as_ref().unwrap_or(&previous);
        if root_readable && !job.cancelled() {
            merge_scoped(Path::new(&root), &job, &mut tracks, baseline);
        }
        mounted = mounted_at(MOUNT_POINT) && card.as_ref().is_none_or(Card::current);
        if !mounted || job.cancelled() {
            tracks.clear();
            root_readable = false;
        }
        let tracks = share_scan(tracks, baseline);
        if !fresh.dirty && Arc::ptr_eq(&tracks, baseline) && root_readable {
            // Drop thousands of decoded strings on this worker. A warm
            // index hit has no work to do on the UI thread.
            fresh.tags = metadata::Cache::new();
        }
        eprintln!("library scan: tracks={} refreshed={} elapsed_ms={}",tracks.len(),
            job.refreshed.load(Ordering::Relaxed),started.elapsed().as_millis());
        let _ = tx.send(ScanResult {
            card,
            fingerprint,
            fresh,
            returning,
            root,
            mounted,
            root_readable,
            tracks,
            epoch,
        });
    });
}

pub(crate) fn mounted_at(mp: &str) -> bool {
    table_mounted(&read_mounts(), mp)
}

/// 一次 `/proc/mounts` 读取。解析与角色判定都在 `system::mounts`，这里只做 I/O。
pub(crate) fn read_mounts() -> system::mounts::Table {
    system::mounts::parse(&std::fs::read_to_string("/proc/mounts").unwrap_or_default())
}

pub(crate) fn table_mounted(table: &system::mounts::Table, point: &str) -> bool {
    if point == MOUNT_POINT {
        return table
            .card()
            .is_some_and(|entry| same_card_device(entry) == Some(true));
    }
    let want = std::fs::canonicalize(point).unwrap_or_else(|_| PathBuf::from(point));
    table
        .entries
        .iter()
        .any(|e| Path::new(&e.point) == want.as_path())
}

/// 卡的只读原因。`guarded` 来自本机卡标识，必须与内核只读分开说：前者是
/// 我们主动保护，后者多半是文件系统自己出错，两者对用户的含义完全不同。
pub(crate) fn card_ro(table: &system::mounts::Table) -> Option<system::mounts::ReadOnly> {
    let dev = table
        .card()?
        .dev
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    table.ro_reason(
        system::mounts::Role::Card,
        shell::card_guard::read_only(&dev),
    )
}

/// 上一次上报过的卡状态。2 秒采样一次，只有状态变化才写事件和日志。
static CARD_EDGE: std::sync::Mutex<Option<(bool, bool, u8)>> = std::sync::Mutex::new(None);

fn ro_code(ro: Option<system::mounts::ReadOnly>) -> u8 {
    use system::mounts::ReadOnly;
    match ro {
        None => 0,
        Some(ReadOnly::Writable) => 1,
        Some(ReadOnly::Guarded) => 2,
        Some(ReadOnly::Kernel) => 3,
    }
}

pub(crate) fn report_card(mounted: bool, present: bool, ro: Option<system::mounts::ReadOnly>) {
    if !card_edge(mounted, present, ro) {
        return;
    }
    use system::event::{report, Kind};
    use system::mounts::ReadOnly;
    let at = monotonic_us() / 1000;
    match (mounted, ro) {
        (true, Some(ReadOnly::Guarded)) => {
            report(at, Kind::Mount, "card_ro_guarded", "TF 卡只读 · 已主动保护");
        }
        (true, Some(ReadOnly::Kernel)) => {
            report(at, Kind::Mount, "card_ro_kernel", "TF 卡只读 · 内核报告");
        }
        (true, _) => {
            report(at, Kind::Mount, "card_ok", "TF 卡已挂载");
        }
        // 卡在位却没挂上，是很短的开机窗口，不能当故障报：真正的挂载失败由
        // 那次挂载尝试自己上报（见 attempt_mount_card）。
        (false, _) if present => {}
        (false, _) => {
            report(at, Kind::Mount, "card_absent", "未检测到 TF 卡");
        }
    }
}

/// 采样是 2 秒一次，只有状态真的变了才让它变成一条事件。
fn card_edge(mounted: bool, present: bool, ro: Option<system::mounts::ReadOnly>) -> bool {
    let state = (mounted, present, ro_code(ro));
    let mut last = CARD_EDGE.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(state) {
        return false;
    }
    *last = Some(state);
    true
}

#[test]
fn repeated_card_samples_do_not_repeat_the_event() {
    assert!(card_edge(true, true, None));
    assert!(!card_edge(true, true, None));
    // 只读原因变了就是新事件：主动保护与内核只读必须分开。
    assert!(card_edge(
        true,
        true,
        Some(system::mounts::ReadOnly::Kernel)
    ));
    assert!(!card_edge(
        true,
        true,
        Some(system::mounts::ReadOnly::Kernel)
    ));
    assert!(card_edge(
        true,
        true,
        Some(system::mounts::ReadOnly::Guarded)
    ));
    // 卡在位但掉挂载也是一次变化。
    assert!(card_edge(false, true, None));
    assert!(!card_edge(false, true, None));
}

#[test]
fn card_read_only_reason_comes_from_the_mount_table() {
    // 宿主上没有 card-guard-v1，没被主动保护时只读就只能来自内核。
    let ro = system::mounts::parse("/dev/mmcblk0p1 /data/mnt/sd_0 vfat ro 0 0\n");
    assert_eq!(card_ro(&ro), Some(system::mounts::ReadOnly::Kernel));
    let rw = system::mounts::parse("/dev/mmcblk0p1 /data/mnt/sd_0 vfat rw 0 0\n");
    assert_eq!(card_ro(&rw), Some(system::mounts::ReadOnly::Writable));
    assert_eq!(card_ro(&system::mounts::parse("")), None);
}

/// 扫描失败只在首次出现时报一次：卡停在坏状态时重扫很频繁。
static SCAN_ERROR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 挂载成功但读不出曲库，通常是文件系统或目录枚举出错，必须让用户看到。
pub(crate) fn report_scan_error(mounted: bool, root_readable: bool, root: &str) {
    if !(mounted && !root_readable) {
        SCAN_ERROR.store(false, Ordering::Relaxed);
        return;
    }
    if SCAN_ERROR.swap(true, Ordering::Relaxed) {
        return;
    }
    system::event::report(
        monotonic_us() / 1000,
        system::event::Kind::Mount,
        "fs_error",
        format!("曲库无法读取 · {root}"),
    );
}

#[test]
fn only_a_mounted_but_unreadable_card_is_a_filesystem_error() {
    report_scan_error(true, true, MOUNT_POINT);
    assert!(!SCAN_ERROR.load(Ordering::Relaxed));
    report_scan_error(false, false, MOUNT_POINT);
    assert!(!SCAN_ERROR.load(Ordering::Relaxed));
    report_scan_error(true, false, MOUNT_POINT);
    assert!(SCAN_ERROR.load(Ordering::Relaxed));
    // 同一次故障里重扫不重复上报。
    report_scan_error(true, false, MOUNT_POINT);
    assert!(SCAN_ERROR.load(Ordering::Relaxed));
    // 恢复之后再次出错仍要报。
    report_scan_error(true, true, MOUNT_POINT);
    assert!(!SCAN_ERROR.load(Ordering::Relaxed));
}

fn block_present(name: &str) -> bool {
    Path::new(&format!("/sys/class/block/{}", name)).exists()
}

pub(crate) fn card_present() -> bool {
    CARD_BLOCKS.iter().any(|n| block_present(n))
}

// Device names are reused immediately. A stale mount may still say
// mmcblk0p1 while it points to 179:1 and the new partition is 179:17.
fn same_card_device(entry: &system::mounts::Entry) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    let name = entry.dev.rsplit('/').next()?;
    if !CARD_BLOCKS.contains(&name) || !block_present(name) {
        return None;
    }
    let node = std::fs::metadata(&entry.dev).ok()?.rdev();
    let mounted = std::fs::metadata(&entry.point).ok()?.dev();
    if node == 0 || mounted == 0 {
        return None;
    }
    Some(node == mounted)
}

fn try_mount_card() -> bool {
    let table = read_mounts();
    if table
        .entries
        .iter()
        .any(|e| system::mounts::CARD_POINTS.contains(&e.point.as_str()))
        || std::env::var_os("R3_NO_MOUNT").is_some()
    {
        return table_mounted(&table, MOUNT_POINT);
    }
    let _ = std::fs::create_dir_all(MOUNT_POINT);
    for name in CARD_BLOCKS {
        if !block_present(name) {
            continue;
        }
        let dev = format!("/dev/{}", name);
        if !Path::new(&dev).exists() {
            continue;
        }
        for fstype in ["vfat", "exfat"] {
            let mut mount = std::process::Command::new("/bin/mount");
            if shell::card_guard::read_only(name) {
                eprintln!("card guard: mounting {dev} read-only");
                mount.args(["-o", "ro"]);
            }
            let ok = mount
                .args(["-t", fstype, &dev, MOUNT_POINT])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok && mounted_at(MOUNT_POINT) {
                eprintln!("mounted {} ({}) at {}", dev, fstype, MOUNT_POINT);
                return true;
            }
        }
    }
    false
}

/// UI 发现卡在位却没挂上时发起的那次尝试。只有这里失败才算“挂载失败”，
/// 开机时卡还没挂上的那一小段窗口不算。
pub(crate) fn attempt_mount_card() -> CardState {
    let ok = try_mount_card();
    let ro = if ok { card_ro(&read_mounts()) } else { None };
    if !ok {
        system::event::report(
            monotonic_us() / 1000,
            system::event::Kind::Mount,
            "mount_fail",
            "TF 卡挂载失败",
        );
    }
    CardState {
        mounted: ok,
        present: true,
        mount_attempt: true,
        ro,
    }
}

fn removed_tf(entry: &system::mounts::Entry, partitions: &str) -> bool {
    let name = entry.dev.rsplit('/').next().unwrap_or_default();
    entry.role == system::mounts::Role::Card
        && CARD_BLOCKS.contains(&name)
        && partitions.split_whitespace().next() == Some("major")
        && !partitions.lines().any(|s| {
            s.split_whitespace()
                .nth(3)
                .is_some_and(|n| CARD_BLOCKS.contains(&n))
        })
}

fn unmount_removed_card(entry: &system::mounts::Entry) {
    if std::env::var_os("R3_NO_MOUNT").is_some() {
        return;
    }
    let Ok(parts) = std::fs::read_to_string("/proc/partitions") else {
        return;
    };
    let stale = || match same_card_device(entry) {
        Some(same) => !same,
        None => removed_tf(entry, &parts) && !card_present(),
    };
    if !stale() {
        return;
    }
    // Use the actual mount point, not the /data symlink. Never detach
    // another filesystem that has since appeared at the same location.
    let table = read_mounts();
    let mut at = table.entries.iter().filter(|e| e.point == entry.point);
    if at.next() != Some(entry) || at.next().is_some() || !stale() {
        return;
    }
    let Ok(point) = CString::new(entry.point.as_str()) else {
        return;
    };
    if unsafe { libc::umount2(point.as_ptr(), libc::MNT_DETACH | libc::UMOUNT_NOFOLLOW) } != 0 {
        eprintln!("TF detach: {}", std::io::Error::last_os_error());
    }
}

#[test]
fn remove_only_stale_tf_mounts_and_retry_each_absent_sample() {
    let parts = "major minor  #blocks  name\n 31 0 4096 mtdblock0\n";
    for path in system::mounts::CARD_POINTS {
        let table = system::mounts::parse(&format!("/dev/mmcblk0p1 {path} vfat rw 0 0\n"));
        let entry = table.card().unwrap();
        assert!(removed_tf(entry, parts));
        assert!(!removed_tf(entry, ""));
        assert!(!removed_tf(entry, &format!("{parts}179 0 8192 mmcblk0\n")));
        assert!(!removed_tf(
            entry,
            &format!("{parts}179 9 8192 mmcblk1p1\n")
        ));
        assert!(removed_tf(entry, parts));
    }
    for dev in ["/dev/sda1", "/dev/mmcblk0p2"] {
        let table = system::mounts::parse(&format!("{dev} /usr/data/mnt/sd_0 vfat rw 0 0\n"));
        assert!(!removed_tf(&table.entries[0], parts));
    }
}
