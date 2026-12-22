use super::*;
use crate::{
    services::{collection::Collection, library, preferences::Preferences},
    shell::Shell,
};
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let parent = std::env::temp_dir().join(format!(
            "lyra-storage-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&parent).unwrap();
        fs::create_dir(parent.join("r3dev")).unwrap();
        Self(parent)
    }
    fn legacy(&self, path: &str) -> PathBuf {
        self.0.join("r3dev").join(name(path))
    }
    fn root(&self) -> PathBuf {
        self.0.join("lyra")
    }
    fn open(&self) {
        prepare(&self.0).unwrap()
    }
    fn active(&self, path: &str) -> PathBuf {
        self.root().join(relative(path))
    }
    fn load(&self, path: &str) -> String {
        let data = fs::read_to_string(self.active(path)).unwrap();
        decode(path, &data).unwrap().into()
    }
    fn write(&self, path: &str, text: &str) {
        commit(&self.root(), path, text).unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn first_import_is_exact_and_does_not_replay_after_a_new_save() {
    let s = Sandbox::new();
    let sample = [
        (PREFS, "prefs1\nbrightness=33\nunknown=777\n"),
        (
            LISTS,
            "lists1\nL\t专辑\nT\t567\t/t/a.flac\nR\t4\t567\t/t/a.flac\n",
        ),
        (LIKES_PATH, "567\t/t/a.flac\n"),
        (LYRIC_OFFSETS, "lyrics1\n-3\t567\t/t/a.flac\n"),
        (STATE_PATH, "v1\ncur=1\npos=99\nqidx=1,0\n"),
        (BACKUP, "prefs1\n\0lists1\n\0\0lyrics1\n"),
        (LIBRARY, "#r3lib /t\n/t/a.flac\n/t/b.flac\n"),
        (TAGS, "tag-cache"),
    ];
    for (p, v) in sample {
        fs::write(s.legacy(p), v).unwrap();
    }
    fs::write(s.0.join("user.json"), "stock").unwrap();
    fs::write(s.legacy("heartbeat"), "external").unwrap();
    s.open();
    for (p, v) in sample {
        if protected(p) {
            assert_eq!(s.load(p), v);
            assert_eq!(
                fs::read(s.active(p)).unwrap(),
                fs::read(backup(&s.root(), p)).unwrap()
            );
        } else {
            assert_eq!(fs::read_to_string(s.active(p)).unwrap(), v);
        }
        assert_eq!(fs::read_to_string(s.legacy(p)).unwrap(), v);
    }
    let mut library = Collection::decode(&s.load(LISTS)).unwrap();
    assert_eq!(library.lists[0].entries[0].1, 567);
    assert!(library.load_offsets(&s.load(LYRIC_OFFSETS)));
    assert_eq!(library.lyric_steps.values().next(), Some(&-3));
    s.write(LIKES_PATH, "");
    s.write(PREFS, "prefs1\nbrightness=81\n");
    s.open();
    assert_eq!(s.load(LIKES_PATH), "");
    assert_eq!(s.load(PREFS), "prefs1\nbrightness=81\n");
    assert_eq!(fs::read_to_string(s.0.join("user.json")).unwrap(), "stock");
    assert!(!s.root().join("heartbeat").exists());
    assert_eq!(
        fs::read_to_string(s.legacy("heartbeat")).unwrap(),
        "external"
    );
}

#[test]
fn interrupted_import_retries_without_publishing_stale_or_partial_data() {
    let s = Sandbox::new();
    fs::write(s.legacy(PREFS), "prefs1\nboot=44\n").unwrap();
    fs::write(s.legacy(LISTS), "lists1\nT\t0\tnofile\n").unwrap();
    assert!(prepare(&s.0).is_err());
    assert!(!s.root().exists());
    fs::remove_file(s.legacy(PREFS)).unwrap();
    fs::write(s.legacy(LISTS), "lists1\nL\t空歌单\n").unwrap();
    s.open();
    assert!(!s.active(PREFS).exists());
    assert!(!backup(&s.root(), PREFS).exists());
    assert_eq!(s.load(LISTS), "lists1\nL\t空歌单\n");
}

#[test]
fn damage_restores_last_valid_version_without_touching_manual_exports() {
    let s = Sandbox::new();
    s.open();
    s.write(BACKUP, "manual\0export");
    let mut names = std::collections::HashSet::new();
    for &p in PROTECTED {
        assert!(names.insert(name(p)));
        if p == BACKUP {
            continue;
        }
        s.write(p, "one");
        s.write(p, "two");
        s.write(p, "three");
        fs::write(s.active(p), encode(p, "three").replace("three", "fouur")).unwrap();
        assert!(commit(&s.root(), p, "must not replace backup").is_err());
        s.open();
        assert_eq!(s.load(p), "two");
        fs::remove_file(s.active(p)).unwrap();
        s.open();
        assert_eq!(s.load(p), "two");
        assert_eq!(s.load(BACKUP), "manual\0export");
    }
}

#[test]
fn missing_backup_is_rebuilt_and_double_corruption_preserves_both_files() {
    let s = Sandbox::new();
    s.open();
    s.write(PREFS, "prefs1\nfilter=2\n");
    let bak = backup(&s.root(), PREFS);
    fs::remove_file(&bak).unwrap();
    s.open();
    assert_eq!(fs::read(&bak).unwrap(), fs::read(s.active(PREFS)).unwrap());
    fs::write(&bak, "bad1").unwrap();
    fs::write(s.active(PREFS), "bad2").unwrap();
    assert!(prepare(&s.0).is_err());
    assert_eq!(fs::read(&bak).unwrap(), b"bad1");
    assert_eq!(fs::read(s.active(PREFS)).unwrap(), b"bad2");
}

#[test]
fn future_or_unmarked_directory_is_never_downgraded() {
    let s = Sandbox::new();
    fs::write(s.legacy(PREFS), "prefs1\n").unwrap();
    fs::create_dir(s.root()).unwrap();
    assert!(prepare(&s.0).is_err());
    fs::write(s.root().join("schema-version"), "3\n").unwrap();
    assert!(prepare(&s.0).is_err());
    assert!(!s.active(PREFS).exists());
    assert_eq!(fs::read(s.root().join("schema-version")).unwrap(), b"3\n");
}

#[test]
fn refuse_redirects_and_never_follow_stale_scratch_links() {
    let s = Sandbox::new();
    let other = s.0.join("user.json");
    fs::write(&other, "stock").unwrap();
    symlink(&other, s.legacy(PREFS)).unwrap();
    assert!(prepare(&s.0).is_err());
    fs::remove_file(s.legacy(PREFS)).unwrap();
    s.open();
    let temp = temp(&s.active(PREFS)).unwrap();
    fs::hard_link(&other, &temp).unwrap();
    s.write(PREFS, "prefs1\n");
    assert_eq!(fs::read(&other).unwrap(), b"stock");
    fs::remove_file(s.active(PREFS)).unwrap();
    symlink(&other, s.active(PREFS)).unwrap();
    assert!(prepare(&s.0).is_err());
    assert_eq!(fs::read(&other).unwrap(), b"stock");
}

#[test]
fn interruption_after_link_rotation_is_retryable() {
    let s = Sandbox::new();
    s.open();
    s.write(STATE_PATH, "v1\ncur=1\npos=23\n");
    let prev = backup(&s.root(), STATE_PATH);
    fs::remove_file(&prev).unwrap();
    fs::hard_link(s.active(STATE_PATH), &prev).unwrap();
    let tmp = temp(&prev).unwrap();
    fs::hard_link(s.active(STATE_PATH), &tmp).unwrap();
    s.open();
    s.write(STATE_PATH, "v1\ncur=1\npos=28\n");
    assert!(!tmp.exists());
    assert_eq!(s.load(STATE_PATH), "v1\ncur=1\npos=28\n");
    assert_eq!(
        decode(STATE_PATH, &fs::read_to_string(prev).unwrap()).unwrap(),
        "v1\ncur=1\npos=23\n"
    );
}

// Optional local acceptance check. Only copy the allowlist into a disposable
// sandbox. No paths, names, or raw settings from the fixture enter test output.
#[test]
#[ignore = "needs a private r3dev backup in LYRA_USER_FIXTURE"]
fn device_fixture() {
    let Ok(source) = std::env::var("LYRA_USER_FIXTURE") else {
        return;
    };
    let s = Sandbox::new();
    for &path in PROTECTED.iter().chain([&LIBRARY, &TAGS]) {
        let src = Path::new(&source).join("r3dev").join(name(path));
        if src.is_file() {
            fs::copy(src, s.legacy(path)).unwrap();
        }
    }
    s.open();
    s.open();
    for &path in PROTECTED.iter().chain([&LIBRARY, &TAGS]) {
        if !s.legacy(path).exists() {
            continue;
        }
        let text = if protected(path) {
            s.load(path)
        } else {
            fs::read_to_string(s.active(path)).unwrap()
        };
        assert!(text.as_bytes() == fs::read(s.legacy(path)).unwrap());
    }
    let mut host = Shell::new();
    host.prefs = Preferences::decode(&s.load(PREFS)).unwrap();
    host.collection = Collection::decode(&s.load(LISTS)).unwrap();
    host.restore_favorites(&s.load(LIKES_PATH));
    assert!(host.restore_grid(&s.load(GRID_CONF)));
    let state = s.load(STATE_PATH);
    host.apply_saved_prefs(&state);
    let tracks = library::parse_cached(
        library::MUSIC_ROOT,
        &fs::read_to_string(s.active(LIBRARY)).unwrap(),
        std::time::Instant::now(),
    );
    assert!(!tracks.is_empty());
    host.set_tracks(tracks);
    host.apply_saved(&state);
    let get = |k: &str| state.lines().find_map(|l| l.strip_prefix(k)).unwrap();
    assert_eq!(host.sel, get("cur=").parse::<usize>().unwrap());
    assert_eq!(
        host.playback.pos / host.playback.rate + host.tracks[host.sel].start_ms / 1000,
        get("pos=").parse::<u32>().unwrap()
    );
    if let Some(row) = state.lines().find_map(|l| l.strip_prefix("qidx=")) {
        assert!(host
            .queue
            .iter()
            .copied()
            .eq(row.split(',').map(|v| v.parse::<usize>().unwrap())));
    }
    eprintln!(
        "verified tracks={} queue={} playlists={} favorites={} pos={}",
        host.tracks.len(),
        host.queue.len(),
        host.music().playlists().len(),
        host.music().favorites().count(),
        get("pos=")
    );
}
