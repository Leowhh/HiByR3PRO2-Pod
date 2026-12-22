//! Rev6 launcher. The working copy lives here until Done, never in the settings file.
use crate::canvas::Pixel;
use super::icons::{draw_glass, sky, symbol, tile};
use crate::{
    canvas::{rgb, Canvas},
    font::Text,
    motion::{ease_out, finish, Tween},
    shell::{app::App, lerp_rect, Action, Rect, Route, Shell, ART_B},
};
#[path="pager.rs"]
mod pager;
const WHITE: Pixel = crate::canvas::WHITE;
const GRID: [u8; 12] = [10, 10, 1, 2, 3, 4, 0, 0, 0, 0, 0, 0];
const GROUPS: [&[u8]; 3] = [&[10, 12, 13, 17, 14, 18, 19, 20], &[1, 2, 3, 4, 5], &[6, 7, 8, 9, 16]];
fn title(id: u8) -> &'static str {
    match id {
        1 => "音乐",
        2 => "听书",
        3 => "时钟",
        4 => "设置",
        5 => "文件管理",
        6 => "文件夹",
        7 => "均衡器",
        8 => "专辑",
        9 => "歌手",
        10 => "正在播放",
        12 => "时钟与日期",
        13 => "接下来",
        14 => "数字时钟",
        16 => "歌单",
        17 => "听歌统计",18=>"睡眠定时",19=>"我喜欢",20=>"电池",
        _ => "",
    }
}
fn route(id: u8) -> Route {
    match id {
        2 => Route::Books,
        3 | 12 | 14 | 18 => Route::Clock,
        4 | 7 | 17 | 20 => Route::Settings,
        5 => Route::Files,
        10 | 13 | 19 => Route::NowPlaying,
        _ => Route::Library,
    }
}
fn wide(id: u8) -> bool {
    matches!(id, 10 | 12 | 13 | 17)
}
#[derive(Clone, Copy, PartialEq, Debug)]
struct Grid([u8; 12]);
impl Grid {
    fn parse(s: &str) -> Option<Self> {
        let ids: Vec<_> = s
            .strip_prefix("v2 ")?
            .split_whitespace()
            .map(str::parse::<u8>)
            .collect::<Result<_, _>>()
            .ok()?;
        let g = Grid(ids.try_into().ok()?);
        let mut seen = [false; 21];
        for (i, &id) in g.0.iter().enumerate() {
            if id == 0 {
                continue;
            }
            if title(id).is_empty() || wide(id) && g.0[i ^ 1] != id {
                return None;
            }
            if wide(id) && i % 2 == 1 {
                continue;
            }
            if std::mem::replace(&mut seen[id as usize], true) {
                return None;
            }
        }
        Some(g)
    }
    fn encode(self) -> String {
        format!("v2 {}\n", self.0.map(|id| id.to_string()).join(" "))
    }
    fn remove(&mut self, i: usize) {
        if wide(self.0[i]) {
            self.0[i ^ 1] = 0
        }
        self.0[i] = 0;
    }
    fn place(&mut self, i: usize, id: u8) -> bool {
        if self.0.contains(&id) || self.0[i] != 0 || wide(id) && self.0[i ^ 1] != 0 {
            return false;
        }
        self.0[i] = id;
        if wide(id) {
            self.0[i ^ 1] = id
        }
        true
    }
    fn swap(&mut self, i: usize, j: usize) {
        let single_onto_pair = !wide(self.0[i]) && wide(self.0[j]);
        if wide(self.0[i]) || wide(self.0[j]) {
            self.0.swap(i & !1, j & !1);
            self.0.swap(i | 1, j | 1);
            // Exchange whole rows, but keep the dragged icon in the column
            // the user actually chose. Its former neighbour takes the other.
            if single_onto_pair && i % 2 != j % 2 {
                self.0.swap(j, j ^ 1);
            }
        } else {
            self.0.swap(i, j)
        }
    }
}
const EDIT_GLIDE_MS: u64 = 190;
const PAGE_HOLD_MS: u64 = 420;

#[derive(Clone, Copy)]
struct Lift {
    before: Grid,
    source: usize,
    target: usize,
    anchor: Rect,
    edge_at: Option<u64>,
}

// Neighbours move in the two-page grid. Only the dropped item starts in
// screen coordinates, so turning the page cannot pull it out of the hand.
#[derive(Clone, Copy)]
struct Glide {
    x: i32,
    y: i32,
    start: u64,
    screen: bool,
}
impl Glide {
    fn duration(self) -> u64 {
        if self.screen { pager::SETTLE_MS } else { EDIT_GLIDE_MS }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum View {
    Desk,
    Edit,
    Picker(usize),
    All,
}
struct Press {
    x: i32,
    y: i32,
    at: u64,
    held: bool,
    moved: bool,
    horizontal: bool,
    feedback: bool,
    carry: i32,
    caught_tap: bool,
}
pub struct HomeApp {
    deck:pager::Deck,
    check_launch_snapshot: bool,
    contacts: pager::Contacts,
    grid: Grid,
    saved: Grid,
    saved_page: usize,
    undo: Vec<(Grid, usize)>,
    page: usize,
    slide: Option<(i32, u64, i32)>,
    overlay: Option<(View,bool,Tween)>,
    list_frame: Vec<Pixel>,
    view: View,
    adding: u8,
    scroll: i32,
    picker:crate::motion::ScrollState,
    next_jiggle: u64,
    next_redraw: Option<u64>,
    press: Option<Press>,
    finger: (i32, i32),
    lift: Option<Lift>,
    glides: [Option<Glide>; 12],
    settle: Option<usize>,
    last: Option<(Route, Rect)>,
}
fn progress_fill(c:&mut Canvas,x:i32,y:i32,w:i32,ht:i32,progress:i32) {
    let fill=(w-72)*progress.clamp(0,1024)/1024;
    if fill>0 { c.rrect(x+36,y+ht-20,fill,5,2,WHITE); }
}
fn listening_bars(times:&[u32;7])->[i32;7] {
    let max=times.iter().copied().max().unwrap_or(0).max(1);
    times.map(|v|(84*v as i64/max as i64).max(5) as i32)
}
fn plus(c: &mut Canvas, x: i32, y: i32, col: Pixel) {
    c.rrect(x - 10, y - 1, 21, 3, 1, col);
    c.rrect(x - 1, y - 10, 3, 21, 1, col);
}
pub(crate) fn bold(f: &mut Text, c: &mut Canvas, x: i32, y: i32, s: &str, sz: f32, col: Pixel) {
    f.draw(c, x, y, s, sz, col, 255);
    f.draw(c, x + 1, y, s, sz, col, 155);
}
impl HomeApp {
    pub fn new() -> Self {
        Self {
            deck:pager::Deck::default(),
            check_launch_snapshot: false,
            contacts: pager::Contacts::default(),
            grid: Grid(GRID),
            saved: Grid(GRID),
            saved_page: 0,
            undo: vec![],
            page: 0,
            slide: None,
            overlay:None,
            list_frame:Vec::new(),
            view: View::Desk,
            adding: 0,
            scroll:0,picker:Default::default(),
            next_jiggle: 0,
            next_redraw: None,
            press: None,
            finger: (0, 0),
            lift: None,
            glides: [None; 12],
            settle: None,
            last: None,
        }
    }
    fn edit(&mut self) {
        self.scroll=0;self.picker.cancel();
        self.saved = self.grid;
        self.saved_page = self.page;
        self.undo.clear();
        self.view = View::Edit;
        self.next_jiggle = 0;
        self.adding = 0;
    }
    fn finish(&mut self, h: &mut Shell, save: bool) {
        if !save {
            self.grid = self.saved;
            self.page = self.saved_page;
        } else if self.grid != self.saved {
            h.push_action(Action::HomeLayout(self.grid.encode()));
            self.saved = self.grid
        }
        self.view = View::Desk;
        self.last = None;
        self.lift = None;
        self.glides.fill(None);
        self.settle = None;
        self.adding = 0;
        if self.grid.0[6..] == [0; 6] {
            self.page = 0
        }
        h.invalidate_home();
    }
    fn log(&mut self, before: Grid, page: usize) {
        if before != self.grid {
            if self.undo.len() >= 32 {
                self.undo.remove(0);
            }
            self.undo.push((before, page))
        }
    }
    fn first(&self) -> usize {
        self.page * 6
    }
    fn parked_offset(&self)->Option<i32>{
        if self.view!=View::Desk || !self.deck.ready() {return None;}
        self.deck.painted_left.map(|x|x+self.page as i32*480).filter(|x|x.abs()<480)
    }
    fn display_offset(&self, now: u64) -> i32 {
        if self.slide.is_some() || !self.tracking_page(now) {return self.slide_offset(now);}
        let p=self.press.as_ref().unwrap();
        // Split the first report only until its first displaced frame is
        // actually painted. A short blocking pan can leave < 8 ms before
        // the next draw. Repeating the time-based split then rounds a
        // 2-pixel move to 1 twice. A re-grab starts at carry, not zero.
        let x = if self.parked_offset().is_some_and(|last| last != p.carry) {
            self.contacts.position(now, self.finger.0)
        } else {
            self.contacts.sample(p.at, now, self.finger.0)
        };
        let dx = x - p.x + p.carry;
        if self.page==0 {dx.clamp(-480,0)} else {dx.clamp(0,480)}
    }
    fn slide_offset(&self, now: u64) -> i32 {
        if let Some((distance, start, velocity)) = self.slide {
            return pager::settling(distance,velocity,now.saturating_sub(start));
        }
        if self.lift.is_some() || !matches!(self.view,View::Desk|View::Edit)
            || self.view==View::Desk && self.grid.0[6..]==[0;6] && self.page==0 {
            return 0;
        }
        let Some(p)=&self.press else {return 0};
        if !p.horizontal { return 0; }
        let dx=self.finger.0-p.x+p.carry;
        if self.page==0 { dx.clamp(-480,0) } else {dx.clamp(0,480)}
    }

    fn list_position(&self,now:u64) -> Option<(View,bool,i32)> {
        if let Some((view,side,t))=self.overlay {return Some((view,side,t.value(now)))}
        let p=self.press.as_ref()?;
        if !p.moved || p.held {return None}
        let dx=(self.finger.0-p.x).max(0);
        match self.view {
            View::Desk if !p.horizontal && self.finger.1<p.y =>
                Some((View::All,false,720+self.finger.1-p.y)),
            View::Picker(_) | View::All if p.horizontal => Some((self.view,true,dx)),
            _=>None
        }
    }
    fn slot(&self, x: i32, y: i32) -> Option<usize> {
        let (top, step) = if self.view == View::Edit {
            (111, 159)
        } else {
            (55, 204)
        };
        if !(top..top + step * 3).contains(&y) {
            return None;
        }
        let i = self.first() + ((y - top) / step) as usize * 2 + usize::from(x >= 240);
        Some(if wide(self.grid.0[i]) { i & !1 } else { i })
    }

    fn edit_rect(&self, i: usize, now: u64) -> Rect {
        let mut r = self.rect(i);
        let left = self.slide_offset(now) - 480 * self.page as i32;
        // During an arrow drop, aim at the final slot, not the incoming
        // page's moving edge. Otherwise the item first flies off-screen.
        let dropping = self.glides[i].is_some_and(|g| g.screen)
            && self.slide.is_some() && i / 6 == self.page;
        if !dropping { r.x += 480 * (i / 6) as i32 + left; }
        if let Some(g) = self.glides[i] {
            let t = now.saturating_sub(g.start).min(g.duration());
            let x = if g.screen { g.x } else { g.x + left };
            let from = Rect { x, y: g.y, ..r };
            r = lerp_rect(from, r, ease_out((t * 1024 / g.duration()) as i32));
        }
        r
    }

    fn flip_edit_page(&mut self, page: usize, now: u64) {
        if self.page == page { return; }
        let dx = self.slide_offset(now) + 480 * (page as i32 - self.page as i32);
        self.slide = (dx != 0).then_some((dx, now, 0));
        self.page = page;
    }

    fn begin_lift(&mut self, i: usize, now: u64) {
        let anchor = self.edit_rect(i, now);
        self.lift = Some(Lift {
            before: self.grid, source: i, target: i, anchor, edge_at: None,
        });
        self.glides[i] = None;
        if self.settle == Some(i) { self.settle = None; }
    }

    fn drag_target(&self, lift: Lift) -> usize {
        let (x, y) = self.finger;
        let pair = wide(lift.before.0[lift.source]);
        if !(0..480).contains(&x) { return lift.source; }
        if (625..720).contains(&y) {
            // The page arrows are also quick-drop targets. A full page
            // trades slots or rows on the two pages without evicting items.
            let first = usize::from(x >= 240) * 6;
            return (first..first + 6).find(|&i| {
                lift.before.0[i] == 0 && (!pair || lift.before.0[i ^ 1] == 0)
            }).unwrap_or(first + lift.source % 6);
        }
        if !(111..588).contains(&y) { return lift.source; }
        let row = ((y - 111) / 159) as usize;
        let prev = lift.target;
        let old_row = prev % 6 / 2;
        // A few pixels of hysteresis prevent jitter from reversing a swap.
        if prev / 6 == self.page && ((row == old_row && (x - 240).abs() < 8)
            || (row.abs_diff(old_row) == 1 && (y - 111 - row.max(old_row) as i32 * 159).abs() < 8))
        {
            return prev;
        }
        self.first() + row * 2 + usize::from(!pair && x >= 240)
    }

    fn track_lift(&mut self, now: u64) {
        let Some(mut lift) = self.lift else { return };
        let (x, y) = self.finger;
        if (111..588).contains(&y) && (0..480).contains(&x) && ((self.page == 0 && x >= 453)
            || (self.page == 1 && x <= 27))
        {
            let at = lift.edge_at.get_or_insert(now + PAGE_HOLD_MS);
            if now >= *at {
                self.flip_edit_page(self.page ^ 1, now);
                lift.edge_at = None;
            }
        } else {
            lift.edge_at = None;
        }
        let target = self.drag_target(lift);
        if target != lift.target {
            // Make every preview from the original draft. Crossing three
            // destinations is still one exchange and one undo operation.
            let mut next = lift.before;
            next.swap(lift.source, target);
            let left = self.slide_offset(now) - self.page as i32 * 480;
            let mut glides = [None; 12];
            for (i, &id) in next.0.iter().enumerate() {
                if id == 0 || i == target || (wide(id) && i % 2 != 0) { continue; }
                if let Some(j) = self.grid.0.iter().position(|&v| v == id) {
                    if j == i {
                        glides[i] = self.glides[i];
                    } else {
                        let r = self.edit_rect(j, now);
                        glides[i] = Some(Glide { x: r.x - left, y: r.y, start: now, screen: false });
                    }
                }
            }
            self.glides = glides;
            self.settle = None;
            self.grid = next;
            lift.target = target;
        }
        self.lift = Some(lift);
    }
    fn rect(&self, i: usize) -> Rect {
        let wide = wide(self.grid.0[i]);
        let row = (i % 6 / 2) as i32;
        let col = (i % 2) as i32;
        if self.view == View::Edit {
            Rect {
                x: if wide { 23 } else { 23 + col * 223 },
                y: 117 + row * 159,
                w: if wide { 434 } else { 211 },
                h: 148,
            }
        } else if matches!(self.grid.0[i],14|18..=20) {
            Rect{x:35+225*col,y:74+204*row,w:184,h:170}
        } else if wide {
            Rect {
                x: 21,
                y: 69 + 204 * row,
                w: 438,
                h: 180,
            }
        } else {
            Rect {
                x: 67 + 225 * col,
                y: 78 + 204 * row,
                w: 120,
                h: 120,
            }
        }
    }
    fn next_song(h:&Shell)->Option<usize>{
        let cur=h.playback.track_index()?;
        let pos=if h.queue.is_empty(){cur}else{h.queue_pos(cur)};
        h.queue_get(pos+1).or_else(||if h.mode()==3{h.queue_get(0)}else{None})
    }
    // Direct rendering and the desktop cache share the same value painter.
    // The cache restores only the area below the changing ink before repainting it.
    fn paint_value(h:&Shell, f:&mut Text, c:&mut Canvas, id:u8, r:Rect, pen:i32) {
        let (x,w)=(r.x,r.w);
        let (cx,cy)=(x+w/2,r.y+r.h/2);
        match id {
            12 => {
                let time=h.clock_label();
                f.draw(c,pen,cy+7,&time,if time.len()>5{46.}else{64.},WHITE,255);
                f.draw(c,pen,cy+43,&h.device.date_line,21.,WHITE,230);
            }
            14 => {
                let time=h.clock_label();
                f.draw_center(c,x,x+w,cy+5,&time,if time.len()>5{34.}else{48.},WHITE,255);
                let date=h.device.date_line.split("星期").next().unwrap_or("").replace(' ',"");
                f.draw_center(c,x,x+w,cy+41,&date,22.,WHITE,224);
            }
            17 => {
                f.draw(c,x+66,cy-23,"今日聆听",22.,WHITE,225);
                bold(f,c,x+30,cy+37,&format!("{} 分钟",h.prefs.listening[6]/60000),34.,WHITE);
                for (j,height) in listening_bars(&h.prefs.listening).into_iter().enumerate(){
                    c.rrect_alpha(x+w-200+j as i32*25,cy+42-height,18,height,8,WHITE,if j==6{255}else{146});
                }
            }
            18..=20 => {
                let (ic,value,color)=match id{
                    18=>("moon",if h.prefs.sleep_end{"本曲结束"}else if h.prefs.sleeping(){"计时中"}else{"未设置"}.to_owned(),WHITE),
                    19=>("heartOn",format!("{} 首",h.favorites.values().map(|s|s.len()).sum::<usize>()),rgb(255,96,125)),
                    _=>("battery",format!("{}%",h.device.battery),if h.device.charging{rgb(106,255,157)}else{WHITE}),
                };
                if id==20 && !h.device.charging{
                    c.rrect_outline(cx-21,cy-55,40,23,6,WHITE,205);
                    c.rrect(cx+21,cy-48,3,9,1,WHITE);
                    let amount=31*h.device.battery.clamp(0,100)/100;
                    if amount>0{c.rrect(cx-17,cy-51,amount,15,3.min(amount/2),if h.device.battery<16{rgb(255,88,75)}else{WHITE});}
                }else{symbol(c,ic,cx,cy-43,color);}
                let fs=if f.width(&value,33.)>w-16{26.}else{33.};
                f.draw_center(c,x,x+w,cy+19,&value,fs,WHITE,255);
                f.draw_center(c,x,x+w,cy+51,title(id),21.,WHITE,225);
            }
            _ => {}
        }
    }
    fn item(&self, h: &mut Shell, c: &mut Canvas, f: &mut Text, i: usize, r: Rect) {
        self.item_layer(h,c,f,i,r,None)
    }
    fn item_layer(&self,h:&mut Shell,c:&mut Canvas,f:&mut Text,i:usize,r:Rect,mut hands:Option<&mut Vec<pager::Hands>>) {
        let id = self.grid.0[i];
        let edit = self.view == View::Edit;
        let x = r.x;
        let y = r.y;
        let cx = x + r.w / 2;
        let cy = y + r.h / 2;
        if edit {
            c.rrect_alpha(
                x,
                y,
                r.w,
                r.h,
                30,
                WHITE,
                if self.adding != 0 && id == 0 { 55 } else { 16 },
            );
            c.rrect_outline(x, y, r.w, r.h, 30, WHITE, 85);
        }
        if id == 0 {
            if edit {
                plus(c, cx, cy, WHITE)
            }
            return;
        }
        if wide(id) {
            let (x, y, w, ht) = if edit {
                (x + 14, y, r.w - 28, r.h)
            } else {
                (x, y, r.w, r.h)
            };
            if h.prefs.get("paper") == 0 {
                draw_glass(c, x, y, x, y, w, ht, 35, 250);
            }
            c.rrect_alpha(x, y, w, ht, 35, rgb(26, 30, 54), 83);
            c.rrect_alpha(x, y, w, ht, 35, WHITE, 24);
            c.rrect_outline(x, y, w, ht, 35, WHITE, 158);
            if id==12 {
                let size=if edit{104}else{117};
                // Keep the dial and date anchored across 9:59 → 10:00.
                let (template,fs)=if h.prefs.get("clock24")==0{("00:00 PM",46.)}else{("00:00",64.)};
                let dx=x+(w-size-25-f.width(template,fs).max(f.width(&h.device.date_line,21.)))/2;
                let stamp=if let Some(out)=hands.as_mut(){out.push((i,dx+size/2,cy,size));""}else{h.device.time.as_str()};
                super::icons::timed_tile(c,3,dx+size/2,cy,size,stamp,h.prefs.get("glass"),h.wall().rem_euclid(60) as i32);
                if hands.is_none(){Self::paint_value(h,f,c,id,r,dx+size+25);}
            }else if id==17 {
                symbol(c,"wavePro",x+43,cy-31,WHITE);
                if hands.is_none(){Self::paint_value(h,f,c,id,Rect{x,w,..r},0);}
            } else if id == 13 {
                let next=Self::next_song(h);
                if next.is_none() && h.playback.is_loaded(){h.ensure_art_for_playback();}
                let size=if edit{108}else{123};
                let tx=x+size+43;
                symbol(c,"queue",tx+13,cy-40,WHITE);
                f.draw(c,tx+37,cy-33,"接下来",21.,WHITE,224);
                if let Some(i)=next.filter(|&i|i<h.tracks.len()) {
                    let t=&h.tracks[i];
                    let title=f.ellipsize(&t.title,29.,x+w-tx-17);
                    let artist=f.ellipsize(&t.artist,22.,x+w-tx-17);
                    bold(f,c,tx,cy+13,&title,29.,WHITE);
                    f.draw(c,tx,cy+46,&artist,22.,WHITE,223);
                    h.draw_track_thumbnail(c,i,x+22,cy-size/2,size);
                }else{
                    bold(f,c,tx,cy+19,"队列为空",28.,WHITE);
                    if let Some(a)=h.art().filter(|_|h.playback.is_loaded()){
                        c.blit_scaled_rrect(&a.big,ART_B as usize,ART_B as usize,x+22,cy-size/2,size,size,18,255);
                    }else{tile(c,13,x+22+size/2,cy,size,&h.device.time,h.prefs.get("glass"));}
                }
            } else {
                let size = if edit { 116 } else { 128 };
                let ax = x + 19;
                let ay = cy - size / 2 - 4;
                let loaded = h.playback.is_loaded();
                if loaded {
                    h.ensure_art_for_playback();
                }
                if let Some(a) = h.art().filter(|_| loaded) {
                    c.blit_scaled_rrect(
                        &a.big,
                        ART_B as usize,
                        ART_B as usize,
                        ax,
                        ay,
                        size,
                        size,
                        21,
                        255,
                    );
                } else {
                    tile(c, 1, ax + size / 2, ay + size / 2, size, &h.device.time,h.prefs.get("glass"))
                }
                let tx = ax + size + 20;
                let sz = if edit { 30. } else { 35. };
                let label = f.ellipsize(
                    if loaded {
                        h.playback.title()
                    } else {
                        "暂无播放"
                    },
                    sz,
                    x + w - tx - 58,
                );
                bold(f, c, tx, cy - 38, &label, sz, WHITE);
                let artist = f.ellipsize(
                    if loaded {
                        h.playback.subtitle()
                    } else {
                        "轻点选择音乐"
                    },
                    27.,
                    x + w - tx - 20,
                );
                f.draw(c, tx, cy - 9, &artist, 27., WHITE, 222);
                symbol(c, "queue", x + w - 35, cy - 39, WHITE);
                for (label, pos) in [
                    ("prev", tx + 26),
                    (
                        if h.playback.playing { "pause" } else { "play" },
                        (tx + x + w - 12) / 2,
                    ),
                    ("next", x + w - 52),
                ] {
                    symbol(c, label, pos, cy + 36, WHITE)
                }
                let len = w - 72;
                c.rrect_alpha(x + 36, y + ht - 20, len, 5, 2, WHITE, 70);
                if hands.is_none() {
                    progress_fill(c,x,y,w,ht,h.playback.progress_1024());
                }
            }
        } else if matches!(id,14|18..=20) {
            let w=if edit{178}else{r.w};
            let ht=r.h;
            let x=cx-w/2;
            if h.prefs.get("paper") == 0 {
                draw_glass(c, x, y, x, y, w, ht, 35, 250);
            }
            c.rrect_alpha(x,y,w,ht,35,rgb(26,30,54),83);
            c.rrect_alpha(x,y,w,ht,35,WHITE,28);
            c.rrect_outline(x,y,w,ht,35,WHITE,150);
            if hands.is_none(){Self::paint_value(h,f,c,id,Rect{x,w,..r},0);}
        } else {
            let sz = if edit { 100 } else { 120 };
            let stamp=match (id,hands.as_mut()){
                (3,Some(out))=>{out.push((i,cx,y+60,sz));""},
                _=>h.device.time.as_str()
            };
            super::icons::timed_tile(
                c,
                id,
                cx,
                y + 56 + if edit { 0 } else { 4 },
                sz,
                stamp,h.prefs.get("glass"),
                if id==3{h.wall().rem_euclid(60) as i32}else{0},
            );
            if matches!(id,6..=9|16){
                let px=cx+sz/2-8;let py=y+sz-9;
                c.circle_aa(px,py,15,WHITE);
                c.line(px-6,py+6,px+5,py-5,3,0);c.line(px-4,py-5,px+5,py-5,3,0);c.line(px+5,py-5,px+5,py+4,3,0);
            }
            let py = if edit { y + 137 } else { y + 157 };
            let px = if edit { 25. } else { 30. };
            f.draw_center(c, cx - 95, cx + 95, py + 2, title(id), px, 0, 170);
            f.draw_center(c, cx - 95, cx + 95, py, title(id), px, WHITE, 255);
        }
        if edit {
            c.circle_aa(x + 16, y + 17, 18, WHITE);
            c.rrect(x + 7, y + 16, 18, 3, 1, 0);
        }
    }
    fn list(&self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let mut t = h.th;
        if t.dark {
            t.surf = rgb(33, 34, 37);
            t.surf3 = rgb(48, 49, 53);
            t.text2 = rgb(162, 162, 166);
        }
        let all = self.view == View::All;
        let accent = rgb(255, 94, 32);
        c.fill(if t.dark { rgb(17, 18, 20) } else { t.bg });
        symbol(c, "back", 36, 80, t.text);
        f.draw_center(
            c,
            0,
            480,
            91,
            if all {
                "全部应用"
            } else {
                "添加到主屏幕"
            },
            34.,
            t.text,
            255,
        );
        let group = if let View::Picker(tab) = self.view {
            tab
        } else {
            1
        };
        if all {
            symbol(c, "grid", 444, 80, t.text)
        } else {
            c.rrect(20, 125, 440, 66, 20, t.surf);
            c.rrect(24 + group as i32 * 144, 129, 144, 58, 16, t.surf3);
            for (j, label) in ["小组件", "应用", "快捷方式"].iter().enumerate() {
                f.draw_center(
                    c,
                    24 + 144 * j as i32,
                    168 + 144 * j as i32,
                    167,
                    label,
                    28.,
                    t.text,
                    255,
                );
            }
            f.draw(
                c,
                32,
                232,
                [
                    "选择组件，再点主屏上的位置",
                    "选择应用，再点主屏上的位置",
                    "直达应用内的页面",
                ][group],
                25.,
                t.text2,
                240,
            );
            c.set_clip(0,249,480,448);
            c.rrect(20, 249-self.scroll, 440, GROUPS[group].len() as i32 * 82, 25, t.surf);
        }
        let (y0, step, size) = if all { (118, 95, 67) } else { (249-self.scroll, 82, 57) };
        for (j, &id) in GROUPS[group].iter().enumerate() {
            let y = y0 + j as i32 * step;
            let cy = y + step / 2;
            if j > 0 {
                c.rect(23, y, 434, 1, t.surf3)
            }
            if group==0{
                let (label,col)=match id{
                    10=>("player",rgb(222,52,87)),
                    13=>("queue",rgb(45,85,144)),
                    17=>("wavePro",rgb(40,148,90)),
                    18=>("moon",rgb(126,97,213)),
                    19=>("heartOn",rgb(220,54,84)),
                    20=>("battery",rgb(44,162,89)),
                    _=>("clock",rgb(45,85,144)),
                };
                c.rrect(35,cy-28,57,57,17,col);symbol(c,label,63,cy,WHITE);
            }else{tile(c, id, if all { 56 } else { 63 }, cy, size, &h.device.time,h.prefs.get("glass"));}
            f.draw(
                c,
                if all { 114 } else { 108 },
                cy + 9,
                title(id),
                if all { 33. } else { 29. },
                t.text,
                255,
            );
            if self.grid.0.contains(&id) {
                if all {
                    for k in 0..3 {
                        c.circle_aa(416 + 9 * k, cy, 3, t.text2)
                    }
                } else {
                    f.draw_right(c, 396, cy + 7, "已添加", 22., t.text2, 245);
                    c.line(416,cy,423,cy+6,3,accent);c.line(423,cy+6,435,cy-7,3,accent);
                }
            } else {
                if !all {
                    let sub = match group {
                        0 if wide(id) => "2 × 1",
                        0 => "1 × 1",
                        2 if id == 7 => "设置",
                        2 => "音乐",
                        _ => "",
                    };
                    f.draw_right(c, 396, cy + 7, sub, 25., t.text2, 245);
                }
                plus(c, 425, cy, accent)
            }
        }
        if !all { c.clear_clip(); }
    }
    fn launch_rect(route: Route, rect: Rect) -> Rect {
        if route == Route::NowPlaying && rect.w == 438 {
            Rect{x:rect.x+19,y:rect.y+22,w:128,h:128}
        } else { rect }
    }
    fn open(&mut self, h: &mut Shell, id: u8, rect: Rect, now: u64) {
        let r = route(id);
        self.view = View::Desk;
        if r == Route::NowPlaying && (id==19 || h.playback.is_loaded()) {
            let rect = Self::launch_rect(r, rect);
            self.last = Some((r, rect));
            h.modal_from = Route::Home;
            h.launch(r, now);
            if let Some(s) = &mut h.surface { s.rect = rect; }
            if matches!(id,13|19) {
                h.with_app(r, |a, h| a.shortcut(h, if id==19{15}else{13}, now));
            }
            return;
        }
        let r = if r == Route::NowPlaying {
            Route::Library
        } else {
            r
        };
        let shortcut=match id{17=>33,18=>34,20=>28,_=>id};
        if matches!(id, 6..=9|16..=18|20) || (matches!(r, Route::Files | Route::Books | Route::Clock)
            && !h.recent_contains(r)) {
            let reused = h.with_app(r, |a, h| {
                let ready = a.refresh_launch_frame(h, shortcut);
                a.shortcut(h, shortcut, now);
                ready
            });
            if reused != Some(true) {
                h.last_frames.retain(|(k, _)| *k != r);
                h.snap_cache.retain(|(k, _)| *k != r);
                if h.snap_route == Some(r) {
                    h.snap_route = None;
                }
            }
        }
        self.last = Some((r, rect));
        h.launch(r, now);
        if let Some(surface) = &mut h.surface {
            surface.rect = rect;
        }
    }
    fn tap(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        match self.view {
            View::All => {
                if y < 118 {
                    if x < 100 {
                        self.view = View::Desk
                    } else if x > 380 {
                        self.edit();
                        self.view = View::Picker(1)
                    }
                    return;
                }
                if let Some(&id) = GROUPS[1].get(((y - 118) / 95) as usize) {
                    if x >= 380 {
                        self.edit();
                        if let Some(i) = self.grid.0.iter().position(|&v| v == id) {
                            self.page = i / 6
                        } else {
                            self.adding = id;
                            if !self.grid.0[self.first()..self.first() + 6].contains(&0) {
                                self.page ^= 1;
                            }
                        }
                    } else {
                        self.open(
                            h,
                            id,
                            Rect {
                                x: 22,
                                y: 132 + 95 * (id as i32 - 1),
                                w: 67,
                                h: 67,
                            },
                            now,
                        )
                    }
                }
            }
            View::Picker(_) => {
                if y < 118 && x < 100 {
                    self.view = View::Edit;
                    return;
                }
                if (125..192).contains(&y) {
                    self.scroll=0;self.picker.cancel();self.view = View::Picker(((x - 22) / 145).clamp(0, 2) as usize);
                    return;
                }
                if let View::Picker(tab) = self.view {
                    if (249..697).contains(&y) && y+self.scroll>=249 {
                        if let Some(&id) = GROUPS[tab].get(((y+self.scroll - 249) / 82) as usize) {
                            if let Some(i) = self.grid.0.iter().position(|&v| v == id) {
                                self.page = i / 6;
                            } else {
                                self.adding = id;
                                let fits = |p: usize| {
                                    self.grid.0[p * 6..p * 6 + 6].chunks(2).any(|pair| {
                                        if wide(id) {
                                            pair == [0, 0]
                                        } else {
                                            pair.contains(&0)
                                        }
                                    })
                                };
                                if !fits(self.page) && fits(1 - self.page) {
                                    self.page ^= 1;
                                }
                            }
                            self.view = View::Edit;
                        }
                    }
                }
            }
            View::Edit => {
                self.glides.fill(None);
                self.settle = None;
                if y < 111 {
                    if x < 90 {
                        if self.adding != 0 {
                            self.adding = 0
                        } else {
                            self.finish(h, false)
                        }
                    } else if x < 177 {
                        if let Some((g, page)) = self.undo.pop() {
                            self.grid = g;
                            self.page = page;
                        }
                        self.adding = 0
                    } else if x < 338 {
                        self.adding = 0;
                        self.view = View::Picker(0)
                    } else {
                        self.finish(h, true)
                    }
                } else if y >= 590 {
                    self.page = usize::from(x >= 240)
                } else if let Some(i) = self.slot(x, y) {
                    let r = self.rect(i);
                    let old = self.grid;
                    if self.adding != 0 {
                        if self.grid.place(i, self.adding) {
                            self.adding = 0
                        } else {
                            h.show_toast(
                                if wide(self.adding) {
                                    "请选择空白的一整行"
                                } else {
                                    "请选择空位"
                                }
                                .into(),
                            );
                        }
                    } else if self.grid.0[i] == 0 {
                        self.view = View::Picker(0)
                    } else if x < r.x + 56 && y < r.y + 58 {
                        self.grid.remove(i);
                    }
                    self.log(old, self.page);
                }
            }
            View::Desk => {
                if let Some(i) = self.slot(x, y) {
                    let r = self.rect(i);
                    let id = self.grid.0[i];
                    if id == 0 {
                        return;
                    }
                    if id == 10 && h.playback.is_loaded() {
                        if y >= r.y + 93 && x > r.x + 155 {
                            if x < r.x + 240 {
                                h.prev_track()
                            } else if x < r.x + 338 {
                                h.toggle_play()
                            } else {
                                h.next_track()
                            }
                            return;
                        }
                        if x > r.x + 365 {
                            self.open(h, 13, r, now);
                            return;
                        }
                    }
                    self.open(h, id, r, now)
                }
            }
        }
    }
}
impl HomeApp {
    fn grid_frame(&mut self,h:&mut Shell,c:&mut Canvas,f:&mut Text,now:u64) {
        if h.mem_available_kb.is_some_and(|n|n<9*1024) {
            self.deck=Default::default()
        } else if self.view==View::Desk && self.lift.is_none() && self.settle.is_none() &&
            (self.deck.ready() || self.deck.can_paint(self,h)){
            // Resolve the frame before temporarily borrowing the layers.
            // tracking_page() must see the real deck, not its empty stand-in.
            let offset=self.display_offset(now);
            let mut deck=std::mem::take(&mut self.deck);
            let ok=deck.frame(self,h,c,f,offset,now);
            if ok {
                deck.painted_left=Some(offset-self.page as i32*480);
                if h.route == Route::Home && self.press.is_none() && self.slide.is_none()
                    && self.overlay.is_none()
                {
                    if let Some(at) = deck.retry_deadline() {
                        self.next_redraw = Some(self.next_redraw.map_or(at, |t| t.min(at)));
                    }
                }
            }
            self.deck=deck;
            if ok{self.dots(c,false);return}
        }
        self.live_grid(h,c,f,now)
    }
    fn live_grid(&mut self,h:&mut Shell,c:&mut Canvas,f:&mut Text,now:u64) {
        let paper=h.prefs.get("paper");
        if paper == 0 { c.blit(sky(), 480) } else { super::icons::wallpaper(c,h,paper,0,0,480,720,0); }
        let edit = self.view == View::Edit;
        if edit {
            for (x, w, s) in [
                (16, 62, "×"),
                (104, 62, "↶"),
                (194, 132, "＋ 添加"),
                (353, 111, "完成"),
            ] {
                if x == 353 {
                    c.rrect(x, 41, w, 62, 31, WHITE)
                } else {
                    c.rrect_alpha(x, 41, w, 62, 31, 0, 65);
                    c.rrect_outline(x, 41, w, 62, 31, WHITE, 65)
                }
                if x == 104 {
                    let col = if self.undo.is_empty() {
                        rgb(170, 166, 179)
                    } else {
                        WHITE
                    };
                    symbol(c, "undo", 135, 72, col);
                } else {
                    f.draw_center(
                        c,
                        x,
                        x + w,
                        if x == 16 { 84 } else { 80 },
                        s,
                        if x == 16 { 43. } else { 27. },
                        if x == 353 { 0 } else { WHITE },
                        255,
                    );
                }
            }
            f.draw_center(
                c,
                0,
                480,
                675,
                if self.adding != 0 {
                    if wide(self.adding) {
                        "轻点空行放置 · 左右切换页面"
                    } else {
                        "轻点空位放置 · 左右切换页面"
                    }
                } else {
                    "拖动排序 · 点减号移除"
                },
                25.,
                WHITE,
                245,
            );
            symbol(c, "back", 40, 665, WHITE);
            crate::theme::icon(c, crate::theme::Icon::ChevronRight, 440, 665, 32, WHITE);
        }
        let offset = self.slide_offset(now);
        if let Some(lift) = self.lift {
            let r = self.edit_rect(lift.target, now);
            c.rrect_alpha(r.x, r.y, r.w, r.h, 30, WHITE, 40);
            c.rrect_outline(r.x, r.y, r.w, r.h, 30, WHITE, 160);
        }
        for i in 0..12 {
            if i / 6 != self.page && offset == 0 && self.glides[i].is_none() {
                continue;
            }
            if i % 2 != 0 && wide(self.grid.0[i])
                || self.lift.is_some_and(|lift| lift.target == i)
                || self.settle == Some(i)
            {
                continue;
            }
            let mut r = if edit { self.edit_rect(i, now) } else { self.rect(i) };
            if edit && wide(self.adding) && self.grid.0[i] == 0 && self.grid.0[i ^ 1] == 0 {
                if i % 2 == 1 { continue; }
                r.w = 434;
            }
            if !edit { r.x += (i as i32 / 6 - self.page as i32) * 480 + offset; }
            if r.x + r.w < -40 || r.x > 520 {
                continue;
            }
            if edit && self.grid.0[i] != 0 && self.glides[i].is_none() {
                r.y += if (now / 130 + i as u64) % 2 == 0 {
                    1
                } else {
                    -1
                }
            }
            let pressed = !edit && self.press.as_ref()
                .is_some_and(|p| !p.moved && self.slot(p.x, p.y) == Some(i));
            // Pressure trimming keeps the bright backdrop. Reuse only the
            // stationary app cells. Clocks, widgets and press feedback stay live.
            if !pressed && !edit && offset == 0 && self.slide.is_none()
                && self.overlay.is_none() && self.lift.is_none() && self.settle.is_none()
                && matches!(self.grid.0[i], 1 | 2 | 4..=9 | 16) && h.home_retry.is_none()
            {
                if let Some(bg) = h.home_snap.as_ref().filter(|b| b.len() == 480 * 720) {
                    let x = (i % 2) * 240;
                    let y = 55 + (i % 6 / 2) * 204;
                    c.blit_at(&bg[y * 480 + x..], 480, x as i32, y as i32, 240, 204, 255);
                    continue;
                }
            }
            if pressed {
                r.y += 3;
            }
            self.item(h, c, f, i, r)
        }
        if let Some(i) = self.settle {
            self.item(h, c, f, i, self.edit_rect(i, now));
        }
        if let Some(lift) = self.lift {
            let r = self.floating(lift.target);
            c.rrect_alpha(r.x, r.y + 6, r.w, r.h, 30, 0, 66);
            self.item(h, c, f, lift.target, r);
        }
        self.dots(c,edit);
    }
    fn dots(&self,c:&mut Canvas,edit:bool){
        if edit || self.grid.0[6..] != [0; 6] || self.page == 1 {
            for j in 0..2 {
                let w = if j == self.page { 20 } else { 9 };
                c.rrect_alpha(
                    220 + j as i32 * 40 - w / 2,
                    if edit { 608 } else { 679 },
                    w,
                    9,
                    4,
                    WHITE,
                    if j == self.page { 255 } else { 130 },
                );
            }
        }
    }
}

impl App for HomeApp {
    fn id(&self) -> Route {
        Route::Home
    }
    fn discard_transient(&mut self){self.deck=Default::default()}
    fn debug_mem_bytes(&self) -> usize {
        self.deck.bytes() + self.list_frame.capacity() * crate::canvas::PIXEL_BYTES
    }
    fn set_home_layout(&mut self, b: bool, order: [usize; 4]) {
        let mut g = Grid(GRID);
        let start = if b { 0 } else { 2 };
        if b {
            g.0[4..6].fill(10)
        }
        for (i, v) in order.into_iter().enumerate() {
            g.0[i + start] = v as u8 + 1;
        }
        self.grid = g;
        self.saved = g;
    }
    fn desktop_gesture(&self) -> bool {
        self.view == View::Desk && self.overlay.is_none() && self.lift.is_none()
    }
    fn on_wallpaper(&self) -> bool {
        matches!(self.view, View::Desk | View::Edit)
    }
    fn saved_grid(&self)->Option<String>{Some(self.saved.encode())}
    fn restore_grid(&mut self, s: &str) -> bool {
        if let Some(g) = Grid::parse(s) {
            self.touch_cancel();
            self.page=0;
            self.view=View::Desk;
            self.last=None;
            self.grid = g;
            self.saved = g;
            true
        } else {
            false
        }
    }
    fn debug_home_edit(&mut self) {
        self.edit()
    }
    fn home_slot(&self, r: Route) -> Option<Rect> {
        let mut slots = (self.first()..self.first() + 6)
            .filter(|&i| self.grid.0[i] != 0 && route(self.grid.0[i]) == r)
            .map(|i| Self::launch_rect(r,self.rect(i)));
        let first = slots.next()?;
        Some(slots.find(|&b| self.last == Some((r, b))).unwrap_or(first))
    }
    fn draw(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, now: u64) {
        if h.rendering_snapshot() {
            self.deck.snapshot = None;
        }
        // Only the visible live dial needs a second tick. Do not wake the
        // display for clocks on other pages or when an overlay covers them.
        self.next_redraw=None;
        if self.view==View::Desk && self.overlay.is_none() && h.route==Route::Home
            && self.grid.0[self.first()..self.first()+6].iter().any(|id| matches!(*id,3|12)) {
            let sub=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default().subsec_millis() as u64;
            self.next_redraw=Some(now+1000-sub);
        }
        if let Some((list,side,pos))=self.list_position(now) {
            let saved=self.view;
            self.view=list;
            if self.list_frame.is_empty() {
                let mut buf=vec![0;480*720];
                self.list(h,&mut Canvas::new(&mut buf,480,480,720),f);
                self.list_frame=buf;
            }
            self.view=if list==View::All {View::Desk} else {View::Edit};
            let press=self.press.take();
            self.grid_frame(h,c,f,now);
            self.press=press;
            self.view=saved;
            let (dx,dy)=if side {(pos,0)} else {(0,pos)};
            c.blit_at(&self.list_frame,480,dx,dy,480,720,255);
            return;
        }
        if matches!(self.view, View::Picker(_) | View::All) {
            self.list(h, c, f);
            return;
        }
        self.grid_frame(h,c,f,now)
    }
    fn touch_down(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        if self.lift.is_some() { self.touch_cancel(); }
        if self.view==View::Picker(0)&&y>=249{self.picker.start(self.scroll,y);}
        self.contacts.reset(now, x);
        // Grab a moving item at its visible position, including a just
        // dropped item crossing its neighbour. Never hit its delete badge.
        if self.view == View::Edit && (111..588).contains(&y) {
            let hit = self.settle.into_iter().chain((0..12).rev()).find(|&i| {
                self.glides[i].is_some_and(|g| now.saturating_sub(g.start) < g.duration())
                    && self.edit_rect(i, now).contains(x, y)
                    && i / 6 == self.page
            });
            if let Some(i) = hit { self.begin_lift(i, now); }
        }
        // A touch can arrive while FBIOPAN is blocked. Stop where the
        // last submitted image actually is, not at a later tween sample.
        let carry=if self.slide.is_some() && self.lift.is_none()
            && !(self.view == View::Edit && y < 111) {
            self.parked_offset().unwrap_or_else(||self.slide_offset(now))
        }else{0};
        if carry == 0 && self.view == View::Desk && self.overlay.is_none() {
            if let Some(id @ (1 | 4)) = self.slot(x, y).map(|i| self.grid.0[i]) {
                self.prepare_icon(h);
                h.set_prefetch(route(id));
            }
        }
        if self.lift.is_none() { self.slide = None; }
        self.overlay=None;
        self.list_frame=Vec::new();
        self.press = Some(Press {
            x,
            y,
            at: now,
            held: false,
            moved: carry!=0,
            horizontal:carry!=0,
            feedback:false,
            carry,
            caught_tap: carry != 0 && self.view == View::Desk,
        });
        self.finger = (x, y);
        true
    }
    fn touch_move(&mut self, _: &mut Shell, x: i32, y: i32, now: u64) {
        self.finger = (x, y);
        let Some(p) = self.press.as_mut() else { return };
        self.contacts.record(now, x);
        let (dx,dy)=((p.x-x).abs(),(p.y-y).abs());
        if dx.max(dy) > 7 { p.caught_tap = false; }
        // Small horizontal movements already update the picture. Use the
        // original tap slop for committing a gesture, independent of paint.
        if !p.moved {
            p.horizontal=self.view==View::Desk && self.grid.0[6..]!=[0;6]
                && dx>=2 && dx>=dy*2 && ((self.page==0 && x<p.x)||(self.page==1 && x>p.x));
        }
        if !p.moved && dx.max(dy)>7 {
            p.moved=true;
            p.horizontal=(p.x-x).abs()>(p.y-y).abs();
        }
        if p.moved && !p.horizontal && p.y>=249 && self.view==View::Picker(0){
            self.picker.mv(&mut self.scroll,y,GROUPS[0].len() as i32*82-448);
        }
        if p.moved && self.view == View::Edit && self.lift.is_none() && self.adding == 0 && p.carry == 0 {
            let (sx, sy) = (p.x, p.y);
            if let Some(i) = self.slot(sx, sy) {
                if self.grid.0[i] != 0 {
                    if let Some(p) = self.press.as_mut() { p.horizontal = false; }
                    self.begin_lift(i, now);
                }
            }
        }
        if self.lift.is_some() && self.press.as_ref().is_some_and(|p| p.moved) {
            self.track_lift(now);
        }
    }
    fn touch_up(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        self.finger=(x,y);
        let offset = self.slide_offset(now);
        // The raw contact decides whether the gesture changes pages. Join
        // the easing curve at the same sub-frame position the compositor
        // would show now, avoiding a one-frame catch-up jump on lift.
        let visible = if offset!=0 && offset.abs()<480 {self.display_offset(now)} else {offset};
        let overlay=self.list_position(now);
        if self.lift.is_some() && self.press.as_ref().is_some_and(|p| p.moved) {
            self.track_lift(now);
        }
        let from=self.lift.map(|lift| self.floating(lift.target));
        let old_page = self.page;
        let Some(p) = self.press.take() else { return };
        // Launching from a grid of apps does not change the layout. Keep the
        // clean, unpressed backdrop for the first frame of the transition.
        if self.view != View::Desk || p.moved || p.held || overlay.is_some() {
            h.invalidate_home();
        } else if self.grid.0[self.first()..self.first()+6].iter().any(|id| matches!(id, 10 | 12..=14 | 17..=20)) {
            let icon = self.slot(x, y).is_some_and(|i| matches!(self.grid.0[i], 1..=5));
            if icon && self.deck.snapshot_current(self, h) {
                self.check_launch_snapshot = true;
            } else {
                h.invalidate_home();
            }
        }
        if self.view==View::Picker(0)&&p.y>=249&&!p.horizontal &&
            self.picker.up(&mut self.scroll,h.gvy,GROUPS[0].len()as i32*82-448,now){return;}
        let (dx, dy) = (x - p.x, y - p.y);
        if let (Some(lift), Some(from)) = (self.lift.take(), from) {
            let i = lift.target;
            self.flip_edit_page(i / 6, now);
            self.log(lift.before, lift.source / 6);
            if p.moved || from != self.edit_rect(i, now) {
                self.glides[i] = Some(Glide { x: from.x, y: from.y, start: now, screen: true });
                self.settle = Some(i);
            }
            return;
        }
        if p.held {
            return;
        }
        if p.caught_tap && dx.abs().max(dy.abs()) <= 7 && now.saturating_sub(p.at) < 450 {
            // Resolve a tap against the two visible pages at DOWN. Keep the
            // page that owns that icon as its return destination.
            let grid_x = old_page as i32 * 480 + p.x - p.carry;
            if (0..960).contains(&grid_x) && self.slot(p.x, p.y).is_some() {
                self.page = (grid_x / 480) as usize;
                self.tap(h, grid_x % 480, p.y, now);
                return;
            }
        }
        if let Some((list,side,pos))=overlay {
            let go=if side {finish(pos,h.gvx,66)} else {finish(720-pos,-h.gvy,67)};
            if go {
                self.view=if !side {View::All} else if list==View::All {View::Desk} else {View::Edit};
            }
            let to=if side {if go {480} else {0}} else if go {0} else {720};
            self.overlay=Some((list,side,Tween{from:pos,to,t0:now,dur:210,curve:ease_out}));
        } else if p.moved && p.horizontal && matches!(self.view,View::Desk|View::Edit) {
            if finish(offset.abs(),h.gvx*offset.signum(),66) {
                self.page=usize::from(offset<0);
            }
        } else if !p.moved && dx.abs().max(dy.abs()) < 25 {
            self.tap(h, x, y, now)
        }
        if matches!(self.view,View::Desk|View::Edit) && p.moved && p.horizontal && overlay.is_none() {
            let distance = visible + (self.page as i32 - old_page as i32) * 480;
            if distance != 0 {
                self.slide = Some((distance, now, h.gvx));
            }
        }
    }
    fn touch_cancel(&mut self) {
        self.picker.cancel();self.scroll=self.scroll.clamp(0,GROUPS[0].len()as i32*82-448);
        self.press = None;
        self.overlay=None;
        self.list_frame=Vec::new();
        self.slide = None;
        if let Some(lift) = self.lift.take() {
            self.grid = lift.before;
            self.page = lift.source / 6;
        }
        self.glides.fill(None);
        self.settle = None;
    }
    fn tick(&mut self, h: &mut Shell, now: u64) {
        // Playback can advance between UP and draw_frame's poll_playback.
        // Validate once before the launch, then keep its backdrop frozen.
        if std::mem::take(&mut self.check_launch_snapshot) && !self.deck.snapshot_current(self, h) {
            h.invalidate_home();
        }
        if self.picker.animating(){ self.picker.tick(&mut self.scroll,now);h.invalidate_home(); }
        if self.overlay.is_some_and(|(_,_,t)| t.done(now)) {
            self.overlay=None;
            self.list_frame=Vec::new();
            h.invalidate_home();
        }
        if self.deck.refresh_at.is_some_and(|t| now>=t) {
            self.deck.refresh_at=None;
            h.invalidate_home();
        }
        if self
            .slide
            .is_some_and(|(_, start, _)| now.saturating_sub(start) >= pager::SETTLE_MS)
        {
            self.slide = None;
            // A minute rollover, new cover or scan may have invalidated
            // the cards while moving. Present the final position first.
            // The deck cancels this timer if the visible cache is current.
            if self.view==View::Desk && self.deck.ready() {
                self.deck.refresh_at=Some(now.saturating_add(100));
            }
            h.invalidate_home();
        }
        if self.view == View::Edit {
            for (i, glide) in self.glides.iter_mut().enumerate() {
                if glide.is_some_and(|g| now.saturating_sub(g.start) >= g.duration()) {
                    *glide = None;
                    if self.settle == Some(i) { self.settle = None; }
                    h.invalidate_home();
                }
            }
            if self.lift.and_then(|l| l.edge_at).is_some_and(|at| now >= at) {
                self.track_lift(now);
                h.invalidate_home();
            }
        }
        if let Some(p)=self.press.as_mut() {
            // Debounce the 3-pixel vertical press. A page swipe should
            // never kick the starting icon down and back up.
            if !p.moved && now.saturating_sub(p.at)>=55 {p.feedback=true;}
        }
        if self.long_press_delay(now) == Some(0) {
            let p = self.press.as_mut().unwrap();
            p.held = true;
            let (x, y) = (p.x, p.y);
            let item = self.slot(x, y).filter(|&i| self.grid.0[i] != 0);
            self.edit();
            if let Some(i) = item { self.begin_lift(i, now); }
            h.invalidate_home();
        }
        // Repaint the two-pixel edit wobble only on its phase boundary.
        // Moves still invalidate the page immediately, independent of this timer.
        if self.view == View::Edit {
            self.next_jiggle = now.saturating_add(130 - now % 130);
        }
    }
    fn delayed_press(&self) -> bool {
        self.view==View::Desk && self.deck.ready() && self.grid.0[6..]!=[0;6] &&
            self.press.is_none() && (self.slide.is_none() || self.parked_offset().is_some()) && self.overlay.is_none() &&
            self.lift.is_none() && self.settle.is_none()
    }
    fn home_left(&self)->Option<i32>{self.deck.painted_left}
    fn deck_ready(&self)->bool{self.deck.ready()}
    fn deck_stale(&self, host: &Shell) -> bool {
        self.view == View::Desk && self.press.is_none() && self.slide.is_none()
            && self.overlay.is_none() && self.lift.is_none() && self.settle.is_none()
            && self.deck.stale(self, host)
    }
    fn tracking_page(&self, now: u64) -> bool {
        self.view==View::Desk && self.deck.ready() && self.grid.0[6..]!=[0;6]
            && (self.slide.is_some() || (self.press.as_ref().is_some_and(|p|p.horizontal)
                && self.contacts.active(now)))
    }
    fn animating(&self, now: u64) -> bool {
        self.tracking_page(now) || self.picker.animating() || self.overlay.is_some() || self.slide.is_some()
            || (self.view == View::Edit && self.glides.iter().any(Option::is_some))
            || self.wake_after_ms(now) == Some(0)
    }
    fn wake_after_ms(&self, now: u64) -> Option<u64> {
        if self.view == View::Edit {
            let start = self.first();
            let jiggle = self.grid.0[start..start + 6]
                .iter().any(|&id| id != 0)
                .then(|| self.next_jiggle.saturating_sub(now));
            let edge = self.lift.and_then(|l| l.edge_at).map(|at| at.saturating_sub(now));
            return jiggle.into_iter().chain(edge).min();
        }
        let press=self.long_press_delay(now);
        if self.view==View::Desk {
            let feedback=self.press.as_ref().filter(|p|self.deck.ready() && !p.moved &&
                !p.horizontal && !p.held && !p.feedback).map(|p|p.at.saturating_add(55).saturating_sub(now));
            let refresh=self.deck.refresh_at.map(|t|t.saturating_sub(now));
            return press.into_iter().chain(feedback).chain(refresh)
                .chain(self.next_redraw.map(|t|t.saturating_sub(now))).min();
        }
        press
    }
    fn status_tap(&mut self, h: &mut Shell, _: u64) -> bool {
        self.touch_cancel();
        match self.view {
            View::Edit => self.finish(h, true),
            View::Picker(_) => self.view = View::Edit,
            _ => self.view = View::Desk,
        }
        h.invalidate_home();
        true
    }
}
impl HomeApp {
    fn long_press_delay(&self, now: u64) -> Option<u64> {
        self.press.as_ref()
            .filter(|p| self.view == View::Desk && !p.held && !p.moved)
            .map(|p| p.at.saturating_add(460).saturating_sub(now))
    }
    fn floating(&self, i: usize) -> Rect {
        let mut r = self.lift.map_or_else(|| self.rect(i), |lift| lift.anchor);
        if let Some(p)=&self.press {
            r.x+=self.finger.0-p.x;
            r.y+=self.finger.1-p.y;
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tap(a: &mut HomeApp, h: &mut Shell, x: i32, y: i32) {
        a.touch_down(h, x, y, 500);
        a.touch_up(h, x, y, 550)
    }
    #[test]
    fn picker_scrolls_to_battery_and_all_eight_widgets_roundtrip(){
        let all=Grid::parse("v2 10 10 12 12 13 13 17 17 14 18 19 20").unwrap();
        assert_eq!(Grid::parse(&all.encode()),Some(all));
        assert!(Grid::parse("v2 17 0 12 12 13 13 17 17 14 18 19 20").is_none());
        let (mut a,mut h)=(HomeApp::new(),Shell::new());
        a.edit();tap(&mut a,&mut h,240,72);
        a.touch_down(&mut h,222,620,600);
        a.touch_move(&mut h,222,412,710);
        a.touch_up(&mut h,222,412,740);
        assert_eq!(a.scroll,208);
        tap(&mut a,&mut h,390,655);
        assert_eq!((a.adding,a.page),(20,1));
        tap(&mut a,&mut h,335,202);
        assert_eq!(a.grid.0[7],20);
    }
    #[test]
    fn next_widget_placement_has_bounded_redraws_and_no_phantom_long_press() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.touch_down(&mut h,130,348,0);
        assert_eq!(a.wake_after_ms(459),Some(1));
        a.tick(&mut h,460);
        a.touch_up(&mut h,130,348,480);
        assert!(a.view == View::Edit);
        assert!(!a.animating(490));
        tap(&mut a,&mut h,250,73);
        tap(&mut a,&mut h,383,454);
        assert_eq!((a.adding,a.page),(13,1));
        assert_eq!(a.wake_after_ms(555),None);
        tap(&mut a,&mut h,356,180);
        assert_eq!(&a.grid.0[6..8],&[13,13]);
        a.tick(&mut h,560);
        let mut count=0;
        for ms in 561..=1560 {
            if a.animating(ms) { a.tick(&mut h,ms); count+=1; }
        }
        assert_eq!(count,8);
        assert!(a.lift.is_none());
        tap(&mut a,&mut h,410,73);
        let Some(Action::HomeLayout(s))=h.actions().pop() else {panic!("missing layout")};
        assert_eq!(Grid::parse(&s),Some(a.grid));
        assert_eq!(a.wake_after_ms(2000),None);
    }
    #[test]
    fn tap_during_page_slide_opens_the_tile_under_the_finger() {
        for (x, page, route) in [(110, 0, Route::Books), (355, 1, Route::Library)] {
            let (mut a, mut h) = (HomeApp::new(), Shell::new());
            a.grid = Grid([10, 10, 1, 2, 5, 4, 17, 17, 1, 4, 14, 20]);
            a.page = 1;
            a.slide = Some((240, 500, 0));
            tap(&mut a, &mut h, x, 343);
            assert_eq!(a.page, page);
            assert!(a.slide.is_none());
            assert_eq!(h.surface.unwrap().route, route);
        }
    }
    #[test]
    fn second_page_follows_finger_and_settles_in_both_directions() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        assert!(a.grid.place(6, 5));
        for (start, end, expected) in [(345, 150, 1), (150, 345, 0)] {
            a.touch_down(&mut h, start, 300, 10);
            a.touch_move(&mut h, end, 300, 50);
            assert_eq!(a.slide_offset(50), end - start);
            a.touch_up(&mut h, end, 300, 60);
            assert_eq!(a.page, expected);
            assert_eq!(a.slide_offset(60).abs(), 285);
            a.tick(&mut h, 310);
            assert_eq!(a.slide_offset(310), 0);
            assert!(!a.animating(310));
        }
    }
    #[test]
    fn grid_rejects_duplicates_unknown_and_split_pairs() {
        for bad in [
            "v2 1 2",
            "v2 10 0 1 2 3 4 0 0 0 0 0 0",
            "v2 1 1 0 0 0 0 0 0 0 0 0 0",
            "v2 255 0 0 0 0 0 0 0 0 0 0 0",
            "v2 0 12 12 0 0 0 0 0 0 0 0 0",
        ] {
            assert!(Grid::parse(bad).is_none())
        }
        for i in 0..12 {
            for j in 0..12 {
                let mut g = Grid(GRID);
                g.swap(i, j);
                assert_eq!(Grid::parse(&g.encode()), Some(g));
            }
        }
    }
    #[test]
    fn editing_undo_cancel_and_commit_are_transactional() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.edit();
        tap(&mut a, &mut h, 41, 293);
        assert_eq!(a.grid.0[2], 0);
        tap(&mut a, &mut h, 134, 66);
        assert_eq!(a.grid.0, GRID);
        tap(&mut a, &mut h, 41, 293);
        tap(&mut a, &mut h, 50, 61);
        assert_eq!(a.grid.0, GRID);
        assert!(h.actions().is_empty());
        a.edit();
        tap(&mut a, &mut h, 41, 293);
        tap(&mut a, &mut h, 251, 73);
        tap(&mut a, &mut h, 380, 166);
        tap(&mut a, &mut h, 181, 367);
        tap(&mut a, &mut h, 130, 348);
        assert_eq!(a.grid.0[2], 7);
        assert!(h.actions().is_empty());
        tap(&mut a, &mut h, 410, 73);
        let mut b = HomeApp::new();
        let Some(Action::HomeLayout(s)) = h.actions().pop() else {
            panic!("missing commit")
        };
        assert!(b.restore_grid(&s));
        assert_eq!(a.grid, b.grid);
    }
    #[test]
    fn all_apps_add_files_to_page_two_then_launch() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.touch_down(&mut h, 220, 615, 10);
        a.touch_move(&mut h, 220, 310, 125);
        a.touch_up(&mut h, 220, 240, 180);
        assert!(a.view == View::All);
        tap(&mut a, &mut h, 425, 548);
        assert_eq!((a.adding, a.page), (5, 1));
        tap(&mut a, &mut h, 128, 176);
        tap(&mut a, &mut h, 398, 70);
        assert_eq!(a.grid.0[6], 5);
        tap(&mut a, &mut h, 128, 135);
        let s = h.surface.unwrap();
        assert_eq!(s.route, Route::Files);
        assert_eq!(s.rect.x, 67);
    }
    #[test]
    fn long_press_and_drop_do_not_start_playback() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.touch_down(&mut h, 130, 349, 10);
        a.tick(&mut h, 471);
        a.touch_move(&mut h, 337, 493, 601);
        a.touch_up(&mut h, 337, 493, 730);
        assert_eq!(a.grid.0[5], 1);
        assert_eq!(a.grid.0[2], 4);
        assert!(h.surface.is_none());
        assert!(h.actions().is_empty());
    }
    #[test]
    fn v1_bottom_layout_and_widget_move_preserve_apps() {
        let mut a = HomeApp::new();
        a.set_home_layout(true, [1, 0, 3, 2]);
        assert_eq!(&a.grid.0[..6], &[2, 1, 4, 3, 10, 10]);
        a.grid.swap(4, 1);
        assert_eq!(&a.grid.0[..6], &[10, 10, 4, 3, 2, 1]);
    }

    #[test]
    fn live_swap_retargets_from_visible_position_without_mutating_saved_layout() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.edit();
        a.touch_down(&mut h, 130, 345, 0);
        a.touch_move(&mut h, 340, 345, 20);
        assert_eq!(&a.grid.0[2..4], &[2, 1]);
        assert_eq!(a.edit_rect(2, 20).x, a.rect(3).x);
        assert_eq!(a.floating(3).x, a.rect(2).x + 210);
        assert!(a.animating(21));
        let x = a.edit_rect(2, 80).x;
        assert!(a.rect(2).x < x && x < a.rect(3).x);
        a.touch_move(&mut h, 237, 345, 80);
        assert_eq!(a.lift.unwrap().target, 3);
        a.touch_move(&mut h, 190, 345, 80);
        assert_eq!(a.grid.0, GRID);
        assert_eq!(a.edit_rect(3, 80).x, x);
        a.touch_move(&mut h, 325, 490, 100);
        assert_eq!(a.saved_grid(), Some(Grid(GRID).encode()));
        assert!(a.undo.is_empty());
        a.touch_up(&mut h, 325, 490, 110);
        assert_eq!(a.edit_rect(5, 110).x, a.rect(2).x + 195);
        assert_eq!(&a.grid.0[..6], &[10, 10, 4, 2, 3, 1]);
        assert_eq!(a.undo.len(), 1);
        a.tick(&mut h, 341);
        assert!(a.glides.iter().all(Option::is_none));
        assert!(!a.animating(342));
        assert!(h.actions().is_empty());
    }

    #[test]
    fn dragging_over_a_wide_widget_respects_the_requested_column_and_regrab() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.edit();
        a.touch_down(&mut h, 345, 345, 0);
        a.touch_move(&mut h, 185, 225, 30);
        assert_eq!(&a.grid.0[..4], &[2, 1, 10, 10]);
        a.touch_up(&mut h, 185, 225, 40);
        assert_eq!(a.settle, Some(0));
        let r = a.edit_rect(0, 65);
        a.touch_down(&mut h, r.x + 35, r.y + 40, 65);
        assert_eq!(a.lift.unwrap().source, 0);
        assert!(a.floating(0) == r);
        a.touch_move(&mut h, 340, 495, 75);
        a.touch_cancel();
        assert_eq!(&a.grid.0[..4], &[2, 1, 10, 10]);
        assert_eq!(a.undo.len(), 1);
        assert_eq!(Grid::parse(&a.grid.encode()), Some(a.grid));
    }

    #[test]
    fn holding_edge_turns_page_once_and_cancellation_restores_source_and_history() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.grid = Grid([10, 10, 1, 2, 3, 4, 5, 6, 7, 8, 12, 12]);
        a.edit();
        let original = a.grid;
        a.touch_down(&mut h, 75, 176, 0);
        a.touch_move(&mut h, 465, 335, 40);
        a.touch_move(&mut h, 419, 335, 300);
        a.tick(&mut h, 460);
        assert_eq!(a.page, 0);
        a.touch_move(&mut h, 465, 335, 470);
        a.tick(&mut h, 889);
        assert_eq!(a.wake_after_ms(889), Some(1));
        let anchor = a.floating(2);
        a.tick(&mut h, 890);
        assert_eq!(a.page, 1);
        assert_eq!(a.slide_offset(890), 480);
        assert!(a.floating(8) == anchor);
        assert_eq!(&a.grid.0[8..10], &[10, 10]);
        assert_eq!(&a.grid.0[..2], &[7, 8]);
        a.tick(&mut h, 1480);
        assert_eq!(a.page, 1);
        assert_eq!(a.slide_offset(1480), 0);
        a.touch_cancel();
        assert_eq!((a.page, a.grid), (0, original));
        assert!(a.undo.is_empty());
        assert!(a.glides.iter().all(Option::is_none));
        a.touch_down(&mut h, 75, 176, 1500);
        a.touch_move(&mut h, 465, 335, 1550);
        a.tick(&mut h, 1970);
        a.touch_move(&mut h, 335, 490, 2210);
        a.touch_up(&mut h, 335, 490, 2220);
        assert_eq!(a.page, 1);
        assert_eq!(&a.grid.0[10..], &[10, 10]);
        assert_eq!(&a.grid.0[..2], &[12, 12]);
        assert_eq!(Grid::parse(&a.grid.encode()), Some(a.grid));
        a.touch_down(&mut h, 134, 66, 2225);
        a.touch_up(&mut h, 134, 66, 2250);
        assert_eq!((a.page, a.grid), (0, original));
        assert!(a.undo.is_empty());
    }

    #[test]
    fn off_grid_release_rolls_back_and_page_arrow_finds_a_complete_free_row() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        a.grid.0[7] = 5;
        a.edit();
        a.touch_down(&mut h, 110, 155, 1);
        a.touch_move(&mut h, 420, 491, 10);
        a.touch_up(&mut h, 410, 82, 20);
        assert_eq!(a.grid, a.saved);
        assert!(a.undo.is_empty());
        a.tick(&mut h, 240);
        a.touch_down(&mut h, 110, 155, 250);
        a.touch_move(&mut h, 432, 653, 300);
        a.touch_up(&mut h, 432, 653, 312);
        assert_eq!((a.page, &a.grid.0[6..10]), (1, &[0, 5, 10, 10][..]));
        let mut prev = a.edit_rect(8, 312).x;
        for t in (1..=pager::SETTLE_MS).step_by(10) {
            let x = a.edit_rect(8, 312 + t).x;
            assert!((a.rect(8).x..=prev).contains(&x));
            prev = x;
        }
        a.touch_down(&mut h, 50, 64, 320);
        a.touch_up(&mut h, 50, 64, 333);
        assert_eq!((a.page, a.grid), (0, a.saved));
        assert!(h.actions().is_empty());
    }

    #[test]
    #[ignore = "requires R3_FONT and deterministic glyph rasterization"]
    fn cross_page_drag_clips_moving_widgets_and_cancel_restores_pixels() {
        let (mut a, mut h) = (HomeApp::new(), Shell::new());
        h.mem_available_kb = Some(8 * 1024);
        a.grid = Grid([17, 17, 1, 2, 5, 4, 13, 13, 12, 12, 6, 7]);
        a.edit();
        let mut font = Text::load().unwrap();
        let mut frame = |a: &mut HomeApp, h: &mut Shell, now| {
            let mut buf = vec![0xdeadbeef; 483 * 720];
            a.grid_frame(h, &mut Canvas::new(&mut buf, 483, 480, 720), &mut font, now);
            assert!(buf.chunks_exact(483).all(|row| row[480..] == [0xdeadbeef; 3]));
            buf
        };
        let first = frame(&mut a, &mut h, 0);
        a.touch_down(&mut h, 130, 165, 1);
        a.touch_move(&mut h, 462, 331, 12);
        for now in [80, 432, 530, 700] {
            a.tick(&mut h, now);
            assert!(frame(&mut a, &mut h, now) != first);
        }
        a.touch_cancel();
        assert!(frame(&mut a, &mut h, 1040) == first);
    }
}

#[cfg(test)]
#[test]
fn drag_offsets_survive_direction_changes_and_off_center_grabs() {
    let (mut a,mut h)=(HomeApp::new(),Shell::new());
    a.grid.place(6,5);
    a.touch_down(&mut h,310,311,0);
    for x in [257,34,260,309,310] {
        a.touch_move(&mut h,x,322,40);
        assert_eq!(a.slide_offset(40),x-310);
    }
    a.touch_cancel();
    a.touch_down(&mut h,260,610,100);
    a.touch_move(&mut h,255,520,200);
    assert_eq!(a.list_position(200).unwrap().2,630);
    a.touch_cancel();
    a.edit();
    a.touch_down(&mut h,55,133,300);
    let r=a.rect(0);
    a.touch_move(&mut h,95,244,400);
    assert_eq!((a.floating(0).x-r.x,a.floating(0).y-r.y),(40,111));
}
