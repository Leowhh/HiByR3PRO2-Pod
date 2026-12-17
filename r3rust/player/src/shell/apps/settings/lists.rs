use crate::shell::{Rect, Shell, H};
use crate::theme::{CONTENT_W, MARGIN};

use super::{Page, LIST_TOP, SOUND_CONTENT_H, TOP};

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
            Page::Root | Page::Menu(_) => self.menu_max(host),
            // 声音页从页头下开始排，整页一起滚。
            Page::Bt => self.list_height(host)-(H-134),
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

    pub(super) fn bt_entries(&self, host:&Shell)->Vec<Ent>{
        let mut v=vec![];
        let mut y=12;
        let mut row=|kind,h|{v.push(Ent{y,h,kind});y+=h;};
        row(RowKind::Act("蓝牙"),76);
        if host.device.bt_up{
            for known in [true,false]{
                let mut count=0;
                for (i,d) in host.device.bt_devices.iter().enumerate(){
                    if d.paired!=known{continue}
                    if count==0 {row(RowKind::Label(if known{"我的设备"}else{"附近设备"}),60);}
                    row(RowKind::Dev(i),if d.connected{91}else{76});
                    if d.connected && host.device.bt_native.is_some(){row(RowKind::Act("耳机音量"),74);}
                    count+=1;
                }
                if !known && count==0 {
                    row(RowKind::Label("附近设备"),60);
                    row(RowKind::Hint(if host.device.bt_scanning{"正在搜索蓝牙音频设备…"}else{"请将耳机置于配对模式"}),65);
                }
            }
        }
        row(RowKind::Label(""),26);
        row(RowKind::Act("自动重连"),76);
        row(RowKind::Hint(if host.device.bt_up {"长按已配对的设备可忘记连接。"}else{"开启蓝牙后，可连接无线耳机。"}),58);
        v
    }

    pub(super) fn list_hit(&self, host: &Shell, x: i32, y: i32) -> Option<RowKind> {
        let top=if self.page==Page::Bt{107}else{LIST_TOP};
        if y<top{return None;}
        for e in self.entries(host) {
            let r = Rect {
                x: MARGIN,
                y: top + e.y - self.scroll,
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
