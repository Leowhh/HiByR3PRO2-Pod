//! Shared metadata groups, CUE-aware track order and text/pinyin/numeric search.
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::shell::Track;
mod prepared;
pub(crate) use prepared::Prepared;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    Songs,
    Albums,
    Artists,
    Folders,
}

impl Tab {
    pub(crate) const ALL: [Tab; 4] = [Tab::Songs, Tab::Albums, Tab::Artists, Tab::Folders];

    pub(crate) fn label(self) -> &'static str {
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
pub(crate) struct Scope {
    pub tab: Tab,
    pub key: String,
    pub name: String,
}

/// 一次歌曲视图计算的完整身份。缓存键、后台请求、结果发布必须比较同一个
/// 值；只比较 scope key 会在展示名或 Tab 变化后永久丢弃合法结果。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct SongViewId {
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
pub(crate) fn song_id_matches(current: &SongViewId, candidate: &SongViewId) -> bool {
    current == candidate
}

/// 专辑 / 歌手 / 文件夹的一个分组。`extra` 是另外一维的去重值：
/// 专辑记歌手，歌手记专辑，文件夹不用。
pub struct Group {
    pub key: String,
    pub name: String,
    pub extra: Vec<String>,
    pub count: u32,
    pub seconds: u32,
    pub branch:bool,
    /// 组内第一首曲目的路径：专辑网格用它读取内嵌封面。
    pub sample: String,
    /// 分组名的拼音索引；首次拼音查询时生成，避免扫描期为一千多个
    /// 歌手分组预先支付转换和常驻字符串成本。
    py: std::cell::OnceCell<GroupPy>,
}

pub(crate) struct GroupPy {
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

pub(crate) fn dir_of(path: &str) -> String {
    parent_dir(path).to_owned()
}

pub(crate) fn parent_dir(path: &str) -> &str {
    Path::new(path)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("")
}

pub(crate) fn album_of(t:&Track)->String {t.album_label().into()}
pub(crate) fn album_order(ids:&mut [usize],tracks:&[Track]){
    ids.sort_by_cached_key(|&i|{let t=&tracks[i];(t.disc.max(1),if t.number==0{u16::MAX}else{t.number},sort_key_of(&t.title))});
}

pub(crate) fn artist_of(tr: &Track) -> &str {
    if tr.artist.is_empty() {
        "未知歌手"
    } else {
        tr.artist.as_ref()
    }
}

// Reuse the word worker's unsorted album names. Only one bounded batch
// can be published, and it becomes the active album list by move.
pub(crate) const PREPARED_ALBUM_LIMIT: usize = 512;
pub(crate) const PREPARED_TRACK_LIMIT: usize = 16_384;
pub(crate) const PREPARED_BYTE_LIMIT: usize = 384 * 1024;

pub(crate) fn prepare_albums(tracks: &[Track], names: &[String], expected: usize) -> Option<Vec<Group>> {
    if expected == 0 || expected > PREPARED_ALBUM_LIMIT || tracks.len() > PREPARED_TRACK_LIMIT
        || tracks.len() != names.len() { return None; }
    let mut groups = Vec::with_capacity(expected);
    let mut index = GroupIndex::default();
    let mut sizes = vec![0; expected];
    let mut bytes = groups.capacity() * std::mem::size_of::<Group>();
    for (tr, name) in tracks.iter().zip(names) {
        if tr.path.len() > 4096 || tr.artist.len() > 4096 || name.len() > 4096 { return None; }
        let i = add_group_indexed(&mut groups, &mut index, &tr.album_id(), name, tr.owner(), &tr.path);
        if i >= expected { return None; }
        let g = &mut groups[i];
        g.seconds = g.seconds.saturating_add(tr.seconds);
        let size = g.key.capacity() + g.name.capacity() + g.sample.capacity()
            + g.extra.capacity() * std::mem::size_of::<String>()
            + g.extra.iter().map(String::capacity).sum::<usize>();
        bytes = bytes - sizes[i] + size;
        if bytes > PREPARED_BYTE_LIMIT { return None; }
        sizes[i] = size;
    }
    (groups.len() == expected).then_some(groups)
}

#[derive(Default)]
pub(crate) struct GroupIndex {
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
pub(crate) fn add_group_indexed(
    v: &mut Vec<Group>,
    index: &mut GroupIndex,
    key: &str,
    name: &str,
    extra: &str,
    sample: &str,
) -> usize {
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
        return pos;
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
        seconds: 0,
        sample: sample.to_string(),
        branch:false,
        py: Default::default(),
    });
    index.buckets.entry(hash).or_default().push(pos);
    pos
}

/// 查询级小写匹配器：查询只规范化一次，各字段惰性比较，避免每首歌
/// 为标题、歌手和专辑创建多个临时小写 String。KMP 失败表在整次筛选中复用。
pub(crate) struct TextQuery {
    chars: Vec<char>,
    failure: Vec<usize>,
    ascii: Vec<u8>,
}

impl TextQuery {
    pub(crate) fn new(q: &str) -> Self {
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
        let ascii = if q.is_ascii() {q.to_ascii_lowercase().into_bytes()} else {vec![]};
        Self { chars, failure, ascii }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    fn contains(&self, text: &str) -> bool {
        if self.chars.is_empty() {
            return true;
        }
        // For an ASCII needle, UTF-8 continuation bytes can never match.
        // The leading bytes of K and İ require the full Unicode fold below.
        if !self.ascii.is_empty() {
            let mut matched = 0usize;
            let mut unicode = false;
            for b in text.bytes() {
                if matches!(b, 0xe2 | 0xc4) {
                    unicode = true;
                    break;
                }
                let c = b.to_ascii_lowercase();
                while matched > 0 && c != self.ascii[matched] {
                    matched = self.failure[matched - 1];
                }
                if c == self.ascii[matched] {
                    matched += 1;
                    if matched == self.ascii.len() {
                        return true;
                    }
                }
            }
            if !unicode {return false;}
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

pub(crate) fn track_hit(tr: &Track, q: &TextQuery) -> bool {
    q.contains(&tr.title)
        || q.contains(&tr.artist)
        || q.contains(&tr.ext)
        || q.contains(tr.album_label()) || album_hit(&tr.path, q)
}

/// 一次字母查询共享的拼音匹配器。查询只能是纯小写 ASCII 字母，因此
/// KMP 可以直接在拼音音节的 UTF-8 字节上工作；不需要为每首歌生成并保存
/// 标题、歌手、专辑的完整拼音字符串。
pub(crate) struct PinyinQuery {
    q: Vec<u8>,
    failure: Vec<usize>,
}

impl PinyinQuery {
    pub(crate) fn new(q: &str) -> Self {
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
    pub(crate) fn track_hit(&self, tr: &Track) -> bool {
        if self.q.is_empty() {
            return false;
        }
        let album = tr.album_label();
        self.initials_prefix(&tr.artist)
            || self.initials_prefix(album)
            || self.full_contains(&tr.title)
            || self.full_contains(&tr.artist)
            || self.full_contains(album) || self.initials_prefix(self.album_text(&tr.path)) || self.full_contains(self.album_text(&tr.path))
    }
}

/// 单段文字的拼音首字母位图：只取汉字，多音字把各个读音的首字母都置位
/// （「棋」既能被 ji 也能被 qi 命中）。英文与数字不参与，它们由普通子串
/// 匹配负责，否则 `Love` 里的字母会混进首字母序列里。
pub(crate) fn py_masks(s: &str) -> Vec<u32> {
    let mut out = Vec::with_capacity(s.len());
    for ch in s.chars() {
        if let Some(m) = crate::shell::input::pinyin_initial_mask(ch) {
            out.push(m);
        }
    }
    out
}

/// 全拼串（每个字取一个读音，作为首字母之外的辅助匹配）。
pub(crate) fn full_pinyin(s: &str) -> String {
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
pub(crate) fn is_pinyin_query(q: &str) -> bool {
    !q.is_empty() && q.bytes().all(|b| b.is_ascii_lowercase())
}

/// 首字母前缀命中：`zjl` →「周杰伦」、`dzq` →「邓紫棋」。
///
/// 只从字段开头比：多音字展开后 `d/z/q` 这类常见首字母几乎在任何长标题
/// 里都能凑出一段（`手写的从前` 曾因为「的・从 zòng・前」被 `dzq` 命中），
/// 允许在中间任意位置起头会带来大量无关结果。
pub(crate) fn masks_prefix(masks: &[u32], q: &str) -> bool {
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
pub(crate) fn pinyin_hit(s: &str, q: &str) -> bool {
    let masks = py_masks(s);
    masks_prefix(&masks, q) || full_pinyin(s).contains(q)
}

// A digit prefix is also a sequence of initials. Skip Latin prefixes
// in Chinese names such as G.E.M. 邓紫棋, but keep literal number search.
fn nine_hit(s:&str,q:&str)->bool{
    if q.len()<2||!q.bytes().all(|b|(b'2'..=b'9').contains(&b)){return false}
    let mut letters=s.chars().filter_map(crate::shell::input::pinyin_initial_mask);
    let bits=[7,7<<3,7<<6,7<<9,7<<12,15<<15,7<<19,15<<22];
    q.bytes().all(|b|letters.next().is_some_and(|m|m&bits[(b-b'2')as usize]!=0))
}
pub(crate) fn group_hit_cached(g: &Group, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    if g.name.to_lowercase().contains(q) || g.extra.iter().any(|e| e.to_lowercase().contains(q)) {
        return true;
    }
    if !is_pinyin_query(q) {
        return nine_hit(&g.name,q)||g.extra.iter().any(|v|nine_hit(v,q));
    }
    let name_hit = g.py.get_or_init(|| GroupPy::new(&g.name)).hit(q);
    name_hit || g.extra.iter().any(|e| pinyin_hit(e, q))
}

pub(crate) fn pick(groups: &[Group], q: &str) -> Vec<usize> {
    groups
        .iter()
        .enumerate()
        .filter_map(|(i, g)| group_hit_cached(g, q).then_some(i))
        .collect()
}

pub(crate) fn scope_hit(sc: &Scope, tr: &Track) -> bool {
    if sc.tab==Tab::Albums{return tr.in_album(&sc.key)}
    if sc.tab == Tab::Artists {
        artist_of(tr) == sc.key
    } else {
        dir_of(&tr.path) == sc.key
    }
}

/// 后台视图计算的协作式取消令牌。UI 每次发起新查询时递增序号；worker
/// 在曲目扫描期间检查，避免用户连续改词后仍为旧查询做完整扫描。
/// `u32::MAX` 是停止位；它只是取消身份，结果发布仍校验完整 u64 generation。
pub(crate) struct ViewCancel {
    generation: AtomicU32,
}

impl ViewCancel {
    pub(crate) fn new() -> Self {
        Self {
            generation: AtomicU32::new(0),
        }
    }

    pub(crate) fn key(generation: u64) -> u32 {
        let key = generation as u32;
        if key == u32::MAX { 1 } else { key }
    }

    pub(crate) fn restart(&self, generation: u64) {
        self.generation.store(Self::key(generation), Ordering::Release);
    }

    pub(crate) fn stop(&self) {
        self.generation.store(u32::MAX, Ordering::Release);
    }

    pub(crate) fn stopped(&self) -> bool {
        self.generation.load(Ordering::Acquire) == u32::MAX
    }

    pub(crate) fn cancelled(&self, generation: u32) -> bool {
        self.generation.load(Ordering::Acquire) != generation
    }
}

fn letter_bit(b: u8) -> u32 {
    if b.is_ascii_lowercase() { 1 << (b - b'a') } else { 0 }
}

// A negative Bloom test can discard a track, a positive test must still
// pass the original matchers. Pairs cover literal substrings, default full
// pinyin (skips punctuation) and all adjacent polyphonic initial choices.
#[derive(Default)]
struct LetterPairs([u32; 8]);

impl LetterPairs {
    #[inline]
    fn bits(a: u32, b: u32) -> [(usize, u32); 2] {
        let id = a * 26 + b;
        [id, (id * 40503) >> 8].map(|hash| (((hash >> 5) & 7) as usize, 1 << (hash & 31)))
    }

    fn feed(&mut self, last: &mut u32, mask: u32) {
        let mut left = *last;
        *last = mask;
        while left != 0 {
            let a = left.trailing_zeros();
            left &= left - 1;
            let mut right = mask;
            while right != 0 {
                let b = right.trailing_zeros();
                right &= right - 1;
                for (slot, bit) in Self::bits(a, b) { self.0[slot] |= bit; }
            }
        }
    }

    fn possible(&self, query: &[u8]) -> bool {
        // A miss at either end suffices. Bound per-track work for long text.
        [0, query.len()-2].into_iter().all(|i| {
            let a = u32::from(query[i] - b'a');
            let b = u32::from(query[i+1] - b'a');
            Self::bits(a,b).into_iter().all(|(slot, bit)| self.0[slot] & bit != 0)
        })
    }
}

fn letter_mask(tr: &Track, mut pairs: Option<&mut LetterPairs>) -> u32 {
    let raw = album_parent(&tr.path);
    let album = if raw.is_empty() { "未知专辑" } else { raw };
    let mut mask = 0;
    for text in [&tr.title[..], &tr.artist, &tr.ext, album,tr.album_label()] {
        let (mut literal, mut full, mut initials) = (0, 0, 0);
        for c in text.chars() {
            for lower in c.to_lowercase() {
                let bit = if lower.is_ascii() { letter_bit(lower as u8) } else { 0 };
                mask |= bit;
                if let Some(p) = pairs.as_mut() { p.feed(&mut literal, bit); }
            }
            if c.is_ascii_alphanumeric() {
                if let Some(p) = pairs.as_mut() {
                    p.feed(&mut full, letter_bit(c.to_ascii_lowercase() as u8));
                }
            } else if let Some(syl) = crate::shell::input::pinyin_syllable(c) {
                for b in syl.bytes() {
                    let bit = letter_bit(b);
                    mask |= bit;
                    if let Some(p) = pairs.as_mut() { p.feed(&mut full, bit); }
                }
            }
            if let Some(bits) = crate::shell::input::pinyin_initial_mask(c) {
                mask |= bits;
                if let Some(p) = pairs.as_mut() { p.feed(&mut initials, bits); }
            }
        }
    }
    mask
}

/// Worker-owned. Never retain the music library itself. On the target the
/// largest possible payload is 16384 * (4 + 32 + 4 + 8) bytes for masks,
/// optional pairs, sorted indices and at most one section per row.
#[derive(Default)]
pub(crate) struct ViewCache {
    revision: Option<u64>,
    tracks: std::sync::Weak<Vec<Track>>,
    masks: Vec<u32>,
    pairs: Vec<LetterPairs>,
    order: Option<(u8, Box<[usize]>, Box<[(char, usize)]>)>,
}

impl ViewCache {
    const LIMIT: usize = 16_384;

    pub(crate) fn bytes(&self) -> usize {
        self.masks.capacity() * 4 + self.pairs.capacity() * std::mem::size_of::<LetterPairs>()
            + self.order.as_ref().map_or(0, |(_,order,sections)|
            std::mem::size_of_val(&order[..]) + std::mem::size_of_val(&sections[..]))
    }

    pub(crate) fn run(&mut self, tracks: &std::sync::Arc<Vec<Track>>, id: &SongViewId,
                      cancel: &ViewCancel, keep_order: bool) -> Option<(Vec<usize>, Vec<(char,usize)>, bool)> {
        let current = std::sync::Arc::downgrade(tracks);
        if self.revision != Some(id.revision) || !current.ptr_eq(&self.tracks) {
            *self = Self { revision: Some(id.revision), tracks: current, ..Default::default() };
        }
        if cancel.cancelled(ViewCancel::key(id.generation)) { return None; }
        let full = keep_order && id.query.is_empty() && id.scope.is_none() && tracks.len() <= Self::LIMIT;
        if full {
            if let Some((sort, songs, sections)) = &self.order {
                if *sort == id.sort {
                    crate::services::telemetry::Cache::SongOrder.lookup(true);
                    return Some((songs.to_vec(), sections.to_vec(), true));
                }
            }
            crate::services::telemetry::Cache::SongOrder.lookup(false);
        }
        let (songs, sections) = compute_filtered(tracks, &id.query, id.scope.as_ref(), id.sort,
            Some((cancel, id.generation)), &self.masks, &self.pairs)?;
        if full {
            self.order = Some((id.sort, songs.clone().into_boxed_slice(), sections.clone().into_boxed_slice()));
        }
        Some((songs,sections,false))
    }

    pub(crate) fn warm(&mut self, tracks: &[Track], generation: u64, cancel: &ViewCancel) {
        if !self.masks.is_empty() || tracks.len() > Self::LIMIT { return; }
        let grams = std::env::var_os("R3_UX_GRAM_INDEX").is_none_or(|v| v != "0");
        let mut masks = Vec::with_capacity(tracks.len());
        let mut pairs = Vec::with_capacity(if grams { tracks.len() } else { 0 });
        for (i, tr) in tracks.iter().enumerate() {
            if i % 64 == 0 && cancel.cancelled(ViewCancel::key(generation)) { return; }
            if grams { pairs.push(LetterPairs::default()); }
            masks.push(letter_mask(tr, pairs.last_mut()));
        }
        self.masks = masks;
        self.pairs = pairs;
    }
}

/// 取消后不发布半成品列表。
pub(crate) fn compute_song_view(
    tracks: &[Track],
    query: &str,
    scope: Option<&Scope>,
    sort: u8,
    cancel: Option<(&ViewCancel, u64)>,
) -> Option<(Vec<usize>, Vec<(char, usize)>)> {
    compute_filtered(tracks, query, scope, sort, cancel, &[], &[])
}

struct Match<'a> {
    query: &'a str,
    text: TextQuery,
    pinyin: PinyinQuery,
    numeric: bool,
    required: u32,
    masks: &'a [u32],
    pairs: &'a [LetterPairs],
}

impl<'a> Match<'a> {
    fn new(q: &'a str, count: usize, masks: &'a [u32], pairs: &'a [LetterPairs]) -> Self {
        let required = if masks.len()==count && is_pinyin_query(q) {
            q.bytes().fold(0,|bits,b| bits|letter_bit(b))
        } else {0};
        Self {
            query:q, text:TextQuery::new(q), pinyin:PinyinQuery::new(q),
            numeric:q.len()>=2 && q.bytes().all(|b|(b'2'..=b'9').contains(&b)),
            required, masks,
            pairs:if required!=0 && q.len()>=2 && pairs.len()==count {pairs} else {&[]},
        }
    }
    fn possible(&self, i:usize) -> bool {
        (self.required==0 || self.masks[i]&self.required==self.required)
            && (self.pairs.is_empty() || self.pairs[i].possible(self.query.as_bytes()))
    }
    fn hit(&self, tr:&Track) -> bool {
        let q=self.query;
        q.is_empty() || track_hit(tr,&self.text) || if self.numeric {
            nine_hit(&tr.artist,q)||nine_hit(&tr.title,q)||nine_hit(tr.album_label(),q)||nine_hit(album_parent(&tr.path),q)
        } else { self.pinyin.track_hit(tr) }
    }
}

fn compute_filtered(tracks: &[Track], query: &str, scope: Option<&Scope>, sort: u8,
                    cancel: Option<(&ViewCancel, u64)>, masks: &[u32], pairs: &[LetterPairs])
    -> Option<(Vec<usize>, Vec<(char, usize)>)> {
    let cancel_key = cancel.map(|(_, generation)| ViewCancel::key(generation));
    let cancelled = || {
        cancel.is_some_and(|(token, _)| token.cancelled(cancel_key.unwrap_or(0)))
    };
    let q = query.trim().to_lowercase();
    let matcher = Match::new(&q,tracks.len(),masks,pairs);
    let borrow_scope = scope.is_some_and(|sc| sc.tab == Tab::Folders)
        && std::env::var_os("R3_UX_SCOPE_FILTER").is_none_or(|v| v != "0");
    let mut list = Vec::new();
    for (i, tr) in tracks.iter().enumerate() {
        if i & 255 == 0 && cancelled() {
            return None;
        }
        if !matcher.possible(i) { continue; }
        if let Some(sc) = scope {
            if borrow_scope {
                // parent_dir borrows a prefix of the original UTF-8 path.
                // Reject obvious misses before resolving the actual boundary.
                if !tr.path.starts_with(&sc.key) || parent_dir(&tr.path) != sc.key { continue; }
            } else if !scope_hit(sc, tr) {
                continue;
            }
        }
        if matcher.hit(tr) {
            list.push(i);
        }
    }

    if scope.is_some_and(|sc|sc.tab==Tab::Albums){album_order(&mut list,tracks);return Some((list,vec![]))}
    // 与旧实现一致：sort=0 保留路径/扫描顺序；其他模式使用稳定排序。
    // 主键只生成一次；艺术家排序的次级标题键也只生成一次，避免比较器里
    // 反复做拼音查表和 String 分配。排序本身不设“取消比较器”，避免破坏
    // 全序；这一步只有约六万次字符串比较，完成后统一丢弃过期结果。
    let mut keys = Vec::with_capacity(list.len());
    if sort != 0 && list.len() >= 2 {
        let timer = crate::services::telemetry::start();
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
        crate::services::telemetry::finish(timer, if cancel.is_some() { "worker" } else { "ui" },
            "sort", cancel.map_or(0, |(_, generation)| generation), keyed.len(), 0, true);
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

pub(crate) fn sort_key_of(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars().take(32) {
        out.push(crate::shell::input::pinyin_initial(ch).to_ascii_lowercase());
    }
    out
}

fn track_key(tr: &Track, sort: u8) -> String {
    match sort {
        2 => sort_key_of(&tr.artist),
        3 => sort_key_of(tr.album_label()),
        _ => sort_key_of(&tr.title),
    }
}

fn section_key(key: &str) -> char {
    key.chars()
        .next()
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('#')
}

#[cfg(test)]
#[test]
fn bigram_rejection_keeps_every_exact_two_letter_hit() {
    let paths = [
        "/A.-.BC/邓紫棋 - KKaB.flac",
        "/重_庆音乐/李A · 乐 - Q?z.aac",
        "/Pinyin_2/银行 - üÜİD #?İ.flac",
        "ab-CD ef.xyz",
    ];
    let tracks: Vec<_> = paths.iter().map(|path| Track::from_path(path)).collect();
    let mut pairs = vec![];
    let letters: Vec<_> = tracks.iter().map(|tr| {
        pairs.push(LetterPairs::default());
        letter_mask(tr,pairs.last_mut())
    }).collect();
    for a in b'a'..=b'z' {
        for b in b'a'..=b'z' {
            let q = String::from_utf8(vec![a,b]).unwrap();
            let exact = compute_song_view(&tracks,&q,None,0,None);
            let filtered = compute_filtered(&tracks,&q,None,0,None,&letters,&pairs);
            assert_eq!(filtered, exact, "{q}");
        }
    }
}
