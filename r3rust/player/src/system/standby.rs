//! 待机与唤醒源矩阵（2026-12-18 起改为硬件级内核 suspend）。
//!
//! P3 曾实现应用级浅待机（只熄屏不睡 SoC），当时写 `/sys/power/state` 的
//! `freeze` 唤不回来。复盘确认：`standby` 会卡死，而 `mem` 能被 RTC 闹钟
//! 唤醒；显示回不来的根因是 `jzfb_blank` 只在“当前已点亮”标志为 0 时才走
//! 完整重初始化——睡前只关背光直接睡，醒来 `UNBLANK` 是空操作。按原厂顺序
//! 先把屏幕下电（`FBIOBLANK(4)`），再关射频、写 `mem`，醒来恢复外设，下一次
//! `UNBLANK` 就会重新初始化 LCDC 与面板。
//!
//! 本模块负责：
//! 1. 唤醒源矩阵：这台机器上哪些设备真正具备唤醒能力，逐项读 sysfs 取证；
//! 2. 待机门限：熄屏 + 无播放 + 卡片空闲 + 无线输出关闭 + 空闲够久才进入；
//! 3. 睡眠与恢复：写 `mem`、给守护脚本的睡眠标记、醒来的外设恢复。
//!
//! `/sys/class/wakeup` 在这个内核上不存在，唤醒能力只能从每个设备的
//! `power/wakeup` 读；缺失与 `disabled` 都算不能唤醒。

use std::fs;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use super::watchdog;

/// 睡前 `wlan0` 是否处于 IFF_UP。醒来只恢复睡前确实开启的无线网卡：
/// Broadcom SDIO Wi-Fi（cywdhd）在芯片未开启时被 `ifconfig wlan0 up`
/// 拉起，会在后续 mem 唤醒时进入 SDIO 超时打印风暴（md_ingenic,mmc
/// 128 行寄存器转储 + dhd_dpc 98% CPU），把整机拖死。
static WLAN_WAS_UP: AtomicBool = AtomicBool::new(false);

fn iface_up_from_flags(text: &str) -> bool {
    u32::from_str_radix(text.trim().trim_start_matches("0x"), 16)
        .is_ok_and(|flags| flags & 0x1 != 0)
}

fn wlan_iface_up() -> bool {
    fs::read_to_string("/sys/class/net/wlan0/flags")
        .ok()
        .is_some_and(|s| iface_up_from_flags(&s))
}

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

/// 内核睡眠状态节点。写入 `mem` 后本线程阻塞到系统被唤醒。
pub const STATE: &str = "/sys/power/state";
/// 睡眠标记。存在时守护脚本不判心跳停跳：内核冻结用户态期间心跳必然停。
/// 播放器醒来立即删掉，启动时也会清掉上次遗留的标记。
pub const MARKER: &str = "/usr/data/r3dev/suspended";
/// 原厂射频休眠脚本：睡前关蓝牙，醒来由 bt_resume 恢复。
pub const BT_SUSPEND: &str = "/usr/bin/bt_suspend";
pub const BT_RESUME: &str = "/usr/bin/bt_resume";
/// 原厂 Wi-Fi 开关脚本。Broadcom SDIO Wi-Fi（cywdhd）无法安全跨 mem：
/// 开着 wlan0 直接睡，唤醒后 SDIO 通信报错并刷 128 行寄存器转储，
/// dhd_dpc 卡在 98% CPU，把播放器饿死到被守护反复杀掉。睡前必须按
/// 原厂顺序 rfkill block + down 关闭，醒后再用 wifi_up.sh 重新拉起。
pub const WIFI_DOWN: &str = "/usr/bin/wifi_down.sh";
pub const WIFI_UP: &str = "/usr/bin/wifi_up.sh";
/// USB gadget 的 UDC 节点；醒来解绑再绑定，host 才会重新枚举。
pub const UDC: &str = "/sys/kernel/config/usb_gadget/adb_demo/UDC";
pub const UDC_NAME: &str = "13500000.otg_new";

fn uptime_s() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .as_deref()
        .and_then(watchdog::uptime_s)
        .unwrap_or(0)
}

/// 启动时清掉上次异常退出可能留下的睡眠标记，别让守护一直不判死。
pub fn clear_marker() {
    let _ = fs::remove_file(MARKER);
}

/// 进入内核 `mem` 睡眠，阻塞到被唤醒。返回睡眠秒数（按 /proc/uptime 计，
/// 内核在睡眠期间仍在累加）。
///
/// 调用前屏幕必须已经下电（见模块注释），否则醒来画面不会重建。
/// 成功返回时标记文件故意保留：调用方要等新心跳写下去后再 `clear_marker`，
/// 否则守护可能在醒来瞬间读到旧心跳、把睡眠误判成停跳。写入失败则立即清标记。
pub fn suspend() -> Result<u64, String> {
    let before = uptime_s();
    fs::write(MARKER, "1").map_err(|e| format!("{MARKER}: {e}"))?;
    if let Err(e) = fs::write(STATE, "mem") {
        let _ = fs::remove_file(MARKER);
        return Err(format!("{STATE}: {e}"));
    }
    Ok(uptime_s().saturating_sub(before))
}

/// 睡前按原厂顺序关射频。返回 false 表示 `wlan0` 仍未 down，调用方必须
/// 取消本次 mem 睡眠并恢复 Wi-Fi：不能让 wlan0 带 IFF_UP 跨 mem，否则
/// SDIO 风暴会把整机拖死。
pub fn suspend_radios() -> bool {
    let wlan_up = wlan_iface_up();
    WLAN_WAS_UP.store(wlan_up, Ordering::Relaxed);
    if wlan_up {
        let _ = Command::new("/bin/sh")
            .arg(WIFI_DOWN)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        for _ in 0..6 {
            if !wlan_iface_up() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        if wlan_iface_up() {
            return false;
        }
    }
    let _ = Command::new("/bin/sh")
        .arg(BT_SUSPEND)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    true
}

/// `suspend_radios()` 因 wlan0 未能 down 而取消睡眠时，只恢复睡前开启的
/// Wi-Fi（此时还没跑 bt_suspend，不能顺带把蓝牙拉起来）。
pub fn spawn_wifi_up() {
    if !WLAN_WAS_UP.swap(false, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 15);
        }
        let _ = Command::new("/bin/sh")
            .arg(WIFI_UP)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// 醒来后的外设恢复：重绑 UDC、恢复睡前开启的 Wi-Fi、恢复蓝牙。
/// 全部是慢操作（合计数秒），放在后台线程，不能挡界面线程。
pub fn spawn_recovery() {
    std::thread::spawn(|| {
        // 这个线程是从 UI 线程（nice -12）拉起的，新线程会继承 -12；不降的话
        // bt_resume 及其拉起的 brcm_patchram_plus 会和界面同优先级抢单核 CPU。
        // 与 main.rs 的 background_priority() 保持一致。
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 15);
        }
        // 只有睡前确实开着 Wi-Fi 才重新拉起；Wi-Fi 关闭时什么都不碰。
        let wifi = if WLAN_WAS_UP.swap(false, Ordering::Relaxed) {
            format!("[ -x {WIFI_UP} ] && /bin/sh {WIFI_UP} >/dev/null 2>&1; ")
        } else {
            String::new()
        };
        let script = format!(
            "echo '' > {UDC}; sleep 2; echo {UDC_NAME} > {UDC}; \
             {wifi}[ -x {BT_RESUME} ] && /bin/sh {BT_RESUME} >/dev/null 2>&1"
        );
        let _ = Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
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
    fn wlan_flags_only_treat_iff_up_as_enabled() {
        // 0x1003 = IFF_UP|BROADCAST|MULTICAST；0x1002 是 ifconfig down 后的值。
        assert!(iface_up_from_flags("0x1003\n"));
        assert!(iface_up_from_flags("3"));
        assert!(!iface_up_from_flags("0x1002\n"));
        assert!(!iface_up_from_flags(""));
        assert!(!iface_up_from_flags("garbage"));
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
