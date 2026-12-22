//! Native wallpaper, widget glass, glyphs and individual launcher tiles.
use crate::canvas::{art_pixel, components, from_components, rgb, AppTile, Canvas, Pixel, ART_BYTES};
use std::sync::OnceLock;

// Expand once at compile time. Keep only the target-native read-only pixels,
// shared by the home screen, pager, lock screen and empty switcher gesture.
const fn texture<const N: usize>(bytes: &[u8]) -> [Pixel; N] {
    assert!(bytes.len() == N * ART_BYTES);
    let mut pixels = [0; N];
    let mut i = 0;
    while i < N {
        pixels[i] = art_pixel(bytes, i);
        i += 1;
    }
    pixels
}
pub fn sky() -> &'static [Pixel] {
    static LAKE: [Pixel; 480 * 720] = texture(include_bytes!("../../../assets/wallpapers/lake.rgb"));
    &LAKE
}

// A half-resolution widget texture only. It has no wallpaper ID or sleeve.
pub(crate) fn draw_glass(c: &mut Canvas, sx: i32, sy: i32, x: i32, y: i32,
                         w: i32, h: i32, radius: i32, alpha: u32) {
    static GLASS: [Pixel; 240 * 360] = texture(include_bytes!("../../../assets/wallpapers/glass.rgb"));
    let cw = ((w + 1) / 2).clamp(1, 240);
    let ch = ((h + 1) / 2).clamp(1, 360);
    c.blit_crop_rrect(&GLASS, 240, (sx / 2).clamp(0, 240 - cw), (sy / 2).clamp(0, 360 - ch),
                      cw, ch, x, y, w, h, radius, alpha);
}
pub fn star(c: &mut Canvas, x: i32, y: i32, col: Pixel) {
        let p = [
            (0, -15),
            (5, -5),
            (16, -4),
            (8, 4),
            (10, 15),
            (0, 10),
            (-10, 15),
            (-8, 4),
            (-16, -4),
            (-5, -5),
            (0, -15),
        ];
        for w in p.windows(2) {
            c.line(x + w[0].0, y + w[0].1, x + w[1].0, y + w[1].1, 3, col)
        }
    }
pub fn symbol(c: &mut Canvas, name: &str, x: i32, y: i32, col: Pixel) {
    macro_rules! mask {
        ($n:literal,$s:literal) => {{
            let data: &[u8; $s * $s] = include_bytes!(concat!("../../../assets/icons/", $n, ".mask"));
            c.blend_mask(data, $s, $s, x - $s / 2, y - $s / 2, col, 255)
        }};
    }
    match name {
        "playTune" => mask!("playTune", 29),
        "libraryStack" => mask!("libraryStack", 29),
        "appearance" => mask!("appearance", 29),
        "settings" => mask!("settings", 29),
        "wheel" => mask!("wheel", 29),
        "usbPortIO" => mask!("usbPortIO", 29),
        "lampIO" => mask!("lampIO", 29),
        "battery" => mask!("battery", 29),
        "time" => mask!("time", 29),
        "erase" => mask!("erase", 29),
        "hiRes" => mask!("hiRes", 29),
        "remoteIO" => mask!("remoteIO", 29),
        "info" => mask!("info", 29),
        "wavePro" => mask!("wavePro", 29),
        "eq" => mask!("eq", 29),
        "gainPro" => mask!("gainPro", 29),
        "fieldPro" => mask!("fieldPro", 29),
        "panelPro" => mask!("panelPro", 29),
        "timingPro" => mask!("timingPro", 29),
        "sliders" => mask!("sliders", 29),
        "moon" => mask!("moon", 29),
        "sun" => mask!("sun", 29),
        "photo" => mask!("photo", 29),
        "brush" => mask!("brush", 29),
        "clock" => mask!("clock", 29),
        "usageIO" => mask!("usageIO", 29),
        "cloud4" => mask!("cloud4", 29),
        "power" => mask!("power", 29),
        "speed" => mask!("speed", 29),
        "plus" => mask!("plus", 29),
        "right" => mask!("right", 29),
        "tick" => mask!("tick", 29),
        "minusCircle" => mask!("minusCircle", 29),
        "drag" => mask!("drag", 29),
        "recent" => mask!("recent", 29),
        "frequent" => mask!("frequent", 29),
        "cpuChip" => mask!("cpuChip", 29),
        "dacChip" => mask!("dacChip", 29),
        "phones" => mask!("phones", 29),
        "storage" => mask!("storage", 29),
        "rotate" => mask!("rotate", 29),
        "loop4" => mask!("loop4", 29),
        "player" => mask!("player", 29),
        "hourglass" => mask!("hourglass", 29),
        "musicSolid" => mask!("musicSolid", 29),
        "day" => mask!("day", 29),

        "play" => mask!("play", 36),
        "pause" => mask!("pause", 36),
        "next" => mask!("next", 34),
        "prev" => mask!("prev", 34),
        "queue" => mask!("queue", 28),
        "wifi" => mask!("wifi", 24),
        "bluetooth" => mask!("bluetooth", 23),
        "speaker" => mask!("speaker", 24),
        "lock" => mask!("lock", 21),
        "back" => mask!("back", 34),
        "heart" => mask!("heart", 36),
        "heartOn" => mask!("heartOn", 36),
        "down" => mask!("down", 34),
        "more" => mask!("more", 34),
        "library" => mask!("library", 34),
        "lyrics" => mask!("lyrics", 35),
        "search" => mask!("search", 34),
        "sort" => mask!("sort", 32),
        "repeat" => mask!("repeat", 34),
        "star" => star(c,x,y,col),
        "shuffle" => mask!("shuffle", 34),
        "disc" => mask!("disc", 34),
        "folder" => mask!("folder", 36),
        "undo" => mask!("undo", 31),
        "grid" => mask!("grid4", 31),
        _ => {}
    }
}
pub fn tile(c: &mut Canvas, id: u8, cx: i32, cy: i32, size: i32, time: &str, material: i32) {
    let sec=if matches!(id,3|12|14){crate::shell::timepiece::unix().rem_euclid(60) as i32}else{0};
    timed_tile(c,id,cx,cy,size,time,material,sec);
}
fn tile_data(id: u8, material: i32) -> &'static AppTile {
    macro_rules! asset {
        ($n:literal) => {
            if material == 0 {
                include_bytes!(concat!("../../../assets/icons/", $n, ".tile"))
            } else if material==1 {
                include_bytes!(concat!("../../../assets/icons/", $n, "-clear.tile"))
            } else {
                include_bytes!(concat!("../../../assets/icons/", $n, "-flat.tile"))
            }
        };
    }
    match id {
        1 => asset!("music"),
        2 => asset!("audiobook"),
        3 | 12 | 14 => asset!("clock"),
        4 => asset!("settings"),
        5 => asset!("fileManager"),
        6 => asset!("folders"),
        7 => asset!("eq"),
        8 => asset!("albums"),
        9 => asset!("artists"),
        13 => asset!("queue"),
        16 => asset!("collections"),
        _ => asset!("now"),
    }
}
// Small system badges and the large audiobook icon are rasterised directly
// from the SVG. No first-use resampling or per-material cache on the device.
fn exact_tile(id: u8, material: i32, size: i32) -> Option<(&'static [u8], usize)> {
    const BADGES: &[u8; 3 * 5 * 34 * 34 * (ART_BYTES + 1)] =
        include_bytes!("../../../assets/icons/icons-34.tile");
    const PREVIEWS: &[u8; 3 * 4 * 47 * 47 * (ART_BYTES + 1)] =
        include_bytes!("../../../assets/icons/icons-47.tile");
    const BOOKS: &[u8; 3 * 172 * 172 * (ART_BYTES + 1)] =
        include_bytes!("../../../assets/icons/icons-172.tile");
    let m = match material { 0 => 0, 1 => 1, _ => 2 };
    match (size, id) {
        (120, _) => Some((tile_data(id, material), 0)),
        (34, 1..=5) => Some((BADGES, 5 * m + id as usize - 1)),
        (47, 1..=4) => Some((PREVIEWS, 4 * m + id as usize - 1)),
        (172, 2) => Some((BOOKS, m)),
        _ => None,
    }
}

pub fn timed_tile(c:&mut Canvas,id:u8,cx:i32,cy:i32,size:i32,time:&str,material:i32,sec:i32) {
    let clock = matches!(id, 3 | 12 | 14);
    let face = if clock { 3 } else { id };
    if let Some((data, index)) = exact_tile(face, material, size) {
        c.blend_tile(data, size, index, cx - size / 2, cy - size / 2);
    } else if clock && (1..120).contains(&size) {
        scaled_dial(c, tile_data(face, material), cx, cy, size);
    } else {
        let data = tile_data(face, material);
        for y in 0..size {
            for x in 0..size {
                let i = ((y * 120 / size) * 120 + x * 120 / size) as usize;
                let a = data[120 * 120 * ART_BYTES + i];
                if a != 0 {
                    c.blend(cx - size / 2 + x, cy - size / 2 + y, art_pixel(data, i), a as u32);
                }
            }
        }
    }
    if clock {
        super::dial::hands(c,cx,cy,size,time,sec);
    }
}

// Area filter on the original mask and premultiplied colour. Retain the
// single-copy path at 120 px. Downscaling cannot skip a thin tick or let
// transparent black leak through the glass rim. Fixed point, no allocations.
fn scaled_dial(c:&mut Canvas,data:&AppTile,cx:i32,cy:i32,size:i32){
    let left=cx-size/2;
    let top=cy-size/2;
    sample_dial(data, size, |x, y, color, alpha| {
        c.blend(left + x, top + y, color, alpha as u32);
    });
}

fn sample_dial(data: &AppTile, size: i32, mut emit: impl FnMut(i32, i32, Pixel, u8)) {
    // Pixel footprints and overlaps use the same integer lattice.
    for y in 0..size{
        let (t,b)=(120*y,120*(y+1));
        for x in 0..size{
            let (l,r)=(120*x,120*(x+1));
            let (mut a,mut red,mut green,mut blue)=(0,0,0,0);
            for j in t/size..=(b-1)/size{
                let dy=b.min((j+1)*size)-t.max(j*size);
                for i in l/size..=(r-1)/size{
                    let dx=r.min((i+1)*size)-l.max(i*size);
                    let k=(j*120+i)as usize;
                    let [r, g, b] = components(art_pixel(data, k));
                    let alpha = data[120 * 120 * ART_BYTES + k] as u32;
                    let w = alpha * (dx * dy) as u32;
                    a+=w;
                    red += w * r;
                    green += w * g;
                    blue += w * b;
                }
            }
            if a>0 {
                let channel = |v: u32| (v + a/2) / a;
                let color = from_components(channel(red), channel(green), channel(blue));
                emit(x, y, color, ((a + 7200) / 14400) as u8);
            }
        }
    }
}

#[test]
fn exact_tiles_keep_their_face_alpha_and_live_hands_on_clipped_pages() {
    for (side, ids) in [(34, 1..=5), (47, 1..=4), (172, 2..=2)] {
        let mut slot = 0;
        for glass in 0..3 {
            for id in ids.clone() {
                let (data, index) = exact_tile(id, glass, side).unwrap();
                assert_eq!(index, slot);
                let count = data.len() / (ART_BYTES + 1);
                let n = (side * side) as usize;
                let mask = &data[count * ART_BYTES + slot * n..][..n];
                assert_eq!(mask[0], 0);
                assert!(mask.iter().any(|&a| (1..255).contains(&a)));
                let mut actual = vec![rgb(45, 65, 114); 192 * 180];
                let mut reference = actual.clone();
                let mut a = Canvas::new(&mut actual, 192, 180, 180);
                let mut b = Canvas::new(&mut reference, 192, 180, 180);
                a.set_clip(2, 1, 165, 171);
                b.set_clip(2, 1, 165, 171);
                let center = side / 2 - 3;
                timed_tile(&mut a, id, center, center, side, "07:45", glass, 29);
                for (i, &alpha) in mask.iter().enumerate() {
                    if alpha != 0 {
                        b.blend(i as i32 % side - 3, i as i32 / side - 3,
                                art_pixel(data, slot * n + i), alpha as u32);
                    }
                }
                if id == 3 {
                    super::dial::hands(&mut b, center, center, side, "07:45", 29);
                }
                assert!(actual == reference, "size={side}, id={id}, material={glass}");
                slot += 1;
            }
        }
    }
}

#[test]
fn lake_and_music_use_original_channels_and_alpha() {
    let lake = include_bytes!("../../../assets/wallpapers/lake.rgb");
    let music = include_bytes!("../../../assets/icons/music.tile");
    let tile = tile_data(1, 0);
    for (i, p) in lake.chunks_exact(3).enumerate() {
        assert_eq!(sky()[i], rgb(p[0] as u32, p[1] as u32, p[2] as u32));
    }
    for (i, p) in music[..14400 * 3].chunks_exact(3).enumerate() {
        assert_eq!(art_pixel(tile, i), rgb(p[0] as u32, p[1] as u32, p[2] as u32));
    }
    assert_eq!(&tile[14400 * ART_BYTES..], &music[14400 * 3..]);
    let mut reds = [false; 64];
    for &p in sky() { reds[(p >> 18) as usize] = true; }
    assert!(reds.iter().filter(|&&present| present).count() > 32);
}

// Always evaluate the gradients at native pixel coordinates. Distances are
// squared, in thousandths of the CSS ellipse radii.
fn landscape_pixel(pine: bool, i: i32, j: i32) -> Pixel {
    let mix = |a, b, n: i32| crate::canvas::blend_pixel(a, b, n.clamp(0, 255) as u32);
    let x = i * 1000 / 480;
    let y = j * 1000 / 720;
    let d = |cx, cy, rx, ry| {
        let u: i32 = (x - cx) * 1000 / rx;
        let v: i32 = (y - cy) * 1000 / ry;
        (u * u + v * v) / 1000
    };
    if pine {
        let r = d(-150, 50, 1100, 750);
        let v = y + x / 3;
        if r < 280 { mix(rgb(143,159,150), rgb(55,72,69), r) }
        else if r < 864 { mix(rgb(55,72,69), rgb(20,41,39), (r - 280) / 2) }
        else { mix(rgb(115,127,109), rgb(23,30,27), (v - 652) * 2) }
    } else {
        let a = d(-200, -160, 1350, 1120);
        let b = d(1200, 1260, 1190, 1050);
        let v = y + x * 2 / 5;
        let col = if a < 137 { mix(rgb(248,250,244), rgb(99,224,251), a * 2) }
        else if a < 309 { mix(rgb(99,224,251), rgb(23,100,194), (a - 137) * 3 / 2) }
        else if b < 302 { mix(rgb(12,33,55), rgb(74,85,169), b) }
        else if b < 378 { mix(rgb(121,115,226), rgb(243,180,236), (b - 302) * 3) }
        else { mix(rgb(6,27,72), rgb(19,142,230), (v - 600) * 3 / 4) };
        mix(col, rgb(8,19,46), (y - 510).abs() / 5)
    }
}

fn landscape_cache(pine: bool) -> &'static OnceLock<Vec<Pixel>> {
    static NATIVE: [OnceLock<Vec<Pixel>>; 2] = [const { OnceLock::new() }; 2];
    &NATIVE[pine as usize]
}

pub(crate) fn landscape(pine: bool) -> &'static [Pixel] {
    landscape_cache(pine).get_or_init(|| {
        let mut px = Vec::with_capacity(480 * 720);
        for j in 0..720 {
            for i in 0..480 {
                px.push(landscape_pixel(pine, i, j));
            }
        }
        px
    })
}

// Settings needs exactly two preview sizes. Keep only sampled pixels. The
// 186-wide preview maps 80 native columns to 31 output columns six times.
// blit_scaled_rrect restarts its 16.16 step at the left clip edge, so the
// first pixel in each group can sample either side of that boundary.
// Storing 32 columns per group preserves both samples for clipped draws.
fn landscape_preview(pine: bool, large: bool) -> (&'static [Pixel], usize, usize) {
    static GRID: [OnceLock<Vec<Pixel>>; 2] = [const { OnceLock::new() }; 2];
    static SCREEN: [OnceLock<Vec<Pixel>>; 2] = [const { OnceLock::new() }; 2];
    let (cache, w, h) = if large { (&SCREEN, 192, 279) } else { (&GRID, 101, 91) };
    let px = cache[pine as usize].get_or_init(|| {
        let mut px = Vec::with_capacity(w * h);
        for j in 0..h {
            let y = j * 720 / h;
            for i in 0..w {
                let x = if large {
                    i / 32 * 80 + (i % 32 * 80 / 31).min(79)
                } else {
                    i * 480 / w
                };
                px.push(landscape_pixel(pine, x as i32, y as i32));
            }
        }
        px
    });
    (px, w, h)
}

#[test]
fn landscape_previews_preserve_native_sampling_and_rounded_edges() {
    for pine in [false, true] {
        let native = landscape(pine);
        for (large, w, h, radius) in [(false, 101, 91, 19), (true, 186, 279, 22)] {
            let (small, sw, sh) = landscape_preview(pine, large);
            assert!(small.len() <= (w + 6) as usize * h as usize);
            assert!(std::ptr::eq(small, landscape_preview(pine, large).0));
            for left in [0, 1, 15, 30, 31, 32, 62, 93, 124, 155] {
                let mut expected = vec![rgb(53,71,93); 207 * 287];
                let mut actual = expected.clone();
                for (buf, src, width, height) in [
                    (&mut expected, native, 480, 720), (&mut actual, small, sw, sh),
                ] {
                    let mut c = Canvas::new(buf, 207, 199, 287);
                    c.set_clip(5 + left, 0, 194, 287);
                    c.blit_scaled_rrect(src, width, height, 5, 3, w, h, radius, 255);
                }
                assert!(actual == expected, "pine={pine} width={w} left={left}");
            }
        }
    }
}
pub(crate) fn art_strip(h: &crate::shell::Shell) -> [Pixel; 720] {
    let (a, b) = h.art_palette();
    let mut strip = [0; 720];
    let last = (strip.len() - 1) as u32;
    for (i, col) in strip.iter_mut().enumerate() {
        // 整张壁纸从 0 渐变到 255，混色权重不随采样行数改变。
        let t = i as u32 * 255 / last;
        let color = crate::canvas::blend_pixel(a, b, t);
        *col = crate::canvas::blend_pixel(color, 0, 60 + t / 2);
    }
    strip
}

pub(crate) fn wallpaper(c:&mut Canvas,h:&crate::shell::Shell,id:i32,x:i32,y:i32,w:i32,ht:i32,r:i32){
    match id{
        2=>c.rrect(x,y,w,ht,r,0),
        3|5 if matches!((w, ht), (101, 91) | (186, 279)) && landscape_cache(id == 5).get().is_none() => {
            let (src, sw, sh) = landscape_preview(id == 5, w == 186);
            c.blit_scaled_rrect(src, sw, sh, x, y, w, ht, r, 255);
        }
        3|5=>c.blit_scaled_rrect(landscape(id==5),480,720,x,y,w,ht,r,255),
        4=>{
            let strip = art_strip(h);
            c.blit_scaled_rrect(&strip,1,strip.len(),x,y,w,ht,r,255);
        }
        _ if w==480&&ht==720&&x==0&&r==0=>c.blit_at(sky(),480,0,y,480,720,255),
        _=>c.blit_scaled_rrect(sky(),480,720,x,y,w,ht,r,255)
    }
}
