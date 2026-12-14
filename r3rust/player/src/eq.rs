//! 均衡器的共享设置：5 段增益、开关和预设表。
//!
//! 这里只有数据和原子量，不带任何链接期依赖——预览工具
//! （`src/bin/render.rs`）会连同 shell 一起引入本文件，所以 DSP 与 FFI
//! 都放在 `audio.rs` 里，C 侧实现见 `r3eq/r3_eq.c`。
//!
//! 数据流：设置页 → `Action::Eq` → 主循环写入这里的原子量 →
//! 播放线程每次写 PCM 前后比对 `version()` 决定是否重算滤波器系数。

use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU32, Ordering};

pub const BANDS: usize = 5;

/// 各段中心频率（Hz）。首段按低架、末段按高架处理，中间三段是峰值型。
pub const BAND_HZ: [u32; BANDS] = [60, 230, 910, 3_600, 14_000];

/// 各段在界面上的短标签。
pub const BAND_LABEL: [&str; BANDS] = ["60", "230", "910", "3.6k", "14k"];

pub const MIN_DB: i8 = -12;
pub const MAX_DB: i8 = 12;

pub struct Preset {
    pub name: &'static str,
    /// 各段增益（dB），顺序与 `BAND_HZ` 一致。
    pub gains: [i8; BANDS],
}

pub const PRESETS: [Preset; 6] = [
    Preset {
        name: "平直",
        gains: [0, 0, 0, 0, 0],
    },
    Preset {
        name: "流行",
        gains: [-1, 2, 4, 2, -1],
    },
    Preset {
        name: "摇滚",
        gains: [4, 2, -2, 2, 4],
    },
    Preset {
        name: "爵士",
        gains: [3, 1, -1, 1, 2],
    },
    Preset {
        name: "低音",
        gains: [8, 5, 0, -1, -2],
    },
    Preset {
        name: "人声",
        gains: [-3, -1, 4, 5, 2],
    },
];

/// 预放大（precut / pregain）可选档位。`None` 表示自动 = 抵消最大抬升。
///
/// 抬升段会把峰值顶过满量程，而均衡在软件音量之前，硬削一旦发生就永久
/// 写进波形。成熟做法（Rockbox 的 precut、AOSP 的 pregain、Equalizer APO
/// 的 Preamp）都是先把整体压下来；自动档就是替用户算好这个量。
pub const PREAMP_MODES: [Option<i8>; 6] = [None, Some(0), Some(-3), Some(-6), Some(-9), Some(-12)];

/// 自动预放大：抵消最大的正向抬升，最多 -12 dB。
pub fn auto_preamp(g: [i8; BANDS]) -> i8 {
    let top = g.iter().copied().max().unwrap_or(0).max(0);
    -top.min(12)
}

/// 按当前档位算出实际生效的预放大（dB）。
pub fn preamp_db(mode: usize, g: [i8; BANDS]) -> i8 {
    match PREAMP_MODES.get(mode).copied().flatten() {
        Some(v) => v,
        None => auto_preamp(g),
    }
}

const ZERO: AtomicI8 = AtomicI8::new(0);

static ENABLED: AtomicBool = AtomicBool::new(false);
static GAINS: [AtomicI8; BANDS] = [ZERO; BANDS];
/// 生效的预放大（dB），由档位解析后写入。
static PREAMP: AtomicI8 = ZERO;
/// 每次设置变化 +1，播放线程靠它决定要不要重建系数。
static VERSION: AtomicU32 = AtomicU32::new(1);

pub fn clamp_db(v: i32) -> i8 {
    v.clamp(MIN_DB as i32, MAX_DB as i32) as i8
}

pub fn set_enabled(on: bool) {
    if ENABLED.swap(on, Ordering::Relaxed) != on {
        VERSION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_gains(g: [i8; BANDS]) {
    for (i, v) in g.iter().enumerate() {
        GAINS[i].store(clamp_db(*v as i32), Ordering::Relaxed);
    }
    VERSION.fetch_add(1, Ordering::Relaxed);
}

pub fn gains() -> [i8; BANDS] {
    let mut g = [0i8; BANDS];
    for (i, a) in GAINS.iter().enumerate() {
        g[i] = a.load(Ordering::Relaxed);
    }
    g
}

pub fn set_preamp(db: i8) {
    let v = db.clamp(-24, 0);
    if PREAMP.swap(v, Ordering::Relaxed) != v {
        VERSION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn preamp() -> i8 {
    PREAMP.load(Ordering::Relaxed)
}

pub(crate) fn version() -> u32 {
    VERSION.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_preamp_cancels_boost() {
        assert_eq!(auto_preamp([0, 0, 0, 0, 0]), 0);
        assert_eq!(auto_preamp([6, 0, 0, 0, 0]), -6);
        assert_eq!(auto_preamp([3, 12, 5, 0, 0]), -12, "最大只压 -12dB");
        assert_eq!(auto_preamp([-3, -5, 0, 0, 0]), 0, "无抬升时不压");
    }

    #[test]
    fn preamp_modes() {
        let g = [6, 0, 0, 0, 0];
        assert_eq!(preamp_db(0, g), -6, "档位 0 是自动");
        assert_eq!(preamp_db(1, g), 0);
        assert_eq!(preamp_db(3, g), -6);
        assert_eq!(preamp_db(5, g), -12);
        assert_eq!(preamp_db(99, [2, 0, 0, 0, 0]), -2, "非法档位回退自动");
    }

    #[test]
    fn clamp_db_range() {
        assert_eq!(clamp_db(-99), MIN_DB);
        assert_eq!(clamp_db(99), MAX_DB);
        assert_eq!(clamp_db(3), 3);
    }

    /// 播放线程靠 version 判断是否需要重算滤波器系数，任何开关/增益/预放大变化都必须递增。
    #[test]
    fn version_bumps_on_change() {
        let v0 = version();
        set_gains([1, 1, 1, 1, 1]);
        let v1 = version();
        assert!(v1 > v0, "改增益必须 bump version");
        set_enabled(true);
        assert!(version() > v1, "开关必须 bump version");
        set_preamp(-6);
        assert_eq!(preamp(), -6);
        set_enabled(false);
    }
}
