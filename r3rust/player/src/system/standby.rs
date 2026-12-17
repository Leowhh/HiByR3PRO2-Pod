//! 浅待机与唤醒源矩阵（应用级）。
//!
//! 为什么不是内核 suspend：真机两次受控试验（2026-12-17）里写入
//! `/sys/power/state` 的 `freeze` 之后系统都没有回来——屏幕停在最后一帧，
//! 已注册的电源键与 RTC 闹钟都没能把人叫醒，只能长按电源重启；第二次还带上了
//! 完整静默、面板下电、闹钟兜底与待机标记，结果一致。这是内核/驱动层缺陷，
//! 修复它属于改内核，不在本版边界内，所以本模块不写 `/sys/power/state`。
//!
//! 应用级浅待机做三件能测的事：
//! 1. 唤醒源矩阵：这台机器上哪些设备真正具备唤醒能力，逐项读 sysfs 取证；
//! 2. 待机状态机：熄屏 + 无播放 + 无线输出关闭 + 空闲够久才进入，退出时记录
//!    是被什么叫醒的；
//! 3. 掉电基线：待机期间按固定间隔采样电压/电流/容量，8 小时掉电由实测折算，
//!    不拍脑袋给阈值。
//!
//! `/sys/class/wakeup` 在这个内核上不存在，唤醒能力只能从每个设备的
//! `power/wakeup` 读；缺失与 `disabled` 都算不能唤醒。

use std::fs;

/// `power/wakeup` 只有 enabled / disabled 两种文本；其他取值一律当未知。
pub fn parse_enabled(text: &str) -> Option<bool> {
    match text.trim() {
        "enabled" => Some(true),
        "disabled" => Some(false),
        _ => None,
    }
}

/// 逐个唤醒源的实测路径。顺序固定，矩阵与日志都按这个顺序读。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    PowerKey,
    Rtc,
    Touch,
    UsbInsert,
    AcPlug,
    UsbPower,
    FuelGauge,
    Charger,
    BatteryGauge,
    Wifi,
    Otg,
    Console,
}

impl Source {
    pub const ALL: [Source; 12] = [
        Source::PowerKey,
        Source::Rtc,
        Source::Touch,
        Source::UsbInsert,
        Source::AcPlug,
        Source::UsbPower,
        Source::FuelGauge,
        Source::Charger,
        Source::BatteryGauge,
        Source::Wifi,
        Source::Otg,
        Source::Console,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PowerKey => "power_key",
            Self::Rtc => "rtc",
            Self::Touch => "touch",
            Self::UsbInsert => "usb",
            Self::AcPlug => "ac",
            Self::UsbPower => "usb_power",
            Self::FuelGauge => "fuel_gauge",
            Self::Charger => "charger",
            Self::BatteryGauge => "battery",
            Self::Wifi => "wifi",
            Self::Otg => "otg",
            Self::Console => "console",
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::PowerKey => "/sys/devices/platform/md-gpio-keys/power/wakeup",
            Self::Rtc => "/sys/devices/platform/apb/10003000.rtc/power/wakeup",
            Self::Touch => "/sys/devices/i2c-1/1-0014/power/wakeup",
            Self::UsbInsert => {
                "/sys/devices/i2c-0/0-0022/power_supply/fusb302-typec-source-power/power/wakeup"
            }
            Self::AcPlug => {
                "/sys/devices/i2c-0/0-0034/axp2101-power-supply.0/power_supply/ac/power/wakeup"
            }
            Self::UsbPower => {
                "/sys/devices/i2c-0/0-0034/axp2101-power-supply.0/power_supply/usb/power/wakeup"
            }
            Self::FuelGauge => {
                "/sys/devices/i2c-0/0-0034/axp2101-power-supply.0/power_supply/axp_battery/power/wakeup"
            }
            Self::Charger => "/sys/devices/i2c-0/0-004b/power_supply/mp2731-charger/power/wakeup",
            Self::BatteryGauge => "/sys/devices/i2c-0/0-0062/power_supply/battery/power/wakeup",
            Self::Wifi => {
                "/sys/devices/platform/md_ingenic,mmc.0/mmc_host/mmc0/mmc0:0001/mmc0:0001:2/power/wakeup"
            }
            Self::Otg => "/sys/devices/platform/ahb2/13500000.otg_new/usb1/power/wakeup",
            Self::Console => "/sys/devices/platform/apb/10030000.serial/tty/ttyS0/power/wakeup",
        }
    }

    /// 从待机里把人叫醒的源。电源键必须可用，否则熄屏后用户按不动机器。
    pub fn required(self) -> bool {
        matches!(self, Self::PowerKey)
    }

    /// 预期保持关闭的源。打开会把调试串口或 host 口变成意外唤醒源。
    pub fn must_stay_disabled(self) -> bool {
        matches!(self, Self::Otg | Self::Console)
    }
}

/// 唤醒源矩阵。`None` 表示节点缺失或读不到，和 `disabled` 一样不能唤醒。
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Matrix {
    rows: Vec<(Source, Option<bool>)>,
}

impl Matrix {
    pub fn from_pairs(pairs: &[(Source, Option<bool>)]) -> Self {
        Self {
            rows: pairs.to_vec(),
        }
    }

    /// 从 sysfs 逐个读。缺失的节点留 `None`，不去猜。
    pub fn read() -> Self {
        let rows = Source::ALL
            .iter()
            .map(|&s| {
                (
                    s,
                    fs::read_to_string(s.path())
                        .ok()
                        .as_deref()
                        .and_then(parse_enabled),
                )
            })
            .collect();
        Self { rows }
    }

    pub fn get(&self, source: Source) -> Option<bool> {
        self.rows
            .iter()
            .find(|(s, _)| *s == source)
            .and_then(|(_, v)| *v)
    }

    pub fn enabled(&self) -> Vec<Source> {
        self.rows
            .iter()
            .filter(|(_, v)| *v == Some(true))
            .map(|(s, _)| *s)
            .collect()
    }

    /// 必需但当前不可用的源。非空说明熄屏后可能叫不醒。
    pub fn missing_required(&self) -> Vec<Source> {
        self.rows
            .iter()
            .filter(|(s, v)| s.required() && *v != Some(true))
            .map(|(s, _)| *s)
            .collect()
    }

    /// 打开了的、但预期保持关闭的源。
    pub fn unexpected(&self) -> Vec<Source> {
        self.rows
            .iter()
            .filter(|(s, v)| s.must_stay_disabled() && *v == Some(true))
            .map(|(s, _)| *s)
            .collect()
    }

    /// 一行机器可读的摘要，写进事件详情。
    pub fn summary(&self) -> String {
        self.rows
            .iter()
            .map(|(s, v)| {
                let state = match v {
                    Some(true) => "on",
                    Some(false) => "off",
                    None => "na",
                };
                format!("{}={}", s.label(), state)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// 熄屏后至少空闲这么久才进入浅待机。太短会在“刚放下又拿起来”时反复进出。
pub const STANDBY_IDLE_MS: u64 = 120_000;
/// 待机期间的基线采样间隔。
pub const SAMPLE_MS: u64 = 300_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Idle {
    pub lit: bool,
    pub playing: bool,
    pub card_busy: bool,
    pub wireless_out: bool,
    /// 距最后一次输入的毫秒数。
    pub idle_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gate {
    Ready,
    Lit,
    Playing,
    CardBusy,
    Wireless,
    TooSoon,
}

impl Gate {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Lit => "screen_lit",
            Self::Playing => "playing",
            Self::CardBusy => "card_busy",
            Self::Wireless => "wireless_out",
            Self::TooSoon => "idle_short",
        }
    }

    pub fn ready(self) -> bool {
        self == Self::Ready
    }
}

/// 纯判定：同一组输入永远得到同一结论，便于宿主逐条验证。
///
/// 插着 USB 不挡待机：充电时熄屏待机是正常用法，挡掉反而让“充电时掉电更快”。
pub fn gate(i: &Idle) -> Gate {
    if i.lit {
        Gate::Lit
    } else if i.playing {
        Gate::Playing
    } else if i.card_busy {
        Gate::CardBusy
    } else if i.wireless_out {
        Gate::Wireless
    } else if i.idle_ms < STANDBY_IDLE_MS {
        Gate::TooSoon
    } else {
        Gate::Ready
    }
}

/// 把待机叫醒的来源。顺序即优先级：一次唤醒只记最直接的那一个。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wake {
    Key,
    Touch,
    Card,
    Cable,
    None,
}

impl Wake {
    pub fn label(self) -> &'static str {
        match self {
            Self::Key => "power_key",
            Self::Touch => "touch",
            Self::Card => "card",
            Self::Cable => "cable",
            Self::None => "none",
        }
    }
}

/// 一次采样的原始值，单位都是 sysfs 的微单位，避免在设备上做浮点。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Drain {
    /// `battery/voltage_now`，微伏。
    pub voltage_uv: i64,
    /// `axp_battery/current_now`，微安。设备上只有这个节点有电流。
    pub current_ua: i64,
    /// `battery/capacity`，百分比；读不到用 -1。
    pub capacity: i32,
}

impl Default for Drain {
    fn default() -> Self {
        Self {
            voltage_uv: 0,
            current_ua: 0,
            capacity: -1,
        }
    }
}

/// 拼出采样行。缺失的数值不补 0，直接写 na，免得把“读不到”当成“没耗电”。
pub fn drain_line(d: &Drain) -> String {
    let v = if d.voltage_uv > 0 {
        format!("{}mV", d.voltage_uv / 1000)
    } else {
        "na".to_string()
    };
    let i = if d.current_ua > 0 {
        format!("{}mA", d.current_ua / 1000)
    } else {
        "na".to_string()
    };
    let c = if d.capacity >= 0 {
        format!("{}%", d.capacity)
    } else {
        "na".to_string()
    };
    format!("{v} {i} {c}")
}

/// 功率，毫瓦。整数运算：设备是软浮点，采样路径不能引入浮点。
pub fn power_mw(d: &Drain) -> Option<i64> {
    if d.voltage_uv <= 0 || d.current_ua <= 0 {
        return None;
    }
    Some(d.voltage_uv / 1000 * (d.current_ua / 1000) / 1000)
}

/// 按当前电流折算 8 小时会用掉多少毫安时。容量由设计值给出（1600mAh）。
pub fn mah_8h(current_ua: i64) -> i64 {
    current_ua.max(0) / 1000 * 8
}

/// 折算成设计容量的百分比。用来把“8 小时掉电”从电流换算成可比的指标。
pub fn percent_8h(current_ua: i64, capacity_mah: i64) -> Option<i64> {
    if current_ua <= 0 || capacity_mah <= 0 {
        return None;
    }
    Some(current_ua / 1000 * 8 * 100 / capacity_mah)
}

fn read_num(path: &str) -> Option<i64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

pub fn read_drain() -> Drain {
    Drain {
        voltage_uv: read_num("/sys/class/power_supply/battery/voltage_now").unwrap_or(0),
        current_ua: read_num("/sys/class/power_supply/axp_battery/current_now").unwrap_or(0),
        capacity: read_num("/sys/class/power_supply/battery/capacity")
            .map(|v| v as i32)
            .unwrap_or(-1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wakeup_text_is_parsed_conservatively() {
        assert_eq!(parse_enabled("enabled\n"), Some(true));
        assert_eq!(parse_enabled("disabled"), Some(false));
        assert_eq!(parse_enabled(""), None);
        assert_eq!(parse_enabled("yes"), None);
        assert_eq!(parse_enabled("1"), None);
    }

    #[test]
    fn the_matrix_only_trusts_enabled_and_flags_a_missing_power_key() {
        let m = Matrix::from_pairs(&[
            (Source::PowerKey, Some(true)),
            (Source::Rtc, Some(true)),
            (Source::Touch, None),
            (Source::Otg, Some(true)),
            (Source::Console, Some(false)),
        ]);
        assert_eq!(m.get(Source::Touch), None);
        assert_eq!(
            m.enabled(),
            vec![Source::PowerKey, Source::Rtc, Source::Otg]
        );
        assert!(m.missing_required().is_empty());
        assert_eq!(m.unexpected(), vec![Source::Otg]);
        assert_eq!(
            m.summary(),
            "power_key=on rtc=on touch=na otg=on console=off"
        );
        for v in [None, Some(false)] {
            let m = Matrix::from_pairs(&[(Source::PowerKey, v)]);
            assert_eq!(m.missing_required(), vec![Source::PowerKey]);
        }
    }

    #[test]
    fn every_source_has_a_distinct_path() {
        let mut paths: Vec<&str> = Source::ALL.iter().map(|s| s.path()).collect();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), Source::ALL.len());
        for s in Source::ALL {
            assert!(!s.label().is_empty());
            assert!(s.path().starts_with("/sys/"));
        }
    }

    #[test]
    fn gate_reports_the_first_blocking_reason() {
        let ok = Idle {
            idle_ms: STANDBY_IDLE_MS,
            ..Idle::default()
        };
        assert_eq!(gate(&ok), Gate::Ready);
        assert_eq!(gate(&Idle { lit: true, ..ok }), Gate::Lit);
        assert_eq!(gate(&Idle { playing: true, ..ok }), Gate::Playing);
        assert_eq!(gate(&Idle { card_busy: true, ..ok }), Gate::CardBusy);
        assert_eq!(gate(&Idle { wireless_out: true, ..ok }), Gate::Wireless);
        assert_eq!(
            gate(&Idle {
                idle_ms: STANDBY_IDLE_MS - 1,
                ..ok
            }),
            Gate::TooSoon
        );
        // 亮屏优先于其他原因：报告用户能看见的那个。
        assert_eq!(gate(&Idle { lit: true, playing: true, ..ok }), Gate::Lit);
        assert_eq!(Gate::Lit.reason(), "screen_lit");
        assert!(!Gate::TooSoon.ready());
    }

    #[test]
    fn drain_reads_missing_values_as_unknown_not_zero() {
        let full = Drain {
            voltage_uv: 4_356_000,
            current_ua: 200_000,
            capacity: 100,
        };
        assert_eq!(drain_line(&full), "4356mV 200mA 100%");
        assert_eq!(power_mw(&full), Some(871));
        let partial = Drain {
            voltage_uv: 0,
            ..full
        };
        assert_eq!(drain_line(&partial), "na 200mA 100%");
        assert_eq!(power_mw(&partial), None);
        let missing = Drain::default();
        assert_eq!(drain_line(&missing), "na na na");
        assert_eq!(power_mw(&missing), None);
    }

    #[test]
    fn eight_hour_figures_never_divide_by_zero() {
        assert_eq!(mah_8h(200_000), 1_600);
        assert_eq!(mah_8h(-5), 0);
        assert_eq!(percent_8h(200_000, 1_600), Some(100));
        assert_eq!(percent_8h(20_000, 1_600), Some(10));
        assert_eq!(percent_8h(20_000, 0), None);
        assert_eq!(percent_8h(0, 1_600), None);
    }

    #[test]
    fn wake_labels_are_stable() {
        assert_eq!(Wake::Key.label(), "power_key");
        assert_eq!(Wake::None.label(), "none");
    }
}
