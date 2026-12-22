//! Nonblocking diagnostic log, frame probe and fixed-width trace export.

use crate::platform::evdev::realtime_us;
use std::os::raw::c_int;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(super) static UX_EXPORT_REQUESTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) extern "C" fn request_ux_export(_sig: c_int) {
    UX_EXPORT_REQUESTED.store(true, Ordering::Relaxed);
}

pub(crate) fn monotonic_us() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec.max(0) as u64 * 1_000_000 + ts.tv_nsec.max(0) as u64 / 1_000
}

pub(crate) fn thread_cpu_us() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec.max(0) as u64 * 1_000_000 + ts.tv_nsec.max(0) as u64 / 1_000
}

/// 亮/暗屏与输入链路的诊断日志。放在持久化的 `/usr/data/lyra/logs` 下，
/// 重启后仍可回看“触摸到底有没有到达播放器/被哪一层拦掉”。只在状态
/// 转换和每次触点按下时各写一行。后台轮转，保留跨重启的现场。
use crate::services::storage::UI_LOG as UI_DIAG_PATH;
pub(super) const UI_DIAG_LIMIT: u64 = 256 * 1024;

// Keep the previous boot separate from in-session rotation. Never truncate
// the source on a failed rename, or copy a whole log through RAM on boot.
pub(super) fn open_ui_diag(path: &str, startup: bool) -> std::io::Result<(std::fs::File, u64)> {
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    if startup && size > UI_DIAG_LIMIT / 2 {
        std::fs::rename(path, format!("{path}.prev"))?;
    } else if !startup && size >= UI_DIAG_LIMIT {
        std::fs::rename(path, format!("{path}.part"))?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

pub(crate) fn ui_diag(line: &str) {
    ui_diag_fmt(format_args!("{}", line));
}

/// /usr/data 是同步挂载的闪存文件系统；界面线程只做一次 try_lock 并直接写入
/// 预分配的缓冲区（不产生堆分配：低优先级工作线程持有分配器锁时，界面线程的
/// malloc 会被反向拖住），由后台线程交换缓冲区后批量落盘。不用 std mpsc：
/// 它在槽位竞争时会忙等。
pub(super) fn ui_diag_fmt(args: std::fmt::Arguments) {
    use std::fmt::Write as _;
    use std::sync::OnceLock;
    static SINK: OnceLock<std::sync::Mutex<String>> = OnceLock::new();
    static STARTED: OnceLock<()> = OnceLock::new();
    let sink = SINK.get_or_init(|| std::sync::Mutex::new(String::with_capacity(16 * 1024)));
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("ui-diag".to_string())
            .spawn(move || {
                use std::io::Write as _;
                unsafe {
                    let _ = libc::setpriority(libc::PRIO_PROCESS, 0, 15);
                }
                let mut file = open_ui_diag(UI_DIAG_PATH, true).ok();
                let sink = SINK.get().expect("sink");
                let mut out = String::with_capacity(16 * 1024);
                loop {
                    std::thread::sleep(Duration::from_millis(25));
                    {
                        let mut g = match sink.lock() {
                            Ok(g) => g,
                            Err(e) => e.into_inner(),
                        };
                        if g.is_empty() {
                            continue;
                        }
                        std::mem::swap(&mut *g, &mut out);
                    }
                    // UP often starts a 340–420 ms animation. Avoid competing
                    // with asset reads on synchronous flash. Never hold the
                    // producer lock while waiting, and bound continuous input.
                    for _ in 0..24 {
                        if !ui_busy() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    if file.as_ref().is_some_and(|(_, n)| *n >= UI_DIAG_LIMIT) {
                        file = open_ui_diag(UI_DIAG_PATH, false).ok();
                    }
                    if let Some((f, n)) = file.as_mut() {
                        if f.write_all(out.as_bytes()).is_ok() {
                            *n += out.len() as u64;
                        } else {
                            file = None;
                        }
                    }
                    out.clear();
                }
            })
            .ok();
    });
    if let Ok(mut g) = sink.try_lock() {
        if g.len() < 24 * 1024 {
            let _ = write!(g, "{} {}\n", realtime_us() / 1000, args);
        }
    }
}

/// 本线程累计次缺页、主缺页、主动与被动上下文切换次数。
pub(super) fn thread_faults() -> (u64, u64, u64, u64) {
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::getrusage(1, &mut ru) } == 0;
    if ok {
        (
            ru.ru_minflt as u64,
            ru.ru_majflt as u64,
            ru.ru_nvcsw as u64,
            ru.ru_nivcsw as u64,
        )
    } else {
        (0, 0, 0, 0)
    }
}

// 高频探针只写定长内存记录。逐帧 eprintln 会在串口/慢速 stderr 上直接
// 改变被测量的帧率；测试结束后由文件触发器一次性导出 CSV。
pub(super) const UX_FIELDS: usize = 105;
pub(super) const UX_FRAME_CAP: usize = 4096;
// Keep each ring slot within 192 bytes including its tag. Most fields are
// counters, flags or -1, so signed ZigZag + base-128 fits without allocating.
// Frames are independent: dropping the oldest never changes the next row.
const UX_PACKED_BYTES: usize = 191;
#[derive(Clone)]
pub(super) enum UxFrame {
    Packed([u8; UX_PACKED_BYTES]),
    Wide(Box<[i64; UX_FIELDS]>),
}

impl UxFrame {
    pub(super) fn pack(values: [i64; UX_FIELDS]) -> Self {
        let mut bytes = [0; UX_PACKED_BYTES];
        let mut cursor = 0;
        for &value in &values {
            let mut bits = ((value << 1) ^ (value >> 63)) as u64;
            loop {
                let Some(byte) = bytes.get_mut(cursor) else {
                    return Self::Wide(Box::new(values));
                };
                cursor += 1;
                *byte = (bits & 127) as u8;
                bits >>= 7;
                if bits == 0 {
                    break;
                }
                *byte |= 128;
            }
        }
        Self::Packed(bytes)
    }

    pub(super) fn unpack(&self) -> [i64; UX_FIELDS] {
        let bytes = match self {
            Self::Wide(values) => return **values,
            Self::Packed(bytes) => bytes,
        };
        let mut cursor = 0;
        std::array::from_fn(|_| {
            let mut bits = 0u64;
            let mut shift = 0;
            loop {
                let byte = bytes[cursor];
                cursor += 1;
                bits |= u64::from(byte & 127) << shift;
                if byte < 128 {
                    break;
                }
                shift += 7;
            }
            (bits >> 1) as i64 ^ -((bits & 1) as i64)
        })
    }
}

pub(super) const UX_FRAME_HEADER: &str = "seq,now_ms,since_present_us,prior_to_loop_us,frame_gate_ms,loops_since_present,wake_code,input_events,input_readable_at_wake,input_age_at_read_us,input_to_draw_us,input_to_flip_return_us,select_us,input_stage_us,actions_us,poller_us,draw_us,present_us,total_to_flip_return_us,dirty,animating,playing,route_code,event_time_valid,idle_loops_since_frame,select_errors,script_us,persist_us,trim_us,prev_prefetch_us,scan_us,flip_mono_us,first_event_mono_us,gesture_id,gesture_phase,lib_sync_us,lib_art_poll_us,lib_chrome_us,lib_list_us,draw_cpu_us,flip_cpu_us,rows_written,rows_hit,lib_index_us,capture_us,capture_count,album_art_us,album_text_us,pan_start_us,flip_ok,touch_x,touch_y,read_cap_hits,invalid_times,keyboard,lib_tab,scroll_px,max_scroll_px,view_count,search_generation,search_pending,query_dzq,group_pending,art_pending,lib_pixels_bytes,scoped,chrome_rebuilt,album_request_us,album_lookup_us,album_blit_us,album_measure_us,album_draw_us,glyph_count,glyph_jobs,glyph_completed,glyph_pending,input_still_readable,gesture_moves,play_pos_frames,play_rate,search_compute_us,search_order_hit,search_cache_bytes,home_left_px,back_dx_px,page_latch,home_wait_us,select_timeout_us,scan_remaining_us,gap_minflt,gap_majflt,draw_minflt,draw_majflt,draw_nvcsw,draw_nivcsw,window_idle_us,poller_refresh_us,poller_beat_us,poller_card_us,pump_async_us,idle_prep_us,gap_nvcsw,gap_nivcsw,visible_art_pending,rack_caption_pending";
// wake_code: 0=input,1=animation,2=dirty,3=progress,4=idle。
// route_code 与 Route 声明顺序一致：Home=0,Library=1,NowPlaying=2,
// Settings=3,Connect=4,Battery=5,Clock=6,Storage=7,About=8。

pub(super) fn write_ux_frames(
    out: &mut impl std::io::Write,
    frames: &std::collections::VecDeque<UxFrame>,
) -> std::io::Result<()> {
    writeln!(out, "{UX_FRAME_HEADER}")?;
    for rec in frames {
        for (i, value) in rec.unpack().iter().enumerate() {
            if i > 0 {
                out.write_all(b",")?;
            }
            write!(out, "{value}")?;
        }
        out.write_all(b"\n")?;
    }
    out.flush()
}

pub(super) fn export_ux_frames(
    path: &Path,
    frames: &std::collections::VecDeque<UxFrame>,
    dropped: u64,
) {
    let result = std::fs::File::create(path).and_then(|file| {
        write_ux_frames(
            &mut std::io::BufWriter::with_capacity(16 * 1024, file),
            frames,
        )
    });
    if result.is_err() {
        eprintln!("uxframes export failed path={}", path.display());
        return;
    }
    eprintln!(
        "uxframes exported path={} rows={} dropped_after_cap={dropped}",
        path.display(),
        frames.len()
    );
}

// Short-lived hint. A stalled touch or a wrap cannot suppress housekeeping.
pub(super) static LAST_MOTION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(super) fn ui_busy() -> bool {
    let last = LAST_MOTION.load(Ordering::Relaxed);
    last != 0 && (monotonic_us() as u32).wrapping_sub(last) < 120_000
}
