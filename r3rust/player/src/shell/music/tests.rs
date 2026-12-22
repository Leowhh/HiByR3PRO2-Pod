use super::*;
use crate::media::{Command, PlaybackApi, SharedState};
use crate::shell::{Jacks, Route};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

fn system() -> Shell {
    let mut h = Shell::new();
    h.device.jacks = Jacks::Phones;
    let mut a = Track::from_cue("/disc.flac", "江南", "林俊杰", 0, 61546);
    let mut b = Track::from_cue("/disc.flac", "灯塔", "林俊杰", 61546, 180000);
    a.number = 2;
    b.number = 1;
    a.album = "甲".into();
    b.album = "甲".into();
    h.set_tracks(vec![a, b, Track::from_path("/other.wav")]);
    h
}

#[test]
fn independent_views_share_only_complete_groups_and_release_on_last_drop() {
    let mut h = system();
    let mut first = GroupView::default();
    let mut second = GroupView::default();
    let a = first.albums(&h.music()).unwrap();
    assert_eq!(a[0].count, 2);
    assert_eq!(h.music().album_tracks(&a[0].key), [1, 0]);
    assert_eq!(a.as_ptr(), second.albums(&h.music()).unwrap().as_ptr());
    let artists = second.artists(&h.music()).unwrap();
    assert_eq!(h.music().artist_tracks(&artists[0].key), [0, 1]);
    drop(first);
    assert!(h.catalog.cached(Tab::Albums).is_none());
    drop(second);
    assert!(h.catalog.cached(Tab::Artists).is_none());
    h.set_tracks(
        (0..500)
            .map(|i| Track::from_path(&format!("/{i}.wav")))
            .collect(),
    );
    let mut view = GroupView::default();
    assert!(view.albums(&h.music()).is_none());
    assert!(h.catalog.cached(Tab::Albums).is_none());
    h.set_tracks(vec![Track::from_path("/new.wav")]);
    assert_eq!(view.albums(&h.music()).unwrap()[0].sample, "/new.wav");
    assert!(!h.resident(Route::Library));
}

#[test]
fn controller_can_start_and_seek_cue_without_opening_either_app() {
    #[derive(Default)]
    struct Recorder(Mutex<Vec<Command>>);
    impl PlaybackApi for Recorder {
        fn submit(&self, cmd: Command) {
            self.0.lock().unwrap().push(cmd)
        }
    }
    let mut h = system();
    let rec = Arc::new(Recorder::default());
    h.attach_playback(rec.clone(), Arc::new(SharedState::new()));
    let id = h.music().song(1).unwrap();
    assert!(!h.music_mut().play(id, vec![0, 99]));
    assert!(h.music().queue().is_empty());
    assert!(h.music_mut().play(id, vec![1, 0]));
    assert_eq!(h.music().current(), Some(id));
    h.playback.rate = 1000;
    h.playback.total = 110000;
    h.music_mut().seek(7);
    assert!(rec
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|c| matches!(c, Command::Seek(s) if s.ms==68546)));
    let next = h.music().song(2).unwrap();
    assert!(h.music_mut().enqueue(next, true));
    assert_eq!(h.music().queue(), [1, 2, 0]);
    assert!(!h.resident(Route::Library) && !h.resident(Route::NowPlaying));
    assert_eq!(h.route, Route::Home);
    assert_eq!(h.music().playback().pos, 7000);
}

#[test]
fn arc_tracks_and_cue_collections_survive_browser_retirement_but_reject_stale_ids() {
    let mut h = system();
    let a = h.music().song(0).unwrap();
    let b = h.music().song(1).unwrap();
    assert_eq!(h.music().tracks().as_ptr(), h.tracks.as_ptr());
    assert!(h.music_mut().toggle_favorite(b));
    assert_eq!(h.music().favorites().collect::<Vec<_>>(), [b]);
    let list = h.music_mut().create_playlist(" 旅行 ").unwrap();
    assert!(h.music_mut().create_playlist("旅行").is_none());
    assert!(h.music_mut().append(list, &[b, a, b]));
    assert_eq!(h.music().playlist_tracks(list).unwrap(), [1, 0]);
    h.with_app(Route::Library, |_, _| {});
    h.retire_app(Route::Library);
    assert_eq!(h.music().favorite(a), Some(false));
    assert_eq!(h.music().favorite(b), Some(true));
    h.set_tracks(vec![Track::from_path("/new.wav")]);
    assert!(!h.music_mut().toggle_favorite(b));
    assert!(!h.music_mut().play(a, vec![]));
    assert!(!h.music_mut().append(list, &[a]));
    assert_eq!(h.music().playlists()[list].entries.len(), 2);
    assert!(h.music().playlist_tracks(list).unwrap().is_empty());
}

#[test]
fn two_art_clients_and_library_share_one_job_and_drop_old_replies() {
    let mut h = system();
    assert!(h.covers.live().is_none());
    let a = h.music().song(0).unwrap();
    let b = h.music().song(1).unwrap();
    let mut x = h.music_mut().artwork();
    let mut y = h.music_mut().artwork();
    assert!(Rc::ptr_eq(&x.0, &y.0));
    let (req, jobs) = crate::ui_sync::channel(6);
    let (results, rx) = crate::ui_sync::channel(6);
    {
        let mut cache = x.0.borrow_mut();
        cache.art_req = req;
        cache.art_rx = rx;
        cache.art_requests_enabled = true;
    }
    assert!(matches!(
        x.get(&h.music(), a, CoverSize::Row),
        Cover::Pending
    ));
    assert!(matches!(
        y.get(&h.music(), b, CoverSize::Row),
        Cover::Pending
    ));
    let (epoch, k, path, size) = jobs.try_recv().unwrap().request;
    assert!(jobs.try_recv().is_err());
    results
        .send((epoch, k, path, Some(vec![77; size * size])))
        .unwrap();
    assert!(y.poll());
    let ptr = match x.get(&h.music(), a, CoverSize::Row) {
        Cover::Ready(px) => px.as_ptr(),
        _ => panic!(),
    };
    assert!(matches!(y.get(&h.music(),b,CoverSize::Row),Cover::Ready(px) if px.as_ptr()==ptr));
    h.with_app(Route::Library, |_, _| {});
    assert!(Rc::ptr_eq(&x.0, &h.covers.live().unwrap()));
    h.retire_app(Route::Library);
    h.collect_retired();
    assert!(matches!(
        x.get(&h.music(), a, CoverSize::Sleeve),
        Cover::Pending
    ));
    let (epoch, k, path, size) = jobs.try_recv().unwrap().request;
    assert_eq!(size, 208);
    h.set_tracks(vec![Track::from_path("/disc.flac")]);
    results
        .send((epoch, k, path, Some(vec![23; size * size])))
        .unwrap();
    assert!(y.poll());
    assert!(matches!(y.get(&h.music(), a, CoverSize::Row), Cover::Stale));
    assert!(y.0.borrow().art.is_empty());
    drop(x);
    drop(y);
    assert!(h.covers.live().is_none());
}

#[test]
fn full_art_and_waveform_borrow_existing_playback_pixels() {
    let mut h = system();
    h.preview_playback(1, 10, 60, 1);
    h.waveform = Some([8; crate::media::BINS]);
    h.set_cover("/disc.flac".into(), vec![3; 336 * 336], (0, 1));
    let id = h.music().current().unwrap();
    let mut cache = h.music_mut().artwork();
    assert!(
        matches!(cache.get(&h.music(),id,CoverSize::Full),Cover::Playing(px) if px.as_ptr()==h.music().playing_cover().unwrap().as_ptr())
    );
    assert_eq!(cache.0.borrow().art_inflight, 0);
    assert_eq!(
        h.music().waveform().unwrap().as_ptr(),
        h.waveform.as_ref().unwrap().as_ptr()
    );
}

#[test]
fn only_latest_search_can_publish_and_rescan_invalidates_it() {
    let mut h = system();
    let mut search = SongSearch::new();
    // Titles use full spelling; artists support initials and nine-key search.
    for (query, expected) in [("JIANG", 1), ("ljj", 2), ("555", 2)] {
        search.request(&h.music(), "notfound");
        search.request(&h.music(), query);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(rows) = search.poll(&h.music()) {
                let rows = rows.unwrap();
                assert_eq!(rows.len(), expected, "query {query}");
                assert!(rows.contains(&0));
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    search.request(&h.music(), "灯塔");
    h.set_tracks(Vec::new());
    assert_eq!(
        search.poll(&h.music()),
        Some(Err(SearchError::LibraryChanged))
    );
    assert!(!h.resident(Route::Library));
}

#[test]
fn validated_eq_reuses_the_system_action_path() {
    let mut h = system();
    let before = h.music().equalizer();
    assert!(!h.music_mut().set_equalizer(Equalizer {
        preamp: usize::MAX,
        ..before
    }));
    assert_eq!(h.music().equalizer(), before);
    let wanted = Equalizer {
        enabled: true,
        gains: [-2, 1, 0, 1, -2],
        preamp: 1,
    };
    assert!(h.music_mut().set_equalizer(wanted));
    assert_eq!(h.music().equalizer(), wanted);
    assert!(h
        .actions()
        .iter()
        .any(|a| matches!(a, super::super::Action::Eq { on: true, .. })));
}
