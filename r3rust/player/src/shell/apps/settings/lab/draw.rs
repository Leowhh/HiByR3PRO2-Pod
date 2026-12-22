use crate::canvas::Pixel;
use super::*;
pub(super) struct Ink<'a, 'b> {
    switches: &'a mut switches::Switches,
    pub c: &'a mut Canvas<'b>,
    pub f: &'a mut Text,
    pub bg: Pixel,
    pub card: Pixel,
    pub fg: Pixel,
    pub dim: Pixel,
    pub button: Pixel,
    pub edge: Pixel,
    pub hot: Pixel,
}
// Fractional coverage at both edges of a connected 2px stroke. Avoids
// small sawteeth from rounding the dB response to a row at each sample.
fn stroke(c: &mut Canvas, x: i32, y: i32, xx: i32, yy: i32, ink: Pixel) {
    let swap = (yy - y).abs() > (xx - x).abs();
    let (a, b, t, u) = if swap { (y, yy, x, xx) } else { (x, xx, y, yy) };
    let d = (b - a).abs().max(1);
    let mut v = t;
    let step = ((u - t) as i64 * 256 / d as i64) as i32;
    for i in 0..(d + 255) / 256 {
        let p = ((a + 128) >> 8) + i * (b - a).signum();
        let q = v >> 8;
        let rem = (v & 255) as u32;
        for (r, alpha) in [(q - 1, 255 - rem), (q, 255), (q + 1, rem)] {
            if swap {
                c.blend(r, p, ink, alpha)
            } else {
                c.blend(p, r, ink, alpha)
            }
        }
        v += step;
    }
}
impl Ink<'_, '_> {
    pub fn label(&mut self, x: i32, y: i32, s: &str, size: i32, col: Pixel) {
        self.f
            .draw(self.c, x, y + size * 28 / 100, s, size as f32, col, 255)
    }
    pub fn center(&mut self, x: i32, y: i32, s: &str, size: i32, col: Pixel) {
        let w = self.f.width(s, size as f32);
        self.label(x - w / 2, y, s, size, col)
    }
    pub fn right(&mut self, x: i32, y: i32, s: &str, size: i32, col: Pixel) {
        let w = self.f.width(s, size as f32);
        self.label(x - w, y, s, size, col)
    }
    pub fn heavy(&mut self, x: i32, y: i32, s: &str, size: i32, col: Pixel) {
        bold(self.f, self.c, x, y + size * 28 / 100, s, size as f32, col)
    }
    pub fn title(&mut self, x: i32, y: i32, s: &str, size: i32, col: Pixel) {
        let w = self.f.width(s, size as f32);
        self.heavy(x - w / 2, y, s, size, col)
    }
    pub fn pill(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, col: Pixel) {
        self.c.rrect(x, y, w, h, r, col)
    }
    pub fn switch(&mut self, key: S, x: i32, y: i32, on: bool) {
        self.switches.small(self.c, key, x, y, on, self.button, self.hot);
    }
    pub fn down(&mut self, x: i32, y: i32, col: Pixel) {
        self.c.line(x - 6, y - 3, x, y + 3, 2, col);
        self.c.line(x, y + 3, x + 6, y - 3, 2, col)
    }
    pub fn tabs(&mut self, x: i32, y: i32, w: i32, h: i32, labels: &[&str], selected: usize) {
        self.pill(x, y, w, h, 18, self.card);
        let span = (w - 8) / labels.len() as i32;
        for (i, l) in labels.iter().enumerate() {
            let t = x + 4 + i as i32 * span;
            if i == selected {
                self.pill(t, y + 4, span, h - 8, 14, self.button);
                self.title(t + span / 2, y + h / 2, l, 27, self.fg)
            } else {
                self.center(t + span / 2, y + h / 2, l, 27, self.dim)
            }
        }
    }
    pub fn transport(&mut self, x: i32, y: i32, playing: bool) {
        // Smaller than the transport bar, to preserve the header hit targets.
        if playing {
            for i in [-7, 2] {
                self.pill(x + i, y - 11, 6, 22, 2, self.fg)
            }
        } else {
            for j in -10i32..=10 {
                self.c
                    .rect(x - 7, y + j, 2 + ((10 - j.abs()) * 17) / 10, 1, self.fg)
            }
        }
    }
    fn chart(&mut self, l: &Lab, h: &Shell, x: i32, cy: i32, w: i32, span: i32, range: i32) {
        l.update(h);
        let curve = l.curve.borrow();
        let param = l.mode == Param;
        let shade = l.mode == Voice && (l.before || !l.enabled);
        if !param {
            for i in 1..7 {
                for j in (cy - span..cy + span).step_by(7) {
                    self.c.rect(x + w * i / 7, j, 1, 3, self.edge)
                }
            }
        }
        self.c.rect(x, cy, w, 1, self.edge);
        if param {
            // Shade down to the lower bound before stroking, never paint over
            // the lower edge of the response or the second channel.
            // Anchor ordered rounding to the screen to keep the gradient
            // stable as the curve moves.
            let base = blend_pixel(self.bg, self.card, 160);
            let ramp: Vec<[Pixel; 4]> = (0..span * 2)
                .map(|j| {
                    let a = (span * 2 - j) * 96 / (2 * span);
                    std::array::from_fn(|i| {
                        let bias = [0, 128, 192, 64][i];
                        let ch = |shift: u32| {
                            let l = ((base >> shift) & 255) as i32;
                            let r = ((self.hot >> shift) & 255) as i32;
                            ((l * (256 - a) + r * a + bias) >> 8) as u32
                        };
                        rgb(ch(16), ch(8), ch(0))
                    })
                })
                .collect();
            for xx in 0..w {
                let n = xx as usize * (POINTS - 1);
                let (a, b) = (n / w as usize, n % w as usize);
                let v = (curve.db[a][0] * (w - b as i32) + curve.db[a + 1][0] * b as i32) / w;
                let y = span - (v * span / range).clamp(-span, span);
                for j in y..span * 2 {
                    if j % 48 != 0 {
                        self.c.put(
                            x + xx,
                            cy - span + j,
                            ramp[j as usize][((xx & 1) + 2 * (j & 1)) as usize],
                        )
                    }
                }
            }
        }
        for ch in 0..=usize::from(curve.split) {
            let color = if ch == 1 { rgb(62, 153, 255) } else { self.hot };
            let color = if shade {
                blend_pixel(self.card, color, 105)
            } else {
                color
            };
            let mut prev = (x * 256, cy * 256);
            for (j, v) in curve.db.iter().enumerate() {
                let xx = x * 256 + j as i32 * w * 256 / (POINTS as i32 - 1);
                let yy = cy * 256 - v[ch].clamp(-range, range) * span * 256 / range;
                if j > 0 {
                    stroke(self.c, prev.0, prev.1, xx, yy, color)
                }
                prev = (xx, yy)
            }
        }
        if shade {
            self.c.rect(x, cy, w, 2, self.fg)
        }
    }
}
impl Lab {
    pub(in super::super) fn draw(&self, h: &Shell, c: &mut Canvas, f: &mut Text, switches: &mut switches::Switches) {
        if self.popup != Popup::None { switches.release(); }
        let dark = h.th.dark;
        let graphic = matches!(self.mode, Ten | Five | Param);
        let bg = if dark {
            if graphic {
                rgb(17, 18, 20)
            } else {
                rgb(11, 11, 11)
            }
        } else {
            rgb(227, 229, 234)
        };
        let card = if dark {
            if graphic {
                rgb(33, 35, 39)
            } else {
                rgb(31, 30, 35)
            }
        } else {
            rgb(243, 243, 244)
        };
        let fg = if dark {
            rgb(239, 239, 238)
        } else {
            rgb(23, 23, 25)
        };
        let dim = if dark {
            rgb(160, 161, 166)
        } else {
            rgb(89, 90, 96)
        };
        let hot = if !dark && h.prefs.get("accent") == 0 {
            rgb(199, 59, 12)
        } else {
            h.accent()
        };
        let button = if dark {
            rgb(48, 49, 53)
        } else {
            rgb(217, 218, 221)
        };
        let edge = blend_pixel(card, fg, 23);
        c.fill(bg);
        let mut k = Ink {
            switches,
            c,
            f,
            bg,
            card,
            fg,
            dim,
            hot,
            button,
            edge,
        };
        symbol(k.c, "back", 36, 80, fg);
        if graphic {
            k.tabs(72, 49, 336, 64, &TABS, self.mode.tab());
        } else {
            k.title(
                240,
                81,
                match self.mode {
                    Voice => "听感调校",
                    Width => "声场",
                    _ => "声道平衡",
                },
                36,
                fg,
            );
        }
        if matches!(self.mode, Width | Balance) {
            k.transport(443, 80, h.playback.playing)
        } else {
            symbol(k.c, "more", 444, 80, fg)
        }
        match self.mode {
            Five => self.five_page(h, &mut k),
            Param => self.param_page(h, &mut k),
            Ten => self.ten_page(h, &mut k),
            Voice => self.voice_page(h, &mut k),
            Width => self.width_page(h, &mut k),
            Balance => self.balance_page(h, &mut k),
        }
        if self.popup != Popup::None {
            self.draw_panel(h, &mut k)
        }
    }
    fn five_page(&self, h: &Shell, k: &mut Ink) {
        k.label(24, 149, "启用五段均衡", 30, k.fg);
        k.switch("five", 424, 149, self.active(h) || self.editing);
        for (i, p) in eq::PRESETS.iter().enumerate() {
            let x = 24 + 147 * (i as i32 % 3);
            let y = 183 + 65 * (i as i32 / 3);
            let on = self.five == p.gains;
            k.pill(x, y, 138, 57, 12, if on { k.fg } else { k.card });
            k.center(x + 69, y + 28, p.name, 25, if on { k.bg } else { k.dim })
        }
        k.c.rect(33, 442, 414, 1, k.edge);
        for (i, g) in self.five.iter().enumerate() {
            let x = 67 + i as i32 * 86;
            let y = 440 - *g as i32 * 82 / 12;
            k.center(
                x,
                333,
                &signed(*g as i32),
                24,
                if *g == 0 { k.fg } else { k.hot },
            );
            k.pill(x - 4, 357, 8, 165, 4, k.button);
            if *g != 0 {
                k.c.rect(x - 4, 440.min(y), 8, (440 - y).abs(), k.hot)
            }
            k.pill(x - 16, y - 11, 32, 22, 6, k.fg);
            k.c.rect(x - 8, y, 16, 1, k.dim);
            k.center(x, 548, eq::BAND_LABEL[i], 23, k.dim);
        }
        k.c.rect(24, 567, 432, 1, k.edge);
        k.label(24, 600, "预放大", 28, k.fg);
        let pre = eq::preamp_db(self.pre, self.five);
        k.right(
            412,
            600,
            &format!("{}{} dB", if self.pre == 0 { "自动 " } else { "" }, pre),
            25,
            k.dim,
        );
        symbol(k.c, "right", 444, 600, k.dim);
        let out = if h.device.wireless.is_some() {
            "蓝牙"
        } else {
            h.device.jacks.label()
        };
        let label = if rate(h) > eq::GRAPHIC_MAX_HZ {
            "超过 192 kHz · 图示均衡暂停"
        } else {
            out
        };
        let width = k.f.width(label, 23.);
        k.center(240, 663, label, 23, k.dim);
        symbol(k.c, "phones", 218 - width / 2, 662, k.dim);
        k.down(261 + width / 2, 662, k.dim);
    }
    fn voice_page(&self, h: &Shell, k: &mut Ink) {
        for (x, w) in [(18, 69), (99, 265), (375, 87)] {
            k.pill(x, 115, w, 66, 21, k.card)
        }
        k.transport(52, 149, h.playback.playing);
        let name = k.f.ellipsize(&self.voice_name(h), 28., 194);
        let w = k.f.width(&name, 28.);
        k.center(218, 149, &name, 30, k.fg);
        k.down(238 + w / 2, 149, k.fg);
        k.switch("tone", 419, 149, self.enabled);
        k.pill(18, 192, 444, 99, 24, k.card);
        k.label(
            35,
            212,
            if self.before || !self.enabled {
                "调前"
            } else {
                "调后"
            },
            20,
            k.fg,
        );
        k.right(444, 212, "曲线 · ±6 dB", 21, k.dim);
        k.chart(self, h, 39, 255, 402, 28, 600);
        for (j, (label, _, _)) in GROUPS.iter().enumerate() {
            let x = 73 + j as i32 * 111;
            if j == self.group {
                k.title(x, 329, label, 27, k.fg);
                k.pill(x - 17, 354, 34, 5, 2, k.hot)
            } else {
                k.center(x, 329, label, 27, k.dim)
            }
        }
        k.pill(18, 369, 444, 252, 24, k.card);
        let (_, first, n) = GROUPS[self.group];
        for j in 0..n {
            let i = first + j;
            let y = 411 + j as i32 * 84;
            let (label, low, high) = AXES[i];
            let v = self.voice.axes[i];
            if j > 0 {
                k.c.rect(35, y - 42, 410, 1, k.edge)
            }
            k.label(36, y - 15, label, 28, k.fg);
            k.heavy(36, y + 15, &signed(v), 25, k.hot);
            k.right(182, y, low, 22, k.dim);
            k.label(408, y, high, 22, k.dim);
            let xx = 295 + v * 112 / 100;
            k.c.rect(192, y - 4, 206, 8, k.button);
            k.c.rect(295.min(xx), y - 4, (xx - 295).abs(), 8, k.hot);
            k.c.rect(294, y - 11, 2, 22, k.dim);
            k.c.circle_aa(xx, y, 16, k.fg)
        }
        if n < 3 {
            k.c.rect(35, 537, 410, 1, k.edge);
            k.center(
                240,
                579,
                if self.group == 1 {
                    "下潜管低频延伸，弹性管鼓点的分量。"
                } else {
                    "人声位置影响远近，泛音调整明亮度。"
                },
                23,
                k.dim,
            )
        }
        k.tabs(
            18,
            632,
            299,
            66,
            &["调前", "调后"],
            usize::from(self.enabled && !self.before),
        );
        let looping = h.prefs.audition.is_some();
        k.pill(328, 632, 134, 66, 21, if looping { k.hot } else { k.card });
        let ink = if looping { crate::canvas::WHITE } else { k.fg };
        symbol(k.c, "repeat", 361, 665, ink);
        k.center(411, 665, "8 秒", 26, ink);
    }
    fn ten_page(&self, h: &Shell, k: &mut Ink) {
        k.pill(18, 120, 444, 72, 24, k.card);
        k.transport(62, 156, h.playback.playing);
        symbol(k.c, "undo", 146, 156, k.fg);
        k.label(168, 156, "重置", 25, k.fg);
        let name = BANKS
            .iter()
            .find(|b| b.1 == self.ten)
            .map_or("自定义", |b| b.0);
        let w = k.f.width(name, 24.);
        k.center(275, 156, name, 24, k.fg);
        k.down(293 + w / 2, 156, k.fg);
        k.switch("ten", 411, 156, self.active(h) || self.editing);
        k.pill(18, 202, 444, 120, 24, k.card);
        for y in [225, 300] {
            for j in (36..445).step_by(8) {
                k.c.rect(j, y, 4, 1, k.edge)
            }
        }
        k.chart(self, h, 36, 263, 408, 38, 1200);
        k.pill(18, 332, 444, 226, 24, k.card);
        for j in 0..5 {
            let i = j + self.half * 5;
            let x = 65 + j as i32 * 88;
            let v = self.ten[i];
            let y = 446 - v * 68 / 120;
            k.center(x, 362, &db(v), 25, k.hot);
            k.pill(x - 4, 377, 8, 138, 4, k.button);
            k.c.rect(x - 4, 446.min(y), 8, (446 - y).abs(), k.hot);
            k.pill(x - 18, y - 13, 36, 26, 10, k.fg);
            k.center(x, 530, &hz_text(eq::studio::FREQ[i]), 27, k.fg)
        }
        k.tabs(18, 572, 444, 64, &["31 – 500 Hz", "1k – 16k Hz"], self.half);
        k.center(
            240,
            670,
            if rate(h) > eq::GRAPHIC_MAX_HZ {
                "超过 192 kHz · 图示均衡暂停"
            } else {
                "±12 dB · 最高 192 kHz · PCM"
            },
            22,
            k.dim,
        )
    }
    fn param_page(&self, h: &Shell, k: &mut Ink) {
        let active = self.active(h);
        let col = if self.monitor || active { k.hot } else { k.dim };
        k.c.circle_aa(24, 148, 6, col);
        k.label(
            39,
            148,
            if self.monitor {
                "试听中"
            } else if self.dirty() {
                "未应用"
            } else if active {
                "已启用"
            } else {
                "未启用"
            },
            24,
            col,
        );
        let cut = self.draft.trim.unwrap_or_else(|| self.trim(h));
        k.label(246, 148, "预放大", 23, k.dim);
        k.right(
            431,
            148,
            &format!(
                "{}{:.1} dB",
                if self.draft.trim.is_none() {
                    "自动 "
                } else {
                    ""
                },
                cut as f32 / 10.
            ),
            23,
            k.fg,
        );
        symbol(k.c, "right", 451, 148, k.dim);
        k.pill(8, 178, 464, 266, 22, blend_pixel(k.bg, k.card, 160));
        for j in 0..=4 {
            k.c.rect(31, 204 + 48 * j, 418, 1, k.edge)
        }
        for hz in [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000] {
            k.c.rect(31 + position(hz, 418), 204, 1, 192, k.edge);
        }
        k.chart(self, h, 31, 300, 418, 96, 2400);
        k.label(36, 191, "+24 dB", 19, k.dim);
        k.label(36, 384, "−24", 18, k.dim);
        for hz in [20, 100, 1000, 10000, 20000] {
            k.center(31 + position(hz, 418), 424, &hz_text(hz), 20, k.dim)
        }
        for i in (0..self.draft.count)
            .filter(|i| *i != self.point)
            .chain(std::iter::once(self.point))
        {
            let b = self.draft.bands[i];
            let x = 31 + position(b.hz, 418);
            let y = 300 - b.gain * 96 / 240;
            let color = if !b.on {
                k.dim
            } else if b.side == 2 {
                rgb(64, 155, 255)
            } else {
                k.hot
            };
            let here = i == self.point;
            k.c.circle_aa(
                x,
                y,
                if here { 12 } else { 8 },
                if here { k.fg } else { color },
            );
            k.c.circle_aa(
                x,
                y,
                if here { 9 } else { 5 },
                if here { color } else { k.bg },
            );
        }
        let b = self.draft.bands[self.point];
        symbol(k.c, "back", 33, 484, k.fg);
        symbol(k.c, "right", 171, 484, k.fg);
        k.title(92, 484, &format!("{:02}", self.point + 1), 26, k.hot);
        k.down(119, 484, k.hot);
        for (x, name) in [(204, SHAPE[b.kind as usize]), (311, SIDE[b.side as usize])] {
            k.pill(x, 456, 100, 56, 20, k.card);
            k.center(x + 50, 484, name, 23, k.fg);
        }
        symbol(k.c, "power", 443, 484, if b.on { k.hot } else { k.dim });
        k.pill(17, 522, 446, 92, 23, k.card);
        for (i, (label, v)) in [
            ("频率 Hz", b.hz.to_string()),
            ("增益 dB", format!("{:.1}", b.gain as f32 / 10.)),
            (
                "Q 值",
                if b.kind != 0 {
                    "—".into()
                } else {
                    format!("{:.2}", b.q as f32 / 100.)
                },
            ),
        ]
        .iter()
        .enumerate()
        {
            let x = 92 + i as i32 * 148;
            if i > 0 {
                k.c.rect(x - 74, 544, 1, 49, k.edge)
            }
            k.center(x, 551, label, 22, k.dim);
            k.title(x, 582, v, if i == 1 { 33 } else { 28 }, k.fg)
        }
        k.pill(17, 627, 69, 66, 33, k.card);
        k.transport(51, 660, h.playback.playing);
        k.pill(
            97,
            627,
            178,
            66,
            33,
            if self.monitor { k.hot } else { k.card },
        );
        k.title(
            186,
            660,
            if self.monitor {
                "结束试听"
            } else {
                "试听草稿"
            },
            26,
            if self.monitor { crate::canvas::WHITE } else { k.fg },
        );
        k.pill(286, 627, 177, 66, 33, k.fg);
        k.title(374, 660, "应用", 27, k.bg);
    }
    fn width_page(&self, h: &Shell, k: &mut Ink) {
        let on = h.prefs.get("field") == 1 || self.editing;
        k.pill(20, 126, 440, 195, 24, k.card);
        let v = self.width - 100;
        // A pair of mirrored ellipses, rotated by 33 degrees, translated
        // with the same mid/side width sent to the output matrix.
        let gap = 41 + if on { 30 * v / 100 } else { 0 };
        let circle = unit_circle();
        for side in [-1, 1] {
            for n in 0..7 {
                let ink = blend_pixel(k.card, k.hot, (245 - n * 29) as u32);
                let mut last = None;
                for &(xx, yy) in circle {
                    let (u, v) = (xx * (99 + n * 10) / 4, yy * (57 + n * 15) / 4);
                    let x = (240 + gap * side) * 256 + (839 * u - 545 * v * side) / 1953;
                    let y = 223 * 256 + (545 * u * side + 839 * v) / 1953;
                    if let Some((px, py)) = last {
                        stroke(k.c, px, py, x, y, ink)
                    }
                    last = Some((x, y))
                }
            }
        }
        k.center(59, 224, "L", 24, k.hot);
        k.center(421, 224, "R", 24, k.hot);
        k.pill(20, 339, 440, 197, 24, k.card);
        k.label(38, 376, "声场扩展", 29, k.fg);
        k.switch("field", 410, 376, on);
        k.c.rect(39, 413, 421, 1, k.edge);
        symbol(k.c, "fieldPro", 54, 445, k.fg);
        k.label(85, 445, "立体声宽度", 28, k.fg);
        k.right(440, 445, &format!("{}%", signed(v)), 24, k.dim);
        self.range(k, 493, self.width, 200);
        k.label(
            32,
            562,
            if h.prefs.get("mono") == 1 {
                "正在使用单声道，恢复立体声后生效。"
            } else {
                "负值收窄，正值拓宽。"
            },
            22,
            k.dim,
        );
        k.pill(20, 635, 440, 67, 25, k.button);
        symbol(k.c, "undo", 162, 668, k.fg);
        k.label(188, 668, "恢复原始宽度", 28, k.fg);
    }
    fn range(&self, k: &mut Ink, y: i32, v: i32, n: i32) {
        let w = 399 * v / n;
        k.c.rect(40, y - 5, 399, 10, k.button);
        if w > 0 {
            k.c.rect(40, y - 5, w, 10, k.hot)
        }
        k.c.circle_aa(40 + w, y, 16, k.fg)
    }
    fn balance_page(&self, h: &Shell, k: &mut Ink) {
        k.label(33, 143, "平衡", 22, k.dim);
        k.pill(20, 167, 440, 205, 24, k.card);
        symbol(k.c, "phones", 55, 199, k.fg);
        k.label(84, 199, "左右平衡", 28, k.fg);
        let v = self.balance;
        k.right(
            439,
            199,
            &if v == 0 {
                "居中".into()
            } else {
                format!(
                    "{} {:.1} dB",
                    if v < 0 { "偏左" } else { "偏右" },
                    v.abs() as f32 / 2.
                )
            },
            24,
            k.dim,
        );
        self.range(k, 246, 40 + v, 80);
        k.c.rect(38, 289, 422, 1, k.edge);
        symbol(k.c, "undo", 51, 331, k.fg);
        k.label(84, 331, "恢复居中", 29, k.fg);
        symbol(k.c, "right", 432, 331, k.dim);
        k.label(32, 398, "每格 0.5 dB，只降低另一侧音量。", 23, k.dim);
        k.label(33, 456, "声道", 22, k.dim);
        k.pill(20, 480, 440, 151, 24, k.card);
        k.c.rect(38, 555, 422, 1, k.edge);
        for (y, title, key) in [(517, "单声道", "mono"), (593, "交换左右声道", "swap")] {
            k.label(38, y, title, 29, k.fg);
            k.switch(key, 410, y, h.prefs.get(key) == 1);
        }
    }
}
fn unit_circle() -> &'static [(i32, i32); 97] {
    static POINTS: std::sync::OnceLock<[(i32, i32); 97]> = std::sync::OnceLock::new();
    POINTS.get_or_init(|| {
        std::array::from_fn(|i| {
            let (s, c) = (i as f64 * std::f64::consts::TAU / 96.).sin_cos();
            ((1000. * c).round() as i32, (1000. * s).round() as i32)
        })
    })
}
