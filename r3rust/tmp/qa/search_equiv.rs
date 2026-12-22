//! Host-side equivalence checks for library pinyin matching.
//! Compile with rustc directly; this is not part of the device binary.
#![allow(dead_code)]

#[path = "../../player/src/shell/telemetry.rs"]
mod telemetry;

mod shell {
    pub(crate) use crate::telemetry;
    #[derive(Clone, Debug)]
    pub struct Track {
        pub path: String,
        pub title: String,
        pub artist: String,
        pub ext: String,
        pub start_ms: u32,
    }

    pub fn folder_name(path: &str) -> String {
        let s = std::path::Path::new(path)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("");
        s.replace(".-.", " · ").replace('_', " ")
    }

    pub mod input {
        pub fn pinyin_initial(ch: char) -> char {
            if ch.is_ascii_alphabetic() { return ch.to_ascii_uppercase(); }
            pinyin_syllable(ch).and_then(|s| s.chars().next())
                .map(|c| c.to_ascii_uppercase()).unwrap_or('#')
        }
        pub fn pinyin_syllable(ch: char) -> Option<&'static str> {
            match ch {
                '邓' => Some("deng"),
                '紫' => Some("zi"),
                '棋' => Some("qi"),
                '周' => Some("zhou"),
                '杰' => Some("jie"),
                '伦' => Some("lun"),
                '手' => Some("shou"),
                '写' => Some("xie"),
                '的' => Some("de"),
                '从' => Some("cong"),
                '前' => Some("qian"),
                '歌' => Some("ge"),
                '曲' => Some("qu"),
                '第' => Some("di"),
                '五' => Some("wu"),
                '次' => Some("ci"),
                '取' => Some("qu"),
                '消' => Some("xiao"),
                '发' => Some("fa"),
                '送' => Some("song"),
                _ => None,
            }
        }

        pub fn pinyin_initial_mask(ch: char) -> Option<u32> {
            let syl = pinyin_syllable(ch)?;
            let b = syl.bytes().next()?;
            Some(1u32 << (b - b'a'))
        }
    }
}

#[path = "../../player/src/shell/apps/library/group.rs"]
mod group;

use group::{full_pinyin, is_pinyin_query, masks_prefix, py_masks, PinyinQuery};
use shell::Track;

fn tr(path: &str, title: &str, artist: &str) -> Track {
    Track {
        path: path.into(),
        title: title.into(),
        artist: artist.into(),
        ext: "flac".into(),
        start_ms: 0,
    }
}

fn old_hit(tr: &Track, q: &str) -> bool {
    let album = group::album_of(&tr.path);
    if masks_prefix(&py_masks(&tr.artist), q) || masks_prefix(&py_masks(&album), q) {
        return true;
    }
    [tr.title.as_str(), tr.artist.as_str(), album.as_str()]
        .iter()
        .any(|field| full_pinyin(field).contains(q))
}

fn main() {
    let tracks = [
        tr("/music/邓紫棋/摩天动物园/01.flac", "光年之外", "邓紫棋"),
        tr("/music/G.E.M._邓紫棋/2009-18/02.flac", "A.I.N.Y.", "G.E.M.邓紫棋"),
        tr("/music/周杰伦.-.范特西/03.flac", "简单爱", "周杰伦"),
        tr("/music/周杰伦/叶惠美/04.flac", "以父之名", "周杰伦"),
        tr("/music/合辑/未知专辑/05.flac", "手写的从前", "周杰伦"),
        tr("/music/Empty/06.flac", "第57次取消发送", "无名歌手"),
        tr("/music/ASCII_Test/07.flac", "English Title", "Some Artist"),
    ];
    let queries = [
        "dzq", "gEM", "gem", "zjl", "jay", "qn", "shou", "xiedecongqian",
        "english", "title", "some", "artist", "ainy", "ai", "de", "diwuci",
        "unknown", "none", "a", "z", "song", "57",
    ];
    let mut comparisons = 0usize;
    for tr in &tracks {
        for q in queries {
            if !is_pinyin_query(q) {
                continue;
            }
            let old = old_hit(tr, q);
            let new = PinyinQuery::new(q).track_hit(tr);
            assert_eq!(old, new, "query={q} path={} old={old} new={new}", tr.path);
            comparisons += 1;
        }
    }
    // Non-ASCII and mixed-case queries never enter pinyin matching.
    assert!(!is_pinyin_query(""));
    assert!(!is_pinyin_query("DZQ"));
    assert!(!is_pinyin_query("邓紫棋"));
    println!("search equivalence ok: {comparisons} track/query comparisons");
}
