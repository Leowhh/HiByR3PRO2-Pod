//! Fixed-viewport audio editors. All coordinates refer to the same native
//! 480x720 surface as the rest of the shell (1.5x the 320x480 design).
use super::*;
use crate::canvas::{blend_pixel, rgb};
use crate::eq::studio::{
    graphic, hz_at, position, ten, Band, Curve, Param as PeqBank, Voice as VoiceBank, BANKS, MAX,
    POINTS, VOICES,
};
use crate::shell::apps::{home::bold, icons::symbol};
use crate::shell::preferences::Preferences;
use std::cell::RefCell;
mod draw;
mod input;
pub(super) use input::Event;
mod panel;
#[cfg(test)]
mod tests;

const AXES: [(S, S, S); 10] = [
    ("整体冷暖", "清亮", "温暖"),
    ("声音厚度", "轻薄", "厚实"),
    ("空气感", "柔和", "通透"),
    ("低频下潜", "轻盈", "深沉"),
    ("低音弹性", "紧致", "饱满"),
    ("人声位置", "靠后", "靠前"),
    ("女声泛音", "圆润", "明亮"),
    ("齿音低段", "柔和", "清晰"),
    ("齿音高段", "收敛", "锐利"),
    ("乐器起音", "柔缓", "利落"),
];
const GROUPS: [(S, usize, usize); 4] = [
    ("音色", 0, 3),
    ("低频", 3, 2),
    ("人声", 5, 2),
    ("细节", 7, 3),
];
const SIDE: [S; 3] = ["双声道", "左声道", "右声道"];
const SHAPE: [S; 3] = ["峰值", "低架", "高架"];
const TABS: [S; 3] = ["五段", "参数", "十段"];
const PREAMP: [S; 6] = ["自动", "0 dB", "−3 dB", "−6 dB", "−9 dB", "−12 dB"];
const SLOTS: usize = 8;
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Mode {
    #[default]
    Five,
    Param,
    Ten,
    Voice,
    Width,
    Balance,
}
use Mode::*;
impl Mode {
    fn tag(self) -> i32 {
        match self {
            Ten => 1,
            Param => 2,
            _ => 0,
        }
    }
    fn tab(self) -> usize {
        match self {
            Param => 1,
            Ten => 2,
            _ => 0,
        }
    }
}
pub(super) fn handles(page: Page) -> bool {
    matches!(
        page,
        Page::Menu("均衡器" | "参数均衡" | "十段均衡" | "听感调校" | "声场" | "声道平衡")
    )
}
#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Popup {
    #[default]
    None,
    Menu,
    Voices,
    Depth,
    VoiceInfo,
    Personal(usize),
    Remove(usize),
    Overwrite(usize),
    Graphic,
    Preamp,
    Filters,
    Sides,
    Bands,
    Count,
    Trim,
    Details,
    Leave(Option<Mode>),
    Fine(Adjust),
    EqBanks,
    SaveEq,
    ReplaceEq(usize),
    EraseEq(usize),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Adjust {
    Axis(usize),
    Freq,
    Gain,
    Q,
    Trim,
    Level(usize),
}
#[derive(Clone, Copy, Debug)]
enum Grab {
    Axis(usize),
    Five(usize),
    Ten(usize),
    Node(usize),
    Width,
    Pan,
    Fine,
    Scroll(i32),
    Tap,
}
#[derive(Clone, Copy)]
struct Origin {
    five: [i8; 5],
    ten: [i32; 10],
    voice: VoiceBank,
    enabled: bool,
    before: bool,
    band: Band,
    width: i32,
    balance: i32,
}
#[derive(Default)]
pub(super) struct Lab {
    ready: bool,
    bound_output: i32,
    mode: Mode,
    group: usize,
    half: usize,
    point: usize,
    voice: VoiceBank,
    undo: Option<VoiceBank>,
    before: bool,
    enabled: bool,
    five: [i8; 5],
    ten: [i32; 10],
    pre: usize,
    draft: PeqBank,
    saved: PeqBank,
    monitor: bool,
    transfer: bool,
    curve: RefCell<Curve>,
    width: i32,
    balance: i32,
    popup: Popup,
    offset: i32,
    fine: i32,
    naming: bool,
    pending: String,
    origin: Option<Origin>,
    down: Option<(i32, i32, Grab, u64)>,
    moved: bool,
    editing: bool,
    pub(super) guard_edge: bool,
}
fn db(v: i32) -> String {
    if v == 0 {
        "0".into()
    } else if v % 10 == 0 {
        format!("{:+}", v / 10)
    } else {
        format!("{:+.1}", v as f32 / 10.)
    }
}
fn signed(v: i32) -> String {
    if v == 0 {
        "0".into()
    } else {
        format!("{v:+}")
    }
}
fn hz_text(n: i32) -> String {
    if n >= 1000 && n % 100 == 0 {
        format!("{}k", n as f32 / 1000.)
    } else {
        n.to_string()
    }
}
fn rate(h: &Shell) -> u32 {
    if h.playback.rate >= 8000 {
        h.playback.rate.min(768000)
    } else {
        48000
    }
}
fn play(h: &mut Shell) {
    if h.playback.is_loaded() {
        h.toggle_play()
    } else {
        h.show_toast("请先选择一首歌".into())
    }
}
fn profile(h: &Shell) -> eq::Profile {
    eq::Profile::new(|k| h.prefs.get(k))
}
impl Lab {
    pub(super) fn begin(&mut self, page: Page, h: &Shell) {
        if !handles(page) {
            return;
        }
        let mode = match page {
            Page::Menu("听感调校") => Voice,
            Page::Menu("声场") => Width,
            Page::Menu("声道平衡") => Balance,
            Page::Menu("参数均衡") => Param,
            Page::Menu("十段均衡") => Ten,
            _ => match h.prefs.get("eqType") {
                1 => Ten,
                2 => Param,
                _ => Five,
            },
        };
        let param = crate::eq::studio::Param::read(|k| h.prefs.get(k));
        *self = Self {
            ready: true,
            bound_output: h.effects_route,
            mode,
            point: 4,
            voice: crate::eq::studio::Voice::read(|k| h.prefs.get(k)),
            enabled: h.prefs.get("tone") == 1,
            five: h.eq_gains,
            pre: h.eq_preamp.min(5),
            ten: graphic(|k| h.prefs.get(k)),
            draft: param,
            saved: param,
            width: h.prefs.get("width").clamp(0, 200),
            balance: h.prefs.get("balance").clamp(-40, 40),
            ..Self::default()
        };
    }
    pub(super) fn prepare(&mut self, page: Page, h: &Shell) {
        if !handles(page) {
            return;
        }
        if !self.ready || self.bound_output != h.effects_route {
            let draft =
                (self.ready && self.dirty()).then_some((self.draft, self.point, self.transfer));
            self.begin(page, h);
            if let Some((draft, point, transfer)) = draft {
                self.mode = Param;
                self.draft = draft;
                self.point = point;
                self.transfer = transfer;
                self.panel(Popup::Leave(None));
            }
        }
        if self.monitor && !eq::monitoring() {
            self.monitor = false
        }
        if self.before && !eq::monitoring() {
            self.before = false
        }
    }
    fn active(&self, h: &Shell) -> bool {
        h.eq_on && h.prefs.get("eqType") == self.mode.tag()
    }
    fn dirty(&self) -> bool {
        self.mode == Param && (self.draft != self.saved || self.transfer)
    }
    fn panel(&mut self, p: Popup) {
        self.popup = p;
        self.offset = 0;
    }
    pub(super) fn guarded(&self) -> bool {
        self.popup != Popup::None || self.dirty()
    }
    pub(super) fn intercept_back(&mut self, h: &mut Shell) -> bool {
        if self.popup != Popup::None {
            self.panel(Popup::None);
            true
        } else if self.dirty() {
            self.panel(Popup::Leave(None));
            true
        } else {
            self.exit(h);
            false
        }
    }
    pub(super) fn exit(&mut self, h: &mut Shell) {
        self.cancel();
        h.prefs.audition = None;
        eq::monitor(None);
        self.monitor = false;
        self.before = false;
        self.ready = false;
    }
    fn change(&mut self, h: &mut Shell, mode: Mode) {
        if self.mode == mode {
            return;
        }
        if self.dirty() {
            self.panel(Popup::Leave(Some(mode)));
            return;
        }
        h.prefs.audition = None;
        eq::monitor(None);
        self.monitor = false;
        self.mode = mode;
        self.transfer = false;
        self.before = false;
        self.panel(Popup::None)
    }
    fn update(&self, h: &Shell) {
        let mut c = self.curve.borrow_mut();
        match self.mode {
            Voice => c.update(&self.voice.filters(), rate(h)),
            Ten => c.update(&ten(self.ten), rate(h)),
            Param => c.update(self.draft.filters(), rate(h)),
            _ => {}
        }
    }
    fn trim(&self, h: &Shell) -> i32 {
        self.update(h);
        let cut = self.curve.borrow().trim();
        if self.mode == Voice {
            (cut - (self.voice.attack().max(0) + 99) / 100).max(-240)
        } else {
            cut
        }
    }
    fn preview(&self, h: &Shell) {
        let mut p = profile(h);
        let (mut on, mut gains) = (h.eq_on, h.eq_gains);
        match self.mode {
            Voice => {
                p.tone = [0; 10];
                p.voice = if self.before || !self.enabled {
                    None
                } else {
                    Some(self.voice)
                };
                p.voice_trim = self.trim(h);
            }
            Param if self.monitor => {
                p.kind = 2;
                on = true;
                p.studio = Some(self.draft);
                p.param_trim = self.trim(h);
                if self.transfer {
                    p.voice = None;
                    p.tone = [0; 10];
                }
            }
            Param => {
                eq::monitor(None);
                return;
            }
            Five => {
                p.kind = 0;
                on = true;
                gains = self.five
            }
            Ten => {
                p.kind = 1;
                on = true;
                p.detailed_graphic = true;
                p.graphic = self.ten.map(|x| x * 100);
                p.graph_trim = self.trim(h)
            }
            Width | Balance => {
                p = eq::Profile::new(|k| match k {
                    "width" => self.width,
                    "balance" => self.balance,
                    "field" if self.mode == Width => 1,
                    _ => h.prefs.get(k),
                })
            }
        }
        p.manual = self.pre != 0;
        eq::monitor(Some(eq::Monitor(
            p,
            on,
            gains,
            eq::preamp_db(self.pre, gains),
        )));
    }
    fn commit(&mut self, h: &mut Shell) {
        match self.mode {
            Voice => {
                self.voice.save(|k, v| h.prefs.set(k, v));
                let cut = self.trim(h);
                h.prefs.set("labCut", cut);
                h.prefs.set("tone", self.enabled as i32);
                self.before = false;
            }
            Five | Ten | Param => {
                if self.mode == Param {
                    self.draft.save(|k, v| h.prefs.set(k, v));
                    let cut = self.trim(h);
                    h.prefs.set("labAuto", cut);
                    if self.transfer {
                        h.prefs.set("tone", 0);
                        self.enabled = false;
                    }
                    self.transfer = false;
                    self.monitor = false;
                    self.saved = self.draft;
                } else if self.mode == Ten {
                    for (i, g) in self.ten.iter().enumerate() {
                        h.prefs.set(&format!("labT{i}"), *g)
                    }
                    let cut = self.trim(h);
                    h.prefs.set("labTenCut", cut);
                    h.prefs.set("labGraphic", 1);
                }
                h.prefs.set("eqType", self.mode.tag());
                h.set_eq(true, self.five, self.pre);
            }
            Width => {
                h.prefs.set("field", 1);
                h.prefs.set("width", self.width)
            }
            Balance => h.prefs.set("balance", self.balance),
        }
        h.save_prefs();
        // Publish the new bank before dropping the audition override.
        eq::publish(profile(h));
        eq::monitor(None);
    }
    fn toggle(&mut self, h: &mut Shell) {
        if self.active(h) {
            h.set_eq(false, h.eq_gains, h.eq_preamp)
        } else if self.mode == Param && self.dirty() {
            self.commit(h)
        } else {
            h.prefs.set("eqType", self.mode.tag());
            h.set_eq(true, h.eq_gains, h.eq_preamp);
            h.save_prefs()
        }
        self.monitor = false;
        eq::monitor(None);
    }
    fn voice_name(&self, h: &Shell) -> String {
        for i in 0..SLOTS {
            if let Some((name, p)) = personal(&h.prefs, i) {
                if p == self.voice {
                    return name;
                }
            }
        }
        VOICES
            .iter()
            .find(|(_, a)| *a == self.voice.axes && self.voice.depth == 1)
            .map_or("自定义", |b| b.0)
            .into()
    }
    fn load_voice(&mut self, h: &mut Shell, p: crate::eq::studio::Voice) {
        self.undo = Some(self.voice);
        self.voice = p;
        self.enabled = true;
        self.commit(h)
    }
    fn audition(&mut self, h: &mut Shell) {
        if h.prefs.audition.take().is_some() {
            return;
        }
        let r = h.playback.rate.max(1);
        let end = h.playback.total / r;
        if !h.playback.is_loaded() || end < 8 {
            h.show_toast("请选择至少 8 秒的歌曲".into());
            return;
        }
        let start = (h.playback.pos / r).min(end - 8);
        h.prefs.audition = Some(start);
        h.seek_sec(start);
        if !h.playback.playing {
            play(h)
        }
    }
    fn compare(&mut self, h: &mut Shell, after: bool) {
        self.before = !after;
        if after && !self.enabled {
            self.enabled = true;
            h.prefs.set("tone", 1);
            h.save_prefs();
        }
        if after {
            eq::monitor(None)
        } else {
            self.preview(h)
        }
        if let Some(a) = h.prefs.audition {
            h.seek_sec(a);
            if !h.playback.playing {
                play(h)
            }
        }
    }
}
fn personal(p: &Preferences, i: usize) -> Option<(String, crate::eq::studio::Voice)> {
    let len = p.get(&format!("voiceName{i}"));
    if !(1..=48).contains(&len) {
        return None;
    }
    let name = (0..len)
        .map(|j| p.get(&format!("v{i}n{j}")) as u8)
        .collect::<Vec<_>>();
    let v = crate::eq::studio::Voice::read(|k| p.get(&format!("v{i}_{k}")));
    Some((String::from_utf8(name).ok()?, v))
}
