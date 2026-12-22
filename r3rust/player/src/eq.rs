//! 均衡器的共享设置：5 段增益、开关和预设表。
//!
//! 这里只有数据和原子量，不带任何链接期依赖——预览工具
//! （`src/bin/render.rs`）会连同 shell 一起引入本文件，所以 DSP 与 FFI
//! 都放在 `audio.rs` 里，C 侧实现见 `r3eq/r3_eq.c`。
//!
//! 数据流：设置页 → `Action::Eq` → 主循环写入这里的原子量 →
//! 播放线程每次写 PCM 前后比对 `version()` 决定是否重算滤波器系数。

#[path="studio.rs"] pub mod studio;
use studio::{Param,Voice};
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU32, Ordering};

pub const BANDS: usize = 5;
/// Validated native-rate budget on R3 Pro II for graphic EQ.
pub const GRAPHIC_MAX_HZ: u32 = 192_000;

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
    VERSION.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_bypasses_even_monitor_and_preserves_the_draft() {
        let p=Profile::new(|k| match k {"rate"=>7,"rg"=>2,"fade"|"pure"|"tone"|"mono"|"dacVol"=>1,_=>0});
        let draft=Monitor(Profile{pure:false,..p},true,[6;5],-6);
        let saved=Monitor(p,true,[2;5],-3);
        let Monitor(clean,on,g,pre)=effective(saved,Some(draft));
        assert!(clean.pure && clean.dac_volume && !on && !clean.fade);
        assert_eq!(clean.bands(48000,on,g,pre).1,0);
        assert_eq!((clean.speed,clean.rg,clean.matrix),(100,0,[32768,0,0,32768]));
        assert!(effective(draft,Some(draft))==draft);
    }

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

// Control thread publishes a complete DSP profile. PCM threads take a copy only
// on a version change and never hold the mutex while processing samples.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Profile {
    pub pure: bool,
    pub dac_volume: bool,
    pub manual: bool,
    pub kind: i32,
    pub studio:Option<Param>,
    pub voice:Option<Voice>,
    pub detailed_graphic:bool,
    pub graph_trim:i32,
    pub voice_trim:i32,
    pub param_trim:i32,
    pub graphic: [i32; 10],
    pub param: [(i32, i32, i32); 5],
    pub tone: [i32; 10],
    pub matrix: [i32; 4],
    pub speed: usize,
    pub fade: bool,
    pub rg: usize,
}
pub const HZ: [i32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
// Temporary monitoring is deliberately separate from the profile saved on
// disk. Even a clock/battery write during A/B must not persist the draft.
#[derive(Clone,Copy,PartialEq)]
pub struct Monitor(pub Profile,pub bool,pub [i8;5],pub i8);
static MONITOR:std::sync::Mutex<Option<Monitor>>=std::sync::Mutex::new(None);
pub fn monitor(m:Option<Monitor>){
    let mut slot=MONITOR.lock().unwrap_or_else(|e|e.into_inner());
    if *slot!=m{*slot=m;VERSION.fetch_add(1,Ordering::Release);}
}
pub fn monitoring()->bool { MONITOR.lock().unwrap_or_else(|e|e.into_inner()).is_some() }
static MANUAL: AtomicBool = AtomicBool::new(false);
pub fn set_manual(manual:bool) {
    if MANUAL.swap(manual,Ordering::Release)!=manual { VERSION.fetch_add(1,Ordering::Release); }
}
fn effective(saved:Monitor, temp:Option<Monitor>)->Monitor {
    if saved.0.pure {
        return Monitor(Profile { pure:true, dac_volume:saved.0.dac_volume, speed:100,
            matrix:[32768,0,0,32768], ..Profile::default() },false,[0;5],0);
    }
    temp.unwrap_or(saved)
}
pub fn active()->Monitor {
    let temp=*MONITOR.lock().unwrap_or_else(|e|e.into_inner());
    let mut p=profile();
    p.manual=MANUAL.load(Ordering::Acquire);
    effective(Monitor(p,enabled(),gains(),preamp()),temp)
}
static PROFILE: std::sync::Mutex<Option<Profile>> = std::sync::Mutex::new(None);
pub fn publish(p: Profile) {
    let mut m = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
    if *m != Some(p) {
        *m = Some(p);
        VERSION.fetch_add(1, Ordering::Release);
    }
}
pub fn profile() -> Profile {
    PROFILE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or(Profile {
            matrix: [32768, 0, 0, 32768],
            speed: 100,
            ..Default::default()
        })
}
impl Profile {
    pub fn new(v: impl Fn(&str) -> i32) -> Self {
        let mut p = Self {
            pure: v("pure")==1,
            dac_volume: v("dacVol")==1,
            kind: v("eqType"),
            ..Self::default()
        };
        if v("labCount")>=10 && p.kind==2{
            p.studio=Some(Param::read(&v));
            p.param_trim=v("labAuto").clamp(-240,0);
        }
        if v("labVoice")==1 && v("tone")==1{
            p.voice=Some(Voice::read(&v));
            p.voice_trim=v("labCut").clamp(-240,0);
        }
        if v("labGraphic")==1 && p.kind==1{
            p.detailed_graphic=true;
            p.graphic=studio::graphic(&v).map(|g|g*100);
            p.graph_trim=v("labTenCut").clamp(-240,0);
        }
        for i in 0..10 {
            if !p.detailed_graphic { p.graphic[i] = v(&format!("g{i}")).clamp(-12, 12) * 1000; }
            if v("tone") == 1 && p.voice.is_none() {
                p.tone[i] = v(&format!("tone{i}")).clamp(-20, 20) * 250
            }
        }
        for i in 0..5 {
            p.param[i] = (
                HZ[v(&format!("hz{i}")).clamp(0, 9) as usize],
                v(&format!("pg{i}")).clamp(-12, 12) * 1000,
                v(&format!("q{i}")).clamp(3, 50),
            )
        }
        let width = if v("mono") == 1 {
            0
        } else if v("field") == 1 {
            v("width").clamp(0, 200)
        } else {
            100
        };
        let width = width * [100, 88, 75, 62][v("feed").clamp(0, 3) as usize] / 100;
        let scale = if width > 100 { width } else { 100 };
        let a = 16384 * (100 + width) / scale;
        let b = 16384 * (100 - width) / scale;
        let mut m = if v("swap") == 1 {
            [b, a, a, b]
        } else {
            [a, b, b, a]
        };
        let balance = v("balance").clamp(-40, 40);
        // 0.5 dB attenuation per step, Q15. Never amplify the opposite side.
        for _ in 0..balance.abs() {
            let j = if balance > 0 { 0 } else { 2 };
            for n in &mut m[j..j + 2] {
                *n = *n * 30935 / 32768
            }
        }
        p.matrix = m;
        p.fade = v("fade") == 1;
        p.speed = [50, 75, 90, 100, 110, 125, 150, 200][v("rate").clamp(0, 7) as usize];
        p.rg = v("rg").clamp(0, 2) as usize;
        p
    }
    pub fn bands(
        &self,
        rate: u32,
        on: bool,
        g: [i8; 5],
        pre: i8,
    ) -> ([(i32, i32, i32); 46], usize, i32) {
        let mut a = [(0, 0, 0); 46];
        let mut n = 0;
        let mut cut = 0;
        if on && rate != 0 && (self.kind == 2 || rate <= GRAPHIC_MAX_HZ) {
            match self.kind {
                2 if self.studio.is_some()=>{
                    let p=self.studio.unwrap();n=p.count;
                    for (dst,b) in a.iter_mut().zip(p.filters()) { *dst=b.encode(); }
                }
                1 if self.detailed_graphic=>{
                    n=10;
                    for i in 0..10{a[i]=(studio::FREQ[i],self.graphic[i],10141);}
                }
                1 => {
                    n = 10;
                    for i in 0..10 {
                        a[i] = (
                            HZ[i],
                            self.graphic[i],
                            if i == 0 {
                                -1
                            } else if i == 9 {
                                -2
                            } else {
                                14
                            },
                        )
                    }
                }
                2 => {
                    n = 5;
                    a[..5].copy_from_slice(&self.param)
                }
                _ => {
                    n = 5;
                    for i in 0..5 {
                        a[i] = (
                            BAND_HZ[i] as i32,
                            g[i] as i32 * 1000,
                            if i == 0 {
                                -1
                            } else if i == 4 {
                                -2
                            } else {
                                0
                            },
                        )
                    }
                }
            }
            cut = if self.kind==2 && self.studio.is_some(){
                self.studio.unwrap().trim.unwrap_or(self.param_trim)*100
            }else if self.kind==1 && self.detailed_graphic {
                self.graph_trim*100
            }else if self.kind == 0 {
                pre as i32 * 1000
            } else {
                -a[..n].iter().map(|t| t.1).max().unwrap_or(0).max(0)
            };
        }
        if let Some(v)=self.voice{
            if v.axes.iter().any(|x|*x!=0) {
                for b in v.filters(){a[n]=b.encode();n+=1;}
                cut+=self.voice_trim*100;
            }
        }
        if self.voice.is_none() && self.tone.iter().any(|v| *v != 0) {
            for (i, hz) in [320, 45, 105, 460, 1400, 3000, 6400, 8200, 4300, 13500]
                .into_iter()
                .enumerate()
            {
                let gain = self.tone[i] * if i == 6 { -1 } else { 1 };
                cut -= gain.max(0);
                a[n] = (
                    hz,
                    gain,
                    if i == 1 {
                        -1
                    } else if i == 9 {
                        -2
                    } else {
                        12
                    },
                );
                n += 1;
            }
        }
        (a, n, cut.max(-24000))
    }
}
