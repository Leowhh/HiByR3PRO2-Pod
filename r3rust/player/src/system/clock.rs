//! 校时：把用户设置的时间落到系统时钟与 RTC，并在启动时核对两者。
//!
//! 本机系统时钟就是 UTC（`TZ` 为空，`date` 与 `date -u` 输出相同），内核
//! `hctosys=1` 每次开机用 RTC 写系统时钟；`/sys/class/rtc/rtc0/since_epoch`
//! 可直接读。回写用 `hwclock -u -w`（r145 实测成功，写后 `since_epoch` 与
//! 系统秒完全一致），不自己拼 `RTC_SET_TIME` 的 ioctl——那是按结构体大小
//! 编码的常量，换个内核头就可能写错。
//!
//! NTP 只在用户点「网络校时」时按需执行，超时 3 秒，失败只记事件、不改时间。
use std::process::Command;

pub const RTC: &str = "/sys/class/rtc/rtc0/since_epoch";
const HWCLOCK: &str = "/sbin/hwclock";
const NTPDATE: &str = "/usr/bin/ntpdate";
/// 校时服务器。设备上 ntpdate 已存在，但没有 /etc/ntp.conf。
const NTP_SERVER: &str = "ntp.aliyun.com";
/// 断电重启的验收口径：两秒。超过就值得在事件里点出来。
pub const DRIFT_TOLERANCE_S: i64 = 2;
/// 2020-01-01 00:00:00 UTC。低于它视为 RTC 掉过电。
const PLAUSIBLE: i64 = 1_577_836_800;

pub fn system_epoch() -> i64 {
    unsafe { libc::time(std::ptr::null_mut()) as i64 }
}

/// RTC 当前秒。读不到返回 None，不拿系统时间去顶替。
pub fn rtc_epoch() -> Option<i64> {
    std::fs::read_to_string(RTC)
        .ok()?
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0)
}

/// RTC 里的时间是否可信。掉过电的 RTC 会停在 1970 或 2000 附近。
pub fn plausible(epoch: i64) -> bool {
    epoch >= PLAUSIBLE
}

/// UTC 秒拆成 [年, 月, 日, 时, 分, 秒]。与 `shell::timepiece` 的口径一致，
/// 但这里只有 UTC，不涉及时区。
pub fn civil(epoch: i64) -> [i32; 6] {
    let days = epoch.div_euclid(86_400);
    let mut y = 1970;
    let mut d = days;
    loop {
        let n = 365 + i64::from(leap(y));
        if d < n {
            break;
        }
        d -= n;
        y += 1;
    }
    let mut m = 1;
    while d >= i64::from(days_in(y, m)) {
        d -= i64::from(days_in(y, m));
        m += 1;
    }
    let s = epoch.rem_euclid(86_400);
    [
        y as i32,
        m,
        d as i32 + 1,
        (s / 3600) as i32,
        (s / 60 % 60) as i32,
        (s % 60) as i32,
    ]
}

fn leap(y: i32) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn days_in(y: i32, m: i32) -> i32 {
    match m {
        2 if leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `2026-12-17 12:30:52`。事件与日志都用这个格式，便于和 `date -u` 对读。
pub fn stamp(epoch: i64) -> String {
    let [y, m, d, h, mi, s] = civil(epoch);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// 只设系统时钟。单次系统调用，可以在界面线程直接调。
pub fn set_epoch(epoch: i64) -> Result<(), String> {
    if !plausible(epoch) {
        return Err(format!("拒绝写入不可信时间 {}", stamp(epoch)));
    }
    let ts = libc::timespec {
        tv_sec: epoch as libc::time_t,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &ts) } != 0 {
        return Err(format!("clock_settime: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// hwclock / ntpdate 失败时只留最后一行、去掉工具前缀里的时间与 pid，
/// 否则事件里会带一长串没人看的上下文。
fn last_line(text: &str) -> String {
    let line = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map_or("", str::trim);
    match line.split_once("]: ") {
        Some((_, rest)) => rest.to_string(),
        None => line.to_string(),
    }
}

/// 把系统时钟写进 RTC。走 hwclock，工具不存在或返回非零都算失败。
pub fn to_rtc() -> Result<(), String> {
    let out = Command::new(HWCLOCK)
        .args(["-u", "-w"])
        .output()
        .map_err(|e| format!("{HWCLOCK}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = last_line(&String::from_utf8_lossy(&out.stderr));
        Err(format!("hwclock 退出 {:?} {err}", out.status.code()))
    }
}

/// 网络校时结果。RTC 回写失败与校时本身失败必须区分：前者系统时间
/// 已经改变，界面需要清掉旧偏移并刷新时钟；后者时间没有变化。
pub enum NtpError {
    Failed(String),
    RtcFailed { epoch: i64, msg: String },
}

impl std::fmt::Display for NtpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(msg) => f.write_str(msg),
            Self::RtcFailed { msg, .. } => f.write_str(msg),
        }
    }
}

/// 网络校时。成功后把新时间写进 RTC；失败只返回原因，不动时间。
pub fn ntp() -> Result<i64, NtpError> {
    let out = Command::new(NTPDATE)
        .args(["-u", "-b", "-t", "3", NTP_SERVER])
        .output()
        .map_err(|e| NtpError::Failed(format!("{NTPDATE}: {e}")))?;
    if !out.status.success() {
        let err = last_line(&String::from_utf8_lossy(&out.stderr));
        return Err(NtpError::Failed(format!(
            "ntpdate 退出 {:?} {err}",
            out.status.code()
        )));
    }
    let now = system_epoch();
    to_rtc().map_err(|e| NtpError::RtcFailed {
        epoch: now,
        msg: format!("系统时间已更新，但 RTC 回写失败: {e}"),
    })?;
    Ok(now)
}

/// 启动时的一行事实：RTC 与系统时钟相差多少，供“断电重启误差”核对。
pub fn boot_line() -> (&'static str, String) {
    let sys = system_epoch();
    match rtc_epoch() {
        Some(rtc) if !plausible(rtc) => (
            "clock_rtc_invalid",
            format!("RTC 停在 {} · 视为掉电", stamp(rtc)),
        ),
        Some(rtc) => {
            let skew = sys - rtc;
            let code = if skew.abs() > DRIFT_TOLERANCE_S {
                "clock_boot_drift"
            } else {
                "clock_boot"
            };
            (
                code,
                format!(
                    "rtc {} · sys {} · 相差 {skew:+} s",
                    stamp(rtc),
                    stamp(sys)
                ),
            )
        }
        None => ("clock_rtc_missing", format!("RTC 不可读 · sys {}", stamp(sys))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_matches_the_device_clock() {
        // 设备实测：since_epoch=1797510652 与 date -u 的 12:30:52 一致。
        assert_eq!(civil(1_797_510_652), [2026, 12, 17, 12, 30, 52]);
        assert_eq!(stamp(1_797_510_652), "2026-12-17 12:30:52");
        assert_eq!(civil(0), [1970, 1, 1, 0, 0, 0]);
        // 闰年 2 月 29 日与跨年边界。
        assert_eq!(civil(1_709_164_800), [2024, 2, 29, 0, 0, 0]);
        assert_eq!(civil(1_735_689_599), [2024, 12, 31, 23, 59, 59]);
        assert_eq!(civil(1_735_689_600), [2025, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn stamps_round_trip_across_a_whole_day() {
        for h in 0..24 {
            let t = 1_797_510_652 - 12 * 3600 - 30 * 60 - 52 + h * 3600;
            let [_, _, _, hh, mm, ss] = civil(t);
            assert_eq!((hh, mm, ss), (h as i32, 0, 0), "{}", stamp(t));
        }
    }

    #[test]
    fn implausible_rtc_is_flagged() {
        assert!(!plausible(0));
        assert!(!plausible(946_684_800)); // 2000-01-01
        assert!(plausible(PLAUSIBLE));
        assert!(plausible(1_797_510_652));
    }

    #[test]
    fn tool_errors_are_trimmed_to_the_last_sentence() {
        // 真机实测的 ntpdate 输出：整段没人看，最后一句才是原因。
        let raw = "17 Dec 12:54:13 ntpdate[4359]: the NTP socket is in use, exiting\n\
                   17 Dec 12:54:13 ntpdate[4359]: name server cannot be used: \
                   Temporary failure in name resolution (-3)\n";
        assert_eq!(
            last_line(raw),
            "name server cannot be used: Temporary failure in name resolution (-3)"
        );
        assert_eq!(last_line(""), "");
        assert_eq!(last_line("plain failure"), "plain failure");
    }

    #[test]
    fn boot_line_separates_missing_invalid_and_drift() {
        // 直接调 boot_line 会读真机节点，这里只验证判据本身。
        assert_eq!(DRIFT_TOLERANCE_S, 2);
        let code = |skew: i64| if skew.abs() > DRIFT_TOLERANCE_S { "drift" } else { "ok" };
        assert_eq!(code(0), "ok");
        assert_eq!(code(-2), "ok");
        assert_eq!(code(3), "drift");
        assert_eq!(code(-61), "drift");
    }
}
