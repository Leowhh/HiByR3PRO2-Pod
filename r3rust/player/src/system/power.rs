//! 电源状态机。输入只来自现有的 sysfs 采样，输出是 UI 与充电上限共用的
//! 稳定状态。r145 P0 只定义转换、回差与判定，不发起任何写操作。
//!
//! 判定原则：节点缺失不翻转状态，只有明确的采样才改变结论。MP2731 在充满
//! 附近会短暂显示 `Not charging`，那一段必须视为仍在充电，否则灯效与统计
//! 会来回跳。

/// 充电上限的回差。低于阈值 3 个百分点才释放，避免在阈值附近反复限流。
pub const HYSTERESIS: u8 = 3;
/// 温度上限，十分之一摄氏度。到点直接限流，不等到容量阈值。
pub const TEMP_CUT: i32 = 450;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Discharging,
    Charging,
    Full,
    ChargeLimited,
    UsbDacNoCharge,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Discharging => "放电",
            Self::Charging => "充电中",
            Self::Full => "已充满",
            Self::ChargeLimited => "已限充",
            Self::UsbDacNoCharge => "USB DAC 不充电",
        }
    }

    pub fn plugged(self) -> bool {
        self != Self::Discharging
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Status {
    #[default]
    Unknown,
    Charging,
    NotCharging,
    Full,
}

impl Status {
    /// `battery/status` 的文本。其他取值一律按未知处理，不猜。
    pub fn parse(text: &str) -> Self {
        match text.trim() {
            "Charging" => Self::Charging,
            "Not charging" => Self::NotCharging,
            "Full" => Self::Full,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Inputs {
    /// `fusb302-typec-source-power/online`。None 表示节点缺失或读不到。
    pub online: Option<bool>,
    pub status: Status,
    /// 百分比，-1 未知。
    pub capacity: i32,
    /// 十分之一摄氏度，`i32::MIN` 未知。
    pub temp_c: i32,
    /// USB DAC 已枚举。UAC 占走供电预算时不按充电处理。
    pub dac: bool,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            online: None,
            status: Status::Unknown,
            capacity: -1,
            temp_c: i32::MIN,
            dac: false,
        }
    }
}

/// 充电上限。`pct` 为 0 表示关闭，状态机在这里也是无操作。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Limiter {
    pub pct: u8,
    armed: bool,
}

impl Limiter {
    pub fn new(pct: u8) -> Self {
        Self {
            pct: pct.min(100),
            armed: false,
        }
    }

    pub fn armed(self) -> bool {
        self.armed
    }

    /// 拔线即释放：下一次插上重新从阈值开始判断。
    pub fn release(&mut self) {
        self.armed = false;
    }

    /// 返回本次是否处于限流状态。温度到点立即限流，降温后仍需回落到
    /// 阈值以下才解除，避免在阈值上下来回切换。
    pub fn tick(&mut self, capacity: i32, temp_c: i32) -> bool {
        if self.pct == 0 {
            self.armed = false;
            return false;
        }
        let hot = temp_c != i32::MIN && temp_c >= TEMP_CUT;
        let reached = capacity >= 0 && capacity >= self.pct as i32;
        // 读数缺失按允许充电处理：已经限流时也不能因为电量节点暂时不可读
        // 就把充电永久关在停充状态。高温分支仍优先保持限流。
        let released = capacity < 0 || capacity <= self.pct.saturating_sub(HYSTERESIS) as i32;
        if reached || hot {
            self.armed = true;
        } else if released {
            self.armed = false;
        }
        self.armed
    }
}

/// 纯转换函数：同一组输入永远得到同一状态，便于宿主逐条验证。
pub fn next(prev: State, input: &Inputs, limiter: &mut Limiter) -> State {
    match input.online {
        // 明确拔线：释放限流，回到放电。
        Some(false) => {
            limiter.release();
            State::Discharging
        }
        // 节点缺失时不翻转，保留上一结论。
        None => prev,
        Some(true) => {
            // USB DAC 已枚举时禁用充电上限判断，并释放已 armed 的限流，
            // 不存在节点时不采样也不误触发。
            if input.dac {
                limiter.release();
                return State::UsbDacNoCharge;
            }
            let armed = limiter.tick(input.capacity, input.temp_c);
            if armed {
                return State::ChargeLimited;
            }
            if input.capacity >= 100 {
                return State::Full;
            }
            match input.status {
                Status::Full => State::Full,
                Status::Charging => State::Charging,
                // 充满附近与限流期间都会出现 Not charging，保持上一状态。
                Status::NotCharging => match prev {
                    State::Charging | State::Full | State::ChargeLimited => prev,
                    _ => State::Charging,
                },
                Status::Unknown => match prev {
                    State::Discharging => State::Charging,
                    _ => prev,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn online(status: Status, capacity: i32) -> Inputs {
        Inputs {
            online: Some(true),
            status,
            capacity,
            ..Inputs::default()
        }
    }

    #[test]
    fn unplug_releases_the_limiter_and_returns_to_discharging() {
        let mut lim = Limiter::new(80);
        let full = Inputs {
            online: Some(true),
            status: Status::Charging,
            capacity: 90,
            ..Inputs::default()
        };
        let state = next(State::Charging, &full, &mut lim);
        assert_eq!(state, State::ChargeLimited);
        let unplug = Inputs {
            online: Some(false),
            ..full
        };
        assert_eq!(next(state, &unplug, &mut lim), State::Discharging);
        assert!(!lim.armed());
        // 重新插上时容量已高于阈值，立即回到限流。
        assert_eq!(next(State::Discharging, &full, &mut lim), State::ChargeLimited);
    }

    #[test]
    fn missing_nodes_never_flip_the_state() {
        let mut lim = Limiter::new(0);
        let missing = Inputs::default();
        assert_eq!(next(State::Charging, &missing, &mut lim), State::Charging);
        assert_eq!(next(State::Discharging, &missing, &mut lim), State::Discharging);
        assert_eq!(next(State::UsbDacNoCharge, &missing, &mut lim), State::UsbDacNoCharge);
    }

    #[test]
    fn charging_pause_near_full_does_not_flap() {
        let mut lim = Limiter::new(0);
        let charging = online(Status::Charging, 94);
        let mut state = next(State::Discharging, &charging, &mut lim);
        assert_eq!(state, State::Charging);
        for pause in [Status::NotCharging, Status::Charging, Status::NotCharging] {
            state = next(state, &online(pause, 94), &mut lim);
            assert_eq!(state, State::Charging, "{pause:?} 期间不应退出充电");
        }
        assert_eq!(next(state, &online(Status::Full, 100), &mut lim), State::Full);
        assert_eq!(next(State::Full, &online(Status::NotCharging, 100), &mut lim), State::Full);
    }

    #[test]
    fn usb_dac_wins_over_charging() {
        let mut lim = Limiter::new(0);
        let dac = Inputs {
            online: Some(true),
            status: Status::Charging,
            capacity: 60,
            dac: true,
            ..Inputs::default()
        };
        assert_eq!(next(State::Charging, &dac, &mut lim), State::UsbDacNoCharge);
        // 之前已触发限流的设备切到 USB DAC 后必须释放限流且不再进入限流态。
        let mut hot = Limiter::new(80);
        let high = Inputs { capacity: 90, status: Status::Charging, dac: true, ..dac };
        assert_eq!(next(State::Charging, &high, &mut hot), State::UsbDacNoCharge);
        assert!(!hot.armed());
        let high_charge = Inputs { dac: false, ..high };
        assert_eq!(next(State::Charging, &high_charge, &mut Limiter::new(80)), State::ChargeLimited);
        assert!(State::UsbDacNoCharge.plugged());
        assert!(!State::Discharging.plugged());
        assert_eq!(State::ChargeLimited.label(), "已限充");
    }

    #[test]
    fn limiter_arms_at_threshold_and_releases_only_below_hysteresis() {
        let mut lim = Limiter::new(80);
        assert!(!lim.tick(79, i32::MIN));
        assert!(lim.tick(80, i32::MIN));
        assert!(lim.tick(79, i32::MIN));
        assert!(lim.tick(78, i32::MIN));
        assert!(!lim.tick(77, i32::MIN));
        // 关闭时不使用限流，无论容量与温度。
        let mut off = Limiter::new(0);
        assert!(!off.tick(100, 600));
        assert!(!off.tick(-1, i32::MIN));
    }

    #[test]
    fn temperature_cuts_charge_and_holds_until_cooled_and_low() {
        let mut lim = Limiter::new(90);
        assert!(lim.tick(50, TEMP_CUT));
        // 温度已降但容量仍高于释放点，保持限流。
        assert!(lim.tick(89, 400));
        assert!(!lim.tick(50, 400));
        // 未知温度不触发限流。
        let mut lim = Limiter::new(90);
        assert!(!lim.tick(50, i32::MIN));
    }

    #[test]
    fn missing_capacity_releases_an_armed_limiter_but_hot_still_limits() {
        let mut lim = Limiter::new(80);
        assert!(lim.tick(90, i32::MIN));
        // 已触发限充后电量读数丢失：按可以充电处理，不能永久断充。
        assert!(!lim.tick(-1, i32::MIN));
        // 温度仍高时缺失电量不能解除保护。
        lim.release();
        assert!(lim.tick(-1, TEMP_CUT));
        assert!(lim.tick(50, TEMP_CUT));
    }

    #[test]
    fn status_text_is_parsed_conservatively() {
        assert_eq!(Status::parse("Charging\n"), Status::Charging);
        assert_eq!(Status::parse("Not charging"), Status::NotCharging);
        assert_eq!(Status::parse("Full"), Status::Full);
        assert_eq!(Status::parse("Discharging"), Status::Unknown);
        assert_eq!(Status::parse(""), Status::Unknown);
    }
}
