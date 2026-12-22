//! Clock, sleep timer and civil time editor. All dimensions are device pixels.
use crate::canvas::Pixel;
use super::{home::bold, icons::symbol};
use crate::{
    canvas::{blend_pixel, rgb, Canvas},
    font::Text,
    motion::{ease_out, fling_dist, ScrollState, Tween},
    shell::{
        app::App, draw_switch, timepiece as time, zones, Action, Rect, Route, Shell, H, W,
    },
};
#[derive(Debug, Clone, Copy, PartialEq)]
enum Page {
    Face,
    Sleep,
    Date,
    Zones,
    Edit(usize),
}
const STEP: i32 = 69;
const MID: i32 = 386;
const CITY: i32 = 78;
const MAX: i32 = 48 * CITY - (686 - 120);

// The analogue dial is refreshed at launch. Its surrounding text only
// changes with the local date, zone or timer. A digital face also shows HH:MM.
#[derive(Clone, Copy, PartialEq)]
struct FaceStamp {
    period: i64,
    zone: i32,
    digital: bool,
    hour24: bool,
    dark: bool,
}
impl FaceStamp {
    fn new(h: &Shell, wall: i64) -> Self {
        let zone = zone(h);
        let digital = h.prefs.get("clockFace") == 1;
        let local = wall + zones::offset(zone, wall) as i64;
        Self {
            period: local.div_euclid(if digital { 60 } else { 86400 }),
            zone,
            digital,
            hour24: h.prefs.get("clock24") != 0,
            dark: h.th.dark,
        }
    }
}
pub struct ClockApp {
    page: Page,
    face_stamp: Option<FaceStamp>,
    settings: bool,
    direct: bool,
    wake: Option<u64>,
    start: Option<(i32, i32)>,
    wheel: Option<usize>,
    roll: ScrollState,
    wheel_y: [i32; 2],
    snap: [Option<Tween>; 2],
    shutdown: bool,
    cities: Vec<(usize, i32)>,
    scroll: i32,
    fields: [i32; 6],
    focus: usize,
    fade: Option<u64>,
}
fn zone(h: &Shell) -> i32 {
    let z = h.prefs.get("zone4");
    if (0..48).contains(&z) {
        z
    } else {
        31
    }
}
fn gmt(offset: i32) -> String {
    let n = offset.abs() / 60;
    format!(
        "GMT{}{}{}",
        if offset < 0 { "−" } else { "+" },
        n / 60,
        if n % 60 > 0 {
            format!(":{:02}", n % 60)
        } else {
            String::new()
        }
    )
}
fn remaining(h: &Shell, now: u64) -> String {
    if h.prefs.sleep_end {
        return "本曲结束".into();
    }
    if h.prefs.sleep_until == 0 {
        return "关闭".into();
    }
    let s = h.prefs.sleep_until.saturating_sub(now).div_ceil(1000);
    if s < 3600 {
        format!("{:02}:{:02}", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}
fn face(c: &mut Canvas, y: i32, r: i32, [h, m, s]: [i32; 3], rim: Pixel) {
    let black = rgb(24, 24, 22);
    let red = rgb(248, 78, 30);
    c.circle_aa(240, y, r + 5, rim);
    c.circle_aa(240, y, r, rgb(251, 251, 249));
    let dial = super::dial::Dial{x:240,y,phase:0};
    let mut stroke = |a: i32, i: i32, o: i32, w: i32, ink: Pixel| {
        dial.hand(c,a,i*r*1024/100,o*r*1024/100,w*1024,ink)
    };
    for i in 0..60 {
        if i % 5 == 0 {
            stroke(i * 12, 77, 91, (r / 30).max(2), black)
        } else {
            stroke(i * 12, 84, 92, 1, rgb(118, 119, 118))
        }
    }
    stroke(h % 12 * 60 + m, -5, 49, r * 7 / 100, black);
    stroke(m * 12, -5, 75, r * 7 / 100, black);
    stroke(s * 12, -23, 81, (r / 36).max(1), red);
    c.circle_aa(240, y, r / 13, black);
    c.circle_aa(240, y, r / 13 - 2, red);
}
impl ClockApp {
    pub fn new() -> Self {
        Self {
            page: Page::Face,
            face_stamp: None,
            settings: false,
            direct: false,
            wake: None,
            start: None,
            wheel: None,
            roll: ScrollState::new(),
            wheel_y: [0, 30 * STEP],
            snap: [None; 2],
            shutdown: false,
            cities: vec![],
            scroll: 0,
            fields: [0; 6],
            focus: 0,
            fade: None,
        }
    }
    fn open(&mut self, h: &Shell, p: Page) {
        self.touch_cancel();
        self.snap = [None; 2];
        self.face_stamp = None;
        self.page = p;
        self.wake = None;
        self.fade = None;
        match p {
            Page::Sleep => {
                let n = h.prefs.get("sleepMin").clamp(1, 779);
                self.wheel_y = [n / 60 * STEP, n % 60 * STEP];
                self.shutdown = false;
            }
            Page::Zones => {
                let wall = h.wall();
                self.cities = (0..zones::CITIES.len())
                    .map(|i| (i, zones::offset(i as i32, wall)))
                    .collect();
                self.cities.sort_by_key(|p| p.1);
                let current = self
                    .cities
                    .iter()
                    .position(|p| p.0 == zone(h) as usize)
                    .unwrap_or(0);
                self.scroll = (current as i32 * CITY - 2 * CITY).clamp(0, MAX);
            }
            Page::Edit(i) => {
                self.fields = time::parts(zone(h), h.wall());
                self.fields[0] = self.fields[0].clamp(2020, 2040);
                self.focus = i;
            }
            _ => (),
        }
    }
    fn save_time(&mut self, h: &mut Shell) {
        let mut p = self.fields;
        if self.page == Page::Edit(0) {
            p[3..].copy_from_slice(&time::parts(zone(h), h.wall())[3..]);
        }
        let Some(target) = time::resolve(zone(h), p) else {
            h.show_toast("该时间不可用，请检查夏令时".into());
            return;
        };
        // r145 P4：确认的时间直接落到系统时钟并回写 RTC。以前只改播放器
        // 自己的偏移，断电重启就回到旧时间；现在重启后仍应保持。
        h.push_action(Action::SetClock(target));
        // clockOffset 只在系统时钟确实写入成功后由主循环清零；
        // 写失败时保留旧偏移，不能让界面与持久化状态提前失配。
        self.open(h, Page::Date);
    }
    fn mode(&self, h: &mut Shell) {
        h.prefs
            .set("clock24", i32::from(h.prefs.get("clock24") == 0));
        h.save_prefs();
    }
    fn wheel_max(i: usize) -> i32 {
        [12, 59][i] * STEP
    }
    fn align(&mut self, i: usize, target: i32, now: u64) {
        let from = self.wheel_y[i];
        let to = (target.clamp(0, Self::wheel_max(i)) + STEP / 2) / STEP * STEP;
        self.snap[i] = (from != to).then_some(Tween {
            from,
            to,
            t0: now,
            dur: 150 + ((from - to).unsigned_abs() as u64 / 2).min(310),
            curve: ease_out,
        });
    }
    fn minutes(&self) -> u64 {
        let n = |i: usize| {
            self.snap[i]
                .map_or(self.wheel_y[i], |a| a.to)
                .clamp(0, Self::wheel_max(i))
                / STEP
        };
        (n(0) * 60 + n(1)) as u64
    }
    fn tap(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        match self.page {
            Page::Face => match y {
                42..118 if x >= 378 => {
                    self.mode(h);
                    h.show_toast(
                        if h.prefs.get("clock24") == 1 {
                            "24 小时制"
                        } else {
                            "12 小时制"
                        }
                        .into(),
                    );
                }
                118..504 => {
                    h.prefs
                        .set("clockFace", i32::from(h.prefs.get("clockFace") == 0));
                    h.save_prefs();
                    self.fade = Some(now);
                }
                504..588 => self.open(h, Page::Sleep),
                588..676 => self.open(h, Page::Date),
                _ => (),
            },
            Page::Sleep => match y {
                120..184 if !h.prefs.sleeping() => self.shutdown = x >= 240,
                120..184 => h.show_toast("请先取消当前定时".into()),
                548..616 if !h.prefs.sleeping() => {
                    if !h.playback.is_loaded() || h.playback.ended {
                        h.show_toast("请先选择歌曲".into());
                        return;
                    }
                    h.prefs.arm_sleep(now, 0, true, self.shutdown);
                    self.shutdown = false;
                }
                620..692 => {
                    if h.prefs.sleeping() {
                        h.prefs.arm_sleep(now, 0, false, false);
                        self.shutdown = false;
                    } else {
                        let n = self.minutes();
                        if n == 0 {
                            h.show_toast("请先设定时长".into());
                            return;
                        }
                        h.prefs.arm_sleep(now, n, false, self.shutdown);
                        self.shutdown = false;
                        h.save_prefs();
                    }
                }
                _ => (),
            },
            Page::Date => match y {
                266..344 => self.mode(h),
                344..432 => self.open(h, Page::Zones),
                432..510 => self.open(h, Page::Edit(0)),
                510..588 => self.open(h, Page::Edit(3)),
                602..676 => {
                    // 需要已连 Wi-Fi；没有网络时只记一条失败事件，不改时间。
                    h.push_action(Action::NtpSync);
                    h.show_toast("正在网络校时".into());
                }
                _ => (),
            },
            Page::Zones if (120..686).contains(&y) => {
                let pos = (y - 120 + self.scroll).div_euclid(CITY);
                if let Some(&(z, _)) = self.cities.get(pos as usize) {
                    h.prefs.set("zone4", z as i32);
                    h.refresh_clock();
                    h.save_prefs();
                    self.open(h, Page::Date)
                }
            }
            Page::Edit(base) => match y {
                324..438 => self.focus = base + ((x - 18) / 148).clamp(0, 2) as usize,
                451..525 => time::step(&mut self.fields, self.focus, if x < 240 { -1 } else { 1 }),
                608..687 => self.save_time(h),
                _ => (),
            },
            _ => (),
        }
    }
    fn draw_face(&self, h: &Shell, c: &mut Canvas, f: &mut Text, now: u64) {
        let t = h.th;
        symbol(c, "settings", 438, 80, t.text);
        let digital = h.prefs.get("clockFace") == 1;
        if digital {
            let label = h.clock_label();
            let size = if label.len() > 5 { 86. } else { 112. };
            f.draw_center(c, 0, 480, 324, &label, size, t.text, 255);
        } else {
            let [_, _, _, hours, minutes, seconds] = time::parts(zone(h), h.wall());
            face(c, 279, 141, [hours, minutes, seconds], t.surf3);
        }
        f.draw_center(
            c,
            0,
            480,
            if digital { 390 } else { 470 },
            &h.device.date_line,
            26.,
            t.text,
            255,
        );
        if let Some(ts) = self.fade {
            let alpha = 150 * (180 - now.saturating_sub(ts).min(180)) / 180;
            c.rrect_alpha(0, 118, 480, 382, 0, t.bg, alpha as u32);
        }
        for (i, (name, ic, val)) in [
            ("睡眠定时", "moon", remaining(h, now)),
            (
                "日期与时间",
                "settings",
                zones::CITIES[zone(h) as usize].into(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 504 + i as i32 * 84;
            c.rect(25, y, 430, 1, blend_pixel(t.bg, t.rim, 45));
            symbol(
                c,
                ic,
                48,
                y + 42,
                if i == 0 { rgb(132, 110, 237) } else { t.text2 },
            );
            f.draw(c, 82, y + 51, name, 25., t.text, 255);
            f.draw_right(
                c,
                409,
                y + 50,
                &val,
                22.,
                if i == 0 && h.prefs.sleeping() {
                    h.accent()
                } else {
                    t.text2
                },
                255,
            );
            symbol(c, "right", 438, y + 42, t.text3);
        }
    }
    fn draw_sleep(&self, h: &Shell, c: &mut Canvas, f: &mut Text, now: u64) {
        let t = h.th;
        c.rrect(24, 124, 432, 56, 16, t.surf3);
        let mode = if h.prefs.sleeping() {
            h.prefs.sleep_shutdown
        } else {
            self.shutdown
        };
        c.rrect(28 + 212 * i32::from(mode), 128, 212, 48, 13, t.surf);
        for (i, s) in ["暂停并熄屏", "关机"].iter().enumerate() {
            let x = 28 + i as i32 * 212;
            f.draw_center(
                c,
                x,
                x + 212,
                161,
                s,
                23.,
                if i == mode as usize { t.text } else { t.text2 },
                255,
            )
        }
        let active = h.prefs.sleeping();
        let hint = if active {
            if mode && h.device.plugged {
                "充电时仅暂停并熄屏"
            } else if mode {
                "到时自动关机"
            } else {
                "到时暂停播放并熄屏"
            }
        } else if !mode {
            "到时暂停播放并熄屏"
        } else if h.device.plugged {
            "充电时仅暂停并熄屏"
        } else {
            "到时自动关机，仅这一次"
        };
        f.draw_center(
            c,
            0,
            480,
            217,
            &hint,
            22.,
            if active { h.accent() } else { t.text2 },
            255,
        );
        c.rrect(
            30,
            MID - 35,
            420,
            69,
            16,
            if t.dark { t.surf } else { t.surf3 },
        );
        if active {
            f.draw_center(
                c,
                0,
                480,
                MID - 65,
                if h.prefs.sleep_end {
                    "定时停止"
                } else {
                    "剩余时间"
                },
                23.,
                t.text2,
                255,
            );
            f.draw_center(c, 0, 480, MID + 16, &remaining(h, now), 52., t.text, 255);
        } else {
            c.set_clip(0, MID - 145, 480, 290);
            for i in 0..2 {
                let x = 132 + i as i32 * 184;
                let y = self.wheel_y[i];
                for n in (y / STEP - 2).max(0)..=(y / STEP + 3).min(Self::wheel_max(i) / STEP) {
                    let dy = n * STEP - y;
                    let a = (255 - dy.abs() * 3 / 2).clamp(0, 255);
                    f.draw_center(
                        c,
                        x - 58,
                        x + 58,
                        MID + dy + 14,
                        &format!("{n:02}"),
                        40.,
                        if dy.abs() < 35 { t.text } else { t.text2 },
                        a as u32,
                    );
                }
                f.draw(c, x + 55, MID + 9, ["时", "分"][i], 24., t.text, 255)
            }
            c.clear_clip()
        }
        if !active {
            c.rrect(30, 550, 420, 64, 17, if t.dark { t.surf } else { t.surf3 });
            f.draw_center(
                c,
                30,
                450,
                591,
                if mode {
                    "本曲结束时关机"
                } else {
                    "本曲结束时停止"
                },
                23.,
                t.text,
                255,
            );
        }
        c.rrect(30, 624, 420, 62, 17, t.text);
        f.draw_center(
            c,
            30,
            450,
            664,
            if active {
                "取消定时"
            } else {
                "开始计时"
            },
            24.,
            t.bg,
            255,
        );
    }
    fn draw_date(&self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let t = h.th;
        let z = zone(h);
        f.draw_center(c, 0, 480, 194, &h.clock_label(), 70., t.text, 255);
        let label = format!("{} · {}", h.device.date_line, zones::CITIES[z as usize]);
        f.draw_center(
            c,
            0,
            480,
            238,
            &label,
            if label.chars().count() > 20 { 19. } else { 22. },
            t.text2,
            255,
        );
        c.rrect(18, 266, 444, 322, 26, t.surf);
        for (i, label) in ["12 小时制", "时区", "设置日期", "设置时间"]
            .iter()
            .enumerate()
        {
            let y = [305, 388, 471, 549][i];
            if i > 0 {
                c.rect(
                    38,
                    [0, 344, 432, 510][i],
                    424,
                    1,
                    blend_pixel(t.surf, t.rim, 36),
                )
            }
            f.draw(c, 41, y + 9, label, 24., t.text, 255);
            if i == 0 {
                let mut sw = t;
                sw.accent = rgb(48, 192, 91);
                draw_switch(
                    c,
                    sw,
                    Rect {
                        x: 364,
                        y: y - 22,
                        w: 76,
                        h: 44,
                    },
                    h.prefs.get("clock24") == 0,
                )
            } else {
                symbol(c, "right", 431, y, t.text3);
                if i == 1 {
                    f.draw_right(c, 403, y - 3, zones::CITIES[z as usize], 22., t.text, 255);
                    f.draw_right(
                        c,
                        403,
                        y + 23,
                        &gmt(zones::offset(z, h.wall())),
                        19.,
                        t.text2,
                        255,
                    )
                } else {
                    let [year, m, d, hh, mm, _] = time::parts(z, h.wall());
                    let val = if i == 2 {
                        format!("{year}/{m:02}/{d:02}")
                    } else {
                        format!("{hh:02}:{mm:02}")
                    };
                    f.draw_right(c, 403, y + 8, &val, 22., t.text2, 255);
                }
            }
        }
        // 系统时钟已支持直接修改，旧的“恢复系统时间”按钮已无意义，只保留网络校时。
        c.rrect(21, 604, 438, 68, 20, t.surf);
        f.draw_center(c, 21, 459, 647, "网络校时", 22., t.text, 255);
    }
    fn draw_zones(&self, h: &Shell, c: &mut Canvas, f: &mut Text) {
        let t = h.th;
        c.set_clip(0, 120, 480, 566);
        for (j, &(z, diff)) in self.cities.iter().enumerate() {
            let top = 120 + j as i32 * CITY - self.scroll;
            if top + CITY <= 120 || top >= 686 {
                continue;
            }
            let y = top + CITY / 2;
            let selected = z as i32 == zone(h);
            if selected {
                symbol(c, "tick", 40, y, h.accent())
            }
            f.draw(
                c,
                73,
                y + 8,
                zones::CITIES[z],
                24.,
                if selected { h.accent() } else { t.text },
                255,
            );
            f.draw_right(c, 445, y + 8, &gmt(diff), 21., t.text2, 255);
            c.rect(73, top + CITY - 1, 374, 1, blend_pixel(t.bg, t.rim, 34));
        }
        c.clear_clip();
        c.rrect(
            471,
            120 + self.scroll.clamp(0, MAX) * 480 / MAX,
            4,
            86,
            2,
            t.text3,
        );
    }
    fn draw_edit(&self, h: &Shell, c: &mut Canvas, f: &mut Text, base: usize) {
        let t = h.th;
        let [yr, m, d, hh, mm, ss] = self.fields;
        if base == 0 {
            c.rrect(151, 126, 178, 174, 26, t.surf);
            c.rrect(151, 126, 178, 51, 23, rgb(226, 75, 56));
            c.rect(151, 151, 178, 26, rgb(226, 75, 56));
            f.draw_center(c, 0, 480, 160, &format!("{yr} 年 {m} 月"), 21., crate::canvas::WHITE, 255);
            f.draw_center(c, 0, 480, 266, &d.to_string(), 78., t.text, 255);
        } else {
            face(c, 213, 85, [hh, mm, ss], t.surf3)
        }
        for i in base..base + 3 {
            let x = 21 + (i - base) as i32 * 149;
            let on = i == self.focus;
            c.rrect(x, 325, 139, 108, 22, if on { t.text } else { t.surf });
            f.draw_center(
                c,
                x,
                x + 139,
                378,
                &format!("{:02}", self.fields[i]),
                38.,
                if on { t.bg } else { t.text },
                255,
            );
            f.draw_center(
                c,
                x,
                x + 139,
                412,
                ["年", "月", "日", "时", "分", "秒"][i],
                21.,
                if on { t.bg } else { t.text2 },
                255,
            );
        }
        for (x, s) in [(21, "−  1"), (246, "＋  1")] {
            c.rrect(x, 452, 213, 70, 19, t.surf);
            f.draw_center(c, x, x + 213, 497, s, 27., t.text, 255);
        }
        f.draw_center(
            c,
            0,
            480,
            568,
            "侧键切换字段，音量键调整数值",
            21.,
            t.text2,
            255,
        );
        c.rrect(21, 610, 438, 72, 21, t.text);
        f.draw_center(c, 0, 480, 655, "确定", 25., t.bg, 255);
    }
}
impl App for ClockApp {
    fn id(&self) -> Route {
        Route::Clock
    }
    fn refresh_launch_frame(&self, h: &mut Shell, id: u8) -> bool {
        // A direct sleep shortcut can have depth zero too. Never take its
        // image (or one with a linked back button) for the clock icon.
        if id != 3 || self.page != Page::Face || self.settings || self.direct
            || self.fade.is_some() || h.linked(Route::Clock) || h.prefs.sleeping()
        {
            return false;
        }
        let wall = h.wall();
        let key = FaceStamp::new(h, wall);
        if self.face_stamp != Some(key) {
            return false;
        }
        let frame = if let Some((_, frame)) = h.last_frames.iter_mut().find(|(r, _)| *r == Route::Clock) {
            // A clean launch window may still contain an older capture.
            if h.snap_route == Some(Route::Clock) {
                h.snap_route = None;
            }
            frame.raw_mut()
        } else if h.snap_route == Some(Route::Clock) {
            h.snap.as_mut()
        } else {
            h.snap_cache.iter_mut().find(|(r, _)| *r == Route::Clock).map(|(_, buf)| buf)
        };
        let Some(frame) = frame.filter(|buf| buf.len() == (W * H) as usize) else {
            return false;
        };
        if !key.digital {
            let mut c = Canvas::new(frame, W as usize, W, H);
            c.rect(93, 132, 295, 295, h.th.bg);
            let [_, _, _, hours, minutes, seconds] = time::parts(key.zone, wall);
            face(&mut c, 279, 141, [hours, minutes, seconds], h.th.surf3);
        }
        true
    }
    fn shortcut(&mut self, h: &mut Shell, id: u8, _: u64) {
        self.settings = id >= 100;
        self.direct = matches!(id, 25 | 34 | 125 | 134);
        self.open(
            h,
            match id {
                25 | 125 => Page::Date,
                34 | 134 | 35 => Page::Sleep,
                _ => Page::Face,
            },
        )
    }
    fn depth(&self) -> usize {
        let depth: usize = match self.page {
            Page::Face => 0,
            Page::Sleep | Page::Date => 1,
            _ => 2,
        };
        depth.saturating_sub((self.direct && !self.settings) as usize)
    }
    fn draw_parent(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, now: u64) {
        // Reconstruct the current parent once per gesture. Saving an editor
        // may have changed both the time and the theme since entry.
        if self.settings && self.depth() == 1 && h.resident(Route::Settings) {
            h.with_app(Route::Settings, |a, h| a.draw(h, c, f, now));
        } else {
            let mut parent = ClockApp::new();
            if matches!(self.page, Page::Zones | Page::Edit(_)) {
                parent.page = Page::Date;
            }
            parent.draw(h, c, f, now);
        }
    }
    fn back_begin(&mut self, h: &mut Shell, _: i32) -> bool {
        self.depth() > 0 || h.linked(Route::Clock)
    }
    fn back(&mut self, h: &mut Shell) -> bool {
        match self.page {
            Page::Face => return false,
            Page::Edit(_) | Page::Zones => self.open(h, Page::Date),
            _ if self.settings && h.resident(Route::Settings) => {
                self.touch_cancel();
                h.route = Route::Settings;
                h.parent_frame = None;
            }
            _ if h.linked(Route::Clock) => h.return_player(),
            _ if self.direct => return false,
            _ => self.open(h, Page::Face),
        }
        true
    }
    fn time_key(&mut self, h: &mut Shell, key: u16) -> bool {
        let Page::Edit(base) = self.page else {
            return false;
        };
        match key {
            163 | 165 => {
                self.focus = base + (self.focus - base + if key == 163 { 1 } else { 2 }) % 3
            }
            114 | 115 => time::step(
                &mut self.fields,
                self.focus,
                if key == 115 { 1 } else { -1 },
            ),
            164 => self.save_time(h),
            _ => return false,
        }
        true
    }
    fn touch_down(&mut self, h: &mut Shell, x: i32, y: i32, _: u64) -> bool {
        self.start = Some((x, y));
        if self.page == Page::Zones && y >= 120 {
            self.roll.start(self.scroll, y)
        }
        if self.page == Page::Sleep && !h.prefs.sleeping() && (232..540).contains(&y) {
            let i = (x >= 240) as usize;
            self.wheel = Some(i);
            self.snap[i] = None;
            self.roll.start(self.wheel_y[i], y);
        }
        true
    }
    fn touch_move(&mut self, _: &mut Shell, _: i32, y: i32, _: u64) {
        if let Some(i) = self.wheel {
            self.roll.mv(&mut self.wheel_y[i], y, Self::wheel_max(i));
        } else if self.page == Page::Zones && self.start.is_some_and(|(_, sy)| sy >= 120) {
            self.roll.mv(&mut self.scroll, y, MAX);
        }
    }
    fn touch_up(&mut self, h: &mut Shell, x: i32, y: i32, now: u64) {
        self.touch_move(h, x, y, now);
        let Some((sx, sy)) = self.start.take() else {
            return;
        };
        if let Some(i) = self.wheel.take() {
            let v = h.gvy.clamp(-34, 34);
            let drag = (sy - y).abs() > 8 || self.wheel_y[i] % STEP != 0;
            let target = self.wheel_y[i]
                + if drag {
                    -v.signum() * fling_dist(v.abs()).min(STEP * 8)
                } else {
                    sy - MID
                };
            self.roll.cancel();
            self.align(i, target, now);
            return;
        }
        if self.page == Page::Zones && sy >= 120 && self.roll.up(&mut self.scroll, h.gvy, MAX, now)
        {
            return;
        }
        if (sx - x).abs() < 16 && (sy - y).abs() < 16 {
            self.tap(h, sx, sy, now)
        }
    }
    fn touch_cancel(&mut self) {
        self.start = None;
        self.roll.cancel();
        self.scroll = self.scroll.clamp(0, MAX);
        if let Some(i) = self.wheel.take() {
            self.wheel_y[i] =
                (self.wheel_y[i].clamp(0, Self::wheel_max(i)) + STEP / 2) / STEP * STEP
        }
    }
    fn tick(&mut self, _: &mut Shell, now: u64) {
        self.roll.tick(&mut self.scroll, now);
        for i in 0..2 {
            if let Some(a) = self.snap[i] {
                self.wheel_y[i] = a.value(now);
                if a.done(now) {
                    self.snap[i] = None
                }
            }
        }
        if self.fade.is_some_and(|t| now >= t + 180) {
            self.fade = None
        }
    }
    fn animating(&self, now: u64) -> bool {
        self.fade.is_some()
            || self.roll.animating()
            || self.snap.iter().any(Option::is_some)
            || self.wake_after_ms(now) == Some(0)
    }
    fn wake_after_ms(&self, now: u64) -> Option<u64> {
        self.wake.map(|t| t.saturating_sub(now))
    }
    fn draw(&mut self, h: &mut Shell, c: &mut Canvas, f: &mut Text, now: u64) {
        let t = h.th;
        let hits = f.pending_hits();
        let title = match self.page {
            Page::Face => "时钟",
            Page::Date => "日期与时间",
            Page::Sleep => "睡眠定时",
            Page::Zones => "时区",
            Page::Edit(0) => "设置日期",
            Page::Edit(_) => "设置时间",
        };
        c.fill(t.bg);
        if self.depth() > 0 || h.linked(Route::Clock) { symbol(c, "back", 36, 80, t.text); }
        let x = (480 - f.width(title, 30.)) / 2;
        bold(f, c, x, 91, title, 30., t.text);
        self.wake = None;
        if self.page == Page::Face && h.prefs.get("clockFace") == 0 {
            let sub = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_millis();
            self.wake = Some(now + 1000 - sub as u64);
        }
        if matches!(self.page, Page::Face | Page::Sleep) && h.prefs.sleep_until > now {
            let next = now + (h.prefs.sleep_until - now - 1) % 1000 + 1;
            self.wake = Some(self.wake.map_or(next, |w| w.min(next)));
        }
        match self.page {
            Page::Face => self.draw_face(h, c, f, now),
            Page::Sleep => self.draw_sleep(h, c, f, now),
            Page::Date => self.draw_date(h, c, f),
            Page::Zones => self.draw_zones(h, c, f),
            Page::Edit(i) => self.draw_edit(h, c, f, i),
        }
        self.face_stamp = (self.page == Page::Face && !self.direct && !self.settings
            && !h.linked(Route::Clock) && self.fade.is_none() && !h.prefs.sleeping()
            && h.toast.is_none() && h.hud.is_none() && hits == f.pending_hits())
            .then(|| FaceStamp::new(h, h.wall()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::preferences::Preferences;
    fn setup() -> Shell {
        let mut h = Shell::new();
        h.lock = 0;
        h.preview_route(Route::Clock);
        h
    }
    fn tap(h: &mut Shell, x: i32, y: i32, t: u64) {
        h.down(x, y, t);
        h.up(x, y, t + 30);
    }
    #[test]
    fn clock_icon_reuses_warm_and_captured_faces_without_prefetch() {
        for captured in [false, true] {
            let mut h = setup();
            h.preview_route(Route::Home);
            let mut clock = ClockApp::new();
            clock.face_stamp = Some(FaceStamp::new(&h, h.wall()));
            let slot = h.slot(Route::Clock).unwrap();
            h.apps[slot] = Some(Box::new(clock));
            let image = vec![1; (W * H) as usize];
            let original = image.as_ptr();
            if captured {
                h.last_frames.push((Route::Clock, image.into()));
            } else {
                h.snap_cache.push((Route::Clock, image));
            }
            tap(&mut h, 125, 555, 100);
            assert_eq!(h.surface.unwrap().route, Route::Clock);
            assert!(h.prefetch.is_none());
            let frame = h.last_frame_for(Route::Clock).or(h.snap.as_ref()).unwrap();
            assert_eq!(frame.as_ptr(), original);
            assert_eq!(frame[480 * 279 + 240], rgb(248, 78, 30));
            assert_eq!(frame[480 * 500 + 240], 1);
        }
    }
    #[test]
    fn clock_launch_rejects_stale_and_linked_faces_and_direct_sleep() {
        let mut h = setup();
        let mut a = ClockApp::new();
        a.face_stamp = Some(FaceStamp::new(&h, h.wall()));
        h.last_frames.push((Route::Clock, vec![1; (W * H) as usize].into()));
        assert!(!a.refresh_launch_frame(&mut h, 34));
        h.player_link = Some((Route::Clock, Route::Library));
        assert!(!a.refresh_launch_frame(&mut h, 3));
        h.player_link = None;
        h.prefs.set("zone4", 1);
        assert!(!a.refresh_launch_frame(&mut h, 3));
        a.shortcut(&mut h, 34, 0);
        assert_eq!(a.depth(), 0);
        let slot = h.slot(Route::Clock).unwrap();
        h.apps[slot] = Some(Box::new(a));
        h.preview_route(Route::Home);
        tap(&mut h, 125, 555, 100);
        assert!(h.last_frame_for(Route::Clock).is_none());
        assert_eq!(h.prefetch, Some(Route::Clock));
    }
    #[test]
    fn face_and_hour_mode_survive_relaunch() {
        let mut h = setup();
        tap(&mut h, 231, 252, 50);
        tap(&mut h, 432, 77, 320);
        let saved = Preferences::decode(&h.prefs.encode()).unwrap();
        assert_eq!((saved.get("clockFace"), saved.get("clock24")), (1, 0));
        h.device.time = "00:01".into();
        assert_eq!(h.clock_label(), "12:01 AM");
        h.device.time = "12:01".into();
        assert_eq!(h.clock_label(), "12:01 PM");
        tap(&mut h, 201, 630, 500);
        tap(&mut h, 160, 315, 600);
        assert_eq!(h.prefs.get("clock24"), 1);
        tap(&mut h, 30, 79, 720);
        assert!(h.route == Route::Clock);
        tap(&mut h, 230, 271, 830);
        assert_eq!(h.prefs.get("clockFace"), 0);
    }
    #[test]
    fn timer_snap_and_deadline_are_independent_of_wall_clock() {
        let mut h = setup();
        let mut a = ClockApp::new();
        a.open(&h, Page::Sleep);
        a.touch_down(&mut h, 122, MID, 0);
        a.touch_move(&mut h, 122, MID - 85, 100);
        assert_eq!(a.wheel_y[0], 85);
        a.touch_up(&mut h, 122, MID - 85, 120);
        assert_eq!(a.minutes(), 90);
        a.tick(&mut h, 700);
        assert_eq!(a.wheel_y[0], STEP);
        a.tap(&mut h, 240, 650, 800);
        assert_eq!(h.prefs.sleep_until, 5_400_800);
        h.prefs.set("clockOffset", -6000000);
        h.refresh_clock();
        let restored = Preferences::decode(&h.prefs.encode()).unwrap();
        assert_eq!(restored.get("clockOffset"), -6000000);
        assert!(!restored.sleeping());
        assert_eq!(remaining(&h, 1800), "1:29:59");
        assert!(!h.preference_tick(5_400_799));
        assert!(h.preference_tick(5_400_800));
        assert_eq!(h.prefs.sleep_effect.take(), Some(false));
        assert!(!h.preference_tick(5_400_900));
    }
    #[test]
    fn track_end_blocks_repeat_and_never_powers_off_on_usb() {
        for usb in [false, true] {
            let mut h = setup();
            h.device.plugged = usb;
            h.device.charging = false;
            h.tracks = std::sync::Arc::new(vec![crate::shell::Track::from_path("/sd/song.flac")]);
            h.preview_playback(0, 10, 60, 1);
            h.set_mode(1);
            tap(&mut h, 120, 545, 100);
            tap(&mut h, 360, 148, 200);
            tap(&mut h, 121, 576, 300);
            assert!(h.prefs.sleep_end);
            h.playback.ended = true;
            h.track_ended();
            assert!(!h.playback.playing);
            assert!(!h.prefs.sleeping());
            assert_eq!(h.prefs.sleep_effect.take(), Some(!usb));
            h.prefs.arm_sleep(100, 0, true, true);
            h.stop_playback();
            assert!(!h.prefs.sleeping());
        }
    }
    #[test]
    fn timer_guards_and_cancellation() {
        let mut h = setup();
        let mut a = ClockApp::new();
        a.open(&h, Page::Sleep);
        a.wheel_y = [0, 0];
        a.tap(&mut h, 100, 650, 10);
        assert!(!h.prefs.sleeping());
        a.tap(&mut h, 100, 564, 20);
        assert!(!h.prefs.sleeping());
        a.wheel_y = [12 * STEP, 59 * STEP];
        a.tap(&mut h, 100, 650, 30);
        assert_eq!(remaining(&h, 30), "12:59:00");
        a.tap(&mut h, 100, 650, 40);
        assert!(!h.prefs.sleeping());
        h.prefs.arm_sleep(30, 0, true, true);
        h.prefs.arm_sleep(90, 30, false, false);
        assert!(!h.prefs.sleep_end && !h.prefs.sleep_shutdown);
    }
    #[test]
    fn side_keys_edit_local_draft_only_and_back_discards() {
        let mut h = setup();
        assert!(!h.clock_key(114));
        tap(&mut h, 105, 626, 50);
        tap(&mut h, 300, 545, 100);
        assert!(h.clock_key(163));
        assert!(h.clock_key(115));
        assert!(h.clock_key(165));
        tap(&mut h, 35, 84, 200);
        assert_eq!(h.prefs.get("clockOffset"), 0);
        assert!(!h.clock_key(114));
        tap(&mut h, 200, 542, 300);
        assert!(h.clock_key(115));
        assert!(h.clock_key(164));
        // P4：确认时间改成写系统时钟并回写 RTC，不再留播放器本地偏移。
        assert_eq!(h.prefs.get("clockOffset"), 0);
        let actions = h.actions();
        assert!(actions
            .iter()
            .any(|a| matches!(a, Action::SetClock(t) if *t > 1_700_000_000)));
        // 旧的“恢复系统时间”按钮已移除，底部整条按钮都是网络校时：
        // 只排任务，不在这里改时间，也不清系统时钟。
        tap(&mut h, 202, 640, 400);
        assert!(h.actions().iter().any(|a| matches!(a, Action::NtpSync)));
        tap(&mut h, 350, 640, 500);
        assert!(h.actions().iter().any(|a| matches!(a, Action::NtpSync)));
    }
    #[test]
    fn zones_sorted_and_links_keep_their_origin() {
        let mut h = setup();
        let mut a = ClockApp::new();
        a.open(&h, Page::Zones);
        assert_eq!(a.cities.len(), 48);
        assert!(a.cities.windows(2).all(|w| w[0].1 <= w[1].1));
        assert_eq!(gmt(zones::offset(27, h.wall())), "GMT+5:45");
        assert_eq!(gmt(-12600), "GMT−3:30");
        h.preview_route(Route::Settings);
        h.clock_from_settings(25, 350);
        tap(&mut h, 302, 386, 410);
        tap(&mut h, 124, 310, 480);
        assert!(h.route == Route::Clock);
        tap(&mut h, 32, 75, 535);
        assert!(h.route == Route::Settings);
        h.preview_route(Route::NowPlaying);
        h.from_player(Route::Clock, 35, 720);
        tap(&mut h, 35, 79, 800);
        assert!(h.route == Route::NowPlaying);
    }
}
