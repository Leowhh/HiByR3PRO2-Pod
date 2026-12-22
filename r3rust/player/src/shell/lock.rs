use super::*;

// Draw the same local media as the launcher. Transport taps do not unlock.
impl Shell {
    pub fn start_saver(&mut self,now:u64){
        if self.lock==0 && self.power.is_none() && !self.input.active() {
            self.saver_since=Some(now);
        }
    }
    pub(super) fn draw_saver(&mut self,c:&mut Canvas,f:&mut Text,elapsed:u64){
        c.fill(0);
        let style=self.prefs.get("saver");
        if style==3 && !self.prefs.photos.is_empty() && self.device.card_ok {
            if let Some(root)=self.library_root.as_deref(){
                let i=(elapsed/10000) as usize % self.prefs.photos.len();
                self.slideshow.load(root,i,&self.prefs.photos[i]);
                if let Some(px)=self.slideshow.pixels.as_ref() {
                    c.blit(px,W as usize);
                    return
                }
            }
        }
        if style==3 && !self.tracks.is_empty(){
            let i=(elapsed/10000)as usize%self.tracks.len();
            self.draw_track_thumbnail(c,i,20,140,440);
            let title=f.ellipsize(&self.tracks[i].title,29.,420);
            f.draw_center(c,0,W,645,&title,29.,crate::canvas::WHITE,235);
            return;
        }
        let loaded=style==2&&self.playback.is_loaded();
        let y=if loaded{136}else{355};
        let size=if self.clock_label().len()>5{72.}else{102.};
        f.draw_center(c,0,W,y,&self.clock_label(),size,crate::canvas::WHITE,255);
        f.draw_center(c,0,W,y+52,&self.device.date_line,27.,crate::canvas::WHITE,184);
        if loaded{
            self.ensure_art_for_playback();
            if let Some(a)=self.art(){c.blit_scaled_rrect(&a.big,ART_B as usize,ART_B as usize,72,242,336,336,23,255);}
            let title=f.ellipsize(self.playback.title(),34.,420);
            f.draw_center(c,0,W,640,&title,34.,crate::canvas::WHITE,242);
        }
    }
    pub(crate) fn draw_lock(&mut self, c: &mut Canvas, f: &mut Text, dy: i32) {
        use apps::icons::symbol;
        let paper=match self.prefs.get("lockPaper"){0=>self.prefs.get("paper"),n=>n};
        apps::icons::wallpaper(c,self,paper,0,dy,W,H,0);
        self.indicators(c, f, dy, true);
        let loaded = self.playback.is_loaded()&&self.prefs.get("card")==1;
        let y = dy + if loaded { 0 } else { 140 };
        let s = &self.clock_label();
        let sz = if s.len() > 5 { 68. } else { 99. };
        let left = 240 - f.width(s, sz) / 2;
        apps::home::bold(f, c, left, y + 126, s, sz, crate::canvas::WHITE);
        f.draw_center(c, 0, W, y + 162, &self.device.date_line, 27., crate::canvas::WHITE, 240);
        if loaded {
            self.ensure_art_for_playback();
            if let Some(a) = self.art() {
                c.blit_scaled_rrect(
                    &a.big,
                    ART_B as usize,
                    ART_B as usize,
                    135,
                    y + 189,
                    211,
                    211,
                    21,
                    255,
                );
            }
            let title = f.ellipsize(self.playback.title(), 38., 422);
            let left = 240 - f.width(&title, 38.) / 2;
            apps::home::bold(f, c, left, y + 446, &title, 38., crate::canvas::WHITE);
            let sub = f.ellipsize(self.playback.subtitle(), 27., 424);
            f.draw_center(c, 0, W, y + 476, &sub, 27., crate::canvas::WHITE, 220);
            c.rrect_alpha(40, y + 499, 400, 6, 3, crate::canvas::WHITE, 90);
            let fill = 400 * self.playback.progress_1024().clamp(0, 1024) / 1024;
            if fill > 0 {
                c.rrect(40, y + 499, fill, 6, 3, crate::canvas::WHITE);
            }
            let rate = self.playback.rate.max(1);
            f.draw(
                c,
                40,
                y + 533,
                &fmt_time(self.playback.pos / rate),
                23.,
                crate::canvas::WHITE,
                230,
            );
            f.draw_right(
                c,
                440,
                y + 533,
                &format!(
                    "-{}",
                    fmt_time(self.playback.total.saturating_sub(self.playback.pos) / rate)
                ),
                23.,
                crate::canvas::WHITE,
                220,
            );
            if let Some(i) = self.playback.track_index() {
                let (pos, n) = if self.queue.is_empty() {
                    (i, self.tracks.len())
                } else {
                    (self.queue_pos(i), self.queue.len())
                };
                if pos < n {
                    f.draw_center(
                        c,
                        0,
                        W,
                        y + 533,
                        &format!("{} / {}", pos + 1, n),
                        23.,
                        crate::canvas::WHITE,
                        230,
                    );
                }
            }
            for (label, x) in [
                ("prev", 110),
                (
                    if self.playback.playing {
                        "pause"
                    } else {
                        "play"
                    },
                    240,
                ),
                ("next", 370),
            ] {
                symbol(c, label, x, y + 577, crate::canvas::WHITE)
            }
        }
        c.rrect_alpha((W-PILL_W)/2,dy+HOME_PILL_Y-3,PILL_W,PILL_H,2,crate::canvas::WHITE,210);
        c.line(231, dy + 651, 240, dy + 642, 2, crate::canvas::WHITE);
        c.line(240, dy + 642, 249, dy + 651, 2, crate::canvas::WHITE);
        f.draw_center(c, 0, W, dy + 686, "上滑解锁", 26., crate::canvas::WHITE, 240);
    }
}
