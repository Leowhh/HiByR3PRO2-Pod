//! Embedded album art: pull the picture out of FLAC/MP3 files and decode it
//! to a square RGB565 texture for the shell. Runs on a worker thread.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};

pub struct Cover {
    /// ART_B² RGB565 pixels.
    pub px: Vec<u16>,
    /// Accent colours sampled from the artwork (main, secondary).
    pub pal: (u16, u16),
}

fn be32(b: &[u8], o: usize) -> usize {
    ((b[o] as usize) << 24) | ((b[o + 1] as usize) << 16) | ((b[o + 2] as usize) << 8) | b[o + 3] as usize
}

fn syncsafe(b: &[u8]) -> usize {
    ((b[0] as usize & 0x7f) << 21)
        | ((b[1] as usize & 0x7f) << 14)
        | ((b[2] as usize & 0x7f) << 7)
        | (b[3] as usize & 0x7f)
}

/// Pull the first front-cover picture from a FLAC file's metadata blocks.
fn flac_picture(path: &str) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 4];
    f.read_exact(&mut hdr).ok()?;
    if &hdr != b"fLaC" {
        return None;
    }
    let mut first: Option<Vec<u8>> = None;
    loop {
        let mut bh = [0u8; 4];
        f.read_exact(&mut bh).ok()?;
        let last = bh[0] & 0x80 != 0;
        let ty = bh[0] & 0x7f;
        let len = ((bh[1] as usize) << 16) | ((bh[2] as usize) << 8) | bh[3] as usize;
        if ty == 6 && len > 32 {
            let mut b = vec![0u8; len];
            f.read_exact(&mut b).ok()?;
            let ptype = be32(&b, 0);
            let mime_len = be32(&b, 4);
            let mut p = 8 + mime_len;
            if p + 4 > b.len() {
                continue;
            }
            let desc_len = be32(&b, p);
            p += 4 + desc_len;
            if p + 20 > b.len() {
                continue;
            }
            let data_len = be32(&b, p + 16);
            p += 20;
            if p + data_len > b.len() {
                continue;
            }
            let data = b[p..p + data_len].to_vec();
            if ptype == 3 {
                return Some(data); // front cover wins
            }
            if first.is_none() {
                first = Some(data);
            }
        } else {
            f.seek(SeekFrom::Current(len as i64)).ok()?;
        }
        if last {
            break;
        }
    }
    first
}

/// Pull the APIC frame out of an ID3v2 tag at the start of an MP3.
fn id3_picture(path: &str) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 10];
    if f.read(&mut hdr).ok()? != 10 || &hdr[0..3] != b"ID3" {
        return None;
    }
    let ver = hdr[3];
    let total = syncsafe(&hdr[6..10]);
    if total == 0 || total > 20 * 1024 * 1024 {
        return None;
    }
    let mut b = vec![0u8; total];
    f.read_exact(&mut b).ok()?;
    let mut p = 0usize;
    let mut front: Option<Vec<u8>> = None;
    while p + 10 <= b.len() {
        let id = &b[p..p + 4];
        if id[0] == 0 {
            break;
        }
        let size = if ver >= 4 {
            syncsafe(&b[p + 4..p + 8])
        } else {
            be32(&b, p + 4)
        };
        let frame_end = (p + 10 + size).min(b.len());
        if id == b"APIC" {
            let body = &b[p + 10..frame_end];
            if body.len() > 4 {
                let enc = body[0];
                let mut q = 1;
                while q < body.len() && body[q] != 0 {
                    q += 1;
                }
                q += 1; // mime terminator
                if q < body.len() {
                    let ptype = body[q];
                    q += 1;
                    // description: 1 byte per char for latin1/utf8, 2 for utf16
                    if enc == 1 || enc == 2 {
                        while q + 1 < body.len() && !(body[q] == 0 && body[q + 1] == 0) {
                            q += 2;
                        }
                        q = (q + 2).min(body.len());
                    } else {
                        while q < body.len() && body[q] != 0 {
                            q += 1;
                        }
                        q = (q + 1).min(body.len());
                    }
                    if q < body.len() {
                        let data = body[q..].to_vec();
                        if ptype == 3 {
                            return Some(data);
                        }
                        if front.is_none() {
                            front = Some(data);
                        }
                    }
                }
            }
        }
        p += 10 + size;
    }
    front
}

enum Img {
    Rgb { w: usize, h: usize, data: Vec<u8> },
    Rgba { w: usize, h: usize, data: Vec<u8> },
    Gray { w: usize, h: usize, data: Vec<u8> },
}

fn decode(data: &[u8], target: usize) -> Option<Img> {
    if data.len() > 3 && data[0] == 0xff && data[1] == 0xd8 {
        let mut d = jpeg_decoder::Decoder::new(Cursor::new(data));
        d.read_info().ok()?;
        let (w, h) = {
            let i = d.info()?;
            (i.width as usize, i.height as usize)
        };
        // 内嵌封面常见一两千像素，单核软解全尺寸要好几百毫秒。
        // 让解码器做 DCT 降采样，只要缩到目标尺寸附近就够了。
        if w.max(h) > 2 * target {
            let s = (target * 2).max(16) as u16;
            d.scale(s, s);
        }
        let pixels = d.decode().ok()?;
        let info = d.info()?;
        let (w, h) = (info.width as usize, info.height as usize);
        match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => Some(Img::Rgb { w, h, data: pixels }),
            jpeg_decoder::PixelFormat::L8 => Some(Img::Gray { w, h, data: pixels }),
            _ => None,
        }
    } else if data.len() > 8 && &data[0..8] == b"\x89PNG\r\n\x1a\n" {
        let mut dec = png::Decoder::new(Cursor::new(data));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec.read_info().ok()?;
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).ok()?;
        let w = info.width as usize;
        let h = info.height as usize;
        let bytes = buf[..info.buffer_size()].to_vec();
        match info.color_type {
            png::ColorType::Rgb => Some(Img::Rgb { w, h, data: bytes }),
            png::ColorType::Rgba => Some(Img::Rgba { w, h, data: bytes }),
            png::ColorType::Grayscale => Some(Img::Gray { w, h, data: bytes }),
            _ => None,
        }
    } else {
        None
    }
}

fn avg(img: &Img, x0: usize, y0: usize, x1: usize, y1: usize) -> (u32, u32, u32) {
    let (sw, sh, ch, stride) = match img {
        Img::Rgb { w, h, .. } => (*w, *h, 3usize, *w * 3),
        Img::Rgba { w, h, .. } => (*w, *h, 4usize, *w * 4),
        Img::Gray { w, h, .. } => (*w, *h, 1usize, *w),
    };
    let _ = (sw, sh);
    let data = match img {
        Img::Rgb { data, .. } | Img::Rgba { data, .. } | Img::Gray { data, .. } => data,
    };
    let x1 = x1.min(sw).max(x0 + 1);
    let y1 = y1.min(sh).max(y0 + 1);
    let mut r = 0u32;
    let mut g = 0u32;
    let mut b = 0u32;
    let mut n = 0u32;
    let mut y = y0;
    while y < y1 {
        let row = y * stride;
        let mut x = x0;
        while x < x1 {
            let i = row + x * ch;
            match ch {
                1 => {
                    let v = data[i] as u32;
                    r += v;
                    g += v;
                    b += v;
                }
                4 => {
                    r += data[i] as u32;
                    g += data[i + 1] as u32;
                    b += data[i + 2] as u32;
                }
                _ => {
                    r += data[i] as u32;
                    g += data[i + 1] as u32;
                    b += data[i + 2] as u32;
                }
            }
            n += 1;
            x += 1;
        }
        y += 1;
    }
    let n = n.max(1);
    (r / n, g / n, b / n)
}

fn pack565(r: u32, g: u32, b: u32) -> u16 {
    (((r >> 3) & 0x1f) << 11 | ((g >> 2) & 0x3f) << 5 | ((b >> 3) & 0x1f)) as u16
}

/// Area-average the image down to `d` × `d`, also sampling the accent colour.
fn to_square(img: &Img, d: usize) -> (Vec<u16>, (u16, u16)) {
    let (w, h) = match img {
        Img::Rgb { w, h, .. } => (*w, *h),
        Img::Rgba { w, h, .. } => (*w, *h),
        Img::Gray { w, h, .. } => (*w, *h),
    };
    let mut px = vec![0u16; d * d];
    let mut sr = 0u64;
    let mut sg = 0u64;
    let mut sb = 0u64;
    for dy in 0..d {
        let y0 = dy * h / d;
        let y1 = ((dy + 1) * h / d).max(y0 + 1);
        for dx in 0..d {
            let x0 = dx * w / d;
            let x1 = ((dx + 1) * w / d).max(x0 + 1);
            let (r, g, b) = avg(img, x0, y0, x1, y1);
            sr += r as u64;
            sg += g as u64;
            sb += b as u64;
            px[dy * d + dx] = pack565(r, g, b);
        }
    }
    let n = (d * d) as u64;
    let (ar, ag, ab) = ((sr / n) as u32, (sg / n) as u32, (sb / n) as u32);
    let main = pack565(ar, ag, ab);
    // A lighter, more saturated horizon colour for gradients.
    let lr = (ar + (255 - ar) * 3 / 8).min(255);
    let lg = (ag + (255 - ag) * 3 / 8).min(255);
    let lb = (ab + (255 - ab) * 3 / 8).min(255);
    (px, (main, pack565(lr, lg, lb)))
}

/// Load the cover for `path`; `size` is the square output edge.
pub fn load(path: &str, size: usize) -> Option<Cover> {
    let data = if path.to_ascii_lowercase().ends_with(".flac") {
        flac_picture(path)?
    } else {
        id3_picture(path)?
    };
    let img = decode(&data, size)?;
    let (px, pal) = to_square(&img, size);
    Some(Cover { px, pal })
}
