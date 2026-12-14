//! CUE 分轨解析：把一个整轨音频拆成多条虚拟曲目。
//!
//! 只取 INDEX 01 作为曲目起点（INDEX 00 是预间隙，属于上一轨的尾部），
//! 终点由下一条的起点决定，最后一轨到文件尾。

use std::path::{Path, PathBuf};

/// 一条 CUE 曲目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CueTrack {
    pub title: String,
    pub artist: String,
    pub start_ms: u32,
    /// 0 表示到文件结尾。
    pub end_ms: u32,
}

/// 一个 CUE 文件解析结果。
#[derive(Clone, Debug)]
pub struct CueSheet {
    /// CUE 里声明的音频文件名（可能和实际文件不一致）。
    pub file: String,
    pub album_artist: String,
    pub tracks: Vec<CueTrack>,
}

impl CueSheet {
    /// 实际音频路径：优先 CUE 声明的文件名，找不到再退回同名文件。
    pub fn resolve_audio(&self, cue_path: &Path) -> Option<PathBuf> {
        let dir = cue_path.parent().unwrap_or(Path::new("."));
        if !self.file.is_empty() {
            let p = dir.join(&self.file);
            if p.is_file() {
                return Some(p);
            }
            // 大小写不一致的情况：同目录内按文件名忽略大小写再找一次。
            let want = self.file.to_lowercase();
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    if e.file_name().to_string_lossy().to_lowercase() == want {
                        return Some(e.path());
                    }
                }
            }
        }
        // 退回：与 CUE 同名的音频。
        let stem = cue_path.file_stem()?.to_string_lossy().to_lowercase();
        let rd = std::fs::read_dir(dir).ok()?;
        for e in rd.flatten() {
            let p = e.path();
            let ext = p
                .extension()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !matches!(ext.as_str(), "flac" | "wav" | "mp3") {
                continue;
            }
            if p.file_stem().map(|s| s.to_string_lossy().to_lowercase()) == Some(stem.clone()) {
                return Some(p);
            }
        }
        None
    }
}

/// 读取 CUE 文本：支持 UTF-8（含 BOM）与 UTF-16（带 BOM），其余按单字节直通。
fn read_text(path: &Path) -> Option<String> {
    let raw = std::fs::read(path).ok()?;
    if raw.len() >= 2 {
        if raw[0] == 0xFF && raw[1] == 0xFE {
            let units: Vec<u16> = raw[2..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
        if raw[0] == 0xFE && raw[1] == 0xFF {
            let units: Vec<u16> = raw[2..]
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    let body = if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &raw[3..]
    } else {
        &raw[..]
    };
    match std::str::from_utf8(body) {
        Ok(s) => Some(s.to_string()),
        // 非 UTF-8：按 GBK 解码（覆盖 GBK/GB2312，绝大多数中文 CUE 都是这种）。
        Err(_) => Some(decode_gbk(body)),
    }
}

/// GBK 双字节解码；无法识别的字节转成替换符，不中断解析。
fn decode_gbk(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c < 0x80 {
            out.push(c as char);
            i += 1;
            continue;
        }
        if i + 1 >= b.len() {
            out.push('\u{FFFD}');
            break;
        }
        let lead = c as usize;
        let trail = b[i + 1] as usize;
        let valid = (0x81..=0xFE).contains(&lead)
            && ((0x40..=0x7E).contains(&trail) || (0x80..=0xFE).contains(&trail));
        if !valid {
            out.push('\u{FFFD}');
            i += 1;
            continue;
        }
        let ti = if trail < 0x7F { trail - 0x40 } else { trail - 0x41 };
        let u = crate::gbk::GBK_TABLE[(lead - 0x81) * 190 + ti];
        match char::from_u32(u as u32) {
            Some(ch) if u != 0 => out.push(ch),
            _ => out.push('\u{FFFD}'),
        }
        i += 2;
    }
    out
}

/// 去掉引号与首尾空白。
fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix('"').unwrap_or(s);
    let s = s.strip_suffix('"').unwrap_or(s);
    s.trim().to_string()
}

/// `mm:ss:ff` 转毫秒；格式不对返回 None。
fn parse_time(s: &str) -> Option<u32> {
    let mut it = s.trim().split(':');
    let mm: u32 = it.next()?.trim().parse().ok()?;
    let ss: u32 = it.next()?.trim().parse().ok()?;
    let ff: u32 = it.next()?.trim().parse().ok()?;
    // CUE 时间可以被异常样本写成任意大的整数；release 下回绕会把曲目
    // 起点指向错误位置，debug/test 下则直接 panic。所有乘法都做溢出检查。
    let sec = mm.checked_mul(60)?.checked_add(ss)?;
    let ms = sec.checked_mul(1000)?;
    let frame_ms = ff.checked_mul(1000)? / 75;
    ms.checked_add(frame_ms)
}

/// 解析一个 CUE 文件。
pub fn parse(path: &Path) -> Option<CueSheet> {
    let text = read_text(path)?;
    let mut file = String::new();
    let mut album_artist = String::new();
    let mut tracks: Vec<CueTrack> = Vec::new();
    let mut cur: Option<CueTrack> = None;
    let mut in_track = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("REM") {
            continue;
        }
        let (kw, rest) = match line.split_once(char::is_whitespace) {
            Some((k, r)) => (k.to_ascii_uppercase(), r),
            None => continue,
        };
        match kw.as_str() {
            "FILE" => {
                // FILE "name.flac" WAVE
                file = unquote(rest.rsplit_once(char::is_whitespace).map(|(a, _)| a).unwrap_or(rest));
            }
            "TRACK" => {
                if let Some(t) = cur.take() {
                    tracks.push(t);
                }
                cur = Some(CueTrack {
                    title: String::new(),
                    artist: String::new(),
                    start_ms: 0,
                    end_ms: 0,
                });
                in_track = true;
            }
            "INDEX" => {
                if !in_track {
                    continue;
                }
                let (no, time) = match rest.split_once(char::is_whitespace) {
                    Some((a, b)) => (a.trim(), b.trim()),
                    None => continue,
                };
                // 只用 INDEX 01 作为起点。
                if no != "01" {
                    continue;
                }
                if let (Some(t), Some(ms)) = (cur.as_mut(), parse_time(time)) {
                    t.start_ms = ms;
                }
            }
            "TITLE" => {
                let v = unquote(rest);
                if let Some(t) = cur.as_mut() {
                    if in_track {
                        t.title = v;
                    }
                }
            }
            "PERFORMER" => {
                let v = unquote(rest);
                if let Some(t) = cur.as_mut() {
                    if in_track {
                        if t.artist.is_empty() {
                            t.artist = v;
                        }
                    } else if album_artist.is_empty() {
                        album_artist = v;
                    }
                } else if album_artist.is_empty() {
                    album_artist = v;
                }
            }
            _ => {}
        }
    }
    if let Some(t) = cur.take() {
        tracks.push(t);
    }
    if tracks.is_empty() {
        return None;
    }
    // 终点 = 下一条起点；最后一轨留 0 表示到文件尾。
    for i in 0..tracks.len() {
        tracks[i].end_ms = tracks.get(i + 1).map(|t| t.start_ms).unwrap_or(0);
        if tracks[i].artist.is_empty() {
            tracks[i].artist = album_artist.clone();
        }
    }
    Some(CueSheet {
        file,
        album_artist,
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 每个用例写一个独立临时文件，避免并行测试互相覆盖。
    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("r3cue-{}-{}", std::process::id(), name))
    }

    fn parse_bytes(name: &str, bytes: &[u8]) -> Option<CueSheet> {
        let p = tmp(name);
        fs::write(&p, bytes).expect("write cue sample");
        let r = parse(&p);
        let _ = fs::remove_file(&p);
        r
    }

    fn utf16le(s: &str) -> Vec<u8> {
        let mut v = vec![0xFF, 0xFE];
        for u in s.encode_utf16() {
            v.extend_from_slice(&u.to_le_bytes());
        }
        v
    }

    fn utf16be(s: &str) -> Vec<u8> {
        let mut v = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            v.extend_from_slice(&u.to_be_bytes());
        }
        v
    }

    const BASIC: &str = "PERFORMER \"Album Artist\"\nFILE \"disc.flac\" WAVE\n  TRACK 01 AUDIO\n    TITLE \"First\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    TITLE \"Second\"\n    INDEX 01 03:20:37\n";

    #[test]
    fn time_parsing() {
        assert_eq!(parse_time("00:00:00"), Some(0));
        assert_eq!(parse_time("03:20:37"), Some(200_493));
        assert_eq!(parse_time("bad"), None);
    }

    /// 极端 INDEX 不能让解析溢出：u32 上限约 71 分钟，越界时间应视为非法。
    #[test]
    fn time_parsing_rejects_overflow() {
        assert_eq!(parse_time("99999:00:00"), None);
        assert_eq!(parse_time("4294967295:59:74"), None);
    }

    #[test]
    fn utf8_plain() {
        let sh = parse_bytes("plain.cue", BASIC.as_bytes()).expect("parse");
        assert_eq!(sh.file, "disc.flac");
        assert_eq!(sh.album_artist, "Album Artist");
        assert_eq!(sh.tracks.len(), 2);
        assert_eq!(sh.tracks[0].title, "First");
        assert_eq!(sh.tracks[0].start_ms, 0);
        assert_eq!(sh.tracks[0].end_ms, 200_493);
        assert_eq!(sh.tracks[1].start_ms, 200_493);
        assert_eq!(sh.tracks[1].end_ms, 0, "最后一轨到文件尾");
    }

    #[test]
    fn utf8_bom() {
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice(BASIC.as_bytes());
        let sh = parse_bytes("bom.cue", &b).expect("parse bom");
        assert_eq!(sh.tracks.len(), 2);
        assert_eq!(sh.file, "disc.flac");
    }

    #[test]
    fn utf16le_bom() {
        let sh = parse_bytes("le.cue", &utf16le(BASIC)).expect("parse utf16le");
        assert_eq!(sh.tracks.len(), 2);
        assert_eq!(sh.tracks[1].title, "Second");
    }

    #[test]
    fn utf16be_bom() {
        let sh = parse_bytes("be.cue", &utf16be(BASIC)).expect("parse utf16be");
        assert_eq!(sh.tracks.len(), 2);
        assert_eq!(sh.album_artist, "Album Artist");
    }

    /// GBK：中文 CUE 的常见编码，"第一首" 的 GBK 字节。
    #[test]
    fn gbk_text() {
        let mut b = Vec::new();
        b.extend_from_slice(b"FILE \"cd.flac\" WAVE\nTRACK 01 AUDIO\nTITLE \"");
        b.extend_from_slice(&[0xB5, 0xDA, 0xD2, 0xBB, 0xCA, 0xD7]); // 第一首
        b.extend_from_slice(b"\"\nINDEX 01 00:00:00\n");
        let sh = parse_bytes("gbk.cue", &b).expect("parse gbk");
        assert_eq!(sh.tracks[0].title, "第一首");
    }

    #[test]
    fn crlf_and_case() {
        let s = BASIC.replace('\n', "\r\n").replace("TRACK", "track");
        let sh = parse_bytes("crlf.cue", s.as_bytes()).expect("parse crlf");
        assert_eq!(sh.tracks.len(), 2);
    }

    #[test]
    fn missing_file_and_index() {
        let s = "TRACK 01 AUDIO\n  TITLE \"No index\"\nTRACK 02 AUDIO\n  INDEX 01 00:01:00\n";
        let sh = parse_bytes("noindex.cue", s.as_bytes()).expect("parse");
        assert_eq!(sh.file, "", "无 FILE 时留空，由 resolve_audio 回退同名文件");
        assert_eq!(sh.tracks.len(), 2);
        assert_eq!(sh.tracks[0].start_ms, 0, "缺 INDEX 取 0 而不是丢弃");
        assert_eq!(sh.tracks[1].start_ms, 1_000);
    }

    #[test]
    fn no_track_returns_none() {
        assert!(parse_bytes("notrack.cue", b"TITLE \"album\"\n").is_none());
    }

    #[test]
    fn illegal_time_falls_back_to_zero() {
        let s = "TRACK 01 AUDIO\n INDEX 01 aa:bb:cc\nTRACK 02 AUDIO\n INDEX 01 00:00:75\n";
        let sh = parse_bytes("badtime.cue", s.as_bytes()).expect("parse");
        assert_eq!(sh.tracks[0].start_ms, 0);
        assert_eq!(sh.tracks[1].start_ms, 1_000, "75 帧 = 1 秒");
    }

    /// 多 FILE 的 CUE 目前只保留最后一个文件名，曲目仍然全部收集（已知限制）。
    #[test]
    fn multi_file_keeps_tracks() {
        let s = "FILE \"a.flac\" WAVE\n TRACK 01 AUDIO\n  INDEX 01 00:00:00\nFILE \"b.flac\" WAVE\n TRACK 02 AUDIO\n  INDEX 01 00:00:00\n";
        let sh = parse_bytes("multifile.cue", s.as_bytes()).expect("parse");
        assert_eq!(sh.tracks.len(), 2);
        assert_eq!(sh.file, "b.flac");
    }

    #[test]
    fn end_keyword_and_comments() {
        let s = "REM comment\nFILE \"x.wav\" WAVE\n TRACK 01 AUDIO\n  TITLE \"T\"\n  INDEX 01 00:00:00\nEND\n";
        let sh = parse_bytes("end.cue", s.as_bytes()).expect("parse");
        assert_eq!(sh.tracks.len(), 1);
    }

    #[test]
    fn very_long_line() {
        let long = "T".repeat(200_000);
        let s = format!("FILE \"x.flac\" WAVE\nTRACK 01 AUDIO\nTITLE \"{}\"\nINDEX 01 00:00:00\n", long);
        let sh = parse_bytes("long.cue", s.as_bytes()).expect("parse");
        assert_eq!(sh.tracks[0].title.len(), 200_000);
    }

    #[test]
    fn no_final_newline() {
        let s = "FILE \"y.flac\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00";
        let sh = parse_bytes("nonl.cue", s.as_bytes()).expect("parse");
        assert_eq!(sh.tracks.len(), 1);
    }
}
