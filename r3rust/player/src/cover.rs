//! Embedded album art: pull the picture out of FLAC/MP3 files and decode it
//! to a square native texture for the shell. Runs on a worker thread.

use crate::canvas::Pixel;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

#[path = "cover/cache.rs"]
pub(crate) mod cache;

#[derive(Clone)]
pub struct Cover {
    /// Share the native allocation with the decoder cache and every full-size view.
    /// Wrapping the Vec leaves its pixel buffer in place.
    pub px: Arc<Vec<Pixel>>,
    /// Accent colours sampled from the artwork (main, secondary).
    pub pal: (Pixel, Pixel),
}

// None remains a retryable failure. Only a complete metadata walk can
// produce Absent; a failed decode (including a size limit) never does.
#[derive(Clone)]
enum Artwork<T> {
    Image(T),
    Absent,
}

impl<T> Artwork<T> {
    fn image(self) -> Option<T> {
        match self { Self::Image(value) => Some(value), Self::Absent => None }
    }
}

/// 内嵌封面原始数据上限。设备只有 56MB 内存，超大内嵌图在解码时会瞬间
/// 吃掉几十 MB 直接触发内核 OOM，而这种尺寸在 480 宽屏上根本看不出区别。
const MAX_PIC_BYTES: usize = 4 * 1024 * 1024;

/// 解码后像素数据上限（RGB/RGBA 展开后）。超过就放弃封面，改用默认封面。
const MAX_DECODE_BYTES: usize = 4 * 1024 * 1024;

/// 渐进式 JPEG 仍按未压缩的全部 DCT 系数限制尺寸。大图按 MCU 行无损压缩，
/// 但最坏情况每个系数均非零，此时按原布局保存（1280² 三分量约 9.4 MiB）。
const MAX_COEFF_BYTES: usize = 10 * 1024 * 1024;

/// 曲库缩略图线程和播放器封面线程都会调用 `load`，两份解码缓冲叠加曾把
/// 56MB 的设备直接打到 OOM，所以解码在这里串行化。
static DECODE_LOCK: Mutex<()> = Mutex::new(());

fn be32(b: &[u8], o: usize) -> usize {
    ((b[o] as usize) << 24) | ((b[o + 1] as usize) << 16) | ((b[o + 2] as usize) << 8) | b[o + 3] as usize
}

fn syncsafe(b: &[u8]) -> usize {
    ((b[0] as usize & 0x7f) << 21)
        | ((b[1] as usize & 0x7f) << 14)
        | ((b[2] as usize & 0x7f) << 7)
        | (b[3] as usize & 0x7f)
}

fn flac_picture_data(b: &[u8]) -> Option<(usize, &[u8])> {
    if b.len() < 8 {
        return None;
    }
    let ptype = be32(b, 0);
    let mime_len = be32(b, 4);
    // 所有长度都来自文件字节；32 位设备上 unchecked 加法会回绕，曾导致
    // 越过边界 panic 或把音频字节当封面。逐步 checked 并返回 None。
    let p = 8usize.checked_add(mime_len)?;
    let p = p.checked_add(4)?;
    if p > b.len() {
        return None;
    }
    let desc_len = be32(b, p - 4);
    let p0 = p.checked_add(desc_len)?;
    let data_start = p0.checked_add(20)?;
    if data_start > b.len() {
        return None;
    }
    let data_len = be32(b, p0 + 16);
    let data_end = data_start.checked_add(data_len)?;
    if data_end > b.len() {
        return None;
    }
    Some((ptype, &b[data_start..data_end]))
}

/// Pull the first front-cover picture from a FLAC file's metadata blocks.
fn flac_picture(path: &str) -> Option<Artwork<Vec<u8>>> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 4];
    f.read_exact(&mut hdr).ok()?;
    if &hdr != b"fLaC" {
        return None;
    }
    let mut first: Option<Vec<u8>> = None;
    let mut first_block = true;
    let mut complete = true;
    loop {
        let mut bh = [0u8; 4];
        f.read_exact(&mut bh).ok()?;
        let last = bh[0] & 0x80 != 0;
        let ty = bh[0] & 0x7f;
        let len = ((bh[1] as usize) << 16) | ((bh[2] as usize) << 8) | bh[3] as usize;
        // Unsupported blocks and any PICTURE (even malformed or too
        // large) rule out a durable negative result.
        complete &= if first_block { ty == 0 && len == 34 } else { matches!(ty, 1..=5) };
        first_block = false;
        if ty == 6 && len > 32 && len <= MAX_PIC_BYTES {
            let mut b = vec![0u8; len];
            f.read_exact(&mut b).ok()?;
            if let Some((ptype, data)) = flac_picture_data(&b) {
                if ptype == 3 {
                    return Some(Artwork::Image(data.to_vec())); // front cover wins
                }
                if first.is_none() {
                    first = Some(data.to_vec());
                }
            }
        } else {
            f.seek(SeekFrom::Current(len as i64)).ok()?;
        }
        if last {
            break;
        }
    }
    if let Some(data) = first { return Some(Artwork::Image(data)); }
    if !complete { return None }
    // Seeking beyond EOF succeeds. Verify the frame sync after the last
    // block, including when the only metadata is STREAMINFO.
    let mut sync = [0u8; 4];
    f.read_exact(&mut sync).ok()?;
    (sync[0] == 0xff && sync[1] & 0xfe == 0xf8 && sync[2] >> 4 != 0
        && sync[2] & 15 != 15 && sync[3] & 1 == 0).then_some(Artwork::Absent)
}

/// Pull the APIC frame out of an ID3v2 tag at the start of an MP3.
fn id3_picture(path: &str) -> Option<Artwork<Vec<u8>>> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 10];
    if f.read(&mut hdr).ok()? != 10 || &hdr[0..3] != b"ID3" {
        return None;
    }
    let ver = hdr[3];
    let total = syncsafe(&hdr[6..10]);
    if total == 0 || total > MAX_PIC_BYTES {
        return None;
    }
    // Keep the existing best-effort APIC extraction. Cache absence only
    // for ordinary, fully parsed v2.3/4 tags (no extended header/flags).
    let mut complete = matches!(ver, 3 | 4) && hdr[4..6] == [0, 0]
        && hdr[6..].iter().all(|v| *v < 128)
        && path.get(path.len().saturating_sub(4)..).is_some_and(|s| s.eq_ignore_ascii_case(".mp3"));
    let mut b = vec![0u8; total];
    f.read_exact(&mut b).ok()?;
    let mut p = 0usize;
    let mut front: Option<Vec<u8>> = None;
    while p + 10 <= b.len() {
        let id = &b[p..p + 4];
        if id[0] == 0 {
            break;
        }
        complete &= id != b"APIC" && id.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && b[p+8..p+10] == [0, 0]
            && (ver != 4 || b[p+4..p+8].iter().all(|v| *v < 128));
        let size = if ver >= 4 {
            syncsafe(&b[p + 4..p + 8])
        } else {
            be32(&b, p + 4)
        };
        // 畸形帧长不能回绕，也不能让 p 不前进造成死循环。
        let Some(frame_end_raw) = p.checked_add(10).and_then(|n| n.checked_add(size)) else {
            break;
        };
        let frame_end = frame_end_raw.min(b.len());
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
                            return Some(Artwork::Image(data));
                        }
                        if front.is_none() {
                            front = Some(data);
                        }
                    }
                }
            }
        }
        if frame_end_raw > b.len() {
            break;
        }
        complete &= size > 0;
        p = frame_end_raw;
    }
    if let Some(data) = front { return Some(Artwork::Image(data)); }
    if !complete || p == 0 || !b[p..].iter().all(|&v| v == 0) { return None }
    let mut sync = [0u8; 4];
    f.read_exact(&mut sync).ok()?;
    (sync[0] == 0xff && sync[1] & 0xe6 == 0xe2 && sync[1] & 0x18 != 0x08
        && sync[2] >> 4 != 15 && sync[2] & 12 != 12).then_some(Artwork::Absent)
}

enum Img {
    Rgb { w: usize, h: usize, data: Vec<u8> },
    Rgba { w: usize, h: usize, data: Vec<u8> },
    Gray { w: usize, h: usize, data: Vec<u8> },
}

impl Img {
    fn dims(&self) -> (usize, usize) {
        match self {
            Img::Rgb { w, h, .. } | Img::Rgba { w, h, .. } | Img::Gray { w, h, .. } => (*w, *h),
        }
    }
}

fn decode_jpeg(data: &[u8], target: usize, dc_thumbnail: bool) -> Option<Img> {
    decode_jpeg_ex(data, target, dc_thumbnail).map(|(img, _)| img)
}

/// 返回实际是否启用了 DC 路径；`decode_jpeg` 供生产使用，测试用本函数
/// 验证扫描结构和尺寸闸门，而不是只凭请求参数推断。
fn decode_jpeg_ex(data: &[u8], target: usize, dc_thumbnail: bool) -> Option<(Img, bool)> {
    let mut d = jpeg_decoder::Decoder::new(Cursor::new(data));
    d.set_dc_thumbnail(dc_thumbnail);
    // A second 1280×1280 4:4:4 image must not displace the active Home
    // layers. Keep exact coefficients in sparse rows between JPEG scans.
    d.set_compact_progressive(true);
    d.read_info().ok()?;
    let i = d.info()?;
    // 稀疏行与 DC 小图均不放宽原有边界。按每分量 ceil(w/8)×ceil(h/8)×64×2
    // 字节估算，超限就不进 decode，避免异常图片挤占播放和界面使用的内存。
    if i.coding_process == jpeg_decoder::CodingProcess::DctProgressive {
        let comps = match i.pixel_format {
            jpeg_decoder::PixelFormat::L8 | jpeg_decoder::PixelFormat::L16 => 1,
            jpeg_decoder::PixelFormat::CMYK32 => 4,
            _ => 3,
        };
        let bw = (i.width as usize + 7) / 8;
        let bh = (i.height as usize + 7) / 8;
        let coeff_bytes = bw
            .checked_mul(bh)
            .and_then(|n| n.checked_mul(64))
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| n.checked_mul(comps));
        if coeff_bytes.map(|n| n > MAX_COEFF_BYTES).unwrap_or(true) {
            return None;
        }
    }
    let (w, h) = (i.width as usize, i.height as usize);
    // 内嵌封面常见一两千像素，单核软解全尺寸要好几百毫秒。让解码器做
    // DCT 降采样：它在 1/8、1/4、1/2、1 里选第一个不小于请求尺寸的档位，
    // 所以请求值就填 target 本身——若多留一倍余量，1280 的图会因 1/2 档
    // 只有 640 < 672 而跳回全尺寸，多出近 10MB 分量平面和输出缓冲。
    let (ow, oh) = if w.max(h) > 2 * target {
        let s = target.clamp(16, u16::MAX as usize) as u16;
        match d.scale(s, s) {
            Ok((sw, sh)) => (sw as usize, sh as usize),
            Err(_) => (w, h),
        }
    } else {
        (w, h)
    };
    // 在真正分配解码缓冲之前按输出尺寸拦截超大图；只在 decode 之后
    // 检查 pixels.len() 时，几十 MB 已经分配出去，可能先触发 OOM。
    let bytes_per_pixel = match i.pixel_format {
        jpeg_decoder::PixelFormat::L8 | jpeg_decoder::PixelFormat::L16 => 1,
        jpeg_decoder::PixelFormat::CMYK32 => 4,
        _ => 3,
    };
    if ow
        .checked_mul(oh)
        .and_then(|n| n.checked_mul(bytes_per_pixel))
        .is_none_or(|n| n > MAX_DECODE_BYTES)
    {
        return None;
    }
    // 未显式 scale 时 dct_scale=8；必须再次确认是 1/8 档。
    // 尚未解析 SOS，此时关闭请求即可继续普通完整解码，无需重建解码器。
    if dc_thumbnail && d.idct_scale() != Some(1) {
        d.set_dc_thumbnail(false);
    }
    let pixels = d.decode().ok()?;
    if pixels.len() > MAX_DECODE_BYTES {
        return None;
    }
    let info = d.info()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let used_dc = d.is_dc_thumbnail();
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => Some((Img::Rgb { w, h, data: pixels }, used_dc)),
        jpeg_decoder::PixelFormat::L8 => Some((Img::Gray { w, h, data: pixels }, used_dc)),
        _ => None,
    }
}

fn decode(data: &[u8], target: usize) -> Option<Img> {
    decode_with_status(data, target).map(|(img, _)| img)
}

fn decode_with_status(data: &[u8], target: usize) -> Option<(Img, bool)> {
    if data.len() > 3 && data[0] == 0xff && data[1] == 0xd8 {
        // 只有曲库小图值得尝试 DC 路径：实际是否可用由解码器在 scale 后
        // 按 dct_scale==1 和扫描结构决定。播放页 336px 始终完整解码。
        let dc_enabled = target <= 150
            && std::env::var_os("R3_JPEG_DC").map(|v| v != "0").unwrap_or(true);
        if dc_enabled {
            if let Some((img, used)) = decode_jpeg_ex(data, target, true) {
                return Some((img, used));
            }
        }
        decode_jpeg_ex(data, target, false).map(|(img, _)| (img, false))
    } else if data.len() > 8 && &data[0..8] == b"\x89PNG\r\n\x1a\n" {
        let mut dec = png::Decoder::new(Cursor::new(data));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec.read_info().ok()?;
        // PNG 解码器不支持像 JPEG 那样按比例降采样，只能整图解码。
        // 所以先按尺寸估算内存，超限就直接放弃，交给默认封面。
        let out_size = reader.output_buffer_size();
        if out_size > MAX_DECODE_BYTES {
            return None;
        }
        let mut buf = vec![0u8; out_size];
        let info = reader.next_frame(&mut buf).ok()?;
        let w = info.width as usize;
        let h = info.height as usize;
        // 直接复用解码缓冲，避免再复制一份同样大的像素数据。
        buf.truncate(info.buffer_size());
        match info.color_type {
            png::ColorType::Rgb => Some((Img::Rgb { w, h, data: buf }, false)),
            png::ColorType::Rgba => Some((Img::Rgba { w, h, data: buf }, false)),
            png::ColorType::Grayscale => Some((Img::Gray { w, h, data: buf }, false)),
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

/// Area-average the image down to `d` × `d`, also sampling the accent colour.
fn to_square(img: &Img, d: usize) -> (Vec<Pixel>, (Pixel, Pixel)) {
    let (w, h) = match img {
        Img::Rgb { w, h, .. } => (*w, *h),
        Img::Rgba { w, h, .. } => (*w, *h),
        Img::Gray { w, h, .. } => (*w, *h),
    };
    let mut px = vec![Pixel::default(); d * d];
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
            px[dy * d + dx] = crate::canvas::rgb(r, g, b);
        }
    }
    let n = (d * d) as u64;
    let (ar, ag, ab) = ((sr / n) as u32, (sg / n) as u32, (sb / n) as u32);
    let main = crate::canvas::rgb(ar, ag, ab);
    // A lighter, more saturated horizon colour for gradients.
    let lr = (ar + (255 - ar) * 3 / 8).min(255);
    let lg = (ag + (255 - ag) * 3 / 8).min(255);
    let lb = (ab + (255 - ab) * 3 / 8).min(255);
    (px, (main, crate::canvas::rgb(lr, lg, lb)))
}

/// 同一专辑的连续曲目通常内嵌完全相同的封面。只保留最近一张原始图片和
/// 对应尺寸的结果；只有字节完全一致才复用，不能按目录或文件大小推断。
/// 原图超过 512KB 时不缓存，避免为了省瞬时峰值而长期占用大块内存。
struct LastDecoded {
    bytes: Vec<u8>,
    size: usize,
    cover: Cover,
}

static LAST_DECODED: Mutex<Option<LastDecoded>> = Mutex::new(None);
const LAST_DECODED_MAX_PICTURE: usize = 512 * 1024;

/// Load the cover for `path`; `size` is the square output edge.
pub fn load(path: &str, size: usize) -> Option<Cover> {
    cache::load(path, size)
}

/// A speculative request may read an existing texture but must never
/// enter the decoder queue ahead of a missing visible cover.
pub(crate) fn cached(path: &str, size: usize) -> Option<Cover> {
    cache::cached(path, size)
}

fn original(path: &str, size: usize, background: bool) -> Option<Artwork<Cover>> {
    // A speculative thumbnail must never queue up behind a visible request.
    let _decode_guard = if background {
        DECODE_LOCK.try_lock().ok()?
    } else {
        DECODE_LOCK.lock().unwrap_or_else(|p| p.into_inner())
    };
    let memprof = std::env::var_os("R3_MEMPROF").is_some();
    let started = std::time::Instant::now();
    let picture = if path.to_ascii_lowercase().ends_with(".flac") {
        flac_picture(path)?
    } else if path.to_ascii_lowercase().ends_with(".ape"){
        let tags=ape_decoder::read_tag(&mut File::open(path).ok()?).ok()??;
        let art=&tags.field("Cover Art (Front)")?.value;
        let start=art.iter().position(|&b|b==0)?+1;
        Artwork::Image(art.get(start..)?.to_vec())
    } else {
        id3_picture(path)?
    };
    let Artwork::Image(data) = picture else { return Some(Artwork::Absent) };
    if memprof {
        eprintln!(
            "covermem begin size={size} picture={} jpeg={} path={path}",
            data.len(),
            data.starts_with(&[0xff, 0xd8]),
        );
    }
    {
        let mut last = LAST_DECODED.lock().unwrap();
        if let Some(hit) = last.as_ref().filter(|c| c.size == size && c.bytes == data) {
            if std::env::var_os("R3_COVER_STATS").is_some() || memprof {
                eprintln!("cover cache=hit size={size} picture_bytes={} path={path}", data.len());
            }
            return Some(Artwork::Image(hit.cover.clone()));
        }
        *last = None;
    }
    let (img, used_dc) = decode_with_status(&data, size)?;
    let (decoded_w, decoded_h) = img.dims();
    let decoded_bytes = decoded_w * decoded_h * 4;
    let (px, pal) = to_square(&img, size);
    if memprof {
        eprintln!(
            "covermem end size={size} decoded={decoded_bytes} out={} dc={used_dc} elapsed_ms={} path={path}",
            px.len() * crate::canvas::PIXEL_BYTES,
            started.elapsed().as_millis(),
        );
    }
    let cover = Cover { px: Arc::new(px), pal };
    // A background pass already has its own disk destination. Do not
    // retain a speculative picture and its source bytes in idle RAM.
    if !background && data.len() <= LAST_DECODED_MAX_PICTURE {
        let mut last = LAST_DECODED.lock().unwrap();
        *last = Some(LastDecoded { bytes: data, size, cover: cover.clone() });
    }
    Some(Artwork::Image(cover))
}

#[cfg(test)]
mod tests {
    // QA harness 通过 `#[path]` 直接包含本文件；正式 `r3player` 是单一
    // bin target，避免同名 lib/bin 的原生库链接元数据互相影响。
    use super::*;

    #[test]
    fn only_complete_metadata_with_no_picture_can_report_absence() {
        let dir = std::env::temp_dir().join(format!("r3-cover-absent-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let flac = dir.join("plain.flac");
        let mp3 = dir.join("plain.mp3");
        let flac = flac.to_str().unwrap();
        let mp3 = mp3.to_str().unwrap();
        assert!(flac_picture(flac).is_none() && id3_picture(mp3).is_none());

        let mut file = b"fLaC\x00\x00\x00\x22".to_vec();
        file.extend_from_slice(&[0; 34]);
        file.extend_from_slice(&[0x81, 0, 0, 2, 0, 0, 0xff, 0xf8, 0xc9, 0x18]);
        std::fs::write(flac, &file).unwrap();
        assert!(matches!(flac_picture(flac), Some(Artwork::Absent)));
        for (ty, len) in [(0x86, 2), (0x81, 99), (0xff, 2)] {
            file[42] = ty;
            file[45] = len;
            std::fs::write(flac, &file).unwrap();
            assert!(flac_picture(flac).is_none());
        }

        let mut tag = b"ID3\x03\0\0\0\0\0\x0cTIT2\0\0\0\x02\0\0\0X\xff\xfb\x90\0".to_vec();
        for version in [3, 4] {
            tag[3] = version;
            std::fs::write(mp3, &tag).unwrap();
            assert!(matches!(id3_picture(mp3), Some(Artwork::Absent)));
        }
        for (index, value) in [(5, 0x40), (17, 0x82), (17, 5), (22, 0)] {
            let mut broken = tag.clone();
            broken[index] = value;
            std::fs::write(mp3, broken).unwrap();
            assert!(id3_picture(mp3).is_none());
        }
        tag[10..14].copy_from_slice(b"APIC");
        std::fs::write(mp3, tag).unwrap();
        assert!(id3_picture(mp3).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn malformed_picture_lengths_do_not_wrap_or_loop() {
        let mut b = vec![0u8; 32];
        b[0..4].copy_from_slice(&3u32.to_be_bytes());
        // mime_len = 0xFFFFFFF8：在 32 位 usize 上 8 + mime_len 会回绕成 0。
        b[4..8].copy_from_slice(&0xffff_fff8u32.to_be_bytes());
        assert!(flac_picture_data(&b).is_none());
        let mut id3 = b"ID3\x03\x00\x00\x00\x00\x00\x08".to_vec();
        id3.extend_from_slice(b"TIT2");
        id3.extend_from_slice(&0xffff_fff6u32.to_be_bytes());
        id3.extend_from_slice(&[0, 0]);
        let path = std::env::temp_dir().join(format!("r3-cover-id3-{}.bin", std::process::id()));
        std::fs::write(&path, &id3).unwrap();
        let name = path.to_string_lossy().into_owned();
        assert!(id3_picture(&name).is_none());
        let _ = std::fs::remove_file(&path);
    }
    use std::path::PathBuf;

    fn assert_same_image(actual: Img, expected: Img, sample: &str, target: usize) {
        let (aw, ah) = actual.dims();
        let (ew, eh) = expected.dims();
        assert_eq!((aw, ah), (ew, eh), "{sample} target={target} 尺寸不同");
        let (aformat, adata) = match actual {
            Img::Rgb { data, .. } => ("rgb", data),
            Img::Rgba { data, .. } => ("rgba", data),
            Img::Gray { data, .. } => ("gray", data),
        };
        let (eformat, edata) = match expected {
            Img::Rgb { data, .. } => ("rgb", data),
            Img::Rgba { data, .. } => ("rgba", data),
            Img::Gray { data, .. } => ("gray", data),
        };
        assert_eq!(aformat, eformat, "{sample} target={target} 像素格式不同");
        assert_eq!(adata, edata, "{sample} target={target} 像素不同");
    }

    #[test]
    fn deterministic_mutation_smoke() {
        if std::env::var_os("R3_COVER_FUZZ").is_none() {
            eprintln!("跳过：设置 R3_COVER_FUZZ=1 启用确定性变异");
            return;
        }
        let Ok(dir) = std::env::var("R3_COVER_TEST_SAMPLES") else {
            panic!("R3_COVER_FUZZ 需要 R3_COVER_TEST_SAMPLES");
        };
        let root = PathBuf::from(dir);
        let mut sources: Vec<_> = std::fs::read_dir(root)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("dc-on-") && n.ends_with(".jpg"))
                    .unwrap_or(false)
            })
            .collect();
        sources.sort();
        assert!(!sources.is_empty());

        let mut state = 0x5233_DC4A_1962u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut cases = 0usize;
        for path in sources {
            let original = std::fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            for case in 0..96 {
                let mut bytes = original.clone();
                let mutations = 1 + (next() % 3) as usize;
                for _ in 0..mutations {
                    if bytes.len() > 4 {
                        let at = 2 + (next() as usize % (bytes.len() - 2));
                        bytes[at] ^= (next() & 0xff) as u8;
                    }
                }
                if case % 5 == 0 && bytes.len() > 8 {
                    bytes.truncate(2 + next() as usize % (bytes.len() - 2));
                }
                for target in [60usize, 150] {
                    let dc = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        decode_jpeg_ex(&bytes, target, true)
                    }));
                    let full = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        decode_jpeg(&bytes, target, false)
                    }));
                    let dc = dc.unwrap_or_else(|_| {
                        panic!("{name} 变异 {case} target={target} DC 路径 panic")
                    });
                    let full = full.unwrap_or_else(|_| {
                        panic!("{name} 变异 {case} target={target} 完整路径 panic")
                    });
                    if let (Some((actual, _)), Some(expected)) = (dc, full) {
                        assert_same_image(actual, expected, &name, target);
                    }
                    cases += 1;
                }
            }
        }
        eprintln!("确定性变异 smoke：{cases} 次解码未 panic");
    }

    #[test]
    fn qa_samples_match_full_decode_and_size_gates() {
        // 真实样本由 QA 脚本从设备封面提取，不随源码提交。
        let Ok(dir) = std::env::var("R3_COVER_TEST_SAMPLES") else {
            eprintln!("跳过：未设置 R3_COVER_TEST_SAMPLES");
            return;
        };
        let root = PathBuf::from(dir);
        let mut files: Vec<_> = std::fs::read_dir(&root)
            .unwrap_or_else(|e| panic!("读取 {} 失败: {e}", root.display()))
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("jpg"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        assert!(!files.is_empty(), "QA 样本目录没有 JPEG");

        let mut compared = 0usize;
        let mut dc_eligible = 0usize;
        for path in files {
            let bytes = std::fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            for target in [60usize, 130, 150, 336] {
                let expected = decode_jpeg(&bytes, target, false);
                let actual = decode(&bytes, target);
                let corrupted = name.starts_with("bad-");
                match expected {
                    Some(expected) => {
                        let actual = actual.unwrap_or_else(|| {
                            panic!("{name} target={target} 完整解码成功但生产路径失败")
                        });
                        assert_same_image(actual, expected, &name, target);
                        compared += 1;
                    }
                    None if !corrupted => {
                        assert!(
                            actual.is_none(),
                            "{name} target={target} 有效样本完整解码失败但生产路径成功"
                        );
                    }
                    None => {
                        // 损坏若只影响 AC，完整解码会失败，而 DC 缩略图可以
                        // 合法地忽略这部分数据；这里只要求不 panic。若两者
                        // 都成功，仍必须逐像素一致。
                        if let Some(actual) = actual {
                            if let Some(expected) = decode_jpeg(&bytes, target, false) {
                                assert_same_image(actual, expected, &name, target);
                            }
                        }
                    }
                }

                if !corrupted && std::env::var_os("R3_COVER_TEST_VERBOSE").is_some() {
                    let mut probe = jpeg_decoder::Decoder::new(Cursor::new(&bytes));
                    probe.set_dc_thumbnail(true);
                    if probe.read_info().is_ok() {
                        let w = probe.info().map(|i| i.width).unwrap_or(0);
                        let h = probe.info().map(|i| i.height).unwrap_or(0);
                        if w.max(h) as usize > 2 * target {
                            let _ = probe.scale(target.max(16) as u16, target.max(16) as u16);
                        }
                        eprintln!("尺寸 {name} target={target} scale={:?}", probe.idct_scale());
                    }
                }

                if !corrupted && name.starts_with("dc-on-") {
                    let (_, used_dc) = decode_jpeg_ex(&bytes, target, true)
                        .unwrap_or_else(|| panic!("{name} target={target} DC 探针解码失败"));
                    if target <= 150 {
                        assert!(used_dc, "{name} target={target} 应实际启用 DC");
                        if std::env::var_os("R3_COVER_TEST_VERBOSE").is_some() {
                            eprintln!("DC 启用 {name} target={target}");
                        }
                        dc_eligible += 1;
                    } else {
                        assert!(!used_dc, "{name} target={target} 不得启用 DC");
                    }
                }
            }
        }
        eprintln!("真实封面比较 {compared} 组，DC 可用目标 {dc_eligible} 组");
        assert!(compared > 0, "没有任何可比较的成功解码");
    }

}

/// Decode a local screensaver photograph on a worker. Share the album
/// decoder's memory guard and aspect-fill the portrait display, never stretch.
pub(crate) fn screen_photo(path: &std::path::Path) -> Option<Vec<Pixel>> {
    let _guard = DECODE_LOCK.lock().ok()?;
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_PIC_BYTES as u64 {return None}
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_PIC_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_PIC_BYTES {return None}
    let img = decode(&bytes,480)?;
    drop(bytes);
    let (w,h) = match &img {
        Img::Rgb{w,h,..} | Img::Rgba{w,h,..} | Img::Gray{w,h,..} => (*w,*h),
    };
    if w==0 || h==0 {return None}
    let cw = w.min((h*2/3).max(1));
    let ch = h.min((w*3/2).max(1));
    let left=(w-cw)/2;
    let top=(h-ch)/2;
    let mut pixels=Vec::with_capacity(480*720);
    for y in 0..720 {
        let y0=top+y*ch/720;
        let y1=(top+(y+1)*ch/720).max(y0+1);
        for x in 0..480{
            let x0=left+x*cw/480;
            let x1=(left+(x+1)*cw/480).max(x0+1);
            let (r,g,b)=avg(&img,x0,y0,x1,y1);
            pixels.push(crate::canvas::rgb(r,g,b));
        }
    }
    Some(pixels)
}
