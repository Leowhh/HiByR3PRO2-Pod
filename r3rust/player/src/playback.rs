//! 系统播放服务：独占“解码 + 输出”线程，向所有 APP 提供统一的播放能力。
//!
//! 服务的职责边界：
//!   - 接收 `Command::Play`，打开源、启停解码、响应暂停/切歌/跳转；
//!   - 把播放进度和当前媒体写进 `SharedState`，供 UI 每帧读取；
//!   - 未来的 EQ / 输出路由等能力只在这里扩展，APP 不需要改动。
//!
//! 服务不持有曲库：播完是否续播由持有内容目录的调用方决定。

use crate::audio;
use crate::media::{Command, MediaSource, PlaybackApi, SharedState};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

/// 全局播放服务句柄。可以克隆后注入任意 APP（内部是同一个线程）。
pub struct PlaybackService {
    state: Arc<SharedState>,
    tx: mpsc::Sender<Command>,
}

impl PlaybackService {
    pub fn new() -> PlaybackService {
        let state = Arc::new(SharedState::new());
        let (tx, rx) = mpsc::channel::<Command>();
        let st = state.clone();
        thread::spawn(move || {
            // 进度回搬 10Hz 就够（UI 只按 4fps 画进度条）；16ms 轮询在单核上
            // 光线程唤醒就要吃掉约 6% 的 CPU，正好和渲染抢。
            unsafe {
                libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            }
            worker(rx, st)
        });
        PlaybackService { state, tx }
    }

    /// 供 Shell 读取的共享状态。
    pub fn state(&self) -> Arc<SharedState> {
        self.state.clone()
    }
}

impl PlaybackApi for PlaybackService {
    fn submit(&self, cmd: Command) {
        // 控制线程若已退出（进程收尾），丢弃指令即可。
        let _ = self.tx.send(cmd);
    }
}

/// 停掉当前解码线程，等它真正把 ALSA 句柄关掉再返回。
/// 这一步不能再放在 UI 线程里做：关闭最多要等 2 秒。
fn stop_current(cur: &mut Option<Arc<audio::Shared>>) {
    if let Some(a) = cur.take() {
        a.finished.store(1, Ordering::Relaxed);
        let t0 = Instant::now();
        while a.closed.load(Ordering::Relaxed) == 0 && t0.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn start(state: &Arc<SharedState>, cur: &mut Option<Arc<audio::Shared>>, source: &mut dyn MediaSource) -> bool {
    // 本地源优先走文件路径：MP3/FLAC 的索引与精确 seek 需要文件句柄。
    let started = match source.path().map(|p| p.to_string()) {
        Some(path) => audio::start_playback(&path),
        None => match source.open() {
            Ok(reader) => audio::start_stream(reader, &source.hint().ext),
            Err(e) => {
                eprintln!("playback: open source failed: {}", e);
                None
            }
        },
    };
    match started {
        Some(a) => {
            state.set_progress(
                a.pos_frames.load(Ordering::Relaxed),
                a.total_frames.load(Ordering::Relaxed),
                a.rate.load(Ordering::Relaxed),
            );
            state.set_playing(true);
            state.set_ended(false);
            *cur = Some(a);
            true
        }
        None => {
            // 同步打开/识别失败不会产生解码 Shared，也就没有线程去置 ended。
            // 若这里保持 ended=false，UI 会停在 0:00，既不提示也不自动跳过。
            // total 保持 0，由 Shell 的连续失败计数在 5 首后停止，避免无限跳。
            state.set_error("无法打开或识别该音频".into());
            state.set_progress(0, 0, 0);
            state.set_playing(false);
            state.set_ended(true);
            false
        }
    }
}

fn worker(rx: mpsc::Receiver<Command>, state: Arc<SharedState>) {
    let mut cur: Option<Arc<audio::Shared>> = None;
    // seek 之后解码线程要过一会儿才真正落位（FLAC 无 seektable 时还要跳过
    // 一段音频），这段时间内不能再回写旧位置，否则进度条会先跳到目标再
    // 闪回原处。所以按住目标值，直到解码线程回 ack 或超时。
    let mut hold_pos: Option<(u32, Instant)> = None;
    loop {
        // 播放中每 100ms 回搬一次进度；空闲时阻塞等指令，不占 CPU。
        let cmd = if cur.is_some() {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        };

        if let Some(cmd) = cmd {
            match cmd {
                Command::Play { mut source, meta } => {
                    stop_current(&mut cur);
                    // 先清掉上一首的 ended/进度，最后发布新 generation。
                    // 否则 UI 可能已经看到新 generation，却仍读到旧 ended，
                    // 把上一首的 EOF 当成新曲结束并立即切走。
                    state.set_progress(0, 0, 0);
                    state.set_playing(true);
                    state.set_ended(false);
                    state.set_media(Some(Arc::new(meta)));
                    hold_pos = None;
                    start(&state, &mut cur, &mut *source);
                }
                Command::Toggle => {
                    if let Some(a) = &cur {
                        let next = if a.playing.load(Ordering::Relaxed) == audio::PLAYING {
                            audio::PAUSED
                        } else {
                            audio::PLAYING
                        };
                        a.playing.store(next, Ordering::Relaxed);
                        state.set_playing(next == audio::PLAYING);
                    }
                }
                Command::SeekSec(sec) => {
                    if let Some(a) = &cur {
                        a.seek_sec(sec);
                        let target =
                            sec.saturating_mul(a.rate.load(Ordering::Relaxed).max(1));
                        state.pos.store(target, Ordering::Relaxed);
                        hold_pos = Some((target, Instant::now()));
                    }
                }
                Command::Stop => {
                    stop_current(&mut cur);
                    // 与 Play 相同：generation 必须最后发布。
                    state.set_progress(0, 0, 0);
                    state.set_playing(false);
                    state.set_ended(false);
                    state.set_media(None);
                    hold_pos = None;
                }
            }
        }

        if let Some(a) = &cur {
            let finished = a.finished.load(Ordering::Relaxed) != 0;
            let rate = a.rate.load(Ordering::Relaxed);
            state.rate.store(rate, Ordering::Relaxed);
            state
                .total
                .store(a.total_frames.load(Ordering::Relaxed), Ordering::Relaxed);
            state
                .channels
                .store(a.channels.load(Ordering::Relaxed), Ordering::Relaxed);
            state
                .bits
                .store(a.bits.load(Ordering::Relaxed), Ordering::Relaxed);
            let mut holding = false;
            if let Some((target, since)) = hold_pos {
                // 解码线程落位（ack）或等太久（seek 失败/太慢）就放手。
                let acked = a.seek_ack.load(Ordering::Relaxed) != audio::SEEK_NONE;
                if acked || since.elapsed() > Duration::from_millis(1500) {
                    hold_pos = None;
                } else {
                    holding = true;
                    state.pos.store(target, Ordering::Relaxed);
                }
            }
            if !holding {
                state
                    .pos
                    .store(a.pos_frames.load(Ordering::Relaxed), Ordering::Relaxed);
            }
            state.set_playing(a.playing.load(Ordering::Relaxed) == audio::PLAYING && !finished);
            state.set_ended(finished);
            // 解码线程记下的错误搬到 UI 状态，供提示用（跳过坏文件时用户能看见原因）。
            if let Ok(g) = a.error.lock() {
                if let Some(msg) = g.as_ref() {
                    state.set_error(msg);
                }
            }
            // 线程已经退出：释放句柄，回到阻塞等待。
            if finished && a.closed.load(Ordering::Relaxed) != 0 {
                cur = None;
                hold_pos = None;
            }
        }
    }
    stop_current(&mut cur);
}
