//! 工具类小页面：连接（Wi-Fi/蓝牙开关）、电池、时钟、存储、关于。
//! 除“连接”上的两个开关外都是纯展示；返回键、状态栏与页面过渡由宿主负责。

use crate::canvas::{blend565, mix, shade, Canvas};
use crate::font::Text;
use crate::shell::app::App;
use crate::shell::{
    card, cos_q_pub, draw_switch, fmt_size, page_header, sin_q_pub, Action, Rect, Route, Shell,
    W,
};
use crate::theme::{icon, Icon, Theme, CONTENT_W, MARGIN};

// ---- 连接 ---------------------------------------------------------------

pub struct ConnectApp {
    pressed: Option<(bool, Rect, u64)>,
    drag: bool,
}

fn wifi_switch() -> Rect {
    Rect {
        x: 28 + 424 - 104,
        y: 164 + 42,
        w: 80,
        h: 48,
    }
}

fn bt_switch() -> Rect {
    Rect {
        x: 28 + 424 - 104,
        y: 310 + 42,
        w: 80,
        h: 48,
    }
}

impl ConnectApp {
    pub fn new() -> ConnectApp {
        ConnectApp {
            pressed: None,
            drag: false,
        }
    }
}

impl App for ConnectApp {
    fn id(&self) -> Route {
        Route::Connect
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        let t: Theme = host.th;
        page_header(c, font, t, "连接", Some("Wi-Fi 与蓝牙"));
        let w = Rect {
            x: 28,
            y: 164,
            w: 424,
            h: 128,
        };
        let b = Rect {
            x: 28,
            y: 310,
            w: 424,
            h: 128,
        };
        let list = [
            (
                w,
                Icon::Wifi,
                "Wi-Fi",
                host.device.wifi_up,
                if host.device.wifi_up && !host.device.wifi_ip.is_empty() {
                    host.device.wifi_ip.clone()
                } else if host.device.wifi_up {
                    "已开启".to_string()
                } else {
                    "已关闭".to_string()
                },
            ),
            (
                b,
                Icon::Bluetooth,
                "蓝牙",
                host.device.bt_up,
                if host.device.bt_up {
                    if host.device.bt_addr.is_empty() {
                        "已开启".to_string()
                    } else {
                        host.device.bt_addr.clone()
                    }
                } else {
                    "已关闭".to_string()
                },
            ),
        ];
        for (r, ic, title, on, sub) in list {
            c.rrect(r.x, r.y, r.w, r.h, 34, t.surf);
            c.rrect_outline(r.x, r.y, r.w, r.h, 34, t.rim, 10);
            let tile = Rect {
                x: r.x + 22,
                y: r.y + 26,
                w: 76,
                h: 76,
            };
            let plate = if on {
                if t.dark {
                    shade(t.accent, 55)
                } else {
                    mix(t.surf, t.accent, 30)
                }
            } else {
                t.surf2
            };
            c.rrect(tile.x, tile.y, tile.w, tile.h, 24, plate);
            icon(
                c,
                ic,
                tile.x + 38,
                tile.y + 38,
                40,
                if on { t.accent } else { t.text2 },
            );
            font.draw(c, r.x + 120, r.y + 54, title, 32.0, t.text, 255);
            let sub = font.ellipsize(&sub, 22.0, r.w - 240);
            font.draw(c, r.x + 120, r.y + 84, &sub, 22.0, t.text3, 240);
            draw_switch(
                c,
                t,
                Rect {
                    x: r.x + r.w - 104,
                    y: r.y + 42,
                    w: 80,
                    h: 48,
                },
                on,
            );
        }
        let info = Rect {
            x: 28,
            y: 488,
            w: 424,
            h: 120,
        };
        c.rrect(info.x, info.y, info.w, info.h, 32, t.surf);
        c.rrect_outline(info.x, info.y, info.w, info.h, 32, t.rim, 10);
        font.draw(c, info.x + 28, info.y + 36, "IP 地址", 20.0, t.text3, 255);
        let ip = if host.device.wifi_ip.is_empty() {
            "—".to_string()
        } else {
            host.device.wifi_ip.clone()
        };
        font.draw(c, info.x + 28, info.y + 72, &ip, 26.0, t.text, 245);
        font.draw(c, info.x + 232, info.y + 36, "蓝牙地址", 20.0, t.text3, 255);
        let mac = if host.device.bt_addr.is_empty() {
            "—".to_string()
        } else {
            host.device.bt_addr.clone()
        };
        font.draw(c, info.x + 232, info.y + 72, &mac, 22.0, t.text, 245);
        font.draw(c, MARGIN, 690, "切换后需要几秒钟生效", 20.0, t.text3, 220);
    }

    fn touch_down(&mut self, _host: &mut Shell, x: i32, y: i32, now: u64) -> bool {
        let ws = wifi_switch();
        let bs = bt_switch();
        self.pressed = if ws.contains(x, y) {
            Some((true, ws, now))
        } else if bs.contains(x, y) {
            Some((false, bs, now))
        } else {
            None
        };
        self.drag = self.pressed.is_some();
        self.drag
    }

    fn touch_move(&mut self, _host: &mut Shell, x: i32, y: i32, _now: u64) {
        if let Some((_, r, _)) = self.pressed {
            // 手指滑出开关即取消点按
            if !r.inflated(36).contains(x, y) {
                self.pressed = None;
            }
        }
    }

    fn touch_up(&mut self, host: &mut Shell, x: i32, y: i32, now: u64) {
        if let Some((wifi, r, t0)) = self.pressed.take() {
            if r.contains(x, y) && now.saturating_sub(t0) < 600 {
                if wifi {
                    host.push_action(Action::Wifi(!host.device.wifi_up));
                } else {
                    host.push_action(Action::Bt(!host.device.bt_up));
                }
            }
        }
        self.drag = false;
    }

    fn touch_cancel(&mut self) {
        self.pressed = None;
        self.drag = false;
    }
}

// ---- 电池 ---------------------------------------------------------------

pub struct BatteryApp;

impl BatteryApp {
    pub fn new() -> BatteryApp {
        BatteryApp
    }
}

impl App for BatteryApp {
    fn id(&self) -> Route {
        Route::Battery
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        battery_page(host, c, font);
    }
}

/// 电池页正文；设置里的二级页也复用它。
pub(crate) fn battery_page(host: &Shell, c: &mut Canvas, font: &mut Text) {
    {
        let t: Theme = host.th;
        page_header(c, font, t, "电池", None);
        let cx = W / 2;
        let cy = 298;
        let r = 140;
        c.ring(cx, cy, r, 18, t.surf2);
        let p = host.device.battery.clamp(0, 100);
        let mut a = 0;
        let end = 360 * p / 100;
        while a < end {
            let a2 = (a + 2).min(end);
            let (x0, y0) = (cx + r * sin_q_pub(a) / 1024, cy - r * cos_q_pub(a) / 1024);
            let (x1, y1) = (cx + r * sin_q_pub(a2) / 1024, cy - r * cos_q_pub(a2) / 1024);
            c.line(
                x0,
                y0,
                x1,
                y1,
                18,
                if host.device.charging { t.ok } else { t.accent },
            );
            a = a2;
        }
        let s = format!("{}", p);
        font.draw_center(c, 0, W, cy + 26, &s, 96.0, t.text, 255);
        font.draw_center(c, 0, W, cy + 62, "电量", 24.0, t.text3, 255);
        let state = if host.device.charging { "充电中" } else { "使用中" };
        let col = if host.device.charging { t.ok } else { t.text2 };
        font.draw_center(c, 0, W, 488, state, 26.0, col, 255);
        let cr = Rect {
            x: MARGIN,
            y: 524,
            w: CONTENT_W,
            h: 140,
        };
        card(c, t, cr);
        let mv = host.device.voltage_mv;
        let rows = [
            ("电压", format!("{}.{:02} V", mv / 1000, (mv % 1000) / 10)),
            (
                "温度",
                format!("{}.{} °C", host.device.temp_c / 10, host.device.temp_c % 10),
            ),
            (
                "状态",
                if host.device.charging {
                    "正在充电".into()
                } else {
                    "放电中".into()
                },
            ),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = cr.y + 38 + i as i32 * 44;
            font.draw(c, cr.x + 28, y, k, 22.0, t.text3, 255);
            font.draw_right(c, cr.x + cr.w - 28, y, v, 26.0, t.text, 245);
            if i + 1 < rows.len() {
                c.rect(cr.x + 28, y + 16, cr.w - 56, 1, blend565(t.bg, t.rim, 12));
            }
        }
    }
}

// ---- 时钟 ---------------------------------------------------------------

pub struct ClockApp;

impl ClockApp {
    pub fn new() -> ClockApp {
        ClockApp
    }
}

impl App for ClockApp {
    fn id(&self) -> Route {
        Route::Clock
    }

    fn origin(&self) -> Rect {
        Rect {
            x: 272,
            y: 358,
            w: 112,
            h: 112,
        }
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        let t: Theme = host.th;
        page_header(c, font, t, "时钟", None);
        font.draw_center(c, 0, W, 348, &host.device.time, 132.0, t.text, 255);
        font.draw_center(c, 0, W, 392, &host.device.date_line, 26.0, t.text2, 240);
        font.draw_center(
            c,
            0,
            W,
            430,
            &format!("已运行 {}", host.device.uptime),
            20.0,
            t.text3,
            235,
        );
        c.rrect(W / 2 - 32, 468, 64, 3, 2, blend565(t.bg, t.rim, 40));
    }
}

// ---- 存储 ---------------------------------------------------------------

pub struct StorageApp;

impl StorageApp {
    pub fn new() -> StorageApp {
        StorageApp
    }
}

impl App for StorageApp {
    fn id(&self) -> Route {
        Route::Storage
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        storage_page(host, c, font);
    }
}

/// 存储页正文；设置里的二级页也复用它。
pub(crate) fn storage_page(host: &Shell, c: &mut Canvas, font: &mut Text) {
    {
        let t: Theme = host.th;
        page_header(c, font, t, "存储", None);
        let items = [
            (
                "存储卡",
                host.device.card_used,
                host.device.card_total,
                t.accent,
            ),
            (
                "内部存储",
                host.device.data_used,
                host.device.data_total,
                t.mint,
            ),
        ];
        for (i, (title, used, total, col)) in items.iter().enumerate() {
            let y = 168 + i as i32 * 180;
            let r = Rect {
                x: MARGIN,
                y,
                w: CONTENT_W,
                h: 160,
            };
            c.rrect(r.x, r.y, r.w, r.h, 32, t.surf);
            c.rrect_outline(r.x, r.y, r.w, r.h, 32, t.rim, 10);
            font.draw(c, r.x + 28, r.y + 48, title, 30.0, t.text, 255);
            let pct = if *total > 0 {
                (*used * 100 / *total).min(100) as i32
            } else {
                0
            };
            font.draw_right(c, r.x + r.w - 28, r.y + 46, &format!("{}%", pct), 24.0, t.text2, 240);
            let bar = Rect {
                x: r.x + 28,
                y: r.y + 78,
                w: r.w - 56,
                h: 10,
            };
            c.rrect(bar.x, bar.y, bar.w, bar.h, 5, t.surf3);
            c.rrect(bar.x, bar.y, (bar.w * pct / 100).max(8), bar.h, 5, *col);
            font.draw(
                c,
                r.x + 28,
                r.y + 128,
                &format!("已用 {}", fmt_size(*used)),
                20.0,
                t.text3,
                240,
            );
            font.draw_right(
                c,
                r.x + r.w - 28,
                r.y + 128,
                &format!("共 {}", fmt_size(*total)),
                20.0,
                t.text3,
                240,
            );
        }
        font.draw(c, MARGIN, 580, "存储卡为 TF 卡 · 内部为系统分区", 20.0, t.text3, 220);
    }
}

// ---- 关于 ---------------------------------------------------------------

pub struct AboutApp;

impl AboutApp {
    pub fn new() -> AboutApp {
        AboutApp
    }
}

impl App for AboutApp {
    fn id(&self) -> Route {
        Route::About
    }

    fn draw(&mut self, host: &mut Shell, c: &mut Canvas, font: &mut Text, _now: u64) {
        about_page(host, c, font);
    }
}

/// 关于本机正文；设置里的二级页也复用它。
pub(crate) fn about_page(host: &Shell, c: &mut Canvas, font: &mut Text) {
    {
        let t: Theme = host.th;
        page_header(c, font, t, "关于本机", None);
        let cr = Rect {
            x: MARGIN,
            y: 164,
            w: CONTENT_W,
            h: 448,
        };
        c.rrect(cr.x, cr.y, cr.w, cr.h, 36, t.surf);
        c.rrect_outline(cr.x, cr.y, cr.w, cr.h, 36, t.rim, 10);
        let rows = [
            ("型号", "HiBy R3 PRO II".to_string()),
            ("芯片", "Ingenic X1600 · MIPS32".to_string()),
            ("系统", "r3player shell 2".to_string()),
            ("构建", host.device.build.clone()),
            ("内核", "Linux 4.4.94".to_string()),
            ("内存", "56 MB".to_string()),
            ("序列号", host.device.serial.clone()),
        ];
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = cr.y + 38 + i as i32 * 56;
            font.draw(c, cr.x + 28, y, k, 22.0, t.text3, 255);
            let v = font.ellipsize(v, 25.0, cr.w - 160);
            font.draw_right(c, cr.x + cr.w - 28, y, &v, 25.0, t.text, 245);
            if i + 1 < rows.len() {
                c.rect(cr.x + 28, y + 18, cr.w - 56, 1, blend565(t.bg, t.rim, 12));
            }
        }
        font.draw_center(c, 0, W, 684, "为音乐而生 · 全面屏手势", 20.0, t.text3, 220);
    }
}
