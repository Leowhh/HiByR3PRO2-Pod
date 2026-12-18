//! 外部心跳：UI 主循环定期写一个心跳文件，进程外的守护脚本只看这个文件就能
//! 判断界面是否还活着。
//!
//! 挂死的进程没有能力自救，所以这里刻意不做“进程内重启自己”：本模块只负责
//! 发心跳、判断心跳是否过期，以及在正常退出时把心跳删掉。真正的重启由
//! `r3dev/player-supervisor.sh` 完成，它不动 ADB，也不重启系统。

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// 正常退出时与工作线程的心跳写入串行化：Guard 先关闸再删文件，
/// 已排队的 Beat 即使在 Guard 之后被工作线程取出也不能把心跳写回来。
static BEAT_LOCK: Mutex<()> = Mutex::new(());
static BEAT_CLOSED: AtomicBool = AtomicBool::new(false);

/// 心跳文件。与 ui.conf、events.log 同在 /usr/data/r3dev 下。
pub const BEAT: &str = "/usr/data/r3dev/heartbeat";
/// 主循环的发心跳间隔。写盘在系统工作线程上做，不占界面线程。
pub const INTERVAL_S: u64 = 2;
/// 停跳上限。守护脚本用同一个数：心跳超过它没更新就当界面卡死。
pub const LIMIT_S: u64 = 20;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Beat {
    pub pid: i32,
    /// 自增序号，用来区分“同一个进程还在跳”和“重启后重新开始”。
    pub seq: u32,
    /// 取自 `/proc/uptime` 的整秒。墙钟会被校时改写，判定只能用它。
    pub uptime_s: u64,
    /// 界面当前状态，出问题时用来定位卡在哪。
    pub state: String,
}

pub fn encode(b: &Beat) -> String {
    format!(
        "pid={}\nseq={}\nuptime={}\nstate={}\n",
        b.pid, b.seq, b.uptime_s, b.state
    )
}

/// 缺任何一项机器字段都当作没有心跳，不去猜。
pub fn decode(text: &str) -> Option<Beat> {
    let mut beat = Beat::default();
    let mut seen = 0u8;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key.trim() {
            "pid" => { beat.pid = value.trim().parse().ok()?; seen |= 1; }
            "seq" => { beat.seq = value.trim().parse().ok()?; seen |= 2; }
            "uptime" => { beat.uptime_s = value.trim().parse().ok()?; seen |= 4; }
            "state" => beat.state = value.trim().to_string(),
            _ => {}
        }
    }
    (seen == 7).then_some(beat)
}

/// 心跳是否已经停了 `limit_s` 秒以上。两个时间都来自 `/proc/uptime`，
/// 校时和时区变化都不影响；时钟回退按 0 处理，不会误判成卡死。
pub fn stale(now_s: u64, beat_s: u64, limit_s: u64) -> bool {
    now_s.saturating_sub(beat_s) >= limit_s
}

/// 从 `/proc/uptime` 的整行取整秒。
pub fn uptime_s(text: &str) -> Option<u64> {
    text.split_whitespace().next()?.split('.').next()?.parse().ok()
}

fn write_raw(path: &str, beat: &Beat) -> std::io::Result<()> {
    let tmp = format!("{path}.tmp");
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(encode(beat).as_bytes())?;
    }
    std::fs::rename(&tmp, path)
}

/// 先写临时文件再改名：守护脚本永远读不到写了一半的心跳。
pub fn write(path: &str, beat: &Beat) -> std::io::Result<()> {
    if path != BEAT {
        return write_raw(path, beat);
    }
    let _guard = BEAT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if BEAT_CLOSED.load(Ordering::Acquire) {
        return Ok(());
    }
    write_raw(path, beat)
}

pub fn read(path: &str) -> Option<Beat> {
    decode(&std::fs::read_to_string(path).ok()?)
}

/// 正常退出时删掉心跳。下次启动还能读到它，就说明上一次没走干净
/// （被 kill、panic 或卡死），这就是启动健康检查的依据。
pub struct Guard {
    path: String,
}

impl Guard {
    pub fn new(path: &str) -> Self {
        if path == BEAT {
            let _guard = BEAT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            BEAT_CLOSED.store(false, Ordering::Release);
        }
        Self { path: path.to_string() }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.path == BEAT {
            let _guard = BEAT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            BEAT_CLOSED.store(true, Ordering::Release);
        }
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(format!("{}.tmp", self.path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> String {
        std::env::temp_dir()
            .join(format!("r3-beat-{}-{name}", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn a_beat_survives_the_round_trip_and_needs_every_machine_field() {
        let beat = Beat { pid: 997, seq: 42, uptime_s: 1_234, state: "Library+play".into() };
        assert_eq!(decode(&encode(&beat)), Some(beat));
        // 少了 seq 或 uptime 就当没有心跳，不能靠默认值猜。
        assert_eq!(decode("pid=1\nuptime=5\nstate=x\n"), None);
        assert_eq!(decode("pid=1\nseq=2\nstate=x\n"), None);
        assert_eq!(decode("nonsense\n"), None);
        // 空状态是合法的。
        let idle = Beat { pid: 1, seq: 0, uptime_s: 0, state: String::new() };
        assert_eq!(decode(&encode(&idle)), Some(idle));
    }

    #[test]
    fn staleness_uses_the_boot_clock_and_never_goes_negative() {
        assert!(!stale(100, 95, LIMIT_S));
        assert!(!stale(100, 100 - LIMIT_S + 1, LIMIT_S));
        assert!(stale(100, 100 - LIMIT_S, LIMIT_S));
        assert!(stale(100, 20, LIMIT_S));
        // 时钟回退（拿到比心跳更小的 now）不能被当成卡死。
        assert!(!stale(10, 9_000, LIMIT_S));
    }

    #[test]
    fn uptime_is_read_as_whole_seconds() {
        assert_eq!(uptime_s("1234.56 789.01\n"), Some(1_234));
        assert_eq!(uptime_s("0.00 0.00"), Some(0));
        assert_eq!(uptime_s(""), None);
        assert_eq!(uptime_s("bad"), None);
    }

    #[test]
    fn writing_is_atomic_and_a_clean_exit_removes_the_beat() {
        let path = temp("write");
        let _ = std::fs::remove_file(&path);
        let beat = Beat { pid: 7, seq: 1, uptime_s: 55, state: "Home".into() };
        write(&path, &beat).unwrap();
        assert_eq!(read(&path), Some(beat));
        // 临时文件不能留下，否则守护脚本会读到两个候选。
        assert!(!std::path::Path::new(&format!("{path}.tmp")).exists());
        {
            let _guard = Guard::new(&path);
        }
        assert_eq!(read(&path), None);
    }
}
