// Screen drawing for the shell, split by app. Every size here is chosen for
// the real panel: 480x720 at ~300 ppi behaves like a phone screen, so body
// text is ~26-32 px and controls are >= 80 px tall.
//
// Included into `shell.rs` with `include!`, so these files share that
// module's imports and privacy.

impl Shell {
    // ---- quick sheet -----------------------------------------------------

    pub(crate) fn draw_sheet_overlay(&mut self, c: &mut Canvas, font: &mut Text) {
        let p = self.sheet_p;
        if p <= 0 {
            return;
        }
        let t = self.th;
        c.dim_rect(0, 0, W, H, (p * 120 / 1024) as u32);
        let sr = self.sheet_rect();
        let panel = if t.dark { rgb(24, 28, 38) } else { rgb(250, 250, 252) };
        c.rrect(sr.x, sr.y, sr.w, sr.h, 44, panel);
        c.rrect_outline(sr.x, sr.y, sr.w, sr.h, 44, t.rim, 14);
        // the top edge runs off the top of the screen: square it off
        c.rect(sr.x - 2, sr.y - 2, sr.w + 4, 46, panel);
        c.rrect(W / 2 - 24, sr.y + 16, 48, 5, 2, blend565(panel, t.rim, 70));
        // now-playing row（媒体信息来自播放服务，不反查曲库）
        if self.playback.is_loaded() {
            self.ensure_art_for_playback();
            if let Some(a) = &self.art {
                c.blit_scaled_rrect(
                    &a.big,
                    ART_B as usize,
                    ART_B as usize,
                    28,
                    sr.y + 36,
                    72,
                    72,
                    20,
                    255,
                );
            }
            let title = font.ellipsize(self.playback.title(), 28.0, W - 230);
            font.draw(c, 120, sr.y + 66, &title, 28.0, t.text, 255);
            let sub = font.ellipsize(self.playback.subtitle(), 20.0, W - 230);
            font.draw(c, 120, sr.y + 94, &sub, 20.0, t.text3, 235);
            let pr = Rect {
                x: W - 100,
                y: sr.y + 44,
                w: 56,
                h: 56,
            };
            c.circle(pr.x + 28, pr.y + 28, 28, t.surf2);
            if self.playback.playing {
                c.rrect(pr.x + 19, pr.y + 16, 7, 24, 3, t.text);
                c.rrect(pr.x + 32, pr.y + 16, 7, 24, 3, t.text);
            } else {
                c.triangle(
                    pr.x + 21,
                    pr.y + 14,
                    pr.x + 21,
                    pr.y + 42,
                    pr.x + 40,
                    pr.y + 28,
                    t.text,
                );
            }
        }
        // sliders
        let bright = Rect {
            x: 28,
            y: sr.y + 150,
            w: 424,
            h: 56,
        };
        draw_sheet_slider(c, font, t, bright, Icon::Sun, self.brightness);
        let vol = Rect {
            x: 28,
            y: sr.y + 226,
            w: 424,
            h: 56,
        };
        draw_sheet_slider(c, font, t, vol, Icon::Speaker, self.vol);
        // chips
        let w = Rect {
            x: 28,
            y: sr.y + 330,
            w: 204,
            h: 96,
        };
        let b = Rect {
            x: 252,
            y: sr.y + 330,
            w: 204,
            h: 96,
        };
        draw_chip(c, font, t, w, Icon::Wifi, "Wi-Fi", self.device.wifi_up);
        draw_chip(c, font, t, b, Icon::Bluetooth, "蓝牙", self.device.bt_up);
        let line = format!(
            "电量 {}% · {}",
            self.device.battery,
            if self.device.charging { "充电中" } else { "使用中" }
        );
        font.draw_center(c, 0, W, sr.y + 468, &line, 20.0, t.text3, 230);
    }

}
