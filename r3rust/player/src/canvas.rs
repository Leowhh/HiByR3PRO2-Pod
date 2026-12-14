//! RGB565 software canvas for the 480x720 framebuffer.
//!
//! Everything is integer math: the SoC has no FPU. Primitives clamp to the
//! canvas and to an optional clip rectangle, which the transition code uses
//! to draw app content inside a shrinking/growing container.

pub const fn rgb(r: u32, g: u32, b: u32) -> u16 {
    (((r >> 3) & 0x1f) << 11 | ((g >> 2) & 0x3f) << 5 | ((b >> 3) & 0x1f)) as u16
}

/// 精确计算 `v / 255`，适用于 `0 <= v <= 65025`（覆盖率与 alpha 的乘积）。
/// 已对完整输入域验证与整数除法一致；MIPS 上避免逐像素调用慢速除法。
#[inline]
fn div255(v: u32) -> u32 {
    debug_assert!(v <= 255 * 255);
    (v + (v >> 8) + 1) >> 8
}

#[inline]
pub fn div255_pub(v: u32) -> u32 {
    div255(v)
}

#[inline]
pub fn blend565(bg: u16, fg: u16, a: u32) -> u16 {
    // a / 255 approximated by (a + 1) / 256; exact at 0 and 255. This keeps
    // the hot path free of integer division (there is no FPU and the MIPS
    // divide unit is a slow software loop).
    let a = a.min(255) as i32;
    let br = ((bg >> 11) & 0x1f) as i32;
    let bgc = ((bg >> 5) & 0x3f) as i32;
    let bb = (bg & 0x1f) as i32;
    let fr = ((fg >> 11) & 0x1f) as i32;
    let fgc = ((fg >> 5) & 0x3f) as i32;
    let fb = (fg & 0x1f) as i32;
    let r = br + (((fr - br) * (a + 1)) >> 8);
    let g = bgc + (((fgc - bgc) * (a + 1)) >> 8);
    let b = bb + (((fb - bb) * (a + 1)) >> 8);
    (((r as u32) << 11) | ((g as u32) << 5) | b as u32) as u16
}

/// Scale a colour towards black (`k` 0..=255, 255 keeps it).
pub fn shade(c: u16, k: u32) -> u16 {
    let k = k.min(255) + 1;
    let r = (((c >> 11) & 0x1f) as u32 * k) >> 8;
    let g = (((c >> 5) & 0x3f) as u32 * k) >> 8;
    let b = ((c & 0x1f) as u32 * k) >> 8;
    ((r << 11) | (g << 5) | b) as u16
}

/// Mix two colours, `t` 0..=255.
pub fn mix(a: u16, b: u16, t: u32) -> u16 {
    blend565(a, b, t)
}

pub fn isqrt(n: u32) -> u32 {
    // Bit-by-bit integer square root: no division, ~16 iterations.
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut res = 0u32;
    let mut bit = 1u32 << 30;
    while bit > x {
        bit >>= 2;
    }
    while bit != 0 {
        if x >= res + bit {
            x -= res + bit;
            res = (res >> 1) + bit;
        } else {
            res >>= 1;
        }
        bit >>= 2;
    }
    res
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u16],
    pub stride: usize,
    pub w: i32,
    pub h: i32,
    clip: (i32, i32, i32, i32),
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u16], stride: usize, w: i32, h: i32) -> Self {
        Canvas {
            buf,
            stride,
            w,
            h,
            clip: (0, 0, w, h),
        }
    }

    #[inline]
    pub fn set_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        self.clip = (x0, y0, x1.max(x0), y1.max(y0));
    }

    #[inline]
    pub fn clear_clip(&mut self) {
        self.clip = (0, 0, self.w, self.h);
    }

    #[inline]
    fn inside(&self, x: i32, y: i32) -> bool {
        x >= self.clip.0 && x < self.clip.2 && y >= self.clip.1 && y < self.clip.3
    }

    #[inline]
    pub fn put(&mut self, x: i32, y: i32, c: u16) {
        if self.inside(x, y) {
            self.buf[y as usize * self.stride + x as usize] = c;
        }
    }

    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: u16, a: u32) {
        if !self.inside(x, y) {
            return;
        }
        let i = y as usize * self.stride + x as usize;
        let bg = self.buf[i];
        self.buf[i] = blend565(bg, c, a);
    }

    pub fn fill(&mut self, c: u16) {
        self.rect(0, 0, self.w, self.h, c);
    }

    /// 把一张 `mw`×`mh` 的 8 位覆盖率图（字形）在 (dx,dy) 处混色。
    ///
    /// 逐像素调 `blend` 也行，但字形是每帧成千上万个像素，这里把裁剪做成
    /// 一次矩形求交、循环里只做下标运算，单核上省下来的就是滑动的帧时间。
    pub fn blend_mask(&mut self, m: &[u8], mw: usize, mh: usize, dx: i32, dy: i32, c: u16, a: u32) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = dx.max(cx0);
        let y0 = dy.max(cy0);
        let x1 = (dx + mw as i32).min(cx1);
        let y1 = (dy + mh as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let a = a.min(255);
        let w = (x1 - x0) as usize;
        for y in y0..y1 {
            let so = (y - dy) as usize * mw + (x0 - dx) as usize;
            let do_ = y as usize * self.stride + x0 as usize;
            for i in 0..w {
                let cov = m[so + i] as u32;
                if cov == 0 {
                    continue;
                }
                let idx = do_ + i;
                let cov = if a >= 255 { cov } else { div255(cov * a) };
                if cov >= 255 {
                    self.buf[idx] = c;
                } else {
                    self.buf[idx] = blend565(self.buf[idx], c, cov);
                }
            }
        }
    }

    /// 在已知纯色背景上绘制覆盖率字形。调用者必须保证目标行背景为 `bg`；
    /// 用 256 项查表避免每个文字边缘像素重复做 RGB565 三通道插值。
    pub fn blend_mask_on_solid(
        &mut self,
        m: &[u8],
        mw: usize,
        mh: usize,
        dx: i32,
        dy: i32,
        lut: &[u16; 256],
    ) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = dx.max(cx0);
        let y0 = dy.max(cy0);
        let x1 = (dx + mw as i32).min(cx1);
        let y1 = (dy + mh as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let w = (x1 - x0) as usize;
        for y in y0..y1 {
            let so = (y - dy) as usize * mw + (x0 - dx) as usize;
            let do_ = y as usize * self.stride + x0 as usize;
            for i in 0..w {
                let cov = m[so + i] as usize;
                if cov != 0 {
                    self.buf[do_ + i] = lut[cov];
                }
            }
        }
    }

    /// Copy a full-canvas image (used for the cached home background and
    /// generated artwork) into the canvas, honouring the clip rectangle.
    pub fn blit(&mut self, src: &[u16], src_stride: usize) {
        let x0 = self.clip.0 as usize;
        let x1 = self.clip.2 as usize;
        let y0 = self.clip.1.max(0) as usize;
        let y1 = self.clip.3.max(0) as usize;
        for y in y0..y1 {
            let so = y * src_stride + x0;
            let do_ = y * self.stride + x0;
            self.buf[do_..do_ + (x1 - x0)].copy_from_slice(&src[so..so + (x1 - x0)]);
        }
    }

    /// 把同尺寸源图的 [y0, y1) 行按原坐标贴回。
    /// 整屏缓存图只刷新页头/底部时用它，省掉列表区的读带宽。
    pub fn blit_rows(&mut self, src: &[u16], src_stride: usize, y0: i32, y1: i32) {
        let y0 = y0.clamp(0, self.h) as usize;
        let y1 = y1.clamp(0, self.h) as usize;
        let w = self.w as usize;
        for y in y0..y1 {
            let so = y * src_stride;
            let do_ = y * self.stride;
            self.buf[do_..do_ + w].copy_from_slice(&src[so..so + w]);
        }
    }

    /// Blit a rectangular image at (dx, dy); `src` has `src_stride` pixels per
    /// row. Clipped to the canvas clip rect.
    pub fn blit_at(&mut self, src: &[u16], src_stride: usize, dx: i32, dy: i32, w: i32, h: i32, a: u32) {
        let x0 = dx.max(self.clip.0);
        let y0 = dy.max(self.clip.1);
        let x1 = (dx + w).min(self.clip.2);
        let y1 = (dy + h).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for y in y0..y1 {
            let sy = (y - dy) as usize;
            let sx0 = (x0 - dx) as usize;
            let row = &src[sy * src_stride + sx0..][..(x1 - x0) as usize];
            let do_ = y as usize * self.stride + x0 as usize;
            if a >= 255 {
                self.buf[do_..do_ + (x1 - x0) as usize].copy_from_slice(row);
            } else {
                for (i, &sp) in row.iter().enumerate() {
                    let i = do_ + i;
                    self.buf[i] = blend565(self.buf[i], sp, a);
                }
            }
        }
    }

    /// Reveal a same-sized source image through a rounded rectangle. The
    /// source pixels keep their final screen coordinates, so transition content
    /// never gets squashed and the last animation frame is pixel-identical to
    /// the live page. Only the rounded edge pixels need coverage math.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_region_rrect(
        &mut self,
        src: &[u16],
        src_stride: usize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        alpha: u32,
    ) {
        if w <= 0 || h <= 0 || alpha == 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        let x0 = x.max(self.clip.0).max(0);
        let y0 = y.max(self.clip.1).max(0);
        let x1 = (x + w).min(self.clip.2).min(self.w);
        let y1 = (y + h).min(self.clip.3).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let ly = if r > 0 {
                if yy < y + r {
                    y + r - yy
                } else if yy >= y + h - r {
                    yy - (y + h - r) + 1
                } else {
                    0
                }
            } else {
                0
            };
            let src_row = &src[yy as usize * src_stride..][..self.w as usize];
            let row = &mut self.buf[yy as usize * self.stride..];
            if ly == 0 && alpha >= 255 {
                row[x0 as usize..x1 as usize]
                    .copy_from_slice(&src_row[x0 as usize..x1 as usize]);
                continue;
            }
            for xx in x0..x1 {
                let mut cov = 255u32;
                if ly > 0 {
                    let lx = if xx < x + r {
                        x + r - xx
                    } else if xx >= x + w - r {
                        xx - (x + w - r) + 1
                    } else {
                        0
                    };
                    if lx > 0 {
                        let s = isqrt(((2 * lx - 1) * (2 * lx - 1) + (2 * ly - 1) * (2 * ly - 1)) as u32)
                            as i32;
                        cov = ((2 * r + 1 - s) * 127).clamp(0, 255) as u32;
                    }
                }
                if cov == 0 {
                    continue;
                }
                let sp = src_row[xx as usize];
                let a = if alpha >= 255 { cov } else { div255(cov * alpha).min(255) };
                if a >= 255 {
                    row[xx as usize] = sp;
                } else {
                    row[xx as usize] = blend565(row[xx as usize], sp, a);
                }
            }
        }
    }

    /// Scaled (nearest-neighbour) blit with rounded corners.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_scaled_rrect(
        &mut self,
        src: &[u16],
        sw: usize,
        sh: usize,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        r: i32,
        alpha: u32,
    ) {
        if dw <= 0 || dh <= 0 || sw == 0 || sh == 0 || alpha == 0 {
            return;
        }
        // 缩略图可能因为解码失败返回空缓冲；这时直接跳过，别让整帧崩溃。
        if src.len() < sw * sh {
            return;
        }
        let r = r.max(0).min(dw / 2).min(dh / 2);
        let x0 = dx.max(self.clip.0);
        let y0 = dy.max(self.clip.1);
        let x1 = (dx + dw).min(self.clip.2);
        let y1 = (dy + dh).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        // 16.16 source stepping: one division per row (and one for the x
        // start), not one per pixel.
        let xstep = ((sw as u64) << 16) / dw as u64;
        // 列表缩略图通常已经按目标尺寸解码。中间远离圆角的扫描行不需要
        // 为每个像素重算 lx/ly/isqrt；直接复制整行，视觉结果完全一致。
        let unscaled_identity = sw == dw as usize && sh == dh as usize;
        for y in y0..y1 {
            let sy = if unscaled_identity {
                (y - dy).max(0) as usize
            } else {
                (((y - dy) as u64 * sh as u64) / dh as u64).min(sh as u64 - 1) as usize
            };
            let src_row = &src[sy * sw..][..sw];
            let row = &mut self.buf[y as usize * self.stride..];
            let ly = if r > 0 {
                if y < dy + r {
                    dy + r - y
                } else if y >= dy + dh - r {
                    y - (dy + dh - r) + 1
                } else {
                    0
                }
            } else {
                0
            };
            if unscaled_identity && ly == 0 && alpha >= 255 {
                let sx0 = (x0 - dx) as usize;
                let n = (x1 - x0) as usize;
                row[x0 as usize..x1 as usize].copy_from_slice(&src_row[sx0..sx0 + n]);
                continue;
            }
            let mut sxf = ((x0 - dx) as u64 * sw as u64) << 16;
            sxf /= dw as u64;
            for x in x0..x1 {
                let sx = ((sxf >> 16) as usize).min(sw - 1);
                sxf += xstep;
                let sp = src_row[sx];
                let mut cov = 255u32;
                if r > 0 {
                    let lx = if x < dx + r {
                        dx + r - x
                    } else if x >= dx + dw - r {
                        x - (dx + dw - r) + 1
                    } else {
                        0
                    };
                    let ly = if y < dy + r {
                        dy + r - y
                    } else if y >= dy + dh - r {
                        y - (dy + dh - r) + 1
                    } else {
                        0
                    };
                    if lx > 0 && ly > 0 {
                        let s = isqrt(((2 * lx - 1) * (2 * lx - 1) + (2 * ly - 1) * (2 * ly - 1)) as u32)
                            as i32;
                        cov = ((2 * r + 1 - s) * 127).clamp(0, 255) as u32;
                    }
                }
                if cov == 0 {
                    continue;
                }
                if cov >= 255 && alpha >= 255 {
                    row[x as usize] = sp;
                    continue;
                }
                let a = if alpha >= 255 {
                    cov
                } else {
                    div255(cov * alpha).min(255)
                };
                if a >= 255 {
                    row[x as usize] = sp;
                } else {
                    row[x as usize] = blend565(row[x as usize], sp, a);
                }
            }
        }
    }

    /// Scaled nearest-neighbour blit of a *cropped* source region with rounded
    /// corners (used for the full-width banner on the home screen).
    #[allow(clippy::too_many_arguments)]
    pub fn blit_crop_rrect(
        &mut self,
        src: &[u16],
        sw: usize,
        sx: i32,
        sy: i32,
        cw: i32,
        ch: i32,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        r: i32,
        alpha: u32,
    ) {
        if dw <= 0 || dh <= 0 || cw <= 0 || ch <= 0 || alpha == 0 {
            return;
        }
        let r = r.max(0).min(dw / 2).min(dh / 2);
        let x0 = dx.max(self.clip.0);
        let y0 = dy.max(self.clip.1);
        let x1 = (dx + dw).min(self.clip.2);
        let y1 = (dy + dh).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let xstep = ((cw as u64) << 16) / dw as u64;
        for y in y0..y1 {
            let cy = (sy as u64 + (y - dy) as u64 * ch as u64 / dh as u64)
                .min(sy as u64 + ch as u64 - 1) as usize;
            let src_row = &src[cy * sw..][..sw];
            let row = &mut self.buf[y as usize * self.stride..];
            let mut sxf =
                ((sx as u64) << 16) + (((x0 - dx) as u64 * cw as u64) << 16) / dw as u64;
            for x in x0..x1 {
                let src_x = ((sxf >> 16) as usize).min(sw - 1);
                sxf += xstep;
                let sp = src_row[src_x];
                let mut cov = 255u32;
                if r > 0 {
                    let lx = if x < dx + r {
                        dx + r - x
                    } else if x >= dx + dw - r {
                        x - (dx + dw - r) + 1
                    } else {
                        0
                    };
                    let ly = if y < dy + r {
                        dy + r - y
                    } else if y >= dy + dh - r {
                        y - (dy + dh - r) + 1
                    } else {
                        0
                    };
                    if lx > 0 && ly > 0 {
                        let s = isqrt(((2 * lx - 1) * (2 * lx - 1) + (2 * ly - 1) * (2 * ly - 1)) as u32)
                            as i32;
                        cov = ((2 * r + 1 - s) * 127).clamp(0, 255) as u32;
                    }
                }
                if cov == 0 {
                    continue;
                }
                let a = if alpha >= 255 {
                    cov
                } else {
                    div255(cov * alpha).min(255)
                };
                if a >= 255 {
                    row[x as usize] = sp;
                } else {
                    row[x as usize] = blend565(row[x as usize], sp, a);
                }
            }
        }
    }

    /// Rounded rectangle filled with an alpha-composited colour (used for
    /// progress tracks drawn over artwork).
    pub fn rrect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u16, a: u32) {
        if w <= 0 || h <= 0 || a == 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        let a = a.min(255);
        let x0 = x.max(self.clip.0);
        let y0 = y.max(self.clip.1);
        let x1 = (x + w).min(self.clip.2);
        let y1 = (y + h).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let ly = if r > 0 {
                if yy < y + r {
                    y + r - yy
                } else if yy >= y + h - r {
                    yy - (y + h - r) + 1
                } else {
                    0
                }
            } else {
                0
            };
            let row = &mut self.buf[yy as usize * self.stride..];
            for xx in x0..x1 {
                let mut cov = 255u32;
                if r > 0 {
                    let lx = if xx < x + r {
                        x + r - xx
                    } else if xx >= x + w - r {
                        xx - (x + w - r) + 1
                    } else {
                        0
                    };
                    if lx > 0 && ly > 0 {
                        let s = isqrt(((2 * lx - 1) * (2 * lx - 1) + (2 * ly - 1) * (2 * ly - 1)) as u32)
                            as i32;
                        cov = ((2 * r + 1 - s) * 127).clamp(0, 255) as u32;
                    }
                }
                if cov > 0 {
                    row[xx as usize] = blend565(row[xx as usize], c, div255(cov * a));
                }
            }
        }
    }

    /// Filled circle with a one-pixel antialiased edge.
    pub fn circle_aa(&mut self, cx: i32, cy: i32, r: i32, c: u16) {
        if r <= 0 {
            return;
        }
        let x0 = (cx - r).max(self.clip.0);
        let x1 = (cx + r + 1).min(self.clip.2);
        let y0 = (cy - r).max(self.clip.1);
        let y1 = (cy + r + 1).min(self.clip.3);
        for y in y0..y1 {
            let dy = 2 * (y - cy) - 1;
            for x in x0..x1 {
                let dx = 2 * (x - cx) - 1;
                let s = isqrt((dx * dx + dy * dy) as u32) as i32;
                let cov = ((2 * r + 1 - s) * 127).clamp(0, 255) as u32;
                if cov > 0 {
                    self.blend(x, y, c, cov);
                }
            }
        }
    }

    /// A moon crescent: the coverage of the circle at (cx, cy) minus the
    /// coverage of the circle at (ox, oy), blended in one pass.
    pub fn crescent_aa(&mut self, cx: i32, cy: i32, r: i32, ox: i32, oy: i32, or_: i32, c: u16) {
        if r <= 0 {
            return;
        }
        let x0 = (cx - r).max(self.clip.0);
        let x1 = (cx + r + 1).min(self.clip.2);
        let y0 = (cy - r).max(self.clip.1);
        let y1 = (cy + r + 1).min(self.clip.3);
        for y in y0..y1 {
            let dy = 2 * (y - cy) - 1;
            for x in x0..x1 {
                let dx = 2 * (x - cx) - 1;
                let s = isqrt((dx * dx + dy * dy) as u32) as i32;
                let cov = ((2 * r + 1 - s) * 127).clamp(0, 255);
                if cov <= 0 {
                    continue;
                }
                let odx = 2 * (x - ox) - 1;
                let ody = 2 * (y - oy) - 1;
                let os = isqrt((odx * odx + ody * ody) as u32) as i32;
                let ocov = ((2 * or_ + 1 - os) * 127).clamp(0, 255);
                let a = (cov - ocov).max(0) as u32;
                if a > 0 {
                    self.blend(x, y, c, a);
                }
            }
        }
    }

    /// Blend the top `h` rows towards `c` with an alpha ramp (status bar scrim).
    pub fn tint_v(&mut self, y: i32, h: i32, c: u16, a_top: u32, a_bottom: u32) {
        let y0 = y.max(self.clip.1);
        let y1 = (y + h).min(self.clip.3);
        if y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let t = if h <= 1 { 0 } else { (yy - y) * 255 / (h - 1) };
            let a = a_top as i32 + (a_bottom as i32 - a_top as i32) * t / 255;
            let a = a.clamp(0, 255) as u32;
            if a == 0 {
                continue;
            }
            let row = &mut self.buf[yy as usize * self.stride..];
            for x in self.clip.0 as usize..self.clip.2 as usize {
                row[x] = blend565(row[x], c, a);
            }
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u16) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(self.clip.0);
        let y0 = y.max(self.clip.1);
        let x1 = (x + w).min(self.clip.2);
        let y1 = (y + h).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let row = &mut self.buf[yy as usize * self.stride + x0 as usize..][..(x1 - x0) as usize];
            row.fill(c);
        }
    }

    /// Vertical gradient between two colours with a 4x4 ordered dither so the
    /// 16-bit screen does not band on large surfaces.
    pub fn gradient_v(&mut self, x: i32, y: i32, w: i32, h: i32, top: u16, bottom: u16) {
        if w <= 0 || h <= 0 {
            return;
        }
        const BAYER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
        let x0 = x.max(self.clip.0);
        let y0 = y.max(self.clip.1);
        let x1 = (x + w).min(self.clip.2);
        let y1 = (y + h).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for yy in y0..y1 {
            let t = ((yy - y) * 255 / h.max(1)) as i32;
            // One colour per Bayer level per row: 16 mixes instead of one per
            // pixel (a full-screen gradient used to dominate the frame time).
            let mut lut = [0u16; 16];
            for (k, v) in lut.iter_mut().enumerate() {
                let tt = (t + k as i32 - 8).clamp(0, 255) as u32;
                *v = mix(top, bottom, tt);
            }
            let row = &mut self.buf[yy as usize * self.stride + x0 as usize..][..(x1 - x0) as usize];
            let dither_row = &BAYER[(yy & 3) as usize];
            let base = (x0 & 3) as usize;
            for (i, px) in row.iter_mut().enumerate() {
                let d = dither_row[(base + i) & 3] as usize;
                *px = lut[d];
            }
        }
    }

    /// Filled rounded rectangle with a 1px antialiased edge.
    pub fn rrect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u16) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        if r == 0 {
            self.rect(x, y, w, h, c);
            return;
        }
        self.rect(x + r, y, w - 2 * r, h, c);
        self.rect(x, y + r, r, h - 2 * r, c);
        self.rect(x + w - r, y + r, r, h - 2 * r, c);
        // Four corner squares, each with its outer corner at the rounded edge.
        let corners = [
            (x + r, y + r, -1, -1),
            (x + w - 1 - r, y + r, 1, -1),
            (x + r, y + h - 1 - r, -1, 1),
            (x + w - 1 - r, y + h - 1 - r, 1, 1),
        ];
        for &(cx, cy, sx, sy) in corners.iter() {
            for dy in 1..=r {
                let py = cy + sy * dy;
                if py < self.clip.1 || py >= self.clip.3 {
                    continue;
                }
                // Distance from the corner circle centre, in half pixels.
                let ny = 2 * dy - 1;
                for dx in 1..=r {
                    let px = cx + sx * dx;
                    if px < self.clip.0 || px >= self.clip.2 {
                        continue;
                    }
                    let nx = 2 * dx - 1;
                    let s = isqrt((nx * nx + ny * ny) as u32) as i32;
                    let cov = ((2 * r + 1 - s) * 127).clamp(0, 255) as u32;
                    if cov == 0 {
                        continue;
                    }
                    if cov >= 255 {
                        self.buf[py as usize * self.stride + px as usize] = c;
                    } else {
                        self.blend(px, py, c, cov);
                    }
                }
            }
        }
    }

    /// Rounded rectangle outline (1px, antialiased) drawn on the boundary.
    pub fn rrect_outline(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u16, a: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = r.max(0).min(w / 2).min(h / 2);
        // Straight edges.
        self.blend_line(x + r, y, x + w - r, y, c, a);
        self.blend_line(x + r, y + h - 1, x + w - r, y + h - 1, c, a);
        self.blend_line(x, y + r, x, y + h - r, c, a);
        self.blend_line(x + w - 1, y + r, x + w - 1, y + h - r, c, a);
        if r == 0 {
            return;
        }
        let corners = [
            (x + r, y + r, -1, -1),
            (x + w - 1 - r, y + r, 1, -1),
            (x + r, y + h - 1 - r, -1, 1),
            (x + w - 1 - r, y + h - 1 - r, 1, 1),
        ];
        for &(cx, cy, sx, sy) in corners.iter() {
            for dy in 1..=r {
                let py = cy + sy * dy;
                if py < self.clip.1 || py >= self.clip.3 {
                    continue;
                }
                let ny = 2 * dy - 1;
                for dx in 1..=r {
                    let px = cx + sx * dx;
                    if px < self.clip.0 || px >= self.clip.2 {
                        continue;
                    }
                    let nx = 2 * dx - 1;
                    let s = isqrt((nx * nx + ny * ny) as u32) as i32;
                    // Ring around sqrt == 2r-1 (the shape boundary in half px).
                    let d = (s - (2 * r - 1)).abs();
                    let cov = ((2 - d).max(0) * 127).min(255) as u32;
                    if cov > 0 {
                        self.blend(px, py, c, div255(cov * a));
                    }
                }
            }
        }
    }

    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, c: u16) {
        if r <= 0 {
            return;
        }
        let r2 = r * r;
        for dy in -r..=r {
            let y = cy + dy;
            if y < self.clip.1 || y >= self.clip.3 {
                continue;
            }
            let hw = isqrt((r2 - dy * dy) as u32) as i32;
            let x0 = (cx - hw).max(self.clip.0);
            let x1 = (cx + hw + 1).min(self.clip.2);
            if x0 < x1 {
                let row = &mut self.buf[y as usize * self.stride..];
                row[x0 as usize..x1 as usize].fill(c);
            }
        }
    }

    /// Annulus with a soft antialiased edge (used for rings and progress arcs).
    pub fn ring(&mut self, cx: i32, cy: i32, r: i32, thick: i32, c: u16) {
        if r <= 0 || thick <= 0 {
            return;
        }
        let inner = (r - thick).max(0);
        let outer2 = r * r;
        let inner2 = inner * inner;
        for dy in -r..=r {
            let y = cy + dy;
            if y < self.clip.1 || y >= self.clip.3 {
                continue;
            }
            for dx in -r..=r {
                let x = cx + dx;
                if x < self.clip.0 || x >= self.clip.2 {
                    continue;
                }
                let d2 = dx * dx + dy * dy;
                if d2 > outer2 {
                    continue;
                }
                // Approximate coverage: full inside, fade over one pixel at
                // both boundaries.
                let d = isqrt(d2 as u32) as i32;
                let cov = if d <= inner {
                    0
                } else if d == inner + 1 {
                    let f = ((d2 - inner2) as i32 * 255 / (2 * inner + 1).max(1)).min(255);
                    f
                } else if d >= r - 1 {
                    ((r - d) * 255).clamp(0, 255)
                } else {
                    255
                };
                if cov > 0 {
                    self.blend(x, y, c, cov as u32);
                }
            }
        }
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thick: i32, c: u16) {
        if thick <= 1 {
            self.blend_line(x0, y0, x1, y1, c, 255);
            return;
        }
        // Thick line as a chain of discs, then a centre line for density.
        let dx = x1 - x0;
        let dy = y1 - y0;
        let steps = dx.abs().max(dy.abs()).max(1);
        let half = thick / 2;
        for i in 0..=steps {
            let x = x0 + dx * i / steps;
            let y = y0 + dy * i / steps;
            self.circle(x, y, half.max(1), c);
        }
    }

    pub fn blend_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u16, a: u32) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (x0, y0);
        loop {
            self.blend(x, y, c, a);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    pub fn triangle(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, x2: i32, y2: i32, c: u16) {
        let mut pts = [(x0, y0), (x1, y1), (x2, y2)];
        pts.sort_by_key(|p| p.1);
        let (ax, ay) = pts[0];
        let (bx, by) = pts[1];
        let (cx, cy) = pts[2];
        let interp = |x0: i32, y0: i32, x1: i32, y1: i32, y: i32| -> i32 {
            if y1 == y0 {
                x0
            } else {
                x0 + (x1 - x0) * (y - y0) / (y1 - y0)
            }
        };
        for y in ay..=cy {
            let (l, r) = if y < by {
                (
                    interp(ax, ay, bx, by, y),
                    interp(ax, ay, cx, cy, y),
                )
            } else {
                (
                    interp(bx, by, cx, cy, y),
                    interp(ax, ay, cx, cy, y),
                )
            };
            let (l, r) = if l <= r { (l, r) } else { (r, l) };
            self.rect(l, y, r - l + 1, 1, c);
        }
    }

    /// Multiply a region towards black by `a`/255 (scrims during transitions).
    pub fn dim(&mut self, a: u32) {
        self.dim_rect(0, 0, self.w, self.h, a);
    }

    /// Blit an RGB565 image through an 8-bit coverage mask (same size).
    pub fn blit_mask(&mut self, src: &[u16], mask: &[u8], sw: usize, dx: i32, dy: i32, w: i32, h: i32) {
        let x0 = dx.max(0);
        let y0 = dy.max(0);
        let x1 = (dx + w).min(self.w);
        let y1 = (dy + h).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for y in y0..y1 {
            let sy = (y - dy) as usize;
            let row = &mut self.buf[y as usize * self.stride..];
            for x in x0..x1 {
                let sx = (x - dx) as usize;
                let cov = mask[sy * sw + sx] as u32;
                if cov == 0 {
                    continue;
                }
                let px = src[sy * sw + sx];
                if cov >= 255 {
                    row[x as usize] = px;
                } else {
                    row[x as usize] = blend565(row[x as usize], px, cov);
                }
            }
        }
    }

    /// Dim everything outside `(x, y, w, h)`; the covered area is drawn on top
    /// anyway, so this is pure saving during container transitions.
    pub fn dim_outside(&mut self, x: i32, y: i32, w: i32, h: i32, a: u32) {
        let (cw, ch) = (self.w, self.h);
        if w >= cw && h >= ch {
            return;
        }
        self.dim_rect(0, 0, cw, y, a);
        self.dim_rect(0, y + h, cw, ch - (y + h), a);
        self.dim_rect(0, y, x, h, a);
        self.dim_rect(x + w, y, cw - (x + w), h, a);
    }

    pub fn dim_rect(&mut self, x: i32, y: i32, w: i32, h: i32, a: u32) {
        let x0 = x.max(self.clip.0);
        let y0 = y.max(self.clip.1);
        let x1 = (x + w).min(self.clip.2);
        let y1 = (y + h).min(self.clip.3);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let k = 255 - a.min(255);
        for yy in y0..y1 {
            let row = &mut self.buf[yy as usize * self.stride + x0 as usize..][..(x1 - x0) as usize];
            for px in row.iter_mut() {
                *px = shade(*px, k);
            }
        }
    }
}
