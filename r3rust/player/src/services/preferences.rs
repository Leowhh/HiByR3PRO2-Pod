//! Boot preferences, layout and equalizer persistence.

use crate::eq;

/// The UI mode lives in a tiny config file so it survives reboots.
pub(crate) fn load_dark() -> bool {
    match std::fs::read_to_string("/usr/data/r3dev/ui.conf") {
        Ok(s) => !s.contains("dark=0"),
        Err(_) => true,
    }
}

pub(crate) const DARK_PATH:&str="/usr/data/r3dev/ui.conf";
pub(crate) const BACKUP:&str="/usr/data/r3dev/backup-v1.txt";
pub(crate) const PREFS:&str="/usr/data/r3dev/preferences-v1.txt";
pub(crate) const LYRIC_OFFSETS:&str="/usr/data/r3dev/lyric-offsets-v1.txt";
pub(crate) const LISTS:&str="/usr/data/r3dev/playlists-v1.txt";
pub(crate) const LIKES_PATH:&str="/usr/data/r3dev/favorites.tsv";

pub(crate) const EQ_PATH: &str = "/usr/data/r3dev/eq.conf";

pub(crate) fn load_eq() -> (bool, [i8; eq::BANDS], usize) {
    let mut on = false;
    let mut gains = [0i8; eq::BANDS];
    let mut preamp = 0usize;
    if let Ok(s) = std::fs::read_to_string(EQ_PATH) {
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("on=") {
                on = v.trim() == "1";
            } else if let Some(v) = line.strip_prefix("pre=") {
                preamp = v.trim().parse().unwrap_or(0);
                if preamp >= eq::PREAMP_MODES.len() {
                    preamp = 0;
                }
            } else if let Some(v) = line.strip_prefix("g=") {
                for (i, tok) in v.trim().split(',').enumerate() {
                    if i < eq::BANDS {
                        gains[i] = eq::clamp_db(tok.trim().parse().unwrap_or(0));
                    }
                }
            }
        }
    }
    (on, gains, preamp)
}

pub(crate) fn eq_text(on: bool, gains: &[i8; eq::BANDS], preamp: usize) -> String {
    let mut s = if on { "on=1\n".to_string() } else { "on=0\n".to_string() };
    s.push_str(&format!("pre={}\n", preamp));
    s.push_str("g=");
    for (i, v) in gains.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&v.to_string());
    }
    s.push('\n');
    s
}

/// 桌面布局（小组件在上/在下、四个格子的顺序）也放在小配置里，重启后保留。
const HOME_CONF: &str = "/usr/data/r3dev/home.conf";

pub(crate) fn load_home_layout() -> Option<(bool, [usize; 4])> {
    let s = std::fs::read_to_string(HOME_CONF).ok()?;
    let mut bottom = false;
    let mut order: Option<[usize; 4]> = None;
    for line in s.lines() {
        if let Some(v) = line.strip_prefix("widget=") {
            bottom = v.trim() == "bottom";
        } else if let Some(v) = line.strip_prefix("order=") {
            let mut o = [0usize; 4];
            let mut seen = [false; 4];
            let mut ok = true;
            for (i, p) in v.split(',').take(4).enumerate() {
                match p.trim().parse::<usize>() {
                    Ok(n) if n < 4 && !seen[n] => {
                        o[i] = n;
                        seen[n] = true;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            // 必须是 0..4 的一个排列，否则整份配置当没写过。
            if ok && seen.iter().all(|v| *v) {
                order = Some(o);
            }
        }
    }
    order.map(|o| (bottom, o))
}

pub(crate) const GRID_CONF:&str = "/usr/data/r3dev/home-v2.conf";
