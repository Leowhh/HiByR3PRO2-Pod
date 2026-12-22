use std::{
    fs::File,
    io::{BufRead, Read, Seek, SeekFrom, Write},
};
#[derive(Default, Debug, Clone)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub owner: String,
    pub disc: u16,
    pub number: u16,
    pub seconds: u32,
    pub genre: String,
    pub year: String,
    pub composer: String,
    pub rate: u32,
    pub bits: u32,
}
impl Tags {
    pub fn high_resolution(&self, ext: &str) -> Option<String> {
        if ext.eq_ignore_ascii_case("DSF") || ext.eq_ignore_ascii_case("DSD") {
            Some(ext.to_ascii_uppercase())
        } else if self.bits >= 24 && self.rate >= 88200 {
            Some(format!(
                "{} bit · {} kHz",
                self.bits,
                self.rate as f32 / 1000.
            ))
        } else {
            None
        }
    }
    fn field(&mut self, k: &str, v: &str) {
        let v = v.trim_matches(|c: char| c.is_whitespace() || c == '\0');
        if v.is_empty() {
            return;
        }
        let short = || {
            v.chars()
                .take(180)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let num = || {
            v.split('/')
                .next()
                .unwrap_or("")
                .trim()
                .parse()
                .unwrap_or(0)
        };
        match k {
            "TITLE" | "TIT2" | "INAM" => self.title = short(),
            "ARTIST" | "TPE1" | "IART" if self.artist.is_empty() => self.artist = short(),
            "ALBUM" | "TALB" | "IPRD" => self.album = short(),
            "ALBUMARTIST" | "ALBUM ARTIST" | "ALBUM_ARTIST" | "TPE2" => self.owner = short(),
            "TRACKNUMBER" | "TRACK" | "TRCK" | "ITRK" => self.number = num(),
            "DISCNUMBER" | "DISC" | "TPOS" => self.disc = num(),
            "TLEN" => self.seconds = v.parse::<u32>().unwrap_or(0) / 1000,
            "GENRE" | "TCON" => self.genre = short(),
            "DATE" | "YEAR" | "TYER" | "TDRC" => {
                if let Some(y) = v.get(..4).filter(|s| s.bytes().all(|b| b.is_ascii_digit())) {
                    self.year = y.into()
                }
            }
            "COMPOSER" | "TCOM" => self.composer = short(),
            _ => (),
        }
    }
    pub fn comments(&mut self, b: &[u8]) -> Option<()> {
        let mut src = b;
        fn len(s: &mut &[u8]) -> Option<usize> {
            let n = u32::from_le_bytes(s.get(..4)?.try_into().ok()?);
            *s = s.get(4..)?;
            Some(n as usize)
        }
        let vendor = len(&mut src)?;
        src = src.get(vendor..)?;
        for _ in 0..len(&mut src)?.min(512) {
            let n = len(&mut src)?;
            let (k, v) = std::str::from_utf8(src.get(..n)?).ok()?.split_once('=')?;
            if k.len() < 24 {
                self.field(&k.to_ascii_uppercase(), v)
            }
            src = src.get(n..)?;
        }
        Some(())
    }
    pub fn read(&mut self, mut f: File) -> Option<()> {
        let mut h = [0; 10];
        f.read_exact(&mut h).ok()?;
        if &h[..4]==b"MAC " {
            f.rewind().ok()?;
            let mut reader=std::io::BufReader::new(f);
            let a=ape_decoder::format::parse(&mut reader).ok()?;
            self.bits=a.header.bits_per_sample as u32;
            self.rate=a.header.sample_rate;
            self.seconds=(a.total_blocks.max(0)as u64/self.rate.max(1)as u64)as u32;
            if let Ok(Some(tag))=ape_decoder::read_tag(&mut reader){
                for name in ["TITLE","ARTIST","ALBUM","ALBUM ARTIST","ALBUMARTIST","DISC","DISCNUMBER","TRACK","TRACKNUMBER","YEAR","GENRE"]{
                    if let Some(value)=tag.get(name){self.field(name,value)}
                }
            }
        } else if &h[..4] == b"fLaC" {
            f.seek(SeekFrom::Start(4)).ok()?;
            for _ in 0..32 {
                let mut head = [0; 4];
                f.read_exact(&mut head).ok()?;
                let n = (u32::from_be_bytes(head) & 0xffffff) as usize;
                match head[0] & 127 {
                    0 if n == 34 => {
                        let mut info = [0; 34];
                        f.read_exact(&mut info).ok()?;
                        let v = u32::from_be_bytes(info[10..14].try_into().ok()?);
                        self.rate = v >> 12;
                        let samples =
                            u64::from_be_bytes(info[10..18].try_into().ok()?) & 0xfffffffff;
                        self.seconds =
                            (samples / self.rate.max(1) as u64).min(u32::MAX as u64) as u32;
                        self.bits = ((v >> 4) & 31) + 1;
                    }
                    4 if n <= 131072 => {
                        let mut b = vec![0; n];
                        f.read_exact(&mut b).ok()?;
                        self.comments(&b);
                        break;
                    }
                    _ => {
                        f.seek(SeekFrom::Current(n as i64)).ok()?;
                    }
                }
                if head[0] & 128 != 0 {
                    break;
                }
            }
        } else if &h[..4] == b"RIFF" {
            f.seek(SeekFrom::Start(12)).ok()?;
            let mut bps = 0;
            for _ in 0..24 {
                let mut part = [0; 8];
                f.read_exact(&mut part).ok()?;
                let n = u32::from_le_bytes(part[4..].try_into().ok()?) as i64;
                if &part[..4] == b"fmt " && n >= 16 {
                    let mut fmt = [0; 16];
                    f.read_exact(&mut fmt).ok()?;
                    self.rate = u32::from_le_bytes(fmt[4..8].try_into().ok()?);
                    self.bits = u16::from_le_bytes([fmt[14], fmt[15]]) as u32;
                    let step = u16::from_le_bytes([fmt[12], fmt[13]]) as u32;
                    bps = step.saturating_mul(self.rate);
                    f.seek(SeekFrom::Current(-16)).ok()?;
                } else if &part[..4] == b"data" {
                    if bps > 0 {
                        self.seconds = n as u32 / bps;
                    }
                } else if &part[..4] == b"LIST" && n <= 65536 {
                    let mut bytes = vec![0; n as usize];
                    f.read_exact(&mut bytes).ok()?;
                    if bytes.starts_with(b"INFO") {
                        let mut rest = &bytes[4..];
                        while rest.len() >= 8 {
                            let size = u32::from_le_bytes(rest[4..8].try_into().ok()?) as usize;
                            if size > rest.len() - 8 {
                                break;
                            }
                            self.field(
                                std::str::from_utf8(&rest[..4]).unwrap_or(""),
                                &String::from_utf8_lossy(&rest[8..8 + size]),
                            );
                            let Some(next) = rest.get(8 + size + (size & 1)..) else {
                                break;
                            };
                            rest = next;
                        }
                    }
                    f.seek(SeekFrom::Current(-n)).ok()?;
                } else if part[..4].eq_ignore_ascii_case(b"id3 ") && n >= 10 && n <= 16777216 {
                    let start = f.stream_position().ok()?;
                    let mut head = [0; 10];
                    f.read_exact(&mut head).ok()?;
                    if &head[..3] == b"ID3" {
                        self.id3(&mut f, head);
                    }
                    f.seek(SeekFrom::Start(start)).ok()?;
                }
                f.seek(SeekFrom::Current(n + (n & 1))).ok()?;
            }
        } else if &h[..3] == b"ID3" && matches!(h[3], 3 | 4) {
            let start = 10 + h[6..].iter().fold(0u64, |n, v| (n << 7) | (v & 127) as u64);
            self.id3(&mut f, h);
            self.mp3_len(&mut f, start);
        } else if h[0] == 255 {
            self.mp3_len(&mut f, 0);
        }
        Some(())
    }
    fn id3(&mut self, f: &mut File, h: [u8; 10]) -> Option<()> {
        if !matches!(h[3], 3 | 4) {
            return None;
        }
        let sync = |b: &[u8]| b.iter().fold(0usize, |n, v| (n << 7) | (v & 127) as usize);
        let mut remain = sync(&h[6..]);
        if h[5] & 0x40 != 0 {
            return None;
        }
        for _ in 0..128 {
            if remain < 10 {
                break;
            }
            let mut a = [0; 10];
            f.read_exact(&mut a).ok()?;
            let n = if h[3] == 4 {
                sync(&a[4..8])
            } else {
                u32::from_be_bytes(a[4..8].try_into().ok()?) as usize
            };
            if n == 0 || n > remain - 10 {
                break;
            }
            remain -= 10 + n;
            let name = std::str::from_utf8(&a[..4]).ok()?;
            if name.starts_with("T") && n <= 4096 {
                let mut v = vec![0; n];
                f.read_exact(&mut v).ok()?;
                let bytes = &v[1..];
                let text = match v[0] {
                    0 => legacy_tag(bytes),
                    1 | 2 => {
                        let le = bytes.starts_with(&[255, 254]);
                        let words = bytes
                            .chunks_exact(2)
                            .map(|p| {
                                if le {
                                    u16::from_le_bytes([p[0], p[1]])
                                } else {
                                    u16::from_be_bytes([p[0], p[1]])
                                }
                            })
                            .filter(|v| *v != 0xfeff)
                            .collect::<Vec<_>>();
                        String::from_utf16_lossy(&words)
                    }
                    _ => String::from_utf8_lossy(bytes).into_owned(),
                };
                self.field(name, &text);
            } else {
                f.seek(SeekFrom::Current(n as i64)).ok()?;
            }
        }
        Some(())
    }
    // Prefer the frame count supplied by Xing/Info or VBRI. For CBR files
    // without a duration tag estimate the time from the audio byte range.
    fn mp3_len(&mut self, f: &mut File, start: u64) -> Option<()> {
        let size = f.metadata().ok()?.len().checked_sub(start)?;
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = [0; 4096];
        let n = f.read(&mut buf).ok()?;
        for i in 0..n.saturating_sub(64) {
            let b = &buf[i..n];
            if b[0] != 255 || b[1] & 0xe6 != 0xe2 {
                continue;
            }
            let v = (b[1] >> 3) & 3;
            let r = (b[2] >> 2) & 3;
            let k = (b[2] >> 4) as usize;
            if v == 1 || r == 3 || k == 0 || k == 15 {
                continue;
            }
            let rate = [44100, 48000, 32000][r as usize]
                >> if v == 3 {
                    0
                } else if v == 2 {
                    1
                } else {
                    2
                };
            self.rate = rate;
            let mono = b[3] >> 6 == 3;
            let hdr = 4 + match (v == 3, mono) {
                (true, false) => 32,
                (false, true) => 9,
                _ => 17,
            };
            let frames = if (&b[hdr..hdr + 4] == b"Xing" || &b[hdr..hdr + 4] == b"Info")
                && b[hdr + 7] & 1 != 0
            {
                u32::from_be_bytes(b[hdr + 8..hdr + 12].try_into().ok()?)
            } else if &b[36..40] == b"VBRI" {
                u32::from_be_bytes(b[50..54].try_into().ok()?)
            } else {
                0
            };
            let kbps = if v == 3 {
                [
                    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
                ][k]
            } else {
                [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160][k]
            };
            if frames > 0 {
                self.seconds =
                    (frames as u64 * if v == 3 { 1152 } else { 576 } / rate as u64) as u32
            } else if self.seconds == 0 {
                self.seconds = (size / (125 * kbps)) as u32;
            }
            break;
        }
        Some(())
    }
}
// AppleDouble companions inherit the song extension but carry Finder metadata.
pub fn companion(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("._"))
}
pub use crate::services::storage::{LIBRARY, TAGS as CACHE};
pub fn hash(path: &str) -> u64 {
    path.bytes().fold(0xcbf29ce484222325, |n, b| {
        (n ^ b as u64).wrapping_mul(0x100000001b3)
    })
}
pub fn stamp(m: &std::fs::Metadata) -> u64 {
    let ts = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    m.len().rotate_left(29) ^ ts
}
// Old Chinese ID3 writers frequently mark GBK bytes as ISO-8859-1.
// Keep valid UTF-8 and ordinary accented Latin titles unchanged.
fn legacy_tag(bytes: &[u8]) -> String {
    if let Ok(text)=std::str::from_utf8(bytes){return text.into()}
    let decoded=crate::text_codec::decode_gbk(bytes);
    if !decoded.contains('\u{fffd}') && decoded.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count()>=2 {
        return decoded
    }
    bytes.iter().map(|&b|b as char).collect()
}
fn stale_label(s:&str)->bool {
    if s.is_ascii() || s.chars().any(|c|c as u32>255){return false}
    let bytes=s.chars().map(|c|c as u8).collect::<Vec<_>>();
    bytes.iter().filter(|x|**x>=128).count()>=4 && legacy_tag(&bytes)!=s
}
#[test]
fn legacy_chinese_versus_latin() {
    assert_eq!(legacy_tag(b"\xbf\xd5\xb0\xd7"),"空白");
    assert_eq!(legacy_tag(b"Beyonc\xe9"),"Beyoncé");
    assert!(stale_label("¿Õ°×"));
    assert!(!stale_label("L'été à Paris"));
}
pub type Cache = std::collections::HashMap<u64, (u64, Tags)>;
pub fn load(file: &str) -> Cache {
    load_with_yield(file, || {})
}

pub fn load_with_yield(file: &str, mut pause: impl FnMut()) -> Cache {
    let mut map = Cache::new();
    if let Ok(f) = File::open(file) {
        for (i,row) in std::io::BufReader::new(f).lines().map_while(Result::ok).enumerate() {
            if i % 64 == 0 { pause(); }
            let v: Vec<_> = row.split('\t').collect();
            if v.len() != 9 {
                continue;
            }
            let (Ok(key), Ok(stamp)) =
                (u64::from_str_radix(v[0], 16), u64::from_str_radix(v[1], 16))
            else {
                continue;
            };
            // Re-read only suspect legacy labels from disk, never rewrite the source tag.
            if v[5..9].iter().any(|s|stale_label(s)){continue}
            map.insert(
                key,
                (
                    stamp,
                    Tags {
                        seconds: v[2].parse().unwrap_or(0),
                        disc: v[3].parse().unwrap_or(0),
                        number: v[4].parse().unwrap_or(0),
                        album: v[5].into(),
                        owner: v[6].into(),
                        artist: v[7].into(),
                        title: v[8].into(),
                        ..Default::default()
                    },
                ),
            );
        }
    }
    map
}
pub fn save(file: &str, map: &Cache) -> std::io::Result<()> {
    let tmp = format!("{}.tmp", file);
    let mut f = std::io::BufWriter::new(File::create(&tmp)?);
    for (key, (stamp, t)) in map {
        writeln!(
            f,
            "{:x}\t{:x}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            key, stamp, t.seconds, t.disc, t.number, t.album, t.owner, t.artist, t.title
        )?;
    }
    f.flush()?;
    drop(f);
    std::fs::rename(tmp, file)
}
pub fn read(path: &str) -> Option<Tags> {
    let mut t = Tags::default();
    t.read(File::open(path).ok()?);
    Some(t)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skip_only_appledouble_names() {
        assert!(companion(std::path::Path::new("/Music/._Title.mp3")));
        assert!(!companion(std::path::Path::new("/Music/Title._v2.mp3")));
    }
    #[test]
    fn vorbis_disc_track_and_owner_survive_cache() {
        let mut b = vec![0; 4];
        let values = [
            "ALBUM=夜航",
            "ALBUM ARTIST=群星",
            "ARTIST=歌手",
            "DISCNUMBER=2/3",
            "TRACKNUMBER=06/12",
            "TITLE=远方",
        ];
        b.extend_from_slice(&(values.len() as u32).to_le_bytes());
        for v in values {
            b.extend_from_slice(&(v.len() as u32).to_le_bytes());
            b.extend_from_slice(v.as_bytes())
        }
        let mut tags = Tags::default();
        tags.comments(&b).unwrap();
        let path = std::env::temp_dir().join(format!("r127-cache-test-{}", std::process::id()));
        let file = path.to_str().unwrap();
        let mut map = Cache::default();
        map.insert(1, (8, tags));
        save(file, &map).unwrap();
        let saved = load(file);
        std::fs::remove_file(file).unwrap();
        let (stamp, t) = &saved[&1];
        assert_eq!((*stamp, t.disc, t.number), (8, 2, 6));
        assert_eq!(
            (&*t.album, &*t.owner, &*t.artist, &*t.title),
            ("夜航", "群星", "歌手", "远方")
        );
    }
}
