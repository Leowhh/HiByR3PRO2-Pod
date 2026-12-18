//! 充电上限：把「充到阈值就停」落成一个可验证的 sysfs 写操作。
//!
//! r145 初版误把 `charge_control_limit=0` 当成停充；实测（debugfs regmap
//! 对照）它只把 MP2731 的充电电流 ICC 压到驱动下限 320 mA（REG05h=0x80），
//! REG04h 的 CHG_CONFIG 仍是 01（充电使能），所以电池仍以 320 mA 充电，
//! 同时输入限流被压到 100 mA（REG00h=0x00），功能不生效。
//!
//! 真正能停充的是 `step_charging_enabled=0`：驱动把它翻译成 REG04h 的
//! CHG_CONFIG=00（充电关闭）；实测写 0 后 REG04h 0x17→0x07、充电芯片状态
//! Not charging、电池状态 Discharging，写回 1 后恢复 0x17 与正常充电电流。
//! 因此上限停充走 `ENABLE`，`charge_control_limit` 只用于把旧版本遗留的
//! 0 恢复成正常 3 A，避免恢复充电后仍被压在 320 mA/100 mA。
use super::power::{Limiter, TEMP_CUT};

/// 真正的充电使能节点（驱动内部映射到 REG04h CHG_CONFIG 位段）。
pub const ENABLE: &str = "/sys/class/power_supply/mp2731-charger/step_charging_enabled";
/// 充电电流上限节点。只用来清理旧版本遗留的 0；不要再拿它当停充开关。
pub const LIMIT: &str = "/sys/class/power_supply/mp2731-charger/charge_control_limit";
/// 解除限流写回的值。启动时若能读到非零基线就用读数；读不到才用它，
/// 它是本机驱动实测的默认上限。
pub const RELEASE_UA: i64 = 3_000_000;
/// 设置页的三档。索引与 `percent` 一一对应，持久化只存索引。
pub const CHOICES: &[&str] = &["关闭", "80%", "90%"];

/// 设置项索引转百分比，0 表示关闭。越界一律按关闭处理，不猜。
pub fn percent(index: i32) -> u8 {
    match index {
        1 => 80,
        2 => 90,
        _ => 0,
    }
}

/// 一轮采样。`capacity` 用 -1、`temp_c` 用 `i32::MIN` 表示节点缺失，
/// 与 `power::Inputs` 保持同一约定。
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub plugged: bool,
    pub capacity: i32,
    pub temp_c: i32,
}

/// 决策。`Some(true)` 需要限流，`Some(false)` 需要解除，`None` 表示当前
/// 生效状态已经是想要的，不必再写盘。
pub fn decide(s: Sample, lim: &mut Limiter, applied: Option<bool>) -> Option<bool> {
    let want = if s.plugged {
        lim.tick(s.capacity, s.temp_c)
    } else {
        // 拔线即释放：下一次插上重新按阈值判断。
        lim.release();
        false
    };
    (applied != Some(want)).then_some(want)
}

pub fn read() -> Option<i64> {
    std::fs::read_to_string(LIMIT).ok()?.trim().parse().ok()
}

fn read_value(path: &str) -> Option<i64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// 节点读回的实际限充状态：`step_charging_enabled=0` 才是充电关闭。
pub fn limited_now() -> Option<bool> {
    read_value(ENABLE).map(|v| v == 0)
}

fn write_verified(path: &str, target: i64) -> Result<(), String> {
    std::fs::write(path, format!("{target}\n")).map_err(|e| format!("{path}: {e}"))?;
    match read_value(path) {
        Some(v) if v == target => Ok(()),
        Some(v) => Err(format!("{path} 写入 {target} 读回 {v}")),
        None => Err(format!("{path} 写入 {target} 后不可读")),
    }
}

/// 解除限流要写回的值。节点为 0（上次退出时没释放）或读不到时用默认值。
pub fn release_value(current: Option<i64>) -> i64 {
    match current {
        Some(v) if v > 0 => v,
        _ => RELEASE_UA,
    }
}

/// 真正写节点并读回核对。返回 Err 时调用方保留“上次生效状态”，下一轮重试。
/// 停充与恢复都以 `ENABLE` 为准；`LIMIT` 只在发现旧版本遗留 0 或需要改写时
/// 同步恢复，避免只改使能后充电电流仍被压在最低档。
pub fn set(limit: bool, release_ua: i64) -> Result<(), String> {
    let release = release_ua.max(1);
    if limit {
        write_verified(ENABLE, 0)?;
        // 旧版本把 0 写进 charge_control_limit；停充后顺手恢复到基线，
        // 下次解除限流时不用再多一步，也避免遗留低电流状态。
        return match read() {
            Some(v) if v == release => Ok(()),
            _ => match write_verified(LIMIT, release) {
                Ok(()) => Ok(()),
                Err(e) => Err(format!("已停充，但恢复充电电流上限失败: {e}")),
            },
        };
    }
    let ccl_err = if read() == Some(release) {
        None
    } else {
        write_verified(LIMIT, release).err()
    };
    let enable_err = write_verified(ENABLE, 1).err();
    match (ccl_err, enable_err) {
        (_, Some(e)) => Err(format!("恢复充电失败: {e}")),
        (Some(e), None) => Err(format!("已恢复充电，但充电电流上限恢复失败: {e}")),
        (None, None) => Ok(()),
    }
}

/// 一条可读的事件说明。阈值、板温与实测结果放在一行，便于事后对读。
pub fn line(pct: u8, s: Sample, limited: bool) -> String {
    let head = if pct == 0 {
        "上限关闭".to_string()
    } else {
        format!("{pct}%")
    };
    let cap = if s.capacity < 0 {
        "电量未知".to_string()
    } else {
        format!("电量 {}%", s.capacity)
    };
    let temp = if s.temp_c == i32::MIN {
        "温度未知".to_string()
    } else {
        format!("板温 {:.1} ℃", s.temp_c as f32 / 10.)
    };
    let why = if pct == 0 {
        "未设上限"
    } else if limited && s.temp_c != i32::MIN && s.temp_c >= TEMP_CUT {
        "温度到点"
    } else if limited {
        "到阈值"
    } else if s.plugged {
        "低于释放点"
    } else {
        "已拔线"
    };
    format!("{head} · {cap} · {temp} · {why}")
}

/// 设置页与电池页共用的一句话。关闭时不提阈值，免得看成“正在限充”。
pub fn brief(pct: u8, limited: bool) -> String {
    match (pct, limited) {
        (0, _) => "关闭".into(),
        (p, true) => format!("已限充 {p}%"),
        (p, false) => format!("上限 {p}% · 未到"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(plugged: bool, capacity: i32, temp_c: i32) -> Sample {
        Sample {
            plugged,
            capacity,
            temp_c,
        }
    }

    #[test]
    fn off_never_arms_and_release_is_a_no_op() {
        let mut lim = Limiter::new(percent(0));
        assert_eq!(decide(sample(true, 100, i32::MIN), &mut lim, Some(false)), None);
        // 关闭时如果上次进程留下了限流，仍要解除。
        assert_eq!(decide(sample(true, 100, i32::MIN), &mut lim, Some(true)), Some(false));
    }

    #[test]
    fn arms_at_threshold_and_releases_after_hysteresis() {
        let mut lim = Limiter::new(percent(1));
        assert_eq!(decide(sample(true, 79, i32::MIN), &mut lim, None), Some(false));
        assert_eq!(decide(sample(true, 80, i32::MIN), &mut lim, Some(false)), Some(true));
        // 回差内不来回写盘。
        assert_eq!(decide(sample(true, 78, i32::MIN), &mut lim, Some(true)), None);
        assert_eq!(decide(sample(true, 77, i32::MIN), &mut lim, Some(true)), Some(false));
    }

    #[test]
    fn unplug_releases_even_when_over_threshold() {
        let mut lim = Limiter::new(percent(1));
        assert_eq!(decide(sample(true, 90, i32::MIN), &mut lim, Some(false)), Some(true));
        assert_eq!(decide(sample(false, 90, i32::MIN), &mut lim, Some(true)), Some(false));
        // 重新插上时容量仍在阈值上，立即再限。
        assert_eq!(decide(sample(true, 90, i32::MIN), &mut lim, Some(false)), Some(true));
    }

    #[test]
    fn hot_charger_limits_below_threshold() {
        let mut lim = Limiter::new(percent(1));
        // 电量没到阈值，但板温到点也要停：88% 先在高温下限流。
        assert_eq!(decide(sample(true, 88, TEMP_CUT), &mut lim, Some(false)), Some(true));
        // 降温后仍高于释放点（77%）就继续限流。
        assert_eq!(decide(sample(true, 88, 350), &mut lim, Some(true)), None);
        // 降回 30℃ 且电量已在释放点以下才恢复充电。
        assert_eq!(decide(sample(true, 74, 300), &mut lim, Some(true)), Some(false));
    }

    #[test]
    fn missing_readings_release_instead_of_holding_the_limit() {
        let mut lim = Limiter::new(percent(1));
        // 电量读不到时按“可以充电”处理：宁可充，也不因为读数缺失一直断充。
        assert_eq!(decide(sample(true, -1, i32::MIN), &mut lim, Some(true)), Some(false));
        assert_eq!(decide(sample(true, -1, i32::MIN), &mut lim, None), Some(false));
    }

    #[test]
    fn release_value_ignores_stale_zero() {
        assert_eq!(release_value(Some(0)), RELEASE_UA);
        assert_eq!(release_value(None), RELEASE_UA);
        assert_eq!(release_value(Some(2_500_000)), 2_500_000);
    }

    #[test]
    fn choice_index_maps_to_percent_and_back() {
        assert_eq!(percent(0), 0);
        assert_eq!(percent(1), 80);
        assert_eq!(percent(2), 90);
        assert_eq!(percent(7), 0);
        assert_eq!(CHOICES[1], "80%");
        assert_eq!(brief(80, true), "已限充 80%");
        assert_eq!(brief(80, false), "上限 80% · 未到");
        assert_eq!(brief(0, false), "关闭");
    }

    #[test]
    fn event_line_reads_like_a_sentence() {
        assert_eq!(
            line(80, sample(true, 80, 253), true),
            "80% · 电量 80% · 板温 25.3 ℃ · 到阈值"
        );
        assert_eq!(
            line(80, sample(true, 30, TEMP_CUT), true),
            "80% · 电量 30% · 板温 45.0 ℃ · 温度到点"
        );
        assert_eq!(
            line(80, sample(false, -1, i32::MIN), false),
            "80% · 电量未知 · 温度未知 · 已拔线"
        );
        // 关闭时不能把 0% 当成阈值写在日志里。
        assert_eq!(
            line(0, sample(true, 100, 180), false),
            "上限关闭 · 电量 100% · 板温 18.0 ℃ · 未设上限"
        );
    }
}
