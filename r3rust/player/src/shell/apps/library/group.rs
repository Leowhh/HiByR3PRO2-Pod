//! 音乐库的分类数据：专辑 / 歌手 / 文件夹的分组，以及关键字匹配。
//!
//! 本仓库的曲目只有文件名和扩展名（`Track`），没有标签元数据，所以：
//! - 专辑 = 曲目所在目录（同一张专辑放在同一个文件夹）
//! - 歌手 = 文件名里 `歌手 - 歌名` 解析出的歌手
//! - 文件夹 = 曲目所在目录

use std::path::Path;

use crate::shell::{folder_name, Track};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tab {
    Songs,
    Albums,
    Artists,
    Folders,
}

impl Tab {
    pub(super) const ALL: [Tab; 4] = [Tab::Songs, Tab::Albums, Tab::Artists, Tab::Folders];

    pub(super) fn label(self) -> &'static str {
        match self {
            Tab::Songs => "歌曲",
            Tab::Albums => "专辑",
            Tab::Artists => "歌手",
            Tab::Folders => "文件夹",
        }
    }
}

/// 从分组页点进来后的过滤条件（切回「歌曲」页展示该分组下的曲目）。
pub(super) struct Scope {
    pub tab: Tab,
    pub key: String,
    pub name: String,
}

/// 专辑 / 歌手 / 文件夹的一个分组。`extra` 是另外一维的去重值：
/// 专辑记歌手，歌手记专辑，文件夹不用。
pub(super) struct Group {
    pub key: String,
    pub name: String,
    pub extra: Vec<String>,
    pub count: u32,
    /// 组内第一首曲目的路径：专辑网格用它读取内嵌封面。
    pub sample: String,
}

pub(super) fn dir_of(path: &str) -> String {
    Path::new(path)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .to_string()
}

pub(super) fn album_of(path: &str) -> String {
    let n = folder_name(path);
    if n.is_empty() {
        "未知专辑".to_string()
    } else {
        n
    }
}

pub(super) fn artist_of(tr: &Track) -> &str {
    if tr.artist.is_empty() {
        "未知歌手"
    } else {
        tr.artist.as_str()
    }
}

pub(super) fn add_group(v: &mut Vec<Group>, key: &str, name: &str, extra: &str, sample: &str) {
    if let Some(g) = v.iter_mut().find(|g| g.key == key) {
        g.count += 1;
        if g.sample.is_empty() && !sample.is_empty() {
            g.sample = sample.to_string();
        }
        if !extra.is_empty() && g.extra.len() < 6 && !g.extra.iter().any(|e| e == extra) {
            g.extra.push(extra.to_string());
        }
        return;
    }
    let mut e = Vec::new();
    if !extra.is_empty() {
        e.push(extra.to_string());
    }
    v.push(Group {
        key: key.to_string(),
        name: name.to_string(),
        extra: e,
        count: 1,
        sample: sample.to_string(),
    });
}

pub(super) fn track_hit(tr: &Track, q: &str) -> bool {
    tr.title.to_lowercase().contains(q)
        || tr.artist.to_lowercase().contains(q)
        || tr.ext.to_lowercase().contains(q)
        || album_of(&tr.path).to_lowercase().contains(q)
}

/// 单段文字的拼音首字母位图：只取汉字，多音字把各个读音的首字母都置位
/// （「棋」既能被 ji 也能被 qi 命中）。英文与数字不参与，它们由普通子串
/// 匹配负责，否则 `Love` 里的字母会混进首字母序列里。
pub(super) fn py_masks(s: &str) -> Vec<u32> {
    let mut out = Vec::with_capacity(s.len());
    for ch in s.chars() {
        if let Some(m) = crate::shell::input::pinyin_initial_mask(ch) {
            out.push(m);
        }
    }
    out
}

/// 全拼串（每个字取一个读音，作为首字母之外的辅助匹配）。
pub(super) fn full_pinyin(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if let Some(syl) = crate::shell::input::pinyin_syllable(ch) {
            out.push_str(syl);
        }
    }
    out
}

/// 关键字是否是纯小写字母（可以尝试拼音匹配）。
pub(super) fn is_pinyin_query(q: &str) -> bool {
    !q.is_empty() && q.bytes().all(|b| b.is_ascii_lowercase())
}

/// 首字母前缀命中：`zjl` →「周杰伦」、`dzq` →「邓紫棋」。
///
/// 只从字段开头比：多音字展开后 `d/z/q` 这类常见首字母几乎在任何长标题
/// 里都能凑出一段（`手写的从前` 曾因为「的・从 zòng・前」被 `dzq` 命中），
/// 允许在中间任意位置起头会带来大量无关结果。
pub(super) fn masks_prefix(masks: &[u32], q: &str) -> bool {
    if q.is_empty() || q.len() > masks.len() {
        return false;
    }
    q.bytes()
        .enumerate()
        .all(|(k, b)| masks[k] & (1u32 << (b - b'a')) != 0)
}

/// 一段文字的拼音命中（组名、歌手名这类短文本直接现算即可）。
/// 只做「首字母连续」与「全拼包含」两种：允许跳字虽然能多命中一些缩写，
/// 但中文标题里 d/z/q 这类首字母太常见，跳字匹配会带回大量无关结果
/// （`dzq` 曾命中 204 首）。
pub(super) fn pinyin_hit(s: &str, q: &str) -> bool {
    let masks = py_masks(s);
    masks_prefix(&masks, q) || full_pinyin(s).contains(q)
}

pub(super) fn group_hit(g: &Group, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    if g.name.to_lowercase().contains(q) || g.extra.iter().any(|e| e.to_lowercase().contains(q)) {
        return true;
    }
    if !is_pinyin_query(q) {
        return false;
    }
    pinyin_hit(&g.name, q) || g.extra.iter().any(|e| pinyin_hit(e, q))
}

pub(super) fn scope_hit(sc: &Scope, tr: &Track) -> bool {
    if sc.tab == Tab::Artists {
        artist_of(tr) == sc.key
    } else {
        dir_of(&tr.path) == sc.key
    }
}

pub(super) fn pick(groups: &[Group], q: &str) -> Vec<usize> {
    groups
        .iter()
        .enumerate()
        .filter(|(_, g)| group_hit(g, q))
        .map(|(i, _)| i)
        .collect()
}
