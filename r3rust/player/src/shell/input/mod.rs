//! 系统输入服务（软键盘 + 拼音输入法）。
//!
//! 任何 APP 都可以通过 `Shell::request_input` 唤起它：面板从底部滑上来，
//! 占住下半屏，上面的 APP 内容只压暗不移除，所以搜索框、Wi-Fi 密码这类
//! 「看着上下文输入」的场景都能用同一套控件。确认后宿主调用发起者的
//! `App::on_input`，输入服务本身不认识任何具体 APP。
//!
//! 三种输入法：中文（拼音全拼 + 候选栏）、英文（直接上屏）、符号数字。
//! 密码类字段（`mask`）默认起在英文模式——Wi-Fi 密码不会是拼音。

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
use crate::theme::Theme;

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
/// 候选栏一屏显示的个数。
const CANDS: usize = 6;
/// 候选栏最多生成多少个（4 页），左右滑动/箭头翻页。
const CANDS_MAX: usize = 24;
/// 候选栏左右两侧的翻页箭头宽度。
const CAND_NAV: i32 = 26;

const M_CN: u8 = 0;
const M_EN: u8 = 1;
const M_SYM: u8 = 2;
const M_NINE: u8 = 3;
const NINE_LETTERS:[&str;10]=["","","ABC","DEF","GHI","JKL","MNO","PQRS","TUV","WXYZ"];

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
    Mode,
    Cancel,
    Ok,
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
    cands: Vec<String>,
    /// 候选栏当前页（每页 `CANDS` 个）。
    cand_page: usize,
    upper: bool,
    mode: u8,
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
        self.cands = if self.mode == M_CN && !self.comp.is_empty() {
            pinyin::candidates(&self.comp, CANDS_MAX)
        } else {
            Vec::new()
        };
    }

    /// 候选一共几页。
    fn pages(&self) -> usize {
        (self.cands.len() + CANDS - 1) / CANDS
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
        if let Some(c) = self.cands.get(i).cloned() {
            self.push_str(&c);
        }
        self.comp.clear();
        self.cands.clear();
    }

    /// 空格 / 确认键：有候选就上屏第一个，否则把拼音原样留下（总比丢掉强）。
    fn commit_first(&mut self) {
        if self.comp.is_empty() {
            return;
        }
        if self.cands.is_empty() {
            // 没候选就原样上屏字母，隔音符别带进正文。
            let raw: String = self.comp.chars().filter(|c| *c != '\'').collect();
            self.push_str(&raw);
            self.comp.clear();
        } else {
            // 空格上屏当前页的第一个候选。
            self.commit(self.cand_page * CANDS);
        }
    }

    fn mode_label(&self) -> &'static str {
        match self.mode {
            M_CN => "中",
            M_EN => "英",
            _ => "123",
        }
    }

    /// 当前三排字母键的内容。
    fn letters(&self) -> (&'static str, &'static str, &'static str) {
        if self.mode == M_SYM {
            ("1234567890", "!@#$%^&*()", "-_+=/;.'")
        } else {
            ("qwertyuiop", "asdfghjkl", "zxcvbnm")
        }
    }

    /// 某个字母键实际显示的字形（英文模式下的上档）。
    fn shown(&self, ch: char) -> char {
        if self.upper && self.mode == M_EN && ch.is_ascii_alphabetic() {
            ch.to_ascii_uppercase()
        } else {
            ch
        }
    }

    /// 所有按键的位置。`dy` 用于绘制滑入动画；命中测试先把触摸换算成
    /// 面板逻辑坐标再传 0，与当前画面上的按键位置保持一致。
    fn key_rects(&self, dy: i32) -> Vec<(Rect, Key)> {
        let mut out = Vec::with_capacity(40);
        if self.mode==M_NINE{
            use Key::*;
            let keys=[Ch('1'),Ch('2'),Ch('3'),Back,Ch('4'),Ch('5'),Ch('6'),Mode,
                      Ch('7'),Ch('8'),Ch('9'),Cancel,Shift,Ch('0'),Space,Ok];
            return keys.into_iter().enumerate().map(|(n,k)|{
                let col=(n%4)as i32;
                (Rect{x:10+col*120,y:410+dy+73*(n as i32/4),w:if col==3{100}else{111},h:64},k)
            }).collect();
        }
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
        let x2 = (W - (9 * KW + 8 * GAP)) / 2;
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
        // 第三排：换档 + 7 个字母 + 退格，整排居中。
        let wide = 56;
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
            Key::Shift,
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
        // 第四排：输入法切换、分词符、空格、确认。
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
            Key::Mode,
        ));
        let qx = PAD + mw + GAP;
        out.push((
            Rect {
                x: qx,
                y: y4,
                w: qw,
                h: KEY_H,
            },
            Key::Ch('\''),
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

    /// 候选格子的位置（中间 `CANDS` 格，两侧留给翻页箭头）。
    fn cand_rect(&self, i: usize) -> Rect {
        let ix = CAND_ROW.x + CAND_NAV;
        let iw = CAND_ROW.w - 2 * CAND_NAV;
        let cw = iw / CANDS as i32;
        Rect {
            x: ix + i as i32 * cw,
            y: CAND_ROW.y,
            w: cw,
            h: CAND_ROW.h,
        }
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
        let mode = if req.mask { M_EN } else if owner==Route::Library && req.accept=="搜索" && req.initial.chars().all(|c|c.is_ascii_digit()){M_NINE}else { M_CN };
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
        s.refresh();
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
        self.key_start = (self.key_feedback && s.press.is_some_and(|(key,_)| key != Key::Cancel))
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
                    dx.clamp(-CAND_ROW.w+2*CAND_NAV,CAND_ROW.w-2*CAND_NAV)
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
                    let from=offset+(s.cand_page as i32-before as i32)*(CAND_ROW.w-2*CAND_NAV);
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
                let ix = CAND_ROW.x + CAND_NAV;
                let iw = CAND_ROW.w - 2 * CAND_NAV;
                let cw = iw / CANDS as i32;
                let i = ((x - ix).max(0) / cw) as usize;
                let gi = s.cand_page * CANDS + i;
                if i < CANDS && gi < s.cands.len() && s.cand_rect(i).contains(ax, ay) {
                    s.commit(gi);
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
                let upper = s.upper && ch.is_ascii_alphabetic();
                if s.mode == M_CN && !upper {
                    // 中文模式下字母进拼音串，凑够一个音节就出候选；
                    // 每按一个键都重新标注音节边界，框里直接显示 ni'hao。
                    if s.comp.chars().count() < 32 {
                        s.comp.push(ch.to_ascii_lowercase());
                        s.comp = pinyin::auto_separate(&s.comp);
                    }
                    s.refresh();
                } else if upper {
                    s.push(ch.to_ascii_uppercase());
                } else {
                    s.push(ch);
                }
                s.upper = false;
                None
            }
            Key::Shift if s.mode==M_NINE=>{s.mode=M_EN;None}
            Key::Shift => {
                s.upper = !s.upper;
                None
            }
            Key::Back => {
                if !s.comp.is_empty() {
                    s.comp.pop();
                    // 删掉字母后如果剩下一个孤立的分隔符，一起删掉。
                    if s.comp.ends_with('\'') {
                        s.comp.pop();
                    }
                    s.comp = pinyin::auto_separate(&s.comp);
                    s.refresh();
                } else {
                    s.text.pop();
                }
                None
            }
            Key::Space => {
                if s.mode == M_CN {
                    if !s.comp.is_empty() {
                        s.commit_first();
                    } else {
                        s.push(' ');
                    }
                } else {
                    s.push(' ');
                }
                None
            }
            Key::Mode => {
                s.mode = if s.owner==Route::Library && s.accept=="搜索" && !s.mask{
                    (s.mode+1)%4
                }else{(s.mode+1)%3};
                s.upper = false;
                s.comp.clear();
                s.refresh();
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
            mode: M_EN,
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
        let dy = (1024 - self.p.clamp(0, 1024)) * (H - PANEL_Y) / 1024;
        draw_panel(c, PANEL_Y + dy, (self.p.clamp(0, 1024) * 140 / 1024) as u32,
                   t.surf, self.skip_occluded_dim);

        // 标题 + 取消。
        font.draw(
            c,
            20,
            TITLE_BASE + dy,
            &s.title,
            22.0,
            t.text2,
            235,
        );
        let cr = s.cancel_rect();
        if s.press.is_some_and(|(key,_)| key == Key::Cancel) {
            c.rrect(cr.x, cr.y + dy, cr.w, cr.h, 12, t.surf3);
        }
        font.draw_center(
            c,
            cr.x,
            cr.x + cr.w,
            cr.y + 30 + dy,
            "取消",
            22.0,
            t.accent,
            255,
        );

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
        let mut x = fr.x + 14;
        if shown.is_empty() && s.comp.is_empty() {
            font.draw(c, x, base, &s.hint, 24.0, t.text3, 200);
        } else if !shown.is_empty() {
            font.draw(c, x, base, &shown, 26.0, t.text, 255);
            x += font.width(&shown, 26.0);
        }
        if !s.comp.is_empty() {
            font.draw(c, x, base, &s.comp, 26.0, t.accent, 255);
            x += font.width(&s.comp, 26.0);
        }
        if x < fr.x + fr.w - 20 {
            c.rrect(x + 1, base - 26, 2, 30, 1, t.accent);
        }

        // 候选栏。
        if s.cands.is_empty() {
            let hint = if s.mode == M_CN {
                "拼音输入，如 nihao"
            } else {
                ""
            };
            if !hint.is_empty() && !s.mask {
                font.draw(
                    c,
                    CAND_ROW.x + 6,
                    CAND_ROW.y + 32 + dy,
                    hint,
                    20.0,
                    t.text3,
                    170,
                );
            }
        } else {
            let pages = s.pages();
            let dx=self.cand_offset;
            let width=CAND_ROW.w-2*CAND_NAV;
            c.set_clip(CAND_ROW.x+CAND_NAV,CAND_ROW.y+dy,width,CAND_ROW.h);
            let lo=s.cand_page.saturating_sub(usize::from(dx>0))*CANDS;
            let hi=((s.cand_page+1+usize::from(dx<0))*CANDS).min(s.cands.len());
            for gi in lo..hi {
                let cand=&s.cands[gi];
                let mut r=s.cand_rect(gi%CANDS);
                r.x+=dx+(gi as i32/CANDS as i32-s.cand_page as i32)*width;
                let first=gi==0;
                if first {
                    c.rrect(r.x, r.y + dy, r.w - 4, r.h, 12, t.surf3);
                }
                font.draw_center(
                    c,
                    r.x,
                    r.x + r.w - 4,
                    r.y + 33 + dy,
                    cand,
                    26.0,
                    if first { t.text } else { t.text2 },
                    255,
                );
            }
            c.clear_clip();
            // 前后还有候选时，两侧给个可点的箭头；也支持直接左右滑动。
            let a = if s.cand_page > 0 { 255 } else { 70 };
            let b = if s.cand_page + 1 < pages { 255 } else { 70 };
            let lr = s.nav_rect(false);
            font.draw_center(c, lr.x, lr.x + lr.w, lr.y + 33 + dy, "<", 26.0, t.text2, a);
            let rr = s.nav_rect(true);
            font.draw_center(c, rr.x, rr.x + rr.w, rr.y + 33 + dy, ">", 26.0, t.text2, b);
        }

        // 键面。
        for (r, k) in s.key_rects(dy) {
            if s.mode==M_NINE{
                let pressed=s.press.is_some_and(|(key,_)|key==k);
                let bg=if k==Key::Ok{t.accent}else if pressed{t.surf3}else{t.surf2};
                c.rrect(r.x,r.y,r.w,r.h,12,bg);
                if let Key::Ch(ch)=k{
                    let abc=NINE_LETTERS[ch as usize-'0' as usize];
                    font.draw_center(c,r.x,r.x+if abc.is_empty(){r.w}else{46},r.y+43,&ch.to_string(),29.,t.text,255);
                    font.draw_center(c,r.x+40,r.x+r.w-5,r.y+40,abc,16.,t.text2,255);
                }else{
                    let label=match k{Key::Mode=>"拼音",Key::Shift=>"全键",Key::Back=>"删除",Key::Cancel=>"收起",Key::Space=>"空格",_=>"搜索"};
                    font.draw_center(c,r.x,r.x+r.w,r.y+41,label,22.,if k==Key::Ok{t.on_accent}else{t.text},255);
                }
                continue
            }
            let (label, primary) = match k {
                Key::Ch(ch) => (s.shown(ch).to_string(), false),
                Key::Shift => ("Aa".to_string(), s.upper),
                Key::Back => ("删除".to_string(), false),
                Key::Space => ("空格".to_string(), false),
                Key::Mode => (s.mode_label().to_string(), s.mode != M_CN),
                Key::Cancel => ("取消".to_string(), false),
                Key::Ok => (s.accept.clone(), true),
            };
            let mut bg = if primary { t.accent } else { t.surf2 };
            if s.press.is_some_and(|(key, rect)| key == k && rect.x == r.x && rect.y + dy == r.y) {
                bg = crate::canvas::mix(bg, if primary { t.text } else { t.accent }, self.key_mix);
            }
            c.rrect(r.x, r.y, r.w, r.h, 10, bg);
            let fg = if primary { t.on_accent } else { t.text };
            let px = if matches!(k, Key::Back | Key::Mode | Key::Space) {
                19.0
            } else {
                22.0
            };
            font.draw_center(
                c,
                r.x,
                r.x + r.w,
                r.y + r.h / 2 + 8,
                &label,
                px,
                fg,
                255,
            );
        }
    }
}

/// 面板滑入时绘制顶部的垂直偏移；命中测试用同一偏移换算逻辑坐标。
fn panel_dy(p: i32) -> i32 {
    (1024 - p.clamp(0, 1024)) * (H - PANEL_Y) / 1024
}

/// Only the four antialiased corners can expose dimmed background under the
/// opaque sheet. Keep those rows, including the rounded lower corners.
fn draw_panel(c: &mut Canvas, top: i32, alpha: u32, color: u16, skip: bool) {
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
        input.s.as_mut().unwrap().cands = vec!["候选".into()];
        let c = input.s.as_ref().unwrap().cand_rect(0);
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
        let pixels: Vec<_> = (0..stride*super::H as usize).map(|i| (i as u16).wrapping_mul(37)).collect();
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
        // M_EN 下 q 位于第一排；使用真实命中矩形而不是硬编码中心。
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
    k.s.as_mut().unwrap().cands=vec!["好".into();14];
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
