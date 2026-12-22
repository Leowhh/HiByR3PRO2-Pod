//! 系统输入服务（软键盘 + 拼音输入法）。
//!
//! 任何 APP 都可以通过 `Shell::request_input` 唤起它：面板从底部滑上来，
//! 占住下半屏，上面的 APP 内容只压暗不移除，所以搜索框、Wi-Fi 密码这类
//! 「看着上下文输入」的场景都能用同一套控件。确认后宿主调用发起者的
//! `App::on_input`，输入服务本身不认识任何具体 APP。
//!
//! 中文全键与九键共用候选栏，另有英文、数字符号及曲库数字直搜。
//! 密码类字段（`mask`）默认起在英文模式——Wi-Fi 密码不会是拼音。

use crate::canvas::Pixel;
mod dict;
mod pinyin;

/// 字母索引与排序用：汉字转拼音首字母。
pub(crate) use pinyin::initial as pinyin_initial;
/// 搜索用：汉字转拼音音节（全拼匹配）。
pub(crate) use pinyin::syllable as pinyin_syllable;
/// 搜索用：汉字的首字母位图（多音字全部置位）。
pub(crate) use pinyin::initial_mask as pinyin_initial_mask;

use crate::canvas::Canvas;
use crate::font::Text;
use crate::motion::{ease_out, Tween};
use crate::shell::{Rect, Route, H, W};
use crate::theme::{icon, Icon, Theme};

// ---- 版面 ----------------------------------------------------------------
//
// 面板顶在 296，上面留出 296px 给 APP 内容（页面标题、搜索框之类）。
const PANEL_Y: i32 = 296;
const TITLE_BASE: i32 = 330;
/// 输入框。
const FIELD: Rect = Rect {
    x: 14,
    y: 344,
    w: W - 28,
    h: 56,
};
/// 候选栏。
const CAND_ROW: Rect = Rect {
    x: 14,
    y: 406,
    w: W - 28,
    h: 48,
};
/// 四排键的顶边。
const ROW_Y: [i32; 4] = [460, 518, 576, 634];
const KEY_H: i32 = 50;
const PAD: i32 = 13;
const GAP: i32 = 6;
/// 一排 10 个键时的键宽。
const KW: i32 = (W - 2 * PAD - 9 * GAP) / 10;
const CANDS_MAX: usize = 24;
const CAND_NAV: i32 = 34;
const CAND_WIDTH: i32 = CAND_ROW.w - 2 * CAND_NAV;
const CAND_PX: i32 = 24;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Pinyin,
    English,
    Symbols,
    Digits, // 曲库数字直搜，包含 0 和 1。
    NinePinyin,
}

const NINE_LETTERS: [&str; 10] = ["", "", "ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ"];

// ---- 请求与结果 ----------------------------------------------------------

/// 一次输入请求。发起者只描述「要什么样的输入」，不关心键盘怎么画。
pub struct InputRequest {
    /// 面板标题，例如「连接到 MyWiFi」。
    pub title: String,
    /// 输入框空着时的提示文字。
    pub hint: String,
    /// 预填内容（例如已有名称做前缀）。
    pub initial: String,
    /// 是否按密码显示（星号遮罩，且默认英文模式）。
    pub mask: bool,
    /// 最多多少个字符。
    pub max_len: usize,
    /// 确认键文案。
    pub accept: String,
}

impl InputRequest {
    pub fn new(title: impl Into<String>, hint: impl Into<String>) -> InputRequest {
        InputRequest {
            title: title.into(),
            hint: hint.into(),
            initial: String::new(),
            mask: false,
            max_len: 64,
            accept: "完成".to_string(),
        }
    }

    pub fn mask(mut self, on: bool) -> InputRequest {
        self.mask = on;
        self
    }

    pub fn initial(mut self, s: impl Into<String>) -> InputRequest {
        self.initial = s.into();
        self
    }

    pub fn max_len(mut self, n: usize) -> InputRequest {
        self.max_len = n;
        self
    }

    pub fn accept(mut self, s: impl Into<String>) -> InputRequest {
        self.accept = s.into();
        self
    }
}

/// 输入结束的结果。
pub enum Outcome {
    Accept(String),
    Cancel,
}

// ---- 键盘按键 ------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Ch(char),
    Shift,
    Back,
    Space,
    Switch(Mode),
    Cancel,
    Ok,
}

struct Candidate {
    word: String,
    page: usize,
    rect: Rect,
}

// 字典和曲库候选均为汉字。按全角字宽分配触区，绘制时再用实际字体校验宽度。
fn layout_candidates(words: Vec<String>) -> Vec<Candidate> {
    let mut page = 0;
    let mut used = 0;
    words
        .into_iter()
        .map(|word| {
            let count = word.chars().take((CAND_WIDTH / CAND_PX) as usize).count() as i32;
            let w = (count * CAND_PX + 20).clamp(60, CAND_WIDTH);
            if used + w > CAND_WIDTH {
                used = 0;
                page += 1;
            }
            let rect = Rect {
                x: CAND_ROW.x + CAND_NAV + used,
                w,
                ..CAND_ROW
            };
            used += w;
            Candidate { word, page, rect }
        })
        .collect()
}

struct Session {
    owner: Route,
    title: String,
    hint: String,
    accept: String,
    mask: bool,
    max_len: usize,
    /// 已上屏的文本。
    text: String,
    /// 正在输入的拼音串。
    comp: String,
    cands: Vec<Candidate>,
    /// 候选栏当前页，页内数量随词长变化。
    cand_page: usize,
    upper: bool,
    mode: Mode,
    press: Option<(Key, Rect)>,
}

impl Session {
    fn push(&mut self, ch: char) {
        if self.text.chars().count() < self.max_len {
            self.text.push(ch);
        }
    }

    fn push_str(&mut self, s: &str) {
        for ch in s.chars() {
            self.push(ch);
        }
    }

    fn refresh(&mut self) {
        self.cand_page = 0;
        self.cands = layout_candidates(match self.mode {
            Mode::Pinyin => pinyin::candidates(&self.comp, CANDS_MAX),
            Mode::NinePinyin => pinyin::nine_candidates(&self.comp, CANDS_MAX),
            _ => Vec::new(),
        });
    }

    fn pages(&self) -> usize {
        self.cands.last().map_or(0, |c| c.page + 1)
    }

    fn library_search(&self) -> bool {
        self.owner == Route::Library && self.accept == "搜索" && !self.mask
    }

    fn turn_page(&mut self, delta: i32) {
        let pages = self.pages() as i32;
        if pages <= 1 {
            return;
        }
        self.cand_page = (self.cand_page as i32 + delta).clamp(0, pages - 1) as usize;
    }

    /// 把候选 `i` 上屏（拼音串随之清空）。
    fn commit(&mut self, i: usize) {
        let Some(c) = self.cands.get_mut(i) else { return };
        let word = std::mem::take(&mut c.word);
        self.push_str(&word);
        self.comp.clear();
        self.cands.clear();
        self.cand_page = 0;
    }

    /// 空格 / 确认键：有候选就上屏第一个，否则把拼音原样留下（总比丢掉强）。
    fn commit_first(&mut self) {
        if self.comp.is_empty() {
            return;
        }
        if let Some(i) = self.cands.iter().position(|c| c.page == self.cand_page) {
            self.commit(i);
        } else {
            // 隔音符只在绘制时加入，未匹配时直接保留原始字母或数字。
            let raw = std::mem::take(&mut self.comp);
            self.push_str(&raw);
        }
    }

    /// 当前三排字母键的内容。
    fn letters(&self) -> (&'static str, &'static str, &'static str) {
        if self.mode == Mode::Symbols {
            ("1234567890", "!@#$%^&*()", "-_+=/;.'")
        } else {
            ("qwertyuiop", "asdfghjkl", "zxcvbnm")
        }
    }

    /// 某个字母键实际显示的字形（英文模式下的上档）。
    fn shown(&self, ch: char) -> char {
        if self.upper && self.mode == Mode::English && ch.is_ascii_alphabetic() {
            ch.to_ascii_uppercase()
        } else {
            ch
        }
    }

    /// 所有按键的位置。`dy` 用于绘制滑入动画；命中测试先把触摸换算成
    /// 面板逻辑坐标再传 0，与当前画面上的按键位置保持一致。
    fn key_rects(&self, dy: i32) -> Vec<(Rect, Key)> {
        use Mode::*;
        if matches!(self.mode, Digits | NinePinyin) {
            use Key::*;
            let direct = self.mode == Digits;
            let second = Switch(if direct { NinePinyin } else { English });
            let third = if direct {
                Cancel
            } else if self.library_search() {
                Switch(Digits)
            } else {
                Switch(Symbols)
            };
            let keys = [
                Ch('1'),
                Ch('2'),
                Ch('3'),
                Back,
                Ch('4'),
                Ch('5'),
                Ch('6'),
                second,
                Ch('7'),
                Ch('8'),
                Ch('9'),
                third,
                Switch(Pinyin),
                Ch('0'),
                Space,
                Ok,
            ];
            return keys
                .into_iter()
                .enumerate()
                .map(|(n, k)| {
                    let col = (n % 4) as i32;
                    let row = n / 4;
                    let (y, h) = if direct {
                        (410 + 73 * row as i32, 64)
                    } else {
                        (ROW_Y[row], KEY_H)
                    };
                    (
                        Rect {
                            x: 10 + col * 120,
                            y: y + dy,
                            w: if col == 3 { 100 } else { 111 },
                            h,
                        },
                        k,
                    )
                })
                .collect();
        }
        let mut out = Vec::with_capacity(40);
        let (r1, r2, r3) = self.letters();
        for (i, ch) in r1.chars().enumerate() {
            out.push((
                Rect {
                    x: PAD + i as i32 * (KW + GAP),
                    y: ROW_Y[0] + dy,
                    w: KW,
                    h: KEY_H,
                },
                Key::Ch(ch),
            ));
        }
        let x2 = (W + GAP - r2.len() as i32 * (KW + GAP)) / 2;
        for (i, ch) in r2.chars().enumerate() {
            out.push((
                Rect {
                    x: x2 + i as i32 * (KW + GAP),
                    y: ROW_Y[1] + dy,
                    w: KW,
                    h: KEY_H,
                },
                Key::Ch(ch),
            ));
        }
        // 第三排符号比字母多一键，缩窄两侧功能键，避免越界。
        let wide = if self.mode == Symbols { KW } else { 56 };
        let count = r3.chars().count() as i32;
        let total = wide * 2 + GAP * 2 + count * KW + (count - 1) * GAP;
        let mut x = (W - total) / 2;
        let y3 = ROW_Y[2] + dy;
        out.push((
            Rect {
                x,
                y: y3,
                w: wide,
                h: KEY_H,
            },
            match self.mode {
                Pinyin => Key::Switch(NinePinyin),
                Symbols => Key::Switch(English),
                _ => Key::Shift,
            },
        ));
        x += wide + GAP;
        for ch in r3.chars() {
            out.push((
                Rect {
                    x,
                    y: y3,
                    w: KW,
                    h: KEY_H,
                },
                Key::Ch(ch),
            ));
            x += KW + GAP;
        }
        out.push((
            Rect {
                x,
                y: y3,
                w: wide,
                h: KEY_H,
            },
            Key::Back,
        ));
        // 第四排：输入法切换、数字符号、空格、确认。
        let y4 = ROW_Y[3] + dy;
        let mw = 60;
        let qw = 50;
        let ow = 88;
        out.push((
            Rect {
                x: PAD,
                y: y4,
                w: mw,
                h: KEY_H,
            },
            Key::Switch(if self.mode == Pinyin { English } else { Pinyin }),
        ));
        let qx = PAD + mw + GAP;
        out.push((
            Rect {
                x: qx,
                y: y4,
                w: qw,
                h: KEY_H,
            },
            if self.mode != Symbols {
                Key::Switch(Symbols)
            } else if self.library_search() {
                Key::Switch(Digits)
            } else {
                Key::Ch('?')
            },
        ));
        let sx = qx + qw + GAP;
        out.push((
            Rect {
                x: sx,
                y: y4,
                w: W - PAD - ow - GAP - sx,
                h: KEY_H,
            },
            Key::Space,
        ));
        out.push((
            Rect {
                x: W - PAD - ow,
                y: y4,
                w: ow,
                h: KEY_H,
            },
            Key::Ok,
        ));
        out
    }

    /// 候选栏左右两侧的翻页箭头区域。
    fn nav_rect(&self, right: bool) -> Rect {
        Rect {
            x: if right {
                CAND_ROW.x + CAND_ROW.w - CAND_NAV
            } else {
                CAND_ROW.x
            },
            y: CAND_ROW.y,
            w: CAND_NAV,
            h: CAND_ROW.h,
        }
    }

    /// 标题行右边的「取消」。
    fn cancel_rect(&self) -> Rect {
        Rect {
            x: W - 100,
            y: 302,
            w: 88,
            h: 44,
        }
    }
}

// ---- 服务 ----------------------------------------------------------------

/// 启动时在后台预热拼音索引（简拼表、字→拼音反查），避免第一次按键时卡顿。
pub fn warm_up() {
    pinyin::warm_up();
}

pub(crate) use pinyin::replace_user_words;

pub struct InputService {
    s: Option<Session>,
    /// 面板滑入进度：0 = 完全在屏幕外，1024 = 就位。
    p: i32,
    tween: Option<Tween>,
    /// 在候选栏上按下的位置，用来区分「点选候选」和「左右滑动翻页」。
    cand_anchor: Option<(i32, i32)>,
    cand_offset: i32,
    cand_slide:Option<Tween>,
    cand_moved:bool,
    outside_down: bool,
    skip_occluded_dim: bool,
    key_feedback: bool,
    key_start: Option<u64>,
    key_mix: u32,
}

impl InputService {
    pub fn new() -> InputService {
        InputService {
            s: None,
            p: 0,
            tween: None,
            cand_anchor: None,
            cand_offset:0,
            cand_slide:None,
            cand_moved:false,
            outside_down: false,
            key_feedback: std::env::var_os("R3_UX_KEY_FEEDBACK").is_none_or(|v| v != "0")
                && std::env::var_os("R3_UX_LEGACY").is_none_or(|v| v != "1"),
            key_start: None,
            key_mix: 72,
            skip_occluded_dim: std::env::var_os("R3_UX_INPUT_SHADE").is_none_or(|v| v != "0"),
        }
    }

    pub fn active(&self) -> bool {
        self.s.is_some()
    }

    pub fn owner(&self) -> Option<Route> {
        self.s.as_ref().map(|s| s.owner)
    }

    pub fn open(&mut self, owner: Route, req: InputRequest, now: u64) {
        self.cancel_press();
        let mode = if req.mask { Mode::English } else { Mode::Pinyin };
        let mut s = Session {
            owner,
            title: req.title,
            hint: req.hint,
            accept: req.accept,
            mask: req.mask,
            max_len: req.max_len.max(1),
            text: req.initial,
            comp: String::new(),
            cands: Vec::new(),
            cand_page: 0,
            upper: false,
            mode,
            press: None,
        };
        if s.library_search() && s.text.chars().all(|c| c.is_ascii_digit()) {
            s.mode = Mode::Digits;
        }
        self.s = Some(s);
        self.p = 0;
        self.tween = Some(Tween {
            from: 0,
            to: 1024,
            t0: now,
            dur: 200,
            curve: ease_out,
        });
    }

    pub fn close(&mut self) {
        self.cancel_press();
        self.s = None;
        self.p = 0;
        self.tween = None;
    }

    pub fn tick(&mut self, now: u64) {
        if let Some(t)=self.cand_slide {
            self.cand_offset=t.value(now);
            if t.done(now) {self.cand_slide=None; self.cand_offset=0;}
        }
        // Start at half of the pressed tint for immediate acknowledgement,
        // settle at the original tint in 80 ms, then stop requesting frames.
        if let Some(start) = self.key_start {
            let elapsed = now.saturating_sub(start).min(80);
            self.key_mix = 36 + (36 * elapsed / 80) as u32;
            if elapsed == 80 { self.key_start = None; }
        }
        let Some(t) = self.tween else { return };
        if t.done(now) {
            self.p = t.to;
            self.tween = None;
        } else {
            self.p = t.value(now);
        }
    }

    pub fn animating(&self) -> bool {
        self.cand_slide.is_some() || self.tween.is_some() || self.key_start.is_some()
    }

    pub(crate) fn cancel_press(&mut self) {
        self.key_start = None;
        self.cand_slide=None;
        self.cand_moved=false;
        self.cand_offset=0;
        self.cand_anchor = None;
        self.outside_down = false;
        if let Some(s) = self.s.as_mut() { s.press = None; }
    }

    /// 手指按下：记下按在哪个键上，抬起时同一个键才算数。
    pub fn down(&mut self, x: i32, y: i32, now: u64) {
        let dy = panel_dy(self.p);
        let py = y - dy;
        let Some(s) = self.s.as_mut() else { return };
        self.outside_down = py < PANEL_Y;
        self.cand_slide=None;
        self.cand_moved=false;
        self.cand_offset=0;
        self.cand_anchor = if !s.cands.is_empty() && CAND_ROW.contains(x, py) {
            Some((x, py))
        } else {
            None
        };
        s.press = if s.cancel_rect().contains(x, py) {
            // 取消在标题行，不属于底部 key_rects；漏掉这里会导致按钮可见
            // 却永远无法点击（点面板外暗区仍然可以取消）。
            Some((Key::Cancel, s.cancel_rect()))
        } else {
            s.key_rects(0)
                .into_iter()
                .find(|(r, _)| r.contains(x, py))
                .map(|(r, k)| (k, r))
        };
        self.key_start = (self.key_feedback && s.press.is_some_and(|(_, r)| r != s.cancel_rect()))
            .then_some(now);
        self.key_mix = if self.key_start.is_some() { 36 } else { 72 };
    }

    pub(crate) fn mv(&mut self, x: i32, y: i32) {
        // 滑入动画期间绘制带 dy 偏移，命中测试统一换算到面板逻辑坐标。
        let py = y - panel_dy(self.p);
        // A drag off a key cancels it for the whole contact. Re-entering the
        // key must not type, commit a candidate, or dismiss the keyboard.
        if let Some(s) = self.s.as_mut() {
            if s.press.is_some_and(|(_, r)| !r.contains(x, py)) {
                s.press = None;
                self.key_start = None;
            }
        }
        if let (Some((ax,ay)),Some(s))=(self.cand_anchor,self.s.as_ref()) {
            let dx=x-ax;
            if self.cand_moved || dx.abs()>(py-ay).abs().max(6) {
                self.cand_moved=true;
                self.cand_offset=if dx<0 && s.cand_page+1<s.pages() || dx>0 && s.cand_page>0 {
                    dx.clamp(-CAND_WIDTH,CAND_WIDTH)
                } else {0};
            }
        }
        self.outside_down &= py < PANEL_Y;
    }

    /// 手指抬起。返回 `Some` 表示这次输入结束了。
    #[cfg(test)]
    pub fn up(&mut self,x:i32,y:i32)->Option<Outcome>{self.release(x,y,0)}
    pub fn release(&mut self, x:i32, y:i32, now:u64)->Option<Outcome> {
        let py = y - panel_dy(self.p);
        let dragged=std::mem::take(&mut self.cand_moved);
        let offset=self.cand_offset;
        self.cand_offset=0;
        let anchor = self.cand_anchor.take();
        let outside = std::mem::take(&mut self.outside_down);
        self.key_start = None;
        let pressed = self.s.as_mut()?.press.take();
        // 候选栏：横向滑动翻页（滑出候选栏也算）。
        if let Some((ax, _)) = anchor {
            let dx = x - ax;
            if dragged || dx.abs()>=40 {
                if let Some(s)=self.s.as_mut() {
                    let before=s.cand_page;
                    if dx.abs()>=40 { s.turn_page(if dx<0 {1} else {-1}); }
                    let from=offset+(s.cand_page as i32-before as i32)*CAND_WIDTH;
                    if from!=0 {
                        self.cand_offset=from;
                        self.cand_slide=Some(Tween{from,to:0,t0:now,dur:160,curve:ease_out});
                    }
                }
                return None;
            }
        }
        if let Some((ax, ay)) = anchor {
            let s = self.s.as_mut()?;
            if !s.cands.is_empty() && CAND_ROW.contains(x, py) {
                let pages = s.pages();
                if x < CAND_ROW.x + CAND_NAV {
                    if s.nav_rect(false).contains(ax, ay) && s.cand_page > 0 {
                        s.turn_page(-1);
                    }
                    return None;
                }
                if x >= CAND_ROW.x + CAND_ROW.w - CAND_NAV {
                    if s.nav_rect(true).contains(ax, ay) && s.cand_page + 1 < pages {
                        s.turn_page(1);
                    }
                    return None;
                }
                if let Some(i) = s.cands.iter().position(|c| {
                    c.page == s.cand_page && c.rect.contains(ax, ay) && c.rect.contains(x, py)
                }) {
                    s.commit(i);
                }
                return None;
            }
        }
        match pressed {
            Some((k, r)) if r.contains(x, py) => self.fire(k),
            Some(_) => None,
            // 点在面板上方（压暗的 APP 内容）视为取消。
            None if outside && py < PANEL_Y => Some(Outcome::Cancel),
            None => None,
        }
    }

    fn fire(&mut self, k: Key) -> Option<Outcome> {
        let s = self.s.as_mut()?;
        match k {
            Key::Ch(ch) => {
                let full = s.mode == Mode::Pinyin && ch.is_ascii_alphabetic();
                let nine = s.mode == Mode::NinePinyin && matches!(ch, '2'..='9');
                if full || nine {
                    if s.comp.len() < 32 {
                        s.comp.push(ch.to_ascii_lowercase());
                        s.refresh();
                    }
                } else {
                    // 0、1 是字面数字，不是选词序号。
                    s.commit_first();
                    s.push(s.shown(ch));
                }
                s.upper = false;
                None
            }
            Key::Shift => {
                s.upper = !s.upper;
                None
            }
            Key::Back => {
                if !s.comp.is_empty() {
                    s.comp.pop();
                    s.refresh();
                } else {
                    s.text.pop();
                }
                None
            }
            Key::Space => {
                if s.comp.is_empty() {
                    s.push(' ');
                } else {
                    s.commit_first();
                }
                None
            }
            Key::Switch(mode) => {
                s.commit_first();
                s.mode = mode;
                s.upper = false;
                None
            }
            Key::Cancel => Some(Outcome::Cancel),
            Key::Ok => {
                s.commit_first();
                Some(Outcome::Accept(s.text.clone()))
            }
        }
    }

    /// 取消（返回键、锁屏等宿主侧动作）。
    pub fn cancel(&mut self) -> Option<Outcome> {
        if self.s.is_some() {
            self.close();
            Some(Outcome::Cancel)
        } else {
            None
        }
    }

    /// 预览工具用：模拟敲一串按键，走的是和真机一样的处理路径。
    #[cfg(test)]
    fn for_test() -> Self {
        let mut input = Self::new();
        input.s = Some(Session {
            owner: Route::Library,
            title: "搜索音乐库".into(),
            hint: String::new(),
            accept: "搜索".into(),
            mask: false,
            max_len: 64,
            text: String::new(),
            comp: String::new(),
            cands: Vec::new(),
            cand_page: 0,
            upper: false,
            mode: Mode::English,
            press: None,
        });
        input.p = 1024;
        input
    }

    pub fn debug_type(&mut self, s: &str) {
        for ch in s.chars() {
            let _ = self.fire(Key::Ch(ch));
        }
    }

    // ---- 绘制 ------------------------------------------------------------

    pub fn draw(&self, t: &Theme, c: &mut Canvas, font: &mut Text) {
        let Some(s) = &self.s else { return };
        let dy = panel_dy(self.p);
        draw_panel(
            c,
            PANEL_Y + dy,
            (self.p.clamp(0, 1024) * 140 / 1024) as u32,
            t.surf,
            self.skip_occluded_dim,
        );

        // 标题 + 取消。
        let title = font.ellipsize(&s.title, 22., s.cancel_rect().x - 32);
        font.draw(c, 20, TITLE_BASE + dy, &title, 22., t.text, 255);
        let cr = s.cancel_rect();
        if s.press.is_some_and(|(_, r)| r == cr) {
            c.rrect(cr.x, cr.y + dy, cr.w, cr.h, 12, t.surf3);
        }
        font.draw_center(c, cr.x, cr.x + cr.w, cr.y + 30 + dy, "取消", 22.0, t.accent, 255);

        // 输入框：已上屏文本 + 正在输入的拼音 + 光标。
        let fr = Rect {
            y: FIELD.y + dy,
            ..FIELD
        };
        c.rrect(fr.x, fr.y, fr.w, fr.h, 14, t.surf2);
        let shown = if s.mask {
            "*".repeat(s.text.chars().count())
        } else {
            s.text.clone()
        };
        let base = fr.y + 37;
        let comp = if s.mode == Mode::Pinyin {
            pinyin::auto_separate(&s.comp)
        } else {
            s.comp.clone()
        };
        let left = fr.x + 14;
        let inner = fr.w - 28;
        let comp_width = font.width(&comp, 26.);
        let width = font.width(&shown, 26.) + comp_width;
        let cursor = left + width.min(inner - 4);
        let x = cursor - width;
        c.set_clip(left, fr.y, inner, fr.h);
        if shown.is_empty() && comp.is_empty() {
            let hint = if s.mode == Mode::NinePinyin && s.library_search() {
                "九键拼音，如 64426 输入你好"
            } else if s.library_search() && s.mode != Mode::Digits {
                "输入歌名、歌手或专辑"
            } else {
                &s.hint
            };
            let hint = font.ellipsize(hint, 24., inner - 8);
            font.draw(c, left + 6, base, &hint, 24., t.text2, 255);
        } else {
            font.draw(c, x, base, &shown, 26., t.text, 255);
            font.draw(c, cursor - comp_width, base, &comp, 26., t.accent, 255);
        }
        c.rrect(cursor + 1, base - 26, 2, 30, 1, t.accent);
        c.clear_clip();

        if s.cands.is_empty() {
            let hint = match s.mode {
                Mode::Pinyin => "全键拼音 · 支持全拼和首字母",
                Mode::NinePinyin if s.comp.is_empty() => "九键拼音 · 每个字母按一次",
                Mode::NinePinyin => "没有匹配，退格修改或直接输入数字",
                _ => "",
            };
            if !hint.is_empty() && !s.mask {
                font.draw(c, CAND_ROW.x + 6, CAND_ROW.y + 32 + dy, hint, 20., t.text2, 255);
            }
        } else {
            let left = CAND_ROW.x + CAND_NAV;
            let top = CAND_ROW.y + dy;
            c.set_clip(left, top, CAND_WIDTH, CAND_ROW.h);

            for cand in &s.cands {
                let r = cand.rect;
                let dx = self.cand_offset + (cand.page as i32 - s.cand_page as i32) * CAND_WIDTH;
                let x = r.x + dx;
                let selected = cand.page == s.cand_page && r.x == left;
                if x + r.w <= left || x >= left + CAND_WIDTH {
                    continue;
                }
                if selected {
                    c.rrect(
                        x + 2,
                        top + 2,
                        r.w - 4,
                        r.h - 4,
                        11,
                        crate::canvas::mix(t.surf, t.accent, 42),
                    );
                }
                let label = font.ellipsize(&cand.word, CAND_PX as f32, r.w - 12);
                font.draw_center(
                    c,
                    x,
                    x + r.w,
                    top + 32,
                    &label,
                    CAND_PX as f32,
                    if selected { t.accent } else { t.text },
                    255,
                );
            }
            c.clear_clip();
            if s.pages() > 1 {
                for right in [false, true] {
                    let r = s.nav_rect(right);
                    let enabled = if right {
                        s.cand_page + 1 < s.pages()
                    } else {
                        s.cand_page > 0
                    };
                    icon(
                        c,
                        if right { Icon::ChevronRight } else { Icon::Back },
                        r.x + r.w / 2,
                        top + r.h / 2,
                        42,
                        if enabled { t.text } else { t.text3 },
                    );
                }
            }
        }

        // 键面。
        for (r, k) in s.key_rects(dy) {
            // Nine-key "收起" and the header share Key::Cancel, but only the
            // physical key under this finger should light up.
            let pressed = s
                .press
                .is_some_and(|(key, rect)| key == k && rect.x == r.x && rect.y + dy == r.y);
            let primary = k == Key::Ok || (k == Key::Shift && s.upper);
            let bg = if primary {
                t.text
            } else if matches!(k, Key::Ch(_)) {
                t.surf3
            } else {
                t.surf2
            };
            let bg = if pressed {
                crate::canvas::mix(bg, t.accent, self.key_mix)
            } else {
                bg
            };
            let fg = if primary { t.bg } else { t.text };
            let mid = r.y + r.h / 2;
            c.rrect(r.x, r.y, r.w, r.h, 12, bg);
            if k == Key::Back {
                draw_backspace(c, r.x + r.w / 2, mid, fg);
                continue;
            }
            if matches!(s.mode, Mode::Digits | Mode::NinePinyin) {
                if let Key::Ch(ch) = k {
                    let abc = NINE_LETTERS[ch as usize - '0' as usize];
                    if !abc.is_empty() {
                        let direct = s.mode == Mode::Digits;
                        let (num, letters) = if direct { (28, 17) } else { (18, 22) };
                        font.draw_center(
                            c,
                            r.x + 4,
                            r.x + 36,
                            mid + num / 3,
                            &ch.to_string(),
                            num as f32,
                            if direct { t.text } else { t.text2 },
                            255,
                        );
                        font.draw_center(
                            c,
                            r.x + 30,
                            r.x + r.w - 4,
                            mid + letters / 3,
                            abc,
                            letters as f32,
                            if direct { t.text2 } else { t.text },
                            255,
                        );
                        continue;
                    }
                }
            }
            let label = match k {
                Key::Ch(ch) => s.shown(ch).to_string(),
                Key::Shift => "Aa".into(),
                Key::Space => "空格".into(),
                Key::Switch(Mode::NinePinyin) if s.mode == Mode::Digits => "拼音".into(),
                Key::Switch(Mode::NinePinyin) => "九键".into(),
                Key::Switch(Mode::Digits) => "直搜".into(),
                Key::Switch(Mode::Pinyin) if matches!(s.mode, Mode::Digits | Mode::NinePinyin) => {
                    "全键".into()
                }
                Key::Switch(Mode::Pinyin) => "中文".into(),
                Key::Switch(Mode::English) => "ABC".into(),
                Key::Switch(Mode::Symbols) => "123".into(),
                Key::Cancel => "收起".into(),
                Key::Ok => s.accept.clone(),
                Key::Back => unreachable!(),
            };
            let px = if matches!(k, Key::Ch(_)) {
                25
            } else if r.w <= 60 {
                19
            } else {
                22
            };
            let label = if k == Key::Ok {
                font.ellipsize(&label, px as f32, r.w - 8)
            } else {
                label
            };
            font.draw_center(c, r.x, r.x + r.w, mid + px / 3, &label, px as f32, fg, 255);
        }
    }
}

fn draw_backspace(c: &mut Canvas, x: i32, y: i32, color: Pixel) {
    let points = [(-15, 0), (-6, -10), (14, -10), (14, 10), (-6, 10), (-15, 0)];
    for edge in points.windows(2) {
        let (a, b) = edge[0];
        let (d, e) = edge[1];
        c.line(x + a, y + b, x + d, y + e, 2, color);
    }
    c.line(x, y - 4, x + 8, y + 4, 2, color);
    c.line(x, y + 4, x + 8, y - 4, 2, color);
}

/// 面板滑入时绘制顶部的垂直偏移；命中测试用同一偏移换算逻辑坐标。
fn panel_dy(p: i32) -> i32 {
    (1024 - p.clamp(0, 1024)) * (H - PANEL_Y) / 1024
}

/// Only the four antialiased corners can expose dimmed background under the
/// opaque sheet. Keep those rows, including the rounded lower corners.
fn draw_panel(c: &mut Canvas, top: i32, alpha: u32, color: Pixel, skip: bool) {
    const R: i32 = 28;
    if skip {
        c.dim_outside(0, top + R, W, H - PANEL_Y - 2 * R, alpha);
    } else {
        c.dim_rect(0, 0, W, H, alpha);
    }
    c.rrect(0, top, W, H - PANEL_Y, R, color);
}

#[cfg(test)]
mod tests {
    use super::{InputService, Outcome, Route};

    #[test]
    fn key_feedback_ramps_once_and_ends_on_move_cancel_up_or_close() {
        let mut input = InputService::for_test();
        input.key_feedback = true;
        input.down(33, 485, 120);
        let mut levels = vec![];
        for dt in [0, 16, 32, 48, 64, 80] {
            assert!(input.animating());
            input.tick(120 + dt);
            levels.push(input.key_mix);
        }
        assert_eq!(levels, [36, 43, 50, 57, 64, 72]);
        assert!(!input.animating());
        input.down(33, 485, 210);
        input.mv(140, 485);
        assert!(!input.animating());
        input.down(33, 485, 220);
        input.cancel_press();
        assert!(!input.animating());
        input.down(33, 485, 230);
        let _ = input.up(33, 485);
        assert!(!input.animating());
        input.down(33, 485, 240);
        input.close();
        assert!(!input.animating());
        let mut legacy = InputService::for_test();
        legacy.key_feedback = false;
        legacy.down(33, 485, 5);
        assert_eq!(legacy.key_mix, 72);
        assert!(!legacy.animating());
    }

    #[test]
    fn nine_key_press_does_not_delay_search_or_confuse_the_header_cancel() {
        let mut input = InputService::for_test();
        input.key_feedback = true;
        input.s.as_mut().unwrap().mode = super::Mode::Digits;
        input.down(60, 440, 0);
        assert!(input.animating());
        assert!(input.release(60, 440, 8).is_none());
        input.down(420, 660, 10);
        assert!(input.animating());
        assert!(matches!(input.release(420, 660, 15), Some(Outcome::Accept(s)) if s == "1"));
        assert!(!input.animating());
        input.down(420, 585, 16);
        assert!(input.animating());
        assert!(input.release(420, 320, 20).is_none());
        input.down(420, 320, 23);
        assert!(!input.animating());
        assert!(matches!(input.release(420, 320, 26), Some(Outcome::Cancel)));
    }

    #[test]
    fn cancel_button_press_and_release() {
        let mut input = InputService::for_test();
        let (x, y) = (425, 320);
        input.down(x, y, 0);
        assert!(input.s.as_ref().unwrap().press.is_some());
        assert!(matches!(input.up(x, y), Some(Outcome::Cancel)));
    }

    #[test]
    fn cancel_drag_outside_does_not_fire() {
        let mut input = InputService::for_test();
        input.down(425, 320, 0);
        assert!(input.up(200, 500).is_none());
    }

    #[test]
    fn drag_off_reenter_and_release_over_candidates_do_not_type() {
        let mut input = InputService::for_test();
        input.down(33, 485, 0);
        input.mv(140, 485);
        input.mv(33, 485);
        assert!(input.up(33, 485).is_none());
        assert!(input.s.as_ref().unwrap().text.is_empty());
        input.s.as_mut().unwrap().cands = super::layout_candidates(vec!["候选".into()]);
        let c = input.s.as_ref().unwrap().cands[0].rect;
        input.down(33, 485, 0);
        assert!(input.up(c.x+4, c.y+4).is_none());
        assert!(input.s.as_ref().unwrap().text.is_empty());
        assert!(input.s.as_ref().unwrap().press.is_none());
        input.down(c.x+4, c.y+4, 0);
        assert!(input.up(c.x+4, c.y+4).is_none());
        assert_eq!(input.s.as_ref().unwrap().text, "候选");
    }

    #[test]
    fn only_a_contact_starting_and_staying_outside_can_dismiss() {
        let mut input = InputService::for_test();
        input.down(33, 485, 0);
        input.mv(33, 100);
        assert!(input.up(33,100).is_none());
        input.down(33, 100, 0);
        input.mv(33, 485);
        assert!(input.up(33,100).is_none());
        input.down(33, 100, 0);
        assert!(matches!(input.up(33,100),Some(Outcome::Cancel)));
    }

    #[test]
    fn occluded_panel_dimming_matches_all_pixels_including_clipped_corners() {
        let stride = super::W as usize + 3;
        let pixels: Vec<_> = (0..stride*super::H as usize).map(|i| (i as super::Pixel).wrapping_mul(37)).collect();
        for p in [0,1,63,212,511,901,995,1023,1024] {
            let top = super::PANEL_Y + ((1024-p)*(super::H-super::PANEL_Y))/1024;
            for clip in [false,true] {
                let render = |skip| {
                    let mut buf = pixels.clone();
                    let mut c = super::Canvas::new(&mut buf, stride, super::W, super::H);
                    if clip { c.set_clip(13, 315, 441, 390); }
                    super::draw_panel(&mut c, top, (p*140/1024) as u32, 0xdf23, skip);
                    buf
                };
                assert!(render(false)==render(true), "p={p}, clip={clip}");
            }
        }
    }

    #[test]
    fn letter_still_types_after_cancel_fix() {
        let mut input = InputService::for_test();
        // Mode::English 下 q 位于第一排；使用真实命中矩形而不是硬编码中心。
        let (r, _) = input.s.as_ref().unwrap().key_rects(0)
            .into_iter()
            .find(|(_, k)| matches!(k, super::Key::Ch('q')))
            .unwrap();
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        input.down(x, y, 0);
        assert!(input.up(x, y).is_none());
        assert_eq!(input.s.as_ref().unwrap().text, "q");
        assert_eq!(input.s.as_ref().unwrap().owner, Route::Library);
    }
}

#[cfg(test)]
#[test]
fn candidate_drag_reversal_never_commits_text() {
    let mut k=InputService::for_test();
    k.s.as_mut().unwrap().cands=layout_candidates(vec!["好".into();14]);
    k.down(254,430,10);
    for x in [230,96,250,254] {k.mv(x,429);assert_eq!(k.cand_offset,x-254);}
    assert!(k.release(254,430,80).is_none());
    assert!(k.s.as_ref().unwrap().text.is_empty());
}

#[test]
fn library_keypad_keeps_one_and_submits_digits(){
    let mut input=InputService::new();
    input.open(Route::Library,InputRequest::new("搜索音乐库","").accept("搜索"),1);
    input.tick(201);
    for (x,y) in [(50,440),(280,440),(280,584),(50,584)]{
        input.down(x,y,400);assert!(input.up(x,y).is_none());
    }
    input.down(405,657,800);
    assert!(matches!(input.up(405,657),Some(Outcome::Accept(v)) if v=="1397"));
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;

    fn tap(input: &mut InputService, key: Key) -> Option<Outcome> {
        let (r, _) = input
            .s
            .as_ref()
            .unwrap()
            .key_rects(0)
            .into_iter()
            .find(|(_, k)| *k == key)
            .unwrap();
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        input.down(x, y, 250);
        input.up(x, y)
    }

    #[test]
    fn nine_pinyin_types_and_edits_through_touch_targets() {
        let mut input = InputService::new();
        input.open(
            Route::Library,
            InputRequest::new("搜索音乐库", "").accept("搜索"),
            0,
        );
        input.tick(200);
        tap(&mut input, Key::Switch(Mode::NinePinyin));
        for ch in "64425".chars() {
            tap(&mut input, Key::Ch(ch));
        }
        tap(&mut input, Key::Back);
        tap(&mut input, Key::Ch('6'));
        let s = input.s.as_ref().unwrap();
        assert_eq!(s.comp, "64426");
        assert!(s.text.is_empty());
        assert_eq!(s.cands[0].word, "你好");
        tap(&mut input, Key::Space);
        for ch in "1094664486".chars() {
            tap(&mut input, Key::Ch(ch));
        }
        assert!(matches!(tap(&mut input, Key::Ok), Some(Outcome::Accept(s)) if s == "你好10中国"));
    }

    #[test]
    fn playlist_and_password_keep_their_defaults() {
        let mut input = InputService::new();
        input.open(Route::Library, InputRequest::new("新建歌单", "").max_len(3), 0);
        input.tick(200);
        assert_eq!(input.s.as_ref().unwrap().mode, Mode::Pinyin);
        tap(&mut input, Key::Switch(Mode::NinePinyin));
        input.debug_type("64426");
        tap(&mut input, Key::Switch(Mode::Pinyin));
        tap(&mut input, Key::Switch(Mode::Symbols));
        input.debug_type("12");
        assert!(matches!(tap(&mut input, Key::Ok), Some(Outcome::Accept(s)) if s == "你好1"));

        input.open(Route::Settings, InputRequest::new("Wi-Fi", "").mask(true), 0);
        input.tick(200);
        assert_eq!(input.s.as_ref().unwrap().mode, Mode::English);
        tap(&mut input, Key::Shift);
        input.debug_type("ab");
        tap(&mut input, Key::Switch(Mode::Symbols));
        tap(&mut input, Key::Ch(')'));
        assert!(matches!(tap(&mut input, Key::Ok), Some(Outcome::Accept(s)) if s == "Ab)"));
    }

    #[test]
    fn every_key_is_on_screen_and_clear_of_other_targets() {
        let mut input = InputService::for_test();
        let s = input.s.as_mut().unwrap();
        for mode in [
            Mode::Digits,
            Mode::NinePinyin,
            Mode::Pinyin,
            Mode::English,
            Mode::Symbols,
        ] {
            s.mode = mode;
            let keys = s.key_rects(0);
            for (i, (r, _)) in keys.iter().enumerate() {
                assert!(r.x >= 0 && r.x + r.w <= W && r.y + r.h <= H);
                if mode != Mode::Digits {
                    assert!(r.y >= CAND_ROW.y + CAND_ROW.h);
                }
                for (other, _) in &keys[..i] {
                    assert!(
                        other.x + other.w <= r.x
                            || r.x + r.w <= other.x
                            || other.y + other.h <= r.y
                            || r.y + r.h <= other.y
                    );
                }
            }
        }
    }

    #[test]
    fn variable_width_pages_share_tap_swipe_and_space_targets() {
        let mut input = InputService::for_test();
        let s = input.s.as_mut().unwrap();
        s.mode = Mode::Pinyin;
        s.comp = "hb".into();
        let long = "黑板情书".repeat(10);
        s.cands = layout_candidates(vec![
            "好吧".into(),
            "祝你幸福和平".into(),
            "黑白".into(),
            "黑帮".into(),
            long.clone(),
            "海边".into(),
        ]);
        assert_eq!(s.pages(), 3);
        for pair in s.cands.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert!(a.page < b.page || a.rect.x + a.rect.w <= b.rect.x);
        }
        let wide = s.cands[1].rect;
        assert!(wide.w >= CAND_PX * 6);
        let next = s.nav_rect(true);
        input.down(next.x + 5, 430, 0);
        input.up(next.x + 5, 430);
        assert_eq!(input.s.as_ref().unwrap().cand_page, 1);
        input.down(300, 430, 0);
        input.mv(100, 430);
        input.up(100, 430);
        input.tick(200);
        assert_eq!(input.s.as_ref().unwrap().cand_page, 2);
        tap(&mut input, Key::Space);
        assert_eq!(input.s.as_ref().unwrap().text, "海边");

        let s = input.s.as_mut().unwrap();
        s.cands = layout_candidates(vec!["好吧".into(), "祝你幸福和平".into(), long.clone()]);
        let x = wide.x + wide.w - 5;
        input.down(x, 430, 0);
        input.up(x, 430);
        assert_eq!(input.s.as_ref().unwrap().text, "海边祝你幸福和平");
        input.s.as_mut().unwrap().cands = layout_candidates(vec![long.clone()]);
        input.down(330, 430, 0);
        input.up(330, 430);
        assert!(input.s.as_ref().unwrap().text.ends_with(&long));
    }
}
