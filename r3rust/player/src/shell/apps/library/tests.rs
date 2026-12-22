use super::*;
use crate::shell::Track;
use std::time::{Duration, Instant};

#[test]
fn search_warmup_is_one_bounded_pass_over_fixed_ui_text() {
    let mut labels = SearchLabels::default();
    let queued: Vec<_> = labels.by_ref().take(129).collect();
    assert!(queued.len() <= 128 && labels.next().is_none() && labels.next().is_none());
    for (line, size) in [(SEARCH_TITLE, 22), (SEARCH_HINT, 24),
                         ("abcdefghijklmnopqrstuvwxyz", 22), ("删除空格", 19)] {
        assert!(line.chars().all(|ch| queued.contains(&(ch, size))));
    }
}

fn fixture(n: usize) -> Shell {
    let mut sh = Shell::new();
    sh.route = Route::Library;
    sh.lock = 0;
    sh.gesture_window = true;
    sh.tracks = Arc::new((0..n).map(|i| {let mut t=Track::from_path(&format!("/music/album{}/artist - Song{i}.flac",i/2));t.album=format!("album{}",i/2).into();t.number=(i%2+1)as u16;t}).collect());
    sh.tracks_revision = 1;
    sh
}

fn wait_until(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn closing_library_retires_workers_and_reopen_uses_current_host_state() {
    let mut host = fixture(512);
    let tracks = Arc::downgrade(&host.tracks);
    let mut old = LibraryApp::new();
    old.search_async = true;
    old.query = "song12".into();
    old.sync(&host);
    old.browse.tags.start(&host, 0);
    for track in host.tracks.iter().take(ART_INFLIGHT) {
        old.request_art(&track.path, &track.path, ROW_THUMB);
    }
    let search = Arc::downgrade(&old.search.search_cancel);
    drop(old);

    host.tracks = Arc::new(vec![Track::from_path("/fresh/track.flac")]);
    host.tracks_revision += 1;
    host.lib_sort = 2;
    host.search_hist = vec!["new".into()];
    let mut reopened = LibraryApp::new();
    reopened.sync(&host);
    wait_until(|| search.upgrade().is_none() && tracks.upgrade().is_none());
    assert!(!reopened.poll_assets());
    assert!(reopened.query.is_empty() && reopened.tab == Tab::Songs);
    assert_eq!(reopened.songs, [0]);
    assert_eq!(reopened.sort, host.lib_sort);
    assert_eq!(reopened.hist, host.search_hist);
    assert!(reopened.covers.borrow().art.is_empty() && reopened.browse.tags.data.is_none());

    // An idle search parked without any asynchronous requests must exit too.
    let idle = Arc::downgrade(&reopened.search.search_cancel);
    drop(reopened);
    wait_until(|| idle.upgrade().is_none());
}

#[test]
fn thumbnail_worker_exits_when_idle_or_when_results_are_abandoned() {
    let (requests, results) = thumbnail_worker(1);
    drop(requests);
    wait_until(|| matches!(results.try_recv(), Err(crate::ui_sync::TryRecvError::Disconnected)));

    // Fill the single result slot and leave a second reply without a reader.
    // A closing owner never needs to drain replies or join the worker.
    let (requests, results) = thumbnail_worker(1);
    for epoch in 0..2 {
        wait_until(|| requests.try_send((epoch, String::new(), String::new(), 64)).is_ok());
    }
    drop(results);
    wait_until(|| requests.is_closed());
}

#[test]
fn launch_accepts_sorted_songs_without_drawing_or_waiting_for_the_worker() {
    let host = fixture(512);
    let mut font = Text::load().unwrap();
    let mut lib = LibraryApp::new();
    lib.search_async = true;
    lib.sync(&host);
    let replies = lib.search.search_slot.clone();
    let lock = replies.lock().unwrap();
    lib.prepare_launch(&host, &mut font);
    assert!(lib.search_active);
    drop(lock);
    wait_until(|| {
        lib.prepare_launch(&host, &mut font);
        !lib.search_active
    });
    assert_eq!(lib.songs.len(), host.tracks.len());
    assert!(lib.song_rows.is_empty() && lib.chrome.is_empty());
    assert!(lib.covers.borrow().art_inflight <= ART_INFLIGHT);
    let jobs = lib.covers.borrow().art_inflight;
    lib.prepare_launch(&host, &mut font);
    assert_eq!(lib.covers.borrow().art_inflight, jobs);
}

#[test]
#[ignore = "requires R3_FONT"]
fn launch_resumes_after_a_busy_worker_and_prepares_subtitles_without_a_live_frame() {
    let mut host = fixture(512);
    for (i, tr) in Arc::make_mut(&mut host.tracks).iter_mut().enumerate() {
        tr.artist = "".into();
        tr.album = "碟片".into();
        tr.title = format!("{} Song{i}", (b'A' + (i % 26) as u8) as char);
    }
    let mut lib = LibraryApp::new();
    lib.search_async = true;
    lib.sync(&host);
    let mut font = Text::load_with_worker(&std::env::var("R3_FONT").unwrap(), true).unwrap();
    // No pumping yet. Either twenty in-flight jobs or a contended try_send
    // deferred for retry will make the worker busy on the first pass.
    for ch in "abcdefghijklmnopqrst".chars() {
        if !font.prepare_launch_char(ch, 17) { break; }
    }
    wait_until(|| {
        lib.prepare_launch(&host, &mut font);
        !lib.search_active
    });
    assert_eq!(lib.launch_offset, Some(0));
    wait_until(|| {
        assert_eq!(font.pump_async(), 0);
        lib.prepare_launch(&host, &mut font);
        assert!(font.probe_counts().1 <= 20);
        lib.launch_offset.is_none() && !font.async_waiting()
    });
    for &gi in lib.songs.iter().take(4) {
        assert!(font.text_ready(&host.tracks[gi].title, SONG_SIZE));
    }
    assert!(font.text_ready("碟片", 20.) && font.text_ready("播放全部", 27.));
    assert!(font.text_ready("ABCDEFGHIJKLMNOPQRSTUVWXYZ", f32::from(lib.index_size())));
    assert!(!font.used_placeholder() && lib.song_rows.is_empty() && lib.chrome.is_empty());
    assert!(lib.row_text.iter().flatten().all(|r| r.track == usize::MAX));
}

#[test]
fn latest_search_wins_and_worker_releases_its_snapshot_on_drop() {
    let host = fixture(5015);
    let mut lib = LibraryApp::new();
    lib.search_async = true;
    for i in 1..=20 {
        lib.start_song_search(&host, format!("song{i}"));
    }
    let id = lib.songs_id.clone();
    wait_until(|| lib.poll_song_search());
    let expected = compute_song_view(&host.tracks, "song20", None, lib.sort, None).unwrap();
    assert_eq!((&lib.songs, &lib.sections), (&expected.0, &expected.1));
    assert!(!lib.search_active);
    lib.start_song_search(&host, "song".into());
    let token = lib.search.search_cancel.clone();
    let worker = Arc::downgrade(&lib.search.search_req);
    assert!(token.cancelled(ViewCancel::key(id.generation)));
    drop(lib);
    assert!(token.stopped());
    wait_until(|| worker.upgrade().is_none());
    assert_eq!(Arc::strong_count(&host.tracks), 1);
}

#[test]
fn stale_result_and_failure_cannot_consume_new_pending_generation() {
    let mut lib = LibraryApp::new();
    lib.search_active = true;
    lib.search_pending = Some(9);
    lib.songs_id.generation = 9;
    let mut old = lib.songs_id.clone();
    old.generation = 8;
    for result in [Ok(SearchResult { id: old, songs: vec![42], sections: vec![], elapsed_us: 1, order_hit: false }), Err(8)] {
        *lib.search.search_slot.lock().unwrap() = Some(result);
        assert!(!lib.poll_song_search());
        assert!(lib.search_active && lib.songs.is_empty());
        assert_eq!(lib.search_pending, Some(9));
    }
}

#[test]
fn worker_panic_unwinds_to_synchronous_fallback() {
    let host = fixture(300);
    let mut lib = LibraryApp::new();
    lib.search_async = true;
    lib.start_song_search(&host, "\0panic-worker".into());
    wait_until(|| lib.poll_song_search());
    assert!(!lib.search_active && !lib.search_async);
    lib.sync(&host);
    assert_eq!(lib.songs.len(), 300);
}

#[test]
fn groups_are_not_clickable_until_published_and_cancel_on_tab_change() {
    let host = fixture(501);
    let mut lib = LibraryApp::new();
    lib.group_build_chunked = true;
    lib.tab = Tab::Albums;
    lib.sync(&host);
    assert!(lib.group_build.is_some() && lib.hit_content(100, 240).is_none());
    lib.tab = Tab::Songs;
    lib.sync(&host);
    assert!(lib.group_build.is_none());
    lib.tab = Tab::Albums;
    for _ in 0..3 { lib.sync(&host); }
    assert_eq!(lib.album_view.len(), 251);
    assert!(lib.hit_content(100, 240).is_some());
    for (i, &index) in lib.album_view.iter().enumerate() {
        assert_eq!(lib.albums[index].sample, host.tracks[i * 2].path);
    }
}

#[test]
fn song_art_follows_the_entering_edge_and_landing_then_drops_the_old_window() {
    let host = fixture(64);
    let mut lib = LibraryApp::new();
    lib.sync(&host);
    let (req, jobs) = crate::ui_sync::channel(ART_INFLIGHT);
    let (results, rx) = crate::ui_sync::channel(ART_INFLIGHT);
    lib.covers.borrow_mut().art_req = req;
    lib.covers.borrow_mut().art_rx = rx;
    lib.covers.borrow_mut().art_requests_enabled = true;
    lib.scroll = 10 * ROW_H;
    lib.anim = Some(Release::timed(lib.scroll, 20 * ROW_H, 50, 0, 400));
    lib.request_song_art(&host);
    let sent = jobs.try_iter().collect::<Vec<_>>();
    assert_eq!(sent.len(), ART_INFLIGHT);
    let plan = lib.covers.borrow().art_priority.lock().unwrap().plan.unwrap();
    for (rank, row) in [13, 12, 11, 10, 14, 21].into_iter().enumerate() {
        let job = &sent[rank];
        assert_eq!(job.request.2, host.tracks[lib.songs[row]].path);
        assert_eq!(job.request.3, ROW_THUMB as usize);
        assert_eq!(plan.rank(job), Some(rank));
        assert_eq!(plan.hints[rank], rank >= 4);
    }
    // Reversal reorders even a full queue. Album art for a parked
    // app's widget bypasses the list, even when its hash isn't visible.
    lib.anim = Some(Release::timed(lib.scroll, 0, -50, 100, 400));
    lib.request_song_art(&host);
    let reverse = lib.covers.borrow().art_priority.lock().unwrap().plan.unwrap();
    assert_eq!(reverse.rank(&sent[3]), Some(0));
    assert_eq!(reverse.rank(&sent[4]), None);
    assert_eq!(reverse.rank(&ArtJob::from(sent[4].request.clone())), Some(0));
    assert!(jobs.try_recv().is_err());
    for job in sent {
        let (epoch, key, path, _) = job.request;
        results.send((epoch, key, path, Some(Vec::new()))).unwrap();
    }
    assert!(lib.poll_art() && lib.covers.borrow().art.is_empty());
    lib.anim = None;
    lib.scroll = 14 * ROW_H;
    lib.drawn_scroll = lib.scroll;
    lib.request_song_art(&host);
    let job = jobs.try_recv().unwrap();
    assert_eq!(job.request.2, host.tracks[lib.songs[14]].path);
    let plan = lib.covers.borrow().art_priority.lock().unwrap().plan.unwrap();
    assert!(!plan.hints[plan.rank(&job).unwrap()]);
}

#[test]
fn song_art_retries_contention_and_coalesces_repeated_cue_paths() {
    let mut host = fixture(6);
    for tr in Arc::make_mut(&mut host.tracks) {
        tr.path = "/music/album/disc.flac".into();
    }
    let mut lib = LibraryApp::new();
    lib.sync(&host);
    let (req, jobs) = crate::ui_sync::channel(ART_INFLIGHT);
    lib.covers.borrow_mut().art_req = req;
    lib.covers.borrow_mut().art_requests_enabled = true;
    let priority = lib.covers.borrow().art_priority.clone();
    let guard = priority.lock().unwrap();
    lib.request_song_art(&host);
    assert!(lib.assets_pending() && lib.covers.borrow().art_inflight == 0);
    drop(guard);
    assert!(lib.poll_art());
    lib.request_song_art(&host);
    lib.request_song_art(&host);
    assert_eq!(lib.covers.borrow().art_inflight, 1);
    assert_eq!(jobs.try_iter().count(), 1);
    let plan = priority.lock().unwrap().plan.unwrap();
    assert_eq!(plan.len, 1);
    assert!(!plan.hints[0]);
}

#[test]
fn track_change_keeps_old_work_in_budget_until_drained() {
    let mut lib = LibraryApp::new();
    let (req, jobs) = crate::ui_sync::channel(ART_INFLIGHT);
    let (results, rx) = crate::ui_sync::channel(64);
    lib.covers.borrow_mut().art_req = req;
    lib.covers.borrow_mut().art_rx = rx;
    lib.covers.borrow_mut().art_requests_enabled = true;
    for i in 0..ART_INFLIGHT {
        lib.request_art(&format!("row{i}"), "old", 40);
    }
    let old: Vec<_> = jobs.try_iter().map(|job| job.request).collect();
    assert_eq!(old.len(), ART_INFLIGHT);
    lib.on_tracks_changed(&mut fixture(8));
    lib.request_art("row0", "new", 40);
    assert!(lib.assets_pending() && jobs.try_recv().is_err());
    for (epoch,key,path,_) in old { results.send((epoch,key,path,None)).unwrap(); }
    assert!(lib.poll_art() && lib.covers.borrow().art.is_empty());
    assert_eq!(lib.covers.borrow().art_inflight, 0);
    lib.request_art("row0", "new", 40);
    assert_eq!(jobs.try_recv().unwrap().request.2, "new");
}

#[test]
fn sizes_revisions_negative_entries_and_thumb_slots_are_isolated() {
    let mut lib = LibraryApp::new();
    let (tx, rx) = crate::ui_sync::channel(64);
    lib.covers.borrow_mut().art_rx = rx;
    let row = "/music/a".to_string();
    let head = LibraryApp::sized_key(&row, HEAD_COVER);
    let grid = LibraryApp::sized_key(&row, GRID_COVER);
    assert_ne!(row, head);
    assert_ne!(head, grid);
    lib.covers.borrow_mut().art_epoch = 1;
    lib.covers.borrow_mut().art_pending.insert(art_key_hash(&row));
    tx.send((0, row.clone(), String::new(), Some(vec![123]))).unwrap();
    lib.poll_art();
    assert!(lib.covers.borrow().art_pending.contains(&art_key_hash(&row)) && lib.covers.borrow().art.is_empty());
    for i in 0..100 {
        tx.send((1, format!("failed{i}"), String::new(), None)).unwrap();
        tx.send((1, format!("ok{i}"), String::new(), Some(vec![1]))).unwrap();
        lib.poll_art();
        let size = 8 + i % 32;
        let j = lib.thumb_index(size);
        assert_eq!(lib.thumbs[j].1.len(), (size*size) as usize);
        assert_eq!(lib.thumb_index(size), j);
    }
    assert_eq!(lib.covers.borrow().art.len(), ART_CAP + NEGATIVE_CAP);
    assert_eq!(lib.thumb_slots.len(), THUMB_CAP);
    assert_eq!(lib.thumbs.len(), THUMB_CAP);
    assert!(!lib.art_contains("ok0") && !lib.art_contains("failed0"));
}

#[test]
fn scroll_tap_cancel_and_edge_direction_lock() {
    let mut sh = fixture(30);
    sh.down(12, 500, 10);
    sh.mv(13, 450, 20);
    sh.mv(212, 440, 40);
    sh.up(212, 440, 60);
    assert!(sh.surface.is_none() && sh.modal_anim.is_none());
    sh.down(12, 400, 80);
    sh.mv(50, 400, 95);
    sh.mv(160, 400, 115);
    assert!(sh.surface.is_none() && sh.detail.is_none() && sh.route == Route::Library);
    sh.cancel_touch();
    for t in (130..1100).step_by(16) { sh.tick_anims(t); }
    assert!(sh.route == Route::Library && sh.surface.is_none());
    sh.down(226, 280, 1200);
    sh.mv(300, 280, 1216);
    sh.mv(226, 280, 1226);
    sh.up(226, 280, 1236);
    assert!(sh.modal_anim.is_none());
    sh.down(226, 280, 1300);
    sh.cancel_touch();
    sh.up(226, 280, 1310);
    assert!(sh.modal_anim.is_none());
    sh.down(226, 280, 1400);
    sh.up(226, 280, 1420);
    assert!(sh.modal_anim.is_some() && sh.queue.len() == 30);
}

#[test]
fn cancelled_or_interrupted_fling_cannot_click_or_write_on_later_tick() {
    let mut host = fixture(30);
    let mut lib = LibraryApp::new();
    lib.sync(&host);
    for t in [0, 200] {
        lib.touch_down(&mut host, 200, 500, t);
        lib.touch_move(&mut host, 200, 400, t+16);
        host.gvy = -30;
        lib.touch_up(&mut host, 200, 400, t+32);
        assert!(lib.anim.is_some());
        if t == 0 {
            lib.touch_down(&mut host, 200, 400, 70);
            lib.touch_up(&mut host, 200, 400, 90);
        } else { lib.touch_cancel(); }
        let at = lib.scroll;
        lib.tick(&mut host, 4000);
        assert_eq!(lib.scroll, at);
        assert!(host.modal_anim.is_none());
    }
}

#[test]
fn bounce_converges_at_all_step_sizes_and_slow_drag_does_not_fling() {
    let mut host = fixture(30);
    let mut lib = LibraryApp::new();
    lib.sync(&host);
    for step_us in [16_100, 33_000, 100_000] {
        lib.reset_scroll();
        lib.touch_down(&mut host, 200, 240, 0);
        lib.touch_move(&mut host, 200, 360, 100);
        host.gvy = 1;
        lib.touch_up(&mut host, 200, 360, 116);
        assert_eq!(lib.scroll, -40);
        for us in (0..2_000_000).step_by(step_us) {
            lib.tick(&mut host, 116 + us / 1000);
            assert!((-40..=0).contains(&lib.scroll));
        }
        assert_eq!(lib.scroll, 0);
        assert!(lib.anim.is_none());
        lib.touch_down(&mut host, 200, 360, 2200);
        lib.touch_move(&mut host, 200, 310, 2800);
        lib.touch_up(&mut host, 200, 310, 2810);
        assert!(lib.anim.is_none());
        assert_eq!(lib.scroll, 50);
    }
}

#[test]
fn progress_drag_only_submits_on_up_and_cue_seek_is_absolute() {
    use crate::media::{Command, PlaybackApi};
    struct Sink(std::sync::mpsc::Sender<Command>);
    impl PlaybackApi for Sink {
        fn submit(&self, cmd: Command) { self.0.send(cmd).unwrap(); }
    }
    let mut host = fixture(3);
    Arc::make_mut(&mut host.tracks)[0] = Track::from_cue("/album.flac", "two", "artist", 15_000, 115_000);
    host.preview_route(Route::NowPlaying);
    host.preview_playback(0, 0, 44100 * 100, 44100);
    let (tx, rx) = std::sync::mpsc::channel();
    host.pb_api = Some(Arc::new(Sink(tx)));
    for start in [0, 1000] {
        host.down(100, 589, start);
        for i in 1..=10 { host.mv(100 + i * 14, 589, start + i as u64 * 10); }
        assert!(rx.try_recv().is_err());
        if start == 0 { host.cancel_touch(); }
        host.up(240, 589, start + 120);
        if start != 0 { assert!(matches!(rx.try_recv(), Ok(Command::Seek(s)) if s.sec == 65)); }
        assert!(rx.try_recv().is_err());
    }
    host.queue = vec![0, 2];
    host.next_track();
    assert_eq!(host.playback.track_index(), Some(2));
    host.prev_track();
    assert_eq!(host.playback.track_index(), Some(0));
}

#[test]
fn repeated_back_exits_search_and_stops_at_library_root() {
    let mut sh = fixture(30);
    let mut now = 100;
    for (x, y) in [(196,171), (76,171), (428,86), (40,659), (130,543),
                   (102,601), (33,485), (421,657), (52,100), (52,100)] {
        sh.down(x,y,now);
        sh.up(x,y,now+60);
        for t in (now+80..now+1000).step_by(16) { sh.tick_anims(t); }
        now += 1000;
        if x == 421 { assert_eq!(sh.search_hist.first().map(String::as_str), Some("dzq")); }
        assert!(sh.modal_anim.is_none() && !sh.playback.is_loaded());
    }
    assert!(sh.route == Route::Library && sh.surface.is_none());
    sh.down(240,708,now);
    sh.mv(240,525,now+80);
    sh.up(240,525,now+96);
    sh.tick_anims(now+600);
    assert_eq!(sh.route, Route::Home);
}

#[test]
fn album_span_pixels_match_reference_for_clipped_corners_and_stride() {
    let size = GRID_COVER as usize;
    let src: Vec<_> = (0..size*size).map(|i| (i*37) as crate::canvas::Pixel).collect();
    for x in [-124, -5, 7, 36, 144] {
        for y in [-125, -18, -2, 6, 52, 130] {
            let mut old = vec![0xa55a; 165*150];
            let mut new = old.clone();
            let mut a = Canvas::new(&mut old, 165, 160, 150);
            let mut b = Canvas::new(&mut new, 165, 160, 150);
            a.set_clip(4, 5, 148, 140);
            b.set_clip(4, 5, 148, 140);
            a.blit_scaled_rrect(&src, size, size, x, y, GRID_COVER, GRID_COVER, 18, 255);
            b.blit_album(&src, GRID_COVER, x, y);
            assert!(new == old, "position {x},{y}");
        }
    }
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn stable_library_pixels() {
    let mut host = fixture(90);
    let mut font = Text::load().unwrap();
    let mut lib = LibraryApp::new();
    lib.covers.borrow_mut().art_requests_enabled = false;
    let mut render = |lib: &mut LibraryApp, host: &mut Shell| {
        let mut pixels = vec![0; (W*H) as usize];
        // Cold glyphs can span multiple 6 ms budgets on MIPS. Compare only
        // settled frames, but fail if the visible set never becomes ready.
        for _ in 0..64 {
            font.take_pending_touched();
            lib.draw(host, &mut Canvas::new(&mut pixels, W as usize, W, H), &mut font, 100);
            if !font.take_pending_touched() { return pixels; }
        }
        panic!("glyphs did not settle")
    };
    for tab in [Tab::Songs, Tab::Albums, Tab::Songs] {
        lib.tab = tab;
        lib.views_dirty = true;
        lib.sync(&host);
        for offset in [0, 41, 88, 176, 530, 44, 0] {
            lib.scroll = offset;
            lib.row_cache_enabled = false;
            lib.album_spans = false;
            let reference = render(&mut lib, &mut host);
            lib.row_cache_enabled = true;
            lib.album_spans = true;
            render(&mut lib, &mut host);
            let actual = render(&mut lib, &mut host);
            assert!(actual == reference, "{tab:?} scroll={offset}");
            if tab == Tab::Songs { assert!(lib.diag_rows_hit > 0); }
            assert!(lib.song_rows.len() <= SONG_ROW_CAP);
        }
    }
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn song_row_slots_reuse_pixels_and_keep_visible_hits_after_idle() {
    let mut host = fixture(60);
    let mut font = Text::load().unwrap();
    let mut lib = LibraryApp::new();
    lib.covers.borrow_mut().art_requests_enabled = false;
    lib.search_async = false;
    lib.row_cache_enabled = true;
    let stride = W as usize + 7;
    let mut render = |lib: &mut LibraryApp, host: &mut Shell| {
        let mut out = vec![0xdeadbeef; stride * H as usize];
        for _ in 0..64 {
            font.take_pending_touched();
            lib.draw(host, &mut Canvas::new(&mut out, stride, W, H), &mut font, 0);
            if !font.take_pending_touched() { return out; }
        }
        panic!("glyphs did not settle")
    };
    let addresses = |lib: &LibraryApp| {
        let mut addrs: Vec<_> = lib.song_rows.values().map(|r| r.px.as_ptr()).collect();
        addrs.sort_unstable();
        addrs
    };
    for first in (0..=12).step_by(3) {
        lib.scroll = first * ROW_H;
        render(&mut lib, &mut host);
    }
    let full = addresses(&lib);
    assert_eq!(full.len(), SONG_ROW_CAP);
    lib.scroll = 15 * ROW_H;
    render(&mut lib, &mut host);
    assert_eq!(addresses(&lib), full);
    // Replacing an existing row must not evict a second, unrelated row.
    host.sel = lib.songs[16];
    let stale = lib.song_rows[&host.sel].px.as_ptr();
    render(&mut lib, &mut host);
    assert_eq!(addresses(&lib), full);
    assert_eq!(lib.song_rows[&host.sel].px.as_ptr(), stale);
    assert!(lib.song_row_pool.is_empty());
    lib.invalidate_song_rows_for_art(&host.tracks[lib.songs[8]].path);
    assert_eq!(lib.song_row_pool.len(), 1);

    // At this offset rows 13 and 17 are partially clipped.
    lib.scroll = 13 * ROW_H + 21;
    let expected = render(&mut lib, &mut host);
    let before = lib.debug_mem_bytes();
    lib.discard_transient();
    lib.discard_transient();
    assert!(lib.song_row_pool.is_empty());
    assert_eq!(lib.song_rows.len(), 6);
    assert_eq!(lib.chrome.capacity(), 0);
    let released_rows = 4 * ROW_H + LIST_TOP + (H - LIST_BOTTOM);
    assert_eq!(before - lib.debug_mem_bytes(), (W * released_rows) as usize * crate::canvas::PIXEL_BYTES);
    assert_eq!(lib.song_rows.len(), lib.song_row_order.len());
    assert_eq!(lib.song_rows.len() + lib.song_row_strings.len(), SONG_ROW_CAP);
    assert!(render(&mut lib, &mut host) == expected);
    assert!(lib.chrome_rebuilt);
    assert_eq!((lib.diag_rows_hit, lib.diag_rows_written), (5, 0));

    // With collapsed controls the top of the viewport is no longer LIST_TOP.
    lib.focus_ui.to(true, 0);
    lib.focus_ui.tick(200);
    let raised = render(&mut lib, &mut host);
    lib.discard_transient();
    assert!(render(&mut lib, &mut host) == raised);
    assert_eq!(lib.diag_rows_written, 0);
    lib.clear_sleeves_and_rows();
    lib.discard_transient();
    assert_eq!(lib.song_row_strings.len(), SONG_ROW_CAP);
    assert!(lib.song_rows.is_empty() && lib.song_row_pool.is_empty());
    assert!(render(&mut lib, &mut host) == raised);
}

#[test]
fn low_memory_discards_snapshots_but_preserves_queue_and_playback() {
    let mut host = fixture(4);
    host.preview_playback(2, 44100, 44100 * 100, 44100);
    host.queue = vec![2,3];
    host.snap_cache.push((Route::Library, vec![1;64]));
    host.last_frames.push((Route::Library, vec![1;64].into()));
    host.snap = Some(vec![2;64]);
    host.home_snap = Some(vec![3;64]);
    host.mem_available_kb = Some(5120);
    host.next_mem_check = Some(Instant::now() + Duration::from_secs(30));
    host.maybe_trim_memory(1000);
    assert!(host.snap_cache.is_empty() && host.last_frames.is_empty() && host.snap.is_none());
    assert!(host.home_snap.is_some() && host.route == Route::Library);
    assert_eq!(host.playback.track_index(), Some(2));
    assert_eq!(host.queue, [2,3]);
}

#[test]
fn exit_persists_latest_history_volume_and_queue_without_partial_file() {
    let dir = std::env::temp_dir().join(format!("r3-test-state-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("state.txt");
    let mut host = fixture(3);
    host.set_persist_path(path.to_str().unwrap());
    host.queue = vec![2,0];
    for vol in 1..=30 {
        host.vol = vol;
        host.persist_now();
    }
    host.search_hist = vec!["dzq".into()];
    host.persist_now();
    let expected = host.persist_text();
    drop(host);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, expected);
    assert!(text.contains("vol=30\n") && text.contains("sh=dzq\n") && text.matches("\nq=").count()==2);
    assert!(!dir.join("state.txt.tmp").exists());
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn grid_warmup_is_nonblocking_exact_and_transfers_into_the_existing_cap() {
    let mut lib = LibraryApp::new();
    let (tx, rx) = crate::ui_sync::channel(1);
    lib.grid_warm = Some(rx);
    lib.take_grid_warmup();
    assert!(lib.grid_warm.is_some());
    let cached = lib.thumb_index(GRID_COVER);
    let expected = gen_art(0, GRID_COVER,GRID_COVER);
    let rows = gen_art(0, ROW_THUMB,ROW_THUMB);
    tx.try_send((expected, rows)).unwrap();
    lib.take_grid_warmup();
    assert!(lib.grid_warm.is_none());
    assert_eq!(lib.thumbs.len(), 2);
    assert_eq!(cached, lib.thumb_index(GRID_COVER));
    for size in [ROW_THUMB,GRID_COVER] {
        let slot=lib.thumb_slots[&size];
        assert!(lib.thumbs[slot].1==gen_art(0, size,size));
    }
    for size in 3..60 { let _ = lib.thumb_index(size); }
    assert_eq!(lib.thumbs.len(), THUMB_CAP);
    assert_eq!(lib.thumb_slots.len(), THUMB_CAP);
}

#[test]
fn internal_back_preserves_the_source_and_does_not_reuse_old_scroll_animation() {
    let mut host = fixture(80);
    for tab in [Tab::Albums, Tab::Artists, Tab::Folders] {
        let mut app = LibraryApp::new();
        app.scope = Some(Scope { tab, key: "/music/album3".into(), name: "album3".into() });
        app.scope_return = Some(820);
        app.tab = Tab::Songs;
        app.vel = 25;
        assert!(app.back_begin(&mut host, 5));
        app.touch_move(&mut host, 60, 310, 100);
        app.touch_up(&mut host, 65, 310, 350);
        assert!(app.scope.is_some());
        assert_eq!(app.tab,Tab::Songs);
        assert!(app.back_begin(&mut host, 5));
        app.touch_move(&mut host, 230, 310, 450);
        app.touch_cancel();
        app.touch_up(&mut host, 230, 310, 515);
        assert!(app.scope.is_some());
        assert!(app.back_begin(&mut host, 5));
        app.touch_move(&mut host, 230, 310, 700);
        app.touch_up(&mut host, 230, 310, 800);
        assert_eq!(app.tab,tab);
        assert!(app.scope.is_none());
        app.tick(&mut host, 1600);
        assert_eq!(app.scroll,820);
        assert!(!app.back_begin(&mut host, 5));
        app.query = "song".into();
        assert!(app.back_begin(&mut host, 5));
        app.touch_up(&mut host, 205, 305, 1850);
        assert!(app.query.is_empty());
        assert_eq!(app.scroll,0);
    }
}

#[test]
fn search_filter_is_lossless_and_order_is_scoped_to_one_snapshot_and_sort() {
    let tracks = Arc::new(vec![
        Track::from_path("/music/2012-Xposed/G.E.M.邓紫棋 - 02.下一秒.flac"),
        Track::from_path("/music/2012-Xposed/G.E.M.邓紫棋 - 03.泡沫.flac"),
        Track::from_path("/music/Name.-.Artist/许巍 - 蓝莲花.wav"),
        Track::from_path("/music/01_abc/Artist - Kelvin.ogg"),
        Track::from_path("/music/01_z/İstanbul - A.m4a"),
        Track::from_path("no_album.mp3"),
    ]);
    let mut cache = group::ViewCache::default();
    let cancel = ViewCancel::new();
    cancel.restart(1);
    let mut id = SongViewId { generation:1, revision:1, query:String::new(), scope:None, sort:0 };
    for sort in 0..=3 {
        id.sort = sort;
        id.query.clear();
        assert!(!cache.run(&tracks, &id, &cancel, true).unwrap().2);
        cache.warm(&tracks,1,&cancel);
        assert!(cache.run(&tracks, &id, &cancel, true).unwrap().2);
        for q in ["a","k","i","dzq","deng","dzj","次","a · a","lanlianhua","flac","wzzj","İ","abc","unknown"] {
            id.query = q.to_string();
            let actual = cache.run(&tracks,&id,&cancel,true).unwrap();
            let expected = compute_song_view(&tracks,q,None,sort,None).unwrap();
            assert_eq!((actual.0,actual.1), expected, "q={q}, sort={sort}");
            assert!(!actual.2);
        }
    }
    id.query.clear();
    id.scope = Some(Scope { tab: Tab::Albums, key:"/music/01_z".into(), name:"z".into() });
    assert!(!cache.run(&tracks,&id,&cancel,true).unwrap().2);
    id.scope = None;
    id.revision = 2;
    assert!(!cache.run(&tracks,&id,&cancel,true).unwrap().2);
    let changed = Arc::new(vec![Track::from_path("/new/file.mp3")]);
    assert_eq!(cache.run(&changed,&id,&cancel,true).unwrap().0,[0]);
    cancel.restart(2);
    assert!(cache.run(&changed,&id,&cancel,true).is_none());
    let large = fixture(16385);
    id.generation = 2;
    id.sort = 0;
    cache.run(&large.tracks,&id,&cancel,true).unwrap();
    cache.warm(&large.tracks,2,&cancel);
    assert_eq!(cache.bytes(),0);
}

pub(crate) fn check_fixture_views(tracks: Arc<Vec<Track>>) {
    assert_eq!(tracks.len(), 5015);
    let mut cache = group::ViewCache::default();
    let cancel = ViewCancel::new();
    cancel.restart(1);
    let mut id = SongViewId { generation:1, revision:1, query:String::new(), scope:None, sort:0 };
    let mut cases = 0;
    let mut rows = 0;
    for sort in 0..=3 {
        id.sort = sort;
        id.scope = None;
        id.query.clear();
        cache.run(&tracks, &id, &cancel, true).unwrap();
        cache.warm(&tracks, 1, &cancel);
        assert!(cache.bytes() >= 5015 * 4);
        for scope in [
            None,
            Some(Scope { tab:Tab::Albums, key:tracks[0].album_id(), name:"album".into() }),
            Some(Scope { tab:Tab::Artists, key:tracks[201].artist.to_string(), name:"artist".into() }),
        ] {
            id.scope = scope;
            for q in ["","d","dz","dzq","DZQ","dengziqi","邓紫棋"," qq ","zjl","chong","zhong","yue",
                      "abc","q","未知专辑","flac","mp3","爱","e","a","xi","yi","you","x","a1","🌱"] {
                id.query = q.to_owned();
                let actual = cache.run(&tracks, &id, &cancel, true).unwrap();
                let expected = compute_song_view(&tracks, q, id.scope.as_ref(), sort, None).unwrap();
                rows += actual.0.len();
                cases += 1;
                if id.scope.is_none() {
                    if q == "dzq" { assert_eq!(actual.0.len(), 12); }
                    if q == "邓紫棋" { assert_eq!(actual.0.len(), 134); }
                }
                assert_eq!(actual.2, id.scope.is_none() && q.is_empty());
                assert_eq!((actual.0,actual.1), expected, "q={q} sort={sort}");
            }
        }
    }
    assert_eq!(cases, 312);
    eprintln!("fixture view cache: tracks={} cases={cases} compared_rows={rows}", tracks.len());
}

#[test]
fn prepared_albums_equal_the_original_and_stale_batches_are_ignored() {
    let mut host = fixture(501);
    let mut lib = LibraryApp::new();
    lib.prepare_albums = false;
    lib.group_build_chunked = true;
    lib.sync(&host);
    let names: Vec<_> = host.tracks.iter().map(|t| album_of(t)).collect();
    assert!(group::prepare_albums(&host.tracks, &names, 250).is_none());
    assert!(group::prepare_albums(&host.tracks, &names, 513).is_none());
    let count = prepared_album_count(&host.tracks);
    assert_eq!(count, 251);
    let prepared = || group::prepare_albums(&host.tracks, &names, count).unwrap();
    let first = prepared();
    let stale = prepared();
    let mut reference = LibraryApp::new();
    reference.build_groups(&host, 1);
    assert_eq!(first.len(), reference.albums.len());
    for (a, b) in first.iter().zip(reference.albums.iter()) {
        assert_eq!((&a.key,&a.name,&a.extra,a.count,&a.sample), (&b.key,&b.name,&b.extra,b.count,&b.sample));
    }
    let (tx, rx) = crate::ui_sync::channel(1);
    lib.prepared_albums = Some(rx);
    tx.try_send(first).unwrap();
    lib.tab = Tab::Albums;
    lib.sync(&host);
    assert_eq!(lib.albums.len(), 251);
    assert!(lib.group_build.is_none() && lib.prepared_albums.is_none());
    assert!(lib.hit_content(100, 240).is_some());
    let (tx, rx) = crate::ui_sync::channel(1);
    lib.prepared_albums = Some(rx);
    tx.try_send(stale).unwrap();
    host.tracks_revision += 1;
    host.tracks = Arc::new(vec![Track::from_path("/fresh/album/artist - title.mp3")]);
    lib.on_tracks_changed(&mut host);
    assert!(lib.prepared_albums.is_none());
    assert_eq!(lib.albums.len(), 1);
    assert_eq!(lib.albums[0].name, "未标注");
}

#[test]
fn oversized_or_delayed_album_preparation_falls_back_without_blocking() {
    let tracks: Vec<_> = (0..400).map(|i| Track::from_path(&format!(
        "/music/{}-{i}/artist - A.mp3", "a".repeat(400)))).collect();
    let names: Vec<_> = tracks.iter().map(|t| album_of(t)).collect();
    assert!(group::prepare_albums(&tracks, &names, 400).is_none());
    let mut lib = LibraryApp::new();
    lib.group_build_chunked = true;
    let host = fixture(501);
    lib.sync(&host);
    let (tx, rx) = crate::ui_sync::channel(1);
    lib.prepared_albums = Some(rx);
    lib.tab = Tab::Albums;
    lib.sync(&host);
    assert!(lib.group_build.is_some());
    assert!(tx.try_send(Vec::new()).is_err());
    assert!(lib.hit_content(100, 240).is_none());
    for _ in 0..2 { lib.sync(&host); }
    assert_eq!(lib.albums.len(), 251);
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn text_cache_handles_overflow_collisions_and_width_changes() {
    let mut font = Text::load().unwrap();
    let mut lib = LibraryApp::new();
    let host = fixture(ROW_TEXT_CAP*3);
    for i in 0..host.tracks.len() {
        let tr = &host.tracks[i];
        let expected = font.ellipsize(&tr.title, SONG_SIZE, 240);
        assert_eq!(lib.row_text(i, tr, 240, &mut font).0, expected);
        assert!(lib.row_text.capacity() <= ROW_TEXT_CAP);
    }
    let tr = &host.tracks[2];
    for w in [45, 240, 45] {
        let expected = font.ellipsize(&tr.title, SONG_SIZE, w);
        assert_eq!(lib.row_text(2, tr, w, &mut font).0, expected);
    }
    let bytes = lib.row_text.iter().flatten().map(|r| r.labels.0.capacity()+r.labels.1.capacity()).sum::<usize>();
    assert!(bytes < ROW_TEXT_CAP*256);
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn packed_chrome_matches_screen_coordinates_across_empty_and_scrolling_states() {
    let mut font = Text::load().unwrap();
    let mut lib = LibraryApp::new();
    lib.covers.borrow_mut().art_requests_enabled = false;
    lib.search_async = false;
    let mut host = fixture(0);
    let stride = W as usize + 5;
    let pad = 0xdeadbeef;
    for (count, dark, playing) in [(0, true, false), (12, true, false), (12, true, true),
                                    (0, false, false), (12, false, true)] {
        host.set_dark(dark);
        host.set_tracks((0..count).map(|i| Track::from_path(&format!("/music/Song{i}.flac"))).collect());
        host.playback.media = None;
        if playing { host.preview_playback(0, 0, 441000, 44100); }
        lib.on_tracks_changed(&mut host);
        lib.scroll = 0;
        let mut out = vec![pad; stride * H as usize];
        lib.draw_music(&mut host, &mut Canvas::new(&mut out, stride, W, H), &mut font, 0);

        let mut expected = vec![host.th.bg; (W * H) as usize];
        let mut full = Canvas::new(&mut expected, W as usize, W, H);
        lib.draw_header(&host, &mut full, &mut font);
        lib.draw_tabs(&host, &mut full, &mut font);
        if count == 0 {
            lib.draw_empty(&host, &mut full, &mut font);
        } else if playing {
            lib.draw_mini(&mut host, &mut full, &mut font, mini_rect());
        }
        let rows = if count == 0 { H } else { LIST_TOP + H - LIST_BOTTOM };
        assert_eq!(lib.chrome.capacity(), (W * rows) as usize);
        for (y, line) in out.chunks_exact(stride).enumerate() {
            if count == 0 || !(LIST_TOP..LIST_BOTTOM).contains(&(y as i32)) {
                assert!(line[..W as usize] == expected[y * W as usize..(y + 1) * W as usize],
                        "row {y}, count {count}, dark {dark}, playing {playing}");
            }
            assert!(line[W as usize..].iter().all(|p| *p == pad));
        }
        if !playing { continue; }
        lib.focus_ui.to(true, 0);
        for now in [40, 190] {
            lib.focus_ui.tick(now);
            lib.draw_music(&mut host, &mut Canvas::new(&mut out, stride, W, H), &mut font, now);
            let bottom = lib.view_bottom();
            for y in bottom..H {
                let start = (LIST_BOTTOM + y - bottom) as usize * W as usize;
                let line = &out[y as usize * stride..][..W as usize];
                if bottom == H - 20 {
                    assert!(line.iter().all(|p| *p == host.th.bg));
                } else {
                    assert!(line == &expected[start..start + W as usize]);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn mini_update_matches_full_header_after_drawer_consumes_cover() {
    let mut host = fixture(12);
    let mut lib = LibraryApp::new();
    let mut font = Text::load().unwrap();
    lib.render_chrome(&mut host, &mut font, false);
    host.preview_playback(0, 1, 44100 * 100, 44100);
    assert!(!lib.header_stale(&host) && lib.mini_stale(&host));
    lib.render_chrome(&mut host, &mut font, true);
    let placeholder = lib.chrome.clone();
    let key = host.playback.art_key().unwrap().to_string();
    let size = (crate::shell::ART_B * crate::shell::ART_B) as usize;
    for color in [crate::canvas::rgb(0, 255, 0), crate::canvas::rgb(255, 0, 255)] {
        host.set_cover(key.clone(), vec![color;size], (color, color));
        host.ensure_art_for_playback();
        assert!(!lib.header_stale(&host) && lib.mini_stale(&host));
        lib.render_chrome(&mut host, &mut font, true);
        assert!(!lib.mini_stale(&host));
        let partial = lib.chrome.clone();
        assert_ne!(&partial[(LIST_TOP*W) as usize..], &placeholder[(LIST_TOP*W) as usize..]);
        lib.render_chrome(&mut host, &mut font, false);
        assert!(lib.chrome == partial);
    }
    lib.query = "dzq".into();
    assert!(lib.header_stale(&host));
}

#[test]
fn mixed_album_and_song_cache_respects_pixel_and_count_limits() {
    let mut lib = LibraryApp::new();
    let (tx, rx) = crate::ui_sync::channel(64);
    lib.covers.borrow_mut().art_rx = rx;
    for i in 0..80 {
        let side = if i < 32 { GRID_COVER } else { 64 };
        let key = format!("test-cover-{i}");
        tx.send((lib.covers.borrow().art_epoch, key.clone(), String::new(), Some(vec![1; (side * side) as usize]))).unwrap();
        assert!(lib.poll_art());
        assert!(lib.covers.borrow().art_px(&key).is_some());
        assert!(lib.covers.borrow().art.iter().filter(|e| e.px.is_some()).count() <= ART_CAP);
        assert!(lib.covers.borrow().art.iter().filter_map(|e| e.px.as_ref()).map(Vec::len).sum::<usize>() <= ART_PIXEL_BUDGET);
    }
    assert!(!lib.art_contains("test-cover-0"));
}

#[test]
fn digits_find_initials_and_numbers_without_regressing_literal_search(){
    let tracks=["/A/G.E.M. 邓紫棋 - 冰河时代.flac","/B/abc - 1397.flac","/C/other - 111.flac"].map(Track::from_path);
    let ids=|q|group::compute_song_view(&tracks,q,None,0,None).unwrap().0;
    assert_eq!(ids("397"),vec![0,1]);
    assert_eq!(ids("111"),vec![2]);
    assert_eq!(ids("dzq"),vec![0]);
    assert!(ids("379").is_empty());
}
#[test]
fn album_layout_switch_and_rack_share_selection(){
    let mut h=fixture(12);let mut a=LibraryApp::new();
    a.tab=Tab::Albums;a.sync(&h);
    assert_eq!(a.hit_content(50,212).unwrap().0,LibHit::Album(a.album_view[0]));
    a.activate(&mut h,LibHit::AlbumList,0);
    assert_eq!(a.hit_content(200,290).unwrap().0,LibHit::Album(a.album_view[1]));
    a.activate(&mut h,LibHit::Rack,1);
    a.touch_down(&mut h,330,250,2);a.touch_move(&mut h,186,250,260);
    a.touch_up(&mut h,186,250,300);a.tick(&mut h,680);
    let key=a.albums[a.album_view[1]].key.clone();
    a.touch_down(&mut h,240,280,900);a.touch_up(&mut h,240,280,970);
    assert_eq!(a.scope.as_ref().unwrap().key,key);
    assert!(a.back(&mut h));
    a.sync(&h);
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::Rack);
    a.touch_down(&mut h,240,421,1200);
    a.touch_up(&mut h,240,421,1250);
    assert_eq!(a.scope.as_ref().unwrap().key,key);
}
#[test]
fn music_menu_filters_and_closes_without_firing_underlying_rows(){
    let mut h=fixture(30);let mut a=LibraryApp::new();a.sync(&h);
    let tap=|a:&mut LibraryApp,h:&mut Shell,x,y|{
        assert!(a.touch_down(h,x,y,1));a.touch_up(h,x,y,81)
    };
    tap(&mut a,&mut h,378,79);
    tap(&mut a,&mut h,220,583);
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::Category(4));
    assert_eq!(a.browse.tags.get(4)[0].1.len(),30);
    tap(&mut a,&mut h,220,158);
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::Tracks(4,0));
    a.touch_down(&mut h,201,208,100);a.touch_up(&mut h,201,208,620);
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::Song(0));
    for _ in 0..4{assert!(a.back(&mut h))}
    assert!(!a.browse.active());assert!(!h.playback.is_loaded());
}
#[test]
fn next_override_precedes_shuffle_and_is_consumed_once(){
    let mut h=fixture(6);h.preview_playback(2,100,600,44100);h.sel=2;h.shuffle=true;
    h.queue=vec![0,1,2,3,4,5];h.enqueue(0,true);h.enqueue(1,false);
    assert_eq!(h.queue,vec![2,0,3,4,5,1]);h.next_track();
    assert_eq!(h.sel,0);assert_eq!(h.play_next,None);
}

#[test]
fn focus_does_not_steal_row_or_index_and_reverses(){
 let mut h=fixture(90);h.lib_sort=1;
 let mut a=LibraryApp::new();a.search_async=false;a.sync(&h);
 a.touch_down(&mut h,135,530,20);a.touch_move(&mut h,135,227,180);
 a.tick(&mut h,380);
 assert_eq!((a.scroll,a.view_top(),a.view_bottom()),(303,44,700));
 assert_eq!(a.hit_content(200,90).unwrap().0,LibHit::Song(a.songs[1]));
 assert_eq!(a.hit_content(200,649).unwrap().0,LibHit::Song(a.songs[7]));
 a.touch_move(&mut h,135,250,400);a.tick(&mut h,660);
 assert_eq!((a.scroll,a.view_top(),a.view_bottom()),(280,238,608));
 a.touch_cancel();
 a.sections=vec![('A',0),('B',20),('C',70)];
 let r=a.index_rect();a.touch_down(&mut h,456,r.y+5,710);a.touch_move(&mut h,432,r.y+r.h-4,733);
 assert_eq!(a.scroll,70*ROW_H);
 a.touch_up(&mut h,432,r.y+r.h-4,744);assert!(!h.playback.is_loaded());
}

#[test]
fn tags_define_albums_across_directories_and_keep_compilations_together(){
    let mut h=fixture(0);
    let mut tracks=Vec::new();
    for (dir,album,owner,artist,disc,number) in [
        ("download","Live","A","A",2,1),("download","New","A","A",1,1),
        ("old","Live","A","Guest",1,2),("old","Live","A","A",1,1),
        ("old","Live","B","B",1,1),("old","","","A",0,0),("download","","","B",0,0)
    ]{
        let mut t=Track::from_path(&format!("/music/{dir}/{}.flac",tracks.len()));
        t.album=album.into();t.album_artist=owner.into();t.artist=artist.into();t.disc=disc;t.number=number;t.seconds=173;tracks.push(t)
    }
    h.tracks=Arc::new(tracks);
    let mut app=LibraryApp::new();app.tab=Tab::Albums;app.sync(&h);
    assert_eq!(app.albums.len(),4);
    assert!(app.albums.iter().all(|a|a.name!="old"&&a.name!="download"));
    app.focus(Tab::Albums,&h.tracks[0].album_id(),"Live");app.sync(&h);
    assert_eq!(app.songs,vec![3,2,0]);
    assert_eq!(app.hit_content(130,320).unwrap().0,LibHit::PlayAll);
    assert_eq!(app.hit_content(120,478).unwrap().0,LibHit::Song(3));
    assert_eq!(app.hit_content(448,478).unwrap().0,LibHit::More(3));
    app.focus(Tab::Albums,"","未标注");app.sync(&h);
    assert_eq!(app.songs.len(),2);
}
#[test]
fn folder_mixes_children_and_direct_tracks_without_a_synthetic_album(){
    let mut h=fixture(0);
    h.tracks=Arc::new(["/music/A/cd1/a.wav","/music/A/b.wav","/music/A/a.wav","/music/B/x.wav"].map(Track::from_path).to_vec());
    let mut app=LibraryApp::new();app.tab=Tab::Folders;app.sync(&h);
    app.open_dir(0);
    assert_eq!(app.tree.rows.len(),1);
    assert_eq!(app.tree.direct(),&[2,1]);
    assert_eq!(app.hit_content(98,LIST_TOP+GROUP_H+25).unwrap().0,LibHit::PlayAll);
    assert_eq!(app.hit_content(98,LIST_TOP+GROUP_H+82).unwrap().0,LibHit::Song(2));
    assert!(app.scope.is_none());
    app.open_dir(0);assert_eq!(app.tree.direct(),&[0]);assert!(app.tree.rows.is_empty());
    assert!(app.back(&mut h));assert_eq!(app.tree.direct(),&[2,1]);
}
#[test]
fn player_drill_in_returns_to_player_from_both_title_and_artist(){
    for (y,tab) in [(475,Tab::Albums),(518,Tab::Artists)]{
        let mut h=fixture(8);h.preview_route(Route::NowPlaying);h.preview_playback(2,0,32000,44100);
        h.down(115,y,200);h.up(115,y,260);
        assert!(h.linked(Route::Library));
        let mut a=LibraryApp::new();a.shortcut(&mut h,if tab==Tab::Albums{33}else{34},300);a.sync(&h);
        assert_eq!(a.scope.as_ref().unwrap().tab,tab);
        if tab==Tab::Artists{
            a.activate(&mut h,LibHit::ArtistTab(true),450);assert!(a.detail.songs);
            a.open_child(&h,2);a.sync(&h);assert_eq!(a.songs,vec![2,3]);
            assert!(a.back(&mut h));a.sync(&h);assert!(a.artist_page());
        }
        h.down(34,81,900);h.up(34,81,960);assert_eq!(h.route,Route::NowPlaying);
    }
}
#[test]
fn player_settings_return_by_button_and_edge_without_affecting_normal_settings(){
    let mut h=fixture(2);h.preview_route(Route::NowPlaying);h.preview_playback(0,0,920000,44100);
    h.down(220,230,100);h.up(220,230,160);h.tick_anims(500);
    h.down(350,375,600);h.up(350,375,660);assert!(h.linked(Route::Settings));
    h.down(35,80,800);h.up(35,80,850);assert_eq!(h.route,Route::NowPlaying);
    h.down(442,66,1000);h.up(442,66,1050);h.tick_anims(1450);
    h.down(200,655,1500);h.up(200,655,1560);assert!(h.linked(Route::Settings));
    h.down(6,340,1700);h.mv(200,340,1780);h.up(310,340,1870);h.tick_anims(2450);
    assert_eq!(h.route,Route::NowPlaying);
    h.jump(Route::Settings,32,2500);h.down(35,80,2600);h.up(35,80,2680);h.tick_anims(3200);
    assert_eq!(h.route,Route::Settings);assert!(!h.linked(Route::Settings));
}
#[test]
fn holding_heart_rates_without_toggling_favorite(){
    let mut h=fixture(2);h.preview_route(Route::NowPlaying);h.preview_playback(1,0,120000,44100);
    h.down(430,490,100);h.up(430,490,810);h.tick_anims(1100);
    h.down(320,510,1200);h.up(320,510,1245);
    let k=crate::shell::preferences::key(&h.tracks[1]);
    assert_eq!(h.collection.ratings.get(&k),Some(&4));
    assert!(!h.liked());
}
#[test]
fn sheet_stars_persist_per_cue_and_timer_and_speed_use_preferences(){
    let mut h=fixture(2);h.preview_route(Route::NowPlaying);h.preview_playback(1,0,120000,44100);
    let tap=|h:&mut Shell,x,y,t|{h.down(x,y,t);h.up(x,y,t+45);h.tick_anims(t+350)};
    tap(&mut h,440,67,100);tap(&mut h,240,428,600);tap(&mut h,320,510,1100);
    let k=crate::shell::preferences::key(&h.tracks[1]);
    let saved=crate::shell::preferences::Collection::decode(&h.collection.encode()).unwrap();
    assert_eq!(saved.ratings[&k],4);
    tap(&mut h,320,510,1500);assert!(h.collection.ratings.is_empty());
    tap(&mut h,425,306,1900);tap(&mut h,240,540,2300);tap(&mut h,292,585,2700);
    assert_eq!(h.prefs.get("rate"),5);
    tap(&mut h,440,67,3100);tap(&mut h,381,540,3500);tap(&mut h,111,585,3900);
    assert_eq!(h.prefs.sleep_until,3945+30*60000);
}

#[test]
fn folder_link_waits_for_async_groups_and_opens_correct_parent(){
    let mut h=fixture(500);
    h.preview_playback(413,1,300,1);
    let mut app=LibraryApp::new();
    app.group_build_chunked=true;
    app.shortcut(&mut h,37,100);
    for _ in 0..5{app.sync(&h)}
    assert_eq!(app.tree.path.as_deref(),Some("/music/album206"));
    assert!(app.tree.direct().contains(&413));
    assert!(app.parent_dir());
    assert_eq!(app.tree.path.as_deref(),Some("/music"));
}
#[test]
fn queue_shortcut_saves_in_playback_order(){
    let mut h=fixture(5);
    h.queue=vec![3,1,4];
    let mut app=LibraryApp::new();
    app.shortcut(&mut h,36,100);
    app.lists.down(122,220,185);
    app.lists.up(&mut h,122,220,235);
    assert!(app.lists.input(&mut h,Some("夜行".into())));
    let ids:Vec<_>=h.queue.iter().map(|&i|crate::shell::preferences::key(&h.tracks[i])).collect();
    assert_eq!(h.collection.lists[0].entries,ids);
}

#[test]
fn sd_root_tracks_siblings_and_long_press_have_distinct_scopes(){
    let mut h=fixture(0);
    h.library_root=Some("/sd".into());
    h.tracks=Arc::new(["/sd/00.wav","/sd/MUSIC/a.wav","/sd/MUSIC/Live/b.wav","/sd/MUSIC2/x.wav","/sd/下载/n.mp3"].map(Track::from_path).to_vec());
    let mut a=LibraryApp::new();
    a.tab=Tab::Folders;a.sync(&h);
    assert_eq!(a.tree.path.as_deref(),Some("/sd"));
    assert_eq!(a.list_top(),184);
    assert_eq!(a.tree.rows.len(),3);
    assert_eq!(a.tree.direct(),&[0]);
    assert_eq!(a.hit_content(127,184+3*GROUP_H+90).unwrap().0,LibHit::Song(0));
    let i=a.tree.rows.iter().position(|g|g.name=="MUSIC").unwrap();
    assert_eq!(a.tree.rows[i].count,2);
    assert_eq!(a.tree.subtree(i),vec![1,2]);
    let y=184+i as i32*GROUP_H+36;
    a.touch_down(&mut h,127,y,100);
    a.touch_up(&mut h,127,y,690);
    assert!(matches!(a.browse.stack.last(),Some((MusicPage::FolderActions(j),_)) if *j==i));
    a.browse.close();
    h.preview_playback(3,0,44000,1000);h.queue=vec![3,4,1,0,2];
    a.folder_action(&mut h,i,2,750);
    assert_eq!(h.queue,vec![3,1,2,4,0]);assert_eq!(h.play_next,Some(1));
    a.folder_action(&mut h,i,3,820);
    assert_eq!(h.queue,vec![3,4,0,1,2]);assert_eq!(h.play_next,None);
    a.open_dir(i);assert_eq!(a.tree.direct(),&[1]);
    assert!(a.list_top()==LIST_TOP && a.tree.rows[0].name=="Live");
    assert!(a.parent_dir());assert!(!a.parent_dir());
}
#[test]
fn only_one_top_folder_opens_one_level_and_can_return_to_card(){
    let mut h=fixture(0);h.library_root=Some("/sd".into());
    h.tracks=Arc::new(vec![Track::from_path("/sd/下载/歌手/专辑/一.wav")]);
    let mut a=LibraryApp::new();a.tab=Tab::Folders;a.sync(&h);
    assert_eq!(a.tree.path.as_deref(),Some("/sd/下载"));
    assert_eq!(a.tree.rows[0].name,"歌手");
    assert!(a.parent_dir());assert_eq!(a.tree.rows[0].name,"下载");
    assert!(!a.parent_dir());
    h.preview_playback(0,0,1200,1000);a.shortcut(&mut h,37,200);
    assert_eq!(a.tree.path.as_deref(),Some("/sd/下载/歌手/专辑"));
    assert_eq!(a.tree.parents.len(),3);
    assert_eq!(a.tree.direct(),&[0]);
}

#[test]
fn list_and_album_placeholders_share_the_same_source() {
    let mut h = fixture(2);
    let mut lib = LibraryApp::new();
    h.preview_playback(0,0,1200,1000);
    for paper in [0,3,4,5,2,1,0] {
        h.prefs.set("paper", paper);
        h.ensure_art_for_playback();
        assert!(*h.art().unwrap().big == gen_art(paper,336,336));
        lib.set_art_paper(paper);
        for size in [ROW_THUMB, GRID_COVER, HEAD_COVER] {
            let idx = lib.thumb_index(size);
            assert!(lib.thumbs[idx].1 == gen_art(paper,size,size));
        }
        assert_eq!(lib.thumbs.len(), 3);
    }
}

#[test]
fn switching_paper_discards_stale_warmup_but_preserves_embedded_art() {
    let mut lib = LibraryApp::new();
    let (tx,rx) = crate::ui_sync::channel(1);
    lib.grid_warm = Some(rx);
    tx.try_send((vec![1],vec![2])).unwrap();
    lib.set_art_paper(5);
    lib.take_grid_warmup();
    assert!(lib.grid_warm.is_none() && lib.thumbs.is_empty());

    let mut h = fixture(2);
    h.preview_playback(0,0,1200,1000);
    h.set_cover(h.tracks[0].path.clone(),vec![42;336*336],(111,222));
    h.ensure_art_for_playback();
    let ptr = h.art().unwrap().big.as_ptr();
    h.prefs.set("paper",4);
    h.set_dark(true);
    h.ensure_art_for_playback();
    assert_eq!(ptr,h.art().unwrap().big.as_ptr());
    assert_eq!(h.art_palette(),(111,222));
    h.playback.media = None;
    assert_eq!(h.art_palette(),(111,222));
    h.preview_playback(1,0,1200,1000);
    h.ensure_art_for_playback();
    assert_ne!(h.art_palette(),(111,222));
    assert!(*h.art().unwrap().big == gen_art(4,336,336));
}

#[test]
fn rack_dice_options_and_detail_restore_never_play_on_preview() {
    let mut h = fixture(16);
    for (i,t) in Arc::make_mut(&mut h.tracks).iter_mut().enumerate() {
        t.seconds = 60 + i as u32;
    }
    let mut a = LibraryApp::new();
    a.tab = Tab::Albums;
    a.sync(&h);
    a.activate(&mut h, LibHit::Rack, 1);
    assert_eq!(a.albums[a.album_view[0]].seconds, 121);
    let mut tap = |a:&mut LibraryApp, x,y,now| {
        assert!(a.touch_down(&mut h,x,y,now));
        a.touch_up(&mut h,x,y,now+40);
    };
    tap(&mut a,429,560,40);
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::RackOptions);
    tap(&mut a,63,220,130);
    tap(&mut a,51,560,240);
    a.browse.tick(1100);
    a.browse.tick(2100);
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::Picks);
    tap(&mut a,240,240,2200);
    assert!(a.in_detail());
    assert!(a.back(&mut h));
    a.sync(&h);
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::Picks);
    assert!(a.back(&mut h));
    assert_eq!(a.browse.stack.last().unwrap().0,MusicPage::Rack);
    assert!(!h.playback.is_loaded());
}

#[test]
#[ignore = "requires R3_FONT"]
fn shelf_prepares_both_sides_before_opening_without_drawing_or_requesting_art() {
    let host = fixture(32);
    let mut lib = LibraryApp::new();
    lib.tab = Tab::Albums;
    lib.sync(&host);
    assert!(lib.album_view.len() > 9 && !lib.browse.active());
    let mut font = Text::load_with_worker(&std::env::var("R3_FONT").unwrap(), true).unwrap();
    wait_until(|| {
        assert_eq!(font.pump_async(), 0);
        lib.prepare_idle(&host, &mut font);
        assert!(font.probe_counts().1 <= 4);
        !font.async_waiting()
    });
    for pos in [0, 1, lib.album_view.len() - 1] {
        let g = &lib.albums[lib.album_view[pos]];
        assert!(font.text_ready(&g.name, 40.) && font.text_ready(&g.name, 24.));
        let initial = g.name.trim().chars().next().unwrap_or('#').to_uppercase().to_string();
        assert!(font.text_ready(&initial, 64.));
    }
    assert!(font.text_ready("唱片架", 38.) && font.text_ready("播放专辑", 30.));
    assert_eq!(lib.covers.borrow().art_inflight, 0);
    assert!(!font.take_pending_touched());
}
