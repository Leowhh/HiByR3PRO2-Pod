//! Nonblocking sidecar and tag requests. A new source or revision disconnects old replies.
use super::writer::LatestWriter;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
pub const PLAIN: u32 = u32::MAX;
type Lines = Vec<(u32, String)>;
type Reply = (u64, Lines, Option<crate::metadata::Tags>);
pub(crate) type Job = (String, bool, Sender<Reply>);
fn metadata((path, lyrics, tx): Job) {
    let size = std::fs::metadata(&path).map_or(0, |m| m.len());
    let lines = if lyrics { read_lrc(&path) } else { vec![] };
    let _ = tx.send((size, lines, crate::metadata::read(&path)));
}

#[derive(Default)]
pub struct Details {
    pub(crate) reader: Option<LatestWriter<Job>>,
    pending: Option<Receiver<Reply>>,
    requested: Option<(u64, String, bool)>,
    pub(crate) lyr: Lines,
    pub(crate) info_size: u64,
    pub(crate) info_tags: Option<crate::metadata::Tags>,
}
impl Details {
    pub(crate) fn request(&mut self, revision: u64, path: &str, lyrics: bool) -> bool {
        if self
            .requested
            .as_ref()
            .is_some_and(|(rev, prev, full)| *rev == revision && prev == path && (*full || !lyrics))
        {
            return false;
        }
        self.pending = None;
        self.lyr.clear();
        self.info_size = 0;
        self.info_tags = None;
        self.requested = Some((revision, path.into(), lyrics));
        if !path.is_empty() {
            if self.reader.is_none() {
                self.reader = LatestWriter::with_kind("track-details", "metadata", metadata).ok();
            }
            if let Some(w) = &self.reader {
                let (tx, rx) = mpsc::channel();
                self.pending = Some(rx);
                w.submit((path.into(), lyrics, tx));
            } else {
                self.requested = None;
            }
        }
        true
    }
    pub(crate) fn invalidate(&mut self) {
        self.requested = None;
        self.pending = None;
    }
    pub fn lines(&self) -> &[(u32, String)] {
        &self.lyr
    }
    pub fn size(&self) -> u64 {
        self.info_size
    }
    pub fn tags(&self) -> Option<&crate::metadata::Tags> {
        self.info_tags.as_ref()
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok((bytes, lines, tags)) => {
                self.info_tags = tags;
                self.info_size = bytes;
                self.lyr = lines;
            }
            Err(TryRecvError::Disconnected) => {
                self.requested = None;
            }
        }
        self.pending = None;
        true
    }
}
impl Drop for Details {
    fn drop(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.cancel_reads();
        }
    }
}

pub(crate) fn words(text: &str) -> Lines {
    let mut lines = parse_lrc(text);
    if lines.is_empty() {
        return text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('['))
            .take(3000)
            .map(|s| (PLAIN, s.chars().take(160).collect()))
            .collect();
    }
    let delay = text
        .lines()
        .find_map(|l| {
            let (name, n) = l
                .trim()
                .strip_prefix('[')?
                .strip_suffix(']')?
                .split_once(':')?;
            if !name.eq_ignore_ascii_case("offset") {
                return None;
            }
            n.trim().parse::<i32>().ok()
        })
        .unwrap_or(0);
    for (ms, _) in &mut lines {
        *ms = (*ms as i64 - delay as i64).clamp(0, PLAIN as i64 - 1) as u32
    }
    lines
}
/// 同名 LRC / TXT，和 CUE 共用 UTF-8、UTF-16 与 GBK 识别。
fn read_lrc(song: &str) -> Vec<(u32, String)> {
    let p = std::path::Path::new(song);
    use std::io::Read;
    let bytes = ["lrc", "LRC", "txt", "TXT"]
        .iter()
        .find_map(|ext| {
            let f = std::fs::File::open(p.with_extension(ext)).ok()?;
            if !f.metadata().ok()?.is_file() {
                return None;
            }
            let mut b = vec![];
            f.take(512 * 1024).read_to_end(&mut b).ok()?;
            Some(b)
        })
        .ok_or(());
    let Ok(b) = bytes else {
        return Vec::new();
    };
    words(&crate::text_codec::decode(&b).unwrap_or_default())
}

/// `[mm:ss.xx]歌词` 逐行解析；一行多个时间标签都算。
pub(crate) fn parse_lrc(text: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    for raw in text.lines() {
        let mut s = raw.trim_start_matches('\u{feff}').trim();
        let mut stamps: Vec<u32> = Vec::new();
        let mut ok = true;
        loop {
            if !s.starts_with('[') {
                break;
            }
            let Some(end) = s.find(']') else {
                ok = false;
                break;
            };
            match parse_stamp(&s[1..end]) {
                Some(ms) => {
                    if stamps.len() >= 16 {
                        break;
                    }
                    stamps.push(ms);
                    s = s[end + 1..].trim_start();
                }
                None => {
                    // [ti:] / [ar:] / [offset:] 这类元信息整行跳过。
                    ok = false;
                    break;
                }
            }
        }
        if !ok || stamps.is_empty() {
            continue;
        }
        let body = s.trim();
        if body.is_empty() {
            continue;
        }
        for ms in stamps {
            if out.len() >= 3000 {
                break;
            }
            out.push((ms, body.chars().take(160).collect()));
        }
    }
    out.sort_by_key(|e| e.0);
    out
}

/// `mm:ss`、`mm:ss.xx`、`mm:ss:xx` 都接受。
pub(crate) fn parse_stamp(tag: &str) -> Option<u32> {
    let (m, rest) = tag.split_once(':')?;
    let m: u32 = m.trim().parse().ok()?;
    let (sec, frac) = match rest.split_once(['.', ':']) {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let sec: u32 = sec.trim().parse().ok()?;
    let frac = frac.trim();
    let frac_ms = if frac.is_empty() {
        0
    } else {
        let d: u32 = frac.parse().ok()?;
        match frac.len() {
            1 => d * 100,
            2 => d * 10,
            _ => d.min(999),
        }
    };
    if sec >= 60 {
        return None;
    }
    m.checked_mul(60)?
        .checked_add(sec)?
        .checked_mul(1000)?
        .checked_add(frac_ms)
}
