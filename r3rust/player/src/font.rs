//! Glyph rasterization using the stock firmware's OTF font
//! (`/usr/resource/fonts/default.otf`, CFF/CJK). Glyphs are cached per
//! (char, size) so a redraw only blends pre-rasterized coverage bitmaps.

use crate::canvas::Canvas;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use std::collections::HashMap;

struct Glyph {
    w: usize,
    h: usize,
    left: i32,
    top: i32,
    advance: i32,
    cover: Vec<u8>,
    /// 只占了位、还没栅格化（本帧预算用完），下一帧补上。
    pending: bool,
}

pub struct Text {
    font: FontRef<'static>,
    cache: HashMap<(char, u32), Glyph>,
    /// 本帧允许花在字形栅格化上的时间（微秒），`u32::MAX` 表示不限。
    ///
    /// 单核软浮点上栅格化一个汉字约 0.3~0.7ms，滑动时新行进视口要一次烘
    /// 二三十个字，一帧就多出十几毫秒，正好撞在翻页等待里变成掉帧。滚动
    /// 期间把这个时间限住，让新行的字分两三帧补齐（停下后立刻补全）。
    budget_us: u32,
    spent_us: u32,
}

/// 把字形轮廓栅格化成覆盖率图。
fn rasterize(font: &FontRef<'static>, ch: char, px: f32) -> Glyph {
    let scale = PxScale::from(px);
    let sf = font.as_scaled(scale);
    let gid = font.glyph_id(ch);
    let advance = sf.h_advance(gid).round() as i32;
    let mut g = Glyph {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        advance,
        cover: Vec::new(),
        pending: false,
    };
    if let Some(outlined) = font.outline_glyph(gid.with_scale(scale)) {
        let bb = outlined.px_bounds();
        let w = bb.width().ceil() as i32;
        let h = bb.height().ceil() as i32;
        if w > 0 && h > 0 && w < 512 && h < 512 {
            let mut cover = vec![0u8; (w * h) as usize];
            outlined.draw(|x, y, c| {
                let (xx, yy) = (x as i32, y as i32);
                if xx >= 0 && yy >= 0 && xx < w && yy < h {
                    cover[(yy * w + xx) as usize] = (c * 255.0).round() as u8;
                }
            });
            g.w = w as usize;
            g.h = h as usize;
            g.left = bb.min.x.floor() as i32;
            g.top = bb.min.y.floor() as i32;
            g.cover = cover;
        }
    }
    g
}

/// 只占位、不栅格化：宽度正确，形状下一帧再补。
fn placeholder(font: &FontRef<'static>, ch: char, px: f32) -> Glyph {
    let sf = font.as_scaled(PxScale::from(px));
    Glyph {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        advance: sf.h_advance(font.glyph_id(ch)).round() as i32,
        cover: Vec::new(),
        pending: true,
    }
}

impl Text {
    pub fn load() -> Option<Text> {
        let path = std::env::var("R3_FONT")
            .unwrap_or_else(|_| "/usr/resource/fonts/default.otf".to_string());
        Self::load_from(&path)
    }

    pub fn load_from(path: &str) -> Option<Text> {
        let data = std::fs::read(path).ok()?;
        let leaked: &'static [u8] = Box::leak(data.into_boxed_slice());
        match FontRef::try_from_slice(leaked) {
            Ok(font) => {
                eprintln!("font: loaded {} ({} bytes)", path, leaked.len());
                Some(Text {
                    font,
                    cache: HashMap::new(),
                    budget_us: u32::MAX,
                    spent_us: 0,
                })
            }
            Err(e) => {
                eprintln!("font: cannot parse {}: {:?}", path, e);
                None
            }
        }
    }

    /// 设置本帧的字形栅格化预算；`u32::MAX` 表示不限（一帧内全部烘完）。
    pub fn set_glyph_budget(&mut self, us: u32) {
        self.budget_us = us;
        self.spent_us = 0;
    }

    fn glyph(&mut self, ch: char, px: f32) -> &Glyph {
        let key = (ch, (px * 4.0) as u32);
        let allow = self.spent_us < self.budget_us;
        if self.cache.contains_key(&key) {
            // 之前只占位的字形，预算够就趁这一帧补上。
            if allow && self.cache[&key].pending {
                let t = std::time::Instant::now();
                let g = rasterize(&self.font, ch, px);
                self.spent_us = self.spent_us.saturating_add(t.elapsed().as_micros() as u32);
                self.cache.insert(key, g);
            }
        } else if allow {
            let t = std::time::Instant::now();
            let g = rasterize(&self.font, ch, px);
            self.spent_us = self.spent_us.saturating_add(t.elapsed().as_micros() as u32);
            self.cache.insert(key, g);
        } else {
            let g = placeholder(&self.font, ch, px);
            self.cache.insert(key, g);
        }
        &self.cache[&key]
    }

    pub fn width(&mut self, s: &str, px: f32) -> i32 {
        s.chars().map(|c| self.glyph(c, px).advance).sum()
    }

    /// Cut `s` so it fits `max_w` at `px`, appending an ellipsis if needed.
    pub fn ellipsize(&mut self, s: &str, px: f32, max_w: i32) -> String {
        if self.width(s, px) <= max_w {
            return s.to_string();
        }
        let dots = self.width("…", px);
        let mut out = String::new();
        let mut w = 0;
        for ch in s.chars() {
            let cw = self.glyph(ch, px).advance;
            if w + cw + dots > max_w {
                break;
            }
            out.push(ch);
            w += cw;
        }
        out.push('…');
        out
    }

    /// Draw `s` with its left edge at `x` and baseline at `baseline`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        c: &mut Canvas,
        x: i32,
        baseline: i32,
        s: &str,
        px: f32,
        color: u16,
        alpha: u32,
    ) {
        let alpha = alpha.min(255);
        if alpha == 0 {
            return;
        }
        let mut pen = x;
        for ch in s.chars() {
            let g = self.glyph(ch, px);
            let adv = g.advance;
            if g.w > 0 && g.h > 0 {
                c.blend_mask(&g.cover, g.w, g.h, pen + g.left, baseline + g.top, color, alpha);
            }
            pen += adv;
        }
    }

    /// Draw centred horizontally within [x0, x1).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_center(
        &mut self,
        c: &mut Canvas,
        x0: i32,
        x1: i32,
        baseline: i32,
        s: &str,
        px: f32,
        color: u16,
        alpha: u32,
    ) {
        let tw = self.width(s, px);
        let x = x0 + (x1 - x0 - tw) / 2;
        self.draw(c, x, baseline, s, px, color, alpha);
    }

    /// Draw right-aligned at `x1`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_right(
        &mut self,
        c: &mut Canvas,
        x1: i32,
        baseline: i32,
        s: &str,
        px: f32,
        color: u16,
        alpha: u32,
    ) {
        let tw = self.width(s, px);
        self.draw(c, x1 - tw, baseline, s, px, color, alpha);
    }
}
