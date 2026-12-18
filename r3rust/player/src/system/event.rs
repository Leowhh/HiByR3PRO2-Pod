//! 单一系统事件流：挂载、电源、看门狗与校时都往这里写，UI 只读最近的记录。
//!
//! 生产者是各自的后台线程，读者是 UI 与 `events.log`。`Log` 是纯内存结构，
//! 便于宿主测试；`Sink` 把它包成跨线程共享并追加落盘的那一份。
use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

/// 落盘路径。与 ui.conf、preferences-v1.txt 同在 /usr/data/r3dev 下。
pub const LOG: &str = "/usr/data/r3dev/events.log";
/// 内存里保留的条数。UI 只显示最近的几条，旧记录留在日志文件里。
const CAP: usize = 256;
/// 同一条事件在窗口内合并成一行。挂载与电源每 2 秒采样一次，
/// 不合并会把整屏刷成同一句话。
const MERGE_MS: u64 = 3_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Mount,
    Power,
    Watchdog,
    Clock,
}

impl Kind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Mount => "mount",
            Self::Power => "power",
            Self::Watchdog => "watchdog",
            Self::Clock => "clock",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Event {
    /// 单调时钟毫秒。写入日志时由调用方换算成墙钟。
    pub at: u64,
    pub kind: Kind,
    /// 稳定的机器码。UI 与日志按它分类，措辞变化不影响判定。
    pub code: &'static str,
    pub detail: String,
    /// 合并窗口内出现的次数，首次为 1。
    pub count: u32,
}

#[derive(Default)]
pub struct Log {
    ring: VecDeque<Event>,
    dropped: u32,
}

impl Log {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.ring.len()
    }

    /// 是否因为超出容量丢了记录。丢过就说明有人没看日志。
    pub fn dropped(&self) -> u32 {
        self.dropped
    }

    pub fn push(
        &mut self,
        at: u64,
        kind: Kind,
        code: &'static str,
        detail: impl Into<String>,
    ) -> &Event {
        let detail = detail.into();
        // 只合并紧邻的一条：中间夹了别的事件就说明是新的一段。
        let merge = self.ring.back().is_some_and(|last| {
            last.kind == kind && last.code == code && at.saturating_sub(last.at) <= MERGE_MS
        });
        if merge {
            let last = self.ring.back_mut().unwrap();
            last.at = at;
            last.detail = detail;
            last.count = last.count.saturating_add(1);
        } else {
            if self.ring.len() >= CAP {
                self.ring.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.ring.push_back(Event {
                at,
                kind,
                code,
                detail,
                count: 1,
            });
        }
        self.ring.back().unwrap()
    }

    /// 从新到旧。`kind` 为 None 时不过滤。
    pub fn recent(&self, kind: Option<Kind>) -> impl Iterator<Item = &Event> {
        self.ring
            .iter()
            .rev()
            .filter(move |e| kind.is_none_or(|k| e.kind == k))
    }

    pub fn latest(&self, kind: Option<Kind>) -> Option<&Event> {
        self.recent(kind).next()
    }

    /// 一行一条，字段顺序固定，便于 grep 与人工对读。
    pub fn line(e: &Event) -> String {
        let head = match e.count {
            1 => format!("{} {} {}", e.at, e.kind.tag(), e.code),
            n => format!("{} {} {} x{}", e.at, e.kind.tag(), e.code, n),
        };
        // 有些事件只有类别没有细节，不要留一个空字段。
        if e.detail.is_empty() { head } else { format!("{head} {}", e.detail) }
    }
}

/// 进程级事件流：生产者来自各个后台线程，读者是 UI 与日志文件。
///
/// 生产者只在状态发生变化时上报，所以这里不需要额外限流；合并窗口只用来
/// 抵挡“同一状态被短时间重复上报”，例如挂载失败后每 600 毫秒重试一次。
/// 合并进来的重复只更新内存里的次数，不再写盘，避免卡在故障状态时把日志
/// 无限拉长；`events.log` 记的是“什么时候开始出现什么故障”。
pub struct Sink {
    log: Mutex<Log>,
    file: Mutex<Option<std::fs::File>>,
    /// 落盘时间换算：单调毫秒 + 偏移 = 墙钟毫秒。校时/NTP 改系统时钟后
    /// 必须重新同步，否则后续事件仍按旧墙钟落盘。
    offset_ms: Mutex<i64>,
    /// 新记录计数。UI 用它判断有没有该提示的事件，合并进来的重复不加。
    fresh: std::sync::atomic::AtomicU32,
}

impl Sink {
    /// 只在内存里记录，宿主预览与单测使用。
    pub fn memory() -> Self {
        Self {
            log: Mutex::new(Log::new()),
            file: Mutex::new(None),
            offset_ms: Mutex::new(0),
            fresh: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// 追加写入 `path`。`mono_ms` 与 `wall_ms` 取自同一时刻，用来把事件的
    /// 单调时间换成日志里可读的墙钟。打不开就退化成只记内存。
    pub fn open(path: &str, mono_ms: u64, wall_ms: u64) -> Self {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok();
        Self {
            log: Mutex::new(Log::new()),
            file: Mutex::new(file),
            offset_ms: Mutex::new(wall_ms as i64 - mono_ms as i64),
            fresh: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// 系统时钟被手动设置或 NTP 同步后，用同一时刻的单调/墙钟重算偏移。
    pub fn resync(&self, mono_ms: u64, wall_ms: u64) {
        let mut offset = self.offset_ms.lock().unwrap_or_else(|e| e.into_inner());
        *offset = wall_ms as i64 - mono_ms as i64;
    }

    /// 记录一条事件。返回 true 表示这是新的一条，false 表示合并进了上一条。
    pub fn report(&self, at: u64, kind: Kind, code: &'static str, detail: impl Into<String>) -> bool {
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        let mut ev = log.push(at, kind, code, detail).clone();
        // 合并会累加 count；新记录（含环形缓冲已满时挤掉最旧一条的情况）
        // count 恒为 1。不能用 len 前后比较：满环时 len 不变，会误判成合并
        // 而停止写盘和通知 UI。
        let fresh = ev.count == 1;
        drop(log);
        if !fresh {
            return false;
        }
        self.fresh.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(file) = file.as_mut() {
            let offset = *self.offset_ms.lock().unwrap_or_else(|e| e.into_inner());
            ev.at = (ev.at as i64 + offset).max(0) as u64;
            // 写盘失败只是少一条诊断，不能反过来打断生产者。
            let _ = writeln!(file, "{}", Log::line(&ev));
        }
        true
    }

    /// 到目前为止新建过多少条记录。
    pub fn fresh(&self) -> u32 {
        self.fresh.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn latest(&self, kind: Option<Kind>) -> Option<Event> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).latest(kind).cloned()
    }

    /// 返回 `seen` 之后新增的记录，从新到旧。UI 不能只看 `latest`：
    /// 两次轮询之间先产生故障、后产生安静事件时，故障提示会被吞掉。
    pub fn events_since(&self, seen: u32) -> Vec<Event> {
        let fresh = self.fresh();
        let delta = fresh.wrapping_sub(seen) as usize;
        if delta == 0 {
            return Vec::new();
        }
        let log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.recent(None).take(delta).cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn dropped(&self) -> u32 {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).dropped()
    }
}

static SINK: OnceLock<Sink> = OnceLock::new();

/// 初始化进程级事件流。重复调用保留第一次的实例。
pub fn init(path: &str, mono_ms: u64, wall_ms: u64) {
    let _ = SINK.set(Sink::open(path, mono_ms, wall_ms));
}

pub fn sink() -> Option<&'static Sink> {
    SINK.get()
}

/// 生产者用的便捷入口。未初始化时静默丢弃，调用方不必各自判空。
pub fn report(at: u64, kind: Kind, code: &'static str, detail: impl Into<String>) -> bool {
    match SINK.get() {
        Some(sink) => sink.report(at, kind, code, detail),
        None => false,
    }
}

/// 系统时钟变化后重算墙钟偏移，供后续事件落盘使用。
pub fn resync(mono_ms: u64, wall_ms: u64) {
    if let Some(sink) = SINK.get() {
        sink.resync(mono_ms, wall_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_merge_but_a_gap_or_other_kind_starts_a_new_line() {
        let mut log = Log::new();
        log.push(1_000, Kind::Mount, "mount_ro", "sd_0 只读");
        // 窗口含边界：正好 3 秒仍合并。
        log.push(4_000, Kind::Mount, "mount_ro", "sd_0 只读");
        assert_eq!((log.len(), log.latest(None).unwrap().count), (1, 2));
        // 超窗即新开一条。
        log.push(7_001, Kind::Mount, "mount_ro", "sd_0 只读");
        assert_eq!((log.len(), log.latest(None).unwrap().count), (2, 1));
        log.push(7_500, Kind::Mount, "mount_ro", "sd_0 只读");
        assert_eq!(log.latest(None).unwrap().count, 2);
        // 中间夹了别的类别，即使码相同也不合并。
        log.push(8_000, Kind::Power, "power_limited", "");
        log.push(8_100, Kind::Mount, "mount_ro", "sd_0 只读");
        assert_eq!(log.len(), 4);
    }

    #[test]
    fn capacity_drops_the_oldest_and_counts_it() {
        let mut log = Log::new();
        // 间隔超过合并窗口，确保是一条一条挤出去，而不是被合并成一条。
        for i in 0..(CAP as u64 + 2) {
            log.push(i * 10_000, Kind::Watchdog, "beat_missed", i.to_string());
        }
        assert_eq!(log.len(), CAP);
        assert_eq!(log.dropped(), 2);
        assert_eq!(log.recent(None).next().unwrap().detail, (CAP as u64 + 1).to_string());
    }

    #[test]
    fn readers_see_newest_first_and_can_filter() {
        let mut log = Log::new();
        log.push(10, Kind::Mount, "mount_ok", "/data/mnt/sd_0");
        log.push(20, Kind::Clock, "rtc_written", "");
        log.push(30, Kind::Mount, "mount_ro", "保护");
        let mounts: Vec<_> = log.recent(Some(Kind::Mount)).map(|e| e.at).collect();
        assert_eq!(mounts, vec![30, 10]);
        assert_eq!(log.latest(Some(Kind::Clock)).unwrap().code, "rtc_written");
        assert!(log.latest(Some(Kind::Watchdog)).is_none());
    }

    #[test]
    fn line_format_is_stable() {
        let mut log = Log::new();
        let one = log.push(1_234, Kind::Mount, "mount_fail", "/dev/mmcblk0p1 vfat").clone();
        assert_eq!(Log::line(&one), "1234 mount mount_fail /dev/mmcblk0p1 vfat");
        log.push(1_300, Kind::Mount, "mount_fail", "/dev/mmcblk0p1 vfat");
        let two = log.latest(None).unwrap();
        assert_eq!(Log::line(two), "1300 mount mount_fail x2 /dev/mmcblk0p1 vfat");
    }

    #[test]
    fn events_since_keeps_fault_before_a_later_quiet_event() {
        let sink = Sink::memory();
        sink.report(1_000, Kind::Mount, "card_ro_kernel", "只读");
        sink.report(2_000, Kind::Clock, "clock_boot", "");
        let events = sink.events_since(0);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].code, "clock_boot");
        assert_eq!(events[1].code, "card_ro_kernel");
        assert!(sink.events_since(2).is_empty());
    }

    #[test]
    fn a_repeat_updates_the_count_without_growing_the_file() {
        let sink = Sink::memory();
        assert!(sink.report(1_000, Kind::Mount, "mount_fail", "sd_0"));
        assert_eq!(sink.fresh(), 1);
        assert!(!sink.report(2_000, Kind::Mount, "mount_fail", "sd_0"));
        // 合并进来的重复不能算新记录，否则 UI 会为同一个故障反复弹提示。
        assert_eq!(sink.fresh(), 1);
        assert_eq!(sink.len(), 1);
        assert_eq!(sink.latest(None).unwrap().count, 2);
        // 超窗后是一条新记录，读写端都应看到。
        assert!(sink.report(9_000, Kind::Mount, "mount_fail", "sd_0"));
        assert_eq!((sink.len(), sink.fresh()), (2, 2));
    }

    #[test]
    fn the_log_file_keeps_only_new_events_in_wall_clock() {
        let path = std::env::temp_dir().join(format!("r3-events-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let name = path.to_string_lossy().into_owned();
        // 单调 5 秒处对应墙钟 100000005000，落盘应写成墙钟毫秒。
        let sink = Sink::open(&name, 5_000, 100_000_005_000);
        sink.report(6_000, Kind::Mount, "card_ro_kernel", "TF 卡只读 · 内核");
        sink.report(7_000, Kind::Mount, "card_ro_kernel", "TF 卡只读 · 内核");
        sink.report(20_000, Kind::Clock, "rtc_written", "");
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert_eq!(lines[0], "100000006000 mount card_ro_kernel TF 卡只读 · 内核");
        assert_eq!(lines[1], "100000020000 clock rtc_written");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_full_ring_still_reports_and_notifies_new_events() {
        let sink = Sink::memory();
        for i in 0..CAP as u64 + 2 {
            sink.report(i * 10_000, Kind::Watchdog, "beat_missed", i.to_string());
        }
        assert_eq!(sink.len(), CAP);
        assert_eq!(sink.fresh(), (CAP + 2) as u32);
        assert!(sink.report((CAP as u64 + 3) * 10_000, Kind::Watchdog, "beat_missed", "last"));
        assert_eq!(sink.fresh(), (CAP + 3) as u32);
        assert!(sink.dropped() >= 3);
    }

    #[test]
    fn resync_moves_later_events_to_the_new_wall_clock() {
        let path = std::env::temp_dir().join(format!("r3-events-resync-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let name = path.to_string_lossy().into_owned();
        let sink = Sink::open(&name, 5_000, 100_000_005_000);
        // 墙钟从 100000005000 跳到 100360005000（+1 小时）。
        sink.resync(5_000, 100_360_005_000);
        sink.report(6_000, Kind::Clock, "clock_ntp", "ok");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().next(), Some("100360006000 clock clock_ntp ok"));
        let _ = std::fs::remove_file(&path);
    }
}
