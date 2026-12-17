use super::draw::Ink;
use super::*;
use Event::{Back, Stay};
#[derive(Clone, Copy)]
enum Op {
    Open(Popup),
    ApplyVoice(usize),
    SetDepth(i32),
    Custom(usize),
    Name,
    RemoveVoice(usize),
    Store(usize),
    Undo,
    Transfer,
    Preset(usize),
    SetPre(usize),
    Output,
    SetKind(i32),
    SetSide(i32),
    Point(usize),
    Resize(usize),
    AutoTrim,
    Reset,
    Quit(bool, Option<Mode>),
    Close,
    Text,
    Bank(usize),
    WriteEq(usize),
    DeleteEq(usize),
    AddBand(i32),
}
use Op::*;
struct Item {
    label: String,
    icon: S,
    selected: bool,
    op: Op,
}
fn row(label: impl Into<String>, icon: S, selected: bool, op: Op) -> Item {
    Item {
        label: label.into(),
        icon,
        selected,
        op,
    }
}
fn entry(name: S, ic: S, p: Popup) -> Item {
    row(name, ic, false, Open(p))
}
fn note(s: impl Into<String>) -> Item {
    row(s, "", false, Text)
}
impl Adjust {
    pub(super) fn bounds(self) -> (i32, i32) {
        match self {
            Self::Freq => (20, 20000),
            Self::Q => (10, 1600),
            Self::Gain => (-240, 240),
            Self::Trim => (-240, 0),
            Self::Axis(_) => (-100, 100),
            Self::Level(_) => (-120, 120),
        }
    }
    fn label(self) -> String {
        match self {
            Self::Freq => "频率".into(),
            Self::Q => "Q 值".into(),
            Self::Gain => "增益".into(),
            Self::Trim => "预放大".into(),
            Self::Axis(i) => AXES[i].0.into(),
            Self::Level(i) => format!("{} Hz · 增益", eq::studio::FREQ[i]),
        }
    }
    fn value(self, v: i32) -> String {
        match self {
            Self::Freq => format!("{v} Hz"),
            Self::Q => format!("{:.2}", v as f32 / 100.),
            Self::Axis(_) => signed(v),
            _ => format!("{:.1} dB", v as f32 / 10.),
        }
    }
}
impl Lab {
    pub(super) fn open_fine(&mut self, a: Adjust) {
        let b = self.draft.bands[self.point];
        self.fine = match a {
            Adjust::Axis(i) => self.voice.axes[i],
            Adjust::Level(i) => self.ten[i],
            Adjust::Trim => self.draft.trim.unwrap_or(self.curve.borrow().trim()),
            Adjust::Freq => b.hz,
            Adjust::Gain => b.gain,
            Adjust::Q => b.q,
        };
        self.panel(Popup::Fine(a));
    }
    fn items(&self, h: &Shell) -> (String, Vec<Item>) {
        use Popup as P;
        let b = self.draft.bands[self.point];
        let p = &h.prefs;
        let mut items = vec![];
        let title = match self.popup {
            P::Menu => match self.mode {
                Voice => {
                    items.extend([
                        row("存为个人预设", "plus", false, Name),
                        row("转到 PEQ 微调", "sliders", false, Transfer),
                        entry("听感预设", "wavePro", P::Voices),
                        entry("调节幅度", "speaker", P::Depth),
                        entry("关于曲线与试听", "info", P::VoiceInfo),
                    ]);
                    if self.undo.is_some() {
                        items.push(row("撤销上次切换", "undo", false, Undo))
                    }
                    items.push(row("重置全部听感", "rotate", false, Reset));
                    "听感调校"
                }
                Param => {
                    items.extend([
                        entry("我的参数预设", "folder", P::EqBanks),
                        entry("保存当前草稿", "plus", P::SaveEq),
                        entry("选择频段", "eq", P::Bands),
                        entry("调整频段数量", "sliders", P::Count),
                        entry("预放大", "speaker", P::Trim),
                        row("重置为平直", "rotate", false, Reset),
                        entry("关于试听", "info", P::Details),
                    ]);
                    "参数均衡"
                }
                _ => {
                    items.push(row("输出与解码", "phones", false, Output));
                    if self.mode == Ten {
                        items.push(entry("选择预设", "wavePro", P::Graphic))
                    } else {
                        items.push(entry("预放大", "speaker", P::Preamp))
                    }
                    items.extend([
                        row("恢复平直", "undo", false, Reset),
                        entry("关于图示均衡", "info", P::Details),
                    ]);
                    if self.mode == Ten {
                        "十段均衡"
                    } else {
                        "五段均衡"
                    }
                }
            },
            P::Voices => {
                for (i, (name, values)) in VOICES.iter().enumerate() {
                    items.push(row(
                        *name,
                        "curve",
                        self.voice.depth == 1 && *values == self.voice.axes,
                        ApplyVoice(i),
                    ))
                }
                items.push(row("保存当前调校", "plus", false, Name));
                for i in 0..SLOTS {
                    if let Some((name, v)) = personal(p, i) {
                        items.push(row(name, "folder", self.voice == v, Custom(i)));
                    }
                }
                "听感预设"
            }
            P::Personal(i) => {
                if let Some((name, _)) = personal(p, i) {
                    items.push(note(name));
                    items.push(row("载入预设", "tick", false, Custom(i)));
                    items.push(entry("删除预设", "erase", P::Remove(i)));
                }
                "个人预设"
            }
            P::Remove(i) => {
                items.extend([
                    row("删除预设", "erase", false, RemoveVoice(i)),
                    row("取消", "", false, Close),
                ]);
                "确认删除预设？"
            }
            P::Overwrite(i) => {
                items.extend([
                    row("替换同名预设", "tick", false, Store(i)),
                    row("取消", "", false, Close),
                ]);
                "已有同名预设"
            }
            P::Depth => {
                for (i, name) in ["轻微 · 50%", "标准 · 100%", "明显 · 145%"]
                    .iter()
                    .enumerate()
                {
                    items.push(row(
                        *name,
                        "",
                        self.voice.depth == i as i32,
                        SetDepth(i as i32),
                    ))
                }
                "调节幅度"
            }
            P::VoiceInfo => {
                items.push(note(format!("自动预衰减　{} dB", db(self.trim(h)))));
                items.extend([
                    note("曲线显示静态频响，起音随音乐变化。"),
                    note("调前暂时旁路听感，保留原有均衡。"),
                    note("开启循环后，切换对比从同一秒开始。"),
                    note("点按参数名称可以微调。"),
                ]);
                "曲线与试听"
            }
            P::Graphic => {
                for (i, (name, v)) in BANKS.iter().enumerate() {
                    items.push(row(*name, "curve", *v == self.ten, Preset(i)))
                }
                "十段均衡预设"
            }
            P::Preamp => {
                for (i, name) in PREAMP.iter().enumerate() {
                    items.push(row(*name, "", self.pre == i, SetPre(i)))
                }
                "预放大"
            }
            P::Filters => {
                for (i, name) in SHAPE.iter().enumerate() {
                    items.push(row(*name, "", b.kind == i as i32, SetKind(i as i32)))
                }
                "滤波器类型"
            }
            P::Sides => {
                for (i, name) in SIDE.iter().enumerate() {
                    items.push(row(*name, "", b.side == i as i32, SetSide(i as i32)))
                }
                "作用声道"
            }
            P::Bands => {
                items.push(entry("调整频段数量", "sliders", P::Count));
                for (j, b) in self.draft.filters().iter().enumerate() {
                    items.push(row(
                        format!(
                            "{:02}　{} Hz　{}　{}",
                            j + 1,
                            b.hz,
                            SIDE[b.side as usize],
                            if b.on {
                                format!("{} dB", db(b.gain))
                            } else {
                                "旁路".into()
                            }
                        ),
                        "",
                        self.point == j,
                        Point(j),
                    ))
                }
                "选择频段"
            }
            P::Count => {
                let n = self.draft.count;
                if n < MAX {
                    items.push(row("增加一段", "plus", false, AddBand(1)))
                }
                if n > 10 {
                    items.push(row("移除末段", "minusCircle", false, AddBand(-1)))
                }
                for j in [10, 15, 20, 25, 30] {
                    items.push(row(format!("{j} 段"), "", j == n, Resize(j)))
                }
                "频段数量"
            }
            P::Trim => {
                items.push(row(
                    format!("自动　{} dB", db(self.trim(h))),
                    "",
                    self.draft.trim.is_none(),
                    AutoTrim,
                ));
                items.push(row(
                    "手动调整",
                    "",
                    self.draft.trim.is_some(),
                    Open(P::Fine(Adjust::Trim)),
                ));
                items.push(note("保留音量余量，降低叠加产生的削波。"));
                "预放大"
            }
            P::Details => {
                if self.mode == Param {
                    items.extend([
                        note("拖动节点改变频率和增益。"),
                        note("点按底部数值可精调频率、增益和 Q。"),
                        note("蓝色曲线为右声道，试听不保存。"),
                        note("点按应用后保存并切换到参数均衡。"),
                    ])
                } else {
                    items.push(note("五段与十段图示均衡支持至 192 kHz。"));
                    items.push(note("拖动滑块可试听，松手后保存。"));
                    if self.mode == Ten {
                        items.push(note(format!("自动预衰减　{} dB", db(self.trim(h)))))
                    }
                }
                "关于均衡器"
            }
            P::Leave(to) => {
                items.extend([
                    row("应用更改", "tick", false, Quit(true, to)),
                    row("放弃草稿", "undo", false, Quit(false, to)),
                    row("继续编辑", "sliders", false, Close),
                ]);
                "应用参数均衡的更改？"
            }
            P::EqBanks | P::SaveEq => {
                let save = self.popup == P::SaveEq;
                for j in 0..6 {
                    let n = p.get(&format!("e{j}_labCount"));
                    let label = if n == 0 {
                        "空闲".into()
                    } else {
                        format!("{n} 段")
                    };
                    if save || n > 0 {
                        items.push(row(
                            format!("预设 {}　{label}", j + 1),
                            "sliders",
                            false,
                            if save { WriteEq(j) } else { Bank(j) },
                        ))
                    }
                }
                if items.is_empty() {
                    items.push(entry("保存当前草稿", "plus", P::SaveEq))
                }
                if save {
                    "保存到预设"
                } else {
                    "我的参数预设"
                }
            }
            P::ReplaceEq(j) => {
                items.extend([
                    row("替换预设", "tick", false, WriteEq(j)),
                    row("取消", "", false, Close),
                ]);
                "覆盖原有参数预设？"
            }
            P::EraseEq(j) => {
                items.extend([
                    row("删除此预设", "erase", false, DeleteEq(j)),
                    row("取消", "", false, Close),
                ]);
                "删除参数预设？"
            }
            P::None | P::Fine(_) => "",
        };
        (title.into(), items)
    }
    pub(super) fn panel_top(&self, h: &Shell) -> i32 {
        if matches!(self.popup, Popup::Fine(_)) {
            return 288;
        }
        (720 - 108 - self.items(h).1.len() as i32 * 76).max(77)
    }
    pub(super) fn panel_max(&self, h: &Shell) -> i32 {
        (self.items(h).1.len() as i32 * 76 + 108 - 643).max(0)
    }
    pub(super) fn draw_panel(&self, h: &Shell, k: &mut Ink) {
        let y = self.panel_top(h);
        k.c.dim_rect(0, 0, W, H, 145);
        k.pill(0, y, W, H - y + 42, 35, k.card);
        k.c.line(418, y + 35, 434, y + 51, 3, k.fg);
        k.c.line(434, y + 35, 418, y + 51, 3, k.fg);
        k.c.rect(25, y + 86, 430, 1, k.edge);
        if let Popup::Fine(a) = self.popup {
            k.heavy(29, y + 43, &a.label(), 31, k.fg);
            let (lo, hi) = a.bounds();
            k.title(240, 427, &a.value(self.fine), 42, k.fg);
            let x = 48
                + if a == Adjust::Freq {
                    position(self.fine, 384)
                } else {
                    384 * (self.fine - lo) / (hi - lo)
                };
            k.pill(48, 495, 384, 10, 5, k.button);
            k.c.rect(48, 495, x - 48, 10, k.hot);
            k.c.circle_aa(x, 500, 17, k.fg);
            let step = if a == Adjust::Freq { 100 } else { 10 };
            for (j, v) in [-step, -1, 1, step].iter().enumerate() {
                let x = 22 + 110 * j as i32;
                k.pill(x, 547, 102, 60, 16, k.button);
                let label = match a {
                    Adjust::Axis(_) | Adjust::Freq => signed(*v),
                    Adjust::Q => format!("{:+.2}", *v as f32 / 100.),
                    _ => db(*v),
                };
                k.center(x + 51, 577, &label, 26, k.fg);
            }
            k.pill(22, 628, 209, 65, 25, k.button);
            k.center(126, 660, "取消", 29, k.fg);
            k.pill(244, 628, 214, 65, 25, k.fg);
            k.title(351, 660, "完成", 29, k.bg);
            return;
        }
        let (title, items) = self.items(h);
        k.heavy(29, y + 43, &title, 31, k.fg);
        k.c.set_clip(0, y + 88, W, H - y - 111);
        for (i, r) in items.iter().enumerate() {
            let cy = y + 125 + i as i32 * 76 - self.offset;
            if cy + 38 < y + 88 || cy > H + 15 {
                continue;
            }
            let ink = if r.selected {
                k.hot
            } else if matches!(r.op, RemoveVoice(_) | DeleteEq(_)) {
                h.th.danger
            } else {
                k.fg
            };
            if r.icon == "curve" {
                for j in 0..26 {
                    let yy = |n: i32| cy + 6 - 14 * 256 / (256 + 10 * (n - 13) * (n - 13));
                    k.c.line(34 + j, yy(j), 35 + j, yy(j + 1), 3, ink)
                }
            } else if !r.icon.is_empty() {
                symbol(k.c, r.icon, 47, cy, ink)
            }
            let x = if r.icon.is_empty() { 30 } else { 81 };
            let size = if matches!(r.op, Text | Point(_)) {
                23
            } else {
                29
            };
            let l = k.f.ellipsize(&r.label, size as f32, 416 - x);
            k.label(x, cy, &l, size, ink);
            if r.selected && !matches!(r.op, Custom(_)) {
                symbol(k.c, "tick", 425, cy, ink)
            }
            if matches!(r.op, Custom(_)) {
                symbol(k.c, "more", 425, cy, ink)
            }
            if i + 1 < items.len() {
                k.c.rect(25, cy + 38, 430, 1, k.edge)
            }
        }
        let max = self.panel_max(h);
        if max > 0 {
            let span = H - y - 120;
            let hh = span * span / (span + max);
            k.pill(
                W - 9,
                y + 92 + (span - hh) * self.offset / max,
                5,
                hh,
                2,
                k.dim,
            )
        }
        k.c.clear_clip()
    }
    fn finish_fine(&mut self, h: &mut Shell, a: Adjust) {
        let v = self.fine;
        match a {
            Adjust::Axis(i) => {
                self.enabled = true;
                self.voice.axes[i] = v;
                self.commit(h)
            }
            Adjust::Level(i) => {
                self.ten[i] = v;
                self.commit(h)
            }
            Adjust::Freq => self.draft.bands[self.point].hz = v,
            Adjust::Gain => self.draft.bands[self.point].gain = v,
            Adjust::Q => self.draft.bands[self.point].q = v,
            Adjust::Trim => self.draft.trim = Some(v),
        }
        if self.mode == Param {
            self.preview(h)
        }
    }
    pub(super) fn panel_tap(&mut self, h: &mut Shell, x: i32, y: i32, long: bool) -> Event {
        let top = self.panel_top(h);
        let old = self.popup;
        if y < top || (y < top + 87 && x > 378) {
            self.panel(Popup::None);
            return Stay;
        }
        if y < top + 87 {
            return Stay;
        }
        if let Popup::Fine(a) = old {
            if (539..616).contains(&y) {
                let d = if a == Adjust::Freq { 100 } else { 10 };
                let step = [-d, -1, 1, d][((x - 22) / 110).clamp(0, 3) as usize];
                let (lo, hi) = a.bounds();
                self.fine = (self.fine + step).clamp(lo, hi)
            } else if (621..701).contains(&y) {
                if x > 238 {
                    self.finish_fine(h, a)
                }
                self.panel(Popup::None)
            }
            return Stay;
        }
        let i = ((y - top - 87 + self.offset) / 76) as usize;
        let (_, items) = self.items(h);
        let Some(item) = items.get(i) else {
            return Stay;
        };
        if matches!(item.op, Text) {
            return Stay;
        }
        self.panel(Popup::None);
        match item.op {
            Open(Popup::Fine(a)) => self.open_fine(a),
            Open(p) => {
                self.panel(p);
                if p == Popup::Bands {
                    self.offset = ((self.point as i32 - 2) * 76).clamp(0, self.panel_max(h))
                }
            }
            ApplyVoice(j) => self.load_voice(
                h,
                VoiceBank {
                    axes: VOICES[j].1,
                    depth: 1,
                },
            ),
            SetDepth(depth) => self.load_voice(
                h,
                VoiceBank {
                    depth,
                    ..self.voice
                },
            ),
            Custom(j) if (long || x >= 378) && old == Popup::Voices => {
                self.panel(Popup::Personal(j))
            }
            Custom(j) => {
                if let Some((_, v)) = personal(&h.prefs, j) {
                    self.load_voice(h, v)
                }
            }
            Name => {
                self.naming = true;
                h.request_input(InputRequest::new("保存听感预设", "预设名称").max_len(12));
            }
            Store(i) => self.store_voice(h, i),
            RemoveVoice(i) => {
                h.prefs.set(&format!("voiceName{i}"), 0);
                h.save_prefs();
                self.panel(Popup::Voices)
            }
            Undo => {
                if let Some(v) = self.undo.take() {
                    self.load_voice(h, v)
                }
            }
            Transfer => {
                if self.voice.attack() != 0 {
                    h.show_toast("仅转入静态曲线，起音不转入".into())
                }
                self.change(h, Param);
                self.transfer = true;
                self.draft = PeqBank::default();
                self.draft.count = 16;
                self.draft.bands[..16].copy_from_slice(&self.voice.filters());
                self.point = 0;
            }
            Preset(j) => {
                self.ten = BANKS[j].1;
                self.commit(h)
            }
            SetPre(j) => {
                self.pre = j;
                h.set_eq(h.eq_on, h.eq_gains, self.pre)
            }
            Output => return Event::Output,
            SetKind(k) => {
                self.draft.bands[self.point].kind = k;
                self.preview(h)
            }
            SetSide(s) => {
                self.draft.bands[self.point].side = s;
                self.preview(h)
            }
            Point(j) => self.point = j,
            Resize(n) => self.resize(h, n),
            AddBand(d) => self.resize(h, (self.draft.count as i32 + d) as usize),
            AutoTrim => {
                self.draft.trim = None;
                self.preview(h)
            }
            Reset => match self.mode {
                Voice => self.load_voice(h, VoiceBank::default()),
                Five => {
                    self.five = [0; 5];
                    self.commit(h)
                }
                Ten => {
                    self.ten = [0; 10];
                    self.commit(h)
                }
                _ => {
                    self.draft = PeqBank::default();
                    self.point = 4;
                    self.preview(h)
                }
            },
            Quit(apply, to) => {
                if apply {
                    self.commit(h)
                } else {
                    self.transfer = false;
                    self.draft = self.saved;
                    self.point = self.point.min(self.draft.count - 1);
                    self.monitor = false;
                    eq::monitor(None);
                }
                if let Some(m) = to {
                    self.change(h, m)
                } else {
                    return Back;
                }
            }
            Bank(j) if long => self.panel(Popup::EraseEq(j)),
            Bank(j) => {
                self.draft = PeqBank::read(|k| h.prefs.get(&format!("e{j}_{k}")));
                self.point = self.point.min(self.draft.count - 1);
                self.preview(h)
            }
            WriteEq(j) => {
                if h.prefs.get(&format!("e{j}_labCount")) > 0 && old != Popup::ReplaceEq(j) {
                    self.panel(Popup::ReplaceEq(j))
                } else {
                    self.draft.save(|k, v| h.prefs.set(&format!("e{j}_{k}"), v));
                    h.save_prefs();
                    h.show_toast(format!("已保存至预设 {}", j + 1))
                }
            }
            DeleteEq(j) => {
                let prefix = format!("e{j}_lab");
                h.prefs.data.retain(|k, _| !k.starts_with(&prefix));
                h.save_prefs();
                self.panel(Popup::EqBanks)
            }
            Text | Close => {}
        }
        Stay
    }
    fn resize(&mut self, h: &Shell, n: usize) {
        let old = self.draft.count;
        self.draft.count = n.clamp(10, MAX);
        if self.draft.count < old {
            let blank = PeqBank::default();
            self.draft.bands[self.draft.count..].copy_from_slice(&blank.bands[self.draft.count..]);
        }
        self.point = self.draft.count - 1;
        self.preview(h)
    }
    pub(in super::super) fn name_input(&mut self, h: &mut Shell, s: Option<&str>) -> bool {
        if !std::mem::take(&mut self.naming) {
            return false;
        }
        let Some(s) = s else { return true };
        self.pending = s.trim().chars().take(12).collect();
        if self.pending.is_empty() {
            h.show_toast("预设名称不能为空".into());
            return true;
        }
        if let Some(i) =
            (0..SLOTS).find(|i| personal(&h.prefs, *i).is_some_and(|p| p.0 == self.pending))
        {
            self.panel(Popup::Overwrite(i));
        } else if let Some(i) = (0..SLOTS).find(|i| personal(&h.prefs, *i).is_none()) {
            self.store_voice(h, i)
        } else {
            h.show_toast("个人预设已满，请先删除一项".into())
        }
        true
    }
    fn store_voice(&mut self, h: &mut Shell, i: usize) {
        let name = std::mem::take(&mut self.pending);
        h.prefs.set(&format!("voiceName{i}"), name.len() as i32);
        for (j, b) in name.bytes().enumerate() {
            h.prefs.set(&format!("v{i}n{j}"), b as i32)
        }
        self.voice.save(|k, v| h.prefs.set(&format!("v{i}_{k}"), v));
        h.save_prefs();
        h.show_toast("听感预设已保存".into())
    }
}
