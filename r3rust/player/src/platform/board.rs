//! Shared socket, transport and bus state. No UI or polling threads.

/// 扫描到的一个 Wi-Fi 热点。`saved_id` 是 wpa_supplicant 里的网络编号。
#[derive(Clone, PartialEq)]
pub struct WifiAp {
    pub ssid: String,
    pub signal: i32,
    pub secure: bool,
    pub saved: bool,
    pub saved_id: String,
}

/// 蓝牙设备（已配对或扫描发现）。
#[derive(Clone, PartialEq)]
pub struct BtDevice {
    pub mac: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DacState {
    Idle,
    Waiting,
    Matched,
    Sent,
    Failed,
    Unreadable,
    External,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Jacks {
    #[default]
    Unknown,
    Empty,
    Phones,
    Balanced,
    Both,
}
impl Jacks {
    pub fn detect(phones: Option<i64>, bal: Option<i64>) -> Self {
        match (phones, bal) {
            (Some(0), Some(0)) => Self::Empty,
            (Some(1 | 2), Some(0)) => Self::Phones,
            (Some(0), Some(1)) => Self::Balanced,
            (Some(1 | 2), Some(1)) => Self::Both,
            _ => Self::Unknown,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "检测中",
            Self::Empty => "未插入耳机",
            Self::Phones => "3.5 mm · PO",
            Self::Balanced => "4.4 mm · BAL",
            Self::Both => "4.4 mm · BAL",
        }
    }
}

pub const PATTERNS: [u8; 9] = [1, 6, 11, 2, 3, 4, 8, 9, 10];
pub const OFF: u8 = 5;
pub(crate) const NAMES: [&str; 9] = [
    "淡蓝色",
    "红色呼吸",
    "白色",
    "黄色",
    "青色",
    "橙色",
    "绿色",
    "蓝色",
    "洋红色",
];
pub const LED_PATH: &str = "/sys/class/leds/sgm31324-leds/led_pattern";
pub const FAULT: u8 = 255;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum UsbRole {
    #[default]
    Unplugged,
    Device,
    Host,
    Unknown,
}
impl UsbRole {
    pub fn detect(attached: bool, role: &str) -> Self {
        if !attached {
            return Self::Unplugged;
        }
        match role
            .split_whitespace()
            .find(|s| s.starts_with('['))
            .unwrap_or(role.trim())
        {
            "device" | "[device]" => Self::Device,
            "host" | "[host]" => Self::Host,
            _ => Self::Unknown,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Unplugged => "未接入",
            Self::Device => "设备",
            Self::Host => "OTG 主机",
            Self::Unknown => "协商中",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct Bus {
    pub role: UsbRole,
    pub adb: bool,
    pub dac: bool,
    pub storage: bool,
    pub otg_disk: bool,
    pub charge_ma: Option<u16>,
    pub input_online: Option<bool>,
    pub intermittent: bool,
    pub mv: Option<u16>,
    pub suspended: Option<bool>,
    pub rtc: bool,
}
// Called only by the existing two-second battery worker. Count falling
// edges, not samples. A long pause alone is not a recurring interruption.
#[derive(Default)]
pub struct InputHistory {
    last_online: Option<bool>,
    last_drop: Option<u64>,
    warn_until: u64,
}
impl InputHistory {
    pub fn observe(&mut self, b: &mut Bus, sec: u64) {
        if b.role != UsbRole::Device || b.suspended == Some(true) {
            *self = Self::default();
        } else if let Some(online) = b.input_online {
            if self.last_online == Some(true) && !online {
                if self.last_drop.is_some_and(|t| sec.saturating_sub(t) <= 30) {
                    self.warn_until = sec.saturating_add(30);
                }
                self.last_drop = Some(sec);
            }
            self.last_online = Some(online);
        }
        b.intermittent = sec < self.warn_until;
    }
}
impl Bus {
    pub fn function(self) -> &'static str {
        if self.role == UsbRole::Host {
            return if self.otg_disk {
                "存储已挂载"
            } else {
                "等待外设"
            };
        }
        if self.role != UsbRole::Device {
            return self.role.label();
        }
        match (self.dac, self.storage, self.adb) {
            (true, _, true) => "USB DAC + ADB",
            (true, _, _) => "USB DAC",
            (_, true, true) => "文件传输 + ADB",
            (_, true, _) => "文件传输",
            (_, _, true) => "ADB 调试",
            _ => "未枚举",
        }
    }
}
