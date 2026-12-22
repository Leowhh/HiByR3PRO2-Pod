//! Enumeration runs on the scan worker. No filesystem lookups in the folder UI.
use std::path::{Path, PathBuf};
type Entry = (PathBuf, bool, u64);

pub(crate) fn collect(root: &Path) -> Option<Vec<Entry>> {
    collect_in(root,&crate::shell::selection::Scan::default())
}

pub(super) fn collect_in(root:&Path,job:&crate::shell::selection::Scan)->Option<Vec<Entry>>{
    // Traverse ancestors too, so database.ignore / unignore keep their usual
    // meaning. A selected path must actually be reached on this same pass.
    let mut pending:std::collections::HashSet<_>=job.folders.iter().cloned().collect();
    let partial=!pending.is_empty();
    let mut stack = vec![(root.to_path_buf(), false)];
    let mut files = Vec::new();
    let mut seen = 0;
    let mut budget = 4 * 1024 * 1024usize;
    let mut directories = 0;
    let mut skipped = 0;
    // Stop expanding malformed FAT chains even when readdir never reports EOF.
    // On exhaustion, discard the partial result so a good cache survives.
    while let Some((dir, inherited)) = stack.pop() {
        super::scan_yield(job);
        if job.cancelled(){return None}
        pending.remove(dir.strip_prefix(root).ok()?);
        directories += 1;
        if directories > 32768 || seen >= 524288 {
            eprintln!("card guard: global enumeration limit");
            return None;
        }
        if dir.as_os_str().len() > 2048 {
            skipped += 1;
            continue;
        }
        let entries = match crate::shell::card_guard::entries(&dir, dir == root, &mut seen) {
            Ok(v) => v,
            Err(e) => {
                if skipped < 12 {
                    eprintln!("card guard: skipped {:?} ({:?})",dir.strip_prefix(root).unwrap_or(&dir),e.kind());
                }
                if dir == root {return None}
                skipped += 1;
                continue;
            }
        };
        // Decide visibility after reading the entire level. Marker order on FAT
        // is unspecified. A child database.unignore can opt back in.
        let start = files.len();
        let branches = stack.len();
        let (mut ignore, mut include) = (false, false);
        let before = budget;
        let mut bad = false;
        for (index,(name, e)) in entries.into_iter().enumerate() {
            if index%32==0 {super::scan_yield(job);}
            if job.cancelled(){return None}
            let Some(name) = name.to_str() else {continue};
            let flag = name.strip_prefix('.').unwrap_or(name);
            if flag.eq_ignore_ascii_case("database.ignore")
                || flag.eq_ignore_ascii_case("database.unignore")
            {
                if e.file_type().is_ok_and(|t| t.is_file()) {
                    if flag.eq_ignore_ascii_case("database.ignore") {
                        ignore = true
                    } else {
                        include = true
                    }
                }
                continue;
            }
            if name.starts_with('.') || name.contains(['\n', '\r', '\t']) {
                continue;
            }
            let Ok(kind) = e.file_type() else { bad=true;break };
            if kind.is_dir() {
                if partial && !job.visit(e.path().strip_prefix(root).ok()?){continue}
                if !["System Volume Information", "$RECYCLE.BIN", "RECYCLER"]
                    .iter()
                    .any(|s| name.eq_ignore_ascii_case(s))
                {
                    if stack.len() >= 4096 {
                        eprintln!("card guard: directory queue full");
                        return None;
                    }
                    budget = budget.checked_sub(e.path().as_os_str().len() + 48)?;
                    stack.push((e.path(), false));
                }
                continue;
            }
            if !kind.is_file() || (partial && !job.within(e.path().strip_prefix(root).ok()?)) {
                continue;
            }
            let Some((_, ext)) = name.rsplit_once('.') else {
                continue;
            };
            if ext.eq_ignore_ascii_case("cue") {
                budget = budget.checked_sub(e.path().as_os_str().len() + 64)?;
                files.push((e.path(), true, 0))
            } else if ["flac", "wav", "mp3", "ape"]
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s))
            {
                if let Ok(meta) = e.metadata() {
                    budget = budget.checked_sub(e.path().as_os_str().len() + 64)?;
                    files.push((e.path(), false, crate::metadata::stamp(&meta)))
                }else if partial {return None}
            }
        }
        if bad {
            if dir == root {
                return None;
            }
            budget = before;
            stack.truncate(branches);
            files.truncate(start);
            skipped += 1;
            continue;
        }
        let excluded = !include && (ignore || inherited);
        if excluded {
            files.truncate(start)
        }
        for child in &mut stack[branches..] {
            child.1 = excluded
        }
    }
    eprintln!("card guard: {directories} directories, {seen} entries, {skipped} skipped");
    if job.cancelled() || !pending.is_empty() || (skipped>0 && (partial||files.is_empty())){None}else{Some(files)}
}

pub(super) fn indexed_path(root: &Path, files: &[Entry], candidate: &Path) -> Option<PathBuf> {
    let hit = |path: &Path| {
        let n = files.binary_search_by(|e| e.0.as_path().cmp(path)).ok()?;
        (!files[n].1).then(|| files[n].0.clone())
    };
    if let Some(p) = hit(candidate) {
        return Some(p);
    }
    let base = root.canonicalize().ok()?;
    let full = candidate.canonicalize().ok()?;
    let relative = full.strip_prefix(&base).ok()?;
    hit(&root.join(relative))
}

#[cfg(test)]
mod tests {
    use crate::shell::Shell;
    use crate::services::library::{
        parse_cached, remap_snapshot, scan_tracks, Track, LEGACY_MUSIC_ROOT, MOUNT_POINT,
        MUSIC_ROOT,
    };
    use std::{fs, path::PathBuf, time::Instant};
    struct Card(PathBuf);
    impl Card {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("r128-{label}-{}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn add(&self, path: &str, contents: &str) {
            let p = self.0.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, contents).unwrap()
        }
        fn scan(&self) -> Vec<Track> {
            let (songs, readable) = scan_tracks(self.0.to_str().unwrap());
            assert!(readable);
            songs
        }
    }
    impl Drop for Card {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn scoped_merge_preserves_siblings_and_expands_new_cue(){
        use crate::shell::selection::Scan;
        use std::sync::atomic::Ordering::Relaxed;
        let c=Card::new("scoped");
        for name in ["top.flac","A/old.flac","A2/01.wav","B/b.mp3","Other/x.mp3"] {c.add(name,"")}
        let old=c.scan();
        fs::remove_file(c.0.join("A/old.flac")).unwrap();
        c.add("A/整轨/album.ape","");
        c.add("A/整轨/album.cue","FILE \"album.ape\" WAVE\n TRACK 01 AUDIO\n TITLE \"A\"\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n TITLE \"B\"\n INDEX 01 01:00:00\n");
        c.add("B/new.mp3","");
        c.add("A2/still-unindexed.flac","");
        let job=Scan{folders:vec!["A".into(),"B".into()],..Default::default()};
        let (mut part,ok)=crate::services::library::scan_with(c.0.to_str().unwrap(),&job);
        assert!(ok);
        assert_eq!(part.len(),4);
        assert_eq!(job.done.load(Relaxed),3);
        assert_eq!(job.total.load(Relaxed),3);
        crate::services::library::merge_scoped(&c.0,&job,&mut part,&old);
        assert_eq!(part.len(),7);
        assert!(part.iter().any(|t|t.path.ends_with("top.flac")));
        assert!(part.iter().any(|t|t.path.ends_with("A2/01.wav")));
        assert!(!part.iter().any(|t|t.path.ends_with("old.flac")||t.path.contains("still-unindexed")));
        assert_eq!(part.iter().filter(|t|t.path.ends_with("album.ape")).count(),2);
    }
    #[test]
    fn scan_stops_without_publishing_partial_results_or_removed_folders(){
        use crate::shell::selection::Scan;
        let c=Card::new("cancel");
        c.add("A/a.mp3","");c.add("B/b.wav","");
        let mut job=Scan{folders:vec!["A".into(),"gone".into()],..Default::default()};
        assert!(!crate::services::library::scan_with(c.0.to_str().unwrap(),&job).1);
        job.folders.pop();
        job.stop();
        assert!(!crate::services::library::scan_with(c.0.to_str().unwrap(),&job).1);
        let full=Scan{full:true,..Default::default()};
        assert!(crate::services::library::scan_with(c.0.to_str().unwrap(),&full).1);
        assert_eq!(full.refreshed.load(std::sync::atomic::Ordering::Relaxed),2);
    }
    #[test]
    fn damaged_branch_is_bounded_and_other_roots_survive() {
        let d = Card::new("guard");
        for p in [
            "bad/a.mp3",
            "bad/sub/file.flac",
            "bad/b?ad/child.ape",
            "games/loop.mp3",
            "Music/ok.mp3",
            "other/test.flac",
            "root.ape",
        ] {
            d.add(p, "");
        }
        // Put the invalid entry *inside* the damaged directory. Its
        // parent must remain readable to discover both sibling folders.
        d.add("other/deeper/broken/invalid*.mp3", "");
        d.add("other/deeper/sibling/good.flac", "");
        let v = super::collect(&d.0).unwrap();
        assert_eq!(v.len(), 5);
        assert!(v.iter().all(|e| !e.0.starts_with(d.0.join("bad"))));
        assert!(v.iter().any(|e| e.0.ends_with("games/loop.mp3")));
        assert!(v.iter().any(|e| e.0.ends_with("sibling/good.flac")));
        fs::remove_dir_all(d.0.join("bad/b?ad")).unwrap();
        assert_eq!(super::collect(&d.0).unwrap().len(), 7);
    }
    #[test]
    fn all_bad_does_not_publish_empty_library() {
        let d = Card::new("allbad");
        d.add("one/bad?.mp3", "");
        assert!(super::collect(&d.0).is_none());
    }
    #[test]
    fn card_root_siblings_and_cue_are_visible_without_music_folder() {
        assert_eq!(MUSIC_ROOT, MOUNT_POINT);
        let c = Card::new("all");
        for name in [
            "单曲.WAV",
            "古典/Disc 1/01.fLaC",
            "下载/02.Mp3",
            "整轨/album.APE",
            "无音频/封面.jpg",
        ] {
            c.add(name, "")
        }
        c.add("整轨/album.CUE","FILE \"album.ape\" WAVE\n TRACK 01 AUDIO\n TITLE \"A\"\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n TITLE \"B\"\n INDEX 01 01:00:00\n");
        let songs = c.scan();
        assert_eq!(songs.len(), 5);
        assert_eq!(
            songs
                .iter()
                .filter(|t| t.path.ends_with("album.APE"))
                .map(|t| t.start_ms)
                .collect::<Vec<_>>(),
            [0, 60000]
        );
        c.add("MUSIC/03.flac", "");
        assert_eq!(c.scan().len(), 6);
    }
    #[test]
    fn excludes_card_trash_and_honors_nested_opt_in() {
        let c = Card::new("ignore");
        for name in [
            "$RECYCLE.BIN/trash.wav",
            "System Volume Information/temp.mp3",
            ".Trashes/x.mp3",
            "._song.flac",
            ".hidden/secret.wav",
            "Data/.database.ignore",
            "Data/01.wav",
            "Data/CD1/02.flac",
            "Data/CD2/Database.Unignore",
            "Data/CD2/03.wav",
        ] {
            c.add(name, "")
        }
        c.add(
            "alias.cue",
            "FILE \"Data/01.wav\" WAVE\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        );
        std::os::unix::fs::symlink(&c.0, c.0.join("loop")).unwrap();
        let songs = c.scan();
        assert_eq!(songs.len(), 1);
        assert!(songs[0].path.ends_with("CD2/03.wav"));
    }
    #[test]
    fn expands_music_cache_without_shifting_resume_and_live_queue() {
        let text=format!("#r3lib {LEGACY_MUSIC_ROOT}\n{LEGACY_MUSIC_ROOT}/01.ape\t一\tA\t0\t43000\n{LEGACY_MUSIC_ROOT}/01.ape\t二\tA\t43000\t0\n{LEGACY_MUSIC_ROOT}/02.wav\n");
        assert!(parse_cached("/other", &text, Instant::now()).is_empty());
        let old = parse_cached(MUSIC_ROOT, &text, Instant::now());
        assert_eq!(old.len(), 3);
        let mut new = old.clone();
        new.insert(0, Track::from_path(&format!("{MOUNT_POINT}/A/song.mp3")));
        let mut state = "v1\ncur=1\nsel=1\npos=67\nqidx=1,2,0\n".to_string();
        remap_snapshot(&mut state, &old, &new);
        assert_eq!(state, "v1\ncur=2\nsel=2\npos=67\nqidx=2,3,1\n");
        let mut h = Shell::new();
        h.set_tracks(old);
        h.preview_playback(1, 24000, 99000, 1000);
        h.sel = 1;
        h.queue = vec![1, 2, 0];
        h.publish_scan(new);
        assert_eq!(h.playback.track_index(), Some(2));
        assert_eq!(h.playback.pos, 24000);
        assert_eq!(h.sel, 2);
        assert_eq!(h.queue, vec![2, 3, 1]);
    }
}
