//! 媒体与播放服务的公共契约。
//!
//! 这里只放数据、指令和只读状态，不依赖解码器与 ALSA，所以预览工具
//! （src/bin/render.rs）也能直接引入。真正的播放实现见 `playback.rs`。
//!
//! 分层：
//!   APP（本地播放器 / 网络电台 / 在线音乐）
//!        │ 只发 Command、只读 Snapshot
//!   PlaybackService（playback.rs）
//!        ├─ MediaSource：本地文件、网络流、外部管道
//!        └─ 解码/输出线程（audio.rs）
//!
//! 服务不知道曲库的存在：内容目录由各 APP 自己维护，服务只负责
//! “把某个源播出来”。这样新增流媒体 APP 不需要改服务，也不需要
//! 每个 APP 各写一套播放/EQ 逻辑。

use std::fs::File;
use std::io::{Read, Seek};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

pub const PLAYING: u8 = 1;
pub const PAUSED: u8 = 0;

/// 一次性同时可读可定位的字节流（本地文件、支持的容器流）。
pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Local,
    /// 网络电台/在线音乐等流式媒体（等对应 APP 接入后启用）。
    #[allow(dead_code)]
    Stream,
}

/// 媒体身份。本地曲目用曲库下标，流媒体用地址。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaId {
    Track(usize),
    /// 流媒体的地址（等对应 APP 接入后启用）。
    #[allow(dead_code)]
    Uri(String),
}

/// 播放中媒体对 UI 暴露的全部信息。UI 不再反查曲库，流媒体也能直接复用。
#[derive(Clone, Debug)]
pub struct MediaMeta {
    pub id: MediaId,
    pub title: String,
    pub artist: String,
    /// 封面缓存键：本地是文件路径，流媒体是其地址。
    pub art_key: String,
    /// 扩展名提示（小写、不带点），决定解码器。
    pub ext: String,
    /// 本地/流式来源，供 UI 区分展示（当前 UI 只用到 title/artist）。
    #[allow(dead_code)]
    pub kind: MediaKind,
}

impl MediaMeta {
    pub fn track_index(&self) -> Option<usize> {
        match self.id {
            MediaId::Track(i) => Some(i),
            MediaId::Uri(_) => None,
        }
    }

    /// 播放器副标题：有艺人就显示艺人，否则退化成格式名。
    pub fn subtitle(&self) -> &str {
        if self.artist.is_empty() {
            &self.ext
        } else {
            &self.artist
        }
    }
}

#[derive(Clone, Debug)]
pub struct SourceHint {
    pub ext: String,
}

/// 一个可播放的源。服务只依赖这个接口，不关心是本地文件还是网络流。
pub trait MediaSource: Send {
    /// 本地文件源给出路径，解码器可用文件级索引做精确 seek；
    /// 流式源返回 None，走 `open()` 的顺序读取路径。
    fn path(&self) -> Option<&str> {
        None
    }

    fn open(&mut self) -> Result<Box<dyn ReadSeek + Send>, String>;

    fn hint(&self) -> SourceHint;
}

/// 本地文件源（本地曲库的每一首）。
pub struct FileSource {
    path: String,
    ext: String,
}

impl FileSource {
    pub fn new(path: &str) -> FileSource {
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        FileSource {
            path: path.to_string(),
            ext,
        }
    }
}

impl MediaSource for FileSource {
    fn path(&self) -> Option<&str> {
        Some(&self.path)
    }

    fn open(&mut self) -> Result<Box<dyn ReadSeek + Send>, String> {
        File::open(&self.path)
            .map(|f| Box::new(f) as Box<dyn ReadSeek + Send>)
            .map_err(|e| e.to_string())
    }

    fn hint(&self) -> SourceHint {
        SourceHint {
            ext: self.ext.clone(),
        }
    }
}

/// 每次松手拥有独立的回执。即使两次拖到同一秒，前一次的迟到结果也不能
/// 解除后一次的进度保护。只有播放服务把位置写进 SharedState 后 UI 才能采信。
pub struct SeekRequest {
    pub sec: u32,
    /// 毫秒目标：CUE 分轨起点常带小数秒，按整秒截断会把上一轨尾音放出来。
    pub ms: u32,
    frame: AtomicU32,
    result: AtomicU8,
    published: AtomicBool,
}

impl SeekRequest {
    pub fn new(sec: u32) -> Arc<Self> {
        Self::new_ms(sec.saturating_mul(1000))
    }

    pub fn new_ms(ms: u32) -> Arc<Self> {
        Arc::new(Self {
            sec: ms / 1000,
            ms,
            frame: AtomicU32::new(0),
            result: AtomicU8::new(0),
            published: AtomicBool::new(false),
        })
    }

    /// 目标位置对应的解码帧号（各格式统一按采样率换算）。
    pub fn frame_at(&self, rate: u32) -> u64 {
        self.ms as u64 * rate as u64 / 1000
    }

    pub fn acknowledge(&self, frame: u32, success: bool) {
        self.frame.store(frame, Ordering::Relaxed);
        self.result.store(if success { 1 } else { 2 }, Ordering::Release);
    }

    pub fn acknowledged(&self) -> Option<(u32, bool)> {
        let result = self.result.load(Ordering::Acquire);
        (result != 0).then(|| (self.frame.load(Ordering::Relaxed), result == 1))
    }

    pub fn publish(&self) {
        self.published.store(true, Ordering::Release);
    }

    pub fn published(&self) -> bool {
        self.published.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wireless {
    pub path:String,
    pub codec:String,
    pub rate:u32,
    pub bits:u32,
    pub mac:String,
}

/// 给播放服务的指令。所有 APP 都通过同一组指令驱动播放。
pub enum Command {
    ChangeOutput(Option<Wireless>),
    /// Display a selection without opening a decoder or touching PCM.
    Select(MediaMeta),
    Play {
        source: Box<dyn MediaSource>,
        meta: MediaMeta,
    },
    Toggle,
    Pause,
    Seek(Arc<SeekRequest>),
    Stop,
}

/// Shell 只依赖这个 trait，具体实现由主程序注入（预览工具不注入）。
pub trait PlaybackApi: Send + Sync {
    fn submit(&self, cmd: Command);
}

// Each decode session owns a fixed-size sketch. The UI never requests another decode.
pub const BINS:usize=70;
pub struct Peaks([AtomicU8;BINS]);
impl Peaks {
    pub fn new()->Self { Self(std::array::from_fn(|_|AtomicU8::new(0))) }
    pub fn record(&self, position:u32, total:u32, level:u8){
        if total==0 || position>=total {return;}
        let i=(position as u64*BINS as u64/total as u64) as usize;
        let cell=&self.0[i];
        // Only the decoder writes its own sketch.
        if level>cell.load(Ordering::Relaxed){cell.store(level,Ordering::Relaxed);}
    }
    pub fn at(&self,i:usize)->u8 { self.0[i].load(Ordering::Relaxed) }
    pub fn publish(&self, src:&Self){
        for (i,cell) in self.0.iter().enumerate(){cell.store(src.at(i),Ordering::Relaxed);}
    }
}

/// UI 每帧直接读的共享状态：进度用原子变量，元数据只在切歌时换一次。
pub struct SharedState {
    pub path_flags: AtomicU8,
    pub peaks: Peaks,
    pub playing: AtomicU8,
    pub ended: AtomicU8,
    pub rate: AtomicU32,
    pub pos: AtomicU32,
    pub total: AtomicU32,
    /// 声道数 / 位深（信息面板用，MP3 的位深为 0）。
    pub channels: AtomicU32,
    pub bits: AtomicU32,
    gen: AtomicU32,
    media: Mutex<Option<Arc<MediaMeta>>>,
    /// 最近一次播放错误；`err_seq` 每换一条错误加一，UI 用它对去重提示。
    err: Mutex<String>,
    err_seq: AtomicU32,
}

impl SharedState {
    pub fn new() -> SharedState {
        SharedState {
            path_flags:AtomicU8::new(0),
            peaks: Peaks::new(),
            playing: AtomicU8::new(PAUSED),
            ended: AtomicU8::new(0),
            rate: AtomicU32::new(0),
            pos: AtomicU32::new(0),
            total: AtomicU32::new(0),
            channels: AtomicU32::new(0),
            bits: AtomicU32::new(0),
            gen: AtomicU32::new(0),
            media: Mutex::new(None),
            err: Mutex::new(String::new()),
            err_seq: AtomicU32::new(0),
        }
    }

    /// 记录一条播放错误。同一条消息不重复计数，避免每轮轮询都弹提示。
    pub fn set_error(&self, msg: &str) {
        let mut cur = self.err.lock().unwrap();
        if cur.as_str() == msg {
            return;
        }
        *cur = msg.to_string();
        self.err_seq.fetch_add(1, Ordering::Release);
    }

    pub fn error(&self) -> String {
        self.err.lock().unwrap().clone()
    }

    pub fn error_seq(&self) -> u32 {
        self.err_seq.load(Ordering::Acquire)
    }

    pub fn set_media(&self, m: Option<Arc<MediaMeta>>) {
        self.path_flags.store(0,Ordering::Release);
        self.peaks.publish(&Peaks::new());
        *self.media.lock().unwrap() = m;
        self.gen.fetch_add(1, Ordering::Release);
    }

    pub fn media(&self) -> Option<Arc<MediaMeta>> {
        self.media.lock().unwrap().clone()
    }

    pub fn generation(&self) -> u32 {
        self.gen.load(Ordering::Acquire)
    }

    pub fn set_playing(&self, on: bool) {
        self.playing.store(if on { PLAYING } else { PAUSED }, Ordering::Relaxed);
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed) == PLAYING
    }

    pub fn set_ended(&self, on: bool) {
        self.ended.store(u8::from(on), Ordering::Release);
    }

    pub fn is_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire) == 1
    }

    // A closed output must be reopened manually. It is never a queue EOF.
    pub fn output_stopped(&self) {
        self.set_playing(false);
        self.ended.store(2, Ordering::Release);
    }

    pub fn needs_reopen(&self) -> bool {
        self.ended.load(Ordering::Acquire) == 2
    }

    pub fn set_progress(&self, pos: u32, total: u32, rate: u32) {
        self.pos.store(pos, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.rate.store(rate, Ordering::Relaxed);
    }
}

impl Default for SharedState {
    fn default() -> Self {
        SharedState::new()
    }
}

// Confirmed at PCM write, never inferred from preference switches.
pub const PCM_EXACT:u8=1;
pub const DAC_VOLUME:u8=2;
pub const PURE_ACTIVE:u8=4;

/// Shell 里的播放状态副本（每帧从 SharedState 同步一次）。
#[derive(Clone, Default)]
pub struct Snapshot {
    pub path_flags:u8,
    pub media: Option<Arc<MediaMeta>>,
    pub playing: bool,
    pub ended: bool,
    pub rate: u32,
    pub pos: u32,
    pub total: u32,
    pub channels: u32,
    pub bits: u32,
    /// 最近一次播放错误与它的序号（序号变化说明是新错误）。
    pub error: String,
    pub error_seq: u32,
}

impl Snapshot {
    /// 位置是采样帧数，44.1 kHz 时第 96 秒已能让 u32 × 1024 溢出。
    /// 桌面与播放页必须共用同一比例，包含 CUE 的分轨相对位置。
    pub fn progress_1024(&self) -> i32 {
        let total = self.total;
        if total == 0 { return 0; }
        (u64::from(self.pos.min(total)) * 1024 / u64::from(total)) as i32
    }

    pub fn is_loaded(&self) -> bool {
        self.media.is_some()
    }

    /// 本地曲目下标；流媒体为 None。
    pub fn track_index(&self) -> Option<usize> {
        self.media.as_ref().and_then(|m| m.track_index())
    }

    pub fn art_key(&self) -> Option<&str> {
        self.media.as_ref().map(|m| m.art_key.as_str())
    }

    pub fn title(&self) -> &str {
        self.media.as_ref().map(|m| m.title.as_str()).unwrap_or("")
    }

    pub fn subtitle(&self) -> &str {
        self.media.as_ref().map(|m| m.subtitle()).unwrap_or("")
    }
}

#[test]
fn playback_progress_is_monotone_across_the_old_32_bit_wraps() {
    let mut snapshot = Snapshot::default();
    assert_eq!(snapshot.progress_1024(), 0);
    snapshot.total = 283 * 44_100;
    let mut previous = 0;
    for seconds in 0..=285 {
        snapshot.pos = seconds * 44_100;
        let fraction = snapshot.progress_1024();
        assert!(fraction >= previous);
        assert_eq!(fraction, (seconds.min(283) * 1024 / 283) as i32);
        previous = fraction;
    }
    snapshot.pos = u32::MAX;
    snapshot.total = u32::MAX;
    assert_eq!(snapshot.progress_1024(), 1024);
    snapshot.total = 0;
    assert_eq!(snapshot.progress_1024(), 0);
}

#[test]
fn peak_history_skips_unknown_segments_and_resets_on_media_change() {
    let src = Peaks::new();
    src.record(0, 0, 255);
    src.record(100, 100, 255);
    src.record(0, 100, 81);
    src.record(0, 100, 10);
    src.record(u32::MAX - 1, u32::MAX, 211);
    let state = SharedState::new();
    state.peaks.publish(&src);
    assert_eq!(state.peaks.at(0), 81);
    assert_eq!(state.peaks.at(BINS - 1), 211);
    assert!((1..BINS - 1).all(|i| state.peaks.at(i) == 0));
    state.set_media(None);
    assert!((0..BINS).all(|i| state.peaks.at(i) == 0));
}
