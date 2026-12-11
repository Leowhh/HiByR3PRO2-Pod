use crate::shell::{Rect, Shell, H};
use crate::theme::{CONTENT_W, MARGIN};

use super::{Page, LIST_TOP, ROOT, ROW_H, SOUND_CONTENT_H, TOP};

use super::SettingsApp;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum RowKind {
    Label(&'static str),
    Ap(usize),
    Dev(usize),
    Hint(&'static str),
    Act(&'static str),
}

#[derive(Clone, Copy)]
pub(super) struct Ent {
    pub(super) y: i32,
    pub(super) h: i32,
    pub(super) kind: RowKind,
}

impl SettingsApp {
    // ---- 布局与数据 ------------------------------------------------------

    fn root_height(&self) -> i32 {
        let mut y = 164;
        for sec in ROOT {
            let n = sec.rows.len() as i32;
            y = y + 14 + n * ROW_H + 42;
        }
        (y - 42 + 24) - (H - TOP)
    }

    pub(super) fn entries(&self, host: &Shell) -> Vec<Ent> {
        match self.page {
            Page::Wifi => self.wifi_entries(host),
            Page::Bt => self.bt_entries(host),
            _ => Vec::new(),
        }
    }

    fn list_height(&self, host: &Shell) -> i32 {
        self.entries(host).last().map(|e| e.y + e.h).unwrap_or(0)
    }

    pub(super) fn max_scroll(&self, host: &Shell) -> i32 {
        let list = match self.page {
            Page::Root => self.root_height(),
            // 声音页从页头下开始排，整页一起滚。
            Page::Sound => SOUND_CONTENT_H - (H - TOP),
            _ => self.list_height(host) - (H - LIST_TOP),
        };
        list.max(0)
    }

    fn wifi_entries(&self, host: &Shell) -> Vec<Ent> {
        let mut v = Vec::new();
        let aps = &host.device.wifi_aps;
        let mut y = 0;
        v.push(Ent {
            y,
            h: 40,
            kind: RowKind::Label("我的网络"),
        });
        y += 40;
        let saved: Vec<usize> = (0..aps.len()).filter(|&i| aps[i].saved).collect();
        let other: Vec<usize> = (0..aps.len()).filter(|&i| !aps[i].saved).collect();
        if saved.is_empty() {
            v.push(Ent {
                y,
                h: 44,
                kind: RowKind::Hint("暂无已保存的网络"),
            });
            y += 44;
        }
        for i in saved {
            v.push(Ent {
                y,
                h: 96,
                kind: RowKind::Ap(i),
            });
            y += 104;
        }
        y += 14;
        v.push(Ent {
            y,
            h: 40,
            kind: RowKind::Label("可用网络"),
        });
        y += 40;
        if other.is_empty() {
            v.push(Ent {
                y,
                h: 44,
                kind: RowKind::Hint(if host.device.wifi_scanning {
                    "正在扫描…"
                } else {
                    "未发现网络"
                }),
            });
            y += 44;
        }
        for i in other {
            v.push(Ent {
                y,
                h: 96,
                kind: RowKind::Ap(i),
            });
            y += 104;
        }
        y += 8;
        v.push(Ent {
            y,
            h: 84,
            kind: RowKind::Act("重新扫描"),
        });
        v
    }

    fn bt_entries(&self, host: &Shell) -> Vec<Ent> {
        let mut v = Vec::new();
        let devs = &host.device.bt_devices;
        let mut y = 0;
        let conn: Vec<usize> = (0..devs.len()).filter(|&i| devs[i].connected).collect();
        let paired: Vec<usize> = (0..devs.len())
            .filter(|&i| devs[i].paired && !devs[i].connected)
            .collect();
        let other: Vec<usize> = (0..devs.len()).filter(|&i| !devs[i].paired).collect();
        if !conn.is_empty() {
            v.push(Ent {
                y,
                h: 40,
                kind: RowKind::Label("已连接的设备"),
            });
            y += 40;
            for i in conn {
                v.push(Ent {
                    y,
                    h: 96,
                    kind: RowKind::Dev(i),
                });
                y += 104;
            }
            y += 14;
        }
        v.push(Ent {
            y,
            h: 40,
            kind: RowKind::Label("我的设备"),
        });
        y += 40;
        if paired.is_empty() {
            v.push(Ent {
                y,
                h: 44,
                kind: RowKind::Hint("暂无已配对设备"),
            });
            y += 44;
        }
        for i in paired {
            v.push(Ent {
                y,
                h: 96,
                kind: RowKind::Dev(i),
            });
            y += 104;
        }
        y += 14;
        v.push(Ent {
            y,
            h: 40,
            kind: RowKind::Label("其他设备"),
        });
        y += 40;
        if other.is_empty() {
            v.push(Ent {
                y,
                h: 44,
                kind: RowKind::Hint(if host.device.bt_scanning {
                    "正在扫描…"
                } else {
                    "未发现设备"
                }),
            });
            y += 44;
        }
        for i in other {
            v.push(Ent {
                y,
                h: 96,
                kind: RowKind::Dev(i),
            });
            y += 104;
        }
        y += 8;
        v.push(Ent {
            y,
            h: 84,
            kind: RowKind::Act("重新扫描"),
        });
        v
    }

    pub(super) fn list_hit(&self, host: &Shell, x: i32, y: i32) -> Option<RowKind> {
        for e in self.entries(host) {
            let r = Rect {
                x: MARGIN,
                y: LIST_TOP + e.y - self.scroll,
                w: CONTENT_W,
                h: e.h,
            };
            if r.contains(x, y) {
                return Some(e.kind);
            }
        }
        None
    }
}
