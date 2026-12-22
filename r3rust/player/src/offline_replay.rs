//! Exercise the actual scene planner, routing, hit tests, search and drawing.
//! The clock is synthetic. These tests cannot measure evdev or pan latency.
use crate::{
    canvas::Canvas,
    font::Text,
    services::library::{parse_cached, MUSIC_ROOT},
    shell::{Route, Shell, H, W},
};
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs the stable QA fixture, sh, R3_FONT, R3_UX_GLYPH_ASYNC=0"]
fn labelled_scenes_reach_expected_views() {
    let data =
        std::fs::read_to_string("../out/qa-ux-20261213/fixtures/library.r85-stable.txt").unwrap();
    let mut font = Text::load().unwrap();
    let mut buf = vec![crate::canvas::Pixel::default(); (W * H) as usize];
    for scene in [
        "stress",
        "transition",
        "input100",
        "songs",
        "albums",
        "search",
    ] {
        let mut sh = Shell::new();
        let mut fixture = parse_cached(MUSIC_ROOT, &data, Instant::now());
        // Preserve the legacy 224-album workload with explicit synthetic tags.
        for tr in &mut fixture {
            let dir = std::path::Path::new(&tr.path).parent().unwrap();
            tr.album = dir.file_name().unwrap().to_string_lossy().as_ref().into();
            tr.album_artist = dir.display().to_string().into();
        }
        sh.set_tracks(fixture);
        assert_eq!(sh.tracks.len(), 5015);
        let output = std::process::Command::new("sh")
            .args(["./stress113.sh", "--plan"])
            .env("R3_SCENE", scene)
            .output()
            .unwrap();
        assert!(output.status.success());
        let trace = String::from_utf8(output.stdout).unwrap();
        let mut now = 1000;
        let mut count = 0;
        let mut rounds = 0;
        for line in trace.lines() {
            if line.starts_with("ROUND_DONE=") {
                rounds += 1;
                continue;
            }
            if !line.starts_with("ACTION ") {
                continue;
            }
            let fields: Vec<_> = line.split_whitespace().collect();
            let action = fields[3];
            let args: Vec<i32> = fields[4..].iter().map(|v| v.parse().unwrap()).collect();
            let [x, y, end_x, end_y, ms, n, hold] = args[..] else {
                panic!("bad trace")
            };
            let start = sh.drawn_library().map(|l| l.frame_state()[1]).unwrap_or(0);
            sh.down(x, y, now);
            let mut moved = false;
            for i in 1..=n {
                let dx = x + (end_x - x) * i / n;
                let dy = y + (end_y - y) * i / n;
                if (x, y) != (end_x, end_y) {
                    sh.mv(dx, dy, now + (hold + ms * (i - 1) / n) as u64);
                    if action != "unlock" && action != "seek" {
                        sh.draw(
                            &mut Canvas::new(&mut buf, W as usize, W, H),
                            &mut font,
                            now + (hold + ms * (i - 1) / n) as u64,
                        );
                        // 回主屏在合成冻结窗口，曲库本帧不再实时绘制。
                        if action != "home" {
                            let state = sh.drawn_library().unwrap().frame_state();
                            moved |= state[1].clamp(0, state[2]) != start;
                        }
                    }
                }
            }
            now += (hold + ms * (n - 1) / n) as u64;
            sh.up(end_x, end_y, now);
            let limit = Instant::now() + Duration::from_secs(10);
            loop {
                now += 33;
                sh.poll_assets();
                sh.draw(&mut Canvas::new(&mut buf, W as usize, W, H), &mut font, now);
                if let Some(r) = sh.take_prefetch() {
                    sh.prefetch(r, &mut font, now);
                }
                if !sh.needs_frame(now) && !sh.assets_pending() {
                    break;
                }
                if !sh.needs_frame(now) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(
                    Instant::now() < limit,
                    "stalled {line} route={:?} {} frame={} assets={} lib={:?}",
                    sh.route,
                    sh.diag_flags(),
                    sh.needs_frame(now),
                    sh.assets_pending(),
                    sh.drawn_library().map(|l| l.frame_state())
                );
            }
            let expected = match action {
                "unlock" | "home" => Route::Home,
                "play" | "seek" => Route::NowPlaying,
                _ => Route::Library,
            };
            assert_eq!(sh.route, expected, "{line}");
            if expected == Route::Library {
                let state = sh.drawn_library().unwrap().frame_state();
                let grid = matches!(action, "grid" | "albums" | "back_detail");
                assert_eq!(state[0], grid as i64, "{line}");
                if grid {
                    assert_eq!(state[3], 224, "{line}");
                }
                if matches!(action, "keyboard" | "english" | "d" | "z" | "q") {
                    assert!(sh.input_visible(), "{line}");
                }
                if matches!(action, "publish" | "search") {
                    assert_eq!((state[6], state[3]), (1, 12), "{line}");
                }
                if action == "detail" {
                    assert_eq!(state[10], 1);
                }
                if action == "back_detail" {
                    assert_eq!(state[10], 0);
                }
                if matches!(action, "songs" | "search" | "albums" | "input100") {
                    assert!(moved, "no effective movement {line}");
                }
            }
            count += 1;
            now += 1000;
        }
        assert_eq!(
            rounds,
            match scene {
                "stress" => 20,
                "transition" => 5,
                _ => 1,
            }
        );
        eprintln!("replay {scene} rounds={rounds} actions={count}");
    }
}
