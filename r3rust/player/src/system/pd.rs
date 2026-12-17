//! Type-C 供电协商读取层。只观察，不发起 PD。
//!
//! 用户态能做的只有读节点，以及在后续阶段写 `input_current_limit`。内核
//! tcpm 与 fusb302 具备 PD 能力，但不等于已建立 PD 契约：本机实测
//! `port0-partner` 没有 `usb_power_delivery/` 子目录，输入被固定在 SDP
//! 5V/2A。任何节点缺失都降级为 None，不猜值。

pub const PORT: &str = "/sys/class/typec/port0";
pub const PARTNER: &str = "/sys/class/typec/port0-partner";
pub const CHARGER: &str = "/sys/class/power_supply/mp2731-charger";
pub const SOURCE: &str = "/sys/class/power_supply/fusb302-typec-source-power";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PowerRole {
    #[default]
    Unknown,
    Sink,
    Source,
    Dual,
}

impl PowerRole {
    fn parse(text: &str) -> Self {
        // 活动值带方括号，例如 `[sink] source`。
        let active = text
            .split_whitespace()
            .find(|s| s.starts_with('['))
            .map_or(text.trim(), |s| s.trim_matches(|c| c == '[' || c == ']'));
        match active {
            "sink" => Self::Sink,
            "source" => Self::Source,
            "dual" => Self::Dual,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Port {
    pub power_role: PowerRole,
    pub data_role: Option<String>,
    pub typec_revision: Option<String>,
    pub pd_revision: Option<String>,
    pub operation_mode: Option<String>,
    /// `port0-partner/supports_usb_power_delivery`。
    pub partner_pd: Option<bool>,
    pub partner_mode: Option<String>,
    /// `port0/usb_power_delivery/` 目录存在才有 PDO 契约可读。
    pub pd_objects: bool,
    pub source_online: Option<bool>,
    /// 供电端声明的电压与最大电流，单位 mV / mA。
    pub source_mv: Option<u16>,
    pub source_current_max_ma: Option<u16>,
    /// mp2731 已稳定下来的输入电压。
    pub settled_mv: Option<u16>,
    /// mp2731 实际生效的输入限流。
    pub input_limit_ma: Option<u16>,
    /// mp2731 当前实测输入限流。充电上限把它压到驱动下限时会与上一项不同。
    pub input_now_ma: Option<u16>,
    /// 标准下行端口的基准限流。
    pub sdp_limit_ma: Option<u16>,
}

/// 节点访问器。文本与存在性分开，宿主测试用固定字典即可覆盖，不需要真 /sys。
pub struct Sys<'a> {
    pub text: &'a dyn Fn(&str) -> Option<String>,
    pub exists: &'a dyn Fn(&str) -> bool,
}

pub fn read() -> Port {
    scan(&Sys {
        text: &crate::read_trim,
        exists: &|p| std::path::Path::new(p).exists(),
    })
}

pub fn scan(sys: &Sys) -> Port {
    let t = sys.text;
    let s = |p: &str| t(p).filter(|v| !v.is_empty());
    Port {
        power_role: PowerRole::parse(&s(&format!("{PORT}/power_role")).unwrap_or_default()),
        data_role: s(&format!("{PORT}/data_role")),
        typec_revision: s(&format!("{PORT}/usb_typec_revision")),
        pd_revision: s(&format!("{PORT}/usb_power_delivery_revision")),
        operation_mode: s(&format!("{PORT}/power_operation_mode")),
        partner_pd: s(&format!("{PARTNER}/supports_usb_power_delivery")).map(|v| flag(&v)),
        partner_mode: s(&format!("{PARTNER}/accessory_mode")),
        pd_objects: (sys.exists)(&format!("{PORT}/usb_power_delivery")),
        source_online: s(&format!("{SOURCE}/online")).map(|v| flag(&v)),
        source_mv: mv(sys, &format!("{SOURCE}/voltage_now")),
        source_current_max_ma: ma(sys, &format!("{SOURCE}/current_max")),
        settled_mv: mv(sys, &format!("{CHARGER}/input_voltage_settled")),
        input_limit_ma: ma(sys, &format!("{CHARGER}/input_current_limited")),
        input_now_ma: ma(sys, &format!("{CHARGER}/input_current_now")),
        sdp_limit_ma: ma(sys, &format!("{CHARGER}/sdp_current_max")),
    }
}

/// 布尔节点在本机内核上输出 `yes`/`no`，不是 `1`/`0`（`port0-partner` 实测）。
/// 两种形式都接受，其余取值按假处理。
fn flag(text: &str) -> bool {
    matches!(text.trim(), "1" | "yes" | "y" | "true")
}

fn mv(sys: &Sys, path: &str) -> Option<u16> {
    (sys.text)(path)?
        .parse::<i64>()
        .ok()
        .filter(|v| (1_000_000..=24_000_000).contains(v))
        .map(|v| (v / 1000) as u16)
}

/// 0 在这里表示“没有协商结果”，不是 0 A 的限流，因此按缺失处理。
fn ma(sys: &Sys, path: &str) -> Option<u16> {
    (sys.text)(path)?
        .parse::<i64>()
        .ok()
        .filter(|v| (1..=5_000_000).contains(v))
        .map(|v| (v / 1000) as u16)
}

impl Port {
    /// 已建立 PD 契约：对端声明支持，且端口下有 PDO 目录。
    pub fn pd(&self) -> bool {
        self.pd_objects && self.partner_pd == Some(true)
    }

    /// 实际生效的输入电压，优先已稳定值。
    pub fn voltage_mv(&self) -> Option<u16> {
        self.settled_mv.or(self.source_mv)
    }

    /// 供 UI 一行的协商摘要。
    pub fn summary(&self) -> String {
        let Some(v) = self.voltage_mv() else {
            return "未接入".into();
        };
        let kind = if self.pd() { "PD" } else { "SDP" };
        let limit = match self.input_limit_ma.or(self.source_current_max_ma) {
            Some(ma) => {
                let head = format!("限流 {}.{:02}A", ma / 1000, ma % 1000 / 10);
                // 充电上限会把实际输入压到驱动下限，此时两行读数不一致，
                // 只报配置值会让人以为限流没生效。
                match self.input_now_ma {
                    Some(now) if now != ma => {
                        format!("{head} · 实 {}.{:02}A", now / 1000, now % 1000 / 10)
                    }
                    _ => head,
                }
            }
            None => "限流未知".into(),
        };
        format!("{kind} {}.{:02}V {limit}", v / 1000, v % 1000 / 10)
    }

    /// 事件去重用的稳定签名。实测输入电压在 4.92/4.98 V 之间来回跳 60 mV，
    /// 直接比对摘要会把 `pd_change` 刷成每 2 秒一条，所以电压按 100 mV 归并。
    pub fn signature(&self) -> (bool, Option<u16>, Option<u16>, Option<u16>) {
        (
            self.pd(),
            self.voltage_mv().map(|v| v / 100),
            self.input_limit_ma,
            self.source_current_max_ma,
        )
    }

    /// 该给输入限流设多少。只有建立了 PD 契约、且对端声明了电流时才给值；
    /// 没有契约就返回 None——本机内核把输入固定在 2 A，用户态再写一遍只会
    /// 让驱动多一次 I2C 往返，没有任何收益。
    pub fn input_limit_target_ma(&self) -> Option<u16> {
        if !self.pd() {
            return None;
        }
        self.source_current_max_ma.map(|ma| ma.clamp(500, 3_000))
    }

    /// 按协商结果设输入限流并读回核对。单位换算在此完成：节点是 µA。
    pub fn apply_input_limit(&self) -> Result<Option<u16>, String> {
        let Some(target) = self.input_limit_target_ma() else {
            return Ok(None);
        };
        if self.input_limit_ma == Some(target) {
            return Ok(None);
        }
        std::fs::write(LIMIT, format!("{}\n", target as i64 * 1000))
            .map_err(|e| format!("{LIMIT}: {e}"))?;
        let now = read().input_limit_ma;
        if now == Some(target) {
            Ok(Some(target))
        } else {
            Err(format!("写入 {target} mA 读回 {now:?}"))
        }
    }
}

/// 输入限流的可写节点，单位 µA。
pub const LIMIT: &str = "/sys/class/power_supply/mp2731-charger/input_current_limited";

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn fixture(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn port(map: &HashMap<String, String>, dirs: &[&str]) -> Port {
        let text = |p: &str| map.get(p).cloned();
        let exists = |p: &str| dirs.contains(&p);
        scan(&Sys {
            text: &text,
            exists: &exists,
        })
    }

    /// r145 插线实测值：内核有 PD 能力，但没有 PD 契约，输入固定在 2A。
    /// 布尔节点输出 `no`，`power_role` 的活动值带方括号且不是第一个词。
    #[test]
    fn the_measured_device_has_no_pd_contract() {
        let map = fixture(
            &[
                ("/sys/class/typec/port0/power_role", "source [sink]"),
                ("/sys/class/typec/port0/data_role", "host [device]"),
                ("/sys/class/typec/port0/usb_typec_revision", "1.2"),
                ("/sys/class/typec/port0/usb_power_delivery_revision", "3"),
                ("/sys/class/typec/port0/power_operation_mode", "default"),
                ("/sys/class/typec/port0/preferred_role", "sink"),
                ("/sys/class/typec/port0-partner/supports_usb_power_delivery", "no"),
                ("/sys/class/typec/port0-partner/accessory_mode", "none"),
                ("/sys/class/power_supply/fusb302-typec-source-power/online", "1"),
                ("/sys/class/power_supply/fusb302-typec-source-power/voltage_now", "5000000"),
                ("/sys/class/power_supply/fusb302-typec-source-power/current_max", "0"),
                ("/sys/class/power_supply/mp2731-charger/input_voltage_settled", "4920000"),
                ("/sys/class/power_supply/mp2731-charger/input_current_limited", "2000000"),
                ("/sys/class/power_supply/mp2731-charger/input_current_now", "2000000"),
                ("/sys/class/power_supply/mp2731-charger/sdp_current_max", "0"),
            ],
        );
        let p = port(&map, &["/sys/class/typec/port0"]);
        assert_eq!(p.power_role, PowerRole::Sink);
        assert_eq!(p.data_role.as_deref(), Some("host [device]"));
        assert_eq!(p.pd_revision.as_deref(), Some("3"));
        assert_eq!(p.partner_pd, Some(false));
        assert!(!p.pd());
        assert_eq!(p.source_online, Some(true));
        assert_eq!(p.source_mv, Some(5000));
        // current_max 为 0 视为没有协商结果，不能当 0 A 显示。
        assert_eq!(p.source_current_max_ma, None);
        assert_eq!(p.sdp_limit_ma, None);
        assert_eq!(p.voltage_mv(), Some(4920));
        assert_eq!(p.input_limit_ma, Some(2000));
        assert_eq!(p.summary(), "SDP 4.92V 限流 2.00A");
        // 60 mV 的输入电压抖动不该被当成一次协商变化。
        assert_eq!(p.signature(), (false, Some(49), Some(2000), None));
        let drift = fixture(&[
            ("/sys/class/power_supply/mp2731-charger/input_voltage_settled", "4980000"),
            ("/sys/class/power_supply/mp2731-charger/input_current_limited", "2000000"),
        ]);
        assert_eq!(port(&drift, &[]).signature(), p.signature());
    }

    #[test]
    fn a_pd_contract_needs_both_partner_support_and_pdo_nodes() {
        let pd = fixture(
            &[
                ("/sys/class/typec/port0/power_role", "[sink] source"),
                ("/sys/class/typec/port0-partner/supports_usb_power_delivery", "yes"),
                ("/sys/class/power_supply/fusb302-typec-source-power/voltage_now", "9000000"),
                ("/sys/class/power_supply/fusb302-typec-source-power/current_max", "2000000"),
            ],
        );
        // 只有声明，没有 PDO 目录：不算契约。
        assert!(!port(&pd, &[]).pd());
        let with_pdo = port(&pd, &["/sys/class/typec/port0/usb_power_delivery"]);
        assert!(with_pdo.pd());
        assert_eq!(with_pdo.voltage_mv(), Some(9000));
        assert_eq!(with_pdo.summary(), "PD 9.00V 限流 2.00A");
    }

    /// 充电上限生效时配置限流仍是 2 A，实际输入只有 100 mA，两行都要说清楚。
    #[test]
    fn summary_shows_the_effective_input_when_it_differs() {
        let map = fixture(
            &[
                ("/sys/class/power_supply/mp2731-charger/input_voltage_settled", "4980000"),
                ("/sys/class/power_supply/mp2731-charger/input_current_limited", "2000000"),
                ("/sys/class/power_supply/mp2731-charger/input_current_now", "100000"),
            ],
        );
        let p = port(&map, &[]);
        assert_eq!(p.input_limit_ma, Some(2000));
        assert_eq!(p.input_now_ma, Some(100));
        assert_eq!(p.summary(), "SDP 4.98V 限流 2.00A · 实 0.10A");
    }

    #[test]
    fn boolean_nodes_accept_both_yes_no_and_one_zero() {
        assert!(flag("yes") && flag("1") && flag("yes\n"));
        assert!(!flag("no") && !flag("0") && !flag(""));
    }

    #[test]
    fn missing_nodes_degrade_to_unknown() {
        let empty = HashMap::new();
        let p = port(&empty, &[]);
        assert_eq!(p.power_role, PowerRole::Unknown);
        assert_eq!(p.source_online, None);
        assert_eq!(p.voltage_mv(), None);
        assert!(!p.pd());
        assert_eq!(p.summary(), "未接入");
    }

    #[test]
    fn out_of_range_values_are_dropped_instead_of_displayed() {
        let map = fixture(
            &[
                ("/sys/class/power_supply/fusb302-typec-source-power/voltage_now", "999"),
                ("/sys/class/power_supply/mp2731-charger/input_voltage_settled", "30000000"),
                ("/sys/class/power_supply/mp2731-charger/input_current_limited", "atoi"),
                ("/sys/class/typec/port0/power_role", "garbage"),
            ],
        );
        let p = port(&map, &[]);
        assert_eq!(p.source_mv, None);
        assert_eq!(p.settled_mv, None);
        assert_eq!(p.input_limit_ma, None);
        assert_eq!(p.power_role, PowerRole::Unknown);
        assert_eq!(p.summary(), "未接入");
    }

    /// 没有 PD 契约就不设输入限流：本机内核已经把输入固定在 2 A，
    /// 用户态再写一遍只是多一次 I2C 往返。
    #[test]
    fn input_limit_target_only_exists_with_a_pd_contract() {
        let sdp = fixture(
            &[
                ("/sys/class/typec/port0-partner/supports_usb_power_delivery", "no"),
                ("/sys/class/power_supply/fusb302-typec-source-power/current_max", "2000000"),
            ],
        );
        assert_eq!(port(&sdp, &[]).input_limit_target_ma(), None);

        let pd = fixture(
            &[
                ("/sys/class/typec/port0-partner/supports_usb_power_delivery", "yes"),
                ("/sys/class/power_supply/fusb302-typec-source-power/current_max", "1500000"),
            ],
        );
        let with_pdo = port(&pd, &["/sys/class/typec/port0/usb_power_delivery"]);
        assert_eq!(with_pdo.input_limit_target_ma(), Some(1500));

        // 对端声明的电流超出范围时按上下限收口，不把 5 A 直接写进 2 A 的板子。
        let high = fixture(
            &[
                ("/sys/class/typec/port0-partner/supports_usb_power_delivery", "yes"),
                ("/sys/class/power_supply/fusb302-typec-source-power/current_max", "5000000"),
            ],
        );
        assert_eq!(
            port(&high, &["/sys/class/typec/port0/usb_power_delivery"]).input_limit_target_ma(),
            Some(3_000)
        );
        let low = fixture(
            &[
                ("/sys/class/typec/port0-partner/supports_usb_power_delivery", "yes"),
                ("/sys/class/power_supply/fusb302-typec-source-power/current_max", "100000"),
            ],
        );
        assert_eq!(
            port(&low, &["/sys/class/typec/port0/usb_power_delivery"]).input_limit_target_ma(),
            Some(500)
        );
    }
}
