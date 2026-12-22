use super::*;
use crate::metadata;
use std::fs;

#[test]
fn update_budget_survives_personal_db_growth() {
    assert_eq!(page_limit(12 * MIB, 10 * MIB, 0), None);
    assert_eq!(page_limit(14 * MIB, 13 * MIB, MIB), None);
    assert_eq!(
        page_limit(15 * MIB, 11 * MIB, MIB),
        Some((3 * MIB + MIB / 2) / PAGE)
    );
    assert_eq!(page_limit(28 * MIB, 10 * MIB, 0), Some(3 * MIB / PAGE));
}

#[test]
fn persistent_groups_cue_identity_invalidation_and_recovery() {
    let dir = std::env::temp_dir().join(format!("lyra-db-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = catalog::file(&dir);
    let card = Card::fixture(&dir, true);
    let mut tracks = vec![
        Track::from_cue("/unmounted/a.flac", "1", "artist", 0, 123),
        Track::from_cue("/unmounted/a.flac", "2", "artist", 123, 0),
        Track::from_path("/unmounted/b.opus"),
        Track::from_path("/unmounted/c"),
    ];
    let build = |tracks: &[Track], fresh| {
        let index = Arc::new(Index::default());
        assert!(songs::prepare(
            &Arc::downgrade(&index),
            tracks,
            Some(&card),
            fresh
        ));
        assert!(index.search.get().is_some());
        index.facets.get().unwrap().clone()
    };
    let supplied = || {
        let mut map = Fresh::new();
        for (n, year) in [(0, "1990"), (2, "2000"), (3, "")] {
            let t = metadata::Tags {
                genre: "Jazz".into(),
                year: year.into(),
                composer: "陈".into(),
                bits: 24,
                rate: 96000,
                ..Default::default()
            };
            map.tags.insert(metadata::hash(&tracks[n].path), (1, t));
            map.dirty = true;
        }
        map
    };
    let probe = Arc::new(Index::default());
    assert!(!songs::restore(&Arc::downgrade(&probe), &tracks, &card));
    assert!(!path.exists() && probe.facets.get().is_none() && probe.search.get().is_none());
    let first = build(&tracks, supplied());
    let cold = Arc::new(Index::default());
    assert!(songs::restore(&Arc::downgrade(&cold), &tracks, &card));
    assert!(songs::prepare(
        &Arc::downgrade(&cold),
        &tracks,
        Some(&card),
        Fresh::new()
    ));
    assert_eq!(*cold.facets.get().unwrap(), first);
    assert_eq!(first[0], [("Jazz".into(), vec![0, 1, 2, 3])]);
    assert_eq!(
        first[1],
        [
            ("2000".into(), vec![2]),
            ("1990".into(), vec![0, 1]),
            ("未标注".into(), vec![3])
        ]
    );
    assert_eq!(first[2][0].0, "陈");
    assert_eq!(first[3][0].1.len(), 4);
    assert_eq!(first[4][0], ("FLAC".into(), vec![0, 1]));
    assert_eq!(first[4][2].0, "未知格式");
    assert_eq!(first, build(&tracks, Fresh::new()));
    let writable = || Connection::open(catalog::read(&card).unwrap().path().unwrap()).unwrap();
    let db = writable();
    assert_eq!(
        db.query_row("SELECT cue FROM songs WHERE cue>0", [], |r| r
            .get::<_, i32>(0))
            .unwrap(),
        123
    );
    db.execute("UPDATE songs SET genre='bad' WHERE cue=123", [])
        .unwrap();
    drop(db);
    assert_eq!(build(&tracks, Fresh::new())[0][0].0, "未标注");
    assert_eq!(first, build(&tracks, supplied()));
    let db = writable();
    db.execute("UPDATE metadata SET filter=zeroblob(length(filter))", [])
        .unwrap();
    drop(db);
    assert_ne!(first, build(&tracks, Fresh::new()));
    assert_eq!(first, build(&tracks, supplied()));
    tracks[1].start_ms += 1;
    assert_ne!(first, build(&tracks, Fresh::new()));
    let db = writable();
    db.pragma_update(None, "user_version", VERSION + 1).unwrap();
    // The older copy remains readable. Never recycle the future version.
    assert!(catalog::read(&card).is_ok());
    assert!(catalog::publish(&card, || true, |_| Ok(())).is_err());
    assert!(open(&path, true).is_err());
    assert!(open(&path, false).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        VERSION + 1
    );
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn abandoned_revision_does_not_publish_or_create_a_database() {
    assert!(!songs::prepare(&Weak::new(), &[], None, Fresh::new()));
}

#[test]
fn compact_cache_keeps_original_track_fields() {
    use crate::services::library::{parse_cached, MUSIC_ROOT};
    for file in ["/a/b.c.Flac", "/a/d/x", "/a/.hidden", "/a.1/收藏.mP3"] {
        let row = format!("#r3lib {MUSIC_ROOT}\n{file}\t 歌名 \t A \t67\t1000\tx\tb\t12\t1\t160\n");
        let parsed = parse_cached(MUSIC_ROOT, &row, std::time::Instant::now());
        let mut expected = Track::from_cue(file, " 歌名 ", " A ", 67, 1000);
        expected.album = "x".into();
        expected.album_artist = "b".into();
        expected.number = 12;
        expected.disc = 1;
        expected.seconds = 160;
        assert!(parsed == [expected]);
    }
}

#[test]
fn card_read_only_foreign_files_and_removal_leave_snapshots_untouched() {
    use std::os::unix::fs::{symlink, MetadataExt};
    let dir = std::env::temp_dir().join(format!("lyra-card-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = catalog::file(&dir);
    let card = Card::fixture(&dir, true);
    let ro = Card::fixture(&dir, false);
    assert!(catalog::publish(&ro, || true, |_| Ok(())).is_err());
    assert!(!path.parent().unwrap().exists());
    let index = Arc::new(Index::default());
    let owner = Arc::downgrade(&index);
    let tracks = [Track::from_path("/test.flac")];
    let supplied = || Fresh {
        tags: metadata::Cache::from([(
            metadata::hash(&tracks[0].path),
            (1, metadata::Tags::default()),
        )]),
        dirty: true,
    };
    assert!(songs::prepare(&owner, &tracks, Some(&ro), supplied()));
    assert!(index.facets.get().is_some() && !path.exists());
    let live = Arc::new(Index::default());
    assert!(songs::prepare(
        &Arc::downgrade(&live),
        &tracks,
        Some(&card),
        supplied()
    ));
    let original = fs::read(&path).unwrap();
    let cold = Arc::new(Index::default());
    assert!(songs::restore(&Arc::downgrade(&cold), &tracks, &ro));
    assert!(cold.search.get().is_some());
    let other = path.with_file_name("other.txt");
    fs::write(&other, b"unrelated").unwrap();
    let allocated = (fs::metadata(path.parent().unwrap()).unwrap().blocks()
        + fs::metadata(&path).unwrap().blocks())
        * 512;
    assert_eq!(catalog::allocated(&card), allocated);
    let cancelled = std::cell::Cell::new(false);
    assert!(catalog::publish(
        &card,
        || !cancelled.get(),
        |_| {
            cancelled.set(true);
            Ok(())
        }
    )
    .is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!path.with_file_name("catalog.new").exists());
    let moved = dir.with_extension("removed");
    assert!(catalog::publish(
        &card,
        || true,
        |_| {
            fs::rename(&dir, &moved).unwrap();
            fs::create_dir(&dir).unwrap();
            Ok(())
        }
    )
    .is_err());
    assert_eq!(fs::read(catalog::file(&moved)).unwrap(), original);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir(&dir).unwrap();
    fs::rename(&moved, &dir).unwrap();
    fs::remove_file(&path).unwrap();
    symlink(&other, &path).unwrap();
    assert!(catalog::publish(&card, || true, |_| Ok(())).is_err());
    assert_eq!(fs::read(&other).unwrap(), b"unrelated");
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"foreign").unwrap();
    assert!(catalog::publish(&card, || true, |_| Ok(())).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"foreign");
    fs::remove_dir_all(dir).unwrap();
}

fn scan_fixture(
    card: &Card,
    root: &Path,
    folders: Vec<std::path::PathBuf>,
    full: bool,
    prior: &[Track],
) -> (Vec<Track>, usize, Arc<Facets>) {
    use crate::{
        services::library::{merge_scoped, scan_indexed},
        shell::selection::Scan,
    };
    let mut fresh = Fresh::default();
    let job = Scan {
        folders,
        full,
        ..Scan::default()
    };
    let (mut tracks, success) =
        scan_indexed(root.to_str().unwrap(), &job, &mut fresh, false, Some(card));
    assert!(success);
    merge_scoped(root, &job, &mut tracks, prior);
    let index = Arc::new(Index::default());
    assert!(songs::prepare(
        &Arc::downgrade(&index),
        &tracks,
        Some(card),
        fresh
    ));
    let groups = index.facets.get().unwrap().clone();
    assert_eq!(
        index.search.get().unwrap().encode(),
        crate::services::library::group::Prepared::build(&tracks, || true)
            .unwrap()
            .encode()
    );
    (tracks, job.refreshed.load(Ordering::Relaxed), groups)
}

#[test]
fn real_stamps_delta_remove_scope_cue_and_card_swap() {
    let root = std::env::temp_dir().join(format!("lyra-incremental-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("album")).unwrap();
    let card = Card::fixture(&root, true);
    let scan = || scan_fixture(&card, &root, vec![], false, &[]);
    let main = root.join("album/one.wav");
    let sheet = root.join("album/disc.cue");
    fs::write(&main, b"wav").unwrap();
    let (first, reads, _) = scan();
    assert_eq!((first.len(), reads), (1, 1));
    let base = catalog::file(&root);
    let before = fs::read(&base).unwrap();
    assert_eq!(scan().1, 0);
    assert_eq!(fs::read(&base).unwrap(), before);
    assert!(!base.with_file_name("catalog-b.sqlite3").exists());
    let added = root.join("0.wav");
    fs::write(&added, b"a").unwrap();
    let (second, reads, _) = scan();
    assert_eq!((second.len(), reads), (2, 1));
    assert_eq!(fs::read(&base).unwrap(), before);
    fs::write(&added, b"bb").unwrap();
    assert_eq!(scan().1, 1);
    assert_eq!(scan().1, 0);
    fs::write(&sheet,b"FILE \"one.wav\" WAVE\n TRACK 01 AUDIO\n TITLE \"A\"\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n TITLE \"B\"\n INDEX 01 00:01:00\n").unwrap();
    let (cues, reads, _) = scan();
    assert_eq!((cues.len(), reads), (3, 0));
    assert_eq!(cues[2].start_ms, 1000);
    fs::remove_file(&added).unwrap();
    let (part, reads, _) = scan_fixture(&card, &root, vec!["album".into()], true, &cues);
    assert_eq!((part.len(), reads), (3, 1));
    assert_eq!(part[0].path, cues[0].path);
    let (removed, reads, _) = scan();
    assert_eq!((removed.len(), reads), (2, 0));
    assert_eq!(
        catalog::read(&card)
            .unwrap()
            .query_row("SELECT count(*) FROM songs", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        2
    );
    let mut other = card.clone();
    other.cid = Some(2);
    other.writable = false;
    assert_eq!(scan_fixture(&other, &root, vec![], false, &[]).1, 1);
    assert_eq!(scan().1, 0);
    fs::remove_file(&main).unwrap();
    let (last, reads, _) = scan();
    assert!(last.is_empty() && reads == 0);
    assert_eq!(
        catalog::read(&card)
            .unwrap()
            .query_row("SELECT count(*) FROM songs", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        0
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn staged_crash_never_publishes_partial_changes() {
    // The child exits without unwinding while a transaction is live.
    let root = std::env::temp_dir().join(format!("lyra-power-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let card = Card::fixture(&root, true);
    let audio = root.join("a.wav");
    fs::write(&audio, b"a").unwrap();
    scan_fixture(&card, &root, vec![], false, &[]);
    fs::write(&audio, b"bb").unwrap();
    scan_fixture(&card, &root, vec![], false, &[]);
    let active = catalog::file(&root).with_file_name("catalog-b.sqlite3");
    let saved = fs::read(&active).unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "services::library::database::tests::interrupt_staging_child",
        ])
        .current_dir(&root)
        .env("LYRA_CRASH_TEST_CHILD", "1")
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(71));
    assert_eq!(fs::read(&active).unwrap(), saved);
    assert!(active.with_file_name("catalog.new").is_file());
    assert_eq!(scan_fixture(&card, &root, vec![], false, &[]).1, 0);
    fs::write(&audio, b"ccc").unwrap();
    assert_eq!(scan_fixture(&card, &root, vec![], false, &[]).1, 1);
    assert_eq!(scan_fixture(&card, &root, vec![], false, &[]).1, 0);
    assert_eq!(
        catalog::read(&card)
            .unwrap()
            .query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn interrupt_staging_child() {
    if std::env::var_os("LYRA_CRASH_TEST_CHILD").is_none() {
        return;
    }
    let root = std::env::current_dir().unwrap();
    assert!(
        root.parent() == Some(std::env::temp_dir().as_path())
            && root
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("lyra-power-")
    );
    let card = Card::fixture(&root, true);
    let _ = catalog::publish(
        &card,
        || true,
        |db| {
            db.execute_batch("BEGIN IMMEDIATE; DELETE FROM songs; DELETE FROM metadata;")?;
            std::process::exit(71);
        },
    );
    panic!("did not reach staged transaction");
}

#[test]
fn raw_source_crc_and_auxiliary_only_edits() {
    let root = std::env::temp_dir().join(format!("lyra-aux-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let card = Card::fixture(&root, true);
    let audio = root.join("a.wav");
    fs::write(&audio, b"a").unwrap();
    let t = Track::from_path(audio.to_str().unwrap());
    let key = metadata::hash(&t.path);
    let write = |genre: &str| {
        let tags = metadata::Tags {
            genre: genre.to_string(),
            rate: 96000,
            bits: 24,
            ..Default::default()
        };
        let fresh = Fresh {
            dirty: true,
            tags: metadata::Cache::from([(
                key,
                (metadata::stamp(&audio.metadata().unwrap()), tags),
            )]),
        };
        let index = Arc::new(Index::default());
        assert!(songs::prepare(
            &Arc::downgrade(&index),
            std::slice::from_ref(&t),
            Some(&card),
            fresh
        ));
    };
    write("A");
    write("B");
    let (_, reads, groups) = scan_fixture(&card, &root, vec![], false, &[]);
    assert_eq!((reads, groups[0][0].0.as_str()), (0, "B"));
    assert_eq!(groups[3][0].0, "24 bit · 96 kHz");
    let file = catalog::file(&root).with_file_name("catalog-b.sqlite3");
    Connection::open(file)
        .unwrap()
        .execute("UPDATE songs SET source=zeroblob(length(source))", [])
        .unwrap();
    assert_eq!(scan_fixture(&card, &root, vec![], false, &[]).1, 1);
    assert_eq!(scan_fixture(&card, &root, vec![], false, &[]).1, 0);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn truncated_stage_and_broken_newer_header_recover_previous_rows() {
    let root = std::env::temp_dir().join(format!("lyra-stage-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let card = Card::fixture(&root, true);
    let audio = root.join("test.wav");
    let scan = || scan_fixture(&card, &root, vec![], false, &[]);
    fs::write(&audio, b"a").unwrap();
    scan();
    let base = catalog::file(&root);
    let original = fs::read(&base).unwrap();
    let stage = base.with_file_name("catalog.new");
    fs::write(&stage, b"SQLite for").unwrap();
    fs::write(&audio, b"bb").unwrap();
    assert_eq!(scan().1, 1);
    assert_eq!(scan().1, 0);
    assert_eq!(fs::read(&stage).unwrap(), b"SQLite for");
    assert_eq!(fs::read(&base).unwrap(), original);
    let second = base.with_file_name("catalog-b.sqlite3");
    fs::write(&second, b"truncated").unwrap();
    assert_eq!(
        catalog::read(&card)
            .unwrap()
            .query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(scan().1, 1);
    assert_eq!(fs::read(&second).unwrap(), b"truncated");
    assert_eq!(fs::read(&base).unwrap(), original);
    fs::remove_dir_all(root).unwrap();
}
