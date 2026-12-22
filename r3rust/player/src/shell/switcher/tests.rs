use super::*;

fn shell(route: Route) -> Shell {
    let mut h = Shell::new();
    h.lock = 0;
    h.preview_route(route);
    h
}
fn pull(h: &mut Shell, t: u64) {
    h.down(240, 708, t);
    h.mv(240, 558, t + 80);
    h.tick_anims(t + 1180);
    assert!(h.switcher.pulling && !h.switcher.deck && !h.switcher.animating());
    assert!(h.switcher.cards.iter().all(|c| c.pose.label == 0));
    h.up(240, 558, t + 1200);
    h.tick_anims(t + 1600);
    assert!(h.switcher.deck);
}

#[test]
fn empty_pull_matches_full_wallpaper_sampling_with_padded_rows() {
    let mut h = shell(Route::Home);
    let (w, height, stride) = (W as usize, H as usize, W as usize + 9);
    let mut wall = vec![0; w * height];
    for paper in crate::shell::artwork::PAPER_IDS {
        h.prefs.set("paper", paper);
        apps::icons::wallpaper(
            &mut Canvas::new(&mut wall, w, W, H), &h, paper, 0, 0, W, H, 0,
        );
        let mut src = wall.clone();
        for (i, p) in src.iter_mut().enumerate() {
            if (i / w / 70 + i % w / 53) % 3 == 1 {
                *p ^= crate::canvas::WHITE;
            }
        }
        h.home_snap = Some(src);
        for k in [0, 1, 12, 110, 325, 444, 649, 650] {
            h.switcher.empty_scale = k;
            let mut frame = vec![53; stride * height];
            h.draw_empty_pull(&mut Canvas::new(&mut frame, stride, W, H));
            let src = h.home_snap.as_ref().unwrap();
            let dw = (W * (10000 - k) + 5000) as usize / 10000;
            let dh = (H * (10000 - k) + 5000) as usize / 10000;
            let left = (w - dw) / 2;
            let top = (height - dh) / 2;
            for (y, row) in frame.chunks_exact(stride).enumerate() {
                assert_eq!(&row[w..], &[53; 9]);
                for (x, &pixel) in row[..w].iter().enumerate() {
                    let mut expected = wall[y * w + x];
                    if (left..left + dw).contains(&x) && (top..top + dh).contains(&y) {
                        let sx = ((x - left) * w + w / 2) / dw;
                        let sy = ((y - top) * height + height / 2) / dh;
                        let pos = sy * w + sx;
                        if src[pos] != wall[pos] {
                            expected = src[pos];
                        }
                    }
                    assert_eq!(pixel, expected, "paper={paper} k={k} ({x},{y})");
                }
            }
        }
    }
}

fn six_cards() -> Switcher {
    let mut s = Switcher::default();
    for route in [Route::Books, Route::Files, Route::Library, Route::Clock,
                  Route::Settings, Route::NowPlaying] {
        s.remember(route, Route::Home, None, true);
        s.compact_distant(s.current);
        let n = s.current;
        let src: Vec<_> = (0..W * H)
            .map(|i| ((i / W + i % W / 48 + n as i32 * 119) & 65535) as Pixel)
            .collect();
        s.cards[n].thumb.capture(&src, CW, CH);
    }
    s
}

#[test]
fn idle_compaction_preserves_live_deck_and_keeps_music_direct() {
    let mut s = Switcher::default();
    let pixels = vec![0x334455; (W * H) as usize];
    for route in [Route::Library, Route::Settings] {
        s.remember(route, Route::Home, None, true);
        s.cards.last_mut().unwrap().thumb.capture(&pixels, CW, CH);
    }
    let full = (CW * CH) as usize * crate::canvas::PIXEL_BYTES;
    s.deck = true;
    s.compact_settings();
    assert_eq!(s.thumbnail_usage(), (2, 2 * full));
    s.reset();
    s.compact_settings();
    assert_eq!(s.cards[0].thumb.bytes(), full);
    assert!(s.cards[1].thumb.bytes() < full / 2);
    let compact = s.thumbnail_usage();
    s.compact_settings();
    assert_eq!(s.thumbnail_usage(), compact);
}

#[test]
fn flat_ui_previews_stay_within_the_six_card_budget() {
    let mut s = six_cards();
    let full = (CW * CH) as usize * crate::canvas::PIXEL_BYTES;
    assert_eq!(s.thumbnail_usage().0, 6);
    assert!(s.thumbnail_usage().1 <= 3 * full);
    for c in &s.cards[4..] {
        assert_eq!(c.thumb.bytes(), full);
    }
    s.trim();
    assert_eq!(s.thumbnail_usage(), (0, 0));
    assert_eq!(s.cards.len(), LIMIT);
}

#[test]
fn first_pull_defers_only_unused_preview_and_commits_the_same_pixels() {
    let mut f = Text::load().unwrap();
    let mut dst = vec![0; (W * H) as usize];
    let src: Vec<Pixel> = (0..W * H).map(|i| (i as u32 * 37) & 0xffffff).collect();
    for target in [None, Some(CW), Some(260), Some(230)] {
        let mut h = shell(Route::Settings);
        h.home_snap = Some(vec![0xaabbcc; dst.len()]);
        h.home_dim_snap = Some(vec![0x332211; dst.len()]);
        h.capture_last_frame(&src);
        h.down(240, 710, 100);
        h.mv(240, 675, 120);
        h.draw_switcher_at(&mut Canvas::new(&mut dst, W as usize, W, H), &mut f, 0);
        assert_eq!(h.switcher.pending_preview, Some(Route::Settings));
        assert_eq!(h.switcher.cards[0].thumb.bytes(), 0);
        let mut expected = WindowPreview::default();
        expected.capture(h.snap.as_ref().unwrap(), CW, CH);
        if let Some(width) = target {
            if width == 260 {
                // At width 280 we still sample only the original.
                h.mv(240, 510, 145);
                h.draw_switcher_at(&mut Canvas::new(&mut dst, W as usize, W, H), &mut f, 0);
                assert_eq!(h.switcher.pending_preview, Some(Route::Settings));
            }
            h.mv(240, 710 - (W - width), 160);
            assert_eq!(h.switcher.cards[0].pose.rect.w, width);
            h.draw_switcher_at(&mut Canvas::new(&mut dst, W as usize, W, H), &mut f, 0);
        } else {
            h.up(240, 675, 135);
            h.down(240, 675, 150);
        }
        assert!(h.switcher.pending_preview.is_none());
        assert!(h.switcher.cards[0].thumb == expected);
    }
}

#[test]
fn pressure_after_restoring_preserves_recent_previews_and_accounts_for_bytes() {
    let mut h = shell(Route::Settings);
    let mut font = Text::load().unwrap();
    let mut pixels = vec![0; (W * H) as usize];
    for (i, route) in [Route::Clock, Route::Library, Route::Settings].into_iter().enumerate() {
        h.preview_route(route);
        h.record_current(true);
        h.mem_available_kb = Some(8 * 1024);
        pixels.fill(i as Pixel + 1);
        h.capture_last_frame(&pixels);
        h.capture_card(route, &mut font);
        h.finish_preview();
    }
    let full = (CW * CH) as usize * crate::canvas::PIXEL_BYTES;
    assert!(h.switcher.thumbnail_usage().1 <= full * 5 / 2);
    h.maybe_trim_memory(2000);
    assert_eq!(h.switcher.thumbnail_usage().0, 3);
    let before = h.switcher.thumbnail_usage().1;
    let freed = h.switcher.trim_pressure(7500);
    assert_eq!(before - freed, h.switcher.thumbnail_usage().1);
    assert!(h.switcher.thumbnail_usage().1 <= full * 3 / 2);
    assert!(h.switcher.cards[1..].iter().all(|c| c.thumb.bytes() > 0));
    h.switcher.trim_pressure(6900);
    assert_eq!(h.switcher.thumbnail_usage(), (0, 0));
    assert_eq!(h.switcher.cards.len(), 3);
}

#[test]
fn every_visible_neighbour_keeps_its_icon_without_a_title_or_snapshot() {
    let mut h = shell(Route::Home);
    h.switcher = six_cards();
    h.switcher.deck = true;
    h.switcher.blur = 255;
    h.home_snap = Some(vec![0; (W * H) as usize]);
    let mut font = Text::load().unwrap();
    for trim in [false, true] {
        if trim {
            h.switcher.trim();
        }
        for position in [4 * STEP, 4 * STEP - STEP / 2] {
            h.switcher.position = position;
            h.switcher.layout(false);
            let mut frame = vec![0; (W * H) as usize];
            h.draw_switcher(&mut Canvas::new(&mut frame, W as usize, W, H), &mut font);
            let mut visible = 0;
            for card in &h.switcher.cards {
                let p = card.pose;
                let (x, y) = (p.rect.x + 6, p.rect.y - 44);
                if x < 0 || x + 34 > W || p.label != 0 { continue; }
                visible += 1;
                assert_eq!(p.badge, 255);
                let painted = (y..y + 34).map(|row| {
                    frame[(row * W + x) as usize..][..34].iter().filter(|&&v| v != 0).count()
                }).sum::<usize>();
                assert!(painted > 500, "missing icon at {x},{y}");
            }
            assert!(visible >= 2);
        }
    }
}

#[test]
fn entering_with_packed_settings_matches_full_composition() {
    let mut h = shell(Route::Home);
    let mut font = Text::load().unwrap();
    h.home_snap = Some(vec![0x226633; (W * H) as usize]);
    h.home_dim_snap = Some(vec![0x445588; (W * H) as usize]);
    for (i, route) in [Route::Clock, Route::Settings, Route::Library].into_iter().enumerate() {
        h.switcher.remember(route, Route::Home, None, true);
        let pixels = vec![0x112233 * (i as Pixel + 1); (W * H) as usize];
        h.switcher.cards[i].thumb.capture(&pixels, CW, CH);
    }
    h.switcher.compact_settings();
    h.down(244, 710, 100);
    h.mv(244, 478, 406);
    h.up(244, 478, 616);
    let stride = W as usize + 5;
    for elapsed in [1, 32, 64, 100, 155, 202, 234, 275, 310, 339] {
        h.tick_anims(616 + elapsed);
        assert!(matches!(h.switcher.transition, Some((_, Goal::Deck))));
        let mut actual = vec![0x987654; stride * H as usize];
        let mut reference = actual.clone();
        let mut c = Canvas::new(&mut reference, stride, W, H);
        h.draw_backdrop(&mut c, h.switcher.blur, None, h.switcher.slot);
        for card in &h.switcher.cards {
            h.draw_card(&mut c, &mut font, card, 23, None);
        }
        h.draw_switcher_at(&mut Canvas::new(&mut actual, stride, W, H), &mut font, 23);
        if let Some(i) = reference.iter().zip(&actual).position(|(a,b)| a != b) {
            panic!("entry {elapsed}ms mismatch ({},{})", i % stride, i / stride);
        }
    }
}

#[test]
fn deck_exit_with_taller_fading_card_matches_unculled_composition() {
    let mut h = shell(Route::Home);
    let mut font = Text::load().unwrap();
    let pixels: Vec<_> = (0..W*H)
        .map(|i| if i%W < 362 { 0x315372 } else { i as u32 * 41 })
        .collect();
    h.home_dim_snap = Some(pixels.iter().rev().copied().collect());
    for (i, route) in [Route::Settings, Route::Library].into_iter().enumerate() {
        h.switcher.remember(route, Route::Home, None, true);
        h.switcher.cards[i].thumb.capture(&pixels, CW, CH);
    }
    h.home_snap = Some(pixels);
    h.switcher.compact_settings();
    assert!(h.switcher.cards[0].thumb.raw().is_none());
    h.switcher.deck = true;
    h.switcher.position = STEP;
    h.switcher.blur = 255;
    h.switcher.layout(false);
    h.down(239, 653, 100);
    h.up(239, 653, 160);
    let stride = W as usize + 7;
    let mut clipped = false;
    for elapsed in [0, 2, 6, 12, 16, 24, 32, 48, 64, 88, 112, 160, 200] {
        h.tick_anims(160 + elapsed);
        let s = &h.switcher;
        assert!(matches!(s.transition, Some((_, Goal::Home))));
        let (behind, front) = (s.cards[0].pose, s.cards[1].pose);
        clipped |= behind.alpha > 0 && behind.alpha < 255 && behind.rect.h > front.rect.h
            && behind.rect.x + behind.rect.w > front.rect.x;
        let mut actual = vec![0xdeadbeef; stride * H as usize];
        let mut reference = actual.clone();
        let mut c = Canvas::new(&mut reference, stride, W, H);
        h.draw_backdrop(&mut c, s.blur, None, s.slot);
        for card in &s.cards {
            h.draw_card(&mut c, &mut font, card, 23, None);
        }
        h.draw_switcher_at(&mut Canvas::new(&mut actual, stride, W, H), &mut font, 23);
        if let Some(i) = reference.iter().zip(&actual).position(|(a,b)| a != b) {
            panic!("exit {elapsed}ms mismatch ({},{})", i % stride, i / stride);
        }
    }
    assert!(clipped);
}

#[test]
fn returning_to_icon_skips_only_pixels_the_window_will_replace() {
    let mut h = shell(Route::Library);
    let mut f = Text::load().unwrap();
    h.record_current(true);
    let pixels: Vec<Pixel> = (0..W * H).map(|i| (i as u32 * 47) & 0xffffff).collect();
    h.home_dim_snap = Some(pixels.iter().rev().copied().collect());
    h.home_snap = Some(pixels.clone());
    h.switcher.cards[0].thumb.capture(&pixels, CW, CH);
    let stride = W as usize + 3;
    let slot = Rect { x: 60, y: 477, w: 120, h: 120 };
    h.switcher.slot = Some(slot);
    h.switcher.pulling = true;
    for width in [168, CW, 458] {
        let window = Rect { x: 240 - width / 2, y: 60, w: width, h: width * 3 / 2 };
        for p in [1024, 720, 420, 419, 312, 160, 70, 0] {
            let mut pose = Pose::window(backdrop::shape(slot, window, p));
            pose.reveal = p;
            h.switcher.cards[0].pose = pose;
            h.switcher.blur = 255 - (1024 - p) * (1024 - p) * 255 / (1024 * 1024);
            let mut actual = vec![0xdeadbeef; stride * H as usize];
            let mut reference = actual.clone();
            let mut c = Canvas::new(&mut reference, stride, W, H);
            h.draw_backdrop(&mut c, h.switcher.blur, None, Some(slot));
            h.draw_card(&mut c, &mut f, &h.switcher.cards[0], 23, None);
            h.draw_switcher_at(&mut Canvas::new(&mut actual, stride, W, H), &mut f, 23);
            if let Some(i) = reference.iter().zip(&actual).position(|(a,b)| a != b) {
                panic!("width={width} p={p} pixel=({}, {})", i % stride, i / stride);
            }
        }
    }
}

#[test]
fn restoring_window_matches_unculled_composition() {
    let mut h = shell(Route::Home);
    h.switcher = six_cards();
    h.switcher.deck = true;
    h.switcher.blur = 255;
    h.home_snap = Some(vec![712; (W * H) as usize]);
    h.home_dim_snap = h.home_snap.clone();
    let mut font = Text::load().unwrap();
    let stride = W as usize + 9;
    for position in [0, STEP + 70, STEP * 4, STEP * 5 + 89] {
        h.switcher.position = position;
        h.switcher.layout(false);
        h.switcher.exit(Goal::App(Route::Settings), None, 100);
        for t in [0, 160, 420, 780, 1024] {
            for card in &mut h.switcher.cards {
                card.pose = card.start.between(card.end, t);
            }
            let mut frame = vec![53; stride * H as usize];
            let mut reference = frame.clone();
            let mut c = Canvas::new(&mut reference, stride, W, H);
            c.blit(h.home_snap.as_ref().unwrap(), W as usize);
            for card in &h.switcher.cards {
                h.draw_card(&mut c, &mut font, card, 29, None);
            }
            h.draw_switcher_at(&mut Canvas::new(&mut frame, stride, W, H), &mut font, 29);
            if let Some(i) = reference.iter().zip(&frame).position(|(a, b)| a != b) {
                panic!("position={position} t={t} pixel=({}, {})", i % stride, i / stride);
            }
        }
    }
}

#[test]
fn straight_lift_never_paints_a_neighbour_and_lateral_intent_is_reversible() {
    let mut h = shell(Route::Library);
    h.record_current(true);
    h.preview_route(Route::Settings);
    h.down(240,708,100);
    for (x, y, t) in [(238,678,118),(255,612,142),(260,554,166)] {
        h.mv(x,y,t);
        assert_eq!(h.switcher.cards[0].pose.alpha,0);
    }
    h.mv(355,554,179);
    assert_eq!(h.switcher.cards[0].pose.alpha,255);
    h.mv(246,530,201);
    assert_eq!(h.switcher.cards[0].pose.alpha,0);
    h.up(246,530,202);
    let mut blur=255;
    for t in (202..622).step_by(13) {
        h.tick_anims(t);
        let s=&h.switcher;
        assert!(!s.deck && s.blur<=blur);
        assert_eq!(s.cards[0].pose.alpha,0);
        assert_eq!(s.cards[1].pose.alpha,255);
        blur=s.blur;
    }
    assert!(blur<5);
    h.tick_anims(630);
    assert_eq!(h.route,Route::Home);
}

#[test]
fn deck_exits_land_the_centred_card_without_reordering() {
    for bottom in [true,false] {
        let mut h=shell(Route::Clock);
        h.record_current(true);
        h.preview_route(Route::Library);
        h.record_current(true);
        h.preview_route(Route::Settings);
        pull(&mut h,100);
        let start=h.switcher.cards[1].pose.rect;
        if bottom {
            h.down(240,708,2000);
            h.mv(240,620,2050);
            assert!(h.switcher.blur<255 && h.switcher.cards[1].pose.rect.w<start.w);
            h.mv(240,708,2090);
            assert!(h.switcher.cards[1].pose.rect==start && h.switcher.blur==255);
            h.mv(240,620,2130);
            h.up(240,620,2150);
        } else {
            h.down(240,658,2110);
            h.up(240,658,2150);
        }
        assert_eq!(h.switcher.current,1);
        let slot=h.switcher.slot.unwrap();
        assert!(slot==h.app_origin(Route::Library));
        h.tick_anims(2260);
        let cards=&h.switcher.cards;
        assert_eq!((cards[0].pose.alpha,cards[2].pose.alpha),(0,0));
        assert!(cards[1].pose.rect.w<start.w && cards[1].pose.alpha==255);
        h.tick_anims(2600);
        assert_eq!(h.route,Route::Home);
        assert_eq!(h.switcher.cards.iter().map(|c|c.route).collect::<Vec<_>>(),
            [Route::Clock,Route::Library,Route::Settings]);
    }
}

#[test]
fn grabbing_a_launch_preserves_the_tile_and_desktop_at_zero_displacement() {
    let mut h=shell(Route::Settings);
    h.preview_launch(Route::Settings,231);
    let surface=h.surface.take().unwrap();
    h.route=surface.route;
    h.start_pull(Some(surface));
    h.switch_move(0,0,100);
    let s=&h.switcher;
    assert!(s.cards[0].pose.rect==surface.window());
    assert_eq!(s.cards[0].pose.reveal,surface.p);
    assert_eq!(s.blur,backdrop::blur(surface.p));
    h.switch_move(0,-165,200);
    assert_eq!(h.switcher.cards[0].pose.reveal,1024);
}

#[test]
fn hold_survives_finger_drift_and_the_final_lift_sample() {
    for tail_y in [541, 575] {
        let mut h = shell(Route::Library);
        h.down(240, 708, 1000);
        h.mv(240, 558, 1080);
        h.mv(249, 565, 1120);
        h.mv(234, 550, 1160);
        h.tick_anims(1200);
        assert!(h.switcher.pulling && !h.switcher.deck && !h.switcher.animating());
        // The touch controller can deliver a final position and UP together.
        h.mv(238, tail_y, 1220);
        h.up(238, tail_y, 1220);
        h.tick_anims(1600);
        assert!(h.switcher.deck, "lift y={tail_y}");
    }
}

#[test]
fn slowing_to_a_short_pause_opens_deck_but_a_flick_goes_home() {
    let mut h = shell(Route::Clock);
    h.down(240, 708, 100);
    h.mv(240, 651, 130);
    h.mv(240, 572, 160);
    h.mv(240, 558, 180);
    h.mv(240, 553, 198);
    h.mv(240, 550, 222);
    h.up(240, 550, 255);
    h.tick_anims(700);
    assert!(h.switcher.deck);

    // Even a sparse report with no measurable velocity needs actual dwell.
    for last in [145, 230] {
        let mut h = shell(Route::Clock);
        h.down(240, 708, 100);
        h.mv(240, 550, last);
        h.up(240, 550, last);
        h.tick_anims(750);
        assert_eq!(h.route, Route::Home);
        assert!(!h.switcher.active());
    }
}

#[test]
fn returning_to_the_bottom_cancels_an_armed_hold() {
    let mut h = shell(Route::Settings);
    h.down(240, 708, 1000);
    h.mv(240, 558, 1080);
    h.tick_anims(1300);
    h.mv(240, 675, 1320);
    h.up(240, 675, 1340);
    h.tick_anims(1800);
    assert_eq!(h.route, Route::Settings);
    assert!(!h.switcher.active());
}

#[test]
fn tapping_middle_card_promotes_it_only_after_restore_and_keeps_other_order() {
    let order = |h: &Shell| h.switcher.cards.iter().map(|c| c.route).collect::<Vec<_>>();
    let mut h = shell(Route::Library);
    h.record_current(true);
    h.preview_route(Route::Clock);
    h.record_current(true);
    h.preview_route(Route::Settings);
    pull(&mut h, 100);
    h.down(200, 300, 1800);
    h.up(200, 300, 1850);
    h.tick_anims(1970);
    assert_eq!(order(&h), [Route::Library, Route::Clock, Route::Settings]);
    h.tick_anims(2300);
    assert_eq!(h.route, Route::Clock);
    assert_eq!(order(&h), [Route::Library, Route::Settings, Route::Clock]);
    pull(&mut h, 2400);
    assert_eq!(order(&h), [Route::Library, Route::Settings, Route::Clock]);
    assert_eq!(h.switcher.cards[1].pose.rect.x, 78);
    assert_eq!(h.switcher.cards[2].pose.rect.x, 360);
}

#[test]
fn stationary_hold_keeps_ownership_and_wakes_on_move_or_release() {
    let mut h = shell(Route::Clock);
    h.down(240, 708, 1000);
    h.mv(240, 558, 1080);
    assert!(!h.stationary_window(1143));
    assert!(h.stationary_window(1144) && h.needs_frame(1144));
    assert!(!h.frame_due(1280) && !h.switcher.deck);
    h.mv(240, 548, 1300);
    assert!(!h.stationary_window(1300));
    assert!(h.stationary_window(1550));
    h.up(240, 548, 1551);
    assert!(!h.stationary_window(1551) && h.frame_due(1551));
    h.tick_anims(2000);
    assert!(h.switcher.deck);
}

#[test]
fn empty_home_shrinks_without_entering_switcher_and_can_be_regrabbed() {
    let mut h = shell(Route::Home);
    h.down(240, 708, 1);
    h.mv(240, 627, 78);
    assert_eq!(h.switcher.empty_scale, 325);
    h.up(240, 627, 2000);
    h.tick_anims(2050);
    let k = h.switcher.empty_scale;
    assert!(k > 0 && k < 325);
    h.down(240, 708, 2051);
    h.mv(240, 690, 2068);
    assert!(h.switcher.empty_scale > k);
    h.cancel_touch();
    h.tick_anims(2400);
    assert!(!h.switcher.active() && h.switcher.cards.is_empty());
    assert_eq!(h.route, Route::Home);
}
#[test]
fn pause_commits_on_release_only_and_deep_pull_cancels_pending_hold() {
    let mut h = shell(Route::Library);
    h.down(240, 708, 1);
    h.mv(240, 558, 51);
    assert_eq!(h.switcher.cards[0].pose.rect.w, 330);
    h.mv(240, 390, 400);
    h.up(240, 390, 1000);
    h.tick_anims(1500);
    assert_eq!(h.route, Route::Home);
    pull(&mut h, 2000);
    assert_eq!(h.switcher.cards[0].pose.rect.x, 78);
    h.down(240, 708, 3700);
    h.mv(240, 300, 3850);
    h.up(240, 300, 3900);
    h.tick_anims(4400);
    assert!(!h.switcher.active() && h.recent_contains(Route::Library));
}
#[test]
fn quick_switch_round_trip_preserves_order_and_center_chooses_left_neighbour() {
    let mut h = shell(Route::Library);
    h.record_current(true);
    h.preview_route(Route::Settings);
    for (t, dir, r) in [(10, 1, Route::Library), (600, -1, Route::Settings)] {
        h.down(240, 708, t);
        h.mv(240 + dir * 8, 708, t + 8);
        h.mv(240 + dir * 165, 708, t + 100);
        h.up(240 + dir * 165, 708, t + 108);
        h.tick_anims(t + 500);
        assert_eq!(h.route, r);
    }
    pull(&mut h, 1200);
    let s = &h.switcher;
    assert_eq!(s.cards.len(), 2);
    assert_eq!(s.cards[0].route, Route::Library);
    assert_eq!(s.cards[0].pose.rect.x, 78);
    assert_eq!(s.cards[1].pose.rect.x, 360);
    h.down(400, 300, 3000);
    h.up(400, 300, 3050);
    h.tick_anims(3450);
    assert_eq!(h.route, Route::Settings);
    assert!(!h.switcher.active());
}
#[test]
fn player_survives_collapse_and_unlinks_a_dismissed_origin_on_power_interrupt() {
    let mut h = shell(Route::Library);
    h.open_player(10);
    h.tick_anims(600);
    h.close_player(700);
    h.tick_anims(1300);
    assert_eq!(h.route, Route::Library);
    assert!(h.recent_contains(Route::NowPlaying));
    h.open_player(1400);
    h.tick_anims(2000);
    h.from_player(Route::Settings, 27, 2100);
    h.record_current(true);
    h.switcher.cards.retain(|c| c.route != Route::Library);
    h.dismiss_recent(Route::Library);
    h.open_power();
    h.power = None;
    h.return_player();
    assert_eq!(h.modal_from, Route::Home);
    assert!(!h.player_can_collapse() && !h.resident(Route::Library));
}

#[test]
fn closing_library_reclaims_its_window_without_restarting_it_for_widgets() {
    let mut h = shell(Route::Home);
    h.set_tracks(vec![Track::from_path("/song.flac")]);
    h.preview_playback(0, 42_000, 180_000, 1000);
    h.queue = vec![0];
    h.mem_available_kb = Some(18 * 1024);
    let mut font = Text::load().unwrap();
    h.precompute_home(&mut font);
    assert_eq!(h.apps.iter().flatten().count(), 1);
    h.preview_route(Route::Library);
    h.with_app(Route::Library, |_, h| {
        assert!(h.with_app(Route::Library, |_, _| ()).is_none());
    });
    h.capture_last_frame(&vec![0; (W * H) as usize]);
    h.record_current(true);
    h.preview_route(Route::NowPlaying);
    h.modal_from = Route::Library;
    h.with_app(Route::NowPlaying, |_, _| ());
    pull(&mut h, 100);
    h.down(200, 400, 1800);
    h.mv(200, 185, 1890);
    h.up(200, 185, 1900);
    h.tick_anims(2400);
    h.maybe_trim_memory(2400);
    assert!(h.retired.is_empty() && !h.resident(Route::Library));
    assert!(!h.has_frame(Route::Library) && h.resident(Route::NowPlaying));
    assert_eq!(h.switcher.cards[0].from, Route::Home);
    h.down(240, 658, 2500);
    h.up(240, 658, 2530);
    h.tick_anims(3100);
    let mut pixels = vec![0; (W * H) as usize];
    let mut c = Canvas::new(&mut pixels, W as usize, W, H);
    h.draw_track_thumbnail(&mut c, 0, 10, 10, 64);
    for t in [3200, 3600, 4200] {
        h.poll_assets();
        h.prepare_idle(&mut font, t);
    }
    h.lock_now(5000);
    h.draw(&mut c, &mut font, 5010);
    h.prepare_idle(&mut font, 5300);
    assert!(!h.resident(Route::Library));
    assert!(!h.snap_cache.iter().any(|(r, _)| *r == Route::Library));
    assert!(h.playback.playing && h.playback.pos == 42_000 && h.queue == [0]);
    assert_eq!(h.with_app(Route::Library, |app, _| app.depth()), Some(0));
}

#[test]
fn pressure_reclaims_inactive_views_without_dismissing_or_stopping_audio() {
    let mut h = shell(Route::Home);
    h.playback.playing = true;
    h.queue = vec![1, 0];
    for route in [Route::NowPlaying, Route::Library, Route::Clock] {
        h.with_app(route, |_, _| ());
        h.switcher.remember(route, Route::Home, None, true);
    }
    h.mem_available_kb = Some(8 * 1024);
    h.maybe_trim_memory(3100);
    assert!(h.resident(Route::Clock) && h.resident(Route::Home));
    assert!(!h.resident(Route::NowPlaying) && !h.resident(Route::Library));
    assert!(h.playback.playing && h.queue == [1, 0]);
    assert!(h.recent_contains(Route::NowPlaying) && h.recent_contains(Route::Library));
}

#[test]
fn only_committing_the_player_card_dismissal_stops_the_session() {
    assert_ne!(identity(Route::NowPlaying).0, identity(Route::Library).0);
    for (first, second) in [(Route::Library, Route::NowPlaying), (Route::NowPlaying, Route::Library)] {
        let mut h = shell(first);
        h.tracks = Arc::new(vec![Track::from_path("/song.flac")]);
        h.preview_playback(0, 42_000, 180_000, 1000);
        h.queue = vec![0];
        h.record_current(true);
        h.preview_route(second);
        pull(&mut h, 100);

        // The left neighbour is centred. Neither a cancelled swipe nor
        // pulling the card back down should affect playback.
        h.down(200, 400, 1800);
        h.mv(200, 180, 1880);
        h.cancel_touch();
        h.tick_anims(2300);
        h.down(200, 400, 2400);
        h.mv(200, 180, 2480);
        h.mv(200, 395, 2560);
        h.up(200, 395, 2570);
        h.tick_anims(3000);
        assert!(h.playback.playing && h.switcher.cards.len() == 2);

        for (route, t) in [(first, 3100), (second, 3800)] {
            let playing = h.playback.playing;
            h.down(200, 400, t);
            h.mv(200, 185, t + 90);
            assert_eq!(h.playback.playing, playing);
            h.up(200, 185, t + 100);
            assert_eq!(h.playback.playing, playing && route != Route::NowPlaying);
            assert!(!h.recent_contains(route));
            h.tick_anims(t + 500);
        }
        assert_eq!(h.route, Route::Home);
        assert!(h.restored && h.resume_sec == 42 && h.queue == [0]);
    }
}

#[test]
fn leaving_player_or_evicting_its_card_is_not_a_dismissal() {
    let mut h = shell(Route::NowPlaying);
    h.playback.playing = true;
    h.down(240, 708, 100);
    h.mv(240, 550, 180);
    h.up(240, 550, 200);
    h.tick_anims(800);
    assert_eq!(h.route, Route::Home);
    assert!(h.playback.playing && h.recent_contains(Route::NowPlaying));
    pull(&mut h, 900);
    h.down(240, 708, 2600);
    h.mv(240, 595, 2670);
    h.up(240, 595, 2690);
    h.tick_anims(3200);
    assert!(h.playback.playing && h.recent_contains(Route::NowPlaying));
    for route in [Route::Library, Route::Settings, Route::Clock, Route::Files, Route::Books, Route::Storage] {
        h.switcher.remember(route, Route::Home, None, true);
    }
    assert!(!h.recent_contains(Route::NowPlaying) && h.playback.playing);
}

#[test]
fn clear_only_hit_card_cancel_keeps_queue_and_last_card_returns_home() {
    let mut h = shell(Route::Library);
    h.queue = vec![0, 2, 1];
    h.playback.playing = true;
    h.record_current(true);
    h.preview_route(Route::Settings);
    pull(&mut h, 100);
    h.down(200, 400, 1800);
    h.mv(200, 201, 2000);
    h.cancel_touch();
    h.tick_anims(2400);
    assert_eq!(h.switcher.cards.len(), 2);
    for t in [2500, 3200] {
        h.down(200, 400, t);
        h.mv(200, 185, t + 90);
        h.up(200, 185, t + 100);
        h.tick_anims(t + 500);
        assert!(!h.recent_contains(Route::Library));
        if t == 2500 {
            assert_eq!(h.switcher.cards[0].pose.rect.x, 78);
        }
    }
    assert!(h.playback.playing && h.queue == [0, 2, 1]);
    assert_eq!(h.route, Route::Home);
    assert!(!h.switcher.active() && h.switcher.cards.is_empty());
}
fn settings_with_recent(routes: &[Route]) -> Shell {
    let mut h = shell(Route::Settings);
    for &route in routes {
        h.switcher.remember(route, Route::Home, None, true);
    }
    h
}

#[test]
fn tap_visible_card_during_entry_then_interrupt_restore_promotes_only_once() {
    let mut h = settings_with_recent(&[Route::Clock, Route::Library]);
    h.down(240, 708, 100);
    h.mv(240, 558, 180);
    h.up(240, 558, 360);
    h.tick_anims(410);
    let card = &h.switcher.cards[1];
    assert!(card.pose.rect.contains(50, 300) && !card.end.rect.contains(50, 300));
    h.down(50, 300, 412);
    assert_eq!(h.switcher.hit, Some(1));
    h.up(50, 300, 430);
    h.tick_anims(470);
    assert!(matches!(h.switcher.transition, Some((_, Goal::App(Route::Library)))));
    assert_eq!(h.switcher.cards[2].route, Route::Settings);
    h.down(149, 151, 480);
    assert!(h.drag == Drag::App && !h.switcher.active());
    assert_eq!(h.route, Route::Library);
    h.cancel_touch();
    h.tick_anims(1000);
    let order: Vec<_> = h.switcher.cards.iter().map(|c| c.route).collect();
    assert_eq!(order, [Route::Clock, Route::Settings, Route::Library]);
}

#[test]
fn grab_inertial_scroll_then_reverse_from_the_painted_position() {
    let mut h = settings_with_recent(&[Route::Clock, Route::Library, Route::Files]);
    pull(&mut h, 100);
    h.down(130, 300, 1800);
    h.mv(210, 300, 1832);
    h.mv(290, 300, 1864);
    h.up(290, 300, 1872);
    assert_eq!(h.switcher.spring.unwrap().target(), 0);
    h.tick_anims(1952);
    let held = h.switcher.position;
    assert!(held > 0 && held % STEP != 0);
    let poses = |h: &Shell| h.switcher.cards.iter().map(|c| c.pose.rect).collect::<Vec<_>>();
    let before = poses(&h);
    h.down(300, 300, 1953);
    h.tick_anims(2010);
    assert!(h.switcher.spring.is_none() && poses(&h) == before);
    assert_eq!(h.switcher.position, held);
    h.mv(240, 300, 2034);
    assert_eq!(h.switcher.position, held + 60);
    h.mv(170, 300, 2062);
    h.up(170, 300, 2070);
    let target = h.switcher.spring.unwrap().target();
    assert!(target > held && target % STEP == 0);
    h.tick_anims(2700);
    assert!(!h.switcher.animating());
    assert_eq!(h.switcher.position, target);
    assert_eq!(h.switcher.cards[(target / STEP) as usize].pose.rect.x, 78);
}

#[test]
fn touching_the_next_card_does_not_cut_off_a_dismissal() {
    let mut h = settings_with_recent(&[Route::Clock, Route::Library]);
    pull(&mut h, 100);
    h.down(210, 415, 1800);
    h.mv(210, 205, 1890);
    h.up(210, 205, 1900);
    h.tick_anims(1932);
    let rect = h.switcher.leaving.as_ref().unwrap().pose.rect;
    h.down(400, 400, 1933);
    assert_eq!(h.switcher.hit, Some(1));
    assert!(h.switcher.leaving.as_ref().unwrap().pose.rect == rect);
    h.tick_anims(2300);
    assert!(h.switcher.leaving.is_none() && h.switcher.deck);
    assert_eq!(h.switcher.cards.len(), 2);
    assert!(!h.recent_contains(Route::Library));
    h.up(400, 400, 2310);
    h.tick_anims(2700);
    assert_eq!(h.route, Route::Settings);
}

fn horizontal_release(count: usize, anchor: i32, dx: i32, vx: i32) -> Switcher {
    let mut s = Switcher::default();
    for r in [Route::Clock, Route::Library, Route::Files, Route::Settings,
              Route::Books, Route::NowPlaying].into_iter().take(count) {
        s.remember(r, Route::Home, None, true);
    }
    s.deck = true;
    s.position = anchor;
    s.anchor = anchor;
    s.browse(dx, 0, false);
    assert_eq!(s.position, anchor - dx);
    assert!(s.spring.is_none());
    assert!(s.release_deck(false, 0, vx, 0, 100).is_none());
    s
}

#[test]
fn deck_flick_projects_speed_but_short_drags_and_pauses_settle_nearby() {
    for sign in [-1, 1] {
        let origin = if sign == 1 { 4 * STEP } else { STEP };
        for (dx, vx, steps) in [(12, 90, 0), (98, 4, 0), (158, 0, 1),
                                (44, 12, 1), (96, 20, 1), (96, 32, 2), (96, 400, 3)] {
            let s = horizontal_release(6, origin, sign * dx, sign * vx);
            let target = origin - sign * steps * STEP;
            let mut glide = s.spring.unwrap();
            assert_eq!(glide.target(), target, "dx={dx} vx={vx}");
            let mut prev = s.position;
            for now in (100..=580).step_by(16) {
                let pos = glide.advance(now);
                assert!((pos - prev).abs() <= 60);
                if steps > 0 {
                    assert!((prev - pos) * sign >= 0 && (pos - target) * sign >= 0);
                }
                prev = pos;
            }
            assert!(glide.done() && prev == target);
        }
    }
}

#[test]
fn deck_edges_rebound_in_mirror_even_with_a_single_card() {
    for count in [1, 2, 6] {
        let max = (count as i32 - 1) * STEP;
        for (distance, vx) in [54,103,180,306].into_iter()
            .flat_map(|dx| [-48,0,48].map(|v| (dx,v))) {
            let mut left = horizontal_release(count, 0, distance, vx);
            let mut right = horizontal_release(count, max, -distance, -vx);
            for now in (100..=580).step_by(16) {
                left.position = left.spring.as_mut().unwrap().advance(now);
                right.position = right.spring.as_mut().unwrap().advance(now);
                left.layout(false);
                right.layout(false);
                assert!(left.position <= 0 && right.position >= max);
                let l = left.cards[0].pose.rect;
                let r = right.cards[count-1].pose.rect;
                assert_eq!((l.w,l.h,r.w,r.h),(CW,CH,CW,CH));
                assert_eq!(l.x-78,78-r.x);
                if count == 6 && vx == 0 && distance != 103 && (now-100)%64 == 0 {
                    eprintln!("edge_trace,{distance},{},{},{}",now-100,l.x+CW/2,r.x+CW/2);
                }
            }
            assert_eq!((left.position, right.position), (0, max));
        }
    }
}

#[test]
fn recent_limit_and_symmetric_rubber_band() {
    let mut s = Switcher::default();
    for r in [
        Route::About,
        Route::Settings,
        Route::Library,
        Route::Files,
        Route::Clock,
        Route::Books,
        Route::NowPlaying,
    ] {
        s.remember(r, Route::Home, None, true);
    }
    assert_eq!(s.cards.len(), LIMIT);
    assert_eq!(s.cards[0].route, Route::Settings);
    for d in [54, 180, 306] {
        s.position = -d;
        s.layout(false);
        let left = s.cards[0].pose.rect.x - 78;
        s.position = s.max() + d;
        s.layout(false);
        assert_eq!(left, 78 - s.cards[LIMIT - 1].pose.rect.x);
        assert!(left > 0 && left < d);
    }
}
#[test]
fn lock_aborts_hold_and_widget_player_cannot_dismiss_to_desktop() {
    let mut h = shell(Route::NowPlaying);
    h.modal_from = Route::Home;
    h.down(39, 67, 10);
    h.up(39, 67, 20);
    h.down(210, 180, 100);
    h.mv(210, 500, 200);
    h.up(210, 500, 230);
    h.tick_anims(700);
    assert!(h.route == Route::NowPlaying && h.modal_p == 1024);
    h.down(240, 708, 800);
    h.mv(240, 558, 900);
    h.lock_now(1400);
    h.up(240, 558, 1500);
    h.tick_anims(2100);
    assert!(h.lock == 1024 && !h.switcher.active());
}
