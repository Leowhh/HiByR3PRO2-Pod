//! Device session and event loop. Maintain input, audio, draw and present order.

use crate::{audio, cover, eq, shell, system};
use crate::platform::{bluetooth, boot_logo, dac, peripherals, touch};
use crate::services::playback;
use crate::services::library::database::personal;
use crate::services::artwork::current_cover;
use crate::runtime::{BUILD, display_policy, memlog, phase, startup};
use crate::services::library::{CARD_CHECK, CardState, DB_PATH, LAST_PAGE_MS, MOUNT_POINT, MUSIC_ROOT, attempt_mount_card, cached_fingerprint, Fingerprint, card_present, card_ro, card_sample, defer_card_work, monitor_card, parse_cached, read_mounts, remap_snapshot, report_card, report_scan_error, save_cached, scan_changed, spawn_scan, table_mounted};
use crate::canvas::{Canvas, Pixel};
use crate::font::Text;
use crate::media::PlaybackApi;
use crate::shell::{Action, H, Route, Shell, Track, W};
use crate::platform::touch::Touch;
use crate::runtime::display_policy::TouchRoute;
use std::ffi::CString;
use std::mem::size_of;
use std::os::raw::{c_int, c_void};
use std::path::Path;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use crate::platform::framebuffer::{BL_PATH, Fb, bl_max, backlight_off, boot_brightness, dump_frame, set_backlight_percent};
use crate::platform::evdev::{ABS_MT_TRACKING_ID, BTN_TOUCH, EV_ABS, EV_KEY, EV_SYN, InputEvent, KEY_NEXTSONG, KEY_PLAYPAUSE, KEY_POWER, KEY_PREVIOUSSONG, KEY_VOLUMEDOWN, KEY_VOLUMEUP, realtime_us};
use crate::platform::goodix::{GOODIX_DEV, GOODIX_DRV, TOUCH_MON_ACTIVE, TOUCH_REQ, TOUCH_REQ_DEAD, TOUCH_REQ_LOW, TOUCH_REQ_NONE, TouchReset, ensure_gpio_debugfs, goodix_int_low, goodix_irqs, open_input_path, spawn_touch_monitor};
use crate::platform::io::{read_i64, read_trim};
use crate::services::preferences::{eq_text, load_dark, load_eq, load_home_layout};
use crate::services::storage::{self, BACKUP, DARK_PATH, EQ_PATH, GRID_CONF, LIKES_PATH, LISTS, LYRIC_OFFSETS, PREFS, STATE_PATH};
use crate::runtime::diagnostics::{LAST_MOTION, ui_busy, UX_EXPORT_REQUESTED, UX_FIELDS, UX_FRAME_CAP, UxFrame, export_ux_frames, monotonic_us, request_ux_export, thread_cpu_us, thread_faults, ui_diag, ui_diag_fmt};
use crate::runtime::sampling::Poller;
use crate::platform::io::background_priority;
use crate::runtime::workers::{NetState, SysJob, init_mixer, spawn_sys_worker};
use crate::runtime::script::Script;
use crate::runtime::keys::{VolumeButton, remote_allowed, volume_key, volume_permitted};
use crate::runtime::boot::{installed_player, preflight};

#[cfg(test)]
use crate::{services::library::track_needs_cached_metadata, platform::evdev::map_event_time, runtime::diagnostics::{UI_DIAG_LIMIT,UX_FRAME_HEADER,open_ui_diag,write_ux_frames}};

// One transition for the power key, screen timeout and sleep timer. A
// finger already on the display must not finish its action on the next wake.
fn blank_display(display: &mut display_policy::Display, shell: &mut Shell, now: u64) {
    shell.saver_since = None;
    if display.lit {
        backlight_off();
        if display.asleep() { shell.cancel_touch(); }
    }
    if shell.prefs.get("lock") == 1 { shell.lock_now(now); }
}

static EXIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn request_exit(_sig: c_int) {
    EXIT_REQUESTED.store(true, Ordering::Relaxed);
}

pub fn run() {
    if preflight() { return; }
    memlog::init();
    let mut task_path = std::env::var("R3_UX_TASKS").ok().filter(|p| !p.is_empty()
        && std::env::var_os("R3_UXPROBE").is_some() && std::env::var_os("R3_PROF").is_some());
    if task_path.is_some() {
        shell::telemetry::enable(monotonic_us, std::env::var_os("R3_UX_STRESS").is_some());
    }
    let mut next_cache_sample = 0;
    let t_app = Instant::now();
    // 拼音简拼索引在后台建好，避免第一次打开输入法时卡一下。
    std::thread::spawn(crate::shell::input::warm_up);
    if std::env::var_os("R3_AUDIO_PROBE").is_some() {
        match std::env::var("R3_AUDIO_PROBE").as_deref() {
            Ok("params") => audio::probe_params(),
            _ => audio::probe(),
        }
        return;
    }

    if let Ok(p) = std::env::var("R3_COVER_TEST") {
        if std::env::var_os("R3_COVER_STATS").is_some() {
            cover::cache::check(&p);
            return;
        }
        let t = Instant::now();
        match cover::load(&p, 336) {
            Some(c) => eprintln!(
                "cover ok: pal {:04x}/{:04x} in {}ms",
                c.pal.0,
                c.pal.1,
                t.elapsed().as_millis()
            ),
            None => eprintln!("cover: none ({}ms)", t.elapsed().as_millis()),
        }
        return;
    }

    if std::env::var_os("R3_AUDIO_ONLY").is_some() {
        if let Some(mode)=std::env::var_os("R3_MUTED_EQ_CHECK") {
            audio::set_volume(0);
            let bands=match mode.to_str() {
                Some("5")=>5, Some("10")=>10, Some("20")=>20, _=>std::process::exit(2),
            };
            audio::configure_eq_check(bands);
        }
        let path = std::env::args().nth(1).unwrap_or_default();
        let check_pause=std::env::var_os("R3_CHECK_PAUSE").is_some();
        if check_pause {
            audio::set_volume(0);
            if dac::socket().2 { std::process::exit(2); }
        }
        let seek_test: Option<u32> = std::env::var("R3_SEEK_TEST")
            .ok()
            .and_then(|v| v.parse().ok());
        match audio::start_playback(&path) {
            Some(st) => {
                if check_pause {
                    use std::sync::atomic::Ordering::{Acquire, Release};
                    let sleep=|n|std::thread::sleep(Duration::from_millis(n));
                    let pos=||st.pos_frames.load(Acquire);
                    let mut start=0;
                    for i in 1..=5 {
                        sleep(850);
                        let running=pos();
                        st.playing.store(audio::PAUSED,Release);
                        sleep(650);
                        let p=pos();
                        sleep(450);
                        let end=pos();
                        eprintln!("pause-test cycle={i} from={start} playing={running} parked={p} end={end}");
                        if p!=end || running<=start || st.finished.load(Acquire)!=0 || st.error.lock().unwrap().is_some(){std::process::exit(3)}
                        start=end;
                        st.playing.store(audio::PLAYING,Release);
                    }
                    sleep(750);
                    let end=pos();
                    st.finished.store(1,Release);
                    for _ in 0..100 {if st.closed.load(Acquire)!=0 {break} sleep(20);}
                    if end<=start || st.closed.load(Acquire)==0 || st.error.lock().unwrap().is_some(){std::process::exit(4)}
                    eprintln!("pause-test PASS final={end}");
                    return;
                }
                let mut ticks = 0;
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    ticks += 1;
                    if ticks % 2 == 0 {
                        eprintln!(
                            "pos={}/{} ({}s)",
                            st.pos_frames.load(Ordering::Relaxed),
                            st.total_frames.load(Ordering::Relaxed),
                            st.pos_frames.load(Ordering::Relaxed)
                                / st.rate.load(Ordering::Relaxed).max(1)
                        );
                    }
                    if ticks == 4 {
                        if let Some(s) = seek_test {
                            eprintln!("seek test -> {}s", s);
                            st.seek_sec(s);
                        }
                    }
                    if st.finished.load(Ordering::Relaxed) != 0 {
                        break;
                    }
                }
            }
            None => eprintln!("audio-only: playback did not start"),
        }
        return;
    }

    // Run only for a UI session, before starting any persistence workers.
    // Nonzero exit leaves the supervisor's ADB maintenance path available.
    if let Err(e) = storage::init() {
        eprintln!("lyra storage unavailable: {e}");
        std::process::exit(1);
    }
    let mut fb = match Fb::open() {
        Some(fb) => fb,
        None => {
            eprintln!("cannot open framebuffer");
            std::process::exit(1);
        }
    };
    eprintln!(
        "fb {}x{} virtual {}x{} bpp {} stride {} pixclock {} margins {}/{}/{}/{} sync {} vmode {}",
        fb.var.xres,
        fb.var.yres,
        fb.var.xres_virtual,
        fb.var.yres_virtual,
        fb.var.bits_per_pixel,
        fb.fix.line_length,
        fb.var.pixclock,
        fb.var.left_margin,
        fb.var.right_margin,
        fb.var.upper_margin,
        fb.var.lower_margin,
        fb.var.sync,
        fb.var.vmode
    );
    let htotal = fb.var.xres
        + fb.var.left_margin
        + fb.var.right_margin
        + fb.var.hsync_len;
    let vtotal = fb.var.yres
        + fb.var.upper_margin
        + fb.var.lower_margin
        + fb.var.vsync_len;
    if fb.var.pixclock > 0 && htotal > 0 && vtotal > 0 {
        // 标准 fbdev 的 pixclock 是皮秒周期；JZFB 在本机直接填像素频率
        // 30,634,200（恰好 62*610*810）。按数量级兼容，避免把同一数值
        // 误当成皮秒后得到 0.066Hz。这里只推导控制器时序，不测量光子扫描。
        let denom = htotal as f64 * vtotal as f64;
        let (hz, source) = if fb.var.pixclock >= 1_000_000 {
            (fb.var.pixclock as f64 / denom, "pixel_clock_hz")
        } else {
            (1_000_000_000_000.0 / (fb.var.pixclock as f64 * denom), "pixclock_ps")
        };
        eprintln!(
            "fb timing htotal={htotal} vtotal={vtotal} refresh_hz={hz:.6} frame_period_us={:.1} source={source}",
            1_000_000.0 / hz.max(f64::EPSILON)
        );
    } else {
        eprintln!("fb timing refresh_hz=unknown source=pixclock_unavailable");
    }

    eprintln!("fb open at {}ms", t_app.elapsed().as_millis());

    let prefs = storage::read(PREFS).ok()
        .and_then(|t| shell::preferences::Preferences::decode(&t)).unwrap_or_default();
    let boot_dark = startup::dark(&prefs, load_dark(), shell::timepiece::unix());
    // Prepare the personal collection during the fixed boot animation.
    // No user-data writer has started yet. A failed spawn is recoverable.
    let collection = std::thread::Builder::new()
        .name("boot-collection".into())
        .spawn(personal::restore);
    let mut text = startup::load(&mut fb, boot_dark, t_app);
    eprintln!("font at {}ms", t_app.elapsed().as_millis());
    shell::start_memory_watch();
    let mut shell = Shell::new();
    let mut waves=audio::wave::Worker::new();
    // 播放状态持久化：队列、当前曲目、断点、模式与音量（Sprint 1 FR-1.1）。
    let mut qa_track = std::env::var("R3_QA_TRACK").ok()
        .filter(|_| std::env::var_os("R3_UXPROBE").is_some());
    if qa_track.is_none() { shell.set_persist_path(STATE_PATH); }
    shell.backup=storage::read(BACKUP).ok();
    shell.prefs = prefs;
    let (lists, likes) = collection.ok().and_then(|job| job.join().ok())
        .unwrap_or_else(personal::restore);
    if let Some(c)=lists.as_deref().and_then(shell::preferences::Collection::decode){shell.collection=c;}
    drop(lists);
    if let Ok(text)=storage::read(LYRIC_OFFSETS){
        if !shell.collection.load_offsets(&text){eprintln!("ignoring malformed lyric offsets");}
    }
    if let Some(text)=likes{shell.restore_favorites(&text);}
    let config=shell::writer::SettingsWriter::new().map_err(|e|eprintln!("settings writer: {e}")).ok();
    let preview_only=qa_track.is_some();
    let store=|path:&'static str,text:String|{
        if preview_only{return}
        if let Some(w)=&config{w.save(path,text)}
        else if let Err(e)=shell::writer::replace(path,&text){eprintln!("save {path}: {e}");}
    };
    let mut saved_state = storage::read(STATE_PATH).ok();
    if let Some(txt) = saved_state.as_deref() {
        shell.apply_saved_prefs(txt);
    }
    if shell.prefs.get("fixed")==1{shell.vol=shell.prefs.get("boot").clamp(0,shell.cap())}
    shell.vol=shell.vol.min(shell.cap());
    if let Some(txt)=saved_state.as_mut(){
        if shell.migrate_volume(txt) {
            *txt=txt.replacen("\nactive=1\n","\nactive=0\n",1);
            eprintln!("audio: legacy shared volume limited once to {}",shell.vol);
        }
    }
    if std::env::var_os("R3_NOLOCK").is_some() {
        shell.lock = 0;
    }
    if !storage::read(GRID_CONF).is_ok_and(|s| shell.restore_grid(&s)) {
        if let Some((widget_bottom, order)) = load_home_layout() {
            shell.set_home_layout(widget_bottom, order);
        }
    }
    // Apply a probe layout only to the non-persisting playback fixture.
    if preview_only {
        if let Ok(grid)=std::env::var("R3_QA_GRID"){assert!(shell.restore_grid(&grid));}
    }
    shell.set_dark(boot_dark);
    shell.brightness = boot_brightness(shell.prefs.data.get("brightness").copied(),read_i64(BL_PATH),bl_max());
    set_backlight_percent(shell.brightness);

    // 系统播放服务：独立线程持有解码与输出，UI 只发指令、只读快照。
    let service = playback::PlaybackService::new();
    let pb_state = service.state();
    let pb_api: Arc<dyn PlaybackApi> = Arc::new(service);
    dac::attach(Arc::downgrade(&pb_api));
    shell.attach_playback(pb_api, pb_state.clone());

    // Start from last scan's list so the UI comes up immediately; the card is
    // mounted and rescanned on a worker thread.
    let root = std::env::var("R3_MUSIC_DIR").unwrap_or_else(|_| MUSIC_ROOT.to_string());
    shell.library_root=Some(root.clone());
    let cache_text = std::fs::read_to_string(DB_PATH).unwrap_or_default();
    let cached = parse_cached(&root, &cache_text, Instant::now());
    let mut cache_fingerprint = cached_fingerprint(&cache_text);
    // The parsed tracks own their strings. Do not retain the TSV throughout
    // the event loop (or during the first rescan).
    drop(cache_text);
    let cached_n = cached.len();
    shell.set_tracks(cached);
    // 事件流先建立：挂载、电源这些生产者都在后台线程，第一条记录应当来自这次启动。
    system::event::init(system::event::LOG, monotonic_us() / 1000, realtime_us() / 1000);
    let boot_mounts = read_mounts();
    shell.device.card_ok = table_mounted(&boot_mounts, MOUNT_POINT);
    shell.device.card_ro = card_ro(&boot_mounts);
    report_card(shell.device.card_ok, card_present(), shell.device.card_ro);
    // 启动健康检查：上一条心跳还在，就说明上次没走正常退出（被 kill、panic
    // 或界面卡死）。这条记录是看门狗唯一的“事后证据”。
    if let Some(old) = system::watchdog::read(system::watchdog::BEAT) {
        system::event::report(
            monotonic_us() / 1000,
            system::event::Kind::Watchdog,
            "beat_stale",
            format!(
                "上次运行未正常退出 · pid={} uptime={}s seq={} state={}",
                old.pid, old.uptime_s, old.seq, old.state
            ),
        );
    }
    // 心跳只在这次运行期间有效，正常退出时由 Guard 删掉。
    let _beat_guard = system::watchdog::Guard::new(system::watchdog::BEAT);
    // 上次异常退出可能留下深度待机的睡眠标记，启动即清掉别让守护一直不判死。
    system::standby::clear_marker();
    // P3 唤醒源矩阵：把这次开机实测到的能力记一条。缺必需源时更要留证据，
    // 否则“按电源键没反应”只能靠人猜。
    {
        let matrix = system::standby::Matrix::read();
        let missing = matrix.missing_required();
        system::event::report(
            monotonic_us() / 1000,
            system::event::Kind::Power,
            if missing.is_empty() { "wake_ready" } else { "wake_missing" },
            matrix.summary(),
        );
    }
    // P4 校时：记下这次开机 RTC 与系统时钟的差。断电重启误差的验收就靠这条，
    // 没有它只能靠人对着表数秒。
    {
        let (code, detail) = system::clock::boot_line();
        system::event::report(monotonic_us() / 1000, system::event::Kind::Clock, code, detail);
    }
    // 缓存曲库就是上次扫描的结果：先恢复上次播放状态，不等卡片挂载和走查。
    // 如果之后扫描发现曲库变了，publish_scan 会按路径重映射当前曲与队列。
    if !shell.tracks.is_empty() {
        if let Some(txt) = saved_state.take() {
            let t_restore = Instant::now();
            shell.apply_saved(&txt);
            audio::set_volume(shell.wired_volume());
            eprintln!(
                "library: restored saved state from cache in {}us (queue={}, lists={}, position={}s)",
                t_restore.elapsed().as_micros(), shell.queue.len(), shell.collection.lists.len(),
                shell.playback.pos / shell.playback.rate.max(1)
            );
        }
    }
    shell.scanning = true;
    let (scan_tx, scan_rx) = std::sync::mpsc::channel();
    let cache_writer = shell::writer::LatestWriter::new("r3-cache", |(root, tracks, fp): (String, Arc<Vec<Track>>, Option<Fingerprint>)| {
        save_cached(&root, &tracks, fp);
    }).map_err(|e| eprintln!("library writer unavailable: {e}")).ok();
    unsafe { libc::signal(libc::SIGTERM, request_exit as *const () as usize); }
    let card_states = Arc::new(crate::ui_sync::UiSlot::<CardState>::new());
    let mut card_request = monitor_card(Arc::clone(&card_states), card_sample);
    let mut card_check_inflight = false;
    // 已经提示过的新事件数，避免同一条记录重复弹提示。
    let mut shown_events: u32 = 0;
    // 界面心跳。发送在界面线程，读 uptime 与写盘在系统工作线程。
    let mut last_beat = Instant::now();
    let mut beat_seq: u32 = 0;
    let mut scan_epoch = 1u64;
    let mut scan_inflight = true;
    let mut scan_pending = false;
    let mut card_removal_observed = false;
    let mut detached_session: Option<(u64, String)> = None;
    let (warm_tx, warm_rx) = std::sync::mpsc::channel::<crate::services::library::ReturningCard>();
    spawn_scan(root.clone(), scan_tx.clone(), scan_epoch,shell.scan_job.clone(),shell.tracks.clone(),cache_fingerprint,None);
    eprintln!(
        "library: {} cached tracks under {} (card mounted: {}), scanning",
        cached_n, root, shell.device.card_ok
    );

    let card_mounted = shell.device.card_ok;
    // 长稳定性脚本走设备文件，避免 adb shell 单命令长度限制；默认仍只读
    // R3_SCRIPT，未设置这些环境变量时不存在额外行为。
    let script_text = std::env::var("R3_SCRIPT_FILE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .or_else(|| std::env::var("R3_SCRIPT").ok());
    let mut script = script_text.map(|v| Script::parse(&v));
    // 旧 R3_PROF 每帧向 stderr/串口写一行，在本机实测足以把连续交互从
    // ~60fps 打到 ~30fps。计数仍归 prof，但逐帧文本必须显式打开；CSV 探针
    // 也只在内存环形缓冲记录，导出时才写文件。
    let prof_verbose = std::env::var_os("R3_PROF").is_some() && std::env::var_os("R3_PROF_VERBOSE").is_some();
    // uxprobe 输出逐帧 CSV；它比旧 phase 行更高频，单独开关以免改变
    // 正式轻量性能轮的 I/O 时序。
    let uxprobe = std::env::var_os("R3_UXPROBE").is_some();
    let ux_stall = prof_verbose && std::env::var_os("R3_UX_STALL").is_some();
    let ux_heap_back = std::env::var_os("R3_UX_HEAPBACK").is_some();
    let mut heap_back = if ux_heap_back {
        vec![Pixel::default(); W as usize * H as usize]
    } else {
        Vec::new()
    };
    let uxinput = std::env::var_os("R3_UXINPUT").is_some();
    let ux_dump_path = std::env::var("R3_UX_DUMP")
        .unwrap_or_else(|_| storage::FRAMES.to_string());
    let ux_dump_at_ms: u64 = std::env::var("R3_UX_DUMP_AT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(35_000);
    let stress = uxprobe && std::env::var_os("R3_UX_STRESS").is_some();
    let frame_cap = if stress { 8192 } else { UX_FRAME_CAP };
    let mut ux_frames = std::collections::VecDeque::with_capacity(if uxprobe { frame_cap } else { 0 });
    if stress {
        // Touch the fixed allocation before RSS sampling, not progressively over 20 rounds.
        ux_frames.resize(frame_cap, UxFrame::pack([-1; UX_FIELDS]));
        ux_frames.clear();
    }
    let mut ux_dropped: u64 = 0;
    let mut ux_exported = false;
    let mut ux_writer: Option<std::thread::JoinHandle<()>> = None;
    let mut window_idle_us = 0u64;
    if uxprobe {
        eprintln!(
            "uxprobe memory_cap={frame_cap} dump_at_ms={ux_dump_at_ms} path={ux_dump_path}"
        );
        unsafe {
            libc::signal(libc::SIGUSR1, request_ux_export as *const () as usize);
        }
    }

    // Queue actual bitmaps while the rest of startup runs. width() only
    // caches advances, so measuring here would still leave a cold snapshot.
    if let Some(t) = text.as_mut() {
        shell.prepare_first_labels(t);
    }

    if qa_track.is_some() {
        saved_state = None;
        shell.vol = shell.vol.min(4);
    }
    std::env::set_var("ALSA_CONFIG_PATH", "/usr/share/alsa/alsa.conf");
    dac::publish(&shell.prefs.dac_settings(),shell.device.wireless.is_some());
    init_mixer(shell.vol);
    let (eq_on, eq_gains, eq_pre) = load_eq();
    shell.eq_on = eq_on;
    shell.eq_gains = eq_gains;
    shell.eq_preamp = eq_pre;
    eq::publish(eq::Profile::new(|k|shell.prefs.get(k)));
    eq::set_enabled(eq_on);
    eq::set_gains(eq_gains);
    eq::set_manual(eq_pre!=0);
    eq::set_preamp(eq::preamp_db(eq_pre, eq_gains));
    let net = Arc::new(Mutex::new(NetState::default()));
    shell.device.bt_addr=std::fs::read_to_string("/sys/class/bluetooth/hci0/address").unwrap_or_default().trim().to_ascii_uppercase();
    let (bt_tx,bt_events)=bluetooth::start(shell.prefs.get("autoBT")==1);
    let mut bt_save=None;
    let sys_tx = spawn_sys_worker(net.clone(),pb_state.clone());
    let _ = sys_tx.send(SysJob::Dac);

    let mut current_cover = current_cover::CurrentCover::new()
        .map_err(|e| eprintln!("cover worker failed: {e}")).ok();
    let mut warm_pending = true;
    // 设置页与电池线程共享的充电上限档位。后台线程读不到 prefs，所以档位
    // 用原子量传递，界面线程每次偏好落盘时同步一次。
    let charge_pct = Arc::new(std::sync::atomic::AtomicI32::new(shell.prefs.get("chargeLimit")));
    let mut poller = Poller::new(&mut shell, net.clone(), charge_pct.clone());
    shell.device.card_ok = card_mounted;

    // Optional: start a track from argv[1].
    if let Some(p) = std::env::args().nth(1) {
        if let Some(i) = shell.tracks.iter().position(|t| t.path == p) {
            shell.play_track(i);
        }
    }

    let mut remote_fd=None;
    let ev_names = ["/dev/input/event1", "/dev/input/event0", "/dev/input/event2", "/dev/input/event3"];
    let mut fds: Vec<c_int> = Vec::new();
    let mut input_paths: Vec<&'static str> = Vec::new();
    let mut panel_fd = None;
    let mut panel_slot: Option<usize> = None;
    for name in ev_names {
        let remote=name=="/dev/input/event3";
        if remote && read_trim("/sys/class/input/event3/device/name").as_deref()!=Some("earpods_adc"){continue}
        if let Ok(c) = CString::new(name) {
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
            if fd >= 0 {
                // Goodix has its own KEY_POWER source, separate from GPIO.
                let input = name.trim_start_matches("/dev/input/");
                if read_trim(&format!("/sys/class/input/{input}/device/name")).as_deref() == Some("goodix-ts") {
                    panel_fd = Some(fd);
                    panel_slot = Some(fds.len());
                }
                if remote { remote_fd=Some(fd); shell.device.wired_keys=true; }
                fds.push(fd);
                input_paths.push(name);
            }
        }
    }
    eprintln!("input fds: {:?}", fds);

    let t0 = Instant::now();
    let t0_mono_us = monotonic_us();
    // Legacy control keeps the coherent SYN parser but uses the original
    // movement limit and the time at which the input was read.
    let ux_input = std::env::var_os("R3_UX_LEGACY").is_none_or(|v| v != "1")
        && std::env::var_os("R3_UX_INPUT").is_none_or(|v| v != "0");
    eprintln!("ux input absolute+event_time={ux_input}");
    let mut touches: Vec<_> = fds.iter().map(|_| touch::Stream::default()).collect();
    let gpio_debug = ensure_gpio_debugfs();
    spawn_touch_monitor(gpio_debug);
    let mut touch_reset: Option<TouchReset> = None;
    let mut touch_retry_at = Instant::now();
    let mut touch_pos = (0, 0);
    let mut gesture_moves: i64 = 0;
    let mut display = display_policy::Display::new();
    // 电源键长按：按住超过 800ms 弹滑动关机页，短按仍然是息屏/亮屏。
    let mut activity=0u64;
    let mut guarded=None;
    let mut volume_button: Option<VolumeButton> = None;
    let mut held_play=None;
    let mut saver_frame=0;
    let mut sleeping=false;
    let mut idle_since=0u64;
    let mut power_down: Option<u64> = None;
    let mut power_fired = false;
    let mut next_card_check = Instant::now() + CARD_CHECK;
    let mut dirty = true;
    let mut seek_pages=shell::seek_pages::SeekPages::default();
    let use_damage = !ux_heap_back && std::env::var_os("R3_UX_SEEK_ROWS").is_none_or(|v| v!="0");
    let mut auto_ended = false;
    // Diagnostic launches and binaries outside the two installation paths
    // must never publish a cold-boot theme.
    let interactive_boot = !preview_only && !stress && script.is_none();
    let tf_covers = root == MUSIC_ROOT
        && std::env::current_exe().is_ok_and(|path| installed_player(&path));
    let mut boot_logo = boot_logo::Monitor::new(
        boot_dark, interactive_boot
            && std::env::var_os("R3_PROF").is_none()
            && std::env::current_exe().is_ok_and(|path| installed_player(&path)),
    );
    let mut first_flip = true;
    let mut deferred_index = None;
    let mut departure: Option<startup::Departure> = None;
    let mut boot_needs_glyphs = false;
    let mut boot_glyph_wait = None;
    let mut dump_ticks = 0u32;
    let mut last_draw = Instant::now() - Duration::from_secs(1);
    // The pan ioctl already waits for the controller. Keep the old 12 ms
    // draw gate available for displays where this is not the case.
    let ux_frame = std::env::var_os("R3_UX_FRAME").is_none_or(|v| v != "0");
    let frame_gate_ms = if ux_frame { 0 } else { 12 };
    eprintln!("ux frame gate={frame_gate_ms}ms");
    let mut last_progress = Instant::now() - Duration::from_secs(1);
    let mut panel_guard_next = Instant::now();
    let mut flip_fail_next = Instant::now();
    let mut lamp_sent=0u8;
    let mut lamp_retry=Instant::now();
    let mut zone=shell.prefs.get("zone4");
    let mut correction=shell.prefs.get("clockOffset");
    let mut listen_sample=None;
    let mut hw_bright = shell.brightness;
    let mut save_bright_at:Option<Instant>=None;
    // 深度待机（硬件级内核 suspend）：门限与原来的应用级浅待机一致，
    // 满足后先熄电源灯再按原厂顺序写 /sys/power/state 的 mem。
    // suspend_at 是给灯效/事件这些工作线程留的落盘时间。
    let mut standby_since: Option<(u64, audio::PcmStandby)> = None;
    let mut suspend_at: Option<Instant> = None;
    let mut clear_marker_at: Option<Instant> = None;
    let mut standby_wake: Option<system::standby::Wake> = None;
    let mut standby_block: Option<system::standby::Gate> = None;
    let touch_log = std::env::var_os("R3_TOUCH_LOG").is_some();
    let memprof = std::env::var_os("R3_MEMPROF").is_some();
    let mut next_memprof = Instant::now();
    let trace = std::env::var_os("R3_TRACE").is_some() || Path::new("/usr/data/r3dev/trace").exists();
    let mut frames_drawn: u64 = 0;
    let mut last_fps = Instant::now();
    let mut fps_frames: u64 = 0;
    let mut draw_us_sum: u64 = 0;
    let mut draw_us_max: u64 = 0;
    let mut draw_us_n: u64 = 0;
    // 上一轮 select 的等待时长：配合 draw/flip 一起看，才知道帧率是被
    // 画得慢、翻页慢还是等事件拖住的。
    let mut sel_us: u64 = 0;
    // UX 诊断计数：只在 R3_UXPROBE 下输出，不参与交互状态机。
    let mut input_first_event_us: Option<u64> = None;
    let mut input_last_age_us: Option<u64> = None;
    let mut invalid_times = 0;
    let mut pending_events = 0u64;
    let mut read_cap_hits = 0;
    let mut still_readable = 0;
    let mut gesture_id: u64 = 0;
    let mut gesture_phase: i64 = 0; // 0=idle,1=down,2=move,3=up,4=fling
    let mut previous_flip = None;
    let mut input_stage_us: u64 = 0;
    let mut input_read_stage_us: u64 = 0;
    let mut input_dispatch_stage_us: u64 = 0;
    let mut assets_stage_us: u64 = 0;
    let mut cover_stage_us: u64 = 0;
    let mut tail_mark0: u64 = 0;
    let mut tail_mark1: u64 = 0;
    let mut actions_stage_us: u64 = 0;
    let mut poller_stage_us: u64 = 0;
    let mut poller_cpu_us: u64 = 0;
    let mut poller_refresh_us: u64 = 0;
    let mut poller_beat_us: u64 = 0;
    let mut poller_card_us: u64 = 0;
    let mut pump_async_us: u64 = 0;
    let mut idle_prep_us: u64 = 0;
    let mut prev_present_in_motion = false;
    let mut script_stage_us: u64 = 0;
    let mut persist_stage_us: u64 = 0;
    let mut trim_stage_us: u64 = 0;
    let mut scan_stage_us: u64 = 0;
    let mut prev_prefetch_us: u64 = 0;
    // A blocking pan is not proof of idle CPU time. Under load the LCD
    // driver can keep the CPU occupied. Never run the next draw, input
    // dispatch, persistence or a worker at realtime priority.
    let nice_rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -12) };
    eprintln!("{BUILD}: normal scheduler, UI nice -12 rc={nice_rc}");
    ui_diag(&format!("start nice={nice_rc} pid={} build={}", std::process::id(), env!("CARGO_PKG_VERSION")));
    let mut scan_clock = phase::Phase::default();
    let mut last_present = Instant::now();
    let mut loops_since_present: u64 = 0;
    let mut ux_rc_errors: u64 = 0;
    let mut ux_idle_loops: u64 = 0;
    let mut ux_gate_waits: u64 = 0;
    // 列表滑动/动画期间的帧间隔与阶段耗时，窗口结束后汇总写入 ui-diag.log；
    // 期间单帧超过 45ms 写 stall 明细，用于定位偶发“卡屏”是画得慢、翻页慢、
    // 轮询慢还是输入链路慢。
    let mut prev_present_mono: Option<u64> = None;
    let mut motion_started_mono: Option<u64> = None;
    let mut motion_frames: u64 = 0;
    let mut motion_gap_sum: u64 = 0;
    let mut motion_max_gap: u64 = 0;
    let mut motion_max_draw: u64 = 0;
    let mut motion_max_flip: u64 = 0;
    let mut motion_max_sel: u64 = 0;
    let mut motion_max_poll: u64 = 0;
    let mut motion_max_input: u64 = 0;
    let mut motion_rows_w_max: u64 = 0;
    let mut motion_glyphs_max: u64 = 0;
    let mut stall_log_at = Instant::now() - Duration::from_secs(1);
    let mut prev_present_faults = thread_faults();

    let mut tp = Instant::now();
    loop {
        let mut presented_this = false;
        if EXIT_REQUESTED.load(Ordering::Relaxed) {
            if !shell.tracks.is_empty() { shell.persist_now(); }
            if let Some(writer) = ux_writer.take() { let _ = writer.join(); }
            return; // Drop joins both writers outside the signal handler.
        }
        while let Ok(status)=bt_events.try_recv(){
            shell.device.bt_up=status.on;
            shell.device.bt_devices=status.devices;
            shell.device.bt_busy=status.busy;
            shell.device.bt_native=status.level;
            shell.device.bt_scanning=status.scanning;
            if shell.device.wireless!=status.output {
                shell.change_output(status.output);
                if dac::publish(&shell.prefs.dac_settings(),shell.device.wireless.is_some()){let _=sys_tx.send(SysJob::Dac);}
                audio::set_volume(shell.wired_volume());
                audio::set_wireless_volume(if shell.device.wireless.is_some(){shell.vol}else{0});
                eprintln!("bt: output {}",shell.bt_format());
            }
            if let Some(mac)=status.forgotten{
                shell.prefs.data.remove(&shell::bt_key(&mac));
                shell.save_prefs();
            }
            if !status.message.is_empty(){shell.show_toast(status.message);}
            dirty=true;
        }
        let t_loop = Instant::now();
        let loop_now_ms = t0.elapsed().as_millis() as u64;
        // Keep the one-shot automatic snapshot off the touch path. A manual
        // export still takes a snapshot immediately, even during a long fling.
        if uxprobe && ux_writer.as_ref().is_none_or(|job| job.is_finished())
            && (UX_EXPORT_REQUESTED.swap(false, Ordering::Relaxed)
                || (!ux_exported && loop_now_ms >= ux_dump_at_ms && !shell.needs_frame(loop_now_ms)
                    && !matches!(gesture_phase, 1 | 2)))
        {
            let frames = ux_frames.clone();
            let path = ux_dump_path.clone();
            let tasks = task_path.clone();
            let dropped = ux_dropped;
            ux_writer = std::thread::Builder::new().name("frame-export".into())
                .stack_size(128 * 1024).spawn(move || {
                    background_priority();
                    if let Some(file) = tasks {
                        match shell::telemetry::export(&file) {
                            Ok((rows, dropped)) => eprintln!("uxtasks exported rows={rows} dropped={dropped}"),
                            Err(err) => eprintln!("uxtasks export failed: {err}"),
                        }
                    }
                    export_ux_frames(Path::new(&path), &frames, dropped);
                }).map_err(|err| eprintln!("uxframes worker failed: {err}")).ok();
            if ux_writer.is_some() {
                task_path = None;
            }
            ux_exported = true;
        }
        let prior_to_loop_us = last_present.elapsed().as_micros() as u64;
        loops_since_present = loops_since_present.saturating_add(1);
        let now = t0.elapsed().as_millis() as u64;
        let motion_now = shell.in_motion();
        if motion_now && motion_started_mono.is_none() {
            motion_started_mono = Some(monotonic_us());
            motion_frames = 0;
            motion_gap_sum = 0;
            motion_max_gap = 0;
            motion_max_draw = 0;
            motion_max_flip = 0;
            motion_max_sel = 0;
            motion_max_poll = 0;
            motion_max_input = 0;
            motion_rows_w_max = 0;
            motion_glyphs_max = 0;
        } else if !motion_now {
            if let Some(start) = motion_started_mono.take() {
                prev_present_in_motion = false;
                if motion_frames >= 3 {
                    let dur_ms = monotonic_us().saturating_sub(start) / 1000;
                    let avg_ms = motion_gap_sum / motion_frames / 1000;
                    ui_diag_fmt(format_args!(
                        "motion frames={} dur_ms={} gap_avg_ms={} gap_max_ms={} draw_max_ms={} flip_max_ms={} sel_max_ms={} poll_max_ms={} input_max_ms={} rows_w_max={} glyphs_max={} route={:?} playing={} lit={}",
                        motion_frames, dur_ms, avg_ms,
                        motion_max_gap / 1000, motion_max_draw / 1000,
                        motion_max_flip / 1000, motion_max_sel / 1000,
                        motion_max_poll / 1000, motion_max_input / 1000,
                        motion_rows_w_max, motion_glyphs_max,
                        shell.route, shell.playback.playing, display.lit
                    ));
                }
            }
        }
        let t_script_stage = Instant::now();
        if let Some(sc) = script.as_mut() {
            if sc.active() {
                sc.tick(now, &mut shell, &mut dirty);
            }
        }
        script_stage_us = t_script_stage.elapsed().as_micros() as u64;
        // Goodix 驱动异常时可能屏蔽中断却把 INT 留在低电平，或控制器不应答；
        // 后台 touch-mon 线程发现后置请求位，界面线程在这里完成解绑/重绑
        // Goodix-TS（触发驱动完整复位与重新配置）并重开 event 节点。
        let mut touch_timer_us: Option<u64> = None;
        let touch_now = Instant::now();
        let mut touch_start: Option<&'static str> = None;
        if let Some(mut rs) = touch_reset.take() {
            TOUCH_MON_ACTIVE.store(false, Ordering::Relaxed);
            if touch_now >= rs.at {
                match rs.step {
                    1 => {
                        if let Err(e) = std::fs::write(format!("{GOODIX_DRV}/bind"), GOODIX_DEV) {
                            ui_diag(&format!("touch_recover bind_err={e}"));
                        }
                        rs.step = 2;
                        rs.at = touch_now + Duration::from_millis(80);
                        rs.retries = 0;
                        touch_reset = Some(rs);
                    }
                    _ => {
                        let newfd = panel_slot.map(|slot| open_input_path(input_paths[slot])).unwrap_or(-1);
                        if newfd >= 0 {
                            if let Some(slot) = panel_slot {
                                fds[slot] = newfd;
                                touches[slot] = touch::Stream::default();
                                panel_fd = Some(newfd);
                                TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                                ui_diag(&format!("touch_recover ok fd={newfd} retries={}", rs.retries));
                                touch_reset = None;
                            } else {
                                unsafe { libc::close(newfd); }
                                touch_reset = None;
                            }
                        } else {
                            rs.retries += 1;
                            if rs.retries % 20 == 0 {
                                let _ = std::fs::write(format!("{GOODIX_DRV}/bind"), GOODIX_DEV);
                                ui_diag(&format!("touch_recover reopen_wait retries={}", rs.retries));
                            }
                            rs.at = touch_now + Duration::from_millis(50);
                            touch_reset = Some(rs);
                        }
                    }
                }
            } else {
                touch_reset = Some(rs);
            }
            if let Some(rs) = touch_reset.as_ref() {
                touch_timer_us = Some(rs.at.saturating_duration_since(touch_now).as_micros() as u64 + 500);
            } else {
                touch_timer_us = Some(1_000);
            }
        } else if display.lit && !fb.panel.suspended() && panel_slot.is_some() {
            if panel_fd.is_none() {
                if touch_now >= touch_retry_at { touch_start = Some("fd_lost"); }
            } else {
                TOUCH_MON_ACTIVE.store(true, Ordering::Relaxed);
                if touch_now >= touch_retry_at {
                    match TOUCH_REQ.swap(TOUCH_REQ_NONE, Ordering::Relaxed) {
                        TOUCH_REQ_LOW => touch_start = Some("gpio_low"),
                        TOUCH_REQ_DEAD => touch_start = Some("i2c_dead"),
                        _ => {}
                    }
                } else {
                    TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                    touch_timer_us = Some(3_000_000);
                }
            }
        } else {
            TOUCH_MON_ACTIVE.store(false, Ordering::Relaxed);
            TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
        }
        if let Some(reason) = touch_start {
            let low_before = if gpio_debug { goodix_int_low() } else { None };
            match std::fs::write(format!("{GOODIX_DRV}/unbind"), GOODIX_DEV) {
                Ok(_) => {
                    TOUCH_MON_ACTIVE.store(false, Ordering::Relaxed);
                    TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                    if let Some(slot) = panel_slot {
                        let old = fds[slot];
                        if old >= 0 { unsafe { libc::close(old); } }
                        fds[slot] = -1;
                        touches[slot] = touch::Stream::default();
                    }
                    panel_fd = None;
                    touch_reset = Some(TouchReset {
                        step: 1,
                        at: touch_now + Duration::from_millis(50),
                        retries: 0,
                    });
                    ui_diag(&format!(
                        "touch_recover start reason={reason} low={low_before:?}"
                    ));
                    touch_timer_us = Some(50_500);
                }
                Err(e) => {
                    ui_diag(&format!("touch_recover unbind_err={e} reason={reason}"));
                    touch_retry_at = touch_now + Duration::from_secs(3);
                    TOUCH_REQ.store(TOUCH_REQ_NONE, Ordering::Relaxed);
                    touch_timer_us = Some(3_000_000);
                }
            }
        }
        let mut set: libc::fd_set = unsafe { std::mem::zeroed() };
        unsafe { libc::FD_ZERO(&mut set) };
        let mut maxfd = -1;
        for &fd in &fds {
            if fd < 0 { continue; }
            unsafe { libc::FD_SET(fd, &mut set) };
            if fd > maxfd {
                maxfd = fd;
            }
        }
        // 播放状态落盘：关键状态变化立刻写，其余最多 5 秒一次。
        let t_persist = Instant::now();
        if saved_state.is_none(){shell.persist_tick();}
        persist_stage_us = t_persist.elapsed().as_micros() as u64;
        let t_trim = Instant::now();
        shell.refresh_mem_available();
        shell.maybe_trim_memory(now);
        trim_stage_us = t_trim.elapsed().as_micros() as u64;
        if memprof && Instant::now() >= next_memprof {
            eprintln!("{}", shell.debug_mem_line(now));
            next_memprof = Instant::now() + Duration::from_millis(1000);
        }
        let mut animating = display.may_draw() && shell.frame_due(now);
        // 手指按下或移动时按面板节拍重绘，而不是等下一个触摸事件。锁屏滑动、
        // 桌面拖拽、列表跟手都靠这一条保持一帧一个扫描周期：事件通常 20ms 一个，
        // 只按事件画会把间隔量化成 16.2ms / 32.4ms 交替。
        let parked = gesture_phase == 2 && shell.stationary_window(now);
        let touch_live = matches!(gesture_phase, 1 | 2) && !parked;
        let assets_pending = shell.assets_pending();
        // 电源键按住到 800ms 就立刻弹关机页，不等松手。
        if let Some(t) = power_down {
            if !power_fired && (t0.elapsed().as_millis() as u64).saturating_sub(t) >= 800 {
                power_fired = true;
                if !display.lit {
                    fb.wake_display(&mut display, hw_bright);
                }
                shell.open_power();
                dirty = true;
            }
        }
        // The scripted-input harness has no fds to wake select, so keep the
        // loop ticking while it is replaying a gesture.
        let script_live = script.as_ref().map(|s| s.active()).unwrap_or(false);
        let glyph_waiting = text.as_ref().is_some_and(|t| t.async_waiting());
        let gate_remaining = Duration::from_millis(frame_gate_ms).saturating_sub(last_draw.elapsed());
        let power_us = power_down.filter(|_| !power_fired)
            .map(|start| (start + 800).saturating_sub(now) * 1000);
        let volume_us = volume_button.as_ref().map(|b| b.next.saturating_sub(now) * 1000);
        let progress_us = shell.progress_visible()
            .then(|| Duration::from_millis(250).saturating_sub(last_progress.elapsed()).as_micros() as u64);
        let timer_us = [shell.quiet_wait_us(now), progress_us, touch_timer_us].into_iter().flatten().min();
        // The cached desktop draws in one scan. Keep evdev in select and
        // collect contacts for that scan instead of painting an old point
        // immediately after the previous pan. Initial touch, release and
        // every other route retain the normal immediate input path.
        // Under concurrent cover/SD work the main thread can lose several
        // milliseconds between select and the blocking pan. Give a moving
        // desk more time to reach that scan, without polling or raising its
        // priority. The initial contact, re-grab and other screens bypass it.
        const HOME_LEAD_US:u64 = phase::HOME_LEAD_US;
        let page_latch = ux_frame && display.lit && !script_live
            && shell.tracking_home_page(now);
        let home_wait = if page_latch {
            scan_clock.wait_us(monotonic_us(),HOME_LEAD_US,false)
        } else {0};
        let refresh_timeout_us = display_policy::Wait {
            display: display.may_draw(),
            refresh: dirty || animating || touch_live,
            script: script_live,
            assets: assets_pending || glyph_waiting,
            gate_us: (gate_remaining.as_micros() as u64).max(home_wait),
            timer_us,
            volume_us,
            power_us,
        }.micros();
        let mut tv = libc::timeval {
            tv_sec: 0,
            tv_usec: refresh_timeout_us as _,
        };
        let parked_at = if parked { monotonic_us() } else { 0 };
        let t_sel = Instant::now();
        let rc = unsafe {
            libc::select(
                maxfd + 1,
                &mut set,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut tv,
            )
        };
        sel_us = t_sel.elapsed().as_micros() as u64;
        // Count at most the requested sleep. Stop at the first evdev
        // timestamp so a late wakeup after release stays visible.
        let mut parked_us = if parked { sel_us.min(refresh_timeout_us) } else { 0 };
        if rc < 0 {
            ux_rc_errors = ux_rc_errors.saturating_add(1);
            continue;
        }
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase select+script {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();

        let t_input_stage = Instant::now();
        let mut input_read_us = 0u64;
        assets_stage_us = 0;
        cover_stage_us = 0;
        let mut input_dispatch_us = 0u64;
        let mut input_dispatch_cpu_us = 0u64;
        let mut input_batch_events = 0u64;
        let mut input_backlog_events = 0u64;
        let mut backlog_known = true;
        for idx in 0..fds.len() {
            let fd = fds[idx];
            if fd < 0 { continue; }
            let panel = panel_slot == Some(idx);
            let stream = &mut touches[idx];
            if uxprobe {
                let mut readable: libc::c_int = 0;
                if unsafe { libc::ioctl(fd, libc::FIONREAD, &mut readable) } != 0 {
                    backlog_known = false;
                } else if readable > 0 {
                    input_backlog_events = input_backlog_events.saturating_add(
                        (readable as u64).div_ceil(size_of::<InputEvent>() as u64),
                    );
                }
            }
            if unsafe { libc::FD_ISSET(fd, &set) } == false {
                continue;
            }
            let mut reads = 0u32;
            loop {
                reads += 1;
                if reads > 256 {
                    read_cap_hits += 1;
                    // 本轮已处理足够多输入，让绘制和后台动作有机会运行；
                    // fd 保持可读，下一轮 select 会立即继续读取。生产环境
                    // 不设 R3_UXINPUT 也要限制，防止输入洪峰饿死绘制。
                    break;
                }
                let mut ev: InputEvent = unsafe { std::mem::zeroed() };
                let t_read = ux_stall.then(Instant::now);
                let n = unsafe {
                    libc::read(
                        fd,
                        &mut ev as *mut InputEvent as *mut c_void,
                        size_of::<InputEvent>(),
                    )
                };
                if let Some(t_read) = t_read {
                    input_read_us = input_read_us.saturating_add(t_read.elapsed().as_micros() as u64);
                }
                if n < 0 {
                    let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                    if err == libc::ENODEV || err == libc::EIO || err == libc::EBADF {
                        unsafe { libc::close(fd); }
                        fds[idx] = -1;
                        if volume_button.as_ref().is_some_and(|b| b.fd == fd) { volume_button = None; }
                        if panel_slot == Some(idx) {
                            panel_fd = None;
                            ui_diag(&format!("touch_fd_lost err={err}"));
                        }
                    }
                    break;
                }
                if n != size_of::<InputEvent>() as isize {
                    break;
                }
                if ev.type_ == EV_SYN && ev.code == 3 && volume_button.as_ref().is_some_and(|b| b.fd == fd) {
                    volume_button = None;
                }
                if remote_fd==Some(fd) && (ev.type_!=EV_KEY || !remote_allowed(ev.code,
                    shell.prefs.get("remote")==1,shell.device.jacks)){ continue; }
                if panel && ev.type_ == EV_KEY && ev.code == KEY_POWER {
                    let allowed = !display.lit && power_down.is_none()
                        && shell.prefs.get("wakeDouble") == 1;
                    if fb.panel.gesture_key(ev.value, allowed) {
                        fb.wake_display(&mut display, hw_bright);
                        standby_wake = Some(system::standby::Wake::Touch);
                        input_batch_events += 1;
                        dirty = true;
                    }
                    continue;
                }
                // Native doze produces a completed gesture key, not taps.
                // Suppress raw coordinates while powered down. Keep the old
                // double tap path only if the driver could not be armed.
                if panel && fb.panel.suspended() {
                    if ev.type_ == EV_ABS && ev.code == ABS_MT_TRACKING_ID && ev.value >= 0 {
                        ui_diag(&format!(
                            "touch_blocked lit={} panel={} lock={} route={:?}",
                            display.lit,
                            fb.panel.mode_name(),
                            shell.lock,
                            shell.route
                        ));
                    }
                    if ev.type_ == EV_SYN && ev.code == 3 { fb.panel.cancel_key(); }
                    continue;
                }
                if panel && !display.lit {
                    // Neither an ignored touch nor the first tap extends the
                    // idle shutdown deadline or schedules a render.
                    display.observe_dark(ev.type_, ev.code, ev.value);
                } else if ev.type_ != EV_SYN {
                    // 是否有新输入参与绘制调度不能依赖诊断开关。
                    input_batch_events = input_batch_events.saturating_add(1);
                }
                let report = ev.type_ == EV_SYN && ev.code == 0;
                let timed = uxinput || ((parked_us > 0 || uxprobe) && ev.type_ != EV_SYN) || (ux_input && report);
                let now_us = if timed { monotonic_us() } else { 0 };
                let event_us = if timed { ev.mono_time(now_us) } else { None };
                if parked_us > 0 && ev.type_ != EV_SYN {
                    parked_us = parked_us.min(event_us.unwrap_or(0).saturating_sub(parked_at));
                }
                if uxprobe && ev.type_ != EV_SYN {
                    pending_events += 1;
                    if let Some(us) = event_us {
                        if input_first_event_us.is_none_or(|first| us < first) {
                            input_last_age_us = Some(now_us - us);
                            input_first_event_us = Some(us);
                        }
                    } else { invalid_times += 1; }
                }
                if uxinput {
                    eprintln!("uxinput {},{},{},{},{},{},evdev{}",
                        t0.elapsed().as_millis(), event_us.map_or(-1, |us| us as i64),
                        event_us.map_or(-1, |us| (now_us - us) as i64),
                        ev.type_, ev.code, ev.value, fds.iter().position(|x| *x == fd).unwrap_or(9));
                }
                if ev.type_ == EV_KEY && ev.code != BTN_TOUCH && ev.value == 1 {
                    if matches!(ev.code, KEY_VOLUMEUP | KEY_VOLUMEDOWN) && remote_fd != Some(fd) {
                        if volume_button.as_ref().is_some_and(|b| b.fd == fd && b.code == ev.code) { continue; }
                        let at = t0.elapsed().as_millis() as u64;
                        volume_button = volume_permitted(&mut guarded, fd, ev.code, at,
                            !display.lit && shell.prefs.get("guard")==1)
                            .then(|| VolumeButton::new(fd, ev.code, at, display.lit, &shell));
                    } else { volume_button = None; }
                    // 记下电源键按下的时刻，主循环据此判定长按。
                    if ev.code==KEY_PLAYPAUSE && remote_fd!=Some(fd){held_play=Some(t0.elapsed().as_millis() as u64);}
                    if ev.code == KEY_POWER {
                        power_down = Some(t0.elapsed().as_millis() as u64);
                        power_fired = false;
                    }
                } else if ev.type_ == EV_KEY && ev.code != BTN_TOUCH && ev.value == 0 {
                    // 短按在松开时执行，已经连续步进的按键不补发。
                    let n2 = t0.elapsed().as_millis() as u64;
                    if trace {
                        eprintln!("key code={} value={}", ev.code, ev.value);
                    }
                    if matches!(ev.code, KEY_VOLUMEUP | KEY_VOLUMEDOWN) {
                        if remote_fd == Some(fd) {
                            if !volume_permitted(&mut guarded, fd, ev.code, n2,
                                !display.lit && shell.prefs.get("guard")==1) { continue; }
                        } else {
                            if !volume_button.as_ref().is_some_and(|b| b.fd == fd && b.code == ev.code) { continue; }
                            let b = volume_button.take().unwrap();
                            if b.repeated || !b.valid(display.lit, &shell) { continue; }
                        }
                    }
                    let long_play=ev.code==KEY_PLAYPAUSE && remote_fd!=Some(fd) && held_play.take().is_some_and(|t|n2.saturating_sub(t)>=700);
                    if matches!(ev.code,KEY_PLAYPAUSE|KEY_NEXTSONG|KEY_PREVIOUSSONG)&&shell.prefs.get("keylock")==1&&(!display.lit||shell.lock>0){continue}
                    if display.lit && remote_fd!=Some(fd) && shell.clock_key(ev.code) {dirty=true;continue}
                    match ev.code {
                        KEY_PLAYPAUSE => {
                            if long_play {
                                if !display.lit {fb.wake_display(&mut display, hw_bright);}
                                shell.saver_since=None;
                                shell.play_key_held(n2);
                            }else{shell.toggle_play();}
                            dirty = true;
                        }
                        KEY_NEXTSONG => {
                            shell.next_track();
                            dirty = true;
                        }
                        KEY_PREVIOUSSONG => {
                            shell.prev_track();
                            dirty = true;
                        }
                        KEY_VOLUMEUP | KEY_VOLUMEDOWN => {
                            volume_key(&mut shell, ev.code, false, n2, display.lit, uxinput);
                            dirty = true;
                        }
                        KEY_POWER => {
                            let held = power_down
                                .take()
                                .map(|t| n2.saturating_sub(t))
                                .unwrap_or(0);
                            if power_fired {
                                // 长按已经弹过关机页，松手不再切背光。
                            } else if held >= 800 {
                                if !display.lit {
                                    fb.wake_display(&mut display, hw_bright);
                                    standby_wake = Some(system::standby::Wake::Key);
                                }
                                shell.open_power();
                                dirty = true;
                            } else {
                                if display.lit {
                                    blank_display(&mut display, &mut shell, n2);
                                } else {
                                    fb.wake_display(&mut display, hw_bright);
                                    standby_wake = Some(system::standby::Wake::Key);
                                }
                                dirty = true;
                            }
                        }
                        _ => {}
                    }
                } else {
                    let t_dispatch = (ux_stall && report).then(|| (Instant::now(), thread_cpu_us()));
                    stream.feed(&ev, ux_input, |action| {
                        let n2 = event_us.filter(|_| ux_input)
                            .and_then(|us| us.checked_sub(t0_mono_us))
                            .map(|us| us / 1000)
                            .unwrap_or_else(|| t0.elapsed().as_millis() as u64);
                        if trace || touch_log { eprintln!("touch {action:?} t={n2}"); }
                        let enabled = !display.lit && panel && power_down.is_none()
                            && shell.prefs.get("wakeDouble") == 1;
                        match display.route_touch(&action, n2, enabled, shell.saver_since.is_some()) {
                            TouchRoute::Ignore => {
                                if let Touch::Down(x, y) = action {
                                    ui_diag(&format!(
                                        "touch_ignored {x},{y} lit={} panel={} lock={} route={:?} saver={}",
                                        display.lit, fb.panel.mode_name(), shell.lock,
                                        shell.route, shell.saver_since.is_some()
                                    ));
                                }
                                return;
                            }
                            TouchRoute::Wake => {
                                set_backlight_percent(hw_bright);
                                standby_wake = Some(system::standby::Wake::Touch);
                                input_batch_events += 1;
                                dirty = true;
                                return;
                            }
                            TouchRoute::DismissSaver => {
                                shell.saver_since = None;
                                dirty = true;
                                return;
                            }
                            TouchRoute::Forward => {}
                        }
                        match action {
                            Touch::Down(x,y) => {
                                touch_pos = (x,y);
                                gesture_id = gesture_id.wrapping_add(1).max(1);
                                gesture_phase = 1;
                                gesture_moves = 0;
                                let handled = shell.contact_down(x,y,n2);
                                ui_diag_fmt(format_args!(
                                    "down {x},{y} handled={handled} lit={} panel={} lock={} route={:?} {}",
                                    display.lit, fb.panel.mode_name(), shell.lock, shell.route,
                                    shell.diag_flags_display()
                                ));
                                if !handled {
                                    // DOWN caught a stationary frame or cancelled
                                    // the active page slide. Drop only the stale
                                    // pre-select animation hint. Never clear dirty.
                                    animating = false;
                                    // Leave the first moving frame a quiet slot
                                    // even if the card is still being indexed.
                                    LAST_PAGE_MS.store((monotonic_us()/1000) as u32,Ordering::Relaxed);
                                    return;
                                }
                            }
                            Touch::Move(x,y) => {
                                touch_pos = (x,y);
                                gesture_phase = 2;
                                gesture_moves += 1;
                                shell.mv(x, y, n2);
                            }
                            Touch::Up(x,y) => {
                                touch_pos = (x,y);
                                gesture_phase = 3;
                                shell.up(x, y, n2);
                                ui_diag_fmt(format_args!(
                                    "up {x},{y} lock={} route={:?} {}",
                                    shell.lock, shell.route, shell.diag_flags_display()
                                ));
                            }
                            Touch::Cancel => {
                                gesture_phase = 5;
                                shell.cancel_touch();
                            }
                        }
                        dirty = true;
                    });
                    if let Some((t_dispatch, cpu0)) = t_dispatch {
                        input_dispatch_us = input_dispatch_us
                            .saturating_add(t_dispatch.elapsed().as_micros() as u64);
                        input_dispatch_cpu_us = input_dispatch_cpu_us
                            .saturating_add(thread_cpu_us().saturating_sub(cpu0));
                    }
                }
            }
            if uxprobe {
                // evdev often lacks FIONREAD. poll(0) independently detects an undrained fd.
                let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                if unsafe { libc::poll(&mut pfd, 1, 0) } < 0 {
                    still_readable = -1;
                } else if still_readable >= 0 && pfd.revents & libc::POLLIN != 0 {
                    still_readable += 1;
                }
            }
        }

        if let Some(mut b) = volume_button.take() {
            let at = t0.elapsed().as_millis() as u64;
            if b.valid(display.lit, &shell) {
                match b.tick(at, VolumeButton::held) {
                    Some(false) => volume_button = Some(b),
                    Some(true) => {
                        if !(display.lit && shell.clock_key(b.code))
                            && volume_key(&mut shell, b.code, true, at, display.lit, uxinput) {
                            volume_button = Some(b);
                        }
                        input_batch_events += 1;
                        dirty = true;
                    }
                    None => {}
                }
            }
        }
        if input_batch_events > 0 || animating {
            let at=monotonic_us();
            LAST_MOTION.store(at as u32, Ordering::Relaxed);
            if shell.tracking_home_page(t0.elapsed().as_millis() as u64) {
                LAST_PAGE_MS.store((at/1000)as u32,Ordering::Relaxed);
            }
        }
        input_read_stage_us = t_input_stage.elapsed().as_micros() as u64;
        // Complete evdev batches first. Defer background image delivery while dark.
        let t_assets = Instant::now();
        if display.lit && shell.poll_assets() {
            dirty = true;
        }
        assets_stage_us = t_assets.elapsed().as_micros() as u64;
        // The player can promote full-size neighbours during a swipe.
        // The worker still isolates unrelated window transitions.
        let t_cover = Instant::now();
        if let Some(worker) = current_cover.as_mut() {
            dirty |= worker.poll_shell(&mut shell, display.lit);
        }
        cover_stage_us = t_cover.elapsed().as_micros() as u64;

        input_stage_us = t_input_stage.elapsed().as_micros() as u64;
        input_read_stage_us = input_read_stage_us;
        input_dispatch_stage_us = input_dispatch_us;
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase input {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        let t_actions_stage = Instant::now();
        // 播放状态由服务维护；这里只做“播完自动下一首”的内容策略。
        dirty |= shell.poll_playback();
        if let Some(w)=waves.as_mut(){dirty |= super::waveform::poll(w, &mut shell);}
        if shell.playback.ended {
            if !auto_ended {
                auto_ended = true;
                if shell.prefs.sleep_until>0 && t0.elapsed().as_millis() as u64 >= shell.prefs.sleep_until {
                    shell.finish_sleep();
                } else {shell.track_ended();}
                dirty = true;
            }
        } else {
            auto_ended = false;
        }

        let clock=t0.elapsed().as_millis()as u64;
        // 设计上亮屏与面板 Running 同步；若任何遗漏路径让两者失配，
        // 触摸会被面板电源闸门全部吞掉。这里兜底恢复并留下诊断记录。
        if display.lit && fb.panel.suspended() && Instant::now() >= panel_guard_next {
            panel_guard_next = Instant::now() + Duration::from_secs(2);
            ui_diag(&format!("guard_lit_suspended panel={}", fb.panel.mode_name()));
            fb.wake_display(&mut display, hw_bright);
            dirty = true;
        }
        if input_batch_events>0{activity=clock;idle_since=clock;sleeping=false}
        if shell.playback.playing||shell.device.plugged{idle_since=clock;}
        let limit=[0,15,30,60,180,300][shell.prefs.get("screen").clamp(0,5)as usize]*1000;
        let idle=clock.saturating_sub(activity);
        let stay_awake=preview_only || shell.prefs.get("smartAwake")==1 && shell.route==Route::NowPlaying && shell.lock==0 && shell.playback.playing;
        if stay_awake{activity=clock;}
        if display.lit&&!stay_awake&&!shell.power_open()&&limit>0&&idle>=limit{
            blank_display(&mut display, &mut shell, clock);
            dirty = true;
        }else if display.lit&&!stay_awake&&!sleeping&&shell.saver_since.is_none()&&!shell.power_open()&&shell.lock==0&&shell.prefs.get("saver")>0&&idle>=if limit>0{limit/2}else{30_000}{
            sleeping=true;shell.start_saver(clock);dirty=true;
        }
        if let Some(t)=shell.saver_since{
            let frame=clock.saturating_sub(t)/10000;
            if shell.prefs.get("saver")==3 && saver_frame!=frame{dirty=true;saver_frame=frame;}
        }
        let off=[0,5,10,15,30,60][shell.prefs.get("off").clamp(0,5)as usize]*60_000;
        if off>0&&clock.saturating_sub(idle_since)>=off&&!shell.power_open(){
            idle_since=clock;if !display.lit{fb.wake_display(&mut display, hw_bright)}
            shell.open_power();dirty=true;
        }
        let active=shell.playback.playing;
        if listen_sample.is_none_or(|(t,was,lit)|lit!=display.lit || was!=active || clock.saturating_sub(t)>=1000){
            listen_sample=Some((clock,active,display.lit));
            let unix=shell.wall();
            let local=unix+shell::zones::offset(zone,unix) as i64;
            let day=local.div_euclid(86400);
            let save_activity=shell.prefs.activity.tick(clock,local,display.lit,active);
            if shell.prefs.listen_tick(clock,day,active)||save_activity{shell.save_prefs();dirty=true;}
        }
        if shell.preference_tick(t0.elapsed().as_millis() as u64){dirty=true;}
        if let Some(shutdown)=shell.prefs.sleep_effect.take(){
            shell.persist_now();
            blank_display(&mut display, &mut shell, clock);
            if shutdown && !shell.device.plugged && !shell.device.charging &&
                read_i64("/sys/class/power_supply/fusb302-typec-source-power/online")==Some(0) {
                shell::power_off();
            }
            dirty=true;
        }
        // 深度待机（硬件级内核 suspend）。门限沿用原来的浅待机；满足后：
        // 屏幕此前已由暗帧路径 FBIOBLANK(4) 下电（jzfb 的“已点亮”标志清零，
        // 醒来 UNBLANK 才会重新初始化 LCDC 与面板）→ 熄电源灯 → 关射频 →
        // 写 /sys/power/state 的 mem。醒来恢复 USB/Wi-Fi/蓝牙，屏幕保持熄灭，
        // 等下一次电源键/触摸 UNBLANK 点亮。
        match &standby_since {
            None => {
                let on = shell.prefs.get("standby") == 1;
                let info = system::standby::Idle {
                    lit: display.lit,
                    playing: active,
                    card_busy: card_check_inflight || shell.scanning,
                    wireless_out: shell.device.wireless.is_some(),
                    idle_ms: clock.saturating_sub(activity),
                };
                let verdict = system::standby::gate(&info);
                // 省电关机与睡眠定时都基于不退的单调时钟，mem 睡眠期间
                // CLOCK_MONOTONIC 停走且没有 RTC 唤醒源；有定时挂起时
                // 必须留在应用级休眠，否则到期提示/关机永远不会触发。
                let timer_pending = off > 0 || shell.prefs.sleeping();
                if !on {
                    // 设置里关掉后不再进待机，也不留被挡记录。
                    standby_block = None;
                } else if timer_pending {
                    standby_block = None;
                } else if verdict.ready() {
                    // The paused decoder gets the same grace period as the LED
                    // and event workers. No ALSA calls or joins on the UI thread.
                    standby_since = Some((clock, audio::prepare_standby()));
                    // 给灯效与事件写入这些工作线程留一点时间再睡。
                    suspend_at = Some(Instant::now() + Duration::from_millis(500));
                    standby_block = None;
                    let d = system::standby::read_drain();
                    // 插着线时读到的电流是充电器侧的数，不能拿来推 8 小时掉电。
                    let wired = shell.device.plugged || shell.device.charging;
                    let projected = system::standby::percent_8h(d.current_ua, 1600)
                        .map_or_else(|| "na".to_string(), |p| format!("{p}%"));
                    let extra = if wired {
                        "充电中，基线需放电测量".to_string()
                    } else {
                        format!("8h≈{projected}")
                    };
                    system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                        "standby_enter", format!("{} · {extra}", system::standby::drain_line(&d)));
                    dirty = true;
                } else if !info.lit && info.idle_ms >= system::standby::STANDBY_IDLE_MS {
                    // 熄屏够久却没进待机时说明原因，否则“灯不灭”只能靠猜。
                    // 只在原因变化时记一条，避免日志刷屏。
                    if standby_block != Some(verdict) {
                        standby_block = Some(verdict);
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", format!("{} play={} card={} scan={} wl={} idle={}s",
                                verdict.reason(), info.playing, info.card_busy,
                                shell.scanning, info.wireless_out, info.idle_ms / 1000));
                    }
                }
            }
            Some((since, pcm)) => {
                if display.lit || active {
                    let source = standby_wake.take().unwrap_or(system::standby::Wake::None);
                    system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                        "standby_exit", format!("{} 待机{}s", source.label(),
                            clock.saturating_sub(*since) / 1000));
                    standby_since = None;
                    suspend_at = None;
                    dirty = true;
                } else if suspend_at.is_some_and(|at| Instant::now() >= at) {
                    suspend_at = None;
                    // 暗帧之后面板应已下电；若没有（例如没经过暗帧路径），
                    // 这里补一次 POWERDOWN，否则睡醒后 UNBLANK 不会重建画面。
                    if !fb.panel.suspended() {
                        fb.panel.sleep(fb.fd, shell.prefs.get("wakeDouble") == 1);
                    }
                    if !fb.panel.suspended() {
                        // 面板没下电就不睡：睡了 UNBLANK 也不会重新初始化画面。
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", "panel_on".to_string());
                        standby_since = None;
                        activity = clock;
                        dirty = true;
                    } else if !pcm.try_suspend() {
                        // Never suspend with a live, opening or closing PCM.
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", "pcm_busy".to_string());
                        standby_since = None;
                        activity = clock;
                        dirty = true;
                    } else if !system::standby::suspend_radios() {
                        // wlan0 仍 IFF_UP 时进入 mem 会触发 SDIO 风暴，
                        // 取消本次睡眠并把 Wi-Fi 恢复回可用状态。
                        system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                            "standby_blocked", "wlan_down_failed".to_string());
                        system::standby::spawn_wifi_up();
                        standby_since = None;
                        activity = clock;
                        dirty = true;
                    } else {
                        volume_button = None;
                        guarded = None;
                        match system::standby::suspend() {
                            Ok(slept) => {
                                pcm.resumed();
                                // 内核 mem 睡眠期间 CLOCK_MONOTONIC 不累加，醒来后
                                // 事件墙钟偏移要重新对齐，否则后续日志会落后一个睡眠时长。
                                system::event::resync(monotonic_us() / 1000, realtime_us() / 1000);
                                ui_diag_fmt(format_args!("resume mem_s={slept} panel={} lit={} playing={} {}",
                                    fb.panel.mode_name(), display.lit, active, shell.diag_flags_display()));
                                // 醒来：外设恢复放后台，播放器继续跑，屏幕仍熄灭。
                                system::standby::spawn_recovery();
                                standby_since = None;
                                standby_wake = None;
                                activity = clock;
                                idle_since = clock;
                                last_beat = Instant::now()
                                    - Duration::from_secs(system::watchdog::INTERVAL_S);
                                // 先让新心跳写下去，再删睡眠标记：守护醒来后
                                // 要么还看到标记，要么看到新心跳，不会误杀。
                                clear_marker_at = Some(Instant::now() + Duration::from_secs(1));
                                system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                                    "standby_exit", format!("mem 待机{slept}s"));
                                dirty = true;
                            }
                            Err(e) => {
                                system::event::report(monotonic_us() / 1000, system::event::Kind::Power,
                                    "standby_fail", e);
                                // suspend_radios() 已按睡前状态关了 Wi-Fi/蓝牙；
                                // 写 mem 失败不睡眠，必须把外设恢复回来。
                                system::standby::spawn_recovery();
                                standby_since = None;
                                activity = clock;
                                dirty = true;
                            }
                        }
                    }
                }
            }
        }
        // 醒来后延迟删睡眠标记：新心跳已由工作线程写下去（见 last_beat 重置），
        // 给守护留出“看到标记或看到新心跳”的确定顺序。
        if clear_marker_at.is_some_and(|at| Instant::now() >= at) {
            clear_marker_at = None;
            system::standby::clear_marker();
        }
        // Actions from the UI.
        let previous_brightness = hw_bright;
        for a in shell.actions() {
            match a {
                Action::Line(on,key)=>{if !on||shell.device.wireless.is_none(){let _=sys_tx.send(SysJob::Line(on,key));}}
                Action::Volume(v) => {
                    if shell.device.wireless.is_none(){audio::set_volume(v);}
                }
                Action::Eq { on, gains, preamp } => {
                    // 音频层从 eq 模块的原子量取值，下一次写 PCM 就会生效。
                    eq::set_enabled(on);
                    eq::set_gains(gains);
                    eq::set_manual(shell.eq_preamp!=0);
                    eq::set_preamp(preamp);
                    store(EQ_PATH, eq_text(on, &gains, shell.eq_preamp));
                    dirty = true;
                }
                Action::Brightness(v) => {
                    hw_bright = v.clamp(5, 100);
                    shell.prefs.set("brightness", hw_bright);
                    save_bright_at=Some(Instant::now()+Duration::from_millis(450));
                    dirty = true;
                }
                Action::Wifi(on) => {
                    let _ = sys_tx.send(SysJob::Wifi(on));
                    shell.device.wifi_up = on;
                    shell.device.wifi_busy = on;
                    if !on {
                        shell.device.wifi_ip.clear();
                        shell.device.wifi_ssid.clear();
                        shell.device.wifi_aps.clear();
                        shell.device.wifi_scanning = false;
                    }
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(8));
                    dirty = true;
                }
                Action::Bt(on) => {
                    let _=bt_tx.send(bluetooth::Job::Power(on));
                    shell.device.bt_busy=true;
                    dirty=true;
                }
                Action::Theme(on) => {
                    shell.set_dark(on);
                    store(DARK_PATH, format!("dark={}\n",u8::from(on)));
                    dirty = true;
                }
                Action::WifiScan => {
                    let _ = sys_tx.send(SysJob::WifiScan);
                    shell.device.wifi_scanning = true;
                    dirty = true;
                }
                Action::WifiSelect { id } => {
                    let _ = sys_tx.send(SysJob::WifiSelect(id));
                    shell.device.wifi_busy = true;
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(12));
                    dirty = true;
                }
                Action::WifiConnect { ssid, psk, open } => {
                    let _ = sys_tx.send(SysJob::WifiConnect {
                        ssid: ssid.clone(),
                        psk,
                        open,
                    });
                    shell.device.wifi_up = true;
                    shell.device.wifi_busy = true;
                    shell.device.wifi_ssid = ssid;
                    poller.busy_until = Some(Instant::now() + Duration::from_secs(12));
                    dirty = true;
                }
                Action::BtScan => {let _=bt_tx.send(bluetooth::Job::Find);}
                Action::BtPair{mac}|Action::BtLink{mac,connect:true}=>{
                    let _=bt_tx.send(bluetooth::Job::Connect(mac));
                    shell.device.bt_busy=true;dirty=true;
                }
                Action::BtLink{mac,connect:false}=>{
                    let _=bt_tx.send(bluetooth::Job::Disconnect(mac));
                    shell.device.bt_busy=true;dirty=true;
                }
                Action::BtForget(mac)=>{let _=bt_tx.send(bluetooth::Job::Forget(mac));}
                Action::BtLevel(mac,delta)=>{let _=bt_tx.send(bluetooth::Job::Level(mac,delta));}
                Action::BtAuto(on)=>{let _=bt_tx.send(bluetooth::Job::Auto(on));}
                Action::HomeLayout(text) => store(GRID_CONF,text),
                Action::Favorites(text) => store(LIKES_PATH,text),
                Action::Backup(text)=>store(BACKUP,text),
                Action::Preferences(text)=>{
                    if zone!=shell.prefs.get("zone4")||correction!=shell.prefs.get("clockOffset"){
                        correction=shell.prefs.get("clockOffset");
                        zone=shell.prefs.get("zone4");
                        poller.t_clock=Instant::now();
                    }
                    charge_pct.store(shell.prefs.get("chargeLimit"),std::sync::atomic::Ordering::Relaxed);
                    if dac::publish(&shell.prefs.dac_settings(),shell.device.wireless.is_some()){let _=sys_tx.send(SysJob::Dac);}
                    eq::publish(eq::Profile::new(|k|shell.prefs.get(k)));store(PREFS,text)},
                Action::SetClock(epoch) => {
                    // clock_settime 是一次系统调用，界面线程直接设；RTC 回写
                    // 走系统工作线程。设完立刻刷新一次墙钟显示。
                    match system::clock::set_epoch(epoch) {
                        Ok(()) => {
                            correction=0;
                            if shell.prefs.get("clockOffset") != 0 {
                                shell.prefs.set("clockOffset", 0);
                                shell.save_prefs();
                            }
                            system::event::resync(monotonic_us()/1000, realtime_us()/1000);
                            poller.t_clock=Instant::now();
                            shell.refresh_clock();
                            dirty=true;
                            let _=sys_tx.send(SysJob::Clock);
                        }
                        Err(e) => {
                            system::event::report(monotonic_us()/1000,
                                system::event::Kind::Clock,"clock_set_fail",e);
                            shell.show_toast("时间写入失败".into());
                        }
                    }
                }
                Action::NtpSync => {let _=sys_tx.send(SysJob::Ntp);}
                Action::Collections(text)=>store(LISTS,text),
                Action::LyricOffsets(text)=>store(LYRIC_OFFSETS,text),
                Action::Rescan=>{scan_pending=true;shell.scanning=true;},
            }
        }

        // Multiple evdev reports can arrive in one frame. Apply only the
        // displayed value. A dark panel gets hw_bright on the next wake.
        if display.lit && hw_bright != previous_brightness {
            set_backlight_percent(hw_bright);
        }
        if save_bright_at.is_some_and(|at|Instant::now()>=at){
            save_bright_at=None;
            shell.save_prefs();
        }
        if shell.device.wireless.is_some(){
            shell.vol=shell.vol.clamp(0,shell.cap());
            audio::set_wireless_volume(shell.vol);
            if shell.remember_bt_level(){bt_save=Some(Instant::now()+Duration::from_millis(900));}
        }
        if bt_save.is_some_and(|t| Instant::now()>=t){bt_save=None;shell.save_prefs();}
        let (jacks,failed,line,serial)=dac::socket();
        let line=line && shell.device.wireless.is_none();
        if (shell.device.jacks,shell.device.route_failed,shell.device.line,shell.device.plug_epoch)!=(jacks,failed,line,serial){
            shell.device.line=line;
            shell.device.plug_epoch=serial;
            shell.device.jacks=jacks;
            shell.device.route_failed=failed;
            dirty=true;
        }
        if shell.sync_effects_output(){dirty=true;}
        let dac_status=dac::status();
        if shell.device.dac!=dac_status {shell.device.dac=dac_status; dirty=true;}

        // Commit the reduced digital volume before arming either physical jack.
        if shell.revoke_gain(){dirty=true;}
        dac::request_gain(if shell.prefs.get("gain")==1 {shell.gain_epoch}else{None});
        let applied=dac::applied_gain();
        if shell.device.applied_gain!=applied {shell.device.applied_gain=applied;dirty=true;}
        if let Some(logo) = &mut boot_logo {
            logo.tick(shell.th.dark, clock);
        }
        let (lamp,cancelled)=shell.lamp_tick(clock,display.lit);
        // 待机期间电源键灯必须灭：常亮指示灯是待机时最不该留的负载之一。
        // 只覆盖下发给驱动的值，灯效状态机本身照常推进，退出待机立刻恢复。
        let lamp = if standby_since.is_some() { shell::board::OFF } else { lamp };
        let read=peripherals::lamp_read();
        if read!=shell.device.lamp_read || cancelled {shell.device.lamp_read=read;dirty=true;}
        if !preview_only && (lamp_sent!=lamp || (read==shell::board::FAULT && Instant::now()>=lamp_retry)){
            lamp_sent=lamp;lamp_retry=Instant::now()+Duration::from_secs(10);
            let _=sys_tx.send(SysJob::Lamp(lamp));
        }

        let t_scan_stage=Instant::now();
        // A matching card can show its last playlist immediately. Keep the
        // scan running and let only the verified result advance durable data.
        if let Some(warm) = (!defer_card_work()).then(|| warm_rx.try_recv().ok()).flatten() {
            if warm.epoch == scan_epoch && scan_inflight && !shell.scan_job.cancelled()
                && shell.device.card_ok && shell.tracks.is_empty()
                && detached_session.as_ref().is_some_and(|(cid, _)| *cid == warm.cid)
            {
                shell.set_tracks(warm.tracks);
                if let Some((_, text)) = detached_session.take() {
                    shell.apply_saved(&text);
                }
                if tf_covers {
                    shell.catalog.index.prefetch(&shell.tracks, warm.cid);
                }
                eprintln!("library: same card restored {} tracks, queue={}, position={}s",
                    shell.tracks.len(), shell.queue.len(), shell.playback.pos / shell.playback.rate.max(1));
                dirty = true;
            }
        }
        if let Some(res) = (!defer_card_work()).then(||scan_rx.try_recv().ok()).flatten() {
            scan_inflight = false;
            if res.epoch != scan_epoch {
                eprintln!("scan discarded: epoch={} current={}", res.epoch, scan_epoch);
            } else {
                let cancelled=shell.scan_job.cancelled();
                shell.scan_complete(res.root_readable && res.mounted);
                shell.device.card_ok = res.mounted;
                // 被取消的扫描也会返回“不可读”，那不是文件系统出错。
                if !cancelled {
                    report_scan_error(res.mounted, res.root_readable, &res.root);
                }
                let changed = scan_changed(&res.tracks, &shell.tracks);
                if changed && std::env::var_os("R3_UXPROBE").is_some() {
                    let mut first = None;
                    if res.tracks.len() == shell.tracks.len() {
                        for (i, (a, b)) in res.tracks.iter().zip(shell.tracks.iter()).enumerate() {
                            if a != b {
                                first = Some((i, a, b));
                                break;
                            }
                        }
                    }
                    if let Some((i, scanned, cached)) = first {
                        eprintln!(
                            "uxlib scan_first_diff i={i} path={} title_scanned={:?} title_cached={:?} artist_scanned={:?} artist_cached={:?} ext={}/{} start={}/{} end={}/{}",
                            scanned.path == cached.path,
                            scanned.title,
                            cached.title,
                            scanned.artist,
                            cached.artist,
                            scanned.ext,
                            cached.ext,
                            scanned.start_ms,
                            cached.start_ms,
                            scanned.end_ms,
                            cached.end_ms
                        );
                    } else {
                        eprintln!(
                            "uxlib scan_diff_len scanned={} cached={}",
                            res.tracks.len(),
                            shell.tracks.len()
                        );
                    }
                }
                let n = res.tracks.len();
                let publish = !cancelled && res.root_readable && res.mounted;
                if !publish && !scan_pending {
                    shell.catalog.index.scan_failed();
                }
                if publish {
                    if changed {
                        let t_publish = Instant::now();
                        let prior = res.returning.as_ref().unwrap_or(&shell.tracks);
                        if let Some((cid, text)) = detached_session.take() {
                            if res.returning.is_some() && res.card.as_ref().and_then(|c| c.cid) == Some(cid) {
                                saved_state = Some(text);
                            }
                        }
                        if let Some(saved) = saved_state.as_mut() {
                            remap_snapshot(saved, prior, &res.tracks);
                        }
                        if !Arc::ptr_eq(prior, &res.tracks) && shell.collection.scan_delta(prior, &res.tracks) {
                            shell.save_lists();
                        }
                        drop(res.returning);
                        shell.publish_scan(Arc::unwrap_or_clone(res.tracks));
                        let set_us = t_publish.elapsed().as_micros();
                        if std::env::var_os("R3_UXPROBE").is_some() {
                            eprintln!(
                                "uxlib stage=scan_publish set_tracks_us={} tracks={}",
                                set_us,
                                shell.tracks.len()
                            );
                        }
                    }
                    // statfs and cache allocation checks belong on the scan
                    // worker. Persist only the identity it actually observed.
                    let record = res.fingerprint.is_some_and(|fp|
                        !cache_fingerprint.is_some_and(|saved| saved.matches(fp)));
                    if changed || record {
                        if let Some(writer) = &cache_writer {
                            writer.submit((res.root.clone(), shell.tracks.clone(), res.fingerprint));
                        } else {
                            save_cached(&res.root, &shell.tracks, res.fingerprint);
                        }
                        cache_fingerprint = res.fingerprint;
                    }
                    // 曲库就绪后恢复上次的播放状态（只需一次；缓存曲库阶段不恢复，
                    // 以免扫描后下标整体变化把队列指错）。卡片未变时这一步在开机
                    // 后一两秒内就会执行，不必等全卡走查。
                    if let Some(track) = qa_track.take() {
                        if let Some(i) = shell.tracks.iter().position(|tr| tr.path == track) {
                            shell.play_track(i);
                            eprintln!("{BUILD}: selected track index={i}");
                        } else { eprintln!("{BUILD}: no matching QA track"); }
                    }
                    if let Some(txt) = saved_state.take() {
                        let t_restore = Instant::now();
                        shell.apply_saved(&txt);
                        if std::env::var_os("R3_UXPROBE").is_some() {
                            eprintln!(
                                "uxlib stage=restore_saved us={}",
                                t_restore.elapsed().as_micros()
                            );
                        }
                        // 恢复的音量要重新下发到硬件，否则 UI 与出声不一致。
                        audio::set_volume(shell.wired_volume());
                    }
                    if tf_covers && !scan_pending {
                        if !changed && (res.fresh.dirty || !shell.catalog.index.bind(res.card.as_ref())) {
                            // A tag-only edit or a remount need not change a Track.
                            shell.catalog.index = Default::default();
                        }
                        // The first desktop frame already competes with fonts
                        // and artwork. Keep SQL page reads out of that window.
                        if first_flip {
                            deferred_index = Some((Arc::downgrade(&shell.catalog.index), res.card, res.fresh));
                        } else {
                            shell.catalog.index.start(&shell.tracks, res.card, res.fresh);
                        }
                        let state = pb_state.clone();
                        cover::cache::start(shell.tracks.clone(), shell.player_warm_order(), move || {
                            let last = LAST_MOTION.load(Ordering::Relaxed);
                            state.is_playing()
                                || (last != 0 && (monotonic_us() as u32).wrapping_sub(last) < 3_000_000)
                                || shell::cached_mem_available_kb().is_none_or(|kb| kb < 18 * 1024)
                        });
                    }
                }
                eprintln!(
                    "scan done at {}ms: {} tracks under {} (mounted: {}, readable: {}, changed: {}, published: {})",
                    t_app.elapsed().as_millis(),
                    n, res.root, res.mounted, res.root_readable, changed, publish
                );
                dirty = true;
            }
        }
        if scan_pending && !scan_inflight {
            cover::cache::stop();
            scan_pending = false;
            scan_epoch = scan_epoch.wrapping_add(1);
            scan_inflight = true;
            shell.scanning = true;
            eprintln!("scan restart: epoch={}", scan_epoch);
            spawn_scan(root.clone(), scan_tx.clone(), scan_epoch,shell.scan_job.clone(),shell.tracks.clone(),None, detached_session.as_ref().map(|_| warm_tx.clone()));
        }
        scan_stage_us = t_scan_stage.elapsed().as_micros() as u64;

        actions_stage_us = t_actions_stage.elapsed().as_micros() as u64;
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase actions+cover {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        let t_poller_stage = Instant::now();
        let poller_cpu0 = thread_cpu_us();
        let t_pr = Instant::now();
        // Device data every couple of seconds.
        if poller.refresh(&mut shell, false) {
            dirty = true;
        }
        // 事件流只读：真有新记录才提示一次。独立于 poller 是否有显示值变化，
        // 否则校时/充电失败等后台事件会一直等不到提示。
        if let Some(sink) = system::event::sink() {
            let fresh = sink.fresh();
            if fresh != shown_events {
                let events = sink.events_since(shown_events);
                shown_events = fresh;
                // 校时/NTP 成功才说明系统时间变了：清掉旧偏移并刷新界面时钟。
                // ntpdate 失败（clock_ntp_fail）时间没变，不能清掉用户的手动偏移。
                if events.iter().any(|ev| matches!(
                    ev.code,
                    "clock_set" | "clock_ntp" | "clock_ntp_rtc_fail"
                )) {
                    if shell.prefs.get("clockOffset") != 0 {
                        shell.prefs.set("clockOffset", 0);
                        shell.save_prefs();
                    }
                    correction = 0;
                    poller.t_clock = Instant::now();
                    shell.refresh_clock();
                    dirty = true;
                }
                // 一次轮询可能跨过多条新记录。以前只取 latest，启动阶段
                // 故障后面紧跟安静事件就会被吞掉；现在只跳过安静项，仍把
                // 最新的一条非安静事件提示给用户。
                let quiet = |code: &str| matches!(
                    code,
                    "card_ok"
                        | "card_absent"
                        | "wake_ready"
                        | "pd_change"
                        | "clock_boot"
                        | "standby_enter"
                        | "standby_exit"
                        | "standby_blocked"
                );
                if let Some(ev) = events.iter().find(|ev| !quiet(ev.code)) {
                    shell.show_toast(ev.detail.clone());
                    dirty = true;
                }
            }
        }

        poller_refresh_us = t_pr.elapsed().as_micros() as u64;
        let t_beat = Instant::now();
        // 界面心跳：守间隔而不是每轮都发。它是“界面还在转”的唯一外部信号，
        // 停跳由进程外的守护脚本处理，进程不重启自己。
        if last_beat.elapsed() >= Duration::from_secs(system::watchdog::INTERVAL_S) {
            last_beat = Instant::now();
            beat_seq = beat_seq.wrapping_add(1);
            let _ = sys_tx.send(SysJob::Beat {
                seq: beat_seq, route: shell.route, playing: shell.playback.playing,
            });
        }

        poller_beat_us = t_beat.elapsed().as_micros() as u64;
        let t_card = Instant::now();
        let mut card_send_us: u64 = 0;
        let mut card_recv_us: u64 = 0;
        let mut card_evt = false;
        let mut card_evt_mounted = false;
        let mut card_evt_present = false;
        let card_was_ok = shell.device.card_ok;
        // Card insert / removal: /proc/mounts and mount/umount may block on
        // storage, so never perform them between input and presentation.
        if Instant::now() >= next_card_check && !card_check_inflight
            && (!ui_busy() || next_card_check.elapsed() >= Duration::from_millis(800)) {
            let t_send = Instant::now();
            next_card_check = Instant::now() + CARD_CHECK;
            card_check_inflight = match card_request.try_send(()) {
                Ok(()) | Err(crate::ui_sync::TrySendError::Full(_)) => true,
                Err(crate::ui_sync::TrySendError::Disconnected(_)) => {
                    card_request=monitor_card(Arc::clone(&card_states),card_sample);
                    card_request.try_send(()).is_ok()
                }
            };
            card_send_us = t_send.elapsed().as_micros() as u64;
        }
        let t_recv = Instant::now();
        let card_state = card_states.try_take();
        card_recv_us = t_recv.elapsed().as_micros() as u64;
        if let Some(state) = card_state {
            card_check_inflight = false;
            card_evt = true;
            let mounted = state.mounted;
            let present = state.present;
            card_evt_mounted = mounted;
            card_evt_present = present;
            if shell.device.card_ro != state.ro {
                shell.device.card_ro = state.ro;
                dirty = true;
            }
            let was_card_ok = shell.device.card_ok;
            if !mounted && present && !state.mount_attempt {
                let states = Arc::clone(&card_states);
                card_check_inflight = true;
                std::thread::spawn(move || {
                    background_priority();
                    states.put(attempt_mount_card());
                });
            } else if !mounted || !present {
                cover::cache::stop();
                if was_card_ok || !shell.tracks.is_empty() || scan_pending {
                    // 立即作废旧扫描；即使它稍后完成，也不能把已移除卡的
                    // 曲目重新发布到当前曲库。
                    scan_epoch = scan_epoch.wrapping_add(1);
                    scan_pending = false;
                    shell.scan_job.stop();
                    shell.scan_complete(false);
                    shell.scan_summary.clear();
                    shell.slideshow=Default::default();
                    card_removal_observed = true;
                    if !shell.tracks.is_empty() {
                        detached_session = cache_fingerprint.and_then(|fp| fp.cid)
                            .zip(shell.detach_session());
                    }
                    shell.stop_playback();
                    shell.set_tracks(Vec::new());
                    eprintln!("card removed: scan epoch={}", scan_epoch);
                    dirty = true;
                }
                shell.device.card_ok = false;
            } else {
                if !was_card_ok {
                    let is_reinsert = card_removal_observed || !scan_inflight;
                    shell.device.card_ok = true;
                    if is_reinsert {
                        shell.stop_playback();
                        shell.scanning = true;
                        card_removal_observed = false;
                    }
                    if is_reinsert&&shell.prefs.get("scan")==1{shell.scanning=false;}else if is_reinsert {
                        if scan_inflight {
                            // 旧线程仍在读已失效的挂载；等它退出后只补扫一次。
                            scan_pending = true;
                            scan_epoch = scan_epoch.wrapping_add(1);
                        } else {
                            scan_epoch = scan_epoch.wrapping_add(1);
                            scan_inflight = true;
                            eprintln!("card inserted: scanning epoch={}", scan_epoch);
                            spawn_scan(root.clone(), scan_tx.clone(), scan_epoch,shell.scan_job.clone(),shell.tracks.clone(),None, detached_session.as_ref().map(|_| warm_tx.clone()));
                        }
                        eprintln!("card inserted: scan requested");
                    }
                    dirty = true;
                } else if mounted != was_card_ok {
                    shell.device.card_ok = true;
                    dirty = true;
                }
            }
        }

        poller_card_us = t_card.elapsed().as_micros() as u64;
        if poller_card_us > 5_000 {
            ui_diag(&format!(
                "cardslow total_ms={:.1} send_ms={:.1} recv_ms={:.1} evt={} mounted={} present={} was_ok={} tracks={}",
                poller_card_us as f64 / 1000.0, card_send_us as f64 / 1000.0,
                card_recv_us as f64 / 1000.0, card_evt as u8, card_evt_mounted as u8,
                card_evt_present as u8, card_was_ok as u8, shell.tracks.len()
            ));
        }
        // Redraw when something changed, when animating, or ~4 fps while
        // playing so the progress bar stays honest.
        let playing = shell.playback.playing && shell.playback.total > 0;
        let t_pump = Instant::now();
        let glyph_completed = text.as_mut().map_or(0, Text::pump_async);
        if text.as_mut().is_some_and(Text::take_sync_retry) || glyph_completed > 0 {
            dirty = true;
        }
        // Never let stale pre-select time postpone a timeout by another pass.
        let gate_elapsed = last_draw.elapsed();
        window_idle_us = window_idle_us.saturating_add(parked_us);
        if !display.lit && matches!(gesture_phase, 1 | 2) {
            // The display cancelled forwarding. A lift in the dark won't
            // be delivered, so it cannot end our active refresh request.
            gesture_phase = 5;
        }
        let draw_due = display.may_draw() && (dirty
            || animating
            || touch_live
            || shell.frame_due(t0.elapsed().as_millis() as u64)
            || (shell.progress_visible() && last_progress.elapsed() >= Duration::from_millis(250))
            || (gate_elapsed >= Duration::from_millis(500) && first_flip));
        pump_async_us = t_pump.elapsed().as_micros() as u64;
        let t_prep = Instant::now();
        if !draw_due {
            if rc == 0 && input_batch_events == 0 && !script_live {
                if display.lit {
                    if let Some(font) = text.as_mut() { shell.prepare_idle(font, t0.elapsed().as_millis() as u64); }
                }
            }
            ux_idle_loops = ux_idle_loops.saturating_add(1);
        } else if gate_elapsed < Duration::from_millis(frame_gate_ms) {
            ux_gate_waits = ux_gate_waits.saturating_add(1);
        }
        idle_prep_us = t_prep.elapsed().as_micros() as u64;
        poller_stage_us = t_poller_stage.elapsed().as_micros() as u64;
        poller_cpu_us = thread_cpu_us().saturating_sub(poller_cpu0);
        if prof_verbose && tp.elapsed().as_millis() > 40 {
            eprintln!("phase poller+card {}ms", tp.elapsed().as_millis());
        }
        tp = Instant::now();
        // 新输入不能因为纯动画/省电帧门槛再等一个周期。触摸 down/move 本身
        // 就是采样节奏；这里只放行已经到达的事件，不制造额外轮询或重复帧。
        let input_draw_now = input_batch_events > 0;
        if input_draw_now {
            shell.note_activity(t0.elapsed().as_millis() as u64);
        }
        let mut draw_minflt: u64 = 0;
        let mut draw_majflt: u64 = 0;
        let waiting_for_page = page_latch && home_wait > 0 &&
            shell.tracking_home_page(t0.elapsed().as_millis() as u64) &&
            scan_clock.wait_us(monotonic_us(),HOME_LEAD_US,false) > 0;
        if draw_due && !waiting_for_page
            && (input_draw_now || gate_elapsed >= Duration::from_millis(frame_gate_ms))
        {
            last_draw = Instant::now();
            last_progress = Instant::now();
            // Animations are time-based, so the frame has to be drawn for the
            // moment it is actually drawn at. `now` was sampled before
            // `select`, so it is up to one timeout old; using it made the last
            // tick of a transition land short of its target.
            let now = t0.elapsed().as_millis() as u64;
            let input_to_draw_us = input_first_event_us
                .map(|event_us| monotonic_us().saturating_sub(event_us));
            let back = 1 - fb.front;
            let t_draw = Instant::now();
            let draw_faults0 = thread_faults();
            let draw_cpu0 = (uxprobe || shell.in_motion()).then(thread_cpu_us);
            let mut glyphs_pending = false;
            let draw_stride = if ux_heap_back { W as usize } else { fb.stride() };
            // Keep the boot blend out of both page-damage and app caches.
            // The first real input always paints the live shell immediately.
            if !startup::can_blend(shell.route == Route::Home, shell.lock, input_draw_now || touch_live) {
                departure = None;
            } else if first_flip && interactive_boot {
                if let Some(t) = text.as_mut() {
                    departure = startup::Departure::new(boot_dark, |cv| {
                        t.take_pending_touched();
                        shell.draw_frame(cv, t, now, None);
                        t.keep_pending_jobs();
                        boot_needs_glyphs = t.take_pending_touched();
                    });
                }
            } else if departure.as_ref().is_some_and(startup::Departure::finished) {
                if let Some(done) = departure.take() {
                    eprintln!("lyra desktop frames={} lock={} at {}ms", done.drawn(), shell.lock, t_app.elapsed().as_millis());
                }
            }
            match (&mut departure, text.as_mut()) {
                (Some(transition), Some(t)) => {
                    if !first_flip {
                        // Prewarming other apps may have evicted deferred glyphs
                        // for this page. Requeue once, then drain through the
                        // normal event loop while the wordmark is still solid.
                        if boot_needs_glyphs {
                            let first_pass = boot_glyph_wait.is_none();
                            let since = boot_glyph_wait.get_or_insert_with(Instant::now);
                            if first_pass || !t.async_waiting() || since.elapsed() >= Duration::from_millis(180) {
                                t.take_pending_touched();
                                transition.refresh(|cv| shell.draw_frame(cv, t, now, None));
                                t.keep_pending_jobs();
                                boot_needs_glyphs = t.take_pending_touched() && first_pass;
                            }
                        }
                        if !boot_needs_glyphs {
                            transition.begin();
                        }
                    }
                    let target = if ux_heap_back { heap_back.as_mut_slice() } else { fb.buf_mut(back) };
                    transition.paint(&mut Canvas::new(target, draw_stride, W, H));
                }
                (None, Some(t)) => {
                    t.take_pending_touched();
                    {
                        let target = if ux_heap_back {
                            heap_back.as_mut_slice()
                        } else {
                            fb.buf_mut(back)
                        };
                        let mut cv = Canvas::new(target, draw_stride, W, H);
                        shell.draw_frame(&mut cv, t, now, use_damage.then_some((back,&mut seek_pages)));
                    }
                    // 只保留当前帧仍可见的排队字形，快速滑动留下的旧行任务直接丢弃。
                    t.keep_pending_jobs();
                    glyphs_pending = t.take_pending_touched();
                    // Freeze what the user is looking at: the next launch or
                    // close transition reuses this exact page as its image.
                    // 只在画面停稳且文字补齐的那一帧拷贝：滚动/补间中的帧是
                    // 过渡状态，每帧再复制一整屏会和音频解码抢内存带宽。
                    if glyphs_pending {seek_pages.clear();}
                    if !shell.needs_frame(now) && !glyphs_pending {
                        if ux_heap_back {
                            shell.capture_last_frame(&heap_back);
                        } else {
                            seek_pages.capture(&mut shell,fb.buf_mut(back),draw_stride);
                        }
                    }
                }
                (_, None) => {
                    let target = if ux_heap_back {
                        heap_back.as_mut_slice()
                    } else {
                        fb.buf_mut(back)
                    };
                    let mut cv = Canvas::new(target, draw_stride, W, H);
                    cv.fill(shell.th.bg);
                }
            }
            if ux_heap_back {
                let stride = fb.stride();
                let dst = fb.buf_mut(back);
                for y in 0..H as usize {
                    dst[y * stride..y * stride + W as usize]
                        .copy_from_slice(&heap_back[y * W as usize..(y + 1) * W as usize]);
                }
            }
            let draw_faults1 = thread_faults();
            draw_minflt = draw_faults1.0.saturating_sub(draw_faults0.0);
            draw_majflt = draw_faults1.1.saturating_sub(draw_faults0.1);
            let du = t_draw.elapsed().as_micros() as u64;
            let draw_cpu_us = draw_cpu0.map(|cpu0| thread_cpu_us().saturating_sub(cpu0)).unwrap_or(0);
            if ux_stall && prof_verbose && (du > 18_000 || poller_stage_us > 18_000 || input_stage_us > 10_000) {
                let (sync, art, chrome, list, rows_w, rows_hits, index_us) =
                    shell.drawn_library().map(|l| (l.diag_sync_us, l.diag_poll_art_us,
                        l.diag_chrome_us, l.diag_list_us, l.diag_rows_written, l.diag_rows_hit,
                        l.diag_index_us)).unwrap_or_default();
                eprintln!(
                    "uxstall seq={} now={} draw={} cpu={} poll={} input={} iread={} idispatch={} icpu={} sync={} art={} chrome={} list={} rows_w={} rows_hit={} index={} capture_pending={}",
                    frames_drawn, now, du, draw_cpu_us, poller_stage_us, input_stage_us,
                    input_read_stage_us, input_dispatch_stage_us, input_dispatch_cpu_us,
                    sync, art, chrome, list, rows_w, rows_hits, index_us, glyphs_pending
                );
            }
            draw_us_sum += du;
            draw_us_max = draw_us_max.max(du);
            draw_us_n += 1;
            dump_ticks += 1;
            // 每 30 帧存一张，另外画面停稳的那一帧也存，方便截到最终状态。
            if std::env::var_os("R3_DUMP").is_some()
                && (first_flip || dump_ticks % 30 == 0 || !shell.needs_frame(now))
            {
                dump_frame(&fb, back);
            }
            if prof_verbose && tp.elapsed().as_millis() > 40 {
                eprintln!("phase draw {}ms", tp.elapsed().as_millis());
            }
            tp = Instant::now();
            let flip_cpu0 = uxprobe.then(thread_cpu_us);
            let pan_start = monotonic_us();
            let ok = fb.flip(back);
            if !ok {seek_pages.clear();}
            if !ok && Instant::now() >= flip_fail_next {
                flip_fail_next = Instant::now() + Duration::from_secs(2);
                ui_diag(&format!(
                    "flip_fail front={} lit={} panel={}",
                    fb.front, display.lit, fb.panel.mode_name()
                ));
            }
            // At most one dark-screen lock frame. A failed flip must not busy-loop.
            display.submitted();
            // Commit the private lock frame BEFORE blanking. The Goodix
            // driver is a framebuffer notifier. Only blank a live panel.
            if ok && !display.lit {
                if let Some(i) = fds.iter().position(|&fd| Some(fd) == panel_fd) {
                    let gesture = shell.prefs.get("wakeDouble") == 1;
                    fb.panel.sleep(fb.fd, gesture);
                    if fb.panel.suspended() { touches[i].interrupt(); }
                    ui_diag(&format!(
                        "sleep gesture={gesture} panel={}",
                        fb.panel.mode_name()
                    ));
                }
            }
            let flip_mono_us = monotonic_us();
            let present_wall_us = flip_mono_us.saturating_sub(pan_start);
            let present_gap_us = prev_present_mono
                .map_or(0, |prev| flip_mono_us.saturating_sub(prev));
            prev_present_mono = Some(flip_mono_us);
            let present_faults = thread_faults();
            let gap_minflt = present_faults.0.saturating_sub(prev_present_faults.0);
            let gap_majflt = present_faults.1.saturating_sub(prev_present_faults.1);
            let gap_nvcsw = present_faults.2.saturating_sub(prev_present_faults.2);
            let gap_nivcsw = present_faults.3.saturating_sub(prev_present_faults.3);
            prev_present_faults = present_faults;
            if ok && display.lit {
                let next = scan_clock.presented(flip_mono_us);
                audio::reserve_flip(if shell.in_motion() { next } else { 0 });
            } else {
                scan_clock.reset();
                audio::reserve_flip(0);
            }
            last_present = Instant::now();
            presented_this = true;
            let in_motion_present = shell.in_motion();
            if ok && display.lit && in_motion_present {
                if motion_started_mono.is_none() {
                    motion_started_mono = Some(flip_mono_us);
                    motion_frames = 0;
                    motion_gap_sum = 0;
                    motion_max_gap = 0;
                    motion_max_draw = 0;
                    motion_max_flip = 0;
                    motion_max_sel = 0;
                    motion_max_poll = 0;
                    motion_max_input = 0;
                    motion_rows_w_max = 0;
                    motion_glyphs_max = 0;
                    prev_present_in_motion = false;
                }
                // 第一帧与上一次静止帧之间的间隔是空闲时间，不算掉帧。
                let gap = if prev_present_in_motion { present_gap_us } else { 0 };
                prev_present_in_motion = true;
                motion_frames = motion_frames.saturating_add(1);
                motion_gap_sum = motion_gap_sum.saturating_add(gap);
                motion_max_gap = motion_max_gap.max(gap);
                motion_max_draw = motion_max_draw.max(du);
                motion_max_flip = motion_max_flip.max(present_wall_us);
                motion_max_sel = motion_max_sel.max(sel_us);
                motion_max_poll = motion_max_poll.max(poller_stage_us);
                motion_max_input = motion_max_input.max(input_stage_us);
                let rows_w = shell.drawn_library().map_or(0, |l| l.diag_rows_written) as u64;
                motion_rows_w_max = motion_rows_w_max.max(rows_w);
                let glyphs_now = text.as_ref().map(|t| t.probe_counts().0 as u64).unwrap_or(0);
                motion_glyphs_max = motion_glyphs_max.max(glyphs_now);
                // A parked hand can sleep across several scans. Preserve the
                // raw interval, but don't run expensive stall diagnostics for
                // intentional select time on the first release frame.
                if gap.saturating_sub(window_idle_us) > 45_000 && stall_log_at.elapsed() >= Duration::from_millis(250) {
                    stall_log_at = Instant::now();
                    let (rows_w, rows_hit, list_us, idx_us, sync_us, art_us, chrome_us) =
                        shell.drawn_library().map_or((0, 0, 0, 0, 0, 0, 0), |l| {
                            (l.diag_rows_written, l.diag_rows_hit, l.diag_list_us,
                             l.diag_index_us, l.diag_sync_us, l.diag_poll_art_us, l.diag_chrome_us)
                        });
                    let (gc, gj) = text.as_ref().map(Text::probe_counts).unwrap_or_default();
                    ui_diag_fmt(format_args!(
                        "stall gap_ms={:.1} draw_ms={:.1} hold_select_us={} drawcpu_ms={:.1} flip_ms={:.1} sel_ms={:.1} input_ms={:.1} inputread_ms={:.1} inputdisp_ms={:.1} inputcpu_ms={:.1} assets_ms={:.1} cover_ms={:.1} poll_ms={:.1} pollcpu_ms={:.1} pr_ms={:.1} beat_ms={:.1} card_ms={:.1} pump_ms={:.1} idle_ms={:.1} prior_ms={:.1} tail0_ms={:.1} tail1_ms={:.1} trim_ms={:.1} script_ms={:.1} loops={} pdiag={}/{}/{}/{} act_ms={:.1} scan_ms={:.1} persist_ms={:.1} list_ms={:.1} index_ms={:.1} art_ms={:.1} chrome_ms={:.1} sync_ms={:.1} rows_w={} rows_hit={} glyphs={}/{} pending={} gapflt={}/{} drawflt={}/{} gapcsw={gap_nvcsw}/{gap_nivcsw} drawcsw={}/{} route={:?} playing={} lit={} panel={} irq={}",
                        gap as f64 / 1000.0, du as f64 / 1000.0, window_idle_us,
                        draw_cpu_us as f64 / 1000.0,
                        present_wall_us as f64 / 1000.0, sel_us as f64 / 1000.0,
                        input_stage_us as f64 / 1000.0,
                        input_read_stage_us as f64 / 1000.0,
                        input_dispatch_stage_us as f64 / 1000.0,
                        input_dispatch_cpu_us as f64 / 1000.0,
                        assets_stage_us as f64 / 1000.0,
                        cover_stage_us as f64 / 1000.0,
                        poller_stage_us as f64 / 1000.0,
                        poller_cpu_us as f64 / 1000.0, poller_refresh_us as f64 / 1000.0,
                        poller_beat_us as f64 / 1000.0, poller_card_us as f64 / 1000.0,
                        pump_async_us as f64 / 1000.0, idle_prep_us as f64 / 1000.0,
                        prior_to_loop_us as f64 / 1000.0,
                        tail_mark0 as f64 / 1000.0, tail_mark1 as f64 / 1000.0,
                        trim_stage_us as f64 / 1000.0,
                        script_stage_us as f64 / 1000.0, loops_since_present,
                        poller.diag[0], poller.diag[1], poller.diag[2], poller.diag[3],
                        actions_stage_us as f64 / 1000.0, scan_stage_us as f64 / 1000.0,
                        persist_stage_us as f64 / 1000.0, list_us as f64 / 1000.0,
                        idx_us as f64 / 1000.0, art_us as f64 / 1000.0,
                        chrome_us as f64 / 1000.0, sync_us as f64 / 1000.0,
                        rows_w, rows_hit, gc, gj, glyphs_pending as u8,
                        gap_minflt, gap_majflt, draw_minflt, draw_majflt,
                        draw_faults1.2.saturating_sub(draw_faults0.2),
                        draw_faults1.3.saturating_sub(draw_faults0.3),
                        shell.route,
                        playing, display.lit, fb.panel.mode_name(), goodix_irqs()
                    ));
                    ui_diag(&shell.debug_mem_line(now));
                }
            } else {
                prev_present_in_motion = false;
            }
            if presented_this {
                tail_mark0 = last_present.elapsed().as_micros() as u64;
            }
            if uxprobe {
                let flip_cpu_us = thread_cpu_us().saturating_sub(flip_cpu0.unwrap());
                let total_us = t_loop.elapsed().as_micros() as u64;
                let present_us = flip_mono_us.saturating_sub(pan_start);
                let since_present_us = previous_flip.replace(flip_mono_us)
                    .map_or(0, |last| flip_mono_us.saturating_sub(last));
                let input_to_flip_return_us = input_first_event_us
                    .map(|event_us| flip_mono_us.saturating_sub(event_us));
                let (capture_us, capture_count) = shell.diag_capture();
                if task_path.is_some() {
                    if loop_now_ms >= next_cache_sample {
                        shell.record_cache_sizes();
                        if let Some(worker) = &current_cover { worker.record_sizes(); }
                        shell::telemetry::count("queue", "library_writer", shell.tracks_revision,
                            usize::from(cache_writer.as_ref().is_some_and(|w| w.pending())), 0);
                        if let Some(text) = &text { text.record_cache_sizes(); }
                        next_cache_sample = loop_now_ms + if stress { 2_000 } else { 1_000 };
                    }
                }
                let lib = shell.drawn_library();
                let album = lib.map(|l| l.album_stages).unwrap_or_default();
                let state = lib.map(|l| l.frame_state()).unwrap_or([-1; 11]);
                let (glyph_count, glyph_jobs) = text.as_ref().map(Text::probe_counts).unwrap_or_default();
                let wake_code = if input_batch_events > 0 {
                    0
                } else if shell.needs_frame(now) {
                    1
                } else if dirty {
                    2
                } else if playing {
                    3
                } else {
                    4
                };
                let route_code = match shell.route {
                    Route::Home => 0,
                    Route::Library => 1,
                    Route::NowPlaying => 2,
                    Route::Settings => 3,
                    Route::Connect => 4,
                    Route::Battery => 5,
                    Route::Clock => 6,
                    Route::Storage => 7,
                    Route::About => 8,
                    Route::Books => 9,
                    Route::Files => 10,
                };
                let values = [
                    frames_drawn as i64,
                    now as i64,
                    since_present_us as i64,
                    prior_to_loop_us as i64,
                    frame_gate_ms as i64,
                    loops_since_present as i64,
                    wake_code,
                    pending_events as i64,
                    if backlog_known { input_backlog_events as i64 } else { -1 },
                    input_last_age_us.map(|v| v as i64).unwrap_or(-1),
                    input_to_draw_us.map(|v| v as i64).unwrap_or(-1),
                    input_to_flip_return_us.map(|v| v as i64).unwrap_or(-1),
                    sel_us as i64,
                    input_stage_us as i64,
                    actions_stage_us as i64,
                    poller_stage_us as i64,
                    du as i64,
                    present_us as i64,
                    total_us as i64,
                    dirty as i64,
                    animating as i64,
                    playing as i64,
                    route_code,
                    (input_first_event_us.is_some() && invalid_times == 0) as i64,
                    ux_idle_loops as i64 + ux_gate_waits as i64,
                    ux_rc_errors as i64,
                    script_stage_us as i64,
                    persist_stage_us as i64,
                    trim_stage_us as i64,
                    prev_prefetch_us as i64,
                    scan_stage_us as i64,
                    flip_mono_us as i64,
                    input_first_event_us.map(|v| v as i64).unwrap_or(-1),
                    gesture_id as i64,
                    gesture_phase,
                    lib.map_or(0, |l| l.diag_sync_us as i64),
                    lib.map_or(0, |l| l.diag_poll_art_us as i64),
                    lib.map_or(0, |l| l.diag_chrome_us as i64),
                    lib.map_or(0, |l| l.diag_list_us as i64),
                    draw_cpu_us as i64,
                    flip_cpu_us as i64,
                    lib.map_or(0, |l| l.diag_rows_written as i64),
                    lib.map_or(0, |l| l.diag_rows_hit as i64),
                    lib.map_or(0, |l| l.diag_index_us as i64),
                    capture_us as i64,
                    capture_count as i64,
                    lib.map_or(0, |l| l.diag_art_us as i64),
                    lib.map_or(0, |l| l.diag_text_us as i64),
                    pan_start as i64, ok as i64, touch_pos.0 as i64, touch_pos.1 as i64,
                    read_cap_hits, invalid_times, shell.input_visible() as i64,
                    state[0], state[1], state[2], state[3], state[4], state[5], state[6],
                    state[7], state[8], state[9], state[10],
                    lib.is_some_and(|l| l.chrome_rebuilt) as i64,
                    album[0] as i64, album[1] as i64, album[2] as i64,
                    album[3] as i64, album[4] as i64,
                    glyph_count as i64, glyph_jobs as i64, glyph_completed as i64, glyphs_pending as i64,
                    still_readable, gesture_moves, shell.playback.pos as i64, shell.playback.rate as i64,
                    lib.map_or(-1, |l| l.search_us), lib.map_or(-1, |l| l.search_order_hit as i64),
                    lib.map_or(-1, |l| l.search_cache_bytes() as i64),
                    shell.home_left() as i64, shell.back_dx() as i64,
                    page_latch as i64, home_wait as i64, refresh_timeout_us as i64,
                    scan_clock.next().map_or(-1, |v| v.saturating_sub(monotonic_us()) as i64),
                    gap_minflt as i64, gap_majflt as i64, draw_minflt as i64, draw_majflt as i64,
                    draw_faults1.2.saturating_sub(draw_faults0.2) as i64,
                    draw_faults1.3.saturating_sub(draw_faults0.3) as i64,
                    window_idle_us as i64,
                    poller_refresh_us as i64, poller_beat_us as i64, poller_card_us as i64,
                    pump_async_us as i64, idle_prep_us as i64, gap_nvcsw as i64, gap_nivcsw as i64,
                    lib.map_or(-1, |l| l.visible_art_pending as i64),
                    lib.map_or(-1, |l| l.rack_caption_pending as i64),
                ];
                let rec = UxFrame::pack(values);
                input_last_age_us = None;
                input_first_event_us = None;
                invalid_times = 0;
                pending_events = 0;
                read_cap_hits = 0;
                still_readable = 0;
                // Preserve UP on the actual submission. Do not end long flings on a timer.
                if gesture_phase == 3 || gesture_phase == 4 {
                    gesture_phase = if shell.needs_frame(now) { 4 } else { 0 };
                } else if gesture_phase == 5 { gesture_phase = 0; }
                if ux_frames.len() < frame_cap {
                    ux_frames.push_back(rec);
                } else {
                    // 固定内存环形：保留最近窗口，不能在长时间运行后让导出
                    // 只剩启动阶段的前几十秒。
                    ux_frames.pop_front();
                    ux_frames.push_back(rec);
                    ux_dropped = ux_dropped.saturating_add(1);
                }
            }
            window_idle_us = 0;
            if prof_verbose {
                // 翻页要等显示控制器换帧，单独计时：它常常比画一帧还贵，
                // 帧率上不去时能一眼看出是画得慢还是等得久。
                eprintln!(
                    "frame {} t={}ms dur {}ms flip {}ms sel {}ms dirty={} route={:?}",
                    frames_drawn,
                    now,
                    du / 1000,
                    tp.elapsed().as_millis(),
                    sel_us / 1000,
                    dirty,
                    shell.route
                );
            }
            if ok && warm_pending {
                warm_pending = false;
                if let Some(t) = text.as_mut() {
                    shell.precompute_home(t);
                }
            }
            if presented_this {
                tail_mark1 = last_present.elapsed().as_micros() as u64;
            }
            prev_prefetch_us = 0;
            if ok {
                if let Some(route) = shell.take_prefetch() {
                    if let Some(t) = text.as_mut() {
                        let prefetch_now = t0.elapsed().as_millis() as u64;
                        let start = uxprobe.then(Instant::now);
                        shell.prefetch(route, t, prefetch_now);
                        if let Some(start) = start {
                            prev_prefetch_us = start.elapsed().as_micros() as u64;
                        }
                    }
                }
            }
            if first_flip {
                eprintln!(
                    "first flip ok={} yoffset={} at {}ms pixclock={} htotal={} vtotal={}",
                    ok,
                    fb.var.yoffset,
                    t_app.elapsed().as_millis(),
                    fb.var.pixclock,
                    fb.var.left_margin + fb.var.right_margin + fb.var.hsync_len + fb.var.xres,
                    fb.var.upper_margin + fb.var.lower_margin + fb.var.vsync_len + fb.var.yres
                );
                first_flip = false;
                if let Some((source, card, fresh)) = deferred_index.take() {
                    // The card may have been removed since publication.
                    if source.ptr_eq(&Arc::downgrade(&shell.catalog.index)) {
                        shell.catalog.index.start(&shell.tracks, card, fresh);
                    }
                } else if tf_covers && scan_inflight {
                    // Cold mount can finish seconds after the desktop. Only
                    // expose rows tied to the exact snapshot we are showing.
                    if let Some(cid) = cache_fingerprint.and_then(|fp| fp.cid) {
                        shell.catalog.index.prefetch(&shell.tracks, cid);
                    }
                }
            }
            if trace && frames_drawn % 30 == 0 {
                eprintln!(
                    "draw #{} t={}ms dirty={} anim={} playing={} route={:?}",
                    frames_drawn,
                    now,
                    dirty,
                    animating,
                    playing,
                    shell.route
                );
            }
            // 同步路径仍需为占位字形连续补帧；异步路径在途时等待完成事件，
            // 不做无意义的 62Hz 重绘。当前可视文本若未入队（队列满），仍需
            // 下一帧重试。
            let glyph_waiting = text.as_ref().is_some_and(|t| t.async_waiting());
            dirty = departure.is_some() || (glyphs_pending && (!glyph_waiting || glyph_completed > 0));
            loops_since_present = 0;
            ux_idle_loops = 0;
            ux_gate_waits = 0;
            frames_drawn += 1;
            fps_frames += 1;
            if last_fps.elapsed() >= Duration::from_secs(5) {
                let fps = fps_frames as f64 / last_fps.elapsed().as_secs_f64();
                if trace {
                    eprintln!(
                        "fps {:.1} draw avg {:.1}ms max {:.1}ms",
                        fps,
                        draw_us_sum as f64 / 1000.0 / draw_us_n.max(1) as f64,
                        draw_us_max as f64 / 1000.0
                    );
                }
                last_fps = Instant::now();
                fps_frames = 0;
                draw_us_sum = 0;
                draw_us_max = 0;
                draw_us_n = 0;
            }
        }
    }
}

#[cfg(test)]
mod library_cache_tests {
    use super::{track_needs_cached_metadata, Track};

    #[test]
    fn probe_schema_matches_fixed_record_and_preserves_original_prefix() {
        let names: Vec<_> = super::UX_FRAME_HEADER.split(',').collect();
        assert_eq!(names.len(), super::UX_FIELDS);
        assert_eq!(names[47], "album_text_us");
        assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len());
    }

    #[test]
    fn probe_records_are_compact_and_lossless_even_on_overflow() {
        use super::{UxFrame, UX_FIELDS};
        assert!(std::mem::size_of::<UxFrame>() <= 192);
        let mut ordinary = [-1; UX_FIELDS];
        ordinary[..12].copy_from_slice(&[
            i64::MIN, i64::MAX, 0, 1, -1, 63, -64, 64, -65, 8192, -8193, 1_700_000_000_000_000,
        ]);
        let compact = UxFrame::pack(ordinary);
        assert!(matches!(compact, UxFrame::Packed(_)));
        assert_eq!(compact.unpack(), ordinary);
        let large = std::array::from_fn(|i| i64::MIN + i as i64);
        let wide = UxFrame::pack(large);
        assert!(matches!(wide, UxFrame::Wide(_)));
        assert_eq!(wide.unpack(), large);

        let frames = std::collections::VecDeque::from([compact, wide]);
        let mut csv = Vec::new();
        super::write_ux_frames(&mut csv, &frames).unwrap();
        let mut rows = std::str::from_utf8(&csv).unwrap().lines();
        assert_eq!(rows.next(), Some(super::UX_FRAME_HEADER));
        for expected in [ordinary, large] {
            let row: Vec<i64> = rows.next().unwrap().split(',').map(|s| s.parse().unwrap()).collect();
            assert_eq!(row.as_slice(), expected.as_slice());
        }
        assert!(rows.next().is_none());
    }

    #[test]
    fn both_clocks_agree_and_bad_timestamps_are_unknown() {
        let real = || 1_700_000_000_000_000;
        for stamp in [995_000, real()-5000] {
            assert_eq!(super::map_event_time(stamp, 1_000_000, real), Some(995_000));
        }
        for stamp in [0, 1_000_001, real()+1, real()-2_000_000, u64::MAX] {
            assert_eq!(super::map_event_time(stamp, 1_000_000, real), None);
        }
    }

    #[test]
    fn card_fingerprint_line_is_not_a_track_and_missing_one_means_unknown() {
        use std::time::Instant;
        let root = super::MUSIC_ROOT;
        let text = format!("#r3lib {root}\n#r3card 123456789 1700000000\n{root}/a.mp3\n");
        assert_eq!(super::parse_cached(root, &text, Instant::now()).len(), 1);
        let legacy = super::cached_fingerprint(&text).unwrap();
        assert_eq!(legacy.used, 123456789);
        assert!(!legacy.matches(legacy));
        let saved = super::cached_fingerprint("#r3card 123456789 cid=123a").unwrap();
        assert!(saved.matches(saved));
        assert!(saved.matches(super::Fingerprint {used:saved.used + 32*1024, ..saved}));
        assert!(!saved.matches(super::Fingerprint {used:saved.used + 65*1024, ..saved}));
        assert!(!saved.matches(super::Fingerprint {cid:Some(1), ..saved}));
        let old = format!("#r3lib {root}\n{root}/a.mp3\n");
        assert_eq!(super::parse_cached(root, &old, Instant::now()).len(), 1);
        assert_eq!(super::cached_fingerprint(&old), None);
        assert_eq!(super::cached_fingerprint("#r3card broken"), None);
    }

    #[test]
    fn cue_zero_times_keep_metadata_but_plain_path_stays_compact() {
        let path = "/music/孙燕姿.-.[RADIO](2015)[WAV].wav";
        let cue = Track::from_cue(path, "RADIO", "孙燕姿", 0, 0);
        assert!(track_needs_cached_metadata(&cue));

        let plain = Track::from_path(path);
        assert!(!track_needs_cached_metadata(&plain));

        let timed = Track::from_cue(path, "", "", 0, 248_000);
        assert!(track_needs_cached_metadata(&timed));
    }
}

#[cfg(test)]
mod board_tests {
    use super::*;
    use shell::Jacks::*;
    #[test]
    fn held_volume_uses_deadlines_not_kernel_repeat_or_catch_up() {
        let h = Shell::new();
        let mut b = VolumeButton::new(8, KEY_VOLUMEUP, 30, true, &h);
        assert_eq!(b.tick(429, |_| panic!()), Some(false));
        assert!(!b.repeated);
        assert_eq!(b.tick(430, |_| true), Some(true));
        assert!(b.repeated);
        assert_eq!(b.tick(529, |_| panic!()), Some(false));
        assert_eq!(b.tick(950, |_| true), Some(true));
        assert_eq!(b.next, 1050);
        assert_eq!(b.tick(1050, |_| false), None);
        assert!(!b.valid(false, &h));
    }

    #[test]
    fn volume_guard_requires_two_physical_presses_on_same_input() {
        let mut last = None;
        assert!(!volume_permitted(&mut last, 1, KEY_VOLUMEUP, 0, true));
        assert!(!volume_permitted(&mut last, 1, KEY_VOLUMEUP, 710, true));
        assert!(!volume_permitted(&mut last, 2, KEY_VOLUMEUP, 810, true));
        assert!(!volume_permitted(&mut last, 2, KEY_VOLUMEDOWN, 820, true));
        assert!(volume_permitted(&mut last, 2, KEY_VOLUMEDOWN, 1080, true));
        assert!(volume_permitted(&mut last, 2, KEY_VOLUMEUP, 1280, false));
        assert!(last.is_none());
    }

    #[test]
    fn volume_short_step_repeat_caps_and_line_output() {
        let mut h = Shell::new();
        h.prefs.set("step", 2);
        h.prefs.set("limit", 17);
        h.vol = 10;
        assert!(volume_key(&mut h, KEY_VOLUMEUP, false, 0, true, false));
        assert_eq!(h.vol, 15);
        assert!(volume_key(&mut h, KEY_VOLUMEUP, true, 400, true, false));
        assert_eq!(h.vol, 16);
        assert!(!volume_key(&mut h, KEY_VOLUMEUP, true, 500, true, false));
        assert_eq!(h.vol, 17);
        h.device.line = true;
        assert!(!volume_key(&mut h, KEY_VOLUMEDOWN, true, 650, true, false));
        assert_eq!(h.vol, 17);
        h.device.line = false;
        h.vol = 1;
        assert!(!volume_key(&mut h, KEY_VOLUMEDOWN, true, 850, true, false));
        assert_eq!(h.vol, 0);
        audio::set_volume(45);
    }

    #[test]
    fn sockets_and_remote_keys_are_fail_closed(){
        assert_eq!(shell::Jacks::detect(None,Some(1)),Unknown);
        assert_eq!(shell::Jacks::detect(Some(0),Some(0)),Empty);
        assert_eq!(shell::Jacks::detect(Some(0),Some(1)),Balanced);
        assert_eq!(shell::Jacks::detect(Some(1),Some(0)),Phones);
        assert_eq!(shell::Jacks::detect(Some(2),Some(1)),Both);
        for code in [114,115,163,164,165] {
            assert!(remote_allowed(code,true,Phones));
            assert!(remote_allowed(code,true,Both));
            assert!(!remote_allowed(code,false,Phones));
            for jack in [Unknown,Empty,Balanced]{assert!(!remote_allowed(code,true,jack))}
        }
        for code in [116,168,208,BTN_TOUCH]{assert!(!remote_allowed(code,true,Phones))}
    }
    #[test]
    fn ui_diag_preserves_previous_run_across_live_rotation() {
        let dir = std::env::temp_dir().join(format!("r3-diag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ui.log");
        let name = path.to_str().unwrap();
        std::fs::write(&path, b"short").unwrap();
        assert_eq!(open_ui_diag(name, true).unwrap().1, 5);
        let old = vec![b'a'; UI_DIAG_LIMIT as usize / 2 + 1];
        std::fs::write(&path, &old).unwrap();
        assert_eq!(open_ui_diag(name, true).unwrap().1, 0);
        let session = vec![b'b'; UI_DIAG_LIMIT as usize];
        std::fs::write(&path, &session).unwrap();
        assert_eq!(open_ui_diag(name, false).unwrap().1, 0);
        assert_eq!(std::fs::read(dir.join("ui.log.part")).unwrap(), session);
        assert_eq!(std::fs::read(dir.join("ui.log.prev")).unwrap(), old);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn saved_backlight_overrides_boot_default_and_skips_blank(){
        assert_eq!(boot_brightness(Some(26),Some(60),101),26);
        assert_eq!(boot_brightness(None,Some(0),101),60);
        assert_eq!(boot_brightness(None,Some(100),101),100);
        assert_eq!(boot_brightness(Some(-10),Some(60),101),60);
    }
}
