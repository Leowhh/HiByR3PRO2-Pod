//! Host-side preview renderer. Builds the shell for x86 (inside the r3rust
//! container) and writes PPM frames so the design can be reviewed without a
//! device. Usage:
//!   R3_FONT=<otf> R3_OUT=<dir> cargo run --bin render
//!
//! Not shipped to the device; the same `shell` module is used there.

use crate::canvas::Pixel;
#[path="../gbk.rs"] mod gbk;
#[path="../text_codec.rs"] mod text_codec;
#[path = "../metadata.rs"]
mod metadata;
#[path = "../canvas.rs"]
mod canvas;
#[path = "../cover.rs"]
mod cover;
// 预览工具不跑音频，均衡器设置在这里只被 shell 的字段引用。
#[allow(dead_code)]
#[path = "../eq.rs"]
mod eq;
#[path = "../font.rs"]
mod font;
#[path = "../media.rs"]
mod media;
#[path = "../motion.rs"]
mod motion;
#[path = "../shell.rs"]
mod shell;
#[path = "../theme.rs"]
mod theme;
#[path = "../ui_sync.rs"]
mod ui_sync;
// 共用设备端的状态类型和文案，预览不启动采样或硬件控制线程。
#[allow(dead_code)]
#[path = "../system"]
mod system {
    pub mod charge;
    pub mod event;
    pub mod mounts;
    pub mod power;
}

fn ui_diag(line: &str) { eprintln!("{line}"); }

use canvas::Canvas;
use font::Text;
use shell::input::InputRequest;
use shell::{Route, Shell, Track, H, W};

// Synthetic history is confined to the desktop renderer.
fn usage_example(s:&mut Shell) {
    let last=20788i64;
    for (i,used) in [61,79,52,94,68,87,72,9].into_iter().enumerate(){
        let day=last-7+i as i64;
        let end=if i==7{10}else{23};
        for hour in 0..=end{
            let level=if hour<3 {62+hour*14} else {100-used*(hour-3)/(end-3)};
            let stamp=day*24+hour as i64;
            s.prefs.sample(stamp,level,hour<=3);
            s.prefs.activity.hours.insert(stamp,[900000,1182500,210000,267500]);
        }
    }
    s.prefs.day=1;
}
fn main() {
    let font_path = std::env::var("R3_FONT").unwrap_or_else(|_| {
        "/in/firmware/HiBy_R3PROII_1.6/rootfs/usr/resource/fonts/default.otf".to_string()
    });
    let out = std::env::var("R3_OUT").unwrap_or_else(|_| "/in/r3rust/out/preview".to_string());
    std::fs::create_dir_all(&out).expect("create output directory");

    let sample = if let Ok(file) = std::env::var("R3_PREVIEW_ART") {
        Some(sample_tracks(file))
    } else {
        None
    };
    let mut font = Text::load_from(&font_path).expect("load font");
    let mut buf = vec![Pixel::default(); (W * H) as usize];

    // 字体回退链检视：主字体缺的字（韩文、泰文、部分符号）落到固件自带字库。
    {
        let th = theme::Theme::dark();
        let mut cv = Canvas::new(&mut buf, W as usize, W, H);
        cv.fill(th.bg);
        let lines: [(&str, f32); 4] = [
            ("中文 日本語 English 123", 24.0),
            ("韩文 한글 강남대로 크로스", 24.0),
            ("泰文 ภาษาไทย สวัสดีครับ", 24.0),
            ("符号 ♪♫★☆♥ ▶ ⏸ ← →", 24.0),
        ];
        for (n, (s, px)) in lines.iter().enumerate() {
            font.draw(&mut cv, 24, 80 + n as i32 * 48, s, *px, th.text, 255);
        }
        let path = format!("{}/fonts_fallback.ppm", out);
        write_ppm(&path, &buf);
        println!("wrote {}", path);
    }

    let scenes: Vec<(&str, Box<dyn Fn(&mut Shell)>)> = vec![
        ("window_pull", Box::new(|s| s.preview_route(Route::Library))),
        ("switcher", Box::new(|s| s.preview_route(Route::Clock))),
        ("launch_tile", Box::new(|s| s.preview_launch(Route::Settings, 140))),
        ("launch_link", Box::new(|s| s.preview_launch(Route::Settings, 290))),
        ("direct_pull", Box::new(|_| {})),
        ("side_pull", Box::new(|_| {})),
        ("return_link", Box::new(|_| {})),
        ("deck_exit", Box::new(|_| {})),
        ("usb_dac",Box::new(|s|{
            s.set_dark(false);s.preview_route(Route::Settings);
            s.device.bus.role=shell::board::UsbRole::Device;
            s.device.bus.adb=true;s.device.plugged=true;
            s.prefs.set("device",1);s.preview_settings_page(22);
        })),
        ("usage_light",Box::new(|s|{
            s.set_dark(false);s.preview_route(Route::Settings);
            usage_example(s);s.preview_settings_page(20);
        })),
        ("usage_time",Box::new(|s|{
            s.preview_route(Route::Settings);usage_example(s);
            s.prefs.energy_share=true;s.preview_settings_page(20);
            s.preview_settings_scroll(469);
        })),
        ("usage_hour",Box::new(|s|{
            s.preview_route(Route::Settings);usage_example(s);
            s.prefs.energy_hour=Some(15);s.preview_settings_page(20);
        })),
        ("usage_empty",Box::new(|s|{
            s.preview_route(Route::Settings);s.preview_settings_page(20);
        })),
        ("about_light",Box::new(|s|{
            s.set_dark(false);s.preview_route(Route::Settings);s.preview_settings_page(18);
        })),
        ("release_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::Settings);
            s.preview_settings_page(18);
        })),
        ("release_dark", Box::new(|s| {
            s.set_dark(true);
            s.preview_route(Route::Settings);
            s.preview_settings_page(18);
        })),
        (
            "widgets_wide", Box::new(|s|{
                s.preview_route(Route::Home);
                assert!(s.restore_grid("v2 10 10 12 12 13 13 0 0 0 0 0 0"));
            }),
        ),
        ("widgets_compact",Box::new(|s|{
            s.preview_route(Route::Home);
            s.prefs.listening=[43,61,36,84,25,54,72].map(|n|n*60000);
            s.restore_favorites("0\t/test1\n0\t/test2\n");
            assert!(s.restore_grid("v2 17 17 14 18 19 20 0 0 0 0 0 0"));
        })),
        ("listening",Box::new(|s|{
            s.preview_route(Route::Settings);s.preview_settings_page(27);
            s.prefs.listening=[43,61,36,84,25,54,72].map(|n|n*60000);
        })),
        ("saver",Box::new(|s|{s.preview_route(Route::Settings);s.prefs.set("saver",3);s.preview_settings_page(28);})),
        ("preview_saver",Box::new(|s|{s.preview_route(Route::Settings);s.prefs.set("saver",2);s.start_saver(900);})),
        ("lock_settings",Box::new(|s|{s.preview_route(Route::Settings);s.preview_settings_page(29);})),
        ("lock_settings_on",Box::new(|s|{s.preview_route(Route::Settings);s.prefs.set("wakeDouble",1);s.preview_settings_page(29);})),
        ("manage",Box::new(|s|{s.preview_route(Route::Settings);s.preview_settings_page(30);})),
        ("wallpaper",Box::new(|s|{s.preview_route(Route::Settings);s.preview_settings_page(31);})),
        (
            "home_flat", Box::new(|s| {s.prefs.set("glass",2);s.preview_route(Route::Home)}),
        ),
        ("home_clear",Box::new(|s|{s.prefs.set("glass",1);s.preview_route(Route::Home)})),
        (
            "home",
            Box::new(|s| {
                s.preview_page(0);
                s.preview_route(Route::Home);
            }),
        ),
        (
            "apps",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.down(200, 610, 100);
                s.mv(200, 370, 230);
                s.up(200, 320, 290);
            }),
        ),
        (
            "widgets",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.preview_home_edit();
                tap(s, 240, 72);
            }),
        ),
        (
            "shortcuts",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.preview_home_edit();
                tap(s, 240, 72);
                tap(s, 385, 151);
            }),
        ),
        (
            "files",
            Box::new(|s| {
                s.preview_route(Route::Files);
            }),
        ),
        (
            "books",
            Box::new(|s| {
                s.preview_route(Route::Books);
            }),
        ),
        (
            "empty",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.playback.media = None;
                s.playback.playing = false;
            }),
        ),
        (
            "playing",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.playback.playing = true;
            }),
        ),
        (
            "home_devices",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.preview_page(1);
            }),
        ),
        (
            "home_edit",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.preview_home_edit();
            }),
        ),
        (
            "home_widget_bottom",
            Box::new(|s| {
                s.set_home_layout(true, [1, 0, 3, 2]);
                s.preview_route(Route::Home);
            }),
        ),
        ("library", Box::new(|s| s.preview_route(Route::Library))),
        ("music_pad", Box::new(|s| s.preview_route(Route::Library))),
        ("music_focus",Box::new(|s|s.preview_route(Route::Library))),
        ("music_index",Box::new(|s|s.preview_route(Route::Library))),
        ("song_sheet",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,440,70)})),
        ("album_detail",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,160,470)})),
        ("artist_detail",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,160,519)})),
        ("folder_actions",Box::new(|s|{s.preview_route(Route::Library);s.preview_library_tab(3)})),
        ("folder_detail",Box::new(|s|{s.preview_route(Route::Library);s.preview_library_tab(3)})),
        ("music_menu", Box::new(|s| s.preview_route(Route::Library))),
        ("album_list", Box::new(|s| {s.preview_route(Route::Library); s.preview_library_tab(1)})),
        ("rack", Box::new(|s| s.preview_route(Route::Library))),
        ("rack_dark", Box::new(|s| s.preview_route(Route::Library))),
        ("rack_light", Box::new(|s| { s.set_dark(false); s.preview_route(Route::Library) })),
        ("rack_drag", Box::new(|s| s.preview_route(Route::Library))),
        ("rack_scrub", Box::new(|s| s.preview_route(Route::Library))),
        ("rack_picks", Box::new(|s| s.preview_route(Route::Library))),
        (
            "library_albums",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.preview_library_tab(1);
            }),
        ),
        (
            "library_artists",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.preview_library_tab(2);
            }),
        ),
        (
            "library_folders",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.preview_library_tab(3);
            }),
        ),
        (
            "library_search",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.preview_library_query("flac");
            }),
        ),
        (
            "library_search_hl",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.preview_library_query("chance");
            }),
        ),
        (
            "library_search_pinyin",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.preview_library_query("dzq");
            }),
        ),
        (
            "library_history",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.preview_library_history(vec![
                    "chance".into(),
                    "dzq".into(),
                    "邓紫棋".into(),
                    "G.E.M.".into(),
                    "flac".into(),
                ]);
            }),
        ),
        (
            "library_empty",
            Box::new(|s| {
                s.tracks = std::sync::Arc::new(Vec::new());
                s.tracks_revision = s.tracks_revision.wrapping_add(1);
                s.playback.media = None;
                s.device.card_ok = false;
                s.preview_route(Route::Library);
            }),
        ),
        ("queue",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,432,655)})),
        ("queue_edit",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,432,655)})),
        ("queue_actions",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,432,655)})),
        ("lyrics",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,232,246);tap(s,230,377)})),
        ("lyrics_big",Box::new(|s|{s.prefs.set("fullLyrics",1);s.preview_route(Route::NowPlaying);tap(s,232,246);tap(s,230,377)})),
        ("lyrics_tools",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,232,246);tap(s,230,377)})),
        ("track_details",Box::new(|s|{s.preview_route(Route::NowPlaying);tap(s,224,63)})),
        (
            "liked",
            Box::new(|s| {
                s.preview_route(Route::NowPlaying);
                tap(s, 432, 495);
            }),
        ),
        (
            "info",
            Box::new(|s| {
                s.preview_route(Route::NowPlaying);
                tap(s, 440, 66);
            }),
        ),
        (
            "cover_tools",
            Box::new(|s| { s.preview_route(Route::NowPlaying);tap(s,220,260); }),
        ),
        (
            "cover_modes",
            Box::new(|s| { s.preview_route(Route::NowPlaying);tap(s,220,260);tap(s,130,376); }),
        ),
        (
            "cover_seek",
            Box::new(|s| { s.preview_route(Route::NowPlaying);s.down(272,577,900);s.mv(272,380,980); }),
        ),
        (
            "nowplaying",
            Box::new(|s| s.preview_route(Route::NowPlaying)),
        ),
        (
            "sheet",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.preview_sheet(1024);
            }),
        ),
        (
            "playprefs",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.device.jacks=shell::Jacks::Balanced;
                s.preview_settings_page(8);
            }),
        ),
        (
            "dac",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.device.jacks=shell::Jacks::Phones;
                s.device.dac=shell::DacState::Matched;
                s.preview_settings_page(9);
            }),
        ),
        (
            "nos",
            Box::new(|s|{
                s.preview_route(Route::Settings);
                s.device.jacks=shell::Jacks::Balanced;
                s.device.dac=shell::DacState::Matched;
                s.prefs.set("nos",1);
                s.preview_settings_page(9);
            }),
        ),
        ("lo44", Box::new(|s|{
            s.preview_route(Route::Settings);
            s.device.jacks=shell::Jacks::Balanced;
            s.device.line=true;
            s.preview_settings_page(9);
        })),
        ("losheet", Box::new(|s|{
            s.preview_route(Route::Home);
            s.device.jacks=shell::Jacks::Phones;
            s.device.line=true;
            s.preview_sheet(1024);
        })),
        ("timezone",Box::new(|s|{
            s.preview_route(Route::Settings);
            s.device.bus.rtc=true;
            s.preview_settings_page(25)
        })),
        ("batteryboard",Box::new(|s|{
            s.preview_route(Route::Settings);
            s.device.bus.mv=Some(4970);s.device.bus.charge_ma=Some(858);
            s.device.temp_c=240;s.device.voltage_mv=4240;
            s.device.charging=true;
            s.preview_settings_page(26);
        })),
        ("remote", Box::new(|s|{
            s.preview_route(Route::Settings);s.device.wired_keys=true;s.preview_settings_page(23);
        })),
        ("dacinfo", Box::new(|s|{
            s.preview_route(Route::Settings);s.preview_settings_page(24);
        })),
        (
            "quickedit",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(10);
            }),
        ),
        (
            "general",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(11);
            }),
        ),
        (
            "fx",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(12);
            }),
        ),
        (
            "levels",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(13);
            }),
        ),
        (
            "flow",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(14);
            }),
        ),
        (
            "playui",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(15);
            }),
        ),
        (
            "appearance",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(16);
            }),
        ),
        (
            "powerprefs",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                usage_example(s);
                s.preview_settings_page(17);
            }),
        ),
        (
            "about113",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(18);
            }),
        ),
        ("eq_five",Box::new(|s|preview_audio(s,32))),
        ("param",Box::new(|s|preview_audio(s,33))),
        ("param_drag",Box::new(|s|preview_audio(s,33))),
        ("param_fine",Box::new(|s|preview_audio(s,33))),
        ("param_leave",Box::new(|s|preview_audio(s,33))),
        ("graphic",Box::new(|s|preview_audio(s,34))),
        ("graphic_hi",Box::new(|s|{preview_audio(s,34);s.set_dark(false)})),
        ("width",Box::new(|s|preview_audio(s,35))),
        ("balance",Box::new(|s|preview_audio(s,36))),
        ("gain_sheet",Box::new(|s|preview_audio(s,13))),
        ("scan",Box::new(|s|preview_audio(s,37))),
        ("scan_active",Box::new(|s|{
            preview_audio(s,37);s.scanning=true;
            s.scan_job.total.store(1618,std::sync::atomic::Ordering::Relaxed);
            s.scan_job.done.store(954,std::sync::atomic::Ordering::Relaxed);
        })),
        ("pick_dirs",Box::new(|s|preview_audio(s,40))),
        ("pick_photos",Box::new(|s|preview_audio(s,41))),
        ("backup",Box::new(|s|preview_audio(s,42))),
        ("network",Box::new(|s|preview_audio(s,38))),
        ("dsd",Box::new(|s|preview_audio(s,39))),
        ("voice_mid",Box::new(|s|preview_audio(s,19))),
        ("voice_compare",Box::new(|s|preview_audio(s,19))),
        ("voice_presets",Box::new(|s|preview_audio(s,19))),
        ("voice_light",Box::new(|s|{preview_audio(s,19);s.set_dark(false)})),
        (
            "tone",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                preview_audio(s,19);
            }),
        ),
        (
            "usage",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                usage_example(s);
                s.preview_settings_page(20);
            }),
        ),
        (
            "led",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.device.charging=true;s.device.lamp_read=6;
                s.preview_settings_page(21);
            }),
        ),
        (
            "usb",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.device.bus.role=shell::board::UsbRole::Device;
                s.device.bus.adb=true;
                s.device.charging=true;s.device.plugged=true;
                s.preview_settings_page(22);
            }),
        ),
        (
            "scores",
            Box::new(|s|{preview_scores(s,false)}),
        ),
        (
            "rated",
            Box::new(|s|{preview_scores(s,true)}),
        ),
        (
            "playlists",
            Box::new(|s| {
                s.preview_route(Route::Library);
                s.collection.scan_delta(&[], &s.tracks);
                for tr in s.tracks.iter().take(4) {
                    s.collection.record(tr);
                }
                s.collection.lists.push(shell::preferences::List {
                    name: "通勤时听".into(),
                    entries: s
                        .tracks
                        .iter()
                        .take(5)
                        .map(shell::preferences::key)
                        .collect(),
                });
                tap(s, 424, 150)
            }),
        ),
        (
            "wheel",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.prefs.wheel = true;
                s.preview_sheet(1024);
            }),
        ),
        ("bt_off",Box::new(|s|{s.preview_route(Route::Settings);s.preview_settings_page(2);})),
        ("bt_on",Box::new(|s|{
            s.preview_route(Route::Settings);s.preview_settings_page(2);
            s.device.bt_up=true;
            s.device.bt_native=Some(64);
            s.device.bt_devices=vec![crate::shell::BtDevice{mac:"01:02:03:04:05:06".into(),name:"Xiaomi Air 5".into(),paired:true,connected:true},
                crate::shell::BtDevice{mac:"01:02:03:04:05:07".into(),name:"Studio Monitor".into(),paired:false,connected:false}];
            s.change_output(Some(crate::media::Wireless{mac:"01:02:03:04:05:06".into(),codec:"AAC".into(),bits:16,rate:48000,path:String::new()}));
        })),
        ("settings", Box::new(|s| s.preview_route(Route::Settings))),
        ("connect", Box::new(|s| s.preview_route(Route::Connect))),
        ("battery", Box::new(|s| s.preview_route(Route::Battery))),
        ("clock",Box::new(|s|clock_scene(s,false,&[]))),
        ("clock_day",Box::new(|s|clock_scene(s,true,&[]))),
        ("digits",Box::new(|s|{s.prefs.set("clock24",0);clock_scene(s,true,&[(230,230)])})),
        ("sleep",Box::new(|s|clock_scene(s,false,&[(210,543)]))),
        ("sleep_off",Box::new(|s|clock_scene(s,true,&[(210,543),(350,150)]))),
        ("sleep_running",Box::new(|s|clock_scene(s,false,&[(210,543),(230,645)]))),
        ("sleep_track",Box::new(|s|clock_scene(s,true,&[(210,543),(230,575)]))),
        ("date",Box::new(|s|clock_scene(s,true,&[(210,626)]))),
        ("cities",Box::new(|s|clock_scene(s,false,&[(210,626),(200,391)]))),
        ("calendar",Box::new(|s|clock_scene(s,true,&[(210,626),(200,451),(400,378)]))),
        ("hands",Box::new(|s|clock_scene(s,false,&[(210,626),(200,547),(230,385)]))),
        ("clock_active",Box::new(|s|clock_scene(s,false,&[(210,543),(230,645),(34,80)]))),
        ("storage", Box::new(|s| s.preview_route(Route::Storage))),
        ("about", Box::new(|s| s.preview_route(Route::About))),
        ("mini_start", Box::new(|s| s.preview_modal(90))),
        ("mini_lift", Box::new(|s| s.preview_modal(285))),
        ("modal_half", Box::new(|s| s.preview_modal(512))),
        ("mini_expand", Box::new(|s| s.preview_modal(740))),
        ("mini_end", Box::new(|s| s.preview_modal(960))),
        ("mini_wide", Box::new(|s| { s.set_dark(false); s.prefs.set("layout",1); s.preview_modal(512); })),
        (
            "launch_half",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.preview_page(0);
                s.preview_launch(Route::Settings, 430);
            }),
        ),
        (
            "lock",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.lock = 1024;
            }),
        ),
        (
            "settings_scrolled",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_scroll(640);
            }),
        ),
        (
            "settings_sound",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(4);
                s.eq_on = true;
                s.eq_gains = crate::eq::PRESETS[2].gains;
            }),
        ),
        (
            "settings_sound_scrolled",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_settings_page(4);
                s.eq_on = true;
                s.eq_gains = crate::eq::PRESETS[4].gains;
                s.preview_settings_scroll(142);
            }),
        ),
        (
            "ime_pinyin",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_input(
                    InputRequest::new("搜索", "搜索曲目、歌手或专辑").max_len(40),
                    "nihao",
                );
            }),
        ),
        (
            "power_off",
            Box::new(|s| {
                s.preview_route(Route::Home);
                s.open_power();
            }),
        ),
        (
            "ime_password",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_input(
                    InputRequest::new("连接「MyWiFi」", "请输入 Wi-Fi 密码")
                        .mask(true)
                        .max_len(63)
                        .accept("连接"),
                    "abc123",
                );
            }),
        ),
        (
            "home_swipe_half",
            Box::new(|s| {
                s.preview_route(Route::Settings);
                s.preview_close(512);
            }),
        ),
        (
            "home_light",
            Box::new(|s| {
                s.set_dark(false);
                s.preview_route(Route::Home);
                s.preview_page(0);
            }),
        ),
        (
            "devices_light",
            Box::new(|s| {
                s.set_dark(false);
                s.preview_route(Route::Home);
                s.preview_page(1);
            }),
        ),
        (
            "library_light",
            Box::new(|s| {
                s.set_dark(false);
                s.preview_route(Route::Library);
            }),
        ),
        (
            "library_albums_light",
            Box::new(|s| {
                s.set_dark(false);
                s.preview_route(Route::Library);
                s.preview_library_tab(1);
            }),
        ),
        (
            "settings_light",
            Box::new(|s| {
                s.set_dark(false);
                s.preview_route(Route::Settings);
            }),
        ),
        (
            "nowplaying_light",
            Box::new(|s| {
                s.set_dark(false);
                s.preview_route(Route::NowPlaying);
            }),
        ),
        (
            "sheet_light",
            Box::new(|s| {
                s.set_dark(false);
                s.preview_route(Route::Home);
                s.preview_sheet(1024);
            }),
        ),
    ];

    let filter=std::env::var("R3_SCENES").ok();
    for (name, setup) in scenes {
        if filter.as_ref().is_some_and(|s|!s.split_whitespace().any(|n|n==name)){continue;}
        let mut sh = fixture();
        if matches!(name,"home"|"home_flat"|"home_clear"|"home_edit"|"widgets_wide"){
            sh.prefs.set("clockOffset",34-shell::timepiece::unix().rem_euclid(60) as i32);
        }
        if let Some(tracks) = &sample {
            sh.tracks = tracks.clone();
            sh.library_root=Some(std::env::temp_dir().join(format!("r112-art-{}",std::process::id())).to_string_lossy().into_owned());
            sh.preview_playback(2, 44100 * 102, 44100 * 247, 44100);
            sh.playback.bits = 24;
            sh.playback.channels = 2;
            let key = sh.tracks[2].path.clone();
            let art = cover::load(&key, 336).unwrap();
            sh.set_cover(key, art.px, art.pal);
        }
        setup(&mut sh);
        {
            let mut cv = Canvas::new(&mut buf, W as usize, W, H);
            let gesture = matches!(name,"switcher"|"direct_pull"|"side_pull"|"return_link"|"deck_exit");
            let rack = matches!(name, "rack" | "rack_dark" | "rack_light" | "rack_drag" | "rack_scrub" | "rack_picks");
            let held = matches!(name,"rack_drag" | "rack_scrub");
            if rack {
                // Tap Albums, the rack, then the middle of the scrubber. Leave
                // time for the snap and its 380 ms label to finish before capture.
                for (t, x, y) in [(98_000, 146, 147), (98_400, 312, 80), (98_800, 215, 500)] {
                    sh.draw(&mut cv, &mut font, t);
                    sh.down(x, y, t + 10);
                    sh.up(x, y, t + 60);
                }
                sh.draw(&mut cv, &mut font, 99_840);
                if name == "rack_picks" {
                    sh.down(51,560,99_880);
                    sh.up(51,560,99_940);
                } else if name == "rack_scrub" {
                    sh.down(215,500,99_900);
                    sh.mv(244,500,100_000);
                } else if name == "rack_drag" {
                    sh.down(300, 240, 99_900);
                    sh.mv(228, 240, 100_000); // Hold half a 144 px pitch.
                }
            }
            if gesture {
                // Use the real gesture path to capture each page, including
                // a compressed left neighbour and an exposed right card.
                for (index, route) in [Route::Clock, Route::Library, Route::Settings].into_iter().enumerate() {
                    sh.preview_route(route);
                    let t = 90_000 + index as u64 * 2000;
                    sh.draw(&mut cv, &mut font, t);
                    sh.down(240, 708, t + 20);
                    let x = if index == 2 && name == "side_pull" { 355 } else { 240 };
                    sh.mv(x, 555, t + 90);
                    sh.draw(&mut cv, &mut font, t + 95);
                    if index == 2 && matches!(name,"direct_pull"|"side_pull") { break; }
                    if index == 2 && name == "return_link" {
                        sh.up(x, 555, t + 100);
                        sh.draw(&mut cv, &mut font, t + 283);
                        break;
                    }
                    sh.up(240, 555, t + if index == 2 { 260 } else { 100 });
                    sh.draw(&mut cv, &mut font, t + 850);
                }
                if name == "deck_exit" {
                    sh.down(240,660,95_000);
                    sh.up(240,660,95_050);
                    sh.draw(&mut cv,&mut font,95_135);
                }
            }
            let frame_limit = if rack { 1200 } else { 150 };
            for i in 0..frame_limit {
                if gesture { break; }
                if i==4 {match name{
                    "window_pull" => { sh.down(240,708,100310); sh.mv(240,553,100390); },
                    "release_light" | "release_dark" => tap(&mut sh, 240, 160),
                    "gain_sheet"=>tap(&mut sh,190,151),
                    "voice_mid"=>tap(&mut sh,296,329),
                    "voice_compare"=>{tap(&mut sh,399,329);tap(&mut sh,74,662)},
                    "voice_presets"=>tap(&mut sh,207,151),
                    "voice_light"=>tap(&mut sh,161,331),
                    "graphic_hi"=>tap(&mut sh,342,605),
                    "param_drag"|"param_leave"=>{
                        sh.down(226,300,100100);sh.mv(237,252,100140);sh.up(237,252,100170);
                        if name=="param_leave"{tap(&mut sh,131,84)}
                    },
                    "param_fine"=>tap(&mut sh,368,563),
                    "queue_actions"|"queue_edit"|"lyrics_tools"=>tap(&mut sh,441,80),
                    "folder_detail"=>tap(&mut sh,147,229),
                    "folder_actions"=>{sh.down(147,229,99000);sh.up(147,229,99600)},
                    "music_pad"=>tap(&mut sh,441,80),
                    "music_menu"|"album_list"=>tap(&mut sh,377,80),
                    _=>()
                }}
                if i==5{
                    match name{
                       "queue_edit"=>tap(&mut sh,216,405),
                       "music_index"=>sh.down(460,358,100450),
                       "music_focus"=>{sh.down(180,560,100000);sh.mv(180,265,100190);sh.up(180,265,100410)},
                       _=>()
                    }
                }
                sh.poll_assets();
                if rack { font.pump_async(); }
                // A held touch requests frames indefinitely. Freeze its pose
                // while still draining the asynchronous cover and glyph queues.
                let now = if held { 100_000 } else { 100_000 + i * 100 };
                sh.draw(&mut cv, &mut font, now);
                if matches!(name, "launch_tile" | "launch_link" | "launch_half") { break; }
                if i > 10
                    && !sh.assets_pending()
                    && (held || !sh.needs_frame(now))
                    && (!rack || !font.async_waiting())
                    && !font.take_pending_touched()
                {
                    break;
                }
                assert!(!rack || i + 1 < frame_limit, "{name} preview did not settle");
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
        }
        let path = format!("{}/{}.ppm", out, name);
        write_ppm(&path, &buf);
        println!("wrote {}", path);
    }
    if sample.is_some() {
        let root = std::env::temp_dir().join(format!("r112-art-{}", std::process::id()));
        std::fs::remove_dir_all(root).unwrap();
    }
}

fn preview_audio(s:&mut Shell,page:i32){
    eq::monitor(None);
    s.preview_route(Route::Settings);s.playback.playing=false;
    match page{
        19=>{let v=eq::studio::Voice{axes:eq::studio::VOICES[1].1,depth:1};
            s.prefs.set("tone",1);v.save(|k,v|s.prefs.set(k,v))},
        34=>{s.eq_on=true;s.prefs.set("eqType",1);s.prefs.set("labGraphic",1);
            for (j,v) in eq::studio::BANKS[2].1.iter().enumerate(){s.prefs.set(&format!("labT{j}"),*v)}
        },
        35=>{s.prefs.set("width",120);s.prefs.set("field",1)},
        39=>{s.prefs.set("port",3);s.prefs.set("dsd",1);s.prefs.set("dsdRate",2)},
        _=>{}
    }
    s.preview_settings_page(page)
}
fn preview_scores(s:&mut Shell,all:bool){
    s.preview_route(Route::Library);
    for (tr,n) in s.tracks.iter().zip([5,4,5,3,4,4,5,5,4]){
        s.collection.toggle_rating(shell::preferences::key(tr),n);
    }
    tap(s,424,150);tap(s,140,566);
    if all{tap(s,140,219)}
}
fn clock_scene(s:&mut Shell,light:bool,taps:&[(i32,i32)]){
    s.set_dark(!light);s.preview_route(Route::Clock);
    // Fixed scene for the dial and its matching status strip.
    let stamp=crate::shell::timepiece::resolve(31,[2026,12,16,10,8,37]).unwrap();
    s.prefs.set("clockOffset",(stamp-crate::shell::timepiece::unix())as i32);
    s.refresh_clock();
    for &(x,y) in taps {tap(s,x,y);}
}
fn tap(s: &mut Shell, x: i32, y: i32) {
    s.down(x, y, 900);
    s.up(x, y, 950);
}
// Host-only FLAC picture blocks exercise the actual asynchronous artwork reader.
fn sample_tracks(file: String) -> std::sync::Arc<Vec<Track>> {
    let root = std::env::temp_dir().join(format!("r112-art-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let mut d =
        jpeg_decoder::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).unwrap()));
    let rgb = d.decode().unwrap();
    let width = d.info().unwrap().width as usize;
    let side = width / 3;
    let mut tracks = vec![];
    for (album, artist, name, id) in [
        ("Autumn Again", "Jun Ito Trio", "Autumn Again", 5),
        ("贝贝", "李荣浩", "贝贝", 4),
        ("Lost with You", "Far Out, Ruby Chase", "Lost with You", 0),
        ("Blue Hour", "Kiyo Arai", "Cala Bianca", 1),
        ("冰河时代", "G.E.M. 邓紫棋", "冰河时代", 6),
        ("红玫瑰", "陈奕迅", "红玫瑰", 3),
        ("末班电车", "Jun Ito Trio", "末班电车", 2),
        ("Audiobooks", "沿河的钟表店", "到渡口去", 7),
        ("Podcasts", "城市里的声音", "安静的十秒钟", 8),
    ] {
        let folder = root.join(match id{
            0|4=>"",
            1|5=>"MUSIC",
            3|6=>"MUSIC/华语",
            2=>"下载",
            _=>"下载/节目",
        });
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{artist} - {name}.flac"));
        let mut tile = Vec::new();
        for y in 0..side {
            let start = ((id / 3 * side + y) * width + id % 3 * side) * 3;
            tile.extend_from_slice(&rgb[start..start + 3 * side]);
        }
        let mut bytes = vec![];
        {
            let mut enc = png::Encoder::new(&mut bytes, side as u32, side as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&tile).unwrap();
        }
        let mut pic = vec![];
        for n in [
            3u32,
            0,
            0,
            side as u32,
            side as u32,
            24,
            0,
            bytes.len() as u32,
        ] {
            pic.extend(n.to_be_bytes())
        }
        pic.extend(bytes);
        let mut flac = b"fLaC".to_vec();
        flac.extend((0x86000000u32 | pic.len() as u32).to_be_bytes());
        flac.extend(pic);
        std::fs::write(&path, flac).unwrap();
        if id == 0 {
            std::fs::write(path.with_extension("lrc"),"[00:06]微光落在山的另一边\n[00:35]湖面还留着昨天的雨\n[01:05]路灯一盏一盏亮起\n[01:38]我们在风里听见彼此\n[01:50]远处的渡船缓缓靠岸\n[02:10]回声越过安静的街道\n[02:25]又到黄昏").unwrap();
        }
        let mut t=Track::from_path(path.to_str().unwrap()); t.album=album.into(); t.album_artist=artist.into(); t.number=1;t.seconds=225+id as u32*6;tracks.push(t);
    }
    std::sync::Arc::new(tracks)
}
fn fixture() -> Shell {
    let mut sh = Shell::new();
    sh.lock = 0;
    sh.tracks = std::sync::Arc::new(vec![
        Track::from_path("/data/mnt/sd_0/MUSIC/邓紫棋/2009-18/G.E.M.邓紫棋 - A.I.N.Y..flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/李宇春.-.皇后与梦想/CDImage.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/Far Out, Ruby Chase - Lost with You.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/Audiobooks/沿河的钟表店 - 到渡口去.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/Audiobooks/沿河的钟表店 - 安静的十秒钟.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/CHROMANCE,Marcus Layton - Wrap Me In Plastic.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/AniFace - 夜、萤火虫和你.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/Arealy仁辰 - Until the Light(微光).flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/BEAUZ,I.C.E.,Cydney - Slow Mo.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/2021-2022/Some Artist - Another Song.flac"),
    ]);
    sh.tracks_revision = 1;
    sh.preview_playback(2, 44100 * 102, 44100 * 247, 44100);
    sh.sel = 2;
    sh.vol = 35;
    sh.playback.playing = false;
    sh.brightness = 78;
    sh.device.time = "10:08".into();
    sh.device.date_line = "12 月 15 日    星期二".into();
    sh.device.battery = 86;
    sh.device.charging = false;
    sh.device.wifi_up = false;
    sh.device.wifi_ip = "192.168.1.42".into();
    sh.device.bt_up = false;
    sh.device.bt_addr = "4C:BC:98:B0:2F:A9".into();
    sh.device.uptime = "1 小时 24 分钟".into();
    sh.device.temp_c = 253;
    sh.device.voltage_mv = 4021;
    sh.device.card_used = 139_400_000_000;
    sh.device.card_total = 255_800_000_000;
    sh.device.data_used = 1_200_000_000;
    sh.device.data_total = 3_900_000_000;
    sh
}

fn write_ppm(path: &str, buf: &[Pixel]) {
    use std::io::Write;
    let mut f = std::fs::File::create(path).expect("create ppm");
    write!(f, "P6\n{} {}\n255\n", W, H).unwrap();
    let mut row = Vec::with_capacity((W * 3) as usize);
    for px in buf {
        row.extend_from_slice(&canvas::channels(*px));
    }
    f.write_all(&row).unwrap();
}
