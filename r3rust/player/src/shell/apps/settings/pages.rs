use crate::canvas::{blend_pixel, mix, rgb, shade, Canvas};
use crate::font::Text;
use crate::shell::apps::tools::{battery_page, storage_page};
use crate::shell::{
    card, draw_slider_card, section_label, Rect, Shell, H, W,
};
use crate::theme::{icon, Icon, Theme, CONTENT_W, MARGIN};

use super::lists::RowKind;
use super::{
    eq_band_col, eq_knob_y, eq_preamp_row, eq_preset_rect, eq_switch_row, slider_rect,
    toggle_switch_rect, Page, SettingsApp, LIST_TOP, TOP,
};
use super::{
    EQ_CARD_H, EQ_CARD_Y, EQ_FREQ_Y, EQ_LABEL_Y, EQ_PRESET_H, EQ_PRE_H, EQ_SW_H, EQ_TRACK_H,
    EQ_TRACK_W, EQ_TRACK_Y, EQ_VAL_Y,
};

const ABOUT_TITLE: &str = "关于本机";
const ABOUT_FOOTER: &str = "内存与 CPU 每秒刷新";
const VERSION_ROW: usize = 2;
const ABOUT_Y: i32 = 164;
const ABOUT_STEP: i32 = 56;

pub(super) fn version_hit(x: i32, y: i32) -> bool {
    let top = ABOUT_Y + VERSION_ROW as i32 * ABOUT_STEP;
    (MARGIN..MARGIN + CONTENT_W).contains(&x) && (top..top + ABOUT_STEP).contains(&y)
}

fn about_rows<'a>(host: &'a Shell, mem: &'a str, cpu: &'a str) -> [(&'static str, &'a str); 8] {
    [
        ("型号", "HiBy R3 PRO II"),
        ("CPU 型号", "君正 X1600E"),
        ("LYRA OS", &host.device.build),
        ("DAC 芯片", "CS43198 × 2"),
        ("内核", "Linux 4.4.94"),
        ("运行内存", mem),
        ("CPU", cpu),
        ("序列号", &host.device.serial),
    ]
}

pub(super) fn prepare_about(host: &Shell, font: &mut Text) {
    let rows = about_rows(host, "—0123456789 / MB", "%");
    let labels = rows.iter().flat_map(|&(k, v)| [(22, k), (25, v)]);
    for (size, text) in [(52, ABOUT_TITLE), (20, ABOUT_FOOTER)].into_iter().chain(labels) {
        for ch in text.chars().take(64) {
            if !font.can_prepare() { return; }
            font.prepare_char(ch, size);
        }
    }
}

impl SettingsApp {
    // ---- 绘制 ------------------------------------------------------------

    pub(super) fn draw_page(&mut self, page: Page, host: &Shell, c: &mut Canvas, font: &mut Text) {
        if super::picker::handles(page){
            self.picker.draw(host,c,font,self.scroll,self.back_drag && self.slide.is_some_and(|s|s.from==s.to));return
        }
        if super::lab::handles(page){ self.lab.draw(host,c,font,&mut self.switches); return }
        match page {
            Page::Root | Page::Menu(_) => self.draw_menu(super::menu::name(page), host, c, font),
            Page::Wifi => self.draw_wifi(host, c, font),
            Page::Bt => self.draw_bt(host, c, font),
            Page::Display => self.draw_display(host, c, font),
            Page::Sound => self.draw_sound(host, c, font),
            Page::Battery => battery_page(host, c, font),
            Page::Storage => storage_page(host, c, font),
            Page::About => self.draw_about(host, c, font),
        }
    }

    /// 关于本机：底部两行动态显示运行内存与 CPU 占用，每秒刷新。
    fn draw_about(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, ABOUT_TITLE);
        let cr = Rect {
            x: MARGIN,
            y: ABOUT_Y,
            w: CONTENT_W,
            h: 508,
        };
        c.rrect(cr.x, cr.y, cr.w, cr.h, 36, t.surf);
        c.rrect_outline(cr.x, cr.y, cr.w, cr.h, 36, t.rim, 10);
        let mem = if self.mem_total > 0 {
            format!("{} / {} MB", self.mem_used / 1024, self.mem_total / 1024)
        } else {
            "—".to_string()
        };
        let cpu = format!("{}%", self.cpu_pct);
        let rows = about_rows(host, &mem, &cpu);
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = cr.y + 34 + i as i32 * ABOUT_STEP;
            font.draw(c, cr.x + 28, y, k, 22.0, t.text3, 255);
            let v = font.ellipsize(v, 25.0, cr.w - 160);
            let right = cr.x + cr.w - 28;
            let end = if i == VERSION_ROW {
                crate::shell::apps::icons::symbol(c, "right", right, y - 9, t.text3);
                right - 26
            } else {
                right
            };
            font.draw_right(c, end, y, &v, 25.0, t.text, 245);
            if i + 1 < rows.len() {
                c.rect(cr.x + 28, y + 18, cr.w - 56, 1, blend_pixel(t.bg, t.rim, 12));
            }
        }
        font.draw_center(c, 0, W, 700, ABOUT_FOOTER, 20.0, t.text3, 220);
    }

    fn draw_header(&self, host: &Shell, c: &mut Canvas, font: &mut Text, title: &str) {
        let t = host.th;
        c.fill(t.bg);
        let top = if t.dark {
            shade(t.bg, 175)
        } else {
            shade(t.bg, 252)
        };
        c.gradient_v(0, 0, W, TOP, top, t.bg);
        icon(c, Icon::Back, 52, 92, 40, t.text2);
        font.draw(c, 104, 112, title, 52.0, t.text, 255);
    }

    fn draw_wifi(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, "Wi-Fi");
        let r = Rect {
            x: MARGIN,
            y: 164,
            w: CONTENT_W,
            h: 104,
        };
        card(c, t, r);
        icon(c, Icon::Wifi, r.x + 46, r.y + 52, 32, t.text2);
        font.draw(c, r.x + 96, r.y + 62, "Wi-Fi", 28.0, t.text, 255);
        self.switches.draw(c, "wifi", toggle_switch_rect(), host.device.wifi_up,
            if t.dark { t.surf3 } else { rgb(209, 209, 214) }, t.accent);
        let status = if !host.device.wifi_up {
            "Wi-Fi 已关闭".to_string()
        } else if host.device.wifi_busy {
            "正在连接…".to_string()
        } else if !host.device.wifi_ssid.is_empty() {
            format!("已连接 {}", host.device.wifi_ssid)
        } else if host.device.wifi_scanning {
            "正在扫描网络…".to_string()
        } else {
            "未连接".to_string()
        };
        font.draw(c, MARGIN, 334, &status, 20.0, t.text3, 235);
        if !host.device.wifi_up {
            return;
        }
        c.set_clip(0, LIST_TOP, W, H - LIST_TOP);
        for e in self.entries(host) {
            let y = LIST_TOP + e.y - self.scroll;
            if y + e.h < LIST_TOP || y > H {
                continue;
            }
            match e.kind {
                RowKind::Label(s) => {
                    font.draw(c, MARGIN, y + 26, s, 22.0, t.text2, 210);
                }
                RowKind::Hint(s) => {
                    font.draw(c, MARGIN, y + 28, s, 20.0, t.text3, 220);
                }
                RowKind::Ap(i) => self.draw_ap_row(host, c, font, i, y),
                RowKind::Act(s) => {
                    let r = Rect {
                        x: MARGIN,
                        y,
                        w: CONTENT_W,
                        h: 84,
                    };
                    card(c, t, r);
                    font.draw_center(c, r.x, r.x + r.w, y + 52, s, 24.0, t.accent, 255);
                }
                RowKind::Dev(_) => {}
            }
        }
        c.clear_clip();
        self.draw_scrollbar(c, t, LIST_TOP, self.max_scroll(host));
    }

    fn draw_ap_row(&self, host: &Shell, c: &mut Canvas, font: &mut Text, i: usize, y: i32) {
        let t = host.th;
        let Some(ap) = host.device.wifi_aps.get(i) else {
            return;
        };
        let r = Rect {
            x: MARGIN,
            y,
            w: CONTENT_W,
            h: 96,
        };
        card(c, t, r);
        signal_bars(c, t, r.x + 26, r.y + 38, ap.signal);
        let ssid = font.ellipsize(&ap.ssid, 26.0, 230);
        font.draw(c, r.x + 76, r.y + 42, &ssid, 26.0, t.text, 255);
        let sub = if ap.saved {
            "已保存"
        } else {
            "点按连接"
        };
        font.draw(c, r.x + 76, r.y + 70, sub, 18.0, t.text3, 215);
        let connected = !host.device.wifi_ssid.is_empty() && host.device.wifi_ssid == ap.ssid;
        if connected {
            font.draw_right(c, r.x + r.w - 24, r.y + 42, "已连接", 20.0, t.accent, 255);
        } else if ap.secure {
            icon(c, Icon::Lock, r.x + r.w - 40, r.y + 48, 22, t.text3);
        }
    }

    fn draw_bt(&mut self, host:&Shell,c:&mut Canvas,f:&mut Text){
        use crate::shell::apps::{home::bold,icons::symbol};
        let t=host.th;
        let bg=if t.dark{rgb(11,11,11)}else{t.bg};
        let paper=if t.dark{rgb(29,29,33)}else{crate::canvas::WHITE};
        let blue=rgb(20,128,245);
        let green=rgb(45,181,96);
        let rows=self.bt_entries(host);
        c.fill(bg);
        c.set_clip(0,107,W,H-126);
        for (i,r) in rows.iter().enumerate(){
            let y=107+r.y-self.scroll;
            if y+r.h<107||y>H{continue;}
            let cy=y+r.h/2;
            match r.kind{
                RowKind::Label(s)=>{
                    f.draw(c,33,y+44,s,21.,t.text2,255);
                    if s=="附近设备"{
                        let searching=host.device.bt_scanning;
                        f.draw_right(c,446,y+44,if searching{"搜索中…"}else{"重新搜索"},21.,if searching{t.text2}else{host.accent()},255);
                    }
                }
                RowKind::Hint(s)=>{f.draw(c,34,cy+7,s,21.,t.text2,255);}
                RowKind::Act("耳机音量")=>{
                    let Some(level)=host.device.bt_native else {continue};
                    c.rrect(19,y,442,r.h,23,paper);
                    c.rect(19,y,442,24,paper);
                    c.rect(37,y,406,1,t.rim);
                    f.draw(c,37,cy+8,"耳机音量",23.,t.text,255);
                    f.draw_center(c,167,293,cy+8,&format!("{}%",(level*100+63)/127),24.,t.text2,255);
                    c.rrect(302,cy-25,141,50,16,t.surf3);
                    c.rect(372,cy-13,1,26,t.rim);
                    for (x,plus,disabled) in [(337,false,level==0),(408,true,level==127)] {
                        let ink=if disabled{t.text2}else{t.text};
                        c.rrect(x-10,cy-2,21,4,2,ink);
                        if plus{c.rrect(x-2,cy-10,4,21,2,ink);}
                    }
                }
                RowKind::Act(label)=>{
                    let bt=label=="蓝牙";
                    let on=if bt{host.device.bt_up}else{host.prefs.get("autoBT")==1};
                    c.rrect(19,y,442,r.h,23,paper);
                    if bt {
                        c.rrect(35,cy-24,48,48,13,blue);
                        symbol(c,"bluetooth",59,cy,crate::canvas::WHITE);
                    }
                    f.draw(c,if bt{100}else{37},cy+9,label,25.,t.text,255);
                    if bt && host.device.bt_busy{f.draw_right(c,357,cy+7,"连接处理中…",20.,t.text2,255);}
                    self.switches.small(c, label, 410, cy, on, t.surf3, host.accent());
                }
                RowKind::Dev(index)=>{
                    let Some(d)=host.device.bt_devices.get(index)else{continue};
                    let prev=i>0 && matches!(rows[i-1].kind,RowKind::Dev(_));
                    let next=rows.get(i+1).is_some_and(|r|matches!(r.kind,RowKind::Dev(_)|RowKind::Act("耳机音量")));
                    c.rrect(19,y,442,r.h,23,paper);
                    if prev{c.rect(19,y,442,26,paper);c.rect(99,y,348,1,t.rim);}
                    if next{c.rect(19,y+r.h-26,442,26,paper);}
                    c.rrect(35,cy-24,48,48,13,if d.connected{green}else{blue});
                    symbol(c,"phones",59,cy,crate::canvas::WHITE);
                    let name=f.ellipsize(&d.name,25.,if d.paired{222}else{330});
                    f.draw(c,100,cy+if d.connected{-6}else{9},&name,25.,t.text,255);
                    if d.connected{
                        f.draw(c,100,cy+24,&host.bt_format(),20.,t.text2,255);
                        symbol(c,"tick",430,cy,host.accent());
                        f.draw_right(c,407,cy+8,"已连接",21.,t.text2,255);
                    }else if d.paired{f.draw_right(c,441,cy+8,"已配对",21.,t.text2,255);}
                }
                _=>{}
            }
        }
        c.clear_clip();
        symbol(c,"back",35,80,t.text);
        let x=240-f.width("蓝牙",30.)/2;
        bold(f,c,x,92,"蓝牙",30.,t.text);
        self.draw_scrollbar(c,t,107,self.max_scroll(host));
    }

    fn draw_display(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, "显示与亮度");
        let r = slider_rect();
        draw_slider_card(c, font, t, r, Icon::Sun, host.brightness, t.accent);
        font.draw(c, MARGIN, 420, "拖动调节背光亮度", 20.0, t.text3, 225);
        font.draw(
            c,
            MARGIN,
            452,
            "最低亮度按 30 生效，避免屏幕熄灭",
            18.0,
            t.text3,
            215,
        );
    }

    fn draw_sound(&mut self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, "声音");
        c.set_clip(0, TOP, W, H - TOP);
        let sc = self.scroll;

        let r = slider_rect();
        let vr = Rect { y: r.y - sc, ..r };
        if host.device.line {
            card(c,t,vr);
            font.draw_center(c,vr.x,vr.x+vr.w,vr.y+74,"线路输出 · 固定电平",27.,t.text,255);
        } else {
            draw_slider_card(c, font, t, vr, Icon::Speaker, host.vol, t.accent);
        }
        font.draw(
            c,
            MARGIN,
            340 - sc,
            if host.device.line {"请在外接功放上调节音量"} else {"耳机音量"},
            20.0,
            t.text3,
            225,
        );

        section_label(c, font, t, "均衡器", EQ_LABEL_Y - sc);
        let cr = Rect {
            x: MARGIN,
            y: EQ_CARD_Y - sc,
            w: CONTENT_W,
            h: EQ_CARD_H,
        };
        card(c, t, cr);

        // 开关行：图标、标题、右侧开关（整行都能点）。
        let row = eq_switch_row();
        icon(
            c,
            Icon::Sliders,
            cr.x + 46,
            row.y - sc + EQ_SW_H / 2,
            34,
            t.text2,
        );
        font.draw(
            c,
            cr.x + 96,
            row.y - sc + EQ_SW_H / 2 + 10,
            "均衡器",
            28.0,
            t.text,
            255,
        );
        self.switches.draw(
            c, "eq",
            Rect {
                x: cr.x + cr.w - 104,
                y: row.y - sc + (EQ_SW_H - 48) / 2,
                w: 80,
                h: 48,
            },
            host.eq_on,
            if t.dark { t.surf3 } else { rgb(209, 209, 214) }, t.accent,
        );

        // 预放大：抬升段会把峰值顶过满量程，这里先整体压下来。
        let prow = eq_preamp_row();
        let pdb = crate::eq::preamp_db(host.eq_preamp, host.eq_gains);
        let mut ptext = if pdb == 0 {
            "关".to_string()
        } else {
            format!("{} dB", pdb)
        };
        if host.eq_preamp == 0 {
            ptext = format!("自动 · {}", ptext);
        }
        font.draw(
            c,
            cr.x + 96,
            prow.y - sc + EQ_PRE_H / 2 + 9,
            "预放大",
            26.0,
            t.text2,
            255,
        );
        font.draw_right(
            c,
            cr.x + cr.w - 24,
            prow.y - sc + EQ_PRE_H / 2 + 9,
            &ptext,
            24.0,
            t.text3,
            255,
        );

        // 五段滑块：0 dB 参考线在轨道中线，填充从参考线画到旋钮。
        let track_bg = if t.dark {
            rgb(38, 44, 58)
        } else {
            rgb(228, 228, 235)
        };
        for (i, label) in crate::eq::BAND_LABEL.iter().enumerate() {
            let col = eq_band_col(i);
            let cx = col.x + col.w / 2;
            let g = host.eq_gains[i];
            let tone = if host.eq_on { t.accent } else { t.text3 };
            let tx = cx - EQ_TRACK_W / 2;
            let ty = EQ_TRACK_Y - sc;
            c.rrect(tx, ty, EQ_TRACK_W, EQ_TRACK_H, EQ_TRACK_W / 2, track_bg);
            let zy = ty + EQ_TRACK_H / 2;
            c.rect(cx - 22, zy, 44, 1, blend_pixel(t.bg, t.rim, 26));
            let ky = eq_knob_y(g) - sc;
            if ky < zy {
                c.rrect(tx, ky, EQ_TRACK_W, zy - ky, EQ_TRACK_W / 2, tone);
            } else if ky > zy {
                c.rrect(tx, zy, EQ_TRACK_W, ky - zy, EQ_TRACK_W / 2, tone);
            }
            let v = if g > 0 {
                format!("+{}", g)
            } else {
                format!("{}", g)
            };
            font.draw_center(c, col.x, col.x + col.w, EQ_VAL_Y - sc, &v, 22.0, tone, 255);
            c.circle(cx, ky, 11, tone);
            font.draw_center(
                c,
                col.x,
                col.x + col.w,
                EQ_FREQ_Y - sc,
                label,
                18.0,
                t.text3,
                230,
            );
        }

        // 预设：当前增益与某个预设一致时高亮该预设。
        for (i, p) in crate::eq::PRESETS.iter().enumerate() {
            let pr = eq_preset_rect(i);
            let on = host.eq_gains == p.gains;
            let bg = if on {
                if t.dark {
                    rgb(64, 48, 30)
                } else {
                    mix(t.surf, t.accent, 22)
                }
            } else if t.dark {
                t.surf2
            } else {
                t.surf3
            };
            c.rrect(pr.x, pr.y - sc, pr.w, EQ_PRESET_H, EQ_PRESET_H / 2, bg);
            font.draw_center(
                c,
                pr.x,
                pr.x + pr.w,
                pr.y - sc + EQ_PRESET_H / 2 + 8,
                p.name,
                22.0,
                if on { t.accent } else { t.text2 },
                255,
            );
        }

        c.clear_clip();
        self.draw_scrollbar(c, t, TOP, self.max_scroll(host));
    }

    fn draw_scrollbar(&self, c: &mut Canvas, t: Theme, top: i32, max: i32) {
        if max <= 0 {
            return;
        }
        let track_h = H - top - 24;
        let knob_h = (track_h * (H - top) / (H - top + max)).max(40);
        let y = top + 12 + (track_h - knob_h) * self.scroll / max;
        let knob = if t.dark { t.rim } else { rgb(176, 178, 186) };
        c.rrect(W - 8, y, 3, knob_h, 2, knob);
    }

    // ---- 点击命中 --------------------------------------------------------
}
/// 四格信号柱：-55 以内满格，越弱越少。
fn signal_bars(c: &mut Canvas, t: Theme, x: i32, base: i32, signal: i32) {
    let filled = if signal >= -55 {
        4
    } else if signal >= -65 {
        3
    } else if signal >= -75 {
        2
    } else if signal >= -85 {
        1
    } else {
        0
    };
    let heights = [8, 14, 20, 26];
    for (i, h) in heights.iter().enumerate() {
        let col = if i < filled { t.accent } else { t.surf3 };
        c.rrect(x + i as i32 * 8, base + 26 - *h, 5, *h, 2, col);
    }
}
