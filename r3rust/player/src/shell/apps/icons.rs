//! Rev6 art. Only wallpaper, glyphs and individual tiles are pre-rendered.
use crate::canvas::{rgb, Canvas};
use std::sync::OnceLock;
fn pixels(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect()
}
pub fn sky(blur: bool) -> &'static [u16] {
    static LAKE: OnceLock<Vec<u16>> = OnceLock::new();
    static FROST: OnceLock<Vec<u16>> = OnceLock::new();
    if blur {
        FROST.get_or_init(|| pixels(include_bytes!("../../../assets/blur.565")))
    } else {
        LAKE.get_or_init(|| pixels(include_bytes!("../../../assets/lake.565")))
    }
}
pub fn star(c: &mut Canvas, x: i32, y: i32, col: u16) {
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
pub fn symbol(c: &mut Canvas, name: &str, x: i32, y: i32, col: u16) {
    macro_rules! mask {
        ($n:literal,$s:literal) => {{
            let data: &[u8; $s * $s] = include_bytes!(concat!("../../../assets/", $n, ".mask"));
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
pub fn timed_tile(c:&mut Canvas,id:u8,cx:i32,cy:i32,size:i32,time:&str,material:i32,sec:i32) {
    macro_rules! asset {
        ($n:literal) => {
            if material == 0 {
                include_bytes!(concat!("../../../assets/", $n, ".tile"))
            } else if material==1 {
                include_bytes!(concat!("../../../assets/", $n, "-clear.tile"))
            } else {
                include_bytes!(concat!("../../../assets/", $n, "-flat.tile"))
            }
        };
    }
    let data: &[u8; 43200] = match id {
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
    };
    let clock=matches!(id,3|12|14);
    if size == 120 {
        c.blend_tile_120(data, cx - 60, cy - 60);
    } else if clock && (1..120).contains(&size) {
        scaled_dial(c, data,cx,cy,size);
    }else{
    for y in 0..size {
        for x in 0..size {
            let i = ((y * 120 / size) * 120 + x * 120 / size) as usize;
            let a = data[28800 + i];
            let color = u16::from_le_bytes([data[i * 2], data[i * 2 + 1]]);
            if a != 0 {
                c.blend(cx - size / 2 + x, cy - size / 2 + y, color, a as u32);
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
fn scaled_dial(c:&mut Canvas,data:&[u8],cx:i32,cy:i32,size:i32){
    let left=cx-size/2;
    let top=cy-size/2;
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
                    let ink=u16::from_le_bytes([data[2*k],data[2*k+1]]) as i32;
                    let alpha=data[28800+k] as i32;
                    let w=alpha*dx*dy;
                    a+=w;
                    red+=w*(ink>>11);
                    green+=w*((ink>>5)&63);
                    blue+=w*(ink&31);
                }
            }
            if a>0 {
                let channel=|v:i32|(v+a/2)/a;
                let color=(channel(red)<<11)|(channel(green)<<5)|channel(blue);
                c.blend(left+x,top+y,color as u16,((a+7200)/14400)as u32);
            }
        }
    }
}

// Generate the two geometric wallpapers once at a quarter of screen width.
// Distances are squared, in thousandths of the CSS ellipse radii.
fn landscape(pine:bool)->&'static [u16] {
    static TIDE:OnceLock<Vec<u16>>=OnceLock::new();
    static PINE:OnceLock<Vec<u16>>=OnceLock::new();
    let cache=if pine{&PINE}else{&TIDE};
    cache.get_or_init(||{
        let mix=|a,b,n:i32|crate::canvas::blend565(a,b,n.clamp(0,255)as u32);
        let mut px=Vec::with_capacity(120*180);
        for j in 0..180{
            for i in 0..120{
                let x=i*1000/120;
                let y=j*1000/180;
                let d=|cx,cy,rx,ry|{
                    let u:i32=(x-cx)*1000/rx;
                    let v:i32=(y-cy)*1000/ry;
                    (u*u+v*v)/1000
                };
                let color=if pine{
                    let r=d(-150,50,1100,750);
                    let v=y+x/3;
                    if r<280{mix(rgb(143,159,150),rgb(55,72,69),r)}
                    else if r<864{mix(rgb(55,72,69),rgb(20,41,39),(r-280)/2)}
                    else{mix(rgb(115,127,109),rgb(23,30,27),(v-652)*2)}
                }else{
                    let a=d(-200,-160,1350,1120);
                    let b=d(1200,1260,1190,1050);
                    let v=y+x*2/5;
                    let col=if a<137{mix(rgb(248,250,244),rgb(99,224,251),a*2)}
                    else if a<309{mix(rgb(99,224,251),rgb(23,100,194),(a-137)*3/2)}
                    else if b<302{mix(rgb(12,33,55),rgb(74,85,169),b)}
                    else if b<378{mix(rgb(121,115,226),rgb(243,180,236),(b-302)*3)}
                    else{mix(rgb(6,27,72),rgb(19,142,230),(v-600)*3/4)};
                    mix(col,rgb(8,19,46),(y-510).abs()/5)
                };
                px.push(color);
            }
        }
        px
    })
}
pub(crate) fn wallpaper(c:&mut Canvas,h:&crate::shell::Shell,id:i32,x:i32,y:i32,w:i32,ht:i32,r:i32){
    match id{
        2=>c.rrect(x,y,w,ht,r,0),
        3|5=>c.blit_scaled_rrect(landscape(id==5),120,180,x,y,w,ht,r,255),
        4=>{
            let (a,b)=h.cover.as_ref().map_or_else(||h.art_palette(),|v|v.2);
            let mut strip=[0;64];
            for (i,col) in strip.iter_mut().enumerate(){
                *col=crate::canvas::blend565(crate::canvas::blend565(a,b,i as u32*4),0,60+i as u32*2);
            }
            c.blit_scaled_rrect(&strip,1,64,x,y,w,ht,r,255);
        }
        _ if w==480&&ht==720&&x==0&&r==0=>c.blit_at(sky(id==1),480,0,y,480,720,255),
        _=>c.blit_scaled_rrect(sky(id==1),480,720,x,y,w,ht,r,255)
    }
}
