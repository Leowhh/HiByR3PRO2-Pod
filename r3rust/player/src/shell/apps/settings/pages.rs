use crate::canvas::{blend565, mix, rgb, shade, Canvas};
use crate::font::Text;
use crate::shell::apps::tools::{battery_page, storage_page};
use crate::shell::{
    card, draw_slider_card, draw_switch, fmt_size, page_header, section_label, Rect, Shell, H, W,
};
use crate::theme::{icon, Icon, Theme, CONTENT_W, MARGIN};

use super::lists::RowKind;
use super::{
    eq_band_col, eq_knob_y, eq_preamp_row, eq_preset_rect, eq_switch_row, root_switch_rect,
    slider_rect, toggle_switch_rect, Page, RootRow, SettingsApp, Target, LIST_TOP, ROOT, ROW_H, TOP,
};
use super::{EQ_CARD_H, EQ_CARD_Y, EQ_FREQ_Y, EQ_LABEL_Y, EQ_PRE_H, EQ_PRESET_H, EQ_SW_H,
    EQ_TRACK_H, EQ_TRACK_W, EQ_TRACK_Y, EQ_VAL_Y};

impl SettingsApp {
    // ---- 绘制 ------------------------------------------------------------

    pub(super) fn draw_page(&self, page: Page, host: &Shell, c: &mut Canvas, font: &mut Text) {
        match page {
            Page::Root => self.draw_root(host, c, font),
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
        page_header(c, font, t, "关于本机", None);
        let cr = Rect {
            x: MARGIN,
            y: 164,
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
        let rows = [
            ("型号", "HiBy R3 PRO II".to_string()),
            ("芯片", "Ingenic X1600 · MIPS32".to_string()),
            ("系统", "r3player shell 2".to_string()),
            ("构建", host.device.build.clone()),
            ("内核", "Linux 4.4.94".to_string()),
            ("运行内存", mem),
            ("CPU", format!("{}%", self.cpu_pct)),
            ("序列号", host.device.serial.clone()),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = cr.y + 34 + i as i32 * 56;
            font.draw(c, cr.x + 28, y, k, 22.0, t.text3, 255);
            let v = font.ellipsize(v, 25.0, cr.w - 160);
            font.draw_right(c, cr.x + cr.w - 28, y, &v, 25.0, t.text, 245);
            if i + 1 < rows.len() {
                c.rect(cr.x + 28, y + 18, cr.w - 56, 1, blend565(t.bg, t.rim, 12));
            }
        }
        font.draw_center(c, 0, W, 700, "内存与 CPU 每秒刷新", 20.0, t.text3, 220);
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

    fn draw_root(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, "设置");
        c.set_clip(0, TOP, W, H - TOP);
        let mut y = 164 - self.scroll;
        for sec in ROOT {
            let n = sec.rows.len() as i32;
            if y > TOP - 40 && y < H + 40 {
                section_label(c, font, t, sec.label, y);
            }
            let card_y = y + 14;
            let cr = Rect {
                x: MARGIN,
                y: card_y,
                w: CONTENT_W,
                h: n * ROW_H,
            };
            if cr.y < H && cr.y + cr.h > TOP {
                card(c, t, cr);
            }
            for (i, row) in sec.rows.iter().enumerate() {
                let r = Rect {
                    x: MARGIN,
                    y: card_y + i as i32 * ROW_H,
                    w: CONTENT_W,
                    h: ROW_H,
                };
                if r.y + r.h < TOP || r.y > H {
                    continue;
                }
                self.draw_root_row(host, c, font, row, r);
                if i as i32 + 1 < n {
                    let sep = blend565(t.bg, t.rim, 14);
                    c.rect(r.x + 96, r.y + r.h - 1, r.w - 116, 1, sep);
                }
            }
            y = card_y + n * ROW_H + 42;
        }
        c.clear_clip();
        self.draw_scrollbar(c, t, TOP, self.max_scroll(host));
    }

    fn draw_root_row(&self, host: &Shell, c: &mut Canvas, font: &mut Text, row: &RootRow, r: Rect) {
        let t = host.th;
        icon(c, row.ic, r.x + 46, r.y + r.h / 2, 30, t.text2);
        font.draw(c, r.x + 96, r.y + r.h / 2 + 10, row.title, 28.0, t.text, 255);
        if row.target == Target::Theme {
            draw_switch(c, t, root_switch_rect(r), t.dark);
            return;
        }
        let v = self.root_value(host, row.target);
        if !v.is_empty() {
            let v = font.ellipsize(&v, 20.0, 176);
            font.draw_right(c, r.x + r.w - 52, r.y + r.h / 2 + 8, &v, 20.0, t.text3, 230);
        }
        icon(c, Icon::ChevronRight, r.x + r.w - 30, r.y + r.h / 2, 22, t.text3);
    }

    fn root_value(&self, host: &Shell, target: Target) -> String {
        let d = &host.device;
        match target {
            Target::Wifi => {
                if !d.wifi_up {
                    "关闭".into()
                } else if d.wifi_ssid.is_empty() {
                    "已开启".into()
                } else {
                    d.wifi_ssid.clone()
                }
            }
            Target::Bt => {
                if !d.bt_up {
                    "关闭".into()
                } else if let Some(dev) = d.bt_devices.iter().find(|x| x.connected) {
                    dev.name.clone()
                } else {
                    "已开启".into()
                }
            }
            Target::Display => format!("{}%", host.brightness),
            Target::Sound => format!("{}%", host.vol),
            Target::Battery => format!("{}%", d.battery),
            Target::Storage => format!(
                "可用 {}",
                fmt_size(d.card_total.saturating_sub(d.card_used))
            ),
            _ => String::new(),
        }
    }

    fn draw_wifi(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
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
        draw_switch(c, t, toggle_switch_rect(), host.device.wifi_up);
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
        let sub = if ap.saved { "已保存" } else { "点按连接" };
        font.draw(c, r.x + 76, r.y + 70, sub, 18.0, t.text3, 215);
        let connected =
            !host.device.wifi_ssid.is_empty() && host.device.wifi_ssid == ap.ssid;
        if connected {
            font.draw_right(c, r.x + r.w - 24, r.y + 42, "已连接", 20.0, t.accent, 255);
        } else if ap.secure {
            icon(c, Icon::Lock, r.x + r.w - 40, r.y + 48, 22, t.text3);
        }
    }

    fn draw_bt(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, "蓝牙");
        let r = Rect {
            x: MARGIN,
            y: 164,
            w: CONTENT_W,
            h: 104,
        };
        card(c, t, r);
        icon(c, Icon::Bluetooth, r.x + 46, r.y + 52, 32, t.text2);
        font.draw(c, r.x + 96, r.y + 62, "蓝牙", 28.0, t.text, 255);
        draw_switch(c, t, toggle_switch_rect(), host.device.bt_up);
        let status = if !host.device.bt_up {
            "蓝牙已关闭".to_string()
        } else if host.device.bt_busy {
            "正在处理…".to_string()
        } else if let Some(dev) = host.device.bt_devices.iter().find(|d| d.connected) {
            format!("已连接 {}", dev.name)
        } else if host.device.bt_scanning {
            "正在搜索设备…".to_string()
        } else {
            "未连接".to_string()
        };
        font.draw(c, MARGIN, 334, &status, 20.0, t.text3, 235);
        if !host.device.bt_up {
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
                RowKind::Dev(i) => self.draw_dev_row(host, c, font, i, y),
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
                RowKind::Ap(_) => {}
            }
        }
        c.clear_clip();
        self.draw_scrollbar(c, t, LIST_TOP, self.max_scroll(host));
    }

    fn draw_dev_row(&self, host: &Shell, c: &mut Canvas, font: &mut Text, i: usize, y: i32) {
        let t = host.th;
        let Some(dev) = host.device.bt_devices.get(i) else {
            return;
        };
        let r = Rect {
            x: MARGIN,
            y,
            w: CONTENT_W,
            h: 96,
        };
        card(c, t, r);
        let plate = if dev.connected { t.accent } else { t.surf2 };
        c.rrect(r.x + 20, r.y + 24, 48, 48, 16, plate);
        icon(
            c,
            Icon::Bluetooth,
            r.x + 44,
            r.y + 48,
            24,
            if dev.connected { t.on_accent } else { t.text2 },
        );
        let name = font.ellipsize(&dev.name, 24.0, 226);
        font.draw(c, r.x + 84, r.y + 42, &name, 24.0, t.text, 255);
        font.draw(c, r.x + 84, r.y + 68, &dev.mac, 18.0, t.text3, 210);
        let (label, col) = if dev.connected {
            ("断开", t.text2)
        } else if dev.paired {
            ("连接", t.accent)
        } else {
            ("配对", t.accent)
        };
        font.draw_right(c, r.x + r.w - 24, r.y + 46, label, 20.0, col, 255);
    }

    fn draw_display(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, "显示与亮度");
        let r = slider_rect();
        draw_slider_card(c, font, t, r, Icon::Sun, host.brightness, t.accent);
        font.draw(c, MARGIN, 420, "拖动调节背光亮度", 20.0, t.text3, 225);
        font.draw(c, MARGIN, 452, "最低亮度按 30 生效，避免屏幕熄灭", 18.0, t.text3, 215);
    }

    fn draw_sound(&self, host: &Shell, c: &mut Canvas, font: &mut Text) {
        let t = host.th;
        self.draw_header(host, c, font, "声音");
        c.set_clip(0, TOP, W, H - TOP);
        let sc = self.scroll;

        let r = slider_rect();
        let vr = Rect { y: r.y - sc, ..r };
        draw_slider_card(c, font, t, vr, Icon::Speaker, host.vol, t.accent);
        font.draw(c, MARGIN, 340 - sc, "音量同时作用于耳机与扬声器", 20.0, t.text3, 225);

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
        icon(c, Icon::Sliders, cr.x + 46, row.y - sc + EQ_SW_H / 2, 34, t.text2);
        font.draw(c, cr.x + 96, row.y - sc + EQ_SW_H / 2 + 10, "均衡器", 28.0, t.text, 255);
        draw_switch(
            c,
            t,
            Rect {
                x: cr.x + cr.w - 104,
                y: row.y - sc + (EQ_SW_H - 48) / 2,
                w: 80,
                h: 48,
            },
            host.eq_on,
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
            c.rect(cx - 22, zy, 44, 1, blend565(t.bg, t.rim, 26));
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
            font.draw_center(c, col.x, col.x + col.w, EQ_FREQ_Y - sc, label, 18.0, t.text3, 230);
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

    pub(super) fn root_hit(&self, x: i32, y: i32) -> Option<(Target, Rect)> {
        let cy = y + self.scroll;
        let mut ly = 164;
        for sec in ROOT {
            let n = sec.rows.len() as i32;
            let card_y = ly + 14;
            for (i, row) in sec.rows.iter().enumerate() {
                let r = Rect {
                    x: MARGIN,
                    y: card_y + i as i32 * ROW_H,
                    w: CONTENT_W,
                    h: ROW_H,
                };
                if r.contains(x, cy) {
                    return Some((row.target, r));
                }
            }
            ly = card_y + n * ROW_H + 42;
        }
        None
    }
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
