//! 音乐库的分类数据：专辑 / 歌手 / 文件夹的分组，以及关键字匹配。
//!
//! 本仓库的曲目只有文件名和扩展名（`Track`），没有标签元数据，所以：
//! - 专辑 = 曲目所在目录（同一张专辑放在同一个文件夹）
//! - 歌手 = 文件名里 `歌手 - 歌名` 解析出的歌手
//! - 文件夹 = 曲目所在目录

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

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
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Scope {
    pub tab: Tab,
    pub key: String,
    pub name: String,
}

/// 一次歌曲视图计算的完整身份。缓存键、后台请求、结果发布必须比较同一个
/// 值；只比较 scope key 会在展示名或 Tab 变化后永久丢弃合法结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct SongViewId {
    pub generation: u64,
    pub revision: u64,
    pub query: String,
    pub scope: Option<Scope>,
    pub sort: u8,
}

impl SongViewId {
    /// 判断是否仍是同一个待展示视图。generation 只标识一次请求，结果发布
    /// 后会保留在 ID 中；若把它纳入缓存失效比较，会每帧重启搜索并清空列表。
    pub fn same_view(&self, revision: u64, query: &str, scope: &Option<Scope>, sort: u8) -> bool {
        self.revision == revision
            && self.query == query
            && &self.scope == scope
            && self.sort == sort
    }
}

/// 后台结果只有与当前完整身份一致才能发布（必须包含 generation）。
/// 过期结果不能清除新请求的 pending；worker panic 也使用同一身份判定。
pub(super) fn song_id_matches(current: &SongViewId, candidate: &SongViewId) -> bool {
    current == candidate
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
    /// 分组名的拼音索引；首次拼音查询时生成，避免扫描期为一千多个
    /// 歌手分组预先支付转换和常驻字符串成本。
    py: Option<GroupPy>,
}

pub(super) struct GroupPy {
    masks: Vec<u32>,
    full: String,
}

impl GroupPy {
    fn new(text: &str) -> Self {
        Self {
            masks: py_masks(text),
            full: full_pinyin(text),
        }
    }

    fn hit(&self, q: &str) -> bool {
        masks_prefix(&self.masks, q) || self.full.contains(q)
    }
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

#[derive(Default)]
pub(super) struct GroupIndex {
    buckets: std::collections::HashMap<u64, Vec<usize>>,
}

fn group_hash(key: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// 一次全库构建期间用哈希定位分组，避免每首歌都线性扫描已有专辑/歌手。
/// 索引不随 `Group` 长期保存，发布后即释放。
pub(super) fn add_group_indexed(
    v: &mut Vec<Group>,
    index: &mut GroupIndex,
    key: &str,
    name: &str,
    extra: &str,
    sample: &str,
) {
    let hash = group_hash(key);
    let mut found = None;
    if let Some(bucket) = index.buckets.get(&hash) {
        for &pos in bucket {
            if v[pos].key == key {
                found = Some(pos);
                break;
            }
        }
    }
    if let Some(pos) = found {
        let g = &mut v[pos];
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
    let pos = v.len();
    v.push(Group {
        key: key.to_string(),
        name: name.to_string(),
        extra: e,
        count: 1,
        sample: sample.to_string(),
        py: None,
    });
    index.buckets.entry(hash).or_default().push(pos);
}

/// 查询级小写匹配器：查询只规范化一次，各字段惰性比较，避免每首歌
/// 为标题、歌手和专辑创建多个临时小写 String。KMP 失败表在整次筛选中复用。
pub(super) struct TextQuery {
    chars: Vec<char>,
    failure: Vec<usize>,
}

impl TextQuery {
    pub(super) fn new(q: &str) -> Self {
        let chars: Vec<char> = q.chars().flat_map(char::to_lowercase).collect();
        let mut failure = vec![0; chars.len()];
        let mut k = 0usize;
        for i in 1..chars.len() {
            while k > 0 && chars[i] != chars[k] {
                k = failure[k - 1];
            }
            if chars[i] == chars[k] {
                k += 1;
            }
            failure[i] = k;
        }
        Self { chars, failure }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    fn contains(&self, text: &str) -> bool {
        if self.chars.is_empty() {
            return true;
        }
        let mut matched = 0usize;
        for c in text.chars().flat_map(char::to_lowercase) {
            while matched > 0 && c != self.chars[matched] {
                matched = self.failure[matched - 1];
            }
            if c == self.chars[matched] {
                matched += 1;
                if matched == self.chars.len() {
                    return true;
                }
            }
        }
        false
    }
}

fn album_parent(path: &str) -> &str {
    std::path::Path::new(path)
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("")
}

fn album_hit(path: &str, q: &TextQuery) -> bool {
    if q.is_empty() {
        return true;
    }
    let raw = album_parent(path);
    if raw.is_empty() {
        return q.contains("未知专辑");
    }
    // 没有归一化字符时，原文就是 album_of 的结果（空目录除外）。
    if !raw.contains('_') && !raw.contains(".-.") {
        return q.contains(raw);
    }
    // 与 folder_name 相同，把 `_` 和 `.-.` 分别视作空格和 ` · `，
    // 但不创建替换后的 String。必须逐字符扫描，不能在 UTF-8 字节上找 ".-."。
    let chars: Vec<char> = raw.chars().collect();
    let mut matched = 0usize;
    let mut feed = |c: char| -> bool {
        for lc in c.to_lowercase() {
            while matched > 0 && lc != q.chars[matched] {
                matched = q.failure[matched - 1];
            }
            if lc == q.chars[matched] {
                matched += 1;
                if matched == q.chars.len() {
                    return true;
                }
            }
        }
        false
    };
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '_' {
            if feed(' ') {
                return true;
            }
            i += 1;
        } else if i + 2 < chars.len()
            && chars[i] == '.'
            && chars[i + 1] == '-'
            && chars[i + 2] == '.'
        {
            if feed(' ') || feed('·') || feed(' ') {
                return true;
            }
            i += 3;
        } else {
            if feed(chars[i]) {
                return true;
            }
            i += 1;
        }
    }
    false
}

pub(super) fn track_hit(tr: &Track, q: &TextQuery) -> bool {
    q.contains(&tr.title)
        || q.contains(&tr.artist)
        || q.contains(&tr.ext)
        || album_hit(&tr.path, q)
}

/// 一次字母查询共享的拼音匹配器。查询只能是纯小写 ASCII 字母，因此
/// KMP 可以直接在拼音音节的 UTF-8 字节上工作；不需要为每首歌生成并保存
/// 标题、歌手、专辑的完整拼音字符串。
pub(super) struct PinyinQuery {
    q: Vec<u8>,
    failure: Vec<usize>,
}

impl PinyinQuery {
    pub(super) fn new(q: &str) -> Self {
        if !is_pinyin_query(q) {
            return Self { q: Vec::new(), failure: Vec::new() };
        }
        let q = q.as_bytes().to_vec();
        let mut failure = vec![0usize; q.len()];
        let mut k = 0usize;
        for i in 1..q.len() {
            while k > 0 && q[i] != q[k] {
                k = failure[k - 1];
            }
            if q[i] == q[k] {
                k += 1;
            }
            failure[i] = k;
        }
        Self { q, failure }
    }

    fn feed(&self, matched: &mut usize, b: u8) -> bool {
        while *matched > 0 && b != self.q[*matched] {
            *matched = self.failure[*matched - 1];
        }
        if b == self.q[*matched] {
            *matched += 1;
            if *matched == self.q.len() {
                return true;
            }
        }
        false
    }

    /// 与 `masks_prefix(py_masks(text), q)` 相同，但不分配位图向量。
    fn initials_prefix(&self, text: &str) -> bool {
        if self.q.is_empty() {
            return false;
        }
        let mut matched = 0usize;
        for ch in text.chars() {
            let Some(bits) = crate::shell::input::pinyin_initial_mask(ch) else {
                continue;
            };
            let bit = 1u32 << (self.q[matched] - b'a');
            if bits & bit == 0 {
                return false;
            }
            matched += 1;
            if matched == self.q.len() {
                return true;
            }
        }
        false
    }

    /// 与 `full_pinyin(text).contains(q)` 相同：ASCII 字母数字转小写保留，
    /// 汉字取默认音节，其他字符全部忽略。
    fn full_contains(&self, text: &str) -> bool {
        if self.q.is_empty() {
            return false;
        }
        let mut matched = 0usize;
        for ch in text.chars() {
            if ch.is_ascii_alphanumeric() {
                if self.feed(&mut matched, ch.to_ascii_lowercase() as u8) {
                    return true;
                }
            } else if let Some(syl) = crate::shell::input::pinyin_syllable(ch) {
                for &b in syl.as_bytes() {
                    if self.feed(&mut matched, b) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn album_text<'b>(&self, path: &'b str) -> &'b str {
        let raw = album_parent(path);
        if raw.is_empty() { "未知专辑" } else { raw }
    }

    /// 保持旧 PyKey::hit 的短路顺序：歌手/专辑首字母前缀，再标题、
    /// 歌手、专辑全拼。
    pub(super) fn track_hit(&self, tr: &Track) -> bool {
        if self.q.is_empty() {
            return false;
        }
        let album = self.album_text(&tr.path);
        self.initials_prefix(&tr.artist)
            || self.initials_prefix(album)
            || self.full_contains(&tr.title)
            || self.full_contains(&tr.artist)
            || self.full_contains(album)
    }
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

pub(super) fn group_hit_cached(g: &mut Group, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    if g.name.to_lowercase().contains(q) || g.extra.iter().any(|e| e.to_lowercase().contains(q)) {
        return true;
    }
    if !is_pinyin_query(q) {
        return false;
    }
    if g.py.is_none() {
        g.py = Some(GroupPy::new(&g.name));
    }
    let name_hit = g.py.as_ref().map(|py| py.hit(q)).unwrap_or(false);
    name_hit || g.extra.iter().any(|e| pinyin_hit(e, q))
}

pub(super) fn pick_mut(groups: &mut [Group], q: &str) -> Vec<usize> {
    groups
        .iter_mut()
        .enumerate()
        .filter_map(|(i, g)| group_hit_cached(g, q).then_some(i))
        .collect()
}

pub(super) fn scope_hit(sc: &Scope, tr: &Track) -> bool {
    if sc.tab == Tab::Artists {
        artist_of(tr) == sc.key
    } else {
        dir_of(&tr.path) == sc.key
    }
}

/// 后台视图计算的协作式取消令牌。UI 每次发起新查询时递增序号；worker
/// 在曲目扫描期间检查，避免用户连续改词后仍为旧查询做完整扫描。
/// `u32::MAX` 是停止位；它只是取消身份，结果发布仍校验完整 u64 generation。
pub(super) struct ViewCancel {
    generation: AtomicU32,
}

impl ViewCancel {
    pub(super) fn new() -> Self {
        Self {
            generation: AtomicU32::new(0),
        }
    }

    pub(super) fn key(generation: u64) -> u32 {
        let key = generation as u32;
        if key == u32::MAX { 1 } else { key }
    }

    pub(super) fn restart(&self, generation: u64) {
        self.generation.store(Self::key(generation), Ordering::Release);
    }

    pub(super) fn stop(&self) {
        self.generation.store(u32::MAX, Ordering::Release);
    }

    pub(super) fn stopped(&self) -> bool {
        self.generation.load(Ordering::Acquire) == u32::MAX
    }

    pub(super) fn cancelled(&self, generation: u32) -> bool {
        self.generation.load(Ordering::Acquire) != generation
    }
}

/// 取消时返回已经完成的扫描前缀，由调用方丢弃，绝不发布半成品列表。
pub(super) fn compute_song_view(
    tracks: &[Track],
    query: &str,
    scope: Option<&Scope>,
    sort: u8,
    cancel: Option<(&ViewCancel, u64)>,
) -> Option<(Vec<usize>, Vec<(char, usize)>)> {
    let cancel_key = cancel.map(|(_, generation)| ViewCancel::key(generation));
    let cancelled = || {
        cancel.is_some_and(|(token, _)| token.cancelled(cancel_key.unwrap_or(0)))
    };
    let q = query.trim().to_lowercase();
    let text_q = TextQuery::new(&q);
    let pinyin_q = PinyinQuery::new(&q);
    let mut list = Vec::new();
    for (i, tr) in tracks.iter().enumerate() {
        if i & 255 == 0 && cancelled() {
            return None;
        }
        if let Some(sc) = scope {
            if !scope_hit(sc, tr) {
                continue;
            }
        }
        let hit = if q.is_empty() {
            true
        } else if track_hit(tr, &text_q) {
            true
        } else {
            is_pinyin_query(&q) && pinyin_q.track_hit(tr)
        };
        if hit {
            list.push(i);
        }
    }

    // 与旧实现一致：sort=0 保留路径/扫描顺序；其他模式使用稳定排序。
    // 主键只生成一次；艺术家排序的次级标题键也只生成一次，避免比较器里
    // 反复做拼音查表和 String 分配。排序本身不设“取消比较器”，避免破坏
    // 全序；这一步只有约六万次字符串比较，完成后统一丢弃过期结果。
    let mut keys = Vec::with_capacity(list.len());
    if sort != 0 && list.len() >= 2 {
        let mut keyed: Vec<(String, String, usize)> = list
            .iter()
            .map(|&gi| {
                let secondary = if sort == 2 {
                    track_key(&tracks[gi], 1)
                } else {
                    String::new()
                };
                (track_key(&tracks[gi], sort), secondary, gi)
            })
            .collect();
        keyed.sort_by(|(ka, sa, a), (kb, sb, b)| {
            ka.cmp(kb)
                .then_with(|| match sort {
                    2 => sa.cmp(sb),
                    3 => tracks[*a].start_ms.cmp(&tracks[*b].start_ms),
                    _ => tracks[*a].path.cmp(&tracks[*b].path),
                })
        });
        if cancelled() {
            return None;
        }
        list.clear();
        for (key, _, gi) in keyed {
            keys.push(key);
            list.push(gi);
        }
    } else {
        keys.extend(list.iter().map(|&gi| track_key(&tracks[gi], sort)));
    }

    let mut sections = Vec::new();
    let mut last = '\0';
    for (pos, key) in keys.iter().enumerate() {
        let key = section_key(key);
        if key != last {
            sections.push((key, pos));
            last = key;
        }
    }
    Some((list, sections))
}

fn sort_key_of(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars().take(32) {
        out.push(crate::shell::input::pinyin_initial(ch).to_ascii_lowercase());
    }
    out
}

fn track_key(tr: &Track, sort: u8) -> String {
    match sort {
        2 => sort_key_of(&tr.artist),
        3 => sort_key_of(&album_of(&tr.path)),
        _ => sort_key_of(&tr.title),
    }
}

fn section_key(key: &str) -> char {
    key.chars()
        .next()
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('#')
}
