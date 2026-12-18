use super::{catalog::*, *};
use crate::{
    canvas::{blend565, rgb},
    shell::{
        apps::{home::bold, icons::symbol},
        preferences::{DEFAULT, QUICK},
    },
};
use Kind::*;
pub(super) fn name(p: Page) -> S {
    match p {
        Page::Root => "设置",
        Page::Menu(id) => id,
        _ => "",
    }
}
pub(super) fn slot(n: usize, y: i32) -> Rect {
    if n < 2 {
        Rect {
            x: 38 + n as i32 * 206,
            y: y + 19,
            w: 198,
            h: 81,
        }
    } else {
        Rect {
            x: 38 + (n - 2) as i32 * 137,
            y: y + 111,
            w: 130,
            h: 81,
        }
    }
}
fn jack(c: &mut Canvas, x: i32, y: i32, bal: bool) {
    let tile:&[u8;19200]=if bal {include_bytes!("../../../../assets/jack44.tile")}
        else {include_bytes!("../../../../assets/jack35.tile")};
    for (i,&a) in tile[12800..].iter().enumerate(){
        if a==0 {continue}
        let color=u16::from_le_bytes([tile[2*i],tile[2*i+1]]);
        c.blend(x-40+(i%80) as i32,y-40+(i/80) as i32,color,u32::from(a));
    }
}
pub(super) fn background(h:&Shell)->u16{
    if h.th.dark {rgb(11,11,15)} else {rgb(231,229,235)}
}
pub(super) fn surface(h:&Shell)->u16{
    if h.th.dark {rgb(31,30,35)} else {rgb(243,243,245)}
}
fn tint(ic: S) -> u16 {
    match ic {
        "playTune" | "wavePro" => rgb(236, 54, 107),
        "speed" | "time" | "library" | "libraryStack" | "eq" | "gainPro" | "brush" => rgb(247, 143, 24),
        "cpuChip" | "phones" | "remoteIO" | "usbPortIO" | "appearance" | "moon" => rgb(104, 88, 221),
        "homeIcon" | "lampIO" | "hiRes" | "wheel" | "fieldPro" | "photo" | "rotate" | "dacChip" => rgb(4, 153, 153),
        "settings" | "storage" | "info" | "lock" | "undo" => rgb(117, 123, 135),
        "battery" | "player" => rgb(50, 177, 85),
        _ => rgb(31, 131, 240),
    }
}
impl SettingsApp {
    fn model(&self, id: S, h: &Shell) -> Vec<Row> {
        match id {
            "替换按钮" => quick_rows(),
            "搜索设置" => {
                let q = self.query.to_lowercase();
                let mut out = vec![];
                for &p in PAGES {
                    for r in rows(p, h) {
                        if !matches!(r.kind, Note | Group | Read | Quick | Chart | Led)
                            && (r.name.to_lowercase().contains(&q)
                                || (matches!(r.kind, Switch("wakeDouble"))
                                    && ["双击亮屏", "熄屏", "屏幕唤醒"].iter().any(|term| term.contains(&q))))
                        {
                            let dest = if let Link(d) = r.kind { d } else { p };
                            out.push(Row {
                                name: r.name,
                                icon: if matches!(r.icon,"saverHero"|"paperGrid"){"photo"}else{r.icon},
                                value: String::new(),
                                sub: p.into(),
                                kind: Link(dest),
                            });
                        }
                    }
                }
                out
            }
            "选项" => {
                let (k, opts, _) = self.choice;
                opts.iter()
                    .enumerate()
                    .map(|(i, &s)| Row {
                        name: s,
                        icon: if value(h, k) == i as i32 { "tick" } else { "" },
                        kind: Select(i),
                        value: String::new(),
                        sub: if k=="theme" && i==2{"每日 19:00 至次日 7:00 使用深色".into()}else{String::new()},
                    })
                    .collect()
            }
            "确认" => vec![
                Row {
                    name: self.confirm.0,
                    icon: "",
                    kind: Command("yes"),
                    value: String::new(),
                    sub: if self.confirm.2=="forget"{self.forget.as_ref().map(|p|p.1.clone()).unwrap_or_default()}else{self.confirm.1.into()},
                },
                Row {
                    name: "取消",
                    icon: "",
                    kind: Command("no"),
                    value: String::new(),
                    sub: String::new(),
                },
            ],
            "更新音乐库" if !self.picker.saved.is_empty()=>{
                let mut out=rows(id,h);
                let saved=&self.picker.saved;
                for r in &mut out{
                    if let Command(cmd)=r.kind{
                        if cmd=="folderScan"{r.sub=if saved.len()==1{saved[0].to_string_lossy().into_owned()}else{format!("已选 {} 个目录",saved.len())}}
                        if cmd=="scopedScan"{r.sub=format!("已选 {} 个目录",saved.len())}
                    }
                }
                out
            },
            _ => rows(id, h),
        }
    }
    fn start(id: S) -> i32 {
        if matches!(id,"设置"|"电量统计") {
            107
        } else {
            123
        }
    }
    pub(super) fn menu_max(&self, h: &Shell) -> i32 {
        let id = name(self.page);
        if self.page==tray::PAGE{return self.option_max()}
        if picker::handles(self.page){return self.picker.max()}
        (Self::start(id) + self.model(id, h).iter().map(Row::height).sum::<i32>() + 42 - H).max(0)
    }
    fn hit(&self, h: &Shell, y: i32) -> Option<(Row, i32)> {
        if self.page==tray::PAGE{
            let (i,top)=self.option_row(y)?;
            return Some((self.model("选项",h).into_iter().nth(i)?,top))
        }
        if y < 108 {
            return None;
        }
        let id = name(self.page);
        let mut top = Self::start(id) - self.scroll;
        for r in self.model(id, h) {
            if y >= top && y < top + r.height() {
                return Some((r, top));
            }
            top += r.height()
        }
        None
    }
    pub(super) fn draw_menu(&self, id: S, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let mut t = h.th;
        if t.dark{t.text2=rgb(161,161,168);t.text3=rgb(113,113,120);}
        let bg = background(h);
        let card = surface(h);
        t.surf3=if t.dark{rgb(47,47,51)}else{rgb(211,212,215)};
        let accent = if !t.dark&&h.prefs.get("accent")==0{rgb(199,60,12)}else{h.accent()};
        c.fill(bg);
        let model = self.model(id, h);
        let mut y = Self::start(id) - self.scroll;
        c.set_clip(0, 107, W, H - 127);
        if model.is_empty() {
            f.draw_center(c, 0, W, 325, "找不到相关设置", 26., t.text2, 255)
        }
        for (i, r) in model.iter().enumerate() {
            let dy = r.height();
            let top = y;
            y += dy;
            if y <= 107 || top >= H {
                continue;
            }
            let cy = top + dy / 2;
            match r.kind {
                Group | Note => {
                    if id=="电量统计"{
                        f.draw_right(c,445,y-12,"近 8 天",20.,t.text2,255);
                    }
                    let lines=r.name.lines().count();
                    for (n,text) in r.name.lines().enumerate(){
                        let label=f.ellipsize(text,21.,419);
                        f.draw(c,33,y-14-(lines-1-n)as i32*30,&label,21.,t.text2,240);
                    }
                    continue;
                }
                Quick => {
                    c.blit_crop_rrect(crate::shell::apps::icons::sky(true),480,20,120,440,dy,20,top,440,dy,25,255);
                    c.rrect_alpha(20,top,440,dy,25,rgb(12,19,32),117);
                    for j in 0..5 {
                        if self.reorder.is_some_and(|(n, _, _, _)| j == n) {
                            continue;
                        }
                        self.quick_item(j, slot(j, top), h, c, f)
                    }
                    if let Some((n, x, yy, _)) = self.reorder {
                        let mut a = slot(n, top);
                        a.x += x - h.tx0;
                        a.y += yy - h.ty0;
                        self.quick_item(n, a, h, c, f)
                    }
                    continue;
                }
                Choice(k @ ("usb"|"device"),opts) if id=="USB 工作模式"=>{
                    c.rrect(20,top,440,dy,23,card);
                    let count=opts.len() as i32;
                    for (j,label) in opts.iter().enumerate(){
                        let x=20+j as i32*440/count;
                        let right=20+(j as i32+1)*440/count;
                        let on=value(h,k)==j as i32;
                        if on { c.rrect(x+5,top+5,right-x-10,dy-10,18,blend565(card,t.text,34)); }
                        f.draw_center(c,x,right,cy+10,label,27.,if on{t.text}else{t.text2},255);
                    }
                    continue;
                }
                Chart => {
                    usage::chart(c, f, h, top);
                    continue;
                }
                Led => {
                    let n=h.lamp_index();
                    for (j, (label,desc)) in [
                        ("普通","淡蓝色"),("充电","红色呼吸"),("DSD","白色"),
                        ("≤ 48","PCM · kHz"),("88.2–192","PCM · kHz"),("≥ 352.8","PCM · kHz"),
                        ("MQA","绿色"),("MQA Studio","蓝色"),("MQA Core","洋红色"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let x = 20 + (j % 3) as i32 * 149;
                        let y = top + (j / 3) as i32 * 113;
                        let col = [
                            0x651f, 0xf800, 0xffff, 0xffe0, 0x07ff, 0xfd20, 0x07e0, 0x001f, 0xf81f,
                        ][j];
                        c.rrect(x, y, 141, 105, 18, card);
                        if n==Some(j) {
                            c.rrect_outline(x, y, 141, 105, 18, col, 250)
                        }
                        c.rrect(x + 54, y + 16, 33, 7, 3, col);
                        f.draw_center(c,x,x+141,y+59,label,if j>=7{22.}else{24.},t.text,255);
                        f.draw_center(c,x,x+141,y+87,desc,20.,t.text2,255)
                    }
                    continue;
                }
                _ => {}
            }
            if r.icon=="paperGrid" && id=="壁纸与图标"{
                use crate::shell::apps::icons::{wallpaper,tile};
                let paper=h.prefs.get("paper");
                wallpaper(c,h,paper,20,top+8,186,279,22);
                c.rrect_alpha(29,top+34,168,68,14,0xffff,58);
                c.rrect_outline(29,top+34,168,68,14,0xffff,122);
                if let Some((_,art,_))=h.cover.as_ref(){c.blit_scaled_rrect(art,336,336,35,top+42,52,52,9,255);}
                else{tile(c,1,61,top+68,52,&h.device.time,h.prefs.get("glass"));}
                let label=f.ellipsize(h.playback.title(),13.,94);
                bold(f,c,94,top+61,&label,13.,0xffff);
                c.rrect_alpha(95,top+72,83,3,1,0xffff,110);
                c.rrect(95,top+72,31,3,1,0xffff);
                for i in 0..4{tile(c,i+1,69+89*(i as i32%2),top+144+85*(i as i32/2),47,&h.device.time,h.prefs.get("glass"));}
                for (j,n) in [0,3,4,5].into_iter().enumerate(){
                    let x=235+120*(j as i32%2);let y=top+16+143*(j as i32/2);
                    wallpaper(c,h,n,x,y,101,91,19);
                    if n==paper {
                        c.rrect_outline(x-3,y-3,107,97,21,accent,255);
                        c.circle_aa(x+79,y+68,14,accent);
                        c.line(x+71,y+68,x+77,y+74,3,0);
                        c.line(x+77,y+74,x+87,y+63,3,0);
                    }
                    f.draw_center(c,x-6,x+107,y+118,PAPERS[n as usize],21.,if n==paper{accent}else{t.text},255);
                }
                continue;
            }
            if matches!(r.kind,Switch("led")) {
                let on=value(h,"led")==1;
                let ink=h.lamp_index().map_or(t.text3,|i|[0x651f,0xf800,0xffff,0xffe0,0x07ff,0xfd20,0x07e0,0x001f,0xf81f][i]);
                c.rrect(20,top,440,dy,24,if on{blend565(card,ink,14)}else{card});
                c.circle_aa(58,cy,21,blend565(card,ink,60));
                c.circle_aa(58,cy,11,ink);
                bold(f,c,93,cy-4,r.name,28.,t.text);
                let status=if h.playback.playing && matches!(h.lamp_index(),Some(3..=5)) && !r.sub.starts_with("试亮") {
                    let khz=h.playback.rate/1000;
                    let d=h.playback.rate%1000/100;
                    if d==0 {format!("PCM {khz} kHz · {}",r.sub)}else{format!("PCM {khz}.{d} kHz · {}",r.sub)}
                }else{r.sub.clone()};
                let status=f.ellipsize(&status,21.,271);
                f.draw(c,94,cy+29,&status,21.,t.text2,255);
                c.rrect(378,cy-18,64,36,18,if on{accent}else{t.surf3});
                c.circle_aa(if on{424}else{396},cy,15,0xffff);
                continue;
            }
            if r.icon=="modelHero"{
                let x=(W-f.width(r.name,51.))/2;
                bold(f,c,x,top+49,r.name,51.,t.text);
                f.draw_center(c,0,W,top+89,&r.value,24.,t.text2,255);
                continue;
            }
            let sep = |r: &Row| r.icon=="paperGrid" || r.icon=="modelHero" || matches!(r.kind, Group | Note | Quick | Chart | Led);
            let first = i == 0 || sep(&model[i - 1]);
            let last = i + 1 == model.len() || sep(&model[i + 1]);
            c.rrect(20, top, 440, dy, 24, card);
            if !first {
                c.rect(20, top, 440, 28, card)
            }
            if !last {
                c.rect(20, y - 28, 440, 28, card)
            }
            if r.icon=="dsdHero"{
                let port=h.prefs.get("port");
                let caption=match port {3=>"USB",4=>"S/PDIF",5=>"蓝牙",_=>"本机"};
                let tint=blend565(card,accent,if t.dark{23}else{15});
                c.rrect(20,top,440,dy,26,card);
                c.set_clip(20,top.max(107),26,(top+dy).min(H-20)-top.max(107));
                c.rrect(20,top,440,dy,26,tint);
                c.set_clip(0,107,W,H-127);
                for j in 26..414{
                    c.rect(20+j,top,1,dy,blend565(tint,card,((j-26)*255/388) as u32));
                }
                c.rrect_outline(20,top,440,dy,26,t.text,27);
                f.draw(c,36,top+41,&format!("输出演示 · {caption}"),22.,t.text2,255);
                let w=f.width(&r.value,26.);
                bold(f,c,443-w,top+43,&r.value,26.,t.text);
                c.rrect(36,top+60,408,68,20,bg);
                for (j,tab) in ["DSD64","DSD128","DSD256"].iter().enumerate(){
                    let x=36+j as i32*136;
                    let on=h.prefs.get("dsdRate").clamp(0,2) as usize==j;
                    if on{c.rrect(x+3,top+63,130,62,15,t.surf3)}
                    f.draw_center(c,x,x+136,top+102,tab,25.,if on{t.text}else{t.text2},255);
                }
                continue
            }
            if r.icon=="scanHero" {
                c.rrect(20,top,440,dy,28,blend565(card,t.text,6));
                let title=f.ellipsize(&r.value,37.,395);
                bold(f,c,43,top+58,&title,37.,t.text);
                let sub=f.ellipsize(&r.sub,23.,398);
                f.draw(c,43,top+99,&sub,23.,t.text2,255);
                if h.scanning {
                    use std::sync::atomic::Ordering::Relaxed;
                    let total=h.scan_job.total.load(Relaxed);
                    let done=h.scan_job.done.load(Relaxed);
                    if total>0{
                        c.rrect(44,top+111,392,5,2,t.surf3);
                        c.rrect(44,top+111,(392*done.min(total)/total).max(4) as i32,5,2,accent)
                    }
                }
                continue
            }
            if r.icon=="saverHero"&&id=="屏保"{
                if let Some((_,art,_))=h.cover.as_ref().filter(|_|h.prefs.get("saver")>1){
                    let side=crate::shell::ART_B;
                    c.blit_crop_rrect(art,side as usize,side/8,0,side*3/4,side,38,cy-46,69,92,12,255);
                }else{crate::shell::apps::icons::tile(c,3,78,cy,78,&h.device.time,0);}
                bold(f,c,126,cy-4,r.name,30.,t.text);
                let sub=match h.prefs.get("saver"){
                    3 if !h.prefs.photos.is_empty()=>format!("轮播 {} 张照片",h.prefs.photos.len()),
                    3=>"轮播曲库封面".into(),2=>"封面与曲名".into(),_=>"时间与日期".into()
                };
                f.draw(c,126,cy+27,&sub,22.,t.text2,235);
                f.draw_right(c,409,cy+8,"预览",25.,accent,255);
                for i in [-1,1]{for j in [-1,1]{
                    let x=430+i*9;let y=cy+j*9;
                    c.rect(x.min(x-i*6),y-1,8,2,accent);
                    c.rect(x-1,y.min(y-j*6),2,8,accent);
                }}
                continue;
            }
            if r.icon=="batteryMeter" {
                let pct=h.device.battery.clamp(0,100);
                let green=if pct<=15&&!h.device.charging {t.danger}else{rgb(53,193,101)};
                let bg=blend565(card,green,21);
                c.rrect(20,top,440,dy,24,bg);
                c.rect(20,y-28,440,28,bg);
                let amount=pct.to_string();
                bold(f,c,42,top+66,&amount,49.,t.text);
                let unit=46+f.width(&amount,49.);
                f.draw(c,unit,top+66,"%",28.,t.text,255);
                f.draw_right(c,406,top+57,&r.value,22.,t.text2,255);
                symbol(c,"right",430,top+48,t.text3);
                c.rrect(42,top+94,396,12,6,blend565(bg,t.text,30));
                let fill=396*pct/100;
                if fill>0 {c.rrect(42,top+94,fill,12,6.min(fill/2),green)}
                continue;
            }
            if matches!(r.kind,Link("电量统计")) {
                if let Some(&(hour,_,_))=h.prefs.history.last(){
                    let daily=crate::shell::energy::days(&h.prefs.history,hour.div_euclid(24));
                    for (i,day) in daily.iter().enumerate(){
                        if let Some(used)=day.used {
                            let height=(used*28/100).clamp(3,28);
                            c.rrect(320+i as i32*11,cy+14-height,8,height,3,
                                if i==7 {rgb(31,131,240)} else {t.text3});
                        }
                    }
                }
            }
            if r.icon=="listenChart" {
                f.draw(c,44,top+45,"今日聆听",23.,t.text2,255);
                bold(f,c,44,top+102,&format!("{} 分钟",h.prefs.listening[6]/60000),46.,t.text);
                let peak=h.prefs.listening.iter().copied().max().unwrap_or(0).max(1);
                for (i,&ms) in h.prefs.listening.iter().enumerate(){
                    let ht=(ms as i64*116/peak as i64).max(4)as i32;
                    let x=52+i as i32*57;
                    c.rrect(x,top+244-ht,32,ht,7,if i==6{accent}else{t.text3});
                    let weekday=h.device.date_line.split("星期").nth(1).and_then(|s|["一","二","三","四","五","六","日"].iter().position(|d|*d==s)).unwrap_or((h.prefs.listen_day+3).rem_euclid(7)as usize);
                    let label=if i==6{"今天"}else{["周一","周二","周三","周四","周五","周六","周日"][(weekday+i+1)%7]};
                    f.draw_center(c,x-10,x+42,top+278,label,18.,t.text2,240);
                }
                continue;
            }
            let x = if let Range(k @ ("limit"|"digital"|"dsdGain"),_,_)=r.kind {
                symbol(c,match k{"limit"=>"phones","digital"=>"usbPortIO",_=>"speaker"},54,top+33,t.text);
                84
            } else if r.icon == "jack" {
                jack(c, 74, cy, matches!(h.device.jacks,crate::shell::Jacks::Balanced) || h.device.jacks==crate::shell::Jacks::Both && h.prefs.get("dualPo")!=1
                    || matches!(h.device.jacks,crate::shell::Jacks::Unknown|crate::shell::Jacks::Empty) && h.prefs.get("port")==1);
                132
            } else if !r.icon.is_empty() {
                let col = match (id,r.icon) {
                    (_,"playLayout")=>rgb(237,59,111),
                    ("更新音乐库","rotate")=>rgb(225,61,109),
                    ("更新音乐库","library")|("曲库与备份","undo")=>rgb(0,150,158),
                    ("更新音乐库","folder")|("曲库与备份","cloud4")=>rgb(249,149,38),
                    ("曲库与备份","rotate")=>rgb(56,175,84),
                    ("屏保","photo")=>rgb(106,88,224),
                    _=>tint(r.icon)
                };
                c.rrect(38, cy - 21, 42, 42, 12, col);
                if r.icon=="homeIcon" {
                    for (a,b,d,e) in [(49,cy-1,59,cy-10),(59,cy-10,69,cy-1),(49,cy-1,49,cy+9),(69,cy-1,69,cy+9),(49,cy+9,56,cy+9),(62,cy+9,69,cy+9),(56,cy+9,56,cy+1),(62,cy+9,62,cy+1),(56,cy+1,62,cy+1)]{c.line(a,b,d,e,2,0xffff);}
                }else{
                    let glyph=match r.icon{
                        "playLayout"=>"playTune",
                        "time"=>"clock",
                        "player"=>"panelPro",
                        _=>r.icon,
                    };
                    symbol(c,glyph,59,cy,0xffff);
                }
                96
            } else {
                39
            };
            if !first {
                c.rect(x, top, 460 - x, 1, blend565(card, t.text, 22))
            }
            let color = if r.name=="数字滤波器" && matches!(r.kind,Read){t.text2}else if matches!(r.kind, Command("yes") | Command("reset") | Command("power")) {
                t.danger
            } else {
                t.text
            };
            let end = if matches!(r.kind, Read | Range(..)) {
                440
            } else {
                406
            };
            let rwidth = if r.value.is_empty() {
                0
            } else {
                f.width(&r.value, 25.).min(221) + 11
            };
            let size=if r.icon=="jack"{33.}else if id=="设置"||id=="关于本机"{31.}else{30.};
            let title = f.ellipsize(
                r.name,
                size,
                if matches!(r.kind, Switch(_)) {
                    367 - x
                } else {
                    end - x - rwidth
                },
            );
            if !r.sub.is_empty() {
                bold(f, c, x, cy - 4, &title, size, color);
                let sub = f.ellipsize(&r.sub, 22., 414 - x);
                f.draw(c, x, cy + 26, &sub, 22., t.text2, 245);
            } else {
                f.draw(
                    c,
                    x,
                    if matches!(r.kind, Range(..)) {
                        top + 43
                    } else {
                        cy + 10
                    },
                    &title,
                    size,
                    color,
                    255,
                );
            }
            if !r.value.is_empty() {
                let v = f.ellipsize(&r.value, 25., 221);
                if r.icon=="lampIO"&&h.device.lamp_read!=crate::shell::board::FAULT{
                    if let Some(i)=h.lamp_index(){
                        c.circle_aa(end-f.width(&v,25.)-16,cy,7,[0x651f,0xf800,0xffff,0xffe0,0x07ff,0xfd20,0x07e0,0x001f,0xf81f][i]);
                    }
                }
                f.draw_right(
                    c,
                    end,
                    if matches!(r.kind, Range(..)) {
                        top + 43
                    } else {
                        cy + 9
                    },
                    &v,
                    25.,
                    t.text2,
                    255,
                );
            }
            match r.kind {
                Switch(k) => {
                    let on = match k {
                        "ten" => h.eq_on && value(h, "eqType") == 1,
                        "peq" => h.eq_on && value(h, "eqType") == 2,
                        _ => value(h, k) != 0,
                    };
                    c.rrect(378, cy - 18, 64, 36, 18, if on { accent } else { t.surf3 });
                    c.circle_aa(if on { 424 } else { 396 }, cy, 15, 0xffff);
                }
                Range(k, a, b) => {
                    let dx = 391 * (value(h, k).clamp(a, b) - a) / (b - a).max(1);
                    c.rrect(44, top + 80, 391, 8, 4, t.surf3);
                    if dx > 0 {
                        c.rrect(44, top + 80, dx, 8, 4, accent)
                    }
                    c.circle_aa(44 + dx, top + 84, 15, 0xffff)
                }
                Link(_) | Command(_) | Choice(..) => symbol(c, "right", 433, cy, t.text3),
                Select(n) if id == "替换按钮" && h.prefs.quick[self.slot] == n => {
                    symbol(c, "tick", 425, cy, accent)
                }
                _ => {}
            }
        }
        c.clear_clip();
        c.rect(0, 0, W, 107, bg);
        symbol(c, "back", if id=="设置"{40}else{35}, 80, t.text);
        let title = if id == "选项" { self.choice.2 } else if id=="DSD 输出模式" {"DSD 输出"}else{ id };
        let title_size=if id=="设置"{44.}else{36.};
        let title = f.ellipsize(title, title_size, 310);
        let left = if id == "设置" {
            77
        } else {
            240 - f.width(&title, title_size) / 2
        };
        bold(f, c, left, 93, &title, title_size, t.text);
        if matches!(id,"播放界面"|"音效与声场"|"播放与衔接"){
            symbol(c,"play",440,80,t.text);
        }else if matches!(id,"输出与解码"|"电量统计"|"USB 工作模式"|"DSD 输出模式") {
            symbol(c,"info",443,80,t.text)
        } else if id == "控制中心" {
            f.draw_right(c, 453, 91, "试用", 24., accent, 255)
        } else if matches!(id, "设置" | "播放设置" | "搜索设置") {
            symbol(c, "search", 438, 80, t.text)
        }
    }
    fn quick_item(&self, n: usize, r: Rect, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let (s, ic) = QUICK[h.prefs.quick[n]];
        let y = r.y + r.h / 2;
        c.rrect_alpha(r.x,r.y,r.w,r.h,18,0xffff,30);
        c.rrect_outline(r.x, r.y, r.w, r.h, 18, 0xffff, 78);
        let x = r.x + (r.w - f.width(s, 22.) - 33) / 2;
        symbol(c, if ic=="eq"{"sliders"}else{ic}, x + 13, y, 0xffff);
        f.draw(c, x + 34, y + 8, s, 22., 0xffff, 255);
    }
    pub(super) fn special_down(&mut self, h: &mut Shell, x: i32, y: i32) -> bool {
        if picker::handles(self.page){return false}
        let Some((r, top)) = self.hit(h, y) else {
            return false;
        };
        match r.kind {
            Chart if (31..401).contains(&x) => {
                self.chart_press = match y-top {
                    85..=240=>Some(true),
                    282..=410=>Some(false),
                    _=>None,
                };
                self.chart_press.is_some()
            }
            Range(k, a, b) if y - top >= 50 => {
                self.slider = Some((k, a, b));
                true
            }
            Quick => {
                if let Some(n) = (0..5).find(|&i| slot(i, top).contains(x, y)) {
                    self.reorder = Some((n, x, y, top));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
    pub(super) fn special_move(&mut self, h: &mut Shell, x: i32, y: i32) -> bool {
        if let Some(daily)=self.chart_press {
            usage::select(h,daily,x,false);
            return true;
        }
        if let Some((n, _, _, top)) = self.reorder {
            self.reorder = Some((n, x, y, top));
            return true;
        }
        if let Some((k, a, b)) = self.slider {
            let v = a + ((x - 44).clamp(0, 391) * (b - a) + 195) / 391;
            if k == "volume" {
                h.set_vol(v)
            } else if k == "brightness" {
                h.set_bright(v)
            } else {
                h.prefs.set(k, v);
                if k == "limit" {
                    if h.device.wireless.is_none() && h.vol > v {
                        h.set_vol(v)
                    }
                    if h.prefs.get("boot") > v {
                        h.prefs.set("boot", v)
                    }
                }
                if TONE_KEYS.contains(&k) {
                    h.prefs.set("preset", 5)
                }
            }
            return true;
        }
        false
    }
    pub(super) fn special_up(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        if let Some(daily)=self.chart_press.take(){
            let before = (h.prefs.day, h.prefs.energy_hour);
            usage::select(h,daily,x,!self.adjusting);
            if before != (h.prefs.day, h.prefs.energy_hour) {
                h.save_prefs();
            }
            self.scroll_gesture.cancel();
            self.drag=DragMode::None;
            return true;
        }
        if self.slider.take().is_some() {
            h.save_prefs();
            return true;
        }
        if let Some((n, _, _, top)) = self.reorder.take() {
            if let Some(j) = (0..5).find(|&i| slot(i, top).contains(x, y)) {
                if n == j {
                    self.slot = n;
                    self.snap = None;
                    self.open(h, Page::Menu("替换按钮"), now)
                } else {
                    h.prefs.quick.swap(j, n);
                    h.save_prefs()
                }
            }
            return true;
        }
        false
    }
}

impl SettingsApp {
    pub(super) fn menu_tap(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        if picker::handles(self.page){self.picker_tap(h,x,y,now);return}
        let id = name(self.page);
        if self.page==tray::PAGE && self.option_close(x,y){self.back(h);return}
        if y < 111 {
            if x > 360 {
                match id {
                    "播放界面"|"音效与声场"|"播放与衔接"=>{if h.playback.is_loaded(){h.open_player(now)}else{h.show_toast("请先选择一首歌".into())}},
                    "USB 工作模式"=>self.open(h,Page::Menu("USB 连接状态"),now),
                    "电量统计"=>self.open(h,Page::Menu("统计说明"),now),
                    "输出与解码"=>self.open(h,Page::Menu("关于 NOS"),now),
                    "DSD 输出模式"=>self.open(h,Page::Menu("关于 DSD"),now),
                    "控制中心" => h.open_sheet(now),
                    "设置" | "播放设置" | "搜索设置" => {
                        self.searching = true;
                        h.request_input(
                            InputRequest::new("搜索设置", "功能名称").initial(&self.query),
                        )
                    }
                    _ => {}
                }
            }
            return;
        }
        let Some((r, top)) = self.hit(h, y) else {
            return;
        };
        if r.icon=="dsdHero"{
            if (36..444).contains(&x)&&(top+51..top+136).contains(&y){
                self.choose(h,"dsdRate",(x-36)/136,now);
            }
            return
        }
        match r.kind {
            Link("日期与时间") => h.clock_from_settings(25,now),
            Choice("sleep",_) => h.clock_from_settings(34,now),
            Link(k) => self.open(h, Page::Menu(k), now),
            Switch(k) => {
                match k {
                    "eq" | "ten" | "peq" => {
                        let n = if k == "ten" { 1 } else { 2 };
                        let on = !h.eq_on || (k != "eq" && h.prefs.get("eqType") != n);
                        if k != "eq" {
                            h.prefs.set("eqType", n)
                        }
                        h.set_eq(on, h.eq_gains, h.eq_preamp);
                    }
                    "theme" => h.push_action(Action::Theme(!h.th.dark)),
                    _ => {
                        let on = value(h, k) == 0;
                        h.prefs.set(k, on as i32);
                        if k == "ab" && !on {
                            h.prefs.ab = None
                        }
                    }
                }
                h.save_prefs()
            }
            Choice(k @ ("usb"|"device"),opts) if id=="USB 工作模式"=>{
                if (20..460).contains(&x){
                    // 与绘制边界 20+j*440/count 完全一致，边界像素不再落到左一段。
                    let count=opts.len() as i32;
                    let mut seg=((x-20)*count/440).clamp(0,count-1);
                    while seg+1<count && x>=20+(seg+1)*440/count {seg+=1;}
                    while seg>0 && x<20+seg*440/count {seg-=1;}
                    self.choose(h,k,seg,now);
                    self.scroll=self.scroll.min(self.menu_max(h));
                }
            }
            Choice(k, opts) => {
                self.choice = (k, opts, r.name);
                self.open(h, Page::Menu("选项"), now)
            }
            Select(n) if id == "替换按钮" => {
                h.prefs.quick_set(self.slot, n);
                h.save_prefs();
                self.pop(h, now)
            }
            Select(n) => {
                let k = self.choice.0;
                if k=="line" {
                    if h.playback.playing && h.device.line!=(n==1) {
                        h.show_toast("请先暂停播放".into());
                        return;
                    }
                    if n==0 {
                        if h.device.line {h.push_action(Action::Line(false,h.device.plug_epoch))}
                        self.pop(h,now);
                    } else if h.device.line {
                        self.pop(h,now);
                    } else if h.device.route_failed || !matches!(h.device.jacks,crate::shell::Jacks::Phones|crate::shell::Jacks::Balanced){
                        h.show_toast("请只连接一个外部功放".into());
                    } else {
                        self.confirm=(if h.device.jacks==crate::shell::Jacks::Phones{"确认 3.5 mm 线路输出"}else{"确认 4.4 mm 线路输出"},
                            "固定高电平，严禁接耳机",k,h.device.plug_epoch as i32);
                        self.open(h,Page::Menu("确认"),now);
                    }
                } else if k=="plan" {
                    self.choose(h,"port",if n==0{0}else{n as i32+2},now);
                    self.pop(h,now);
                } else if k=="gain" && n as i32!=h.prefs.get("gain") && h.playback.playing {
                    h.show_toast("请先暂停播放".into())
                } else if k=="gain" && n==1 && h.prefs.get("gain")!=1 {
                    if !h.gain_eligible(){
                        h.show_toast("请单独连接一副耳机".into());
                        return;
                    }
                    self.confirm = ("确认开启高增益","本次连接有效，音量将调低",k,h.device.plug_epoch as i32);
                    self.open(h, Page::Menu("确认"), now)
                } else {
                    self.choose(h, k, n as i32, now);
                    self.pop(h, now)
                }
            }
            Led => {
                if !(20..459).contains(&x) || (x-20)%149>=141 || y-top>=331 || (y-top)%113>=105 {return;}
                let i = ((y - top) / 113) * 3 + ((x - 20) / 149);
                h.lamp_tap(i as usize,now);
            }
            Chart if (513..588).contains(&(y-top)) && x>=280 => {
                h.prefs.energy_share=!h.prefs.energy_share;
                h.save_prefs();
            }
            Chart=>{}
            Command(cmd) => match cmd {
                "pickPaper"=>{
                    // 九宫格只在实际绘制的 101×91 缩略图内命中，间隙与空白不误选。
                    let dy=y-top;
                    let row=if (16..107).contains(&dy){Some(0)}else if (159..250).contains(&dy){Some(1)}else{None};
                    let col=if (235..336).contains(&x){Some(0)}else if (355..456).contains(&x){Some(1)}else{None};
                    if let (Some(row),Some(col))=(row,col){
                        self.choose(h,"paper",[0,3,4,5][row*2+col],now);
                    }
                }
                "previewSaver"=>h.start_saver(now),
                "wifi" => self.open(h, Page::Wifi, now),
                "bt" => self.open(h, Page::Bt, now),
                "about" => self.open(h, Page::About, now),
                "storage" => self.open(h, Page::Storage, now),
                "five" => {
                    h.prefs.set("eqType", 0);
                    h.save_prefs();
                    self.open(h, Page::Sound, now)
                }
                "center" | "width" | "flat" | "compare" | "resetQuick" => {
                    match cmd {
                        "center" => h.prefs.set("balance", 0),
                        "width" => h.prefs.set("width", 100),
                        "flat" => {
                            for &k in &GAIN {
                                h.prefs.set(k, 0)
                            }
                        }
                        "compare" => h.prefs.set("tone", 1 - value(h, "tone").clamp(0, 1)),
                        _ => h.prefs.quick = DEFAULT,
                    }
                    h.save_prefs()
                }
                "loop" => {
                    if h.prefs.audition.take().is_some() {
                        h.show_toast("已结束试听".into())
                    } else {
                        let a = h.playback.pos / h.playback.rate.max(1);
                        if h.playback.playing && h.playback.total / h.playback.rate.max(1) >= a + 8
                        {
                            h.prefs.audition = Some(a);
                            h.show_toast("循环试听中，返回即结束".into())
                        } else {
                            h.show_toast("请播放剩余至少 8 秒的歌曲".into())
                        }
                    }
                }
                "wheel" => {
                    h.prefs.wheel = true;
                    h.open_sheet(now)
                }
                "power" => h.open_power(),
                "folderScan"=>self.begin_pick(h,"选择文件夹",now),
                "scopedScan"=>self.begin_pick(h,"选择目录",now),
                "photos"=>self.begin_pick(h,"选择照片",now),
                "cancelScan"=>h.scan_job.stop(),
                "fullScan"=>h.request_scan(Vec::new(),true),
                "scan"=>h.request_scan(self.picker.saved.clone(),false),
                "files" => h.jump(Route::Files, 0, now),
                "lists" => h.jump(Route::Library, 16, now),
                "library" => h.jump(Route::Library, 17, now),
                "backup" | "reset" | "restore" => {
                    self.confirm = match cmd {
                        "backup" => ("保存本机备份", "覆盖上一次备份，不含音乐文件", cmd, 0),
                        "restore" => ("恢复本机备份", "替换当前歌单、历史、收藏和偏好", cmd, 0),
                        _ => ("还原偏好设置", "保留音乐、歌单和收藏", cmd, 0),
                    };
                    self.open(h, Page::Menu("确认"), now)
                }
                "no" => self.pop(h, now),
                "yes" => {
                    let (_, _, k, v) = self.confirm;
                    match k {
                        "forget"=>if let Some((mac,_))=self.forget.take(){
                            h.push_action(Action::BtForget(mac));
                        },
                        "line"=>{
                            if h.device.wireless.is_none() && !h.playback.playing && h.device.plug_epoch==v as u32 && !h.device.route_failed &&
                                matches!(h.device.jacks,crate::shell::Jacks::Phones|crate::shell::Jacks::Balanced) {
                                h.push_action(Action::Line(true,v as u32));
                            }else{
                                h.show_toast("连接或播放状态已变，请重选".into());
                            }
                        }
                        "gain"=>{
                            if h.gain_eligible() && h.device.plug_epoch==v as u32 && !h.playback.playing {
                                h.set_vol((h.vol/4).min(15));
                                h.gain_epoch=Some(v as u32);
                                self.choose(h,k,1,now);
                            }else{h.show_toast("连接或播放状态已变，请重选".into());}
                        }
                        "backup" => h.make_backup(),
                        "restore" => h.restore_backup(),
                        "reset" => {
                            let history = std::mem::take(&mut h.prefs.history);
                            h.prefs = Default::default();
                            h.prefs.history = history;
                            h.set_eq(false, [0; 5], 0);
                            h.set_vol(h.vol.min(h.cap()));
                            h.set_mode(3);
                            h.push_action(Action::Theme(true));
                            h.save_prefs();
                        }
                        _ => self.choose(h, k, v, now),
                    }
                    self.pop(h, now)
                }
                _ => {}
            },
            _ => {}
        }
    }
    fn choose(&self, h: &mut Shell, k: S, n: i32, now: u64) {
        h.prefs.set(k, n);
        match k {
            "sleep" => {
                h.prefs.arm_sleep(now,[0,5,10,15,30,45,60,90][n as usize],false,false);
            }
            "theme"=>{
                h.prefs.set("autoTheme",i32::from(n==2));
                h.push_action(Action::Theme(if n==2{h.night_time()}else{n==1}));
            }
            "gain" if n==0=>h.gain_epoch=None,
            "mode" => h.set_mode(n),
            "preset" if n < 5 => {
                let presets = [
                    [0; 10],
                    [0, 10, 7, -3, 0, 0, 0, 0, 6, 1],
                    [4, 0, -2, 9, 10, 3, 2, 0, 0, 6],
                    [0, 0, 0, -2, 3, 3, 2, 8, 6, 10],
                    [8, 3, 1, 8, 2, 0, 6, -4, -3, -4],
                ];
                for (i, &key) in TONE_KEYS.iter().enumerate() {
                    h.prefs.set(key, presets[n as usize][i]);
                }
                h.prefs.set("tone", 1)
            }
            "paper" | "glass" | "accent" | "lockPaper" | "clock24" => {
                h.push_action(Action::Theme(h.th.dark))
            }
            _ => {}
        }
        h.save_prefs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn appearance_tiles_timer_and_widget_shortcuts_are_actionable(){
        let mut h=Shell::new();
        h.lock=0;h.route=Route::Settings;
        let mut app=SettingsApp::new();app.page=Page::Menu("壁纸与图标");
        for (x,y,n) in [(280,180,0),(400,180,3),(280,307,4),(400,307,5)]{
            app.menu_tap(&mut h,x,y,90);
            assert_eq!(h.prefs.get("paper"),n);
        }
        app.shortcut(&mut h,33,100);
        assert_eq!(name(app.page),"听歌统计");
        app.shortcut(&mut h,34,200);
        assert_eq!(name(app.page),"选项");
        assert_eq!(app.choice.0,"sleep");
        app.menu_tap(&mut h,110,app.option_top()+88+76+38,500);
        assert_eq!(h.prefs.sleep_until,300500);
        app.shortcut(&mut h,28,600);
        assert_eq!(name(app.page),"电池与关机");
    }
    #[test]
    fn every_catalog_link_has_rows_and_a_back_path() {
        let h = Shell::new();
        let a = SettingsApp::new();
        for &id in PAGES {
            for row in a.model(id, &h) {
                match row.kind {
                    Link(page) => assert!(!a.model(page, &h).is_empty(), "missing {page}"),
                    Choice(_, opts) => assert!(!opts.is_empty()),
                    Range(_, min, max) => assert!(min <= max),
                    _ => {}
                }
            }
        }
    }
    #[test]
    fn the_battery_page_switches_shallow_standby_and_defaults_on() {
        let mut h = Shell::new();
        h.lock = 0;
        h.route = Route::Settings;
        let mut app = SettingsApp::new();
        app.page = Page::Menu("电池与关机");
        assert_eq!(h.prefs.get("standby"), 1);
        // 逐行找“浅待机”这一行，再点开关位置切换；写进偏好即调用方会落盘。
        let mut target = None;
        let mut y = 112;
        while y < 1200 && target.is_none() {
            if let Some((r, top)) = app.hit(&h, y) {
                if matches!(r.kind, Switch("standby")) {
                    target = Some((r, top));
                }
            }
            y += 6;
        }
        let (row, top) = target.expect("浅待机开关");
        assert!(!row.name.is_empty());
        app.menu_tap(&mut h, 410, top + 20, 90);
        assert_eq!(h.prefs.get("standby"), 0);
        app.menu_tap(&mut h, 410, top + 20, 120);
        assert_eq!(h.prefs.get("standby"), 1);
    }
    #[test]
    fn usage_drag_and_time_filter_are_separate_from_scroll(){
        let mut h=Shell::new();
        let mut a=SettingsApp::new();
        a.page=Page::Menu("电量统计");
        assert!(a.special_down(&mut h,53,283));
        a.special_move(&mut h,319,283);
        a.special_up(&mut h,319,283,40);
        assert_eq!(h.prefs.day,1);
        for expected in [Some(12),None] {
            assert!(a.special_down(&mut h,222,490));
            a.special_up(&mut h,222,490,70);
            assert_eq!(h.prefs.energy_hour,expected);
        }
        a.scroll=476;
        a.menu_tap(&mut h,388,222,80);
        assert!(h.prefs.energy_share);
        a.menu_tap(&mut h,430,85,101);
        assert!(a.page==Page::Menu("统计说明"));
    }
    #[test]
    fn usb_segments_preserve_live_role_and_debugging(){
        let mut h=Shell::new();
        h.device.bus.adb=true;
        h.device.bus.role=crate::shell::board::UsbRole::Device;
        let mut a=SettingsApp::new();a.page=Page::Menu("USB 工作模式");
        a.menu_tap(&mut h,240,150,1);
        a.menu_tap(&mut h,361,420,2);
        assert_eq!((h.prefs.get("usb"),h.prefs.get("device")),(1,1));
        assert!(a.model("USB 工作模式",&h).iter().any(|r|r.name=="USB DAC feedback"));
        a.menu_tap(&mut h,399,150,3);
        assert_eq!(h.prefs.get("usb"),2);
        assert!(h.device.bus.adb);
        assert_eq!(h.device.bus.role,crate::shell::board::UsbRole::Device);
        assert!(!a.model("USB 工作模式",&h).iter().any(|r|r.name=="USB DAC feedback"));
    }
    #[test]
    fn wake_switch_is_searchable_saved_and_independent_of_lock() {
        let mut h = Shell::new();
        let mut a = SettingsApp::new();
        a.page = Page::Menu("锁定屏幕");
        assert_eq!(h.prefs.get("wakeDouble"), 0);
        for term in ["双击唤醒", "双击亮屏", "熄屏", "屏幕唤醒"] {
            a.query = term.into();
            let rows = a.model("搜索设置", &h);
            assert!(rows.iter().any(|r| r.name == "双击唤醒"
                && matches!(r.kind, Link("锁定屏幕"))));
        }
        for (lock, expected) in [(0, 1), (1, 0)] {
            h.prefs.set("lock", lock);
            assert!(matches!(a.hit(&h, 400).unwrap().0.kind, Switch("wakeDouble")));
            a.menu_tap(&mut h, 407, 400, 500);
            h.prefs = crate::shell::preferences::Preferences::decode(&h.prefs.encode()).unwrap();
            assert_eq!(h.prefs.get("wakeDouble"), expected);
            assert_eq!(h.prefs.get("lock"), lock);
        }
    }

    #[test]
    fn lamp_tiles_and_switch_do_not_share_taps(){
        let mut h=Shell::new();
        h.route=Route::Settings;h.lock=0;
        let mut a=SettingsApp::new();a.page=Page::Menu("LED 指示灯");
        a.menu_tap(&mut h,80,248,1);
        assert_eq!(h.lamp_tick(1,true).0,1);
        a.menu_tap(&mut h,240,303,3);
        assert_eq!(h.lamp_tick(3,true).0,6);
        a.menu_tap(&mut h,240,303,4);
        assert_eq!(h.lamp_tick(4,true).0,1);
        a.menu_tap(&mut h,413,163,5);
        assert_eq!(h.lamp_tick(5,true).0,5);
    }
    #[test]
    fn battery_card_and_stats_use_actual_readings_and_distinct_hits(){
        let mut h=Shell::new();
        let mut a=SettingsApp::new();
        a.page=Page::Menu("电池与关机");
        h.device.plugged=true; h.device.charging=false; h.device.battery=96;
        assert_eq!(a.hit(&h,204).unwrap().0.value,"已接电源");
        assert!(matches!(a.hit(&h,285).unwrap().0.kind,Link("电量统计")));
        h.device.charging=true;
        assert_eq!(a.hit(&h,204).unwrap().0.value,"充电中");
        h.device.voltage_mv=4207;
        h.device.bus.mv=Some(4980);
        h.device.temp_c=240;
        let rows=a.model("电池状态",&h);
        for (name,expected) in [("电压","4.207 V"),("USB 输入","4.98 V"),("充电芯片温度","24.0 °C")]{
            assert_eq!(rows.iter().find(|r|r.name==name).unwrap().value,expected);
        }
        h.device.bus.charge_ma=Some(858);
        h.device.bus.intermittent=true;
        let rows=a.model("电池状态",&h);
        assert!(rows.iter().any(|r|r.name=="充电电流" && r.value=="858 mA"));
        assert!(rows.iter().any(|r|r.name=="供电状态" && r.value=="充电反复中断"));
        h.device.bus.suspended=Some(true);
        assert!(a.model("电池状态",&h).iter().any(|r|r.name=="USB 输入" && r.value=="已暂停"));
    }
    #[test]
    fn sample_rate_preview_is_separate_from_live_local_dac(){
        let mut h=Shell::new();
        let mut app=SettingsApp::new();
        app.page=Page::Menu("DSD 输出模式");
        h.prefs.set("port",3);h.prefs.set("dsd",1);
        app.menu_tap(&mut h,361,221,0);
        assert_eq!(dsd_result(&h),"Native · 11.2 MHz");
        h.prefs.set("dsdReceiver",0);
        assert_eq!(dsd_result(&h),"接收端不支持");
        h.prefs.set("port",4);h.prefs.set("coax",1);
        assert_eq!(dsd_result(&h),"PCM · 88.2 kHz");
        app.menu_tap(&mut h,66,224,100);
        assert_eq!(dsd_result(&h),"DoP · 2.8 MHz");
        assert_eq!(h.prefs.get("volume"),0);
        assert!(h.actions().iter().all(|e|matches!(e,Action::Preferences(_))));
    }
    #[test]
    fn actual_socket_is_independent_of_profile_and_info_has_a_back_path(){
        let mut h=Shell::new();
        h.device.jacks=crate::shell::Jacks::Balanced;
        let mut a=SettingsApp::new();
        a.page=Page::Menu("输出与解码");
        a.stack.push(a.page);
        assert!(a.model("播放设置",&h)[0].sub.contains("4.4"));
        assert_eq!(h.prefs.get("port"),0);
        a.menu_tap(&mut h,443,80,10);
        assert_eq!(name(a.page),"关于 NOS");
        a.tick(&mut h,600);
        a.pop(&mut h,620);
        a.tick(&mut h,1200);
        assert_eq!(name(a.page),"输出与解码");
        h.prefs.set("port",3);
        assert!(a.model("输出与解码",&h).iter().any(|r|matches!(r.kind,Switch("nos")|Choice("filter",_))));
    }
    #[test]
    fn line_locks_both_inputs_and_uses_standard_inset(){
        let mut h=Shell::new();
        h.vol=85;
        assert!(h.migrate_volume("vol=85"));
        assert_eq!(h.vol,15);
        h.vol=25;
        assert!(!h.migrate_volume("volume_role=po"));
        h.device.line=true;
        h.set_vol(76);
        h.hud_volume(88,1);
        assert_eq!(h.vol,25);
        assert!(!h.actions().iter().any(|a| matches!(a,Action::Volume(_))));
        h.device.line=false;
        h.set_vol(24);
        assert_eq!(h.vol,24);
        for id in ["输出与解码","关于 NOS"] {
            assert_eq!(SettingsApp::start(id), SettingsApp::start("播放设置"));
        }
    }
    #[test]
    fn line_confirmation_does_not_survive_unplug_or_playback(){
        for (plug,playing,allowed) in [(3,false,true),(4,false,false),(3,true,false)] {
            let mut h=Shell::new();
            h.device.jacks=crate::shell::Jacks::Balanced;
            h.device.plug_epoch=plug;
            h.playback.playing=playing;
            let mut a=SettingsApp::new();
            a.confirm=("确认","仅接功放","line",3);
            a.page=Page::Menu("确认");a.stack.push(a.page);
            a.menu_tap(&mut h,180,160,1);
            assert_eq!(h.actions().iter().any(|a|matches!(a,Action::Line(true,3))),allowed);
            assert_eq!(h.prefs.get("line"),0);
        }
    }
    #[test]
    fn confirm_gain_and_nos_preserve_hardware_boundaries() {
        let mut h = Shell::new();
        let mut a = SettingsApp::new();
        h.device.jacks=crate::shell::Jacks::Phones;
        h.vol=36;
        let v = h.vol;
        a.page = Page::Menu("音量与增益");
        a.stack.push(a.page);
        a.menu_tap(&mut h, 190, 151, 5);
        a.tick(&mut h, 500);
        a.menu_tap(&mut h, 190, a.option_top()+88+76+38, 510);
        a.tick(&mut h, 920);
        assert_eq!(name(a.page), "确认");
        assert_eq!(h.prefs.get("gain"), 0);
        a.menu_tap(&mut h, 168, 166, 930);
        assert_eq!(h.prefs.get("gain"), 1);
        assert_eq!(h.vol, v/4);
        assert!(h.actions().iter().any(|a| matches!(a,Action::Volume(9))));
        assert_eq!(h.gain_epoch,Some(h.device.plug_epoch));
        assert!(!h.prefs.encode().contains("gain=1"));
        h.device.plug_epoch+=1;
        assert!(h.revoke_gain());
        assert_eq!(h.prefs.get("gain"),0);
        h.prefs.set("nos", 1);
        h.prefs.set("filter", 3);
        assert!(!a
            .model("输出与解码", &h)
            .iter()
            .any(|r| matches!(r.kind, Choice("filter", _))));
        h.prefs.set("nos", 0);
        assert!(a
            .model("输出与解码", &h)
            .iter()
            .any(|r| matches!(r.kind, Choice("filter", _)) && r.value == "慢速 · 相位补偿"));
    }
}
