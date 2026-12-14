//! Host-side preview renderer. Builds the shell for x86 (inside the r3rust
//! container) and writes PPM frames so the design can be reviewed without a
//! device. Usage:
//!   R3_FONT=<otf> R3_OUT=<dir> cargo run --bin render
//!
//! Not shipped to the device; the same `shell` module is used there.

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

use canvas::Canvas;
use font::Text;
use shell::input::InputRequest;
use shell::{Route, Shell, Track, W, H};

fn main() {
    let font_path = std::env::var("R3_FONT").unwrap_or_else(|_| {
        "/in/firmware/HiBy_R3PROII_1.6/rootfs/usr/resource/fonts/default.otf".to_string()
    });
    let out = std::env::var("R3_OUT").unwrap_or_else(|_| "/in/r3rust/out/preview".to_string());
    std::fs::create_dir_all(&out).expect("create output directory");

    let mut font = Text::load_from(&font_path).expect("load font");
    let mut buf = vec![0u16; (W * H) as usize];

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
        ("home", Box::new(|s| { s.preview_page(0); s.preview_route(Route::Home); })),
        ("home_devices", Box::new(|s| { s.preview_route(Route::Home); s.preview_page(1); })),
        ("home_edit", Box::new(|s| {
            s.preview_route(Route::Home);
            s.preview_home_edit();
        })),
        ("home_widget_bottom", Box::new(|s| {
            s.set_home_layout(true, [1, 0, 3, 2]);
            s.preview_route(Route::Home);
        })),
        ("library", Box::new(|s| s.preview_route(Route::Library))),
        ("library_albums", Box::new(|s| {
            s.preview_route(Route::Library);
            s.preview_library_tab(1);
        })),
        ("library_artists", Box::new(|s| {
            s.preview_route(Route::Library);
            s.preview_library_tab(2);
        })),
        ("library_folders", Box::new(|s| {
            s.preview_route(Route::Library);
            s.preview_library_tab(3);
        })),
        ("library_search", Box::new(|s| {
            s.preview_route(Route::Library);
            s.preview_library_query("flac");
        })),
        ("library_search_hl", Box::new(|s| {
            s.preview_route(Route::Library);
            s.preview_library_query("chance");
        })),
        ("library_search_pinyin", Box::new(|s| {
            s.preview_route(Route::Library);
            s.preview_library_query("dzq");
        })),
        ("library_history", Box::new(|s| {
            s.preview_route(Route::Library);
            s.preview_library_history(vec![
                "chance".into(),
                "dzq".into(),
                "邓紫棋".into(),
                "G.E.M.".into(),
                "flac".into(),
            ]);
        })),
        ("library_empty", Box::new(|s| {
            s.tracks = std::sync::Arc::new(Vec::new());
            s.tracks_revision = s.tracks_revision.wrapping_add(1);
            s.playback.media = None;
            s.device.card_ok = false;
            s.preview_route(Route::Library);
        })),
        ("nowplaying", Box::new(|s| s.preview_route(Route::NowPlaying))),
        ("sheet", Box::new(|s| { s.preview_route(Route::Home); s.preview_sheet(1024); })),
        ("settings", Box::new(|s| s.preview_route(Route::Settings))),
        ("connect", Box::new(|s| s.preview_route(Route::Connect))),
        ("battery", Box::new(|s| s.preview_route(Route::Battery))),
        ("clock", Box::new(|s| s.preview_route(Route::Clock))),
        ("storage", Box::new(|s| s.preview_route(Route::Storage))),
        ("about", Box::new(|s| s.preview_route(Route::About))),
        ("modal_half", Box::new(|s| s.preview_modal(512))),
        ("launch_half", Box::new(|s| {
            s.preview_route(Route::Home);
            s.preview_page(0);
            s.preview_launch(Route::Settings, 430);
        })),
        ("lock", Box::new(|s| {
            s.preview_route(Route::Home);
            s.lock = 1024;
        })),
        ("settings_scrolled", Box::new(|s| {
            s.preview_route(Route::Settings);
            s.preview_settings_scroll(640);
        })),
        ("settings_sound", Box::new(|s| {
            s.preview_route(Route::Settings);
            s.preview_settings_page(4);
            s.eq_on = true;
            s.eq_gains = crate::eq::PRESETS[2].gains;
        })),
        ("settings_sound_scrolled", Box::new(|s| {
            s.preview_route(Route::Settings);
            s.preview_settings_page(4);
            s.eq_on = true;
            s.eq_gains = crate::eq::PRESETS[4].gains;
            s.preview_settings_scroll(142);
        })),
        ("ime_pinyin", Box::new(|s| {
            s.preview_route(Route::Settings);
            s.preview_input(
                InputRequest::new("搜索", "搜索曲目、歌手或专辑").max_len(40),
                "nihao",
            );
        })),
        ("power_off", Box::new(|s| {
            s.preview_route(Route::Home);
            s.open_power();
        })),
        ("ime_password", Box::new(|s| {
            s.preview_route(Route::Settings);
            s.preview_input(
                InputRequest::new("连接「MyWiFi」", "请输入 Wi-Fi 密码")
                    .mask(true)
                    .max_len(63)
                    .accept("连接"),
                "abc123",
            );
        })),
        ("home_swipe_half", Box::new(|s| {
            s.preview_route(Route::Settings);
            s.preview_close(512);
        })),
        ("home_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::Home);
            s.preview_page(0);
        })),
        ("devices_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::Home);
            s.preview_page(1);
        })),
        ("library_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::Library);
        })),
        ("library_albums_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::Library);
            s.preview_library_tab(1);
        })),
        ("settings_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::Settings);
        })),
        ("nowplaying_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::NowPlaying);
        })),
        ("sheet_light", Box::new(|s| {
            s.set_dark(false);
            s.preview_route(Route::Home);
            s.preview_sheet(1024);
        })),
    ];

    for (name, setup) in scenes {
        let mut sh = fixture();
        setup(&mut sh);
        {
            let mut cv = Canvas::new(&mut buf, W as usize, W, H);
            sh.draw(&mut cv, &mut font, 100_000);
        }
        let path = format!("{}/{}.ppm", out, name);
        write_ppm(&path, &buf);
        println!("wrote {}", path);
    }
}

fn fixture() -> Shell {
    let mut sh = Shell::new();
    sh.lock = 0;
    sh.tracks = std::sync::Arc::new(vec![
        Track::from_path("/data/mnt/sd_0/MUSIC/邓紫棋/2009-18/G.E.M.邓紫棋 - A.I.N.Y..flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/李宇春.-.皇后与梦想/CDImage.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/2020-2021/AiSS_初号机 - Ceremony.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/Cardi B - Bodak Yellow.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/Aspyer,Kyle Reynolds,Carly Jay - Chance.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/CHROMANCE,Marcus Layton - Wrap Me In Plastic.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/AniFace - 夜、萤火虫和你.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/Arealy仁辰 - Until the Light(微光).flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/BEAUZ,I.C.E.,Cydney - Slow Mo.flac"),
        Track::from_path("/data/mnt/sd_0/MUSIC/2021-2022/Some Artist - Another Song.flac"),
    ]);
    sh.tracks_revision = 1;
    sh.preview_playback(2, 44100 * 83, 44100 * 231, 44100);
    sh.sel = 2;
    sh.vol = 62;
    sh.brightness = 78;
    sh.device.time = "21:48".into();
    sh.device.date_line = "12月10日 星期四".into();
    sh.device.battery = 76;
    sh.device.charging = false;
    sh.device.wifi_up = true;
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

fn write_ppm(path: &str, buf: &[u16]) {
    use std::io::Write;
    let mut f = std::fs::File::create(path).expect("create ppm");
    write!(f, "P6\n{} {}\n255\n", W, H).unwrap();
    let mut row = Vec::with_capacity((W * 3) as usize);
    for px in buf {
        let r = ((px >> 11) & 0x1f) as u32;
        let g = ((px >> 5) & 0x3f) as u32;
        let b = (px & 0x1f) as u32;
        row.push(((r << 3) | (r >> 2)) as u8);
        row.push(((g << 2) | (g >> 4)) as u8);
        row.push(((b << 3) | (b >> 2)) as u8);
    }
    f.write_all(&row).unwrap();
}
