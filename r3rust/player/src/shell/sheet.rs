use super::*;

impl Shell {
    fn quick_rect(i: usize, y: i32) -> Rect {
        if i < 2 {
            Rect {
                x: 24 + i as i32 * 224,
                y: y + 430,
                w: 210,
                h: 75,
            }
        } else {
            Rect {
                x: 24 + (i - 2) as i32 * 148,
                y: y + 518,
                w: 136,
                h: 77,
            }
        }
    }
    pub(super) fn sheet_hit(&mut self, x: i32, y: i32, _now: u64, _down: bool) -> bool {
        let top = self.sheet_rect().y;
        let mut chip = |i, rect: Rect| {
            if !rect.contains(x, y) {
                return false;
            }
            self.drag = Drag::Chip {
                rect,
                id: IconId::Quick(i),
            };
            true
        };
        if chip(
            5,
            Rect {
                x: 382,
                y: top + 12,
                w: 96,
                h: 90,
            },
        ) || chip(
            6,
            Rect {
                x: 227,
                y: top + 14,
                w: 155,
                h: 86,
            },
        ) {
            return true;
        }
        for (id, start, w) in [(7, 24, 287), (8, 311, 72), (9, 383, 73)] {
            if chip(
                id,
                Rect {
                    x: start,
                    y: top + 103,
                    w,
                    h: 100,
                },
            ) {
                return true;
            }
        }
        if self.prefs.wheel {
            if chip(
                10,
                Rect {
                    x: 31,
                    y: top + 210,
                    w: 418,
                    h: 403,
                },
            ) {
                self.prefs.wheel_angle = Self::wheel_angle(x, y - top);
                self.prefs.wheel_delta = 0;
                return true;
            }
            return false;
        }
        for i in 0..5 {
            if chip(i, Self::quick_rect(i, top)) {
                return true;
            }
        }
        for (vol, cy) in [(true, seek_pages::VOLUME_Y), (false, seek_pages::BRIGHTNESS_Y)] {
            if (y - top - cy).abs() < 43 {
                if vol && self.device.line {return false;}
                let r = Rect {
                    x: 30,
                    y: top + cy - 36,
                    w: 420,
                    h: 72,
                };
                // Decide vertical dismissal vs horizontal adjustment before
                // touching hardware. A tap commits on release.
                self.drag = Drag::Slide { vol, rect: r, active:false };
                return true;
            }
        }
        false
    }
    pub(super) fn wheel_angle(x: i32, y: i32) -> Option<i32> {
        let (dx, dy) = (x - 240, y - 408);
        if !(75 * 75..=205 * 205).contains(&(dx * dx + dy * dy)) {
            return None;
        }
        let d = dx.abs() + dy.abs();
        let t = dy.abs() * 90 / d;
        Some(match (dx >= 0, dy >= 0) {
            (true, true) => t,
            (false, true) => 180 - t,
            (false, false) => 180 + t,
            (true, false) => 360 - t,
        })
    }
    pub(super) fn wheel_move(&mut self, x: i32, y: i32) {
        if self.device.line {self.prefs.wheel_delta=0;self.prefs.wheel_angle=None;return;}
        let a = Self::wheel_angle(x, y - self.sheet_rect().y);
        if let (Some(old), Some(new)) = (self.prefs.wheel_angle, a) {
            let step = [16, 25, 10][self.prefs.get("sense").clamp(0, 2) as usize];
            self.prefs.wheel_delta += (new - old + 540) % 360 - 180;
            let n = self.prefs.wheel_delta / step;
            if n != 0 {
                self.set_vol(self.vol + n);
                self.prefs.wheel_delta %= step
            }
        }
        self.prefs.wheel_angle = a
    }
    pub(super) fn quick_fire(&mut self, i: usize, x: i32, y: i32, now: u64) {
        let held = now.saturating_sub(self.t_down) >= 460;
        match i {
            5 => self.jump(Route::Settings, if held { 20 } else { 0 }, now),
            6 => {
                self.prefs.wheel = !self.prefs.wheel;
                self.save_prefs();
            }
            7 => {
                self.sheet_p = 0;
                self.sheet_anim = None;
                if self.route != Route::NowPlaying {
                    self.open_player(now)
                }
            }
            8 => self.toggle_play(),
            9 => self.next_track(),
            10 => {
                if (x - self.tx0).abs() + (y - self.ty0).abs() > 24 {
                    return;
                }
                let dy = y - self.sheet_rect().y - 408;
                let dx = x - 240;
                if dx * dx + dy * dy < 75 * 75 {
                    self.quick_fire(7, x, y, now)
                } else if dy.abs() > dx.abs() {
                    if dy < 0 {
                        self.prefs.wheel = false;
                        self.save_prefs();
                    } else {
                        self.toggle_play()
                    }
                } else if dx < 0 {
                    self.prev_track()
                } else {
                    self.next_track()
                }
            }
            _ => {
                let q = self.prefs.quick[i];
                if held {
                    let page = [22, 21, 23, 7, 24, 25, 0, 0, 26, 0, 0, 27, 28, 29, 30, 31, 25][q];
                    if page != 0 {
                        self.jump(Route::Settings, page, now);
                        return;
                    }
                }
                match q {
                    0 => self.push_action(Action::Bt(!self.device.bt_up)),
                    1 => self.push_action(Action::Wifi(!self.device.wifi_up)),
                    2 | 8 => {
                        let k = if q == 2 { "tone" } else { "field" };
                        self.prefs.set(k, (self.prefs.get(k) == 0) as i32);
                        self.save_prefs()
                    }
                    3 => self.set_eq(!self.eq_on, self.eq_gains, self.eq_preamp),
                    4 => {
                        let minutes=if self.prefs.sleeping(){0}else{30};
                        self.prefs.arm_sleep(now,minutes,false,false);
                    }
                    5 => self.set_mode((self.mode() + 1) % 4),
                    6 => {
                        self.sheet_p = 0;
                        self.sheet_anim = None;
                        if self.route != Route::NowPlaying {
                            self.open_player(now)
                        }
                        self.with_app(Route::NowPlaying, |a, h| a.shortcut(h, 15, now));
                    }
                    7 => self.lock_now(now),
                    9 => self.jump(Route::Library, 16, now),
                    10 => self.push_action(Action::Theme(!self.th.dark)),
                    11 => self.jump(Route::Settings, 27, now),
                    12 => self.jump(Route::Settings, 28, now),
                    13|16=>{
                        let k=if q==13 {"led"} else {"fade"};
                        self.prefs.set(k,i32::from(self.prefs.get(k)==0));
                        self.lamp_clear();
                        self.save_prefs()
                    }
                    14=>self.jump(Route::Settings,30,now),
                    15=>self.jump(Route::Settings,31,now),
                    _ => {}
                }
            }
        }
    }
    pub(super) fn draw_slider_value(&self, c: &mut Canvas, f: &mut Text, y: i32, n: i32) {
        f.draw_right(c, 447, y - 38, &n.to_string(), 23., self.th.text2, 255);
        let v = n.clamp(0, 100) * 420 / 100;
        c.rrect(30, y - 5, 420, 10, 5, self.th.surf3);
        if v > 0 {
            c.rect(30, y - 5, v, 10, self.accent());
        }
        c.circle_aa(30 + v, y, 16, crate::canvas::WHITE)
    }

    pub(super) fn panel_color(&self) -> Pixel {
        if self.th.dark { rgb(31,32,38) } else { rgb(233,234,241) }
    }

    pub(super) fn sheet_shade(&self) -> u32 {
        (self.sheet_p * 105 / 1024).clamp(0,135) as u32
    }

    // Full-screen framebuffer reads are slow on X1600. The dim and the
    // nearly opaque glass are channel-separable. Tabulate the *two* rounded
    // blends, preserving every RGB888 bit and the original rounded corners.
    pub(super) fn paint_sheet_base(&self, c: &mut Canvas, buf: &[Pixel], hide_chrome: bool) {
        let panel = self.panel_color();
        let k = 255 - self.sheet_shade();
        let top = self.sheet_rect().y - 39;
        let end = top + SHEET_H + 39;
        let lut: [Pixel;256] = std::array::from_fn(|v| {
            blend_pixel(shade(v as u32 * 0x010101,k),panel,240)
        });
        let row = |y: i32| &buf[(y*W) as usize..((y+1)*W) as usize];
        let mut patched = [0; W as usize];
        for y in 0..H {
            let mut src = row(y);
            if hide_chrome && y < STATUS_H-4 {
                src = row(STATUS_H-4);
            } else if hide_chrome && (HOME_PILL_Y-3..HOME_PILL_Y-3+PILL_H).contains(&y) {
                let x = ((W-PILL_W)/2) as usize;
                let r = x..x+PILL_W as usize;
                patched.copy_from_slice(src);
                patched[r.clone()].copy_from_slice(&row(HOME_PILL_Y-4)[r]);
                src = &patched;
            }
            let off = y as usize * c.stride;
            let dst = &mut c.buf[off..off+W as usize];
            if y < top || y >= end {
                for (d,&pixel) in dst.iter_mut().zip(src) { *d = shade(pixel,k); }
                continue;
            }
            let rim = if y < top+32 || y >= end-32 { 32 } else { 0 };
            let right = W as usize-rim;
            for (d,&pixel) in dst[rim..right].iter_mut().zip(&src[rim..right]) {
                *d = (lut[((pixel>>16)&255) as usize]&0xff0000)
                    | (lut[((pixel>>8)&255) as usize]&0xff00)
                    | (lut[(pixel&255) as usize]&255);
            }
            for i in 0..rim {
                dst[i] = shade(src[i],k);
                dst[i+right] = shade(src[i+right],k);
            }
        }
        for y in [top,end-32] {
            if y+32 <= 0 || y >= H { continue; }
            for x in [0,W-32] {
                c.set_clip(x,y,32,32);
                c.rrect_alpha(0,top,W,end-top,32,panel,240);
            }
        }
        c.clear_clip();
    }

    pub(super) fn draw_sheet_overlay(&mut self, c: &mut Canvas, f: &mut Text,
        mut strip: Option<(i32, &mut Vec<Pixel>)>, base_painted: bool) {
        use apps::{home::bold, icons::symbol};
        let t = self.th;
        let top = self.sheet_rect().y;
        let panel = self.panel_color();
        if !base_painted {
            c.dim_rect(0,0,W,H,self.sheet_shade());
            c.rrect_alpha(0, top - 39, W, 697, 32, panel, 240);
        }
        c.rrect_outline(0, top - 39, W, 697, 32, t.text, 35);
        let chip = blend_pixel(panel, t.text, 22);
        let accent = self.accent();
        bold(f, c, 30, top + 67, "控制中心", 30., t.text);
        c.rrect(232, top + 27, 157, 56, 28, chip);
        symbol(c, "wheel", 258, top + 55, t.text);
        f.draw(
            c,
            280,
            top + 63,
            if self.prefs.wheel {
                "退出转轮"
            } else {
                "iPod 模式"
            },
            22.,
            t.text,
            255,
        );
        symbol(c, "settings", 424, top + 55, t.text);
        c.rrect(24, top + 105, 432, 98, 24, chip);
        if self.playback.is_loaded() {
            self.ensure_art_for_playback();
            if let Some(a) = &self.art {
                c.blit_scaled_rrect(
                    &a.big,
                    ART_B as usize,
                    ART_B as usize,
                    37,
                    top + 118,
                    72,
                    72,
                    16,
                    255,
                )
            }
            let s = f.ellipsize(self.playback.title(), 25., 189);
            bold(f, c, 122, top + 149, &s, 25., t.text);
            let s = f.ellipsize(self.playback.subtitle(), 20., 187);
            f.draw(c, 122, top + 179, &s, 20., t.text2, 255);
        } else {
            f.draw(c, 49, top + 164, "未在播放", 27., t.text2, 255);
        }
        symbol(
            c,
            if self.playback.playing {
                "pause"
            } else {
                "play"
            },
            348,
            top + 154,
            t.text,
        );
        symbol(c, "next", 416, top + 154, t.text);
        if self.prefs.wheel {
            let y = top + 408;
            c.circle_aa(240, y, 191, chip);
            c.circle_aa(240, y, 74, panel);
            f.draw_center(c, 130, 350, y - 134, "MENU", 26., t.text, 255);
            symbol(c, "prev", 92, y, t.text);
            symbol(c, "next", 388, y, t.text);
            symbol(
                c,
                if self.playback.playing {
                    "pause"
                } else {
                    "play"
                },
                240,
                y + 147,
                t.text,
            );
            f.draw_center(c, 165, 315, y - 7, if self.device.line {"线路输出"} else {"音量"}, 21., t.text2, 255);
            f.draw_center(c, 166, 314, y + 36, &if self.device.line {"LO".into()} else {self.vol.to_string()}, 37., t.text, 255);
        } else {
            for (cy, label, ic, n) in [
                (seek_pages::VOLUME_Y, "音量", "speaker", self.vol),
                (seek_pages::BRIGHTNESS_Y, "亮度", "sun", self.brightness),
            ] {
                let y = top + cy;
                if cy==seek_pages::VOLUME_Y && self.device.line {
                    c.rrect(21,y-66,438,83,21,t.surf2);
                    f.draw(c,42,y-15,"线路输出 · LO",26.,t.text,255);
                    f.draw_right(c,433,y-15,"固定电平",24.,t.text2,255);
                    continue;
                }
                symbol(c, ic, 44, y - 46, t.text);
                f.draw(c, 71, y - 38, label, 24., t.text, 255);
                if let Some((_, dst)) = strip.as_mut().filter(|(center, _)| *center == cy) {
                    seek_pages::save_slider_strip(c, cy, dst);
                }
                self.draw_slider_value(c, f, y, n);
            }
            for (i, &n) in self.prefs.quick.iter().enumerate() {
                let r = Self::quick_rect(i, top);
                let (mut label, ic) = preferences::QUICK[n];
                let on = match n {
                    0 => self.device.bt_up,
                    1 => self.device.wifi_up,
                    2 => self.prefs.get("tone") == 1,
                    3 => self.eq_on,
                    4 => {
                        if self.prefs.sleeping() {
                            label = "定时中";
                            true
                        } else {
                            false
                        }
                    }
                    5 => {
                        label = ["顺序", "单曲", "随机", "循环"][self.mode() as usize];
                        true
                    }
                    6 => self.liked(),
                    8 => self.prefs.get("field") == 1,
                    10 => self.th.dark,
                    13 => self.prefs.get("led")==1,
                    14 => {label=if self.prefs.get("gain")==1{"高增益"}else{"低增益"}; self.prefs.get("gain")==1},
                    15 => self.device.line,
                    16 => self.prefs.get("fade")==1,
                    _ => false,
                };
                c.rrect(
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    22,
                    if on {
                        if n < 2 {
                            rgb(22, 128, 240)
                        } else {
                            accent
                        }
                    } else {
                        chip
                    },
                );
                let ink = if on { crate::canvas::WHITE } else { t.text };
                let x = r.x + (r.w - f.width(label, 22.) - 36) / 2;
                symbol(c, ic, x + 14, r.y + 38, ink);
                f.draw(c, x + 35, r.y + 46, label, 22., ink, 255);
            }
        }
        c.rrect(202, top + 631, 76, 6, 3, t.text2);
    }
}
