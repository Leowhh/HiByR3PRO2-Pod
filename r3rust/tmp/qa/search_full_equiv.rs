//! Full-library song-view differential and cancellation checks.
//! Host-only QA binary. Pass the host Cargo build's libc rlib to rustc via --extern.
#![allow(dead_code, non_snake_case)]

#[path = "../../player/src/shell/input/dict.rs"]
mod dict;
#[path = "../../player/src/shell/input/pinyin.rs"]
mod pinyin;
#[path = "../../player/src/shell/telemetry.rs"]
mod telemetry;

mod shell {
    pub(crate) use crate::telemetry;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Track {
        pub path: String,
        pub title: String,
        pub artist: String,
        pub ext: String,
        pub start_ms: u32,
        pub end_ms: u32,
    }

    pub fn folder_name(path: &str) -> String {
        let s = std::path::Path::new(path)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("");
        s.replace(".-.", " · ").replace('_', " ")
    }

    pub mod input {
        pub(crate) use crate::pinyin::{initial as pinyin_initial, initial_mask as pinyin_initial_mask, syllable as pinyin_syllable};
    }
}

#[path = "../../player/src/shell/apps/library/group.rs"]
mod group;

use group::{
    album_of, artist_of, compute_song_view, dir_of, full_pinyin, is_pinyin_query, masks_prefix,
    py_masks, scope_hit, song_id_matches, TextQuery, PinyinQuery, Scope, SongViewId, Tab,
    ViewCancel,
};
use shell::Track;
use std::time::Instant;

fn load_tracks(path: &str) -> Vec<Track> {
    let text = std::fs::read_to_string(path).expect("library cache");
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with("#r3lib "))
        .map(|l| {
            let mut it = l.splitn(5, '\t');
            let p = it.next().unwrap_or("");
            match (it.next(), it.next(), it.next(), it.next()) {
                (Some(t), Some(a), Some(s), Some(e)) => Track {
                    path: p.into(),
                    title: if t.trim().is_empty() {
                        std::path::Path::new(p).file_stem().unwrap_or_default().to_string_lossy().into()
                    } else { t.trim().into() },
                    artist: a.trim().into(),
                    ext: std::path::Path::new(p).extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_uppercase(),
                    start_ms: s.parse().unwrap_or(0),
                    end_ms: e.parse().unwrap_or(0),
                },
                _ => {
                    let stem = std::path::Path::new(p).file_stem().unwrap_or_default().to_string_lossy();
                    let (artist, title) = stem.split_once(" - ").map(|(a, t)| (a.trim(), t.trim())).unwrap_or(("", &*stem));
                    Track {
                        path: p.into(), title: title.into(), artist: artist.into(),
                        ext: std::path::Path::new(p).extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_uppercase(),
                        start_ms: 0, end_ms: 0,
                    }
                }
            }
        })
        .collect()
}

// Reference implementation copied from the pre-optimization song path.
#[derive(Clone)]
struct OldPy { ini: [Vec<u32>; 3], full: [String; 3] }
impl OldPy {
    fn build(tr: &Track) -> Self {
        let album = album_of(&tr.path);
        let fields = [tr.title.as_str(), tr.artist.as_str(), album.as_str()];
        let mut ini = [Vec::new(), Vec::new(), Vec::new()];
        let mut full = [String::new(), String::new(), String::new()];
        for (i, f) in fields.iter().enumerate() {
            ini[i] = py_masks(f);
            full[i] = full_pinyin(f);
        }
        Self { ini, full }
    }
    fn hit(&self, q: &str) -> bool {
        self.full.iter().any(|f| f.contains(q)) || (1..3).any(|i| masks_prefix(&self.ini[i], q))
    }
}

fn old_track_hit(tr: &Track, q: &str, py: &mut Option<OldPy>) -> bool {
    if q.is_empty() { return true; }
    if tr.title.to_lowercase().contains(q)
        || tr.artist.to_lowercase().contains(q)
        || tr.ext.to_lowercase().contains(q)
        || album_of(&tr.path).to_lowercase().contains(q)
    {
        return true;
    }
    if !is_pinyin_query(q) { return false; }
    if py.is_none() { *py = Some(OldPy::build(tr)); }
    py.as_ref().unwrap().hit(q)
}

fn old_sort_key(s: &str) -> String {
    s.chars().take(32).map(crate::shell::input::pinyin_initial).map(|c| c.to_ascii_lowercase()).collect()
}
fn old_track_key(tr: &Track, sort: u8) -> String {
    match sort {
        2 => old_sort_key(&tr.artist),
        3 => old_sort_key(&album_of(&tr.path)),
        _ => old_sort_key(&tr.title),
    }
}
fn old_section_key(tr: &Track, sort: u8) -> char {
    old_track_key(tr, sort).chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('#')
}
fn old_view(tracks: &[Track], query: &str, scope: Option<&Scope>, sort: u8) -> (Vec<usize>, Vec<(char, usize)>, u128) {
    let q = query.trim().to_lowercase();
    let mut list = Vec::new();
    let mut py: Vec<Option<OldPy>> = vec![None; tracks.len()];
    let t = Instant::now();
    for (i, tr) in tracks.iter().enumerate() {
        if scope.is_some_and(|sc| !scope_hit(sc, tr)) { continue; }
        if old_track_hit(tr, &q, &mut py[i]) { list.push(i); }
    }
    if sort != 0 {
        list.sort_by(|&a, &b| {
            let (ta, tb) = (&tracks[a], &tracks[b]);
            old_track_key(ta, sort).cmp(&old_track_key(tb, sort)).then_with(|| match sort {
                2 => old_track_key(ta, 1).cmp(&old_track_key(tb, 1)),
                3 => ta.start_ms.cmp(&tb.start_ms),
                _ => ta.path.cmp(&tb.path),
            })
        });
    }
    let mut sections = Vec::new();
    let mut last = '\0';
    for (pos, &gi) in list.iter().enumerate() {
        let key = old_section_key(&tracks[gi], sort);
        if key != last { sections.push((key, pos)); last = key; }
    }
    (list, sections, t.elapsed().as_micros())
}

fn scope_for(tracks: &[Track], tab: Tab, index: usize) -> Scope {
    if tab == Tab::Artists {
        let key = artist_of(&tracks[index]).to_string();
        Scope { tab, name: key.clone(), key }
    } else {
        let key = dir_of(&tracks[index].path);
        Scope { tab, name: key.clone(), key }
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("library.current.txt");
    let tracks = load_tracks(&path);
    assert!(tracks.len() > 4000, "unexpected fixture size: {}", tracks.len());
    let queries = [
        "", "dzq", "zjl", "jay", "english", "love", "你好", "第", "57", "a", "ai",
        "zhoujielun", "dengziqi", "unknown", "未知", "flac", "wav", "MQA", "1969",
        "不存在的歌曲xyz", "A.I.N.Y.", " · ", "_", ".-.", "1", "2015",
    ];
    let mut cases = 0usize;
    let mut old_us = 0u128;
    let mut new_us = 0u128;
    for sort in 0..=3u8 {
        for q in queries {
            for scope in [None, Some(scope_for(&tracks, Tab::Artists, 17)), Some(scope_for(&tracks, Tab::Albums, 343))] {
                let (old_songs, old_sections, old_t) = old_view(&tracks, q, scope.as_ref(), sort);
                let t = Instant::now();
                let (new_songs, new_sections) = compute_song_view(&tracks, q, scope.as_ref(), sort, None).unwrap();
                let new_t = t.elapsed().as_micros();
                assert_eq!(new_songs, old_songs, "song order mismatch q={q:?} sort={sort} scope={scope:?} old_n={} new_n={}", old_songs.len(), new_songs.len());
                assert_eq!(new_sections, old_sections, "section mismatch q={q:?} sort={sort} scope={scope:?}");
                old_us += old_t;
                new_us += new_t;
                cases += 1;
            }
        }
    }

    // Every text/pinyin matcher is checked independently on every track.
    let mut comparisons = 0usize;
    for tr in &tracks {
        for q in queries {
            let ql = q.to_lowercase();
            let text = TextQuery::new(&ql);
            let py = PinyinQuery::new(&ql);
            let new = if ql.is_empty() { true } else if group::track_hit(tr, &text) { true } else { is_pinyin_query(&ql) && py.track_hit(tr) };
            let mut old_py = None;
            let old = old_track_hit(tr, &ql, &mut old_py);
            assert_eq!(new, old, "single-track mismatch q={q:?} path={}", tr.path);
            comparisons += 1;
        }
    }

    let cancel = ViewCancel::new();
    let token = ViewCancel::key(7);
    cancel.restart(7);
    assert!(!cancel.cancelled(token));
    assert!(compute_song_view(&tracks, "love", None, 1, Some((&cancel, 7))).is_some());
    cancel.restart(8);
    assert!(cancel.cancelled(token));
    assert!(compute_song_view(&tracks, "love", None, 1, Some((&cancel, 7))).is_none());
    cancel.stop();
    assert!(cancel.stopped());

    // Continuous query generations: only the newest complete view identity
    // may publish. This mirrors start_song_search/poll_song_search.
    let mut current = SongViewId {
        generation: 0,
        revision: 1,
        query: String::new(),
        scope: None,
        sort: 0,
    };
    let mut accepted = 0;
    let mut stale = 0;
    for generation in 1u64..=20 {
        current = SongViewId {
            generation,
            revision: 1,
            query: format!("q{generation}"),
            scope: None,
            sort: generation as u8 % 4,
        };
        // All older workers finish late and must be discarded.
        for old in 1..generation {
            let candidate = SongViewId {
                generation: old,
                revision: 1,
                query: format!("q{old}"),
                scope: None,
                sort: old as u8 % 4,
            };
            assert!(!song_id_matches(&current, &candidate));
            stale += 1;
        }
        assert!(song_id_matches(&current, &current.clone()));
        // Cache invalidation ignores request generation; result acceptance
        // does not. Otherwise publishing a result restarts search forever.
        let mut republished = current.clone();
        republished.generation = 999;
        assert!(current.same_view(republished.revision, &republished.query, &republished.scope, republished.sort));
        assert!(!song_id_matches(&current, &republished));
        accepted += 1;
    }
    // Each non-generation component is part of the identity. In particular,
    // changing only the display name must not leave a permanently pending view.
    let base = current.clone();
    let mut changed = base.clone();
    changed.scope = Some(Scope { tab: Tab::Albums, key: "a".into(), name: "old".into() });
    assert!(!song_id_matches(&base, &changed));
    let mut renamed = changed.clone();
    renamed.scope.as_mut().unwrap().name = "new".into();
    assert!(!song_id_matches(&changed, &renamed));
    let mut revision = renamed.clone();
    revision.revision += 1;
    assert!(!song_id_matches(&renamed, &revision));
    let mut sort = renamed.clone();
    sort.sort = 3;
    assert!(!song_id_matches(&renamed, &sort));
    println!("song view identity ok: accepted={accepted} stale={stale}");

    let track_count = tracks.len();
    println!("full search equivalence ok: tracks={track_count} cases={cases} field_comparisons={comparisons} old_us={old_us} new_us={new_us}");
}
