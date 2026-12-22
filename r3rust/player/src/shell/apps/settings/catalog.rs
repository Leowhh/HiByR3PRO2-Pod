use super::*;
use crate::shell::{
    artwork::{variant, PAPER_IDS},
    preferences::{LOCK_PAPER_IDS, QUICK},
};
pub(super) type S = &'static str;
pub(super) const RELEASE: S = "版本说明";
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Group,
    Note,
    Change(S),
    Link(S),
    Switch(S),
    Range(S, i32, i32),
    Choice(S, &'static [S]),
    Command(S),
    Read,
    Quick,
    Chart,
    Led,
    Select(usize),
}
use Kind::*;
pub(super) struct Row {
    pub name: S,
    pub icon: S,
    pub value: String,
    pub kind: Kind,
    pub sub: String,
}
impl Row {
    fn new(name: S, icon: S, kind: Kind) -> Self {
        Self {
            name,
            icon,
            kind,
            value: String::new(),
            sub: String::new(),
        }
    }
    fn sub(mut self, s: impl Into<String>) -> Self {
        self.sub = s.into();
        self
    }
    fn val(mut self, s: impl Into<String>) -> Self {
        self.value = s.into();
        self
    }
    pub fn height(&self, page: S) -> i32 {
        // Keep the complete device summary above the home indicator.
        // The same heights drive drawing, hit testing and scroll extent.
        if page == "关于本机" {
            return match self.kind {
                Group => 40,
                _ if self.icon == "modelHero" => 125,
                _ if !self.sub.is_empty() => 81,
                Read => 66,
                _ => 68,
            };
        }
        match self.kind {
            Change(body) => 68 + 35 * body.lines().count() as i32,
            _ if self.icon == "releaseVersion" => 53,
            Group if page == RELEASE => 60,
            Group => {
                if self.name.is_empty() {
                    22
                } else {
                    45
                }
            }
            Note if self.name.contains('\n') => 84,
            Note => 57,
            Range(..) => 116,
            Quick => 210,
            Chart => 995,
            Led => 336,
            Choice("usb"|"device",_) => 76,
            Switch("led") => 106,
            _ if self.icon=="paperGrid" => 303,
            _ if self.icon=="saverHero" => 126,
            _ if self.icon=="scanHero" => 132,
            _ if self.icon=="dsdHero" => 143,
            _ if self.icon=="listenChart" => 298,
            _ if self.icon=="jack" => 114,
            _ if self.icon=="batteryMeter" => 132,
            _ if !self.sub.is_empty() && matches!(self.icon,"wavePro"|"gainPro"|"shuffle"|"player"|"rotate") => 86,
            _ if self.icon=="playTune" => 104,
            _ if !self.sub.is_empty() => 90,
            _ if matches!(self.icon,"library"|"bluetooth"|"appearance"|"wheel"|"settings"|"time"|"undo"|"lampIO"|"usbPortIO"|"battery"|"info")=>69,
            _ => 74,
        }
    }
}
fn group(s: S) -> Row {
    Row::new(s, "", Group)
}
fn note(s: S) -> Row {
    Row::new(s, "", Note)
}
// Keep the copy bound to the build it describes. Never show old notes
// under a newer version number. Lines are typeset for the 440 px card.
fn release_rows(build: &str) -> Vec<Row> {
    let version = read("LYRA OS", "releaseVersion", build);
    if build == "1.0.0.147" {
        let item = |title, body| Row::new(title, "", Change(body));
        return vec![
            version,
            group("新增"),
            item("全面屏手势", "从底边上滑回到主屏幕。\n上滑停顿，松手查看最近应用。\n沿底边左右滑动可切换应用。"),
            item("最近应用", "左右滑动浏览，轻点卡片继续使用。\n划掉「音乐」仍可继续听歌。\n划掉「正在播放」会停止播放。"),
            group("修复"),
            item("应用内返回", "侧滑返回只退到应用首页。\n从桌面打开播放页时隐藏收起键。"),
            group("优化"),
            item("滑动与返回", "轻按即可停住滚动中的列表。\n侧滑返回和控制中心可中途反拖。"),
            item("音乐播放", "轻点迷你播放条展开封面。\n快滑唱片架可一次浏览多张专辑。"),
            item("整理桌面", "拖动图标时，其他项目会让位。\n拖到屏幕边缘稍停可跨页放置。"),
            item("桌面反馈", "没有最近应用时，从底边上拉，\n桌面内容会轻轻缩小，松手回弹。"),
        ];
    }
    if build != "1.0.0.146" {
        return vec![version, note("此版本暂无更新说明。")];
    }
    let item = |title, body| Row::new(title, "", Change(body));
    vec![
        version,
        group("新增"),
        item("纯净直通", "在「播放设置」中开启，暂时绕过\n均衡器、听感调校和倍速等处理。\n关闭后恢复原设置，音量上限始终有效。"),
        item("Bit-perfect 标识", "有线播放无损音乐时，若纯净直通\n保留了原始采样率、位深和声道数，\n且软件未调节音量，播放页会显示\n此标识。蓝牙播放时不显示。"),
        item("DAC 平滑音量", "只插一副有线耳机时，在「音量与增益」\n中开启此项，暂停再播放即可生效。\n两颗 DAC 会分步调节耳机音量。"),
        item("长按音量键", "按住音量加减键约 0.4 秒后，\n每 0.1 秒调一级，松手即停。\n短按仍按你设置的步长调节。"),
        item("封面跟随壁纸", "歌曲没有内嵌封面时，自动使用与\n主屏幕壁纸搭配的黑胶唱片封面。\n六款壁纸各有一款对应设计。"),
        group("修复"),
        item("均衡器全平时的失真", "修复所有频段归零后，较响的乐段\n仍被提前压缩的问题。单独调整一个\n声道时，另一侧也不再被提前限幅。"),
        item("高采样率播放断续", "修复播放 192 kHz 音乐时，连续拖动\n控制中心音量条可能造成的断音。"),
        item("回放增益峰值保护", "读取 FLAC 和 APE 的峰值信息，\n限制可能导致削波的回放增益。\n没有峰值记录时按满幅保留余量。"),
        group("优化"),
        item("低音量播放精度", "普通模式下，16 位音源扩展到 24 位\n再调节音量，减少低音量时的舍入误差。"),
        item("自动预衰减", "同时考虑多个频段叠加后的增益和\n瞬态变化，为大动态乐段预留余量。\n手动设置的前级仍会保留。"),
        item("蓝牙重采样", "高采样率音乐转换到蓝牙耳机支持的\n采样率时，减少高频混叠。"),
        item("开机画面", "启动时显示 LYRA OS 字标和机型，\n随后渐变至锁屏或桌面。开机画面\n会跟随系统的深浅色设置。"),
    ]
}
fn go(s: S, i: S) -> Row {
    Row::new(s, i, Link(s))
}
fn act(s: S, i: S, k: S) -> Row {
    Row::new(s, i, Command(k))
}
fn sw(s: S, k: S) -> Row {
    Row::new(s, "", Switch(k))
}
fn pick(s: S, k: S, options: &'static [S]) -> Row {
    Row::new(s, "", Choice(k, options))
}
fn range(s: S, k: S, min: i32, max: i32) -> Row {
    Row::new(s, "", Range(k, min, max))
}
fn read(s: S, i: S, v: impl Into<String>) -> Row {
    Row::new(s, i, Read).val(v)
}
pub(super) const MODES: &[S] = &["顺序播放", "单曲循环", "随机播放", "列表循环"];
pub(super) const PAPERS: &[S; PAPER_IDS.len()] = &["暮光湖", "纯黑", "潮汐", "跟随唱片", "松影"];
const LOCK_PAPERS: &[S; LOCK_PAPER_IDS.len()] = &["主屏壁纸", "纯色"];
pub(super) const SAVERS:&[S]=&["关闭","时钟","正在播放","动态封面"];
pub(super) const RATES: &[S] = &["0.5×", "0.75×", "0.9×", "1×", "1.1×", "1.25×", "1.5×", "2×"];
pub(super) const SLEEP: &[S] = &[
    "关闭",
    "5 分钟",
    "10 分钟",
    "15 分钟",
    "30 分钟",
    "45 分钟",
    "60 分钟",
    "90 分钟",
];
pub(super) const PLANS: &[S] = &["本机 DAC","USB Audio","S/PDIF","蓝牙"];
/// 充电上限三档。百分比与写入规则只在 `system::charge` 里维护，这里只借用
/// 文案，避免两处各写一份映射。
pub(super) const CHARGE: &[S] = crate::system::charge::CHOICES;
pub(super) const TONE: [S; 10] = [
    "整体冷暖",
    "低频下潜",
    "低频量感",
    "声音厚度",
    "人声位置",
    "女声甜度",
    "齿音控制",
    "高频亮度",
    "瞬态轮廓",
    "空气感",
];
pub(super) const TONE_KEYS: [S; 10] = [
    "tone0", "tone1", "tone2", "tone3", "tone4", "tone5", "tone6", "tone7", "tone8", "tone9",
];
pub(super) const BAND: [S; 10] = [
    "31 Hz", "62 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz", "16 kHz",
];
pub(super) const GAIN: [S; 10] = ["g0", "g1", "g2", "g3", "g4", "g5", "g6", "g7", "g8", "g9"];
pub(super) const PAGES: &[S] = &[
    "设置",
    "播放设置",
    "输出与解码",
    "DSD 输出模式",
    "音效与声场",
    "听感调校",
    "均衡器",
    "十段均衡",
    "参数均衡",
    "声场",
    "声道平衡",
    "音量与增益",
    "播放与衔接",
    "播放界面",
    "更新音乐库",
    "曲库与备份",
    "蓝牙与网络",
    "外观与显示",
    "壁纸与图标",
    "控制中心",
    "锁定屏幕",
    "按键与转轮",
    "通用",
    "电池与关机",
    "电池状态",
    "USB 工作模式",
    "LED 指示灯",
    "日期与时间",
    "关于本机","听歌统计","屏保","显示信息",
];
// The chooser works in contiguous row indices. Only the saved wallpaper
// IDs have a gap, so convert at the menu boundary in both directions.
pub(super) fn choice_id(k: S, row: usize) -> i32 {
    match k {
        "paper" => PAPER_IDS[row],
        "lockPaper" => LOCK_PAPER_IDS[row],
        _ => row as i32,
    }
}
pub(super) fn value(h: &Shell, k: S) -> i32 {
    match k {
        "paper" => variant(h.prefs.get(k)) as i32,
        "lockPaper" => LOCK_PAPER_IDS.iter().position(|&id| id == h.prefs.get(k)).unwrap_or(0) as i32,
        "line" => i32::from(h.device.line),
        "plan" => (h.prefs.get("port")-2).clamp(0,3),
        "theme" => if h.prefs.get("autoTheme")==1{2}else{i32::from(h.th.dark)},
        "mode" => h.mode(),
        "eq" => i32::from(h.eq_on),
        "brightness" => h.brightness,
        "volume" => h.vol,
        "sleep" if h.prefs.sleep_until == 0 => 0,
        _ => h.prefs.get(k),
    }
}
pub(super) fn options(values: &[S], i: i32) -> S {
    values.get(i as usize).copied().unwrap_or(values[0])
}
pub(super) fn dsd_result(h:&Shell)->String{
    let rate=h.prefs.get("dsdRate").clamp(0,2) as usize;
    match h.prefs.get("port"){
        3=>match h.prefs.get("dsd"){
            3=>"PCM ≤ 384 kHz".into(),
            1|2 if h.prefs.get("dsdReceiver")==0=>"接收端不支持".into(),
            m @ (1|2)=>format!("{} · {} MHz",if m==1{"Native"}else{"DoP"},["2.8","5.6","11.2"][rate]),
            _=>"自动协商".into(),
        },
        4 if h.prefs.get("coax")==1 && rate==0=>"DoP · 2.8 MHz".into(),
        4=>"PCM · 88.2 kHz".into(),
        5=>"PCM".into(),
        _=>"本机自动".into(),
    }
}
pub(super) fn rows(id: S, h: &Shell) -> Vec<Row> {
    let v = |k| value(h, k);
    let on = |k| if v(k) != 0 { "开启" } else { "关闭" };
    use crate::shell::{Jacks,DacState};
    let socket=if h.device.jacks==Jacks::Both && v("dualPo")==1 {"3.5 mm · PO"}else{h.device.jacks.label()};
    let socket=if h.device.line {if h.device.jacks==Jacks::Balanced {"4.4 mm · LO"}else{"3.5 mm · LO"}}else{socket};
    let physical=if h.device.route_failed {"输出切换失败"} else if h.device.jacks==Jacks::Unknown {"检测中"}else{socket};
    let dac=match h.device.dac{
        DacState::Idle=>"播放时确认",
        DacState::Matched=>"双 DAC 已确认",
        DacState::Sent=>"芯片读回不符",
        DacState::Unreadable=>"暂无法读取",
        DacState::Failed=>"写入失败",
        DacState::External=>"外部方案",
        DacState::Waiting=>"正在应用",
    };
    let power=if h.device.usb_dac {crate::system::power::State::UsbDacNoCharge.label()}
        else if h.device.bus.intermittent {"充电反复中断"}
        else if h.device.charge_limited {"已限充"} else if h.device.charging {"充电中"} else if h.device.plugged {
        if h.device.battery==100 {"已充满"} else {"已接电源"}
    } else {"电池供电"};
    let mut result = match id {
        "设置" => vec![
            group("音乐"),
            go("播放设置", "playTune").sub("音效与声场、输出与播放行为"),
            go("曲库与备份", "library"),
            group("设备"),
            go("蓝牙与网络", "bluetooth").val(h.device.bt_devices.iter().find(|d|d.connected).map_or("",|d|d.name.as_str())),
            go("外观与显示", "appearance"),
            go("按键与转轮", "wheel"),
            go("通用", "settings"),
        ],
        "播放设置" => vec![
            go("输出与解码", if h.device.wireless.is_some(){"bluetooth"}else{"jack"}).sub(if h.device.wireless.is_some(){format!("蓝牙 · {}",h.bt_format())}else{format!("{physical} · {}",if v("nos")==1 {if h.device.dac==DacState::Matched {"NOS 已开"} else {"NOS 方案"}} else {"DSD、NOS"})}),
            group(""),
            go("音效与声场", "wavePro").sub("听感调校、均衡器与声道平衡"),
            go("音量与增益", "gainPro").sub(if h.device.wireless.is_some(){format!("蓝牙 · 数字上限 {}",h.cap())}else{format!("{} · 本地上限 {} · 回放增益", if h.device.line {"线路输出"}else if v("gain")==1 {"高增益"}else{"低增益"}, h.cap())}),
            go("播放与衔接", "shuffle").sub(format!("{} · 续播与曲间过渡", MODES[h.mode() as usize])),
            go("播放界面", "player").sub("布局、复读、倍速与点歌行为"),
            group(""),
            sw("纯净直通","pure").sub("旁路音效、回放增益和变速"),
            note("保留音量保护。关闭后恢复原调音。"),
            go("更新音乐库", "rotate").sub(format!("{}扫描 · {} 首音乐",if v("scan")==0{"自动"}else{"手动"}, h.tracks.len())),
        ],
        "输出与解码" if h.device.wireless.is_some()=>vec![
            act("蓝牙耳机","bluetooth","bt").sub(h.device.bt_devices.iter().find(|d|d.connected).map_or("",|d|d.name.as_str())),
            read("音频编码","",h.bt_format()),
            read("输出格式","","双声道 PCM"),
            note("断开蓝牙将暂停播放，恢复本机输出。")
        ],
        "输出与解码" => {
            let mut a=vec![
                read("当前接口","",if h.device.route_failed {"切换失败"}else{match h.device.jacks{
                    Jacks::Phones=>"3.5 mm",Jacks::Balanced=>"4.4 mm",Jacks::Both if v("dualPo")==1=>"3.5 mm · 双插",Jacks::Both=>"4.4 mm · 双插",_=>socket
                }}),
                Row::new("输出模式","phones",Choice("line",&["PO · 耳机","LO · 线路"])),
                go("DSD 输出模式","hiRes").val(options(&["自动","Native","DoP","PCM"],v("dsd"))),
                group("本机 DAC · 双 CS43198"),
            ];
            a.push(sw("NOS 非过采样","nos"));
            if v("nos")==1 {
                a.push(read("数字滤波器","",if h.device.dac == DacState::Matched { "NOS 已接管" } else { "NOS 方案" }));
                a.push(note("NOS 生效后接管 PCM 滤波。关闭后恢复\n上次选择的数字滤波器。"));
            }else{
                a.push(pick("数字滤波器","filter",&["快速 · 低延迟","快速 · 相位补偿","慢速 · 低延迟","慢速 · 相位补偿"]));
                a.push(note("打开 NOS 会减少 PCM 插值处理，暂停\n数字滤波设置。"));
            }
            a.push(read("芯片状态","",dac));
            if h.device.jacks==Jacks::Both {
                a.insert(2, pick("双插优先","dualPo",&["4.4 mm","3.5 mm"]));
            }
            a.push(note(if h.device.line {"LO 固定电平，拔插后恢复 PO。"}else{"拔出使用中的耳机将自动暂停。"}));
            a
        }
        "关于 NOS" => vec![
            group("本机 PCM 播放"),
            note("NOS 会减少数字插值处理。"),
            note("开启时暂停数字滤波器选择。"),
            note("关闭后恢复此前选择的滤波档。"),
            group("设备反馈"),
            note("分别读取左右 DAC 的滤波设置。"),
            note("两颗都与选择一致才显示已确认。"),
            note("插孔检测不会改变音量或增益。"),
        ],
        "DSD 输出模式" => {
            let mut a=vec![
                read("输出演示","dsdHero",dsd_result(h)),
                group(""),
                Row::new("输出选择",match v("port"){3=>"usbPortIO",4=>"hiRes",5=>"bluetooth",_=>"phones"},Choice("plan",PLANS)),
                match v("port") {
                    3 => pick("DSD 输出模式", "dsd", &["自动", "Native", "DoP", "PCM"]),
                    4 => pick("同轴传输", "coax", &["PCM", "DoP"]),
                    5 => read("蓝牙输出", "", "PCM"),
                    _ => read("DSD 输出模式", "", "本机自动"),
                },
                range("DSD 增益补偿", "dsdGain", 0, 6),
                note(match v("port"){
                    3=>"USB Audio 最高可选 DSD256，外接解码器\n需要支持所选格式。",
                    4=>"同轴仅演示 DSD64 的 DoP 模式，其余转\n为 PCM。",
                    5=>"蓝牙输出使用 PCM。",
                    _=>"本机耳机与线路输出共用 DAC 设置。"
                }),
            ];
            if v("port")==3 && matches!(v("dsd"),1|2){a.push(sw("接收端支持所选模式","dsdReceiver"))}
            a.push(note("此处仅保存方案。DSD 解码和外部数字\n传输暂未接入，不会切换实际输出。"));
            a
        }
        "关于 DSD" => vec![
            group("输出演示"),
            note("选择采样率查看预期格式。实际输出由当前\n连接决定。"),
            group("USB Audio"),
            note("Native 直接传输 DSD。DoP 使用 PCM 帧\n封装 DSD，需要解码器支持。"),
            group("本机播放"),
            note("当前版本仅保存 DSD 设置，不解码 DSD。"),
        ],
        "音效与声场" => vec![
            go("听感调校", "wavePro").val(on("tone")),
            go("均衡器", "eq").val(if h.eq_on {
                options(&["五段", "十段", "参数"], v("eqType"))
            } else {
                "关闭"
            }),
            sw("按输出记忆音效", "memory"),
            group(""),
            go("声场", "fieldPro").val(on("field")),
            go("声道平衡", "sliders").val(if v("balance") == 0 {
                "居中".into()
            } else {
                format!("{:+.1} dB", v("balance") as f32 / 2.)
            }),
            pick("声道交混", "feed", &["关闭", "低", "中", "高"]),
            note(if v("memory")==1{"切换输出时，分别记住听感、EQ 和声场。"}else{"所有输出共用当前听感、EQ 和声场。"}),
        ],
        "均衡器" => vec![
            sw("均衡器", "eq"),
            pick("当前类型", "eqType", &["五段", "十段", "参数均衡"]),
            group(""),
            act("五段均衡", "sliders", "five"),
            go("十段均衡", "eq"),
            go("参数均衡", "wavePro"),
            note("图示均衡支持至 192 kHz，更高采样率可用参数均衡。"),
        ],
        "十段均衡" => {
            let mut a = vec![sw("启用十段均衡", "ten"), act("恢复平直", "undo", "flat")];
            for i in 0..10 {
                a.push(range(BAND[i], GAIN[i], -12, 12))
            }
            a
        }
        "参数均衡" => {
            let mut a = vec![sw("启用参数均衡", "peq")];
            for (i, label) in ["频段 1", "频段 2", "频段 3", "频段 4", "频段 5"]
                .into_iter()
                .enumerate()
            {
                a.extend([
                    group(label),
                    pick("中心频率", ["hz0", "hz1", "hz2", "hz3", "hz4"][i], &BAND),
                    range("增益", ["pg0", "pg1", "pg2", "pg3", "pg4"][i], -12, 12),
                    range("Q 值", ["q0", "q1", "q2", "q3", "q4"][i], 3, 50),
                ])
            }
            a
        }
        "听感调校" => {
            let mut a = vec![
                sw("听感调校", "tone"),
                pick(
                    "试听预设",
                    "preset",
                    &[
                        "原声",
                        "低频紧实",
                        "人声靠前",
                        "清透明亮",
                        "温润耐听",
                        "自定义",
                    ],
                ),
                act("调前 / 调后", "wavePro", "compare").val(if v("tone") == 1 {
                    "调后"
                } else {
                    "调前"
                }),
                act("8 秒片段对比", "repeat", "loop").val(if h.prefs.audition.is_some() {
                    "结束试听"
                } else {
                    ""
                }),
                group("音色 · 低频 · 人声 · 细节"),
            ];
            for i in 0..10 {
                a.push(range(TONE[i], TONE_KEYS[i], -20, 20))
            }
            a
        }
        "声场" => vec![
            sw("声场扩展", "field"),
            range("立体声宽度", "width", 0, 160),
            act("恢复原始宽度", "undo", "width"),
            note("100% 为原始宽度，单声道时暂停。"),
        ],
        "声道平衡" => vec![
            range("左右平衡", "balance", -40, 40),
            act("恢复居中", "undo", "center"),
            sw("互换左右声道", "swap"),
            sw("单声道", "mono"),
            note("每格 0.5 dB，仅衰减一侧。"),
        ],
        "音量与增益" => {
            let mut a = vec![
                if h.device.wireless.is_some(){read("耳机增益","","蓝牙下停用")}else if h.device.line {read("耳机增益","","LO 下停用")}
                else {pick("耳机增益", "gain", &["低增益", "高增益"])},
                pick("回放增益", "rg", &["关闭", "音轨", "专辑"]),
                group("音量上限"),
                range("耳机最大音量", "limit", 0, 100),
                range("最大数字音量", "digital", 0, 100),
                group(""),
                sw("指定开机音量", "fixed"),
            ];
            if v("fixed") == 1 {
                a.push(range("开机音量", "boot", 0, h.cap()))
            }
            a.extend([
                if h.device.line {read("线路输出","","固定电平")} else {range("当前音量", "volume", 0, h.cap())},
                if h.device.line {note("线路输出不使用耳机增益。")}
                else {read("双 DAC 读回","",match h.device.applied_gain{
                    None=>"播放时确认",Some(true)=>"高增益",Some(false)=>"低增益"})},
                sw("DAC 平滑音量","dacVol").sub(if h.device.line || h.device.wireless.is_some() {"仅限有线耳机"}
                    else if h.playback.path_flags & crate::media::DAC_VOLUME!=0 {"双 DAC 已确认"}
                    else if h.playback.playing {"软件音量"} else {"播放时确认"}),
                note("仅限单耳机口，暂停再播放后切换。"),
                note("小幅调节渐变，静音和大幅调低直接生效。"),
                note("回放增益读取 FLAC 和 APE 标签。"),
            ]);
            a
        }
        "播放与衔接" => vec![
            Row::new("播放模式","shuffle",Choice("mode",MODES)),
            pick("断电记忆播放", "resume", &["关闭", "记住曲目", "记住位置"]),
            sw("开机自动续播", "auto"),
            group(""),
            pick("无缝与交叉淡化", "gap", &["关闭", "无缝播放", "交叉淡化"]),
            sw("播放和暂停时淡入淡出", "fade"),
            group(""),
            sw("文件夹跳曲", "folderSkip"),
            sw("专辑跳曲", "albumSkip"),
            note("起停渐变已接入，曲间过渡仅保存方案。"),
        ],
        "播放界面" => vec![
            Row::new("播放页布局","playLayout",Choice("layout",&["标准","大封面"])),
            pick("点歌后", "after", &["进入播放页", "留在曲库", "播放队列"]),
            group("播放页快捷键"),
            sw("A–B 复读", "ab"),
            sw("倍速播放", "speed"),
            note("开启后可在播放页直接设置起止点和速度。"),
            group(""),
            Row::new("播放速度","speed",Choice("rate",RATES)),
            Row::new("睡眠定时","moon",Choice("sleep",SLEEP)),
        ],
        "更新音乐库" => {
            let title=if h.scanning{"正在更新音乐库".into()}else{format!("曲库中有 {} 首",h.tracks.len())};
            let sub=if h.scanning{h.scan_job.status()}else if !h.scan_summary.is_empty(){h.scan_summary.clone()}else{"选择本机文件夹，或先刷新现有曲库。".into()};
            let mut rows=vec![read("曲库","scanHero",title).sub(sub),group("")];
            if h.scanning{
                rows.push(act("停止扫描","undo","cancelScan").sub("已收录的歌曲和收藏会保留"));
            }else{
                rows.extend([
                    pick("扫描音乐模式","scan",&["自动","手动"]),
                    act("选择文件夹","folder","folderScan").sub("整张 TF 卡"),
                    act("立即扫描","rotate","scan").sub("仅读取新增或有变化的文件"),
                    act("扫描指定目录","tick","scopedScan").sub("可跨目录多选"),
                    act("完整扫描","library","fullScan").sub("重新读取整张卡的歌曲标签"),
                    note("自动模式会在重新插卡时更新曲库。\n完整扫描保留歌单、收藏和播放记录。")
                ]);
            }
            rows
        },
        "曲库与备份" => vec![
            group("本地音乐"),
            act("浏览文件", "folder", "files"),
            go("更新音乐库", "rotate"),
            act("本机曲目", "storage", "library").val(format!("{} 首", h.tracks.len())),
            group("个人资料"),
            act("备份资料", "cloud4", "backup"),
            act("恢复资料", "undo", "restore"),
            note("备份包含布局、歌单、收藏、评分、书签和预\n设。音频文件单独保留。"),
            group("音乐资料"),
            act("自建歌单", "libraryStack", "lists"),
            go("听歌统计","wavePro"),
        ],
        "蓝牙与网络" => vec![
            act("蓝牙","bluetooth","bt").val(h.device.bt_devices.iter().find(|d|d.connected).map_or(if h.device.bt_up {"未连接"}else{"关闭"},|d|d.name.as_str())),
            act("Wi-Fi", "wifi", "wifi").val(if h.device.wifi_up { "开启" } else { "关闭" }),
        ],
        "外观与显示" => vec![
            go("壁纸与图标", "homeIcon").val(options(PAPERS,v("paper"))),
            Row::new("深浅模式","moon",Choice("theme",&["浅色","深色","自动"])),
            Row::new("强调色","brush",Choice("accent",&["日落橙","海蓝","薄荷绿","莓果红"])),
            group(""),
            go("控制中心", "panelPro"),
            go("锁定屏幕", "lock"),
            go("屏保","photo").val(options(SAVERS,v("saver"))),
            group("屏幕"),
            Row::new("亮度","sun",Range("brightness",5,100)),
            pick(
                "自动熄屏",
                "screen",
                &["常亮", "15 秒", "30 秒", "1 分钟", "3 分钟", "5 分钟"],
            ),
            sw("播放界面常亮","smartAwake"),
            note("仅在播放页播放时保持亮屏。"),
        ],
        "屏保" => {
            let mut list=vec![
                act(if v("saver")==0{"时钟"}else{options(SAVERS,v("saver"))},"saverHero","previewSaver").val("预览"),
                group(""),
                pick("屏保样式","saver",SAVERS),
                note(if v("screen")==0{"屏幕常亮时，静置 30 秒后显示。轻点屏幕即可\n返回。"}else{"熄屏前短暂显示，轻点即可返回。"}),
            ];
            if v("saver")==3{
                list.extend([group("动态封面"),
                    act("选择照片","photo","photos").val(if h.prefs.photos.is_empty(){String::new()}else{format!("{} 张",h.prefs.photos.len())}),
                    note("最多 16 张 JPG 或 PNG，建议 320 × 480。\n未选择时轮播曲库封面。")]);
            }
            list.push(pick("自动熄屏","screen",&["常亮","15 秒","30 秒","1 分钟","3 分钟","5 分钟"]));
            list
        },
        "壁纸与图标" => vec![
            act("壁纸预览","paperGrid","pickPaper"),
            Row::new("壁纸","photo",Choice("paper",PAPERS)),
            pick("图标材质", "glass", &["彩色玻璃", "透明玻璃", "纯色"]),
        ],
        "锁定屏幕" => vec![
            sw("唤醒时锁屏", "lock"),
            sw("显示播放卡片", "card"),
            pick("锁屏壁纸", "lockPaper", LOCK_PAPERS),
            group(""),
            sw("双击唤醒","wakeDouble"),
            note(if h.prefs.get("wakeDouble") == 1 {
                "熄屏后，在同一位置轻点两次亮屏。"
            } else {
                "触摸不会亮屏。按电源键可亮屏。"
            }),
        ],
        "控制中心" => vec![
            group("点按替换，拖动换位"),
            Row::new("", "", Quick),
            group(""),
            sw("从底角上拉", "corners"),
            note("默认从屏幕顶部下拉。开启后也可从\n任一底角上拉，底部中间仍可回主屏。"),
            act("恢复默认按钮", "undo", "resetQuick"),
        ],
        "按键与转轮" => vec![
            group("机身按键"),
            pick("长按播放键","holdStyle",&["快捷菜单","收藏或取消收藏","均衡器","睡眠定时"]),
            pick("短按音量步进", "step", &["1 级", "2 级", "5 级"]),
            note("长按音量键逐级调节，松手停止。"),
            sw("熄屏音量保护", "guard"),
            sw("锁屏时停用切歌和播放键", "keylock"),
            note(if v("guard")==1{"熄屏时，连按两次音量键再调节。"}else{"长按播放键约 0.7 秒，松开执行。"}),
            group("耳机"),
            sw("耳机线控", "remote"),
            read("线控状态","remoteIO",if !h.device.wired_keys {"未检测到驱动"}
                 else if v("remote")!=1 {"已关闭"}
                 else if matches!(h.device.jacks,Jacks::Phones|Jacks::Both) {"已就绪"}
                 else {"请插入 3.5 mm"}),
            note("支持播放、切歌和音量，遵循锁屏设置。"),
            group("iPod 模式"),
            act("进入 iPod 模式", "wheel", "wheel"),
            pick("转轮灵敏度", "sense", &["标准", "舒缓", "灵敏"]),
        ],
        "通用" => vec![
            go("USB 工作模式", "usbPortIO").val(options(&["自动", "设备", "OTG"], v("usb"))),
            go("LED 指示灯", "lampIO").val(h.lamp_note()),
            group(""),
            go("电池与关机", "battery").val(format!("{}%", h.device.battery)),
            go("日期与时间", "time"),
            group(""),
            go("关于本机", "info").val("R3 Pro II"),
            act("还原设置", "undo", "reset"),
        ],
        "USB 工作模式" => {
            let mut a=vec![
                pick("工作模式", "usb", &["自动", "设备", "OTG"]),
                note(match v("usb"){
                    1=>"设备模式偏好 · 连接电脑或手机",
                    2=>"OTG 模式偏好 · 连接外部存储",
                    _=>"自动识别连接方向 · 仅保存偏好"
                }),
                Row::new("USB-C","usbPortIO",Link("USB 连接状态"))
                    .sub(format!("{} · {}",h.device.bus.function(),if h.device.plugged{power}else{"未接电"}))
                    .val(h.device.bus.role.label()),
            ];
            if v("usb")!=2 {
                a.push(group("连接电脑或手机时"));
                a.push(pick("连接电脑或手机","device",&["文件传输","USB DAC"]));
                if v("device")==1 {
                    a.push(group("USB DAC · UAC2 偏好"));
                    a.push(sw("USB 充电","usbCharge"));
                    a.push(sw("USB DAC feedback","feedback"));
                }
            }
            if v("usb")!=1 {
                a.push(group("外部存储"));
                a.push(act("浏览 OTG 文件","folder","files"));
            }
            a.push(note("仅保存偏好，不切换驱动或中断 ADB。"));
            a
        }
        "USB 连接状态" => vec![
            read("USB-C 供电","usbPortIO", if h.device.plugged {power} else {"未接入"}),
            read("当前角色","",h.device.bus.role.label()),
            read("连接功能","",h.device.bus.function()),
            read("外部存储","folder",if h.device.bus.otg_disk{"已挂载"}else{"未挂载"}),
            go("电池状态","battery"),
            note("以上是当前连接读数。偏好设置暂不\n切换 USB 角色，也不会关闭 ADB。"),
        ],
        "LED 指示灯" => vec![
            sw("电源键指示灯", "led").sub(h.lamp_note()),
            group(if v("led")==1{"点按试亮 · 再点恢复"}else{"开启指示灯后可试亮"}),
            Row::new("", "", Led),
            note(if v("led")==1 {"充电优先显示红色呼吸灯。熄屏播放时，\n灯色跟随音源。试亮 4.2 秒后自动恢复。"}else{"已关闭，充电时也不亮。"}),
        ],
        "电池与关机" => vec![
            go("电池状态","batteryMeter").val(power),
            go("电量统计", "usageIO"),
            sw("电量百分比", "percentage"),
            group(""),
            sw("浅待机","standby"),
            Row::new("充电上限","battery",Choice("chargeLimit",CHARGE)),
            Row::new("省电关机","battery",Choice("off",&["关闭","5 分钟","10 分钟","15 分钟","30 分钟","60 分钟"])),
            Row::new("睡眠定时","moon",Choice("sleep",SLEEP)),
            note(if v("standby")==1 {"熄屏且无播放两分钟后进入浅待机，按电源键或\n触摸即返回。暂停且未接电时空闲到期提示关机。"}else {"浅待机已关闭。暂停且未接电时空闲到期\n提示关机，睡眠定时只执行一次。"}),
            if crate::system::charge::percent(v("chargeLimit"))==0 {
                note("充电上限只限制充电，不影响 USB 连接与 ADB。")
            } else {
                note("充到上限即停，降回上限下 3% 才恢复；拔线\n立即恢复。芯片温度过高也会暂停充电。")
            },
            act("关机", "power", "power"),
        ],
        "电池状态" => vec![
            read("当前电量","battery",format!("{}%",h.device.battery)),
            read("供电状态","usbPortIO",power),
            read("充电上限","",crate::system::charge::brief(
                crate::system::charge::percent(v("chargeLimit")),h.device.charge_limited)),
            read("供电协商","usbPortIO",h.device.pd_line.clone()),
            read("PD 契约","",if h.device.pd_ok {"已建立"} else {"未建立"}),
            read("USB 输入","",match (h.device.bus.suspended,h.device.bus.mv){
                (Some(true),_)=>"已暂停".into(),
                (_,Some(mv))=>format!("{}.{:02} V",mv/1000,(mv%1000)/10),
                _=>"—".into()
            }),
            read("充电电流","",h.device.bus.charge_ma.map_or_else(||"—".into(),|ma|format!("{ma} mA"))),
            group("电池读数"),
            read("电压","",if h.device.voltage_mv>0 {format!("{}.{:03} V",h.device.voltage_mv/1000,h.device.voltage_mv%1000)} else {"暂无读数".into()}),
            read("充电芯片温度","",if (-500..=1000).contains(&h.device.temp_c) {format!("{:.1} °C",h.device.temp_c as f32/10.)}else{"暂无读数".into()}),
            group(""),
            go("电量统计","usageIO"),
        ],
        "听歌统计" => vec![
            group("最近七天"),
            Row::new("今日聆听","listenChart",Read),
            read("七日合计","clock",format!("{} 分钟",h.prefs.listening.iter().sum::<u32>()/60000)),
            read("日均聆听","wavePro",format!("{} 分钟",h.prefs.listening.iter().sum::<u32>()/420000)),
            note("按实际播放时长统计，暂停时停止计时。"),
        ],
        "电量统计" => vec![
            group("每日用量"),
            Row::new("", "", Chart),
        ],
        "统计说明" => vec![
            group("电量"),
            note("按相邻小时的电量下降值累计。\n缺少采样的时段留空，充电小时标绿。"),
            note("中途充过电时，全天用量可能超过 100%。"),
            group("播放与系统"),
            note("亮屏使用包括亮屏播放和亮屏未播放。\n熄屏播放只记录关屏后播放的时间。"),
            note("时长占比按记录时间计算，\n不代表各项实际耗电量。"),
            group("查看记录"),
            note("左右拖动选择日期或小时。\n再次点按同一小时可返回全天。"),
        ],
        "日期与时间" => vec![
            read("本地时间", "clock", h.clock_label()).sub(&h.device.date_line),
            pick("时区","zone4",crate::shell::zones::CITIES),
            read("硬件时钟","",if h.device.bus.rtc {"已用于开机校时"} else {"未确认"}),
            sw("24 小时制", "clock24"),
        ],
        "关于本机" => vec![
            Row::new("LYRA OS","modelHero",Link(RELEASE)).val(format!("R3 Pro II   ·   {}",h.device.build)),
            group("硬件"),
            read("DAC 芯片", "dacChip", "CS43198 × 2"),
            read("CPU 型号", "cpuChip", "君正 X1600E"),
            group("显示与系统"),
            Row::new("320 × 480","sun",Link("显示信息")).sub("3.2 英寸 · 约 177 PPI"),
            act("设备信息", "info", "about").sub("内核、内存与序列号"),
            act("存储", "storage", "storage"),
        ],
        RELEASE => release_rows(&h.device.build),
        "显示信息"=>vec![
            read("屏幕尺寸","sun","3.2 英寸"),
            read("显示区域","","46 × 69 mm"),
            read("设计分辨率","","320 × 480"),
            read("设计像素密度","","约 177 PPI"),
            group("系统"),
            read("帧缓冲","","480 × 720"),
        ],
        _ => vec![],
    };
    for r in &mut result {
        match r.kind {
            Choice("sleep",_) if h.prefs.sleep_end=>r.value="本曲结束".into(),
            Choice("sleep",_) if h.prefs.sleeping()=>r.value=format!("{} 分钟",h.prefs.get("sleepMin")),
            Choice(k, vs) => r.value = options(vs, v(k)).into(),
            Range(k, _, _) => {
                let n = v(k);
                r.value = if k == "balance" {
                    format!("{:+.1} dB", n as f32 / 2.)
                } else if k.starts_with('q') {
                    format!("{:.1}", n as f32 / 10.)
                } else if k == "width" {
                    format!("{n}%")
                } else if k=="dsdGain"&&n==0 {
                    "0 dB".into()
                } else if GAIN.contains(&k) || k.starts_with("pg") || k == "dsdGain" {
                    format!("{n:+} dB")
                } else {
                    n.to_string()
                }
            }
            _ => {}
        }
    }
    result
}
pub(super) fn quick_rows() -> Vec<Row> {
    QUICK
        .iter()
        .enumerate()
        .map(|(i, (s, ic))| Row::new(s, ic, Select(i)))
        .collect()
}
