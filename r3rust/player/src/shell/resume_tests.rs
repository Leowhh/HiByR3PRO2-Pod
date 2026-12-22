use super::*;

fn fixture() -> Shell {
    let mut sh = Shell::new();
    sh.tracks = Arc::new(vec![
        Track::from_cue("/disc.wav", "one", "", 0, 521_546),
        Track::from_cue("/disc.wav", "two", "", 521_546, 1_215_053),
        Track::from_cue("/disc.wav", "three", "", 1_215_053, 1_956_213),
        Track::from_path("/other.flac"),
    ]);
    sh
}

#[test]
fn cue_idle_restore_keeps_absolute_seconds_and_relative_display() {
    let mut state = "v1\ncur=1\nsel=1\npos=527\nqueue_all=1\n".to_string();
    for _ in 0..3 {
        let mut sh = fixture();
        sh.apply_saved(&state);
        assert_eq!(sh.playback.pos / sh.playback.rate, 6);
        state = sh.persist_text();
        assert!(state.lines().any(|line| line == "pos=527"));
        sh.toggle_play();
        assert_eq!(sh.pending_seek.map(|p| p.0), Some(6));
    }
}

#[test]
fn paused_wave_timing_and_scrub_keep_cue_relative_until_play() {
    let mut sh = fixture();
    sh.apply_saved("v1\ncur=1\nsel=1\npos=527\nqueue_all=1\n");
    sh.restore_wave_timing(96000,24,2,693*96000);
    assert_eq!((sh.playback.pos,sh.playback.total),(6*96000,693*96000));
    assert_eq!((sh.playback.bits,sh.playback.channels),(24,2));
    sh.seek_sec(27);
    assert!(!sh.playback.playing && sh.seek_hold.is_none());
    assert!(sh.persist_text().lines().any(|line|line=="pos=548"));
    sh.toggle_play();
    assert_eq!(sh.pending_seek.map(|p|p.0),Some(27));
    sh.restore_wave_timing(8000,16,1,8000);
    assert_eq!(sh.playback.total,0);
}

#[test]
fn short_cue_queue_does_not_merge_tracks_from_the_same_file() {
    let mut sh = fixture();
    sh.apply_saved("v1\ncur=1\nsel=1\npos=527\nqueue_all=0\nqidx=1,2,3,0\n");
    let mut restored = fixture();
    restored.apply_saved(&sh.persist_text());
    assert_eq!(restored.queue, [1,2,3,0]);
    restored.next_track();
    assert_eq!(restored.sel, 2);
    restored.prev_track();
    assert_eq!(restored.sel, 1);
}

#[test]
fn non_cue_short_queue_preserves_path_format_and_offset() {
    let mut sh = fixture();
    sh.apply_saved("v1\ncur=3\nsel=3\npos=42\nqueue_all=0\nq=/other.flac\n");
    assert_eq!(sh.playback.pos, 42 * 44_100);
    assert_eq!(sh.queue, [3]);
    assert!(sh.persist_text().lines().any(|line| line == "q=/other.flac"));
    sh.toggle_play();
    assert_eq!(sh.pending_seek.map(|p| p.0), Some(42));
}

#[test]
fn seek_releases_on_matching_publication_even_while_paused() {
    let mut sh = fixture();
    sh.sync_seek = true;
    sh.preview_playback(3, 0, 200_000, 1000);
    let state = Arc::new(SharedState::new());
    state.set_progress(5000, 200_000, 1000);
    sh.pb_state = Some(state.clone());
    sh.seek_sec(70);
    let first = sh.seek_hold.as_ref().unwrap().2.clone();
    sh.seek_sec(70);
    let last = sh.seek_hold.as_ref().unwrap().2.clone();
    first.acknowledge(70_000, true);
    first.publish();
    sh.poll_playback();
    assert_eq!(sh.playback.pos, 70_000);
    last.acknowledge(69_996, true);
    sh.poll_playback();
    assert_eq!(sh.playback.pos, 70_000);
    assert!(sh.seek_hold.is_some());
    state.set_progress(69_996, 200_000, 1000);
    last.publish();
    sh.poll_playback();
    assert_eq!(sh.playback.pos, 69_996);
    assert!(sh.seek_hold.is_none());
    assert!(!sh.playback.playing);
    state.set_playing(true);
    state.set_progress(70_220, 200_000, 1000);
    sh.poll_playback();
    assert_eq!(sh.playback.pos, 70_220);
}

#[test]
fn cue_seek_publication_is_relative_and_legacy_hold_has_a_deadline() {
    for sync in [true, false] {
        let mut sh = fixture();
        sh.sync_seek = sync;
        sh.preview_playback(1, 0, 693_507, 1000);
        let state = Arc::new(SharedState::new());
        state.set_progress(522_546, 2_000_000, 1000);
        sh.pb_state = Some(state.clone());
        sh.seek_sec(10);
        let request = sh.seek_hold.as_ref().unwrap().2.clone();
        assert_eq!(request.sec, 531);
        // CUE 起点的小数秒必须保留，不能在整秒处向下截断而播到上一轨尾音。
        assert_eq!(request.ms, 531_546);
        assert_eq!(request.frame_at(96_000), 531_546 * 96);
        sh.poll_playback();
        assert_eq!(sh.playback.pos, 10_000);
        state.set_progress(531_600, 2_000_000, 1000);
        request.publish();
        sh.poll_playback();
        if !sync {
            assert_eq!(sh.playback.pos, 10_000);
            sh.seek_hold.as_mut().unwrap().1 -= std::time::Duration::from_secs(3);
            sh.poll_playback();
        }
        assert_eq!(sh.playback.pos, 10_054);
        sh.seek_sec(20);
        sh.seek_hold.as_mut().unwrap().1 -= std::time::Duration::from_secs(3);
        sh.poll_playback();
        assert!(sh.seek_hold.is_none());
        sh.seek_sec(30);
        sh.play_track(3);
        assert!(sh.seek_hold.is_none());
    }
}

#[test]
fn volume_overlay_is_static_until_expiry() {
    let mut sh=Shell::new();
    sh.hud_volume(35, 500);
    assert!(!sh.needs_frame(501));
    assert_eq!(sh.quiet_wait_us(501),Some(1_399_000));
    assert!(!sh.needs_frame(1899));
    assert!(sh.needs_frame(1900));
    sh.tick_anims(1900);
    assert!(sh.hud.is_none());
    assert!(!sh.needs_frame(1901));
}

#[test]
fn error_message_needs_only_show_and_clear() {
    let mut sh=Shell::new();
    sh.show_toast("设备已移除".into());
    assert!(!sh.needs_frame(0));
    assert!(sh.quiet_wait_us(0).unwrap() <= 2_400_000);
    sh.toast.as_mut().unwrap().1=std::time::Instant::now()-std::time::Duration::from_millis(2500);
    assert_eq!(sh.quiet_wait_us(0),Some(0));
    assert!(sh.needs_frame(2500));
}

#[test]
fn pending_seek_uses_a_wake_timer_and_invalidates_on_publish() {
    let mut sh=fixture();
    sh.sync_seek=true;
    sh.preview_playback(3,0,200_000,1000);
    let st=Arc::new(SharedState::new());
    st.set_progress(5000,200_000,1000);
    sh.pb_state=Some(st.clone());
    sh.seek_sec(31);
    assert_eq!(sh.quiet_wait_us(0),Some(16_000));
    assert!(!sh.needs_frame(50));
    let request=sh.seek_hold.as_ref().unwrap().2.clone();
    request.acknowledge(31_000,true);
    st.set_progress(31_000,200_000,1000);
    request.publish();
    assert!(sh.poll_playback());
    assert!(!sh.poll_playback());
    assert_eq!(sh.quiet_wait_us(0),None);
    assert_eq!(sh.playback.pos,31_000);
}

fn scrub_fixture() -> Shell {
    let mut sh = fixture();
    sh.lock = 0;
    sh.route = Route::NowPlaying;
    sh.modal_p = 1024;
    sh.preview_playback(3, 10_000, 15_632_100, 44_100);
    sh.down(165,581,1000);
    assert!(sh.scrubbing());
    sh
}

#[test]
#[ignore = "needs R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn released_cover_matches_full_frames_on_both_pages() {
    let mut font = Text::load().unwrap();
    let mut sh = scrub_fixture();
    sh.cancel_touch();
    sh.set_cover("/other.flac".into(),vec![0x8ac3;(ART_B*ART_B) as usize],(0x5555,0x1234));
    let mut pages=seek_pages::SeekPages::default();
    let stride=W as usize;
    let len=stride*H as usize;
    let mut buf=[vec![0;len],vec![0;len]];
    let mut expected=vec![0;len];
    for frame in 0..44 {
        let now=1400+frame as u64*16;
        let page=frame%2;
        match frame {
            3|24=>sh.down(280,240,now),
            4|25=>sh.mv(235,240,now),
            5|26=>sh.mv(249,240,now),
            9|30=>sh.up(249,240,now),
            _=>{}
        }
        sh.draw_frame(&mut Canvas::new(&mut buf[page],stride,W,H),&mut font,now,Some((page,&mut pages)));
        sh.draw(&mut Canvas::new(&mut expected,stride,W,H),&mut font,now);
        assert!(buf[page]==expected,"stale playback page {page} at frame {frame}");
    }
    assert!(pages.repaints>0);
}

#[test]
fn holding_scrub_waits_for_real_input_and_release_restores_timer() {
    let mut sh = scrub_fixture();
    assert!(!sh.progress_visible());
    assert!(!sh.frame_due(1100));
    sh.mv(395,581,1200);
    assert!(sh.scrubbing());
    assert!(!sh.frame_due(1210));
    sh.cancel_touch();
    assert!(!sh.scrubbing());
    assert!(sh.progress_visible());
    sh.down(180,581,1300);
    sh.mv(270,581,1340);
    sh.up(270,581,1360);
    assert!(!sh.scrubbing());
    assert!(sh.progress_visible());
}

#[test]
#[ignore = "needs a real font and R3_UX_GLYPH_ASYNC=0"]
fn two_surface_scrubbing_matches_normal_composition() {
    let mut font=Text::load().unwrap();
    let mut sh=scrub_fixture();
    let mut pages=seek_pages::SeekPages::default();
    let stride=W as usize+8;
    let len=stride*H as usize;
    let mut actual=[vec![0x2201;len],vec![0x2201;len]];
    let mut reference=vec![0x2201;len];
    for i in 0..144usize {
        let page=if i%13==0 {1}else{i%2};
        let now=1000+i as u64*16;
        match i {
            6=>sh.device.time="12:09".into(),
            12=>sh.device.battery=9,
            18=>sh.device.bt_up=true,
            24=>sh.device.wifi_up=true,
            30=>sh.device.charging=true,
            36=>sh.th=Theme::light(),
            42=>sh.shuffle=true,
            48=>sh.repeat=Repeat::One,
            54=>sh.preview_playback(1,1200,600_000,1000),
            60=>sh.set_cover(sh.playback.art_key().unwrap().to_string(),
                vec![0xcdf0;(ART_B*ART_B) as usize],(0xcdf0,0xcdef)),
            66=>sh.show_toast("Playback error".into()),
            69=>sh.toast=None,
            75=>sh.sheet_p=512,
            78=>sh.sheet_p=0,
            84=>sh.lock=1024,
            86=>sh.lock=0,
            93=>sh.power=Some(0),
            96=>sh.power=None,
            102=>sh.playback.playing=false,
            105=>sh.vol=27,
            108=>sh.playback.total=u32::MAX,
            114=>{pages.clear();actual[0].fill(0x2201);actual[1].fill(0x2201)},
            120=>sh.playback.rate=1,
            126=>sh.cancel_touch(),
            130=>sh.down(154,580,now),
            _=>{}
        }
        if sh.scrubbing() { sh.mv(70+((i*137)%341) as i32,581,now); }
        let before=pages.repaints;
        sh.draw_frame(&mut Canvas::new(&mut actual[page],stride,W,H),&mut font,now,Some((page,&mut pages)));
        assert!(!font.take_pending_touched());
        sh.draw(&mut Canvas::new(&mut reference,stride,W,H),&mut font,now);
        if let Some(j)=actual[page].iter().zip(&reference).position(|(a,b)|a!=b){
            panic!("frame={i} page={page} pixel=({},{}), fast={} actual={:x}, expected={:x}",
                j%stride,j/stride,pages.repaints!=before,actual[page][j],reference[j]);
        }
    }
    assert!(pages.repaints>65,"no meaningful incremental coverage: {}",pages.repaints);
}


#[test]
fn hidden_progress_does_not_schedule_draws() {
    let mut sh=fixture();
    sh.preview_playback(1,2000,200000,1000);
    assert!(sh.progress_visible(),"visible lock screen has elapsed time");
    sh.lock=0;
    sh.route=Route::Library;
    assert!(sh.progress_visible(),"mini player has a progress line");
    sh.sheet_p=1024;
    assert!(!sh.progress_visible(),"control center obscures the mini player");
    sh.sheet_p=0;
    for route in [Route::Settings,Route::About] {
        sh.route=route;
        assert!(!sh.progress_visible());
    }
    sh.route=Route::Home;
    assert!(sh.progress_visible());
    sh.open_power();
    assert!(!sh.progress_visible());
}

#[test]
fn home_long_press_wakes_on_its_deadline_without_presentation_polling() {
    let mut sh=Shell::new();
    sh.lock=0;
    sh.route=Route::Home;
    sh.down(65,140,700);
    assert!(sh.needs_frame(701));
    assert!(!sh.frame_due(701));
    assert_eq!(sh.quiet_wait_us(701),Some(459000));
    assert!(!sh.frame_due(1159));
    assert!(sh.frame_due(1160));
    sh.tick_anims(1160);
    // Entering edit mode painted the current wobble phase. The next
    // phase is at 9 * 130 ms, not at the next display refresh.
    assert!(!sh.frame_due(1161));
    assert_eq!(sh.quiet_wait_us(1161), Some(9_000));
    assert!(!sh.frame_due(1169));
    assert!(sh.frame_due(1170));
    sh.tick_anims(1170);
    assert!(!sh.frame_due(1171));
    assert_eq!(sh.quiet_wait_us(1171), Some(129_000));
    sh.up(65,140,1180);
    assert!(sh.actions().is_empty());
}

#[test]
fn a_stalled_surface_still_gets_its_lost_release_watchdog() {
    let mut sh=Shell::new();
    sh.lock=0;
    sh.preview_launch(Route::Settings,650);
    sh.drag=Drag::Pending;
    sh.last_input=300;
    assert_eq!(sh.quiet_wait_us(1201),Some(300000));
    assert!(sh.frame_due(1501));
    sh.tick_anims(1501);
    assert!(sh.drag==Drag::None);
}

#[test]
#[ignore = "needs a real font and R3_UX_GLYPH_ASYNC=0"]
fn incremental_playback_and_transition_snapshot_agree_on_padded_surfaces() {
    let mut sh=scrub_fixture();
    sh.cancel_touch();
    let mut pages=seek_pages::SeekPages::default();
    let mut font=Text::load().unwrap();
    let stride=W as usize+16;
    let mut frames=[vec![0xfff0;stride*H as usize],vec![0xfff0;stride*H as usize]];
    let mut expected=vec![0;(W*H) as usize];
    for i in 0..86usize {
        let now=1200+i as u64*250;
        sh.playback.pos=i as u32*42_600;
        if i==5 {sh.playback.playing=false;}
        if i==9 {sh.playback.playing=true;}
        if i==15 {sh.device.time="12:34".into();}
        if i==20 {sh.last_frames.clear();}
        if i==25 {sh.preview_playback(1,0,44_100*321,44_100);}
        if i==31 {sh.set_cover(sh.playback.art_key().unwrap().to_string(),
            vec![0x7f3f;(ART_B*ART_B) as usize],(0x91bc,0xa031));}
        if i==37 {sh.down(181,580,now);}
        if i==42 {sh.mv(306,581,now);}
        if i==46 {sh.cancel_touch();}
        if i==52 {sh.down(318,428,now);sh.up(318,428,now+2);}
        if i==63 {sh.cancel_touch();sh.go_home(now);}
        if i==70 {sh.surface=None;sh.preview_modal(1024);}
        let page=i%2;
        sh.draw_frame(&mut Canvas::new(&mut frames[page],stride,W,H),&mut font,
                      now,Some((page,&mut pages)));
        assert!(!font.take_pending_touched());
        let stable=!sh.needs_frame(now) && sh.route==Route::NowPlaying;
        if stable {pages.capture(&mut sh,&frames[page],stride);}
        // A second render at the same instant is only idempotent for stable states.
        if stable {
            sh.draw(&mut Canvas::new(&mut expected,W as usize,W,H),&mut font,now);
            let saved=sh.last_frame_for(Route::NowPlaying).unwrap();
            assert!(*saved==expected,"bad transition snapshot at {i}");
        }
    }
    assert!(pages.repaints>=30);
}

#[test]
fn launcher_and_lock_send_real_transport_commands_and_keep_lock() {
    #[derive(Default)]
    struct Recorder(std::sync::Mutex<Vec<Command>>);
    impl PlaybackApi for Recorder {
        fn submit(&self,cmd:Command){self.0.lock().unwrap().push(cmd);}
    }
    let api=Arc::new(Recorder::default());
    let mut sh=fixture();
    sh.lock=0;
    sh.preview_route(Route::Home);
    sh.attach_playback(api.clone(),Arc::new(SharedState::new()));
    sh.preview_playback(0,100,300,1);
    sh.down(315,193,120);sh.up(315,193,180);
    sh.down(401,193,250);sh.up(401,193,310);
    sh.lock=1024;
    sh.down(241,573,510);sh.up(241,573,540);
    sh.down(113,573,610);sh.up(113,573,690);
    assert_eq!(sh.lock,1024);
    assert_eq!(sh.playback.track_index(),Some(0));
    let commands=api.0.lock().unwrap();
    assert!(matches!(commands.as_slice(),[
        Command::Toggle,Command::Play{..},Command::Toggle,Command::Play{..}
    ]));
}

#[test]
fn launch_and_home_return_dispatch_the_next_contact_without_waiting() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Library);
    h.down(240, 708, 100);
    h.mv(240, 350, 190);
    h.up(240, 350, 205);
    h.tick_anims(270);
    assert!(h.switcher.animating());
    h.down(350, 545, 280);
    h.up(350, 545, 325);
    assert!(!h.switcher.active());
    assert_eq!(h.surface.unwrap().route, Route::Settings);
    // A second icon is still visible while the first waits for a cold render.
    assert_eq!(h.prefetch, Some(Route::Settings));
    h.down(126, 347, 332);
    h.up(126, 347, 369);
    assert_eq!(h.surface.unwrap().route, Route::Library);
    assert_eq!(h.prefetch, Some(Route::Library));
    h.surface.as_mut().unwrap().p = 710;
    h.down(180, 350, 417);
    assert_eq!(h.route, Route::Library);
    assert!(h.surface.is_none() && h.prefetch.is_none() && h.drag != Drag::None);
}

#[test]
fn opening_window_accepts_a_horizontal_bottom_switch_before_launch_finishes() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Library);
    h.record_current(true);
    h.preview_route(Route::Home);
    h.snap_cache.push((Route::Settings, vec![1; (W * H) as usize]));
    h.launch(Route::Settings, 100);
    h.tick_anims(190);
    assert!(h.surface.unwrap().p > 0);
    h.down(140, 707, 195);
    h.mv(149, 707, 207);
    h.mv(332, 707, 280);
    assert!(h.drag == Drag::Window && h.surface.is_none());
    h.up(332, 707, 295);
    h.tick_anims(750);
    assert_eq!(h.route, Route::Library);
}

#[test]
fn home_player_cannot_be_stranded_half_open_by_a_touch_on_its_edge() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Home);
    h.open_player(100);
    h.tick_anims(142);
    assert!((1..1024).contains(&h.modal_p));
    let y = H - pixels(h.modal_p, H);
    h.down(232, y, 149);
    assert_eq!((h.route, h.modal_p), (Route::NowPlaying, 1024));
    assert!(h.modal_anim.is_none() && h.drag != Drag::None);
}

#[test]
fn tapping_an_exposed_icon_interrupts_committed_unlock_and_sheet_exit() {
    for unlock in [true, false] {
        let mut h = fixture();
        h.preview_route(Route::Home);
        if unlock {
            h.lock = 300;
            h.lock_anim = Some(Release::glide(300, 0, 0, 100));
        } else {
            h.lock = 0;
            h.preview_sheet(300);
            h.close_sheet(100);
        }
        h.down(350, 545, 124);
        h.up(350, 545, 169);
        assert_eq!(h.surface.unwrap().route, Route::Settings);
        assert!(h.lock_anim.is_none() && h.sheet_anim.is_none());
    }
}

#[test]
fn native_launcher_taps_open_correct_app_from_actual_tile() {
    for (x,y,route) in [(126,347,Route::Library),(355,341,Route::Books),
                        (125,555,Route::Clock),(350,545,Route::Settings)]{
        let mut sh=fixture();
        sh.lock=0;
        sh.preview_route(Route::Home);
        sh.down(x,y,100);
        sh.up(x,y,180);
        let surface=sh.surface.unwrap();
        assert_eq!(surface.route,route);
        assert!(surface.rect.contains(x,y));
    }
}

#[test]
fn rev6_like_persists_per_cue_track_and_can_be_removed() {
    let mut sh = fixture();
    sh.lock = 0;
    sh.preview_route(Route::NowPlaying);
    sh.preview_playback(1, 0, 10000, 1000);
    sh.down(432, 495, 10);
    sh.up(432, 495, 50);
    assert!(sh.liked());
    let saved = sh.actions().into_iter().find_map(|a| match a {
        Action::Favorites(text) => Some(text),
        _ => None,
    }).unwrap();
    let mut restored = fixture();
    restored.restore_favorites(&saved);
    assert!(restored.is_favorite(&restored.tracks[1]));
    assert!(!restored.is_favorite(&restored.tracks[0]));
    sh.down(432, 495, 90);
    sh.up(432, 495, 120);
    assert!(!sh.liked());
    assert!(sh.actions().iter().any(|a| matches!(a, Action::Favorites(text) if text.is_empty())));
}

#[test]
fn rev6_cover_and_mini_next_use_the_active_queue() {
    let mut sh = fixture();
    sh.lock = 0;
    sh.preview_route(Route::NowPlaying);
    sh.preview_playback(1, 0, 10000, 1000);
    sh.queue = vec![1, 3, 2];
    sh.down(320, 240, 10);
    sh.mv(160, 242, 70);
    sh.up(160, 242, 110);
    assert_eq!(sh.playback.track_index(), Some(3));
    sh.preview_route(Route::Library);
    sh.down(438, 653, 210);
    sh.up(438, 653, 270);
    assert_eq!(sh.playback.track_index(), Some(2));
}

#[test]
fn playlist_records_survive_index_change_and_backup_restores_cue_identity() {
    let mut sh=fixture();
    sh.collection.lists.push(preferences::List{name:"夜航".into(),entries:vec![preferences::key(&sh.tracks[1]),preferences::key(&sh.tracks[0])]});
    sh.play_track(1);
    sh.toggle_like();
    sh.prefs.set("limit",47);
    sh.make_backup();
    let mut other=fixture();
    Arc::make_mut(&mut other.tracks).reverse();
    other.backup=sh.backup.clone();
    other.restore_backup();
    assert_eq!(other.cap(),47);
    assert_eq!(other.collection.lists[0].entries[0],preferences::key(&other.tracks[2]));
    assert_eq!(other.collection.lists[0].entries[1],preferences::key(&other.tracks[3]));
    assert!(other.is_favorite(&other.tracks[2]));
    assert!(!other.is_favorite(&other.tracks[3]));
    other.backup=Some("bad".into());
    other.restore_backup();
    assert_eq!(other.collection.lists.len(),1);
}

#[test]
fn quick_panel_reorder_replacement_toggle_and_volume_obey_the_same_settings(){
    let mut sh=fixture();sh.lock=0;
    sh.jump(Route::Settings,20,0);
    sh.down(112,238,10);sh.mv(325,240,90);sh.up(325,240,120);
    assert_eq!(sh.prefs.quick,[1,0,2,3,4]);
    sh.down(438,83,190);sh.up(438,83,230);
    assert!(sh.sheet_anim.is_some());
    sh.preview_sheet(1024);sh.actions();
    sh.down(130,454,500);sh.up(130,454,560);
    assert!(sh.actions().iter().any(|a|matches!(a,Action::Wifi(_))));
    sh.prefs.set("limit",40);sh.down(400,274,620);sh.mv(470,274,690);sh.up(470,274,720);
    assert_eq!(sh.vol,40);
    assert!(sh.actions().iter().all(|a|!matches!(a,Action::Volume(n) if *n>40)));
    sh.prefs.quick_set(0,12);
    let mut p=preferences::Preferences::decode(&sh.prefs.encode()).unwrap();
    assert_eq!(p.quick,[12,0,2,3,4]);
    p.quick_set(0,2);
    assert_eq!(p.quick,[2,0,12,3,4]);
}

#[test]
fn ab_points_are_relative_and_cleared_on_next_and_sleep_timer_is_one_shot(){
    let mut sh=fixture();sh.lock=0;sh.preview_route(Route::NowPlaying);
    sh.preview_playback(1,3000,60000,1000);
    sh.prefs.set("ab",1);
    sh.down(140,76,10);sh.up(140,76,60);
    assert_eq!(sh.prefs.ab,Some((3,None)));
    sh.playback.pos=7000;
    sh.down(140,76,120);sh.up(140,76,170);
    assert_eq!(sh.prefs.ab,Some((3,Some(7))));
    sh.next_track();assert!(sh.prefs.ab.is_none());
    sh.prefs.sleep_until=500;
    assert!(!sh.preference_tick(490));
    assert!(sh.preference_tick(500));
    assert!(!sh.preference_tick(700));
}

#[test]
fn choose_song_can_stay_in_library_or_open_queue(){
    let mut sh=fixture();
    sh.lock=0;sh.preview_route(Route::Library);
    sh.prefs.set("after",1);sh.play_row(1,0,vec![1,3]);
    assert!(sh.modal_anim.is_none());assert_eq!(sh.queue,[1,3]);
    sh.prefs.set("after",2);sh.play_row(3,10,vec![1,3]);assert!(sh.modal_anim.is_some());
    assert!(!sh.with_app(Route::NowPlaying,|a,_|a.bare_player()).unwrap());
}

#[test]
fn battery_uses_actual_samples_and_preserves_missing_hours(){
    let mut p=preferences::Preferences::default();
    assert!(!p.sample(1,-1,false));
    assert!(p.sample(1,80,false));
    assert!(!p.sample(1,80,false));
    assert!(p.sample(1,78,false));
    assert!(p.sample(5,92,true));
    assert_eq!(preferences::Preferences::decode(&p.encode()).unwrap().history,[(1,78,false),(5,92,true)]);
    assert!(p.sample(194,86,false));
    assert_eq!(p.history,[(5,92,true),(194,86,false)]);
}

#[test]
fn automatic_resume_requires_saved_playing_state_and_permission(){
    for (mode,active,auto,loaded,playing) in [(0,1,1,false,false),(1,0,1,true,false),(2,1,0,true,false),(2,1,1,true,true)]{
        let mut sh=fixture();sh.prefs.set("auto",auto);sh.prefs.set("resume",mode);
        sh.apply_saved(&format!("v1\ncur=1\npos=527\nactive={active}\nqueue_all=1\n"));
        assert_eq!(sh.playback.is_loaded(),loaded);
        assert_eq!(sh.playback.playing,playing);
        if mode==1{assert_eq!(sh.playback.pos,0)}
    }
}

#[test]
fn recent_imports_follow_scan_batches_and_preserve_cue_tracks() {
    let sh = fixture();
    let mut c = preferences::Collection::default();
    let t = &sh.tracks;
    assert!(c.scan_delta(&t[..1], &t[..3]));
    assert_eq!(c.added, vec![preferences::key(&t[1]), preferences::key(&t[2])]);
    assert!(c.scan_delta(&t[..3], &t));
    assert_eq!(c.added[0], preferences::key(&t[3]));
    assert!(!c.scan_delta(&t, &t.iter().rev().cloned().collect::<Vec<_>>()));
    let saved = preferences::Collection::decode(&c.encode()).unwrap();
    assert_eq!(saved.added, c.added);
}
#[test]
fn tone_audition_ends_on_return_without_losing_user_loop() {
    let mut sh=fixture();
    sh.lock=0;
    sh.jump(Route::Settings,23,0);
    sh.prefs.ab=Some((1,Some(20)));
    sh.prefs.audition=Some(3);
    sh.down(43,78,20);
    sh.up(43,78,80);
    assert_eq!(sh.prefs.audition,None);
    assert_eq!(sh.prefs.ab,Some((1,Some(20))));
}


#[test]
fn every_touch_pixel_roundtrips_and_grabs_at_rendered_origin() {
    for extent in [W,H,SHEET_H] {
        for origin in 0..=extent {
            let p=follow(0,origin,extent);
            for target in 0..=extent {
                assert_eq!(pixels(follow(p,target-origin,extent),extent),target);
            }
        }
    }
}

#[test]
fn sheet_tracks_first_sample_pause_reverse_and_regrab_without_firing() {
    let mut h=fixture();
    h.lock=0;
    h.down(194,23,0);
    for (y,t) in [(39,20),(142,110),(500,300),(204,431),(27,600)] {
        h.mv(194,y,t);
        h.tick_anims(t);
        assert_eq!(h.sheet_rect().y+SHEET_H,y-23);
    }
    h.up(194,27,850);
    assert_eq!(h.sheet_anim.unwrap().to,0);
    h.tick_anims(1350);
    h.down(220,12,1500);
    h.mv(220,322,2000);
    h.up(220,322,2200);
    assert_eq!(h.sheet_anim.unwrap().to,1024);
    h.tick_anims(2230);
    let start=h.sheet_rect().y;
    h.down(152,185,2231);
    h.mv(152,118,2260);
    h.tick_anims(5000);
    assert_eq!(h.sheet_rect().y,start-67);
    h.cancel_touch();
    h.preview_sheet(1024);
    for (x,y) in [(114,450),(217,560),(209,274),(337,378),(257,54)] {
        h.actions();
        let before=(h.vol,h.brightness,h.prefs.wheel);
        h.down(x,y,6000);
        h.mv(x,y-53,6100);
        assert_eq!(h.sheet_rect().y,-53);
        h.mv(x,y-1,6220);
        assert_eq!(h.sheet_rect().y,-1);
        h.up(x,y-1,6400);
        h.tick_anims(7000);
        assert!(h.actions().is_empty());
        assert_eq!((h.vol,h.brightness,h.prefs.wheel),before);
    }
}

#[test]
fn sheet_bottom_shortcut_and_short_flick_respect_direction() {
    let mut h=fixture();
    h.lock=0;
    h.prefs.set("corners",1);
    h.down(32,707,10);
    h.mv(32,656,40);
    assert_eq!(h.sheet_rect().y,H-51);
    h.up(32,656,45);
    assert_eq!(h.sheet_anim.unwrap().to,1024);
    h.tick_anims(600);
    h.down(230,618,700);
    h.mv(230,200,900);
    h.mv(230,240,920);
    h.mv(230,275,940);
    h.up(230,275,943);
    assert_eq!(h.sheet_anim.unwrap().to,1024);
}

#[test]
fn lock_and_player_follow_full_height_without_a_jump_on_handoff() {
    let mut h=fixture();
    h.down(220,630,0);
    h.mv(220,385,80);
    assert_eq!(pixels(1024-h.lock,H),245);
    h.mv(220,620,195);
    h.up(220,620,320);
    assert_eq!(h.lock_anim.unwrap().to,1024);
    h.tick_anims(700);
    h.lock=0;
    h.preview_route(Route::NowPlaying);
    h.preview_playback(3,10_000,15_632_100,44_100);
    for y in [75,191,481,581] {
        h.down(224,y,1000);
        h.mv(224,y+77,1100);
        assert_eq!(pixels(1024-h.modal_p,H),77,"start at {y}");
        h.mv(224,y+3,1150);
        assert_eq!(pixels(1024-h.modal_p,H),3);
        h.cancel_touch();
    }
}

#[test]
fn root_edge_stays_in_settings_and_held_pull_can_reverse() {
    let mut h=fixture();
    h.lock=0;
    h.preview_route(Route::Settings);
    h.down(8,392,10);
    h.mv(180,392,90);
    h.up(180,392,100);
    h.tick_anims(900);
    assert!(h.surface.is_none() && h.detail.is_none() && h.route==Route::Settings);
    h.down(226,694,1010);
    h.mv(226,531,1090);
    h.tick_anims(4100);
    assert!(h.drag==Drag::Window && !h.switcher.animating());
    h.mv(226,689,4200);
    h.up(226,689,4500);
    h.tick_anims(5100);
    assert!(!h.switcher.active() && h.route==Route::Settings);
}

#[test]
fn locked_pressure_drops_startup_images_but_preserves_unlock_and_active_frame() {
    let mut h = fixture();
    h.preview_route(Route::Home);
    h.lock = 1024;
    let n = (W * H) as usize;
    h.home_snap = Some(vec![1; n]);
    h.snap_cache.push((Route::Settings, vec![2; n]));
    h.last_frames.push((Route::Clock, vec![3; n].into()));
    h.mem_available_kb = Some(8 * 1024);
    h.note_activity(100);
    h.maybe_trim_memory(1599);
    assert_eq!(h.snap_cache.len(), 1);
    h.maybe_trim_memory(1600);
    assert!(h.snap_cache.is_empty());
    assert_eq!(h.home_snap.as_ref().unwrap()[0], 1);
    assert_eq!(h.last_frame_for(Route::Clock).unwrap()[0], 3);
}

#[test]
fn window_borrows_each_capture_and_restores_pixels_and_lru_order() {
    let mut h = fixture();
    let mut font = Text::load().unwrap();
    let n = (W * H) as usize;
    // Every source pixel differs, including the rows beside both strips.
    for (route, base) in [(Route::Clock, 0), (Route::Library, 0x800000)] {
        let frame: Vec<_> = (0..n).map(|i| base + i as Pixel).collect();
        h.last_frames.push((route, frame.into()));
    }
    let before = h.last_frames.clone();
    let pointers = [h.last_frames[0].1.raw().unwrap().as_ptr(), h.last_frames[1].1.raw().unwrap().as_ptr()];
    for (index, (route, original)) in before.iter().enumerate() {
        let original = original.raw().unwrap();
        let mut expected = original.clone();
        Shell::clear_frozen_chrome(
            &mut Canvas::new(&mut expected, W as usize, W, H), original, 0, 0,
        );
        h.prepare_window(*route, &mut font);
        assert_eq!(h.last_frames.len(), 1);
        assert_eq!(h.last_frames[0].1.raw().unwrap().as_ptr(), pointers[1 - index]);
        assert_eq!(h.snap_route, Some(*route));
        let window = h.snap.as_ref().unwrap();
        assert_eq!(window.as_ptr(), pointers[index]);
        assert!(window == &expected, "chrome mismatch on {route:?}");
        assert_eq!(h.window_strips.len(), ((STATUS_H - 4) * W + PILL_W * PILL_H) as usize);

        h.return_window();
        assert!(h.snap.is_none() && h.snap_route.is_none() && h.window_loan.is_none());
        assert!(h.last_frames == before, "changed pixels or order after {route:?}");
        assert_eq!([h.last_frames[0].1.raw().unwrap().as_ptr(), h.last_frames[1].1.raw().unwrap().as_ptr()], pointers);
    }
}

#[test]
fn idle_launch_frames_round_trip_every_pixel_before_or_after_lift() {
    let mut font = Text::load().unwrap();
    for (x, y, route, early) in [(126, 347, Route::Library, true), (350, 545, Route::Settings, false)] {
        let mut h = fixture();
        h.lock = 0;
        h.preview_route(Route::Home);
        h.mem_available_kb = Some(8 * 1024);
        let frame: Vec<Pixel> = (0..(W * H) as usize).map(|i| {
            if i % 479 < 73 { i as Pixel } else { 0xabcdef }
        }).collect();
        h.last_frames.push((route, frame.clone().into()));
        h.prepare_idle(&mut font, 10);
        assert!(h.has_frame(route) && h.last_frame_for(route).is_none());
        assert!(h.last_frames[0].1.bytes() < frame.len() * crate::canvas::PIXEL_BYTES / 2);
        h.cache_snapshot(route, &mut font);
        assert!(h.snap_cache.is_empty());
        h.down(x, y, 100);
        assert_eq!(h.prefetch, Some(route));
        if early {
            h.take_prefetch();
            h.prefetch(route, &mut font, 112);
            h.prepare_idle(&mut font, 120);
            assert!(h.last_frame_for(route) == Some(&frame));
        }
        h.up(x, y, 150);
        if !early {
            assert_eq!(h.take_prefetch(), Some(route));
            h.prefetch(route, &mut font, 162);
        }
        assert!(h.surface.unwrap().anim.is_some());
        h.prepare_window(route, &mut font);
        h.return_window();
        assert!(h.last_frame_for(route) == Some(&frame));
    }
}

#[test]
fn direct_switch_replaces_packed_capture_with_all_visible_rows() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Library);
    let mut frame = crate::canvas::WindowPreview::from(vec![1; (W * H) as usize]);
    frame.compact();
    assert!(frame.raw().is_none());
    h.last_frames.push((Route::Library, frame));
    let stride = W as usize + 16;
    let mut src = vec![0xfeedface; stride * H as usize];
    for (i, row) in src.chunks_exact_mut(stride).enumerate() {
        row[..W as usize].fill(i as Pixel);
    }
    assert!(h.capture_rows(&src, stride, 601));
    let result = h.last_frame_for(Route::Library).unwrap();
    assert_eq!(h.last_frames.len(), 1);
    for (i, row) in result.chunks_exact(W as usize).enumerate() {
        assert!(row.iter().all(|&pixel| pixel == i as Pixel));
    }
}

#[test]
fn settings_navigation_does_not_duplicate_the_parent_screen() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Settings);
    let mut font = Text::load().unwrap();
    let mut frame = vec![0; (W * H) as usize];
    h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, 100);
    h.capture_last_frame(&frame);
    h.down(224, 160, 130);
    h.up(224, 160, 190);
    assert_eq!(h.with_app(Route::Settings, |a, _| a.depth()), Some(1));
    assert!(h.parent_frame.is_none());
}

#[test]
fn favourite_change_during_pull_cannot_restore_stale_player_art() {
    let mut h = fixture();
    let mut font = Text::load().unwrap();
    h.last_frames.push((Route::NowPlaying, vec![1; (W * H) as usize].into()));
    h.prepare_window(Route::NowPlaying, &mut font);
    h.toggle_track_like(0);
    assert!(h.snap.is_some());
    h.return_window();
    assert!(h.last_frame_for(Route::NowPlaying).is_none() && h.snap.is_none());
}

#[test]
fn cover_change_invalidates_a_borrowed_library_window_permanently() {
    let mut h = fixture();
    let mut font = Text::load().unwrap();
    let n = (W * H) as usize;
    h.last_frames.push((Route::Library, vec![1; n].into()));
    h.last_frames.push((Route::Clock, vec![2; n].into()));
    let clock = h.last_frames[1].1.raw().unwrap().as_ptr();
    h.prepare_window(Route::Library, &mut font);
    assert_eq!(h.window_loan, Some((Route::Library, 0)));

    h.set_cover("/other.flac".into(), vec![3; (ART_B * ART_B) as usize], (4, 5));
    assert!(h.window_loan.is_none() && h.snap.is_none() && h.snap_route.is_none());
    h.return_window();
    assert!(h.last_frame_for(Route::Library).is_none());
    assert_eq!(h.last_frames.len(), 1);
    assert_eq!(h.last_frame_for(Route::Clock).unwrap().as_ptr(), clock);
}

#[test]
fn repeated_warm_launches_never_park_the_previous_window() {
    let mut h = fixture();
    h.lock = 0;
    h.route = Route::Clock;
    let n = (W * H) as usize;
    let frame = vec![0x7654; n];
    h.capture_last_frame(&frame);
    let mut font = Text::load().unwrap();
    for i in 1..=6 {
        h.prepare_window(Route::Clock, &mut font);
        h.cache_snapshot(Route::Clock, &mut font);
        // Stand in for a completed idle warmup, independent of glyph timing.
        h.snap_cache.push((Route::Library, vec![i; n]));
        assert!(h.activate_snapshot(Route::Library));
        assert_eq!(h.snap.as_ref().unwrap()[0], i);
        assert!(h.snap_cache.is_empty());
        assert_eq!(h.last_frame_for(Route::Clock).unwrap(), &frame);
    }
}

#[test]
fn settled_captures_recycle_buffers_and_only_update_matching_rows() {
    let mut h = fixture();
    h.lock = 0;
    let n = (W * H) as usize;
    let stride = W as usize + 7;
    let mut padded = vec![0xdead; stride * H as usize];
    for row in padded.chunks_exact_mut(stride) {
        row[..W as usize].fill(0x1234);
    }
    h.route = Route::Clock;
    let launch = vec![0; n];
    let first = launch.as_ptr();
    h.snap_cache.push((Route::Clock, launch));
    assert!(h.activate_snapshot(Route::Clock));
    assert!(h.capture_rows(&padded, stride, 400));
    assert!(h.snap_route.is_none() && h.snap.is_none());
    let clock = h.last_frame_for(Route::Clock).unwrap();
    assert_eq!(clock.as_ptr(), first);
    assert!(clock.iter().all(|&p| p == 0x1234));

    // Entering through the stack bypasses activation of the warm slot.
    h.route = Route::Settings;
    let settings = vec![0; n];
    let second = settings.as_ptr();
    h.snap_cache.push((Route::Settings, settings));
    assert!(h.capture_rows(&padded, stride, 0));
    assert!(h.snap_cache.is_empty());
    assert_eq!(h.last_frame_for(Route::Settings).unwrap().as_ptr(), second);

    h.route = Route::Clock;
    padded.fill(0x9876);
    assert!(h.capture_rows(&padded, stride, 400));
    let clock = h.last_frame_for(Route::Clock).unwrap();
    let (head, tail) = clock.split_at(400 * W as usize);
    assert!(head.iter().all(|&p| p == 0x1234));
    assert!(tail.iter().all(|&p| p == 0x9876));
    h.route = Route::Library;
    assert!(h.capture_rows(&padded, stride, 400));
    assert_eq!(h.last_frames.len(), 2);
    assert!(h.last_frame_for(Route::Settings).is_none());
    assert_eq!(h.last_frame_for(Route::Clock).unwrap().as_ptr(), first);
    let library = h.last_frame_for(Route::Library).unwrap();
    assert_eq!(library.as_ptr(), second);
    assert!(library.iter().all(|&p| p == 0x9876));
}

#[test]
fn settings_scroll_repaints_with_a_cold_home_cache() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Settings);
    h.mem_available_kb = Some(8 * 1024);
    let mut font = Text::load().unwrap();
    let mut frame = vec![0; (W * H) as usize];
    h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, 100);
    h.capture_last_frame(&frame);
    assert!(h.last_frame_for(Route::Settings).is_some() && !h.home_deck_ready());
    h.down(210, 540, 130);
    h.mv(210, 320, 200);
    h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, 200);
    let body = (W * 135) as usize..(W * 650) as usize;
    assert!(frame[body.clone()] != h.last_frame_for(Route::Settings).unwrap()[body],
        "a swipe replayed the archived settings page");
}

#[test]
fn library_redraws_after_pressure_trim_and_recapture() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Library);
    h.mem_available_kb = Some(8 * 1024);
    h.maybe_trim_memory(2000);
    let mut font = Text::load().unwrap();
    let mut frame = vec![0; (W * H) as usize];
    h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, 2010);
    h.capture_last_frame(&frame);
    assert!(h.last_frame_for(Route::Library).is_some() && !h.home_deck_ready());
    h.down(149, 171, 2100);
    h.up(149, 171, 2160);
    h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, 2176);
    assert_eq!(h.drawn_library().map(|lib| lib.frame_state()[0]), Some(1));
}

#[test]
fn sheet_does_not_replay_the_cached_status_and_home_indicator() {
    let mut h=fixture();
    h.lock=0;
    h.preview_route(Route::Settings);
    let mut font=Text::load().unwrap();
    let mut frame=vec![rgb(24,8,24);(W*H) as usize];
    let mut output=vec![0;(W*H) as usize];
    let mut reference=output.clone();
    for i in 0..2 {
        h.preview_sheet(0);
        h.capture_last_frame(&frame);
        h.preview_sheet(700);
        h.draw(&mut Canvas::new(&mut output,W as usize,W,H),&mut font,100);
        if i==0 {
            reference.copy_from_slice(&output);
            frame[..(W*35) as usize].fill(crate::canvas::WHITE);
            for y in HOME_PILL_Y-3..HOME_PILL_Y-3+PILL_H {
                let start=(y*W+(W-PILL_W)/2) as usize;
                frame[start..start+PILL_W as usize].fill(crate::canvas::WHITE);
            }
        } else {assert!(reference==output);}
    }
}

#[derive(Default)]
struct OutputRecorder(std::sync::Mutex<Vec<Command>>);
impl PlaybackApi for OutputRecorder {
    fn submit(&self, cmd: Command) {self.0.lock().unwrap().push(cmd);}
}

#[test]
fn library_swipe_preserves_live_progress_and_widget_and_lock_controls() {
    let mut sh = fixture();
    sh.lock = 0;
    sh.prefs.set("card", 1);
    sh.device.jacks = Jacks::Phones;
    let state = Arc::new(SharedState::new());
    let api = Arc::new(OutputRecorder::default());
    sh.attach_playback(api.clone(), state.clone());
    sh.preview_route(Route::Library);
    sh.with_app(Route::Library, |_, _| ());
    sh.queue = vec![3, 1, 2];
    sh.play_track(3);
    state.set_media(sh.playback.media.clone());
    state.set_playing(true);
    state.set_progress(41_000, 180_000, 1000);
    sh.poll_playback();
    sh.open_player(100);
    sh.tick_anims(700);
    // Pull from the player. Music is the centred left neighbour.
    sh.down(240, 708, 800);
    sh.mv(240, 558, 880);
    sh.up(240, 558, 2000);
    sh.tick_anims(2500);
    sh.down(200, 400, 2600);
    sh.mv(200, 180, 2690);
    sh.up(200, 180, 2700);
    sh.tick_anims(3200);
    sh.down(240, 658, 3300);
    sh.up(240, 658, 3330);
    sh.tick_anims(3900);
    sh.maybe_trim_memory(3900);
    assert_eq!(sh.route, Route::Home);
    assert!(!sh.resident(Route::Library) && sh.retired.is_empty());
    assert!(sh.recent_contains(Route::NowPlaying) && !sh.recent_contains(Route::Library));
    state.set_progress(45_000, 180_000, 1000);
    sh.poll_playback();
    assert!(sh.playback.playing && sh.playback.pos == 45_000);
    assert_eq!(sh.queue, [3, 1, 2]);
    assert!(matches!(api.0.lock().unwrap().as_slice(), [Command::Play { .. }]));
    // Pause on the Home widget, resume and skip on the lock screen.
    sh.down(300, 201, 4000);
    sh.up(300, 201, 4040);
    state.set_playing(false);
    sh.poll_playback();
    sh.lock_now(4100);
    sh.down(240, 575, 4200);
    sh.up(240, 575, 4240);
    state.set_playing(true);
    state.set_progress(46_000, 180_000, 1000);
    sh.poll_playback();
    assert!(sh.playback.playing && sh.playback.pos == 46_000);
    sh.down(370, 575, 4300);
    sh.up(370, 575, 4340);
    assert!(matches!(api.0.lock().unwrap().as_slice(),
        [Command::Play { .. }, Command::Toggle, Command::Toggle, Command::Play { meta, .. }]
            if meta.track_index() == Some(1)));
    assert!(!sh.resident(Route::Library));
}

#[test]
fn player_card_stop_closes_decoder_without_consuming_queue_or_old_eof() {
    let mut sh = fixture();
    let state = Arc::new(SharedState::new());
    let api = Arc::new(OutputRecorder::default());
    sh.attach_playback(api.clone(), state.clone());
    sh.device.jacks = Jacks::Phones;
    sh.queue = vec![3, 1, 2];
    sh.play_track(1);
    sh.play_next = Some(2);
    sh.pending_seek = None;
    state.set_media(sh.playback.media.clone());
    state.set_playing(true);
    state.set_progress(556_546, 1_500_000, 1000);
    sh.poll_playback();
    sh.stop_from_player_card();
    assert!(matches!(api.0.lock().unwrap().as_slice(),
        [Command::Play { .. }, Command::Select(m)] if m.track_index() == Some(1)));
    state.set_ended(true);
    sh.poll_playback();
    assert!(!sh.playback.playing && !sh.playback.ended);
    assert_eq!(sh.play_next, Some(2));
    assert_eq!(sh.queue, [3, 1, 2]);
    assert!(sh.persist_text().lines().any(|l| l == "pos=556"));
    state.set_playing(false);
    state.set_ended(false);
    state.set_progress(0, 0, 0);
    state.set_media(sh.playback.media.clone());
    sh.poll_playback();
    assert_eq!(sh.playback.pos, 35_000);
    sh.repeat = Repeat::One;
    sh.prefs.audition = Some(35);
    sh.toggle_play();
    assert_eq!(sh.prefs.audition, Some(35));
    assert_eq!(sh.play_next, Some(2));
    assert_eq!(sh.pending_seek.map(|p| p.0), Some(35));
    sh.track_ended();
    assert_eq!(sh.playback.track_index(), Some(2));
    assert!(sh.play_next.is_none() && sh.prefs.audition.is_none());
}

#[test]
fn rapid_player_card_stop_and_replay_waits_for_the_last_command() {
    let mut sh = fixture();
    let state = Arc::new(SharedState::new());
    let api = Arc::new(OutputRecorder::default());
    sh.attach_playback(api.clone(), state.clone());
    sh.device.jacks = Jacks::Phones;
    sh.apply_saved("v1\ncur=3\nsel=3\npos=42\nqueue_all=1\n");
    sh.toggle_play();
    sh.stop_from_player_card();
    sh.toggle_play();
    // The first Play ends, then Select closes its decoder, while the UI
    // has already asked to resume. Neither may consume the new seek.
    for ended in [true, false] {
        state.set_progress(0, if ended { 180_000 } else { 0 }, 1000);
        state.set_ended(ended);
        state.set_media(sh.playback.media.clone());
        sh.poll_playback();
        assert!(sh.playback.playing && !sh.playback.ended);
        assert_eq!(sh.pending_seek.map(|p| p.0), Some(42));
    }
    state.set_playing(true);
    state.set_progress(0, 180_000, 1000);
    state.set_media(sh.playback.media.clone());
    sh.poll_playback();
    assert!(matches!(api.0.lock().unwrap().as_slice(),
        [Command::Play { .. }, Command::Select(_), Command::Play { .. }, Command::Seek(s)]
            if s.ms == 42_000));
}

#[test]
fn selecting_without_headphones_is_silent_and_replug_needs_play() {
    let mut sh=fixture();
    let state=Arc::new(SharedState::new());
    let api=Arc::new(OutputRecorder::default());
    sh.attach_playback(api.clone(),state.clone());
    sh.device.jacks=Jacks::Empty;
    sh.play_row(1,0,vec![3,1,2]);
    assert!(sh.restored && !sh.playback.playing && !sh.playback.ended);
    assert!(sh.collection.plays.is_empty());
    assert!(matches!(api.0.lock().unwrap().as_slice(),[Command::Select(_)]));
    state.set_media(sh.playback.media.clone());
    sh.poll_playback();
    sh.restore_wave_timing(44100,16,2,44100*693);
    sh.seek_sec(16);
    for _ in 0..6 {sh.toggle_play();sh.poll_playback();}
    assert_eq!(sh.queue,[3,1,2]);
    assert_eq!(sh.playback.track_index(),Some(1));
    assert_eq!(sh.playback.pos,44100*16);
    sh.device.jacks=Jacks::Balanced;
    sh.poll_playback();
    assert_eq!(api.0.lock().unwrap().len(),1);
    assert!(!sh.playback.playing);
    sh.toggle_play();
    assert_eq!(sh.pending_seek.map(|p|p.0),Some(16));
    assert!(matches!(api.0.lock().unwrap().as_slice(),[Command::Select(_),Command::Play{..}]));
}

#[test]
fn output_failure_does_not_consume_queue_or_lose_cue_offset() {
    let mut sh=fixture();
    let state=Arc::new(SharedState::new());
    sh.attach_playback(Arc::new(OutputRecorder::default()),state.clone());
    sh.device.jacks=Jacks::Phones;
    sh.play_track(1);
    sh.play_next=Some(3);
    sh.pending_seek=None;
    state.set_media(sh.playback.media.clone());
    state.set_progress(556546,1500000,1000);
    state.output_stopped();
    for _ in 0..12 {
        sh.poll_playback();
        assert!(!sh.playback.ended && !sh.playback.playing);
    }
    assert_eq!(sh.play_next,Some(3));
    assert_eq!(sh.playback.pos,35000);
    sh.device.jacks=Jacks::Empty;
    sh.toggle_play();
    assert!(sh.restored);
    sh.device.jacks=Jacks::Phones;
    sh.toggle_play();
    assert_eq!(sh.pending_seek.map(|p|p.0),Some(35));
}

#[test]
fn detached_direct_file_retries_same_uri_not_library() {
    let mut sh=fixture();
    sh.device.jacks=Jacks::Empty;
    let path="/usb/1.ape";
    let meta=MediaMeta{id:MediaId::Uri(path.into()),kind:MediaKind::Local,
        art_key:path.into(),title:"1".into(),artist:String::new(),ext:"APE".into()};
    sh.play_source(Box::new(FileSource::new(path)),meta);
    assert!(sh.restored && !sh.playback.playing);
    sh.device.jacks=Jacks::Phones;
    sh.toggle_play();
    assert_eq!(sh.direct_file(),Some(path));
    assert!(sh.playback.playing);
}

#[test]
fn wireless_per_peer_volume_and_safe_wired_return(){
    let mut h=fixture();
    h.vol=14;
    h.device.jacks=Jacks::Empty;
    let peer=|m:&str|crate::media::Wireless{mac:m.into(),codec:"AAC".into(),rate:48000,bits:16,path:"/test".into()};
    assert!(h.output_blocked());
    h.change_output(Some(peer("00:11:22:33:44:55")));
    assert!(!h.output_blocked());
    assert_eq!(h.vol,6);
    h.set_vol(19);
    assert_eq!(h.wired_volume(),14);
    assert!(h.persist_text().contains("vol=14\nvolume_role=po"));
    h.change_output(Some(peer("00:11:22:33:44:66")));
    assert_eq!(h.vol,6);
    h.change_output(Some(peer("00:11:22:33:44:55")));
    assert_eq!(h.vol,19);
    assert_eq!(h.bt_format(),"AAC · 48 kHz");
    h.prefs.set("digital",10);
    h.set_vol(50);assert_eq!(h.vol,10);
    h.change_output(None);
    assert!(h.output_blocked());assert_eq!(h.vol,14);
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn snapshot_idle_retries_are_bounded_and_recover_without_input() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Settings);
    h.mem_available_kb = Some(18 * 1024);
    let mut font = Text::load().unwrap();
    font.set_glyph_budget(0);
    h.prepare_idle(&mut font, 10);
    assert!(h.home_snap.is_some() && h.home_retry.is_some());
    let hits = font.pending_hits();
    assert!(hits > 0);
    for t in 11..160 {
        h.prepare_idle(&mut font, t);
    }
    assert_eq!(font.pending_hits(), hits);
    font.set_glyph_budget(u32::MAX);
    h.prepare_idle(&mut font, 160);
    h.prepare_idle(&mut font, 310);
    assert!(h.home_retry.is_none() && h.home_deck_ready());

    // Use Settings here because Library changes the glyph budget internally.
    // A permanent stall gets one fallback, never a full redraw on every tick.
    font.set_glyph_budget(0);
    h.now = 400;
    h.cache_snapshot(Route::Settings, &mut font);
    assert!(h.snap_retry.iter().any(|(r, _)| *r == Route::Settings));
    h.now = 550;
    h.cache_snapshot(Route::Settings, &mut font);
    let stalled = font.pending_hits();
    for t in (560..3000).step_by(10) {
        h.now = t;
        h.cache_snapshot(Route::Settings, &mut font);
    }
    assert_eq!(font.pending_hits(), stalled);
    font.set_glyph_budget(u32::MAX);
    h.set_dark(!h.th.dark);
    for t in [3010, 3160] {
        h.now = t;
        h.cache_snapshot(Route::Settings, &mut font);
    }
    assert!(h.snap_cache.iter().any(|(r, _)| *r == Route::Settings));
    assert!(h.snap_retry.is_empty());
}

#[test]
#[ignore = "requires R3_FONT"]
fn cold_app_snapshot_has_every_pixel_before_the_first_worker_poll() {
    let path = std::env::var("R3_FONT").unwrap();
    for dark in [true, false] {
        for route in [Route::Settings, Route::Library] {
            let paint = |worker| {
                let mut h = fixture();
                h.set_dark(dark);
                h.retire_app(route);
                Arc::make_mut(&mut h.tracks)[0].title = "繁星与海・あの夏へ".to_owned();
                let mut text = Text::load_with_worker(&path, worker).unwrap();
                if worker {
                    h.prepare_first_labels(&mut text);
                    // Don't poll: a queued result cannot paint the first snapshot.
                    assert!(text.async_waiting());
                }
                h.render_snapshot(route, &mut text);
                assert_eq!(text.pending_hits(), 0, "{route:?}");
                h.snap.take().unwrap()
            };
            let expected = paint(false);
            let first = paint(true);
            assert_eq!(expected.len(), first.len());
            assert_eq!(expected.iter().zip(&first).position(|(a,b)| a != b), None,
                       "{route:?} dark={dark}: first snapshot has different pixels");
        }
    }
}

#[test]
fn cold_start_pages_overwrite_every_pixel_of_recycled_storage() {
    for r in [Route::Settings, Route::Library] {
        for mut h in [Shell::new(), fixture()] {
            let mut f = Text::load().unwrap();
            h.retire_app(r);
            assert!(!h.resident(r));
            let mut frame = vec![0xdeadbeef; (W * H) as usize];
            h.draw_snapshot_into(r, &mut f, &mut frame);
            assert!(frame.iter().all(|&pixel| pixel >> 24 == 0), "{r:?} left stale pixels");
        }
    }
}

#[test]
fn snapshot_launch_always_has_a_backdrop_after_invalidation() {
    let mut h = fixture();
    h.lock = 0;
    h.mem_available_kb = Some(18 * 1024);
    let mut font = Text::load().unwrap();
    h.preview_launch(Route::Settings, 350);
    h.render_home_snapshot(&mut font);
    h.invalidate_home();
    let mut frame = vec![0; (W * H) as usize];
    h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, 16);
    assert!(h.home_snap.is_some() && h.home_dim_snap.is_some());
}

#[test]
fn snapshot_library_and_home_settle_with_the_font_worker() {
    let mut h = fixture();
    // Idle warmup is restricted to an already opened browser.
    h.with_app(Route::Library, |_, _| ());
    h.lock = 0;
    h.preview_route(Route::Home);
    h.mem_available_kb = Some(18 * 1024);
    let mut font = Text::load().unwrap();
    let mut frame = vec![0; (W * H) as usize];
    let mut dirty = true;
    for now in (0..8000).step_by(16) {
        let completed = font.pump_async();
        if dirty || completed > 0 || font.take_sync_retry() || h.frame_due(now) {
            h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, now);
            font.keep_pending_jobs();
            dirty = font.take_pending_touched() && !font.async_waiting();
        } else {
            h.prepare_idle(&mut font, now);
        }
        if h.home_deck_ready() && h.home_snap.is_some() && h.home_retry.is_none()
            && h.snap_cache.iter().any(|(r, _)| *r == Route::Library)
        {
            assert!(h.snap_retry.is_empty());
            return;
        }
        if font.async_waiting() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    panic!("snapshots did not settle: deck={}, home_pending={}, retry_count={}, jobs={}",
        h.home_deck_ready(), h.home_retry.is_some(), h.snap_retry.len(), font.async_waiting());
}

#[test]
#[ignore = "requires R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn snapshot_locked_idle_refreshes_changed_cards_and_retries_settings_before_launch() {
    let mut h = fixture();
    h.with_app(Route::Settings, |_, _| ());
    h.preview_route(Route::Home);
    h.lock = 1024;
    h.mem_available_kb = Some(18 * 1024);
    assert!(h.restore_grid("v2 10 10 3 2 1 4 12 12 13 13 17 17"));
    let mut font = Text::load().unwrap();
    h.prepare_idle(&mut font, 10);
    assert!(h.home_deck_ready());
    h.device.time = "09:35".into();
    assert!(h.apps.iter().flatten().any(|a| a.deck_stale(&h)));
    h.prepare_idle(&mut font, 2210);
    assert!(!h.apps.iter().flatten().any(|a| a.deck_stale(&h)));
    font.set_glyph_budget(0);
    h.prepare_idle(&mut font, 2410);
    assert!(h.snap_retry.iter().any(|(r, _)| *r == Route::Settings));
    font.set_glyph_budget(u32::MAX);
    h.mem_available_kb = Some(11 * 1024);
    h.prepare_idle(&mut font, 2610);
    assert!(h.snap_cache.is_empty());
    h.mem_available_kb = Some(18 * 1024);
    for t in [2810, 3010] {
        h.prepare_idle(&mut font, t);
    }
    h.lock = 0;
    h.start_surface_open(Route::Settings, 3200);
    assert!(h.take_prefetch().is_none());
    assert_eq!(h.snap_route, Some(Route::Settings));
    assert!(h.surface.unwrap().anim.is_some());
}

#[test]
fn snapshot_locked_idle_warms_settings_and_about_with_the_font_worker() {
    let mut h = fixture();
    h.with_app(Route::Settings, |_, _| ());
    h.preview_route(Route::Home);
    h.lock = 1024;
    h.mem_available_kb = Some(18 * 1024);
    let mut font = Text::load().unwrap();
    if !font.can_prepare() { return; } // Synchronous test runs have no worker.
    h.precompute_home(&mut font);
    let mut frame = vec![0; (W * H) as usize];
    for now in (2000..42000).step_by(200) {
        if font.pump_async() > 0 || font.take_sync_retry() {
            h.draw(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font, now);
            font.keep_pending_jobs();
        } else {
            h.prepare_idle(&mut font, now);
        }
        if h.snap_cache.iter().any(|(r, _)| *r == Route::Settings)
            && font.text_ready("关于本机", 52.) && font.text_ready("序列号", 22.)
        {
            assert!(h.home_retry.is_none());
            assert_eq!(h.lock, 1024);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    panic!("locked idle failed to warm Settings and About");
}

#[test]
#[ignore = "needs R3_FONT and synchronous glyphs"]
fn control_volume_drag_matches_full_render_on_both_surfaces() {
    check_control_drag(true, false);
}

#[test]
#[ignore = "needs R3_FONT and synchronous glyphs"]
fn control_brightness_drag_matches_full_render_on_both_surfaces() {
    check_control_drag(false, false);
    check_control_drag(false, true);
}

fn check_control_drag(volume: bool, line: bool) {
    let mut h = fixture();
    h.device.line = line;
    let y = if volume { 274 } else { 378 };
    h.lock = 0;
    h.preview_route(Route::Library);
    h.preview_playback(0, 0, 1200, 1000);
    let mut font = Text::load().unwrap();
    let stride = W as usize + 8;
    let size = stride * H as usize;
    let mut pages = seek_pages::SeekPages::default();
    let mut buffers = [vec![0xbaad; size], vec![0xbaad; size]];
    let mut reference = vec![0xbaad; size];
    h.capture_last_frame(&vec![0x315a; (W*H) as usize]);
    h.preview_sheet(1024);
    h.down(60, y, 1000);
    for (i, x) in [150,250,440,450,30,95,70,200,180,330,410,350,370,360,200,55,150,390].into_iter().enumerate() {
        let now = 1016 + i as u64 * 16;
        let page = i % 2;
        h.mv(x, y, now);
        assert!(matches!(h.drag, Drag::Slide { vol, active: true, .. } if vol == volume));
        if i == 6 { h.playback.playing = false; }
        if i == 10 { h.preview_playback(1, 0, 1200, 1000); }
        if i == 14 {
            if volume { h.brightness = (h.brightness + 1).min(99); }
            else { h.vol = (h.vol + 1) % 100; }
        }
        let prev = pages.repaints;
        h.draw_frame(&mut Canvas::new(&mut buffers[page], stride, W, H), &mut font,
                     now, Some((page, &mut pages)));
        h.draw(&mut Canvas::new(&mut reference, stride, W, H), &mut font, now);
        assert!(buffers[page] == reference, "stale slider on frame {i}");
        assert_eq!(pages.repaints > prev, !matches!(i,0|1|6|7|10|11|14|15));
    }
    h.up(390,y,1300);
    h.draw_frame(&mut Canvas::new(&mut buffers[0],stride,W,H), &mut font,
                 1300, Some((0,&mut pages)));
    assert!(pages.slider_strip(0).is_none());
}

#[test]
fn lock_pull_reversed_over_play_does_not_fire_and_new_tap_still_works() {
    let mut h = fixture();
    let api = Arc::new(OutputRecorder::default());
    h.attach_playback(api.clone(),Arc::new(SharedState::new()));
    h.preview_playback(3, 22050, 441000, 44100);
    h.prefs.set("card",1);
    h.lock = 1024;
    h.down(240,576,100);
    h.mv(240,411,145);
    h.mv(240,576,209);
    h.up(240,576,216);
    h.tick_anims(580);
    assert!(api.0.lock().unwrap().is_empty() && h.lock == 1024);
    h.down(240,576,610);
    h.up(240,576,650);
    assert!(matches!(api.0.lock().unwrap().as_slice(),[Command::Toggle]) && h.lock == 1024);
}

#[test]
fn detail_seam_can_reverse_without_popping_the_page() {
    let mut h = fixture();
    h.lock = 0;
    h.preview_route(Route::Library);
    h.detail = Some(DetailSlide { route: Route::Library, dx: 210, frame: vec![],
        release: Some(Release::glide(210,W,24,100)) });
    h.tick_anims(165);
    let x = h.detail.as_ref().unwrap().dx;
    h.down(x,310,170);
    h.mv(x-35,310,195);
    assert_eq!(h.detail.as_ref().unwrap().dx,x-35);
    h.mv(120,310,240);
    h.mv(28,310,292);
    h.up(28,310,300);
    assert_eq!(h.detail.as_ref().unwrap().release.unwrap().to,0);
    h.tick_anims(700);
    assert!(h.detail.is_none() && h.route == Route::Library);
}

#[test]
#[ignore = "needs R3_FONT and R3_UX_GLYPH_ASYNC=0"]
fn mini_expansion_tracks_the_current_song_in_both_layouts_and_releases_scratch() {
    let mut font = Text::load().unwrap();
    let stride = W as usize+8;
    let mut buf = vec![0x12345678;stride*H as usize];
    for wide in [false,true] {
        let mut h = fixture();
        h.lock = 0;
        h.set_dark(!wide);
        h.prefs.set("layout",wide as i32);
        h.preview_route(Route::Library);
        h.preview_playback(3, 11025, 441000, 44100);
        h.set_cover("/other.flac".into(),vec![0xf07231;(ART_B*ART_B) as usize],(0,0));
        h.down(110,649,100);
        h.up(110,649,140);
        let mut prev = H;
        for time in (150..=475).step_by(13) {
            h.draw(&mut Canvas::new(&mut buf,stride,W,H),&mut font,time);
            if h.modal_p == 1024 { break; }
            assert_eq!(h.shared_track,Some(true));
            let p = h.modal_p;
            let y = h.player_top();
            assert!(y <= prev);
            prev = y;
            let size = lerp(62,if wide {364} else {332},p);
            let cx = lerp(18,if wide {58} else {74},p) + size/2;
            let cy = y + lerp(14,if wide {92} else {100},p) + size/2;
            assert_eq!(buf[cy as usize*stride+cx as usize],0xf07231);
        }
        assert!(h.route == Route::NowPlaying && h.shared_label.capacity()==0);
        h.preview_playback(0,0,441000,44100);
        h.close_player(500);
        h.draw(&mut Canvas::new(&mut buf,stride,W,H),&mut font,660);
        assert_eq!(h.shared_track,Some(true));
        assert!(h.art().unwrap().fallback.is_some());
        assert!(buf.chunks_exact(stride).all(|row|row[W as usize..].iter().all(|p|*p==0x12345678)));
        h.draw(&mut Canvas::new(&mut buf,stride,W,H),&mut font,950);
        assert!(h.route==Route::Library && h.shared_label.capacity()==0);
        h.preview_route(Route::Files);
        h.open_player(1000);
        h.draw(&mut Canvas::new(&mut buf,stride,W,H),&mut font,1160);
        assert_eq!(h.shared_track,Some(false));
        assert_eq!(h.player_top(),H/2);
    }
}

#[test]
fn cached_control_center_matches_two_pass_blend_on_padded_pages() {
    let mut h = fixture();
    let stride = (W+9) as usize;
    let src: Vec<Pixel> = (0..W*H).map(|i| (i as u32).wrapping_mul(0x9e3779b9)&0xffffff).collect();
    let mut expected = vec![0xdeadbeef;stride*H as usize];
    let mut result = expected.clone();
    for dark in [true,false] {
        h.set_dark(dark);
        for bottom in [false,true] {
            h.sheet_bottom = bottom;
            for p in [1,87,488,981,1024] {
                h.sheet_p = p;
                let strip = p != 87;
                let mut c = Canvas::new(&mut expected,stride,W,H);
                c.blit_rows(&src,W as usize,0,H);
                if strip { Shell::clear_frozen_chrome(&mut c,&src,0,0); }
                c.dim_rect(0,0,W,H,h.sheet_shade());
                c.rrect_alpha(0,h.sheet_rect().y-39,W,697,32,h.panel_color(),240);
                h.paint_sheet_base(&mut Canvas::new(&mut result,stride,W,H),&src,strip);
                assert!(expected==result,"dark={dark} bottom={bottom} p={p}");
            }
        }
    }
}
