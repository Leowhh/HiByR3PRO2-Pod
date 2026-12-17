use super::*;
use crate::canvas::rgb;
use crate::shell::{
    apps::{home::bold, icons::symbol},
    input::InputRequest,
    preferences::{key, Key, List},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, PartialEq)]
enum View {
    #[default]
    Off,
    Root,
    Smart(usize),
    Scores,
    Rated(u8),
    Songs(usize),
    Edit(usize),
    Delete(usize),
    Pick(usize),
    Add,
}
#[derive(Default)]
pub(super) struct Lists {
    view: View,
    scroll: i32,
    motion:crate::motion::ScrollState,
    focus:focus::Focus,
    limit:i32,
    moved: bool,
    down: Option<(i32, i32, i32, u64)>,
    rename: Option<usize>,
    naming: bool,
    pending: Option<Vec<Key>>,
    rows: Vec<Option<usize>>,
    query: String,
    filtering: bool,
    score_counts:[usize;6],
    rating_revision:u64,
}
const TOP: i32 = 184;
const ROW: i32 = 76;
const SCORE_TITLES:[&str;6]=["全部已评分","1 星","2 星","3 星","4 星","5 星"];
const FIRST_CUSTOM:usize=5;
const SMART: [&str; 3] = ["最近播放", "最常播放", "最近添加"];
impl Lists {
    pub fn depth(&self) -> usize {
        match self.view {
            View::Off=>0, View::Root|View::Add=>1, View::Songs(_)|View::Smart(_)|View::Scores=>2, View::Rated(_)=>3,
            View::Edit(_)|View::Pick(_)=>3, View::Delete(_)=>4,
        }
    }
    pub fn at_root(&self) -> bool {
        self.view == View::Root
    }
    pub fn pressed(&self) -> bool {
        self.down.is_some()
    }
    pub fn same(&self, x: i32, y: i32) -> bool {
        !self.moved && self.down
            .is_some_and(|(a, b, _, _)| (x - a).abs() < 24 && (y - b).abs() < 22)
    }
    pub fn active(&self) -> bool {
        self.view != View::Off
    }
    fn len(&self, h: &Shell) -> usize {
        match self.view {
            View::Root => h.collection.lists.len() + FIRST_CUSTOM,
            View::Add => h.collection.lists.len() + 1,
            View::Delete(_) => 2,
            View::Edit(_) => self.rows.len() + 2,
            _ => self.rows.len(),
        }
    }
    fn bottom(&self, h: &Shell) -> i32 {
        if h.playback.is_loaded() {
            self.focus.bottom()
        } else {
            H - 20
        }
    }
    fn offset(&self,n:usize)->i32{
        let section=if self.at_root(){i32::from(n>=1)+i32::from(n>=FIRST_CUSTOM)}else{0};
        n as i32*ROW+section*54
    }
    fn index(&self,h:&Shell,y:i32)->Option<usize>{
        let p=y-TOP+self.scroll;
        if p<0{return None}
        let last=(p/ROW)as usize;
        (last.saturating_sub(2)..=last).find(|&i|i<self.len(h)&&(self.offset(i)..self.offset(i)+ROW).contains(&p))
    }
    pub fn immersed(&self)->bool{self.focus.active()}
    fn top(&self)->i32{TOP-self.focus.offset(TOP,self.scroll)}
    pub fn moving(&self)->bool{self.motion.animating()||self.focus.moving()}
    pub fn tick(&mut self,now:u64){self.motion.tick(&mut self.scroll,now);self.focus.tick(now);if self.scroll<=10{self.focus.to(false,now)}}
    pub fn shortcut(&mut self,h:&mut Shell,n:usize){
        if n==0{self.name(h,None)}else if n<=3{self.show(h,View::Smart(n-1))}
    }
    fn max(&self, h: &Shell) -> i32 {
        let n=self.len(h);
        let height=if n==0{0}else{self.offset(n-1)+ROW};
        (height-(self.bottom(h)-TOP)).max(0)
    }
    fn show(&mut self, h: &Shell, v: View) {
        self.motion.cancel();
        self.focus=Default::default();self.view = v;
        self.scroll = 0;
        self.down = None;
        self.rows.clear();
        if !matches!(v, View::Pick(_)) {
            self.query.clear()
        }
        match v {
            View::Scores | View::Rated(_) => {
                self.rating_revision=h.collection.rating_revision;
                self.score_counts=[0;6];
                // Only count mounted tracks, keeping CUE tracks distinct. Borrow path
                // slices so opening the scores page doesn't clone the whole library.
                let stars=h.collection.ratings.iter().map(|((p,start),&rating)|((p.as_str(),*start),rating)).collect::<BTreeMap<_,_>>();
                let mut buckets:[Vec<Option<usize>>;6]=Default::default();
                if !stars.is_empty(){
                    for (i,tr) in h.tracks.iter().enumerate(){
                        let Some(n @ 1..=5)=stars.get(&(tr.path.as_str(),tr.start_ms)).copied() else{continue};
                        self.score_counts[n as usize]+=1;
                        self.score_counts[0]+=1;
                        if matches!(v,View::Rated(filter) if filter==0||filter==n){
                            buckets[n as usize].push(Some(i));
                        }
                    }
                }
                if v==View::Scores{
                    self.rows.push(Some(0));
                    self.rows.extend((1..=5).rev().filter(|&n|self.score_counts[n]>0).map(Some));
                }else{
                    self.rows=buckets.into_iter().rev().flatten().collect();
                }
            }
            View::Smart(n) => {
                let mut ids = (0..h.tracks.len()).collect::<Vec<_>>();
                if n == 2 {
                    let map = h
                        .tracks
                        .iter()
                        .enumerate()
                        .map(|(i, t)| ((t.path.as_str(), t.start_ms), i))
                        .collect::<BTreeMap<_, _>>();
                    ids = h
                        .collection
                        .added
                        .iter()
                        .filter_map(|(p, s)| map.get(&(p.as_str(), *s)).copied())
                        .collect();
                } else {
                    let mut ranks = ids
                        .iter()
                        .filter_map(|&i| {
                            h.collection
                                .plays
                                .get(&key(&h.tracks[i]))
                                .map(|&(a, b)| (if n == 0 { 0 } else { a }, b, i))
                        })
                        .collect::<Vec<_>>();
                    ranks.sort_unstable_by(|a, b| b.cmp(a));
                    ids = ranks.into_iter().map(|v| v.2).collect();
                }
                self.rows = ids.into_iter().map(Some).collect();
            }
            View::Pick(_) => {
                let q = self.query.to_lowercase();
                self.rows = h
                    .tracks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| {
                        q.is_empty()
                            || t.title.to_lowercase().contains(&q)
                            || t.artist.to_lowercase().contains(&q)
                    })
                    .map(|(i, _)| Some(i))
                    .collect();
            }
            View::Songs(i) | View::Edit(i) => {
                let Some(l) = h.collection.lists.get(i) else {
                    self.view = View::Root;
                    return;
                };
                let map = h
                    .tracks
                    .iter()
                    .enumerate()
                    .map(|(i, t)| ((&*t.path, t.start_ms), i))
                    .collect::<BTreeMap<_, _>>();
                self.rows = l
                    .entries
                    .iter()
                    .map(|(p, s)| map.get(&(p.as_str(), *s)).copied())
                    .collect();
            }
            _ => {}
        }
        self.limit=self.max(h);
    }
    pub fn root(&mut self, h: &Shell) {
        self.pending = None;
        self.show(h, View::Root)
    }
    pub fn refresh(&mut self, h: &Shell) {
        let y = self.scroll;
        self.show(h, self.view);
        self.scroll = y.min(self.max(h));
    }
    pub fn add_many(&mut self,h:&Shell,ids:&[usize]){
        self.pending=Some(ids.iter().filter_map(|&i|h.tracks.get(i)).map(key).collect());
        self.show(h,View::Add)
    }
    pub fn add(&mut self, h: &Shell, i: usize) {
        if let Some(t) = h.tracks.get(i) {
            self.pending = Some(vec![key(t)]);
            self.show(h, View::Add)
        }
    }
    pub fn back(&mut self, h: &Shell) -> bool {
        let v = match self.view {
            View::Off => return false,
            View::Root | View::Add => View::Off,
            View::Rated(_) => View::Scores,
            View::Delete(i) => View::Edit(i),
            View::Edit(i) | View::Pick(i) => View::Songs(i),
            _ => View::Root,
        };
        self.pending = None;
        self.show(h, v);
        true
    }
    fn name(&mut self, h: &mut Shell, i: Option<usize>) {
        self.naming = true;
        self.rename = i;
        let s = i.map_or("", |i| &h.collection.lists[i].name);
        h.request_input(
            InputRequest::new(
                if i.is_some() {
                    "重命名"
                } else {
                    "新建歌单"
                },
                "歌单名称",
            )
            .initial(s)
            .accept("保存"),
        )
    }
    pub fn input(&mut self, h: &mut Shell, text: Option<String>) -> bool {
        if self.filtering {
            self.filtering = false;
            if let Some(t) = text {
                self.query = t.trim().into();
                self.show(h, self.view)
            }
            return true;
        }
        if !self.naming {
            return false;
        }
        self.naming = false;
        let Some(text) = text else { return true };
        let s = text.trim();
        if s.is_empty()
            || s.chars().count() > 32
            || s.chars().any(char::is_control)
            || h.collection
                .lists
                .iter()
                .enumerate()
                .any(|(i, l)| Some(i) != self.rename && l.name == s)
        {
            h.show_toast("名称重复或格式无效".into());
            return true;
        }
        let i = if let Some(i) = self.rename.take() {
            h.collection.lists[i].name = s.into();
            i
        } else {
            h.collection.lists.push(List {
                name: s.into(),
                entries: self.pending.take().unwrap_or_default(),
            });
            h.collection.lists.len() - 1
        };
        h.save_lists();
        self.show(h, View::Songs(i));
        true
    }
    pub fn down(&mut self, x: i32, y: i32, t: u64) {
        self.moved=self.moving()&&y>=TOP;
        self.scroll=self.scroll.clamp(0,self.limit);
        self.motion.start(self.scroll,y);
        self.down = Some((x, y, self.scroll, t))
    }
    pub fn cancel(&mut self) {
        self.motion.cancel();self.scroll=self.scroll.clamp(0,self.limit);
        self.down = None
    }
    #[cfg(test)]
    pub fn mv(&mut self,h:&Shell,y:i32){self.move_at(h,y,0)}
    pub fn move_at(&mut self, h: &Shell, y: i32,now:u64) {
        if let Some((_, y0, _, _)) = self.down {
            self.moved |= (y-y0).abs()>7;
            if y0 >= self.top() && y0 < self.bottom(h) {
                let old=self.scroll;
                self.limit=self.max(h);self.motion.mv(&mut self.scroll,y,self.limit);
                if matches!(self.view,View::Root|View::Smart(_)|View::Songs(_)|View::Rated(_)){
                   self.focus.follow(self.scroll-old,self.scroll,self.limit+self.focus.bottom()-MINI_Y,now)
                }
            }
        }
    }
    pub fn up(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        self.limit=self.max(h);
        if self.motion.up(&mut self.scroll,h.gvy,self.limit,now)||self.moved { self.down=None;return; }
        let Some((x0, y0, _, t)) = self.down.take() else {
            return;
        };
        if (x - x0).abs() > 25 || (y - y0).abs() > 20 {
            return;
        }
        if self.focus.active()&&(y<self.top()||y>=self.bottom(h)){self.focus.to(false,now);return}
        if y >= self.bottom(h) && h.playback.is_loaded() {
            match x {
                334..408 => h.toggle_play(),
                408.. => h.next_track(),
                _ => h.open_player(now),
            }
            return;
        }
        if y < 118 && !self.focus.active() {
            if x < 78 {
                self.back(h);
                return;
            }
            match self.view {
                View::Songs(i) if x > 368 => self.show(h, View::Edit(i)),
                View::Edit(_) | View::Pick(_) if x > 370 => {
                    self.back(h);
                }
                View::Pick(_) if x > 287 => {
                    self.filtering = true;
                    h.request_input(
                        InputRequest::new("筛选歌曲", "歌名或歌手").initial(&self.query),
                    );
                }
                View::Root if (270..340).contains(&x) => {
                    h.open_player(now);
                    h.with_app(Route::NowPlaying, |a, h| a.shortcut(h, 15, now));
                }
                _ => {}
            }
            return;
        }
        if y < self.top() {
            if let View::Songs(i) = self.view {
                if x > 252 {
                    self.show(h, View::Pick(i));
                    return;
                }
            }
            if matches!(self.view, View::Songs(_) | View::Smart(_) | View::Rated(_)) {
                let q: Vec<_> = self.rows.iter().flatten().copied().collect();
                if !q.is_empty() {
                    let random=x>252 && !matches!(self.view,View::Songs(_));
                    if h.shuffle!=random {h.toggle_shuffle()}
                    let i=if random{(now as usize).wrapping_mul(2654435761)%q.len()}else{0};
                    h.play_row(q[i], now, q)
                } else {
                    h.show_toast("暂无可播放歌曲".into())
                }
            }
            return;
        }
        let Some(n)=self.index(h,y)else{return};
        if n >= self.len(h) {
            return;
        }
        match self.view {
            View::Root => match n {
                0 => self.name(h, None),
                1..=3 => self.show(h, View::Smart(n - 1)),
                4 => self.show(h,View::Scores),
                _ => self.show(
                    h,
                    if now.saturating_sub(t) > 480 {
                        View::Edit(n - FIRST_CUSTOM)
                    } else {
                        View::Songs(n - FIRST_CUSTOM)
                    },
                ),
            },
            View::Add => {
                if n == 0 {
                    self.name(h, None)
                } else if let Some(k) = self.pending.take() {
                    let l = &mut h.collection.lists[n - 1];
                    let before=l.entries.len();
                    let mut seen:std::collections::HashSet<_>=l.entries.iter().cloned().collect();
                    l.entries.extend(k.into_iter().filter(|v|seen.insert(v.clone())));
                    if l.entries.len()>before {
                        h.save_lists();
                        h.show_toast("已加入歌单".into())
                    } else {
                        h.show_toast("已在歌单中".into())
                    }
                    self.back(h);
                }
            }
            View::Scores => {
                if let Some(score)=self.rows[n]{self.show(h,View::Rated(score as u8))}
            }
            View::Songs(_) | View::Smart(_) | View::Rated(_) => {
                if let Some(i) = self.rows[n] {
                    h.play_row(i, now, self.rows.iter().flatten().copied().collect())
                } else {
                    h.show_toast("文件未挂载或已移动".into())
                }
            }
            View::Pick(i) => {
                let k = key(&h.tracks[self.rows[n].unwrap()]);
                if k.0.contains(['\r', '\n']) {
                    return;
                }
                let v = &mut h.collection.lists[i].entries;
                if let Some(j) = v.iter().position(|x| *x == k) {
                    v.remove(j);
                } else {
                    v.push(k)
                }
                h.save_lists()
            }
            View::Edit(i) => match n {
                0 => self.name(h, Some(i)),
                1 => self.show(h, View::Delete(i)),
                _ => {
                    let j = n - 2;
                    let v = &mut h.collection.lists[i].entries;
                    if x >= 395 {
                        v.remove(j);
                    } else if x >= 338 && j + 1 < v.len() {
                        v.swap(j, j + 1)
                    } else if (270..338).contains(&x) && j > 0 {
                        v.swap(j, j - 1)
                    } else {
                        return;
                    }
                    h.save_lists();
                    self.refresh(h)
                }
            },
            View::Delete(i) => {
                if n == 0 {
                    h.collection.lists.remove(i);
                    h.save_lists();
                    self.root(h)
                } else {
                    self.back(h);
                }
            }
            _ => {}
        }
    }
}
impl LibraryApp {
    pub(super) fn draw_lists(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text) {
        let t = h.th;
        let orange = h.accent();
        if matches!(self.lists.view,View::Scores|View::Rated(_)) && h.collection.rating_revision!=self.lists.rating_revision{
            self.lists.refresh(h);
        }
        let mut covers=Vec::with_capacity(8);
        c.fill(t.bg);
        let a = &self.lists;
        let title = match a.view {
            View::Root => "音乐",
            View::Add => "加入歌单",
            View::Scores => "我的评分",
            View::Rated(n) => SCORE_TITLES[n as usize],
            View::Smart(i) => SMART[i],
            View::Songs(i) | View::Edit(i) => &h.collection.lists[i].name,
            View::Pick(_) => "添加歌曲",
            View::Delete(_) => "删除歌单",
            _ => "",
        };
        symbol(c, "back", 32, 81, t.text);
        let title = f.ellipsize(title, 32., 207);
        bold(f, c, 63, 92, &title, 32., t.text);
        match a.view {
            View::Root => {
                symbol(c, "heart", 313, 80, t.text);
                symbol(c,"more",377,80,t.text);
                symbol(c,"search",441,80,t.text);
                self.draw_tabs(h, c, f);
            }
            View::Edit(_) | View::Pick(_) => {
                if matches!(a.view, View::Pick(_)) {
                    symbol(c, "search", 324, 82, t.text)
                }
                f.draw_right(c, 451, 94, "完成", 27., orange, 255);
                f.draw(
                    c,
                    24,
                    160,
                    if matches!(a.view, View::Edit(_)) {
                        "调整顺序或从歌单移除"
                    } else {
                        "点按勾选，再点取消"
                    },
                    23.,
                    t.text2,
                    255,
                );
            }
            View::Songs(_) | View::Smart(_) | View::Rated(_) => {
                f.draw(c, 25, 161, "播放全部", 27., orange, 255);
                if matches!(a.view, View::Songs(_)) {
                    f.draw_right(c, 452, 94, "编辑", 27., orange, 255);
                    f.draw_right(c, 452, 161, "＋ 添加歌曲", 26., orange, 255)
                }else{
                    symbol(c,"shuffle",308,150,t.text2);
                    f.draw_right(c,452,161,"随机播放",26.,t.text2,255);
                }
            }
            View::Scores=>{
                f.draw(c,25,159,"长按播放页的爱心可评分",23.,t.text2,255);
            }
            View::Delete(_) => {
                f.draw(c, 25, 160, "原始音乐文件将会保留", 24., t.text2, 255);
            }
            _ => {}
        }
        a.focus.raise_header(c,TOP,a.scroll);
        c.rect(0,a.top(),W,a.bottom(h)-a.top(),t.bg);
        c.set_clip(0,a.top(),W,a.bottom(h)-a.top());
        for n in ((a.scroll+a.top()-TOP)/ROW-2).max(0) as usize..a.len(h) {
            let y=TOP+a.offset(n)-a.scroll;
            if a.at_root() && matches!(n,1|FIRST_CUSTOM){
                f.draw(c,26,y-14,if n==1{"自动整理"}else{"我的歌单"},21.,t.text2,255);
            }
            if y >= a.bottom(h) {
                break;
            }
            let mut right = String::new();
            let mut ic = "";
            let mut color = t.text;
            let name = match a.view {
                View::Root | View::Add if n == 0 => {
                    ic = "plus";
                    "新建歌单"
                }
                View::Root if n==4 => {
                    ic="star";
                    "我的评分"
                }
                View::Scores=>{
                    let rating=a.rows[n].unwrap_or(0);
                    ic="star";
                    right=format!("{} 首",a.score_counts[rating]);
                    SCORE_TITLES[rating]
                }
                View::Root if n < 4 => {
                    ic = ["recent", "frequent", "plus"][n - 1];
                    right = format!(
                        "{} 首",
                        if n == 3 {
                            h.collection.added.len()
                        } else {
                            h.collection.plays.len()
                        }
                    );
                    SMART[n - 1]
                }
                View::Root | View::Add => {
                    ic = "libraryStack";
                    let l = &h.collection.lists[n - if a.view == View::Root { FIRST_CUSTOM } else { 1 }];
                    right = format!("{} 首", l.entries.len());
                    &l.name
                }
                View::Delete(_) => {
                    if n == 0 {
                        color = rgb(244, 70, 65);
                        "确认删除歌单"
                    } else {
                        "取消"
                    }
                }
                View::Edit(_) if n < 2 => {
                    if n == 0 {
                        "重命名"
                    } else {
                        color = rgb(244, 70, 65);
                        "删除歌单"
                    }
                }
                _ => {
                    let j = if matches!(a.view, View::Edit(_)) {
                        right = "↑      ↓     −".into();
                        n - 2
                    } else {
                        n
                    };
                    if let Some(g) = a.rows[j] {
                        let tr = &h.tracks[g];
                        if matches!(a.view, View::Songs(_) | View::Smart(_) | View::Rated(_)) {
                            covers.push((g,y));
                            if h.playback.track_index()==Some(g){color=orange;}
                            let title=f.ellipsize(&tr.title,25.,259);
                            let artist=f.ellipsize(if tr.artist.is_empty(){&tr.ext}else{&tr.artist},20.,260);
                            f.draw(c,99,y+32,&title,25.,color,255);
                            f.draw(c,99,y+62,&artist,20.,t.text2,255);
                            let detail=match a.view{
                                View::Rated(_)=>format!("{} 星",h.collection.ratings.get(&key(tr)).copied().unwrap_or(0)),
                                View::Smart(1)=>format!("{} 次",h.collection.plays.get(&key(tr)).map_or(0,|v|v.0)),
                                _ if tr.seconds>0=>format!("{}:{:02}",tr.seconds/60,tr.seconds%60),
                                _=>String::new()
                            };
                            f.draw_right(c,451,y+46,&detail,22.,if matches!(a.view,View::Rated(_)){orange}else{t.text2},255);
                            c.rect(99,y+ROW-1,354,1,t.surf3);
                            continue;
                        }
                        if let View::Pick(i) = a.view {
                            if h.collection.lists[i].entries.contains(&key(tr)) {
                                ic = "tick";
                                color = orange
                            } else {
                                ic = "plus"
                            }
                        } else if h.playback.track_index() == Some(g) {
                            color = orange
                        }
                        &tr.title
                    } else {
                        "文件不可用"
                    }
                }
            };
            let x = if ic != "" {
                symbol(c, ic, 42, y + 38, if ic=="star"{orange}else{color});
                77
            } else {
                26
            };
            let s = f.ellipsize(
                name,
                27.,
                if matches!(a.view, View::Edit(_)) {
                    238
                } else {
                    355 - x
                },
            );
            f.draw(c, x, y + 48, &s, 27., color, 255);
            if (a.at_root() && n>0)||a.view==View::Scores{symbol(c,"right",441,y+38,t.text2)}
            f.draw_right(c, if a.at_root()||a.view==View::Scores{413}else{449}, y + 48, &right, 23., t.text2, 255);
            c.rect(26, y + ROW - 1, 428, 1, t.surf3);
        }
        if a.len(h) == 0 {
            f.draw_center(c, 0, W, 324, "暂无歌曲", 28., t.text2, 255);
        }
        let bottom=a.bottom(h);
        for (i,y) in covers{self.thumbnail(c,&h.tracks[i].path,24,y+8,60,false)}
        c.clear_clip();
        if h.playback.is_loaded() && bottom<H-20{
            self.draw_mini(h,c,f,Rect{y:bottom,..mini_rect()});
            let w = W * h.playback.progress_1024() / 1024;
            c.rect(0,bottom,w,3,orange);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ratings_keep_cue_tracks_distinct_and_exclude_unmounted_files(){
        let mut h=Shell::new();
        let track=crate::shell::Track::from_path("/whole.ape");
        let mut next=track.clone();next.start_ms=2000;
        h.collection.toggle_rating(key(&track),3);
        h.collection.toggle_rating(key(&next),5);
        h.collection.toggle_rating(("/offline.ape".into(),0),1);
        h.tracks=Arc::new(vec![track,next]);
        h.collection.lists.push(List{name:"夜".into(),entries:Vec::new()});
        let mut a=Lists::default();a.root(&h);
        let tap=|a:&mut Lists,h:&mut Shell,n:usize|{
            let y=TOP+a.offset(n)-a.scroll+20;
            a.down(110,y,100);a.up(h,110,y,130)
        };
        tap(&mut a,&mut h,4);
        assert!(a.view==View::Scores);
        assert_eq!(a.score_counts,[2,0,0,1,0,1]);
        assert_eq!(a.rows,vec![Some(0),Some(5),Some(3)]);
        tap(&mut a,&mut h,0);
        assert_eq!(a.rows,vec![Some(1),Some(0)]);
        a.back(&h);tap(&mut a,&mut h,1);
        assert_eq!(a.rows,vec![Some(1)]);
        h.collection.toggle_rating(key(&h.tracks[1]),5);
        a.refresh(&h);assert!(a.rows.is_empty());
        a.back(&h);assert_eq!(a.rows,vec![Some(0),Some(3)]);
        a.back(&h);a.scroll=a.max(&h);tap(&mut a,&mut h,FIRST_CUSTOM);
        assert!(a.view==View::Songs(0));
    }
    #[test]
    fn root_labels_are_not_rows_and_drag_has_momentum(){
        let mut h=Shell::new();
        for _ in 0..12{h.collection.lists.push(List{name:"A".into(),entries:Vec::new()})}
        let mut a=Lists::default();a.root(&h);
        assert_eq!(a.index(&h,TOP+ROW+16),None);
        assert_eq!(a.index(&h,TOP+ROW+55),Some(1));
        assert_eq!(a.index(&h,TOP+ROW*4+110),Some(4));
        a.down(110,510,0);a.mv(&h,410);assert_eq!(a.scroll,100);
        h.gvy=-21;a.up(&mut h,110,410,80);a.tick(205);
        assert!(a.scroll>100);a.down(110,300,210);a.up(&mut h,110,300,260);
        assert!(a.at_root()&&!a.moving());
    }
    #[test]
    fn create_pick_reorder_rename_remove_and_confirm_delete() {
        let mut h = Shell::new();
        h.lock = 0;
        h.tracks = std::sync::Arc::new(vec![
            crate::shell::Track::from_path("/a.flac"),
            crate::shell::Track::from_path("/b.flac"),
        ]);
        let mut ui = Lists::default();
        ui.root(&h);
        let tap = |a: &mut Lists, h: &mut Shell, x, y| {
            a.down(x, y, 0);
            a.up(h, x, y, 30)
        };
        tap(&mut ui, &mut h, 220, 230);
        assert!(ui.input(&mut h, Some("夜航".into())));
        tap(&mut ui, &mut h, 333, 150);
        tap(&mut ui, &mut h, 160, 211);
        tap(&mut ui, &mut h, 160, 290);
        assert_eq!(h.collection.lists[0].entries.len(), 2);
        tap(&mut ui, &mut h, 412, 78);
        tap(&mut ui, &mut h, 412, 78);
        tap(&mut ui, &mut h, 366, 368);
        assert_eq!(h.collection.lists[0].entries[0].0, "/b.flac");
        tap(&mut ui, &mut h, 105, 219);
        assert!(ui.input(&mut h, Some("傍晚".into())));
        assert_eq!(h.collection.lists[0].name, "傍晚");
        tap(&mut ui, &mut h, 420, 78);
        tap(&mut ui, &mut h, 419, 370);
        assert_eq!(h.collection.lists[0].entries.len(), 1);
        tap(&mut ui, &mut h, 135, 295);
        tap(&mut ui, &mut h, 160, 295);
        assert_eq!(h.collection.lists.len(), 1);
        tap(&mut ui, &mut h, 135, 295);
        tap(&mut ui, &mut h, 140, 210);
        assert!(h.collection.lists.is_empty());
        assert_eq!(h.tracks.len(), 2);
    }
}
