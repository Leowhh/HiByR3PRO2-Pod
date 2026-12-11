// Lock screen: big clock, today's date, the current track and a swipe-up
// hint. Drawn on top of whatever screen is underneath; `dy` slides it up as
// the user drags.
//
// Included into `shell.rs` with `include!`.

impl Shell {
    pub(crate) fn draw_lock(&mut self, c: &mut Canvas, font: &mut Text, dy: i32) {
        let t = self.th;
        let top = if t.dark {
            shade(t.bg, 236)
        } else {
            mix(t.bg, rgb(255, 255, 255), 90)
        };
        c.rect(0, dy, W, H, t.bg);
        c.gradient_v(0, dy, W, H, top, t.bg);
        // battery, like the status bar but without the clock
        let pct = format!("{}%", self.device.battery);
        font.draw_right(c, W - MARGIN, dy + 34, &pct, 20.0, t.text2, 225);
        let bw = 34;
        let bx = W - MARGIN;
        let _ = bw;
        let _ = bx;
        // big clock
        font.draw_center(c, 0, W, dy + 312, &self.device.time, 134.0, t.text, 255);
        font.draw_center(
            c,
            0,
            W,
            dy + 360,
            &self.device.date_line,
            26.0,
            t.text2,
            225,
        );
        // now playing（媒体信息来自播放服务）
        if self.playback.is_loaded() {
            self.ensure_art_for_playback();
            let r = Rect {
                x: MARGIN + 16,
                y: dy + 424,
                w: W - 2 * (MARGIN + 16),
                h: 92,
            };
            c.rrect(r.x, r.y, r.w, r.h, 28, t.surf);
            c.rrect_outline(r.x, r.y, r.w, r.h, 28, t.rim, 14);
            if let Some(a) = &self.art {
                c.blit_scaled_rrect(
                    &a.big,
                    ART_B as usize,
                    ART_B as usize,
                    r.x + 12,
                    r.y + 12,
                    68,
                    68,
                    18,
                    255,
                );
            }
            let title = font.ellipsize(self.playback.title(), 26.0, r.w - 130);
            font.draw(c, r.x + 96, r.y + 42, &title, 26.0, t.text, 255);
            let sub = font.ellipsize(self.playback.subtitle(), 20.0, r.w - 130);
            font.draw(c, r.x + 96, r.y + 70, &sub, 20.0, t.text2, 220);
            // small transport dot
            let cx = r.x + r.w - 44;
            let cy = r.y + r.h / 2;
            c.circle(cx, cy, 22, if self.playback.playing { t.accent } else { t.surf3 });
            if self.playback.playing {
                c.rrect(cx - 7, cy - 9, 5, 18, 2, t.on_accent);
                c.rrect(cx + 2, cy - 9, 5, 18, 2, t.on_accent);
            } else {
                c.triangle(cx - 4, cy - 10, cx - 4, cy + 10, cx + 9, cy, t.on_accent);
            }
        }
        // swipe-up affordance
        let hy = dy + 566;
        c.line(W / 2 - 14, hy + 14, W / 2, hy, 4, t.text3);
        c.line(W / 2, hy, W / 2 + 14, hy + 14, 4, t.text3);
        font.draw_center(c, 0, W, dy + 620, "向上滑动解锁", 22.0, t.text3, 210);
    }
}
