//! 全屏播放器：盖在主页/音乐库之上的 sheet。弹出、下滑收起、边缘手势等
//! 宿主负责转场，播放器负责封面手势、传输键、进度、队列、收藏、歌词与歌曲信息。
//! 与音频服务共享进度。歌词和文件信息由后台任务按当前曲目读取。
use super::{home::bold, icons::symbol};
use crate::canvas::{blend565, rgb, Canvas};
use crate::font::Text;
use crate::motion::{pixels,follow,finish,ease_out,ease_in_out, spring, ScrollState, Tween};
use crate::shell::{
    app::App, fmt_size, fmt_time, writer::LatestWriter, Rect, Repeat, Route, Shell, ART_B, H, W,
};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

include!("player_cover.rs");
include!("player_sheet.rs");
include!("player_panels.rs");
include!("player_words.rs");
const ART_X: i32 = 74;
const ART_Y: i32 = 100;
const ART_S: i32 = 332;
const PANEL_TOP: i32 = 0;
const PANEL_HEAD: i32 = 146;
const LIST_ROW: i32 = 93;
const LYR_LINE: i32 = 78;
const INFO_ROW: i32 = 67;

const FOOT: i32 = 608;
type Lines = Vec<(u32, String)>;
type Reply=(u64,Lines,Option<crate::metadata::Tags>);
type Job = (String, bool, Sender<Reply>);
fn metadata((path, lyrics, tx): Job) {
    let size = std::fs::metadata(&path).map_or(0, |m| m.len());
    let lines = if lyrics { read_lrc(&path) } else { vec![] };
    let _ = tx.send((size, lines,crate::metadata::read(&path)));
}
fn accent(dark: bool) -> u16 {
    if dark {
        rgb(255, 94, 36)
    } else {
        rgb(206, 61, 9)
    }
}
fn format_line(host: &Shell) -> String {
    let p = &host.playback;
    let Some(m) = &p.media else {
        return "正在播放".into();
    };
    let mut s = m.ext.to_ascii_uppercase();
    if p.rate > 0 {
        let mut rate = format!("{}.{:03}", p.rate / 1000, p.rate % 1000);
        while rate.ends_with('0') {
            rate.pop();
        }
        if rate.ends_with('.') {
            rate.pop();
        }
        s.push_str(&format!("  ·  {rate} kHz"));
    }
    if p.bits > 0 {
        s.push_str(&format!("  ·  {} bit", p.bits));
    }
    s
}

pub struct PlayerApp {
    cache_player_cover: bool,
    reader: Option<LatestWriter<Job>>,
    pending: Option<Receiver<Reply>>,
    requested: Option<(String, bool)>,
    favorites: Vec<usize>,
    favorites_key: (u64, u64),
    swipe: i32,
    tools: CoverTools,
    cover_return: Option<Tween>,
    /// 拖动进度时显示的比例 0..=1024
    seek: PrecisionSeek,
    scrub_locked:bool,
    pressed: Option<(Hit, Rect, u64)>,
    drag: Drag,
    /// 当前面板与展开进度（0 = 收起，1024 = 完全展开）。
    sheet:SongSheet,
    panel: Panel,
    panel_p: i32,
    panel_anim: Option<Tween>,
    /// 面板内容滚动偏移 + 手势（列表/歌词/信息共用，切换面板时归零）。
    scroll: i32,
    gesture: ScrollState,
    /// 当前曲目的歌词（起始毫秒, 文本）与它对应的曲目路径。
    lyr: Vec<(u32, String)>,
    center: Option<Tween>,
    lyr_cur: i32,
    /// 用户手动滚过歌词的时间点，之后几秒内不再自动居中。
    lyr_manual: u64,

    info_size: u64,
    lyric_key:Option<crate::shell::preferences::Key>,
    panel_tools:PanelTools,
    info_tags:Option<crate::metadata::Tags>,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Back,
    Play,
    Prev,
    Next,
    Library,
    Favorite,
    Ab,
    Speed,
    Cover,
    Playlist,
    Names,
    More,Info,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Pending {
        x0: i32,
        y0: i32,
    },
    Cover { x0:i32, start:i32 },
    Dismiss { y0:i32, p0:i32 },
    Scrub,
    /// 面板内的列表手势（滚动或点选）。
    Panel,
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    None,
    Favorites,
    Playlist,
    Lyrics,
    Info,
}

pub(crate) const TRANSPORT_Y: i32 = 542;
fn scrub_rect() -> Rect {
    Rect {
        x: 30,
        y: TRANSPORT_Y,
        w: 420,
        h: 69,
    }
}
fn button(cx: i32) -> Rect {
    Rect {
        x: cx - 44,
        y: FOOT + 5,
        w: 88,
        h: 84,
    }
}
fn play_rect() -> Rect {
    button(240)
}
fn prev_rect() -> Rect {
    button(144)
}
fn next_rect() -> Rect {
    button(336)
}
/// 面板顶边：`p` 为展开进度，0 时整块藏在屏幕下沿之外。
fn panel_top(p: i32) -> i32 {
    PANEL_TOP + pixels(1024-p,H-PANEL_TOP)
}

fn panel_view() -> (i32, i32) {
    (PANEL_HEAD, FOOT - PANEL_HEAD)
}
impl PlayerApp {
    pub fn new() -> PlayerApp {
        PlayerApp {
            cache_player_cover: std::env::var_os("R3_UX_PLAYER_ART").is_none_or(|v| v != "0"),
            reader: None,
            pending: None,
            requested: None,
            favorites: vec![],
            favorites_key: (u64::MAX, u64::MAX),
            swipe: 0,
            tools: CoverTools::default(),
            cover_return:None,
            seek: PrecisionSeek::default(),
            scrub_locked:false,
            pressed: None,
            drag: Drag::None,
            sheet:Default::default(),
            panel: Panel::None,
            panel_p: 0,
            panel_anim: None,
            scroll: 0,
            gesture: ScrollState::new(),
            lyr: Vec::new(),
            center: None,
            lyr_cur: -1,
            lyr_manual: 0,

            info_size: 0,
            lyric_key:None,
            panel_tools:Default::default(),
            info_tags:None,
        }
    }

    fn open_panel(&mut self, host: &mut Shell, p: Panel, now: u64) {
        self.tools=CoverTools::default();
        if self.panel == p {
            self.close_panel(now);
            return;
        }
        if p == Panel::Playlist {
            host.ensure_queue();
        }
        self.center = None;
        self.scroll = 0;
        self.lyr_manual = 0;
        self.panel_tools=Default::default();
        self.panel = p;
        self.gesture.cancel();
        self.drag = Drag::None;
        self.pressed = None;
        self.panel_anim = Some(Tween {
            from: self.panel_p.max(0),
            to: 1024,
            t0: now,
            dur: 260,
            curve: spring,
        });
        match p {
            Panel::Favorites => self.refresh_favorites(host),
            Panel::Playlist => self.locate_queue(host),
            Panel::Lyrics => {
                self.ensure_lyrics(host);
                self.lyr_cur = -1;
                self.sync_lyrics(host, now);
            }
            Panel::Info => {
                self.ensure_info(host);
                self.scroll = 0;
            }
            Panel::None => {}
        }
    }

    fn close_panel(&mut self, now: u64) {
        self.panel_tools=Default::default();
        self.center = None;
        self.panel_anim = Some(Tween {
            from: self.panel_p,
            to: 0,
            t0: now,
            dur: 220,
            curve: ease_in_out,
        });
        self.gesture.cancel();
    }

    fn max_scroll(&self, host: &Shell) -> i32 {
        let (_, view) = panel_view();
        let content = match self.panel {
            Panel::Favorites => self.favorites.len() as i32 * LIST_ROW,
            Panel::Playlist => return (host.queue.len() as i32*QROW-(FOOT-QUEUE_TOP)).max(0),
            Panel::Lyrics => {let (head,end,line)=self.lyric_geometry(host);return (self.lyr.len() as i32*line-(end-head)).max(0)},
            Panel::Info => return (INFO_HEADER+self.info_rows(host).len() as i32*INFO_ROW-(FOOT-INFO_TOP)).max(0),
            Panel::None => 0,
        };
        (content - view).max(0)
    }

    fn refresh_favorites(&mut self, h: &Shell) {
        let key = (h.tracks_revision, h.favorites_rev);
        if self.favorites_key == key {
            return;
        }
        self.favorites_key = key;
        self.favorites = h
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| h.is_favorite(t))
            .map(|(i, _)| i)
            .collect();
        self.scroll = 0;
    }
    fn ensure_lyrics(&mut self, h: &Shell) {
        let t=h.playback.track_index().and_then(|i|h.tracks.get(i));
        if self.lyric_key.as_ref().map(|(p,start)|(p.as_str(),*start))!=t.map(|v|(v.path.as_str(),v.start_ms)){
            self.lyric_key=t.map(crate::shell::preferences::key);
            self.lyr_manual=0;self.center=None;self.scroll=0;
            self.panel_tools=Default::default();
        }
        self.request(h, true)
    }
    fn ensure_info(&mut self, h: &Shell) {
        self.request(h, false)
    }
    fn request(&mut self, h: &Shell, lyrics: bool) {
        let path = h.playback.art_key().unwrap_or_default();
        if self
            .requested
            .as_ref()
            .is_some_and(|(prev, full)| prev == path && (*full || !lyrics))
        {
            return;
        }
        // A separate reply channel makes a late result from the previous track unreachable.
        self.pending = None;
        self.lyr.clear();
        self.lyr_cur = -1;
        self.info_size = 0;
        self.info_tags=None;
        self.scroll = 0;
        self.center = None;
        self.lyr_manual = 0;
        self.gesture.cancel();
        self.requested = Some((path.into(), lyrics));
        if path.is_empty() {
            return;
        }
        if self.reader.is_none() {
            self.reader = LatestWriter::with_kind("track-details", "metadata", metadata).ok();
        }
        if let Some(w) = &self.reader {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            w.submit((path.into(), lyrics, tx));
        }
    }
    fn cue_ms(host: &Shell) -> u32 {
        host.playback
            .track_index()
            .and_then(|i| host.tracks.get(i))
            .map_or(0, |t| t.start_ms)
    }
    fn sync_lyrics(&mut self, host: &Shell, now: u64) {
        if self.lyr.is_empty() || self.plain() {
            return;
        }
        let rate = host.playback.rate.max(1) as u64;
        let ms = host.playback.pos as u64 * 1000 / rate;
        let ms=(ms as i64+Self::cue_ms(host) as i64+self.offset_ms(host)as i64).clamp(0,u32::MAX as i64)as u32;
        let idx = self.lyr.partition_point(|e| e.0 <= ms) as i32 - 1;
        self.lyr_cur = idx;
        if matches!(self.drag,Drag::Panel|Drag::Dismiss{..})
            || self.gesture.animating()
            || self.lyr_manual != 0 && now.saturating_sub(self.lyr_manual) < 5000
        {
            return;
        }
        self.lyr_manual = 0;
        let (head,end,line)=self.lyric_geometry(host);
        let target = (idx * line + line / 2 - (end-head) / 2).clamp(0, self.max_scroll(host));
        if self.scroll == target {
            self.center = None;
            return;
        }
        if self.center.is_none_or(|t| t.to != target) {
            self.center = Some(Tween {
                from: self.scroll,
                to: target,
                t0: now,
                dur: 250,
                curve: ease_in_out,
            });
        }
        if let Some(t) = self.center {
            if t.done(now) {
                self.scroll = t.to;
                self.center = None;
            } else {
                self.scroll = t.value(now);
            }
        }
    }

    fn tap_panel(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        if self.panel==Panel::Playlist {self.tap_queue(h,x,y,now);return}
        if self.panel==Panel::Lyrics && self.lyric_tap(h,x,y,now){return}
        if self.panel==Panel::Info && (INFO_TOP..FOOT).contains(&y) && (141..208).contains(&(y-INFO_TOP+self.scroll)) {
            if h.playback.track_index().is_some(){h.from_player(Route::Library,[33,34,37][(x.clamp(0,W-1)/160) as usize],now)}
            return
        }
        if y < 120 {
            if x < 85 {
                if self.panel == Panel::Favorites && !h.playback.is_loaded() {
                    h.close_player(now)
                }
                self.close_panel(now)
            } else if x>380 && self.panel==Panel::Favorites {h.cycle_repeat()}
            else if x<168 && self.panel==Panel::Favorites {
                h.toggle_shuffle()
            }
            return;
        }
        if y >= FOOT {
            if self.panel == Panel::Favorites && !h.playback.is_loaded() && x > 92 {
                self.refresh_favorites(h);
                if self.favorites.is_empty() {
                    h.show_toast("还没有收藏歌曲".into());
                    return;
                }
                h.queue = self.favorites.clone();
                let index = if x < 190 { h.queue.len() - 1 } else { 0 };
                if x > 382 {
                    self.open_panel(h, Panel::Playlist, now)
                } else {
                    h.play_track(h.queue[index]);
                    self.close_panel(now)
                }
                return;
            }
            match x {
                0..=92 => {
                    if self.panel == Panel::Favorites && !h.playback.is_loaded() {
                        self.close_panel(now);
                        h.close_player(now)
                    } else {
                        self.close_panel(now)
                    }
                }
                93..=189 => h.prev_track(),
                190..=289 => h.toggle_play(),
                290..=382 => h.next_track(),
                _ => {
                    if self.panel == Panel::Playlist {
                        self.close_panel(now)
                    } else {
                        self.open_panel(h, Panel::Playlist, now)
                    }
                }
            }
            return;
        }
        let row = y - PANEL_HEAD + self.scroll;
        if y < PANEL_HEAD || row < 0 {
            return;
        }
        match self.panel {
            Panel::Favorites => {
                if let Some(&gi) = self.favorites.get((row / LIST_ROW) as usize) {
                    h.queue = self.favorites.clone();
                    h.play_track(gi);
                    self.close_panel(now);
                }
            }
            _ => {}
        }
    }
}

impl App for PlayerApp {
    fn shortcut(&mut self, host: &mut Shell, id: u8, now: u64) {
        self.sheet=Default::default();
        let p = match id {
            13 => Panel::Playlist,
            15 => Panel::Favorites,
            _ => return,
        };
        if self.panel != p || self.panel_anim.is_some_and(|t| t.to == 0) {
            if self.panel == p {
                self.panel = Panel::None
            }
            self.open_panel(host, p, now);
        }
    }
    fn assets_pending(&self) -> bool {
        self.pending.is_some()
    }
    fn poll_assets(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok((bytes, lines,tags)) => {
                self.info_tags=tags;
                self.info_size = bytes;
                self.lyr = lines;
                self.lyr_cur = -1;
            }
            Err(TryRecvError::Disconnected) => {}
        }
        self.pending = None;
        true
    }
    fn id(&self) -> Route {
        Route::NowPlaying
    }

    /// 上滑回主页时 sheet 缩回的区域（主页音乐小部件附近）。
    fn origin(&self) -> Rect {
        Rect {
            x: 24,
            y: 140,
            w: 432,
            h: 300,
        }
    }

    /// 播放器自己画返回箭头（语义是“收起 sheet”），不用宿主的标准返回区。
    fn depth(&self) -> usize {usize::from(self.sheet.active()||self.panel!=Panel::None)}
    fn back_begin(&mut self,_:&mut Shell,_:i32)->bool { self.sheet.active()||self.panel!=Panel::None }
    fn back(&mut self,h:&mut Shell)->bool {
        if self.panel_tools.options!=Options::None {self.panel_tools.options=Options::None;return true}
        if self.panel_tools.edit{self.panel_tools=Default::default();return true}
        if self.full(h){self.full_lyrics(h,false,h.frame_now());return true}
        if self.sheet.active(){self.sheet=Default::default();return true}
        if self.tools.open {self.tools.hide(h.frame_now());return true}
        if self.panel==Panel::None {return false}
        if self.panel==Panel::Favorites && !h.playback.is_loaded() { h.close_player(h.frame_now()); }
        self.panel_tools=Default::default();
        self.panel=Panel::None;
        self.panel_p=0;
        self.panel_anim=None;
        self.scroll=0;
        true
    }
    fn host_back(&self) -> bool {
        false
    }

    /// 被当作整页绘制时（缩回桌面的转场、快照），就是贴满全屏的一层。
    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, now: u64) {
        self.draw_layer(host, c, font, now, 0, 255);
    }

    fn scrubbing(&self) -> bool {
        self.drag == Drag::Scrub && self.panel == Panel::None
    }

    fn bare_player(&self) -> bool {
        !self.sheet.active() && self.panel == Panel::None && self.panel_p == 0 && self.panel_anim.is_none()
            // Never prime either physical back buffer with an intermediate sleeve.
            && self.swipe == 0 && self.cover_return.is_none() && !self.tools.active()
            && !(self.drag==Drag::Scrub && self.seek.divisor>1)
    }

    fn draw_transport_rows(&self, host: &Shell, c: &mut Canvas, font: &mut Text) -> bool {
        if !self.bare_player() {
            return false;
        }
        let y = TRANSPORT_Y;
        c.rect(0, y, W, H - y, Self::background(host));
        c.set_clip(0, y, W, H - y);
        self.draw_transport(host, c, font, 0, 255);
        c.clear_clip();
        true
    }

    fn draw_layer(
        &mut self,
        host: &mut Shell,
        c: &mut Canvas,
        font: &mut Text,
        _now: u64,
        dy: i32,
        alpha: u32,
    ) {
        let t = host.th;
        c.set_clip(0, dy.max(0), W, H - dy.max(0));
        let bg = Self::background(host);
        if dy == 0 {
            c.fill(bg)
        } else {
            c.rrect(0, dy, W, H + 36, 32, bg)
        }
        if self.panel_p < 1024 {
            symbol(c, "down", 39, dy + 67, t.text);
            symbol(c, "more", 441, dy + 67, t.text);
            let ab = host.prefs.get("ab") == 1;
            let speed = host.prefs.get("speed") == 1;
            if ab {
                let text = match host.prefs.ab {
                    None => "A–B",
                    Some((_, None)) => "设 B",
                    _ => "结束",
                };
                font.draw_center(c, 94, 174, dy + 76, text, 23., host.accent(), 255)
            }
            if speed {
                let label = SPEEDS
                    [host.prefs.get("rate").clamp(0, 7) as usize];
                font.draw_center(c, 306, 386, dy + 76, label, 23., host.accent(), 255)
            }
            let line = if ab || speed {
                host.playback
                    .media
                    .as_ref()
                    .map_or(String::new(), |m| m.ext.to_ascii_uppercase())
            } else {
                format_line(host)
            };
            let format = font.ellipsize(&line, 23., if ab || speed { 129 } else { 311 });
            font.draw_center(c, 0, W, dy + 74, &format, 23., t.text2, 255);
            if host.playback.is_loaded() {
                host.ensure_art_for_playback();
                self.draw_carousel(host,c,font,dy,alpha);
                let title = font.ellipsize(host.playback.title(), 43., 351);
                bold(font, c, 30, dy + 491, &title, 43., t.text);
                let singer=host.playback.track_index().and_then(|i|host.tracks.get(i)).map_or(host.playback.subtitle(),|t|if t.artist.is_empty(){"未知歌手"}else{&t.artist});
                let sub = font.ellipsize(singer, 27., 360);
                font.draw(c, 30, dy + 526, &sub, 27., t.text2, 245);
                let liked = host.liked();
                symbol(
                    c,
                    if liked { "heartOn" } else { "heart" },
                    432,
                    dy + 495,
                    if liked { accent(t.dark) } else { t.text },
                );
                self.draw_transport(host, c, font, dy, alpha);
            } else {
                font.draw_center(c, 0, W, dy + 332, "暂无播放", 37., t.text, 255);
                font.draw_center(c, 0, W, dy + 390, "轻点下方曲库选择歌曲", 26., t.text2, 255);
                symbol(c, "library", 48, dy + 656, t.text);
            }
        }
        self.draw_panel(host, c, font, dy);
        self.sheet.draw(host,c,font,dy);
        self.draw_options(host,c,font,dy,_now);
        c.clear_clip();
    }

    fn touch_down(&mut self, _host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        if self.panel_tools.options!=Options::None {self.panel_tools.down=Some((x,y));return true}
        if self.panel==Panel::Playlist && self.panel_anim.is_none() && self.lift_down(_host,x,y,now){return true}
        if self.sheet.active(){self.sheet.down=Some((x,y,self.sheet.offset));self.sheet.anim=None;return true}
        // 面板打开时它就是模态层：只处理关闭、滚动和点选。
        if self.panel != Panel::None {
            self.center = None;
            if self.panel_anim.take().is_some() {
                self.drag=Drag::Dismiss{y0:y,p0:self.panel_p};
                return true;
            }
            self.gesture.start(self.scroll, y);
            self.drag = Drag::Panel;
            return true;
        }
        if (ART_Y..ART_Y+ART_S).contains(&y) && self.cover_return.take().is_some() {
            self.drag=Drag::Cover{x0:x,start:self.swipe};
            return true;
        }
        if !(ART_Y..ART_Y+ART_S).contains(&y) {self.tools.hide(now);}
        let hit = [
            (
                Hit::Ab,
                Rect {
                    x: 98,
                    y: 40,
                    w: if _host.prefs.get("ab") == 1 { 80 } else { 0 },
                    h: 65,
                },
            ),
            (
                Hit::Speed,
                Rect {
                    x: 305,
                    y: 40,
                    w: if _host.prefs.get("speed") == 1 { 77 } else { 0 },
                    h: 65,
                },
            ),
            (
                Hit::Back,
                Rect {
                    x: 0,
                    y: 40,
                    w: 98,
                    h: 65,
                },
            ),
            (
                Hit::More,
                Rect {
                    x: 382,
                    y: 40,
                    w: 98,
                    h: 65,
                },
            ),
            (Hit::Info,Rect{x:178,y:40,w:126,h:60}),
            (Hit::Play, play_rect()),
            (Hit::Prev, prev_rect()),
            (Hit::Next, next_rect()),
            (Hit::Library, button(48)),
            (Hit::Playlist, button(432)),
            (
                Hit::Favorite,
                Rect {
                    x: 383,
                    y: 441,
                    w: 97,
                    h: 100,
                },
            ),
            (
                Hit::Names,
                Rect {
                    x: 0,
                    y: 441,
                    w: 383,
                    h: 100,
                },
            ),
            (
                Hit::Cover,
                Rect {
                    x: 0,
                    y: ART_Y,
                    w: W,
                    h: ART_S,
                },
            ),
        ]
        .into_iter()
        .find(|(_, r)| r.contains(x, y));
        if let Some((h, r)) = hit {
            self.pressed = Some((h, r, now));
            self.drag = Drag::Pending { x0: x, y0: y };
            return true;
        }
        let sb = scrub_rect();
        if sb.contains(x, y) {
            self.seek=PrecisionSeek::at(x,y);
            self.scrub_locked=false;
            self.drag = Drag::Scrub;
            return true;
        }
        false
    }

    fn touch_move(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        if self.panel_tools.options!=Options::None{return}
        if self.panel_tools.lift.is_some(){self.lift_update(host,y,now);return}
        if self.sheet.active(){self.sheet.move_to(y);return}
        match self.drag {
            Drag::Pending { x0, y0 } => {
                let dx = x - x0;
                let dy = y - y0;
                if self.pressed.is_some_and(|(hit, _, _)| hit == Hit::Cover)
                    && dx.abs() > dy.abs()
                    && dx.abs() > 8
                {
                    self.pressed=None;
                    self.tools=CoverTools::default();
                    self.drag=Drag::Cover{x0,start:0};
                    self.swipe=dx.clamp(-PITCH,PITCH);
                } else if self.pressed.is_some_and(|(hit,_,_)|hit==Hit::Cover) && -dy>8 && -dy>dx.abs() {
                    self.pressed=None;
                    self.open_panel(host,Panel::Lyrics,now);
                    self.panel_anim=None;
                    self.panel_p=follow(0,-dy,H);
                    self.drag=Drag::Dismiss{y0,p0:0};
                } else if dy > 8 && dy > dx.abs() {
                    self.swipe = 0;
                    // 下滑：交给宿主，让 sheet 跟手收起
                    self.pressed = None;
                    self.drag = Drag::None;
                    host.begin_player_drag(y0, now);
                } else if dx.abs() > 36 || dy.abs() > 42 {
                    self.swipe = 0;
                    self.pressed = None;
                    self.drag = Drag::None;
                }
            }
            Drag::Scrub => {
                if !self.scrub_locked {
                    let dx=(x-host.tx0).abs();
                    if y-host.ty0>8 && y-host.ty0>dx {
                        self.drag=Drag::None;
                        host.begin_player_drag(host.ty0,now);
                        return;
                    }
                    self.scrub_locked=dx>7 || host.ty0-y>10;
                }
                self.seek.update(x,y);
            }
            Drag::Cover{x0,start} => self.swipe=(start+x-x0).clamp(-PITCH,PITCH),
            Drag::Dismiss{y0,p0} => self.panel_p=follow(p0,y0-y,H),
            Drag::Panel => {
                if host.ty0<115 && !self.panel_tools.edit && !self.full(host) && y-host.ty0>8 && y-host.ty0>(x-host.tx0).abs() {
                    self.gesture.cancel();
                    self.drag=Drag::Dismiss{y0:host.ty0,p0:1024};
                    self.panel_p=follow(1024,host.ty0-y,H);
                    return;
                }
                let max = self.max_scroll(host);
                if self.gesture.mv(&mut self.scroll, y, max) && self.panel == Panel::Lyrics {
                    if !self.plain(){self.lyr_manual = now;}
                }
            }
            Drag::None => {}
        }
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        if self.panel_tools.options!=Options::None{self.options_up(host,x,y,now);return}
        if self.panel_tools.lift.is_some(){self.drop_queue(host,y,now);return}
        if self.sheet.active(){self.sheet_up(host,x,y,now);return}
        match self.drag {
            Drag::Pending { .. } => {
                if let Some((hit, r, t0)) = self.pressed.take() {
                    if hit==Hit::Favorite && r.contains(x,y) && now.saturating_sub(t0)>=480 {
                        self.sheet.show(now);
                        self.sheet.page=SongPage::Rating;
                    } else if r.contains(x, y) && now.saturating_sub(t0) < 600 {
                        match hit {
                            Hit::Back => host.close_player(now),
                            Hit::Play => host.toggle_play(),
                            Hit::Prev => host.prev_track(),
                            Hit::Next => host.next_track(),
                            Hit::Library => {
                                host.modal_from = Route::Library;
                                host.close_player(now);
                            }
                            Hit::Favorite => host.toggle_like(),
                            Hit::Ab => {
                                let n = host.playback.pos / host.playback.rate.max(1);
                                match host.prefs.ab {
                                    None => {
                                        if host.playback.total > 0 {
                                            host.prefs.ab = Some((n, None));
                                            host.show_toast("已设起点，移动到终点后点设 B".into())
                                        }
                                    }
                                    Some((a, None)) if n > a => {
                                        host.prefs.ab = Some((a, Some(n)));
                                        host.seek_sec(a)
                                    }
                                    Some((_, None)) => {
                                        host.prefs.ab = None;
                                        host.show_toast("终点须晚于起点，已重置".into())
                                    }
                                    _ => host.prefs.ab = None,
                                }
                            }
                            Hit::Speed => {
                                let n = (host.prefs.get("rate") + 1).rem_euclid(8);
                                host.prefs.set("rate", n);
                                host.save_prefs()
                            }
                            Hit::Cover => self.cover_tap(host,x,y,now),
                            Hit::Playlist => self.open_panel(host, Panel::Playlist, now),
                            Hit::Names => {
                                if host.playback.track_index().is_some_and(|i|i<host.tracks.len()) {
                                    host.from_player(Route::Library,if y<501 {33}else{34},now);
                                }else{self.open_panel(host,Panel::Info,now)}
                            }
                            Hit::More=>{self.tools=Default::default();self.sheet.show(now)},
                            Hit::Info => self.open_panel(host, Panel::Info, now),
                        }
                    }
                }
            }
            Drag::Scrub => {
                let total = host.playback.total as u64;
                let rate = host.playback.rate.max(1) as u64;
                let sec = (self.seek.position(total as u32) as u64 / rate) as u32;
                host.seek_sec(sec);
            }
            Drag::Cover{start,..} => {
                let dx=self.swipe-start;
                let dir=if dx.signum()==self.swipe.signum() && finish(dx.abs(),host.gvx*dx.signum(),60) {
                    -dx.signum()
                }else{0};
                self.settle_cover(host,dir,now);
            }
            Drag::Dismiss{p0:0,..} => {
                if finish(pixels(self.panel_p,H),-host.gvy,112) {
                    self.panel_anim=Some(Tween{from:self.panel_p,to:1024,t0:now,dur:230,curve:ease_out});
                } else { self.close_panel(now); }
            }
            Drag::Dismiss{..} => {
                if finish(pixels(1024-self.panel_p,H),host.gvy,H/3) {
                    self.tap_panel(host,36,80,now);
                } else {
                    self.panel_anim=Some(Tween{from:self.panel_p,to:1024,t0:now,dur:200,curve:ease_out});
                }
            }
            Drag::Panel => {
                let max = self.max_scroll(host);
                if !self.gesture.up(&mut self.scroll, host.gvy, max, now) {
                    self.tap_panel(host, x, y, now);
                } else if self.panel == Panel::Lyrics && !self.plain() {
                    self.lyr_manual = now;
                }
            }
            Drag::None => {}
        }
        self.drag = Drag::None;
    }

    fn touch_cancel(&mut self) {
        self.panel_tools.lift=None;
        self.panel_tools.down=None;
        if self.sheet.down.take().is_some(){self.sheet.offset=0}
        if matches!(self.drag,Drag::Dismiss{p0:0,..}) {self.panel=Panel::None;self.panel_p=0;}
        else if matches!(self.drag,Drag::Dismiss{..}) {self.panel_p=1024;}
        self.cover_return=None;
        self.swipe = 0;
        self.gesture.cancel();
        self.pressed = None;
        self.drag = Drag::None;
        self.scroll = self.scroll.max(0);
    }

    fn tick(&mut self, host: &mut Shell, now: u64) {
        self.tools.tick(now);self.sheet.tick(now);
        if let Some(l)=self.panel_tools.lift{self.lift_update(host,l.y,now)}
        if self.panel_tools.slide.is_some_and(|t|t.done(now)){self.panel_tools.slide=None}
        if let Some(t)=self.cover_return {
            self.swipe=t.value(now);
            if t.done(now) { self.cover_return=None; self.swipe=0; }
        }
        self.gesture.tick(&mut self.scroll, now);
        if let Some(t) = self.panel_anim {
            if t.done(now) {
                self.panel_p = t.to;
                self.panel_anim = None;
                if t.to == 0 {
                    self.panel = Panel::None;
                    self.scroll = 0;
                }
            } else {
                self.panel_p = t.value(now);
            }
        }
        if self.panel == Panel::Lyrics && !self.panel_anim.is_some_and(|a| a.to == 0) {
            self.ensure_lyrics(host);
            self.sync_lyrics(host, now);
        } else if self.panel == Panel::Favorites {
            self.refresh_favorites(host)
        } else if self.panel == Panel::Info {
            self.ensure_info(host);
        }
    }

    fn animating(&self, _now: u64) -> bool {
        self.panel_tools.slide.is_some() || self.panel_tools.lift.is_some_and(|l|l.y<QUEUE_TOP+42||l.y>FOOT-42)
            || self.sheet.anim.is_some() || self.panel_anim.is_some() || self.cover_return.is_some() || self.tools.fade.is_some()
            || self.gesture.animating()
            || self.center.is_some()
            || self.wake_after_ms(_now) == Some(0)
    }

    fn wake_after_ms(&self, now: u64) -> Option<u64> {
        (self.panel == Panel::Lyrics
            && self.lyr_manual != 0
            && !matches!(self.drag,Drag::Panel|Drag::Dismiss{..})
            && !self.lyr.is_empty() && !self.plain())
        .then(|| self.lyr_manual.saturating_add(5000).saturating_sub(now))
    }

    fn status_tap(&mut self, _host: &mut Shell, _now: u64) -> bool {
        true
    }
}

impl PlayerApp {
    fn background(h: &Shell) -> u16 {
        if h.th.dark {
            rgb(17, 18, 20)
        } else {
            h.th.bg
        }
    }
    fn controls(&self, h: &Shell, c: &mut Canvas, dy: i32) {
        let t = h.th;
        let y = dy + 655;
        symbol(
            c,
            if self.panel == Panel::None {
                "library"
            } else {
                "disc"
            },
            47,
            y,
            t.text,
        );
        symbol(c, "prev", 144, y, t.text);
        c.circle_aa(
            240,
            y,
            if self.panel == Panel::None { 40 } else { 34 },
            t.text,
        );
        symbol(
            c,
            if h.playback.playing { "pause" } else { "play" },
            240,
            y,
            t.bg,
        );
        symbol(c, "next", 336, y, t.text);
        symbol(
            c,
            "queue",
            431,
            y,
            if self.panel == Panel::Playlist {
                accent(t.dark)
            } else {
                t.text
            },
        );
    }

    fn draw_transport(&self, h: &Shell, c: &mut Canvas, f: &mut Text, dy: i32, _alpha: u32) {
        let t = h.th;
        let r = scrub_rect();
        let pb = &h.playback;
        let held = self.drag == Drag::Scrub;
        let shown = if held {
            self.seek.fraction()
        } else {
            pb.progress_1024()
        };
        let pos = if held {
            self.seek.position(pb.total)
        } else {
            pb.pos.min(pb.total)
        };
        let rate = pb.rate.max(1);
        if held && self.seek.divisor>1 {
            self.seek.draw(c,f,dy,pos/rate);
        }
        let line = r.x + pixels(shown,r.w);
        for i in 0..crate::media::BINS {
            let x = r.x + i as i32 * 6;
            let level = h.waveform.as_ref().map_or(0,|bars|bars[i]) as u32;
            // Wait for a complete envelope. A seek moves the tint only.
            let height = if level == 0 {
                5
            } else {
                5 + (level * 36 / 255) as i32
            };
            c.rrect(
                x,
                dy + 567 - height / 2,
                4,
                height,
                2,
                if x < line {
                    accent(t.dark)
                } else {
                    blend565(t.bg, t.text, 80)
                },
            );
        }
        if held {
            c.rrect(line - 2, dy + 544, 5, 45, 2, t.text)
        }
        f.draw(c, 30, dy + 609, &fmt_time(pos / rate), 23., t.text2, 255);
        f.draw_right(
            c,
            450,
            dy + 609,
            &format!("-{}", fmt_time(pb.total.saturating_sub(pos) / rate)),
            23.,
            t.text2,
            255,
        );
        self.controls(h, c, dy);
    }

    fn draw_panel(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, dy: i32) {
        if self.panel == Panel::None || self.panel_p <= 0 {
            return;
        }
        let t = h.th;
        let top = panel_top(self.panel_p) + dy;
        let bg = Self::background(h);
        if top >= H {
            return;
        }
        c.rect(0, top, W, H - top, bg);
        if self.panel==Panel::Playlist {self.draw_queue(h,c,f,top);return}
        if self.panel==Panel::Lyrics {self.draw_words(h,c,f,top);return}
        symbol(c, "back", 36, top + 80, t.text);
        let title = match self.panel {
            Panel::Favorites => "我喜欢",
            Panel::Playlist => "播放队列",
            Panel::Lyrics => h.playback.title(),
            _ => "歌曲信息",
        };
        let title = f.ellipsize(title, 33., 298);
        let left = 240 - f.width(&title, 33.) / 2;
        bold(f, c, left, top + 91, &title, 33., t.text);
        if self.panel == Panel::Favorites {
            symbol(
                c,
                "shuffle",
                121,
                top + 79,
                if h.shuffle { accent(t.dark) } else { t.text3 },
            );
            symbol(
                c,
                "repeat",
                435,
                top + 79,
                if h.repeat != Repeat::Off {
                    accent(t.dark)
                } else {
                    t.text3
                },
            );
            if h.repeat == Repeat::One {
                f.draw(c, 454, top + 80, "1", 18., accent(t.dark), 255);
            }
        }
        let head=if self.panel==Panel::Info{INFO_TOP}else{PANEL_HEAD};
        let start = top + head;
        if start < H {
            c.set_clip(0, start, W, FOOT - head);
            match self.panel {
                Panel::Playlist | Panel::Favorites => self.draw_playlist(h, c, f, start),

                Panel::Info => self.draw_info(h, c, f, start),
                _ => {}
            }
            c.clear_clip();
        }
        self.controls(h, c, top);
    }
    fn draw_playlist(&self, h: &mut Shell, c: &mut Canvas, f: &mut Text, start: i32) {
        let t = h.th;
        let likes = self.panel == Panel::Favorites;
        let rows = if likes { &self.favorites } else { &h.queue };
        if rows.is_empty() {
            f.draw_center(
                c,
                0,
                W,
                start + 160,
                if likes {
                    "轻点歌曲旁的爱心即可收藏"
                } else {
                    "队列为空"
                },
                26.,
                t.text2,
                255,
            );
            return;
        }
        let first = (self.scroll / LIST_ROW).max(0) as usize;
        for idx in first..(first + 7).min(rows.len()) {
            let gi = if likes {
                self.favorites[idx]
            } else {
                h.queue[idx]
            };
            let y = start + idx as i32 * LIST_ROW - self.scroll;
            let active = h.playback.track_index() == Some(gi);
            h.with_app(Route::Library, |a, host| {
                if let Some(track) = host.tracks.get(gi) {
                    a.thumbnail(c, &track.path, 22, y + 14, 64, false)
                }
            });
            let Some(track) = h.tracks.get(gi) else {
                continue;
            };
            if active {
                symbol(
                    c,
                    if h.playback.playing { "pause" } else { "play" },
                    432,
                    y + 46,
                    accent(t.dark),
                );
            }
            let title = f.ellipsize(&track.title, 30., 306);
            let artist = f.ellipsize(&track.artist, 23., 306);
            f.draw(
                c,
                97,
                y + 40,
                &title,
                30.,
                if active { accent(t.dark) } else { t.text },
                255,
            );
            f.draw(c, 97, y + 71, &artist, 23., t.text2, 255);
            c.rect(25, y + LIST_ROW - 1, 430, 1, t.surf3);
        }
    }
    fn draw_info(&self, h:&mut Shell,c:&mut Canvas,f:&mut Text,view_top:i32) {
        let t=h.th;
        let start=view_top-self.scroll;
        if start+INFO_HEADER>=view_top {
            h.ensure_art_for_playback();
            if let Some(art)=h.art(){c.blit_scaled_rrect(&art.big,ART_B as usize,ART_B as usize,24,start+8,112,112,16,255)}
            let title=f.ellipsize(h.playback.title(),31.,289);
            let singer=f.ellipsize(h.playback.subtitle(),24.,289);
            bold(f,c,160,start+55,&title,31.,t.text);
            f.draw(c,160,start+95,&singer,24.,t.text2,255);
            if h.playback.track_index().is_some(){
                for (n,label) in ["专辑","歌手","文件夹"].into_iter().enumerate(){
                    let x=15+n as i32*152;
                    c.rrect(x,start+141,144,64,19,blend565(Self::background(h),t.text,19));
                    f.draw_center(c,x,x+144,start+182,label,25.,h.accent(),255);
                }
            }else{f.draw_center(c,0,W,start+181,"单文件播放",24.,t.text2,255)}
        }
        let mut y=start+INFO_HEADER;
        for (label,value) in self.info_rows(h) {
            if y+INFO_ROW>view_top && y<H{
                f.draw(c,25,y+43,label,24.,t.text2,255);
                let s=f.ellipsize(&value,25.,if label.is_empty(){427}else{303});
                f.draw_right(c,454,y+43,&s,25.,t.text,255);
                c.rect(25,y+INFO_ROW-1,430,1,blend565(Self::background(h),t.text,25))
            }
            y+=INFO_ROW;
        }
    }

    fn info_rows(&self, host: &Shell) -> Vec<(&'static str, String)> {
        let mut rows: Vec<(&'static str, String)> = Vec::new();
        let idx = host.playback.track_index();
        let tr = idx.and_then(|i| host.tracks.get(i));
        let rate = host.playback.rate.max(1);
        if let Some(t)=tr{
            rows.push(("专辑",t.album_label().to_owned()));
            if !t.album_artist.is_empty(){rows.push(("专辑歌手",t.album_artist.clone()))}
            if t.number>0{rows.push(("曲序",format!("Disc {} · {:02}",t.disc.max(1),t.number)))}
        }
        rows.push((
            "格式",
            host.playback
                .media
                .as_ref()
                .map(|m| m.ext.clone())
                .unwrap_or_else(|| "—".into()),
        ));
        rows.push((
            "时长",
            if host.playback.total > 0 {
                fmt_time(host.playback.total / rate)
            } else {
                "—".to_string()
            },
        ));
        rows.push((
            "采样率",
            if host.playback.rate > 0 {
                format!(
                    "{}.{} kHz",
                    host.playback.rate / 1000,
                    (host.playback.rate % 1000) / 100
                )
            } else {
                "—".to_string()
            },
        ));
        rows.push((
            "位深",
            match host.playback.bits {
                0 => "—（有损）".to_string(),
                b => format!("{} bit", b),
            },
        ));
        rows.push((
            "声道",
            match host.playback.channels {
                1 => "单声道".to_string(),
                2 => "立体声".to_string(),
                0 => "—".to_string(),
                n => format!("{} 声道", n),
            },
        ));
        rows.push((
            "文件大小",
            if self.info_size > 0 {
                fmt_size(self.info_size)
            } else {
                "—".to_string()
            },
        ));
        if let Some(t)=&self.info_tags{
            for (label,value) in [("流派",&t.genre),("发行年份",&t.year),("作曲家",&t.composer)]{
                if !value.is_empty(){rows.push((label,value.clone()))}
            }
        }
        if let Some(t)=tr{
            for (i,part) in t.path.split('/').filter(|s|!s.is_empty()).enumerate(){
                rows.push((if i==0{"文件"}else{""},format!("/{part}")))
            }
        }
        rows
    }
}

/// 同名 LRC / TXT，和 CUE 共用 UTF-8、UTF-16 与 GBK 识别。
fn read_lrc(song: &str) -> Vec<(u32, String)> {
    let p = std::path::Path::new(song);
    use std::io::Read;
    let bytes = ["lrc", "LRC", "txt", "TXT"]
        .iter()
        .find_map(|ext| {
            let f = std::fs::File::open(p.with_extension(ext)).ok()?;
            if !f.metadata().ok()?.is_file() {
                return None;
            }
            let mut b = vec![];
            f.take(512 * 1024).read_to_end(&mut b).ok()?;
            Some(b)
        })
        .ok_or(());
    let Ok(b) = bytes else {
        return Vec::new();
    };
    words(&crate::text_codec::decode(&b).unwrap_or_default())
}

/// `[mm:ss.xx]歌词` 逐行解析；一行多个时间标签都算。
fn parse_lrc(text: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    for raw in text.lines() {
        let mut s = raw.trim_start_matches('\u{feff}').trim();
        let mut stamps: Vec<u32> = Vec::new();
        let mut ok = true;
        loop {
            if !s.starts_with('[') {
                break;
            }
            let Some(end) = s.find(']') else {
                ok = false;
                break;
            };
            match parse_stamp(&s[1..end]) {
                Some(ms) => {
                    if stamps.len() >= 16 {
                        break;
                    }
                    stamps.push(ms);
                    s = s[end + 1..].trim_start();
                }
                None => {
                    // [ti:] / [ar:] / [offset:] 这类元信息整行跳过。
                    ok = false;
                    break;
                }
            }
        }
        if !ok || stamps.is_empty() {
            continue;
        }
        let body = s.trim();
        if body.is_empty() {
            continue;
        }
        for ms in stamps {
            if out.len() >= 3000 {
                break;
            }
            out.push((ms, body.chars().take(160).collect()));
        }
    }
    out.sort_by_key(|e| e.0);
    out
}

/// `mm:ss`、`mm:ss.xx`、`mm:ss:xx` 都接受。
fn parse_stamp(tag: &str) -> Option<u32> {
    let (m, rest) = tag.split_once(':')?;
    let m: u32 = m.trim().parse().ok()?;
    let (sec, frac) = match rest.split_once(['.', ':']) {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let sec: u32 = sec.trim().parse().ok()?;
    let frac = frac.trim();
    let frac_ms = if frac.is_empty() {
        0
    } else {
        let d: u32 = frac.parse().ok()?;
        match frac.len() {
            1 => d * 100,
            2 => d * 10,
            _ => d.min(999),
        }
    };
    if sec >= 60 {
        return None;
    }
    m.checked_mul(60)?
        .checked_add(sec)?
        .checked_mul(1000)?
        .checked_add(frac_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Track;
    use std::sync::Arc;

    #[test]
    fn idle_favorites_never_starts_unrelated_music() {
        let mut h = Shell::new();
        h.tracks = Arc::new(vec![
            Track::from_path("/a.flac"),
            Track::from_path("/b.flac"),
        ]);
        let mut p = PlayerApp::new();
        p.open_panel(&mut h, Panel::Favorites, 0);
        p.tap_panel(&mut h, 240, 655, 400);
        assert!(!h.playback.is_loaded());
        h.restore_favorites("0\t/b.flac\n");
        p.tap_panel(&mut h, 240, 655, 450);
        assert_eq!(h.playback.track_index(), Some(1));
        assert_eq!(h.queue, vec![1]);
    }

    #[test]
    fn lyrics_accept_multiple_stamps_and_bound_bad_input() {
        assert_eq!(
            parse_lrc("[00:03.05][00:01:4]雨\n[ar:歌手]\n[00:61]x"),
            vec![(1400, "雨".into()), (3050, "雨".into())]
        );
        assert!(parse_stamp("4294967295:59.999").is_none());
        assert_eq!(parse_lrc(&"[00:00]a\n".repeat(4000)).len(), 3000);
    }

    #[test]
    fn cue_lyrics_follow_clock_but_respect_manual_scroll() {
        let mut h = Shell::new();
        h.tracks = Arc::new(vec![Track::from_cue("/album.flac", "two", "", 5000, 30000)]);
        h.preview_playback(0, 2000, 25000, 1000);
        let mut p = PlayerApp::new();
        p.panel = Panel::Lyrics;
        p.lyr = (0..20).map(|i| (i * 1000, i.to_string())).collect();
        p.lyr_manual = 100;
        p.sync_lyrics(&h, 5099);
        assert_eq!(p.lyr_cur, 7);
        assert_eq!(p.scroll, 0);
        assert!(p.center.is_none());
        p.sync_lyrics(&h, 5100);
        p.sync_lyrics(&h, 5500);
        assert!(p.scroll > 0);
        assert!(p.center.is_none());
    }

    #[test]
    fn obsolete_lyrics_reply_cannot_change_current_song() {
        let mut h = Shell::new();
        h.tracks = Arc::new(vec![
            Track::from_path("/a.flac"),
            Track::from_path("/b.flac"),
        ]);
        let mut p = PlayerApp::new();
        let (send, jobs) = mpsc::channel();
        p.reader =
            Some(LatestWriter::new("test-meta", move |j: Job| send.send(j).unwrap()).unwrap());
        h.preview_playback(0, 0, 120, 1);
        p.ensure_lyrics(&h);
        let wait = std::time::Duration::from_secs(3);
        let old = jobs.recv_timeout(wait).unwrap().2;
        h.preview_playback(1, 0, 120, 1);
        p.ensure_lyrics(&h);
        let current = jobs.recv_timeout(wait).unwrap().2;
        assert!(old.send((99, vec![(100, "old".into())],None)).is_err());
        current.send((42, vec![(200, "new".into())],None)).unwrap();
        assert!(p.poll_assets());
        assert_eq!(p.lyr[0].1, "new");
        assert_eq!(p.info_size, 42);
        assert!(!p.assets_pending());
    }
}

#[cfg(test)]
#[test]
fn cover_and_queue_drag_retrace_all_the_way_to_origin() {
    let (mut p,mut h)=(PlayerApp::new(),Shell::new());
    h.preview_playback(0,10,100,1000);
    p.touch_down(&mut h,275,202,0);
    for x in [220,15,266,275] {
        p.touch_move(&mut h,x,202,100);
        assert_eq!(p.swipe,x-275);
    }
    p.touch_cancel();
    p.open_panel(&mut h,Panel::Playlist,300);
    p.tick(&mut h,800);
    h.ty0=76;h.tx0=228;
    p.touch_down(&mut h,228,76,900);
    for y in [118,376,125,77] {
        p.touch_move(&mut h,228,y,990);
        assert_eq!(panel_top(p.panel_p),y-76);
    }
}
