//! 单一系统事件流：挂载、电源、看门狗与校时都往这里写，UI 只读最近的记录。
//!
//! 生产者是各自的后台线程，读者是 UI 与 `events.log`。这里是纯内存结构，
//! 落在哪一行由调用方决定，便于宿主测试。
use std::collections::VecDeque;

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
        match e.count {
            1 => format!("{} {} {} {}", e.at, e.kind.tag(), e.code, e.detail),
            n => format!("{} {} {} x{} {}", e.at, e.kind.tag(), e.code, n, e.detail),
        }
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
}
